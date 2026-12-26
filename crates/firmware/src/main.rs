//! Trusted hardware layer and boot image. Everything here is unverified: see docs/TRUSTED.md.
#![no_std]
#![no_main]

mod arch;
mod board;
mod console;
mod demo;
mod tasks;

use kernel_core::types::{MAX_TASKS, NUM_PRIORITIES};

/// Entered from the architecture's boot code: interrupts off, `.bss` zeroed.
#[no_mangle]
extern "C" fn kmain() -> ! {
    board::init();
    println!("verus-kernel: boot ok (tasks={MAX_TASKS}, priorities={NUM_PRIORITIES})");
    // SAFETY: boot code, called once with interrupts off.
    unsafe { tasks::run(demo::TASKS) }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    arch::mask_interrupts();
    println!("PANIC: {info}");
    board::exit(1)
}
