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
    /// Prepares devices. Runs once, privileged, before the first task of core 0.
    /// The other cores do not wait for it.
    pub setup: Option<fn()>,
    /// What cores 1, 2, ... run. Cores that are not listed stay off.
    pub cores: &'static [CoreApp],
}

/// What a core other than core 0 runs: its own instance of the kernel, with its
/// own tasks, semaphores, mutexes, queues and ticks. Tasks of different cores
/// share only the variables of the application. Device interrupts go to core 0.
pub struct CoreApp {
    /// As in [`App`].
    pub tasks: &'static [(usize, tasks::Entry)],
    pub semaphores: &'static [(usize, u32)],
}

/// Define the application: its tasks, the initial units of its semaphores, and
/// its interrupt handlers with a function to set up their devices. `cores` lists the
/// tasks and semaphores of cores 1, 2, ..., see [`CoreApp`].
#[macro_export]
macro_rules! app {
    (tasks: [$($task:expr),* $(,)?] $(, semaphores: [$($sem:expr),* $(,)?])?
     $(, interrupts: [$($irq:expr),* $(,)?])?
     $(, setup: $setup:expr)?
     $(, cores: [$({
         tasks: [$($core_task:expr),* $(,)?] $(, semaphores: [$($core_sem:expr),* $(,)?])? $(,)?
     }),* $(,)?])? $(,)?) => {
        #[no_mangle]
        static APP: $crate::App = $crate::App {
            tasks: &[$($task),*],
            semaphores: &[$($($sem),*)?],
            interrupts: &[$($($irq),*)?],
            setup: $crate::first!($(Some($setup),)? None),
            cores: &[$($($crate::CoreApp {
                tasks: &[$($core_task),*],
                semaphores: &[$($($core_sem),*)?],
            }),*)?],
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

/// Entered on core 0 from the architecture's boot code: interrupts off, `.bss` zeroed.
#[no_mangle]
extern "C" fn kmain() -> ! {
    board::init();
    println!("verus-kernel: boot ok (tasks={MAX_TASKS}, priorities={NUM_PRIORITIES})");
    let stacks = board::CORES * arch::KERNEL_STACK_SIZE;
    assert!(console::kernel_stacks() == stacks, "__cores is wrong in the linker script");
    // SAFETY: `app!` defines APP with this type. This is boot code, called once
    // with interrupts off. Each core is started once, after `.bss` was zeroed.
    unsafe {
        assert!(APP.cores.len() < board::CORES, "the board has only {} cores", board::CORES);
        for core in 1..=APP.cores.len() {
            arch::start_core(core);
        }
        tasks::run(&APP)
    }
}

/// Entered on each core that `arch::start_core` started: interrupts off, on the
/// core's own kernel stack.
#[no_mangle]
extern "C" fn kmain_secondary() -> ! {
    // SAFETY: as in `kmain`. Core 0 starts only the cores listed.
    unsafe {
        let CoreApp { tasks, semaphores } = APP.cores[arch::core() - 1];
        tasks::run(&App { tasks, semaphores, interrupts: &[], setup: None, cores: &[] })
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    if !console::in_kernel() {
        // A bug in a task is like a fault: it ends that task only.
        println!("PANIC: {info}");
        tasks::stop()
    }
    arch::mask_interrupts();
    console::seize();
    println!("PANIC in the kernel{}: {info}", console::Here);
    board::crash(1)
}
