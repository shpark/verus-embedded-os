//! Exit through Arm semihosting, which QEMU implements.
use core::arch::asm;
#[cfg(target_arch = "aarch64")]
use core::arch::global_asm;

const SYS_EXIT_EXTENDED: usize = 0x20;
const STOPPED_APPLICATION_EXIT: usize = 0x20026;

// Exit with code 2 without using a stack, for a fault while reporting a fault.
#[cfg(target_arch = "aarch64")]
global_asm!(
    r#"
    .section .rodata.board_abort, "a", @progbits
    .balign 8
abort_block:
    .quad 0x20026, 2
    .section .text.board_abort, "ax", @progbits
    .globl board_abort
board_abort:
    mov x0, #0x20
    adrp x1, abort_block
    add x1, x1, :lo12:abort_block
    hlt #0xf000
    b board_abort
"#
);

/// End emulation with an exit code.
pub fn exit(code: u16) -> ! {
    let block = [STOPPED_APPLICATION_EXIT, code as usize];
    // SAFETY: the host reads `block` and stops the machine.
    unsafe {
        #[cfg(target_arch = "aarch64")]
        asm!("hlt #0xf000", in("x0") SYS_EXIT_EXTENDED, in("x1") block.as_ptr());
        #[cfg(target_arch = "arm")]
        asm!("bkpt #0xab", in("r0") SYS_EXIT_EXTENDED, in("r1") block.as_ptr());
    }
    loop {
        core::hint::spin_loop();
    }
}
