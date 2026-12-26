//! Tasks try to break out in ways that only this chip has: see `isolation/pico2.rs`.
#![no_std]
#![no_main]

const FIRST: usize = ATTACKS.len();
const _: () = assert!(chip::ATTACKS.len() <= 5, "there are only five attackers");
include!("isolation/attacks.rs");
