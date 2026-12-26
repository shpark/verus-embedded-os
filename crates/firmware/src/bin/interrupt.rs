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
use firmware::{println, tasks};

static BYTES: Queue = Queue::new(0);
static LINES: Semaphore = Semaphore::new(0);
/// How far the register tests were when the last byte arrived.
static ARRIVED: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
static DROPPED: AtomicU32 = AtomicU32::new(0);

firmware::app!(
    tasks: [(3, driver), (2, counter), (1, selftest::task_a::<0>), (1, selftest::task_b::<0>)],
    interrupts: [(uart::RX_IRQ, receive)],
    setup: uart::listen,
);

fn receive(interrupt: &mut Interrupt) {
    while let Some(byte) = uart::read() {
        let (a, b) = selftest::loops(0);
        ARRIVED[0].store(a, Relaxed);
        ARRIVED[1].store(b, Relaxed);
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
    println!("interrupt: listening");
    let mut line = [0; 80];
    let mut len = 0;
    loop {
        let byte = BYTES.receive().unwrap() as u8;
        // The interrupt itself switched to this task, not the next tick.
        let arrived = (ARRIVED[0].load(Relaxed), ARRIVED[1].load(Relaxed));
        assert_eq!(arrived, selftest::loops(0), "a less urgent task ran first");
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
    assert_eq!(DROPPED.load(Relaxed), 0);
    // Wait for the register tests to get some time.
    while selftest::loops(0).0 == 0 || selftest::loops(0).1 == 0 {
        tasks::sleep(1);
    }
    println!("interrupt: pass");
    tasks::shutdown(0)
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
