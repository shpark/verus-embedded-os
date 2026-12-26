//! Verified, hardware-independent kernel core.
//!
//! No `unsafe`, no hardware access, no allocation. Hardware lives in `firmware`.
#![no_std]

pub mod context;
pub mod dispatcher;
pub mod kernel;
pub mod memory;
pub mod paging;
pub mod protect;
pub mod ring;
pub mod sched;
pub mod spec;
#[cfg(verus_keep_ghost)]
pub mod theorems;
pub mod types;
