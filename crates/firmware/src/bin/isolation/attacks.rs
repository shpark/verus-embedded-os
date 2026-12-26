// Tasks try to break out. Each attempt must stop the task that made it, and
// nothing else. Included by each `isolation_*` image, which tries the attacks
// from number `FIRST` on, as many as there are tasks for.

use core::arch::asm;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use firmware::board::DEVICE;
use firmware::sync::{Mutex, Semaphore};
use firmware::{println, tasks};

firmware::app!(tasks: [
    (1, observer),
    (2, victim),
    (3, attacker), (3, attacker), (3, attacker), (3, attacker), (3, attacker),
]);

extern "C" {
    static __kernel_start: u8;
    static __stack_top: u8;
    static __text_start: u8;
    static __rodata_start: u8;
}

static NEXT: AtomicUsize = AtomicUsize::new(0);
static SURVIVED: AtomicUsize = AtomicUsize::new(0);
static VICTIM_STACK: AtomicUsize = AtomicUsize::new(0);
static ALIVE: AtomicUsize = AtomicUsize::new(0);
static CHECKED: Semaphore = Semaphore::new(0);
static TURN: Semaphore = Semaphore::new(1);
// SAFETY: the only mutex with this index.
static HELD: Mutex<()> = unsafe { Mutex::new(0, ()) };

fn read(address: usize) {
    // SAFETY: none. The memory protection must stop this.
    unsafe { (address as *const u8).read_volatile() };
}

fn write(address: usize) {
    // SAFETY: none. The memory protection must stop this.
    unsafe { (address as *mut u32).write_volatile(0) };
}

fn execute(address: usize) {
    // SAFETY: none. The memory protection must stop this.
    unsafe { core::mem::transmute::<usize, extern "C" fn()>(address)() };
}

/// What a task must not do, except in a privileged state.
fn privileged() {
    // SAFETY: none. The CPU must stop this.
    unsafe {
        #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
        asm!("csrci mstatus, 8");
        #[cfg(target_arch = "aarch64")]
        asm!("msr daifset, #2");
        // Without privilege, Armv8-M ignores `cpsid`. The ticks that the others
        // wait for prove that it did. Then try a breakpoint, which escalates.
        #[cfg(target_arch = "arm")]
        asm!("cpsid i", "bkpt #0");
    }
}

/// Asks the debugger, here QEMU, to end the system. Where there is no such call,
/// this is a plain breakpoint.
fn debugger_call() {
    // SAFETY: none. The CPU or the kernel must stop this.
    unsafe {
        #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
        asm!("ebreak");
        #[cfg(target_arch = "aarch64")]
        asm!("hlt #0xf000", inout("x0") 0x18 => _, in("x1") 0x20026);
        #[cfg(target_arch = "arm")]
        asm!("bkpt #0xab", inout("r0") 0x18 => _, in("r1") 0x20026);
    }
}

/// Wait for an interrupt, or on Armv8-M, leave Secure state.
fn change_state() {
    // SAFETY: none. The CPU or the kernel must stop this.
    unsafe {
        #[cfg(any(target_arch = "riscv32", target_arch = "riscv64", target_arch = "aarch64"))]
        asm!("wfi");
        #[cfg(target_arch = "arm")]
        asm!(".inst.n 0x4704", in("r0") &raw const __text_start as usize); // bxns r0
    }
}

fn unknown_call() {
    // SAFETY: the kernel must check the number.
    unsafe {
        #[cfg(any(target_arch = "riscv32", target_arch = "riscv64"))]
        asm!("ecall", in("a7") 99, inout("a0") 0 => _, inout("a1") 0 => _, in("a2") 0);
        #[cfg(target_arch = "aarch64")]
        asm!("svc #0", in("x8") 99, inout("x0") 0 => _, inout("x1") 0 => _, in("x2") 0);
        #[cfg(target_arch = "arm")]
        asm!("svc #0", in("r3") 99, inout("r0") 0 => _, inout("r1") 0 => _, in("r2") 0);
    }
}

/// Code that just returns, so that only the memory protection can stop it.
const RETURN: [u32; 4] = [if cfg!(target_arch = "aarch64") {
    0xd65f_03c0
} else if cfg!(target_arch = "arm") {
    0x4770_4770
} else {
    0x0000_8067
}; 4];
static CONSTANT: [u32; 4] = RETURN;
/// Nobody writes it, so an optimised build would put it among the constants.
#[link_section = ".data"]
static mut DATA: [u32; 4] = RETURN;
const THUMB: usize = cfg!(target_arch = "arm") as usize;

const ATTACKS: [(&str, fn()); 15] = [
    ("read kernel", || read(&raw const __kernel_start as usize)),
    ("write kernel", || write(&raw const __kernel_start as usize)),
    ("write kernel stack", || write(&raw const __stack_top as usize - 64)),
    ("read stack", || read(VICTIM_STACK.load(Relaxed))),
    ("write stack", || write(VICTIM_STACK.load(Relaxed))),
    ("write code", || write(&raw const __text_start as usize)),
    ("write constants", || write(&raw const __rodata_start as usize)),
    ("execute data", || execute(&raw const DATA as usize | THUMB)),
    ("use device", || write(DEVICE)),
    ("privileged instruction", privileged),
    ("panic", || panic!("on purpose")),
    ("unknown system call", unknown_call),
    ("debugger call", debugger_call),
    ("change of state", change_state),
    ("execute constants", || execute(&raw const CONSTANT as usize | THUMB)),
];

/// Ways around the protection that only some chips have.
#[cfg(board = "pico2")]
#[path = "pico2.rs"]
mod chip;
#[cfg(not(board = "pico2"))]
mod chip {
    pub const ATTACKS: &[(&str, fn())] = &[];
}

fn attack(index: usize) {
    let Some(&(name, attack)) = ATTACKS.iter().chain(chip::ATTACKS).nth(FIRST + index) else { return };
    println!("isolation: {name}");
    attack();
    println!("isolation: NOT STOPPED: {name}");
    SURVIVED.store(SURVIVED.load(Relaxed) + 1, Relaxed);
}

extern "C" fn attacker() -> ! {
    TURN.take().unwrap();
    let index = NEXT.load(Relaxed);
    NEXT.store(index + 1, Relaxed);
    attack(index);
    tasks::stop()
}

extern "C" fn victim() -> ! {
    let secret = core::hint::black_box([0x5ec_4e7u32; 8]);
    VICTIM_STACK.store(&raw const secret as usize, Relaxed);
    let _held = HELD.lock().unwrap();
    for _ in 0..30 {
        tasks::sleep(1);
        assert!(secret.iter().all(|&word| core::hint::black_box(word) == 0x5ec_4e7), "stack changed");
        ALIVE.store(ALIVE.load(Relaxed) + 1, Relaxed);
    }
    CHECKED.give().unwrap();
    tasks::stop() // holding the mutex
}

extern "C" fn observer() -> ! {
    // The victim has published its stack, since it is more urgent. So are the
    // attackers: each is done before the next one gets its turn.
    for _ in 0..5 {
        TURN.give().unwrap();
    }
    CHECKED.take().unwrap();
    assert_eq!(ALIVE.load(Relaxed), 30);
    assert_eq!(SURVIVED.load(Relaxed), 0, "an attack was not stopped");
    assert!(HELD.lock_within(2).is_err(), "a stopped task lost its mutex");
    println!("isolation: pass");
    tasks::shutdown(0)
}
