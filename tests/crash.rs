//! The rule for repeated crashes, on a PC. Run by scripts/check.sh.
#[path = "../crates/firmware/src/crash.rs"]
mod crash;

/// Crash after each start, with this word at first. How many times does it restart?
fn restarts(mut word: u32) -> usize {
    for n in 0..20 {
        match crash::next(word) {
            Some(next) => word = next,
            None => return n,
        }
    }
    20
}

#[test]
fn crashes_stop_after_three_restarts() {
    assert_eq!(restarts(0), 3);
}

#[test]
fn a_minute_without_a_crash_forgets_those_before() {
    let third = (0..3).fold(0, |word, _| crash::next(word).unwrap());
    assert_eq!(crash::next(third), None);
    // The board clears the word then, whatever comes next: a crash, a reset, or neither.
    assert_eq!(crash::STEADY, 60 * 1000);
    assert_eq!(restarts(0), 3);
}

#[test]
fn what_another_program_left_in_the_word_does_not_count() {
    for word in [1, 5, 0xffff_ffff, 0xb007_c0d3, 0xc4a5_0004, 0xc4a5_ffff, 0xc4a4_ffff] {
        assert_eq!(restarts(word), 3, "{word:#x}");
    }
}
