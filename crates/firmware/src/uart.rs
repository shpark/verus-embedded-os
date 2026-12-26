//! Polled output on the QEMU virt NS16550A UART.
use core::fmt;

const THR: *mut u8 = 0x1000_0000 as *mut u8;
const LSR: *const u8 = 0x1000_0005 as *const u8;
const LSR_THR_EMPTY: u8 = 1 << 5;

pub struct Uart;

impl fmt::Write for Uart {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            // SAFETY: fixed, always-mapped UART registers on QEMU virt; single hart.
            unsafe {
                while LSR.read_volatile() & LSR_THR_EMPTY == 0 {}
                THR.write_volatile(b);
            }
        }
        Ok(())
    }
}
