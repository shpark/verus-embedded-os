//! What a board that started from flash does after a crash of the kernel: it starts again.
//! But if it crashes soon after each start, it stops, since another try is unlikely to help.
//!
//! The board keeps a word that survives the restart, but not a loss of power.

/// As many restarts in a row.
const RESTARTS: u32 = 3;
/// A crash after this many ticks, one minute, has nothing to do with those before it.
const STEADY: u32 = 60_000;
/// Marks the word as ours. The rest of it counts the restarts.
const TAG: u32 = 0xC4A5_0000;

/// Given the word, and the ticks since the start: the word for the restart, or nothing to stop.
/// Then clear the word, so that the next start has all its tries again.
pub fn next(word: u32, ticks: u32) -> Option<u32> {
    let ours = word & 0xffff_0000 == TAG;
    let restarts = if ours && ticks < STEADY { word & 0xffff } else { 0 };
    (restarts < RESTARTS).then_some(TAG | (restarts + 1))
}
