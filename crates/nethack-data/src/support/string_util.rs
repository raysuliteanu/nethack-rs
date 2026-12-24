// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from strutil.c. The Git history records each
// change and its date.
//
// Copyright (c) Robert Patrick Rankin, 1991
// NetHack may be freely redistributed.  See license for details.

//! Wildcard matching from `strutil.c`. The `strbuf_*()` and `Strlen_()`
//! functions manage C memory and have no port (see [`crate::support::util`]).
//!
//! C: strutil.c

use crate::support::util::lower_char;

/// The byte at `i`, or C's terminator past the end.
fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

/// Matches `pattern` against `s`: `*` matches any run of characters and `?`
/// any one character. C's version also has a skip-set mode for
/// `pmatchz()`, which 5.0.0 declares but never defines (UB-005), so only
/// the reachable modes are ported.
/// C: strutil.c:pmatch_internal()
fn pattern_match_internal(pattern: &[u8], s: &[u8], ignore_case: bool) -> bool {
    let (mut pattern_index, mut text_index) = (0, 0);
    loop {
        let text_char = at(s, text_index);
        text_index += 1;
        let pc = at(pattern, pattern_index);
        pattern_index += 1;
        if pc == 0 {
            return text_char == 0;
        }
        if pc == b'*' {
            return at(pattern, pattern_index) == 0
                || pattern_match_internal(
                    &pattern[pattern_index..],
                    &s[text_index - 1..],
                    ignore_case,
                )
                || (text_char != 0
                    && pattern_match_internal(
                        &pattern[pattern_index - 1..],
                        &s[text_index..],
                        ignore_case,
                    ));
        }
        let differs = if ignore_case {
            lower_char(pc) != lower_char(text_char)
        } else {
            pc != text_char
        };
        if differs && (pc != b'?' || text_char == 0) {
            return false;
        }
    }
}

/// Case-sensitive wildcard match.
/// C: strutil.c:pmatch()
pub fn pattern_match(pattern: &[u8], s: &[u8]) -> bool {
    pattern_match_internal(pattern, s, false)
}

/// Case-insensitive wildcard match.
/// C: strutil.c:pmatchi()
pub fn pattern_match_ignore_case(pattern: &[u8], s: &[u8]) -> bool {
    pattern_match_internal(pattern, s, true)
}
