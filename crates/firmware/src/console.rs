//! Polled console output, for tasks and for the kernel. No lock is held for longer
//! than a byte, so lines printed by tasks that preempt each other, or that run on
//! different cores, can interleave, but no byte is lost.
use crate::arch;
use crate::board::{self, CORES};
use core::fmt;
use core::sync::atomic::{AtomicUsize, Ordering::*};

pub struct Console;

extern "C" {
    static __stack_bottom: u8;
    static __stack_top: u8;
}

/// The kernel runs on its own stacks, so the stack pointer tells who is asking.
/// A task that got a wrong answer would only cause a fault.
pub(crate) fn in_kernel() -> bool {
    let here = 0u8;
    (&raw const __stack_bottom..&raw const __stack_top).contains(&&raw const here)
}

/// The size of the kernel stacks of all cores.
pub(crate) fn kernel_stacks() -> usize {
    &raw const __stack_top as usize - &raw const __stack_bottom as usize
}

/// 1 + the core that uses the console, or 0. Only for boards with several cores,
/// which are QEMU machines: on arm64, core 0 uses this before its MMU is on, and
/// hardware need not support exclusive accesses then.
#[link_section = ".bss.kernel"]
static OWNER: AtomicUsize = AtomicUsize::new(0);

/// `board::putc` for the kernel of any core. Also returns false while another core
/// is printing, so that the kernel never waits for the lock with interrupts masked.
pub(crate) fn putc(byte: u8) -> bool {
    if CORES == 1 {
        return board::putc(byte);
    }
    let me = arch::core() + 1;
    // Interrupts are masked, so if this core is the owner, it panicked.
    let seized = OWNER.load(Relaxed) == me;
    if !seized && OWNER.compare_exchange(0, me, Acquire, Relaxed).is_err() {
        return false;
    }
    let sent = board::putc(byte);
    if !seized {
        // Unless another core has seized the console meanwhile.
        let _ = OWNER.compare_exchange(me, 0, Release, Relaxed);
    }
    sent
}

/// Keep the console for this core, which panicked, for good. Another core that does
/// not let go of it in time, whatever the reason, loses it.
pub(crate) fn seize() {
    const PATIENCE: usize = 1_000_000;
    if CORES == 1 {
        return;
    }
    let me = arch::core() + 1;
    for _ in 0..PATIENCE {
        match OWNER.compare_exchange(0, me, Acquire, Relaxed) {
            Err(owner) if owner != me => core::hint::spin_loop(),
            _ => return,
        }
    }
    OWNER.store(me, Relaxed);
}

/// In messages of the kernel: the executing core, unless it is core 0.
pub(crate) struct Here;

impl fmt::Display for Here {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match arch::core() {
            0 => Ok(()),
            core => write!(f, " on core {core}"),
        }
    }
}

impl fmt::Write for Console {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let putc = if in_kernel() { putc } else { crate::tasks::putc };
        for byte in s.bytes() {
            while !putc(byte) {
                core::hint::spin_loop();
            }
        }
        Ok(())
    }
}

#[macro_export]
macro_rules! println {
    ($($arg:tt)*) => {{
        use core::fmt::Write;
        let _ = writeln!($crate::console::Console, $($arg)*);
    }};
}
