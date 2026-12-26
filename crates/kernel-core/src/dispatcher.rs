//! What a kernel entry does besides `Kernel::step`: remember which tasks are
//! owed the result of a call, and hand each result over exactly once.
//!
//! An entry causes any number of events, then ends with `resume`.
use crate::kernel::*;
#[cfg(verus_keep_ghost)]
use crate::theorems::*;
use crate::types::{TaskId, MAX_TASKS};
use vstd::prelude::*;

verus! {

pub struct Dispatcher {
    kernel: Kernel,
    /// The task has made a call and not yet received its result.
    owed: [bool; MAX_TASKS],
}

/// Calls on kernel objects return a result. The others return nothing.
pub open spec fn has_result(event: Event) -> bool {
    !(event is Tick || event is Yield || event is Sleep || event is Signal || event is Post || event is Stop)
}

impl Dispatcher {
    pub closed spec fn state(self) -> State {
        self.kernel.view()
    }

    pub closed spec fn owed(self) -> Seq<bool> {
        self.owed@
    }

    /// Holds at all times. A result is owed to every task that waits.
    pub closed spec fn inside(self) -> bool {
        &&& self.kernel.dispatched()
        &&& forall|t: int|
            0 <= t < MAX_TASKS && #[trigger] self.kernel.view().wait[t] != Wait::Nothing && self.kernel.view().wait[t]
                != Wait::Forever ==> self.owed@[t]
    }

    /// Holds while a task runs: it is owed nothing.
    pub closed spec fn running(self) -> bool {
        self.inside() && !self.owed@[self.kernel.view().current()]
    }

    pub proof fn lemma_dispatched(self)
        requires
            self.inside(),
        ensures
            self.state().dispatched(),
            self.owed().len() == MAX_TASKS,
    {
    }

    /// Start with the tasks that were added to `kernel`.
    pub fn new(kernel: Kernel) -> (r: (Dispatcher, TaskId))
        requires
            kernel.wf(),
            kernel.view().blocked.len() == 0,
        ensures
            r.0.running(),
            forall|t: int| 0 <= t < MAX_TASKS ==> !#[trigger] r.0.owed()[t],
            r.0.state().current() == r.1.index,
            r.0.state() == (State {
                sched: crate::sched::State { current: r.1.index as int, ..kernel.view().sched },
                ..kernel.view()
            }),
            r.1.wf(),
    {
        let mut kernel = kernel;
        let ghost before = kernel.view();
        let first = kernel.start();
        proof {
            assert forall|t: int| 0 <= t < MAX_TASKS implies #[trigger] kernel.view().wait[t] == Wait::Nothing by {
                assert(before.blocked.contains(t) <==> before.wait[t] != Wait::Nothing);
            }
        }
        (Dispatcher { kernel, owed: [false; MAX_TASKS] }, first)
    }

    pub fn current(&self) -> (r: TaskId)
        requires
            self.inside(),
        ensures
            r.wf(),
            r.index == self.state().current(),
    {
        self.kernel.current()
    }

    pub fn accepts(&self, event: Event) -> (r: bool)
        requires
            self.inside(),
        ensures
            r == accepts(self.state(), event),
    {
        self.kernel.accepts(event)
    }

    /// The timer or an interrupt handler causes an event.
    pub fn interrupt(&mut self, event: Event)
        requires
            old(self).inside(),
            event is Tick || event is Signal || event is Post,
        ensures
            final(self).inside(),
            next(old(self).state(), event, final(self).state()),
            final(self).owed() == old(self).owed(),
    {
        let ghost pre = self.kernel.view();
        self.kernel.step(event);
        proof {
            let post = self.kernel.view();
            assert forall|t: int|
                0 <= t < MAX_TASKS && #[trigger] post.wait[t] != Wait::Nothing && post.wait[t]
                    != Wait::Forever implies self.owed@[t] by {
                lemma_waits(pre, event, post, t);
            }
        }
    }

    /// The running task makes a call.
    pub fn call(&mut self, event: Event)
        requires
            old(self).running(),
            !(event is Tick || event is Signal || event is Post),
        ensures
            final(self).inside(),
            next(old(self).state(), event, final(self).state()),
            final(self).owed() == old(self).owed().update(old(self).state().current(), has_result(event)),
    {
        let ghost pre = self.kernel.view();
        let caller = self.kernel.current();
        self.owed[caller.index] = !matches!(event, Event::Yield | Event::Sleep(_) | Event::Stop);
        self.kernel.step(event);
        proof {
            let post = self.kernel.view();
            assert forall|t: int|
                0 <= t < MAX_TASKS && #[trigger] post.wait[t] != Wait::Nothing && post.wait[t]
                    != Wait::Forever implies self.owed@[t] by {
                lemma_waits(pre, event, post, t);
            }
        }
    }

    /// End the kernel entry. Returns the task that runs next and, if it has made
    /// a call since it last ran, the outcome of that call.
    pub fn resume(&mut self) -> (r: (TaskId, Option<(Status, usize)>))
        requires
            old(self).inside(),
        ensures
            final(self).running(),
            final(self).state() == old(self).state(),
            r.0.wf(),
            r.0.index == old(self).state().current(),
            r.1 is Some <==> old(self).owed()[r.0.index as int],
            r.1 matches Some((status, message)) ==> status == old(self).state().status[r.0.index as int] && message
                == old(self).state().message[r.0.index as int],
            final(self).owed() == old(self).owed().update(r.0.index as int, false),
    {
        let task = self.kernel.current();
        let owed = self.owed[task.index];
        self.owed[task.index] = false;
        let result = if owed {
            Some(self.kernel.result(task))
        } else {
            None
        };
        proof {
            let s = self.kernel.view();
            assert(s.sched.sleep[s.current()] == 0);
            assert(s.wait[s.current()] == Wait::Nothing);
        }
        (task, result)
    }
}

/// Only its own call makes a task wait.
proof fn lemma_waits(pre: State, event: Event, post: State, t: int)
    requires
        pre.dispatched(),
        post.dispatched(),
        next(pre, event, post),
        0 <= t < MAX_TASKS,
        post.wait[t] != Wait::Nothing,
    ensures
        pre.wait[t] == post.wait[t] || (t == pre.current() && (has_result(event) || post.wait[t] == Wait::Forever)),
        event is Tick || event is Signal || event is Post ==> pre.wait[t] == post.wait[t],
{
    assert(t < post.tasks());
    if event is Tick {
        lemma_expired(pre, MAX_TASKS as int);
    }
    if pre.wait[t] != Wait::Nothing {
        timeout_is_exact(pre, event, post, t);
    }
}

} // verus!
