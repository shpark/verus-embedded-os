//! RISC-V port for RV32 and RV64, no FPU. The kernel runs in M-mode, tasks in
//! U-mode, except for the idle task.
//!
//! `mscratch` points to the save area of the running task, and is 0 while the
//! kernel runs, so a fault in the kernel is recognised. Hardware keeps
//! interrupts masked until `mret`, so a kernel entry is never preempted. PMP
//! limits what tasks can access; it does not apply to M-mode.
use crate::board::{irq, timer};
use crate::tasks::{interrupted, kernel_entry, Entered, Fault};
use core::arch::asm;
use kernel_core::context::{PC, SAVE_AREA, STATUS};
use kernel_core::memory::{Access, Range};

mod boot;
mod encode;
mod selftest;

pub use encode::{RESTORE, SAVE};

const XB: usize = core::mem::size_of::<usize>();

/// Words as `kernel_core::context` defines them.
#[repr(C, align(16))]
pub struct Context([usize; SAVE_AREA]);

const SP: usize = 2;
const GP: usize = 3;
const A0: usize = 10;
const A7: usize = 17;

trap_asm!(
    r#"
    .section .text.trap, "ax", @progbits
    .balign 4
    .globl trap_entry
trap_entry:
    csrrw t6, mscratch, t6
    beqz t6, 1f                 # trapped in the kernel itself
    # SAVE, with the save area in t6
"#,
    [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35],
    r#"
    csrw mscratch, zero
    .option push
    .option norelax
    la gp, __global_pointer$    # the task may have changed it
    .option pop
    la sp, __stack_top
    call handle_trap
    .globl resume
resume:                         # a0 = save area of the task to run
    sc.w zero, zero, (a0)       # another task's lr must not pair with this task's sc
    mv t6, a0
    # RESTORE, with the save area in t6
"#,
    [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35],
    r#"
    mret

1:  .option push
    .option norelax
    la gp, __global_pointer$
    .option pop
    la sp, __stack_top          # sp may be the problem, so start afresh
    la t0, early_trap           # a second fault just exits
    csrw mtvec, t0
    call kernel_fault
"#
);

extern "C" {
    fn trap_entry();
    fn resume(context: *mut Context) -> !;
}

const MSTATUS_MPP_M: usize = 0b11 << 11;
const MSTATUS_MPIE: usize = 1 << 7;
const MIE_MTIE: usize = 1 << 7;
const MIE_MEIE: usize = 1 << 11;

const INTERRUPT: usize = 1 << (usize::BITS - 1);
const CAUSE_TIMER: usize = INTERRUPT | 7;
const CAUSE_EXTERNAL: usize = INTERRUPT | 11;
const CAUSE_ECALL_U: usize = 8;

/// # Safety
/// `context` must be writable. `stack` must be unused memory, with 16-byte aligned ends.
pub unsafe fn init_context(context: *mut Context, stack: Range, entry: extern "C" fn() -> !, privileged: bool) {
    extern "C" {
        #[link_name = "__global_pointer$"]
        static GLOBAL_POINTER: u8;
    }
    let mut words = [0; SAVE_AREA];
    words[SP] = stack.end;
    words[GP] = &raw const GLOBAL_POINTER as usize;
    words[PC] = entry as usize;
    words[STATUS] = MSTATUS_MPIE | if privileged { MSTATUS_MPP_M } else { 0 };
    context.write(Context(words));
}

/// PMP matches addresses shifted right by 2.
pub const PROTECTION_UNIT: usize = 4;

const PMP_READ: usize = 1;
const PMP_WRITE: usize = 2;
const PMP_EXECUTE: usize = 4;
/// Matches from the address in the entry before up to the one in this entry.
const PMP_TOP_OF_RANGE: usize = 1 << 3;

/// Each region takes two entries: one that is off, for its start, and one for
/// its end. The stack comes first. What no entry matches is denied to U-mode.
unsafe fn protect(regions: &[(Range, Access); 4]) {
    let [(text, a), (rodata, b), (data, c), (stack, d)] = *regions;
    let mut config = [0u8; 8];
    for (i, access) in [d, a, b, c].into_iter().enumerate() {
        let allowed = match access {
            Access::Code => PMP_READ | PMP_EXECUTE,
            Access::Read => PMP_READ,
            Access::ReadWrite => PMP_READ | PMP_WRITE,
        };
        config[2 * i + 1] = (PMP_TOP_OF_RANGE | allowed) as u8;
    }
    grant_stack(stack);
    asm!("csrw pmpaddr2, {}", "csrw pmpaddr3, {}", in(reg) text.start >> 2, in(reg) text.end >> 2);
    asm!("csrw pmpaddr4, {}", "csrw pmpaddr5, {}", in(reg) rodata.start >> 2, in(reg) rodata.end >> 2);
    asm!("csrw pmpaddr6, {}", "csrw pmpaddr7, {}", in(reg) data.start >> 2, in(reg) data.end >> 2);
    #[cfg(target_pointer_width = "64")]
    asm!("csrw pmpcfg0, {}", in(reg) u64::from_le_bytes(config));
    #[cfg(target_pointer_width = "32")]
    {
        let [a, b, c, d, e, f, g, h] = config;
        asm!("csrw pmpcfg0, {}", "csrw pmpcfg1, {}",
            in(reg) u32::from_le_bytes([a, b, c, d]), in(reg) u32::from_le_bytes([e, f, g, h]));
    }
    asm!("sfence.vma");
}

/// # Safety
/// Call only from the kernel, before it resumes the task with this stack.
pub unsafe fn grant_stack(stack: Range) {
    // The fence is for cores that cache PMP decisions with address translations.
    asm!("csrw pmpaddr0, {}", "csrw pmpaddr1, {}", "sfence.vma", in(reg) stack.start >> 2, in(reg) stack.end >> 2);
}

/// # Safety
/// Call once, with interrupts off, and with a context from `init_context`.
pub unsafe fn start(first: *mut Context, regions: &[(Range, Access); 4]) -> ! {
    protect(regions);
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

/// `mcause`, `mepc` and `mtval`.
fn trap_registers() -> (usize, usize, usize) {
    let (cause, pc, value): (usize, usize, usize);
    // SAFETY: only reads trap CSRs.
    unsafe {
        asm!("csrr {}, mcause", "csrr {}, mepc", "csrr {}, mtval", out(reg) cause, out(reg) pc, out(reg) value)
    };
    (cause, pc, value)
}

#[no_mangle]
extern "C" fn kernel_fault() -> ! {
    let (cause, pc, value) = trap_registers();
    panic!("fault: mcause={cause:#x} mepc={pc:#x} mtval={value:#x}");
}

#[no_mangle]
unsafe extern "C" fn handle_trap() -> *mut Context {
    let (cause, pc, value) = trap_registers();
    let fault = |what, address| Entered::Fault(Fault { what, pc, address });
    kernel_entry(match cause {
        CAUSE_TIMER => {
            if !timer::ack() {
                return interrupted();
            }
            Entered::Tick
        }
        CAUSE_EXTERNAL => {
            let Some(line) = irq::claim() else { return interrupted() };
            let next = kernel_entry(Entered::Interrupt(line));
            irq::complete(line);
            return next;
        }
        CAUSE_ECALL_U => {
            let words = &mut (*interrupted()).0;
            words[PC] += 4; // resume after the ecall
            Entered::Syscall { number: words[A7], args: [words[A0], words[A0 + 1], words[A0 + 2]] }
        }
        0 | 1 => fault("cannot execute", Some(value)),
        2 => fault("illegal instruction", None),
        3 => fault("breakpoint", None),
        4 | 5 => fault("cannot read", Some(value)),
        6 | 7 => fault("cannot write", Some(value)),
        _ => panic!("trap: mcause={cause:#x} mepc={pc:#x} mtval={value:#x}"),
    })
}

pub fn syscall(number: usize, [mut a, mut b, c]: [usize; 3]) -> [usize; 2] {
    // SAFETY: the trap handler preserves every register but the results.
    unsafe { asm!("ecall", in("a7") number, inout("a0") a, inout("a1") b, in("a2") c) };
    [a, b]
}

/// # Safety
/// `context` must be that of a task inside `syscall`.
pub unsafe fn set_result(context: *mut Context, [a, b]: [usize; 2]) {
    (*context).0[A0] = a;
    (*context).0[A0 + 1] = b;
}

/// # Safety
/// `context` must be initialised.
pub unsafe fn pc(context: *mut Context) -> usize {
    (*context).0[PC]
}

/// Mask interrupts for good; used when panicking.
pub fn mask_interrupts() {
    // SAFETY: clears mstatus.MIE only.
    unsafe { asm!("csrci mstatus, 8") };
}

pub fn wait_for_interrupt() {
    // SAFETY: wfi only pauses the hart.
    unsafe { asm!("wfi") };
}
