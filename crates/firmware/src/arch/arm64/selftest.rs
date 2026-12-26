//! Register-integrity tasks: see `arch::selftest`.
use crate::arch::selftest::SEEDS;
use core::arch::global_asm;

global_asm!(
    r#"
    .macro EACH_REG m, seed
    .irp r, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29
    \m \r, \seed
    .endr
    .endm
    .macro LI reg, value
    movz \reg, #((\value) & 0xffff)
    movk \reg, #(((\value) >> 16) & 0xffff), lsl #16
    movk \reg, #(((\value) >> 32) & 0xffff), lsl #32
    movk \reg, #(((\value) >> 48) & 0xffff), lsl #48
    .endm
    .macro FILL r, seed
    LI x\r, \seed + \r
    .endm
    .macro CHECK r, seed
    LI x30, \seed + \r
    cmp x\r, x30
    b.ne reg_bad
    .endm

    .macro REG_TASK name, seed
    .globl \name
\name:                          // x0 = where to count
    sub sp, sp, #16
    str x0, [sp, #8]
    mov x0, sp                  // keep sp in memory to check it too
    str x0, [sp]
    EACH_REG FILL, \seed
    msr tpidr_el0, x1
1:  EACH_REG CHECK, \seed
    mrs x30, tpidr_el0
    cmp x30, x1
    b.ne reg_bad
    ldr x30, [sp]
    cmp sp, x30
    b.ne reg_bad
    ldr x29, [sp, #8]           // count one loop, then refill x29
    ldr w30, [x29]
    add w30, w30, #1
    str w30, [x29]
    LI x29, \seed + 29
    b 1b
    .endm

    .section .text.selftest, "ax", @progbits
    REG_TASK reg_task_a, {seed_a}
    REG_TASK reg_task_b, {seed_b}
reg_bad:
    brk #0
    b reg_bad
"#,
    seed_a = const SEEDS[0],
    seed_b = const SEEDS[1],
);

global_asm!(
    r#"
    .section .rodata.selftest, "a", @progbits
    .balign 4
    .globl expected_save
expected_save:
    .irp r, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30
    str x\r, [sp, #8*\r]
    .endr
    mrs x0, sp_el0
    str x0, [sp, #8*31]
    mrs x0, elr_el1
    str x0, [sp, #8*32]
    mrs x0, spsr_el1
    str x0, [sp, #8*33]
    mrs x0, tpidr_el0
    str x0, [sp, #8*34]
    .globl expected_restore
expected_restore:
    ldr x0, [sp, #8*31]
    msr sp_el0, x0
    ldr x0, [sp, #8*32]
    msr elr_el1, x0
    ldr x0, [sp, #8*33]
    msr spsr_el1, x0
    ldr x0, [sp, #8*34]
    msr tpidr_el0, x0
    .irp r, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30
    ldr x\r, [sp, #8*\r]
    .endr
"#
);
