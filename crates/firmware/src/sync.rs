//! Kernel objects for tasks. Each names an object of the verified kernel by index.
use crate::tasks::{self, call};
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

/// The kernel refused the call: see `kernel_core::kernel::Status::Refused`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused;

pub struct Semaphore(usize);

impl Semaphore {
    pub const fn new(index: usize) -> Self {
        Semaphore(index)
    }

    /// Take a unit; block while there is none.
    pub fn take(&self) -> Result<(), Refused> {
        call(tasks::SYS_SEM_TAKE, self.0, 0).map(drop)
    }

    pub fn give(&self) -> Result<(), Refused> {
        call(tasks::SYS_SEM_GIVE, self.0, 0).map(drop)
    }
}

/// FIFO queue of word-sized messages.
pub struct Queue(usize);

impl Queue {
    pub const fn new(index: usize) -> Self {
        Queue(index)
    }

    /// Append a message; block while the queue is full.
    pub fn send(&self, message: usize) -> Result<(), Refused> {
        call(tasks::SYS_SEND, self.0, message).map(drop)
    }

    /// Take the oldest message; block while the queue is empty.
    pub fn receive(&self) -> Result<usize, Refused> {
        call(tasks::SYS_RECEIVE, self.0, 0)
    }
}

/// Data protected by a mutex with priority inheritance.
pub struct Mutex<T> {
    index: usize,
    data: UnsafeCell<T>,
}

// SAFETY: the kernel lets at most one task hold the mutex.
unsafe impl<T: Send> Sync for Mutex<T> {}

impl<T> Mutex<T> {
    /// # Safety
    /// No other `Mutex` may use this index.
    pub const unsafe fn new(index: usize, data: T) -> Self {
        Mutex { index, data: UnsafeCell::new(data) }
    }

    /// Acquire the mutex; block while another task holds it. Refused if the
    /// caller already holds it.
    pub fn lock(&self) -> Result<MutexGuard<'_, T>, Refused> {
        call(tasks::SYS_LOCK, self.index, 0)?;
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
        call(tasks::SYS_UNLOCK, self.mutex.index, 0).expect("mutex guard dropped by another task");
    }
}
