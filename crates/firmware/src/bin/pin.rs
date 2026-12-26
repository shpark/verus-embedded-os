//! Can a pin sense its own output, and interrupt, with nothing connected to it? Drives a
//! free pin, so leave that pin open. Tasks cannot reach devices: `setup` and the interrupt
//! handler do the work, and the task reports.
#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use firmware::board::{pin, settle};
use firmware::sync::Semaphore;
use firmware::tasks::Interrupt;
use firmware::{println, tasks};

const ROUNDS: u32 = 1000;

static DONE: Semaphore = Semaphore::new(0);
/// Polled, with interrupts off.
static READ_HIGH: AtomicU32 = AtomicU32::new(0);
static READ_LOW: AtomicU32 = AtomicU32::new(0);
static EDGES: AtomicU32 = AtomicU32::new(0);
/// Edges without a rise of the pin: when it fell or stayed as it was.
static FALSE_EDGES: AtomicU32 = AtomicU32::new(0);
/// The same with the input off, when nothing should be seen.
static UNCONNECTED: AtomicU32 = AtomicU32::new(0);
static INTERRUPTS: AtomicU32 = AtomicU32::new(0);
static EMPTY_INTERRUPTS: AtomicU32 = AtomicU32::new(0);

firmware::app!(
    tasks: [(1, report)],
    interrupts: [(pin::IRQ, rose)],
    setup: poll,
);

fn count(counter: &AtomicU32, yes: bool) {
    counter.store(counter.load(Relaxed) + yes as u32, Relaxed);
}

fn poll() {
    pin::start();
    for _ in 0..ROUNDS {
        pin::set(true);
        settle();
        count(&READ_HIGH, pin::is_high());
        count(&EDGES, pin::take_edge());
        count(&FALSE_EDGES, pin::take_edge());
        pin::set(false);
        settle();
        count(&READ_LOW, !pin::is_high());
        count(&FALSE_EDGES, pin::take_edge());
    }
    // Else a pass could come from the output register instead of the pin.
    pin::connect_input(false);
    settle();
    pin::take_edge();
    for _ in 0..ROUNDS {
        pin::set(true);
        settle();
        count(&UNCONNECTED, pin::is_high());
        count(&UNCONNECTED, pin::take_edge());
        pin::set(false);
        settle();
    }
    pin::connect_input(true);
    settle();
    pin::take_edge();
    // The first interrupt, as soon as the first task runs. Each one causes the next.
    pin::set(true);
}

fn rose(interrupt: &mut Interrupt) {
    if !pin::take_edge() {
        count(&EMPTY_INTERRUPTS, true);
        // Else a line that does not fall would hang the board.
        assert!(EMPTY_INTERRUPTS.load(Relaxed) < ROUNDS, "the interrupt does not end");
        return;
    }
    count(&INTERRUPTS, true);
    pin::set(false);
    settle();
    if INTERRUPTS.load(Relaxed) < ROUNDS {
        pin::set(true);
    } else {
        interrupt.give(&DONE).unwrap();
    }
}

extern "C" fn report() -> ! {
    let finished = DONE.take_within(2000).is_ok();
    // The pin is low now, so no more should come.
    tasks::sleep(20);
    let mut good = finished;
    println!("pin: GPIO{}, {ROUNDS} rounds", pin::NUMBER);
    for (what, counter, expected) in [
        ("read high", &READ_HIGH, ROUNDS),
        ("read low", &READ_LOW, ROUNDS),
        ("rising edges", &EDGES, ROUNDS),
        ("false edges", &FALSE_EDGES, 0),
        ("seen with the input off", &UNCONNECTED, 0),
        ("interrupts", &INTERRUPTS, ROUNDS),
        ("empty interrupts", &EMPTY_INTERRUPTS, 0),
    ] {
        let n = counter.load(Relaxed);
        good &= n == expected;
        println!("pin: {what}: {n}, expected {expected}");
    }
    println!("pin: {}", if good { "pass" } else { "FAIL" });
    tasks::shutdown(!good as u16)
}
