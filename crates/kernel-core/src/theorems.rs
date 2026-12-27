//! What follows from the specification: theorems about `spec::next`, proven
//! without looking at the implementation. The statements are trusted to say
//! what their comments claim; the proofs are checked.
//!
//! First come theorems about one state or one step, then those about whole
//! executions.
use crate::ring::QUEUE_CAPACITY;
use crate::sched::{self, is_first_highest, IDLE};
use crate::spec::*;
use crate::types::MAX_TASKS;
use vstd::prelude::*;

verus! {

// ---- One state or one step --------------------------------------------------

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
        blocking_owner(s.wait, s.owners, w) matches Some(o) && s.sched.sleep[o] == 0,
    ensures
        s.base[w] <= s.sched.prio[w] <= s.sched.prio[s.current()],
{
    let o = blocking_owner(s.wait, s.owners, w).unwrap();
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
        forall|w: int| 0 <= w < s.tasks() ==> #[trigger] blocking_owner(s.wait, s.owners, w) != Some(t),
    ensures
        s.sched.prio[t] == s.base[t],
{
    assert(priority_has_source(s, s.sched.prio, t));
    let (w, n) = choose|w: int, n: nat|
        0 <= w < s.sched.prio.len() && #[trigger] nth_blocking_owner(s.wait, s.owners, w, n) == Some(t) && s.base[w]
            == s.sched.prio[t];
    if n > 0 {
        let u = nth_blocking_owner(s.wait, s.owners, w, (n - 1) as nat).unwrap();
        lemma_chain_in_range(s, w, (n - 1) as nat);
        assert(blocking_owner(s.wait, s.owners, u) == Some(t));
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
    let mid = choose|mid: State| #[trigger] effect(pre, event, mid) && reschedule(mid, post);
    assert(pre.wait[t] == Wait::Nothing);
    assert forall|k: int| 0 <= k < pre.blocked.len() implies #[trigger] pre.blocked[k] != t by {
        assert(pre.blocked.contains(pre.blocked[k]));
    }
    lemma_expired(pre, MAX_TASKS as int);
}

/// The event can provide what a task waits for.
pub open spec fn supplies(event: Event, on: Wait) -> bool {
    match on {
        Wait::Nothing | Wait::Stopped => false,
        Wait::Semaphore(i) => event == Event::SemGive(i) || event == Event::Signal(i),
        Wait::Mutex(m) => event == Event::Unlock(m),
        Wait::Room(q) => event matches Event::Receive(p, _) && p == q,
        Wait::Message(q) => (event matches Event::Send(p, _, _) && p == q) || (event matches Event::Post(p, _) && p == q),
    }
}

/// A wait with a timeout of `n` ticks ends on exactly the `n`th tick, unless the
/// task gets what it waits for earlier. The two cases differ in `status`. A
/// wait without a timeout never times out.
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
                match pre.timeout[t] {
                    None => waits_on && post.timeout[t] is None,
                    Some(n) => if n == 1 {
                        ready && post.status[t] == Status::TimedOut
                    } else {
                        waits_on && post.timeout[t] == Some((n - 1) as u32)
                    },
                }
            } else {
                ||| waits_on && post.timeout[t] == pre.timeout[t]
                ||| ready && post.status[t] == Status::Done && supplies(event, pre.wait[t])
            }
        }),
{
    let mid = choose|mid: State| #[trigger] effect(pre, event, mid) && reschedule(mid, post);
    if event is Tick {
        lemma_expired(pre, MAX_TASKS as int);
    } else {
        assert(pre.sched.sleep[t] == -1);
        assert(t != pre.current());
    }
}

/// A tick moves no units, mutexes or messages: a call that times out after
/// waiting has no effect. See `failed_call_has_no_effect` for one that does not wait.
pub proof fn timeout_has_no_effect(pre: State, post: State)
    requires
        pre.wf(),
        next(pre, Event::Tick, post),
    ensures
        post.semaphores == pre.semaphores,
        post.owners == pre.owners,
        post.queues == pre.queues,
        post.message == pre.message,
{
    lemma_expired(pre, MAX_TASKS as int);
}

/// A call that returns at once without success, because it was refused or had
/// a timeout of zero, changes only the caller's status.
pub proof fn failed_call_has_no_effect(pre: State, event: Event, post: State)
    requires
        pre.wf(),
        next(pre, event, post),
        !(event is Tick || event is Yield || event is Sleep || event is Signal || event is Post || event is Stop),
        post.wait[pre.current()] == Wait::Nothing,
        post.status[pre.current()] != Status::Done,
    ensures
        post == (State { status: post.status, sched: post.sched, ..pre }),
        post.status == pre.status.update(pre.current(), post.status[pre.current()]),
        post.sched.queue == pre.sched.queue,
        post.sched.sleep == pre.sched.sleep,
{
}

/// A lock call that returns with success has given the mutex to the caller.
pub proof fn lock_success_means_ownership(pre: State, m: usize, timeout: Timeout, post: State)
    requires
        pre.dispatched(),
        next(pre, Event::Lock(m, timeout), post),
        post.wait[pre.current()] == Wait::Nothing,
    ensures
        post.status[pre.current()] == Status::Done ==> m < MAX_MUTEXES && post.owners[m as int] == Some(pre.current() as usize),
        post.status[pre.current()] != Status::Done ==> post.owners == pre.owners,
{
}

/// So has one that succeeds after waiting, and one that times out has not.
pub proof fn lock_success_after_wait_means_ownership(pre: State, event: Event, post: State, t: int, m: usize)
    requires
        pre.wf(),
        next(pre, event, post),
        0 <= t < pre.tasks(),
        pre.wait[t] == Wait::Mutex(m),
        post.wait[t] == Wait::Nothing,
    ensures
        post.status[t] == if event is Tick { Status::TimedOut } else { Status::Done },
        post.status[t] == Status::Done <==> post.owners[m as int] == Some(t as usize),
{
    timeout_is_exact(pre, event, post, t);
    assert(wait_ok(pre, t));
    if event is Tick {
        lemma_expired(pre, MAX_TASKS as int);
    } else {
        let mid = choose|mid: State| #[trigger] effect(pre, event, mid) && reschedule(mid, post);
        assert(event == Event::Unlock(m));
        assert(pre.sched.sleep[t] == -1);
        assert(t != pre.current());
    }
}

/// Only its owner's unlock takes a mutex away. With the two lemmas above, no
/// two tasks hold a mutex at a time.
pub proof fn owner_keeps_mutex(pre: State, event: Event, post: State, m: int, t: usize)
    requires
        pre.dispatched(),
        next(pre, event, post),
        0 <= m < MAX_MUTEXES,
        pre.owners[m] == Some(t),
        !(event == Event::Unlock(m as usize) && pre.current() == t),
    ensures
        post.owners[m] == Some(t),
{
    if event is Tick {
        lemma_expired(pre, MAX_TASKS as int);
    }
}

/// The outcome of a call does not change until the task runs again.
pub proof fn result_is_stable(pre: State, event: Event, post: State, t: int)
    requires
        pre.wf(),
        next(pre, event, post),
        0 <= t < pre.tasks(),
        pre.wait[t] == Wait::Nothing,
        t != pre.current(),
    ensures
        post.wait[t] == Wait::Nothing,
        post.status[t] == pre.status[t],
        post.message[t] == pre.message[t],
{
    let mid = choose|mid: State| #[trigger] effect(pre, event, mid) && reschedule(mid, post);
    assert forall|k: int| 0 <= k < pre.blocked.len() implies #[trigger] pre.blocked[k] != t by {
        assert(pre.blocked.contains(pre.blocked[k]));
    }
    if event is Tick {
        lemma_expired(pre, MAX_TASKS as int);
    }
}

/// A task that has stopped never runs again.
pub proof fn stopped_for_good(pre: State, event: Event, post: State, t: int)
    requires
        pre.wf(),
        next(pre, event, post),
        0 <= t < pre.tasks(),
        pre.wait[t] == Wait::Stopped,
    ensures
        post.wait[t] == Wait::Stopped,
        post.wf() ==> post.sched.sleep[t] == -1,
{
    assert(wait_ok(pre, t));
    timeout_is_exact(pre, event, post, t);
}

/// When a task stops, nothing else changes: no object, and no other task's wait,
/// sleep or result.
pub proof fn stop_is_contained(pre: State, post: State)
    requires
        pre.wf(),
        next(pre, Event::Stop, post),
        pre.current() != IDLE,
    ensures
        post.wait == pre.wait.update(pre.current(), Wait::Stopped),
        post.semaphores == pre.semaphores,
        post.owners == pre.owners,
        post.queues == pre.queues,
        forall|t: int|
            0 <= t < pre.tasks() && t != pre.current() ==> {
                &&& #[trigger] post.sched.sleep[t] == pre.sched.sleep[t]
                &&& post.status[t] == pre.status[t]
                &&& post.message[t] == pre.message[t]
                &&& post.timeout[t] == pre.timeout[t]
            },
{
}

// ---- Accounting -------------------------------------------------------------

/// The task that is served next among those waiting for `on`.
pub open spec fn next_in_line(s: State, on: Wait) -> int {
    s.blocked[choose|k: int| s.is_next_waiter(on, k)]
}

/// The messages that enter queue `q`, if only to leave it at once. A sender
/// that waits for room has its message accepted when it stops waiting.
pub open spec fn accepted(pre: State, event: Event, q: int) -> Seq<usize> {
    let room = pre.queues[q].len() < QUEUE_CAPACITY;
    match event {
        Event::Send(p, message, _) if p == q && room && pre.current() != IDLE => seq![message],
        Event::Post(p, message) if p == q && room => seq![message],
        Event::Receive(p, _) if p == q && pre.current() != IDLE && pre.has_waiter(Wait::Room(p)) => seq![
            pre.message[next_in_line(pre, Wait::Room(p))],
        ],
        _ => Seq::empty(),
    }
}

/// The task that gets a message from queue `q` in this step.
pub open spec fn receiver(pre: State, event: Event, q: int) -> Option<int> {
    let waiting = pre.has_waiter(Wait::Message(q as usize));
    match event {
        Event::Receive(p, _) if p == q && pre.current() != IDLE && pre.queues[q].len() > 0 => Some(pre.current()),
        Event::Send(p, _, _) if p == q && pre.current() != IDLE && waiting => Some(next_in_line(pre, Wait::Message(p))),
        Event::Post(p, _) if p == q && waiting => Some(next_in_line(pre, Wait::Message(p))),
        _ => None,
    }
}

/// Messages leave a queue in the order in which they entered it, and none is
/// lost, duplicated or made up.
pub proof fn messages_are_conserved(pre: State, event: Event, post: State, q: int)
    requires
        pre.dispatched(),
        next(pre, event, post),
        0 <= q < MAX_QUEUES,
    ensures
        pre.queues[q] + accepted(pre, event, q) =~= (match receiver(pre, event, q) {
            Some(t) => seq![post.message[t]],
            None => Seq::empty(),
        }) + post.queues[q],
{
    let mid = choose|mid: State| #[trigger] effect(pre, event, mid) && reschedule(mid, post);
    if event is Tick {
        lemma_expired(pre, MAX_TASKS as int);
    }
    assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] wait_ok(pre, t) by {}
    lemma_waiters_unique(pre, Wait::Room(q as usize));
    lemma_waiters_unique(pre, Wait::Message(q as usize));
    let old = pre.queues[q];
    match event {
        Event::Receive(p, _) if p == q => {
            let on = Wait::Room(p);
            if pre.has_waiter(on) {
                let t = choose|t: int| 0 <= t < MAX_TASKS && #[trigger] pre.wait[t] == on;
                assert(wait_ok(pre, t));
            }
            if pre.current() != IDLE && old.len() > 0 {
                assert(old =~= seq![old[0]] + old.subrange(1, old.len() as int));
                assert(post.message[pre.current()] == old[0]);
            }
        },
        Event::Send(p, message, _) if p == q => lemma_message_delivered(pre, p, message, event, mid),
        Event::Post(p, message) if p == q => lemma_message_delivered(pre, p, message, event, mid),
        _ => {},
    }
}

proof fn lemma_message_delivered(pre: State, q: usize, message: usize, event: Event, mid: State)
    requires
        pre.dispatched(),
        q < MAX_QUEUES,
        event is Send || event is Post,
        event matches Event::Send(p, m, _) ==> p == q && m == message,
        event matches Event::Post(p, m) ==> p == q && m == message,
        effect(pre, event, mid),
    ensures
        receiver(pre, event, q as int) matches Some(t) ==> {
            &&& mid.message[t] == message
            &&& mid.queues[q as int].len() == 0
            &&& accepted(pre, event, q as int) == seq![message]
            &&& pre.queues[q as int].len() == 0
        },
{
    let on = Wait::Message(q);
    lemma_waiters_unique(pre, on);
    if pre.has_waiter(on) {
        let t = choose|t: int| 0 <= t < MAX_TASKS && #[trigger] pre.wait[t] == on;
        assert(wait_ok(pre, t));
        if receiver(pre, event, q as int) is Some {
            let k = choose|k: int| #[trigger] pre.is_next_waiter(on, k);
            assert(0 <= pre.blocked[k] < MAX_TASKS);
            assert(next_in_line(pre, on) == pre.blocked[k]);
        }
    }
}

/// Units given to semaphore `i`, if only to pass to a waiter at once.
pub open spec fn given(pre: State, event: Event, i: int) -> int {
    let fits = pre.semaphores[i] < u32::MAX;
    match event {
        Event::SemGive(j) if j == i && fits && pre.current() != IDLE => 1,
        Event::Signal(j) if j == i && fits => 1,
        _ => 0,
    }
}

/// The task that gets a unit from semaphore `i` in this step.
pub open spec fn taker(pre: State, event: Event, i: int) -> Option<int> {
    match event {
        Event::SemTake(j, _) if j == i && pre.current() != IDLE && pre.semaphores[i] > 0 => Some(pre.current()),
        _ => if given(pre, event, i) == 1 && pre.has_waiter(Wait::Semaphore(i as usize)) {
            Some(next_in_line(pre, Wait::Semaphore(i as usize)))
        } else {
            None
        },
    }
}

/// No unit of a semaphore is lost or made up, and whoever gets one learns it.
pub proof fn units_are_conserved(pre: State, event: Event, post: State, i: int)
    requires
        pre.dispatched(),
        next(pre, event, post),
        0 <= i < MAX_SEMAPHORES,
    ensures
        pre.semaphores[i] + given(pre, event, i) == post.semaphores[i] + if taker(pre, event, i) is Some { 1int } else { 0 },
        taker(pre, event, i) matches Some(t) ==> post.wait[t] == Wait::Nothing && post.status[t] == Status::Done,
{
    let mid = choose|mid: State| #[trigger] effect(pre, event, mid) && reschedule(mid, post);
    if event is Tick {
        lemma_expired(pre, MAX_TASKS as int);
    }
    lemma_waiters_unique(pre, Wait::Semaphore(i as usize));
}

// ---- Round-robin ------------------------------------------------------------

/// `u` comes before `t` in the ready queue.
pub open spec fn ahead(s: State, u: int, t: int) -> bool {
    exists|i: int, j: int| 0 <= i < j < s.sched.queue.len() && #[trigger] s.sched.queue[i] == u && #[trigger] s.sched.queue[j] == t
}

/// No task gets ahead of one that is ready and waits for its turn. After a tick
/// or a yield, the task that was running is behind it. Since the first task of
/// the highest priority runs, tasks of equal priority take turns.
pub proof fn no_overtaking(pre: State, event: Event, post: State, t: int)
    requires
        pre.dispatched(),
        next(pre, event, post),
        post.dispatched(),
        0 <= t < pre.tasks(),
        pre.sched.sleep[t] == 0,
        t != pre.current(),
    ensures
        post.sched.sleep[t] == 0,
        forall|u: int| #[trigger] ahead(post, u, t) ==> ahead(pre, u, t),
        event is Tick || event is Yield ==> ahead(post, pre.current(), t) == false && ahead(post, t, pre.current()),
{
    let c = pre.current();
    let (a, b) = (pre.sched.queue, post.sched.queue);
    assert(a.contains(c));
    assert(a.contains(t));
    let kc = a.index_of(c);
    let kt = a.index_of(t);
    let rest = lemma_queue_step(pre, event, post);
    let now = if rest == a || kt < kc { kt } else { kt - 1 };
    assert(rest[now] == t);
    assert(b[now] == t);
    assert forall|u: int| #[trigger] ahead(post, u, t) implies ahead(pre, u, t) by {
        let (i, j) = choose|i: int, j: int| 0 <= i < j < b.len() && #[trigger] b[i] == u && #[trigger] b[j] == t;
        assert(j == now);
        assert(b[i] == rest[i]);
        let k = if rest == a || i < kc { i } else { i + 1 };
        assert(a[k] == u);
        assert(a[kt] == t);
    }
    if event is Tick || event is Yield {
        let last = b.len() - 1;
        assert(b[last] == c && b[now] == t);
        assert(ahead(post, t, c));
        assert(!ahead(post, c, t));
    }
}

/// The ready queue keeps its order: the running task may leave its place, and
/// others are added at the back.
proof fn lemma_queue_step(pre: State, event: Event, post: State) -> (rest: Seq<int>)
    requires
        pre.dispatched(),
        next(pre, event, post),
    ensures
        rest == pre.sched.queue || rest == pre.sched.without_current(),
        rest.is_prefix_of(post.sched.queue),
        forall|t: int| 0 <= t < pre.tasks() && t != pre.current() && pre.sched.sleep[t] == 0 ==> #[trigger] post.sched.sleep[t] == 0,
        event is Tick || event is Yield ==> {
            &&& rest == pre.sched.without_current()
            &&& post.sched.queue.len() > rest.len()
            &&& post.sched.queue.last() == pre.current()
        },
{
    let mid = choose|mid: State| #[trigger] effect(pre, event, mid) && reschedule(mid, post);
    let c = pre.current();
    let (a, b) = (pre.sched.queue, post.sched.queue);
    let without = pre.sched.without_current();
    assert(a.contains(c));
    if event is Tick {
        let s = pre.count_down_timeouts(MAX_TASKS as int);
        lemma_expired(pre, MAX_TASKS as int);
        let kc = a.index_of(c);
        assert(s.sched.queue[kc] == c);
        assert(s.sched.queue.no_duplicates());
        assert(s.sched.queue.index_of(c) == kc);
        assert(without.is_prefix_of(s.sched.without_current()));
        without
    } else if event is Yield || event is Sleep {
        without
    } else if post.wait[c] != Wait::Nothing {
        without
    } else {
        a
    }
}

// ---- The specification leaves nothing open ----------------------------------

pub proof fn lemma_next_waiter_unique(s: State, on: Wait, j: int, k: int)
    requires
        s.is_next_waiter(on, j),
        s.is_next_waiter(on, k),
    ensures
        j == k,
{
    assert(s.wait[s.blocked[j]] == on);
    assert(s.wait[s.blocked[k]] == on);
}

proof fn lemma_chain_bounds(s: State, prio: Seq<int>, w: int, n: nat)
    requires
        s.ok(),
        prio.len() == s.tasks(),
        inherited(s, prio),
        0 <= w < s.tasks(),
    ensures
        nth_blocking_owner(s.wait, s.owners, w, n) matches Some(t) ==> 0 <= t < s.tasks() && s.base[w] <= prio[t],
    decreases n,
{
    lemma_chain_in_range(s, w, n);
    if n > 0 {
        lemma_chain_bounds(s, prio, w, (n - 1) as nat);
        lemma_chain_in_range(s, w, (n - 1) as nat);
        if let Some(u) = nth_blocking_owner(s.wait, s.owners, w, (n - 1) as nat) {
            assert(prio[u] <= prio[nth_blocking_owner(s.wait, s.owners, w, n).unwrap_or(u)] || blocking_owner(s.wait, s.owners, u) is None);
        }
    }
}

proof fn lemma_inherited_unique(a: State, b: State)
    requires
        a.wf(),
        b.wf(),
        a.wait == b.wait,
        a.owners == b.owners,
        a.base == b.base,
        a.tasks() == b.tasks(),
    ensures
        a.sched.prio == b.sched.prio,
{
    assert forall|t: int| 0 <= t < a.tasks() implies a.sched.prio[t] == b.sched.prio[t] by {
        assert(priority_has_source(a, a.sched.prio, t));
        assert(priority_has_source(b, b.sched.prio, t));
        let (w, n) = choose|w: int, n: nat|
            0 <= w < a.sched.prio.len() && #[trigger] nth_blocking_owner(a.wait, a.owners, w, n) == Some(t) && a.base[w] == a.sched.prio[t];
        let (x, m) = choose|x: int, m: nat|
            0 <= x < b.sched.prio.len() && #[trigger] nth_blocking_owner(b.wait, b.owners, x, m) == Some(t) && b.base[x] == b.sched.prio[t];
        lemma_chain_bounds(b, b.sched.prio, w, n);
        lemma_chain_bounds(a, a.sched.prio, x, m);
    }
    assert(a.sched.prio =~= b.sched.prio);
}

/// An event has exactly one outcome. So `next` is not too weak by accident: a
/// clause that is missing from it would leave a choice.
pub proof fn next_is_deterministic(pre: State, event: Event, a: State, b: State)
    requires
        pre.dispatched(),
        next(pre, event, a),
        next(pre, event, b),
        a.dispatched(),
        b.dispatched(),
    ensures
        a == b,
{
    let m = choose|mid: State| #[trigger] effect(pre, event, mid) && reschedule(mid, a);
    let n = choose|mid: State| #[trigger] effect(pre, event, mid) && reschedule(mid, b);
    lemma_effect_unique(pre, event, m, n);
    lemma_inherited_unique(a, b);
    lemma_first_highest_unique(a.sched.queue, a.sched.prio, a.current(), b.current());
}

proof fn lemma_effect_unique(pre: State, event: Event, m: State, n: State)
    requires
        effect(pre, event, m),
        effect(pre, event, n),
    ensures
        m == n,
{
    match event {
        Event::SemGive(i) | Event::Signal(i) => lemma_waiters_unique(pre, Wait::Semaphore(i)),
        Event::Unlock(i) => lemma_waiters_unique(pre, Wait::Mutex(i)),
        Event::Send(q, _, _) | Event::Post(q, _) => lemma_waiters_unique(pre, Wait::Message(q)),
        Event::Receive(q, _) => lemma_waiters_unique(pre, Wait::Room(q)),
        _ => {},
    }
}

proof fn lemma_waiters_unique(s: State, on: Wait)
    ensures
        forall|j: int, k: int| #[trigger] s.is_next_waiter(on, j) && #[trigger] s.is_next_waiter(on, k) ==> j == k,
{
    assert forall|j: int, k: int| #[trigger] s.is_next_waiter(on, j) && #[trigger] s.is_next_waiter(on, k) implies j == k by {
        lemma_next_waiter_unique(s, on, j, k);
    }
}

proof fn lemma_first_highest_unique(q: Seq<int>, prio: Seq<int>, a: int, b: int)
    requires
        is_first_highest(q, prio, a),
        is_first_highest(q, prio, b),
    ensures
        a == b,
{
    let i = choose|k: int| 0 <= k < q.len() && #[trigger] q[k] == a && forall|j: int| 0 <= j < k ==> prio[#[trigger] q[j]] < prio[a];
    let k = choose|k: int| 0 <= k < q.len() && #[trigger] q[k] == b && forall|j: int| 0 <= j < k ==> prio[#[trigger] q[j]] < prio[b];
    assert(prio[q[i]] <= prio[b] && prio[q[k]] <= prio[a]);
}

// ---- Whole executions -------------------------------------------------------

/// The system goes through states `s`, from one that `Kernel::start` returned
/// or any later one. Event `e[i]` leads from `s[i]` to `s[i + 1]`. `Kernel::step`
/// guarantees both conditions of every step.
pub open spec fn execution(s: Seq<State>, e: Seq<Event>) -> bool {
    &&& s.len() == e.len() + 1
    &&& s[0].dispatched()
    &&& forall|i: int| 0 <= i < e.len() ==> next(s[i], #[trigger] e[i], s[i + 1]) && s[i + 1].dispatched()
}

/// How many of the first `n` events are ticks.
pub open spec fn ticks(e: Seq<Event>, n: int) -> int
    decreases n,
{
    if n <= 0 {
        0
    } else {
        ticks(e, n - 1) + if e[n - 1] is Tick { 1int } else { 0 }
    }
}

proof fn lemma_dispatched(s: Seq<State>, e: Seq<Event>, i: int)
    requires
        execution(s, e),
        0 <= i <= e.len(),
    ensures
        s[i].dispatched(),
        s[i].tasks() == s[0].tasks(),
    decreases i,
{
    if i > 0 {
        lemma_dispatched(s, e, i - 1);
        assert(next(s[i - 1], e[i - 1], s[i]));
        let (pre, event, post) = (s[i - 1], e[i - 1], s[i]);
        if event is Tick {
            lemma_expired(pre, MAX_TASKS as int);
        }
    }
}

/// A task that calls `Sleep(n)` is asleep until the `n`th tick after the call,
/// whatever else happens, and ready right after it.
pub proof fn sleep_lasts_n_ticks(s: Seq<State>, e: Seq<Event>, n: u32, i: int)
    requires
        execution(s, e),
        1 <= i <= e.len(),
        e[0] == Event::Sleep(n),
        n > 0,
        s[0].current() != IDLE,
    ensures
        ticks(e, i) < n ==> s[i].sched.sleep[s[0].current()] == n - ticks(e, i),
        ticks(e, i) == n && e[i - 1] is Tick ==> s[i].sched.sleep[s[0].current()] == 0,
    decreases i,
{
    let t = s[0].current();
    lemma_dispatched(s, e, i - 1);
    assert(next(s[i - 1], e[i - 1], s[i]));
    if i == 1 {
        assert(ticks(e, 0) == 0);
        assert(ticks(e, 1) == ticks(e, 0));
    } else {
        sleep_lasts_n_ticks(s, e, n, i - 1);
        assert(ticks(e, i) == ticks(e, i - 1) + if e[i - 1] is Tick { 1int } else { 0 });
        if ticks(e, i - 1) < n {
            sleep_is_exact(s[i - 1], e[i - 1], s[i], t);
        }
    }
}

/// The wait that task `t` is in at the start ended with event `i`: with success
/// before the `n`th tick, or on that tick without.
pub open spec fn wait_ended(s: Seq<State>, e: Seq<Event>, t: int, n: u32, i: int) -> bool {
    &&& 0 <= i < e.len()
    &&& s[i].wait[t] == s[0].wait[t]
    &&& s[i + 1].wait[t] == Wait::Nothing
    &&& s[i + 1].sched.sleep[t] == 0
    &&& if e[i] is Tick {
        s[i + 1].status[t] == Status::TimedOut && ticks(e, i + 1) == n
    } else {
        s[i + 1].status[t] == Status::Done && ticks(e, i + 1) < n && supplies(e[i], s[0].wait[t])
    }
}

/// A task that waits with a timeout of `n` ticks waits until the `n`th tick or
/// until it gets what it waits for, whichever comes first. No execution goes on
/// past the `n`th tick with the task still waiting.
pub proof fn wait_lasts_at_most_n_ticks(s: Seq<State>, e: Seq<Event>, t: int, n: u32, i: int)
    requires
        execution(s, e),
        0 <= i <= e.len(),
        0 <= t < s[0].tasks(),
        s[0].wait[t] != Wait::Nothing,
        s[0].timeout[t] == Some(n),
    ensures
        ({
            ||| s[i].wait[t] == s[0].wait[t] && ticks(e, i) < n && s[i].timeout[t] == Some((n - ticks(e, i)) as u32)
            ||| exists|j: int| j < i && #[trigger] wait_ended(s, e, t, n, j)
        }),
    decreases i,
{
    if i == 0 {
        assert(s[0].timeout[t] matches Some(n) ==> n > 0);
    } else {
        wait_lasts_at_most_n_ticks(s, e, t, n, i - 1);
        lemma_dispatched(s, e, i - 1);
        assert(next(s[i - 1], e[i - 1], s[i]));
        assert(ticks(e, i) == ticks(e, i - 1) + if e[i - 1] is Tick { 1int } else { 0 });
        lemma_ticks_nonnegative(e, i - 1);
        if exists|j: int| j < i - 1 && #[trigger] wait_ended(s, e, t, n, j) {
            let j = choose|j: int| j < i - 1 && #[trigger] wait_ended(s, e, t, n, j);
            assert(j < i && wait_ended(s, e, t, n, j));
        } else {
            timeout_is_exact(s[i - 1], e[i - 1], s[i], t);
            if s[i].wait[t] == Wait::Nothing {
                assert(wait_ended(s, e, t, n, i - 1));
            }
        }
    }
}

proof fn lemma_ticks_nonnegative(e: Seq<Event>, n: int)
    ensures
        ticks(e, n) >= 0,
    decreases n,
{
    if n > 0 {
        lemma_ticks_nonnegative(e, n - 1);
    }
}

/// A task that holds a mutex holds it until it unlocks it, whatever other tasks
/// and interrupts do meanwhile. So critical sections never overlap.
pub proof fn mutual_exclusion(s: Seq<State>, e: Seq<Event>, m: int, t: usize, i: int)
    requires
        execution(s, e),
        0 <= i <= e.len(),
        0 <= m < MAX_MUTEXES,
        s[0].owners[m] == Some(t),
        forall|j: int| 0 <= j < i ==> !(#[trigger] e[j] == Event::Unlock(m as usize) && s[j].current() == t),
    ensures
        s[i].owners[m] == Some(t),
    decreases i,
{
    if i > 0 {
        mutual_exclusion(s, e, m, t, i - 1);
        lemma_dispatched(s, e, i - 1);
        assert(next(s[i - 1], e[i - 1], s[i]));
        owner_keeps_mutex(s[i - 1], e[i - 1], s[i], m, t);
    }
}

// ---- Lemmas -----------------------------------------------------------------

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
    let mid = choose|mid: State| #[trigger] effect(pre, event, mid) && reschedule(mid, post);
    let c = pre.current();
    assert(pre.wait[c] == Wait::Nothing);
    assert forall|k: int| 0 <= k < pre.blocked.len() implies #[trigger] pre.blocked[k] != c by {
        assert(pre.blocked.contains(pre.blocked[k]));
    }
}

/// What `count_down_timeouts` does, task by task.
pub proof fn lemma_expired(s: State, n: int)
    requires
        s.ok(),
        0 <= n <= MAX_TASKS,
    ensures
        ({
            let r = s.count_down_timeouts(n);
            &&& r == (State {
                sched: sched::State { sleep: r.sched.sleep, queue: r.sched.queue, ..s.sched },
                wait: r.wait,
                blocked: r.blocked,
                timeout: r.timeout,
                status: r.status,
                ..s
            })
            &&& r.sched.sleep.len() == s.sched.sleep.len()
            &&& r.wait.len() == MAX_TASKS
            &&& r.status.len() == MAX_TASKS
            &&& r.timeout.len() == MAX_TASKS
            &&& r.blocked.no_duplicates()
            &&& s.sched.queue.is_prefix_of(r.sched.queue)
            &&& sched::queue_ok(r.sched.queue, r.sched.sleep)
            &&& forall|t: int| 0 <= t < MAX_TASKS ==> (#[trigger] r.blocked.contains(t) <==> r.wait[t] != Wait::Nothing)
            &&& forall|t: int|
                #![trigger r.wait[t]]
                #![trigger r.timeout[t]]
                #![trigger r.status[t]]
                #![trigger r.sched.sleep[t]]
                0 <= t < MAX_TASKS ==> if t < n && s.timeout[t] == Some(1u32) {
                    &&& r.wait[t] == Wait::Nothing
                    &&& r.timeout[t] is None
                    &&& r.status[t] == Status::TimedOut
                    &&& r.sched.sleep[t] == 0
                } else {
                    &&& r.wait[t] == s.wait[t]
                    &&& r.timeout[t] == (if t < n && s.timeout[t] is Some { Some((s.timeout[t].unwrap() - 1) as u32) } else { s.timeout[t] })
                    &&& r.status[t] == s.status[t]
                    &&& t < s.tasks() ==> r.sched.sleep[t] == s.sched.sleep[t]
                }
        }),
    decreases n,
{
    if n > 0 {
        lemma_expired(s, n - 1);
        let r = s.count_down_timeouts(n - 1);
        let t = n - 1;
        assert(r.timeout[t] == s.timeout[t]);
        if s.timeout[t] == Some(1u32) {
            assert(s.wait[t] != Wait::Nothing);
            assert(t < s.tasks());
            assert(r.wait[t] == s.wait[t]);
            assert(r.blocked.contains(t));
            sched::lemma_remove(r.blocked, r.blocked.index_of(t));
            assert(r.sched.sleep[t] == -1);
            sched::lemma_push(r.sched.queue, t);
            let now = s.count_down_timeouts(n);
            assert forall|u: int| 0 <= u < now.sched.sleep.len() implies (#[trigger] now.sched.queue.contains(u) <==> now.sched.sleep[u]
                == 0) by {
                assert(r.sched.queue.contains(u) <==> r.sched.sleep[u] == 0);
            }
        }
    }
}

proof fn lemma_chain_in_range(s: State, w: int, n: nat)
    requires
        s.ok(),
        0 <= w < s.tasks(),
    ensures
        nth_blocking_owner(s.wait, s.owners, w, n) matches Some(u) ==> 0 <= u < s.tasks(),
    decreases n,
{
    if n > 0 {
        lemma_chain_in_range(s, w, (n - 1) as nat);
        if let Some(u) = nth_blocking_owner(s.wait, s.owners, w, (n - 1) as nat) {
            assert(wait_ok(s, u));
        }
    }
}

} // verus!
