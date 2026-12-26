//! Register-integrity tasks: each keeps a distinct constant in every register
//! and re-checks them forever while it is preempted. A corrupted register
//! executes `ebreak`, which the trap handler reports as a panic.
use core::arch::global_asm;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

// On RV64 the upper halves are distinct too, so a 32-bit save is caught.
#[cfg(target_pointer_width = "32")]
const SEEDS: [usize; 2] = [0x5a5a_1000, 0x35a5_2000];
#[cfg(target_pointer_width = "64")]
const SEEDS: [usize; 2] = [0x5a5a_1000_1111_1000, 0x35a5_2000_2222_2000];

#[no_mangle]
static REG_LOOPS_A: AtomicU32 = AtomicU32::new(0);
#[no_mangle]
static REG_LOOPS_B: AtomicU32 = AtomicU32::new(0);

global_asm!(
    r#"
    # Macros are not shared between asm blocks, so mod.rs's ST/LD are not visible.
    .macro SAVE_SP
    .if {xb} == 8
    sd sp, 0(sp)
    .else
    sw sp, 0(sp)
    .endif
    .endm
    .macro LOAD_SP_COPY
    .if {xb} == 8
    ld ra, 0(sp)
    .else
    lw ra, 0(sp)
    .endif
    .endm

    .macro EACH_REG m, seed
    .irp r, 4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
    \m \r, \seed
    .endr
    .endm
    .macro FILL r, seed
    li x\r, \seed + \r
    .endm
    .macro CHECK r, seed
    li ra, \seed + \r
    bne x\r, ra, reg_bad
    .endm

    .macro REG_TASK name, seed, counter
    .globl \name
\name:
    addi sp, sp, -16
    SAVE_SP                     # keep sp in memory to check it too
    EACH_REG FILL, \seed
1:  EACH_REG CHECK, \seed
    LOAD_SP_COPY
    bne ra, sp, reg_bad
    la t6, \counter             # count one loop, then refill t6
    lw ra, 0(t6)
    addi ra, ra, 1
    sw ra, 0(t6)
    li t6, \seed + 31
    j 1b
    .endm

    .section .text.selftest, "ax", @progbits
    REG_TASK reg_task_a, {seed_a}, REG_LOOPS_A
    REG_TASK reg_task_b, {seed_b}, REG_LOOPS_B
reg_bad:
    ebreak
    j reg_bad
"#,
    xb = const super::XB,
    seed_a = const SEEDS[0],
    seed_b = const SEEDS[1],
);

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
