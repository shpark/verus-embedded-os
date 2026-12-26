//! RISC-V port for RV32 and RV64, M-mode only, no FPU.
//!
//! Tasks run in M-mode with interrupts on. Every trap saves the full register
//! context on the task's own stack, switches to the kernel stack (kept in
//! `mscratch`), and calls `handle_trap`, which returns the frame to resume.
//! Hardware keeps interrupts masked until `mret`, so a kernel entry is never
//! preempted.
use crate::board::timer;
use crate::tasks::{kernel_entry, Entered};
use core::arch::{asm, global_asm};

mod boot;
pub mod selftest;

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
    # Load or store one register-sized word at word index \i from sp.
    .macro ST r, i
    .if {xb} == 8
    sd \r, \i*8(sp)
    .else
    sw \r, \i*4(sp)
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
    addi sp, sp, -32*{xb}
    FRAME ST
    csrr t0, mepc
    csrr t1, mstatus
    ST t0, 29
    ST t1, 30
    mv a0, sp
    csrr sp, mscratch
    call handle_trap
    .globl resume
resume:                         # a0 = frame of the task to run
    mv sp, a0
    LD t0, 29
    LD t1, 30
    csrw mepc, t0
    csrw mstatus, t1
    FRAME LD
    addi sp, sp, 32*{xb}
    mret
"#,
    xb = const XB,
);

extern "C" {
    fn trap_entry();
    fn resume(frame: *mut Frame) -> !;
    static __stack_top: u8;
}

const MSTATUS_MPP_M: usize = 0b11 << 11;
const MSTATUS_MPIE: usize = 1 << 7;
const MIE_MTIE: usize = 1 << 7;

const CAUSE_TIMER: usize = (1 << (usize::BITS - 1)) | 7;
const CAUSE_ECALL_M: usize = 11;

/// Build the first frame of a task at the top of its stack.
///
/// # Safety
/// `stack_top` must be the 16-byte aligned end of an unused, writable stack.
pub unsafe fn init_frame(stack_top: *mut u8, entry: extern "C" fn() -> !) -> *mut Frame {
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
        "csrw mscratch, {sp}",
        "csrw mtvec, {vec}",
        "csrw mie, {mie}",
        sp = in(reg) &raw const __stack_top,
        vec = in(reg) trap_entry as *const () as usize,
        mie = in(reg) MIE_MTIE,
    );
    resume(first)
}

#[no_mangle]
unsafe extern "C" fn handle_trap(frame: *mut Frame) -> *mut Frame {
    let (cause, tval): (usize, usize);
    asm!("csrr {}, mcause", "csrr {}, mtval", out(reg) cause, out(reg) tval);
    let why = match cause {
        CAUSE_TIMER => {
            timer::ack();
            Entered::Tick
        }
        CAUSE_ECALL_M => {
            (*frame).mepc += 4; // resume after the ecall
            Entered::Syscall { number: (*frame).a[7], arg: (*frame).a[0] }
        }
        _ => panic!("trap: mcause={cause:#x} mepc={:#x} mtval={tval:#x}", (*frame).mepc),
    };
    kernel_entry(frame, why)
}

pub fn syscall(number: usize, arg: usize) {
    // SAFETY: the trap handler preserves every register.
    unsafe { asm!("ecall", in("a7") number, in("a0") arg) };
}

pub fn wait_for_interrupt() {
    // SAFETY: wfi only pauses the hart.
    unsafe { asm!("wfi") };
}
