//! M5: every kernel object under load, with random timing.
//!
//! Workers pass tokens through a queue, count in a mutex, and share two
//! permits. At the end every count must add up.
#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use firmware::sync::{Error, Mutex, Queue, Semaphore};
use firmware::{board, println, tasks};

const WORKERS: usize = 5;
const ROUNDS: usize = 400;

// SAFETY: distinct indices.
static COUNT: Mutex<usize> = unsafe { Mutex::new(0, 0) };
static OUTER: Mutex<usize> = unsafe { Mutex::new(1, 0) };
static TOKENS: Queue = Queue::new(0);
static PERMITS: Semaphore = Semaphore::new(0);
static DONE: Semaphore = Semaphore::new(1);
static INSIDE: AtomicU32 = AtomicU32::new(0);
static NEXT_WORKER: AtomicUsize = AtomicUsize::new(0);
static SENT: AtomicUsize = AtomicUsize::new(0);
static RECEIVED: AtomicUsize = AtomicUsize::new(0);
static GAVE_UP: AtomicUsize = AtomicUsize::new(0);

firmware::app!(
    tasks: [(1, worker), (2, worker), (2, worker), (3, worker), (4, worker), (5, supervisor), (1, spinner)],
    semaphores: [(0, 2)],
);

/// Add without an atomic read-modify-write, which not every target has.
/// Correct only because the kernel protects the callers.
fn add(counter: &AtomicUsize, n: usize) {
    counter.store(counter.load(Relaxed) + n, Relaxed);
}

/// Repeat a call with random short limits until it succeeds.
fn persist<T>(random: &mut Random, mut call: impl FnMut(u32) -> Result<T, Error>) -> T {
    loop {
        match call(random.below(3)) {
            Ok(value) => return value,
            Err(Error::TimedOut) => {
                let _guard = COUNT.lock().unwrap();
                add(&GAVE_UP, 1);
            }
            Err(Error::Refused) => panic!("call refused"),
        }
        tasks::sleep(1); // let less urgent tasks supply what is missing
    }
}

struct Random(u32);
impl Random {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 % n
    }
    fn pause(&mut self) {
        match self.below(8) {
            0 => tasks::sleep(1 + self.below(2)),
            1 | 2 => tasks::yield_now(),
            _ => (0..self.below(200)).for_each(|_| core::hint::spin_loop()),
        }
    }
}

extern "C" fn worker() -> ! {
    let me = {
        let _guard = COUNT.lock().unwrap();
        add(&NEXT_WORKER, 1);
        NEXT_WORKER.load(Relaxed)
    };
    let mut random = Random(0x9e37_79b9u32.wrapping_mul(me as u32));
    for round in 0..ROUNDS {
        // Nested mutexes, always in this order.
        {
            let mut outer = OUTER.lock().unwrap();
            let mut count = COUNT.lock().unwrap();
            let before = *count;
            random.pause();
            assert_eq!(*count, before, "mutex broken");
            *count = before + 1;
            *outer += 1;
            let token = me * 1000 + round;
            add(&SENT, token);
            drop(count);
            drop(outer);
            persist(&mut random, |ticks| TOKENS.send_within(token, ticks));
        }
        random.pause();
        let token = persist(&mut random, |ticks| TOKENS.receive_within(ticks));
        {
            let _guard = COUNT.lock().unwrap();
            add(&RECEIVED, token);
        }
        persist(&mut random, |ticks| PERMITS.take_within(ticks));
        {
            let _guard = COUNT.lock().unwrap();
            INSIDE.store(INSIDE.load(Relaxed) + 1, Relaxed);
            assert!(INSIDE.load(Relaxed) <= 2, "semaphore broken");
        }
        random.pause();
        {
            let _guard = COUNT.lock().unwrap();
            INSIDE.store(INSIDE.load(Relaxed) - 1, Relaxed);
        }
        PERMITS.give().unwrap();
    }
    DONE.give().unwrap();
    loop {
        tasks::sleep(u32::MAX);
    }
}

extern "C" fn supervisor() -> ! {
    for _ in 0..WORKERS {
        DONE.take().unwrap();
    }
    assert_eq!(*COUNT.lock().unwrap(), WORKERS * ROUNDS);
    assert_eq!(*OUTER.lock().unwrap(), WORKERS * ROUNDS);
    assert_eq!(SENT.load(Relaxed), RECEIVED.load(Relaxed), "messages lost");
    println!("stress: pass ({} rounds, {} timeouts, {} ticks)", WORKERS * ROUNDS, GAVE_UP.load(Relaxed), tasks::ticks());
    board::exit(0)
}

/// Keeps a ready task at the lowest priority, so that preemption never stops.
extern "C" fn spinner() -> ! {
    loop {
        core::hint::spin_loop();
    }
}
