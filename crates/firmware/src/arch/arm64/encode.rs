//! Machine code of the context programs. `selftest` compares it with the
//! output of the assembler.
use kernel_core::context::{self, Op, Sys, ARM64_RESTORE, ARM64_SAVE};

/// Number 31 means `sp` as the base of a load or store.
const BASE: u32 = 31;

const fn system_register(sys: Sys) -> u32 {
    // op1, CRn, CRm and op2, after op0 = 3
    match sys {
        Sys::Sp => 4 << 12 | 1 << 8,     // sp_el0
        Sys::Pc => 4 << 12 | 1 << 5,     // elr_el1
        Sys::Status => 4 << 12,          // spsr_el1
        Sys::Thread => 3 << 16 | 13 << 12 | 2 << 5, // tpidr_el0
        _ => panic!("no such register"),
    }
}

const fn encode(op: Op) -> u32 {
    match op {
        Op::Store { reg, slot } => 0xF900_0000 | (slot as u32) << 10 | BASE << 5 | reg as u32,
        Op::Load { reg, slot } => 0xF940_0000 | (slot as u32) << 10 | BASE << 5 | reg as u32,
        Op::ReadSys { reg, sys } => 0xD538_0000 | system_register(sys) | reg as u32,
        Op::WriteSys { sys, reg } => 0xD518_0000 | system_register(sys) | reg as u32,
    }
}

pub const SAVE: [u32; ARM64_SAVE] = encode_program!(context::arm64_save_op, ARM64_SAVE);
pub const RESTORE: [u32; ARM64_RESTORE] = encode_program!(context::arm64_restore_op, ARM64_RESTORE);
