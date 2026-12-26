//! Entry by the boot protocol of RISC-V Linux, which OpenSBI and U-Boot (`booti`)
//! follow: one hart, in S-mode, with paging off, and its number in a0. a1 points to a
//! device tree, which the kernel does not use. The image is linked at a fixed address.
//! The header asks for that address.
use core::arch::global_asm;

global_asm!(
    r#"
    .section .text.init, "ax", @progbits
    .globl _start
_start:                         # the header of a Linux Image
    .option push
    .option norvc
    j 1f
    .4byte 0
    .option pop
    .8byte 0x200000             # offset from the start of RAM
    .8byte __image_size         # with .bss
    .8byte 0                    # little-endian
    .4byte 2                    # version 0.2 of the header
    .4byte 0
    .8byte 0
    .ascii "RISCV\0\0\0"
    .ascii "RSC\x05"
    .4byte 0
1:  csrw sie, zero
    lla t0, 2f                  # older CPUs have no senvcfg, and trap to the next line
    csrw stvec, t0
    csrw 0x10a, zero            # senvcfg: no cache instructions for tasks
    .balign 4
2:  csrw sstatus, zero          # interrupts masked, no access to pages of tasks, no FPU
    csrw satp, zero
    lla t0, early_trap
    csrw stvec, t0
    .option push
    .option norelax
    la gp, __global_pointer$
    .option pop
    lla t0, _start
    li t1, 0x80200000
    bne t0, t1, board_abort     # loaded at the wrong address
    la sp, __stack_top
    la t0, __bss_start          # both ends are 16-byte aligned
    la t1, __bss_end
2:  bgeu t0, t1, 3f
    sd zero, 0(t0)
    addi t0, t0, 8
    j 2b
3:  la t0, BOOT_HART
    sd a0, 0(t0)
    call kmain

    # Used until arch::start installs trap_vector, and for a fault while reporting one.
    .balign 4
    .globl early_trap
early_trap:
    la sp, __stack_top
    call board_abort
"#
);
