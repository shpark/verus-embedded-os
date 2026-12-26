//! Types shared by every kernel subsystem. See docs/INTERFACES.md before changing.
use vstd::prelude::*;

verus! {

/// Size of the static task table.
pub const MAX_TASKS: usize = 8;

/// Number of priority levels. A larger value means more urgent.
pub const NUM_PRIORITIES: usize = 8;

/// Index into the task table.
#[derive(Clone, Copy)]
pub struct TaskId {
    pub index: usize,
}

impl TaskId {
    pub open spec fn wf(self) -> bool {
        self.index < MAX_TASKS
    }

    pub fn new(index: usize) -> (r: Option<TaskId>)
        ensures
            r.is_some() <==> index < MAX_TASKS,
            r.is_some() ==> r.unwrap().wf() && r.unwrap().index == index,
    {
        if index < MAX_TASKS {
            Some(TaskId { index })
        } else {
            None
        }
    }
}

/// Fixed task priority.
#[derive(Clone, Copy)]
pub struct Priority {
    pub level: usize,
}

impl Priority {
    pub open spec fn wf(self) -> bool {
        self.level < NUM_PRIORITIES
    }

    pub fn new(level: usize) -> (r: Option<Priority>)
        ensures
            r.is_some() <==> level < NUM_PRIORITIES,
            r.is_some() ==> r.unwrap().wf() && r.unwrap().level == level,
    {
        if level < NUM_PRIORITIES {
            Some(Priority { level })
        } else {
            None
        }
    }
}

} // verus!
