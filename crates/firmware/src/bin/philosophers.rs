//! Dining philosophers: five tasks share five forks, and each needs two to eat.
//!
//! If all took the fork on their left first, each could end up with one fork and wait forever
//! for the next, and the kernel does not detect this. So everybody takes the fork with the
//! lower number first: then whoever holds the highest fork in use waits for nobody. To see
//! it hang, replace `(left.min(right), left.max(right))` with `(left, right)`.
#![no_std]
#![no_main]

use firmware::sync::{Mutex, Semaphore};
use firmware::{println, tasks};

const SEATS: usize = 5;
const MEALS: u32 = 5;

// SAFETY: distinct indices.
static FORKS: [Mutex<()>; SEATS] = unsafe {
    [
        Mutex::new(0, ()),
        Mutex::new(1, ()),
        Mutex::new(2, ()),
        Mutex::new(3, ()),
        Mutex::new(4, ()),
    ]
};
/// Always locked last, after the forks. It also keeps the lines of the tasks apart.
// SAFETY: distinct index.
static TABLE: Mutex<[Seat; SEATS]> = unsafe {
    Mutex::new(
        5,
        [const {
            Seat {
                eating: false,
                meals: 0,
                longest_wait: 0,
            }
        }; SEATS],
    )
};
static LEFT: Semaphore = Semaphore::new(0);

struct Seat {
    eating: bool,
    meals: u32,
    longest_wait: u32,
}

firmware::app!(tasks: [
    (1, philosopher::<0>), (1, philosopher::<1>), (1, philosopher::<2>),
    (1, philosopher::<3>), (1, philosopher::<4>), (2, host),
]);

extern "C" fn philosopher<const SEAT: usize>() -> ! {
    dine(SEAT)
}

fn dine(seat: usize) -> ! {
    let (left, right) = (seat, (seat + 1) % SEATS);
    let (first, second) = (left.min(right), left.max(right));
    for meal in 0..MEALS {
        let hungry = tasks::ticks();
        let one = FORKS[first].lock().unwrap();
        tasks::sleep(10); // reaching for the other fork
        let two = FORKS[second].lock().unwrap();
        let waited = tasks::ticks().wrapping_sub(hungry);
        change(seat, |me| {
            me.eating = true;
            me.meals += 1;
            me.longest_wait = me.longest_wait.max(waited);
        });
        tasks::sleep(100);
        change(seat, |me| me.eating = false);
        drop(two);
        drop(one);
        tasks::sleep(50 * (1 + (seat as u32 + meal) % 3)); // thinking
    }
    LEFT.give().unwrap();
    tasks::stop()
}

/// Update a seat and draw the table.
fn change(seat: usize, update: impl FnOnce(&mut Seat)) {
    let mut table = TABLE.lock().unwrap();
    update(&mut table[seat]);
    let eating = |i: usize| table[i % SEATS].eating;
    assert!(
        (0..SEATS).all(|i| !(eating(i) && eating(i + 1))),
        "neighbours eat at the same time"
    );
    let picture: [char; SEATS] = core::array::from_fn(|i| if eating(i) { 'E' } else { '.' });
    let [a, b, c, d, e] = picture;
    println!("{a} {b} {c} {d} {e}");
    // Two at a time is the most that five forks allow.
    tasks::led((0..SEATS).filter(|&i| eating(i)).count() == 2);
}

extern "C" fn host() -> ! {
    println!("philosophers: dinner for {SEATS}");
    for _ in 0..SEATS {
        LEFT.take().unwrap();
    }
    for (i, seat) in TABLE.lock().unwrap().iter().enumerate() {
        println!(
            "philosopher {i}: {} meals, waited {} ms at most",
            seat.meals, seat.longest_wait
        );
    }
    println!("philosophers: all have eaten");
    tasks::shutdown(0)
}
