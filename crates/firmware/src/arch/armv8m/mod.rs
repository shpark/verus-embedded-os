//! Armv8-M Mainline port: Secure state, privileged, no FPU.
//!
//! Tasks run in Thread mode on PSP; the kernel runs in Handler mode on MSP.
//! SVCall, SysTick and device interrupts are the only ways into the kernel. They
//! share one priority, so none can preempt another and each kernel entry is
//! atomic. Because of that the switch happens in the handler itself, without PendSV.
//!
//! PSPLIM makes the hardware stop a task that overflows its stack.
use crate::board::timer;
use crate::tasks::{kernel_entry, Entered};
use core::arch::{asm, global_asm};

mod boot;
mod selftest;

/// Saved context: registers saved by `ENTER`, then those stacked by hardware.
#[repr(C)]
pub struct Frame {
    psplim: u32,
    r4_r11: [u32; 8],
    exc_return: u32,
    r0: u32,
    r1: u32,
    r2: u32,
    r3_r12_lr: [u32; 3],
    pc: u32,
    xpsr: u32,
}
const _: () = assert!(core::mem::size_of::<Frame>() == 18 * 4);

global_asm!(
    r#"
    .syntax unified
    .section .text.trap, "ax", %progbits
    .macro ENTER kind
    mrs r0, psp
    mrs r3, psplim              @ r3 is saved by hardware, so it is free
    stmdb r0!, {{r3-r11, lr}}
    movs r1, #\kind
    bl handle_trap
    b resume
    .endm

    .globl svc_entry
    .type svc_entry, %function
    .thumb_func
svc_entry:
    tst lr, #4                  @ from a task (PSP)?
    beq 1f
    ENTER 0
1:  ldr r2, =0xE000ED1C         @ from start(): give SVCall the kernel's priority,
    ldr r3, [r2]                @ then let the interrupts of that priority pend
    orr r3, r3, #{priority} << 24
    str r3, [r2]
    dsb
    movs r3, #0
    msr basepri, r3
    ldr r0, [sp]                @ the first frame, stacked as r0
    ldr r1, =__stack_top
    mov sp, r1
resume:                         @ r0 = frame of the task to run
    ldmia r0!, {{r3-r11, lr}}
    msr psplim, r3              @ before PSP, which must never be below it
    msr psp, r0
    bx lr

    .globl systick_entry
    .type systick_entry, %function
    .thumb_func
systick_entry:
    tst lr, #4                  @ not from a task: priorities are broken
    beq.w fault_entry
    ENTER 1

    .globl irq_entry
    .type irq_entry, %function
    .thumb_func
irq_entry:
    tst lr, #4
    beq.w fault_entry
    ENTER 2
    .ltorg
"#,
    priority = const KERNEL_PRIORITY,
);

/// Return to Secure Thread mode on PSP, with a basic (no FP) stack frame.
const EXC_RETURN_THREAD_PSP: u32 = 0xffff_fffd;
/// Kept free below PSPLIM: `ENTER` saves 40 bytes without a limit check, and
/// the canary of `tasks` lies at the very bottom.
const STACK_RESERVE: u32 = 64;
const XPSR_THUMB: u32 = 1 << 24;

const SHPR2: *mut u32 = 0xE000_ED1C as *mut u32;
const SHPR3: *mut u32 = 0xE000_ED20 as *mut u32;
/// The lowest priority on every implementation, for all kernel entries.
const KERNEL_PRIORITY: u32 = 0xff;
/// As BASEPRI, masks `KERNEL_PRIORITY`.
const MASK_KERNEL_PRIORITY: u32 = 0x80;

/// Build the first frame of a task at the top of its stack.
///
/// # Safety
/// The two pointers must be the 8-byte aligned ends of an unused, writable stack.
pub unsafe fn init_frame(stack_bottom: *mut u8, stack_top: *mut u8, entry: extern "C" fn() -> !) -> *mut Frame {
    let frame = stack_top.cast::<Frame>().sub(1);
    frame.write(Frame {
        psplim: stack_bottom as u32 + STACK_RESERVE,
        r4_r11: [0; 8],
        exc_return: EXC_RETURN_THREAD_PSP,
        r0: 0,
        r1: 0,
        r2: 0,
        r3_r12_lr: [0; 3],
        pc: entry as usize as u32 & !1,
        xpsr: XPSR_THUMB,
    });
    frame
}

/// Start the tick and enter the first task. The vector table is already live.
///
/// # Safety
/// Call once, before any interrupt source is enabled, and with a frame from
/// `init_frame`.
pub unsafe fn start(first: *mut Frame) -> ! {
    // Until `svc_entry` has the first frame, only SVCall may come: it is above
    // BASEPRI, and everything else that is enabled is below.
    SHPR2.write_volatile(SHPR2.read_volatile() & !(KERNEL_PRIORITY << 24));
    SHPR3.write_volatile(SHPR3.read_volatile() | KERNEL_PRIORITY << 24);
    timer::start();
    asm!("msr basepri, {}", "dsb", "isb", "cpsie i", "svc #0",
        in(reg) MASK_KERNEL_PRIORITY, in("r0") first, options(noreturn))
}

const CFSR_STKOF: u32 = 1 << 20;
/// MSTKERR and STKERR: there is no stacked frame to read.
const CFSR_STACKING_FAILED: u32 = 1 << 4 | 1 << 12;

#[no_mangle]
extern "C" fn fault(exc_return: u32) -> ! {
    let (ipsr, psp): (u32, *const u32);
    // SAFETY: reads special registers, the fault status, and the frame that
    // the hardware stacked if a task was running.
    unsafe {
        asm!("mrs {}, ipsr", "mrs {}, psp", out(reg) ipsr, out(reg) psp);
        let cfsr = (0xE000_ED28 as *const u32).read_volatile();
        if exc_return & 4 != 0 {
            if cfsr & CFSR_STKOF != 0 {
                crate::tasks::stack_overflow();
            }
            if cfsr & CFSR_STACKING_FAILED != 0 {
                panic!("trap: exception={ipsr} cfsr={cfsr:#x} psp={psp:?}");
            }
            panic!("trap: exception={ipsr} cfsr={cfsr:#x} pc={:#x}", psp.add(6).read());
        }
        panic!("fault in kernel: exception={ipsr} cfsr={cfsr:#x}");
    }
}

#[no_mangle]
unsafe extern "C" fn handle_trap(frame: *mut Frame, kind: u32) -> *mut Frame {
    let why = match kind {
        0 => Entered::Syscall {
            number: (*frame).r3_r12_lr[0] as usize,
            args: [(*frame).r0 as usize, (*frame).r1 as usize, (*frame).r2 as usize],
        },
        1 => {
            if !timer::ack() {
                return frame;
            }
            Entered::Tick
        }
        _ => {
            let ipsr: u32;
            asm!("mrs {}, ipsr", out(reg) ipsr);
            Entered::Interrupt(ipsr as usize - 16)
        }
    };
    kernel_entry(frame, why)
}

pub fn syscall(number: usize, [mut a, mut b, c]: [usize; 3]) -> [usize; 2] {
    // SAFETY: the trap handler preserves every register but the results.
    unsafe { asm!("svc #0", in("r3") number, inout("r0") a, inout("r1") b, in("r2") c) };
    [a, b]
}

/// # Safety
/// `frame` must be the saved context of a task inside `syscall`.
pub unsafe fn set_result(frame: *mut Frame, [a, b]: [usize; 2]) {
    (*frame).r0 = a as u32;
    (*frame).r1 = b as u32;
}

/// Mask interrupts for good; used when panicking.
pub fn mask_interrupts() {
    // SAFETY: sets PRIMASK only.
    unsafe { asm!("cpsid i") };
}

/// Run `f` with interrupts masked.
pub fn masked<T>(f: impl FnOnce() -> T) -> T {
    let old: u32;
    // SAFETY: sets PRIMASK, then restores it.
    unsafe { asm!("mrs {}, primask", "cpsid i", out(reg) old) };
    let result = f();
    unsafe { asm!("msr primask, {}", in(reg) old) };
    result
}

pub fn wait_for_interrupt() {
    // SAFETY: wfi only pauses the core.
    unsafe { asm!("wfi") };
}
