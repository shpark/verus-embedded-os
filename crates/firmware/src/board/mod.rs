//! Board layer. Each board provides `init`, `putc`, `led`, `exit`, `crash`, and the modules
//!
//! - `timer::{start, ack}`: the tick. `ack` ends a timer interrupt and schedules the
//!   next, or returns false if no tick was due.
//! - `irq::enable(line)`: let a device interrupt the core. Lines are numbered as
//!   the interrupt controller does. Where software must claim and complete
//!   interrupts, `irq` also has `claim` and `complete`, for the architecture layer.
//! - `uart::{RX_IRQ, listen, read}`: receive from the console by interrupt.
//!
//! - `CORES`: how many cores the kernel may run on. The linker script of the board has the
//!   same number as `__cores`. With more than one, `timer` acts on the executing core,
//!   and `irq` leads device interrupts to core 0. `putc` is called by one core at a time.
//! - `timer::IRQ`: where the tick is claimed like a device interrupt, its line
//! - `pmp::{READ_WRITE_EXECUTE, DENY_REST}` for RISC-V: the permission bits of an
//!   entry, and whether the chip has fixed entries that ours must override
//! - `FAULT_ADDRESS` for RISC-V: whether `mtval` holds the address of a fault
//! - `MSIP` for RISC-V in M-mode: the address of the software interrupt registers, 32 bits for each
//!   core, for `arch::start_core`. Not used, and 0, where `CORES` is 1
//! - `DEVICE`: a device register, which the tests check that tasks cannot reach
//! - `pin::{NUMBER, IRQ, start, set, is_high, connect_input, take_edge}` on boards with the
//!   feature `pin`: a pin that nothing is connected to. It is an output and an input at once,
//!   and interrupts when it rises
//! - `clock::{HZ, IRQ, now, set_alarm, take_alarm, cpu_hz}` with the feature `clock`: a counter of
//!   32 bits that wraps around, and an interrupt when it reaches a value
//! - the symbol `board_abort` for RISC-V and arm64: end after a fault while
//!   reporting a fault
//!
//! `init` prepares clocks, watchdogs and the console. `led(on)` switches the LED, and does
//! nothing on a board without one. Its pin is left alone until the first call, except that
//! the USB console of the Pico 2 shows its state there before. `putc` returns false, without
//! effect, while there is no room. A console that nobody may be reading drops output after a
//! while instead, so that the kernel never waits forever. All of this is for the kernel:
//! tasks cannot reach devices.
//!
//! `exit(code)` ends the program because a task asked for it. `crash(code)` is for a kernel
//! that cannot go on. If the program is in flash, that starts it again, by the rule in
//! `crash.rs`. Otherwise it is the same as `exit`. A board that can do so also has
//! `forget_crashes`, which the kernel calls when it has run for a while.

/// Timer ticks per second.
pub const TICK_HZ: u64 = 1000;

#[cfg_attr(board = "qemu_virt_riscv", path = "qemu_virt_riscv.rs")]
#[cfg_attr(board = "qemu_virt_sbi", path = "qemu_virt_sbi.rs")]
#[cfg_attr(board = "qemu_virt_arm64", path = "qemu_virt_arm64.rs")]
#[cfg_attr(board = "qemu_mps2_an505", path = "qemu_mps2_an505.rs")]
#[cfg_attr(board = "pico2", path = "pico2.rs")]
#[cfg_attr(board = "esp32c6", path = "esp32c6.rs")]
mod machine;
pub use machine::*;

#[cfg(all(feature = "clock", not(any(board = "pico2", board = "esp32c6"))))]
compile_error!("this board has no `clock`");

/// Give a pin time to follow its output, and its input time to notice: far longer than
/// the few cycles that they need.
#[cfg(feature = "pin")]
pub fn settle() {
    for _ in 0..200 {
        core::hint::spin_loop();
    }
}
