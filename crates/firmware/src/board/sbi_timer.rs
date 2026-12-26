//! The supervisor timer, set through the SBI (extension TIME). The board that includes
//! this defines the rate of the `time` register (`TIME_HZ`).
use core::arch::asm;

/// Not a line of any interrupt controller.
pub const IRQ: usize = usize::MAX;
const TICKS: u64 = super::TIME_HZ / crate::board::TICK_HZ;

#[link_section = ".bss.kernel"]
static mut DEADLINE: u64 = 0;

fn now() -> u64 {
    let now;
    // SAFETY: only reads the time.
    unsafe { asm!("rdtime {}", out(reg) now) };
    now
}

/// Also withdraws the interrupt, if the deadline is in the future.
unsafe fn set_deadline(deadline: u64) {
    const TIME: usize = 0x5449_4D45;
    const SET_TIMER: usize = 0;
    let error: isize;
    asm!("ecall", in("a7") TIME, in("a6") SET_TIMER, inout("a0") deadline => error, out("a1") _);
    assert!(error == 0, "no timer: SBI error {error}");
    DEADLINE = deadline;
}

/// # Safety
/// Call once, with interrupts off.
pub unsafe fn start() {
    set_deadline(now() + TICKS);
    asm!("csrs sie, {}", in(reg) 1 << 5);
}

/// Step from the previous deadline, not from now, so ticks do not drift.
/// After a stall, such as a long print by the kernel, the missed ticks are delivered back to back.
///
/// # Safety
/// Call only from the timer interrupt.
pub unsafe fn ack() -> bool {
    // The interrupt may stay pending for a moment after the deadline has moved.
    if now() < DEADLINE {
        return false;
    }
    set_deadline(DEADLINE + TICKS);
    true
}
