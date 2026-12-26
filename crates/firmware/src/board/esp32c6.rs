//! ESP32-C6: UART0, SYSTIMER, the interrupt matrix, and an LED. The ROM loads the image and
//! leaves the pins of UART0 as they are at reset. All clocks used here come from the
//! 40 MHz crystal, so the speed of the CPU does not matter.
use core::arch::asm;

const PCR: usize = 0x6009_6000; // clocks and resets
const CLOCK_ENABLE: u32 = 1;
const RESET: u32 = 1 << 1;

/// The interrupt controller. The chip has a second guard for the other devices, which
/// drops writes from U-mode without a trap, but only the PMP keeps tasks away from this.
pub const DEVICE: usize = irq::CONTROLLER;
pub const FAULT_ADDRESS: bool = true;
pub const CORES: usize = 1;
pub const MSIP: usize = 0;

pub mod pmp {
    pub const READ_WRITE_EXECUTE: [u8; 3] = [1, 2, 4];
    /// The chip has no fixed entries, but some boot loaders lock theirs.
    pub const DENY_REST: bool = true;
}

unsafe fn get(address: usize) -> u32 {
    (address as *const u32).read_volatile()
}

unsafe fn set(address: usize, value: u32) {
    (address as *mut u32).write_volatile(value);
}

/// Assume nothing about what ran before: the ROM alone, or also a boot loader.
pub fn init() {
    // SAFETY: called once, with interrupts off.
    unsafe {
        stop_watchdogs();
        // By reset, some interrupts go to handlers in U-mode, which tasks can set.
        asm!("csrw mideleg, zero", "csrw mie, zero");
        // Attributes of memory (PMA) also bind the kernel. Turn all 16 entries off.
        asm!(".set n, 0", ".rept 16", "csrw 0xbc0 + n, zero", ".set n, n + 1", ".endr");
        irq::init();
        uart::init();
        #[cfg(feature = "clock")]
        clock::init();
    }
}

unsafe fn stop_watchdogs() {
    const TIMER_GROUPS: [usize; 2] = [0x6000_8000, 0x6000_9000];
    const LP_WDT: usize = 0x600B_1C00;
    /// Allows writes to the registers of a watchdog. Any other value forbids them.
    const KEY: u32 = 0x50D8_3AA1;
    const CONFIG_UPDATE: u32 = 1 << 22;
    const SUPER_AUTO_FEED: u32 = 1 << 18;

    for group in TIMER_GROUPS {
        set(group + 0x64, KEY);
        set(group + 0x48, 0);
        set(group + 0x48, CONFIG_UPDATE);
        set(group + 0x64, 0);
    }
    set(LP_WDT + 0x18, KEY);
    set(LP_WDT, 0);
    set(LP_WDT + 0x18, 0);
    // The super watchdog cannot be relied on to stop, so the hardware feeds it.
    set(LP_WDT + 0x20, KEY);
    set(LP_WDT + 0x1C, get(LP_WDT + 0x1C) | SUPER_AUTO_FEED);
    set(LP_WDT + 0x20, 0);
}

pub fn putc(b: u8) -> bool {
    // SAFETY: fixed, always-mapped UART registers.
    unsafe {
        let room = uart::unsent() < uart::FIFO_SIZE;
        if room {
            set(uart::FIFO, b as u32);
        }
        room
    }
}

/// The LED of Espressif's ESP32-C6-DevKitC-1, on GPIO8. Other boards may have something
/// else on that pin, so it is left alone until the first call.
pub fn led(on: bool) {
    #[link_section = ".bss.kernel"]
    static mut STARTED: bool = false;
    // SAFETY: fixed registers. Only the kernel gets here, and no kernel entry interrupts another.
    unsafe {
        if !STARTED {
            STARTED = true;
            rmt::init();
        }
        rmt::set_lit(on);
    }
}

/// Report the exit code to `scripts/run-board.py` and stop.
pub fn exit(code: u16) -> ! {
    crate::arch::mask_interrupts();
    crate::println!("\nverus-kernel: exit {code}");
    // SAFETY: only reads UART registers.
    unsafe { uart::flush() };
    loop {
        crate::arch::wait_for_interrupt();
    }
}

/// `LP_AON_STORE2`. It survives the reset in `crash`. ESP-IDF keeps a time there, the ROM nothing.
const KEPT: usize = 0x600B_1008;

/// Or else a PC has loaded the program into RAM.
fn started_from_flash() -> bool {
    /// How the pins were at the last reset. GPIO9 was high if the ROM started from flash.
    /// Seen low after loading into RAM through UART0. Loading by the USB port of the chip is untried.
    const STRAPPING: usize = 0x6009_1038;
    const GPIO9: u32 = 1 << 3;
    // SAFETY: only reads.
    unsafe { get(STRAPPING) & GPIO9 != 0 }
}

/// See `crash.rs`. A program in RAM leaves the count of the one in flash alone.
pub fn forget_crashes() {
    if started_from_flash() {
        // SAFETY: fixed register, which nothing else uses.
        unsafe { set(KEPT, 0) };
    }
}

/// Started from flash, start again. Loaded into RAM by a PC, stop: after a reset, the ROM would
/// wait for the PC.
pub fn crash(code: u16) -> ! {
    const LP_AON_SYS_CFG: usize = 0x600B_1034;
    /// The bit next to it would make the ROM wait for a PC.
    const RESET_SYSTEM: u32 = 1 << 31;
    // SAFETY: fixed registers. Nothing else runs any more.
    unsafe {
        if started_from_flash() {
            let next = crate::crash::next(get(KEPT));
            set(KEPT, next.unwrap_or(0));
            if next.is_some() {
                uart::flush();
                set(LP_AON_SYS_CFG, RESET_SYSTEM);
                loop {
                    core::hint::spin_loop();
                }
            }
        }
    }
    exit(code)
}

/// After a fault while reporting a fault.
#[no_mangle]
extern "C" fn board_abort() -> ! {
    crash(2)
}

/// UART0, and receiving on it by interrupt.
pub mod uart {
    use super::*;
    pub(super) const FIFO: usize = 0x6000_0000;
    const INT_RAW: usize = FIFO + 0x04;
    const INT_ENABLE: usize = FIFO + 0x0C;
    const INT_CLEAR: usize = FIFO + 0x10;
    const CLOCK_DIVIDER: usize = FIFO + 0x14;
    const STATUS: usize = FIFO + 0x1C;
    const CONF0: usize = FIFO + 0x20;
    const CONF1: usize = FIFO + 0x24;
    const STATE: usize = FIFO + 0x70;
    const UPDATE: usize = FIFO + 0x98;
    const PCR_CONF: usize = PCR;
    const PCR_CLOCK: usize = PCR + 0x04;
    const PCR_CLOCK_CRYSTAL: u32 = 1 << 22 | 3 << 20;

    const CRYSTAL_HZ: u32 = 40_000_000;
    const BAUD: u32 = 115_200;
    /// In sixteenths, rounded. The register has the fraction apart, from bit 20 on.
    const DIVIDER: u32 = (CRYSTAL_HZ * 16 + BAUD / 2) / BAUD;
    const CONF0_8N1: u32 = 0b11 << 2 | 1 << 4;
    const CONF0_FIFO_CLOCK: u32 = 1 << 20;
    /// The interrupt for this many bytes received. The threshold is in CONF1.
    const INT_RX: u32 = 1;
    const INT_OVERFLOW: u32 = 1 << 4;
    const CONF0_RX_RESET: u32 = 1 << 22;
    pub(super) const FIFO_SIZE: u32 = 128;
    const SOURCE: usize = 43;
    pub const RX_IRQ: usize = 10;

    pub(super) unsafe fn unsent() -> u32 {
        get(STATUS) >> 16 & 0xff
    }

    /// Wait until the last bit has left.
    pub(super) unsafe fn flush() {
        while unsent() != 0 || get(STATE) >> 4 & 0xf != 0 {
            core::hint::spin_loop();
        }
    }

    pub(super) unsafe fn init() {
        flush(); // what the ROM has to say
        set(PCR_CLOCK, PCR_CLOCK_CRYSTAL);
        set(PCR_CONF, CLOCK_ENABLE | RESET);
        set(PCR_CONF, CLOCK_ENABLE);
        set(CLOCK_DIVIDER, DIVIDER / 16 | (DIVIDER % 16) << 20);
        set(CONF0, CONF0_8N1 | CONF0_FIFO_CLOCK);
        set(CONF1, 1);
        update();
    }

    /// Settings take effect only after this.
    unsafe fn update() {
        set(UPDATE, 1);
        while get(UPDATE) != 0 {}
    }

    /// Interrupt on `RX_IRQ` while there is a byte to `read`.
    pub fn listen() {
        // SAFETY: fixed, always-mapped UART registers.
        unsafe {
            irq::route(SOURCE, RX_IRQ);
            set(INT_ENABLE, INT_RX);
        }
    }

    pub fn read() -> Option<u8> {
        // SAFETY: as above. The interrupt is cleared before looking, so that of a
        // byte that comes afterwards is not cleared with it.
        unsafe {
            set(INT_CLEAR, INT_RX);
            if get(STATUS) & 0xff != 0 {
                return Some(get(FIFO) as u8);
            }
            // Once the FIFO has overflowed, it returns old bytes until it is reset.
            if get(INT_RAW) & INT_OVERFLOW != 0 {
                set(CONF0, CONF0_8N1 | CONF0_FIFO_CLOCK | CONF0_RX_RESET);
                update();
                set(CONF0, CONF0_8N1 | CONF0_FIFO_CLOCK);
                update();
                set(INT_CLEAR, INT_OVERFLOW);
            }
            None
        }
    }
}

#[cfg(feature = "clock")]
pub mod clock {
    //! The timer of group 0, on the crystal divided by 2, which is the least. The group also
    //! has a watchdog, stopped before, so it is not reset here.
    use super::*;
    pub const HZ: u32 = 20_000_000;
    pub const IRQ: usize = 12;
    const SOURCE: usize = 51;
    const GROUP: usize = 0x6000_8000;
    const CONFIG: usize = GROUP;
    const LOW: usize = GROUP + 0x04;
    const HIGH: usize = GROUP + 0x08;
    const UPDATE: usize = GROUP + 0x0C;
    const ALARM_LOW: usize = GROUP + 0x10;
    const ALARM_HIGH: usize = GROUP + 0x14;
    const LOAD_LOW: usize = GROUP + 0x18;
    const LOAD_HIGH: usize = GROUP + 0x1C;
    const LOAD: usize = GROUP + 0x20;
    const INT_ENABLE: usize = GROUP + 0x70;
    const INT_RAW: usize = GROUP + 0x74;
    const INT_CLEAR: usize = GROUP + 0x7C;
    const PCR_CONF: usize = PCR + 0x3C;
    const PCR_CLOCK: usize = PCR + 0x40;
    const PCR_CLOCK_CRYSTAL: u32 = 1 << 22;
    /// Count up, with the divider 2.
    const CONFIG_SET_UP: u32 = 1 << 30 | 2 << 13;
    const CONFIG_RESET_DIVIDER: u32 = 1 << 12;
    const CONFIG_RUN: u32 = 1 << 31;
    const CONFIG_ALARM: u32 = 1 << 10;
    const BIT: u32 = 1;

    pub(super) unsafe fn init() {
        set(PCR_CONF, CLOCK_ENABLE);
        set(PCR_CLOCK, PCR_CLOCK_CRYSTAL);
        set(CONFIG, CONFIG_SET_UP);
        set(CONFIG, CONFIG_SET_UP | CONFIG_RESET_DIVIDER);
        set(LOAD_LOW, uptime());
        set(LOAD_HIGH, 0);
        set(LOAD, 1);
        set(CONFIG, CONFIG_SET_UP | CONFIG_RUN);
        set(INT_CLEAR, BIT);
        set(INT_ENABLE, BIT);
        irq::route(SOURCE, IRQ);
    }

    /// Of the SYSTIMER, which runs since the reset. How long the ROM took to load the image
    /// differs from run to run, and so `now` does too. 0 if the timer does not answer.
    unsafe fn uptime() -> u32 {
        const SYSTIMER_OP: usize = 0x6000_A004;
        const SYSTIMER_LOW: usize = 0x6000_A044;
        set(SYSTIMER_OP, 1 << 30);
        for _ in 0..1000 {
            if get(SYSTIMER_OP) & 1 << 29 != 0 {
                return get(SYSTIMER_LOW);
            }
        }
        0
    }

    unsafe fn read() -> (u32, u32) {
        set(UPDATE, 1 << 31);
        while get(UPDATE) != 0 {}
        (get(LOW), get(HIGH))
    }

    /// Only for the kernel, whose entries do not overlap: nothing may come between the steps.
    pub fn now() -> u32 {
        // SAFETY: only takes a copy of the counter.
        unsafe { read().0 }
    }

    /// Interrupt when `now` is `at`. If that has just passed, it takes a whole round.
    pub fn set_alarm(at: u32) {
        // SAFETY: changes only this alarm.
        unsafe {
            let (low, high) = read();
            set(ALARM_LOW, at);
            set(ALARM_HIGH, high + (at < low) as u32);
            set(CONFIG, CONFIG_SET_UP | CONFIG_RUN | CONFIG_ALARM);
        }
    }

    /// Whether the alarm has gone off since the last call. This ends the interrupt.
    pub fn take_alarm() -> bool {
        // SAFETY: clears only what was seen, for this alarm.
        unsafe {
            let due = get(INT_RAW) & BIT != 0;
            if due {
                set(INT_CLEAR, BIT);
            }
            due
        }
    }

    /// Whatever ran before has set the clock of the CPU, so count its cycles for a
    /// millisecond. Only for the kernel.
    pub fn cpu_hz() -> u32 {
        let (cycles, time);
        // SAFETY: uses only the performance counter, and puts its settings back.
        unsafe {
            let (event, mode): (u32, u32);
            asm!("csrrwi {}, 0x7e0, 1", "csrrwi {}, 0x7e1, 1", out(reg) event, out(reg) mode);
            let count = || {
                let cycles: u32;
                asm!("csrr {}, 0x7e2", out(reg) cycles);
                cycles
            };
            let (start, first) = (now(), count());
            while now().wrapping_sub(start) < HZ / 1000 {}
            (time, cycles) = (now().wrapping_sub(start), count().wrapping_sub(first));
            asm!("csrw 0x7e0, {}", "csrw 0x7e1, {}", in(reg) event, in(reg) mode);
        }
        (cycles as u64 * HZ as u64 / time as u64) as u32
    }
}

pub mod pin {
    //! GPIO18, which has no part in booting, flash, USB or the console.
    use super::*;
    pub const NUMBER: usize = 18;
    pub const IRQ: usize = 11;
    const SOURCE: usize = 30;
    const IO_MUX: usize = 0x6009_0004 + 4 * NUMBER;
    /// Function 1, the GPIO matrix, with the weakest drive (5 mA) and neither pull.
    const IO_MUX_MATRIX: u32 = 1 << 12;
    const IO_MUX_INPUT: u32 = 1 << 9;
    const GPIO: usize = 0x6009_1000;
    const OUT_SET: usize = GPIO + 0x08;
    const OUT_CLEAR: usize = GPIO + 0x0C;
    const ENABLE_SET: usize = GPIO + 0x24;
    const IN: usize = GPIO + 0x3C;
    const STATUS: usize = GPIO + 0x44;
    const STATUS_CLEAR: usize = GPIO + 0x4C;
    const CONFIG: usize = GPIO + 0x74 + 4 * NUMBER;
    const CONFIG_RISING: u32 = 1 << 7;
    const CONFIG_INTERRUPT: u32 = 1 << 13;
    const OUTPUT: usize = GPIO + 0x554 + 4 * NUMBER;
    /// The output is the bit of the GPIO registers, and so is whether it is on.
    const OUTPUT_GPIO: u32 = 128 | 1 << 9;
    const BIT: u32 = 1 << NUMBER;

    /// Low, and no edge pending.
    pub fn start() {
        // SAFETY: fixed, always-mapped registers of this pin.
        unsafe {
            self::set(false);
            super::set(OUTPUT, OUTPUT_GPIO);
            super::set(ENABLE_SET, BIT);
            super::set(IO_MUX, IO_MUX_MATRIX | IO_MUX_INPUT);
            super::set(CONFIG, CONFIG_RISING);
            crate::board::settle();
            take_edge();
            super::set(CONFIG, CONFIG_RISING | CONFIG_INTERRUPT);
            irq::route(SOURCE, IRQ);
        }
    }

    pub fn set(high: bool) {
        // SAFETY: changes only this pin.
        unsafe { super::set(if high { OUT_SET } else { OUT_CLEAR }, BIT) };
    }

    pub fn is_high() -> bool {
        // SAFETY: only reads.
        unsafe { get(IN) & BIT != 0 }
    }

    /// The output goes on without it.
    pub fn connect_input(on: bool) {
        // SAFETY: changes only the pad of this pin.
        unsafe { super::set(IO_MUX, IO_MUX_MATRIX | if on { IO_MUX_INPUT } else { 0 }) };
    }

    /// Whether the pin has risen since the last call. This ends the interrupt.
    pub fn take_edge() -> bool {
        // SAFETY: clears only what was seen, for this pin.
        unsafe {
            let rose = get(STATUS) & BIT != 0;
            if rose {
                super::set(STATUS_CLEAR, BIT);
            }
            rose
        }
    }
}

mod rmt {
    //! The LED is a WS2812: it takes 24 bits, each a pulse whose length is the value, and
    //! shows them after a pause. The RMT sends its memory as pulses. It repeats them forever,
    //! so changing the colour is only a write to that memory: there is nothing to wait for,
    //! the pause is always kept, and the last write wins.
    use super::*;
    const RMT: usize = 0x6000_6000;
    const CONF0: usize = RMT + 0x10;
    const SYS_CONF: usize = RMT + 0x68;
    const MEMORY: usize = RMT + 0x400;
    const PCR_CONF: usize = PCR + 0x2C;
    const PCR_CLOCK: usize = PCR + 0x30;
    const PCR_CLOCK_CRYSTAL: u32 = 1 << 22 | 3 << 20;
    /// Address the memory directly, and keep it and its clock on.
    const SYS_MEMORY_ON: u32 = 1 << 31 | 1 << 3 | 1 << 1 | 1;
    /// One block of memory, low when idle, repeat, and the crystal's clock divided by 2.
    const CONF0_REPEAT: u32 = 1 << 16 | 2 << 8 | 1 << 6 | 1 << 3;
    const CONF0_START: u32 = 1;
    /// Settings take effect only after this.
    const CONF0_UPDATE: u32 = 1 << 24;

    const IO_MUX_GPIO8: usize = 0x6009_0024;
    /// Function 1, the GPIO matrix, with the drive strength that it has at reset.
    const IO_MUX_MATRIX: u32 = 1 << 12 | 2 << 10;
    const GPIO: usize = 0x6009_1000;
    const GPIO_ENABLE_SET: usize = GPIO + 0x24;
    const GPIO8_OUTPUT: usize = GPIO + 0x574;
    /// The output of RMT channel 0, enabled by the GPIO's own bit.
    const OUTPUT_RMT: u32 = 71 | 1 << 9;

    /// High, then low, in units of 50 ns. These times suit the WS2812B and its clones.
    const fn pulse(high: u32, low: u32) -> u32 {
        1 << 15 | high | low << 16
    }
    const ZERO: u32 = pulse(7, 18);
    const ONE: u32 = pulse(14, 11);
    /// Low for 300 us. Newer versions of the LED need 280.
    const PAUSE: u32 = 3000 | 3000 << 16;
    const END: u32 = 0;
    const BITS: usize = 24;
    /// The order is green, red, blue, each from its highest bit. This one is green at 16 of
    /// 255, because the LED is blinding. With only one bit to change, no frame is a mixture.
    const LIT: usize = 3;

    pub(super) unsafe fn init() {
        set(PCR_CLOCK, PCR_CLOCK_CRYSTAL);
        set(PCR_CONF, CLOCK_ENABLE | RESET);
        set(PCR_CONF, CLOCK_ENABLE);
        set(SYS_CONF, get(SYS_CONF) | SYS_MEMORY_ON);
        for bit in 0..BITS {
            set(MEMORY + 4 * bit, ZERO);
        }
        set(MEMORY + 4 * BITS, PAUSE);
        set(MEMORY + 4 * (BITS + 1), END);
        set(GPIO8_OUTPUT, OUTPUT_RMT);
        set(GPIO_ENABLE_SET, 1 << 8);
        set(IO_MUX_GPIO8, IO_MUX_MATRIX);
        set(CONF0, CONF0_REPEAT | CONF0_UPDATE);
        set(CONF0, CONF0_REPEAT | CONF0_START);
    }

    pub(super) unsafe fn set_lit(on: bool) {
        set(MEMORY + 4 * LIT, if on { ONE } else { ZERO });
    }
}

pub mod irq {
    //! The matrix routes each source to a line of the CPU, whose number is the cause of
    //! the trap. The manual describes the line registers at 0x600C5000, but those have no
    //! effect (tried on revision v0.1). These do, and Espressif's own software uses them.
    //! Lines 0, 3, 4 and 7 are the CPU's own, for software and its timer, which is not used. The ROM
    //! uses 1 and 5, so the lines below are others.
    use super::*;
    const MATRIX: usize = 0x6001_0000;
    const SOURCES: usize = 77;
    pub(super) const CONTROLLER: usize = 0x2000_1000;
    const ENABLE: usize = CONTROLLER;
    const EDGE: usize = CONTROLLER + 0x04;
    const PRIORITY: usize = CONTROLLER + 0x10;
    const THRESHOLD: usize = CONTROLLER + 0x90;

    pub(super) unsafe fn init() {
        set(ENABLE, 0);
        set(EDGE, 0);
        set(THRESHOLD, 1);
        for source in 0..SOURCES {
            route(source, 0);
        }
    }

    /// Let `source` raise `line`. Line 0 stands for none.
    pub(super) unsafe fn route(source: usize, line: usize) {
        set(MATRIX + 4 * source, line as u32);
    }

    /// # Safety
    /// Call only before the first task runs, with interrupts off.
    pub unsafe fn enable(line: usize) {
        assert!(matches!(line, 1 | 2 | 5 | 6 | 8..=31), "no interrupt line {line}");
        set(PRIORITY + 4 * line, 1);
        set(ENABLE, get(ENABLE) | 1 << line);
        asm!("fence", "csrs mie, {}", in(reg) 1 << line);
    }

    /// The pending interrupt to handle, if there is one. Then call `complete`.
    ///
    /// # Safety
    /// Call only from the interrupt handler.
    pub unsafe fn claim(cause: usize) -> Option<usize> {
        Some(cause)
    }

    /// The line falls when its device is served. Only wait for the writes to the device,
    /// or it would interrupt once more.
    ///
    /// # Safety
    /// `line` must come from `claim`, and its device must have been served.
    pub unsafe fn complete(_line: usize) {
        asm!("fence");
    }
}

pub mod timer {
    //! SYSTIMER, comparator 0 on counter 0. It repeats by itself, so ticks do not drift.
    //! A tick that stays pending for a whole period absorbs the next one.
    use super::*;
    const SYSTIMER: usize = 0x6000_A000;
    const CONF: usize = SYSTIMER;
    const TARGET_CONF: usize = SYSTIMER + 0x34;
    const TARGET_LOAD: usize = SYSTIMER + 0x50;
    const INT_ENABLE: usize = SYSTIMER + 0x64;
    const INT_RAW: usize = SYSTIMER + 0x68;
    const INT_CLEAR: usize = SYSTIMER + 0x6C;
    const PCR_CONF: usize = PCR + 0x54;
    const PCR_CLOCK: usize = PCR + 0x58;
    const PCR_CLOCK_CRYSTAL: u32 = 1 << 22;
    const COUNTER_ENABLE: u32 = 1 << 30;
    const TARGET_ENABLE: u32 = 1 << 24;
    const PERIODIC: u32 = 1 << 30;
    /// The crystal's clock, divided by 2.5.
    const CLOCK_HZ: u64 = 16_000_000;
    const PERIOD: u32 = (CLOCK_HZ / crate::board::TICK_HZ) as u32;
    const SOURCE: usize = 57;
    /// Below the lines of devices, so that it is served first.
    pub const IRQ: usize = 9;

    /// # Safety
    /// Call once, with interrupts off.
    pub unsafe fn start() {
        set(PCR_CLOCK, PCR_CLOCK_CRYSTAL);
        set(PCR_CONF, CLOCK_ENABLE | RESET);
        set(PCR_CONF, CLOCK_ENABLE);
        set(TARGET_CONF, PERIOD);
        set(TARGET_LOAD, 1);
        set(TARGET_CONF, PERIOD | PERIODIC);
        set(CONF, COUNTER_ENABLE | TARGET_ENABLE);
        set(INT_ENABLE, 1);
        irq::route(SOURCE, IRQ);
        irq::enable(IRQ);
    }

    /// # Safety
    /// Call only from the timer interrupt.
    pub unsafe fn ack() -> bool {
        let due = get(INT_RAW) & 1 != 0;
        if due {
            set(INT_CLEAR, 1); // only what was seen, or a tick could get lost
        }
        due
    }
}
