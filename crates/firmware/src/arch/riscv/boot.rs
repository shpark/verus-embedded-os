//! Reset entry: park other harts, set gp/sp/mtvec, zero .bss, enter `kmain`.
use core::arch::global_asm;

global_asm!(
    r#"
    .section .text.init, "ax", @progbits
    .globl _start
_start:
    csrw mie, zero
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
2:  call kmain
3:  wfi
    j 3b

    # Used until arch::start installs trap_entry: report failure to QEMU.
    .balign 4
    .globl early_trap
early_trap:
    li t0, 0x100000
    li t1, 0x23333
    sw t1, 0(t0)
4:  j 4b
"#
);
