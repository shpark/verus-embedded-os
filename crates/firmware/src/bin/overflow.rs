//! M5: a stack overflow must stop the task before it reaches another stack.
#![no_std]
#![no_main]

use firmware::{println, tasks};

firmware::app!(tasks: [(1, victim), (2, overflow)]);

extern "C" fn victim() -> ! {
    let mine = core::hint::black_box([0x5ec_4e7u32; 64]);
    tasks::sleep(3);
    assert!(mine.iter().all(|&word| core::hint::black_box(word) == 0x5ec_4e7), "stack changed");
    println!("overflow: victim is fine");
    tasks::shutdown(0)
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
    tasks::sleep(1); // until the victim uses its stack
    println!("overflow: start");
    // About 1.5 stacks deep: past the end, but within the stacks of tasks 1 and 0.
    core::hint::black_box(recurse(4096 * 3 / 2 / (36 * size_of::<usize>())));
    println!("overflow: went unnoticed");
    tasks::shutdown(0)
}
