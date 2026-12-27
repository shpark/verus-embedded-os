//! Glue between the architecture layer and the verified kernel: memory of the
//! tasks, kernel entries, and system calls.
use crate::arch::{self, Context};
use crate::board::{self, irq, CORES};
use crate::console::Here;
use crate::sync::{Error, Queue, Semaphore};
use crate::App;
use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use kernel_core::dispatcher::Dispatcher;
use kernel_core::kernel::{Event, Kernel, Status};
use kernel_core::memory::{Layout, Range};
use kernel_core::sched::IDLE;
use kernel_core::types::{Priority, MAX_TASKS};

const STACK_SIZE: usize = 4096;

const SYS_YIELD: usize = 0;
const SYS_SLEEP: usize = 1;
pub(crate) const SYS_SEM_TAKE: usize = 2;
pub(crate) const SYS_SEM_GIVE: usize = 3;
pub(crate) const SYS_LOCK: usize = 4;
pub(crate) const SYS_UNLOCK: usize = 5;
pub(crate) const SYS_SEND: usize = 6;
pub(crate) const SYS_RECEIVE: usize = 7;
const SYS_STOP: usize = 8;
// These do not reach the verified kernel.
const SYS_TICKS: usize = 9;
const SYS_PUTC: usize = 10;
const SYS_SHUTDOWN: usize = 11;
const SYS_LED: usize = 12;
#[cfg(feature = "clock")]
const SYS_CLOCK: usize = 13;

pub type Entry = extern "C" fn() -> !;

/// Runs inside the kernel, privileged, with interrupts masked and on the
/// kernel's stack. It must be short, must make its device withdraw the
/// interrupt, and must use kernel objects only through [`Interrupt`]: a system
/// call from here is a fault.
pub type Handler = fn(&mut Interrupt);

/// As a timeout: wait for as long as it takes.
pub const FOREVER: u32 = u32::MAX;

#[repr(C, align(4096))]
struct Stack([u8; STACK_SIZE]);

struct System {
    dispatcher: Dispatcher,
    layout: Layout,
    interrupts: &'static [(usize, Handler)],
    /// Ticks since this core started. Wraps around.
    ticks: u32,
}

/// An element for each core, touched only by the boot code and the trap handlers of
/// that core, which never overlap.
struct KernelCell<T>(UnsafeCell<MaybeUninit<T>>);
// SAFETY: a core accesses only its own element, with interrupts masked. It gets there
// by raw pointers, so no reference ever covers the element of another core.
unsafe impl<T> Sync for KernelCell<T> {}

impl<T> KernelCell<T> {
    const fn new() -> Self {
        KernelCell(UnsafeCell::new(MaybeUninit::uninit()))
    }
    fn get(&self) -> *mut T {
        self.0.get().cast()
    }
}

// The linker script puts sections named `.bss.kernel` and `.bss.stacks` where
// tasks have no access. Every variable of the kernel must be in one of them.
#[link_section = ".bss.stacks"]
static STACKS: KernelCell<[[Stack; MAX_TASKS]; CORES]> = KernelCell::new();
#[link_section = ".bss.kernel"]
static CONTEXTS: KernelCell<[[Context; MAX_TASKS]; CORES]> = KernelCell::new();
#[link_section = ".bss.kernel"]
static SYSTEM: KernelCell<[System; CORES]> = KernelCell::new();

extern "C" fn idle() -> ! {
    loop {
        arch::wait_for_interrupt();
    }
}

impl<T> KernelCell<[T; CORES]> {
    /// The element of the executing core.
    fn own(&self) -> *mut T {
        self.get().cast::<T>().wrapping_add(arch::core())
    }
}

fn context(index: usize) -> *mut Context {
    CONTEXTS.own().cast::<Context>().wrapping_add(index)
}

/// The stacks and contexts are those of the executing core. Those of the others are
/// in the same two sections, which no region of a task but its stack is in.
fn layout() -> Layout {
    extern "C" {
        static __text_start: u8;
        static __text_end: u8;
        static __rodata_start: u8;
        static __rodata_end: u8;
        static __app_start: u8;
        static __app_end: u8;
        static __kernel_start: u8;
        static __kernel_end: u8;
    }
    let range = |start: *const u8, end: *const u8| Range { start: start as usize, end: end as usize };
    let stacks = STACKS.own() as usize;
    let contexts = CONTEXTS.own() as usize;
    Layout {
            text: range(&raw const __text_start, &raw const __text_end),
            rodata: range(&raw const __rodata_start, &raw const __rodata_end),
            data: range(&raw const __app_start, &raw const __app_end),
            kernel: range(&raw const __kernel_start, &raw const __kernel_end),
            contexts: Range { start: contexts, end: contexts + size_of::<[Context; MAX_TASKS]>() },
        context_size: size_of::<Context>(),
        stacks: Range { start: stacks, end: stacks + MAX_TASKS * STACK_SIZE },
            stack_size: STACK_SIZE,
            unit: arch::PROTECTION_UNIT,
        }
}

/// Create the tasks of the executing core and run the scheduler's first choice.
/// `app.cores` is not for this function.
///
/// # Safety
/// Call once on each core, from boot code, with interrupts off.
pub(crate) unsafe fn run(app: &App) -> ! {
    let layout = layout();
    assert!(layout.check(), "bad memory layout");
    let mut kernel = Kernel::new();
    for &(index, units) in app.semaphores {
        assert!(kernel.init_semaphore(index, units), "no semaphore {index}");
    }
    // The idle task is part of the kernel, and needs a privileged instruction.
    arch::init_context(context(IDLE), layout.stack(IDLE), idle, true);
    for &(level, entry) in app.tasks {
        let priority = Priority::new(level).expect("priority out of range");
        let id = kernel.add_task(priority).expect("too many tasks");
        arch::init_context(context(id.index), layout.stack(id.index), entry, false);
    }
    if let Some(setup) = app.setup {
        setup();
    }
    for &(line, _) in app.interrupts {
        irq::enable(line);
    }
    let (dispatcher, first) = Dispatcher::new(kernel);
    SYSTEM.own().write(System { dispatcher, layout, interrupts: app.interrupts, ticks: 0 });
    arch::start(context(first.index), &layout.regions(first.index))
}

/// Why a task cannot go on.
pub struct Fault {
    pub what: &'static str,
    /// Where the task was, or 0 if not known.
    pub pc: usize,
    /// The address that it used, if known.
    pub address: Option<usize>,
}

pub enum Entered {
    Tick,
    /// A device interrupt, by line. The caller completes it afterwards.
    Interrupt(usize),
    Syscall { number: usize, args: [usize; 3] },
    Fault(Fault),
}

/// What an interrupt handler may do with kernel objects. It never waits. A
/// task that it wakes runs once the handler is done, if it is urgent enough.
pub struct Interrupt<'a> {
    dispatcher: &'a mut Dispatcher,
    ticks: u32,
}

impl Interrupt<'_> {
    fn cause(&mut self, event: Event) -> Result<(), Error> {
        if !self.dispatcher.accepts(event) {
            return Err(Error::Refused);
        }
        self.dispatcher.interrupt(event);
        Ok(())
    }

    pub fn give(&mut self, semaphore: &Semaphore) -> Result<(), Error> {
        self.cause(Event::Signal(semaphore.0))
    }

    /// Append a message. Refused if the queue is full; the message is then lost.
    pub fn send(&mut self, queue: &Queue, message: usize) -> Result<(), Error> {
        self.cause(Event::Post(queue.0, message))
    }

    /// See [`ticks`].
    pub fn ticks(&self) -> u32 {
        self.ticks
    }
}

/// The context of the task that the current kernel entry interrupted.
///
/// # Safety
/// Call only from the trap handler, before `kernel_entry`.
pub unsafe fn interrupted() -> *mut Context {
    context((*SYSTEM.own()).dispatcher.current().index)
}

/// The stack of that task.
///
/// # Safety
/// As for `interrupted`.
pub unsafe fn running_stack() -> Range {
    let system = &*SYSTEM.own();
    system.layout.stack(system.dispatcher.current().index)
}

/// Handle one kernel entry and return the context to resume. The context of the
/// running task has been saved.
///
/// # Safety
/// Call only from the trap handler, with interrupts masked.
pub unsafe fn kernel_entry(why: Entered) -> *mut Context {
    let system = &mut *SYSTEM.own();
    let dispatcher = &mut system.dispatcher;
    let current = dispatcher.current().index;
    match why {
        Entered::Tick => {
            system.ticks = system.ticks.wrapping_add(1);
            #[cfg(any(board = "esp32c6", feature = "pico2-flash"))]
            if system.ticks == crate::crash::STEADY {
                crate::board::forget_crashes();
            }
            dispatcher.interrupt(Event::Tick);
        }
        Entered::Interrupt(line) => {
            // Without a handler, the device would interrupt again at once, forever.
            let handler = system.interrupts.iter().find(|(l, _)| *l == line);
            let handler = handler.unwrap_or_else(|| panic!("no handler for interrupt {line}")).1;
            handler(&mut Interrupt { dispatcher, ticks: system.ticks });
        }
        Entered::Syscall { number, args: [a, b, timeout] } => {
            let timeout = if timeout == FOREVER as usize { None } else { Some(timeout as u32) };
            dispatcher.call(match number {
                SYS_YIELD => Event::Yield,
                SYS_SLEEP => Event::Sleep(a as u32),
                SYS_SEM_TAKE => Event::SemTake(a, timeout),
                SYS_SEM_GIVE => Event::SemGive(a),
                SYS_LOCK => Event::Lock(a, timeout),
                SYS_UNLOCK => Event::Unlock(a),
                SYS_SEND => Event::Send(a, b, timeout),
                SYS_RECEIVE => Event::Receive(a, timeout),
                SYS_STOP => Event::Stop,
                SYS_TICKS => {
                    arch::set_result(context(current), [0, system.ticks as usize]);
                    return context(current);
                }
                SYS_PUTC => {
                    arch::set_result(context(current), [0, crate::console::putc(a as u8) as usize]);
                    return context(current);
                }
                SYS_LED => {
                    board::led(a != 0);
                    return context(current);
                }
                #[cfg(feature = "clock")]
                SYS_CLOCK => {
                    arch::set_result(context(current), [0, board::clock::now() as usize]);
                    return context(current);
                }
                SYS_SHUTDOWN => board::exit(a as u16),
                _ => {
                    let what = "unknown system call";
                    report(current, system.layout, Fault { what, pc: arch::pc(context(current)), address: None });
                    Event::Stop
                }
            });
        }
        Entered::Fault(fault) => {
            report(current, system.layout, fault);
            dispatcher.call(Event::Stop);
        }
    }
    let (next, result) = dispatcher.resume();
    if let Some((status, message)) = result {
        let code = match status {
            Status::Done => 0,
            Status::Refused => 1,
            Status::TimedOut => 2,
        };
        arch::set_result(context(next.index), [code, message]);
    }
    if next.index != current {
        arch::grant_stack(system.layout.stack(next.index));
    }
    context(next.index)
}

/// Handle an interrupt that the board has claimed: the tick or a device's.
///
/// # Safety
/// As for `kernel_entry`.
#[cfg(not(target_arch = "arm"))]
pub unsafe fn serve(line: usize) -> *mut Context {
    let next = if line != board::timer::IRQ {
        kernel_entry(Entered::Interrupt(line))
    } else if board::timer::ack() {
        kernel_entry(Entered::Tick)
    } else {
        interrupted()
    };
    irq::complete(line);
    next
}

/// Report the fault of a task, which is then stopped.
fn report(task: usize, layout: Layout, fault: Fault) {
    let Fault { what, pc, address } = fault;
    let bottom = layout.stack(task).start;
    let overflow = address.is_some_and(|a| (bottom - STACK_SIZE..bottom).contains(&a));
    let what = if overflow { "stack overflow at" } else { what };
    assert!(task != IDLE, "fault in the idle task: {what}, pc={pc:#x}, address={address:x?}");
    match address {
        Some(address) => crate::println!("FAULT: task {task}{Here} stopped: {what} {address:#x}, pc={pc:#x}"),
        None => crate::println!("FAULT: task {task}{Here} stopped: {what}, pc={pc:#x}"),
    }
}

/// Make a system call on a kernel object.
pub(crate) fn call(number: usize, a: usize, b: usize, timeout: u32) -> Result<usize, Error> {
    match arch::syscall(number, [a, b, timeout as usize]) {
        [0, message] => Ok(message),
        [1, _] => Err(Error::Refused),
        _ => Err(Error::TimedOut),
    }
}

/// Ticks since this core started. Wraps around.
pub fn ticks() -> u32 {
    arch::syscall(SYS_TICKS, [0, 0, 0])[1] as u32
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

/// End this task. Mutexes that it holds stay locked.
pub fn stop() -> ! {
    arch::syscall(SYS_STOP, [0, 0, 0]);
    unreachable!()
}

/// Stop the whole system, with all cores.
pub fn shutdown(code: u16) -> ! {
    arch::syscall(SYS_SHUTDOWN, [code as usize, 0, 0]);
    unreachable!()
}

/// The counter `board::clock`, read inside the call.
#[cfg(feature = "clock")]
pub fn clock() -> u32 {
    arch::syscall(SYS_CLOCK, [0, 0, 0])[1] as u32
}

/// Switch the LED of the board, if it has one.
pub fn led(on: bool) {
    arch::syscall(SYS_LED, [on as usize, 0, 0]);
}

/// Print one byte, or return false if the console has no room.
pub(crate) fn putc(byte: u8) -> bool {
    arch::syscall(SYS_PUTC, [byte as usize, 0, 0])[1] != 0
}
