//! The kernel: scheduler plus semaphores, mutexes and message queues.
//!
//! `State` is the abstract kernel state. `next` is the transition relation
//! that `Kernel::step` is proven to refine: `effect` says what an event does,
//! then priorities are inherited and the best ready task is dispatched.
//!
//! Tasks that block wait in one list, in the order in which they blocked. An
//! object is handed to its waiter with the highest priority, the one that has
//! waited longest if there are several.
use crate::ring::{Ring, QUEUE_CAPACITY};
use crate::sched::{self, Sched, IDLE};
#[cfg(verus_keep_ghost)]
use crate::sched::is_first_highest;
#[cfg(verus_keep_ghost)]
use crate::types::NUM_PRIORITIES;
use crate::types::{Priority, TaskId, MAX_TASKS};
use vstd::prelude::*;

verus! {

pub const MAX_SEMAPHORES: usize = 8;

pub const MAX_MUTEXES: usize = 8;

pub const MAX_QUEUES: usize = 4;

/// How many ticks a call may wait. The first tick may come at any moment.
/// Zero means not to wait at all, and `None` to wait for as long as it takes.
pub type Limit = Option<u32>;

/// Why the kernel was entered. Objects are named by index.
#[derive(Clone, Copy)]
pub enum Event {
    /// The periodic timer fired.
    Tick,
    /// Let the other ready tasks of this priority run first.
    Yield,
    /// Sleep for this many ticks. Zero, or any sleep by the idle task, is a yield.
    Sleep(u32),
    /// Take a unit from a semaphore; block while there is none.
    SemTake(usize, Limit),
    /// Give a unit to a semaphore.
    SemGive(usize),
    /// Acquire a mutex; block while another task holds it.
    Lock(usize, Limit),
    /// Release a mutex held by the caller.
    Unlock(usize),
    /// Append a message to a queue; block while it is full.
    Send(usize, usize, Limit),
    /// Take the oldest message from a queue; block while it is empty.
    Receive(usize, Limit),
    /// An interrupt handler gives a unit to a semaphore. Dropped unless `accepts`.
    Signal(usize),
    /// An interrupt handler appends a message to a queue. Dropped unless `accepts`.
    Post(usize, usize),
}

/// What a blocked task waits for.
#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub enum Wait {
    Nothing,
    Semaphore(usize),
    Mutex(usize),
    /// Room in a queue.
    Room(usize),
    /// A message in a queue.
    Message(usize),
}

/// Outcome of a task's last system call on an object.
#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub enum Status {
    Done,
    /// No such object, called from the idle task, semaphore overflow, a mutex
    /// that the caller already holds, or an unlock by a task that does not.
    Refused,
    /// The limit passed first. The call had no effect.
    TimedOut,
}

/// Abstract kernel state. Sequences by task have `MAX_TASKS` entries.
pub ghost struct State {
    pub sched: sched::State,
    /// Assigned priorities. `sched.prio` adds what is inherited.
    pub base: Seq<usize>,
    pub wait: Seq<Wait>,
    /// The blocked tasks, longest wait first.
    pub blocked: Seq<int>,
    /// Ticks after which a blocked task gives up.
    pub limit: Seq<Limit>,
    /// The message a task is sending, or has received.
    pub message: Seq<usize>,
    pub status: Seq<Status>,
    pub semaphores: Seq<u32>,
    pub owners: Seq<Option<usize>>,
    pub queues: Seq<Seq<usize>>,
}

// ---- Priority inheritance --------------------------------------------------

/// The task that holds the mutex that `t` waits for.
pub open spec fn holder(wait: Seq<Wait>, owners: Seq<Option<usize>>, t: int) -> Option<int> {
    match wait[t] {
        Wait::Mutex(m) => match owners[m as int] {
            Some(o) => Some(o as int),
            None => None,
        },
        _ => None,
    }
}

/// The task reached from `t` after `n` steps from waiter to holder.
pub open spec fn chain(wait: Seq<Wait>, owners: Seq<Option<usize>>, t: int, n: nat) -> Option<int>
    decreases n,
{
    if n == 0 {
        Some(t)
    } else {
        match chain(wait, owners, t, (n - 1) as nat) {
            Some(u) => holder(wait, owners, u),
            None => None,
        }
    }
}

/// `t` has the assigned priority of some task that is `t` or waits for it,
/// directly or through a chain of mutexes.
pub open spec fn justified(s: State, prio: Seq<int>, t: int) -> bool {
    exists|w: int, n: nat|
        0 <= w < prio.len() && #[trigger] chain(s.wait, s.owners, w, n) == Some(t) && s.base[w] == prio[t]
}

/// A task runs at the highest assigned priority among itself and all tasks
/// that wait for it, directly or through a chain of mutexes: no less (first
/// two conditions) and no more (third).
pub open spec fn inherited(s: State, prio: Seq<int>) -> bool {
    &&& forall|t: int| 0 <= t < prio.len() ==> s.base[t] <= #[trigger] prio[t]
    &&& forall|w: int|
        0 <= w < prio.len() ==> (#[trigger] holder(s.wait, s.owners, w) matches Some(o) ==> prio[w] <= prio[o])
    &&& forall|t: int| 0 <= t < prio.len() ==> #[trigger] justified(s, prio, t)
}

// ---- Invariant -------------------------------------------------------------

/// `t` waits only for something it cannot have now. This rules out lost wakeups.
pub open spec fn wait_ok(s: State, t: int) -> bool {
    match s.wait[t] {
        Wait::Nothing => true,
        Wait::Semaphore(i) => i < MAX_SEMAPHORES && s.semaphores[i as int] == 0,
        Wait::Mutex(i) => i < MAX_MUTEXES && (s.owners[i as int] matches Some(o) && o != t),
        Wait::Room(i) => i < MAX_QUEUES && s.queues[i as int].len() == QUEUE_CAPACITY,
        Wait::Message(i) => i < MAX_QUEUES && s.queues[i as int].len() == 0,
    }
}

impl State {
    pub open spec fn tasks(self) -> int {
        self.sched.prio.len() as int
    }

    pub open spec fn current(self) -> int {
        self.sched.current
    }

    /// The task part of the invariant, inside a kernel entry.
    pub open spec fn tasks_ok(self) -> bool {
        &&& self.sched.ok()
        &&& self.base.len() == MAX_TASKS
        &&& self.wait.len() == MAX_TASKS
        &&& self.message.len() == MAX_TASKS
        &&& self.status.len() == MAX_TASKS
        &&& self.limit.len() == MAX_TASKS
        &&& self.base[IDLE as int] == 0
        &&& forall|t: int| 0 < t < self.tasks() ==> 0 < #[trigger] self.base[t] < NUM_PRIORITIES
        // A task waits for an object iff the scheduler has it blocked and it is in the list.
        &&& forall|t: int| 0 <= t < self.tasks() ==> (self.sched.sleep[t] == -1 <==> #[trigger] self.wait[t] != Wait::Nothing)
        &&& forall|t: int| self.tasks() <= t < MAX_TASKS ==> #[trigger] self.wait[t] == Wait::Nothing
        // What a task waits for is handed to it later, so its call is not refused.
        &&& forall|t: int| 0 <= t < MAX_TASKS && #[trigger] self.wait[t] != Wait::Nothing ==> self.status[t] == Status::Done
        // Only a blocked task has a limit, and it has not passed.
        &&& forall|t: int| 0 <= t < MAX_TASKS ==> (#[trigger] self.limit[t] matches Some(n) ==> n > 0 && self.wait[t] != Wait::Nothing)
        &&& self.blocked.no_duplicates()
        &&& forall|k: int| 0 <= k < self.blocked.len() ==> 0 <= #[trigger] self.blocked[k] < MAX_TASKS
        &&& forall|t: int| 0 <= t < MAX_TASKS ==> (#[trigger] self.blocked.contains(t) <==> self.wait[t] != Wait::Nothing)
    }

    /// The object part of the invariant.
    pub open spec fn objects_ok(self) -> bool {
        &&& self.semaphores.len() == MAX_SEMAPHORES
        &&& self.owners.len() == MAX_MUTEXES
        &&& self.queues.len() == MAX_QUEUES
        &&& forall|t: int| 0 <= t < MAX_TASKS ==> #[trigger] wait_ok(self, t)
        &&& forall|m: int| 0 <= m < MAX_MUTEXES ==> (#[trigger] self.owners[m] matches Some(o) ==> 0 < o < self.tasks())
        &&& forall|q: int| 0 <= q < MAX_QUEUES ==> (#[trigger] self.queues[q]).len() <= QUEUE_CAPACITY
    }

    /// Holds inside a kernel entry, between an event's effect and dispatch.
    pub open spec fn ok(self) -> bool {
        self.tasks_ok() && self.objects_ok()
    }

    /// Holds between kernel entries, also while tasks are being added.
    pub open spec fn wf(self) -> bool {
        self.ok() && self.sched.wf() && inherited(self, self.sched.prio)
    }

    /// Holds whenever a task runs.
    pub open spec fn dispatched(self) -> bool {
        self.wf() && self.sched.dispatched()
    }

    // ---- Building blocks of `effect` ----

    pub open spec fn finish(self, status: Status) -> State {
        State { status: self.status.update(self.current(), status), ..self }
    }

    pub open spec fn has_waiter(self, on: Wait) -> bool {
        exists|t: int| 0 <= t < MAX_TASKS && #[trigger] self.wait[t] == on
    }

    /// `blocked[k]` is the longest waiting of the highest-priority waiters for `on`.
    pub open spec fn is_next_waiter(self, on: Wait, k: int) -> bool {
        &&& 0 <= k < self.blocked.len()
        &&& self.wait[self.blocked[k]] == on
        &&& forall|j: int|
            0 <= j < self.blocked.len() && self.wait[#[trigger] self.blocked[j]] == on ==> {
                &&& self.sched.prio[self.blocked[j]] <= self.sched.prio[self.blocked[k]]
                &&& j < k ==> self.sched.prio[self.blocked[j]] < self.sched.prio[self.blocked[k]]
            }
    }

    /// The running task blocks. `message` is what it sends, if it does.
    pub open spec fn block(self, on: Wait, message: usize, limit: Limit) -> State {
        let c = self.current();
        State {
            sched: self.sched.suspended(-1),
            wait: self.wait.update(c, on),
            blocked: self.blocked.push(c),
            message: self.message.update(c, message),
            status: self.status.update(c, Status::Done),
            limit: self.limit.update(c, limit),
            ..self
        }
    }

    /// The `k`th blocked task becomes ready.
    pub open spec fn wake(self, k: int) -> State {
        let t = self.blocked[k];
        State {
            sched: self.sched.unblocked(t),
            wait: self.wait.update(t, Wait::Nothing),
            blocked: self.blocked.remove(k),
            limit: self.limit.update(t, None),
            ..self
        }
    }

    /// Count the limits of the tasks below `n` down by one tick. Those whose
    /// limit passes become ready, in index order.
    pub open spec fn expired(self, n: int) -> State
        decreases n,
    {
        if n <= 0 {
            self
        } else {
            let s = self.expired(n - 1);
            let t = n - 1;
            match s.limit[t] {
                None => s,
                Some(left) => if left == 1 {
                    s.wake(s.blocked.index_of(t)).set_status(t, Status::TimedOut)
                } else {
                    State { limit: s.limit.update(t, Some((left - 1) as u32)), ..s }
                },
            }
        }
    }

    pub open spec fn set_status(self, t: int, status: Status) -> State {
        State { status: self.status.update(t, status), ..self }
    }

    pub open spec fn set_message(self, t: int, message: usize) -> State {
        State { message: self.message.update(t, message), ..self }
    }

    pub open spec fn set_owner(self, m: int, owner: Option<usize>) -> State {
        State { owners: self.owners.update(m, owner), ..self }
    }

    pub open spec fn set_queue(self, q: int, messages: Seq<usize>) -> State {
        State { queues: self.queues.update(q, messages), ..self }
    }
}

// ---- Transition relation ---------------------------------------------------

/// What the running task asked for is unavailable.
pub open spec fn wait_for(pre: State, on: Wait, message: usize, limit: Limit, post: State) -> bool {
    post == if limit == Some(0u32) {
        pre.finish(Status::TimedOut)
    } else {
        pre.block(on, message, limit)
    }
}

/// Timed-out tasks become ready first, then those whose sleep ends, and the
/// running task goes behind them all.
pub open spec fn tick(pre: State, post: State) -> bool {
    let s = pre.expired(MAX_TASKS as int);
    post == (State { sched: s.sched.ticked(), ..s })
}

/// The semaphore can count one more unit, or the queue has room. Only what an
/// interrupt handler does can fail to be accepted.
pub open spec fn accepts(s: State, event: Event) -> bool {
    match event {
        Event::Signal(i) => i < MAX_SEMAPHORES && s.semaphores[i as int] < u32::MAX,
        Event::Post(q, _) => q < MAX_QUEUES && s.queues[q as int].len() < QUEUE_CAPACITY,
        _ => true,
    }
}

/// A given unit goes straight to a waiter if there is one.
pub open spec fn signal(pre: State, i: usize, post: State) -> bool {
    if !accepts(pre, Event::Signal(i)) {
        post == pre
    } else if pre.has_waiter(Wait::Semaphore(i)) {
        exists|k: int| #[trigger] pre.is_next_waiter(Wait::Semaphore(i), k) && post == pre.wake(k)
    } else {
        post == (State {
            semaphores: pre.semaphores.update(i as int, (pre.semaphores[i as int] + 1) as u32),
            ..pre
        })
    }
}

/// A message goes straight to a waiting receiver if there is one.
pub open spec fn post_message(pre: State, q: usize, message: usize, post: State) -> bool {
    if !accepts(pre, Event::Post(q, message)) {
        post == pre
    } else if pre.has_waiter(Wait::Message(q)) {
        exists|k: int| #[trigger]
            pre.is_next_waiter(Wait::Message(q), k) && post == pre.wake(k).set_message(pre.blocked[k], message)
    } else {
        post == pre.set_queue(q as int, pre.queues[q as int].push(message))
    }
}

pub open spec fn sem_take(pre: State, i: usize, limit: Limit, post: State) -> bool {
    if i >= MAX_SEMAPHORES || pre.current() == IDLE {
        post == pre.finish(Status::Refused)
    } else if pre.semaphores[i as int] > 0 {
        post == (State {
            semaphores: pre.semaphores.update(i as int, (pre.semaphores[i as int] - 1) as u32),
            ..pre
        }).finish(Status::Done)
    } else {
        wait_for(pre, Wait::Semaphore(i), 0, limit, post)
    }
}

pub open spec fn sem_give(pre: State, i: usize, post: State) -> bool {
    if pre.current() == IDLE || !accepts(pre, Event::Signal(i)) {
        post == pre.finish(Status::Refused)
    } else {
        exists|mid: State| #[trigger] signal(pre, i, mid) && post == mid.finish(Status::Done)
    }
}

pub open spec fn lock(pre: State, m: usize, limit: Limit, post: State) -> bool {
    let c = pre.current();
    if m >= MAX_MUTEXES || c == IDLE || pre.owners[m as int] == Some(c as usize) {
        post == pre.finish(Status::Refused)
    } else if pre.owners[m as int] is None {
        post == pre.set_owner(m as int, Some(c as usize)).finish(Status::Done)
    } else {
        wait_for(pre, Wait::Mutex(m), 0, limit, post)
    }
}

/// A released mutex goes straight to a waiter if there is one.
pub open spec fn unlock(pre: State, m: usize, post: State) -> bool {
    if m >= MAX_MUTEXES || pre.owners[m as int] != Some(pre.current() as usize) {
        post == pre.finish(Status::Refused)
    } else if pre.has_waiter(Wait::Mutex(m)) {
        exists|k: int| #[trigger]
            pre.is_next_waiter(Wait::Mutex(m), k) && post == pre.wake(k).set_owner(
                m as int,
                Some(pre.blocked[k] as usize),
            ).finish(Status::Done)
    } else {
        post == pre.set_owner(m as int, None).finish(Status::Done)
    }
}

pub open spec fn send(pre: State, q: usize, message: usize, limit: Limit, post: State) -> bool {
    if q >= MAX_QUEUES || pre.current() == IDLE {
        post == pre.finish(Status::Refused)
    } else if pre.queues[q as int].len() < QUEUE_CAPACITY {
        exists|mid: State| #[trigger] post_message(pre, q, message, mid) && post == mid.finish(Status::Done)
    } else {
        wait_for(pre, Wait::Room(q), message, limit, post)
    }
}

/// Taking a message from a full queue lets a waiting sender append its own.
pub open spec fn receive(pre: State, q: usize, limit: Limit, post: State) -> bool {
    if q >= MAX_QUEUES || pre.current() == IDLE {
        post == pre.finish(Status::Refused)
    } else if pre.queues[q as int].len() == 0 {
        wait_for(pre, Wait::Message(q), 0, limit, post)
    } else {
        let messages = pre.queues[q as int];
        let rest = messages.subrange(1, messages.len() as int);
        if pre.has_waiter(Wait::Room(q)) {
            exists|k: int| #[trigger]
                pre.is_next_waiter(Wait::Room(q), k) && post == pre.wake(k).set_queue(
                    q as int,
                    rest.push(pre.message[pre.blocked[k]]),
                ).set_message(pre.current(), messages[0]).finish(Status::Done)
        } else {
            post == pre.set_queue(q as int, rest).set_message(pre.current(), messages[0]).finish(Status::Done)
        }
    }
}

/// What an event does, before priorities and the running task are updated.
pub open spec fn effect(pre: State, event: Event, post: State) -> bool {
    match event {
        Event::Tick => tick(pre, post),
        Event::Yield => post == (State { sched: pre.sched.yielded(), ..pre }),
        Event::Sleep(n) => if n > 0 && pre.current() != IDLE {
            post == (State { sched: pre.sched.suspended(n as int), ..pre })
        } else {
            post == (State { sched: pre.sched.yielded(), ..pre })
        },
        Event::SemTake(i, limit) => sem_take(pre, i, limit, post),
        Event::SemGive(i) => sem_give(pre, i, post),
        Event::Lock(m, limit) => lock(pre, m, limit, post),
        Event::Unlock(m) => unlock(pre, m, post),
        Event::Send(q, message, limit) => send(pre, q, message, limit, post),
        Event::Receive(q, limit) => receive(pre, q, limit, post),
        Event::Signal(i) => signal(pre, i, post),
        Event::Post(q, message) => post_message(pre, q, message, post),
    }
}

/// Between `mid` and `post`, only priorities and the running task change:
/// to exactly what inheritance and the scheduler demand.
pub open spec fn settle(mid: State, post: State) -> bool {
    &&& post == (State {
        sched: sched::State { prio: post.sched.prio, current: post.sched.current, ..mid.sched },
        ..mid
    })
    &&& post.sched.prio.len() == mid.sched.prio.len()
    &&& inherited(post, post.sched.prio)
    &&& is_first_highest(post.sched.queue, post.sched.prio, post.sched.current)
}

pub open spec fn next(pre: State, event: Event, post: State) -> bool {
    exists|mid: State| #[trigger] effect(pre, event, mid) && settle(mid, post)
}

// ---- Properties of the specification ---------------------------------------

/// No task waits for something that is available.
pub proof fn no_lost_wakeup(s: State, t: int)
    requires
        s.wf(),
        0 <= t < s.tasks(),
    ensures
        s.wait[t] matches Wait::Semaphore(i) ==> s.semaphores[i as int] == 0,
        s.wait[t] matches Wait::Mutex(i) ==> s.owners[i as int] is Some,
        s.wait[t] matches Wait::Room(i) ==> s.queues[i as int].len() == QUEUE_CAPACITY,
        s.wait[t] matches Wait::Message(i) ==> s.queues[i as int].len() == 0,
{
    assert(wait_ok(s, t));
}

/// While the holder of a mutex is ready, nothing less urgent than any of its
/// waiters runs, where a waiter counts with what it inherits itself. This says
/// nothing about how long the holder keeps the mutex.
pub proof fn no_priority_inversion(s: State, w: int)
    requires
        s.dispatched(),
        0 <= w < s.tasks(),
        holder(s.wait, s.owners, w) matches Some(o) && s.sched.sleep[o] == 0,
    ensures
        s.base[w] <= s.sched.prio[w] <= s.sched.prio[s.current()],
{
    let o = holder(s.wait, s.owners, w).unwrap();
    assert(wait_ok(s, w));
    assert(s.sched.prio[w] <= s.sched.prio[o]);
    sched::chosen_is_ready_and_highest(s.sched);
}

/// A task that no other task waits for has its assigned priority: a boost ends
/// with its cause.
pub proof fn no_stale_boost(s: State, t: int)
    requires
        s.wf(),
        0 <= t < s.tasks(),
        forall|w: int| 0 <= w < s.tasks() ==> #[trigger] holder(s.wait, s.owners, w) != Some(t),
    ensures
        s.sched.prio[t] == s.base[t],
{
    assert(justified(s, s.sched.prio, t));
    let (w, n) = choose|w: int, n: nat|
        0 <= w < s.sched.prio.len() && #[trigger] chain(s.wait, s.owners, w, n) == Some(t) && s.base[w]
            == s.sched.prio[t];
    if n > 0 {
        let u = chain(s.wait, s.owners, w, (n - 1) as nat).unwrap();
        lemma_chain_in_range(s, w, (n - 1) as nat);
        assert(holder(s.wait, s.owners, u) == Some(t));
    }
}

/// A sleep of `n` ticks ends on exactly the `n`th tick: only ticks shorten it, by one each.
pub proof fn sleep_is_exact(pre: State, event: Event, post: State, t: int)
    requires
        pre.wf(),
        next(pre, event, post),
        0 <= t < pre.tasks(),
        pre.sched.sleep[t] > 0,
    ensures
        post.sched.sleep[t] == if event is Tick { pre.sched.sleep[t] - 1 } else { pre.sched.sleep[t] },
{
    let mid = choose|mid: State| #[trigger] effect(pre, event, mid) && settle(mid, post);
    assert(pre.wait[t] == Wait::Nothing);
    assert forall|k: int| 0 <= k < pre.blocked.len() implies #[trigger] pre.blocked[k] != t by {
        assert(pre.blocked.contains(pre.blocked[k]));
    }
    lemma_expired(pre, MAX_TASKS as int);
}

/// A wait with a limit of `n` ticks ends on exactly the `n`th tick, unless the
/// task gets what it waits for earlier. The two cases differ in `status`. A
/// wait without a limit never times out.
pub proof fn timeout_is_exact(pre: State, event: Event, post: State, t: int)
    requires
        pre.wf(),
        next(pre, event, post),
        0 <= t < pre.tasks(),
        pre.wait[t] != Wait::Nothing,
    ensures
        ({
            let waits_on = post.wait[t] == pre.wait[t];
            let ready = post.wait[t] == Wait::Nothing && post.sched.sleep[t] == 0;
            if event is Tick {
                match pre.limit[t] {
                    None => waits_on && post.limit[t] is None,
                    Some(n) => if n == 1 {
                        ready && post.status[t] == Status::TimedOut
                    } else {
                        waits_on && post.limit[t] == Some((n - 1) as u32)
                    },
                }
            } else {
                ||| waits_on && post.limit[t] == pre.limit[t]
                ||| ready && post.status[t] == Status::Done
            }
        }),
{
    let mid = choose|mid: State| #[trigger] effect(pre, event, mid) && settle(mid, post);
    if event is Tick {
        lemma_expired(pre, MAX_TASKS as int);
    } else {
        assert(pre.sched.sleep[t] == -1);
        assert(t != pre.current());
    }
}

/// A tick moves no units, mutexes or messages: a call that times out has no effect.
pub proof fn timeout_has_no_effect(pre: State, post: State)
    requires
        pre.wf(),
        next(pre, Event::Tick, post),
    ensures
        post.semaphores == pre.semaphores,
        post.owners == pre.owners,
        post.queues == pre.queues,
{
    lemma_expired(pre, MAX_TASKS as int);
}

/// An interrupt handler's event does not disturb the task it interrupts, not
/// even the idle task: it stays ready, keeps its place among the ready tasks,
/// and what its last call returned does not change.
pub proof fn interrupt_is_transparent(pre: State, event: Event, post: State)
    requires
        pre.wf(),
        next(pre, event, post),
        event is Signal || event is Post,
    ensures
        ({
            let c = pre.current();
            &&& post.sched.sleep[c] == 0
            &&& pre.sched.queue.is_prefix_of(post.sched.queue)
            &&& post.wait[c] == Wait::Nothing
            &&& post.status[c] == pre.status[c]
            &&& post.message[c] == pre.message[c]
        }),
{
    let mid = choose|mid: State| #[trigger] effect(pre, event, mid) && settle(mid, post);
    let c = pre.current();
    assert(pre.wait[c] == Wait::Nothing);
    assert forall|k: int| 0 <= k < pre.blocked.len() implies #[trigger] pre.blocked[k] != c by {
        assert(pre.blocked.contains(pre.blocked[k]));
    }
}

/// What `expired` does, task by task.
proof fn lemma_expired(s: State, n: int)
    requires
        s.ok(),
        0 <= n <= MAX_TASKS,
    ensures
        ({
            let r = s.expired(n);
            &&& r == (State {
                sched: sched::State { sleep: r.sched.sleep, queue: r.sched.queue, ..s.sched },
                wait: r.wait,
                blocked: r.blocked,
                limit: r.limit,
                status: r.status,
                ..s
            })
            &&& r.sched.sleep.len() == s.sched.sleep.len()
            &&& r.wait.len() == MAX_TASKS
            &&& r.status.len() == MAX_TASKS
            &&& r.limit.len() == MAX_TASKS
            &&& r.blocked.no_duplicates()
            &&& forall|t: int| 0 <= t < MAX_TASKS ==> (#[trigger] r.blocked.contains(t) <==> r.wait[t] != Wait::Nothing)
            &&& forall|t: int|
                #![trigger r.wait[t]]
                #![trigger r.limit[t]]
                #![trigger r.status[t]]
                #![trigger r.sched.sleep[t]]
                0 <= t < MAX_TASKS ==> if t < n && s.limit[t] == Some(1u32) {
                    &&& r.wait[t] == Wait::Nothing
                    &&& r.limit[t] is None
                    &&& r.status[t] == Status::TimedOut
                    &&& r.sched.sleep[t] == 0
                } else {
                    &&& r.wait[t] == s.wait[t]
                    &&& r.limit[t] == (if t < n && s.limit[t] is Some { Some((s.limit[t].unwrap() - 1) as u32) } else { s.limit[t] })
                    &&& r.status[t] == s.status[t]
                    &&& t < s.tasks() ==> r.sched.sleep[t] == s.sched.sleep[t]
                }
        }),
    decreases n,
{
    if n > 0 {
        lemma_expired(s, n - 1);
        let r = s.expired(n - 1);
        let t = n - 1;
        assert(r.limit[t] == s.limit[t]);
        if s.limit[t] == Some(1u32) {
            assert(s.wait[t] != Wait::Nothing);
            assert(t < s.tasks());
            assert(r.wait[t] == s.wait[t]);
            assert(r.blocked.contains(t));
            sched::lemma_remove(r.blocked, r.blocked.index_of(t));
        }
    }
}

proof fn lemma_chain_in_range(s: State, w: int, n: nat)
    requires
        s.ok(),
        0 <= w < s.tasks(),
    ensures
        chain(s.wait, s.owners, w, n) matches Some(u) ==> 0 <= u < s.tasks(),
    decreases n,
{
    if n > 0 {
        lemma_chain_in_range(s, w, (n - 1) as nat);
        if let Some(u) = chain(s.wait, s.owners, w, (n - 1) as nat) {
            assert(wait_ok(s, u));
        }
    }
}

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
    limit: [Limit; MAX_TASKS],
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
            limit: self.limit@,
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
            k.view().tasks() == 1,
            k.view().blocked.len() == 0,
    {
        let k = Kernel {
            sched: Sched::new(),
            base: [0; MAX_TASKS],
            wait: [Wait::Nothing; MAX_TASKS],
            blocked: [0; MAX_TASKS],
            blocked_len: 0,
            limit: [None; MAX_TASKS],
            message: [0; MAX_TASKS],
            status: [Status::Done; MAX_TASKS],
            semaphores: [0; MAX_SEMAPHORES],
            owners: [None; MAX_MUTEXES],
            queues: [Ring::new(); MAX_QUEUES],
        };
        proof {
            let s = k.view();
            assert(chain(s.wait, s.owners, 0, 0) == Some(0int));
            assert(justified(s, s.sched.prio, 0));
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
            r is None ==> old(self).view().tasks() == MAX_TASKS,
            r matches Some(id) ==> {
                &&& id.wf()
                &&& id.index == old(self).view().tasks()
                &&& final(self).view().tasks() == old(self).view().tasks() + 1
                &&& final(self).view().base[id.index as int] == priority.level
            },
    {
        let ghost pre = self.view();
        proof {
            assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] pre.wait[t] == Wait::Nothing by {
                assert(pre.blocked.contains(t) <==> pre.wait[t] != Wait::Nothing);
            }
        }
        match self.sched.add_task(priority.level) {
            None => None,
            Some(t) => {
                self.base[t] = priority.level;
                proof {
                    let s = self.view();
                    assert(s.blocked =~= pre.blocked);
                    assert(s.queues =~= pre.queues);
                    assert forall|u: int| 0 <= u < MAX_TASKS implies #[trigger] wait_ok(s, u) by {}
                    assert forall|u: int| 0 <= u < s.tasks() implies #[trigger] justified(s, s.sched.prio, u) by {
                        assert(chain(s.wait, s.owners, u, 0) == Some(u));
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
            final(self).view().tasks() == old(self).view().tasks(),
            done <==> i < MAX_SEMAPHORES,
            done ==> final(self).view().semaphores == old(self).view().semaphores.update(i as int, units),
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
            assert forall|t: int| 0 <= t < s.tasks() implies #[trigger] justified(s, s.sched.prio, t) by {
                assert(justified(pre, pre.sched.prio, t));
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
            final(self).view().current() == r.index,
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
        assert forall|t: int| 0 <= t < s.tasks() implies #[trigger] justified(s, s.sched.prio, t) by {
            assert(justified(pre, pre.sched.prio, t));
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
            Event::SemTake(i, limit) => self.sem_take(i, limit),
            Event::SemGive(i) => self.sem_give(i),
            Event::Lock(m, limit) => self.lock(m, limit),
            Event::Unlock(m) => self.unlock(m),
            Event::Send(q, message, limit) => self.send(q, message, limit),
            Event::Receive(q, limit) => self.receive(q, limit),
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
        self.inherit();
        let ghost ready = self.view();
        let t = self.sched.dispatch();
        proof {
            self.lemma_only_dispatched(ready);
            assert(settle(mid, self.view()));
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

    fn finish(&mut self, status: Status)
        requires
            old(self).ok(),
            old(self).view().wait[old(self).view().current()] == Wait::Nothing,
        ensures
            final(self).ok(),
            final(self).view() == old(self).view().finish(status),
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

    /// See `State::wake`. The caller restores `objects_ok` if the object changes.
    fn wake(&mut self, k: usize) -> (t: usize)
        requires
            old(self).ok(),
            k < old(self).view().blocked.len(),
        ensures
            final(self).ok(),
            final(self).view() == old(self).view().wake(k as int),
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
        self.limit[t] = None;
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
                self.limit@ == pre.limit.update(t as int, None),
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
    fn wait_for(&mut self, on: Wait, message: usize, limit: Limit)
        requires
            old(self).ok(),
            old(self).view().sched.wf(),
            old(self).view().current() != IDLE,
            on != Wait::Nothing,
            wait_ok(State { wait: old(self).view().wait.update(old(self).view().current(), on), ..old(self).view() },
                old(self).view().current()),
        ensures
            final(self).ok(),
            wait_for(old(self).view(), on, message, limit, final(self).view()),
    {
        if let Some(0) = limit {
            self.finish(Status::TimedOut);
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
        self.limit[c] = limit;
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
                self.view() == pre.expired(t as int),
            decreases MAX_TASKS - t,
        {
            let ghost s = self.view();
            if let Some(left) = self.limit[t] {
                proof {
                    assert(s.limit[t as int] == Some(left));
                    assert(s.blocked.contains(t as int));
                }
                if left == 1 {
                    let k = self.position_of_blocked(t);
                    self.wake(k);
                    self.set_status(t, Status::TimedOut);
                } else {
                    self.limit[t] = Some(left - 1);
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

    fn sem_take(&mut self, i: usize, limit: Limit)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            sem_take(old(self).view(), i, limit, final(self).view()),
    {
        let ghost pre = self.view();
        if i >= MAX_SEMAPHORES || self.sched.current() == IDLE {
            self.finish(Status::Refused);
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
            self.finish(Status::Done);
        } else {
            self.wait_for(Wait::Semaphore(i), 0, limit);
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
                self.wake(k);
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
            self.finish(Status::Done);
        } else {
            self.finish(Status::Refused);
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

    fn lock(&mut self, m: usize, limit: Limit)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            lock(old(self).view(), m, limit, final(self).view()),
    {
        let c = self.sched.current();
        if m >= MAX_MUTEXES || c == IDLE {
            self.finish(Status::Refused);
            return;
        }
        match self.owners[m] {
            None => {
                self.set_owner(m, Some(c));
                self.finish(Status::Done);
            },
            Some(o) => if o == c {
                self.finish(Status::Refused);
            } else {
                self.wait_for(Wait::Mutex(m), 0, limit);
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
            self.finish(Status::Refused);
            return;
        }
        match self.next_waiter(Wait::Mutex(m)) {
            Some(k) => {
                let t = self.wake(k);
                self.set_owner(m, Some(t));
                self.finish(Status::Done);
                proof {
                    assert(pre.is_next_waiter(Wait::Mutex(m), k as int));
                }
            },
            None => {
                self.set_owner(m, None);
                self.finish(Status::Done);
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
                let t = self.wake(k);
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

    fn send(&mut self, q: usize, message: usize, limit: Limit)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            send(old(self).view(), q, message, limit, final(self).view()),
    {
        if q >= MAX_QUEUES || self.sched.current() == IDLE {
            self.finish(Status::Refused);
        } else if self.post_message(q, message) {
            self.finish(Status::Done);
        } else {
            self.wait_for(Wait::Room(q), message, limit);
        }
    }

    fn receive(&mut self, q: usize, limit: Limit)
        requires
            old(self).wf(),
        ensures
            final(self).ok(),
            receive(old(self).view(), q, limit, final(self).view()),
    {
        let ghost pre = self.view();
        let c = self.sched.current();
        if q >= MAX_QUEUES || c == IDLE {
            self.finish(Status::Refused);
            return;
        }
        let mut ring = self.queues[q];
        proof {
            assert(ring.view() == pre.queues[q as int]);
        }
        if ring.len() == 0 {
            self.wait_for(Wait::Message(q), 0, limit);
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
                let t = self.wake(k);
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
                self.finish(Status::Done);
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
                self.finish(Status::Done);
            },
        }
    }

    // ---- Priority inheritance ----

    /// Set every priority to exactly what `inherited` demands: start from the
    /// assigned ones, then raise holders to their waiters until nothing changes.
    fn inherit(&mut self)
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
            assert forall|u: int| 0 <= u < n implies #[trigger] justified(pre, s.sched.prio, u) by {
                assert(chain(pre.wait, pre.owners, u, 0) == Some(u));
            }
        }
        let mut changed = true;
        while changed
            invariant
                n == pre.tasks() <= MAX_TASKS,
                pre.ok(),
                self.boosting(pre),
                forall|u: int| 0 <= u < n ==> pre.base[u] <= #[trigger] self.view().sched.prio[u],
                forall|u: int| 0 <= u < n ==> #[trigger] justified(pre, self.view().sched.prio, u),
                !changed ==> forall|w: int|
                    0 <= w < n ==> (#[trigger] holder(pre.wait, pre.owners, w) matches Some(o) ==> self.view().sched.prio[w]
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
                    forall|u: int| 0 <= u < n ==> #[trigger] justified(pre, self.view().sched.prio, u),
                    headroom(self.view().sched.prio, n as int) >= 0,
                    if changed {
                        headroom(self.view().sched.prio, n as int) < start
                    } else {
                        headroom(self.view().sched.prio, n as int) == start
                    },
                    !changed ==> forall|x: int|
                        0 <= x < w ==> (#[trigger] holder(pre.wait, pre.owners, x) matches Some(o) ==> self.view().sched.prio[x]
                            <= self.view().sched.prio[o]),
                decreases n - w,
            {
                if let Wait::Mutex(m) = self.wait[w] {
                    proof {
                        assert(wait_ok(pre, w as int));
                    }
                    if let Some(o) = self.owners[m] {
                        proof {
                            assert(holder(pre.wait, pre.owners, w as int) == Some(o as int));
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
                                assert(justified(pre, prio, w as int));
                                let (x, k) = choose|x: int, k: nat|
                                    0 <= x < prio.len() && #[trigger] chain(pre.wait, pre.owners, x, k) == Some(w as int)
                                        && pre.base[x] == prio[w as int];
                                assert(chain(pre.wait, pre.owners, x, k + 1) == Some(o as int));
                                assert forall|u: int| 0 <= u < n implies #[trigger] justified(pre, now, u) by {
                                    assert(justified(pre, prio, u));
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
            assert forall|u: int| 0 <= u < n implies #[trigger] justified(s, s.sched.prio, u) by {
                assert(justified(pre, s.sched.prio, u));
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
