//! QEMU virt test finisher: ends emulation with an exit code.
const FINISHER: *mut u32 = 0x10_0000 as *mut u32;

pub fn exit(code: u16) -> ! {
    let v = if code == 0 { 0x5555 } else { ((code as u32) << 16) | 0x3333 };
    // SAFETY: fixed, always-mapped finisher register on QEMU virt.
    unsafe { FINISHER.write_volatile(v) };
    loop {
        core::hint::spin_loop();
    }
}
