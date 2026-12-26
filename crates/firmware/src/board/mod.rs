//! Board layer. Each board provides `init`, `putc`, `exit`, and the modules
//!
//! - `timer::{start, ack}`: the tick. `ack` ends a timer interrupt and schedules the
//!   next, or returns false if no tick was due.
//! - `irq::enable(line)`: let a device interrupt the core. Lines are numbered as
//!   the interrupt controller does. Where software must claim and complete
//!   interrupts, `irq` also has `claim` and `complete`, for the architecture layer.
//! - `uart::{RX_IRQ, listen, read}`: receive from the console by interrupt.
//!
//! `init` prepares the console for output. `putc` returns false, without effect,
//! while there is no room. All of this is for the kernel: tasks cannot reach devices.

/// Timer ticks per second.
pub const TICK_HZ: u64 = 1000;

#[cfg_attr(any(target_arch = "riscv32", target_arch = "riscv64"), path = "qemu_virt_riscv.rs")]
#[cfg_attr(target_arch = "aarch64", path = "qemu_virt_arm64.rs")]
#[cfg_attr(target_arch = "arm", path = "qemu_mps2_an505.rs")]
mod machine;
pub use machine::*;
