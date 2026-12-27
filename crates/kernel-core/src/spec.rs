//! What the kernel must do. This file is trusted: the proofs show that
//! `Kernel::step` follows it, and only a reader can tell whether it is right.
//!
//! `State` is the abstract kernel state. `next` is the transition relation
//! that `Kernel::step` is proven to refine: `effect` says what an event does,
//! then priorities are inherited and the best ready task is dispatched. The
//! scheduler's part of the state and its operations are in `sched::State`.
//!
//! Tasks that block wait in one list, in the order in which they blocked. An
//! object is handed to its waiter with the highest priority, the one that has
//! waited longest if there are several.
#[cfg(verus_keep_ghost)]
use crate::ring::QUEUE_CAPACITY;
#[cfg(verus_keep_ghost)]
use crate::sched::{is_first_highest, IDLE};
#[cfg(verus_keep_ghost)]
use crate::types::{MAX_TASKS, NUM_PRIORITIES};
use crate::sched;
use vstd::prelude::*;

verus! {

pub const MAX_SEMAPHORES: usize = 8;

pub const MAX_MUTEXES: usize = 8;

pub const MAX_QUEUES: usize = 4;

/// How many ticks a call may wait. The first tick may come at any moment.
/// Zero means not to wait at all, and `None` to wait for as long as it takes.
pub type Timeout = Option<u32>;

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
    SemTake(usize, Timeout),
    /// Give a unit to a semaphore.
    SemGive(usize),
    /// Acquire a mutex; block while another task holds it.
    Lock(usize, Timeout),
    /// Release a mutex held by the caller.
    Unlock(usize),
    /// Append a message to a queue; block while it is full.
    Send(usize, usize, Timeout),
    /// Take the oldest message from a queue; block while it is empty.
    Receive(usize, Timeout),
    /// The running task ends, or is stopped because of a fault. Mutexes that it
    /// holds stay locked. Refused for the idle task.
    Stop,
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
    /// The task has stopped.
    Stopped,
}

/// Outcome of a task's last system call on an object.
#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub enum Status {
    Done,
    /// No such object, called from the idle task, semaphore overflow, a mutex
    /// that the caller already holds, or an unlock by a task that does not.
    Refused,
    /// The timeout passed first. The call had no effect.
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
    pub timeout: Seq<Timeout>,
    /// The message a task is sending, or has received.
    pub message: Seq<usize>,
    pub status: Seq<Status>,
    pub semaphores: Seq<u32>,
    pub owners: Seq<Option<usize>>,
    pub queues: Seq<Seq<usize>>,
}

// ---- Priority inheritance --------------------------------------------------

/// The task that holds the mutex that `t` waits for.
pub open spec fn blocking_owner(wait: Seq<Wait>, owners: Seq<Option<usize>>, t: int) -> Option<int> {
    match wait[t] {
        Wait::Mutex(m) => match owners[m as int] {
            Some(o) => Some(o as int),
            None => None,
        },
        _ => None,
    }
}

/// The task reached from `t` after `n` steps from waiter to blocking owner.
pub open spec fn nth_blocking_owner(wait: Seq<Wait>, owners: Seq<Option<usize>>, t: int, n: nat) -> Option<int>
    decreases n,
{
    if n == 0 {
        Some(t)
    } else {
        match nth_blocking_owner(wait, owners, t, (n - 1) as nat) {
            Some(u) => blocking_owner(wait, owners, u),
            None => None,
        }
    }
}

/// `t` has the assigned priority of some task that is `t` or waits for it,
/// directly or through a chain of mutexes.
pub open spec fn priority_has_source(s: State, prio: Seq<int>, t: int) -> bool {
    exists|w: int, n: nat|
        0 <= w < prio.len() && #[trigger] nth_blocking_owner(s.wait, s.owners, w, n) == Some(t) && s.base[w] == prio[t]
}

/// A task runs at the highest assigned priority among itself and all tasks
/// that wait for it, directly or through a chain of mutexes: no less (first
/// two conditions) and no more (third).
pub open spec fn inherited(s: State, prio: Seq<int>) -> bool {
    &&& forall|t: int| 0 <= t < prio.len() ==> s.base[t] <= #[trigger] prio[t]
    &&& forall|w: int|
        0 <= w < prio.len() ==> (#[trigger] blocking_owner(s.wait, s.owners, w) matches Some(o) ==> prio[w] <= prio[o])
    &&& forall|t: int| 0 <= t < prio.len() ==> #[trigger] priority_has_source(s, prio, t)
}

// ---- Invariant -------------------------------------------------------------

/// `t` waits only for something it cannot have now. This rules out lost wakeups.
pub open spec fn wait_ok(s: State, t: int) -> bool {
    match s.wait[t] {
        Wait::Nothing => true,
        Wait::Stopped => s.timeout[t] is None,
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
        &&& self.timeout.len() == MAX_TASKS
        &&& self.base[IDLE as int] == 0
        &&& forall|t: int| 0 < t < self.tasks() ==> 0 < #[trigger] self.base[t] < NUM_PRIORITIES
        // A task waits for an object iff the scheduler has it blocked and it is in the list.
        &&& forall|t: int| 0 <= t < self.tasks() ==> (self.sched.sleep[t] == -1 <==> #[trigger] self.wait[t] != Wait::Nothing)
        &&& forall|t: int| self.tasks() <= t < MAX_TASKS ==> #[trigger] self.wait[t] == Wait::Nothing
        // What a task waits for is handed to it later, so its call is not refused.
        &&& forall|t: int| 0 <= t < MAX_TASKS && #[trigger] self.wait[t] != Wait::Nothing ==> self.status[t] == Status::Done
        // Only a blocked task has a timeout, and it has not passed.
        &&& forall|t: int| 0 <= t < MAX_TASKS ==> (#[trigger] self.timeout[t] matches Some(n) ==> n > 0 && self.wait[t] != Wait::Nothing)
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

    pub open spec fn set_current_status(self, status: Status) -> State {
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
    pub open spec fn block(self, on: Wait, message: usize, timeout: Timeout) -> State {
        let c = self.current();
        State {
            sched: self.sched.suspended(-1),
            wait: self.wait.update(c, on),
            blocked: self.blocked.push(c),
            message: self.message.update(c, message),
            status: self.status.update(c, Status::Done),
            timeout: self.timeout.update(c, timeout),
            ..self
        }
    }

    /// The `k`th blocked task becomes ready.
    pub open spec fn wake_blocked_at(self, k: int) -> State {
        let t = self.blocked[k];
        State {
            sched: self.sched.unblocked(t),
            wait: self.wait.update(t, Wait::Nothing),
            blocked: self.blocked.remove(k),
            timeout: self.timeout.update(t, None),
            ..self
        }
    }

    /// Count the timeouts of the tasks below `n` down by one tick. Those whose
    /// timeout passes become ready, in index order.
    pub open spec fn count_down_timeouts(self, n: int) -> State
        decreases n,
    {
        if n <= 0 {
            self
        } else {
            let s = self.count_down_timeouts(n - 1);
            let t = n - 1;
            match s.timeout[t] {
                None => s,
                Some(left) => if left == 1 {
                    s.wake_blocked_at(s.blocked.index_of(t)).set_status(t, Status::TimedOut)
                } else {
                    State { timeout: s.timeout.update(t, Some((left - 1) as u32)), ..s }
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
pub open spec fn wait_for(pre: State, on: Wait, message: usize, timeout: Timeout, post: State) -> bool {
    post == if timeout == Some(0u32) {
        pre.set_current_status(Status::TimedOut)
    } else {
        pre.block(on, message, timeout)
    }
}

/// Timed-out tasks become ready first, then those whose sleep ends, and the
/// running task goes behind them all.
pub open spec fn tick(pre: State, post: State) -> bool {
    let s = pre.count_down_timeouts(MAX_TASKS as int);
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
        exists|k: int| #[trigger] pre.is_next_waiter(Wait::Semaphore(i), k) && post == pre.wake_blocked_at(k)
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
            pre.is_next_waiter(Wait::Message(q), k) && post == pre.wake_blocked_at(k).set_message(pre.blocked[k], message)
    } else {
        post == pre.set_queue(q as int, pre.queues[q as int].push(message))
    }
}

pub open spec fn sem_take(pre: State, i: usize, timeout: Timeout, post: State) -> bool {
    if i >= MAX_SEMAPHORES || pre.current() == IDLE {
        post == pre.set_current_status(Status::Refused)
    } else if pre.semaphores[i as int] > 0 {
        post == (State {
            semaphores: pre.semaphores.update(i as int, (pre.semaphores[i as int] - 1) as u32),
            ..pre
        }).set_current_status(Status::Done)
    } else {
        wait_for(pre, Wait::Semaphore(i), 0, timeout, post)
    }
}

pub open spec fn sem_give(pre: State, i: usize, post: State) -> bool {
    if pre.current() == IDLE || !accepts(pre, Event::Signal(i)) {
        post == pre.set_current_status(Status::Refused)
    } else {
        exists|mid: State| #[trigger] signal(pre, i, mid) && post == mid.set_current_status(Status::Done)
    }
}

pub open spec fn lock(pre: State, m: usize, timeout: Timeout, post: State) -> bool {
    let c = pre.current();
    if m >= MAX_MUTEXES || c == IDLE || pre.owners[m as int] == Some(c as usize) {
        post == pre.set_current_status(Status::Refused)
    } else if pre.owners[m as int] is None {
        post == pre.set_owner(m as int, Some(c as usize)).set_current_status(Status::Done)
    } else {
        wait_for(pre, Wait::Mutex(m), 0, timeout, post)
    }
}

/// A released mutex goes straight to a waiter if there is one.
pub open spec fn unlock(pre: State, m: usize, post: State) -> bool {
    if m >= MAX_MUTEXES || pre.owners[m as int] != Some(pre.current() as usize) {
        post == pre.set_current_status(Status::Refused)
    } else if pre.has_waiter(Wait::Mutex(m)) {
        exists|k: int| #[trigger]
            pre.is_next_waiter(Wait::Mutex(m), k) && post == pre.wake_blocked_at(k).set_owner(
                m as int,
                Some(pre.blocked[k] as usize),
            ).set_current_status(Status::Done)
    } else {
        post == pre.set_owner(m as int, None).set_current_status(Status::Done)
    }
}

pub open spec fn send(pre: State, q: usize, message: usize, timeout: Timeout, post: State) -> bool {
    if q >= MAX_QUEUES || pre.current() == IDLE {
        post == pre.set_current_status(Status::Refused)
    } else if pre.queues[q as int].len() < QUEUE_CAPACITY {
        exists|mid: State| #[trigger] post_message(pre, q, message, mid) && post == mid.set_current_status(Status::Done)
    } else {
        wait_for(pre, Wait::Room(q), message, timeout, post)
    }
}

/// Taking a message from a full queue lets a waiting sender append its own.
pub open spec fn receive(pre: State, q: usize, timeout: Timeout, post: State) -> bool {
    if q >= MAX_QUEUES || pre.current() == IDLE {
        post == pre.set_current_status(Status::Refused)
    } else if pre.queues[q as int].len() == 0 {
        wait_for(pre, Wait::Message(q), 0, timeout, post)
    } else {
        let messages = pre.queues[q as int];
        let rest = messages.subrange(1, messages.len() as int);
        if pre.has_waiter(Wait::Room(q)) {
            exists|k: int| #[trigger]
                pre.is_next_waiter(Wait::Room(q), k) && post == pre.wake_blocked_at(k).set_queue(
                    q as int,
                    rest.push(pre.message[pre.blocked[k]]),
                ).set_message(pre.current(), messages[0]).set_current_status(Status::Done)
        } else {
            post == pre.set_queue(q as int, rest).set_message(pre.current(), messages[0]).set_current_status(Status::Done)
        }
    }
}

pub open spec fn stop(pre: State, post: State) -> bool {
    post == if pre.current() == IDLE {
        pre.set_current_status(Status::Refused)
    } else {
        pre.block(Wait::Stopped, 0, None)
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
        Event::SemTake(i, timeout) => sem_take(pre, i, timeout, post),
        Event::SemGive(i) => sem_give(pre, i, post),
        Event::Lock(m, timeout) => lock(pre, m, timeout, post),
        Event::Unlock(m) => unlock(pre, m, post),
        Event::Send(q, message, timeout) => send(pre, q, message, timeout, post),
        Event::Receive(q, timeout) => receive(pre, q, timeout, post),
        Event::Stop => stop(pre, post),
        Event::Signal(i) => signal(pre, i, post),
        Event::Post(q, message) => post_message(pre, q, message, post),
    }
}

/// Between `mid` and `post`, only priorities and the running task change:
/// to exactly what inheritance and the scheduler demand.
pub open spec fn reschedule(mid: State, post: State) -> bool {
    &&& post == (State {
        sched: sched::State { prio: post.sched.prio, current: post.sched.current, ..mid.sched },
        ..mid
    })
    &&& post.sched.prio.len() == mid.sched.prio.len()
    &&& inherited(post, post.sched.prio)
    &&& is_first_highest(post.sched.queue, post.sched.prio, post.sched.current)
}

pub open spec fn next(pre: State, event: Event, post: State) -> bool {
    exists|mid: State| #[trigger] effect(pre, event, mid) && reschedule(mid, post)
}

// ---- Before the first task runs ---------------------------------------------

impl State {
    /// Only the idle task, no units and messages, and all mutexes free.
    pub open spec fn initial() -> State {
        State {
            sched: sched::State { prio: seq![0int], sleep: seq![0int], queue: seq![0int], current: IDLE as int },
            base: Seq::new(MAX_TASKS as nat, |t: int| 0usize),
            wait: Seq::new(MAX_TASKS as nat, |t: int| Wait::Nothing),
            blocked: Seq::empty(),
            timeout: Seq::new(MAX_TASKS as nat, |t: int| None),
            message: Seq::new(MAX_TASKS as nat, |t: int| 0usize),
            status: Seq::new(MAX_TASKS as nat, |t: int| Status::Done),
            semaphores: Seq::new(MAX_SEMAPHORES as nat, |i: int| 0u32),
            owners: Seq::new(MAX_MUTEXES as nat, |m: int| None),
            queues: Seq::new(MAX_QUEUES as nat, |q: int| Seq::empty()),
        }
    }

    pub open spec fn with_task(self, level: usize) -> State {
        State {
            sched: sched::State {
                prio: self.sched.prio.push(level as int),
                sleep: self.sched.sleep.push(0),
                queue: self.sched.queue.push(self.tasks()),
                ..self.sched
            },
            base: self.base.update(self.tasks(), level),
            ..self
        }
    }
}

} // verus!
