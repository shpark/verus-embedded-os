//! Raspberry Pi Pico 2 (RP2350), on either kind of core: Cortex-M33 in Secure state, or
//! Hazard3 (RISC-V). UART0 on GPIO0 (out) and GPIO1 (in), 115200 baud. The boot ROM
//! enters with every peripheral in reset but those that it uses, and leaves core 1
//! asleep in the ROM, where tasks cannot reach what would wake it.
//!
//! The LED is on GPIO25, lit while the pin is high. (On a Pico 2 W the radio chip has it.)
//!
//! With the feature `pico2-usb` the console is a serial port on the USB connector instead.
#![cfg_attr(feature = "pico2-usb", allow(dead_code))] // UART0
#[cfg(not(feature = "pico2-usb"))]
#[path = "pl011.rs"]
pub mod uart;
#[cfg(feature = "pico2-usb")]
#[path = "pico2_usb.rs"]
pub mod uart;

/// Without a console yet, drop the byte: a crash may come first.
pub fn putc(byte: u8) -> bool {
    !console_runs() || uart::putc(byte)
}

/// While UART0 is in reset, to read its registers is a fault. The USB console knows by itself.
fn console_runs() -> bool {
    // SAFETY: only reads.
    cfg!(feature = "pico2-usb") || unsafe { (RESETS_DONE as *const u32).read_volatile() } & RESET_UART0 != 0
}

#[cfg(target_arch = "arm")]
#[path = "nvic.rs"]
mod nvic;
#[cfg(target_arch = "arm")]
pub use nvic::irq;
#[cfg(target_arch = "arm")]
pub use nvic::timer as system_timer;

#[cfg(target_arch = "riscv32")]
#[path = "mtimer.rs"]
pub mod system_timer;

#[cfg(not(feature = "pico2-usb"))]
pub use system_timer as timer;
/// The tick also serves the USB port.
#[cfg(feature = "pico2-usb")]
pub mod timer {
    pub use super::system_timer::*;

    /// # Safety
    /// Call only from the timer interrupt.
    pub unsafe fn ack() -> bool {
        super::uart::tick();
        super::system_timer::ack()
    }
}

const LINES: usize = 52;
const UART: usize = 0x4007_0000;
const UART_IRQ: usize = 33;
const UART_IBRD: usize = UART + 0x24;
const UART_FBRD: usize = UART + 0x28;

/// The kernel leaves the second core in the boot ROM.
pub const CORES: usize = 1;
pub const DEVICE: usize = if cfg!(feature = "pico2-usb") { USB } else { UART };
/// The memory of the USB controller, followed by its registers.
const USB: usize = 0x5010_0000;

/// Most registers have an alias that sets the bits written to it, and one that clears them.
const SET: usize = 0x2000;
const CLEAR: usize = 0x3000;

const SYSCFG_AUXCTRL: usize = 0x4000_8014;
const POWMAN_OFF_CLK_REF: u32 = 1;

const CLK_REF_CTRL: usize = 0x4001_0030;
const CLK_REF_FROM_XOSC: u32 = 2;
const CLK_REF_DIV: usize = 0x4001_0034;
const CLK_REF_SELECTED: usize = 0x4001_0038;
const CLK_SYS_CTRL: usize = 0x4001_003C;
/// Else from clk_ref. The other source is the PLL if the rest of the register is 0.
const CLK_SYS_FROM_AUX: u32 = 1;
const CLK_SYS_SELECTED: usize = 0x4001_0044;
const CLK_PERI_CTRL: usize = 0x4001_0048;
const CLK_PERI_ENABLE_FROM_XOSC: u32 = 1 << 11 | 4 << 5;
const DIVIDE_BY_ONE: u32 = 1 << 16;

const PSM_WDSEL: usize = 0x4001_8008;
const PSM_ALL_BUT_PROC_COLD: u32 = 0x01ff_fffe;

const RESETS_RESET: usize = 0x4002_0000;
const RESETS_DONE: usize = 0x4002_0008;
const RESET_IO_BANK0: u32 = 1 << 6;
const RESET_PADS_BANK0: u32 = 1 << 9;
const RESET_PLL_SYS: u32 = 1 << 14;
const RESET_SYSCFG: u32 = 1 << 20;
const RESET_UART0: u32 = 1 << 26;

const GPIO0_CTRL: usize = 0x4002_8004;
const GPIO1_CTRL: usize = 0x4002_800C;
const FUNCTION_UART: u32 = 2;

const GPIO25_CTRL: usize = 0x4002_80CC;
/// The pin follows the SIO registers below.
const FUNCTION_SIO: u32 = 5;

const PAD_GPIO0: usize = 0x4003_8004;
const PAD_GPIO1: usize = 0x4003_8008;
const PAD_GPIO25: usize = 0x4003_8068;
const PAD_ISOLATED: u32 = 1 << 8;
const PAD_INPUT: u32 = 1 << 6;
const PAD_PULL_UP: u32 = 1 << 3;
const PAD_SCHMITT: u32 = 1 << 1;

const XOSC_CTRL: usize = 0x4004_8000;
const XOSC_1_TO_15_MHZ: u32 = 0xaa0;
const XOSC_ENABLE: u32 = 0xfab << 12;
const XOSC_STATUS: usize = 0x4004_8004;
const XOSC_STABLE: u32 = 1 << 31;
const XOSC_STARTUP: usize = 0x4004_800C;

const PLL_CS: usize = 0x4005_0000;
const PLL_LOCK: u32 = 1 << 31;
const PLL_PWR: usize = 0x4005_0004;
const PLL_POWER_DOWN: u32 = 1 | 1 << 5;
const PLL_POST_DIVIDER_DOWN: u32 = 1 << 3;
const PLL_FBDIV: usize = 0x4005_0008;
const PLL_PRIM: usize = 0x4005_000C;

const ACCESSCTRL_ROM: usize = 0x4006_0014;
const ACCESSCTRL_PASSWORD: u32 = 0xacce << 16;
/// All but NSP and NSU: accesses from Non-secure state and from U-mode.
const NOT_FOR_NON_SECURE: u32 = 0xfc;

const WATCHDOG_CTRL: usize = 0x400D_8000;
const WATCHDOG_ENABLE: u32 = 1 << 30;
const WATCHDOG_LOAD: usize = 0x400D_8004;
#[cfg(feature = "pico2-flash")]
const WATCHDOG_SCRATCH0: usize = 0x400D_800C;
const WATCHDOG_SCRATCH2: usize = 0x400D_8014;

/// Control registers of tick generators, each followed by the length of its tick.
const TICKS_WATCHDOG: usize = 0x4010_8030;
const TICKS_RISCV: usize = 0x4010_803C;

const SIO_GPIO_OUT_SET: usize = 0xD000_0018;
const SIO_GPIO_OUT_CLR: usize = 0xD000_0020;
const SIO_GPIO_OE_SET: usize = 0xD000_0038;
const GPIO_LED: u32 = 1 << 25;

const XOSC_MHZ: u32 = 12;
/// The clock of the CPU: from 12 MHz times 125, divided by 5 and by 2.
#[cfg(target_arch = "arm")]
const CLOCK_HZ: u64 = 150_000_000;

unsafe fn write(register: usize, value: u32) {
    (register as *mut u32).write_volatile(value);
}

unsafe fn wait_for(register: usize, bits: u32) {
    while (register as *const u32).read_volatile() & bits != bits {}
}

unsafe fn end_reset(blocks: u32) {
    write(RESETS_RESET + CLEAR, blocks);
    wait_for(RESETS_DONE, blocks);
}

/// The CPU on the PLL at 150 MHz, and what must keep time on the 12 MHz crystal.
unsafe fn start_clocks() {
    write(XOSC_CTRL, XOSC_1_TO_15_MHZ);
    write(XOSC_STARTUP, XOSC_MHZ * 1000 / 256 + 1); // 1 ms, in units of 256 cycles
    write(XOSC_CTRL + SET, XOSC_ENABLE);
    wait_for(XOSC_STATUS, XOSC_STABLE);

    write(CLK_SYS_CTRL + CLEAR, CLK_SYS_FROM_AUX); // off the PLL, should it be running
    wait_for(CLK_SYS_SELECTED, 1);
    write(CLK_REF_CTRL, CLK_REF_FROM_XOSC);
    wait_for(CLK_REF_SELECTED, 1 << CLK_REF_FROM_XOSC);
    write(CLK_REF_DIV, DIVIDE_BY_ONE); // newer boot ROMs change it

    write(RESETS_RESET + SET, RESET_PLL_SYS);
    end_reset(RESET_PLL_SYS);
    write(PLL_CS, 1);
    write(PLL_FBDIV, 125);
    write(PLL_PWR + CLEAR, PLL_POWER_DOWN);
    wait_for(PLL_CS, PLL_LOCK);
    write(PLL_PRIM, 5 << 16 | 2 << 12);
    write(PLL_PWR + CLEAR, PLL_POST_DIVIDER_DOWN);
    write(CLK_SYS_CTRL, 0);
    write(CLK_SYS_CTRL + SET, CLK_SYS_FROM_AUX);
    wait_for(CLK_SYS_SELECTED, 1 << CLK_SYS_FROM_AUX);
    write(CLK_PERI_CTRL, CLK_PERI_ENABLE_FROM_XOSC);

    start_ticks(TICKS_WATCHDOG);
    start_ticks(TICKS_RISCV);
}

/// One tick each microsecond.
unsafe fn start_ticks(generator: usize) {
    write(generator, 0);
    write(generator + 4, XOSC_MHZ);
    write(generator, 1);
}

pub fn init() {
    // SAFETY: fixed registers, used in the order of the datasheet. Nothing else runs yet.
    unsafe {
        write(WATCHDOG_CTRL + CLEAR, WATCHDOG_ENABLE);
        // It shows how far things have got, and stays on if the clocks do not start.
        #[cfg(feature = "pico2-usb")]
        start_led(true);
        start_clocks();
        // The boot ROM is the only code outside of the image, and runs in Non-secure
        // state too, where the MPU regions of tasks do not count.
        write(ACCESSCTRL_ROM, ACCESSCTRL_PASSWORD | NOT_FOR_NON_SECURE);

        #[cfg(feature = "clock")]
        clock::init();
        #[cfg(feature = "pico2-usb")]
        uart::start();
        #[cfg(not(feature = "pico2-usb"))]
        start_uart();
    }
}

/// The pad comes last, so that the pin starts out as wanted. Can be repeated.
unsafe fn start_led(on: bool) {
    end_reset(RESET_IO_BANK0 | RESET_PADS_BANK0);
    set_led(on);
    write(SIO_GPIO_OE_SET, GPIO_LED);
    write(GPIO25_CTRL, FUNCTION_SIO);
    write(PAD_GPIO25 + CLEAR, PAD_ISOLATED);
}

fn set_led(on: bool) {
    // SAFETY: changes only the LED.
    unsafe { write(if on { SIO_GPIO_OUT_SET } else { SIO_GPIO_OUT_CLR }, GPIO_LED) };
}

pub fn led(on: bool) {
    #[cfg(feature = "pico2-usb")]
    uart::give_up_led();
    // SAFETY: fixed registers, which only the kernel uses.
    unsafe { start_led(on) };
}

#[cfg(feature = "clock")]
pub mod clock {
    //! TIMER0, counting cycles of the CPU, and its alarm 1.
    use super::*;
    pub const HZ: u32 = 150_000_000;
    pub const IRQ: usize = 1; // TIMER0_IRQ_1
    const TIMER0: usize = 0x400B_0000;
    const ALARM1: usize = TIMER0 + 0x14;
    const NOW: usize = TIMER0 + 0x28;
    const SOURCE: usize = TIMER0 + 0x38;
    const RAW: usize = TIMER0 + 0x3C;
    const ENABLE: usize = TIMER0 + 0x40;
    const SOURCE_CPU: u32 = 1;
    const BIT: u32 = 1 << 1;
    const RESET_TIMER0: u32 = 1 << 23;

    pub(super) unsafe fn init() {
        write(RESETS_RESET + SET, RESET_TIMER0);
        end_reset(RESET_TIMER0);
        write(SOURCE, SOURCE_CPU);
        write(ENABLE, BIT);
    }

    pub fn now() -> u32 {
        // SAFETY: only reads.
        unsafe { (NOW as *const u32).read_volatile() }
    }

    /// Interrupt when `now` is `at`. If that has just passed, it takes a whole round.
    pub fn set_alarm(at: u32) {
        // SAFETY: changes only this alarm.
        unsafe { write(ALARM1, at) };
    }

    /// Whether the alarm has gone off since the last call. This ends the interrupt.
    pub fn take_alarm() -> bool {
        // SAFETY: clears only what was seen, for this alarm.
        unsafe {
            let due = (RAW as *const u32).read_volatile() & BIT != 0;
            if due {
                write(RAW, BIT);
            }
            due
        }
    }

    /// As configured, not measured. Only for the kernel.
    pub fn cpu_hz() -> u32 {
        HZ
    }
}

pub mod pin {
    //! GPIO15, driven through SIO.
    use super::*;
    pub const NUMBER: usize = 15;
    pub const IRQ: usize = 21; // IO_IRQ_BANK0
    const CTRL: usize = 0x4002_8004 + 8 * NUMBER;
    const PAD: usize = 0x4003_8004 + 4 * NUMBER;
    /// Four bits for each pin, eight pins in a register.
    const RAW: usize = 0x4002_8230 + 4 * (NUMBER / 8);
    const ENABLE: usize = 0x4002_8248 + 4 * (NUMBER / 8);
    const ROSE: u32 = 1 << (4 * (NUMBER % 8) + 3);
    const SIO_GPIO_IN: usize = 0xD000_0004;
    const BIT: u32 = 1 << NUMBER;

    /// Low, and no edge pending.
    pub fn start() {
        // SAFETY: fixed registers, and `init` has ended the reset of these blocks.
        unsafe {
            set(false);
            write(SIO_GPIO_OE_SET, BIT);
            write(CTRL, FUNCTION_SIO);
            // The weakest drive (2 mA), and neither pull.
            write(PAD, PAD_INPUT | PAD_SCHMITT);
        }
        crate::board::settle();
        take_edge();
        // SAFETY: as above.
        unsafe { write(ENABLE + SET, ROSE) };
    }

    pub fn set(high: bool) {
        // SAFETY: changes only this pin.
        unsafe { write(if high { SIO_GPIO_OUT_SET } else { SIO_GPIO_OUT_CLR }, BIT) };
    }

    pub fn is_high() -> bool {
        // SAFETY: only reads.
        unsafe { (SIO_GPIO_IN as *const u32).read_volatile() & BIT != 0 }
    }

    /// The output goes on without it.
    pub fn connect_input(on: bool) {
        // SAFETY: changes only the pad of this pin.
        unsafe { write(PAD + if on { SET } else { CLEAR }, PAD_INPUT) };
    }

    /// Whether the pin has risen since the last call. This ends the interrupt.
    pub fn take_edge() -> bool {
        // SAFETY: clears only what was seen, for this pin.
        unsafe {
            let rose = (RAW as *const u32).read_volatile() & ROSE != 0;
            if rose {
                write(RAW, ROSE);
            }
            rose
        }
    }
}

#[cfg(not(feature = "pico2-usb"))]
unsafe fn start_uart() {
    write(RESETS_RESET + SET, RESET_UART0); // a debugger may have left it running
    end_reset(RESET_IO_BANK0 | RESET_PADS_BANK0 | RESET_UART0);
    // 12 MHz / (16 * 115200) = 6 + 33/64
    write(UART_IBRD, 6);
    write(UART_FBRD, 33);
    uart::enable();
    write(GPIO0_CTRL, FUNCTION_UART);
    write(GPIO1_CTRL, FUNCTION_UART);
    // Pulled up, an open input is an idle line.
    write(PAD_GPIO1, PAD_ISOLATED | PAD_INPUT | PAD_PULL_UP | PAD_SCHMITT);
    write(PAD_GPIO0 + CLEAR, PAD_ISOLATED);
    write(PAD_GPIO1 + CLEAR, PAD_ISOLATED);
}

/// Report the exit code and restart in the boot ROM's USB mode (BOOTSEL), where
/// `picotool` can load the next image. That mode erases all RAM, but still tells the
/// second parameter of the restart, so the code can be read over USB as well.
pub fn exit(code: u16) -> ! {
    /// Tells an exit code from the 0 that is there otherwise.
    const EXIT_CODE: u32 = 0x7665 << 16;
    const MAGIC: u32 = 0xb007_c0d3;
    const BOOTSEL: u32 = 2;
    // The task that ran last may not have finished its line.
    crate::println!("\nverus-kernel: exit {code}");
    restart([0, EXIT_CODE | code as u32, MAGIC, MAGIC ^ MAGIC.wrapping_neg(), BOOTSEL, MAGIC])
}

/// From flash, start again. Otherwise the image is only in RAM, which a restart erases.
pub fn crash(code: u16) -> ! {
    #[cfg(feature = "pico2-flash")]
    // SAFETY: fixed register, which the boot ROM leaves alone.
    unsafe {
        let next = crate::crash::next((WATCHDOG_SCRATCH0 as *const u32).read_volatile());
        write(WATCHDOG_SCRATCH0, next.unwrap_or(0));
        if next.is_some() {
            restart([0; 6]);
        }
    }
    exit(code)
}

/// See `crash.rs`.
#[cfg(feature = "pico2-flash")]
pub fn forget_crashes() {
    // SAFETY: as in `crash`.
    unsafe { write(WATCHDOG_SCRATCH0, 0) };
}

/// By the watchdog, with these words for the boot ROM. All 0 stands for a normal start.
fn restart(words: [u32; 6]) -> ! {
    if console_runs() {
        uart::flush();
    }
    // SAFETY: fixed registers. These are the steps of `reboot` in the boot ROM.
    unsafe {
        write(WATCHDOG_CTRL, 0);
        write(PSM_WDSEL, PSM_ALL_BUT_PROC_COLD);
        for (i, value) in words.into_iter().enumerate() {
            write(WATCHDOG_SCRATCH2 + 4 * i, value);
        }
        start_ticks(TICKS_WATCHDOG); // not running yet after a fault early in `init`
        write(WATCHDOG_LOAD, 1000); // microseconds
        end_reset(RESET_SYSCFG);
        write(SYSCFG_AUXCTRL + SET, POWMAN_OFF_CLK_REF);
        write(WATCHDOG_CTRL, WATCHDOG_ENABLE);
    }
    loop {
        core::hint::spin_loop();
    }
}

// The block by which the boot ROM recognises an image: its type, where to start, and
// the length of both in words. The last but one word links the block to itself.
#[cfg(target_arch = "arm")]
core::arch::global_asm!(
    r#"
    .section .image_def, "a", %progbits
    .balign 4
    .word 0xffffded3
    .word 0x10210142            @ executable, Arm, Secure
    .word 0x00000203, vectors
    .word 0x000003ff, 0
    .word 0xab123579
"#
);
#[cfg(target_arch = "riscv32")]
core::arch::global_asm!(
    r#"
    .section .image_def, "a", @progbits
    .balign 4
    .word 0xffffded3
    .word 0x11010142            # executable, RISC-V
    .word 0x00000344, _start, __stack_top
    .word 0x000004ff, 0
    .word 0xab123579
"#
);

#[cfg(target_arch = "riscv32")]
pub use hazard3::*;

#[cfg(target_arch = "riscv32")]
mod hazard3 {
    pub(super) const MTIME: usize = 0xD000_01B0;
    pub(super) const MTIMECMP: usize = 0xD000_01B8;
    pub(super) const MTIME_HZ: u64 = 1_000_000;

    pub const MSIP: usize = 0;
    /// `mtval` is always 0.
    pub const FAULT_ADDRESS: bool = false;

    pub mod pmp {
        /// The wrong way round: erratum RP2350-E6.
        pub const READ_WRITE_EXECUTE: [u8; 3] = [4, 2, 1];
        /// Fixed entries 8 to 10 open the ROM, the peripherals and SIO to U-mode.
        pub const DENY_REST: bool = true;
    }

    /// After a fault while reporting a fault.
    #[no_mangle]
    extern "C" fn board_abort() -> ! {
        super::crash(2)
    }

    pub mod irq {
        //! Xh3irq, the interrupt controller in the CPU. All lines have the same priority.
        use core::arch::asm;

        /// # Safety
        /// Call only before the first task runs, with interrupts off.
        pub unsafe fn enable(line: usize) {
            assert!(line < super::super::LINES, "no interrupt line {line}");
            // meiea: 16 bits of the array of lines, and which 16. Then mie.MEIE.
            asm!("csrs 0xbe0, {}", "csrs mie, {}", in(reg) 1 << (16 + line % 16) | line / 16, in(reg) 1 << 11);
        }

        /// The pending interrupt to handle, if there is one. Then call `complete`.
        ///
        /// # Safety
        /// Call only from the interrupt handler.
        pub unsafe fn claim(cause: usize) -> Option<usize> {
            if cause == 7 {
                return Some(super::super::timer::IRQ);
            }
            let next: usize;
            asm!("csrr {}, 0xbe4", out(reg) next); // meinext
            (next >> 31 == 0).then_some(next >> 2 & 0x1ff)
        }

        /// Nothing to do: a line falls once its device has been served.
        ///
        /// # Safety
        /// None. The other boards have to complete interrupts.
        pub unsafe fn complete(_line: usize) {}
    }
}
