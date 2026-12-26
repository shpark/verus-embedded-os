//! A console for a running system. Type `help`.
//!
//! `crash` makes a helper task do something forbidden. The kernel stops that task, and the
//! console and the LED go on.
#![no_std]
#![no_main]

use core::fmt::Write;
use core::sync::atomic::{AtomicU32, AtomicU8, AtomicUsize, Ordering::*};
use firmware::board::{self, uart};
use firmware::console::Console;
use firmware::sync::{Error, Queue, Semaphore};
use firmware::tasks::{Interrupt, FOREVER};
use firmware::{println, tasks};

firmware::app!(
    tasks: [(1, shell), (2, light), (3, helper), (3, helper), (3, helper)],
    interrupts: [(uart::RX_IRQ, receive)],
    setup: uart::listen,
);

/// What was typed and not read yet. USB can bring 64 bytes at once, more than a queue holds.
/// Only the handler writes it, and only the shell takes from it. More than 127 unread bytes do
/// not fit: `LOST` stands where the others are missing.
static TYPED: [AtomicU8; 128] = [const { AtomicU8::new(0) }; 128];
/// A unit for each byte in it.
static READY: Semaphore = Semaphore::new(0);
static WRITTEN: AtomicUsize = AtomicUsize::new(0);
static READ: AtomicUsize = AtomicUsize::new(0);
/// Never part of UTF-8 text.
const LOST: u8 = 0xff;

fn receive(interrupt: &mut Interrupt) {
    while let Some(byte) = uart::read() {
        let at = WRITTEN.load(Relaxed);
        // The last free place always gets `LOST`. So when none is left, the mark is there.
        let byte = match TYPED.len() - at.wrapping_sub(READ.load(Acquire)) {
            0 => continue,
            1 => LOST,
            _ => byte,
        };
        TYPED[at % TYPED.len()].store(byte, Relaxed);
        WRITTEN.store(at.wrapping_add(1), Release);
        interrupt.give(&READY).unwrap();
    }
}

fn read_byte() -> u8 {
    READY.take().unwrap();
    let at = READ.load(Relaxed);
    let byte = TYPED[at % TYPED.len()].load(Relaxed);
    READ.store(at.wrapping_add(1), Release);
    byte
}

/// Read a line and echo it. What does not fit is ignored. A line with lost bytes counts as
/// empty: what is left of it could be another command.
fn read_line(line: &mut [u8]) -> &str {
    let mut len = 0;
    let mut damaged = false;
    loop {
        match read_byte() {
            b'\r' | b'\n' if damaged => return "",
            b'\r' | b'\n' => break,
            LOST if !damaged => {
                damaged = true;
                println!("\ntoo fast: input lost, ignored up to the next Enter");
            }
            _ if damaged => {}
            8 | 127 if len > 0 => {
                len -= 1;
                let _ = write!(Console, "\x08 \x08");
            }
            byte @ b' '..=b'~' if len < line.len() => {
                line[len] = byte;
                len += 1;
                let _ = write!(Console, "{}", byte as char);
            }
            _ => {}
        }
    }
    println!();
    core::str::from_utf8(&line[..len]).unwrap()
}

extern "C" fn shell() -> ! {
    println!("console: type help");
    let mut line = [0; 40];
    let mut crashes = 0;
    loop {
        let _ = write!(Console, "> ");
        let line = read_line(&mut line);
        let (command, argument) = line.split_once(' ').unwrap_or((line, ""));
        match (command, argument) {
            ("", _) => {}
            ("led", "on") => LIGHT.send(ON).unwrap(),
            ("led", "off") => LIGHT.send(OFF).unwrap(),
            ("blink", ms) => match ms.parse() {
                Ok(ms @ 10..=10_000) => LIGHT.send(ms).unwrap(),
                _ => println!("blink needs 10 to 10000 ms"),
            },
            ("sleep", ms) => match ms.parse() {
                Ok(ms @ 1..=10_000) => tasks::sleep(ms),
                _ => println!("sleep needs 1 to 10000 ms"),
            },
            ("uptime", _) => {
                let ms = tasks::ticks();
                println!(
                    "{}.{:03} s, LED changed {} times",
                    ms / 1000,
                    ms % 1000,
                    CHANGES.load(Relaxed)
                );
            }
            ("crash", _) if crashes == HELPERS => {
                println!("no helper left: a stopped task never runs again")
            }
            ("crash", _) => {
                crashes += 1;
                CRASH.give().unwrap();
                println!("still here, {} helpers left", HELPERS - crashes);
            }
            ("quit", _) => {
                println!("console: bye");
                tasks::shutdown(0)
            }
            _ => println!("led on | led off | blink <ms> | sleep <ms> | uptime | crash | quit"),
        }
    }
}

/// Orders for the LED: `OFF`, `ON`, or how long to stay on and off, in milliseconds.
static LIGHT: Queue = Queue::new(0);
const OFF: usize = 0;
const ON: usize = 1;
static CHANGES: AtomicU32 = AtomicU32::new(0);

/// Waits for the next order, and changes the LED whenever the wait gets too long.
extern "C" fn light() -> ! {
    let mut lit = false;
    let mut limit = FOREVER;
    loop {
        match LIGHT.receive_within(limit) {
            Ok(order) => {
                lit = order != OFF;
                limit = if order > ON { order as u32 } else { FOREVER };
                println!("LED {}", ["off", "on", "blinks"][order.min(2)]);
            }
            Err(Error::TimedOut) => lit = !lit,
            Err(Error::Refused) => unreachable!(),
        }
        tasks::led(lit);
        CHANGES.fetch_add(1, Relaxed);
    }
}

const HELPERS: usize = 3;
static CRASH: Semaphore = Semaphore::new(1);
static CRASHES: AtomicUsize = AtomicUsize::new(0);

/// Each helper waits for its turn to break a rule.
extern "C" fn helper() -> ! {
    CRASH.take().unwrap();
    match CRASHES.fetch_add(1, Relaxed) {
        // SAFETY: none. Tasks must not reach devices, and the kernel stops this one.
        0 => unsafe { (board::DEVICE as *mut u32).write_volatile(0) },
        1 => {
            fill_stack(0);
        }
        _ => panic!("a bug in a helper"),
    }
    println!("crash went unnoticed");
    tasks::stop()
}

#[allow(unconditional_recursion)]
fn fill_stack(depth: usize) -> usize {
    core::hint::black_box(fill_stack(core::hint::black_box(depth) + 1)) + 1
}
