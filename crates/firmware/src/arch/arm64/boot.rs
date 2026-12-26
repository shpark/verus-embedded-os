//! Entry by the boot protocol of arm64 Linux, which U-Boot (`booti`) and QEMU follow:
//! at EL2 or EL1 with the MMU and data cache off, and the loaded image clean to the
//! point of coherency. x0 points to a device tree, which the kernel does not use.
//! The image is linked at a fixed address. The header asks for that address.
use core::arch::global_asm;

global_asm!(
    r#"
    // Go on at EL1, with nothing that EL1 or EL0 do trapped or translated by EL2.
    // Changes x0 and x1. Each core needs this: PSCI starts cores at EL2 if there is one.
    .macro LEAVE_EL2
    mrs x0, CurrentEL
    cmp x0, #(1 << 2)
    b.eq 8f
    cmp x0, #(2 << 2)
    b.ne board_abort            // EL3 is for firmware
    mov x0, #(1 << 31)          // RW: EL1 is AArch64. VM = 0: no stage 2 translation
    msr hcr_el2, x0
    isb
    mrs x0, cnthctl_el2         // physical counter and timer for EL1
    orr x0, x0, #3
    msr cnthctl_el2, x0
    msr cntvoff_el2, xzr
    mrs x0, midr_el1            // what EL1 reads as its own ID registers
    msr vpidr_el2, x0
    mrs x0, mpidr_el1
    msr vmpidr_el2, x0
    mov x0, #0x33ff             // RES1 bits only: no traps
    msr cptr_el2, x0
    msr hstr_el2, xzr
    mrs x0, mdcr_el2            // no debug traps, breakpoints go to EL1, and
    bic x0, x0, #0xf00
    bic x0, x0, #0x60           // no traps of performance monitors
    msr mdcr_el2, x0
    mrs x0, id_aa64mmfr1_el1
    ubfx x0, x0, #40, #4        // HCX: is there an HCRX_EL2?
    cbz x0, 7f
    mov x0, #(1 << 14)          // TCR2En: EL1 may write TCR2_EL1. Nothing else is on
    msr S3_4_C1_C2_2, x0        // HCRX_EL2
7:  movz x0, #0x30d0, lsl #16   // RES1 bits only: MMU and caches off
    movk x0, #0x0800
    msr sctlr_el1, x0
    mov x0, #0x3c5              // EL1 on SP_EL1, all exceptions masked
    msr spsr_el2, x0
    adr x0, 8f
    msr elr_el2, x0
    eret
8:
    .endm

    // At EL1, set what a reset leaves unknown and nothing else sets. Changes x0. Each
    // core needs this. The registers with a number are not on every CPU.
    .macro RESET_EL1
    mrs x0, S3_0_C0_C7_3        // ID_AA64MMFR3_EL1
    ubfx x0, x0, #0, #4         // TCRX
    cbz x0, 7f
    msr S3_0_C2_C0_3, xzr       // TCR2_EL1: page table entries mean what paging needs
7:  mov x0, #(1 << 12)          // TDCC: no debug channel for EL0
    msr mdscr_el1, x0
    mrs x0, id_aa64dfr0_el1
    ubfx x0, x0, #8, #4         // PMUVer: 0 is none, and 15 not the standard one
    add x0, x0, #1
    tst x0, #0xe                // zero for 0 and 15, which became 1 and 16
    b.eq 8f
    msr pmuserenr_el0, xzr      // no performance monitors for EL0
8:  mrs x0, id_aa64pfr0_el1
    ubfx x0, x0, #44, #4        // AMU
    cbz x0, 9f
    msr S3_3_C13_C2_3, xzr      // AMUSERENR_EL0: no activity monitors for EL0
9:  isb
    .endm

    .section .text.init, "ax", @progbits
    .globl _start
_start:                         // the header of a Linux Image
    b 1f
    .long 0
    .quad 0x80000               // offset from a multiple of 2 MiB, at the start of RAM
    .quad __image_size         // with .bss
    .quad 0b0010                // little-endian, 4 KiB pages, close to the start of RAM
    .quad 0, 0, 0
    .ascii "ARM\x64"
    .long 0
1:  msr daifset, #0xf
    adr x0, _start
    ldr x1, =_start
    cmp x0, x1
    b.ne board_abort            // loaded at the wrong address
    LEAVE_EL2
    RESET_EL1
    // The boot loader may have left lines of our memory in the cache. Drop them before
    // the first write, since writes with the MMU off go around the cache.
    mrs x2, ctr_el0
    ubfx x2, x2, #16, #4
    mov x3, #4
    lsl x2, x3, x2              // size of a line
    adrp x0, __text_start
    adrp x1, __app_end          // both are page-aligned
2:  dc ivac, x0
    add x0, x0, x2
    cmp x0, x1
    b.lo 2b
    dsb sy
    msr spsel, #1
    msr tpidr_el1, xzr          // no fault being reported
    adrp x0, __stack_top
    add x0, x0, :lo12:__stack_top
    mov sp, x0
    adrp x0, vectors
    add x0, x0, :lo12:vectors
    msr vbar_el1, x0
    isb
    adrp x0, __bss_start        // both ends are 16-byte aligned
    add x0, x0, :lo12:__bss_start
    adrp x1, __bss_end
    add x1, x1, :lo12:__bss_end
1:  cmp x0, x1
    b.hs 2f
    stp xzr, xzr, [x0], #16
    b 1b
2:  bl kmain
3:  wfe
    b 3b
    .ltorg
"#
);
