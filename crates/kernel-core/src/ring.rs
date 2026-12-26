//! Fixed-capacity FIFO of messages.
use vstd::prelude::*;

verus! {

/// Messages that one queue can hold.
pub const QUEUE_CAPACITY: usize = 8;

#[derive(Clone, Copy)]
pub struct Ring {
    buf: [usize; QUEUE_CAPACITY],
    head: usize,
    len: usize,
}

impl Ring {
    /// Buffer index of the `i`th oldest message.
    spec fn slot(head: int, i: int) -> int {
        if head + i < QUEUE_CAPACITY {
            head + i
        } else {
            head + i - QUEUE_CAPACITY
        }
    }

    /// The messages, oldest first.
    pub closed spec fn view(self) -> Seq<usize> {
        Seq::new(self.len as nat, |i: int| self.buf@[Self::slot(self.head as int, i)])
    }

    pub closed spec fn wf(self) -> bool {
        self.head < QUEUE_CAPACITY && self.len <= QUEUE_CAPACITY
    }

    pub fn new() -> (r: Ring)
        ensures
            r.wf(),
            r.view() == Seq::<usize>::empty(),
    {
        let r = Ring { buf: [0; QUEUE_CAPACITY], head: 0, len: 0 };
        proof {
            assert(r.view() =~= Seq::<usize>::empty());
        }
        r
    }

    pub fn len(&self) -> (n: usize)
        requires
            self.wf(),
        ensures
            n == self.view().len(),
            n <= QUEUE_CAPACITY,
    {
        self.len
    }

    pub fn push(&mut self, m: usize)
        requires
            old(self).wf(),
            old(self).view().len() < QUEUE_CAPACITY,
        ensures
            final(self).wf(),
            final(self).view() == old(self).view().push(m),
    {
        let ghost pre = self.view();
        let at = if self.len < QUEUE_CAPACITY - self.head {
            self.head + self.len
        } else {
            self.len - (QUEUE_CAPACITY - self.head)
        };
        self.buf[at] = m;
        self.len = self.len + 1;
        proof {
            assert(self.view() =~= pre.push(m));
        }
    }

    pub fn pop(&mut self) -> (m: usize)
        requires
            old(self).wf(),
            old(self).view().len() > 0,
        ensures
            final(self).wf(),
            m == old(self).view()[0],
            final(self).view() == old(self).view().subrange(1, old(self).view().len() as int),
    {
        let ghost pre = self.view();
        let m = self.buf[self.head];
        self.head = if self.head + 1 < QUEUE_CAPACITY { self.head + 1 } else { 0 };
        self.len = self.len - 1;
        proof {
            assert(self.view() =~= pre.subrange(1, pre.len() as int));
        }
        m
    }
}

} // verus!
