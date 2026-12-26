//! Trusted hardware layer and task API. Everything here is unverified: see docs/TRUSTED.md.
//!
//! An application is a binary that lists its tasks with [`app!`].
#![no_std]

pub mod arch;
pub mod board;
pub mod console;
pub mod sync;
pub mod tasks;

use kernel_core::types::{MAX_TASKS, NUM_PRIORITIES};

/// What to run. Defined by [`app!`].
pub struct App {
    /// (priority, entry point)
    pub tasks: &'static [(usize, tasks::Entry)],
    /// (semaphore index, initial units)
    pub semaphores: &'static [(usize, u32)],
    /// (interrupt line, handler), at most one per line
    pub interrupts: &'static [(usize, tasks::Handler)],
}

/// Define the application: its tasks, the initial units of its semaphores, and
/// its interrupt handlers.
#[macro_export]
macro_rules! app {
    (tasks: [$($task:expr),* $(,)?] $(, semaphores: [$($sem:expr),* $(,)?])?
     $(, interrupts: [$($irq:expr),* $(,)?])? $(,)?) => {
        #[no_mangle]
        static APP: $crate::App = $crate::App {
            tasks: &[$($task),*],
            semaphores: &[$($($sem),*)?],
            interrupts: &[$($($irq),*)?],
        };
    };
}

extern "Rust" {
    static APP: App;
}

/// Entered from the architecture's boot code: interrupts off, `.bss` zeroed.
#[no_mangle]
extern "C" fn kmain() -> ! {
    board::init();
    println!("verus-kernel: boot ok (tasks={MAX_TASKS}, priorities={NUM_PRIORITIES})");
    // SAFETY: `app!` defines APP with this type. This is boot code, called once
    // with interrupts off.
    unsafe { tasks::run(&APP) }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    arch::mask_interrupts();
    println!("PANIC: {info}");
    board::exit(1)
}
