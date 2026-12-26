//! A kernel of its own on each of 4 cores, all at the same time.
//!
//! Every core runs the same tasks with the same semaphores, and checks that it gets
//! what it would get alone. The cores meet by variables of the application. A core
//! that is missing, or stands still, keeps the others waiting until the timeout.
#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use firmware::arch::selftest::{loops, task_a, task_b};
use firmware::sync::{Error, Semaphore};
use firmware::{println, tasks};

const CORES: usize = 4;
const MEETINGS: u32 = 100;
const SWITCH_TEST_TICKS: u32 = 100;

// The same indices on every core, but not the same semaphores.
static UNITS: Semaphore = Semaphore::new(0);
static PING: Semaphore = Semaphore::new(1);
static PONG: Semaphore = Semaphore::new(2);

/// The last meeting that each core has come to.
static MET: [AtomicU32; CORES] = [const { AtomicU32::new(0) }; CORES];
/// Counts up. Each core has one turn in `CORES`.
static TURN: AtomicUsize = AtomicUsize::new(0);
static ANSWERS: [AtomicUsize; CORES] = [const { AtomicUsize::new(0) }; CORES];

firmware::app!(
    tasks: [(3, lead::<0>), (2, partner::<0>), (1, task_a::<0>), (1, task_b::<0>)],
    cores: [
        { tasks: [(3, lead::<1>), (2, partner::<1>), (1, task_a::<1>), (1, task_b::<1>)] },
        { tasks: [(3, lead::<2>), (2, partner::<2>), (1, task_a::<2>), (1, task_b::<2>)] },
        { tasks: [(3, lead::<3>), (2, partner::<3>), (1, task_a::<3>), (1, task_b::<3>)] },
    ],
);

/// Wait here, without giving up the CPU, until all cores do.
fn meet(core: usize, meeting: u32) {
    MET[core].store(meeting, Release);
    while MET.iter().any(|met| met.load(Acquire) < meeting) {
        core::hint::spin_loop();
    }
}

/// One core after the other.
fn in_turn(core: usize, round: usize, action: impl FnOnce()) {
    let turn = round * CORES + core;
    while TURN.load(Acquire) != turn {
        tasks::sleep(1);
    }
    action();
    TURN.store(turn + 1, Release);
}

extern "C" fn lead<const CORE: usize>() -> ! {
    // Each meeting needs all cores at once.
    (1..=MEETINGS).for_each(|meeting| meet(CORE, meeting));
    timer(CORE);
    semaphores(CORE);
    registers(CORE);
    in_turn(CORE, 1, || {
        let (a, b) = loops(CORE);
        println!("core {CORE}: ok ({} ticks, {a} and {b} register checks)", tasks::ticks());
    });
    if CORE != 0 {
        tasks::stop();
    }
    in_turn(0, 2, || println!("smp: pass"));
    tasks::shutdown(0)
}

/// Only a tick of this core ends the sleep: the register tasks never call the kernel.
fn timer(core: usize) {
    let ticks = 5 + core as u32;
    let start = tasks::ticks();
    tasks::sleep(ticks);
    let slept = tasks::ticks().wrapping_sub(start);
    assert!(slept >= ticks, "core {core} slept only {slept} of {ticks} ticks");
    // While this task is ready, ticks do not let the others run.
    let before = loops(core);
    let start = tasks::ticks();
    while tasks::ticks().wrapping_sub(start) < 10 {}
    assert_eq!(loops(core), before, "core {core}: a less urgent task ran");
}

/// Each core uses a different number of units, so that a mix-up shows.
fn semaphores(core: usize) {
    (0..=core).for_each(|_| UNITS.give().unwrap());
    meet(core, MEETINGS + 1);
    in_turn(core, 0, || {
        let mut units = 0;
        let end = loop {
            match UNITS.try_take() {
                Ok(()) => units += 1,
                Err(error) => break error,
            }
        };
        assert_eq!((units, end), (core + 1, Error::TimedOut), "core {core}: units of another core");
    });
    // Now all at once, with a task that waits.
    meet(core, MEETINGS + 2);
    let rounds = 100 * (core + 1);
    for _ in 0..rounds {
        PING.give().unwrap();
        PONG.take().unwrap();
    }
    assert_eq!(ANSWERS[core].load(Relaxed), rounds, "core {core}: answers");
    assert_eq!(PONG.try_take(), Err(Error::TimedOut), "core {core}: one answer too many");
}

extern "C" fn partner<const CORE: usize>() -> ! {
    loop {
        PING.take().unwrap();
        ANSWERS[CORE].store(ANSWERS[CORE].load(Relaxed) + 1, Relaxed);
        PONG.give().unwrap();
    }
}

/// The two register tasks preempt each other, and this one both, on all cores. A
/// changed register is a fault.
fn registers(core: usize) {
    meet(core, MEETINGS + 3);
    // Whoever goes on in the second round was preempted, and resumed, after the first.
    for _ in 0..2 {
        let before = loops(core);
        let start = tasks::ticks();
        loop {
            tasks::sleep(1);
            let (a, b) = loops(core);
            if tasks::ticks().wrapping_sub(start) >= SWITCH_TEST_TICKS && a != before.0 && b != before.1 {
                break;
            }
        }
    }
}
