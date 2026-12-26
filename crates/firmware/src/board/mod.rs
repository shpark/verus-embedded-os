//! Board layer. Each board provides `init`, `putc`, `exit`, and `timer::{start, ack}`.
//!
//! `init` prepares the console. `timer::ack` acknowledges a timer interrupt,
//! schedules the next tick, and returns false if the interrupt was spurious.

/// Timer ticks per second.
pub const TICK_HZ: u64 = 1000;

#[cfg_attr(any(target_arch = "riscv32", target_arch = "riscv64"), path = "qemu_virt_riscv.rs")]
#[cfg_attr(target_arch = "aarch64", path = "qemu_virt_arm64.rs")]
#[cfg_attr(target_arch = "arm", path = "qemu_mps2_an505.rs")]
mod machine;
pub use machine::*;
