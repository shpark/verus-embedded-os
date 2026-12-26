//! Glue between the architecture layer and the verified kernel: task stacks,
//! saved contexts, and system calls.
use crate::arch::{self, Frame};
use crate::board::irq;
use crate::sync::{Error, Queue, Semaphore};
use crate::App;
use core::cell::UnsafeCell;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use kernel_core::kernel::{Event, Kernel, Status};
use kernel_core::sched::IDLE;
use kernel_core::types::{Priority, TaskId, MAX_TASKS};

const STACK_SIZE: usize = 4096;
/// Fills the lowest words of each stack. If it changes, the stack overflowed.
const CANARY: usize = 0x5afe_57ac;
const CANARY_WORDS: usize = 4;

const SYS_YIELD: usize = 0;
const SYS_SLEEP: usize = 1;
pub(crate) const SYS_SEM_TAKE: usize = 2;
pub(crate) const SYS_SEM_GIVE: usize = 3;
pub(crate) const SYS_LOCK: usize = 4;
pub(crate) const SYS_UNLOCK: usize = 5;
pub(crate) const SYS_SEND: usize = 6;
pub(crate) const SYS_RECEIVE: usize = 7;

pub type Entry = extern "C" fn() -> !;

/// Runs inside the kernel, with interrupts masked and on the kernel's stack. It
/// must be short, must make its device withdraw the interrupt, and must use
/// kernel objects only through [`Interrupt`]: a system call from here is a fault.
pub type Handler = fn(&mut Interrupt);

/// As a limit: wait for as long as it takes.
pub const FOREVER: u32 = u32::MAX;

#[repr(C, align(16))]
struct Stack([u8; STACK_SIZE]);

struct Table {
    frames: [*mut Frame; MAX_TASKS],
    /// The task is inside a system call whose result it has not received yet.
    awaits_result: [bool; MAX_TASKS],
    current: usize,
    interrupts: &'static [(usize, Handler)],
    kernel: Option<Kernel>,
}

/// Data touched only by boot code and trap handlers, which never overlap.
struct KernelCell<T>(UnsafeCell<T>);
// SAFETY: single core, and every access runs with interrupts masked.
unsafe impl<T> Sync for KernelCell<T> {}

static STACKS: KernelCell<[Stack; MAX_TASKS]> =
    KernelCell(UnsafeCell::new([const { Stack([0; STACK_SIZE]) }; MAX_TASKS]));
static TABLE: KernelCell<Table> = KernelCell(UnsafeCell::new(Table {
    frames: [null_mut(); MAX_TASKS],
    awaits_result: [false; MAX_TASKS],
    current: IDLE,
    interrupts: &[],
    kernel: None,
}));
static TICKS: AtomicU32 = AtomicU32::new(0);

extern "C" fn idle() -> ! {
    loop {
        arch::wait_for_interrupt();
    }
}

fn stack_bottom(index: usize) -> *mut usize {
    STACKS.0.get().cast::<Stack>().wrapping_add(index).cast()
}

unsafe fn new_frame(index: usize, entry: Entry) -> *mut Frame {
    for i in 0..CANARY_WORDS {
        stack_bottom(index).add(i).write(CANARY);
    }
    let bottom = stack_bottom(index).cast::<u8>();
    arch::init_frame(bottom, bottom.add(STACK_SIZE), entry)
}

/// Stop if the task has used its whole stack. An overflow has then already
/// written below the stack, so continuing would not be safe.
unsafe fn check_stack(index: usize, frame: *mut Frame) {
    let bottom = stack_bottom(index);
    let intact = (0..CANARY_WORDS).all(|i| bottom.add(i).read_volatile() == CANARY);
    if !intact || (frame as usize) < bottom as usize {
        stack_overflow();
    }
    if frame.add(1) as usize > bottom as usize + STACK_SIZE {
        panic!("stack pointer of task {index} is above its stack");
    }
}

/// Report that the running task overflowed its stack. Call only from a trap handler.
pub fn stack_overflow() -> ! {
    // SAFETY: only reads the index; trap handlers do not overlap.
    let index = unsafe { (*TABLE.0.get()).current };
    panic!("stack overflow in task {index}");
}

/// Create the tasks and run the scheduler's first choice.
///
/// # Safety
/// Call once from boot code, with interrupts off.
pub(crate) unsafe fn run(app: &App) -> ! {
    let table = &mut *TABLE.0.get();
    let mut kernel = Kernel::new();
    for &(index, units) in app.semaphores {
        assert!(kernel.init_semaphore(index, units), "no semaphore {index}");
    }
    table.frames[IDLE] = new_frame(IDLE, idle);
    for &(level, entry) in app.tasks {
        let priority = Priority::new(level).expect("priority out of range");
        let id = kernel.add_task(priority).expect("too many tasks");
        table.frames[id.index] = new_frame(id.index, entry);
    }
    for &(line, _) in app.interrupts {
        irq::enable(line);
    }
    table.interrupts = app.interrupts;
    table.current = kernel.start().index;
    table.kernel = Some(kernel);
    // `table` must not be used past this point: trap handlers take over.
    let first = table.frames[table.current];
    arch::start(first)
}

pub enum Entered {
    Tick,
    /// A device interrupt, by line. The caller completes it afterwards.
    Interrupt(usize),
    Syscall { number: usize, args: [usize; 3] },
}

/// What an interrupt handler may do with kernel objects. It never waits. A
/// task that it wakes runs once all handlers are done, if it is urgent enough.
pub struct Interrupt<'a> {
    kernel: &'a mut Kernel,
    next: TaskId,
}

impl Interrupt<'_> {
    fn step(&mut self, event: Event) -> Result<(), Error> {
        if !self.kernel.accepts(event) {
            return Err(Error::Refused);
        }
        self.next = self.kernel.step(event);
        Ok(())
    }

    pub fn give(&mut self, semaphore: &Semaphore) -> Result<(), Error> {
        self.step(Event::Signal(semaphore.0))
    }

    /// Append a message. Refused if the queue is full; the message is then lost.
    pub fn send(&mut self, queue: &Queue, message: usize) -> Result<(), Error> {
        self.step(Event::Post(queue.0, message))
    }
}

/// Handle one kernel entry: save the interrupted task's context and return
/// the context to resume.
///
/// # Safety
/// Call only from the trap handler, with interrupts masked.
pub unsafe fn kernel_entry(frame: *mut Frame, why: Entered) -> *mut Frame {
    let table = &mut *TABLE.0.get();
    check_stack(table.current, frame);
    table.frames[table.current] = frame;
    let kernel = table.kernel.as_mut().expect("kernel not started");
    let id = match why {
        Entered::Tick => {
            TICKS.store(TICKS.load(Relaxed).wrapping_add(1), Relaxed);
            kernel.step(Event::Tick)
        }
        Entered::Interrupt(line) => {
            // Of the running task, and unchanged if the handler wakes nobody.
            let mut interrupt = Interrupt { kernel, next: TaskId { index: table.current } };
            // Without a handler, the device would interrupt again at once, forever.
            let handler = table.interrupts.iter().find(|(l, _)| *l == line);
            handler.unwrap_or_else(|| panic!("no handler for interrupt {line}")).1(&mut interrupt);
            interrupt.next
        }
        Entered::Syscall { number, args: [a, b, limit] } => {
            table.awaits_result[table.current] = number > SYS_SLEEP;
            let limit = if limit == FOREVER as usize { None } else { Some(limit as u32) };
            kernel.step(match number {
                SYS_YIELD => Event::Yield,
                SYS_SLEEP => Event::Sleep(a.min(u32::MAX as usize) as u32),
                SYS_SEM_TAKE => Event::SemTake(a, limit),
                SYS_SEM_GIVE => Event::SemGive(a),
                SYS_LOCK => Event::Lock(a, limit),
                SYS_UNLOCK => Event::Unlock(a),
                SYS_SEND => Event::Send(a, b, limit),
                SYS_RECEIVE => Event::Receive(a, limit),
                _ => panic!("unknown system call {number}"),
            })
        }
    };
    let next = table.frames[id.index];
    // A task that blocked gets its result only when it runs again: only then is it final.
    if core::mem::take(&mut table.awaits_result[id.index]) {
        let (status, message) = kernel.result(id);
        let code = match status {
            Status::Done => 0,
            Status::Refused => 1,
            Status::TimedOut => 2,
        };
        arch::set_result(next, [code, message]);
    }
    table.current = id.index;
    next
}

/// Make a system call on a kernel object.
pub(crate) fn call(number: usize, a: usize, b: usize, limit: u32) -> Result<usize, Error> {
    match arch::syscall(number, [a, b, limit as usize]) {
        [0, message] => Ok(message),
        [1, _] => Err(Error::Refused),
        _ => Err(Error::TimedOut),
    }
}

/// Ticks since boot. Wraps around.
pub fn ticks() -> u32 {
    TICKS.load(Relaxed)
}

/// Give up the CPU to a ready task of the same priority, if there is one.
pub fn yield_now() {
    arch::syscall(SYS_YIELD, [0, 0, 0]);
}

/// Sleep until the `ticks`th timer tick from now. The first tick may come at
/// any moment, so the delay lies between `ticks - 1` and `ticks` periods.
pub fn sleep(ticks: u32) {
    arch::syscall(SYS_SLEEP, [ticks as usize, 0, 0]);
}
