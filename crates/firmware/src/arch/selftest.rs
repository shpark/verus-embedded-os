//! Tests of the context switch: its machine code, and register-integrity tasks.
//!
//! Each port defines `reg_task_a` and `reg_task_b` in assembly. Each keeps a
//! distinct constant (`SEEDS[i]` + register number) in every register,
//! re-checks them forever while it is preempted, and counts its loops in
//! the variable that its argument points to. A corrupted register executes an
//! instruction that traps, which is reported as a fault.
use super::{RESTORE, SAVE};
use crate::board::CORES;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

// On 64-bit targets the upper halves are distinct too, so a 32-bit save is caught.
#[cfg(target_pointer_width = "32")]
pub const SEEDS: [usize; 2] = [0x5a5a_1000, 0x35a5_2000];
#[cfg(target_pointer_width = "64")]
pub const SEEDS: [usize; 2] = [0x5a5a_1000_1111_1000, 0x35a5_2000_2222_2000];

/// Of `task_a` and `task_b` of each core.
static LOOPS: [[AtomicU32; 2]; CORES] = [const { [const { AtomicU32::new(0) }; 2] }; CORES];

extern "C" {
    fn reg_task_a(loops: &AtomicU32) -> !;
    fn reg_task_b(loops: &AtomicU32) -> !;
}

/// `CORE` is the one that this task is for: it cannot find out by itself.
pub extern "C" fn task_a<const CORE: usize>() -> ! {
    // SAFETY: runs forever on this task's own stack, and alone writes the counter.
    unsafe { reg_task_a(&LOOPS[CORE][0]) }
}

pub extern "C" fn task_b<const CORE: usize>() -> ! {
    // SAFETY: as above.
    unsafe { reg_task_b(&LOOPS[CORE][1]) }
}

/// Completed check loops of each task of a core.
pub fn loops(core: usize) -> (u32, u32) {
    (LOOPS[core][0].load(Relaxed), LOOPS[core][1].load(Relaxed))
}

/// Compare the machine code of the context programs with what the assembler
/// makes of the same instructions, written down in each port's `selftest`.
pub fn check_encoding() {
    extern "C" {
        static expected_save: [u32; SAVE.len()];
        static expected_restore: [u32; RESTORE.len()];
    }
    // SAFETY: defined in assembly, with instructions of 4 bytes.
    unsafe {
        assert_eq!((&raw const expected_save).read_unaligned(), SAVE, "SAVE");
        assert_eq!((&raw const expected_restore).read_unaligned(), RESTORE, "RESTORE");
    }
}
