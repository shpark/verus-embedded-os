//! Register-integrity tasks: see `arch::selftest`.
use crate::arch::selftest::SEEDS;
use core::arch::global_asm;

global_asm!(
    r#"
    .syntax unified
    .macro EACH_REG m, seed
    .irp r, 0,1,2,3,4,5,6,7,8,9,10,11,12
    \m \r, \seed
    .endr
    .endm
    .macro LI reg, value
    movw \reg, #((\value) & 0xffff)
    movt \reg, #(((\value) >> 16) & 0xffff)
    .endm
    .macro FILL r, seed
    LI r\r, \seed + \r
    .endm
    .macro CHECK r, seed
    LI lr, \seed + \r
    cmp r\r, lr
    bne.w reg_bad
    .endm

    .macro REG_TASK name, seed, counter
    .globl \name
    .type \name, %function
    .thumb_func
\name:
    sub sp, sp, #8
    mov r0, sp                  @ keep sp in memory to check it too
    str r0, [sp]
    EACH_REG FILL, \seed
1:  EACH_REG CHECK, \seed
    ldr lr, [sp]
    cmp sp, lr
    bne.w reg_bad
    movw r12, #:lower16:\counter    @ count one loop, then refill r12
    movt r12, #:upper16:\counter
    ldr lr, [r12]
    add lr, lr, #1
    str lr, [r12]
    LI r12, \seed + 12
    b.w 1b
    .endm

    .section .text.selftest, "ax", %progbits
    REG_TASK reg_task_a, {seed_a}, REG_LOOPS_A
    REG_TASK reg_task_b, {seed_b}, REG_LOOPS_B
reg_bad:
    udf #0
    b reg_bad
"#,
    seed_a = const SEEDS[0],
    seed_b = const SEEDS[1],
);

global_asm!(
    r#"
    .syntax unified
    .section .rodata.selftest, "a", %progbits
    .balign 4
    .thumb
    .globl expected_save
expected_save:
    .irp r, 4,5,6,7,8,9,10,11
    str.w r\r, [r0, #4*(\r-4)]
    .endr
    mrs r1, psp
    str.w r1, [r0, #32]
    str.w lr, [r0, #36]
    .globl expected_restore
expected_restore:
    .irp r, 4,5,6,7,8,9,10,11
    ldr.w r\r, [r0, #4*(\r-4)]
    .endr
    ldr.w r1, [r0, #40]
    msr psplim, r1
    ldr.w r1, [r0, #32]
    msr psp, r1
    ldr.w r1, [r0, #44]
    msr control, r1
    ldr.w lr, [r0, #36]
"#
);
