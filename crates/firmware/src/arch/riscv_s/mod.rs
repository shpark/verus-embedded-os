//! RISC-V port for RV64 under an SBI firmware such as OpenSBI, no FPU. The kernel runs
//! in S-mode, tasks in U-mode, except for the idle task. For M-mode see `../riscv`.
//!
//! `sscratch` points to the save area of the running task, and is 0 while the
//! kernel runs, so a fault in the kernel is recognised. Hardware keeps
//! interrupts masked until `sret`, so a kernel entry is never preempted. Page
//! tables limit what tasks can access: see `mmu`.
use crate::board::{irq, timer};
use crate::console::in_kernel;
use crate::tasks::{interrupted, kernel_entry, running_stack, serve, Entered, Fault};
use core::arch::asm;
use kernel_core::context::{PC, SAVE_AREA, STATUS};
use kernel_core::memory::{Access, Range};

mod boot;
#[path = "../riscv/encode.rs"]
mod encode;
mod mmu;
#[path = "../riscv/selftest.rs"]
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
    # Go on with these page tables. Without an ASID, forget all translations.
    .macro SWITCH_TO space
    ld t0, \space
    csrw satp, t0
    sfence.vma
    .endm

    .section .text.trap, "ax", @progbits # on a page that tasks have no access to
    .balign 4
trap_vector:
    csrrw t6, sscratch, t6
    beqz t6, 1f                 # trapped in the kernel itself
    # SAVE, with the save area in t6
"#,
    [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35],
    r#"
    csrw sscratch, zero
    SWITCH_TO KERNEL_SPACE
    .option push
    .option norelax
    la gp, __global_pointer$    # the task may have changed it
    .option pop
    la sp, __stack_top
    call handle_trap
    .globl resume
resume:                         # a0 = save area of the task to run
    sc.w zero, zero, (a0)       # another task's lr must not pair with this task's sc
    ld t0, {status}*8(a0)
    andi t0, t0, {privileged}
    bnez t0, 2f                 # the idle task keeps the tables of the kernel
    SWITCH_TO TASK_SPACE
2:  mv t6, a0
    # RESTORE, with the save area in t6
"#,
    [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35],
    r#"
    sret

1:  lla t0, early_trap          # a second fault just exits
    csrw stvec, t0
    SWITCH_TO KERNEL_SPACE
    .option push
    .option norelax
    la gp, __global_pointer$
    .option pop
    la sp, __stack_top          # sp may be the problem, so start afresh
    call kernel_fault
"#,
    status = const STATUS,
    privileged = const SSTATUS_SPP,
);

extern "C" {
    fn trap_vector();
    fn resume(context: *mut Context) -> !;
}

const _: () = assert!(crate::board::CORES == 1, "this port runs on one core");

/// Whichever hart the firmware chose.
pub fn core() -> usize {
    0
}

/// # Safety
/// There is no other core to start.
pub unsafe fn start_core(core: usize) {
    unreachable!("no core {core}");
}

const SSTATUS_SPP: usize = 1 << 8;
const SSTATUS_SPIE: usize = 1 << 5;
/// U-mode has 64 bits.
const SSTATUS_UXL_64: usize = 2 << 32;

const INTERRUPT: usize = 1 << (usize::BITS - 1);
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
    words[STATUS] = SSTATUS_SPIE | SSTATUS_UXL_64 | if privileged { SSTATUS_SPP } else { 0 };
    context.write(Context(words));
}

pub const PROTECTION_UNIT: usize = mmu::PAGE;

#[link_section = ".bss.kernel"]
static mut STACK: Range = Range { start: 0, end: 0 };

/// # Safety
/// Call only from the kernel, before it resumes the task with this stack.
pub unsafe fn grant_stack(stack: Range) {
    mmu::swap_stack(STACK, stack);
    STACK = stack;
}

/// # Safety
/// Call once, with interrupts off, and with a context from `init_context`.
pub unsafe fn start(first: *mut Context, regions: &[(Range, Access); 4]) -> ! {
    extern "C" {
        static __image_start: u8;
        static __app_end: u8;
    }
    let image = Range { start: &raw const __image_start as usize, end: &raw const __app_end as usize };
    mmu::enable(image, regions);
    STACK = regions[3].0;
    timer::start();
    asm!(
        "csrw scounteren, zero", // no counters for tasks
        "csrw sscratch, zero",
        "csrw stvec, {vec}", // direct mode
        vec = in(reg) trap_vector as *const () as usize,
    );
    resume(first)
}

/// `scause`, `sepc` and `stval`.
fn trap_registers() -> (usize, usize, usize) {
    let (cause, pc, value): (usize, usize, usize);
    // SAFETY: only reads trap CSRs.
    unsafe {
        asm!("csrr {}, scause", "csrr {}, sepc", "csrr {}, stval", out(reg) cause, out(reg) pc, out(reg) value)
    };
    (cause, pc, value)
}

#[no_mangle]
extern "C" fn kernel_fault() -> ! {
    let (cause, pc, value) = trap_registers();
    panic!("fault: scause={cause:#x} sepc={pc:#x} stval={value:#x}");
}

#[no_mangle]
unsafe extern "C" fn handle_trap() -> *mut Context {
    let (cause, pc, value) = trap_registers();
    let fault = |what, address| Entered::Fault(Fault { what, pc, address });
    if cause & INTERRUPT != 0 {
        let Some(line) = irq::claim(cause & !INTERRUPT) else { return interrupted() };
        return serve(line);
    }
    let address = Some(value);
    kernel_entry(match cause {
        CAUSE_ECALL_U => {
            let words = &mut (*interrupted()).0;
            words[PC] += 4; // resume after the ecall
            Entered::Syscall { number: words[A7], args: [words[A0], words[A0 + 1], words[A0 + 2]] }
        }
        0 | 1 | 12 => fault("cannot execute", address),
        2 => fault("illegal instruction", None),
        6 | 7 | 15 if (*interrupted()).0[SP] < running_stack().start => fault("stack overflow", address),
        3 => fault("breakpoint", None),
        4 | 5 | 13 => fault("cannot read", address),
        6 | 7 | 15 => fault("cannot write", address),
        _ => panic!("trap: scause={cause:#x} sepc={pc:#x} stval={value:#x}"),
    })
}

pub fn syscall(number: usize, [mut a, mut b, c]: [usize; 3]) -> [usize; 2] {
    // From S-mode, `ecall` would ask the firmware for something else.
    assert!(!in_kernel(), "system call from the kernel");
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
    // SAFETY: clears sstatus.SIE only.
    unsafe { asm!("csrci sstatus, 2") };
}

pub fn wait_for_interrupt() {
    // SAFETY: wfi only pauses the hart.
    unsafe { asm!("wfi") };
}
