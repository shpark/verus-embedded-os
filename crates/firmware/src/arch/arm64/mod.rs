//! Armv8-A AArch64 port: EL1 only, MMU off, no FP/SIMD.
//!
//! Tasks run at EL1 on `SP_EL0` (EL1t); the kernel runs at EL1 on `SP_EL1`
//! (EL1h). An exception switches to the kernel stack by itself, and the vector
//! it takes tells a task (first group) from the kernel (second group), so a
//! fault in the kernel is recognised directly. Interrupts stay masked from
//! exception entry to `eret`.
use crate::board::{irq, timer};
use crate::tasks::{kernel_entry, Entered};
use core::arch::{asm, global_asm};

mod boot;
mod selftest;

/// Saved registers. The layout is known to the assembly below.
#[repr(C, align(16))]
pub struct Frame {
    x: [usize; 31],
    elr: usize,
    spsr: usize,
    _pad: usize,
}
const _: () = assert!(core::mem::size_of::<Frame>() == 272);

global_asm!(
    r#"
    .section .text.vectors, "ax", @progbits
    .macro VECTOR target
    .balign 0x80
    b \target
    .endm
    .balign 0x800
    .globl vectors
vectors:
    VECTOR task_sync            // from a task: SP_EL0
    VECTOR task_irq
    VECTOR kernel_trap
    VECTOR kernel_trap
    .rept 12                    // from the kernel, or from EL0, which is unused
    VECTOR kernel_trap
    .endr

    .macro ENTER kind
    stp x0, x1, [sp, #-16]!
    mrs x0, sp_el0
    sub x0, x0, #272
    stp x2, x3, [x0, #16]
    stp x4, x5, [x0, #32]
    stp x6, x7, [x0, #48]
    stp x8, x9, [x0, #64]
    stp x10, x11, [x0, #80]
    stp x12, x13, [x0, #96]
    stp x14, x15, [x0, #112]
    stp x16, x17, [x0, #128]
    stp x18, x19, [x0, #144]
    stp x20, x21, [x0, #160]
    stp x22, x23, [x0, #176]
    stp x24, x25, [x0, #192]
    stp x26, x27, [x0, #208]
    stp x28, x29, [x0, #224]
    ldp x2, x3, [sp], #16       // the task's x0 and x1
    stp x2, x3, [x0]
    mrs x2, elr_el1
    mrs x3, spsr_el1
    stp x30, x2, [x0, #240]
    str x3, [x0, #256]
    mov x1, #\kind
    bl handle_trap
    b resume
    .endm

task_sync:
    ENTER 0
task_irq:
    ENTER 1

    .globl resume
resume:                         // x0 = frame of the task to run
    adrp x1, __stack_top
    add x1, x1, :lo12:__stack_top
    mov sp, x1
    ldp x30, x2, [x0, #240]
    ldr x3, [x0, #256]
    msr elr_el1, x2
    msr spsr_el1, x3
    add x1, x0, #272
    msr sp_el0, x1
    ldp x2, x3, [x0, #16]
    ldp x4, x5, [x0, #32]
    ldp x6, x7, [x0, #48]
    ldp x8, x9, [x0, #64]
    ldp x10, x11, [x0, #80]
    ldp x12, x13, [x0, #96]
    ldp x14, x15, [x0, #112]
    ldp x16, x17, [x0, #128]
    ldp x18, x19, [x0, #144]
    ldp x20, x21, [x0, #160]
    ldp x22, x23, [x0, #176]
    ldp x24, x25, [x0, #192]
    ldp x26, x27, [x0, #208]
    ldp x28, x29, [x0, #224]
    ldp x0, x1, [x0]
    eret

kernel_trap:                    // SP_EL1 may be the problem, so start afresh
    adrp x0, __stack_top
    add x0, x0, :lo12:__stack_top
    mov sp, x0
    mrs x0, tpidr_el1           // nonzero: this fault hit the report of another
    cbnz x0, 1f
    mov x0, #1
    msr tpidr_el1, x0
    bl kernel_fault
1:  b board_abort
"#
);

extern "C" {
    fn resume(frame: *mut Frame) -> !;
}

/// EL1 on SP_EL0, all exceptions unmasked.
const SPSR_EL1T: usize = 0b0100;
const EC_SVC64: usize = 0x15;

/// Build the first frame of a task at the top of its stack.
///
/// # Safety
/// The two pointers must be the 16-byte aligned ends of an unused, writable stack.
pub unsafe fn init_frame(_stack_bottom: *mut u8, stack_top: *mut u8, entry: extern "C" fn() -> !) -> *mut Frame {
    let frame = stack_top.cast::<Frame>().sub(1);
    frame.write(Frame { x: [0; 31], elr: entry as usize, spsr: SPSR_EL1T, _pad: 0 });
    frame
}

/// Start the tick and enter the first task. Boot code installed the vectors.
///
/// # Safety
/// Call once, with interrupts off, and with a frame from `init_frame`.
pub unsafe fn start(first: *mut Frame) -> ! {
    timer::start();
    resume(first)
}

fn syndrome() -> (usize, usize, usize) {
    let (esr, elr, far): (usize, usize, usize);
    // SAFETY: only reads exception registers.
    unsafe {
        asm!("mrs {}, esr_el1", "mrs {}, elr_el1", "mrs {}, far_el1",
            out(reg) esr, out(reg) elr, out(reg) far)
    };
    (esr, elr, far)
}

#[no_mangle]
extern "C" fn kernel_fault() -> ! {
    let (esr, elr, far) = syndrome();
    panic!("fault in kernel: esr={esr:#x} elr={elr:#x} far={far:#x}");
}

#[no_mangle]
unsafe extern "C" fn handle_trap(frame: *mut Frame, is_irq: usize) -> *mut Frame {
    let why = if is_irq != 0 {
        let Some(line) = irq::claim() else { return frame };
        let why = if line == timer::IRQ {
            if !timer::ack() {
                irq::complete(line);
                return frame;
            }
            Entered::Tick
        } else {
            Entered::Interrupt(line)
        };
        let next = kernel_entry(frame, why);
        irq::complete(line);
        return next;
    } else {
        let (esr, elr, far) = syndrome();
        if esr >> 26 & 0x3f != EC_SVC64 {
            panic!("trap: esr={esr:#x} elr={elr:#x} far={far:#x}");
        }
        Entered::Syscall { number: (*frame).x[8], args: [(*frame).x[0], (*frame).x[1], (*frame).x[2]] }
    };
    kernel_entry(frame, why)
}

pub fn syscall(number: usize, [mut a, mut b, c]: [usize; 3]) -> [usize; 2] {
    // SAFETY: the trap handler preserves every register but the results.
    unsafe { asm!("svc #0", in("x8") number, inout("x0") a, inout("x1") b, in("x2") c) };
    [a, b]
}

/// # Safety
/// `frame` must be the saved context of a task inside `syscall`.
pub unsafe fn set_result(frame: *mut Frame, [a, b]: [usize; 2]) {
    (*frame).x[0] = a;
    (*frame).x[1] = b;
}

/// Mask interrupts for good; used when panicking.
pub fn mask_interrupts() {
    // SAFETY: sets PSTATE.I and PSTATE.F only.
    unsafe { asm!("msr daifset, #3") };
}

/// Run `f` with interrupts masked.
pub fn masked<T>(f: impl FnOnce() -> T) -> T {
    let old: usize;
    // SAFETY: sets PSTATE.I and PSTATE.F, then restores them.
    unsafe { asm!("mrs {}, daif", "msr daifset, #3", out(reg) old) };
    let result = f();
    unsafe { asm!("msr daif, {}", in(reg) old) };
    result
}

pub fn wait_for_interrupt() {
    // SAFETY: wfi only pauses the core.
    unsafe { asm!("wfi") };
}
