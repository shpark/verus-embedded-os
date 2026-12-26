//! QEMU `mps2-an505` (Cortex-M33), Secure aliases: CMSDK UART, NVIC and SysTick.
#[path = "semihosting.rs"]
mod semihosting;
pub use semihosting::exit;

const UART_DATA: *mut u32 = 0x5020_0000 as *mut u32;
const UART_STATE: *const u32 = 0x5020_0004 as *const u32;
const UART_CTRL: *mut u32 = 0x5020_0008 as *mut u32;
const UART_BAUDDIV: *mut u32 = 0x5020_0010 as *mut u32;
const STATE_TX_FULL: u32 = 1;
const CTRL_TX_ENABLE: u32 = 1;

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

pub mod irq {
    //! NVIC. The hardware claims and completes interrupts by itself.
    const ISER: *mut u32 = 0xE000_E100 as *mut u32;
    /// Four lines each. Some chips accept only accesses to whole words.
    const IPR: *mut u32 = 0xE000_E400 as *mut u32;

    /// Enable at the lowest priority, which is that of the kernel, so that no
    /// kernel entry preempts another.
    ///
    /// # Safety
    /// Call only before the first task runs, with interrupts off.
    pub unsafe fn enable(line: usize) {
        assert!(line < 128, "no interrupt line {line}");
        let priorities = IPR.add(line / 4);
        priorities.write_volatile(priorities.read_volatile() | 0xff << (line % 4 * 8));
        ISER.add(line / 32).write_volatile(1 << (line % 32));
    }
}

pub mod timer {
    //! SysTick reloads itself, so ticks do not drift. A tick that stays pending
    //! for a whole period absorbs the next one.
    const CSR: *mut u32 = 0xE000_E010 as *mut u32;
    const RVR: *mut u32 = 0xE000_E014 as *mut u32;
    const CVR: *mut u32 = 0xE000_E018 as *mut u32;
    const CSR_ENABLE_TICKINT_CPUCLK: u32 = 0b111;
    const CLOCK_HZ: u64 = 20_000_000;

    /// # Safety
    /// Call once, before the first task runs.
    pub unsafe fn start() {
        RVR.write_volatile((CLOCK_HZ / crate::board::TICK_HZ) as u32 - 1);
        CVR.write_volatile(0);
        CSR.write_volatile(CSR_ENABLE_TICKINT_CPUCLK);
    }

    /// Nothing to do: exception entry cleared the pending bit.
    ///
    /// # Safety
    /// Call only from the SysTick handler.
    pub unsafe fn ack() -> bool {
        true
    }
}
