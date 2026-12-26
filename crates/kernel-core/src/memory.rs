//! Which memory a task may use. The firmware programs the memory protection of
//! the CPU with exactly the regions that `Layout::regions` returns.
#[cfg(verus_keep_ghost)]
use crate::context::*;
use crate::types::MAX_TASKS;
use vstd::prelude::*;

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
    pub open spec fn has(self, a: int) -> bool {
        self.start <= a < self.end
    }

    pub open spec fn aligned(self, unit: int) -> bool {
        self.start % (unit as usize) == 0 && self.end % (unit as usize) == 0
    }

    fn ok(self, unit: usize) -> (r: bool)
        requires
            unit > 0,
        ensures
            r <==> self.start <= self.end && self.aligned(unit as int),
    {
        self.start <= self.end && self.start % unit == 0 && self.end % unit == 0
    }

    fn apart(self, other: Range) -> (r: bool)
        requires
            self.start <= self.end,
            other.start <= other.end,
        ensures
            r ==> forall|a: int| !(self.has(a) && #[trigger] other.has(a)),
    {
        self.end <= other.start || other.end <= self.start
    }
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
        &&& self.text.start <= self.text.end && self.text.aligned(unit)
        &&& self.rodata.start <= self.rodata.end && self.rodata.aligned(unit)
        &&& self.data.start <= self.data.end && self.data.aligned(unit)
        &&& self.stacks.start <= self.stacks.end && self.stacks.aligned(unit)
        &&& self.stack_size % (unit as usize) == 0
        &&& self.stack_size > 0
        &&& self.stacks.start + MAX_TASKS * self.stack_size == self.stacks.end
        &&& self.kernel.start <= self.contexts.start < self.contexts.end <= self.kernel.end
        &&& self.contexts.start % 16 == 0 && self.context_size % 16 == 0
        &&& self.context_size > 0
        &&& self.contexts.start + MAX_TASKS * self.context_size == self.contexts.end
        // What must be protected does not overlap what every task may use.
        &&& forall|a: int| #[trigger] self.protected(a) ==> !self.shared(a)
        &&& forall|a: int| #[trigger] self.kernel.has(a) ==> !self.stacks.has(a)
        &&& forall|a: int| #[trigger] self.data.has(a) ==> !self.text.has(a) && !self.rodata.has(a)
        &&& forall|a: int| #[trigger] self.stacks.has(a) ==> !self.text.has(a) && !self.rodata.has(a)
    }

    pub open spec fn shared(self, a: int) -> bool {
        self.text.has(a) || self.rodata.has(a) || self.data.has(a)
    }

    pub open spec fn protected(self, a: int) -> bool {
        self.kernel.has(a) || self.stacks.has(a)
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
        let unit = self.unit;
        if unit == 0 || self.stack_size == 0 || self.stack_size % unit != 0 {
            return false;
        }
        let fits = self.stacks.start <= self.stacks.end && self.stack_size <= usize::MAX / MAX_TASKS && self.stacks.end
            - self.stacks.start == MAX_TASKS * self.stack_size;
        let saved = self.kernel.start <= self.contexts.start && self.contexts.start < self.contexts.end && self.contexts.end
            <= self.kernel.end && self.contexts.start % 16 == 0 && self.context_size % 16 == 0 && self.context_size > 0
            && self.context_size <= usize::MAX / MAX_TASKS && self.contexts.end - self.contexts.start == MAX_TASKS
            * self.context_size;
        saved && fits && self.text.ok(unit) && self.rodata.ok(unit) && self.data.ok(unit) && self.stacks.ok(unit)
            && self.kernel.apart(self.text) && self.kernel.apart(self.rodata) && self.kernel.apart(self.data)
            && self.kernel.apart(self.stacks) && self.stacks.apart(self.text) && self.stacks.apart(self.rodata)
            && self.stacks.apart(self.data) && self.data.apart(self.text) && self.data.apart(self.rodata)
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
            r.start + self.stack_size == r.end,
            self.stacks.start <= r.start,
            r.end <= self.stacks.end,
    {
        proof {
            lemma_stack(self, task as int);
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
    {
        let r = [
            (self.text, Access::Code),
            (self.rodata, Access::Read),
            (self.data, Access::ReadWrite),
            (self.stack(task), Access::ReadWrite),
        ];
        proof {
            assert(r@ =~= self.regions_spec(task as int));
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
    pub open spec fn may_read(self, task: int, a: int) -> bool {
        exists|i: int| 0 <= i < 4 && (#[trigger] self.regions_spec(task)[i]).0.has(a)
    }

    pub open spec fn may_write(self, task: int, a: int) -> bool {
        exists|i: int| 0 <= i < 4 && (#[trigger] self.regions_spec(task)[i]).0.has(a) && self.regions_spec(task)[i].1 == Access::ReadWrite
    }

    pub open spec fn may_execute(self, task: int, a: int) -> bool {
        exists|i: int| 0 <= i < 4 && (#[trigger] self.regions_spec(task)[i]).0.has(a) && self.regions_spec(task)[i].1 == Access::Code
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
        l.kernel.has(a) ==> !l.may_read(task, a) && !l.may_write(task, a),
        forall|other: int|
            0 <= other < MAX_TASKS && other != task && #[trigger] l.stack_spec(other).has(a) ==> !l.may_read(task, a) && !l.may_write(
                task,
                a,
            ),
        l.text.has(a) || l.rodata.has(a) ==> !l.may_write(task, a),
        forall|writer: int| 0 <= writer < MAX_TASKS && #[trigger] l.may_write(writer, a) ==> !l.may_execute(task, a),
{
    lemma_stack(l, task);
    let own = l.stack_spec(task);
    assert(own.has(a) ==> l.stacks.has(a));
    if l.kernel.has(a) {
        assert(l.protected(a));
    }
    assert forall|other: int| 0 <= other < MAX_TASKS && other != task && #[trigger] l.stack_spec(other).has(a) implies !l.may_read(
        task,
        a,
    ) && !l.may_write(task, a) by {
        lemma_stack(l, other);
        lemma_stacks_apart(l, task, other);
        assert(l.stacks.has(a));
        assert(l.protected(a));
    }
    assert forall|writer: int| 0 <= writer < MAX_TASKS && #[trigger] l.may_write(writer, a) implies !l.may_execute(task, a) by {
        lemma_stack(l, writer);
        assert(l.stack_spec(writer).has(a) ==> l.stacks.has(a));
        assert(l.data.has(a) || l.stacks.has(a));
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
        forall|a: int| l.save_area(task) <= a < l.save_area(task) + words * width ==> #[trigger] l.kernel.has(a),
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

proof fn lemma_stack(l: Layout, task: int)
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
