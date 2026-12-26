//! QEMU `virt` for arm64: PL011 UART, GICv2, EL1 physical timer.
#[path = "semihosting.rs"]
mod semihosting;
pub use semihosting::exit;

const UART_DR: *mut u32 = 0x0900_0000 as *mut u32;
const UART_FR: *const u32 = 0x0900_0018 as *const u32;
const FR_TXFF: u32 = 1 << 5;

pub const DEVICE: usize = 0x0900_0000; // UART

/// QEMU needs no UART setup.
pub fn init() {}

pub fn putc(b: u8) -> bool {
    // SAFETY: fixed, always-mapped UART registers.
    unsafe {
        let room = UART_FR.read_volatile() & FR_TXFF == 0;
        if room {
            UART_DR.write_volatile(b as u32);
        }
        room
    }
}

/// Receiving on the console UART, by interrupt.
pub mod uart {
    const DR: *const u32 = 0x0900_0000 as *const u32;
    const FR: *const u32 = 0x0900_0018 as *const u32;
    const LCR_H: *mut u32 = 0x0900_002C as *mut u32;
    const CR: *mut u32 = 0x0900_0030 as *mut u32;
    const IMSC: *mut u32 = 0x0900_0038 as *mut u32;
    const FR_RXFE: u32 = 1 << 4;
    /// 8 bits, no parity. Without the FIFO, every byte interrupts at once.
    const LCR_H_8N1_NO_FIFO: u32 = 0b11 << 5;
    const CR_UARTEN_TXE_RXE: u32 = 1 | 1 << 8 | 1 << 9;
    const IMSC_RXIM: u32 = 1 << 4;
    /// SPI 1.
    pub const RX_IRQ: usize = 32 + 1;

    /// Interrupt on `RX_IRQ` while there is a byte to `read`.
    pub fn listen() {
        // SAFETY: fixed, always-mapped UART registers.
        unsafe {
            LCR_H.write_volatile(LCR_H_8N1_NO_FIFO);
            CR.write_volatile(CR_UARTEN_TXE_RXE);
            IMSC.write_volatile(IMSC_RXIM);
        }
    }

    pub fn read() -> Option<u8> {
        // SAFETY: as above.
        unsafe { (FR.read_volatile() & FR_RXFE == 0).then(|| DR.read_volatile() as u8) }
    }
}

pub mod irq {
    //! GICv2. Lines are interrupt IDs, so SPI `n` is line `32 + n`.
    const GICD_CTLR: *mut u32 = 0x0800_0000 as *mut u32;
    const GICD_ISENABLER: *mut u32 = 0x0800_0100 as *mut u32;
    const GICD_ITARGETSR: *mut u8 = 0x0800_0800 as *mut u8;
    const GICC_CTLR: *mut u32 = 0x0801_0000 as *mut u32;
    const GICC_PMR: *mut u32 = 0x0801_0004 as *mut u32;
    const GICC_IAR: *const u32 = 0x0801_000C as *const u32;
    const GICC_EOIR: *mut u32 = 0x0801_0010 as *mut u32;

    /// # Safety
    /// Call only before the first task runs, with interrupts off.
    pub unsafe fn enable(line: usize) {
        assert!((16..288).contains(&line), "no interrupt line {line}");
        if line >= 32 {
            GICD_ITARGETSR.add(line).write_volatile(1); // CPU 0
        }
        GICD_ISENABLER.add(line / 32).write_volatile(1 << (line % 32));
        GICC_PMR.write_volatile(0xff);
        GICC_CTLR.write_volatile(1);
        GICD_CTLR.write_volatile(1);
    }

    /// The pending interrupt to handle, if there is one. Then call `complete`.
    ///
    /// # Safety
    /// Call only from the interrupt handler.
    pub unsafe fn claim() -> Option<usize> {
        match GICC_IAR.read_volatile() & 0x3ff {
            1020.. => None,
            line => Some(line as usize),
        }
    }

    /// # Safety
    /// `line` must come from `claim`, and its device must have been served.
    pub unsafe fn complete(line: usize) {
        GICC_EOIR.write_volatile(line as u32);
    }
}

pub mod timer {
    use core::arch::asm;

    /// The EL1 physical timer is PPI 14.
    pub const IRQ: usize = 16 + 14;
    /// The deadline has passed.
    const CTL_ISTATUS: u64 = 1 << 2;

    fn cycles_per_tick() -> u64 {
        let hz: u64;
        // SAFETY: only reads the counter frequency.
        unsafe { asm!("mrs {}, cntfrq_el0", out(reg) hz) };
        hz / crate::board::TICK_HZ
    }

    /// # Safety
    /// Call once, with interrupts off.
    pub unsafe fn start() {
        super::irq::enable(IRQ);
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
        // The interrupt may stay pending for a moment after the deadline has moved.
        let control: u64;
        asm!("mrs {}, cntp_ctl_el0", out(reg) control);
        if control & CTL_ISTATUS == 0 {
            return false;
        }
        let deadline: u64;
        asm!("mrs {}, cntp_cval_el0", out(reg) deadline);
        asm!("msr cntp_cval_el0, {}", "isb", in(reg) deadline + cycles_per_tick());
        true
    }
}
