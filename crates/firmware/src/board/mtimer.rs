//! RISC-V machine timer. The board that includes this defines where its registers
//! are (`MTIME` and `MTIMECMP`) and their rate (`MTIME_HZ`). They are accessed as
//! 32-bit halves, which work on RV32 and RV64. If there are several cores, each has
//! its own `MTIMECMP`, one after the other.
const MTIME: *const u32 = super::MTIME as *const u32;
/// Not a line of any interrupt controller.
pub const IRQ: usize = usize::MAX;
const CYCLES_PER_TICK: u64 = super::MTIME_HZ / crate::board::TICK_HZ;

unsafe fn now() -> u64 {
    loop {
        let hi = MTIME.add(1).read_volatile();
        let lo = MTIME.read_volatile();
        if MTIME.add(1).read_volatile() == hi {
            return (hi as u64) << 32 | lo as u64;
        }
    }
}

/// That of the executing core.
fn mtimecmp() -> *mut u32 {
    (super::MTIMECMP as *mut u32).wrapping_add(2 * crate::arch::core())
}

unsafe fn set_deadline(t: u64) {
    let mtimecmp = mtimecmp();
    // High word to max first, so no intermediate value is in the past.
    mtimecmp.add(1).write_volatile(u32::MAX);
    mtimecmp.write_volatile(t as u32);
    mtimecmp.add(1).write_volatile((t >> 32) as u32);
}

/// # Safety
/// Call once on each core, with interrupts off.
pub unsafe fn start() {
    set_deadline(now() + CYCLES_PER_TICK);
    core::arch::asm!("csrs mie, {}", in(reg) 1 << 7);
}

/// Step from the previous deadline, not from now, so ticks do not drift.
/// After a stall, such as a long print by the kernel, the missed ticks are delivered back to back.
///
/// # Safety
/// Call only from the timer interrupt.
pub unsafe fn ack() -> bool {
    let lo = mtimecmp().read_volatile() as u64;
    let hi = mtimecmp().add(1).read_volatile() as u64;
    let deadline = hi << 32 | lo;
    // The interrupt may stay pending for a moment after the deadline has moved.
    if now() < deadline {
        return false;
    }
    set_deadline(deadline + CYCLES_PER_TICK);
    true
}
