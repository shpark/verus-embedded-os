//! M1 demo and boot-time self-test.
//!
//! `low` spins without ever yielding, so `high` can only run again if the
//! timer preempts `low`. When both are done, two register-integrity tasks and
//! a monitor share the lowest priority and test the context switch under
//! round-robin preemption.
use crate::arch::selftest;
use crate::{board, println, tasks};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const SLEEP_TICKS: u32 = 5;
const SWITCH_TEST_TICKS: u32 = 200;

pub const TASKS: &[(usize, tasks::Entry)] = &[
    (3, high),
    (2, low),
    (1, selftest::task_a),
    (1, selftest::task_b),
    (1, monitor),
];

static HIGH_RUNS: AtomicU32 = AtomicU32::new(0);

fn done() -> ! {
    loop {
        tasks::sleep(u32::MAX);
    }
}

extern "C" fn high() -> ! {
    println!("task:high sleep");
    let before = tasks::ticks();
    tasks::sleep(SLEEP_TICKS);
    let slept = tasks::ticks().wrapping_sub(before);
    println!("task:high wake");
    // More is possible: ticks can also land just before and after the sleep.
    assert!(slept >= SLEEP_TICKS, "slept only {slept} of {SLEEP_TICKS} ticks");
    println!("task:high run");
    HIGH_RUNS.store(1, Relaxed);
    done()
}

extern "C" fn low() -> ! {
    println!("task:low start");
    println!("task:low run");
    while HIGH_RUNS.load(Relaxed) == 0 {
        core::hint::spin_loop();
    }
    println!("task:low resume");
    println!("m1: pass");
    done()
}

extern "C" fn monitor() -> ! {
    let start = tasks::ticks();
    while tasks::ticks().wrapping_sub(start) < SWITCH_TEST_TICKS {
        tasks::yield_now();
    }
    let (a, b) = selftest::loops();
    assert!(a > 0 && b > 0, "a task never ran: a={a} b={b}");
    println!("verus-kernel: context switch ok");
    board::exit(0)
}
