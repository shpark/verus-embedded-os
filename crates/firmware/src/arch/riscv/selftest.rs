//! Register-integrity tasks: see `arch::selftest`.
use crate::arch::selftest::SEEDS;
use core::arch::global_asm;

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
    .macro SAVE_COUNTER
    .if {xb} == 8
    sd a0, 8(sp)
    .else
    sw a0, 4(sp)
    .endif
    .endm
    .macro LOAD_COUNTER
    .if {xb} == 8
    ld t6, 8(sp)
    .else
    lw t6, 4(sp)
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

    .macro REG_TASK name, seed
    .globl \name
\name:                          # a0 = where to count
    addi sp, sp, -16
    SAVE_COUNTER
    SAVE_SP                     # keep sp in memory to check it too
    EACH_REG FILL, \seed
1:  EACH_REG CHECK, \seed
    LOAD_SP_COPY
    bne ra, sp, reg_bad
    LOAD_COUNTER                # count one loop, then refill t6
    lw ra, 0(t6)
    addi ra, ra, 1
    sw ra, 0(t6)
    li t6, \seed + 31
    j 1b
    .endm

    .section .text.selftest, "ax", @progbits
    REG_TASK reg_task_a, {seed_a}
    REG_TASK reg_task_b, {seed_b}
reg_bad:
    ebreak
    j reg_bad
"#,
    xb = const super::XB,
    seed_a = const SEEDS[0],
    seed_b = const SEEDS[1],
);

global_asm!(
    r#"
    .section .rodata.selftest, "a", @progbits
    .option push
    .option norvc
    .balign 4
    .macro WORD op32, op64, r, i
    .if {xb} == 8
    \op64 \r, \i*8(t6)
    .else
    \op32 \r, \i*4(t6)
    .endif
    .endm
    .globl expected_save
expected_save:
    .irp r, 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30
    WORD sw, sd, x\r, \r
    .endr
    csrr ra, {scratch}
    WORD sw, sd, ra, 31
    csrr ra, {epc}
    WORD sw, sd, ra, 32
    csrr ra, {status}
    WORD sw, sd, ra, 33
    .globl expected_restore
expected_restore:
    WORD lw, ld, ra, 32
    csrw {epc}, ra
    WORD lw, ld, ra, 33
    csrw {status}, ra
    csrw {scratch}, t6
    .irp r, 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
    WORD lw, ld, x\r, \r
    .endr
    .option pop
"#,
    xb = const super::XB,
    scratch = const super::encode::SCRATCH,
    epc = const super::encode::EPC,
    status = const super::encode::STATUS,
);
