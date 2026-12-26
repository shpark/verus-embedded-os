//! How long from an event to the task that waits for it? The event is the alarm of a timer, whose
//! time is known exactly: no software comes before it. Its handler wakes the most urgent task.
//!
//! Measured first with nothing else to do, then while other tasks make system calls without
//! end. These are measurements, not bounds.
#![no_std]
#![no_main]

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use firmware::board::clock;
use firmware::sync::{Mutex, Queue, Semaphore};
use firmware::tasks::Interrupt;
use firmware::{println, tasks};

const ROUNDS: u32 = 3000;
/// Between two alarms, in microseconds: at least, and up to so many more. Random, so that
/// alarms and ticks meet in every way.
const GAP: u32 = 400;
const MORE: u32 = 500;
const PER_US: u32 = clock::HZ / 1_000_000;

static WOKEN: Semaphore = Semaphore::new(0);
static START_LOAD: Semaphore = Semaphore::new(1);
static CALLS: AtomicU32 = AtomicU32::new(0);
static BALL: Queue = Queue::new(0);
static BACK: Queue = Queue::new(1);
// SAFETY: the only mutex.
static SHARED: Mutex<u32> = unsafe { Mutex::new(0, 0) };

/// When the next alarm is due.
static DUE: AtomicU32 = AtomicU32::new(0);
/// Of the last alarm: when it was due, when its handler ran, and its number.
static EVENT: AtomicU32 = AtomicU32::new(0);
static HANDLED: AtomicU32 = AtomicU32::new(0);
static ALARMS: AtomicU32 = AtomicU32::new(0);
static EMPTY_INTERRUPTS: AtomicU32 = AtomicU32::new(0);
static FINISHED: AtomicBool = AtomicBool::new(false);
static RANDOM: AtomicU32 = AtomicU32::new(0);
static SEED: AtomicU32 = AtomicU32::new(0);
static CPU_HZ: AtomicU32 = AtomicU32::new(0);

firmware::app!(
    tasks: [(5, measure), (1, server), (1, client), (1, locker)],
    interrupts: [(clock::IRQ, alarm)],
    setup: start,
);

fn add_one(counter: &AtomicU32) {
    counter.store(counter.load(Relaxed) + 1, Relaxed);
}

fn random() -> u32 {
    let mut x = RANDOM.load(Relaxed);
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    RANDOM.store(x, Relaxed);
    x
}

fn arm(at: u32) {
    DUE.store(at, Relaxed);
    clock::set_alarm(at);
}

fn start() {
    CPU_HZ.store(clock::cpu_hz(), Relaxed);
    // The time so far depends on the host that loads the image or opens the console, so each
    // run has other gaps. With the same ones, it would measure the same again.
    let seed = clock::now() | 1;
    SEED.store(seed, Relaxed);
    RANDOM.store(seed, Relaxed);
    arm(clock::now().wrapping_add(10_000 * PER_US));
}

fn alarm(interrupt: &mut Interrupt) {
    let now = clock::now();
    if !clock::take_alarm() {
        add_one(&EMPTY_INTERRUPTS);
        // Else a line that does not fall would hang the board.
        assert!(EMPTY_INTERRUPTS.load(Relaxed) < 1000, "the interrupt does not end");
        return;
    }
    let due = DUE.load(Relaxed);
    EVENT.store(due, Relaxed);
    HANDLED.store(now, Relaxed);
    add_one(&ALARMS);
    if !FINISHED.load(Relaxed) {
        arm(due.wrapping_add((GAP + random() % MORE) * PER_US));
    }
    interrupt.give(&WOKEN).unwrap();
}

#[derive(Clone, Copy)]
struct Times {
    min: u32,
    max: u32,
    sum: u64,
}

impl Times {
    const NONE: Times = Times { min: u32::MAX, max: 0, sum: 0 };

    fn add(&mut self, time: u32) {
        self.min = self.min.min(time);
        self.max = self.max.max(time);
        self.sum += time as u64;
    }
}

const NAMES: [&str; 4] = ["event to handler", "handler to task", "event to task", "two clock calls"];

/// Returns nothing if an alarm did not come, or came before the task was done with the last.
fn phase() -> Option<[Times; 4]> {
    let mut times = [Times::NONE; 4];
    // Alarms go on between the phases. Start just after one.
    while WOKEN.try_take().is_ok() {}
    WOKEN.take_within(100).ok()?;
    let mut number = ALARMS.load(Relaxed);
    for _ in 0..ROUNDS {
        WOKEN.take_within(100).ok()?;
        let running = tasks::clock();
        let again = tasks::clock();
        let (event, handled) = (EVENT.load(Relaxed), HANDLED.load(Relaxed));
        times[0].add(handled.wrapping_sub(event));
        times[1].add(running.wrapping_sub(handled));
        times[2].add(running.wrapping_sub(event));
        times[3].add(again.wrapping_sub(running));
        number += 1;
        if ALARMS.load(Relaxed) != number {
            return None;
        }
    }
    Some(times)
}

fn report(load: &str, times: [Times; 4]) {
    let ns = |t: u64| t * 1000 / PER_US as u64;
    for (name, t) in NAMES.iter().zip(times) {
        let (min, average, max) = (ns(t.min as u64), ns(t.sum) / ROUNDS as u64, ns(t.max as u64));
        println!("latency: {load}: {name}: min {min}, average {average}, max {max} ns");
    }
}

extern "C" fn measure() -> ! {
    let quiet = phase();
    let before = CALLS.load(Relaxed);
    for _ in 0..3 {
        START_LOAD.give().unwrap();
    }
    let loaded = phase();
    let calls = CALLS.load(Relaxed) - before;
    FINISHED.store(true, Relaxed);

    let build = if cfg!(debug_assertions) { "debug" } else { "release" };
    let cpu = CPU_HZ.load(Relaxed) / 1000;
    println!("latency: {build} build, CPU at {cpu} kHz, clock at {} kHz", clock::HZ / 1000);
    println!("latency: {ROUNDS} alarms without and with load, {calls} rounds of load, seed {:#x}", SEED.load(Relaxed));
    let empty = EMPTY_INTERRUPTS.load(Relaxed);
    println!("latency: {empty} empty interrupts");
    // How much load there is depends on the CPU. This only says that it did not stop.
    let mut good = before == 0 && calls > ROUNDS / 10 && empty == 0;
    match (quiet, loaded) {
        (Some(quiet), Some(loaded)) => {
            report("quiet", quiet);
            report("load", loaded);
        }
        _ => {
            println!("latency: an alarm was missed or came too soon");
            good = false;
        }
    }
    println!("latency: {}", if good { "pass" } else { "FAIL" });
    tasks::shutdown(!good as u16)
}

extern "C" fn server() -> ! {
    START_LOAD.take().unwrap();
    loop {
        let ball = BALL.receive().unwrap();
        BACK.send(ball).unwrap();
    }
}

extern "C" fn client() -> ! {
    START_LOAD.take().unwrap();
    loop {
        BALL.send(1).unwrap();
        BACK.receive().unwrap();
        *SHARED.lock().unwrap() += 1;
        add_one(&CALLS);
    }
}

extern "C" fn locker() -> ! {
    START_LOAD.take().unwrap();
    loop {
        let mut shared = SHARED.lock().unwrap();
        *shared += 1;
        tasks::yield_now(); // so that others wait for the mutex
        drop(shared);
    }
}
