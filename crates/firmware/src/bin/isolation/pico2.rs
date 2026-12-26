//! Ways around the memory protection that only the RP2350 has.
use core::arch::asm;

const BOOT_ROM: usize = 0x100;
const SIO_GPIO_OUT_SET: usize = 0xD000_0018;

pub const ATTACKS: &[(&str, fn())] = &[
    ("read boot ROM", || super::read(BOOT_ROM)),
    // Not subject to the bus filters. Writing 0 changes nothing.
    ("use SIO", || super::write(SIO_GPIO_OUT_SET)),
    #[cfg(target_arch = "arm")]
    ("route interrupts to NMI", || super::write(0xE008_0000)),
    #[cfg(target_arch = "arm")]
    ("use coprocessor 7", coprocessor),
    #[cfg(target_arch = "arm")]
    ("enter boot ROM in Non-secure state", non_secure_rom),
    #[cfg(target_arch = "riscv32")]
    ("read SYSINFO", || super::read(0x4000_0000)),
    #[cfg(target_arch = "riscv32")]
    ("sleep until unblocked", block),
];

/// The boot ROM leaves the redundancy coprocessor open to all code. This only asks
/// for its state. A failed check would raise an NMI that lasts until reset.
#[cfg(target_arch = "arm")]
fn coprocessor() {
    // SAFETY: none. The CPU must stop this.
    unsafe { asm!("mrc p7, #1, {}, c0, c0, #0", out(reg) _) };
}

#[cfg(target_arch = "arm")]
fn non_secure_rom() {
    // SAFETY: none. The CPU or the kernel must stop this.
    unsafe { asm!(".inst.n 0x4704", in("r0") BOOT_ROM) }; // bxns r0
}

/// `h3.block` waits like `wfi`, but for the other core.
#[cfg(target_arch = "riscv32")]
fn block() {
    // SAFETY: none. The CPU must stop this.
    unsafe { asm!("slt x0, x0, x0") };
}
