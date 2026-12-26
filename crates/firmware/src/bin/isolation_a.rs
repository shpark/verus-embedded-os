//! Tasks try to break out: see `isolation/attacks.rs`.
#![no_std]
#![no_main]

const FIRST: usize = 0;
include!("isolation/attacks.rs");
