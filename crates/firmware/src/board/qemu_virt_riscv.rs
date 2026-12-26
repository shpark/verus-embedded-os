//! QEMU `virt` for RV32 and RV64: NS16550A UART, PLIC, CLINT timer, test finisher.
const UART_THR: *mut u8 = 0x1000_0000 as *mut u8;
const UART_LSR: *const u8 = 0x1000_0005 as *const u8;
const LSR_THR_EMPTY: u8 = 1 << 5;
const FINISHER: *mut u32 = 0x10_0000 as *mut u32;

/// QEMU needs no UART setup.
pub fn init() {}

pub fn putc(b: u8) -> bool {
    // SAFETY: fixed, always-mapped UART registers.
    unsafe {
        let room = UART_LSR.read_volatile() & LSR_THR_EMPTY != 0;
        if room {
            UART_THR.write_volatile(b);
        }
        room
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

/// After a fault while reporting a fault.
#[no_mangle]
extern "C" fn board_abort() -> ! {
    exit(2)
}

pub const DEVICE: usize = 0x1000_0000; // UART
pub const FAULT_ADDRESS: bool = true;

pub mod pmp {
    pub const READ_WRITE_EXECUTE: [u8; 3] = [1, 2, 4];
    pub const DENY_REST: bool = true;
}

/// Receiving on the console UART, by interrupt.
pub mod uart {
    const RBR: *const u8 = 0x1000_0000 as *const u8;
    const IER: *mut u8 = 0x1000_0001 as *mut u8;
    const LSR: *const u8 = 0x1000_0005 as *const u8;
    const IER_RECEIVED: u8 = 1;
    const LSR_DATA_READY: u8 = 1;
    pub const RX_IRQ: usize = 10;

    /// Interrupt on `RX_IRQ` while there is a byte to `read`.
    pub fn listen() {
        // SAFETY: fixed, always-mapped UART registers.
        unsafe { IER.write_volatile(IER_RECEIVED) };
    }

    pub fn read() -> Option<u8> {
        // SAFETY: as above.
        unsafe { (LSR.read_volatile() & LSR_DATA_READY != 0).then(|| RBR.read_volatile()) }
    }
}

pub mod irq {
    //! PLIC, context 0: hart 0 in M-mode.
    const PRIORITY: *mut u32 = 0x0C00_0000 as *mut u32;
    const ENABLE: *mut u32 = 0x0C00_2000 as *mut u32;
    const THRESHOLD: *mut u32 = 0x0C20_0000 as *mut u32;
    const CLAIM: *mut u32 = 0x0C20_0004 as *mut u32;

    /// # Safety
    /// Call only before the first task runs, with interrupts off.
    pub unsafe fn enable(line: usize) {
        assert!((1..=95).contains(&line), "no interrupt line {line}");
        PRIORITY.add(line).write_volatile(1);
        let enable = ENABLE.add(line / 32);
        enable.write_volatile(enable.read_volatile() | 1 << (line % 32));
        THRESHOLD.write_volatile(0);
        core::arch::asm!("csrs mie, {}", in(reg) 1 << 11);
    }

    /// The pending interrupt to handle, if there is one. Then call `complete`.
    ///
    /// # Safety
    /// Call only from the interrupt handler.
    pub unsafe fn claim(cause: usize) -> Option<usize> {
        if cause == 7 {
            return Some(super::timer::IRQ);
        }
        match CLAIM.read_volatile() {
            0 => None,
            line => Some(line as usize),
        }
    }

    /// # Safety
    /// `line` must come from `claim`, and its device must have been served.
    pub unsafe fn complete(line: usize) {
        if line != super::timer::IRQ {
            CLAIM.write_volatile(line as u32);
        }
    }
}

pub mod timer {
    //! CLINT machine timer. Accessed as 32-bit halves, which work on RV32 and RV64.
    const MTIMECMP: *mut u32 = 0x0200_4000 as *mut u32;
    const MTIME: *const u32 = 0x0200_BFF8 as *const u32;
    /// Not a line of the PLIC.
    pub const IRQ: usize = 0;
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
        core::arch::asm!("csrs mie, {}", in(reg) 1 << 7);
    }

    /// Step from the previous deadline, not from now, so ticks do not drift.
    /// If the host stalled us, the missed ticks are delivered back to back.
    ///
    /// # Safety
    /// Call only from the timer interrupt.
    pub unsafe fn ack() -> bool {
        let lo = MTIMECMP.read_volatile() as u64;
        let hi = MTIMECMP.add(1).read_volatile() as u64;
        let deadline = hi << 32 | lo;
        // The interrupt may stay pending for a moment after the deadline has moved.
        if now() < deadline {
            return false;
        }
        set_deadline(deadline + CYCLES_PER_TICK);
        true
    }
}
