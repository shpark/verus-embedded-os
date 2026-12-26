//! Task stacks, saved contexts, and the choice of the next task.
//!
//! TEMPORARY: `switch` picks round-robin. The verified scheduler replaces it.
use crate::trap::{init_frame, start, Event, Frame};
use core::cell::UnsafeCell;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use kernel_core::types::MAX_TASKS;

const STACK_SIZE: usize = 4096;

#[repr(C, align(16))]
struct Stack([u8; STACK_SIZE]);

struct Table {
    frames: [*mut Frame; MAX_TASKS],
    count: usize,
    current: usize,
}

/// Data touched only by boot code and trap handlers, which never overlap.
struct KernelCell<T>(UnsafeCell<T>);
// SAFETY: single hart, and every access runs with interrupts masked.
unsafe impl<T> Sync for KernelCell<T> {}

static STACKS: KernelCell<[Stack; MAX_TASKS]> =
    KernelCell(UnsafeCell::new([const { Stack([0; STACK_SIZE]) }; MAX_TASKS]));
static TABLE: KernelCell<Table> =
    KernelCell(UnsafeCell::new(Table { frames: [null_mut(); MAX_TASKS], count: 0, current: 0 }));

static TICKS: AtomicU32 = AtomicU32::new(0);

pub fn ticks() -> u32 {
    TICKS.load(Relaxed)
}

/// Create one task per entry point and run the first.
///
/// # Safety
/// Call once from boot code, with interrupts off.
pub unsafe fn run(entries: &[extern "C" fn() -> !]) -> ! {
    assert!(!entries.is_empty() && entries.len() <= MAX_TASKS);
    let table = &mut *TABLE.0.get();
    for (i, entry) in entries.iter().enumerate() {
        let top = STACKS.0.get().cast::<Stack>().add(i + 1).cast::<u8>();
        table.frames[i] = init_frame(top, *entry);
    }
    table.count = entries.len();
    start(table.frames[0])
}

/// Record the interrupted task's context and return the next one.
///
/// # Safety
/// Call only from the trap handler.
pub unsafe fn switch(frame: *mut Frame, event: Event) -> *mut Frame {
    if let Event::Tick = event {
        TICKS.store(TICKS.load(Relaxed).wrapping_add(1), Relaxed);
    }
    let table = &mut *TABLE.0.get();
    table.frames[table.current] = frame;
    table.current = (table.current + 1) % table.count;
    table.frames[table.current]
}
