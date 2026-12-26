//! Memory protection by page tables (Sv39), with virtual equal to physical addresses.
//!
//! S-mode can never execute a page that U-mode can access, and here both run the same
//! code. So there are two sets of tables. The one of the tasks gives them their
//! regions. The kernel uses it only while it enters and leaves, in code and data that
//! tasks have no access to. The other one is for the kernel and the idle task alone.
use core::arch::asm;
use core::cell::UnsafeCell;
use kernel_core::memory::{Access, Range};

#[repr(C, align(4096))]
struct Table(UnsafeCell<[u64; 512]>);
// SAFETY: single hart, and used only with interrupts masked.
unsafe impl Sync for Table {}

/// 1 GiB, 2 MiB and 4 KiB per entry.
#[link_section = ".bss.kernel"]
static TASK_LEVEL2: Table = Table(UnsafeCell::new([0; 512]));
#[link_section = ".bss.kernel"]
static TASK_LEVEL1: Table = Table(UnsafeCell::new([0; 512]));
#[link_section = ".bss.kernel"]
static TASK_LEVEL0: Table = Table(UnsafeCell::new([0; 512]));
#[link_section = ".bss.kernel"]
static KERNEL_LEVEL2: Table = Table(UnsafeCell::new([0; 512]));

/// Values of `satp`, for the trap code.
#[no_mangle]
#[link_section = ".bss.kernel"]
static mut TASK_SPACE: usize = 0;
#[no_mangle]
#[link_section = ".bss.kernel"]
static mut KERNEL_SPACE: usize = 0;

pub const PAGE: usize = 4096;
/// What the table of level 0 covers.
const BASE: usize = 0x8020_0000;
const GIGABYTE: usize = 1 << 30;

const VALID: u64 = 1;
const READ: u64 = 1 << 1;
const WRITE: u64 = 1 << 2;
const EXECUTE: u64 = 1 << 3;
const USER: u64 = 1 << 4;
/// Accessed and dirty: set at once, as some chips fault instead of setting them.
const USED: u64 = 1 << 6 | 1 << 7;
const SV39: usize = 8 << 60;

const KERNEL_ONLY: u64 = READ | WRITE | EXECUTE;

/// An entry that leads to `address`. Without any of READ, WRITE and EXECUTE, that is a table.
const fn entry(address: usize, flags: u64) -> u64 {
    (address as u64 >> 12) << 10 | VALID | flags
}

unsafe fn set(table: &Table, index: usize, entry: u64) {
    assert!(index < 512, "address outside of the page tables");
    table.0.get().cast::<u64>().add(index).write_volatile(entry);
}

/// Set the permissions of whole pages. They count from the next change of `satp` on.
unsafe fn map(range: Range, permissions: u64) {
    for address in (range.start..range.end).step_by(PAGE) {
        set(&TASK_LEVEL0, (address - BASE) / PAGE, entry(address, permissions | USED));
    }
}

const fn permissions(access: Access) -> u64 {
    match access {
        Access::Code => USER | READ | EXECUTE,
        Access::Read => USER | READ,
        Access::ReadWrite => USER | READ | WRITE,
    }
}

/// Go on with the tables of the kernel. The kernel can access all of `image`, and tasks
/// the regions.
pub unsafe fn enable(image: Range, regions: &[(Range, Access); 4]) {
    let table = |table: &Table| table.0.get() as usize;
    set(&TASK_LEVEL2, BASE / GIGABYTE, entry(table(&TASK_LEVEL1), 0));
    set(&TASK_LEVEL1, BASE % GIGABYTE >> 21, entry(table(&TASK_LEVEL0), 0));
    map(image, KERNEL_ONLY);
    for &(range, access) in regions {
        map(range, permissions(access));
    }
    // Devices, and RAM.
    set(&KERNEL_LEVEL2, 0, entry(0, READ | WRITE | USED));
    set(&KERNEL_LEVEL2, BASE / GIGABYTE, entry(BASE / GIGABYTE * GIGABYTE, KERNEL_ONLY | USED));
    TASK_SPACE = SV39 | table(&TASK_LEVEL2) >> 12;
    KERNEL_SPACE = SV39 | table(&KERNEL_LEVEL2) >> 12;
    let found: usize;
    asm!("sfence.vma", "csrw satp, {}", "sfence.vma", "csrr {}, satp", in(reg) KERNEL_SPACE, out(reg) found);
    assert!(found == KERNEL_SPACE, "no Sv39: satp={found:#x}");
}

/// Take `old` away from tasks, and give them `new`. The trap code changes `satp` and
/// forgets old translations before the next task runs.
pub unsafe fn swap_stack(old: Range, new: Range) {
    map(old, KERNEL_ONLY);
    map(new, permissions(Access::ReadWrite));
}
