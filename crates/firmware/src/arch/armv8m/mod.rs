//! Armv8-M Mainline port: Secure state, privileged, no FPU.
//!
//! Tasks run in Thread mode on PSP; the kernel runs in Handler mode on MSP.
//! SVCall and SysTick are the only ways into the kernel. They share one
//! priority, so neither can preempt the other and each kernel entry is atomic.
//! Because of that the switch happens in the handler itself, without PendSV.
//! Any other interrupt added later must not enter the kernel.
use crate::board::timer;
use crate::tasks::{kernel_entry, Entered};
use core::arch::{asm, global_asm};

mod boot;
mod selftest;

/// Saved context: registers saved by `ENTER`, then those stacked by hardware.
#[repr(C)]
pub struct Frame {
    r4_r11: [u32; 8],
    exc_return: u32,
    r0: u32,
    r1: u32,
    r2: u32,
    r3_r12_lr: [u32; 3],
    pc: u32,
    xpsr: u32,
}
const _: () = assert!(core::mem::size_of::<Frame>() == 17 * 4);

global_asm!(
    r#"
    .syntax unified
    .section .text.trap, "ax", %progbits
    .macro ENTER kind
    mrs r0, psp
    stmdb r0!, {{r4-r11, lr}}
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
1:  ldr r0, [sp]                @ from start(): the first frame, stacked as r0
    ldr r1, =__stack_top
    mov sp, r1
resume:                         @ r0 = frame of the task to run
    ldmia r0!, {{r4-r11, lr}}
    msr psp, r0
    bx lr

    .globl systick_entry
    .type systick_entry, %function
    .thumb_func
systick_entry:
    tst lr, #4
    beq 1f
    ENTER 1
1:  bx lr                       @ start() has not reached its svc yet
    .ltorg
"#
);

/// Return to Secure Thread mode on PSP, with a basic (no FP) stack frame.
const EXC_RETURN_THREAD_PSP: u32 = 0xffff_fffd;
const XPSR_THUMB: u32 = 1 << 24;

const SHPR2: *mut u32 = 0xE000_ED1C as *mut u32;
const SHPR3: *mut u32 = 0xE000_ED20 as *mut u32;
/// The lowest priority on every implementation, for SVCall and SysTick.
const KERNEL_PRIORITY: u32 = 0xff;

/// Build the first frame of a task at the top of its stack.
///
/// # Safety
/// `stack_top` must be the 8-byte aligned end of an unused, writable stack.
pub unsafe fn init_frame(stack_top: *mut u8, entry: extern "C" fn() -> !) -> *mut Frame {
    let frame = stack_top.cast::<Frame>().sub(1);
    frame.write(Frame {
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
    SHPR2.write_volatile(KERNEL_PRIORITY << 24);
    SHPR3.write_volatile(KERNEL_PRIORITY << 24);
    timer::start();
    asm!("dsb", "isb", "cpsie i", "svc #0", in("r0") first, options(noreturn))
}

#[no_mangle]
extern "C" fn fault(exc_return: u32) -> ! {
    let (ipsr, psp): (u32, *const u32);
    // SAFETY: reads special registers, the fault status, and the frame that
    // the hardware stacked if a task was running.
    unsafe {
        asm!("mrs {}, ipsr", "mrs {}, psp", out(reg) ipsr, out(reg) psp);
        let cfsr = (0xE000_ED28 as *const u32).read_volatile();
        if exc_return & 4 != 0 {
            panic!("trap: exception={ipsr} cfsr={cfsr:#x} pc={:#x}", psp.add(6).read());
        }
        panic!("fault in kernel: exception={ipsr} cfsr={cfsr:#x}");
    }
}

#[no_mangle]
unsafe extern "C" fn handle_trap(frame: *mut Frame, is_tick: u32) -> *mut Frame {
    let why = if is_tick != 0 {
        if !timer::ack() {
            return frame;
        }
        Entered::Tick
    } else {
        Entered::Syscall {
            number: (*frame).r2 as usize,
            args: [(*frame).r0 as usize, (*frame).r1 as usize],
        }
    };
    kernel_entry(frame, why)
}

pub fn syscall(number: usize, [mut a, mut b]: [usize; 2]) -> [usize; 2] {
    // SAFETY: the trap handler preserves every register but the results.
    unsafe { asm!("svc #0", in("r2") number, inout("r0") a, inout("r1") b) };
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

pub fn wait_for_interrupt() {
    // SAFETY: wfi only pauses the core.
    unsafe { asm!("wfi") };
}
