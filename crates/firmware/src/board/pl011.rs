//! PL011 UART at the address `UART` and with the interrupt line `UART_IRQ` of the
//! board that includes this. The board sets the baud rate, if there is one.
use super::UART;

const DR: *mut u32 = UART as *mut u32;
const FR: *const u32 = (UART + 0x18) as *const u32;
const LCR_H: *mut u32 = (UART + 0x2C) as *mut u32;
const CR: *mut u32 = (UART + 0x30) as *mut u32;
const IFLS: *mut u32 = (UART + 0x34) as *mut u32;
const IMSC: *mut u32 = (UART + 0x38) as *mut u32;
const FR_BUSY: u32 = 1 << 3;
const FR_RXFE: u32 = 1 << 4;
const FR_TXFF: u32 = 1 << 5;
/// 8 bits, no parity, with FIFOs.
const LCR_H_8N1_FIFO: u32 = 0b11 << 5 | 1 << 4;
const CR_UARTEN_TXE_RXE: u32 = 1 | 1 << 8 | 1 << 9;
/// Interrupt when the FIFO is an eighth full, or not empty while the line is idle.
const IFLS_EIGHTH: u32 = 0;
const IMSC_RXIM_RTIM: u32 = 1 << 4 | 1 << 6;

pub const RX_IRQ: usize = super::UART_IRQ;

/// Start the UART. A new baud rate takes effect here.
pub fn enable() {
    // SAFETY: fixed, always-mapped UART registers.
    unsafe {
        LCR_H.write_volatile(LCR_H_8N1_FIFO);
        IFLS.write_volatile(IFLS_EIGHTH);
        CR.write_volatile(CR_UARTEN_TXE_RXE);
    }
}

pub fn putc(b: u8) -> bool {
    // SAFETY: as above.
    unsafe {
        let room = FR.read_volatile() & FR_TXFF == 0;
        if room {
            DR.write_volatile(b as u32);
        }
        room
    }
}

/// Wait until everything has been sent.
#[allow(dead_code)] // not every board needs it
pub fn flush() {
    // SAFETY: as above.
    while unsafe { FR.read_volatile() } & FR_BUSY != 0 {}
}

/// Interrupt on `RX_IRQ` while there are bytes to `read`.
pub fn listen() {
    // SAFETY: as above.
    unsafe { IMSC.write_volatile(IMSC_RXIM_RTIM) };
}

pub fn read() -> Option<u8> {
    // SAFETY: as above.
    unsafe { (FR.read_volatile() & FR_RXFE == 0).then(|| DR.read_volatile() as u8) }
}
