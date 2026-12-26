//! Trap entry, context save/restore, and the timer interrupt.
//!
//! Tasks run in M-mode with interrupts on. Every trap saves the full register
//! context on the task's own stack, switches to the kernel stack (kept in
//! `mscratch`), and calls `handle_trap`, which returns the stack pointer of the
//! task to resume. Hardware keeps interrupts masked until `mret`, so a kernel
//! entry is never preempted.
use core::arch::{asm, global_asm};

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
const _: () = assert!(core::mem::size_of::<Frame>() == 128);

global_asm!(
    r#"
    .macro FRAME op
    \op ra, 0(sp)
    \op tp, 4(sp)
    \op t0, 8(sp)
    \op t1, 12(sp)
    \op t2, 16(sp)
    \op t3, 20(sp)
    \op t4, 24(sp)
    \op t5, 28(sp)
    \op t6, 32(sp)
    \op a0, 36(sp)
    \op a1, 40(sp)
    \op a2, 44(sp)
    \op a3, 48(sp)
    \op a4, 52(sp)
    \op a5, 56(sp)
    \op a6, 60(sp)
    \op a7, 64(sp)
    \op s0, 68(sp)
    \op s1, 72(sp)
    \op s2, 76(sp)
    \op s3, 80(sp)
    \op s4, 84(sp)
    \op s5, 88(sp)
    \op s6, 92(sp)
    \op s7, 96(sp)
    \op s8, 100(sp)
    \op s9, 104(sp)
    \op s10, 108(sp)
    \op s11, 112(sp)
    .endm

    .section .text.trap, "ax", @progbits
    .balign 4
    .globl trap_entry
trap_entry:
    addi sp, sp, -128
    FRAME sw
    csrr t0, mepc
    csrr t1, mstatus
    sw t0, 116(sp)
    sw t1, 120(sp)
    mv a0, sp
    csrr sp, mscratch
    call handle_trap
    .globl resume
resume:                         # a0 = frame of the task to run
    mv sp, a0
    lw t0, 116(sp)
    lw t1, 120(sp)
    csrw mepc, t0
    csrw mstatus, t1
    FRAME lw
    addi sp, sp, 128
    mret
"#
);

extern "C" {
    fn trap_entry();
    fn resume(frame: *mut Frame) -> !;
    static __stack_top: u8;
}

const MSTATUS_MPP_M: usize = 0b11 << 11;
const MSTATUS_MPIE: usize = 1 << 7;
const MIE_MTIE: usize = 1 << 7;

const CAUSE_TIMER: usize = (1 << 31) | 7;
const CAUSE_ECALL_M: usize = 11;

/// System call numbers, passed in `a7`.
const SYS_YIELD: usize = 0;

pub enum Event {
    Tick,
    Yield,
}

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
    timer::arm_first();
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
    let event = match cause {
        CAUSE_TIMER => {
            timer::rearm();
            Event::Tick
        }
        CAUSE_ECALL_M if (*frame).a[7] == SYS_YIELD => {
            (*frame).mepc += 4;
            Event::Yield
        }
        _ => panic!("trap: mcause={cause:#x} mepc={:#x} mtval={tval:#x}", (*frame).mepc),
    };
    crate::tasks::switch(frame, event)
}

/// Give up the CPU voluntarily.
pub fn yield_now() {
    // SAFETY: the trap handler preserves every register.
    unsafe { asm!("ecall", in("a7") SYS_YIELD) };
}

mod timer {
    //! CLINT machine timer on QEMU virt (10 MHz), 1 ms tick.
    const MTIMECMP: *mut u32 = 0x0200_4000 as *mut u32;
    const MTIME: *const u32 = 0x0200_BFF8 as *const u32;
    const CYCLES_PER_TICK: u64 = 10_000;

    unsafe fn now() -> u64 {
        loop {
            let hi = MTIME.add(1).read_volatile();
            let lo = MTIME.read_volatile();
            if MTIME.add(1).read_volatile() == hi {
                return (hi as u64) << 32 | lo as u64;
            }
        }
    }

    unsafe fn set_deadline(t: u64) {
        // High word to max first, so no intermediate value is in the past.
        MTIMECMP.add(1).write_volatile(u32::MAX);
        MTIMECMP.write_volatile(t as u32);
        MTIMECMP.add(1).write_volatile((t >> 32) as u32);
    }

    pub unsafe fn arm_first() {
        set_deadline(now() + CYCLES_PER_TICK);
    }

    /// Step from the previous deadline, not from now, so ticks do not drift.
    /// If the host stalled us, the missed ticks are delivered back to back.
    pub unsafe fn rearm() {
        let lo = MTIMECMP.read_volatile() as u64;
        let hi = MTIMECMP.add(1).read_volatile() as u64;
        set_deadline((hi << 32 | lo) + CYCLES_PER_TICK);
    }
}
