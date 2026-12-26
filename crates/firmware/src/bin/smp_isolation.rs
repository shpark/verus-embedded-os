//! Tasks on core 2 access the stack of a task on core 1, and that of another task
//! on core 2 while other cores switch stacks. That stops them, and nothing else on
//! any core.
#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use firmware::sync::Semaphore;
use firmware::{println, tasks};

// The victim on core 1 and `writer` have the same task number on their cores.
firmware::app!(
    tasks: [(1, observer)],
    cores: [
        { tasks: [(1, victim::<1>)] },
        { tasks: [(2, writer), (2, reader), (2, neighbour), (1, victim::<2>)] },
        { tasks: [(1, sleeper)] },
    ],
);

/// Lets one attacker try.
static ATTACK: Semaphore = Semaphore::new(0);
static STARTED: AtomicU32 = AtomicU32::new(0);
/// Those of the victims on cores 1 and 2.
static STACKS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
/// The attackers that are about to try.
static ATTACKS: AtomicU32 = AtomicU32::new(0);
/// The last tick that each victim has seen, and how often `sleeper` woke up.
static BEATS: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

/// Sleep until tasks run on every core.
fn all_ready() {
    let ready = || STACKS.iter().all(|stack| stack.load(Acquire) != 0) && BEATS[3].load(Acquire) != 0;
    while STARTED.load(Acquire) == 0 || !ready() {
        tasks::sleep(1);
    }
    tasks::sleep(1);
}

/// Its core grants it its stack once more when all cores are up, and it never sleeps
/// again. No other task may use that stack. The one on core 2 lets the attackers go,
/// each after core 3 has switched stacks while this task ran: the kernel must still
/// know which stack to take away on core 2.
extern "C" fn victim<const CORE: usize>() -> ! {
    let secret = core::hint::black_box([0x5ec_4e7u32; 8]);
    STACKS[CORE - 1].store(&raw const secret as usize, Release);
    all_ready();
    let mut attacks = if CORE == 2 { 3 } else { 0 };
    let mut woken = BEATS[3].load(Acquire);
    loop {
        assert!(secret.iter().all(|&word| core::hint::black_box(word) == 0x5ec_4e7), "stack changed");
        BEATS[CORE].store(tasks::ticks(), Release);
        // The victim on core 1 must have its stack for good. `sleeper` slept between
        // the two times that it woke up.
        if attacks > 0 && BEATS[1].load(Acquire) != 0 && BEATS[3].load(Acquire).wrapping_sub(woken) >= 2 {
            attacks -= 1;
            ATTACK.give().unwrap();
            woken = BEATS[3].load(Acquire);
        }
    }
}

/// The stack of the victim on `core`, once the one on core 2 says so.
fn stack(core: usize) -> *mut u32 {
    ATTACK.take().unwrap();
    ATTACKS.fetch_add(1, AcqRel);
    STACKS[core - 1].load(Relaxed) as *mut u32
}

extern "C" fn writer() -> ! {
    // SAFETY: none. The memory protection must stop this.
    unsafe { stack(1).write_volatile(0) };
    println!("smp-isolation: NOT STOPPED: write");
    tasks::stop()
}

extern "C" fn reader() -> ! {
    // SAFETY: none. The memory protection must stop this.
    unsafe { stack(1).read_volatile() };
    println!("smp-isolation: NOT STOPPED: read");
    tasks::stop()
}

extern "C" fn neighbour() -> ! {
    // SAFETY: none. The memory protection must stop this.
    unsafe { stack(2).write_volatile(0) };
    println!("smp-isolation: NOT STOPPED: write on the same core");
    tasks::stop()
}

extern "C" fn sleeper() -> ! {
    loop {
        BEATS[3].fetch_add(1, AcqRel);
        tasks::sleep(1);
    }
}

extern "C" fn observer() -> ! {
    println!("smp-isolation: start");
    STARTED.store(1, Release);
    while ATTACKS.load(Acquire) < 3 {
        tasks::sleep(1);
    }
    // The victim on core 2 is less urgent than the attackers, so they are done
    // once it goes on.
    for beats in &BEATS[1..] {
        let before = beats.load(Acquire);
        while beats.load(Acquire).wrapping_sub(before) < 20 {
            tasks::sleep(1);
        }
    }
    println!("smp-isolation: others go on");
    tasks::shutdown(0)
}
