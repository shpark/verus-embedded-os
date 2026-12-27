//! Machine code of the context programs. `selftest` compares it with the
//! output of the assembler.
use kernel_core::context::{self, Op, Sys, V8M_RESTORE, V8M_SAVE};

const BASE: u32 = 0;

const fn special_register(sys: Sys) -> u32 {
    match sys {
        Sys::Sp => 9,       // psp
        Sys::SpLimit => 11, // psplim
        Sys::Control => 20,
        _ => panic!("no such register"),
    }
}

/// The first halfword of an instruction is the lower one in memory.
const fn encode(op: Op) -> u32 {
    let (first, second) = match op {
        Op::Store { reg, slot } => (0xF8C0 | BASE, (reg as u32) << 12 | (slot * 4) as u32),
        Op::Load { reg, slot } => (0xF8D0 | BASE, (reg as u32) << 12 | (slot * 4) as u32),
        Op::ReadSys { reg, sys } => (0xF3EF, 0x8000 | (reg as u32) << 8 | special_register(sys)),
        Op::WriteSys { sys, reg } => (0xF380 | reg as u32, 0x8800 | special_register(sys)),
    };
    first | second << 16
}

pub const SAVE: [u32; V8M_SAVE] = encode_program!(context::v8m_save_op, V8M_SAVE);
pub const RESTORE: [u32; V8M_RESTORE] = encode_program!(context::v8m_restore_op, V8M_RESTORE);
