//! Register-integrity tasks, used to test the context switch.
//!
//! Each port defines `reg_task_a` and `reg_task_b` in assembly. Each keeps a
//! distinct constant (`SEEDS[i]` + register number) in every register,
//! re-checks them forever while it is preempted, and counts its loops in
//! `REG_LOOPS_A` or `REG_LOOPS_B`. A corrupted register executes an
//! instruction that traps, which is reported as a panic.
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

// On 64-bit targets the upper halves are distinct too, so a 32-bit save is caught.
#[cfg(target_pointer_width = "32")]
pub const SEEDS: [usize; 2] = [0x5a5a_1000, 0x35a5_2000];
#[cfg(target_pointer_width = "64")]
pub const SEEDS: [usize; 2] = [0x5a5a_1000_1111_1000, 0x35a5_2000_2222_2000];

#[no_mangle]
static REG_LOOPS_A: AtomicU32 = AtomicU32::new(0);
#[no_mangle]
static REG_LOOPS_B: AtomicU32 = AtomicU32::new(0);

extern "C" {
    fn reg_task_a() -> !;
    fn reg_task_b() -> !;
}

pub extern "C" fn task_a() -> ! {
    // SAFETY: runs forever on this task's own stack.
    unsafe { reg_task_a() }
}

pub extern "C" fn task_b() -> ! {
    // SAFETY: as above.
    unsafe { reg_task_b() }
}

/// Completed check loops of each task.
pub fn loops() -> (u32, u32) {
    (REG_LOOPS_A.load(Relaxed), REG_LOOPS_B.load(Relaxed))
}
