//! Saving and restoring the context of a task, proven down to instructions.
//!
//! The programs below are lists of `Op`, each of which is one machine
//! instruction. The firmware encodes these very lists into its trap handlers, so
//! what is proven here is what runs. Trusted are the meaning of each `Op`
//! (`step`), its encoding, and the few instructions around the programs.
//!
//! Each task has a save area in kernel memory, an array of words. On RISC-V and
//! arm64, register `r` is kept in word `r`. The base register of a program
//! points to the save area.
use vstd::prelude::*;

verus! {

/// System registers, by role. In brackets: RISC-V, arm64, Armv8-M.
#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub enum Sys {
    /// Holds the save area while a task runs, and the task's `x31` just after a
    /// trap (`mscratch`, -, -).
    Scratch,
    /// Where the task continues (`mepc`, `elr_el1`, -).
    Pc,
    /// The task's processor state (`mstatus`, `spsr_el1`, -).
    Status,
    /// The task's stack pointer, if it is not a general register (-, `sp_el0`, `psp`).
    Sp,
    /// The lowest address that the stack pointer may take (-, -, `psplim`).
    SpLimit,
    /// Whether the task is privileged (-, -, `control`).
    Control,
    /// For the task's own use (-, `tpidr_el0`, -).
    Thread,
}

/// One instruction. `slot` counts words from the base register.
#[derive(Clone, Copy, PartialEq, Eq, Structural)]
pub enum Op {
    Store { reg: usize, slot: usize },
    Load { reg: usize, slot: usize },
    ReadSys { reg: usize, sys: Sys },
    WriteSys { sys: Sys, reg: usize },
}

// ---- Machine model ----------------------------------------------------------

/// What the programs can see of the machine. `mem` gives the word of `width`
/// bytes at each address that is a multiple of `width`. Such words do not
/// overlap. At other addresses `mem` has no meaning.
pub ghost struct Machine {
    pub regs: spec_fn(int) -> int,
    pub sys: spec_fn(Sys) -> int,
    pub mem: spec_fn(int) -> int,
}

pub open spec fn put<K, V>(f: spec_fn(K) -> V, k: K, v: V) -> spec_fn(K) -> V {
    |x: K| if x == k { v } else { f(x) }
}

pub open spec fn address_space(width: int) -> int {
    if width == 4 {
        0x1_0000_0000
    } else {
        0x1_0000_0000_0000_0000
    }
}

/// The address that an instruction uses. Addresses wrap around.
pub open spec fn address(base: int, slot: int, width: int) -> int {
    (base + slot * width) % address_space(width)
}

/// The save area of `size` words at `area` is aligned and does not wrap around.
/// That it is also memory, and not a hole or a device, is up to the linker script.
pub open spec fn area_ok(area: int, size: int, width: int) -> bool {
    &&& is_word(width)
    &&& 0 <= area
    &&& area % width == 0
    &&& area + size * width <= address_space(width)
}

/// What one instruction does. Nothing is known after a misaligned access.
pub open spec fn step(m: Machine, op: Op, base: int, width: int) -> Machine {
    let aligned = match op {
        Op::Store { slot, .. } | Op::Load { slot, .. } => address((m.regs)(base), slot as int, width) % width == 0,
        _ => true,
    };
    if !aligned {
        arbitrary()
    } else {
        aligned_step(m, op, base, width)
    }
}

pub open spec fn aligned_step(m: Machine, op: Op, base: int, width: int) -> Machine {
    match op {
        Op::Store { reg, slot } => Machine {
            mem: put(m.mem, address((m.regs)(base), slot as int, width), (m.regs)(reg as int)),
            ..m
        },
        Op::Load { reg, slot } => Machine {
            regs: put(m.regs, reg as int, (m.mem)(address((m.regs)(base), slot as int, width))),
            ..m
        },
        Op::ReadSys { reg, sys } => Machine { regs: put(m.regs, reg as int, (m.sys)(sys)), ..m },
        Op::WriteSys { sys, reg } => Machine { sys: put(m.sys, sys, (m.regs)(reg as int)), ..m },
    }
}

/// The state after the first `n` instructions of a program.
pub open spec fn run(m: Machine, program: spec_fn(int) -> Op, n: int, base: int, width: int) -> Machine
    decreases n,
{
    if n <= 0 {
        m
    } else {
        step(run(m, program, n - 1, base, width), program(n - 1), base, width)
    }
}

/// Word `slot` of the save area at `area`.
pub open spec fn word(m: Machine, area: int, slot: int, width: int) -> int {
    (m.mem)(area + slot * width)
}

/// `a` and `b` agree on all memory but the save area at `area`, of `size` words.
pub open spec fn same_outside(a: Machine, b: Machine, area: int, size: int, width: int) -> bool {
    forall|x: int| !(area <= x < area + size * width) ==> #[trigger] (a.mem)(x) == (b.mem)(x)
}

pub open spec fn is_word(width: int) -> bool {
    width == 4 || width == 8
}

/// The value `v` of word `k`, unless the kernel has replaced it by `patch[k]`.
pub open spec fn patched(patch: Map<int, int>, k: int, v: int) -> int {
    if patch.dom().contains(k) {
        patch[k]
    } else {
        v
    }
}

// ---- RISC-V and arm64 -------------------------------------------------------

/// Words of a save area: registers 0 to 31, then these two.
pub const PC: usize = 32;

pub const STATUS: usize = 33;

pub const SAVE_AREA: usize = 34;

/// arm64 has one more.
pub const THREAD: usize = 34;

pub const ARM64_SAVE_AREA: usize = 35;

/// RISC-V, base `x31`. The trap handler has exchanged `x31` and `mscratch`.
/// `x0` is constant, so word 0 is not used.
pub open spec fn riscv_save_op_spec(i: int) -> Op {
    if i < 30 {
        Op::Store { reg: (i + 1) as usize, slot: (i + 1) as usize }
    } else if i == 30 {
        Op::ReadSys { reg: 1, sys: Sys::Scratch }
    } else if i == 31 {
        Op::Store { reg: 1, slot: 31 }
    } else if i == 32 {
        Op::ReadSys { reg: 1, sys: Sys::Pc }
    } else if i == 33 {
        Op::Store { reg: 1, slot: PC }
    } else if i == 34 {
        Op::ReadSys { reg: 1, sys: Sys::Status }
    } else {
        Op::Store { reg: 1, slot: STATUS }
    }
}

pub const RISCV_SAVE: usize = 36;

pub const fn riscv_save_op(i: usize) -> (op: Op)
    requires
        i < RISCV_SAVE,
    ensures
        op == riscv_save_op_spec(i as int),
{
    match i {
        30 => Op::ReadSys { reg: 1, sys: Sys::Scratch },
        31 => Op::Store { reg: 1, slot: 31 },
        32 => Op::ReadSys { reg: 1, sys: Sys::Pc },
        33 => Op::Store { reg: 1, slot: PC },
        34 => Op::ReadSys { reg: 1, sys: Sys::Status },
        35 => Op::Store { reg: 1, slot: STATUS },
        _ => Op::Store { reg: i + 1, slot: i + 1 },
    }
}

/// RISC-V, base `x31`, which is loaded last.
pub open spec fn riscv_restore_op_spec(i: int) -> Op {
    if i == 0 {
        Op::Load { reg: 1, slot: PC }
    } else if i == 1 {
        Op::WriteSys { sys: Sys::Pc, reg: 1 }
    } else if i == 2 {
        Op::Load { reg: 1, slot: STATUS }
    } else if i == 3 {
        Op::WriteSys { sys: Sys::Status, reg: 1 }
    } else if i == 4 {
        Op::WriteSys { sys: Sys::Scratch, reg: 31 }
    } else {
        Op::Load { reg: (i - 4) as usize, slot: (i - 4) as usize }
    }
}

pub const RISCV_RESTORE: usize = 36;

pub const fn riscv_restore_op(i: usize) -> (op: Op)
    requires
        i < RISCV_RESTORE,
    ensures
        op == riscv_restore_op_spec(i as int),
{
    match i {
        0 => Op::Load { reg: 1, slot: PC },
        1 => Op::WriteSys { sys: Sys::Pc, reg: 1 },
        2 => Op::Load { reg: 1, slot: STATUS },
        3 => Op::WriteSys { sys: Sys::Status, reg: 1 },
        4 => Op::WriteSys { sys: Sys::Scratch, reg: 31 },
        _ => Op::Load { reg: i - 4, slot: i - 4 },
    }
}

/// arm64, base `sp` (number 31), which is `sp_el1`. Word 31 holds the task's
/// stack pointer, `sp_el0`.
pub open spec fn arm64_save_op_spec(i: int) -> Op {
    if i < 31 {
        Op::Store { reg: i as usize, slot: i as usize }
    } else if i == 31 {
        Op::ReadSys { reg: 0, sys: Sys::Sp }
    } else if i == 32 {
        Op::Store { reg: 0, slot: 31 }
    } else if i == 33 {
        Op::ReadSys { reg: 0, sys: Sys::Pc }
    } else if i == 34 {
        Op::Store { reg: 0, slot: PC }
    } else if i == 35 {
        Op::ReadSys { reg: 0, sys: Sys::Status }
    } else if i == 36 {
        Op::Store { reg: 0, slot: STATUS }
    } else if i == 37 {
        Op::ReadSys { reg: 0, sys: Sys::Thread }
    } else {
        Op::Store { reg: 0, slot: THREAD }
    }
}

pub const ARM64_SAVE: usize = 39;

pub const fn arm64_save_op(i: usize) -> (op: Op)
    requires
        i < ARM64_SAVE,
    ensures
        op == arm64_save_op_spec(i as int),
{
    match i {
        31 => Op::ReadSys { reg: 0, sys: Sys::Sp },
        32 => Op::Store { reg: 0, slot: 31 },
        33 => Op::ReadSys { reg: 0, sys: Sys::Pc },
        34 => Op::Store { reg: 0, slot: PC },
        35 => Op::ReadSys { reg: 0, sys: Sys::Status },
        36 => Op::Store { reg: 0, slot: STATUS },
        37 => Op::ReadSys { reg: 0, sys: Sys::Thread },
        38 => Op::Store { reg: 0, slot: THREAD },
        _ => Op::Store { reg: i, slot: i },
    }
}

/// arm64, base `sp`, which keeps pointing to the save area while the task runs.
pub open spec fn arm64_restore_op_spec(i: int) -> Op {
    if i == 0 {
        Op::Load { reg: 0, slot: 31 }
    } else if i == 1 {
        Op::WriteSys { sys: Sys::Sp, reg: 0 }
    } else if i == 2 {
        Op::Load { reg: 0, slot: PC }
    } else if i == 3 {
        Op::WriteSys { sys: Sys::Pc, reg: 0 }
    } else if i == 4 {
        Op::Load { reg: 0, slot: STATUS }
    } else if i == 5 {
        Op::WriteSys { sys: Sys::Status, reg: 0 }
    } else if i == 6 {
        Op::Load { reg: 0, slot: THREAD }
    } else if i == 7 {
        Op::WriteSys { sys: Sys::Thread, reg: 0 }
    } else {
        Op::Load { reg: (i - 8) as usize, slot: (i - 8) as usize }
    }
}

pub const ARM64_RESTORE: usize = 39;

pub const fn arm64_restore_op(i: usize) -> (op: Op)
    requires
        i < ARM64_RESTORE,
    ensures
        op == arm64_restore_op_spec(i as int),
{
    match i {
        0 => Op::Load { reg: 0, slot: 31 },
        1 => Op::WriteSys { sys: Sys::Sp, reg: 0 },
        2 => Op::Load { reg: 0, slot: PC },
        3 => Op::WriteSys { sys: Sys::Pc, reg: 0 },
        4 => Op::Load { reg: 0, slot: STATUS },
        5 => Op::WriteSys { sys: Sys::Status, reg: 0 },
        6 => Op::Load { reg: 0, slot: THREAD },
        7 => Op::WriteSys { sys: Sys::Thread, reg: 0 },
        _ => Op::Load { reg: i - 8, slot: i - 8 },
    }
}

// ---- Armv8-M ----------------------------------------------------------------
// The hardware itself saves r0 to r3, r12, lr, pc and xpsr on the task's stack
// and restores them from there. That is outside this model.

/// Words of an Armv8-M save area: r4 to r11 first.
pub const V8M_SP: usize = 8;

/// The value of `lr` in the handler, which tells the hardware how to return.
pub const V8M_EXC_RETURN: usize = 9;

pub const V8M_SP_LIMIT: usize = 10;

pub const V8M_CONTROL: usize = 11;

pub const V8M_SAVE_AREA: usize = 12;

/// Armv8-M, base `r0`.
pub open spec fn v8m_save_op_spec(i: int) -> Op {
    if i < 8 {
        Op::Store { reg: (i + 4) as usize, slot: i as usize }
    } else if i == 8 {
        Op::ReadSys { reg: 1, sys: Sys::Sp }
    } else if i == 9 {
        Op::Store { reg: 1, slot: V8M_SP }
    } else {
        Op::Store { reg: 14, slot: V8M_EXC_RETURN }
    }
}

pub const V8M_SAVE: usize = 11;

pub const fn v8m_save_op(i: usize) -> (op: Op)
    requires
        i < V8M_SAVE,
    ensures
        op == v8m_save_op_spec(i as int),
{
    match i {
        8 => Op::ReadSys { reg: 1, sys: Sys::Sp },
        9 => Op::Store { reg: 1, slot: V8M_SP },
        10 => Op::Store { reg: 14, slot: V8M_EXC_RETURN },
        _ => Op::Store { reg: i + 4, slot: i },
    }
}

/// Armv8-M, base `r0`. The limit is set before the stack pointer, which must
/// never be below it.
pub open spec fn v8m_restore_op_spec(i: int) -> Op {
    if i < 8 {
        Op::Load { reg: (i + 4) as usize, slot: i as usize }
    } else if i == 8 {
        Op::Load { reg: 1, slot: V8M_SP_LIMIT }
    } else if i == 9 {
        Op::WriteSys { sys: Sys::SpLimit, reg: 1 }
    } else if i == 10 {
        Op::Load { reg: 1, slot: V8M_SP }
    } else if i == 11 {
        Op::WriteSys { sys: Sys::Sp, reg: 1 }
    } else if i == 12 {
        Op::Load { reg: 1, slot: V8M_CONTROL }
    } else if i == 13 {
        Op::WriteSys { sys: Sys::Control, reg: 1 }
    } else {
        Op::Load { reg: 14, slot: V8M_EXC_RETURN }
    }
}

pub const V8M_RESTORE: usize = 15;

pub const fn v8m_restore_op(i: usize) -> (op: Op)
    requires
        i < V8M_RESTORE,
    ensures
        op == v8m_restore_op_spec(i as int),
{
    match i {
        8 => Op::Load { reg: 1, slot: V8M_SP_LIMIT },
        9 => Op::WriteSys { sys: Sys::SpLimit, reg: 1 },
        10 => Op::Load { reg: 1, slot: V8M_SP },
        11 => Op::WriteSys { sys: Sys::Sp, reg: 1 },
        12 => Op::Load { reg: 1, slot: V8M_CONTROL },
        13 => Op::WriteSys { sys: Sys::Control, reg: 1 },
        14 => Op::Load { reg: 14, slot: V8M_EXC_RETURN },
        _ => Op::Load { reg: i + 4, slot: i },
    }
}

// ---- What the programs achieve ----------------------------------------------

pub open spec fn after_riscv_save(m: Machine, width: int) -> Machine {
    run(m, |i: int| riscv_save_op_spec(i), RISCV_SAVE as int, 31, width)
}

pub open spec fn after_riscv_restore(m: Machine, width: int) -> Machine {
    run(m, |i: int| riscv_restore_op_spec(i), RISCV_RESTORE as int, 31, width)
}

pub open spec fn after_arm64_save(m: Machine) -> Machine {
    run(m, |i: int| arm64_save_op_spec(i), ARM64_SAVE as int, 31, 8)
}

pub open spec fn after_arm64_restore(m: Machine) -> Machine {
    run(m, |i: int| arm64_restore_op_spec(i), ARM64_RESTORE as int, 31, 8)
}

pub open spec fn after_v8m_save(m: Machine) -> Machine {
    run(m, |i: int| v8m_save_op_spec(i), V8M_SAVE as int, 0, 4)
}

pub open spec fn after_v8m_restore(m: Machine) -> Machine {
    run(m, |i: int| v8m_restore_op_spec(i), V8M_RESTORE as int, 0, 4)
}

/// A RISC-V task goes on exactly where a trap stopped it. `trap` is the machine
/// when the save program starts, and `back` when the restore program does, any
/// time later. The save program writes nothing but the task's save area, and in
/// between only the words in `patch` may have changed there. The registers kept in
/// those words get the new values, and all others are as before. After a call,
/// `patch` has the results, in words 10 and 11, and the next `pc`. After an
/// interrupt it is empty.
pub proof fn riscv_context_survives(trap: Machine, back: Machine, patch: Map<int, int>, width: int)
    requires
        area_ok((trap.regs)(31), SAVE_AREA as int, width),
        (back.regs)(31) == (trap.regs)(31),
        forall|k: int| 1 <= k < SAVE_AREA ==> #[trigger] word(back, (back.regs)(31), k, width) == patched(
            patch,
            k,
            word(after_riscv_save(trap, width), (back.regs)(31), k, width),
        ),
    ensures
        ({
            let end = after_riscv_restore(back, width);
            &&& same_outside(after_riscv_save(trap, width), trap, (trap.regs)(31), SAVE_AREA as int, width)
            &&& forall|r: int| 1 <= r < 31 ==> #[trigger] (end.regs)(r) == patched(patch, r, (trap.regs)(r))
            &&& (end.regs)(31) == patched(patch, 31, (trap.sys)(Sys::Scratch))
            &&& (end.sys)(Sys::Pc) == patched(patch, PC as int, (trap.sys)(Sys::Pc))
            &&& (end.sys)(Sys::Status) == patched(patch, STATUS as int, (trap.sys)(Sys::Status))
            &&& (end.sys)(Sys::Scratch) == (back.regs)(31)
            &&& end.mem == back.mem
        }),
{
    lemma_riscv_save(trap, RISCV_SAVE as int, width);
    lemma_riscv_restore(back, RISCV_RESTORE as int, width);
    let area = (back.regs)(31);
    let saved = after_riscv_save(trap, width);
    let end = after_riscv_restore(back, width);
    assert forall|r: int| 1 <= r < 32 implies #[trigger] (end.regs)(r) == patched(patch, r, word(saved, area, r, width)) by {
        assert(word(back, area, r, width) == patched(patch, r, word(saved, area, r, width)));
    }
    assert(word(back, area, PC as int, width) == patched(patch, PC as int, word(saved, area, PC as int, width)));
    assert(word(back, area, STATUS as int, width) == patched(patch, STATUS as int, word(saved, area, STATUS as int, width)));
}

/// The same for arm64. Register 31 is `sp_el1`, and the task's own stack
/// pointer is `sp_el0`. The results of a call are in words 0 and 1.
pub proof fn arm64_context_survives(trap: Machine, back: Machine, patch: Map<int, int>)
    requires
        area_ok((trap.regs)(31), ARM64_SAVE_AREA as int, 8),
        (back.regs)(31) == (trap.regs)(31),
        forall|k: int| 0 <= k < ARM64_SAVE_AREA ==> #[trigger] word(back, (back.regs)(31), k, 8) == patched(
            patch,
            k,
            word(after_arm64_save(trap), (back.regs)(31), k, 8),
        ),
    ensures
        ({
            let end = after_arm64_restore(back);
            &&& same_outside(after_arm64_save(trap), trap, (trap.regs)(31), ARM64_SAVE_AREA as int, 8)
            &&& forall|r: int| 0 <= r < 31 ==> #[trigger] (end.regs)(r) == patched(patch, r, (trap.regs)(r))
            &&& (end.sys)(Sys::Sp) == patched(patch, 31, (trap.sys)(Sys::Sp))
            &&& (end.sys)(Sys::Pc) == patched(patch, PC as int, (trap.sys)(Sys::Pc))
            &&& (end.sys)(Sys::Status) == patched(patch, STATUS as int, (trap.sys)(Sys::Status))
            &&& (end.sys)(Sys::Thread) == patched(patch, THREAD as int, (trap.sys)(Sys::Thread))
            &&& (end.regs)(31) == (back.regs)(31)
            &&& end.mem == back.mem
        }),
{
    lemma_arm64_save(trap, ARM64_SAVE as int);
    lemma_arm64_restore(back, ARM64_RESTORE as int);
    let area = (back.regs)(31);
    let saved = after_arm64_save(trap);
    let end = after_arm64_restore(back);
    assert forall|r: int| 0 <= r < 31 implies #[trigger] (end.regs)(r) == patched(patch, r, word(saved, area, r, 8)) by {
        assert(word(back, area, r, 8) == patched(patch, r, word(saved, area, r, 8)));
    }
    assert(word(back, area, 31, 8) == patched(patch, 31, word(saved, area, 31, 8)));
    assert(word(back, area, PC as int, 8) == patched(patch, PC as int, word(saved, area, PC as int, 8)));
    assert(word(back, area, STATUS as int, 8) == patched(patch, STATUS as int, word(saved, area, STATUS as int, 8)));
    assert(word(back, area, THREAD as int, 8) == patched(patch, THREAD as int, word(saved, area, THREAD as int, 8)));
}

/// The same for the part of an Armv8-M context that software saves. The stack
/// limit and the privilege come from the save area, where they never change. The
/// results of a call go into the frame of the hardware, not into the save area.
pub proof fn v8m_context_survives(trap: Machine, back: Machine)
    requires
        area_ok((trap.regs)(0), V8M_SAVE_AREA as int, 4),
        (back.regs)(0) == (trap.regs)(0),
        forall|k: int| 0 <= k < V8M_SAVE_AREA ==> #[trigger] word(back, (back.regs)(0), k, 4) == word(
            after_v8m_save(trap),
            (back.regs)(0),
            k,
            4,
        ),
    ensures
        ({
            let end = after_v8m_restore(back);
            let area = (trap.regs)(0);
            &&& same_outside(after_v8m_save(trap), trap, area, V8M_SAVE_AREA as int, 4)
            &&& forall|r: int| 4 <= r < 12 ==> #[trigger] (end.regs)(r) == (trap.regs)(r)
            &&& (end.regs)(14) == (trap.regs)(14)
            &&& (end.sys)(Sys::Sp) == (trap.sys)(Sys::Sp)
            &&& (end.sys)(Sys::SpLimit) == word(trap, area, V8M_SP_LIMIT as int, 4)
            &&& (end.sys)(Sys::Control) == word(trap, area, V8M_CONTROL as int, 4)
            &&& end.mem == back.mem
        }),
{
    lemma_v8m_save(trap, V8M_SAVE as int);
    lemma_v8m_restore(back, V8M_RESTORE as int);
    let area = (back.regs)(0);
    let saved = after_v8m_save(trap);
    let end = after_v8m_restore(back);
    assert forall|r: int| 4 <= r < 12 implies #[trigger] (end.regs)(r) == word(saved, area, r - 4, 4) by {
        assert(word(back, area, r - 4, 4) == word(saved, area, r - 4, 4));
    }
    assert(word(back, area, V8M_SP as int, 4) == word(saved, area, V8M_SP as int, 4));
    assert(word(back, area, V8M_EXC_RETURN as int, 4) == word(saved, area, V8M_EXC_RETURN as int, 4));
    assert(word(back, area, V8M_SP_LIMIT as int, 4) == word(saved, area, V8M_SP_LIMIT as int, 4));
    assert(word(back, area, V8M_CONTROL as int, 4) == word(saved, area, V8M_CONTROL as int, 4));
}

// ---- Lemmas: the state after `n` instructions --------------------------------

proof fn lemma_address(area: int, slot: int, size: int, width: int)
    requires
        area_ok(area, size, width),
        0 <= slot < size,
    ensures
        address(area, slot, width) == area + slot * width,
        address(area, slot, width) % width == 0,
        area <= area + slot * width < area + size * width,
{
    if width == 4 {
        assert((area + slot * 4) % 4 == 0);
    } else {
        assert((area + slot * 8) % 8 == 0);
    }
}

proof fn lemma_slots_differ(area: int, j: int, k: int, width: int)
    requires
        is_word(width),
    ensures
        area + j * width == area + k * width <==> j == k,
{
    if width == 4 {
        assert(area + j * 4 == area + k * 4 <==> j == k);
    } else {
        assert(area + j * 8 == area + k * 8 <==> j == k);
    }
}

proof fn lemma_riscv_save(m: Machine, n: int, width: int)
    requires
        area_ok((m.regs)(31), SAVE_AREA as int, width),
        0 <= n <= RISCV_SAVE,
    ensures
        ({
            let e = run(m, |i: int| riscv_save_op_spec(i), n, 31, width);
            let area = (m.regs)(31);
            &&& e.sys == m.sys
            &&& forall|r: int| r != 1 ==> #[trigger] (e.regs)(r) == (m.regs)(r)
            &&& n <= 30 ==> e.regs == m.regs
            &&& n == 31 ==> (e.regs)(1) == (m.sys)(Sys::Scratch)
            &&& n == 33 ==> (e.regs)(1) == (m.sys)(Sys::Pc)
            &&& n == 35 ==> (e.regs)(1) == (m.sys)(Sys::Status)
            &&& forall|k: int| 1 <= k <= n && k <= 30 ==> #[trigger] word(e, area, k, width) == (m.regs)(k)
            &&& n >= 32 ==> word(e, area, 31, width) == (m.sys)(Sys::Scratch)
            &&& n >= 34 ==> word(e, area, PC as int, width) == (m.sys)(Sys::Pc)
            &&& n >= 36 ==> word(e, area, STATUS as int, width) == (m.sys)(Sys::Status)
            &&& same_outside(e, m, area, SAVE_AREA as int, width)
        }),
    decreases n,
{
    if n > 0 {
        lemma_riscv_save(m, n - 1, width);
        if let Op::Store { slot, .. } = riscv_save_op_spec(n - 1) {
            lemma_address((m.regs)(31), slot as int, SAVE_AREA as int, width);
        }
        let old = run(m, |i: int| riscv_save_op_spec(i), n - 1, 31, width);
        let new = run(m, |i: int| riscv_save_op_spec(i), n, 31, width);
        let area = (m.regs)(31);
        assert(new == step(old, riscv_save_op_spec(n - 1), 31, width));
        if let Op::Store { slot, reg } = riscv_save_op_spec(n - 1) {
            assert(0 <= slot < SAVE_AREA);
            assert forall|k: int| 0 <= k < SAVE_AREA implies #[trigger] word(new, area, k, width) == if k == slot {
                (old.regs)(reg as int)
            } else {
                word(old, area, k, width)
            } by {
                lemma_slots_differ(area, k, slot as int, width);
            }
            assert(area <= area + slot * width < area + SAVE_AREA * width);
        } else {
            assert(new.mem == old.mem);
            assert forall|k: int| #[trigger] word(new, area, k, width) == word(old, area, k, width) by {}
        }
    }
}

proof fn lemma_riscv_restore(m: Machine, n: int, width: int)
    requires
        area_ok((m.regs)(31), SAVE_AREA as int, width),
        0 <= n <= RISCV_RESTORE,
    ensures
        ({
            let e = run(m, |i: int| riscv_restore_op_spec(i), n, 31, width);
            let area = (m.regs)(31);
            &&& e.mem == m.mem
            &&& n < 36 ==> (e.regs)(31) == area
            &&& n == 1 ==> (e.regs)(1) == word(m, area, PC as int, width)
            &&& n >= 2 ==> (e.sys)(Sys::Pc) == word(m, area, PC as int, width)
            &&& n == 3 ==> (e.regs)(1) == word(m, area, STATUS as int, width)
            &&& n >= 4 ==> (e.sys)(Sys::Status) == word(m, area, STATUS as int, width)
            &&& n >= 5 ==> (e.sys)(Sys::Scratch) == area
            &&& forall|r: int| 1 <= r <= n - 5 ==> #[trigger] (e.regs)(r) == word(m, area, r, width)
        }),
    decreases n,
{
    if n > 0 {
        lemma_riscv_restore(m, n - 1, width);
        if let Op::Load { slot, .. } = riscv_restore_op_spec(n - 1) {
            lemma_address((m.regs)(31), slot as int, SAVE_AREA as int, width);
        }
    }
}

proof fn lemma_arm64_save(m: Machine, n: int)
    requires
        area_ok((m.regs)(31), ARM64_SAVE_AREA as int, 8),
        0 <= n <= ARM64_SAVE,
    ensures
        ({
            let e = run(m, |i: int| arm64_save_op_spec(i), n, 31, 8);
            let area = (m.regs)(31);
            &&& e.sys == m.sys
            &&& forall|r: int| r != 0 ==> #[trigger] (e.regs)(r) == (m.regs)(r)
            &&& n <= 31 ==> e.regs == m.regs
            &&& n == 32 ==> (e.regs)(0) == (m.sys)(Sys::Sp)
            &&& n == 34 ==> (e.regs)(0) == (m.sys)(Sys::Pc)
            &&& n == 36 ==> (e.regs)(0) == (m.sys)(Sys::Status)
            &&& n == 38 ==> (e.regs)(0) == (m.sys)(Sys::Thread)
            &&& forall|k: int| 0 <= k < n && k < 31 ==> #[trigger] word(e, area, k, 8) == (m.regs)(k)
            &&& n >= 33 ==> word(e, area, 31, 8) == (m.sys)(Sys::Sp)
            &&& n >= 35 ==> word(e, area, PC as int, 8) == (m.sys)(Sys::Pc)
            &&& n >= 37 ==> word(e, area, STATUS as int, 8) == (m.sys)(Sys::Status)
            &&& n >= 39 ==> word(e, area, THREAD as int, 8) == (m.sys)(Sys::Thread)
            &&& same_outside(e, m, area, ARM64_SAVE_AREA as int, 8)
        }),
    decreases n,
{
    if n > 0 {
        lemma_arm64_save(m, n - 1);
        if let Op::Store { slot, .. } = arm64_save_op_spec(n - 1) {
            lemma_address((m.regs)(31), slot as int, ARM64_SAVE_AREA as int, 8);
        }
        let old = run(m, |i: int| arm64_save_op_spec(i), n - 1, 31, 8);
        let new = run(m, |i: int| arm64_save_op_spec(i), n, 31, 8);
        let area = (m.regs)(31);
        assert(new == step(old, arm64_save_op_spec(n - 1), 31, 8));
        if let Op::Store { slot, reg } = arm64_save_op_spec(n - 1) {
            assert(0 <= slot < ARM64_SAVE_AREA);
            assert forall|k: int| 0 <= k < ARM64_SAVE_AREA implies #[trigger] word(new, area, k, 8) == if k == slot {
                (old.regs)(reg as int)
            } else {
                word(old, area, k, 8)
            } by {
                lemma_slots_differ(area, k, slot as int, 8);
            }
            assert(area <= area + slot * 8 < area + ARM64_SAVE_AREA * 8);
        } else {
            assert(new.mem == old.mem);
            assert forall|k: int| #[trigger] word(new, area, k, 8) == word(old, area, k, 8) by {}
        }
    }
}

proof fn lemma_arm64_restore(m: Machine, n: int)
    requires
        area_ok((m.regs)(31), ARM64_SAVE_AREA as int, 8),
        0 <= n <= ARM64_RESTORE,
    ensures
        ({
            let e = run(m, |i: int| arm64_restore_op_spec(i), n, 31, 8);
            let area = (m.regs)(31);
            &&& e.mem == m.mem
            &&& (e.regs)(31) == area
            &&& n == 1 ==> (e.regs)(0) == word(m, area, 31, 8)
            &&& n >= 2 ==> (e.sys)(Sys::Sp) == word(m, area, 31, 8)
            &&& n == 3 ==> (e.regs)(0) == word(m, area, PC as int, 8)
            &&& n >= 4 ==> (e.sys)(Sys::Pc) == word(m, area, PC as int, 8)
            &&& n == 5 ==> (e.regs)(0) == word(m, area, STATUS as int, 8)
            &&& n >= 6 ==> (e.sys)(Sys::Status) == word(m, area, STATUS as int, 8)
            &&& n == 7 ==> (e.regs)(0) == word(m, area, THREAD as int, 8)
            &&& n >= 8 ==> (e.sys)(Sys::Thread) == word(m, area, THREAD as int, 8)
            &&& forall|r: int| 0 <= r < n - 8 ==> #[trigger] (e.regs)(r) == word(m, area, r, 8)
        }),
    decreases n,
{
    if n > 0 {
        lemma_arm64_restore(m, n - 1);
        if let Op::Load { slot, .. } = arm64_restore_op_spec(n - 1) {
            lemma_address((m.regs)(31), slot as int, ARM64_SAVE_AREA as int, 8);
        }
    }
}

proof fn lemma_v8m_save(m: Machine, n: int)
    requires
        area_ok((m.regs)(0), V8M_SAVE_AREA as int, 4),
        0 <= n <= V8M_SAVE,
    ensures
        ({
            let e = run(m, |i: int| v8m_save_op_spec(i), n, 0, 4);
            let area = (m.regs)(0);
            &&& e.sys == m.sys
            &&& forall|r: int| r != 1 ==> #[trigger] (e.regs)(r) == (m.regs)(r)
            &&& n == 9 ==> (e.regs)(1) == (m.sys)(Sys::Sp)
            &&& forall|k: int| 0 <= k < n && k < 8 ==> #[trigger] word(e, area, k, 4) == (m.regs)(k + 4)
            &&& n >= 10 ==> word(e, area, V8M_SP as int, 4) == (m.sys)(Sys::Sp)
            &&& n >= 11 ==> word(e, area, V8M_EXC_RETURN as int, 4) == (m.regs)(14)
            &&& word(e, area, V8M_SP_LIMIT as int, 4) == word(m, area, V8M_SP_LIMIT as int, 4)
            &&& word(e, area, V8M_CONTROL as int, 4) == word(m, area, V8M_CONTROL as int, 4)
            &&& same_outside(e, m, area, V8M_SAVE_AREA as int, 4)
        }),
    decreases n,
{
    if n > 0 {
        lemma_v8m_save(m, n - 1);
        if let Op::Store { slot, .. } = v8m_save_op_spec(n - 1) {
            lemma_address((m.regs)(0), slot as int, V8M_SAVE_AREA as int, 4);
        }
        let old = run(m, |i: int| v8m_save_op_spec(i), n - 1, 0, 4);
        let new = run(m, |i: int| v8m_save_op_spec(i), n, 0, 4);
        let area = (m.regs)(0);
        assert(new == step(old, v8m_save_op_spec(n - 1), 0, 4));
        if let Op::Store { slot, reg } = v8m_save_op_spec(n - 1) {
            assert(0 <= slot < V8M_SAVE_AREA);
            assert forall|k: int| 0 <= k < V8M_SAVE_AREA implies #[trigger] word(new, area, k, 4) == if k == slot {
                (old.regs)(reg as int)
            } else {
                word(old, area, k, 4)
            } by {
                lemma_slots_differ(area, k, slot as int, 4);
            }
            assert(area <= area + slot * 4 < area + V8M_SAVE_AREA * 4);
        } else {
            assert(new.mem == old.mem);
            assert forall|k: int| #[trigger] word(new, area, k, 4) == word(old, area, k, 4) by {}
        }
    }
}

proof fn lemma_v8m_restore(m: Machine, n: int)
    requires
        area_ok((m.regs)(0), V8M_SAVE_AREA as int, 4),
        0 <= n <= V8M_RESTORE,
    ensures
        ({
            let e = run(m, |i: int| v8m_restore_op_spec(i), n, 0, 4);
            let area = (m.regs)(0);
            &&& e.mem == m.mem
            &&& (e.regs)(0) == area
            &&& forall|r: int| 4 <= r < 4 + n && r < 12 ==> #[trigger] (e.regs)(r) == word(m, area, r - 4, 4)
            &&& n == 9 ==> (e.regs)(1) == word(m, area, V8M_SP_LIMIT as int, 4)
            &&& n >= 10 ==> (e.sys)(Sys::SpLimit) == word(m, area, V8M_SP_LIMIT as int, 4)
            &&& n == 11 ==> (e.regs)(1) == word(m, area, V8M_SP as int, 4)
            &&& n >= 12 ==> (e.sys)(Sys::Sp) == word(m, area, V8M_SP as int, 4)
            &&& n == 13 ==> (e.regs)(1) == word(m, area, V8M_CONTROL as int, 4)
            &&& n >= 14 ==> (e.sys)(Sys::Control) == word(m, area, V8M_CONTROL as int, 4)
            &&& n >= 15 ==> (e.regs)(14) == word(m, area, V8M_EXC_RETURN as int, 4)
        }),
    decreases n,
{
    if n > 0 {
        lemma_v8m_restore(m, n - 1);
        if let Op::Load { slot, .. } = v8m_restore_op_spec(n - 1) {
            lemma_address((m.regs)(0), slot as int, V8M_SAVE_AREA as int, 4);
        }
    }
}

} // verus!
