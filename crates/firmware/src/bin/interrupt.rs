//! A driver: the UART's interrupt handler passes received bytes to a task,
//! which prints them as lines. Expects the input `hello`, `again`, `quit`.
//!
//! The register self-test runs whenever the driver waits, so it is what the
//! interrupts preempt.
#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use firmware::arch::selftest;
use firmware::board::uart;
use firmware::sync::{Error, Queue, Semaphore};
use firmware::tasks::Interrupt;
use firmware::{board, println, tasks};

static BYTES: Queue = Queue::new(0);
static LINES: Semaphore = Semaphore::new(0);
/// When the last byte arrived, in ticks.
static ARRIVED: AtomicU32 = AtomicU32::new(0);
static DROPPED: AtomicU32 = AtomicU32::new(0);

firmware::app!(
    tasks: [(3, driver), (2, counter), (1, selftest::task_a), (1, selftest::task_b)],
    interrupts: [(uart::RX_IRQ, receive)],
);

fn receive(interrupt: &mut Interrupt) {
    while let Some(byte) = uart::read() {
        ARRIVED.store(tasks::ticks(), Relaxed);
        if interrupt.send(&BYTES, byte as usize).is_err() {
            DROPPED.store(DROPPED.load(Relaxed) + 1, Relaxed);
        }
        if byte == b'\n' {
            interrupt.give(&LINES).unwrap();
        }
        assert_eq!(interrupt.give(&Semaphore::new(99)), Err(Error::Refused));
    }
}

extern "C" fn driver() -> ! {
    uart::listen();
    println!("interrupt: listening");
    let mut line = [0; 80];
    let mut len = 0;
    let mut prompt = 0;
    loop {
        let byte = BYTES.receive().unwrap() as u8;
        // Woken by the interrupt itself, not by the next tick.
        prompt += (ARRIVED.load(Relaxed) == tasks::ticks()) as u32;
        if byte != b'\n' {
            line[len] = byte;
            len += 1;
            continue;
        }
        let text = core::str::from_utf8(&line[..len]).unwrap();
        println!("interrupt: got {text}");
        if text == "quit" {
            break;
        }
        len = 0;
    }
    assert!(prompt > 0, "tasks wake only at ticks");
    assert_eq!(DROPPED.load(Relaxed), 0);
    // Wait for the register tests to get some time.
    while selftest::loops().0 == 0 || selftest::loops().1 == 0 {
        tasks::sleep(1);
    }
    println!("interrupt: pass");
    board::exit(0)
}

/// Woken by the same interrupt as `driver`, but must run after it.
extern "C" fn counter() -> ! {
    let mut lines = 0;
    loop {
        LINES.take().unwrap();
        lines += 1;
        println!("interrupt: {lines} lines");
    }
}
