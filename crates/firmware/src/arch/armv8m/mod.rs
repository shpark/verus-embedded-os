//! Armv8-M Mainline port: Secure state, no FPU. The kernel runs in Handler mode
//! on MSP, tasks in unprivileged Thread mode on PSP, except for the idle task,
//! which is privileged.
//!
//! SVCall, SysTick and device interrupts share the lowest priority, so none can
//! preempt another and each kernel entry is atomic. Because of that the switch
//! happens in the handler itself, without PendSV. Faults have a higher priority,
//! so that a frame which the hardware could not stack is dealt with before the
//! exception that wanted it.
//!
//! The MPU limits what tasks can access. PSPLIM also stops a task that moves its
//! stack pointer past the end of its stack, and MSPLIM does so for the kernel.
use crate::board::timer;
use crate::tasks::{kernel_entry, Entered, Fault};
use core::arch::asm;
use kernel_core::context::{V8M_CONTROL, V8M_EXC_RETURN, V8M_SAVE_AREA, V8M_SP, V8M_SP_LIMIT};
use kernel_core::memory::{Access, Range};
use kernel_core::protect;

mod boot;
mod encode;
mod selftest;

pub use encode::{RESTORE, SAVE};

/// Words as `kernel_core::context` defines them. The rest of a context is in a
/// `Frame` on the task's stack.
#[repr(C, align(16))]
pub struct Context([usize; V8M_SAVE_AREA]);

/// What the hardware saves, at the task's stack pointer.
#[repr(C)]
struct Frame {
    r0_r3: [usize; 4],
    r12: usize,
    lr: usize,
    pc: usize,
    xpsr: usize,
}

/// The save area of the running task.
#[no_mangle]
#[link_section = ".bss.kernel"]
static mut CURRENT: *mut Context = core::ptr::null_mut();

trap_asm!(
    r#"
    .syntax unified
    .section .text.trap, "ax", %progbits
    .globl trap_entry
    .type trap_entry, %function
    .thumb_func
trap_entry:
    tst lr, #8                  @ not from Thread mode: a fault in the kernel
    beq.w fault_entry
    ldr r0, =CURRENT            @ r0 to r3 are saved by hardware, so they are free
    ldr r0, [r0]
    cmp r0, #0                  @ no task yet: a fault while booting
    beq.w fault_entry
    @ SAVE, with the save area in r0
"#,
    [0 1 2 3 4 5 6 7 8 9 10],
    r#"
    bl handle_trap              @ returns the save area of the task to run
    @ RESTORE, with the save area in r0
"#,
    [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14],
    r#"
    bx lr
    .ltorg
"#
);

/// Return to Secure Thread mode on PSP, with a basic (no FP) stack frame.
const EXC_RETURN_THREAD_PSP: usize = 0xffff_fffd;
const XPSR_THUMB: usize = 1 << 24;
const CONTROL_UNPRIVILEGED: usize = 1 << 0;
/// Thread mode uses PSP.
const CONTROL_SPSEL: usize = 1 << 1;

const SHPR2: *mut u32 = 0xE000_ED1C as *mut u32;
const SHPR3: *mut u32 = 0xE000_ED20 as *mut u32;
/// The lowest priority on every implementation, for all kernel entries but
/// faults. Those keep priority 0, which they have after reset.
const KERNEL_PRIORITY: u32 = 0xff;

const CPACR: *mut u32 = 0xE000_ED88 as *mut u32;
const NSACR: *mut u32 = 0xE000_ED8C as *mut u32;

const SHCSR: *mut u32 = 0xE000_ED24 as *mut u32;
/// MemManage, BusFault, UsageFault and SecureFault.
const SHCSR_FAULTS_ENABLE: u32 = 0b1111 << 16;
/// UsageFault, MemManage, BusFault, SVCall, SecureFault and HardFault.
const SHCSR_PENDED: u32 = 0b1111 << 12 | 0b11 << 20;

/// # Safety
/// `context` must be writable. `stack` must be unused, writable memory, with
/// 8-byte aligned ends.
pub unsafe fn init_context(context: *mut Context, stack: Range, entry: extern "C" fn() -> !, privileged: bool) {
    let frame = (stack.end as *mut Frame).sub(1);
    frame.write(Frame { r0_r3: [0; 4], r12: 0, lr: 0, pc: entry as usize & !1, xpsr: XPSR_THUMB });
    let mut words = [0; V8M_SAVE_AREA];
    words[V8M_SP] = frame as usize;
    words[V8M_SP_LIMIT] = stack.start;
    words[V8M_EXC_RETURN] = EXC_RETURN_THREAD_PSP;
    words[V8M_CONTROL] = CONTROL_SPSEL | if privileged { 0 } else { CONTROL_UNPRIVILEGED };
    context.write(Context(words));
}

pub const PROTECTION_UNIT: usize = 32;

const MPU_TYPE: *const u32 = 0xE000_ED90 as *const u32;
const MPU_CTRL: *mut u32 = 0xE000_ED94 as *mut u32;
/// On, and privileged code may use the whole default memory map besides.
const MPU_CTRL_ENABLE_PRIVDEFENA: u32 = 0b101;
const MPU_RNR: *mut usize = 0xE000_ED98 as *mut usize;
const MPU_RBAR: *mut u32 = 0xE000_ED9C as *mut u32;
const MPU_RLAR: *mut u32 = 0xE000_EDA0 as *mut u32;
const MPU_MAIR0: *mut u32 = 0xE000_EDC0 as *mut u32;
const MPU_CTRL_NS: *mut u32 = 0xE002_ED94 as *mut u32;
/// Attribute 0: normal memory, not cacheable.
const MAIR_NORMAL: u32 = 0x44;

const STACK_REGION: usize = 3;

const _: () = assert!(crate::board::CORES == 1, "this port runs on one core");

pub fn core() -> usize {
    0
}

/// # Safety
/// There is no other core to start.
pub unsafe fn start_core(core: usize) {
    unreachable!("no core {core}");
}

unsafe fn set_region(number: usize, range: Range, access: Access) {
    let words = protect::mpu(range, access);
    MPU_RNR.write_volatile(number);
    MPU_RLAR.write_volatile(0); // off, so that no mixture is ever in force
    MPU_RBAR.write_volatile(words.rbar);
    MPU_RLAR.write_volatile(words.rlar);
    asm!("dsb", "isb");
}

/// # Safety
/// Call only from the kernel, before it resumes the task with this stack.
pub unsafe fn grant_stack(stack: Range) {
    set_region(STACK_REGION, stack, Access::ReadWrite);
}

/// Start the tick and enter the first task. The vector table is already live.
///
/// # Safety
/// Call once, with interrupts masked, and with a context from `init_context`.
pub unsafe fn start(first: *mut Context, regions: &[(Range, Access); 4]) -> ! {
    // Whatever ran before may have left coprocessors on, or regions.
    CPACR.write_volatile(0);
    NSACR.write_volatile(0);
    for number in regions.len()..(MPU_TYPE.read_volatile() >> 8 & 0xff) as usize {
        MPU_RNR.write_volatile(number);
        MPU_RLAR.write_volatile(0);
    }
    // Tasks may get to Non-secure state, for example in the boot ROM of a chip.
    // There they are unprivileged too, and may access nothing.
    MPU_CTRL_NS.write_volatile(1);
    asm!("msr control_ns, {}", in(reg) CONTROL_UNPRIVILEGED);
    MPU_MAIR0.write_volatile(MAIR_NORMAL);
    for (number, &(range, access)) in regions.iter().enumerate() {
        set_region(number, range, access);
    }
    MPU_CTRL.write_volatile(MPU_CTRL_ENABLE_PRIVDEFENA);
    SHCSR.write_volatile(SHCSR.read_volatile() | SHCSR_FAULTS_ENABLE);
    SHPR2.write_volatile(SHPR2.read_volatile() | KERNEL_PRIORITY << 24);
    SHPR3.write_volatile(SHPR3.read_volatile() | KERNEL_PRIORITY << 24);
    timer::start();
    let words = &(*first).0;
    let frame = words[V8M_SP] as *const Frame;
    CURRENT = first;
    // Become the first task: Thread mode on its empty PSP. MSP is then free for
    // the kernel. From `cpsie` on, interrupts find a task running, as always.
    // Privilege goes last, because `cpsie` needs it. An interrupt in between
    // takes it away as well, since it restores CONTROL from the save area, where
    // nothing ever writes it. Then the second write has no effect.
    asm!(
        "msr psplim, {limit}",
        "msr psp, {top}",
        "msr control, {spsel}",
        "isb",
        "ldr {top}, =__stack_top",
        "msr msp, {top}",
        "dsb",
        "cpsie i",
        "msr control, {control}",
        "isb",
        "mov lr, {entry}",
        "movs r0, #0", // no kernel address for the task to see
        ".irp r, 1,2,3,4,5,6,7,8,9,10,11,12",
        "mov r\\r, r0",
        ".endr",
        "bx lr",
        limit = in(reg) words[V8M_SP_LIMIT],
        top = in(reg) frame.add(1),
        spsel = in(reg) CONTROL_SPSEL,
        control = in(reg) words[V8M_CONTROL],
        entry = in(reg) (*frame).pc | 1,
        options(noreturn)
    )
}

const CFSR: *mut u32 = 0xE000_ED28 as *mut u32;
/// In CFSR: the stack pointer went below its limit.
const STKOF: u32 = 1 << 20;
const SFSR: *mut u32 = 0xE000_EDE4 as *mut u32;
const HFSR: *mut u32 = 0xE000_ED2C as *mut u32;
const MMFAR: *const usize = 0xE000_ED34 as *const usize;
const BFAR: *const usize = 0xE000_ED38 as *const usize;

fn exception_number() -> usize {
    let ipsr: usize;
    // SAFETY: only reads a special register.
    unsafe { asm!("mrs {}, ipsr", out(reg) ipsr) };
    ipsr
}

#[no_mangle]
extern "C" fn kernel_fault() -> ! {
    #[link_section = ".bss.kernel"]
    static mut REPORTING: bool = false;
    // SAFETY: reads the fault status. Interrupts are off, so only another fault gets here again.
    // Not if the first one was a HardFault, as it is before the first task and after a panic:
    // then the CPU locks up at the second.
    let cfsr = unsafe {
        if REPORTING {
            crate::board::crash(2);
        }
        REPORTING = true;
        CFSR.read_volatile()
    };
    let what = if cfsr & STKOF != 0 { "stack overflow" } else { "fault" };
    panic!("{what}: exception={} cfsr={cfsr:#x}", exception_number());
}

/// What a fault of the running task was about. Clears the fault status.
unsafe fn take_fault() -> Fault {
    const IACCVIOL: u32 = 1 << 0;
    const DACCVIOL: u32 = 1 << 1;
    const MMARVALID: u32 = 1 << 7;
    const PRECISERR: u32 = 1 << 9;
    const BFARVALID: u32 = 1 << 15;
    const UNDEFINSTR_INVSTATE: u32 = 0b11 << 16;
    /// Stacking or unstacking failed, so there is no frame to read.
    const NO_FRAME: u32 = 0b11 << 3 | 0b11 << 11 | STKOF;

    let cfsr = CFSR.read_volatile();
    let address = if cfsr & MMARVALID != 0 {
        Some(MMFAR.read_volatile())
    } else if cfsr & BFARVALID != 0 {
        Some(BFAR.read_volatile())
    } else {
        None
    };
    CFSR.write_volatile(cfsr);
    HFSR.write_volatile(HFSR.read_volatile());
    let sfsr = SFSR.read_volatile();
    SFSR.write_volatile(sfsr);
    // Without room on the stack, one instruction can cause two faults, or a fault
    // and a system call. What is still pending must not count against the next task.
    SHCSR.write_volatile(SHCSR.read_volatile() & !SHCSR_PENDED);

    let what = if sfsr != 0 {
        "left Secure state"
    } else if cfsr & STKOF != 0 {
        "stack overflow"
    } else if cfsr & IACCVIOL != 0 {
        "cannot execute"
    } else if cfsr & (DACCVIOL | PRECISERR) != 0 {
        "cannot access"
    } else if cfsr & UNDEFINSTR_INVSTATE != 0 {
        "illegal instruction"
    } else if cfsr & NO_FRAME != 0 {
        "bad stack pointer"
    } else {
        "exception"
    };
    let pc = if cfsr & NO_FRAME != 0 || !has_frame(CURRENT) { 0 } else { pc(CURRENT) };
    Fault { what, pc, address }
}

#[no_mangle]
unsafe extern "C" fn handle_trap() -> *mut Context {
    const SVCALL: usize = 11;
    const SYSTICK: usize = 15;
    let exception = exception_number();
    if exception < SVCALL {
        CURRENT = kernel_entry(Entered::Fault(take_fault()));
        return CURRENT;
    }
    if !has_frame(CURRENT) {
        // Stop the task. A tick or device interrupt then comes from the next one.
        let what = "stack pointer outside of the stack";
        CURRENT = kernel_entry(Entered::Fault(Fault { what, pc: 0, address: Some((*CURRENT).0[V8M_SP]) }));
        if exception == SVCALL {
            return CURRENT;
        }
    }
    let why = match exception {
        SVCALL => {
            let [a, b, c, number] = (*frame(CURRENT)).r0_r3;
            Entered::Syscall { number, args: [a, b, c] }
        }
        SYSTICK if !timer::ack() => return CURRENT,
        SYSTICK => Entered::Tick,
        n => Entered::Interrupt(n - 16),
    };
    CURRENT = kernel_entry(why);
    CURRENT
}

pub fn syscall(number: usize, [mut a, mut b, c]: [usize; 3]) -> [usize; 2] {
    // SAFETY: the trap handler preserves every register but the results.
    unsafe { asm!("svc #0", in("r3") number, inout("r0") a, inout("r1") b, in("r2") c) };
    [a, b]
}

/// Whether the hardware saved a frame on the running task's own stack. Anywhere
/// else, another task could change it, and with it what this task does.
unsafe fn has_frame(context: *mut Context) -> bool {
    let stack = crate::tasks::running_stack();
    let sp = (*context).0[V8M_SP];
    (*context).0[V8M_EXC_RETURN] == EXC_RETURN_THREAD_PSP
        && stack.start <= sp
        && sp <= stack.end - size_of::<Frame>()
}

/// Valid if `has_frame` was true when the task entered the kernel.
unsafe fn frame(context: *mut Context) -> *mut Frame {
    (*context).0[V8M_SP] as *mut Frame
}

/// # Safety
/// `context` must be that of a task inside `syscall`.
pub unsafe fn set_result(context: *mut Context, [a, b]: [usize; 2]) {
    (*frame(context)).r0_r3[0] = a;
    (*frame(context)).r0_r3[1] = b;
}

/// # Safety
/// `context` must be that of a task with a complete frame.
pub unsafe fn pc(context: *mut Context) -> usize {
    (*frame(context)).pc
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
