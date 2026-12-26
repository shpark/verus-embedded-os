//! CPU architecture layer. Each port provides the same items:
//!
//! - `Context`: the save area of a task, opaque to the rest of the firmware
//! - `unsafe fn init_context(context, stack, entry, privileged)`: prepare a new task
//! - `PROTECTION_UNIT`: the granularity of the memory protection in bytes
//! - `unsafe fn start(first, regions) -> !`: install the trap vector, set up the
//!   memory protection, start the tick, run `first`
//! - `unsafe fn grant_stack(stack)`: replace the last region, the running task's stack
//! - `fn syscall(number, args) -> [usize; 2]`: enter the kernel from a task
//! - `unsafe fn set_result(context, result)`: what `syscall` returns in that task
//! - `unsafe fn pc(context)`: where the task continues
//! - `fn wait_for_interrupt()`: used by the idle task
//! - `fn mask_interrupts()`: used when panicking
//! - boot code that masks interrupts, sets up memory, and calls `kmain`
//! - `SAVE`, `RESTORE`: the programs of `kernel_core::context` as machine code
//! - the assembly code that `selftest` needs
//!
//! Tasks run unprivileged and may access exactly the regions they are given.
//! A port must run each kernel entry to completion with every kernel-entering
//! interrupt masked, save the context of the interrupted task with `SAVE`, clear
//! any exclusive reservation that the CPU keeps for load-linked instructions, and
//! call `tasks::kernel_entry` exactly once per tick, device interrupt, system
//! call or fault of a task. It resumes what that returns, with `RESTORE`, and
//! completes a device interrupt after the call. It must not trust the task's
//! registers, the stack pointer included. A fault inside the kernel must be
//! reported without re-entering it.

pub mod selftest;

/// The assembler directive for one instruction of a program.
macro_rules! instruction {
    ($i:literal) => {
        ".4byte {}"
    };
}

/// The list is 0, 1, 2, ... up to, not including, `len`.
const fn counts_up(list: &[usize], len: usize) -> bool {
    let mut i = 0;
    while i < list.len() && list[i] == i {
        i += 1;
    }
    i == list.len() && i == len
}

/// `global_asm!` with the instructions of `SAVE` and `RESTORE`, whose indices are
/// listed, between the given pieces of assembly.
macro_rules! trap_asm {
    ($entry:literal, [$($s:literal)*], $handler:literal, [$($r:literal)*], $exit:literal $(, $($operand:tt)*)?) => {
        core::arch::global_asm!(
            $entry,
            $(instruction!($s),)*
            $handler,
            $(instruction!($r),)*
            $exit,
            $(const SAVE[$s],)*
            $(const RESTORE[$r],)*
            $($($operand)*)?
        );
        const _: () = assert!($crate::arch::counts_up(&[$($s),*], SAVE.len()) && $crate::arch::counts_up(&[$($r),*], RESTORE.len()));
    };
}

/// A program as machine code.
macro_rules! encode_program {
    ($program:path, $len:expr) => {{
        let mut code = [0; $len];
        let mut i = 0;
        while i < $len {
            code[i] = encode($program(i));
            i += 1;
        }
        code
    }};
}

#[cfg_attr(board = "qemu_virt_sbi", path = "riscv_s/mod.rs")]
#[cfg_attr(all(any(target_arch = "riscv32", target_arch = "riscv64"), not(board = "qemu_virt_sbi")), path = "riscv/mod.rs")]
#[cfg_attr(target_arch = "aarch64", path = "arm64/mod.rs")]
#[cfg_attr(target_arch = "arm", path = "armv8m/mod.rs")]
mod port;
pub use port::*;
