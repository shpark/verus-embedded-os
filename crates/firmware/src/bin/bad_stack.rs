//! A task with a wild stack pointer must not disturb the kernel or other tasks.
#![no_std]
#![no_main]

use core::arch::asm;
use firmware::{println, tasks};

firmware::app!(tasks: [(1, spin), (1, bystander), (2, call), (3, observer)]);

macro_rules! with_wild_stack {
    ($($then:literal),*) => {
        // SAFETY: none. This must do no harm to others.
        unsafe {
            #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
            asm!("li sp, 256", $($then,)* "1: j 1b", options(noreturn));
            #[cfg(target_arch = "aarch64")]
            asm!("mov x0, #256", "mov sp, x0", $($then,)* "1: b 1b", options(noreturn));
            #[cfg(target_arch = "arm")]
            asm!("ldr r0, =0x50000000", "mov sp, r0", $($then,)* "1: b 1b", options(noreturn));
        }
    };
}

/// Ticks interrupt this task.
extern "C" fn spin() -> ! {
    with_wild_stack!()
}

/// This task sleeps for one tick, over and over: system call 1.
extern "C" fn call() -> ! {
    #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
    with_wild_stack!("2: li a7, 1", "li a0, 1", "ecall", "j 2b");
    #[cfg(target_arch = "aarch64")]
    with_wild_stack!("2: mov x8, #1", "mov x0, #1", "svc #0", "b 2b");
    // The hardware cannot stack a frame for this one, so the task is stopped
    // instead. The call must not come from the next task, `bystander`.
    #[cfg(target_arch = "arm")]
    {
        tasks::sleep(5);
        with_wild_stack!("svc #0");
    }
}

/// Its registers hold a system call that would shut the system down with status
/// 7, but it never makes that call.
extern "C" fn bystander() -> ! {
    // SAFETY: loops forever.
    unsafe {
        #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
        asm!("1: j 1b", in("a7") 11, in("a0") 7, options(noreturn));
        #[cfg(target_arch = "aarch64")]
        asm!("1: b 1b", in("x8") 11, in("x0") 7, options(noreturn));
        #[cfg(target_arch = "arm")]
        asm!("1: b 1b", in("r3") 11, in("r0") 7, options(noreturn));
    }
}

extern "C" fn observer() -> ! {
    println!("bad-stack: start");
    for _ in 0..20 {
        tasks::sleep(1);
    }
    println!("bad-stack: others go on");
    tasks::shutdown(0)
}
