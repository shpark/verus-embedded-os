//! Verified, hardware-independent kernel core.
//!
//! No `unsafe`, no hardware access, no allocation. Hardware lives in `firmware`.
#![no_std]

pub mod sched;
pub mod types;
