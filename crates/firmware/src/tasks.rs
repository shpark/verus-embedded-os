//! Glue between the architecture layer and the verified scheduler: task
//! stacks, saved contexts, and system calls.
use crate::arch::{self, Frame};
use core::cell::UnsafeCell;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use kernel_core::sched::{Event, Kernel, IDLE};
use kernel_core::types::{Priority, MAX_TASKS};

const STACK_SIZE: usize = 4096;

const SYS_YIELD: usize = 0;
const SYS_SLEEP: usize = 1;

pub type Entry = extern "C" fn() -> !;

#[repr(C, align(16))]
struct Stack([u8; STACK_SIZE]);

struct Table {
    frames: [*mut Frame; MAX_TASKS],
    current: usize,
    kernel: Option<Kernel>,
}

/// Data touched only by boot code and trap handlers, which never overlap.
struct KernelCell<T>(UnsafeCell<T>);
// SAFETY: single hart, and every access runs with interrupts masked.
unsafe impl<T> Sync for KernelCell<T> {}

static STACKS: KernelCell<[Stack; MAX_TASKS]> =
    KernelCell(UnsafeCell::new([const { Stack([0; STACK_SIZE]) }; MAX_TASKS]));
static TABLE: KernelCell<Table> =
    KernelCell(UnsafeCell::new(Table { frames: [null_mut(); MAX_TASKS], current: IDLE, kernel: None }));
static TICKS: AtomicU32 = AtomicU32::new(0);

extern "C" fn idle() -> ! {
    loop {
        arch::wait_for_interrupt();
    }
}

unsafe fn new_frame(index: usize, entry: Entry) -> *mut Frame {
    let top = STACKS.0.get().cast::<Stack>().add(index + 1).cast::<u8>();
    arch::init_frame(top, entry)
}

/// Create the tasks, given as (priority, entry), and run the scheduler's first choice.
///
/// # Safety
/// Call once from boot code, with interrupts off.
pub unsafe fn run(tasks: &[(usize, Entry)]) -> ! {
    let table = &mut *TABLE.0.get();
    let mut kernel = Kernel::new();
    table.frames[IDLE] = new_frame(IDLE, idle);
    for &(level, entry) in tasks {
        let priority = Priority::new(level).expect("priority out of range");
        let id = kernel.add_task(priority).expect("too many tasks");
        table.frames[id.index] = new_frame(id.index, entry);
    }
    table.current = kernel.start().index;
    table.kernel = Some(kernel);
    // `table` must not be used past this point: trap handlers take over.
    let first = table.frames[table.current];
    arch::start(first)
}

pub enum Entered {
    Tick,
    Syscall { number: usize, arg: usize },
}

/// Handle one kernel entry: save the interrupted task's context and return
/// the context to resume.
///
/// # Safety
/// Call only from the trap handler, with interrupts masked.
pub unsafe fn kernel_entry(frame: *mut Frame, why: Entered) -> *mut Frame {
    let event = match why {
        Entered::Tick => {
            TICKS.store(TICKS.load(Relaxed).wrapping_add(1), Relaxed);
            Event::Tick
        }
        Entered::Syscall { number: SYS_YIELD, .. } => Event::Yield,
        Entered::Syscall { number: SYS_SLEEP, arg } => Event::Sleep(arg.min(u32::MAX as usize) as u32),
        Entered::Syscall { number, .. } => panic!("unknown system call {number}"),
    };
    let table = &mut *TABLE.0.get();
    table.frames[table.current] = frame;
    table.current = table.kernel.as_mut().expect("kernel not started").step(event).index;
    table.frames[table.current]
}

/// Ticks since boot. Wraps around.
pub fn ticks() -> u32 {
    TICKS.load(Relaxed)
}

/// Give up the CPU to a ready task of the same priority, if there is one.
pub fn yield_now() {
    arch::syscall(SYS_YIELD, 0);
}

/// Sleep until the `ticks`th timer tick from now. The first tick may come at
/// any moment, so the delay lies between `ticks - 1` and `ticks` periods.
pub fn sleep(ticks: u32) {
    arch::syscall(SYS_SLEEP, ticks as usize);
}
