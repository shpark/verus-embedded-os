//! NVIC and SysTick of a Cortex-M. The board that includes this defines `CLOCK_HZ`,
//! the clock of the CPU, and `LINES`, the number of interrupt lines.

pub mod irq {
    //! NVIC. The hardware claims and completes interrupts by itself.
    const ISER: *mut u32 = 0xE000_E100 as *mut u32;
    /// Four lines each. Some chips accept only accesses to whole words.
    const IPR: *mut u32 = 0xE000_E400 as *mut u32;

    /// Enable at the lowest priority, which is that of the kernel, so that no
    /// kernel entry preempts another.
    ///
    /// # Safety
    /// Call only before the first task runs, with interrupts off.
    pub unsafe fn enable(line: usize) {
        assert!(line < super::super::LINES, "no interrupt line {line}");
        let priorities = IPR.add(line / 4);
        priorities.write_volatile(priorities.read_volatile() | 0xff << (line % 4 * 8));
        ISER.add(line / 32).write_volatile(1 << (line % 32));
    }
}

pub mod timer {
    //! SysTick reloads itself, so ticks do not drift. A tick that stays pending
    //! for a whole period absorbs the next one.
    const CSR: *mut u32 = 0xE000_E010 as *mut u32;
    const RVR: *mut u32 = 0xE000_E014 as *mut u32;
    const CVR: *mut u32 = 0xE000_E018 as *mut u32;
    const CSR_ENABLE_TICKINT_CPUCLK: u32 = 0b111;

    /// # Safety
    /// Call once, before the first task runs.
    pub unsafe fn start() {
        RVR.write_volatile((super::super::CLOCK_HZ / crate::board::TICK_HZ) as u32 - 1);
        CVR.write_volatile(0);
        CSR.write_volatile(CSR_ENABLE_TICKINT_CPUCLK);
    }

    /// Nothing to do: exception entry cleared the pending bit.
    ///
    /// # Safety
    /// Call only from the SysTick handler.
    pub unsafe fn ack() -> bool {
        true
    }
}
