//! Memory protection by one set of page tables for each core, with virtual equal to
//! physical addresses. The sets differ in the stack that tasks can access, so a core
//! never shares its TLB entries, and invalidates only its own. The tables cover the
//! devices, for the kernel only, and the first 2 MiB of RAM, in pages.
//! `kernel_core::paging` computes and proves every word; this file writes them.
use crate::board::CORES;
use core::arch::asm;
use core::cell::UnsafeCell;
use kernel_core::memory::{Access, Range};
pub use kernel_core::paging::PAGE;
use kernel_core::paging::{covered, level1, level2, level3, page, pages, ENTRIES, MAIR, RAM, SCTLR, TCR};

/// A table for each core.
#[repr(C, align(4096))]
struct Tables(UnsafeCell<[[u64; ENTRIES]; CORES]>);
// SAFETY: a core accesses only its own table, by raw pointers, with interrupts masked.
unsafe impl Sync for Tables {}

impl Tables {
    const fn new() -> Self {
        Tables(UnsafeCell::new([[0; ENTRIES]; CORES]))
    }

    /// The table of the executing core.
    fn own(&self) -> *mut [u64; ENTRIES] {
        self.0.get().cast::<[u64; ENTRIES]>().wrapping_add(super::core())
    }

    fn address(&self) -> usize {
        self.own() as usize
    }

    unsafe fn write(&self, index: usize, entry: u64) {
        assert!(index < ENTRIES);
        self.own().cast::<u64>().add(index).write_volatile(entry);
    }
}

/// 1 GiB, 2 MiB and 4 KiB per entry.
#[link_section = ".bss.kernel"]
static LEVEL1: Tables = Tables::new();
#[link_section = ".bss.kernel"]
static LEVEL2: Tables = Tables::new();
#[link_section = ".bss.kernel"]
static LEVEL3: Tables = Tables::new();

/// Turn on the MMU of the executing core. The kernel can access all of `image`, and
/// tasks the regions.
pub unsafe fn enable(image: Range, regions: &[(Range, Access); 4]) {
    assert!(covered(image) && regions.iter().all(|r| covered(r.0)), "address outside of the page tables");
    for index in 0..ENTRIES {
        LEVEL1.write(index, level1(index, LEVEL2.address()));
        LEVEL2.write(index, level2(index, LEVEL3.address()));
        LEVEL3.write(index, level3(index, image, regions));
    }
    asm!(
        "msr mair_el1, {mair}",
        "msr tcr_el1, {tcr}",
        "msr ttbr0_el1, {table}",
        "dsb sy",
        "isb",
        "tlbi vmalle1",
        "ic iallu",
        "dsb sy",
        "isb",
        "msr cntkctl_el1, xzr", // no timer registers for EL0
        "msr cpacr_el1, xzr",   // no FP/SIMD, whose registers are not saved
        "msr sctlr_el1, {sctlr}",
        "isb",
        mair = in(reg) MAIR,
        tcr = in(reg) TCR,
        table = in(reg) LEVEL1.address(),
        sctlr = in(reg) SCTLR,
    );
}

/// Give tasks this access to whole pages, or none.
unsafe fn remap(range: Range, access: Option<Access>) {
    assert!(covered(range), "address outside of the page tables");
    let (first, end) = pages(range);
    for index in first..end {
        LEVEL3.write(index, page(RAM + PAGE * index, access));
    }
    asm!("dsb ishst");
    for index in first..end {
        asm!("tlbi vaae1, {}", in(reg) (RAM + PAGE * index) >> 12);
    }
    asm!("dsb ish", "isb");
}

/// Take `old` away from tasks, and give them `new`. `swapping_stacks_is_enough`
/// shows that no other entry has to change.
pub unsafe fn swap_stack(old: Range, new: Range) {
    remap(old, None);
    remap(new, Some(Access::ReadWrite));
}
