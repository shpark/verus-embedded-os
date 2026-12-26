//! M3: semaphores and message queues.
//!
//! The producer outranks the consumer of `FULL`, so it blocks on a full queue.
//! The consumer of `EMPTY` outranks its producer, so it blocks on an empty one.
#![no_std]
#![no_main]

use firmware::sync::{Error, Queue, Semaphore};
use firmware::{board, println, tasks};
use kernel_core::ring::QUEUE_CAPACITY;

const MESSAGES: usize = 100;

static FULL: Queue = Queue::new(0);
static EMPTY: Queue = Queue::new(1);
static UNITS: Semaphore = Semaphore::new(0);
static STAGE: Semaphore = Semaphore::new(1);

firmware::app!(
    tasks: [(3, eager_consumer), (2, producer), (1, slow_consumer)],
    semaphores: [(0, 2)],
);

fn done() -> ! {
    loop {
        tasks::sleep(u32::MAX);
    }
}

extern "C" fn producer() -> ! {
    for i in 0..MESSAGES {
        FULL.send(i).unwrap();
        if i == QUEUE_CAPACITY {
            println!("ipc: producer waited for room");
        }
    }
    println!("ipc: all sent");
    done()
}

extern "C" fn slow_consumer() -> ! {
    println!("ipc: queue is full");
    for i in 0..MESSAGES {
        assert_eq!(FULL.receive(), Ok(i), "message out of order");
    }
    for i in 0..MESSAGES {
        EMPTY.send(i * 3).unwrap();
    }
    STAGE.give().unwrap();

    // Two initial units, then a refusal for objects that do not exist.
    UNITS.take().unwrap();
    UNITS.take().unwrap();
    assert_eq!(Semaphore::new(99).take(), Err(Error::Refused));
    assert_eq!(Queue::new(99).send(1), Err(Error::Refused));
    println!("ipc: pass");
    board::exit(0)
}

extern "C" fn eager_consumer() -> ! {
    for i in 0..MESSAGES {
        assert_eq!(EMPTY.receive(), Ok(i * 3), "message out of order");
    }
    println!("ipc: all received");
    STAGE.take().unwrap();
    println!("ipc: semaphore woke a waiter");
    done()
}
