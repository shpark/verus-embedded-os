//! QEMU `virt` for arm64: PL011 UART, GICv2, EL1 physical timer.
#[path = "semihosting.rs"]
mod semihosting;
pub use semihosting::exit;

const UART_DR: *mut u32 = 0x0900_0000 as *mut u32;
const UART_FR: *const u32 = 0x0900_0018 as *const u32;
const FR_TXFF: u32 = 1 << 5;

/// QEMU needs no UART setup.
pub fn init() {}

pub fn putc(b: u8) {
    // SAFETY: fixed, always-mapped UART registers.
    unsafe {
        while UART_FR.read_volatile() & FR_TXFF != 0 {}
        UART_DR.write_volatile(b as u32);
    }
}

pub mod timer {
    use core::arch::asm;

    const GICD_CTLR: *mut u32 = 0x0800_0000 as *mut u32;
    const GICD_ISENABLER0: *mut u32 = 0x0800_0100 as *mut u32;
    const GICC_CTLR: *mut u32 = 0x0801_0000 as *mut u32;
    const GICC_PMR: *mut u32 = 0x0801_0004 as *mut u32;
    const GICC_IAR: *const u32 = 0x0801_000C as *const u32;
    const GICC_EOIR: *mut u32 = 0x0801_0010 as *mut u32;
    /// The EL1 physical timer is PPI 14.
    const TIMER_IRQ: u32 = 16 + 14;

    fn cycles_per_tick() -> u64 {
        let hz: u64;
        // SAFETY: only reads the counter frequency.
        unsafe { asm!("mrs {}, cntfrq_el0", out(reg) hz) };
        hz / crate::board::TICK_HZ
    }

    /// # Safety
    /// Call once, with interrupts off.
    pub unsafe fn start() {
        GICC_PMR.write_volatile(0xff);
        GICC_CTLR.write_volatile(1);
        GICD_ISENABLER0.write_volatile(1 << TIMER_IRQ);
        GICD_CTLR.write_volatile(1);
        let now: u64;
        asm!("isb", "mrs {}, cntpct_el0", out(reg) now);
        asm!("msr cntp_cval_el0, {}", "msr cntp_ctl_el0, {}", "isb",
            in(reg) now + cycles_per_tick(), in(reg) 1u64);
    }

    /// Step from the previous deadline, not from now, so ticks do not drift.
    /// If the host stalled us, the missed ticks are delivered back to back.
    ///
    /// # Safety
    /// Call only from the interrupt handler.
    pub unsafe fn ack() -> bool {
        let iar = GICC_IAR.read_volatile();
        match iar & 0x3ff {
            TIMER_IRQ => {}
            1020.. => return false, // spurious: nothing to end
            irq => panic!("unexpected interrupt {irq}"),
        }
        let deadline: u64;
        asm!("mrs {}, cntp_cval_el0", out(reg) deadline);
        asm!("msr cntp_cval_el0, {}", "isb", in(reg) deadline + cycles_per_tick());
        GICC_EOIR.write_volatile(iar);
        true
    }
}
