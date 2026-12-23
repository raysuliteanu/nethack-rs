// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from posixregex.c. The Git history records
// each change and its date.
//
// Copyright (c) Sean Hunt  2015.
// NetHack may be freely redistributed.  See license for details.

//! Regular expressions in options, which the system's own `regcomp()`
//! matches as it does for C, so that each lane accepts the same patterns.
//! C: posixregex.c

use std::ffi::CString;

/// A pattern that the player gave.
/// C: struct nhregex
#[derive(Debug)]
pub(crate) struct Pattern {
    /// The text of the pattern.
    pub(crate) text: String,
    /// Boxed, because the system may not allow it to move.
    compiled: Box<libc::regex_t>,
}

impl Pattern {
    /// Compiles `text`, or says what is wrong with it.
    /// C: regex_compile(), regex_error_desc()
    pub(crate) fn new(text: &str) -> Result<Self, String> {
        let pattern = CString::new(text).map_err(|_| "invalid character".to_owned())?;
        // SAFETY: regex_t is a plain C struct, for which zero is valid; regcomp()
        // fills it in.
        let mut compiled: Box<libc::regex_t> = Box::new(unsafe { std::mem::zeroed() });
        // SAFETY: both pointers are valid, and the pattern ends with a NUL.
        let status = unsafe {
            libc::regcomp(
                &mut *compiled,
                pattern.as_ptr(),
                libc::REG_EXTENDED | libc::REG_NOSUB,
            )
        };
        if status != 0 {
            let mut message = [0u8; 256];
            // SAFETY: regerror() writes at most the given size, NUL included.
            unsafe {
                libc::regerror(
                    status,
                    &*compiled,
                    message.as_mut_ptr().cast(),
                    message.len(),
                );
            }
            let end = message.iter().position(|&c| c == 0).unwrap_or(0);
            return Err(String::from_utf8_lossy(&message[..end]).into_owned());
        }
        Ok(Self {
            text: text.to_owned(),
            compiled,
        })
    }

    /// Whether the pattern is anywhere in `text`.
    /// C: regex_match()
    pub(crate) fn matches(&self, text: &str) -> bool {
        let Ok(text) = CString::new(text) else {
            return false;
        };
        // SAFETY: the pattern was compiled, and the text ends with a NUL.
        unsafe { libc::regexec(&*self.compiled, text.as_ptr(), 0, std::ptr::null_mut(), 0) == 0 }
    }
}

impl Drop for Pattern {
    fn drop(&mut self) {
        // SAFETY: the pattern was compiled, and nothing uses it any more.
        unsafe { libc::regfree(&mut *self.compiled) }
    }
}

// These tests call into libc's regular expressions, which Miri cannot run.
#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_anywhere_unless_anchored() {
        let pattern = Pattern::new("(blessed|holy) w").expect("valid");
        assert!(pattern.matches("2 blessed wands"));
        assert!(!pattern.matches("an uncursed wand"));
        let pattern = Pattern::new("^You hear").expect("valid");
        assert!(!pattern.matches("Did You hear"));
    }

    #[test]
    fn a_bad_pattern_says_why() {
        assert!(!Pattern::new("a(b").expect_err("unbalanced").is_empty());
    }
}
