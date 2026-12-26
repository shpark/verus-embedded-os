//! A task without room on its stack reads memory of the kernel. On Armv8-M that
//! is two faults at once: the read, and saving registers for the first fault. A
//! fault left over must not count against the next task.
#![no_std]
#![no_main]

use core::arch::asm;
use firmware::sync::Semaphore;
use firmware::{println, tasks};

static GO: Semaphore = Semaphore::new(0);

firmware::app!(tasks: [(1, observer), (3, faulty), (2, faulty)]);

extern "C" fn faulty() -> ! {
    extern "C" {
        static __kernel_start: u8;
    }
    let kernel = &raw const __kernel_start;
    GO.take().unwrap();
    // The stack is 4 KiB, and this is in its last page.
    let here = 0u8;
    let nearly_full = (&raw const here as usize & !0xfff) + 16;
    // SAFETY: none. This must do no harm to others.
    unsafe {
        #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
        asm!("mv sp, {}", "lw t0, 0({})", "2: j 2b", in(reg) nearly_full, in(reg) kernel, options(noreturn));
        #[cfg(target_arch = "aarch64")]
        asm!("mov sp, {}", "ldr w9, [{}]", "2: b 2b", in(reg) nearly_full, in(reg) kernel, options(noreturn));
        #[cfg(target_arch = "arm")]
        asm!("mov sp, {}", "ldr r3, [{}]", "2: b 2b", in(reg) nearly_full, in(reg) kernel, options(noreturn));
    }
}

extern "C" fn observer() -> ! {
    println!("two-faults: start");
    // Each time, a more urgent task runs at once and faults. This task is next, so a fault
    // left over would stop it.
    for _ in 0..2 {
        GO.give().unwrap();
    }
    println!("two-faults: others go on");
    tasks::shutdown(0)
}
