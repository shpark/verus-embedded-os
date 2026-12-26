//! Exit through Arm semihosting, which QEMU implements.
use core::arch::asm;

const SYS_EXIT_EXTENDED: usize = 0x20;
const STOPPED_APPLICATION_EXIT: usize = 0x20026;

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
