//! Polled console output, for tasks and for the kernel. There is no lock, so
//! lines printed by tasks that preempt each other can interleave, but no byte
//! is lost.
use core::fmt;

pub struct Console;

/// The kernel runs on its own stack, so the stack pointer tells who is asking.
/// A task that got a wrong answer would only cause a fault.
pub(crate) fn in_kernel() -> bool {
    extern "C" {
        static __stack_bottom: u8;
        static __stack_top: u8;
    }
    let here = 0u8;
    (&raw const __stack_bottom..&raw const __stack_top).contains(&&raw const here)
}

impl fmt::Write for Console {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let putc = if in_kernel() { crate::board::putc } else { crate::tasks::putc };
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
