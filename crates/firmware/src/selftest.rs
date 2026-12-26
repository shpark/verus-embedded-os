//! Context switch self-test.
//!
//! Two tasks keep a distinct constant in every register and re-check them
//! forever while the timer preempts them. A third yields until enough ticks
//! have passed, then checks that both made progress. A corrupted register
//! executes `ebreak`, which the trap handler reports as a panic.
use crate::{qemu, tasks, trap, uart};
use core::arch::global_asm;
use core::fmt::Write;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const TEST_TICKS: u32 = 200;

#[no_mangle]
static REG_LOOPS_A: AtomicU32 = AtomicU32::new(0);
#[no_mangle]
static REG_LOOPS_B: AtomicU32 = AtomicU32::new(0);

global_asm!(
    r#"
    .macro EACH_REG m, seed
    .irp r, 4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31
    \m \r, \seed
    .endr
    .endm
    .macro FILL r, seed
    li x\r, \seed + \r
    .endm
    .macro CHECK r, seed
    li ra, \seed + \r
    bne x\r, ra, reg_bad
    .endm

    .macro REG_TASK name, seed, counter
    .globl \name
\name:
    mv ra, sp                   # keep sp in memory to check it too
    addi sp, sp, -16
    sw ra, 12(sp)
    EACH_REG FILL, \seed
1:  EACH_REG CHECK, \seed
    lw ra, 12(sp)
    addi ra, ra, -16
    bne ra, sp, reg_bad
    la t6, \counter             # count one loop, then refill t6
    lw ra, 0(t6)
    addi ra, ra, 1
    sw ra, 0(t6)
    li t6, \seed + 31
    j 1b
    .endm

    .section .text.selftest, "ax", @progbits
    REG_TASK reg_task_a, 0x5a5a1000, REG_LOOPS_A
    REG_TASK reg_task_b, 0xa5a52000, REG_LOOPS_B
reg_bad:
    ebreak
    j reg_bad
"#
);

extern "C" {
    fn reg_task_a() -> !;
    fn reg_task_b() -> !;
}
extern "C" fn task_a() -> ! {
    unsafe { reg_task_a() }
}
extern "C" fn task_b() -> ! {
    unsafe { reg_task_b() }
}

extern "C" fn monitor() -> ! {
    while tasks::ticks() < TEST_TICKS {
        trap::yield_now();
    }
    let (a, b) = (REG_LOOPS_A.load(Relaxed), REG_LOOPS_B.load(Relaxed));
    assert!(a > 0 && b > 0, "a task never ran: a={a} b={b}");
    let _ = writeln!(uart::Uart, "verus-kernel: context switch ok");
    qemu::exit(0)
}

/// # Safety
/// Call once from boot code, with interrupts off.
pub unsafe fn run() -> ! {
    tasks::run(&[task_a, task_b, monitor])
}
