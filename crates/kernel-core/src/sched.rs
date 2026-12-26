//! Preemptive fixed-priority scheduler, round-robin within a priority.
//!
//! `State` is the abstract kernel state and `next` its transition relation.
//! `Kernel` is the implementation; `Kernel::step` is proven to refine `next`.
#[cfg(verus_keep_ghost)]
use crate::types::NUM_PRIORITIES;
use crate::types::{Priority, TaskId, MAX_TASKS};
use vstd::prelude::*;

verus! {

/// The idle task: always ready, at the lowest priority, so a next task always exists.
pub const IDLE: usize = 0;

/// Why the kernel was entered.
#[derive(Clone, Copy)]
pub enum Event {
    /// The periodic timer fired.
    Tick,
    /// The running task gave up the CPU.
    Yield,
    /// The running task sleeps for this many ticks. Zero, or any sleep by the
    /// idle task, is a yield.
    Sleep(u32),
}

/// Abstract state. Task `i` exists iff `i < prio.len()`.
pub ghost struct State {
    pub prio: Seq<int>,
    /// Ticks left to sleep; 0 means ready.
    pub sleep: Seq<int>,
    /// The ready tasks, the running one included, in FIFO order.
    pub queue: Seq<int>,
    pub current: int,
}

/// `q` holds exactly the tasks that are not sleeping, once each.
pub open spec fn queue_ok(q: Seq<int>, sleep: Seq<int>) -> bool {
    &&& q.no_duplicates()
    &&& forall|k: int| 0 <= k < q.len() ==> 0 <= #[trigger] q[k] < sleep.len()
    &&& forall|t: int| 0 <= t < sleep.len() ==> (#[trigger] q.contains(t) <==> sleep[t] == 0)
}

/// `t` is the first task in `q` among those with the highest priority.
pub open spec fn is_first_highest(q: Seq<int>, prio: Seq<int>, t: int) -> bool {
    exists|k: int|
        {
            &&& 0 <= k < q.len()
            &&& #[trigger] q[k] == t
            &&& forall|j: int| 0 <= j < q.len() ==> prio[#[trigger] q[j]] <= prio[t]
            &&& forall|j: int| 0 <= j < k ==> prio[#[trigger] q[j]] < prio[t]
        }
}

/// Tasks below `n` whose sleep ends on this tick, in index order.
pub open spec fn woken(sleep: Seq<int>, n: int) -> Seq<int>
    decreases n,
{
    if n <= 0 {
        Seq::empty()
    } else if sleep[n - 1] == 1 {
        woken(sleep, n - 1).push(n - 1)
    } else {
        woken(sleep, n - 1)
    }
}

pub open spec fn count_down(sleep: Seq<int>) -> Seq<int> {
    Seq::new(sleep.len(), |i: int| if sleep[i] > 0 { sleep[i] - 1 } else { 0 })
}

impl State {
    pub open spec fn wf(self) -> bool {
        &&& 0 < self.prio.len() <= MAX_TASKS
        &&& self.sleep.len() == self.prio.len()
        &&& forall|i: int| 0 <= i < self.prio.len() ==> 0 <= #[trigger] self.prio[i] < NUM_PRIORITIES
        &&& forall|i: int| 0 <= i < self.sleep.len() ==> 0 <= #[trigger] self.sleep[i]
        &&& queue_ok(self.queue, self.sleep)
        &&& forall|i: int| 0 <= i < self.prio.len() ==> (#[trigger] self.prio[i] == 0 <==> i == IDLE)
        &&& self.sleep[IDLE as int] == 0
        &&& 0 <= self.current < self.prio.len()
        &&& self.sleep[self.current] == 0
    }

    /// The current task is the scheduler's choice. Holds whenever a task runs,
    /// but not while tasks are being added.
    pub open spec fn dispatched(self) -> bool {
        self.wf() && is_first_highest(self.queue, self.prio, self.current)
    }

    pub open spec fn without_current(self) -> Seq<int> {
        self.queue.remove(self.queue.index_of(self.current))
    }

    pub open spec fn sleeps(self, event: Event) -> bool {
        event is Sleep && event->Sleep_0 > 0 && self.current != IDLE
    }
}

/// The transition relation: `post` follows from `pre` on `event`.
///
/// Unless it sleeps, the running task goes to the back of the queue. Tasks
/// that wake on a tick go ahead of it, since its time slice is over.
pub open spec fn next(pre: State, event: Event, post: State) -> bool {
    &&& post.prio == pre.prio
    &&& post.sleep == if event is Tick {
        count_down(pre.sleep)
    } else if pre.sleeps(event) {
        pre.sleep.update(pre.current, event->Sleep_0 as int)
    } else {
        pre.sleep
    }
    &&& post.queue == if event is Tick {
        (pre.without_current() + woken(pre.sleep, pre.sleep.len() as int)).push(pre.current)
    } else if pre.sleeps(event) {
        pre.without_current()
    } else {
        pre.without_current().push(pre.current)
    }
    &&& is_first_highest(post.queue, post.prio, post.current)
}

// ---- Properties of the specification -------------------------------------

/// The task chosen by any step is ready, and no ready task outranks it.
pub proof fn chosen_is_ready_and_highest(pre: State, event: Event, post: State)
    requires
        next(pre, event, post),
        post.wf(),
    ensures
        post.sleep[post.current] == 0,
        forall|t: int|
            0 <= t < post.prio.len() && #[trigger] post.sleep[t] == 0 ==> post.prio[t]
                <= post.prio[post.current],
{
    assert forall|t: int| 0 <= t < post.prio.len() && #[trigger] post.sleep[t] == 0 implies post.prio[t]
        <= post.prio[post.current] by {
        assert(post.queue.contains(t));
        let j = choose|j: int| 0 <= j < post.queue.len() && post.queue[j] == t;
        assert(post.prio[post.queue[j]] <= post.prio[post.current]);
    }
}

/// The idle task runs only when every other task sleeps.
pub proof fn idle_runs_last(s: State)
    requires
        s.dispatched(),
        s.current == IDLE,
    ensures
        forall|t: int| 0 < t < s.prio.len() ==> #[trigger] s.sleep[t] > 0,
{
    assert forall|t: int| 0 < t < s.prio.len() implies #[trigger] s.sleep[t] > 0 by {
        if s.sleep[t] == 0 {
            assert(s.queue.contains(t));
            let j = choose|j: int| 0 <= j < s.queue.len() && s.queue[j] == t;
            assert(s.prio[s.queue[j]] <= s.prio[s.current]);
        }
    }
}

/// Only ticks shorten a sleep, by one each, so a task that sleeps for `n`
/// ticks becomes ready on exactly the `n`th tick: never early, never missed.
pub proof fn sleep_is_exact(pre: State, event: Event, post: State, t: int)
    requires
        next(pre, event, post),
        pre.wf(),
        post.wf(),
        0 <= t < pre.prio.len(),
        pre.sleep[t] > 0,
    ensures
        post.sleep[t] == if event is Tick { pre.sleep[t] - 1 } else { pre.sleep[t] },
        post.queue.contains(t) <==> (event is Tick && pre.sleep[t] == 1),
{
}

// ---- Lemmas ---------------------------------------------------------------

proof fn lemma_queue_has_room(q: Seq<int>, sleep: Seq<int>, t: int)
    requires
        queue_ok(q, sleep),
        0 <= t < sleep.len(),
        !q.contains(t),
    ensures
        q.len() < sleep.len(),
{
    let all = vstd::set_lib::set_int_range(0, sleep.len() as int);
    let s = q.push(t);
    assert(s.no_duplicates());
    s.unique_seq_to_set();
    vstd::set_lib::lemma_int_range(0, sleep.len() as int);
    assert(s.to_set().subset_of(all));
    vstd::set_lib::lemma_len_subset(s.to_set(), all);
}

proof fn lemma_remove(q: Seq<int>, k: int)
    requires
        q.no_duplicates(),
        0 <= k < q.len(),
    ensures
        q.remove(k).no_duplicates(),
        forall|x: int| #[trigger] q.remove(k).contains(x) <==> q.contains(x) && x != q[k],
{
    let r = q.remove(k);
    assert forall|x: int| #[trigger] r.contains(x) <==> q.contains(x) && x != q[k] by {
        if r.contains(x) {
            let j = choose|j: int| 0 <= j < r.len() && r[j] == x;
            assert(q[if j < k { j } else { j + 1 }] == x);
        }
        if q.contains(x) && x != q[k] {
            let j = choose|j: int| 0 <= j < q.len() && q[j] == x;
            assert(r[if j < k { j } else { j - 1 }] == x);
        }
    }
}

proof fn lemma_push(q: Seq<int>, t: int)
    requires
        q.no_duplicates(),
        !q.contains(t),
    ensures
        q.push(t).no_duplicates(),
        forall|x: int| #[trigger] q.push(t).contains(x) <==> q.contains(x) || x == t,
{
    let r = q.push(t);
    assert forall|x: int| #[trigger] r.contains(x) <==> q.contains(x) || x == t by {
        if q.contains(x) {
            let j = choose|j: int| 0 <= j < q.len() && q[j] == x;
            assert(r[j] == x);
        }
        assert(r[q.len() as int] == t);
        if r.contains(x) {
            let j = choose|j: int| 0 <= j < r.len() && r[j] == x;
            if j < q.len() {
                assert(q[j] == x);
            }
        }
    }
}

// ---- Implementation -------------------------------------------------------

pub struct Kernel {
    count: usize,
    prio: [usize; MAX_TASKS],
    sleep: [u32; MAX_TASKS],
    /// The first `ready` entries are the ready queue.
    queue: [usize; MAX_TASKS],
    ready: usize,
    current: usize,
}

impl Kernel {
    pub closed spec fn view(self) -> State {
        State {
            prio: Seq::new(self.count as nat, |i: int| self.prio@[i] as int),
            sleep: Seq::new(self.count as nat, |i: int| self.sleep@[i] as int),
            queue: Seq::new(self.ready as nat, |i: int| self.queue@[i] as int),
            current: self.current as int,
        }
    }

    pub closed spec fn sizes_ok(self) -> bool {
        self.count <= MAX_TASKS && self.ready <= MAX_TASKS
    }

    pub open spec fn wf(self) -> bool {
        self.sizes_ok() && self.view().wf()
    }

    /// Required to run tasks: established by `start`, preserved by `step`.
    pub open spec fn dispatched(self) -> bool {
        self.sizes_ok() && self.view().dispatched()
    }

    /// A kernel with only the idle task.
    pub fn new() -> (k: Kernel)
        ensures
            k.wf(),
            k.view().prio == seq![0int],
            k.view().current == IDLE,
    {
        let k = Kernel {
            count: 1,
            prio: [0; MAX_TASKS],
            sleep: [0; MAX_TASKS],
            queue: [0; MAX_TASKS],
            ready: 1,
            current: IDLE,
        };
        proof {
            assert(k.view().queue[0] == 0);
            assert(k.view().prio =~= seq![0int]);
        }
        k
    }

    /// Add a ready task, or return `None` if the table is full.
    pub fn add_task(&mut self, priority: Priority) -> (r: Option<TaskId>)
        requires
            old(self).wf(),
            priority.wf(),
        ensures
            final(self).wf(),
            r is None ==> old(self).view().prio.len() == MAX_TASKS && final(self).view() == old(self).view(),
            r matches Some(id) ==> {
                let (a, b) = (old(self).view(), final(self).view());
                &&& id.wf()
                &&& id.index == a.prio.len()
                &&& b.prio == a.prio.push(priority.level as int)
                &&& b.sleep == a.sleep.push(0)
                &&& b.queue == a.queue.push(id.index as int)
                &&& b.current == a.current
            },
    {
        if self.count == MAX_TASKS {
            return None;
        }
        let ghost a = self.view();
        let t = self.count;
        proof {
            assert(!a.queue.contains(t as int));
            // Every queued task is below `count`, so the queue is no longer than `count`.
            lemma_push(a.queue, t as int);
            assert(a.sleep.push(0)[t as int] == 0);
            let s1 = a.sleep.push(1);
            assert forall|x: int| 0 <= x < s1.len() implies (#[trigger] a.queue.contains(x) <==> s1[x] == 0) by {
                if x < t {
                    assert(s1[x] == a.sleep[x]);
                }
            }
            lemma_queue_has_room(a.queue, s1, t as int);
        }
        self.prio[t] = priority.level;
        self.sleep[t] = 0;
        self.count = t + 1;
        self.queue[self.ready] = t;
        self.ready = self.ready + 1;
        proof {
            let b = self.view();
            assert(b.prio =~= a.prio.push(priority.level as int));
            assert(b.sleep =~= a.sleep.push(0));
            assert(b.queue =~= a.queue.push(t as int));
        }
        Some(TaskId { index: t })
    }

    /// Choose the task to run first, after the tasks have been added.
    pub fn start(&mut self) -> (r: TaskId)
        requires
            old(self).wf(),
        ensures
            final(self).dispatched(),
            final(self).view() == (State { current: r.index as int, ..old(self).view() }),
            r.wf(),
    {
        self.dispatch()
    }

    /// Handle one kernel entry and return the task to resume.
    pub fn step(&mut self, event: Event) -> (r: TaskId)
        requires
            old(self).dispatched(),
        ensures
            final(self).dispatched(),
            next(old(self).view(), event, final(self).view()),
            r.wf(),
            r.index == final(self).view().current,
    {
        let ghost pre = self.view();
        let current = self.current;
        if let Event::Tick = event {
            self.wake();
        }
        let ghost mid = self.view();
        let k = self.position_of_current();
        proof {
            // The running task keeps its place in the queue while others wake.
            assert(pre.queue.contains(pre.current));
            let k0 = pre.queue.index_of(pre.current);
            assert(mid.queue[k0] == pre.current);
            assert(k0 == k);
            lemma_remove(mid.queue, k as int);
        }
        self.remove_at(k);
        let ghost removed = self.view().queue;
        proof {
            if event is Tick {
                assert(removed =~= pre.without_current() + woken(pre.sleep, pre.sleep.len() as int));
            }
        }
        match event {
            Event::Sleep(ticks) if ticks > 0 && current != IDLE => {
                self.sleep[current] = ticks;
                proof {
                    assert(self.view().sleep =~= pre.sleep.update(pre.current, ticks as int));
                    assert(self.view().queue =~= removed);
                    assert(self.view().prio =~= pre.prio);
                    assert(self.view().queue.contains(IDLE as int));
                }
            },
            _ => {
                self.push(current);
                proof {
                    lemma_push(removed, pre.current);
                    assert(queue_ok(self.view().queue, self.view().sleep));
                }
            },
        }
        self.dispatch()
    }

    fn position_of_current(&self) -> (k: usize)
        requires
            self.wf(),
        ensures
            k < self.view().queue.len(),
            self.view().queue[k as int] == self.view().current,
    {
        proof {
            assert(self.view().queue.contains(self.view().current));
        }
        let mut k = 0;
        while self.queue[k] != self.current
            invariant
                self.wf(),
                self.view().queue.contains(self.view().current),
                k < self.ready,
                forall|j: int| 0 <= j < k ==> self.view().queue[j] != self.view().current,
            decreases self.ready - k,
        {
            proof {
                let w = choose|w: int| 0 <= w < self.view().queue.len() && self.view().queue[w] == self.view().current;
                assert(self.view().queue[k as int] != self.view().current);
                assert(w > k);
            }
            k = k + 1;
        }
        k
    }

    fn remove_at(&mut self, k: usize)
        requires
            old(self).sizes_ok(),
            k < old(self).view().queue.len(),
        ensures
            final(self).sizes_ok(),
            final(self).view() == (State { queue: old(self).view().queue.remove(k as int), ..old(self).view() }),
    {
        let ghost q0 = self.queue@;
        let ghost pre = self.view();
        let mut i = k;
        while i + 1 < self.ready
            invariant
                k <= i < self.ready <= MAX_TASKS,
                self.count <= MAX_TASKS,
                self.ready == pre.queue.len(),
                self.view().prio == pre.prio,
                self.view().sleep == pre.sleep,
                self.view().current == pre.current,
                q0.len() == MAX_TASKS,
                forall|j: int| 0 <= j < i ==> self.queue@[j] == (if j < k { q0[j] } else { q0[j + 1] }),
                forall|j: int| i <= j < MAX_TASKS ==> #[trigger] self.queue@[j] == q0[j],
            decreases self.ready - i,
        {
            self.queue[i] = self.queue[i + 1];
            i = i + 1;
            proof {
                assert(self.view().prio =~= pre.prio);
                assert(self.view().sleep =~= pre.sleep);
            }
        }
        self.ready = self.ready - 1;
        proof {
            assert(self.view().queue =~= pre.queue.remove(k as int));
            assert(self.view().prio =~= pre.prio);
            assert(self.view().sleep =~= pre.sleep);
        }
    }

    fn push(&mut self, t: usize)
        requires
            old(self).sizes_ok(),
            old(self).view().queue.len() < MAX_TASKS,
        ensures
            final(self).sizes_ok(),
            final(self).view() == (State { queue: old(self).view().queue.push(t as int), ..old(self).view() }),
    {
        let ghost pre = self.view();
        self.queue[self.ready] = t;
        self.ready = self.ready + 1;
        proof {
            assert(self.view().queue =~= pre.queue.push(t as int));
            assert(self.view().prio =~= pre.prio);
            assert(self.view().sleep =~= pre.sleep);
        }
    }

    /// Count every sleep down by one tick and queue the tasks that are done.
    fn wake(&mut self)
        requires
            old(self).wf(),
        ensures
            final(self).wf(),
            final(self).view() == (State {
                sleep: count_down(old(self).view().sleep),
                queue: old(self).view().queue + woken(old(self).view().sleep, old(self).view().sleep.len() as int),
                ..old(self).view()
            }),
    {
        let ghost pre = self.view();
        let mut i = 0;
        proof {
            assert(pre.queue + woken(pre.sleep, 0) =~= pre.queue);
        }
        while i < self.count
            invariant
                i <= self.count,
                self.wf(),
                pre.wf(),
                self.count == pre.sleep.len(),
                self.view().prio == pre.prio,
                self.view().current == pre.current,
                self.view().queue == pre.queue + woken(pre.sleep, i as int),
                forall|j: int| 0 <= j < i ==> #[trigger] self.view().sleep[j] == count_down(pre.sleep)[j],
                forall|j: int| i <= j < pre.sleep.len() ==> #[trigger] self.view().sleep[j] == pre.sleep[j],
            decreases self.count - i,
        {
            let ghost before = self.view();
            let left = self.sleep[i];
            proof {
                assert(before.sleep[i as int] == left as int);
            }
            if left > 0 {
                proof {
                    assert(!before.queue.contains(i as int));
                    lemma_queue_has_room(before.queue, before.sleep, i as int);
                }
                self.sleep[i] = left - 1;
                proof {
                    assert(self.view().sleep =~= before.sleep.update(i as int, left - 1));
                    assert(self.view().queue =~= before.queue);
                    assert(self.view().prio =~= before.prio);
                }
                if left == 1 {
                    self.push(i);
                    proof {
                        lemma_push(before.queue, i as int);
                        assert(self.view().queue =~= pre.queue + woken(pre.sleep, i + 1));
                    }
                }
            }
            i = i + 1;
        }
        proof {
            assert(self.view().sleep =~= count_down(pre.sleep));
        }
    }

    /// Make the first ready task of the highest priority current.
    fn dispatch(&mut self) -> (r: TaskId)
        requires
            old(self).sizes_ok(),
            // `wf`, except that `current` may just have gone to sleep.
            (State { current: IDLE as int, ..old(self).view() }).wf(),
        ensures
            final(self).wf(),
            final(self).view() == (State { current: r.index as int, ..old(self).view() }),
            is_first_highest(final(self).view().queue, final(self).view().prio, r.index as int),
            r.wf(),
    {
        let ghost pre = self.view();
        proof {
            assert(pre.queue.contains(IDLE as int));
        }
        let mut best = 0;
        let mut i = 1;
        while i < self.ready
            invariant
                self.view() == pre,
                self.sizes_ok(),
                (State { current: IDLE as int, ..pre }).wf(),
                best < i <= self.ready,
                self.ready == pre.queue.len(),
                forall|j: int| 0 <= j < i ==> pre.prio[#[trigger] pre.queue[j]] <= pre.prio[pre.queue[best as int]],
                forall|j: int| 0 <= j < best ==> pre.prio[#[trigger] pre.queue[j]] < pre.prio[pre.queue[best as int]],
            decreases self.ready - i,
        {
            proof {
                assert(0 <= pre.queue[i as int] < pre.prio.len());
                assert(0 <= pre.queue[best as int] < pre.prio.len());
            }
            if self.prio[self.queue[i]] > self.prio[self.queue[best]] {
                best = i;
            }
            i = i + 1;
        }
        let t = self.queue[best];
        proof {
            assert(pre.queue[best as int] == t as int);
            assert(pre.queue.contains(t as int));
        }
        self.current = t;
        proof {
            assert(self.view().queue =~= pre.queue);
            assert(self.view().prio =~= pre.prio);
            assert(self.view().sleep =~= pre.sleep);
        }
        TaskId { index: t }
    }
}

} // verus!
