//! Which memory a task may use. The firmware programs the memory protection of
//! the CPU with exactly the regions that `Layout::regions` returns.
#[cfg(verus_keep_ghost)]
use crate::context::*;
use crate::types::MAX_TASKS;
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::arithmetic::{div_mod::lemma_fundamental_div_mod, power2::*};

verus! {

#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub enum Access {
    /// Read and execute.
    Code,
    Read,
    ReadWrite,
}

/// Addresses from `start` up to, not including, `end`.
#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub struct Range {
    pub start: usize,
    pub end: usize,
}

impl Range {
    pub open spec fn contains(self, a: int) -> bool {
        self.start <= a < self.end
    }

    pub open spec fn size(self) -> int {
        self.end - self.start
    }

    /// What every memory protection unit can express as one region: a power of two
    /// of at least `unit` bytes, at a multiple of its size.
    pub open spec fn is_naturally_aligned(self, unit: int) -> bool {
        self.start < self.end && is_naturally_aligned(self.start as int, self.size(), unit)
    }

    fn ok(self, unit: usize) -> (r: bool)
        requires
            unit > 0,
        ensures
            r ==> self.is_naturally_aligned(unit as int),
    {
        reveal(is_naturally_aligned);
        self.start < self.end && self.end - self.start >= unit && check_pow2(self.end - self.start) && self.start % (self.end
            - self.start) == 0
    }

    fn apart(self, other: Range) -> (r: bool)
        requires
            self.start <= self.end,
            other.start <= other.end,
        ensures
            r ==> forall|a: int| !(self.contains(a) && #[trigger] other.contains(a)),
    {
        self.end <= other.start || other.end <= self.start
    }
}

#[verifier::opaque]
pub open spec fn is_naturally_aligned(start: int, size: int, unit: int) -> bool {
    size >= unit && is_pow2(size) && start % size == 0
}

pub open spec fn is_pow2(x: int) -> bool {
    exists|n: nat| x == pow2(n)
}

fn check_pow2(x: usize) -> (r: bool)
    ensures
        r ==> is_pow2(x as int),
    decreases x,
{
    if x == 1 {
        proof {
            lemma2_to64();
            assert(x == pow2(0));
        }
        true
    } else if x > 0 && x % 2 == 0 && check_pow2(x / 2) {
        proof {
            let n = choose|n: nat| (x / 2) as int == pow2(n);
            lemma_pow2_unfold(n + 1);
            assert(x == pow2(n + 1));
        }
        true
    } else {
        false
    }
}

/// How many ones `y` ends in, in binary.
pub open spec fn ones(y: nat) -> nat
    decreases y,
{
    if y % 2 == 1 {
        1 + ones(y / 2)
    } else {
        0
    }
}

/// The addresses that a `pmpaddr` register with value `y` matches in NAPOT mode
/// (RISC-V privileged architecture, 3.7.1): `n` trailing ones mean 2^(n+3) bytes, and
/// the bits above them and one zero are the address, without its last two bits.
pub open spec fn napot_has(y: nat, a: int) -> bool {
    let start = 4 * (y - (pow2(ones(y)) - 1));
    start <= a < start + 8 * pow2(ones(y))
}

pub open spec fn napot_spec(range: Range) -> usize {
    (range.start / 4 + (range.size() / 8 - 1)) as usize
}

/// The value of `pmpaddr` for a region.
pub fn napot(range: Range) -> (y: usize)
    requires
        range.is_naturally_aligned(8),
    ensures
        y == napot_spec(range),
        forall|a: int| #[trigger] napot_has(y as nat, a) <==> range.contains(a),
{
    let size = range.end - range.start;
    proof {
        reveal(is_naturally_aligned);
        let n = choose|n: nat| size as int == pow2(n);
        lemma2_to64();
        if n < 3 {
            lemma_pow2_strictly_increases(n, 3);
        }
        lemma_pow2_adds((n - 3) as nat, 3);
        let k = range.start as int / size as int;
        assert(range.start == size * k) by {
            lemma_fundamental_div_mod(range.start as int, size as int);
        }
        assert(k >= 0) by (nonlinear_arith)
            requires
                range.start == size * k,
                range.start >= 0,
                size > 0,
        ;
        let p = pow2((n - 3) as nat) as int;
        assert(size * k == 8 * (p * k)) by (nonlinear_arith)
            requires
                size == p * 8,
        ;
        lemma_ones((n - 3) as nat, k as nat);
        assert(2 * k * p == 2 * (p * k)) by (nonlinear_arith);
    }
    range.start / 4 + (size / 8 - 1)
}

pub proof fn lemma_ones(n: nat, k: nat)
    ensures
        2 * k * pow2(n) + pow2(n) - 1 >= 0,
        ones((2 * k * pow2(n) + pow2(n) - 1) as nat) == n,
    decreases n,
{
    lemma_pow2_pos(n);
    let y = 2 * k * pow2(n) + pow2(n) - 1;
    assert(2 * k * pow2(n) >= 0) by (nonlinear_arith);
    if n == 0 {
        lemma2_to64();
        assert(y == 2 * k);
    } else {
        let m = (n - 1) as nat;
        lemma_pow2_unfold(n);
        lemma_pow2_pos(m);
        lemma_ones(m, k);
        assert(2 * k * pow2(n) == 2 * (2 * k * pow2(m))) by (nonlinear_arith)
            requires
                pow2(n) == 2 * pow2(m),
        ;
        let h = 2 * k * pow2(m) + pow2(m) - 1;
        assert(y == 2 * h + 1);
        assert(y as nat / 2 == h);
    }
}

/// The ends of a naturally aligned region are multiples of any smaller power of two.
pub proof fn lemma_natural_aligned(range: Range, n: nat)
    requires
        range.is_naturally_aligned(pow2(n) as int),
    ensures
        range.start as int % pow2(n) as int == 0,
        range.end as int % pow2(n) as int == 0,
{
    reveal(is_naturally_aligned);
    let size = range.size();
    let unit = pow2(n) as int;
    let m = choose|m: nat| size == pow2(m);
    lemma_pow2_pos(n);
    if m < n {
        lemma_pow2_strictly_increases(m, n);
    }
    lemma_pow2_adds((m - n) as nat, n);
    let q = pow2((m - n) as nat) as int;
    let k = range.start as int / size;
    lemma_fundamental_div_mod(range.start as int, size);
    assert(range.start == unit * (q * k)) by (nonlinear_arith)
        requires
            range.start == size * k,
            size == q * unit,
    ;
    assert(range.end == unit * (q * k + q)) by (nonlinear_arith)
        requires
            range.start == unit * (q * k),
            range.end == range.start + q * unit,
    ;
    vstd::arithmetic::div_mod::lemma_mod_multiples_basic(q * k, unit);
    vstd::arithmetic::div_mod::lemma_mod_multiples_basic(q * k + q, unit);
    assert(unit * (q * k) == (q * k) * unit && unit * (q * k + q) == (q * k + q) * unit) by (nonlinear_arith);
}

/// No address is in two of the regions.
pub open spec fn disjoint(regions: Seq<(Range, Access)>) -> bool {
    forall|i: int, j: int, a: int|
        0 <= i < regions.len() && 0 <= j < regions.len() && #[trigger] regions[i].0.contains(a) && #[trigger] regions[j].0.contains(a) ==> i == j
}

/// Where the linker put things.
#[derive(Clone, Copy)]
pub struct Layout {
    /// Code of the whole system.
    pub text: Range,
    /// Constants of the whole system.
    pub rodata: Range,
    /// Variables of the application, which its tasks share.
    pub data: Range,
    /// The kernel's own variables, save areas and stack.
    pub kernel: Range,
    /// One save area after another, by task index. Part of `kernel`.
    pub contexts: Range,
    pub context_size: usize,
    /// One stack after another, by task index.
    pub stacks: Range,
    pub stack_size: usize,
    /// The granularity of the memory protection in bytes.
    pub unit: usize,
}

impl Layout {
    pub open spec fn wf(self) -> bool {
        let unit = self.unit as int;
        &&& unit > 0
        &&& self.text.is_naturally_aligned(unit) && self.rodata.is_naturally_aligned(unit) && self.data.is_naturally_aligned(unit)
        &&& self.stack_size > 0 && is_naturally_aligned(self.stacks.start as int, self.stack_size as int, unit)
        &&& self.stacks.start + MAX_TASKS * self.stack_size == self.stacks.end
        &&& self.kernel.start <= self.contexts.start < self.contexts.end <= self.kernel.end
        &&& self.contexts.start % 16 == 0 && self.context_size % 16 == 0
        &&& self.context_size > 0
        &&& self.contexts.start + MAX_TASKS * self.context_size == self.contexts.end
        // What must be protected does not overlap what every task may use.
        &&& forall|a: int| #[trigger] self.protected(a) ==> !self.shared(a)
        &&& forall|a: int| #[trigger] self.kernel.contains(a) ==> !self.stacks.contains(a)
        &&& forall|a: int| #[trigger] self.data.contains(a) ==> !self.text.contains(a) && !self.rodata.contains(a)
        &&& forall|a: int| #[trigger] self.text.contains(a) ==> !self.rodata.contains(a)
        &&& forall|a: int| #[trigger] self.stacks.contains(a) ==> !self.text.contains(a) && !self.rodata.contains(a)
    }

    pub open spec fn shared(self, a: int) -> bool {
        self.text.contains(a) || self.rodata.contains(a) || self.data.contains(a)
    }

    pub open spec fn protected(self, a: int) -> bool {
        self.kernel.contains(a) || self.stacks.contains(a)
    }

    pub open spec fn stack_spec(self, task: int) -> Range {
        Range {
            start: (self.stacks.start + task * self.stack_size) as usize,
            end: (self.stacks.start + (task + 1) * self.stack_size) as usize,
        }
    }

    /// Check a layout.
    pub fn check(self) -> (r: bool)
        ensures
            r ==> self.wf(),
    {
        reveal(is_naturally_aligned);
        let unit = self.unit;
        if unit == 0 || self.stack_size < unit || !check_pow2(self.stack_size) || self.stacks.start % self.stack_size != 0 {
            return false;
        }
        let fits = self.stacks.start <= self.stacks.end && self.stack_size <= usize::MAX / MAX_TASKS && self.stacks.end
            - self.stacks.start == MAX_TASKS * self.stack_size;
        let saved = self.kernel.start <= self.contexts.start && self.contexts.start < self.contexts.end && self.contexts.end
            <= self.kernel.end && self.contexts.start % 16 == 0 && self.context_size % 16 == 0 && self.context_size > 0
            && self.context_size <= usize::MAX / MAX_TASKS && self.contexts.end - self.contexts.start == MAX_TASKS
            * self.context_size;
        saved && fits && self.text.ok(unit) && self.rodata.ok(unit) && self.data.ok(unit)
            && self.kernel.apart(self.text) && self.kernel.apart(self.rodata) && self.kernel.apart(self.data)
            && self.kernel.apart(self.stacks) && self.stacks.apart(self.text) && self.stacks.apart(self.rodata)
            && self.stacks.apart(self.data) && self.data.apart(self.text) && self.data.apart(self.rodata) && self.text.apart(self.rodata)
    }

    /// Where the save area of a task starts.
    pub open spec fn save_area(self, task: int) -> int {
        self.contexts.start + task * self.context_size
    }

    /// The stack of a task.
    pub fn stack(self, task: usize) -> (r: Range)
        requires
            self.wf(),
            task < MAX_TASKS,
        ensures
            r == self.stack_spec(task as int),
            r.is_naturally_aligned(self.unit as int),
            r.start + self.stack_size == r.end,
            self.stacks.start <= r.start,
            r.end <= self.stacks.end,
    {
        proof {
            lemma_stack(self, task as int);
            reveal(is_naturally_aligned);
            vstd::arithmetic::div_mod::lemma_mod_multiples_vanish(task as int, self.stacks.start as int, self.stack_size as int);
            assert(self.stack_size * task == task * self.stack_size) by (nonlinear_arith);
        }
        let start = self.stacks.start + task * self.stack_size;
        Range { start, end: start + self.stack_size }
    }

    /// All that a task may use, and how. Its own stack is the last one.
    pub fn regions(self, task: usize) -> (r: [(Range, Access); 4])
        requires
            self.wf(),
            task < MAX_TASKS,
        ensures
            r@ == self.regions_spec(task as int),
            forall|i: int| 0 <= i < 4 ==> (#[trigger] r@[i]).0.is_naturally_aligned(self.unit as int),
            disjoint(r@),
    {
        let r = [
            (self.text, Access::Code),
            (self.rodata, Access::Read),
            (self.data, Access::ReadWrite),
            (self.stack(task), Access::ReadWrite),
        ];
        proof {
            assert(r@ =~= self.regions_spec(task as int));
            assert forall|i: int, j: int, a: int|
                0 <= i < 4 && 0 <= j < 4 && #[trigger] r@[i].0.contains(a) && #[trigger] r@[j].0.contains(a) implies i == j by {
                let stack = self.stack_spec(task as int);
                assert(stack.contains(a) ==> self.stacks.contains(a));
                assert(self.text.contains(a) ==> !self.rodata.contains(a));
                assert(self.data.contains(a) ==> !self.text.contains(a) && !self.rodata.contains(a));
                assert(self.stacks.contains(a) ==> !self.text.contains(a) && !self.rodata.contains(a));
                assert(self.protected(a) ==> !self.shared(a));
                assert(self.stacks.contains(a) ==> self.protected(a));
            }
        }
        r
    }

    pub open spec fn regions_spec(self, task: int) -> Seq<(Range, Access)> {
        seq![
            (self.text, Access::Code),
            (self.rodata, Access::Read),
            (self.data, Access::ReadWrite),
            (self.stack_spec(task), Access::ReadWrite),
        ]
    }

    /// The memory protection lets `task` read address `a`.
    pub open spec fn task_can_read(self, task: int, a: int) -> bool {
        exists|i: int| 0 <= i < 4 && (#[trigger] self.regions_spec(task)[i]).0.contains(a)
    }

    pub open spec fn task_can_write(self, task: int, a: int) -> bool {
        exists|i: int| 0 <= i < 4 && (#[trigger] self.regions_spec(task)[i]).0.contains(a) && self.regions_spec(task)[i].1 == Access::ReadWrite
    }

    pub open spec fn task_can_execute(self, task: int, a: int) -> bool {
        exists|i: int| 0 <= i < 4 && (#[trigger] self.regions_spec(task)[i]).0.contains(a) && self.regions_spec(task)[i].1 == Access::Code
    }
}

/// A task can run the code, read the constants, and use the variables and its
/// own stack, but not execute them.
pub proof fn tasks_have_what_they_need(l: Layout, task: int, a: int)
    requires
        l.wf(),
        0 <= task < MAX_TASKS,
    ensures
        l.text.contains(a) ==> l.task_can_execute(task, a),
        l.text.contains(a) || l.rodata.contains(a) ==> l.task_can_read(task, a),
        l.data.contains(a) || l.stack_spec(task).contains(a) ==> l.task_can_read(task, a) && l.task_can_write(task, a) && !l.task_can_execute(task, a),
{
    let own = l.stack_spec(task);
    let regions = l.regions_spec(task);
    assert(own.contains(a) ==> l.stacks.contains(a)) by {
        lemma_stack(l, task);
    }
    assert(regions[0] == (l.text, Access::Code) && regions[1] == (l.rodata, Access::Read));
    assert(regions[2] == (l.data, Access::ReadWrite) && regions[3] == (own, Access::ReadWrite));
    if l.data.contains(a) || own.contains(a) {
        assert(!l.text.contains(a));
        assert(!l.task_can_execute(task, a));
    }
}

/// A task can neither read nor write the kernel's memory or the stack of
/// another task, cannot change code or constants, and cannot execute what
/// any task can write.
pub proof fn tasks_are_isolated(l: Layout, task: int, a: int)
    requires
        l.wf(),
        0 <= task < MAX_TASKS,
    ensures
        l.kernel.contains(a) ==> !l.task_can_read(task, a) && !l.task_can_write(task, a),
        forall|other: int|
            0 <= other < MAX_TASKS && other != task && #[trigger] l.stack_spec(other).contains(a) ==> !l.task_can_read(task, a) && !l.task_can_write(
                task,
                a,
            ),
        l.text.contains(a) || l.rodata.contains(a) ==> !l.task_can_write(task, a),
        forall|writer: int| 0 <= writer < MAX_TASKS && #[trigger] l.task_can_write(writer, a) ==> !l.task_can_execute(task, a),
{
    lemma_stack(l, task);
    let own = l.stack_spec(task);
    assert(own.contains(a) ==> l.stacks.contains(a));
    if l.kernel.contains(a) {
        assert(l.protected(a));
    }
    assert forall|other: int| 0 <= other < MAX_TASKS && other != task && #[trigger] l.stack_spec(other).contains(a) implies !l.task_can_read(
        task,
        a,
    ) && !l.task_can_write(task, a) by {
        lemma_stack(l, other);
        lemma_stacks_apart(l, task, other);
        assert(l.stacks.contains(a));
        assert(l.protected(a));
    }
    assert forall|writer: int| 0 <= writer < MAX_TASKS && #[trigger] l.task_can_write(writer, a) implies !l.task_can_execute(task, a) by {
        lemma_stack(l, writer);
        assert(l.stack_spec(writer).contains(a) ==> l.stacks.contains(a));
        assert(l.data.contains(a) || l.stacks.contains(a));
    }
}

/// The save area of a task is as the theorems of `context` need it. It lies in the
/// kernel's memory, where no task has access, and apart from every other one. So
/// what `same_outside` leaves alone includes the contexts of all other tasks.
pub proof fn save_areas_are_apart(l: Layout, task: int, other: int, words: int, width: int)
    requires
        l.wf(),
        0 <= task < MAX_TASKS,
        0 <= other < MAX_TASKS,
        is_word(width),
        usize::MAX < address_space(width),
        0 < words,
        words * width <= l.context_size,
    ensures
        area_ok(l.save_area(task), words, width),
        forall|a: int| l.save_area(task) <= a < l.save_area(task) + words * width ==> #[trigger] l.kernel.contains(a),
        task != other ==> l.save_area(task) + words * width <= l.save_area(other) || l.save_area(other) + words * width
            <= l.save_area(task),
{
    let size = l.context_size as int;
    assert(0 <= task * size && (task + 1) * size == task * size + size && (task + 1) * size <= MAX_TASKS * size)
        by (nonlinear_arith)
        requires
            0 <= task,
            task + 1 <= MAX_TASKS,
            0 < size,
    ;
    assert((task * size) % 16 == 0) by {
        vstd::arithmetic::div_mod::lemma_mul_mod_noop_right(task, size, 16);
    }
    if task < other {
        assert(task * size + size <= other * size) by (nonlinear_arith)
            requires
                task + 1 <= other,
                0 < size,
        ;
    } else if other < task {
        assert(other * size + size <= task * size) by (nonlinear_arith)
            requires
                other + 1 <= task,
                0 < size,
        ;
    }
}

pub proof fn lemma_stack(l: Layout, task: int)
    requires
        l.wf(),
        0 <= task < MAX_TASKS,
    ensures
        0 <= task * l.stack_size,
        (task + 1) * l.stack_size == task * l.stack_size + l.stack_size,
        (task + 1) * l.stack_size <= MAX_TASKS * l.stack_size,
        l.stack_spec(task).start == l.stacks.start + task * l.stack_size,
        l.stack_spec(task).end == l.stacks.start + (task + 1) * l.stack_size,
        l.stacks.start <= l.stack_spec(task).start,
        l.stack_spec(task).end <= l.stacks.end,
{
    let size = l.stack_size as int;
    assert(0 <= task * size) by (nonlinear_arith)
        requires
            0 <= task,
            0 < size,
    ;
    assert((task + 1) * size == task * size + size) by (nonlinear_arith);
    assert((task + 1) * size <= MAX_TASKS * size) by (nonlinear_arith)
        requires
            task + 1 <= MAX_TASKS,
            0 < size,
    ;
}

proof fn lemma_stacks_apart(l: Layout, a: int, b: int)
    requires
        l.wf(),
        0 <= a < MAX_TASKS,
        0 <= b < MAX_TASKS,
        a != b,
    ensures
        l.stack_spec(a).end <= l.stack_spec(b).start || l.stack_spec(b).end <= l.stack_spec(a).start,
{
    lemma_stack(l, a);
    lemma_stack(l, b);
    let size = l.stack_size as int;
    if a < b {
        assert((a + 1) * size <= b * size) by (nonlinear_arith)
            requires
                a + 1 <= b,
                0 < size,
        ;
    } else {
        assert((b + 1) * size <= a * size) by (nonlinear_arith)
            requires
                b + 1 <= a,
                0 < size,
        ;
    }
}

} // verus!
