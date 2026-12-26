//! Machine code of the context programs. `selftest` compares it with the
//! output of the assembler.
use super::XB;
use kernel_core::context::{self, Op, Sys, RISCV_RESTORE, RISCV_SAVE};

const BASE: u32 = 31;

const fn csr(sys: Sys) -> u32 {
    match sys {
        Sys::Scratch => 0x340,
        Sys::Pc => 0x341,
        Sys::Status => 0x300,
        _ => panic!("no such register"),
    }
}

const fn encode(op: Op) -> u32 {
    // sw and lw, or sd and ld
    let width = if XB == 8 { 0b011 << 12 } else { 0b010 << 12 };
    match op {
        Op::Store { reg, slot } => {
            let offset = (slot * XB) as u32;
            0x23 | (offset & 0x1f) << 7 | width | BASE << 15 | (reg as u32) << 20 | (offset >> 5) << 25
        }
        Op::Load { reg, slot } => 0x03 | (reg as u32) << 7 | width | BASE << 15 | ((slot * XB) as u32) << 20,
        // csrrs reg, sys, x0
        Op::ReadSys { reg, sys } => 0x73 | (reg as u32) << 7 | 0b010 << 12 | csr(sys) << 20,
        // csrrw x0, sys, reg
        Op::WriteSys { sys, reg } => 0x73 | 0b001 << 12 | (reg as u32) << 15 | csr(sys) << 20,
    }
}

pub const SAVE: [u32; RISCV_SAVE] = encode_program!(context::riscv_save, RISCV_SAVE);
pub const RESTORE: [u32; RISCV_RESTORE] = encode_program!(context::riscv_restore, RISCV_RESTORE);
