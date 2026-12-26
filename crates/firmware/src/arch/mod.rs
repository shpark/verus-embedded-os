//! CPU architecture layer. Each port provides the same items:
//!
//! - `Frame`: a saved context, opaque to the rest of the firmware
//! - `unsafe fn init_frame(stack_top, entry) -> *mut Frame`: a new task's context
//! - `unsafe fn start(first) -> !`: install the trap vector, start the tick, run `first`
//! - `fn syscall(number, arg)`: enter the kernel from a task
//! - `fn wait_for_interrupt()`: used by the idle task
//! - `selftest::{task_a, task_b, loops}`: register-integrity tasks
//!
//! A port must run each kernel entry to completion with every kernel-entering
//! interrupt masked, save the complete context of the interrupted task, and
//! call `tasks::kernel_entry` exactly once per entry, resuming what it returns.

#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
mod riscv;
#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
pub use riscv::*;
