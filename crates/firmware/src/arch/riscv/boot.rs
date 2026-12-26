//! Reset entry: park other harts, set gp/sp/mtvec, zero .bss, enter `kmain`.
use core::arch::global_asm;

global_asm!(
    r#"
    .section .text.init, "ax", @progbits
    .globl _start
_start:
    csrci mstatus, 8
    csrr t0, mhartid
    bnez t0, 3f
    .option push
    .option norelax
    la gp, __global_pointer$
    .option pop
    la sp, __stack_top
    la t0, early_trap
    csrw mtvec, t0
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

    # Used until arch::start installs trap_vector.
    .balign 256
    .globl early_trap
early_trap:
    la sp, __stack_top
    call board_abort
"#
);
