//! The console of the Pico 2 on its own USB port: clocks, memory and interrupt line for
//! `rp2350_usb.rs`, and the LED, which tells how far things have got: it stays
//! on if the clocks do not start, and then blinks as `Console::light` says. When it stops
//! changing, the kernel has stopped.
#[path = "rp2350_usb.rs"]
mod rp2350_usb;

use super::{end_reset, wait_for, write, CLEAR, SET, USB};
use core::mem::MaybeUninit;
use rp2350_usb::{Console, Hardware, BUFFER};

const ACCESSCTRL_USBCTRL: usize = 0x4006_0048;
/// The CPUs and the debugger, in a privileged state. Not the DMA.
const PRIVILEGED_ONLY: u32 = 0xb8;

/// From the registers of the system PLL to those of the USB PLL.
const PLL_USB: usize = 0x8000;
const RESET_PLL_USB: u32 = 1 << 15;
const RESET_USBCTRL: u32 = 1 << 28;
const CLK_USB_CTRL: usize = 0x4001_0060;
const CLK_USB_ENABLE_FROM_PLL_USB: u32 = 1 << 11;
const CLK_USB_DIV: usize = 0x4001_0064;

const GPIO_LED: u32 = 1 << 25;
const GPIO25_CTRL: usize = 0x4002_80CC;
const FUNCTION_SIO: u32 = 5;
const PAD_GPIO25: usize = 0x4003_8068;
const SIO_GPIO_OUT_SET: usize = 0xD000_0018;
const SIO_GPIO_OUT_CLR: usize = 0xD000_0020;
const SIO_GPIO_OE_SET: usize = 0xD000_0038;
/// The machine timer of the RISC-V cores counts microseconds for the Arm cores too.
const SIO_MTIME: usize = 0xD000_01B0;

/// The first of the lines that no device uses.
pub const RX_IRQ: usize = 46;

/// How long to wait at boot for a program that opens the port, in microseconds.
/// Longer than the 5 s that Linux gives a device to answer, so that it can report
/// what goes wrong. After that, output still waits in the buffer as long as there is room.
const BOOT_WAIT: u32 = 25_000_000;

struct Chip;

impl Hardware for Chip {
    fn read(&mut self, offset: usize) -> u32 {
        // SAFETY: the driver uses only offsets within the controller.
        unsafe { ((USB + offset) as *const u32).read_volatile() }
    }

    fn write(&mut self, offset: usize, value: u32) {
        // SAFETY: as above. The controller can access no other memory.
        unsafe { write(USB + offset, value) };
    }

    fn settle(&mut self) {
        // The CPU runs at 150 MHz, and may do two of these at a time.
        // Not `.rept`: the compiler has to know how long the code is.
        for _ in 0..12 {
            // SAFETY: does nothing.
            unsafe { core::arch::asm!("nop") };
        }
    }

    fn micros(&mut self) -> u32 {
        // SAFETY: only reads the time.
        unsafe { (SIO_MTIME as *const u32).read_volatile() }
    }

    fn pend(&mut self) {
        // SAFETY: the line has no other use. Hardware clears the bit when it takes the
        // interrupt, so each call causes at most one.
        unsafe {
            #[cfg(target_arch = "arm")]
            write(0xE000_E200 + RX_IRQ / 32 * 4, 1 << (RX_IRQ % 32)); // ISPR
            #[cfg(target_arch = "riscv32")]
            core::arch::asm!("csrs 0xbe2, {}", in(reg) 1 << (16 + RX_IRQ % 16) | RX_IRQ / 16); // meifa
        }
    }
}

#[link_section = ".bss.kernel"]
static mut OUTPUT: [u8; BUFFER] = [0; BUFFER];
#[link_section = ".bss.kernel"]
static mut CONSOLE: MaybeUninit<Console<Chip>> = MaybeUninit::uninit();
#[link_section = ".bss.kernel"]
static mut STARTED: bool = false;

/// None if the kernel fails before `start`.
fn console() -> Option<&'static mut Console<Chip>> {
    // SAFETY: only the kernel gets here, and no kernel entry interrupts another. The
    // exception is a fault in the driver itself, which then does no more than
    // fill the buffer: see `Console::poll`.
    unsafe { STARTED.then(|| (*(&raw mut CONSOLE)).assume_init_mut()) }
}

/// Turn on the LED. It stays on if the clocks do not start.
///
/// # Safety
/// Call only from `init`.
pub unsafe fn early() {
    end_reset(super::RESET_IO_BANK0 | super::RESET_PADS_BANK0);
    write(SIO_GPIO_OUT_SET, GPIO_LED);
    write(SIO_GPIO_OE_SET, GPIO_LED);
    write(GPIO25_CTRL, FUNCTION_SIO);
    write(PAD_GPIO25 + CLEAR, super::PAD_ISOLATED);
}

/// Connect to the host, and give it some time to open the port.
///
/// # Safety
/// Call only from `init`, once the clocks run.
pub unsafe fn start() {
    // 48 MHz: 12 MHz times 100, divided by 5 and by 5.
    write(super::RESETS_RESET + SET, RESET_PLL_USB | RESET_USBCTRL);
    end_reset(RESET_PLL_USB);
    write(super::PLL_CS + PLL_USB, 1);
    write(super::PLL_FBDIV + PLL_USB, 100);
    write(super::PLL_PWR + PLL_USB + CLEAR, super::PLL_POWER_DOWN);
    wait_for(super::PLL_CS + PLL_USB, super::PLL_LOCK);
    write(super::PLL_PRIM + PLL_USB, 5 << 16 | 5 << 12);
    write(super::PLL_PWR + PLL_USB + CLEAR, super::PLL_POST_DIVIDER_DOWN);
    write(CLK_USB_DIV, super::DIVIDE_BY_ONE);
    write(CLK_USB_CTRL, CLK_USB_ENABLE_FROM_PLL_USB);
    end_reset(RESET_USBCTRL);
    write(ACCESSCTRL_USBCTRL, super::ACCESSCTRL_PASSWORD | PRIVILEGED_ONLY);

    (*(&raw mut CONSOLE)).write(Console::new(Chip, &mut *(&raw mut OUTPUT)));
    STARTED = true;
    if let Some(console) = console() {
        let start = console.hw.micros();
        while !console.ready() && console.hw.micros().wrapping_sub(start) < BOOT_WAIT {
            console.poll();
            show(console);
        }
    }
}

fn show(console: &mut Console<Chip>) {
    let register = if console.light() { SIO_GPIO_OUT_SET } else { SIO_GPIO_OUT_CLR };
    // SAFETY: changes only the LED.
    unsafe { write(register, GPIO_LED) };
}

/// Serve the port. To be called at each timer tick.
pub fn tick() {
    let Some(console) = console() else { return };
    console.tick();
    show(console);
    if console.restart {
        console.restart = false;
        super::exit(124);
    }
}

pub fn putc(byte: u8) -> bool {
    // Without a console, drop the byte: nobody will ever make room.
    console().is_none_or(|console| console.putc(byte))
}

/// Wait until the host has everything, and disconnect.
pub fn flush() {
    if let Some(console) = console() {
        console.close();
    }
}

/// Interrupt on `RX_IRQ` while there are bytes to `read`.
pub fn listen() {
    if let Some(console) = console() {
        console.listen();
    }
}

pub fn read() -> Option<u8> {
    console()?.read()
}
