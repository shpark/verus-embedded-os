//! QEMU `virt` for RV32 and RV64: NS16550A UART, CLINT timer, test finisher.
const UART_THR: *mut u8 = 0x1000_0000 as *mut u8;
const UART_LSR: *const u8 = 0x1000_0005 as *const u8;
const LSR_THR_EMPTY: u8 = 1 << 5;
const FINISHER: *mut u32 = 0x10_0000 as *mut u32;

/// QEMU needs no UART setup.
pub fn init() {}

pub fn putc(b: u8) {
    // SAFETY: fixed, always-mapped UART registers.
    unsafe {
        while UART_LSR.read_volatile() & LSR_THR_EMPTY == 0 {}
        UART_THR.write_volatile(b);
    }
}

/// End emulation with an exit code.
pub fn exit(code: u16) -> ! {
    let v = if code == 0 { 0x5555 } else { ((code as u32) << 16) | 0x3333 };
    // SAFETY: fixed, always-mapped finisher register.
    unsafe { FINISHER.write_volatile(v) };
    loop {
        core::hint::spin_loop();
    }
}

pub mod timer {
    //! CLINT machine timer. Accessed as 32-bit halves, which work on RV32 and RV64.
    const MTIMECMP: *mut u32 = 0x0200_4000 as *mut u32;
    const MTIME: *const u32 = 0x0200_BFF8 as *const u32;
    const CLOCK_HZ: u64 = 10_000_000;
    const CYCLES_PER_TICK: u64 = CLOCK_HZ / crate::board::TICK_HZ;

    unsafe fn now() -> u64 {
        loop {
            let hi = MTIME.add(1).read_volatile();
            let lo = MTIME.read_volatile();
            if MTIME.add(1).read_volatile() == hi {
                return (hi as u64) << 32 | lo as u64;
            }
        }
    }

    unsafe fn set_deadline(t: u64) {
        // High word to max first, so no intermediate value is in the past.
        MTIMECMP.add(1).write_volatile(u32::MAX);
        MTIMECMP.write_volatile(t as u32);
        MTIMECMP.add(1).write_volatile((t >> 32) as u32);
    }

    /// # Safety
    /// Call once, with interrupts off.
    pub unsafe fn start() {
        set_deadline(now() + CYCLES_PER_TICK);
    }

    /// Step from the previous deadline, not from now, so ticks do not drift.
    /// If the host stalled us, the missed ticks are delivered back to back.
    ///
    /// # Safety
    /// Call only from the timer interrupt.
    pub unsafe fn ack() -> bool {
        let lo = MTIMECMP.read_volatile() as u64;
        let hi = MTIMECMP.add(1).read_volatile() as u64;
        set_deadline((hi << 32 | lo) + CYCLES_PER_TICK);
        true
    }
}
