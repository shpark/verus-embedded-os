//! M4: priority inheritance through a chain of two mutexes.
//!
//! `low` holds A. `link` holds B and waits for A. `high` waits for B. Then
//! `mid` becomes ready, but must not run before `high` is done: `low` and
//! `link` inherit the priority of `high`. Semaphores fix the order, so the
//! result does not depend on timing.
#![no_std]
#![no_main]

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use firmware::sync::{Mutex, Semaphore};
use firmware::{board, println, tasks};

// SAFETY: distinct indices.
static A: Mutex<u32> = unsafe { Mutex::new(0, 0) };
static B: Mutex<u32> = unsafe { Mutex::new(1, 0) };
static GO_LINK: Semaphore = Semaphore::new(0);
static GO_HIGH: Semaphore = Semaphore::new(1);
static GO_MID: Semaphore = Semaphore::new(2);
static HIGH_DONE: AtomicBool = AtomicBool::new(false);

firmware::app!(tasks: [(4, high), (3, mid), (2, link), (1, low)]);

fn done() -> ! {
    loop {
        tasks::sleep(u32::MAX);
    }
}

extern "C" fn low() -> ! {
    let mut a = A.lock().unwrap();
    println!("mutex: low locked A");
    assert!(A.lock().is_err(), "locked twice");
    GO_LINK.give().unwrap(); // link and high run until both are blocked
    GO_MID.give().unwrap();
    // Leave the timer several chances to schedule mid.
    let start = tasks::ticks();
    while tasks::ticks().wrapping_sub(start) < 5 {
        core::hint::spin_loop();
    }
    *a += 1;
    println!("mutex: low unlocks A");
    drop(a);
    done()
}

extern "C" fn link() -> ! {
    GO_LINK.take().unwrap();
    let mut b = B.lock().unwrap();
    GO_HIGH.give().unwrap(); // high runs until it is blocked
    println!("mutex: link waits for A");
    let a = A.lock().unwrap();
    println!("mutex: link locked A");
    *b = *a + 1;
    drop(a);
    drop(b);
    done()
}

extern "C" fn high() -> ! {
    GO_HIGH.take().unwrap();
    println!("mutex: high waits for B");
    let b = B.lock().unwrap();
    println!("mutex: high locked B");
    assert_eq!(*b, 2);
    drop(b);
    HIGH_DONE.store(true, Relaxed);
    done()
}

extern "C" fn mid() -> ! {
    GO_MID.take().unwrap();
    println!("mutex: mid runs");
    assert!(HIGH_DONE.load(Relaxed), "priority inversion");
    println!("mutex: pass");
    board::exit(0)
}
