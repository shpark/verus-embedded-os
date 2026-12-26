//! Trusted hardware layer and boot image. Everything here is unverified: see docs/TRUSTED.md.
#![no_std]
#![no_main]

mod boot;
mod qemu;
mod selftest;
mod tasks;
mod trap;
mod uart;

use core::fmt::Write;
use kernel_core::types::{MAX_TASKS, NUM_PRIORITIES};

#[no_mangle]
extern "C" fn kmain() -> ! {
    let _ = writeln!(
        uart::Uart,
        "verus-kernel: boot ok (tasks={MAX_TASKS}, priorities={NUM_PRIORITIES})"
    );
    // SAFETY: boot code, called once with interrupts off.
    unsafe { selftest::run() }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let _ = writeln!(uart::Uart, "PANIC: {info}");
    qemu::exit(1)
}
