//! Armv8-A AArch64 port, no FP/SIMD. The kernel runs at EL1, tasks at EL0,
//! except for the idle task.
//!
//! The kernel uses `SP_EL1`, and tasks `SP_EL0`. While a task runs, `SP_EL1`
//! points to its save area. An exception switches to it by itself, and the
//! vector it takes tells a task from the kernel, so a fault in the kernel is
//! recognised directly. Interrupts stay masked from exception entry to `eret`.
use crate::board::{irq, timer, CORES};
use crate::tasks::{interrupted, kernel_entry, serve, Entered, Fault};
use core::arch::asm;
use kernel_core::context::{ARM64_SAVE_AREA, PC, STATUS};
use kernel_core::memory::{Access, Range};

mod boot;
mod encode;
mod mmu;
mod selftest;

pub use boot::start_core;
pub use encode::{RESTORE, SAVE};

/// The executing core. Only for the kernel: this is a fault in a task.
pub fn core() -> usize {
    let mpidr: usize;
    // SAFETY: only reads an identification register.
    unsafe { asm!("mrs {}, mpidr_el1", out(reg) mpidr, options(nomem, nostack, preserves_flags)) };
    mpidr & 0xff
}

/// Words as `kernel_core::context` defines them.
#[repr(C, align(16))]
pub struct Context([usize; ARM64_SAVE_AREA]);

const SP: usize = 31;

trap_asm!(
    r#"
    .section .text.vectors, "ax", @progbits
    .macro VECTOR target
    .balign 0x80
    b \target
    .endm
    .balign 0x800
    .globl vectors
vectors:
    VECTOR sync_entry           // from the idle task: EL1 on SP_EL0
    VECTOR irq_entry
    VECTOR kernel_trap
    VECTOR kernel_trap
    .rept 4                     // from the kernel: EL1 on SP_EL1
    VECTOR kernel_trap
    .endr
    VECTOR sync_entry           // from a task: EL0
    VECTOR irq_entry
    .rept 6
    VECTOR kernel_trap
    .endr

    // Save the context of the task, with the save area in sp, then call.
    .macro ENTER handler
"#,
    [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38],
    r#"
    bl own_stack
    bl \handler
    b resume
    .endm

sync_entry:
    ENTER handle_sync
irq_entry:
    ENTER handle_irq
    .globl resume
resume:                         // x0 = save area of the task to run
    mov sp, x0
    // RESTORE, with the save area in sp
"#,
    [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38],
    r#"
    eret

kernel_trap:                    // SP_EL1 may be the problem, so start afresh
    bl own_stack
    mrs x0, tpidr_el1           // nonzero: this fault hit the report of another
    cbnz x0, 1f
    mov x0, #1
    msr tpidr_el1, x0
    bl kernel_fault
1:  b board_abort
"#
);

extern "C" {
    fn resume(context: *mut Context) -> !;
}

/// All exceptions unmasked. EL1 is on SP_EL0 like EL0.
const SPSR_EL0T: usize = 0b0000;
const SPSR_EL1T: usize = 0b0100;

/// # Safety
/// `context` must be writable. `stack` must be unused memory, with 16-byte aligned ends.
pub unsafe fn init_context(context: *mut Context, stack: Range, entry: extern "C" fn() -> !, privileged: bool) {
    let mut words = [0; ARM64_SAVE_AREA];
    words[SP] = stack.end;
    words[PC] = entry as usize;
    words[STATUS] = if privileged { SPSR_EL1T } else { SPSR_EL0T };
    context.write(Context(words));
}

pub const PROTECTION_UNIT: usize = mmu::PAGE;

#[link_section = ".bss.kernel"]
static mut GRANTED: [Range; CORES] = [Range { start: 0, end: 0 }; CORES];

/// The stack that the executing core has granted.
fn granted() -> *mut Range {
    (&raw mut GRANTED).cast::<Range>().wrapping_add(core())
}

/// # Safety
/// Call only from the kernel, before it resumes the task with this stack.
pub unsafe fn grant_stack(stack: Range) {
    mmu::swap_stack(*granted(), stack);
    *granted() = stack;
}

/// Boot code installed the vectors.
///
/// # Safety
/// Call once on each core, with interrupts off, and with a context from `init_context`.
pub unsafe fn start(first: *mut Context, regions: &[(Range, Access); 4]) -> ! {
    extern "C" {
        static __text_start: u8;
        static __app_end: u8;
    }
    let image = Range { start: &raw const __text_start as usize, end: &raw const __app_end as usize };
    mmu::enable(image, regions);
    *granted() = regions[3].0;
    timer::start();
    resume(first)
}

/// `esr_el1`, `elr_el1` and `far_el1`.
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
    panic!("fault: esr={esr:#x} elr={elr:#x} far={far:#x}");
}

/// Handle an interrupt of a task.
#[no_mangle]
unsafe extern "C" fn handle_irq() -> *mut Context {
    let Some(line) = irq::claim() else { return interrupted() };
    serve(line)
}

/// Handle a system call or fault of a task.
#[no_mangle]
unsafe extern "C" fn handle_sync() -> *mut Context {
    const WRITE: usize = 1 << 6;
    let (esr, pc, far) = syndrome();
    let fault = |what, address| Entered::Fault(Fault { what, pc, address });
    kernel_entry(match esr >> 26 & 0x3f {
        0x15 => {
            let words = &(*interrupted()).0;
            Entered::Syscall { number: words[8], args: [words[0], words[1], words[2]] }
        }
        0x00 | 0x0e | 0x18 => fault("illegal instruction", None),
        0x20 | 0x21 | 0x22 => fault("cannot execute", Some(far)),
        0x24 | 0x25 if esr & WRITE != 0 => fault("cannot write", Some(far)),
        0x24 | 0x25 => fault("cannot read", Some(far)),
        0x26 => fault("misaligned stack pointer", None),
        0x07 => fault("floating point is not available", None),
        0x3c => fault("breakpoint", None),
        _ => fault("unexpected exception", None),
    })
}

pub fn syscall(number: usize, [mut a, mut b, c]: [usize; 3]) -> [usize; 2] {
    // SAFETY: the trap handler preserves every register but the results.
    unsafe { asm!("svc #0", in("x8") number, inout("x0") a, inout("x1") b, in("x2") c) };
    [a, b]
}

/// # Safety
/// `context` must be that of a task inside `syscall`.
pub unsafe fn set_result(context: *mut Context, [a, b]: [usize; 2]) {
    (*context).0[0] = a;
    (*context).0[1] = b;
}

/// # Safety
/// `context` must be initialised.
pub unsafe fn pc(context: *mut Context) -> usize {
    (*context).0[PC]
}

/// Mask interrupts for good; used when panicking.
pub fn mask_interrupts() {
    // SAFETY: sets PSTATE.I and PSTATE.F only.
    unsafe { asm!("msr daifset, #3") };
}

pub fn wait_for_interrupt() {
    // SAFETY: wfi only pauses the core.
    unsafe { asm!("wfi") };
}
