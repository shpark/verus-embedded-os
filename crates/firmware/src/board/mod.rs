//! Board layer. Each board provides `putc`, `exit`, and `timer::{start, ack}`.
//!
//! `timer::ack` acknowledges one tick and schedules the next.

/// Timer ticks per second.
pub const TICK_HZ: u64 = 1000;

#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
mod qemu_virt_riscv;
#[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
pub use qemu_virt_riscv::*;
