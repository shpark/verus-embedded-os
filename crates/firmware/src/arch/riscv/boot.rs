//! Reset entry of all harts: set gp/sp/mtvec. Hart 0 zeroes .bss and enters `kmain`.
//! The others wait for `start_core` and enter `kmain_secondary`, but those that the
//! kernel does not use are parked.
use crate::arch::KERNEL_STACK_SIZE;
use crate::board::{CORES, MSIP};
use core::arch::global_asm;

global_asm!(
    r#"
    .macro KERNEL_STACK         # as in mod.rs
    la sp, __stack_top
    .if {cores} > 1
    csrr t0, mhartid
    slli t0, t0, {stack_shift}
    sub sp, sp, t0
    .endif
    .endm

    .section .text.init, "ax", @progbits
    .globl _start
_start:
    csrci mstatus, 8
    csrr t0, mhartid
    li t1, {cores}
    bgeu t0, t1, 3f
    .option push
    .option norelax
    la gp, __global_pointer$
    .option pop
    KERNEL_STACK
    la t0, early_trap
    csrw mtvec, t0
    .if {cores} > 1
    csrr t0, mhartid
    bnez t0, 6f
    .endif
    la t0, __bss_start          # both ends are 16-byte aligned
    la t1, __bss_end
1:  bgeu t0, t1, 2f
    sw zero, 0(t0)
    addi t0, t0, 4
    j 1b
2:  la t0, __data_start         # copy .data, unless it is in place
    la t1, __data_end
    la t2, __data_load
    beq t0, t2, 5f
4:  bgeu t0, t1, 5f
    lw t3, 0(t2)
    sw t3, 0(t0)
    addi t0, t0, 4
    addi t2, t2, 4
    j 4b
5:  call kmain
3:  wfi
    j 3b

    .if {cores} > 1
6:  csrwi mie, 8                # wait for the software interrupt, which stays masked
7:  wfi
    csrr t1, mip
    andi t1, t1, 8
    beqz t1, 7b
    csrwi mie, 0
    li t1, {msip}
    slli t0, t0, 2
    add t0, t0, t1
    sw zero, 0(t0)
    li t0, 1
    sw t0, 0(t1)                # tell hart 0, which waits in start_core
    fence                       # see what hart 0 wrote before it started this one
    call kmain_secondary
    .endif

    # Used until arch::start installs trap_vector.
    .balign 256
    .globl early_trap
early_trap:
    KERNEL_STACK
    call board_abort
    .purgem KERNEL_STACK        # the asm blocks may or may not share their macros
"#,
    cores = const CORES,
    msip = const MSIP,
    stack_shift = const KERNEL_STACK_SIZE.ilog2(),
);
