//! Wildcard matching from `strutil.c`. The `strbuf_*()` and `Strlen_()`
//! functions manage C memory and have no port (see [`crate::util`]).
//!
//! C: strutil.c

use crate::util::lower_char;

/// The byte at `i`, or C's terminator past the end.
fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

/// Matches `pattern` against `s`: `*` matches any run of characters and `?`
/// any one character. C's version also has a skip-set mode for
/// `pmatchz()`, which 5.0.0 declares but never defines (UB-005), so only
/// the reachable modes are ported.
/// C: strutil.c:pmatch_internal()
fn pattern_match_internal(pattern: &[u8], s: &[u8], ci: bool) -> bool {
    let (mut pi, mut si) = (0, 0);
    loop {
        let sc = at(s, si);
        si += 1;
        let pc = at(pattern, pi);
        pi += 1;
        if pc == 0 {
            return sc == 0;
        }
        if pc == b'*' {
            return at(pattern, pi) == 0
                || pattern_match_internal(&pattern[pi..], &s[si - 1..], ci)
                || (sc != 0 && pattern_match_internal(&pattern[pi - 1..], &s[si..], ci));
        }
        let differs = if ci {
            lower_char(pc) != lower_char(sc)
        } else {
            pc != sc
        };
        if differs && (pc != b'?' || sc == 0) {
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
