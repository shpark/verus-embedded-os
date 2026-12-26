//! Experiment: a verified receive path for a UART whose device runs on its own.
//!
//! Between any two register accesses the device may take any number of steps. The
//! model below says what it may do, and is trusted. It is weak on purpose: it leaves
//! open whether an interrupt that was cleared comes back by itself while bytes wait,
//! since chips differ in this and their manuals are vague. What is proven holds for both.
//!
//! Verify with `verus --crate-type=lib uart_rx.rs`. Not part of the kernel.
use vstd::prelude::*;

verus! {

/// Bytes that the receive FIFO holds: 132 on the ESP32-C6 (measured), 32 on the RP2350 (manual).
pub uninterp spec fn capacity() -> nat;

/// What the device has done so far. The threshold of the interrupt is one byte.
pub ghost struct Device {
    /// Every byte that entered the FIFO, ever.
    pub accepted: Seq<u8>,
    /// How many of them software has taken out.
    pub taken: nat,
    /// The latched interrupt, before the enable bit.
    pub raw: bool,
    /// Bytes that came when the FIFO was full. On the ESP32-C6 such a byte overwrites one
    /// that waits, and what comes out is wrong from then on, until the FIFO is reset.
    pub lost: nat,
}

impl Device {
    pub open spec fn fifo(self) -> Seq<u8> {
        self.accepted.skip(self.taken as int)
    }

    pub open spec fn wf(self) -> bool {
        self.taken <= self.accepted.len() && self.fifo().len() <= capacity()
        // The register that counts them has eight bits.
        && capacity() < 256
    }

    /// If a byte waits, an interrupt is pending, so that somebody will come for it.
    pub open spec fn no_lost_wakeup(self) -> bool {
        self.fifo().len() > 0 ==> self.raw
    }

    /// If an interrupt is pending, a byte waits, so that interrupts end.
    pub open spec fn no_false_alarm(self) -> bool {
        self.raw ==> self.fifo().len() > 0
    }

    /// TRUSTED. What the device may do by itself, in any number of steps.
    pub open spec fn runs_to(self, next: Device) -> bool {
        &&& next.wf()
        &&& next.taken == self.taken
        &&& self.accepted.is_prefix_of(next.accepted)
        // A byte that arrives raises the interrupt, and only software lowers it.
        &&& next.accepted.len() > self.accepted.len() ==> next.raw
        &&& self.raw ==> next.raw
        // It never comes from nothing, but may come back while bytes wait.
        &&& next.raw && !self.raw ==> next.fifo().len() > 0
        &&& next.lost >= self.lost
        &&& next.lost > self.lost ==> next.fifo().len() >= capacity()
    }
}

/// TRUSTED. Taking the last byte may lower the interrupt or leave it: the PL011 of the
/// RP2350 does the first by its manual, the ESP32-C6 the second.
pub open spec fn taken_from(m: Device, after: Device) -> bool {
    &&& after == Device { taken: m.taken + 1, raw: after.raw, ..m }
    &&& after.raw != m.raw ==> m.raw && after.fifo().len() == 0
}

/// The right to use the registers of one UART. There is one for each device.
#[verifier::external_body]
pub tracked struct Uart {
    no_copy: core::marker::PhantomData<*mut ()>,
}

impl Uart {
    pub uninterp spec fn view(&self) -> Device;

    /// The address of its registers. Whoever creates the token vouches for it.
    pub uninterp spec fn base(&self) -> usize;
}

// TRUSTED: the three register accesses. `m` is the device at the access itself.

#[verifier::external_body]
pub fn clear_interrupt(base: usize, Tracked(uart): Tracked<&mut Uart>)
    requires
        base == old(uart).base(),
        old(uart)@.wf(),
    ensures
        final(uart).base() == base,
        exists|m: Device| #[trigger] old(uart)@.runs_to(m) && (Device { raw: false, ..m }).runs_to(final(uart)@),
{
    unsafe { ((base + 0x10) as *mut u32).write_volatile(1) }
}

#[verifier::external_body]
pub fn waiting(base: usize, Tracked(uart): Tracked<&mut Uart>) -> (n: u32)
    requires
        base == old(uart).base(),
        old(uart)@.wf(),
    ensures
        final(uart).base() == base,
        exists|m: Device| #[trigger] old(uart)@.runs_to(m) && n == m.fifo().len() && m.runs_to(final(uart)@),
{
    unsafe { ((base + 0x1c) as *const u32).read_volatile() & 0xff }
}

#[verifier::external_body]
pub fn take(base: usize, Tracked(uart): Tracked<&mut Uart>) -> (byte: u8)
    requires
        base == old(uart).base(),
        old(uart)@.wf(),
        old(uart)@.fifo().len() > 0,
    ensures
        final(uart).base() == base,
        exists|m: Device, after: Device| #[trigger]
            old(uart)@.runs_to(m) && (m.lost == 0 ==> byte == m.fifo()[0]) && #[trigger] taken_from(m, after) && after.runs_to(final(uart)@),
{
    unsafe { (base as *const u32).read_volatile() as u8 }
}

/// `uart::read` of the ESP32-C6 port. Nothing about the interrupt is required.
pub fn read(base: usize, Tracked(uart): Tracked<&mut Uart>) -> (byte: Option<u8>)
    requires
        base == old(uart).base(),
        old(uart)@.wf(),
    ensures
        final(uart).base() == base,
        final(uart)@.wf(),
        final(uart)@.lost >= old(uart)@.lost,
        old(uart)@.accepted.is_prefix_of(final(uart)@.accepted),
        match byte {
            // The oldest byte that was not yet taken, unless the FIFO has overflowed.
            Some(b) => {
                &&& final(uart)@.taken == old(uart)@.taken + 1
                &&& final(uart)@.lost == 0 ==> b == final(uart)@.accepted[old(uart)@.taken as int]
            },
            // The handler may leave: whatever came since then interrupts again.
            None => {
                &&& final(uart)@.taken == old(uart)@.taken
                &&& final(uart)@.no_lost_wakeup()
                &&& final(uart)@.no_false_alarm()
            },
        },
{
    clear_interrupt(base, Tracked(uart));
    if waiting(base, Tracked(uart)) == 0 {
        return None;
    }
    Some(take(base, Tracked(uart)))
}

/// The interrupt handler: every byte goes to `sink`, in order, if the FIFO never overflowed.
/// Partial correctness: a sender faster than this loop keeps it here for ever.
#[verifier::exec_allows_no_decreases_clause]
pub fn drain(base: usize, Tracked(uart): Tracked<&mut Uart>, sink: &mut Vec<u8>)
    requires
        base == old(uart).base(),
        old(uart)@.wf(),
    ensures
        final(uart).base() == base,
        final(uart)@.wf(),
        final(uart)@.no_lost_wakeup(),
        final(uart)@.no_false_alarm(),
        old(uart)@.accepted.is_prefix_of(final(uart)@.accepted),
        final(uart)@.taken >= old(uart)@.taken,
        final(uart)@.lost == 0 ==> final(sink)@ == old(sink)@ + final(uart)@.accepted.subrange(old(uart)@.taken as int, final(uart)@.taken as int),
{
    let ghost start = uart@;
    let ghost before = sink@;
    proof {
        assert(before =~= before + start.accepted.subrange(start.taken as int, start.taken as int));
    }
    while let Some(byte) = read(base, Tracked(uart))
        invariant
            uart.base() == base,
            uart@.wf(),
            start.wf(),
            start.accepted.is_prefix_of(uart@.accepted),
            uart@.taken >= start.taken,
            uart@.lost == 0 ==> sink@ == before + uart@.accepted.subrange(start.taken as int, uart@.taken as int),
        ensures
            uart@.no_lost_wakeup(),
            uart@.no_false_alarm(),
    {
        let ghost was = sink@;
        sink.push(byte);
        proof {
            if uart@.lost == 0 {
                assert(sink@ =~= before + uart@.accepted.subrange(start.taken as int, uart@.taken as int));
            }
        }
    }
}

/// The same with a bound on the work, so that it always ends. If it says false, a byte
/// may wait without an interrupt, and the caller must see to it that this runs again.
pub fn drain_at_most(base: usize, Tracked(uart): Tracked<&mut Uart>, sink: &mut Vec<u8>, limit: usize) -> (done: bool)
    requires
        base == old(uart).base(),
        old(uart)@.wf(),
    ensures
        final(uart).base() == base,
        final(uart)@.wf(),
        done ==> final(uart)@.no_lost_wakeup() && final(uart)@.no_false_alarm(),
        old(uart)@.accepted.is_prefix_of(final(uart)@.accepted),
        old(uart)@.taken <= final(uart)@.taken <= old(uart)@.taken + limit,
        final(uart)@.lost == 0 ==> final(sink)@ == old(sink)@ + final(uart)@.accepted.subrange(old(uart)@.taken as int, final(uart)@.taken as int),
{
    let ghost start = uart@;
    let ghost before = sink@;
    proof {
        assert(before =~= before + start.accepted.subrange(start.taken as int, start.taken as int));
    }
    let mut left = limit;
    while left > 0
        invariant
            left <= limit,
            start == old(uart)@,
            before == old(sink)@,
            uart.base() == base,
            uart@.wf(),
            start.wf(),
            start.accepted.is_prefix_of(uart@.accepted),
            start.taken <= uart@.taken <= start.taken + (limit - left),
            uart@.lost == 0 ==> sink@ == before + uart@.accepted.subrange(start.taken as int, uart@.taken as int),
        decreases left,
    {
        match read(base, Tracked(uart)) {
            Some(byte) => {
                sink.push(byte);
                proof {
                    if uart@.lost == 0 {
                        assert(sink@ =~= before + uart@.accepted.subrange(start.taken as int, uart@.taken as int));
                    }
                }
            },
            None => return true,
        }
        left = left - 1;
    }
    false
}

/// The usual mistake, "empty the FIFO, then clear the interrupt", is not merely hard
/// to prove. In the model a byte can arrive in between, and then waits unannounced.
pub proof fn clearing_last_can_lose_a_wakeup()
    requires
        0 < capacity() < 256,
    ensures
        exists|empty: Device, arrived: Device|
            #![trigger empty.runs_to(arrived)]
            empty.wf() && empty.fifo().len() == 0 && empty.runs_to(arrived) && {
                let cleared = Device { raw: false, ..arrived };
                cleared.runs_to(cleared) && !cleared.no_lost_wakeup()
            },
{
    let empty = Device { accepted: Seq::empty(), taken: 0, raw: false, lost: 0 };
    let arrived = Device { accepted: seq![7u8], taken: 0, raw: true, lost: 0 };
    let cleared = Device { raw: false, ..arrived };
    assert(empty.accepted.is_prefix_of(arrived.accepted));
    assert(cleared.fifo().len() == 1);
    assert(cleared.runs_to(cleared));
    assert(empty.runs_to(arrived));
}

} // verus!
