//! The rule for repeated crashes, on a PC. Run by scripts/check.sh.
#[path = "../crates/firmware/src/crash.rs"]
mod crash;

/// Crash after these many ticks each, starting with this word. How many times does it restart?
fn restarts(mut word: u32, ticks: &[u32]) -> usize {
    for (n, &t) in ticks.iter().enumerate() {
        match crash::next(word, t) {
            Some(next) => word = next,
            None => return n,
        }
    }
    ticks.len()
}

#[test]
fn early_crashes_stop_after_three_restarts() {
    assert_eq!(restarts(0, &[10; 20]), 3);
    assert_eq!(restarts(0, &[0; 20]), 3, "crashes before the first tick");
}

#[test]
fn a_minute_without_a_crash_forgets_those_before() {
    assert_eq!(restarts(0, &[60_000; 1000]), 1000);
    assert_eq!(restarts(0, &[10, 10, 10, 60_000, 10, 10, 10]), 6);
    assert_eq!(restarts(0, &[59_999; 20]), 3);
}

#[test]
fn what_another_program_left_in_the_word_does_not_count() {
    for word in [1, 5, 0xffff_ffff, 0xb007_c0d3] {
        assert_eq!(restarts(word, &[10; 20]), 3, "{word:#x}");
    }
}
