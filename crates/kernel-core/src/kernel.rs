//! The kernel: scheduler plus semaphores, mutexes and message queues.
//!
//! `Kernel` implements the state machine of `spec`, and `step` is proven to
//! refine `spec::next`.
use crate::ring::{Ring, QUEUE_CAPACITY};
#[cfg(verus_keep_ghost)]
use crate::sched;
use crate::sched::{Sched, IDLE};
pub use crate::spec::*;
#[cfg(verus_keep_ghost)]
use crate::theorems::{lemma_expired, no_stale_boost};
#[cfg(verus_keep_ghost)]
use crate::types::NUM_PRIORITIES;
use crate::types::{Priority, TaskId, MAX_TASKS};
use vstd::prelude::*;

verus! {

// ---- Lemmas ----------------------------------------------------------------

/// How far priorities are from their maximum: bounds the inheritance loop.
spec fn headroom(prio: Seq<int>, n: int) -> int
    decreases n,
{
    if n <= 0 {
        0
    } else {
        headroom(prio, n - 1) + (NUM_PRIORITIES - prio[n - 1])
    }
}

proof fn lemma_headroom(prio: Seq<int>, n: int)
    requires
        0 <= n <= prio.len(),
        forall|i: int| 0 <= i < prio.len() ==> #[trigger] prio[i] < NUM_PRIORITIES,
    ensures
        headroom(prio, n) >= 0,
    decreases n,
{
    if n > 0 {
        lemma_headroom(prio, n - 1);
    }
}

proof fn lemma_headroom_update(prio: Seq<int>, t: int, p: int, n: int)
    requires
        0 <= n <= prio.len(),
        0 <= t < prio.len(),
    ensures
        headroom(prio.update(t, p), n) == headroom(prio, n) - if t < n { p - prio[t] } else { 0 },
    decreases n,
{
    if n > 0 {
        lemma_headroom_update(prio, t, p, n - 1);
    }
}

// ---- Implementation --------------------------------------------------------

pub struct Kernel {
    sched: Sched,
    base: [usize; MAX_TASKS],
    wait: [Wait; MAX_TASKS],
    /// The first `blocked_len` entries are the blocked tasks, longest wait first.
    blocked: [usize; MAX_TASKS],
    blocked_len: usize,
    timeout: [Timeout; MAX_TASKS],
    message: [usize; MAX_TASKS],
    status: [Status; MAX_TASKS],
    semaphores: [u32; MAX_SEMAPHORES],
    owners: [Option<usize>; MAX_MUTEXES],
    queues: [Ring; MAX_QUEUES],
}

impl Kernel {
    pub closed spec fn view(self) -> State {
        State {
            sched: self.sched.view(),
            base: self.base@,
            wait: self.wait@,
            blocked: Seq::new(self.blocked_len as nat, |i: int| self.blocked@[i] as int),
            timeout: self.timeout@,
            message: self.message@,
            status: self.status@,
            semaphores: self.semaphores@,
            owners: self.owners@,
            queues: Seq::new(MAX_QUEUES as nat, |q: int| self.queues@[q].view()),
        }
    }

    /// Well-formedness of the representation.
    pub closed spec fn rep_ok(self) -> bool {
        &&& self.sched.sizes_ok()
        &&& self.blocked_len <= MAX_TASKS
        &&& forall|q: int| 0 <= q < MAX_QUEUES ==> (#[trigger] self.queues@[q]).wf()
    }

    pub open spec fn ok(self) -> bool {
        self.rep_ok() && self.view().ok()
    }

    pub open spec fn wf(self) -> bool {
        self.rep_ok() && self.view().wf()
    }

    /// Required to run tasks: established by `start`, preserved by `step`.
    pub open spec fn dispatched(self) -> bool {
        self.rep_ok() && self.view().dispatched()
    }

    /// A kernel with only the idle task, empty semaphores and queues, and free mutexes.
    pub fn new() -> (k: Kernel)
        ensures
            k.wf(),
            k.view() == State::initial(),
    {
        let k = Kernel {
            sched: Sched::new(),
            base: [0; MAX_TASKS],
            wait: [Wait::Nothing; MAX_TASKS],
            blocked: [0; MAX_TASKS],
            blocked_len: 0,
            timeout: [None; MAX_TASKS],
            message: [0; MAX_TASKS],
            status: [Status::Done; MAX_TASKS],
            semaphores: [0; MAX_SEMAPHORES],
            owners: [None; MAX_MUTEXES],
            queues: [Ring::new(); MAX_QUEUES],
        };
        proof {
            let s = k.view();
            let i = State::initial();
            assert(s.base =~= i.base && s.wait =~= i.wait && s.blocked =~= i.blocked && s.timeout =~= i.timeout);
            assert(s.message =~= i.message && s.status =~= i.status);
            assert(s.semaphores =~= i.semaphores && s.owners =~= i.owners);
            assert(s.queues =~= i.queues);
            assert(nth_blocking_owner(s.wait, s.owners, 0, 0) == Some(0int));
            assert(priority_has_source(s, s.sched.prio, 0));
        }
        k
    }

    /// Add a ready task, or return `None` if the table is full. For use before `start`.
    pub fn add_task(&mut self, priority: Priority) -> (r: Option<TaskId>)
        requires
            old(self).wf(),
            old(self).view().blocked.len() == 0,
            priority.wf(),
        ensures
            final(self).wf(),
            final(self).view().blocked.len() == 0,
            r is None ==> old(self).view().tasks() == MAX_TASKS && final(self).view() == old(self).view(),
            r matches Some(id) ==> {
                &&& id.wf()
                &&& id.index == old(self).view().tasks()
                &&& final(self).view() == old(self).view().with_task(priority.level)
            },
    {
        let ghost pre = self.view();
        proof {
            assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] pre.wait[t] == Wait::Nothing by {
                assert(pre.blocked.contains(t) <==> pre.wait[t] != Wait::Nothing);
            }
        }
        match self.sched.add_task(priority.level) {
            None => {
                proof {
                    assert(self.view().blocked =~= pre.blocked);
                    assert(self.view().queues =~= pre.queues);
                }
                None
            },
            Some(t) => {
                self.base[t] = priority.level;
                proof {
                    let s = self.view();
                    assert(s.blocked =~= pre.blocked);
                    assert(s.queues =~= pre.queues);
                    assert forall|u: int| 0 <= u < MAX_TASKS implies #[trigger] wait_ok(s, u) by {}
                    assert forall|u: int| 0 <= u < s.tasks() implies #[trigger] priority_has_source(s, s.sched.prio, u) by {
                        assert(nth_blocking_owner(s.wait, s.owners, u, 0) == Some(u));
                        if u < t {
                            no_stale_boost(pre, u);
                        }
                    }
                }
                Some(TaskId { index: t })
            },
        }
    }

    /// Set the initial units of a semaphore. For use before `start`.
    pub fn init_semaphore(&mut self, i: usize, units: u32) -> (done: bool)
        requires
            old(self).wf(),
            old(self).view().blocked.len() == 0,
        ensures
            final(self).wf(),
            final(self).view().blocked.len() == 0,
            done <==> i < MAX_SEMAPHORES,
            final(self).view() == if done {
                State { semaphores: old(self).view().semaphores.update(i as int, units), ..old(self).view() }
            } else {
                old(self).view()
            },
    {
        if i >= MAX_SEMAPHORES {
            return false;
        }
        let ghost pre = self.view();
        self.semaphores[i] = units;
        proof {
            let s = self.view();
            assert(s.blocked =~= pre.blocked);
            assert(s.queues =~= pre.queues);
            assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] wait_ok(s, t) by {
                assert(pre.blocked.contains(t) <==> pre.wait[t] != Wait::Nothing);
            }
            assert forall|t: int| 0 <= t < s.tasks() implies #[trigger] priority_has_source(s, s.sched.prio, t) by {
                assert(priority_has_source(pre, pre.sched.prio, t));
            }
        }
        true
    }

    /// Choose the task to run first, after the tasks have been added.
    pub fn start(&mut self) -> (r: TaskId)
        requires
            old(self).wf(),
        ensures
            final(self).dispatched(),
            final(self).view() == (State {
                sched: sched::State { current: r.index as int, ..old(self).view().sched },
                ..old(self).view()
            }),
            r.wf(),
    {
        let ghost pre = self.view();
        let t = self.sched.dispatch();
        proof {
            self.lemma_only_dispatched(pre);
        }
        TaskId { index: t }
    }

    /// Changing the current task to the scheduler's choice keeps the invariant.
    proof fn lemma_only_dispatched(self, pre: State)
        requires
            self.rep_ok(),
            pre.ok(),
            inherited(pre, pre.sched.prio),
            self.view() == (State {
                sched: sched::State { current: self.view().sched.current, ..pre.sched },
                ..pre
            }),
            self.view().sched.dispatched(),
        ensures
            self.dispatched(),
    {
        let s = self.view();
        assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] wait_ok(s, t) by {
            assert(wait_ok(pre, t));
        }
        assert forall|t: int| 0 <= t < s.tasks() implies #[trigger] priority_has_source(s, s.sched.prio, t) by {
            assert(priority_has_source(pre, pre.sched.prio, t));
        }
    }

    /// Handle one kernel entry and return the task to resume.
    pub fn step(&mut self, event: Event) -> (r: TaskId)
        requires
            old(self).dispatched(),
        ensures
            final(self).dispatched(),
            next(old(self).view(), event, final(self).view()),
            r.wf(),
            r.index == final(self).view().current(),
    {
        match event {
            Event::Tick => self.tick(),
            Event::Yield => self.sched.yield_current(),
            Event::Sleep(n) => if n > 0 && self.sched.current() != IDLE {
                self.sched.suspend_current(Some(n))
            } else {
                self.sched.yield_current()
            },
            Event::SemTake(i, timeout) => self.sem_take(i, timeout),
            Event::SemGive(i) => self.sem_give(i),
            Event::Lock(m, timeout) => self.lock(m, timeout),
            Event::Unlock(m) => self.unlock(m),
            Event::Send(q, message, timeout) => self.send(q, message, timeout),
            Event::Receive(q, timeout) => self.receive(q, timeout),
            Event::Stop => if self.sched.current() == IDLE {
                self.set_current_status(Status::Refused);
            } else {
                self.wait_for(Wait::Stopped, 0, None);
            },
            Event::Signal(i) => {
                self.signal(i);
            },
            Event::Post(q, message) => {
                self.post_message(q, message);
            },
        }
        let ghost mid = self.view();
        proof {
            let pre = old(self).view();
            assert(effect(pre, event, mid));
            if event is Yield || event is Sleep {
                assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] wait_ok(mid, t) by {
                    assert(wait_ok(pre, t));
                }
            }
        }
        self.update_inherited_priorities();
        let ghost ready = self.view();
        let t = self.sched.dispatch();
        proof {
            self.lemma_only_dispatched(ready);
            assert(reschedule(mid, self.view()));
        }
        TaskId { index: t }
    }

    /// The outcome of the last system call of task `id`, and the message it received.
    pub fn result(&self, id: TaskId) -> (r: (Status, usize))
        requires
            self.wf(),
            id.wf(),
        ensures
            r.0 == self.view().status[id.index as int],
            r.1 == self.view().message[id.index as int],
    {
        (self.status[id.index], self.message[id.index])
    }

    /// The running task.
    pub fn current(&self) -> (r: TaskId)
        requires
            self.wf(),
        ensures
            r.wf(),
            r.index == self.view().current(),
    {
        TaskId { index: self.sched.current() }
    }

    /// Whether `step` would carry out an interrupt handler's event, or drop it.
    pub fn accepts(&self, event: Event) -> (r: bool)
        requires
            self.wf(),
        ensures
            r == accepts(self.view(), event),
    {
        match event {
            Event::Signal(i) => i < MAX_SEMAPHORES && self.semaphores[i] < u32::MAX,
            Event::Post(q, _) => q < MAX_QUEUES && self.queues[q].len() < QUEUE_CAPACITY,
            _ => true,
        }
    }

    // ---- Building blocks ----

    fn set_current_status(&mut self, status: Status)
        requires
            old(self).ok(),
            old(self).view().wait[old(self).view().current()] == Wait::Nothing,
        ensures
            final(self).ok(),
            final(self).view() == old(self).view().set_current_status(status),
    {
        self.set_status(self.sched.current(), status);
    }

    fn set_status(&mut self, t: usize, status: Status)
        requires
            old(self).ok(),
            t < MAX_TASKS,
            old(self).view().wait[t as int] == Wait::Nothing,
        ensures
            final(self).ok(),
            final(self).view() == old(self).view().set_status(t as int, status),
    {
        let ghost pre = self.view();
        self.status[t] = status;
        proof {
            let s = self.view();
            assert(s == pre.set_status(t as int, status)) by {
                assert(s.blocked =~= pre.blocked);
                assert(s.queues =~= pre.queues);
            }
            assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] wait_ok(s, t) by {
                assert(wait_ok(pre, t));
            }
        }
    }

    fn set_message(&mut self, t: usize, message: usize)
        requires
            old(self).ok(),
            t < MAX_TASKS,
        ensures
            final(self).ok(),
            final(self).view() == old(self).view().set_message(t as int, message),
    {
        let ghost pre = self.view();
        self.message[t] = message;
        proof {
            let s = self.view();
            assert(s == pre.set_message(t as int, message)) by {
                assert(s.blocked =~= pre.blocked);
                assert(s.queues =~= pre.queues);
            }
            assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] wait_ok(s, t) by {
                assert(wait_ok(pre, t));
            }
        }
    }

    /// Find the waiter to serve next.
    fn next_waiter(&self, on: Wait) -> (r: Option<usize>)
        requires
            self.ok(),
            on != Wait::Nothing,
        ensures
            r is None ==> !self.view().has_waiter(on),
            r matches Some(k) ==> self.view().is_next_waiter(on, k as int) && self.view().has_waiter(on),
    {
        let ghost s = self.view();
        let mut best: Option<usize> = None;
        let mut i = 0;
        while i < self.blocked_len
            invariant
                s == self.view(),
                self.ok(),
                on != Wait::Nothing,
                i <= self.blocked_len == s.blocked.len(),
                best is None ==> forall|j: int| 0 <= j < i ==> s.wait[#[trigger] s.blocked[j]] != on,
                best matches Some(k) ==> {
                    &&& k < i
                    &&& s.wait[s.blocked[k as int]] == on
                    &&& forall|j: int|
                        0 <= j < i && s.wait[#[trigger] s.blocked[j]] == on ==> {
                            &&& s.sched.prio[s.blocked[j]] <= s.sched.prio[s.blocked[k as int]]
                            &&& j < k ==> s.sched.prio[s.blocked[j]] < s.sched.prio[s.blocked[k as int]]
                        }
                },
            decreases self.blocked_len - i,
        {
            let t = self.blocked[i];
            proof {
                assert(s.blocked[i as int] == t as int);
                assert(s.blocked.contains(t as int));
            }
            if self.wait[t] == on {
                match best {
                    None => {
                        best = Some(i);
                    },
                    Some(k) => {
                        let b = self.blocked[k];
                        proof {
                            assert(s.blocked[k as int] == b as int);
                            assert(s.blocked.contains(b as int));
                        }
                        if self.sched.priority(t) > self.sched.priority(b) {
                            best = Some(i);
                        }
                    },
                }
            }
            i = i + 1;
        }
        proof {
            if best is None && s.has_waiter(on) {
                let t = choose|t: int| 0 <= t < MAX_TASKS && #[trigger] s.wait[t] == on;
                assert(s.blocked.contains(t));
                let j = choose|j: int| 0 <= j < s.blocked.len() && s.blocked[j] == t;
                assert(s.wait[s.blocked[j]] != on);
                assert(false);
            }
            if let Some(k) = best {
                assert(0 <= s.blocked[k as int] < MAX_TASKS);
            }
        }
        best
    }

    /// See `State::wake_blocked_at`. The caller restores `objects_ok` if the object changes.
    fn wake_blocked_at(&mut self, k: usize) -> (t: usize)
        requires
            old(self).ok(),
            k < old(self).view().blocked.len(),
        ensures
            final(self).ok(),
            final(self).view() == old(self).view().wake_blocked_at(k as int),
            t == old(self).view().blocked[k as int],
            0 < t < old(self).view().tasks(),
            t != old(self).view().current() || old(self).view().sched.sleep[t as int] == -1,
    {
        let ghost pre = self.view();
        let t = self.blocked[k];
        proof {
            assert(pre.blocked[k as int] == t as int);
            assert(pre.blocked.contains(t as int));
            sched::lemma_remove(pre.blocked, k as int);
        }
        self.sched.unblock(t);
        self.wait[t] = Wait::Nothing;
        self.timeout[t] = None;
        let ghost list = self.blocked@;
        let mut i = k;
        while i + 1 < self.blocked_len
            invariant
                k <= i < self.blocked_len <= MAX_TASKS,
                self.blocked_len == pre.blocked.len(),
                list.len() == MAX_TASKS,
                self.sched.view() == pre.sched.unblocked(t as int),
                self.rep_ok(),
                self.base@ == pre.base,
                self.wait@ == pre.wait.update(t as int, Wait::Nothing),
                self.timeout@ == pre.timeout.update(t as int, None),
                self.message@ == pre.message,
                self.status@ == pre.status,
                self.semaphores@ == pre.semaphores,
                self.owners@ == pre.owners,
                self.view().queues == pre.queues,
                forall|j: int| 0 <= j < i ==> self.blocked@[j] == (if j < k { list[j] } else { list[j + 1] }),
                forall|j: int| i <= j < MAX_TASKS ==> #[trigger] self.blocked@[j] == list[j],
            decreases self.blocked_len - i,
        {
            self.blocked[i] = self.blocked[i + 1];
            i = i + 1;
            proof {
                assert(self.view().queues =~= pre.queues);
            }
        }
        self.blocked_len = self.blocked_len - 1;
        proof {
            let s = self.view();
            assert(s.blocked =~= pre.blocked.remove(k as int));
            assert(s.queues =~= pre.queues);
            assert forall|u: int| 0 <= u < MAX_TASKS implies #[trigger] wait_ok(s, u) by {
                assert(wait_ok(pre, u));
            }
        }
        t
    }

    /// See `wait_for`. `on` must be unavailable.
    fn wait_for(&mut self, on: Wait, message: usize, timeout: Timeout)
        requires
            old(self).ok(),
            old(self).view().sched.wf(),
            old(self).view().current() != IDLE,
            on != Wait::Nothing,
            on == Wait::Stopped ==> timeout is None,
            wait_ok(State { wait: old(self).view().wait.update(old(self).view().current(), on), ..old(self).view() },
                old(self).view().current()),
        ensures
            final(self).ok(),
            wait_for(old(self).view(), on, message, timeout, final(self).view()),
    {
        if let Some(0) = timeout {
            self.set_current_status(Status::TimedOut);
            return;
        }
        let ghost pre = self.view();
        let c = self.sched.current();
        proof {
            assert(pre.wait[c as int] == Wait::Nothing);
            assert(!pre.blocked.contains(c as int));
            lemma_list_has_room(pre.blocked, c as int, MAX_TASKS as int);
            sched::lemma_push(pre.blocked, c as int);
        }
        self.sched.suspend_current(None);
        self.wait[c] = on;
        self.message[c] = message;
        self.status[c] = Status::Done;
        self.timeout[c] = timeout;
        self.blocked[self.blocked_len] = c;
        self.blocked_len = self.blocked_len + 1;
        proof {
            let s = self.view();
            assert(s.blocked =~= pre.blocked.push(c as int));
            assert(s.queues =~= pre.queues);
            assert forall|u: int| 0 <= u < MAX_TASKS implies #[trigger] wait_ok(s, u) by {
                assert(wait_ok(pre, u));
            }
        }
    }

    /// Replace the contents of queue `q`; the caller vouches for its waiters.
    proof fn lemma_queue_changed(self, pre: State, q: int)
        requires
            pre.ok(),
            0 <= q < MAX_QUEUES,
            self.rep_ok(),
            self.view() == pre.set_queue(q, self.view().queues[q]),
            self.view().queues[q].len() <= QUEUE_CAPACITY,
            pre.has_waiter(Wait::Room(q as usize)) ==> self.view().queues[q].len() == QUEUE_CAPACITY,
            pre.has_waiter(Wait::Message(q as usize)) ==> self.view().queues[q].len() == 0,
        ensures
            self.ok(),
    {
        let s = self.view();
        assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] wait_ok(s, t) by {
            assert(wait_ok(pre, t));
            assert(pre.wait[t] == s.wait[t]);
        }
    }

    // ---- Ticks and system calls ----

    /// See `tick`.
    fn tick(&mut self)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            tick(old(self).view(), final(self).view()),
    {
        let ghost pre = self.view();
        let mut t = 0;
        while t < MAX_TASKS
            invariant
                t <= MAX_TASKS,
                pre.wf(),
                self.ok(),
                self.view() == pre.count_down_timeouts(t as int),
            decreases MAX_TASKS - t,
        {
            let ghost s = self.view();
            if let Some(left) = self.timeout[t] {
                proof {
                    assert(s.timeout[t as int] == Some(left));
                    assert(s.blocked.contains(t as int));
                }
                if left == 1 {
                    let k = self.position_of_blocked(t);
                    self.wake_blocked_at(k);
                    self.set_status(t, Status::TimedOut);
                } else {
                    self.timeout[t] = Some(left - 1);
                    proof {
                        let now = self.view();
                        assert(now.blocked =~= s.blocked);
                        assert(now.queues =~= s.queues);
                        assert forall|u: int| 0 <= u < MAX_TASKS implies #[trigger] wait_ok(now, u) by {
                            assert(wait_ok(s, u));
                        }
                    }
                }
            }
            t = t + 1;
        }
        let ghost s = self.view();
        proof {
            lemma_expired(pre, MAX_TASKS as int);
        }
        self.sched.tick();
        proof {
            let now = self.view();
            assert(now.blocked =~= s.blocked);
            assert(now.queues =~= s.queues);
            assert forall|u: int| 0 <= u < MAX_TASKS implies #[trigger] wait_ok(now, u) by {
                assert(wait_ok(s, u));
            }
        }
    }

    fn position_of_blocked(&self, t: usize) -> (k: usize)
        requires
            self.ok(),
            self.view().blocked.contains(t as int),
        ensures
            k < self.view().blocked.len(),
            k == self.view().blocked.index_of(t as int),
            self.view().blocked[k as int] == t,
    {
        let ghost s = self.view();
        let mut k = 0;
        while self.blocked[k] != t
            invariant
                self.ok(),
                s == self.view(),
                s.blocked.contains(t as int),
                k < self.blocked_len == s.blocked.len(),
                forall|j: int| 0 <= j < k ==> s.blocked[j] != t,
            decreases self.blocked_len - k,
        {
            proof {
                let w = choose|w: int| 0 <= w < s.blocked.len() && s.blocked[w] == t;
                assert(s.blocked[k as int] != t);
                assert(w > k);
            }
            k = k + 1;
        }
        proof {
            assert(s.blocked[k as int] == t);
        }
        k
    }

    fn sem_take(&mut self, i: usize, timeout: Timeout)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            sem_take(old(self).view(), i, timeout, final(self).view()),
    {
        let ghost pre = self.view();
        if i >= MAX_SEMAPHORES || self.sched.current() == IDLE {
            self.set_current_status(Status::Refused);
        } else if self.semaphores[i] > 0 {
            self.semaphores[i] = self.semaphores[i] - 1;
            proof {
                let s = self.view();
                assert(s.blocked =~= pre.blocked);
                assert(s.queues =~= pre.queues);
                assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] wait_ok(s, t) by {
                    assert(wait_ok(pre, t));
                }
            }
            self.set_current_status(Status::Done);
        } else {
            self.wait_for(Wait::Semaphore(i), 0, timeout);
        }
    }

    fn signal(&mut self, i: usize) -> (accepted: bool)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            accepted == accepts(old(self).view(), Event::Signal(i)),
            signal(old(self).view(), i, final(self).view()),
            final(self).view().wait[old(self).view().current()] == Wait::Nothing,
            final(self).view().current() == old(self).view().current(),
    {
        let ghost pre = self.view();
        if !self.accepts(Event::Signal(i)) {
            return false;
        }
        match self.next_waiter(Wait::Semaphore(i)) {
            Some(k) => {
                self.wake_blocked_at(k);
                proof {
                    assert(pre.is_next_waiter(Wait::Semaphore(i), k as int));
                }
            },
            None => {
                self.semaphores[i] = self.semaphores[i] + 1;
                proof {
                    let s = self.view();
                    assert(s.blocked =~= pre.blocked);
                    assert(s.queues =~= pre.queues);
                    assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] wait_ok(s, t) by {
                        assert(wait_ok(pre, t));
                        assert(pre.wait[t] != Wait::Semaphore(i));
                    }
                }
            },
        }
        true
    }

    fn sem_give(&mut self, i: usize)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            sem_give(old(self).view(), i, final(self).view()),
    {
        if self.sched.current() != IDLE && self.signal(i) {
            self.set_current_status(Status::Done);
        } else {
            self.set_current_status(Status::Refused);
        }
    }

    fn set_owner(&mut self, m: usize, owner: Option<usize>)
        requires
            old(self).ok(),
            m < MAX_MUTEXES,
            owner matches Some(o) ==> 0 < o < old(self).view().tasks(),
            owner matches Some(o) ==> old(self).view().wait[o as int] != Wait::Mutex(m),
            owner is None ==> !old(self).view().has_waiter(Wait::Mutex(m)),
        ensures
            final(self).ok(),
            final(self).view() == old(self).view().set_owner(m as int, owner),
    {
        let ghost pre = self.view();
        self.owners[m] = owner;
        proof {
            let s = self.view();
            assert(s.blocked =~= pre.blocked);
            assert(s.queues =~= pre.queues);
            assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] wait_ok(s, t) by {
                assert(wait_ok(pre, t));
                assert(pre.wait[t] == s.wait[t]);
            }
        }
    }

    fn lock(&mut self, m: usize, timeout: Timeout)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            lock(old(self).view(), m, timeout, final(self).view()),
    {
        let c = self.sched.current();
        if m >= MAX_MUTEXES || c == IDLE {
            self.set_current_status(Status::Refused);
            return;
        }
        match self.owners[m] {
            None => {
                self.set_owner(m, Some(c));
                self.set_current_status(Status::Done);
            },
            Some(o) => if o == c {
                self.set_current_status(Status::Refused);
            } else {
                self.wait_for(Wait::Mutex(m), 0, timeout);
            },
        }
    }

    fn unlock(&mut self, m: usize)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            unlock(old(self).view(), m, final(self).view()),
    {
        let ghost pre = self.view();
        let c = self.sched.current();
        let held = m < MAX_MUTEXES && match self.owners[m] {
            Some(o) => o == c,
            None => false,
        };
        if !held {
            self.set_current_status(Status::Refused);
            return;
        }
        match self.next_waiter(Wait::Mutex(m)) {
            Some(k) => {
                let t = self.wake_blocked_at(k);
                self.set_owner(m, Some(t));
                self.set_current_status(Status::Done);
                proof {
                    assert(pre.is_next_waiter(Wait::Mutex(m), k as int));
                }
            },
            None => {
                self.set_owner(m, None);
                self.set_current_status(Status::Done);
            },
        }
    }

    fn post_message(&mut self, q: usize, message: usize) -> (accepted: bool)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            accepted == accepts(old(self).view(), Event::Post(q, message)),
            post_message(old(self).view(), q, message, final(self).view()),
            final(self).view().wait[old(self).view().current()] == Wait::Nothing,
            final(self).view().current() == old(self).view().current(),
    {
        let ghost pre = self.view();
        if !self.accepts(Event::Post(q, message)) {
            return false;
        }
        match self.next_waiter(Wait::Message(q)) {
            Some(k) => {
                let t = self.wake_blocked_at(k);
                self.set_message(t, message);
                proof {
                    assert(pre.is_next_waiter(Wait::Message(q), k as int));
                }
            },
            None => {
                let mut ring = self.queues[q];
                proof {
                    assert(ring.view() == pre.queues[q as int]);
                }
                ring.push(message);
                self.queues[q] = ring;
                proof {
                    assert(self.view().blocked =~= pre.blocked);
                    assert(self.view().queues =~= pre.queues.update(q as int, ring.view()));
                    assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] pre.wait[t] != Wait::Room(q) by {
                        assert(wait_ok(pre, t));
                    }
                    self.lemma_queue_changed(pre, q as int);
                }
            },
        }
        true
    }

    fn send(&mut self, q: usize, message: usize, timeout: Timeout)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            send(old(self).view(), q, message, timeout, final(self).view()),
    {
        if q >= MAX_QUEUES || self.sched.current() == IDLE {
            self.set_current_status(Status::Refused);
        } else if self.post_message(q, message) {
            self.set_current_status(Status::Done);
        } else {
            self.wait_for(Wait::Room(q), message, timeout);
        }
    }

    fn receive(&mut self, q: usize, timeout: Timeout)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            receive(old(self).view(), q, timeout, final(self).view()),
    {
        let ghost pre = self.view();
        let c = self.sched.current();
        if q >= MAX_QUEUES || c == IDLE {
            self.set_current_status(Status::Refused);
            return;
        }
        let mut ring = self.queues[q];
        proof {
            assert(ring.view() == pre.queues[q as int]);
        }
        if ring.len() == 0 {
            self.wait_for(Wait::Message(q), 0, timeout);
            return;
        }
        proof {
            assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] pre.wait[t] != Wait::Message(q) by {
                assert(wait_ok(pre, t));
            }
        }
        let waiter = self.next_waiter(Wait::Room(q));
        let first = ring.pop();
        match waiter {
            Some(k) => {
                proof {
                    let t = pre.blocked[k as int];
                    assert(pre.blocked.contains(t));
                    assert(wait_ok(pre, t));
                }
                let t = self.wake_blocked_at(k);
                let ghost woken = self.view();
                ring.push(self.message[t]);
                self.queues[q] = ring;
                proof {
                    assert(self.view().blocked =~= woken.blocked);
                    assert(self.view().queues =~= woken.queues.update(q as int, ring.view()));
                    assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] woken.wait[t] != Wait::Message(q) by {
                        assert(pre.wait[t] != Wait::Message(q));
                    }
                    self.lemma_queue_changed(woken, q as int);
                }
                self.set_message(c, first);
                self.set_current_status(Status::Done);
                proof {
                    assert(pre.is_next_waiter(Wait::Room(q), k as int));
                }
            },
            None => {
                self.queues[q] = ring;
                proof {
                    assert(self.view().blocked =~= pre.blocked);
                    assert(self.view().queues =~= pre.queues.update(q as int, ring.view()));
                    self.lemma_queue_changed(pre, q as int);
                }
                self.set_message(c, first);
                self.set_current_status(Status::Done);
            },
        }
    }

    // ---- Priority inheritance ----

    /// Set every priority to exactly what `inherited` demands: start from the
    /// assigned ones, then raise holders to their waiters until nothing changes.
    fn update_inherited_priorities(&mut self)
        requires
            old(self).ok(),
        ensures
            final(self).ok(),
            final(self).view() == (State {
                sched: sched::State { prio: final(self).view().sched.prio, ..old(self).view().sched },
                ..old(self).view()
            }),
            final(self).view().sched.prio.len() == old(self).view().sched.prio.len(),
            inherited(final(self).view(), final(self).view().sched.prio),
    {
        let ghost pre = self.view();
        let n = self.sched.count();
        let mut t = 1;
        while t < n
            invariant
                1 <= t <= n,
                n == pre.tasks() <= MAX_TASKS,
                pre.ok(),
                self.boosting(pre),
                forall|u: int| 0 <= u < t ==> #[trigger] self.view().sched.prio[u] == pre.base[u],
            decreases n - t,
        {
            let ghost before = self.view();
            self.set_priority(t, self.base[t], Ghost(pre));
            t = t + 1;
        }
        proof {
            let s = self.view();
            assert forall|u: int| 0 <= u < n implies #[trigger] priority_has_source(pre, s.sched.prio, u) by {
                assert(nth_blocking_owner(pre.wait, pre.owners, u, 0) == Some(u));
            }
        }
        let mut changed = true;
        while changed
            invariant
                n == pre.tasks() <= MAX_TASKS,
                pre.ok(),
                self.boosting(pre),
                forall|u: int| 0 <= u < n ==> pre.base[u] <= #[trigger] self.view().sched.prio[u],
                forall|u: int| 0 <= u < n ==> #[trigger] priority_has_source(pre, self.view().sched.prio, u),
                !changed ==> forall|w: int|
                    0 <= w < n ==> (#[trigger] blocking_owner(pre.wait, pre.owners, w) matches Some(o) ==> self.view().sched.prio[w]
                        <= self.view().sched.prio[o]),
            decreases headroom(self.view().sched.prio, n as int), (if changed { 1int } else { 0int }),
        {
            changed = false;
            let ghost start = headroom(self.view().sched.prio, n as int);
            let mut w = 1;
            proof {
                assert(wait_ok(pre, 0));
                assert(pre.wait[0] == Wait::Nothing);
                lemma_headroom(self.view().sched.prio, n as int);
            }
            while w < n
                invariant
                    1 <= w <= n,
                    n == pre.tasks() <= MAX_TASKS,
                    pre.ok(),
                    self.boosting(pre),
                    forall|u: int| 0 <= u < n ==> pre.base[u] <= #[trigger] self.view().sched.prio[u],
                    forall|u: int| 0 <= u < n ==> #[trigger] priority_has_source(pre, self.view().sched.prio, u),
                    headroom(self.view().sched.prio, n as int) >= 0,
                    if changed {
                        headroom(self.view().sched.prio, n as int) < start
                    } else {
                        headroom(self.view().sched.prio, n as int) == start
                    },
                    !changed ==> forall|x: int|
                        0 <= x < w ==> (#[trigger] blocking_owner(pre.wait, pre.owners, x) matches Some(o) ==> self.view().sched.prio[x]
                            <= self.view().sched.prio[o]),
                decreases n - w,
            {
                if let Wait::Mutex(m) = self.wait[w] {
                    proof {
                        assert(wait_ok(pre, w as int));
                    }
                    if let Some(o) = self.owners[m] {
                        proof {
                            assert(blocking_owner(pre.wait, pre.owners, w as int) == Some(o as int));
                            assert(pre.owners[m as int] == Some(o));
                        }
                        let p = self.sched.priority(w);
                        if self.sched.priority(o) < p {
                            let ghost prio = self.view().sched.prio;
                            self.set_priority(o, p, Ghost(pre));
                            changed = true;
                            proof {
                                let now = self.view().sched.prio;
                                lemma_headroom_update(prio, o as int, p as int, n as int);
                                lemma_headroom(now, n as int);
                                assert(priority_has_source(pre, prio, w as int));
                                let (x, k) = choose|x: int, k: nat|
                                    0 <= x < prio.len() && #[trigger] nth_blocking_owner(pre.wait, pre.owners, x, k) == Some(w as int)
                                        && pre.base[x] == prio[w as int];
                                assert(nth_blocking_owner(pre.wait, pre.owners, x, k + 1) == Some(o as int));
                                assert forall|u: int| 0 <= u < n implies #[trigger] priority_has_source(pre, now, u) by {
                                    assert(priority_has_source(pre, prio, u));
                                    if u != o {
                                        assert(now[u] == prio[u]);
                                    }
                                }
                            }
                        }
                    }
                }
                w = w + 1;
            }
        }
        proof {
            let s = self.view();
            assert forall|u: int| 0 <= u < n implies #[trigger] priority_has_source(s, s.sched.prio, u) by {
                assert(priority_has_source(pre, s.sched.prio, u));
            }
        }
    }

    /// `self` differs from `pre` in priorities only.
    closed spec fn boosting(self, pre: State) -> bool {
        &&& self.ok()
        &&& self.view() == (State { sched: sched::State { prio: self.view().sched.prio, ..pre.sched }, ..pre })
        &&& self.view().sched.prio.len() == pre.sched.prio.len()
    }

    fn set_priority(&mut self, t: usize, p: usize, Ghost(pre): Ghost<State>)
        requires
            old(self).boosting(pre),
            0 < t < pre.tasks(),
            0 < p < NUM_PRIORITIES,
        ensures
            final(self).boosting(pre),
            final(self).view().sched.prio == old(self).view().sched.prio.update(t as int, p as int),
    {
        let ghost before = self.view();
        self.sched.set_priority(t, p);
        proof {
            let s = self.view();
            assert(s.blocked =~= before.blocked);
            assert(s.queues =~= before.queues);
            assert forall|u: int| 0 <= u < MAX_TASKS implies #[trigger] wait_ok(s, u) by {
                assert(wait_ok(before, u));
            }
        }
    }
}

proof fn lemma_list_has_room(q: Seq<int>, t: int, n: int)
    requires
        q.no_duplicates(),
        forall|k: int| 0 <= k < q.len() ==> 0 <= #[trigger] q[k] < n,
        0 <= t < n,
        !q.contains(t),
    ensures
        q.len() < n,
{
    let all = vstd::set_lib::set_int_range(0, n);
    let s = q.push(t);
    assert(s.no_duplicates());
    s.unique_seq_to_set();
    vstd::set_lib::lemma_int_range(0, n);
    assert(s.to_set().subset_of(all));
    vstd::set_lib::lemma_len_subset(s.to_set(), all);
}

} // verus!
