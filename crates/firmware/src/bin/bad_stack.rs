//! A task whose stack pointer is wild must be reported, not hang the system.
#![no_std]
#![no_main]

use core::arch::asm;
use firmware::println;

firmware::app!(tasks: [(1, task)]);

extern "C" fn task() -> ! {
    println!("bad-stack: start");
    // SAFETY: none. The next kernel entry must stop the system.
    unsafe {
        #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
        asm!("li sp, 256", "1: j 1b", options(noreturn));
        #[cfg(target_arch = "aarch64")]
        asm!("mov x0, #256", "mov sp, x0", "1: b 1b", options(noreturn));
        #[cfg(target_arch = "arm")]
        asm!("movs r0, #0", "mov sp, r0", "1: b 1b", options(noreturn));
    }
}
