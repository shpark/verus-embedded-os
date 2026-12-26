//! Trusted hardware layer and task API. This crate is not verified: see docs/TRUSTED.md.
//!
//! An application is a binary that lists its tasks with [`app!`].
#![no_std]

pub mod arch;
pub mod board;
pub mod console;
#[cfg_attr(not(any(board = "esp32c6", feature = "pico2-flash")), allow(dead_code))]
mod crash;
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
    /// Prepares devices. Runs once, privileged, before the first task.
    pub setup: Option<fn()>,
}

/// Define the application: its tasks, the initial units of its semaphores, and
/// its interrupt handlers with a function to set up their devices.
#[macro_export]
macro_rules! app {
    (tasks: [$($task:expr),* $(,)?] $(, semaphores: [$($sem:expr),* $(,)?])?
     $(, interrupts: [$($irq:expr),* $(,)?])?
     $(, setup: $setup:expr)? $(,)?) => {
        #[no_mangle]
        static APP: $crate::App = $crate::App {
            tasks: &[$($task),*],
            semaphores: &[$($($sem),*)?],
            interrupts: &[$($($irq),*)?],
            setup: $crate::first!($(Some($setup),)? None),
        };
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! first {
    ($first:expr $(, $rest:expr)*) => {
        $first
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
    if !console::in_kernel() {
        // A bug in a task is like a fault: it ends that task only.
        println!("PANIC: {info}");
        tasks::stop()
    }
    arch::mask_interrupts();
    println!("PANIC in the kernel: {info}");
    board::crash(1)
}
