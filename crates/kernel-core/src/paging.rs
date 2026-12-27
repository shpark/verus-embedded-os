//! The page tables of arm64: 4 KiB pages, 4 GiB of addresses, and three tables of 512
//! entries. The first section is what the hardware makes of them, and is trusted:
//! compare it with the Arm manual (DDI 0487, chapter D8). Nothing here depends on the target.
use crate::memory::*;
#[cfg(verus_keep_ghost)]
use crate::protect::*;
#[cfg(verus_keep_ghost)]
use crate::types::MAX_TASKS;
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::arithmetic::power2::*;

verus! {

// What the hardware does

/// Where an address leads, by the last entry of the walk. `above` combines the table
/// entries before it, which can take rights away.
pub struct Mapping {
    pub to: int,
    pub leaf: u64,
    pub above: u64,
}

/// The walk from the table at `root`, with `memory` giving the 8-byte word at an address.
/// `TCR_EL1` limits it to the first 4 GiB; anything beyond is a fault, which is `None`.
/// The lowest two bits of an entry tell its kind: 1 is a block and 3 a table, or a page
/// at level 3. All others fault.
pub open spec fn translate(memory: spec_fn(int) -> u64, root: int, a: int) -> Option<Mapping> {
    if !(0 <= a < 0x1_0000_0000) {
        None
    } else {
        let e1 = memory(root + 8 * (a / 0x4000_0000));
        if e1 & 3 == 1 {
            Some(Mapping { to: (e1 & 0xffff_c000_0000) + a % 0x4000_0000, leaf: e1, above: 0 })
        } else if e1 & 3 == 3 {
            let e2 = memory((e1 & 0xffff_ffff_f000) + 8 * (a / 0x20_0000 % 512));
            if e2 & 3 == 1 {
                Some(Mapping { to: (e2 & 0xffff_ffe0_0000) + a % 0x20_0000, leaf: e2, above: e1 })
            } else if e2 & 3 == 3 {
                let e3 = memory((e2 & 0xffff_ffff_f000) + 8 * (a / 4096 % 512));
                if e3 & 3 == 3 {
                    Some(Mapping { to: (e3 & 0xffff_ffff_f000) + a % 4096, leaf: e3, above: e1 | e2 })
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    }
}

/// What a block or page entry lets unprivileged code (EL0) do. Bit 10 is the access
/// flag, without which every use faults. Bit 6 opens the page to EL0, bit 7 makes it
/// read-only, and bit 54 forbids EL0 to execute it. Executing does not need bit 6!
pub open spec fn leaf_allows(e: u64, how: Use) -> bool {
    e & 0x400 != 0 && match how {
        Use::Read => e & 0x40 != 0,
        Use::Write => e & 0x40 != 0 && e & 0x80 == 0,
        Use::Execute => e & 0x40_0000_0000_0000 == 0,
    }
}

/// What table entries leave to EL0. Bit 61 takes away all access to data, bit 62
/// writing, and bit 60 executing.
pub open spec fn table_allows(e: u64, how: Use) -> bool {
    match how {
        Use::Read => e & 0x2000_0000_0000_0000 == 0,
        Use::Write => e & 0x6000_0000_0000_0000 == 0,
        Use::Execute => e & 0x1000_0000_0000_0000 == 0,
    }
}

/// A task can use address `a` in this way.
pub open spec fn tables_allow(memory: spec_fn(int) -> u64, root: int, a: int, how: Use) -> bool {
    match translate(memory, root, a) {
        Some(m) => leaf_allows(m.leaf, how) && table_allows(m.above, how),
        None => false,
    }
}

/// The same for the kernel (EL1). It does not need bit 6. Bit 53 forbids it to execute,
/// and so does a page that EL0 can write.
pub open spec fn kernel_leaf_allows(e: u64, how: Use) -> bool {
    e & 0x400 != 0 && match how {
        Use::Read => true,
        Use::Write => e & 0x80 == 0,
        Use::Execute => e & 0x20_0000_0000_0000 == 0 && (e & 0x40 == 0 || e & 0x80 != 0),
    }
}

/// Bit 62 takes writing from EL1 too, and bit 59 executing.
pub open spec fn kernel_table_allows(e: u64, how: Use) -> bool {
    match how {
        Use::Read => true,
        Use::Write => e & 0x4000_0000_0000_0000 == 0,
        Use::Execute => e & 0x800_0000_0000_0000 == 0,
    }
}

/// The kernel can use address `a` in this way.
pub open spec fn tables_allow_kernel(memory: spec_fn(int) -> u64, root: int, a: int, how: Use) -> bool {
    match translate(memory, root, a) {
        Some(m) => kernel_leaf_allows(m.leaf, how) && kernel_table_allows(m.above, how),
        None => false,
    }
}

/// Bit 52 would let the hardware take 16 neighbouring entries for one.
pub open spec fn stands_alone(e: u64) -> bool {
    e & 0x10_0000_0000_0000 == 0
}

/// These values of `TCR_EL1` and `SCTLR_EL1` make the walk as `translate` has it.
pub open spec fn walk_is_as_modelled(tcr: u64, sctlr: u64) -> bool {
    &&& tcr & 0x3f == 32  // T0SZ: addresses have 64 - 32 bits
    &&& tcr & 0x80 == 0  // EPD0: walks start at TTBR0_EL1
    &&& tcr & 0xc000 == 0  // TG0: pages of 4 KiB
    &&& tcr & 0x80_0000 != 0  // EPD1: no walks from TTBR1_EL1, for addresses at the top
    // Outputs of 32 bits (IPS). Off: ignoring the top byte of an address (TBI0), updates of
    // entries by hardware (HA, HD), ignoring limits in table entries (HPD0), and the rest.
    &&& tcr & 0xffff_ffff_0000_0000 == 0
    // The walk reads memory as the kernel writes it: write-back (IRGN0, ORGN0), inner
    // shareable (SH0), and with caches on (C). Else it could find old entries.
    &&& tcr & 0x3f00 == 0x3500
    &&& sctlr & 0x4 != 0
    &&& sctlr & 0x1 != 0  // M: the MMU is on
    &&& sctlr & 0x8_0000 == 0  // WXN: writable pages are not all protected from execution
    &&& sctlr & 0x200_0000 == 0  // EE: entries are little-endian
    // SPAN: an exception does not set PAN, which would keep the kernel from pages of tasks.
    &&& sctlr & 0x80_0000 != 0
}

/// With this value of `SCTLR_EL1`, tasks cannot mask interrupts (UMA), wait for them or for
/// events (nTWI, nTWE), or maintain caches (UCI, UCT, DZE). They run little-endian (E0E).
pub open spec fn confines_tasks(sctlr: u64) -> bool {
    &&& sctlr & 0x200 == 0 && sctlr & 0x100_0000 == 0
    &&& sctlr & 0x1_0000 == 0 && sctlr & 0x4_0000 == 0
    &&& sctlr & 0x400_0000 == 0 && sctlr & 0x8000 == 0 && sctlr & 0x4000 == 0
}

/// Bits 2 to 4 of an entry select a byte of `MAIR_EL1`, the kind of memory: 0x04 is for
/// devices (nGnRE), and 0xff normal memory, write-back.
pub open spec fn memory_kind(mair: u64, e: u64) -> u64 {
    (mair >> (8 * ((e >> 2) & 7))) & 0xff
}

// The registers

pub const MAIR: u64 = 0x04 | 0xff00;

/// 4 GiB of addresses, from `TTBR0_EL1` only. The tables are normal memory, write-back
/// and shareable.
pub const TCR: u64 = 32 | 0x100 | 0x400 | 0x3000 | 0x80_0000;

/// MMU, caches, and stack alignment checks on, and the bits that are always one.
pub const SCTLR: u64 = 0x30d0_0800 | 0x1 | 0x4 | 0x8 | 0x10 | 0x1000;

pub proof fn registers_are_right()
    ensures
        walk_is_as_modelled(TCR, SCTLR),
        confines_tasks(SCTLR),
{
    let (t, s) = (TCR, SCTLR);
    assert(t & 0x3f == 32 && t & 0x80 == 0 && t & 0xc000 == 0 && t & 0x80_0000 != 0 && t & 0xffff_ffff_0000_0000 == 0 && t & 0x3f00
        == 0x3500) by (bit_vector)
        requires
            t == 32u64 | 0x100 | 0x400 | 0x3000 | 0x80_0000,
    ;
    assert(s & 0x1 != 0 && s & 0x8_0000 == 0 && s & 0x200_0000 == 0 && s & 0x4 != 0 && s & 0x80_0000 != 0) by (bit_vector)
        requires
            s == 0x30d0_0800u64 | 0x1 | 0x4 | 0x8 | 0x10 | 0x1000,
    ;
    assert(s & 0x200 == 0 && s & 0x100_0000 == 0 && s & 0x1_0000 == 0 && s & 0x4_0000 == 0 && s & 0x400_0000 == 0 && s & 0x8000 == 0 && s & 0x4000 == 0)
        by (bit_vector)
        requires
            s == 0x30d0_0800u64 | 0x1 | 0x4 | 0x8 | 0x10 | 0x1000,
    ;
}

// The entries

/// Bytes per entry of level 3.
pub const PAGE: usize = 4096;

/// Entries per table.
pub const ENTRIES: usize = 512;

/// The table of level 3 covers 2 MiB from here, the start of RAM. The first GiB is for
/// devices, and nothing else is mapped.
pub const RAM: usize = 0x4000_0000;

const VALID: u64 = 0x1;

const TABLE_OR_PAGE: u64 = 0x2;

const NORMAL_MEMORY: u64 = 0x4; // index into MAIR_EL1; 0 is device memory

const EL0: u64 = 0x40;

const READ_ONLY: u64 = 0x80;

const INNER_SHAREABLE: u64 = 0x300;

const ACCESSED: u64 = 0x400;

const NEVER_EXECUTE_EL1: u64 = 0x20_0000_0000_0000;

const NEVER_EXECUTE_EL0: u64 = 0x40_0000_0000_0000;

/// The table of level 3 can express access to this range.
pub open spec fn covered_spec(range: Range) -> bool {
    RAM <= range.start <= range.end <= RAM + ENTRIES * PAGE
}

pub fn covered(range: Range) -> (r: bool)
    ensures
        r == covered_spec(range),
{
    RAM <= range.start && range.start <= range.end && range.end <= RAM + ENTRIES * PAGE
}

/// What the regions of a task say about an address.
pub open spec fn access_at(regions: Seq<(Range, Access)>, a: int) -> Option<Access> {
    if regions[0].0.contains(a) {
        Some(regions[0].1)
    } else if regions[1].0.contains(a) {
        Some(regions[1].1)
    } else if regions[2].0.contains(a) {
        Some(regions[2].1)
    } else if regions[3].0.contains(a) {
        Some(regions[3].1)
    } else {
        None
    }
}

/// What the kernel can do with a page that tasks can use like this: what they can, or
/// read and write if they can do nothing. It executes nothing but code.
pub open spec fn kernel_permits(access: Option<Access>, how: Use) -> bool {
    permits(if access is Some { access->0 } else { Access::ReadWrite }, how)
}

/// An entry of level 3 for the page at `address`. Without `access`, tasks can do nothing
/// with the page, and it may also be left out.
pub open spec fn page_right(e: u64, address: int, access: Option<Access>) -> bool {
    &&& access is Some ==> e & 3 == 3
    &&& e & 3 == 3 ==> {
        &&& e & 0xffff_ffff_f000 == address
        &&& stands_alone(e)
        &&& memory_kind(MAIR, e) == 0xff
        &&& e & 0x300 == 0x300  // inner shareable, as the walks are
        &&& forall|how: Use| #[trigger] leaf_allows(e, how) <==> access is Some && permits(access->0, how)
        &&& forall|how: Use| #[trigger] kernel_leaf_allows(e, how) <==> kernel_permits(access, how)
    }
}

/// The entry for a page that the kernel can use, and tasks as `access` says.
pub fn page(address: usize, access: Option<Access>) -> (e: u64)
    requires
        address % PAGE == 0,
        address < 0x1_0000_0000_0000,
    ensures
        page_right(e, address as int, access),
        e & 3 == 3,
{
    let permissions = match access {
        None => NEVER_EXECUTE_EL0 | NEVER_EXECUTE_EL1,
        Some(Access::Code) => EL0 | READ_ONLY,
        Some(Access::Read) => EL0 | READ_ONLY | NEVER_EXECUTE_EL0 | NEVER_EXECUTE_EL1,
        Some(Access::ReadWrite) => EL0 | NEVER_EXECUTE_EL0 | NEVER_EXECUTE_EL1,
    };
    let a = address as u64;
    let e = a | VALID | TABLE_OR_PAGE | NORMAL_MEMORY | INNER_SHAREABLE | ACCESSED | permissions;
    proof {
        let p = permissions;
        lemma_permissions();
        assert(e & 3 == 3 && e & 0xffff_ffff_f000 == a && e & 0x10_0000_0000_0000 == 0 && e & 0x400 != 0 && e & 0x300 == 0x300 && e & 0x40 == p & 0x40 && e
            & 0x80 == p & 0x80 && e & 0x20_0000_0000_0000 == p & 0x20_0000_0000_0000 && e & 0x40_0000_0000_0000 == p & 0x40_0000_0000_0000) by (bit_vector)
            requires
                e == a | 0x1 | 0x2 | 0x4 | 0x300 | 0x400 | p,
                a % 4096 == 0,
                a < 0x1_0000_0000_0000,
                p & 0xff9f_ffff_ffff_ff3f == 0,
        ;
        assert(((0x04u64 | 0xff00) >> (8 * ((e >> 2) & 7))) & 0xff == 0xff) by (bit_vector)
            requires
                e == a | 0x1 | 0x2 | 0x4 | 0x300 | 0x400 | p,
                a % 4096 == 0,
                p & 0xff9f_ffff_ffff_ff3f == 0,
        ;
        assert(8 * ((e >> 2) & 7) <= 56) by {
            assert((e >> 2) & 7 <= 7) by (bit_vector);
        }
    }
    e
}

/// The bits of the four kinds of permissions, in the order of `page`.
proof fn lemma_permissions()
    ensures
        ({
            let p = NEVER_EXECUTE_EL0 | NEVER_EXECUTE_EL1;
            p & 0xff9f_ffff_ffff_ff3f == 0 && p & 0x40 == 0 && p & 0x80 == 0 && p & 0x40_0000_0000_0000 != 0 && p & 0x20_0000_0000_0000 != 0
        }),
        ({
            let p = EL0 | READ_ONLY;
            p & 0xff9f_ffff_ffff_ff3f == 0 && p & 0x40 != 0 && p & 0x80 != 0 && p & 0x40_0000_0000_0000 == 0 && p & 0x20_0000_0000_0000 == 0
        }),
        ({
            let p = EL0 | READ_ONLY | NEVER_EXECUTE_EL0 | NEVER_EXECUTE_EL1;
            p & 0xff9f_ffff_ffff_ff3f == 0 && p & 0x40 != 0 && p & 0x80 != 0 && p & 0x40_0000_0000_0000 != 0 && p & 0x20_0000_0000_0000 != 0
        }),
        ({
            let p = EL0 | NEVER_EXECUTE_EL0 | NEVER_EXECUTE_EL1;
            p & 0xff9f_ffff_ffff_ff3f == 0 && p & 0x40 != 0 && p & 0x80 == 0 && p & 0x40_0000_0000_0000 != 0 && p & 0x20_0000_0000_0000 != 0
        }),
{
    assert(forall|p: u64| p == 0x40_0000_0000_0000u64 | 0x20_0000_0000_0000 ==> #[trigger] (p & 0xff9f_ffff_ffff_ff3f) == 0 && p & 0x40 == 0 && p & 0x80 == 0
        && p & 0x40_0000_0000_0000 != 0 && p & 0x20_0000_0000_0000 != 0) by (bit_vector);
    assert(forall|p: u64| p == 0x40u64 | 0x80 ==> #[trigger] (p & 0xff9f_ffff_ffff_ff3f) == 0 && p & 0x40 != 0 && p & 0x80 != 0 && p
        & 0x40_0000_0000_0000 == 0 && p & 0x20_0000_0000_0000 == 0) by (bit_vector);
    assert(forall|p: u64| p == 0x40u64 | 0x80 | 0x40_0000_0000_0000 | 0x20_0000_0000_0000 ==> #[trigger] (p & 0xff9f_ffff_ffff_ff3f) == 0
        && p & 0x40 != 0 && p & 0x80 != 0 && p & 0x40_0000_0000_0000 != 0 && p & 0x20_0000_0000_0000 != 0) by (bit_vector);
    assert(forall|p: u64| p == 0x40u64 | 0x40_0000_0000_0000 | 0x20_0000_0000_0000 ==> #[trigger] (p & 0xff9f_ffff_ffff_ff3f) == 0 && p
        & 0x40 != 0 && p & 0x80 == 0 && p & 0x40_0000_0000_0000 != 0 && p & 0x20_0000_0000_0000 != 0) by (bit_vector);
}

/// An entry of level 1 or 2 that leads to the table at `at`, and takes no rights away.
pub open spec fn leads_to(e: u64, at: int) -> bool {
    &&& e & 3 == 3
    &&& e & 0xffff_ffff_f000 == at
    &&& e & 0x7800_0000_0000_0000 == 0
}

fn table(at: usize) -> (e: u64)
    requires
        at % PAGE == 0,
        at < 0x1_0000_0000_0000,
    ensures
        leads_to(e, at as int),
{
    let a = at as u64;
    let e = a | VALID | TABLE_OR_PAGE;
    assert(e & 3 == 3 && e & 0xffff_ffff_f000 == a && e & 0x7800_0000_0000_0000 == 0) by (bit_vector)
        requires
            e == a | 0x1 | 0x2,
            a % 4096 == 0,
            a < 0x1_0000_0000_0000,
    ;
    e
}

pub open spec fn level1_right(e: u64, index: int, level2: int) -> bool {
    if index == 0 {
        // The devices, one to one. The kernel can read and write them, and tasks do nothing.
        &&& e & 3 == 1
        &&& e & 0xffff_c000_0000 == 0
        &&& stands_alone(e)
        &&& memory_kind(MAIR, e) == 0x04
        &&& forall|how: Use| !#[trigger] leaf_allows(e, how)
        &&& forall|how: Use| #[trigger] kernel_leaf_allows(e, how) <==> how != Use::Execute
    } else if index == 1 {
        leads_to(e, level2)
    } else {
        e & 3 == 0
    }
}

/// An entry of the first table, 1 GiB each, with the second table at `level2`.
pub fn level1(index: usize, level2: usize) -> (e: u64)
    requires
        level2 % PAGE == 0,
        level2 < 0x1_0000_0000_0000,
    ensures
        level1_right(e, index as int, level2 as int),
{
    assert(0u64 & 3 == 0) by (bit_vector);
    if index == 0 {
        let e = VALID | ACCESSED | NEVER_EXECUTE_EL0 | NEVER_EXECUTE_EL1;
        assert(e & 3 == 1 && e & 0xffff_c000_0000 == 0 && e & 0x10_0000_0000_0000 == 0 && e & 0x40 == 0 && e & 0x40_0000_0000_0000 != 0
            && e & 0x400 != 0 && e & 0x80 == 0 && e & 0x20_0000_0000_0000 != 0) by (bit_vector)
            requires
                e == 0x1u64 | 0x400 | 0x40_0000_0000_0000 | 0x20_0000_0000_0000,
        ;
        assert(((0x04u64 | 0xff00) >> (8 * ((e >> 2) & 7))) & 0xff == 0x04) by (bit_vector)
            requires
                e == 0x1u64 | 0x400 | 0x40_0000_0000_0000 | 0x20_0000_0000_0000,
        ;
        assert((e >> 2) & 7 <= 7) by (bit_vector);
        e
    } else if index == 1 {
        table(level2)
    } else {
        0
    }
}

pub open spec fn level2_right(e: u64, index: int, level3: int) -> bool {
    if index == 0 {
        leads_to(e, level3)
    } else {
        e & 3 == 0
    }
}

/// An entry of the second table, 2 MiB each, with the third table at `level3`.
pub fn level2(index: usize, level3: usize) -> (e: u64)
    requires
        level3 % PAGE == 0,
        level3 < 0x1_0000_0000_0000,
    ensures
        level2_right(e, index as int, level3 as int),
{
    assert(0u64 & 3 == 0) by (bit_vector);
    if index == 0 {
        table(level3)
    } else {
        0
    }
}

/// An entry of the third table, when it is first filled. The kernel can use all of `image`.
pub fn level3(index: usize, image: Range, regions: &[(Range, Access); 4]) -> (e: u64)
    requires
        index < ENTRIES,
    ensures
        page_right(e, RAM + PAGE * index, access_at(regions@, RAM + PAGE * index)),
        image.contains(RAM + PAGE * index) ==> e & 3 == 3,
{
    assert(0u64 & 3 == 0) by (bit_vector);
    let address = RAM + PAGE * index;
    let inside = |r: Range| -> (b: bool)
        ensures
            b == r.contains(address as int),
        { r.start <= address && address < r.end };
    let access = if inside(regions[0].0) {
        Some(regions[0].1)
    } else if inside(regions[1].0) {
        Some(regions[1].1)
    } else if inside(regions[2].0) {
        Some(regions[2].1)
    } else if inside(regions[3].0) {
        Some(regions[3].1)
    } else {
        None
    };
    if access.is_none() && !inside(image) {
        0
    } else {
        page(address, access)
    }
}

/// The entries of level 3 for a range: from the first up to, not including, the second.
pub open spec fn has_page(range: Range, index: int) -> bool {
    range.start <= RAM + PAGE * index < range.end
}

pub fn pages(range: Range) -> (r: (usize, usize))
    requires
        covered_spec(range),
        range.start as int % PAGE as int == 0,
        range.end as int % PAGE as int == 0,
    ensures
        r.0 <= r.1 <= ENTRIES,
        forall|i: int| r.0 <= i < r.1 <==> #[trigger] has_page(range, i),
{
    ((range.start - RAM) / PAGE, (range.end - RAM) / PAGE)
}

// The whole

/// The third table gives a task these regions.
pub open spec fn level3_gives(words: Seq<u64>, regions: Seq<(Range, Access)>) -> bool {
    &&& words.len() == ENTRIES
    &&& forall|i: int|
        0 <= i < ENTRIES ==> page_right(#[trigger] words[i], RAM + PAGE * i, access_at(regions, RAM + PAGE * i))
}

/// The third table leaves out no page of this range.
pub open spec fn maps(words: Seq<u64>, range: Range) -> bool {
    forall|i: int| 0 <= i < ENTRIES && has_page(range, i) ==> #[trigger] words[i] & 3 == 3
}

/// The three tables are in memory at these addresses, as the functions above compute them.
pub open spec fn in_memory(memory: spec_fn(int) -> u64, at: (int, int, int), words: Seq<u64>) -> bool {
    &&& forall|i: int| 0 <= i < ENTRIES ==> level1_right(#[trigger] memory(at.0 + 8 * i), i, at.1)
    &&& forall|i: int| 0 <= i < ENTRIES ==> level2_right(#[trigger] memory(at.1 + 8 * i), i, at.2)
    &&& forall|i: int| 0 <= i < ENTRIES ==> #[trigger] memory(at.2 + 8 * i) == words[i]
}

/// What the regions must be like for tables to express them.
pub open spec fn expressible(regions: Seq<(Range, Access)>) -> bool {
    &&& regions.len() == 4
    &&& forall|i: int| 0 <= i < 4 ==> (#[trigger] regions[i]).0.is_naturally_aligned(PAGE as int) && covered_spec(regions[i].0)
    &&& disjoint(regions)
}

/// With these tables a task can do what its regions permit and nothing else, at any
/// address, and what it uses is the memory at that very address.
pub proof fn tables_allow_the_regions(
    memory: spec_fn(int) -> u64,
    at: (int, int, int),
    words: Seq<u64>,
    regions: Seq<(Range, Access)>,
    a: int,
    how: Use,
)
    requires
        walk_is_as_modelled(TCR, SCTLR),  // by registers_are_right
        in_memory(memory, at, words),
        level3_gives(words, regions),
        expressible(regions),
    ensures
        tables_allow(memory, at.0, a, how) == regions_permit(regions, a, how),
        translate(memory, at.0, a) matches Some(m) ==> m.to == a && stands_alone(m.leaf) && memory_kind(MAIR, m.leaf)
            == if a < RAM { 0x04u64 } else { 0xff },
{
    lemma_granted(regions, a, how);
    if 0 <= a < 0x1_0000_0000 {
        let i1 = a / 0x4000_0000;
        let e1 = memory(at.0 + 8 * i1);
        assert(level1_right(e1, i1, at.1));
        if i1 == 1 {
            let i2 = a / 0x20_0000 % 512;
            let e2 = memory(at.1 + 8 * i2);
            assert(level2_right(e2, i2, at.2));
            if i2 == 0 {
                let i3 = a / 4096 % 512;
                let start = RAM + PAGE * i3;
                assert(start == a - a % 4096);
                let e3 = memory(at.2 + 8 * i3);
                assert(e3 == words[i3]);
                assert(page_right(e3, start, access_at(regions, start)));
                assert forall|i: int| 0 <= i < 4 implies (#[trigger] regions[i]).0.contains(a) == regions[i].0.contains(start) by {
                    lemma_whole_pages(regions[i].0);
                }
                assert(access_at(regions, a) == access_at(regions, start));
                assert((e1 | e2) & 0x2000_0000_0000_0000 == 0 && (e1 | e2) & 0x6000_0000_0000_0000 == 0 && (e1 | e2)
                    & 0x1000_0000_0000_0000 == 0) by (bit_vector)
                    requires
                        e1 & 0x7800_0000_0000_0000 == 0,
                        e2 & 0x7800_0000_0000_0000 == 0,
                ;
                assert(table_allows(e1 | e2, how));
                if e3 & 3 == 3 {
                    assert(leaf_allows(e3, how) <==> access_at(regions, start) is Some && permits(access_at(regions, start)->0, how));
                }
            } else {
                assert(e2 & 3 == 0);
            }
        } else if i1 == 0 {
            assert(!leaf_allows(e1, how));
        }
    }
}

/// With these tables the kernel can use its whole image, but execute nothing except code,
/// and it can read and write the devices.
pub proof fn tables_allow_the_kernel(
    memory: spec_fn(int) -> u64,
    at: (int, int, int),
    words: Seq<u64>,
    regions: Seq<(Range, Access)>,
    image: Range,
    a: int,
    how: Use,
)
    requires
        walk_is_as_modelled(TCR, SCTLR),  // by registers_are_right
        in_memory(memory, at, words),
        level3_gives(words, regions),
        maps(words, image),
        expressible(regions),
        covered_spec(image),
        image.start as int % PAGE as int == 0,
        image.end as int % PAGE as int == 0,
    ensures
        image.contains(a) ==> tables_allow_kernel(memory, at.0, a, how) == kernel_permits(access_at(regions, a), how),
        0 <= a < RAM ==> tables_allow_kernel(memory, at.0, a, how) == (how != Use::Execute),
{
    if 0 <= a < RAM {
        assert(level1_right(memory(at.0 + 8 * 0), 0, at.1));
        assert(kernel_leaf_allows(memory(at.0), how) <==> how != Use::Execute);
        assert(0u64 & 0x4000_0000_0000_0000 == 0 && 0u64 & 0x800_0000_0000_0000 == 0) by (bit_vector);
    } else if image.contains(a) {
        let e1 = memory(at.0 + 8 * 1);
        let e2 = memory(at.1 + 8 * 0);
        assert(level1_right(e1, 1, at.1) && level2_right(e2, 0, at.2));
        let i3 = a / 4096 % 512;
        let start = RAM + PAGE * i3;
        assert(start == a - a % 4096);
        let e3 = memory(at.2 + 8 * i3);
        assert(e3 == words[i3]);
        assert(has_page(image, i3));
        assert(page_right(e3, start, access_at(regions, start)));
        assert forall|i: int| 0 <= i < 4 implies (#[trigger] regions[i]).0.contains(a) == regions[i].0.contains(start) by {
            lemma_whole_pages(regions[i].0);
        }
        assert(access_at(regions, a) == access_at(regions, start));
        assert((e1 | e2) & 0x4000_0000_0000_0000 == 0 && (e1 | e2) & 0x800_0000_0000_0000 == 0) by (bit_vector)
            requires
                e1 & 0x7800_0000_0000_0000 == 0,
                e2 & 0x7800_0000_0000_0000 == 0,
        ;
        assert(kernel_leaf_allows(e3, how) <==> kernel_permits(access_at(regions, start), how));
    }
}

/// The third table after a change of stacks: first the pages of `old` are
/// closed to tasks, then those of `new` are opened.
pub open spec fn swapped(before: Seq<u64>, after: Seq<u64>, old: Range, new: Range) -> bool {
    &&& after.len() == before.len()
    &&& forall|i: int|
        0 <= i < ENTRIES ==> if has_page(new, i) {
            page_right(#[trigger] after[i], RAM + PAGE * i, Some(Access::ReadWrite)) && after[i] & 3 == 3
        } else if has_page(old, i) {
            page_right(after[i], RAM + PAGE * i, None) && after[i] & 3 == 3
        } else {
            after[i] == before[i]
        }
}

/// To go from one task to another, it is enough to swap the stacks.
pub proof fn swapping_stacks_is_enough(l: Layout, from: int, to: int, before: Seq<u64>, after: Seq<u64>)
    requires
        l.wf(),
        0 <= from < MAX_TASKS,
        0 <= to < MAX_TASKS,
        level3_gives(before, l.regions_spec(from)),
        swapped(before, after, l.stack_spec(from), l.stack_spec(to)),
    ensures
        level3_gives(after, l.regions_spec(to)),
        forall|image: Range| maps(before, image) ==> #[trigger] maps(after, image),
{
    let (was, is) = (l.regions_spec(from), l.regions_spec(to));
    lemma_stack(l, from);
    lemma_stack(l, to);
    assert forall|i: int| 0 <= i < ENTRIES implies page_right(#[trigger] after[i], RAM + PAGE * i, access_at(is, RAM + PAGE * i)) by {
        let a = RAM + PAGE * i;
        assert(page_right(before[i], a, access_at(was, a)));
        assert(l.stacks.contains(a) ==> l.protected(a));
        assert(l.stack_spec(from).contains(a) ==> l.stacks.contains(a));
        assert(l.stack_spec(to).contains(a) ==> l.stacks.contains(a));
        assert(l.stacks.contains(a) ==> !l.shared(a));
    }
}

/// With these tables, a task can do nothing at all with the kernel's memory or the
/// stack of another task, whatever address it uses to get there.
pub proof fn tables_isolate(
    memory: spec_fn(int) -> u64,
    at: (int, int, int),
    words: Seq<u64>,
    l: Layout,
    task: int,
    a: int,
    how: Use,
)
    requires
        l.wf(),
        l.unit == PAGE,
        0 <= task < MAX_TASKS,
        walk_is_as_modelled(TCR, SCTLR),  // by registers_are_right
        in_memory(memory, at, words),
        level3_gives(words, l.regions_spec(task)),
        expressible(l.regions_spec(task)),
        translate(memory, at.0, a) matches Some(m) && off_limits(l, task, m.to),
    ensures
        !tables_allow(memory, at.0, a, how),
{
    tables_allow_the_regions(memory, at, words, l.regions_spec(task), a, how);
    lemma_nothing_granted(l, task, a, how);
}

proof fn lemma_whole_pages(range: Range)
    requires
        range.is_naturally_aligned(PAGE as int),
    ensures
        range.start as int % 4096 == 0,
        range.end as int % 4096 == 0,
        forall|a: int| #[trigger] range.contains(a) == range.contains(a - a % 4096),
{
    lemma2_to64();
    lemma_natural_aligned(range, 12);
}

/// `access_at` looks for the first region, and `regions_permit` for any.
proof fn lemma_granted(regions: Seq<(Range, Access)>, a: int, how: Use)
    requires
        expressible(regions),
    ensures
        regions_permit(regions, a, how) <==> access_at(regions, a) is Some && permits(access_at(regions, a)->0, how),
        access_at(regions, a) is Some ==> RAM <= a < RAM + ENTRIES * PAGE,
{
    if regions_permit(regions, a, how) {
        let i = choose|i: int| 0 <= i < regions.len() && (#[trigger] regions[i]).0.contains(a) && permits(regions[i].1, how);
        assert(regions[i].0.contains(a));
        assert forall|j: int| 0 <= j < 4 && (#[trigger] regions[j]).0.contains(a) implies i == j by {}
    }
    assert(covered_spec(regions[0].0) && covered_spec(regions[1].0) && covered_spec(regions[2].0) && covered_spec(regions[3].0));
}

} // verus!
