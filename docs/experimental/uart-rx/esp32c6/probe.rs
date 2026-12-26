//! Does the ESP32-C6 behave as the model in ../uart_rx.rs says? Runs from RAM.
//! UART1 is looped back to itself inside the chip, so no pin is used. UART0 reports.
#![no_std]
#![no_main]
use core::arch::{asm, global_asm};
use core::fmt::Write;
use core::ptr::{read_volatile, write_volatile};

global_asm!(
    r#"
.section .text.init, "ax"
.globl _start
_start:
    csrci mstatus, 8
    csrw mie, zero
    csrw mideleg, zero
    la sp, __stack
    la t0, vectors
    csrw mtvec, t0
    call main
.text
.option norvc
.balign 256
vectors:
    .rept 32
    j trap
    .endr
trap:                       # note the cause, and stay out from now on
    csrw mscratch, t0
    csrr t0, mcause
    csrw mie, zero
    sw t1, -4(sp)
    la t1, CAUSE
    sw t0, 0(t1)
    lw t1, -4(sp)
    csrr t0, mscratch
    mret

# user_fetch(address): run one instruction in U-mode, and return the cause of the trap
.globl user_fetch
user_fetch:
    csrr t1, mtvec
    la t0, 1f
    csrw mtvec, t0
    csrw mepc, a0
    li t0, 0x1880           # MPP and MPIE: to U-mode, with interrupts off
    csrc mstatus, t0
    mret
.balign 256
1:  csrr a0, mcause
    csrw mtvec, t1
    ret
"#
);

#[no_mangle]
static mut CAUSE: u32 = 0;

fn get(a: usize) -> u32 {
    unsafe { read_volatile(a as *const u32) }
}
fn set(a: usize, v: u32) {
    unsafe { write_volatile(a as *mut u32, v) }
}

struct Console;
impl Write for Console {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for b in s.bytes() {
            while get(0x6000_001C) >> 16 & 0xff > 100 {}
            set(0x6000_0000, b as u32);
        }
        Ok(())
    }
}
macro_rules! say { ($($a:tt)*) => { { let _ = writeln!(Console, $($a)*); } } }

#[panic_handler]
fn panic(i: &core::panic::PanicInfo) -> ! {
    say!("\nPANIC {i}\nverus-kernel: exit 1");
    loop {}
}

const UART1: usize = 0x6000_1000;
const FIFO: usize = UART1;
const RAW: usize = UART1 + 0x04;
const CLEAR: usize = UART1 + 0x10;
const DIVIDER: usize = UART1 + 0x14;
const STATUS: usize = UART1 + 0x1C;
const CONF0: usize = UART1 + 0x20;
const CONF1: usize = UART1 + 0x24;
const UPDATE: usize = UART1 + 0x98;
const PCR: usize = 0x6009_6000;
const RX: u32 = 1;
const OVERFLOW: u32 = 1 << 4;

fn raw() -> u32 {
    get(RAW) & RX
}
fn waiting() -> u32 {
    get(STATUS) & 0xff
}
fn take() -> u8 {
    get(FIFO) as u8
}
fn clear() {
    set(CLEAR, RX | OVERFLOW);
    unsafe { asm!("fence") };
}
fn pause(n: u32) {
    for _ in 0..n {
        unsafe { asm!("nop") };
    }
}
/// Ends when the byte has arrived, or was lost.
fn send(b: u8) {
    set(FIFO, b as u32);
    pause(2000); // a byte takes 10 us, this at least 40 us at 40 MHz
}

fn setup(threshold: u32) {
    set(PCR + 0x10, 1 << 22 | 3 << 20); // the 40 MHz crystal
    set(PCR + 0x0C, 1 | 1 << 1);
    set(PCR + 0x0C, 1);
    set(DIVIDER, 40); // 1 Mbaud
    let conf0 = 0b11 << 2 | 1 << 4 | 1 << 12 | 1 << 20; // 8N1, loopback, clock on
    set(CONF0, conf0 | 0b11 << 22);
    set(CONF1, threshold);
    set(UPDATE, 1);
    while get(UPDATE) != 0 {}
    set(CONF0, conf0);
    set(UPDATE, 1);
    while get(UPDATE) != 0 {}
    pause(4000);
    while waiting() != 0 {
        take();
    }
    clear();
}

fn questions() {
    setup(1);
    say!("idle: raw={} waiting={}", raw(), waiting());
    send(b'a');
    say!("one byte, threshold 1: raw={} waiting={}", raw(), waiting());
    clear();
    let at_once = raw();
    pause(40_000);
    say!("cleared while it waits: raw={at_once}, 1 ms later raw={} waiting={}", raw(), waiting());
    send(b'b');
    say!("another byte: raw={} waiting={}", raw(), waiting());
    take();
    take();
    say!("both taken, not cleared: raw={} waiting={}", raw(), waiting());
    clear();
    say!("cleared when empty: raw={} waiting={}", raw(), waiting());

    // The race, step by step: look, a byte arrives, clear, leave.
    let look = waiting();
    send(b'c');
    clear();
    pause(40_000);
    say!("empty, then clear: saw {look}, left with raw={} waiting={}", raw(), waiting());

    setup(2);
    for n in 1..=3 {
        send(b'0' + n);
        say!("threshold 2, {n} sent: raw={} waiting={}", raw(), waiting());
    }

    for total in [127u32, 128, 129, 132, 133, 200] {
        setup(1);
        for n in 0..total {
            send(n as u8);
        }
        let (held, over) = (waiting(), get(RAW) >> 4 & 1);
        let (mut count, mut wrong, mut first_wrong, mut value) = (0u32, 0, 0, 0);
        while waiting() != 0 && count < 300 {
            let b = take();
            if b != count as u8 {
                if wrong == 0 {
                    (first_wrong, value) = (count, b);
                }
                wrong += 1;
            }
            count += 1;
        }
        // After that, does the next byte come out right?
        send(0xEE);
        let next = if waiting() != 0 { take() } else { 0 };
        say!("{total} sent, none taken: waiting={held} overflow={over}; got {count}, wrong {wrong}, the first at {first_wrong}: {value}; then sent 238, got {next}");
    }
}

/// Random operations, each checked against the clauses of the model.
fn conformance(rounds: u32) {
    setup(1);
    let (mut seed, mut sent, mut taken) = (0x2545_F491u32, 0u32, 0u32);
    let (mut arrive, mut drops, mut alarm, mut order, mut count) = (0, 0, 0, 0, 0);
    let (mut back, mut back_not, mut empty_stays, mut empty_falls) = (0, 0, 0, 0);
    for round in 0..rounds {
        // Mostly near empty, where the interrupt matters. One phase in eight fills the FIFO.
        let sends = if round / 256 % 8 == 7 { 5 } else { 3 };
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let before = raw();
        let held = sent - taken;
        match seed >> 8 & 7 {
            k if k < sends && held < 100 => {
                send(sent as u8);
                sent += 1;
                arrive += (raw() == 0) as u32; // an arrival raises it
            }
            5 | 6 | 3 | 4 if held > 0 => {
                order += (take() != taken as u8) as u32; // oldest first
                taken += 1;
                pause(20);
                if before == 1 && held == 1 {
                    if raw() == 1 { empty_stays += 1 } else { empty_falls += 1 }
                } else {
                    drops += (before == 1 && raw() == 0) as u32; // only the last byte may lower it
                }
            }
            7 => {
                clear();
                pause(20);
                if held > 0 {
                    if raw() == 1 { back += 1 } else { back_not += 1 }
                }
            }
            _ => pause(20),
        }
        alarm += (before == 0 && raw() == 1 && waiting() == 0) as u32; // never from nothing
        count += (waiting() != sent - taken) as u32;
    }
    say!("random: {rounds} rounds, {sent} bytes. Violations: arrival without interrupt {arrive}, lowered by itself {drops}, from nothing {alarm}, order {order}, count {count}");
    say!("random: left open by the model: after a clear with bytes waiting, back {back}, not back {back_not}; after the last byte is taken, stays {empty_stays}, falls {empty_falls}");
}

/// Send one software interrupt to line 9, enabled in one block of registers.
fn delivered(enable: usize, priority: usize) -> u32 {
    const SOURCE: usize = 0x6001_0000 + 4 * 22;
    const TRIGGER: usize = 0x600C_5090;
    unsafe { write_volatile(&raw mut CAUSE, 0) };
    set(SOURCE, 9);
    set(priority + 4 * 9, 1);
    set(enable, 1 << 9);
    unsafe { asm!("fence", "csrw mie, {}", "csrsi mstatus, 8", in(reg) 1 << 9) };
    set(TRIGGER, 1);
    pause(1000);
    unsafe { asm!("csrci mstatus, 8", "csrw mie, zero") };
    set(TRIGGER, 0);
    set(enable, 0);
    set(priority + 4 * 9, 0);
    set(SOURCE, 0);
    unsafe { read_volatile(&raw const CAUSE) }
}

fn controllers() {
    const DOCUMENTED: (usize, usize) = (0x600C_5000, 0x600C_500C);
    const OTHER: (usize, usize) = (0x2000_1000, 0x2000_1010);
    let saved = get(OTHER.0);
    set(OTHER.0, 0);
    for round in 1..=2 {
        let a = delivered(DOCUMENTED.0, DOCUMENTED.1);
        let b = delivered(OTHER.0, OTHER.1);
        let c = delivered(OTHER.0, OTHER.1);
        let d = delivered(DOCUMENTED.0, DOCUMENTED.1);
        say!("interrupt, round {round}: INTPRI {a:#x}, PLIC_MX {b:#x}, PLIC_MX {c:#x}, INTPRI {d:#x} (0: none)");
    }
    set(OTHER.0, saved);
}

extern "C" {
    fn user_fetch(address: usize) -> u32;
}

#[repr(C, align(4096))]
struct Pages([u16; 3 * 2048]);
static mut PAGES: Pages = Pages([0; 3 * 2048]);

/// Code is the middle one of three pages, a stack the last. Nothing covers the first.
/// Cause 3: the instruction ran. Cause 1: the fetch was refused.
fn edges() {
    const EBREAK_16: u16 = 0x9002;
    const EBREAK_32: [u16; 2] = [0x0073, 0x0010];
    let pages = &raw mut PAGES as *mut u16;
    let start = pages as usize;
    let page = |n: usize| (start + n * 4096) >> 2 | 511;
    let try_at = |offset: usize, wide: bool| unsafe {
        let code = pages.add(offset / 2);
        write_volatile(code, if wide { EBREAK_32[0] } else { EBREAK_16 });
        if wide {
            write_volatile(code.add(1), EBREAK_32[1]);
        }
        asm!("fence", "fence.i");
        user_fetch(start + offset)
    };
    unsafe {
        asm!("csrw pmpcfg0, zero", "csrw pmpcfg1, zero");
        asm!("csrw pmpaddr0, {}", "csrw pmpaddr1, {}", in(reg) page(2), in(reg) page(1));
        asm!("csrw pmpaddr2, {}", in(reg) usize::MAX >> 3);
        asm!("csrw pmpcfg0, {}", in(reg) 0x18_1d_1b); // stack RW, code RX, deny the rest
    }
    for (name, offset) in [("2 before code", 4094), ("start of code", 4096), ("last 2 of code", 8190), ("stack", 8192)] {
        say!("fetch, {name}: 16-bit cause {}, 32-bit cause {}", try_at(offset, false), try_at(offset, true));
    }
    unsafe { asm!("csrw pmpcfg0, zero") };
}

#[no_mangle]
extern "C" fn main() -> ! {
    say!("\nprobe esp32c6");
    questions();
    conformance(100_000);
    controllers();
    edges();
    say!("\nverus-kernel: exit 0");
    loop {}
}
