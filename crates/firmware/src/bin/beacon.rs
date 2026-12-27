//! A beacon with a spare: when one transmitter falls silent, another takes over.
//!
//! The main transmitter flashes A in Morse code until a bug stops it. The monitor misses its
//! sign of life and starts the standby, which flashes B. The kernel can neither restart a
//! task nor tell others that it has stopped, so the spare is there from the start, and
//! silence is what gives the failure away.
#![no_std]
#![no_main]

use firmware::sync::Semaphore;
use firmware::{board, println, tasks};

/// Ticks are milliseconds. A dash is three dots. Raise this to read the signs by eye.
/// The whole run takes 56 dots, and the scripts stop it after 10 seconds: above 150, set
/// `QEMU_TIMEOUT` to more seconds, for a board too.
const DOT: u32 = 50;
/// How many dots to wait for a sign of life. The longer letter, B, takes 12.
const LIMIT: u32 = 16;
/// How many each transmitter sends: a real beacon would go on.
const LETTERS: u32 = 2;

/// A unit for each letter sent.
static ALIVE: Semaphore = Semaphore::new(0);
static TAKE_OVER: Semaphore = Semaphore::new(1);

// The standby outranks the main transmitter, so it would get its turn even if that one hung
// in a loop.
firmware::app!(tasks: [(3, monitor), (2, standby), (1, main_transmitter)]);

fn send(letter: &str) {
    for sign in letter.bytes() {
        tasks::led(true);
        tasks::sleep(if sign == b'-' { 3 * DOT } else { DOT });
        tasks::led(false);
        tasks::sleep(DOT);
    }
    tasks::sleep(2 * DOT);
}

extern "C" fn main_transmitter() -> ! {
    for _ in 0..LETTERS {
        println!("beacon: main .-");
        send(".-");
        ALIVE.give().unwrap();
    }
    tasks::led(true);
    // The bug: a wild pointer, here to a device. The LED stays on.
    // SAFETY: none. The kernel stops this task.
    unsafe { (board::DEVICE as *mut u32).write_volatile(0) };
    println!("beacon: the bug went unnoticed");
    tasks::shutdown(1)
}

extern "C" fn standby() -> ! {
    TAKE_OVER.take().unwrap();
    loop {
        println!("beacon: standby -...");
        send("-...");
        ALIVE.give().unwrap();
    }
}

/// Wait dot by dot, as the transmitters send. If the whole machine stalls, as QEMU does on a busy
/// computer, the missed ticks come all at once and no task gets to run between them. One long wait
/// would run out then, but this way the monitor loses a dot at most.
fn alive() -> bool {
    (0..LIMIT).any(|_| ALIVE.take_within(DOT).is_ok())
}

extern "C" fn monitor() -> ! {
    while alive() {}
    println!("beacon: main is silent, standby takes over");
    tasks::led(false);
    TAKE_OVER.give().unwrap();
    for _ in 0..LETTERS {
        if !alive() {
            println!("beacon: no transmitter left");
            tasks::shutdown(1);
        }
    }
    println!("beacon: standby works");
    tasks::shutdown(0)
}
