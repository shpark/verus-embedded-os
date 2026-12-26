//! Vector table and reset handler.
use core::arch::global_asm;

global_asm!(
    r#"
    .syntax unified
    .section .vectors, "a", %progbits
    .globl vectors
vectors:
    .word __stack_top
    .word _start
    .rept 9                     @ NMI, faults and reserved entries
    .word fault_entry
    .endr
    .word svc_entry
    .rept 3                     @ DebugMonitor, reserved, PendSV
    .word fault_entry
    .endr
    .word systick_entry
    .rept 128                   @ external interrupts, all disabled
    .word fault_entry
    .endr

    .section .text.init, "ax", %progbits
    .globl _start
    .type _start, %function
    .thumb_func
_start:
    cpsid i
    ldr r0, =__data_start       @ copy .data from its load address
    ldr r1, =__data_end
    ldr r2, =__data_load
1:  cmp r0, r1
    bhs 2f
    ldr r3, [r2], #4
    str r3, [r0], #4
    b 1b
2:  ldr r0, =__bss_start
    ldr r1, =__bss_end
    movs r2, #0
3:  cmp r0, r1
    bhs 4f
    str r2, [r0], #4
    b 3b
4:  bl kmain
5:  wfe
    b 5b

    .globl fault_entry
    .type fault_entry, %function
    .thumb_func
fault_entry:
    cpsid i
    mov r0, lr
    bl fault
    .ltorg
"#
);
