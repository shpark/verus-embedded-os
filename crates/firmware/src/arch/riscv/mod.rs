//! RISC-V port for RV32 and RV64, M-mode only, no FPU.
//!
//! Tasks run in M-mode with interrupts on. Every trap saves the full register
//! context on the task's own stack, switches to the kernel stack, and calls
//! `handle_trap`, which returns the frame to resume. `mscratch` holds the
//! kernel stack while a task runs and 0 while the kernel runs, so a fault in
//! the kernel, or while saving a task's context, is recognised and reported.
//! Hardware keeps interrupts masked until `mret`, so a kernel entry is never
//! preempted.
use crate::board::{irq, timer};
use crate::tasks::{kernel_entry, Entered};
use core::arch::{asm, global_asm};

mod boot;
mod selftest;

/// Saved registers. The layout is known to the assembly below.
#[repr(C, align(16))]
pub struct Frame {
    ra: usize,
    tp: usize,
    t: [usize; 7],
    a: [usize; 8],
    s: [usize; 12],
    mepc: usize,
    mstatus: usize,
    _pad: usize,
}
const XB: usize = core::mem::size_of::<usize>();
const _: () = assert!(core::mem::size_of::<Frame>() == 32 * XB);

global_asm!(
    r#"
    # Load or store one register-sized word at word index \i from \base.
    .macro ST r, i, base=sp
    .if {xb} == 8
    sd \r, \i*8(\base)
    .else
    sw \r, \i*4(\base)
    .endif
    .endm
    .macro LD r, i
    .if {xb} == 8
    ld \r, \i*8(sp)
    .else
    lw \r, \i*4(sp)
    .endif
    .endm

    .macro FRAME op
    \op ra, 0
    \op tp, 1
    \op t0, 2
    \op t1, 3
    \op t2, 4
    \op t3, 5
    \op t4, 6
    \op t5, 7
    \op t6, 8
    \op a0, 9
    \op a1, 10
    \op a2, 11
    \op a3, 12
    \op a4, 13
    \op a5, 14
    \op a6, 15
    \op a7, 16
    \op s0, 17
    \op s1, 18
    \op s2, 19
    \op s3, 20
    \op s4, 21
    \op s5, 22
    \op s6, 23
    \op s7, 24
    \op s8, 25
    \op s9, 26
    \op s10, 27
    \op s11, 28
    .endm

    .section .text.trap, "ax", @progbits
    .balign 4
    .globl trap_entry
trap_entry:
    csrrw sp, mscratch, sp
    beqz sp, 1f                 # trapped in the kernel itself
    ST t0, -1                   # on the kernel stack
    ST t1, -2
    mv t1, sp
    csrrw t0, mscratch, zero    # in the kernel from here on: if the task's sp is
    addi sp, t0, -32*{xb}       # bad, storing the frame is a fault in the kernel
    FRAME ST
    mv a0, sp
    mv sp, t1
    LD t0, -1                   # the values of t0 and t1 that FRAME missed
    LD t1, -2
    ST t0, 2, a0
    ST t1, 3, a0
    csrr t0, mepc
    csrr t1, mstatus
    ST t0, 29, a0
    ST t1, 30, a0
    call handle_trap
    .globl resume
resume:                         # a0 = frame of the task to run
    mv sp, a0
    LD t0, 29
    LD t1, 30
    csrw mepc, t0
    csrw mstatus, t1
    la t0, __stack_top
    csrw mscratch, t0
    addi t0, sp, 31*{xb}        # another task's lr must not pair with this task's sc:
    sc.w zero, zero, (t0)       # end the reservation, if any, by a store to the padding
    FRAME LD
    addi sp, sp, 32*{xb}
    mret

1:  la sp, __stack_top          # sp may be the problem, so start afresh
    la t0, early_trap           # a second fault just exits
    csrw mtvec, t0
    call kernel_fault
"#,
    xb = const XB,
);

extern "C" {
    fn trap_entry();
    fn resume(frame: *mut Frame) -> !;
}

const MSTATUS_MPP_M: usize = 0b11 << 11;
const MSTATUS_MPIE: usize = 1 << 7;
const MIE_MTIE: usize = 1 << 7;
const MIE_MEIE: usize = 1 << 11;

const CAUSE_TIMER: usize = (1 << (usize::BITS - 1)) | 7;
const CAUSE_EXTERNAL: usize = (1 << (usize::BITS - 1)) | 11;
const CAUSE_ECALL_M: usize = 11;

/// Build the first frame of a task at the top of its stack.
///
/// # Safety
/// The two pointers must be the 16-byte aligned ends of an unused, writable stack.
pub unsafe fn init_frame(_stack_bottom: *mut u8, stack_top: *mut u8, entry: extern "C" fn() -> !) -> *mut Frame {
    let frame = stack_top.cast::<Frame>().sub(1);
    frame.write(Frame {
        ra: 0,
        tp: 0,
        t: [0; 7],
        a: [0; 8],
        s: [0; 12],
        mepc: entry as usize,
        mstatus: MSTATUS_MPP_M | MSTATUS_MPIE,
        _pad: 0,
    });
    frame
}

/// Install the trap vector, start the tick, and enter the first task.
///
/// # Safety
/// Call once, with interrupts off, and with a frame from `init_frame`.
pub unsafe fn start(first: *mut Frame) -> ! {
    timer::start();
    asm!(
        "csrw mscratch, zero",
        "csrw mtvec, {vec}",
        "csrw mie, {mie}",
        vec = in(reg) trap_entry as *const () as usize,
        mie = in(reg) MIE_MTIE | MIE_MEIE,
    );
    resume(first)
}

fn cause_and_value() -> (usize, usize) {
    let (cause, tval): (usize, usize);
    // SAFETY: only reads trap CSRs.
    unsafe { asm!("csrr {}, mcause", "csrr {}, mtval", out(reg) cause, out(reg) tval) };
    (cause, tval)
}

#[no_mangle]
extern "C" fn kernel_fault() -> ! {
    let (cause, tval) = cause_and_value();
    let mepc: usize;
    // SAFETY: only reads a trap CSR.
    unsafe { asm!("csrr {}, mepc", out(reg) mepc) };
    panic!("fault in kernel: mcause={cause:#x} mepc={mepc:#x} mtval={tval:#x}");
}

#[no_mangle]
unsafe extern "C" fn handle_trap(frame: *mut Frame) -> *mut Frame {
    let (cause, tval) = cause_and_value();
    let why = match cause {
        CAUSE_TIMER => {
            if !timer::ack() {
                return frame;
            }
            Entered::Tick
        }
        CAUSE_EXTERNAL => {
            let Some(line) = irq::claim() else { return frame };
            let next = kernel_entry(frame, Entered::Interrupt(line));
            irq::complete(line);
            return next;
        }
        CAUSE_ECALL_M => {
            (*frame).mepc += 4; // resume after the ecall
            Entered::Syscall { number: (*frame).a[7], args: [(*frame).a[0], (*frame).a[1], (*frame).a[2]] }
        }
        _ => panic!("trap: mcause={cause:#x} mepc={:#x} mtval={tval:#x}", (*frame).mepc),
    };
    kernel_entry(frame, why)
}

pub fn syscall(number: usize, [mut a, mut b, c]: [usize; 3]) -> [usize; 2] {
    // SAFETY: the trap handler preserves every register but the results.
    unsafe { asm!("ecall", in("a7") number, inout("a0") a, inout("a1") b, in("a2") c) };
    [a, b]
}

/// # Safety
/// `frame` must be the saved context of a task inside `syscall`.
pub unsafe fn set_result(frame: *mut Frame, [a, b]: [usize; 2]) {
    (*frame).a[0] = a;
    (*frame).a[1] = b;
}

/// Mask interrupts for good; used when panicking.
pub fn mask_interrupts() {
    // SAFETY: clears mstatus.MIE only.
    unsafe { asm!("csrci mstatus, 8") };
}

/// Run `f` with interrupts masked.
pub fn masked<T>(f: impl FnOnce() -> T) -> T {
    let old: usize;
    // SAFETY: clears mstatus.MIE, and sets it again only if it was set.
    unsafe { asm!("csrrci {}, mstatus, 8", out(reg) old) };
    let result = f();
    unsafe { asm!("csrs mstatus, {}", in(reg) old & 8) };
    result
}

pub fn wait_for_interrupt() {
    // SAFETY: wfi only pauses the hart.
    unsafe { asm!("wfi") };
}
