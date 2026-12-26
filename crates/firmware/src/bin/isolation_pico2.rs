//! Tasks try to break out in ways that only this chip has: see `isolation/pico2.rs`.
#![no_std]
#![no_main]

const FIRST: usize = 14;
include!("isolation/attacks.rs");
