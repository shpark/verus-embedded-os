//! The kernel of core 0 panics while tasks on the other cores print without pause.
//! Its message comes out whole, and is the last thing on the console.
#![no_std]
#![no_main]

use core::fmt;
use core::sync::atomic::{AtomicU32, Ordering::*};
use firmware::println;

/// Lines printed by each of the other cores.
static LINES: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];

firmware::app!(
    tasks: [],
    setup: fail,
    cores: [{ tasks: [(1, noise::<0>)] }, { tasks: [(1, noise::<1>)] }, { tasks: [(1, noise::<2>)] }],
);

/// Runs in the kernel, on core 0.
fn fail() {
    while LINES.iter().any(|lines| lines.load(Relaxed) < 10) {
        core::hint::spin_loop();
    }
    panic!("this message {Pause}must not be mixed with the output of other cores");
}

/// Prints nothing, for long enough that other cores would print if they could.
struct Pause;

impl fmt::Display for Pause {
    fn fmt(&self, _: &mut fmt::Formatter) -> fmt::Result {
        (0..1_000_000).for_each(|_| core::hint::spin_loop());
        Ok(())
    }
}

extern "C" fn noise<const N: usize>() -> ! {
    loop {
        println!("noise");
        LINES[N].fetch_add(1, Relaxed);
    }
}
