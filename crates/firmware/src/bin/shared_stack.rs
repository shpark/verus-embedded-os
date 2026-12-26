//! A task moves its stack into memory that all tasks share, where another task
//! scribbles over it. That must not harm the kernel or other tasks.
#![no_std]
#![no_main]

use core::arch::asm;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use firmware::{println, tasks};

const WORDS: usize = 512; // enough for `hijacked` to print
#[repr(align(16))]
struct Shared([AtomicUsize; WORDS]);
static SHARED: Shared = Shared([const { AtomicUsize::new(0) }; WORDS]);

firmware::app!(tasks: [(2, sleeper), (1, scribbler), (3, observer)]);

/// Sleeps for one tick, over and over: system call 1.
extern "C" fn sleeper() -> ! {
    // SAFETY: none. This must do no harm to others.
    unsafe {
        let top = SHARED.0.as_ptr().add(WORDS);
        #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
        asm!("mv sp, {}", "2: li a7, 1", "li a0, 1", "ecall", "j 2b", in(reg) top, options(noreturn));
        #[cfg(target_arch = "aarch64")]
        asm!("mov sp, {}", "2: mov x8, #1", "mov x0, #1", "svc #0", "b 2b", in(reg) top, options(noreturn));
        #[cfg(target_arch = "arm")]
        asm!("mov sp, {}", "2: movs r3, #1", "movs r0, #1", "svc #0", "b 2b", in(reg) top, options(noreturn));
    }
}

/// On Armv8-M the hardware saves registers on the stack. If the kernel accepted
/// that stack, this would make `sleeper` go on in `hijacked`.
extern "C" fn scribbler() -> ! {
    const XPSR_THUMB: usize = 1 << 24;
    loop {
        SHARED.0[..WORDS - 1].iter().for_each(|word| word.store(hijacked as *const () as usize, Relaxed));
        SHARED.0[WORDS - 1].store(XPSR_THUMB, Relaxed);
    }
}

extern "C" fn hijacked() -> ! {
    println!("shared-stack: HIJACKED");
    tasks::shutdown(1)
}

extern "C" fn observer() -> ! {
    println!("shared-stack: start");
    for _ in 0..20 {
        tasks::sleep(1);
    }
    println!("shared-stack: others go on");
    tasks::shutdown(0)
}
