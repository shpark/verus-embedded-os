//! Entry at EL1 with the MMU off, as QEMU `virt` starts it.
use core::arch::global_asm;

global_asm!(
    r#"
    .section .text.init, "ax", @progbits
    .globl _start
_start:
    msr daifset, #0xf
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
"#
);
