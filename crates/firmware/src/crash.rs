//! What a board that started from flash does after a crash of the kernel: it starts again.
//! But if it crashes soon after each start, it stops, since another try is unlikely to help.
//!
//! The board keeps a word that survives the restart, but not a loss of power. It is 0 again
//! once the kernel has run for `STEADY` ticks: what happens later has nothing to do with it.

/// As many restarts in a row.
const RESTARTS: u32 = 3;
/// One minute. Then `tasks` has the board clear the word.
pub const STEADY: u32 = 60_000;
/// Marks the word as ours. The rest of it counts the restarts.
const TAG: u32 = 0xC4A5_0000;

/// Given the word: the word for the restart, or nothing to stop. Then clear the word, so that
/// the next start has all its tries again.
pub fn next(word: u32) -> Option<u32> {
    let restarts = word.wrapping_sub(TAG);
    // Anything else was left by another program, or by chance.
    let restarts = if restarts <= RESTARTS { restarts } else { 0 };
    (restarts < RESTARTS).then_some(TAG + restarts + 1)
}
