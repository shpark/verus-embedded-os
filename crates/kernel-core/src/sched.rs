//! Priority scheduler, round-robin within a priority.
//!
//! `State` is the abstract scheduler state, with one spec function for each
//! operation. `Sched` is the implementation, and each of its methods is proven
//! to do exactly what the spec function says. `kernel` builds on both.
#[cfg(verus_keep_ghost)]
use crate::types::NUM_PRIORITIES;
use crate::types::MAX_TASKS;
use vstd::prelude::*;

verus! {

/// The idle task: always ready, at the lowest priority, so a next task always exists.
pub const IDLE: usize = 0;

/// Abstract state. Task `i` exists iff `i < prio.len()`.
pub ghost struct State {
    pub prio: Seq<int>,
    /// Ticks left to sleep. 0 means ready, and -1 means blocked until `unblocked`.
    pub sleep: Seq<int>,
    /// The ready tasks, the running one included, in FIFO order.
    pub queue: Seq<int>,
    pub current: int,
}

/// `q` holds exactly the ready tasks, once each.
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
    Seq::new(sleep.len(), |i: int| if sleep[i] > 0 { sleep[i] - 1 } else { sleep[i] })
}

impl State {
    /// Everything but that the current task is ready: holds inside a kernel entry.
    pub open spec fn ok(self) -> bool {
        &&& 0 < self.prio.len() <= MAX_TASKS
        &&& self.sleep.len() == self.prio.len()
        &&& forall|i: int| 0 <= i < self.prio.len() ==> 0 <= #[trigger] self.prio[i] < NUM_PRIORITIES
        &&& forall|i: int| 0 <= i < self.prio.len() ==> (#[trigger] self.prio[i] == 0 <==> i == IDLE)
        &&& forall|i: int| 0 <= i < self.sleep.len() ==> -1 <= #[trigger] self.sleep[i]
        &&& queue_ok(self.queue, self.sleep)
        &&& self.sleep[IDLE as int] == 0
        &&& 0 <= self.current < self.prio.len()
    }

    pub open spec fn wf(self) -> bool {
        self.ok() && self.sleep[self.current] == 0
    }

    /// The current task is the scheduler's choice. Holds whenever a task runs,
    /// but not while tasks are being added.
    pub open spec fn dispatched(self) -> bool {
        self.wf() && is_first_highest(self.queue, self.prio, self.current)
    }

    pub open spec fn without_current(self) -> Seq<int> {
        self.queue.remove(self.queue.index_of(self.current))
    }

    /// One timer tick. The running task goes to the back of the queue, behind
    /// the tasks that wake, since its time slice is over.
    pub open spec fn ticked(self) -> State {
        State {
            sleep: count_down(self.sleep),
            queue: (self.without_current() + woken(self.sleep, self.sleep.len() as int)).push(self.current),
            ..self
        }
    }

    /// The running task goes to the back of the queue.
    pub open spec fn yielded(self) -> State {
        State { queue: self.without_current().push(self.current), ..self }
    }

    /// The running task leaves the queue: for `n` ticks, or until unblocked if `n` is -1.
    pub open spec fn suspended(self, n: int) -> State {
        State { sleep: self.sleep.update(self.current, n), queue: self.without_current(), ..self }
    }

    /// Task `t` becomes ready.
    pub open spec fn unblocked(self, t: int) -> State {
        State { sleep: self.sleep.update(t, 0), queue: self.queue.push(t), ..self }
    }
}

// ---- Properties of the specification -------------------------------------

/// The running task is ready, and no ready task outranks it.
pub proof fn chosen_is_ready_and_highest(s: State)
    requires
        s.dispatched(),
    ensures
        s.sleep[s.current] == 0,
        forall|t: int|
            0 <= t < s.prio.len() && #[trigger] s.sleep[t] == 0 ==> s.prio[t] <= s.prio[s.current],
{
    assert forall|t: int| 0 <= t < s.prio.len() && #[trigger] s.sleep[t] == 0 implies s.prio[t]
        <= s.prio[s.current] by {
        assert(s.queue.contains(t));
        let j = choose|j: int| 0 <= j < s.queue.len() && s.queue[j] == t;
        assert(s.prio[s.queue[j]] <= s.prio[s.current]);
    }
}

/// The idle task runs only when no other task is ready.
pub proof fn idle_runs_last(s: State)
    requires
        s.dispatched(),
        s.current == IDLE,
    ensures
        forall|t: int| 0 < t < s.prio.len() ==> #[trigger] s.sleep[t] != 0,
{
    chosen_is_ready_and_highest(s);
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

pub proof fn lemma_remove(q: Seq<int>, k: int)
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

pub proof fn lemma_push(q: Seq<int>, t: int)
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

pub struct Sched {
    count: usize,
    prio: [usize; MAX_TASKS],
    sleep: [u32; MAX_TASKS],
    blocked: [bool; MAX_TASKS],
    /// The first `ready_len` entries are the ready queue.
    queue: [usize; MAX_TASKS],
    ready_len: usize,
    current: usize,
}

impl Sched {
    pub closed spec fn view(self) -> State {
        State {
            prio: Seq::new(self.count as nat, |i: int| self.prio@[i] as int),
            sleep: Seq::new(self.count as nat, |i: int| if self.blocked@[i] { -1 } else { self.sleep@[i] as int }),
            queue: Seq::new(self.ready_len as nat, |i: int| self.queue@[i] as int),
            current: self.current as int,
        }
    }

    pub closed spec fn sizes_ok(self) -> bool {
        self.count <= MAX_TASKS && self.ready_len <= MAX_TASKS
    }

    pub open spec fn ok(self) -> bool {
        self.sizes_ok() && self.view().ok()
    }

    pub open spec fn wf(self) -> bool {
        self.sizes_ok() && self.view().wf()
    }

    pub open spec fn dispatched(self) -> bool {
        self.sizes_ok() && self.view().dispatched()
    }

    /// A scheduler with only the idle task.
    pub fn new() -> (k: Sched)
        ensures
            k.dispatched(),
            k.view().prio == seq![0int],
            k.view().sleep == seq![0int],
            k.view().queue == seq![0int],
            k.view().current == IDLE,
    {
        let k = Sched {
            count: 1,
            prio: [0; MAX_TASKS],
            sleep: [0; MAX_TASKS],
            blocked: [false; MAX_TASKS],
            queue: [0; MAX_TASKS],
            ready_len: 1,
            current: IDLE,
        };
        proof {
            assert(k.view().queue[0] == 0);
            assert(k.view().prio =~= seq![0int]);
            assert(k.view().sleep =~= seq![0int]);
            assert(k.view().queue =~= seq![0int]);
        }
        k
    }

    pub fn count(&self) -> (n: usize)
        ensures
            n == self.view().prio.len(),
    {
        self.count
    }

    pub fn current(&self) -> (t: usize)
        ensures
            t == self.view().current,
    {
        self.current
    }

    pub fn priority(&self, t: usize) -> (p: usize)
        requires
            self.ok(),
            t < self.view().prio.len(),
        ensures
            p == self.view().prio[t as int],
    {
        self.prio[t]
    }

    pub fn set_priority(&mut self, t: usize, p: usize)
        requires
            old(self).ok(),
            0 < t < old(self).view().prio.len(),
            0 < p < NUM_PRIORITIES,
        ensures
            final(self).ok(),
            final(self).view() == (State { prio: old(self).view().prio.update(t as int, p as int), ..old(self).view() }),
    {
        let ghost pre = self.view();
        self.prio[t] = p;
        proof {
            assert(self.view().prio =~= pre.prio.update(t as int, p as int));
            assert(self.view().sleep =~= pre.sleep);
            assert(self.view().queue =~= pre.queue);
        }
    }

    /// Add a ready task, or return `None` if the table is full.
    pub fn add_task(&mut self, level: usize) -> (r: Option<usize>)
        requires
            old(self).wf(),
            0 < level < NUM_PRIORITIES,
        ensures
            final(self).wf(),
            r is None ==> old(self).view().prio.len() == MAX_TASKS && final(self).view() == old(self).view(),
            r matches Some(t) ==> {
                let (a, b) = (old(self).view(), final(self).view());
                &&& t == a.prio.len()
                &&& t < MAX_TASKS
                &&& b.prio == a.prio.push(level as int)
                &&& b.sleep == a.sleep.push(0)
                &&& b.queue == a.queue.push(t as int)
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
        self.prio[t] = level;
        self.sleep[t] = 0;
        self.blocked[t] = false;
        self.count = t + 1;
        self.queue[self.ready_len] = t;
        self.ready_len = self.ready_len + 1;
        proof {
            let b = self.view();
            assert(b.prio =~= a.prio.push(level as int));
            assert(b.sleep =~= a.sleep.push(0));
            assert(b.queue =~= a.queue.push(t as int));
        }
        Some(t)
    }

    /// See `State::ticked`.
    pub fn tick(&mut self)
        requires
            old(self).wf(),
        ensures
            final(self).wf(),
            final(self).view() == old(self).view().ticked(),
    {
        let ghost pre = self.view();
        self.wake();
        let ghost mid = self.view();
        proof {
            // The running task keeps its place in the queue while others wake.
            assert(pre.queue.contains(pre.current));
            let k0 = pre.queue.index_of(pre.current);
            assert(mid.queue[k0] == pre.current);
            assert(mid.queue.contains(mid.current));
            assert(mid.queue.index_of(mid.current) == k0);
            assert(mid.without_current() =~= pre.without_current() + woken(pre.sleep, pre.sleep.len() as int));
        }
        self.yield_current();
    }

    /// See `State::yielded`.
    pub fn yield_current(&mut self)
        requires
            old(self).wf(),
        ensures
            final(self).wf(),
            final(self).view() == old(self).view().yielded(),
    {
        let ghost pre = self.view();
        let current = self.current;
        self.take_current();
        proof {
            // `current` is ready but not queued: same argument as for a blocked task.
            let s1 = pre.sleep.update(pre.current, 1);
            assert forall|t: int| 0 <= t < s1.len() implies (#[trigger] self.view().queue.contains(t) <==> s1[t] == 0) by {
                assert(pre.queue.contains(t) <==> pre.sleep[t] == 0);
            }
            lemma_queue_has_room(self.view().queue, s1, pre.current);
            lemma_push(self.view().queue, pre.current);
        }
        self.push(current);
    }

    /// See `State::suspended`. `None` blocks until `unblock`.
    pub fn suspend_current(&mut self, ticks: Option<u32>)
        requires
            old(self).wf(),
            old(self).view().current != IDLE,
            ticks matches Some(n) ==> n > 0,
        ensures
            final(self).ok(),
            final(self).view() == old(self).view().suspended(
                match ticks {
                    Some(n) => n as int,
                    None => -1,
                },
            ),
    {
        let ghost pre = self.view();
        let current = self.current;
        self.take_current();
        match ticks {
            Some(n) => {
                self.sleep[current] = n;
                self.blocked[current] = false;
            },
            None => {
                self.blocked[current] = true;
            },
        }
        proof {
            let post = pre.suspended(
                match ticks {
                    Some(n) => n as int,
                    None => -1,
                },
            );
            assert(self.view().sleep =~= post.sleep);
            assert(self.view().queue =~= post.queue);
            assert(self.view().prio =~= post.prio);
            assert forall|t: int| 0 <= t < post.sleep.len() implies (#[trigger] post.queue.contains(t) <==> post.sleep[t] == 0) by {
                assert(pre.queue.contains(t) <==> pre.sleep[t] == 0);
            }
        }
    }

    /// See `State::unblocked`.
    pub fn unblock(&mut self, t: usize)
        requires
            old(self).ok(),
            t < old(self).view().sleep.len(),
            old(self).view().sleep[t as int] == -1,
        ensures
            final(self).ok(),
            final(self).view() == old(self).view().unblocked(t as int),
    {
        let ghost pre = self.view();
        self.blocked[t] = false;
        self.sleep[t] = 0;
        proof {
            assert(!pre.queue.contains(t as int));
            lemma_queue_has_room(pre.queue, pre.sleep, t as int);
            lemma_push(pre.queue, t as int);
            assert(self.view().sleep =~= pre.sleep.update(t as int, 0));
            assert(self.view().queue =~= pre.queue);
            assert(self.view().prio =~= pre.prio);
        }
        self.push(t);
        proof {
            let post = self.view();
            assert forall|x: int| 0 <= x < post.sleep.len() implies (#[trigger] post.queue.contains(x) <==> post.sleep[x] == 0) by {
                assert(pre.queue.contains(x) <==> pre.sleep[x] == 0);
            }
        }
    }

    /// Remove the running task from the queue.
    fn take_current(&mut self)
        requires
            old(self).wf(),
        ensures
            final(self).sizes_ok(),
            final(self).view() == (State { queue: old(self).view().without_current(), ..old(self).view() }),
            final(self).view().queue.no_duplicates(),
            final(self).view().queue.len() < MAX_TASKS,
            forall|x: int| #[trigger]
                final(self).view().queue.contains(x) <==> old(self).view().queue.contains(x) && x != old(self).view().current,
            forall|k: int|
                0 <= k < final(self).view().queue.len() ==> 0 <= #[trigger] final(self).view().queue[k] < old(self).view().sleep.len(),
    {
        let ghost pre = self.view();
        let k = self.position_of_current();
        proof {
            assert(pre.queue.contains(pre.current));
            assert(pre.queue.index_of(pre.current) == k);
            lemma_remove(pre.queue, k as int);
        }
        self.remove_at(k);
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
                k < self.ready_len,
                forall|j: int| 0 <= j < k ==> self.view().queue[j] != self.view().current,
            decreases self.ready_len - k,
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
        while i + 1 < self.ready_len
            invariant
                k <= i < self.ready_len <= MAX_TASKS,
                self.count <= MAX_TASKS,
                self.ready_len == pre.queue.len(),
                self.view().prio == pre.prio,
                self.view().sleep == pre.sleep,
                self.view().current == pre.current,
                q0.len() == MAX_TASKS,
                forall|j: int| 0 <= j < i ==> self.queue@[j] == (if j < k { q0[j] } else { q0[j + 1] }),
                forall|j: int| i <= j < MAX_TASKS ==> #[trigger] self.queue@[j] == q0[j],
            decreases self.ready_len - i,
        {
            self.queue[i] = self.queue[i + 1];
            i = i + 1;
            proof {
                assert(self.view().prio =~= pre.prio);
                assert(self.view().sleep =~= pre.sleep);
            }
        }
        self.ready_len = self.ready_len - 1;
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
        self.queue[self.ready_len] = t;
        self.ready_len = self.ready_len + 1;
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
            if !self.blocked[i] && left > 0 {
                proof {
                    assert(before.sleep[i as int] == left as int);
                }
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
    pub fn dispatch(&mut self) -> (r: usize)
        requires
            old(self).ok(),
        ensures
            final(self).dispatched(),
            final(self).view() == (State { current: r as int, ..old(self).view() }),
            r < MAX_TASKS,
    {
        let ghost pre = self.view();
        proof {
            assert(pre.queue.contains(IDLE as int));
        }
        let mut best = 0;
        let mut i = 1;
        while i < self.ready_len
            invariant
                self.view() == pre,
                self.sizes_ok(),
                pre.ok(),
                best < i <= self.ready_len,
                self.ready_len == pre.queue.len(),
                forall|j: int| 0 <= j < i ==> pre.prio[#[trigger] pre.queue[j]] <= pre.prio[pre.queue[best as int]],
                forall|j: int| 0 <= j < best ==> pre.prio[#[trigger] pre.queue[j]] < pre.prio[pre.queue[best as int]],
            decreases self.ready_len - i,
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
        t
    }
}

} // verus!
