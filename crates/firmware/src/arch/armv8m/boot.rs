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
    .word fault_entry           @ NMI
    .rept 5                     @ HardFault, MemManage, BusFault, UsageFault, SecureFault
    .word trap_entry
    .endr
    .rept 3                     @ reserved
    .word fault_entry
    .endr
    .word trap_entry            @ SVCall
    .rept 3                     @ DebugMonitor, reserved, PendSV
    .word fault_entry
    .endr
    .rept 129                   @ SysTick and device interrupts
    .word trap_entry
    .endr

    .section .text.init, "ax", %progbits
    .globl _start
    .type _start, %function
    .thumb_func
_start:
    cpsid i
    ldr r0, =__stack_bottom     @ below are variables of the kernel
    msr msplim, r0
    ldr r0, =__bss_start        @ first, as RAM may still hold what was there before a restart,
    ldr r1, =__bss_end          @ and trap_entry looks at CURRENT
    movs r2, #0
1:  cmp r0, r1
    bhs 2f
    str r2, [r0], #4
    b 1b
2:  ldr r0, =__data_start       @ copy .data from its load address
    ldr r1, =__data_end
    ldr r2, =__data_load
3:  cmp r0, r1
    bhs 4f
    ldr r3, [r2], #4
    str r3, [r0], #4
    b 3b
4:  bl kmain
5:  wfe
    b 5b

    .globl fault_entry
    .type fault_entry, %function
    .thumb_func
fault_entry:                    @ the stack may be full, so start afresh: nothing returns
    cpsid i
    ldr r0, =__stack_top
    msr msp, r0
    bl kernel_fault
    .ltorg
"#
);
