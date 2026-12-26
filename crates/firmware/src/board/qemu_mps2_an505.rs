//! QEMU `mps2-an505` (Cortex-M33), Secure aliases: CMSDK UART and SysTick.
#[path = "semihosting.rs"]
mod semihosting;
pub use semihosting::exit;

const UART_DATA: *mut u32 = 0x5020_0000 as *mut u32;
const UART_STATE: *const u32 = 0x5020_0004 as *const u32;
const UART_CTRL: *mut u32 = 0x5020_0008 as *mut u32;
const UART_BAUDDIV: *mut u32 = 0x5020_0010 as *mut u32;
const STATE_TX_FULL: u32 = 1;
const CTRL_TX_ENABLE: u32 = 1;

pub fn init() {
    // SAFETY: fixed, always-mapped UART registers.
    unsafe {
        UART_BAUDDIV.write_volatile(16);
        UART_CTRL.write_volatile(CTRL_TX_ENABLE);
    }
}

pub fn putc(b: u8) {
    // SAFETY: as above.
    unsafe {
        while UART_STATE.read_volatile() & STATE_TX_FULL != 0 {}
        UART_DATA.write_volatile(b as u32);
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
