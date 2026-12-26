//! Polled console output. There is no lock, so lines printed by tasks that
//! preempt each other can interleave, but no byte is lost.
use core::fmt;

pub struct Console;

impl fmt::Write for Console {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for byte in s.bytes() {
            // Checking for room and writing must not be separated by another writer.
            while !crate::arch::masked(|| crate::board::putc(byte)) {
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
