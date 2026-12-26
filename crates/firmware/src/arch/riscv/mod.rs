//! RISC-V port for RV32 and RV64, no FPU. The kernel runs in M-mode, tasks in
//! U-mode, except for the idle task.
//!
//! `mscratch` points to the save area of the running task, and is 0 while the
//! kernel runs, so a fault in the kernel is recognised. Hardware keeps
//! interrupts masked until `mret`, so a kernel entry is never preempted. PMP
//! limits what tasks can access; it does not apply to M-mode.
use crate::board::{irq, pmp, timer, FAULT_ADDRESS};
use crate::tasks::{interrupted, kernel_entry, running_stack, serve, Entered, Fault};
use core::arch::asm;
use kernel_core::context::{PC, SAVE_AREA, STATUS};
use kernel_core::memory::{napot, Access, Range};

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
    .balign 256                 # some chips have only vectored mode
trap_vector:                    # exceptions enter at the first, interrupt n at the nth
    .option push
    .option norvc
    .rept 32
    j trap_entry
    .endr
    .option pop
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
    .if {atomics}
    sc.w zero, zero, (a0)       # another task's lr must not pair with this task's sc
    .endif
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
"#,
    atomics = const cfg!(target_feature = "a") as usize,
);

extern "C" {
    fn trap_vector();
    fn resume(context: *mut Context) -> !;
}

const MSTATUS_MPP_M: usize = 0b11 << 11;
const MSTATUS_MPIE: usize = 1 << 7;
/// `wfi` is illegal in U-mode.
const MSTATUS_TW: usize = 1 << 21;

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
    words[STATUS] = MSTATUS_MPIE | MSTATUS_TW | if privileged { MSTATUS_MPP_M } else { 0 };
    context.write(Context(words));
}

/// The smallest region of the most coarse PMP that we know.
pub const PROTECTION_UNIT: usize = 32;

const PMP_POWER_OF_TWO: u8 = 0b11 << 3;
/// `pmpaddr` for all of the address space.
const EVERYTHING: usize = if usize::BITS == 32 { usize::MAX >> 3 } else { usize::MAX >> 10 };

/// One entry for each region, the stack first. The lowest entry that matches
/// decides. What none matches is denied to U-mode, but a chip may have fixed
/// entries behind ours, so the last one denies the rest where the board asks for it.
unsafe fn protect(regions: &[(Range, Access); 4]) {
    let [(text, a), (rodata, b), (data, c), (stack, d)] = *regions;
    let [read, write, execute] = pmp::READ_WRITE_EXECUTE;
    let config = |access| {
        PMP_POWER_OF_TWO
            | match access {
                Access::Code => read | execute,
                Access::Read => read,
                Access::ReadWrite => read | write,
            }
    };
    let rest = if pmp::DENY_REST { PMP_POWER_OF_TWO } else { 0 };
    let entries = u64::from_le_bytes([config(d), config(a), config(b), config(c), rest, 0, 0, 0]);
    let addresses = [napot(stack), napot(text), napot(rodata), napot(data), EVERYTHING];
    let mut found = [0usize; 5];
    let (low, high): (usize, usize);
    asm!("csrw pmpaddr0, {}", "csrw pmpaddr1, {}", "csrw pmpaddr2, {}", "csrw pmpaddr3, {}", "csrw pmpaddr4, {}",
        in(reg) addresses[0], in(reg) addresses[1], in(reg) addresses[2], in(reg) addresses[3], in(reg) addresses[4]);
    #[cfg(target_pointer_width = "64")]
    asm!("csrw pmpcfg0, {0}", "csrw pmpcfg2, zero", "csrr {0}, pmpcfg0", "li {1}, 0",
        inout(reg) entries as usize => low, out(reg) high);
    #[cfg(target_pointer_width = "32")]
    asm!("csrw pmpcfg0, {0}", "csrw pmpcfg1, {1}", "csrw pmpcfg2, zero", "csrw pmpcfg3, zero", "csrr {0}, pmpcfg0", "csrr {1}, pmpcfg1",
        inout(reg) entries as usize => low, inout(reg) (entries >> 32) as usize => high);
    asm!("csrr {}, pmpaddr0", "csrr {}, pmpaddr1", "csrr {}, pmpaddr2", "csrr {}, pmpaddr3", "csrr {}, pmpaddr4",
        out(reg) found[0], out(reg) found[1], out(reg) found[2], out(reg) found[3], out(reg) found[4]);
    // Entries may be locked, or the chip may lack what we use. Some chips clear
    // the bits below their smallest region, which say nothing.
    let same = found.iter().zip(&addresses).all(|(found, address)| found | 3 == address | 3);
    let config_found = low as u64 | (high as u64) << 32;
    assert!(same && config_found == entries, "PMP: {found:x?} {config_found:#x}");
}

/// # Safety
/// Call only from the kernel, before it resumes the task with this stack.
pub unsafe fn grant_stack(stack: Range) {
    asm!("csrw pmpaddr0, {}", in(reg) napot(stack));
}

/// # Safety
/// Call once, with interrupts off, and with a context from `init_context`.
pub unsafe fn start(first: *mut Context, regions: &[(Range, Access); 4]) -> ! {
    protect(regions);
    timer::start();
    asm!(
        "csrw mscratch, zero",
        "csrw mtvec, {vec}",
        vec = in(reg) trap_vector as *const () as usize | 1,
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
    if cause & INTERRUPT != 0 {
        let Some(line) = irq::claim(cause & !INTERRUPT) else { return interrupted() };
        return serve(line);
    }
    let address = FAULT_ADDRESS.then_some(value);
    kernel_entry(match cause {
        CAUSE_ECALL_U => {
            let words = &mut (*interrupted()).0;
            words[PC] += 4; // resume after the ecall
            Entered::Syscall { number: words[A7], args: [words[A0], words[A0 + 1], words[A0 + 2]] }
        }
        0 | 1 => fault("cannot execute", address),
        2 => fault("illegal instruction", None),
        // Not every chip tells the address, from which one could see it too.
        6 | 7 if (*interrupted()).0[SP] < running_stack().start => fault("stack overflow", address),
        3 => fault("breakpoint", None),
        4 | 5 => fault("cannot read", address),
        6 | 7 => fault("cannot write", address),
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
