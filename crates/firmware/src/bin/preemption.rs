//! Preemption demo and boot-time self-test.
//!
//! `low` spins without ever yielding, so `high` can only run again if the
//! timer preempts `low`. When both are done, two register-integrity tasks and
//! a monitor share the lowest priority and test the context switch under
//! round-robin preemption.
#![no_std]
#![no_main]

use firmware::arch::selftest;
use firmware::{println, tasks};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const SLEEP_TICKS: u32 = 5;
const SWITCH_TEST_TICKS: u32 = 200;

firmware::app!(
    tasks: [
    (3, high),
    (2, low),
    (1, selftest::task_a::<0>),
    (1, selftest::task_b::<0>),
    (1, monitor),
    ]
);

static LOW_SPINS: AtomicU32 = AtomicU32::new(0);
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
    // On a stalled host, ticks can pass before low has run at all.
    while LOW_SPINS.load(Relaxed) == 0 {
        tasks::sleep(1);
    }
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
    LOW_SPINS.store(1, Relaxed);
    while HIGH_RUNS.load(Relaxed) == 0 {
        core::hint::spin_loop();
    }
    println!("task:low resume");
    println!("preemption: pass");
    done()
}

extern "C" fn monitor() -> ! {
    selftest::check_encoding();
    let start = tasks::ticks();
    // Wait for progress too: after a host stall, many ticks can arrive at once.
    // A task that never runs shows up as a timeout.
    loop {
        let (a, b) = selftest::loops(0);
        if tasks::ticks().wrapping_sub(start) >= SWITCH_TEST_TICKS && a > 0 && b > 0 {
            break;
        }
        tasks::yield_now();
    }
    println!("verus-kernel: context switch ok");
    tasks::shutdown(0)
}
