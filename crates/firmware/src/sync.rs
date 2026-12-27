//! Kernel objects for tasks. Each names an object of the verified kernel by index.
//! Every core has its own kernel, so an index names a different object on each core.
//!
//! Calls that can block come in three forms: plain ones wait for as long as it
//! takes, `*_within` gives up at the `ticks`th tick from now, and `try_*` does
//! not wait. A call that gives up has no effect. The first tick may come at any
//! moment, so a limit of `n` is between `n - 1` and `n` periods.
//!
//! These are for tasks. Interrupt handlers use [`crate::tasks::Interrupt`].
use crate::tasks::{self, call, FOREVER};
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// See `kernel_core::kernel::Status::Refused`.
    Refused,
    /// The limit passed first.
    TimedOut,
}

pub struct Semaphore(pub(crate) usize);

impl Semaphore {
    pub const fn new(index: usize) -> Self {
        Semaphore(index)
    }

    /// Take a unit; block while there is none.
    pub fn take(&self) -> Result<(), Error> {
        self.take_within(FOREVER)
    }

    pub fn take_within(&self, ticks: u32) -> Result<(), Error> {
        call(tasks::SYS_SEM_TAKE, self.0, 0, ticks).map(drop)
    }

    pub fn try_take(&self) -> Result<(), Error> {
        self.take_within(0)
    }

    pub fn give(&self) -> Result<(), Error> {
        call(tasks::SYS_SEM_GIVE, self.0, 0, 0).map(drop)
    }
}

/// FIFO queue of word-sized messages.
pub struct Queue(pub(crate) usize);

impl Queue {
    pub const fn new(index: usize) -> Self {
        Queue(index)
    }

    /// Append a message; block while the queue is full.
    pub fn send(&self, message: usize) -> Result<(), Error> {
        self.send_within(message, FOREVER)
    }

    pub fn send_within(&self, message: usize, ticks: u32) -> Result<(), Error> {
        call(tasks::SYS_SEND, self.0, message, ticks).map(drop)
    }

    pub fn try_send(&self, message: usize) -> Result<(), Error> {
        self.send_within(message, 0)
    }

    /// Take the oldest message; block while the queue is empty.
    pub fn receive(&self) -> Result<usize, Error> {
        self.receive_within(FOREVER)
    }

    pub fn receive_within(&self, ticks: u32) -> Result<usize, Error> {
        call(tasks::SYS_RECEIVE, self.0, 0, ticks)
    }

    pub fn try_receive(&self) -> Result<usize, Error> {
        self.receive_within(0)
    }
}

/// Data protected by a mutex with priority inheritance. If a task stops while it
/// holds the mutex, the data may be inconsistent, so the mutex stays locked.
pub struct Mutex<T> {
    index: usize,
    data: UnsafeCell<T>,
}

// SAFETY: at most one task at a time holds the mutex: `kernel_core::theorems`
// proves `lock_success_means_ownership`, `lock_success_after_wait_means_ownership` and
// `mutual_exclusion` for one kernel, and by the contract of `new` only tasks of one
// core, so of one kernel, use it.
unsafe impl<T: Send> Sync for Mutex<T> {}

impl<T> Mutex<T> {
    /// # Safety
    /// Only tasks of one core may use this `Mutex`: another core would lock an object
    /// of its own kernel, and exclude nobody. No other `Mutex` of that core may use this
    /// index.
    pub const unsafe fn new(index: usize, data: T) -> Self {
        Mutex { index, data: UnsafeCell::new(data) }
    }

    /// Acquire the mutex; block while another task holds it. Refused if the
    /// caller already holds it.
    pub fn lock(&self) -> Result<MutexGuard<'_, T>, Error> {
        self.lock_within(FOREVER)
    }

    pub fn try_lock(&self) -> Result<MutexGuard<'_, T>, Error> {
        self.lock_within(0)
    }

    pub fn lock_within(&self, ticks: u32) -> Result<MutexGuard<'_, T>, Error> {
        call(tasks::SYS_LOCK, self.index, 0, ticks)?;
        Ok(MutexGuard { mutex: self, _not_send: core::marker::PhantomData })
    }
}

/// Releases the mutex when dropped. Must be dropped by the task that locked.
pub struct MutexGuard<'a, T> {
    mutex: &'a Mutex<T>,
    _not_send: core::marker::PhantomData<*const ()>,
}

impl<T> Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: this task holds the mutex.
        unsafe { &*self.mutex.data.get() }
    }
}

impl<T> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: this task holds the mutex.
        unsafe { &mut *self.mutex.data.get() }
    }
}

impl<T> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        call(tasks::SYS_UNLOCK, self.mutex.index, 0, 0).expect("mutex guard dropped by another task");
    }
}
