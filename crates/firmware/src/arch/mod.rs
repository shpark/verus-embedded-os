//! CPU architecture layer. Each port provides the same items:
//!
//! - `Frame`: a saved context, opaque to the rest of the firmware
//! - `unsafe fn init_frame(stack_bottom, stack_top, entry) -> *mut Frame`: a new task's context
//! - `unsafe fn start(first) -> !`: install the trap vector, start the tick, run `first`
//! - `fn syscall(number, args) -> [usize; 2]`: enter the kernel from a task
//! - `unsafe fn set_result(frame, result)`: what `syscall` returns in that task
//! - `fn wait_for_interrupt()`: used by the idle task
//! - `fn mask_interrupts()`: used when panicking
//! - `fn masked(f)`: run `f` with interrupts masked, then restore the previous mask
//! - boot code that masks interrupts, sets up memory, and calls `kmain`
//! - `reg_task_a`, `reg_task_b`: see `selftest`
//!
//! A port must run each kernel entry to completion with every kernel-entering
//! interrupt masked, save the complete context of the interrupted task, clear
//! any exclusive reservation that the CPU keeps for load-linked instructions, and
//! call `tasks::kernel_entry` exactly once per tick, device interrupt or system
//! call, resuming what it returns. It completes a device interrupt after that call. A fault inside the kernel must be reported without
//! re-entering it.

pub mod selftest;

#[cfg_attr(any(target_arch = "riscv32", target_arch = "riscv64"), path = "riscv/mod.rs")]
#[cfg_attr(target_arch = "aarch64", path = "arm64/mod.rs")]
#[cfg_attr(target_arch = "arm", path = "armv8m/mod.rs")]
mod port;
pub use port::*;
