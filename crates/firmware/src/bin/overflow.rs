//! M5: a stack overflow must be reported, not ignored.
#![no_std]
#![no_main]

use firmware::{board, println, tasks};

firmware::app!(tasks: [(1, victim), (2, overflow)]);

extern "C" fn victim() -> ! {
    println!("overflow: went unnoticed");
    board::exit(0)
}

#[inline(never)]
fn recurse(depth: usize) -> usize {
    let mut pad = [depth; 32];
    core::hint::black_box(&mut pad);
    if depth == 0 {
        return pad[0];
    }
    recurse(depth - 1) + core::hint::black_box(&pad)[1]
}

extern "C" fn overflow() -> ! {
    println!("overflow: start");
    // About 1.5 stacks deep: past the end, but within the stacks of tasks 1 and 0.
    core::hint::black_box(recurse(4096 * 3 / 2 / (36 * size_of::<usize>())));
    tasks::sleep(5);
    println!("overflow: went unnoticed");
    board::exit(0)
}
