//! On Armv8-M, a task goes to Non-secure state, where other protection applies.
//! Chips have Non-secure code in their boot ROM. Here some memory stands for it.
//! Elsewhere, the task just stops.
#![no_std]
#![no_main]

use firmware::{println, tasks};

firmware::app!(tasks: [(1, observer), (3, fugitive), (2, bystander)], setup: setup);

/// Memory that the kernel does not use: on the machine of QEMU external memory, on the
/// Pico 2 the last bank of its RAM.
#[cfg(target_arch = "arm")]
const ROM: usize = if cfg!(board = "pico2") { 0x2008_1000 } else { 0x8000_0000 };

fn setup() {
    #[cfg(target_arch = "arm")]
    // SAFETY: nothing else uses this memory or the security attribution unit.
    unsafe {
        const SAU_CTRL: *mut u32 = 0xE000_EDD0 as *mut u32;
        const SAU_RNR: *mut u32 = 0xE000_EDD8 as *mut u32;
        const SAU_RBAR: *mut u32 = 0xE000_EDDC as *mut u32;
        const SAU_RLAR: *mut u32 = 0xE000_EDE0 as *mut u32;
        // cpsid i; b .
        (ROM as *mut u32).write_volatile(0xe7fe_b672);
        SAU_RNR.write_volatile(0);
        SAU_RBAR.write_volatile(ROM as u32);
        SAU_RLAR.write_volatile(ROM as u32 + 0xfe0 | 1);
        SAU_CTRL.write_volatile(1);
        core::arch::asm!("dsb", "isb");
    }
}

extern "C" fn fugitive() -> ! {
    tasks::sleep(20);
    #[cfg(target_arch = "arm")]
    // SAFETY: none. The kernel must stop this.
    unsafe {
        core::arch::asm!(".inst.n 0x4704", in("r0") ROM) // bxns r0
    };
    #[cfg(target_arch = "arm")]
    println!("non-secure: CAME BACK");
    tasks::stop()
}

extern "C" fn bystander() -> ! {
    for _ in 0..40 {
        tasks::sleep(1);
    }
    println!("non-secure: bystander goes on");
    tasks::stop()
}

extern "C" fn observer() -> ! {
    println!("non-secure: start");
    for _ in 0..60 {
        tasks::sleep(1);
    }
    println!("non-secure: pass");
    tasks::shutdown(0)
}
