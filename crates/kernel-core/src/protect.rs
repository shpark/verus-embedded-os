//! The words that the firmware writes to the registers of the memory protection,
//! and what the hardware makes of them. The `open spec` functions about
//! hardware are trusted: compare them with the manuals.
use crate::memory::*;
#[cfg(verus_keep_ghost)]
use crate::types::MAX_TASKS;
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::arithmetic::power2::*;

verus! {

#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub enum Use {
    Read,
    Write,
    Execute,
}

pub open spec fn permits(access: Access, how: Use) -> bool {
    match how {
        Use::Read => true,
        Use::Write => access == Access::ReadWrite,
        Use::Execute => access == Access::Code,
    }
}

/// One of the regions of a task permits it.
pub open spec fn regions_permit(regions: Seq<(Range, Access)>, a: int, how: Use) -> bool {
    exists|i: int| 0 <= i < regions.len() && (#[trigger] regions[i]).0.contains(a) && permits(regions[i].1, how)
}

// RISC-V physical memory protection (PMP)

/// The permission bits of an entry. 1, 2 and 4 by the manual, but not on every chip.
#[derive(Clone, Copy)]
pub struct PmpBits {
    pub read: u8,
    pub write: u8,
    pub execute: u8,
}

impl PmpBits {
    pub open spec fn wf(self) -> bool {
        &&& self.read == 1 || self.read == 2 || self.read == 4
        &&& self.write == 1 || self.write == 2 || self.write == 4
        &&& self.execute == 1 || self.execute == 2 || self.execute == 4
        &&& self.read != self.write && self.write != self.execute && self.execute != self.read
    }

    pub open spec fn of(self, how: Use) -> u8 {
        match how {
            Use::Read => self.read,
            Use::Write => self.write,
            Use::Execute => self.execute,
        }
    }
}

/// The first entries, by number: `pmpaddr` and the bytes of `pmpcfg`.
#[derive(Clone, Copy)]
pub struct Pmp {
    pub addr: [usize; 5],
    pub config: [u8; 5],
}

/// Bits 3 and 4 select how an entry matches. All of ours are off or NAPOT.
const NAPOT: u8 = 0x18;

impl Pmp {
    pub open spec fn matches(self, i: int, a: int) -> bool {
        self.config@[i] & 0x18 == 0x18 && napot_has(self.addr@[i] as nat, a)
    }

    /// The lowest entry that matches decides.
    pub open spec fn allows(self, bits: PmpBits, a: int, how: Use) -> bool {
        exists|i: int| #[trigger] self.decides(i, a) && self.config@[i] & bits.of(how) != 0
    }

    /// Further entries have no say.
    pub open spec fn decided(self, a: int) -> bool {
        exists|i: int| #[trigger] self.decides(i, a)
    }

    pub open spec fn decides(self, i: int, a: int) -> bool {
        0 <= i < 5 && self.matches(i, a) && forall|j: int| 0 <= j < i ==> !#[trigger] self.matches(j, a)
    }
}

/// The addresses of a machine with 32-bit addresses, or with 56 bits as RV64 has.
pub open spec fn address_limit() -> int {
    if usize::MAX == 0xffff_ffff {
        0x1_0000_0000
    } else {
        0x100_0000_0000_0000
    }
}

pub open spec fn pmp_config(access: Access, bits: PmpBits) -> u8 {
    0x18 | bits.read | (if permits(access, Use::Write) { bits.write } else { 0 }) | (if permits(access, Use::Execute) {
        bits.execute
    } else {
        0
    })
}

fn config(access: Access, bits: PmpBits) -> (c: u8)
    requires
        bits.wf(),
    ensures
        c == pmp_config(access, bits),
        c & 0x18 == 0x18,
        c & 0x80 == 0,
        forall|how: Use| c & #[trigger] bits.of(how) != 0 <==> permits(access, how),
{
    let (r, w, x) = (bits.read, bits.write, bits.execute);
    let w0 = if let Access::ReadWrite = access { w } else { 0 };
    let x0 = if let Access::Code = access { x } else { 0 };
    let c = NAPOT | r | w0 | x0;
    assert(c & 0x18 == 0x18 && c & 0x80 == 0 && c & r != 0 && (c & w != 0 <==> w0 == w) && (c & x != 0 <==> x0 == x)) by (bit_vector)
        requires
            c == 0x18 | r | w0 | x0,
            r == 1 || r == 2 || r == 4,
            w == 1 || w == 2 || w == 4,
            x == 1 || x == 2 || x == 4,
            r != w && w != x && x != r,
            w0 == w || w0 == 0,
            x0 == x || x0 == 0,
    ;
    c
}

pub open spec fn everything_spec() -> usize {
    if usize::MAX == 0xffff_ffff {
        0x1fff_ffff
    } else {
        0x1f_ffff_ffff_ffff as usize
    }
}

/// `pmpaddr` for the whole address space.
fn everything() -> (y: usize)
    ensures
        y == everything_spec(),
        forall|a: int| 0 <= a < address_limit() ==> #[trigger] napot_has(y as nat, a),
{
    proof {
        lemma2_to64();
        lemma2_to64_rest();
        lemma_ones(29, 0);
        lemma_ones(53, 0);
        assert(usize::MAX == 0xffff_ffff || usize::MAX == 0xffff_ffff_ffff_ffff);
    }
    if usize::MAX == 0xffff_ffff {
        0x1fff_ffff
    } else {
        (0x1f_ffff_ffff_ffffu64) as usize
    }
}

/// What `pmp` computes, word by word.
pub open spec fn pmp_addr(regions: Seq<(Range, Access)>) -> Seq<usize> {
    seq![
        napot_spec(regions[3].0),
        napot_spec(regions[0].0),
        napot_spec(regions[1].0),
        napot_spec(regions[2].0),
        everything_spec(),
    ]
}

pub open spec fn pmp_configs(regions: Seq<(Range, Access)>, bits: PmpBits, deny_rest: bool) -> Seq<u8> {
    seq![
        pmp_config(regions[3].1, bits),
        pmp_config(regions[0].1, bits),
        pmp_config(regions[1].1, bits),
        pmp_config(regions[2].1, bits),
        if deny_rest { 0x18 } else { 0 },
    ]
}

/// To go from one task to another, it is enough to write the address of the first
/// entry: then all words are those that `pmp` computes for the other task.
pub proof fn switching_changes_the_stack_only(l: Layout, from: int, to: int, bits: PmpBits, deny_rest: bool)
    ensures
        pmp_addr(l.regions_spec(to)) == pmp_addr(l.regions_spec(from)).update(0, napot_spec(l.stack_spec(to))),
        pmp_configs(l.regions_spec(to), bits, deny_rest) == pmp_configs(l.regions_spec(from), bits, deny_rest),
{
    assert(pmp_addr(l.regions_spec(to)) =~= pmp_addr(l.regions_spec(from)).update(0, napot_spec(l.stack_spec(to))));
    assert(pmp_configs(l.regions_spec(to), bits, deny_rest) =~= pmp_configs(l.regions_spec(from), bits, deny_rest));
}

/// The entries for the regions of a task: its stack, code, constants and
/// variables. With `deny_rest`, one more entry matches everything and allows
/// nothing, for chips where fixed entries behind ours would allow more.
pub fn pmp(regions: &[(Range, Access); 4], bits: PmpBits, deny_rest: bool) -> (r: Pmp)
    requires
        bits.wf(),
        forall|i: int| 0 <= i < 4 ==> (#[trigger] regions@[i]).0.is_naturally_aligned(8),
        disjoint(regions@),
    ensures
// A task can do what its regions permit, and nothing else.

        forall|a: int, how: Use| #[trigger] r.allows(bits, a, how) == regions_permit(regions@, a, how),
        // Entries behind these have no say, or else these do not depend on their order.
        deny_rest ==> forall|a: int| 0 <= a < address_limit() ==> #[trigger] r.decided(a),
        !deny_rest ==> forall|a: int, i: int, j: int|
            0 <= i < 5 && 0 <= j < 5 && #[trigger] r.matches(i, a) && #[trigger] r.matches(j, a) ==> i == j,
        r.addr@ == pmp_addr(regions@),
        r.config@ == pmp_configs(regions@, bits, deny_rest),
{
    let [(text, a0), (rodata, a1), (data, a2), (stack, a3)] = *regions;
    assert(regions@[0] == (text, a0) && regions@[1] == (rodata, a1) && regions@[2] == (data, a2) && regions@[3] == (stack, a3));
    let last = if deny_rest { NAPOT } else { 0 };
    let r = Pmp {
        addr: [napot(stack), napot(text), napot(rodata), napot(data), everything()],
        config: [config(a3, bits), config(a0, bits), config(a1, bits), config(a2, bits), last],
    };
    proof {
        assert(r.addr@ =~= pmp_addr(regions@));
        assert(r.config@ =~= pmp_configs(regions@, bits, deny_rest));
        assert(0u8 & 0x18 == 0 && 0x18u8 & 0x18 == 0x18) by (bit_vector);
        assert(0x18u8 & 1 == 0 && 0x18u8 & 2 == 0 && 0x18u8 & 4 == 0) by (bit_vector);
        assert(0u8 & 1 == 0 && 0u8 & 2 == 0 && 0u8 & 4 == 0) by (bit_vector);
        // Entry i is for region of(i).
        let of = |i: int| if i == 0 { 3int } else { i - 1 };
        assert forall|i: int, a: int| 0 <= i < 4 implies #[trigger] r.matches(i, a) == regions@[of(i)].0.contains(a) by {}
        assert forall|i: int, how: Use| 0 <= i < 4 implies (#[trigger] r.config@[i] & #[trigger] bits.of(how) != 0 <==> permits(
            regions@[of(i)].1,
            how,
        )) by {}
        assert forall|i: int, j: int, a: int| 0 <= i < 4 && 0 <= j < 4 && #[trigger] r.matches(i, a) && #[trigger] r.matches(j, a) implies i
            == j by {
            assert(regions@[of(i)].0.contains(a) && regions@[of(j)].0.contains(a));
        }
        assert forall|a: int, how: Use| #[trigger] r.allows(bits, a, how) == regions_permit(regions@, a, how) by {
            if regions_permit(regions@, a, how) {
                let k = choose|k: int| 0 <= k < 4 && (#[trigger] regions@[k]).0.contains(a) && permits(regions@[k].1, how);
                let i = if k == 3 { 0 } else { k + 1 };
                assert(of(i) == k);
                assert(r.matches(i, a));
                assert(r.decides(i, a));
            }
            if r.allows(bits, a, how) {
                let i = choose|i: int| #[trigger] r.decides(i, a) && r.config@[i] & bits.of(how) != 0;
                assert(i != 4);
                assert(regions@[of(i)].0.contains(a) && permits(regions@[of(i)].1, how));
            }
        }
        if deny_rest {
            assert forall|a: int| 0 <= a < address_limit() implies #[trigger] r.decided(a) by {
                assert(r.matches(4, a));
                if r.matches(0, a) {
                    assert(r.decides(0, a));
                } else if r.matches(1, a) {
                    assert(r.decides(1, a));
                } else if r.matches(2, a) {
                    assert(r.decides(2, a));
                } else if r.matches(3, a) {
                    assert(r.decides(3, a));
                } else {
                    assert(r.decides(4, a));
                }
            }
        }
    }
    r
}

// Armv8-M memory protection unit (MPU)

/// `MPU_RBAR` and `MPU_RLAR` of one region. Attribute 0, not shareable.
#[derive(Clone, Copy)]
pub struct MpuRegion {
    pub rbar: u32,
    pub rlar: u32,
}

impl MpuRegion {
    /// The low five bits of the base count as 0, and those of the limit as 1.
    pub open spec fn matches(self, a: int) -> bool {
        self.rlar & 1 == 1 && (self.rbar & 0xffff_ffe0) <= a <= (self.rlar | 0x1f)
    }

    /// For unprivileged code: bit 0 forbids to execute, bit 1 allows access
    /// without privilege, and bit 2 makes the region read-only.
    pub open spec fn allows(self, how: Use) -> bool {
        match how {
            Use::Read => self.rbar & 2 != 0,
            Use::Write => self.rbar & 6 == 2,
            Use::Execute => self.rbar & 3 == 2,
        }
    }
}

/// The registers for a region. Regions must not overlap: an address in two of
/// them causes a fault.
pub fn mpu(range: Range, access: Access) -> (r: MpuRegion)
    requires
        range.is_naturally_aligned(32),
        range.end <= 0xffff_ffff,
    ensures
        forall|a: int| #[trigger] r.matches(a) <==> range.contains(a),
        forall|how: Use| #[trigger] r.allows(how) <==> permits(access, how),
{
    proof {
        lemma2_to64();
        lemma_natural_aligned(range, 5);
    }
    let bits: u32 = match access {
        Access::Code => 0b110,
        Access::Read => 0b111,
        Access::ReadWrite => 0b011,
    };
    let start = range.start as u32;
    let last = (range.end - 1) as u32;
    let rbar = start | bits;
    let rlar = (last & 0xffff_ffe0) | 1;
    assert(rbar & 0xffff_ffe0 == start && rbar & 2 == bits & 2 && rbar & 6 == bits & 6 && rbar & 3 == bits & 3) by (bit_vector)
        requires
            start % 32 == 0,
            bits < 32,
            rbar == start | bits,
    ;
    assert(rlar & 1 == 1 && rlar | 0x1f == last) by (bit_vector)
        requires
            last % 32 == 31,
            rlar == (last & 0xffff_ffe0) | 1,
    ;
    assert(6u32 & 2 == 2 && 6u32 & 6 == 6 && 6u32 & 3 == 2 && 7u32 & 2 == 2 && 7u32 & 6 == 6 && 7u32 & 3 == 3 && 3u32 & 2 == 2 && 3u32 & 6
        == 2 && 3u32 & 3 == 3) by (bit_vector);
    MpuRegion { rbar, rlar }
}

/// What unprivileged code may do with these regions on. Without a match it may do
/// nothing; the rest of the default memory map is for privileged code only. That no
/// other region is on is trusted: one more could allow more.
pub open spec fn mpu_allows(words: Seq<MpuRegion>, a: int, how: Use) -> bool {
    exists|i: int| 0 <= i < words.len() && #[trigger] words[i].matches(a) && words[i].allows(how)
}

// From registers to isolation

/// What a task may do is defined twice: by `regions_permit` here, and by `task_can_read`,
/// `task_can_write` and `task_can_execute` in `memory`. Both definitions agree.
pub proof fn rights_definitions_agree(l: Layout, task: int, a: int, how: Use)
    ensures
        regions_permit(l.regions_spec(task), a, how) == match how {
            Use::Read => l.task_can_read(task, a),
            Use::Write => l.task_can_write(task, a),
            Use::Execute => l.task_can_execute(task, a),
        },
{
    let regions = l.regions_spec(task);
    if regions_permit(regions, a, how) {
        let i = choose|i: int| 0 <= i < regions.len() && (#[trigger] regions[i]).0.contains(a) && permits(regions[i].1, how);
        assert(l.regions_spec(task)[i].0.contains(a));
    }
}

/// `a` is in the kernel's memory or in the stack of another task.
pub open spec fn off_limits(l: Layout, task: int, a: int) -> bool {
    l.kernel.contains(a) || exists|other: int| 0 <= other < MAX_TASKS && other != task && #[trigger] l.stack_spec(other).contains(a)
}

pub proof fn lemma_nothing_granted(l: Layout, task: int, a: int, how: Use)
    requires
        l.wf(),
        0 <= task < MAX_TASKS,
        off_limits(l, task, a),
    ensures
        !regions_permit(l.regions_spec(task), a, how),
{
    tasks_are_isolated(l, task, a);
    rights_definitions_agree(l, task, a, how);
    // What may be executed may be read.
    rights_definitions_agree(l, task, a, Use::Read);
}

/// With the PMP entries of its regions, a task can do nothing at all with the
/// kernel's memory or the stack of another task. The last condition is what `pmp`
/// guarantees. That no entry behind these allows more is trusted, unless `deny_rest`
/// shuts them out.
pub proof fn pmp_isolates(l: Layout, task: int, r: Pmp, bits: PmpBits, a: int, how: Use)
    requires
        l.wf(),
        0 <= task < MAX_TASKS,
        off_limits(l, task, a),
        forall|x: int, u: Use| #[trigger] r.allows(bits, x, u) == regions_permit(l.regions_spec(task), x, u),
    ensures
        !r.allows(bits, a, how),
{
    lemma_nothing_granted(l, task, a, how);
}

/// The same for the MPU, with one region for each of the task's. The last
/// two conditions are what `mpu` guarantees for each.
pub proof fn mpu_isolates(l: Layout, task: int, words: Seq<MpuRegion>, a: int, how: Use)
    requires
        l.wf(),
        0 <= task < MAX_TASKS,
        off_limits(l, task, a),
        words.len() == 4,
        forall|i: int, x: int| 0 <= i < 4 ==> (#[trigger] words[i].matches(x) <==> l.regions_spec(task)[i].0.contains(x)),
        forall|i: int, u: Use| 0 <= i < 4 ==> (#[trigger] words[i].allows(u) <==> permits(l.regions_spec(task)[i].1, u)),
    ensures
        !mpu_allows(words, a, how),
{
    lemma_nothing_granted(l, task, a, how);
    if mpu_allows(words, a, how) {
        let i = choose|i: int| 0 <= i < words.len() && #[trigger] words[i].matches(a) && words[i].allows(how);
        assert(l.regions_spec(task)[i].0.contains(a));
    }
}

} // verus!
