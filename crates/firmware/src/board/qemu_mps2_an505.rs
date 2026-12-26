//! QEMU `mps2-an505` (Cortex-M33), Secure aliases: CMSDK UART, NVIC and SysTick.
#[path = "semihosting.rs"]
mod semihosting;
pub use semihosting::{exit, exit as crash};
#[path = "nvic.rs"]
mod nvic;
pub use nvic::{irq, timer};

pub const CORES: usize = 1;

const UART_DATA: *mut u32 = 0x5020_0000 as *mut u32;
const UART_STATE: *const u32 = 0x5020_0004 as *const u32;
const UART_CTRL: *mut u32 = 0x5020_0008 as *mut u32;
const UART_BAUDDIV: *mut u32 = 0x5020_0010 as *mut u32;
const STATE_TX_FULL: u32 = 1;
const CTRL_TX_ENABLE: u32 = 1;

const CLOCK_HZ: u64 = 20_000_000;
/// As many as the vector table has.
const LINES: usize = 128;

pub const DEVICE: usize = 0xE000_E010; // SysTick

pub fn init() {
    // SAFETY: fixed, always-mapped UART registers.
    unsafe {
        UART_BAUDDIV.write_volatile(16);
        UART_CTRL.write_volatile(CTRL_TX_ENABLE);
    }
}

pub fn putc(b: u8) -> bool {
    // SAFETY: as above.
    unsafe {
        let room = UART_STATE.read_volatile() & STATE_TX_FULL == 0;
        if room {
            UART_DATA.write_volatile(b as u32);
        }
        room
    }
}

/// This machine has no LED.
pub fn led(_on: bool) {}

/// Receiving on the console UART, by interrupt.
pub mod uart {
    use super::*;
    const UART_INTCLEAR: *mut u32 = 0x5020_000C as *mut u32;
    const STATE_RX_FULL: u32 = 1 << 1;
    const CTRL_RX_ENABLE: u32 = 1 << 1;
    const CTRL_RX_INTERRUPT: u32 = 1 << 3;
    const INT_RX: u32 = 1 << 1;
    pub const RX_IRQ: usize = 32;

    /// Interrupt on `RX_IRQ` when a byte arrives. `read` it to end the interrupt.
    pub fn listen() {
        // SAFETY: fixed, always-mapped UART registers.
        unsafe { UART_CTRL.write_volatile(CTRL_TX_ENABLE | CTRL_RX_ENABLE | CTRL_RX_INTERRUPT) };
    }

    pub fn read() -> Option<u8> {
        // SAFETY: as above. The interrupt is cleared before the buffer is freed,
        // so that of the next byte is not cleared with it.
        unsafe {
            if UART_STATE.read_volatile() & STATE_RX_FULL == 0 {
                return None;
            }
            UART_INTCLEAR.write_volatile(INT_RX);
            Some(UART_DATA.read_volatile() as u8)
        }
    }
}
