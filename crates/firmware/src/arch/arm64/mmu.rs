//! Memory protection by one set of page tables, with virtual equal to physical
//! addresses. The tables cover the devices, for the kernel only, and the first
//! 2 MiB of RAM, in pages.
use core::arch::asm;
use core::cell::UnsafeCell;
use kernel_core::memory::{Access, Range};

#[repr(C, align(4096))]
struct Table(UnsafeCell<[u64; 512]>);
// SAFETY: single core, and used only with interrupts masked.
unsafe impl Sync for Table {}

/// 1 GiB, 2 MiB and 4 KiB per entry.
#[link_section = ".bss.kernel"]
static LEVEL1: Table = Table(UnsafeCell::new([0; 512]));
#[link_section = ".bss.kernel"]
static LEVEL2: Table = Table(UnsafeCell::new([0; 512]));
#[link_section = ".bss.kernel"]
static LEVEL3: Table = Table(UnsafeCell::new([0; 512]));

pub const PAGE: usize = 4096;
const RAM: usize = 0x4000_0000;

const VALID: u64 = 1;
const TABLE_OR_PAGE: u64 = 1 << 1;
const NORMAL_MEMORY: u64 = 1 << 2; // index into MAIR_EL1; 0 is device memory
const EL0: u64 = 1 << 6;
const READ_ONLY: u64 = 1 << 7;
const INNER_SHAREABLE: u64 = 0b11 << 8;
const ACCESSED: u64 = 1 << 10;
const NEVER_EXECUTE_EL1: u64 = 1 << 53;
const NEVER_EXECUTE_EL0: u64 = 1 << 54;

const MAIR: u64 = 0x04 | 0xff << 8; // device nGnRE, normal write-back
const TCR: u64 = 32 // 4 GiB of addresses, from TTBR0 only
    | 0b01 << 8 | 0b01 << 10 | 0b11 << 12 // tables are normal, write-back, shareable
    | 1 << 23;
/// MMU, caches, and stack alignment checks on. All that would let EL0 mask
/// interrupts, wait for them or maintain caches is off.
const SCTLR: u64 = 0x30D0_0800 | 1 | 1 << 2 | 1 << 3 | 1 << 4 | 1 << 12;

const KERNEL_ONLY: u64 = NEVER_EXECUTE_EL0 | NEVER_EXECUTE_EL1;

/// Set the permissions of whole pages.
unsafe fn map(range: Range, permissions: u64) {
    for address in (range.start..range.end).step_by(PAGE) {
        let index = (address - RAM) / PAGE;
        let entry = address as u64 | VALID | TABLE_OR_PAGE | NORMAL_MEMORY | INNER_SHAREABLE | ACCESSED | permissions;
        assert!(index < 512, "address outside of the page tables");
        LEVEL3.0.get().cast::<u64>().add(index).write_volatile(entry);
    }
}

const fn permissions(access: Access) -> u64 {
    match access {
        Access::Code => EL0 | READ_ONLY,
        Access::Read => EL0 | READ_ONLY | NEVER_EXECUTE_EL0 | NEVER_EXECUTE_EL1,
        Access::ReadWrite => EL0 | NEVER_EXECUTE_EL0 | NEVER_EXECUTE_EL1,
    }
}

/// Turn the MMU on. The kernel can access all of `image`, and tasks the regions.
pub unsafe fn enable(image: Range, regions: &[(Range, Access); 4]) {
    LEVEL1.0.get().cast::<u64>().write_volatile(VALID | ACCESSED | KERNEL_ONLY);
    LEVEL1.0.get().cast::<u64>().add(1).write_volatile(LEVEL2.0.get() as u64 | TABLE_OR_PAGE | VALID);
    LEVEL2.0.get().cast::<u64>().write_volatile(LEVEL3.0.get() as u64 | TABLE_OR_PAGE | VALID);
    map(image, KERNEL_ONLY);
    for &(range, access) in regions {
        map(range, permissions(access));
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
        table = in(reg) LEVEL1.0.get(),
        sctlr = in(reg) SCTLR,
    );
}

unsafe fn remap(range: Range, permissions: u64) {
    map(range, permissions);
    asm!("dsb ishst");
    for address in (range.start..range.end).step_by(PAGE) {
        asm!("tlbi vaae1, {}", in(reg) address >> 12);
    }
    asm!("dsb ish", "isb");
}

/// Take `old` away from tasks, and give them `new`.
pub unsafe fn swap_stack(old: Range, new: Range) {
    remap(old, KERNEL_ONLY);
    remap(new, permissions(Access::ReadWrite));
}
