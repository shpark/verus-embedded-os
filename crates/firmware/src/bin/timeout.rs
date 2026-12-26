//! Limits on blocking calls: they end on time, and a call that gives up has no
//! effect, not even on the priority of a mutex holder.
#![no_std]
#![no_main]

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use firmware::sync::{Error::TimedOut, Mutex, Queue, Semaphore};
use firmware::{board, println, tasks};
use kernel_core::ring::QUEUE_CAPACITY;

const LIMIT: u32 = 5;

static EMPTY: Semaphore = Semaphore::new(0);
static LATER: Semaphore = Semaphore::new(1);
static GO_MID: Semaphore = Semaphore::new(2);
static GO_HIGH: Semaphore = Semaphore::new(3);
static QUEUE: Queue = Queue::new(0);
// SAFETY: the only mutex.
static HELD: Mutex<()> = unsafe { Mutex::new(0, ()) };
static MID_RAN: AtomicBool = AtomicBool::new(false);

firmware::app!(tasks: [(3, high), (2, mid), (1, low)]);

/// Check that `call` gives up after `LIMIT` ticks. More can pass on a stalled host.
fn gives_up<T>(call: impl FnOnce(u32) -> Result<T, firmware::sync::Error>) {
    let start = tasks::ticks();
    assert_eq!(call(LIMIT).err(), Some(TimedOut));
    let waited = tasks::ticks().wrapping_sub(start);
    assert!(waited >= LIMIT, "gave up after {waited} of {LIMIT} ticks");
}

extern "C" fn high() -> ! {
    assert_eq!(EMPTY.try_take(), Err(TimedOut));
    gives_up(|ticks| EMPTY.take_within(ticks));
    EMPTY.give().unwrap();
    assert_eq!(EMPTY.try_take(), Ok(()), "unit lost to a call that gave up");
    println!("timeout: semaphore ok");

    assert_eq!(QUEUE.try_receive(), Err(TimedOut));
    gives_up(|ticks| QUEUE.receive_within(ticks));
    for i in 0..QUEUE_CAPACITY {
        assert_eq!(QUEUE.try_send(i), Ok(()));
    }
    assert_eq!(QUEUE.try_send(99), Err(TimedOut));
    gives_up(|ticks| QUEUE.send_within(99, ticks));
    for i in 0..QUEUE_CAPACITY {
        assert_eq!(QUEUE.receive_within(LIMIT), Ok(i));
    }
    assert_eq!(QUEUE.try_receive(), Err(TimedOut), "message of a call that gave up");
    println!("timeout: queue ok");

    // Low gives this long before the limit.
    assert_eq!(LATER.take_within(100_000), Ok(()));
    println!("timeout: woken before the limit");

    GO_HIGH.take().unwrap();
    assert!(HELD.try_lock().is_err());
    GO_MID.give().unwrap();
    // While high waits, low is boosted above mid. Afterwards mid must run.
    gives_up(|ticks| HELD.lock_within(ticks).map(drop));
    assert!(!MID_RAN.load(Relaxed), "no boost while high waited");
    println!("timeout: mutex ok");
    loop {
        tasks::sleep(u32::MAX);
    }
}

extern "C" fn mid() -> ! {
    GO_MID.take().unwrap();
    MID_RAN.store(true, Relaxed);
    println!("timeout: boost ended");
    println!("timeout: pass");
    board::exit(0)
}

extern "C" fn low() -> ! {
    LATER.give().unwrap();
    let _guard = HELD.lock().unwrap();
    GO_HIGH.give().unwrap();
    loop {
        core::hint::spin_loop(); // holds the mutex for good
    }
}
