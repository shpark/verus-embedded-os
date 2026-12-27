//! An interrupt handler that overflows the stack of the kernel. On Armv8-M the CPU must notice,
//! before it damages the variables of the kernel below. Expects a byte on the console.
#![no_std]
#![no_main]

use core::hint::black_box;
use firmware::board::uart;
use firmware::tasks::Interrupt;
use firmware::{println, tasks};

firmware::app!(
    tasks: [(1, wait)],
    interrupts: [(uart::RX_IRQ, receive)],
    setup: uart::listen,
);

fn receive(_: &mut Interrupt) {
    println!("kernel-overflow: used {} bytes", overflow(1));
}

/// Would use far more than the stack has, but ends, should nothing stop it.
#[inline(never)]
fn overflow(depth: usize) -> usize {
    let frame = black_box([depth; 64]);
    if depth == 100 {
        return size_of_val(&frame);
    }
    overflow(depth + 1) + size_of_val(black_box(&frame))
}

extern "C" fn wait() -> ! {
    println!("kernel-overflow: ready");
    tasks::sleep(1000);
    println!("kernel-overflow: FAIL");
    tasks::shutdown(3)
}
