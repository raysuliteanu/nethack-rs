// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from hacklib.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// NetHack may be freely redistributed.  See license for details.

//! String, number and geometry helpers from `hacklib.c`.
//!
//! C strings are bytes, and NetHack's text can hold bytes above 0x7f, so
//! these work on byte slices and return owned byte strings where C edits a
//! buffer in place. Functions that only manage C memory have no port,
//! because Rust's slices and `Vec` do their work: `end_of_string()`, `c_eos()`,
//! `nh_snprintf()` and, in `strutil.c`, `Strlen_()` and the `strbuf_*()`
//! functions. `copy_bytes()` copies between file descriptors, for which
//! Rust has `std::io::copy()`.
//!
//! C writes several results into fixed `BUFSZ` buffers. Where C bounds the
//! copy, the port truncates at the same length; where C overflows the
//! buffer (undefined behaviour), the port does not reproduce it.
//!
//! C: hacklib.c

use crate::support::coord::Coord;

/// The size of NetHack's standard text buffers.
/// C: BUFSZ
pub const BUFSZ: usize = 256;

/// A byte as a C `char` value: `char` is unsigned on aarch64 Linux and
/// signed on the other lanes, which changes how bytes above 0x7f compare.
fn c_char_value(byte: u8) -> i32 {
    if cfg!(all(target_arch = "aarch64", not(target_vendor = "apple"))) {
        i32::from(byte)
    } else {
        i32::from(byte as i8)
    }
}

/// C: hacklib.c:digit()
pub fn digit(c: u8) -> bool {
    c.is_ascii_digit()
}

/// A letter, counting '@' as one.
/// C: hacklib.c:letter()
pub fn letter(c: u8) -> bool {
    (b'@'..=b'Z').contains(&c) || c.is_ascii_lowercase()
}

/// C: hacklib.c:highc()
pub fn upper_char(c: u8) -> u8 {
    if c.is_ascii_lowercase() { c & !0o40 } else { c }
}

/// C: hacklib.c:lowc()
pub fn lower_char(c: u8) -> u8 {
    if c.is_ascii_uppercase() { c | 0o40 } else { c }
}

/// C: hacklib.c:lcase()
pub fn lowercase(s: &mut [u8]) {
    for c in s {
        *c = lower_char(*c);
    }
}

/// C: hacklib.c:ucase()
pub fn uppercase(s: &mut [u8]) {
    for c in s {
        *c = upper_char(*c);
    }
}

/// Capitalizes the first character.
/// C: hacklib.c:upstart()
pub fn capitalize_first(s: &mut [u8]) {
    if let Some(first) = s.first_mut() {
        *first = upper_char(*first);
    }
}

/// Capitalizes the first letter of every space-separated word.
/// C: hacklib.c:upwords()
pub fn capitalize_words(s: &mut [u8]) {
    let mut space = true;
    for c in s {
        if *c == b' ' {
            space = true;
        } else if space && letter(*c) {
            *c = upper_char(*c);
            space = false;
        } else {
            space = false;
        }
    }
}

/// Collapses runs of spaces and tabs to one space and drops leading and
/// trailing ones; a newline ends the string.
/// C: hacklib.c:mungspaces()
pub fn collapse_spaces(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut was_space = true;
    for &byte in s {
        if byte == b'\n' {
            break;
        }
        let c = if byte == b'\t' { b' ' } else { byte };
        if c != b' ' || !was_space {
            out.push(c);
        }
        was_space = c == b' ';
    }
    if was_space && !out.is_empty() {
        out.pop();
    }
    out
}

/// Leading and trailing spaces and tabs removed.
/// C: hacklib.c:trimspaces()
pub fn trim_spaces(s: &[u8]) -> &[u8] {
    let blank = |c: &u8| *c == b' ' || *c == b'\t';
    let start = s.iter().position(|c| !blank(c)).unwrap_or(s.len());
    let end = s.iter().rposition(|c| !blank(c)).map_or(start, |i| i + 1);
    &s[start..end.max(start)]
}

/// Cut at the last newline, and at a carriage return just before it.
/// C: hacklib.c:strip_newline()
pub fn strip_newline(s: &[u8]) -> &[u8] {
    match s.iter().rposition(|&c| c == b'\n') {
        Some(p) if p > 0 && s[p - 1] == b'\r' => &s[..p - 1],
        Some(p) => &s[..p],
        None => s,
    }
}

/// Whether `s` starts with `prefix`, optionally ignoring case.
/// C: hacklib.c:str_start_is()
pub fn starts_with(s: &[u8], prefix: &[u8], ignore_case: bool) -> bool {
    s.len() >= prefix.len()
        && s.iter().zip(prefix).all(|(&a, &b)| {
            if ignore_case {
                lower_char(a) == lower_char(b)
            } else {
                a == b
            }
        })
}

/// C: hacklib.c:str_end_is()
pub fn ends_with(s: &[u8], suffix: &[u8]) -> bool {
    s.ends_with(suffix)
}

/// The length of the longest newline-separated line.
/// C: hacklib.c:str_lines_maxlen()
pub fn longest_line_length(s: &[u8]) -> i32 {
    s.split(|&c| c == b'\n')
        .map(|line| line.len() as i32)
        .max()
        .unwrap_or(0)
}

/// Appends one character.
/// C: hacklib.c:strkitten()
pub fn append_char(s: &mut Vec<u8>, c: u8) {
    s.push(c);
}

/// At most `n` characters of `source`, stopping at a newline.
/// C: hacklib.c:copynchars()
pub fn copy_n_chars(source: &[u8], n: i32) -> Vec<u8> {
    source
        .iter()
        .take(n.max(0) as usize)
        .take_while(|&&c| c != b'\n')
        .copied()
        .collect()
}

/// `new` in the case of `old`.
/// C: hacklib.c:chrcasecpy()
pub fn copy_char_case(old: u8, new: u8) -> u8 {
    if old.is_ascii_lowercase() {
        new.to_ascii_lowercase()
    } else if old.is_ascii_uppercase() {
        new.to_ascii_uppercase()
    } else {
        new
    }
}

/// Replaces `buf[at..]` with `source`, keeping the case of the characters it
/// overwrites; past the old end, the case of the last character carries on.
/// C reads `destination[-1]` when `destination` starts empty, so `at` must then be past the
/// start of `buf`.
/// C: hacklib.c:strcasecpy()
pub fn copy_case(buf: &mut Vec<u8>, at: usize, source: &[u8]) {
    let mut destination = at;
    let mut exhausted = 0;
    for &new in source {
        if exhausted == 0 && destination >= buf.len() {
            exhausted = 1;
        }
        let c = copy_char_case(buf[destination - exhausted], new);
        if destination < buf.len() {
            buf[destination] = c;
        } else {
            buf.push(c);
        }
        destination += 1;
    }
    buf.truncate(destination);
}

/// `compare_ignore_case_n()` with no length limit.
/// C macro: global.h:strcmpi()
pub fn compare_ignore_case(s1: &[u8], s2: &[u8]) -> i32 {
    compare_ignore_case_n(s1, s2, -1)
}

/// The possessive form of a name.
/// C: hacklib.c:s_suffix()
pub fn s_suffix(s: &[u8]) -> Vec<u8> {
    let mut buf = s.to_vec();
    if compare_ignore_case(&buf, b"it") == 0 {
        buf.push(b's');
    } else if compare_ignore_case(&buf, b"you") == 0 {
        buf.push(b'r');
    } else if buf.last() == Some(&b's') {
        buf.push(b'\'');
    } else {
        buf.extend_from_slice(b"'s");
    }
    buf
}

/// The gerund of a verb ("tip" to "tipping"), keeping a trailing " on",
/// " off" or " with".
/// C: hacklib.c:ing_suffix()
pub fn ing_suffix(s: &[u8]) -> Vec<u8> {
    const VOWEL: &[u8] = b"aeiouwy";
    let tail_is = |buf: &[u8], tail: &[u8]| {
        buf.len() >= tail.len() && compare_ignore_case(&buf[buf.len() - tail.len()..], tail) == 0
    };
    let mut buf = s.to_vec();
    let mut on_or_off = Vec::new();
    if tail_is(&buf, b" on") || tail_is(&buf, b" off") || tail_is(&buf, b" with") {
        let space = buf
            .iter()
            .rposition(|&c| c == b' ')
            .expect("the tail has a space");
        on_or_off = buf.split_off(space);
    }
    let p = buf.len();
    if tail_is(&buf, b"er") {
        // "slither" + "ing"
    } else if p >= 3
        && !VOWEL.contains(&buf[p - 1])
        && VOWEL.contains(&buf[p - 2])
        && !VOWEL.contains(&buf[p - 3])
    {
        // "tip" -> "tipp" + "ing"
        buf.push(buf[p - 1]);
    } else if tail_is(&buf, b"ie") {
        // "vie" -> "vy" + "ing"
        buf[p - 2] = b'y';
        buf.truncate(p - 1);
    } else if p >= 1 && buf[p - 1] == b'e' {
        // "grease" -> "greas" + "ing"
        buf.truncate(p - 1);
    }
    buf.extend_from_slice(b"ing");
    buf.extend_from_slice(&on_or_off);
    buf
}

/// The trivial text encryption of the rumors and other data files.
/// C: hacklib.c:xcrypt()
pub fn xor_crypt(s: &[u8]) -> Vec<u8> {
    let mut bitmask = 1;
    s.iter()
        .map(|&c| {
            let out = if c & (32 | 64) != 0 { c ^ bitmask } else { c };
            bitmask <<= 1;
            if bitmask >= 32 {
                bitmask = 1;
            }
            out
        })
        .collect()
}

/// Whether `s` holds only spaces and tabs.
/// C: hacklib.c:onlyspace()
pub fn only_spaces(s: &[u8]) -> bool {
    s.iter().all(|&c| c == b' ' || c == b'\t')
}

/// Tabs expanded to the next multiple of 8 columns, truncated to
/// `BUFSZ - 1` characters.
/// C: hacklib.c:tabexpand()
pub fn expand_tabs(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(BUFSZ + 10);
    let mut index = 0;
    for &c in s {
        if c == b'\t' {
            loop {
                out.push(b' ');
                index += 1;
                if index % 8 == 0 {
                    break;
                }
            }
        } else {
            out.push(c);
            index += 1;
        }
        if index >= BUFSZ {
            out.truncate(BUFSZ - 1);
            break;
        }
    }
    out
}

/// A printable form of a character: "^A", "M-x", "^?".
/// C: hacklib.c:visctrl()
pub fn visible_char(c: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(4);
    if c & 0o200 != 0 {
        out.extend_from_slice(b"M-");
    }
    let c = c & 0o177;
    if c < 0o40 {
        out.extend_from_slice(&[b'^', c | 0o100]);
    } else if c == 0o177 {
        out.extend_from_slice(&[b'^', c & !0o100]);
    } else {
        out.push(c);
    }
    out
}

/// `original` without the characters in `strip`, at most `BUFSZ - 1` long.
/// C: hacklib.c:stripchars()
pub fn strip_chars(strip: &[u8], original: &[u8]) -> Vec<u8> {
    original
        .iter()
        .filter(|c| !strip.contains(c))
        .take(BUFSZ - 1)
        .copied()
        .collect()
}

/// C: hacklib.c:stripdigits()
pub fn strip_digits(s: &[u8]) -> Vec<u8> {
    s.iter().filter(|c| !c.is_ascii_digit()).copied().collect()
}

/// The first `original` in `s` replaced by `replacement`.
/// C: hacklib.c:strsubst()
pub fn substitute(s: &[u8], original: &[u8], replacement: &[u8]) -> Vec<u8> {
    match find(s, original) {
        Some(at) => [&s[..at], replacement, &s[at + original.len()..]].concat(),
        None => s.to_vec(),
    }
}

/// [`substitute`], finding `original` in any case.
/// C: hacklib.c:strsubsti()
pub fn substitute_ignore_case(s: &[u8], original: &[u8], replacement: &[u8]) -> Vec<u8> {
    match find_substring_ignore_case(s, original) {
        Some(at) => [&s[..at], replacement, &s[at + original.len()..]].concat(),
        None => s.to_vec(),
    }
}

/// The first position of `needle`, which an empty needle matches at 0, as
/// `strstr()` finds it.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Replaces the `n`th occurrence of `original` (every one if `n` is 0) with
/// `replacement`, at most `BUFSZ - 1` characters long; an empty `original`
/// inserts before the `n`th character. Returns the result and the number
/// of replacements; with none, `s` is unchanged.
/// C: hacklib.c:strNsubst()
pub fn substitute_n(s: &[u8], original: &[u8], replacement: &[u8], n: i32) -> (Vec<u8>, i32) {
    const LIMIT: usize = BUFSZ - 1;
    let mut out = Vec::with_capacity(BUFSZ);
    let (mut old_count, mut replaced_count) = (0, 0);
    let mut position = 0;
    while position < s.len() && out.len() < LIMIT {
        if (original.is_empty() || s[position..].starts_with(original)) && {
            old_count += 1;
            old_count == n || n == 0
        } {
            for &c in replacement {
                if out.len() >= LIMIT {
                    break;
                }
                out.push(c);
            }
            replaced_count += 1;
            if !original.is_empty() {
                position += original.len();
                continue;
            }
        }
        if out.len() < LIMIT {
            out.push(s[position]);
            position += 1;
        }
    }
    if original.is_empty() && n == old_count + 1 {
        for &c in replacement {
            if out.len() >= LIMIT {
                break;
            }
            out.push(c);
        }
        replaced_count += 1;
    }
    if replaced_count == 0 {
        return (s.to_vec(), 0);
    }
    (out, replaced_count)
}

/// The first `original` in `s`, found ignoring case, replaced by
/// `replacement`.
/// C: hacklib.c:strsubsti()
pub fn substitute_ignore_case(s: &[u8], original: &[u8], replacement: &[u8]) -> Vec<u8> {
    match find_substring_ignore_case(s, original) {
        Some(at) => [&s[..at], replacement, &s[at + original.len()..]].concat(),
        None => s.to_vec(),
    }
}

/// The position of `word` in a space-separated `list`.
/// C: hacklib.c:findword()
pub fn find_word(list: &[u8], word: &[u8], ignore_case: bool) -> Option<usize> {
    let mut p = 0;
    loop {
        while p < list.len() && list[p] == b' ' {
            p += 1;
        }
        if p >= list.len() {
            return None;
        }
        let end = p + word.len();
        let matches = end <= list.len()
            && if ignore_case {
                compare_ignore_case_n(&list[p..end], word, word.len() as i32) == 0
            } else {
                list[p..end] == *word
            };
        if matches && (end == list.len() || list[end] == b' ') {
            return Some(p);
        }
        p = p + 1 + list.get(p + 1..)?.iter().position(|&c| c == b' ')?;
    }
}

/// The ordinal suffix of a number: "st", "nd", "rd" or "th".
/// C: hacklib.c:ordin()
pub fn ordinal_suffix(n: i32) -> &'static str {
    let last_digit = n % 10;
    if last_digit == 0 || last_digit > 3 || (n % 100) / 10 == 1 {
        "th"
    } else if last_digit == 1 {
        "st"
    } else if last_digit == 2 {
        "nd"
    } else {
        "rd"
    }
}

/// A number with its sign: "+3", "-2", "+0".
/// C: hacklib.c:sitoa()
pub fn signed_to_string(n: i32) -> String {
    if n < 0 {
        n.to_string()
    } else {
        format!("+{n}")
    }
}

/// C: hacklib.c:sgn()
pub fn sign_of(n: i32) -> i32 {
    n.signum()
}

/// The number of moves between two points.
/// C: hacklib.c:distmin()
pub fn chebyshev_distance(a: Coord, b: Coord) -> i32 {
    let Coord { x: x0, y: y0 } = a;
    let Coord { x: x1, y: y1 } = b;
    // C stores the deltas in coordxy.
    let dx = (i32::from(x0) - i32::from(x1)) as i16;
    let dy = (i32::from(y0) - i32::from(y1)) as i16;
    i32::from(dx.wrapping_abs().max(dy.wrapping_abs()))
}

/// The squared Euclidean distance between two points.
/// C: hacklib.c:dist2()
pub fn distance_squared(a: Coord, b: Coord) -> i32 {
    let Coord { x: x0, y: y0 } = a;
    let Coord { x: x1, y: y1 } = b;
    let dx = i32::from((i32::from(x0) - i32::from(x1)) as i16);
    let dy = i32::from((i32::from(y0) - i32::from(y1)) as i16);
    dx * dx + dy * dy
}

/// The integer square root.
/// C: hacklib.c:isqrt()
pub fn integer_sqrt(mut value: i32) -> i32 {
    let (mut root, mut odd) = (0, 1);
    while value >= odd {
        value -= odd;
        odd += 2;
        root += 1;
    }
    root
}

/// Whether two points share a row, column or diagonal.
/// C: hacklib.c:online2()
pub fn shares_line(x0: i16, y0: i16, x1: i16, y1: i16) -> bool {
    let dx = i32::from(x0) - i32::from(x1);
    let dy = i32::from(y0) - i32::from(y1);
    dy == 0 || dx == 0 || dy == dx || dy == -dx
}

/// Case-insensitive comparison of at most `n` characters; a negative `n`
/// has no limit. Bytes above 0x7f order as each lane's C `char` does.
/// C: hacklib.c:strncmpi()
pub fn compare_ignore_case_n(s1: &[u8], s2: &[u8], n: i32) -> i32 {
    let limit = if n < 0 { usize::MAX } else { n as usize };
    let mut i = 0;
    while i < limit {
        match (s1.get(i), s2.get(i)) {
            (rest, None) => return i32::from(rest.is_some()),
            (None, Some(_)) => return -1,
            (Some(&a), Some(&b)) => {
                let (t1, t2) = (lower_char(a), lower_char(b));
                if t1 != t2 {
                    return if c_char_value(t1) > c_char_value(t2) {
                        1
                    } else {
                        -1
                    };
                }
            }
        }
        i += 1;
    }
    0
}

/// The position of `needle` in `s`, ignoring case.
/// C: hacklib.c:strstri()
pub fn find_substring_ignore_case(s: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    // C counts bytes in `char` tables, which wrap past 127 (signed) or 255
    // (unsigned) occurrences.
    const TABSIZ: usize = 0x20;
    let (mut text_table, mut substring_table) = ([0_u8; TABSIZ], [0_u8; TABSIZ]);
    for &c in s {
        text_table[usize::from(c) & (TABSIZ - 1)] =
            text_table[usize::from(c) & (TABSIZ - 1)].wrapping_add(1);
    }
    for &c in needle {
        substring_table[usize::from(c) & (TABSIZ - 1)] =
            substring_table[usize::from(c) & (TABSIZ - 1)].wrapping_add(1);
    }
    let k = s.len() as isize - needle.len() as isize;
    if k < 0 {
        return None;
    }
    if substring_table
        .iter()
        .zip(&text_table)
        .any(|(&b, &a)| c_char_value(b) > c_char_value(a))
    {
        return None;
    }
    (0..=k as usize).find(|&i| {
        s[i..i + needle.len()]
            .iter()
            .zip(needle)
            .all(|(&a, &b)| lower_char(a) == lower_char(b))
    })
}

/// Whether two strings are equal once the `ignore` characters are
/// skipped, optionally ignoring case.
/// C: hacklib.c:fuzzymatch()
pub fn fuzzy_match(s1: &[u8], s2: &[u8], ignore: &[u8], ignore_case: bool) -> bool {
    let mut a = s1.iter().copied().filter(|c| !ignore.contains(c));
    let mut b = s2.iter().copied().filter(|c| !ignore.contains(c));
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(c1), Some(c2)) => {
                let same = if ignore_case {
                    lower_char(c1) == lower_char(c2)
                } else {
                    c1 == c2
                };
                if !same {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

/// `value` with bits `first_bit` and `second_bit` swapped.
/// C: hacklib.c:swapbits()
pub fn swap_bits(value: i32, first_bit: i32, second_bit: i32) -> i32 {
    let tmp = ((value >> first_bit) & 1) ^ ((value >> second_bit) & 1);
    value ^ (tmp.wrapping_shl(first_bit as u32) | tmp.wrapping_shl(second_bit as u32))
}

/// The UTF-8 encoding of a code point, or `None` for surrogates and values
/// past U+10FFFF. Like C, a negative value encodes as one truncated byte.
/// C: hacklib.c:unicodeval_to_utf8str()
pub fn unicode_to_utf8(code_point: i32) -> Option<Vec<u8>> {
    let u = code_point as u32;
    Some(if code_point < 0x80 {
        vec![code_point as u8]
    } else if code_point < 0x800 {
        vec![(192 + u / 64) as u8, (128 + u % 64) as u8]
    } else if u.wrapping_sub(0xd800) < 0x800 {
        return None;
    } else if code_point < 0x10000 {
        vec![
            (224 + u / 4096) as u8,
            (128 + u / 64 % 64) as u8,
            (128 + u % 64) as u8,
        ]
    } else if code_point < 0x110000 {
        vec![
            (240 + u / 262_144) as u8,
            (128 + u / 4096 % 64) as u8,
            (128 + u / 64 % 64) as u8,
            (128 + u % 64) as u8,
        ]
    } else {
        return None;
    })
}

/// Case-insensitive comparison in the "C" locale.
/// C: hacklib.c:case_insensitive_comp()
pub fn compare_lowercase(s1: &[u8], s2: &[u8]) -> i32 {
    let mut i = 0;
    loop {
        let u1 = s1.get(i).copied().unwrap_or(0).to_ascii_lowercase();
        let u2 = s2.get(i).copied().unwrap_or(0).to_ascii_lowercase();
        if u1 == 0 || u1 != u2 {
            return i32::from(u1) - i32::from(u2);
        }
        i += 1;
    }
}

/// The data models C recognizes: sizes of short, int, long, long long and
/// pointers, with a name and a platform.
const DATA_MODELS: [([i32; 5], &str, &str); 4] = [
    ([2, 4, 4, 8, 4], "ILP32LL64", "x86 32-bit"),
    ([2, 4, 4, 8, 8], "IL32LLP64", "Windows x64 64-bit"),
    ([2, 4, 8, 8, 8], "I32LP64", "Unix 64-bit"),
    ([2, 8, 8, 8, 8], "ILP64", "Unix ILP64"),
];

/// The name (`result_index` 0) or platform of a data model, or "Unknown".
/// C: hacklib.c:what_datamodel_is_this()
pub fn identify_data_model(
    result_index: i32,
    short_size: i32,
    int_size: i32,
    long_size: i32,
    long_long_size: i32,
    pointer_size: i32,
) -> &'static str {
    DATA_MODELS
        .iter()
        .find(|(sizes, _, _)| {
            *sizes
                == [
                    short_size,
                    int_size,
                    long_size,
                    long_long_size,
                    pointer_size,
                ]
        })
        .map_or(
            "Unknown",
            |&(_, name, platform)| if result_index == 0 { name } else { platform },
        )
}

/// The data model of this build, by name (`result_index` 0) or platform.
/// C: hacklib.c:datamodel()
pub fn data_model(result_index: i32) -> &'static str {
    use std::ffi::{c_int, c_long, c_longlong, c_short};
    let size = |n: usize| n as i32;
    identify_data_model(
        result_index,
        size(size_of::<c_short>()),
        size(size_of::<c_int>()),
        size(size_of::<c_long>()),
        size(size_of::<c_longlong>()),
        size(size_of::<*const u8>()),
    )
}

/// The whole number that `text` starts with, or 0.
/// C: atoi()
pub fn leading_integer(text: &str) -> i32 {
    let text = text.trim_start();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let number = digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0i32, |n, c| {
            n.wrapping_mul(10).wrapping_add(i32::from(c - b'0'))
        });
    if text.starts_with('-') {
        -number
    } else {
        number
    }
}
