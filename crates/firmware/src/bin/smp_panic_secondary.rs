//! The kernel of core 2 panics, because its application names a semaphore that does not exist.
//! That ends the whole system, although the other cores go on until then.
#![no_std]
#![no_main]

use firmware::println;

firmware::app!(
    tasks: [(1, noise)],
    cores: [{ tasks: [(1, noise)] }, { tasks: [], semaphores: [(99, 1)] }],
);

extern "C" fn noise() -> ! {
    loop {
        println!("noise");
    }
}
