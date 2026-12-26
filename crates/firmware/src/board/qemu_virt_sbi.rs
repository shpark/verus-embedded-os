//! QEMU `virt` for RV64 under OpenSBI: NS16550A UART, PLIC, SBI timer, test finisher.
//! For the same machine without firmware see `qemu_virt_riscv`.
/// The firmware keeps the other harts.
pub const CORES: usize = 1;

const UART_THR: *mut u8 = 0x1000_0000 as *mut u8;
const UART_LSR: *const u8 = 0x1000_0005 as *const u8;
const LSR_THR_EMPTY: u8 = 1 << 5;
const TIME_HZ: u64 = 10_000_000;
const FINISHER: *mut u32 = 0x10_0000 as *mut u32;

#[path = "sbi_timer.rs"]
pub mod timer;

/// QEMU needs no UART setup.
pub fn init() {}

pub fn putc(b: u8) -> bool {
    // SAFETY: fixed, always-mapped UART registers.
    unsafe {
        let room = UART_LSR.read_volatile() & LSR_THR_EMPTY != 0;
        if room {
            UART_THR.write_volatile(b);
        }
        room
    }
}

/// This machine has no LED.
pub fn led(_on: bool) {}

/// End emulation with an exit code.
pub fn exit(code: u16) -> ! {
    let v = if code == 0 { 0x5555 } else { ((code as u32) << 16) | 0x3333 };
    // SAFETY: fixed, always-mapped finisher register.
    unsafe { FINISHER.write_volatile(v) };
    loop {
        core::hint::spin_loop();
    }
}

pub use exit as crash;

/// After a fault while reporting a fault.
#[no_mangle]
extern "C" fn board_abort() -> ! {
    exit(2)
}

pub const DEVICE: usize = 0x1000_0000; // UART

/// Receiving on the console UART, by interrupt.
pub mod uart {
    const RBR: *const u8 = 0x1000_0000 as *const u8;
    const IER: *mut u8 = 0x1000_0001 as *mut u8;
    const LSR: *const u8 = 0x1000_0005 as *const u8;
    const IER_RECEIVED: u8 = 1;
    const LSR_DATA_READY: u8 = 1;
    pub const RX_IRQ: usize = 10;

    /// Interrupt on `RX_IRQ` while there is a byte to `read`.
    pub fn listen() {
        // SAFETY: fixed, always-mapped UART registers.
        unsafe { IER.write_volatile(IER_RECEIVED) };
    }

    pub fn read() -> Option<u8> {
        // SAFETY: as above.
        unsafe { (LSR.read_volatile() & LSR_DATA_READY != 0).then(|| RBR.read_volatile()) }
    }
}

pub mod irq {
    //! PLIC, the S-mode context of the hart that booted: hart `n` has contexts `2n` for
    //! M-mode and `2n + 1` for S-mode.
    const PRIORITY: *mut u32 = 0x0C00_0000 as *mut u32;
    const ENABLE: usize = 0x0C00_2000;
    const THRESHOLD: usize = 0x0C20_0000;
    const CAUSE_TIMER: usize = 5;

    /// Set by boot code. OpenSBI may choose any hart.
    #[no_mangle]
    #[link_section = ".bss.kernel"]
    static mut BOOT_HART: usize = 0;

    unsafe fn context() -> usize {
        2 * BOOT_HART + 1
    }

    unsafe fn claim_register() -> *mut u32 {
        (THRESHOLD + 0x1000 * context() + 4) as *mut u32
    }

    /// # Safety
    /// Call only before the first task runs, with interrupts off.
    pub unsafe fn enable(line: usize) {
        assert!((1..=95).contains(&line), "no interrupt line {line}");
        PRIORITY.add(line).write_volatile(1);
        let enable = ((ENABLE + 0x80 * context()) as *mut u32).add(line / 32);
        enable.write_volatile(enable.read_volatile() | 1 << (line % 32));
        ((THRESHOLD + 0x1000 * context()) as *mut u32).write_volatile(0);
        core::arch::asm!("csrs sie, {}", in(reg) 1 << 9);
    }

    /// The pending interrupt to handle, if there is one. Then call `complete`.
    ///
    /// # Safety
    /// Call only from the interrupt handler.
    pub unsafe fn claim(cause: usize) -> Option<usize> {
        if cause == CAUSE_TIMER {
            return Some(super::timer::IRQ);
        }
        match claim_register().read_volatile() {
            0 => None,
            line => Some(line as usize),
        }
    }

    /// # Safety
    /// `line` must come from `claim`, and its device must have been served.
    pub unsafe fn complete(line: usize) {
        if line != super::timer::IRQ {
            claim_register().write_volatile(line as u32);
        }
    }
}
