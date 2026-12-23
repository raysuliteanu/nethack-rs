// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from objnam.c, hacklib.c, bones.c,
// options.c, eat.c, shk.c, do_name.c, rumors.c and polyself.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985,1993.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Michael Allison, 2008.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (C) 1987, 1988, 1989 by Ken Arromdee
// NetHack may be freely redistributed.  See license for details.

//! Object names (`objnam.c`): singular forms and reading a wished-for
//! object's name.
//!
//! C: objnam.c

use crate::game::{Game, ObjectId};
use crate::monster::monster_type::{FEMALE, MALE, NEUTRAL};
use crate::support::util::{
    compare_ignore_case, compare_ignore_case_n, copy_case, digit, find_substring_ignore_case,
    fuzzy_match, lower_char,
};
use crate::tables::ids::*;

/// True unless `s[at..]` exists and equals `word`, ignoring case.
/// C macro: objnam.c:BSTRCMPI()
fn differs_at_ignore_case(s: &[u8], at: isize, word: &[u8]) -> bool {
    at < 0 || compare_ignore_case(&s[at as usize..], word) != 0
}

/// C macro: objnam.c:BSTRNCMPI()
fn differs_at_ignore_case_n(s: &[u8], at: isize, word: &[u8], n: usize) -> bool {
    at < 0 || compare_ignore_case_n(&s[at as usize..], word, n as i32) != 0
}

/// Words `make_singular()` leaves alone.
/// C: special_subjs[]
const SPECIAL_SUBJS: [&[u8]; 11] = [
    b"erinys",
    b"manes",
    b"Cyclops",
    b"Hippocrates",
    b"Pelias",
    b"aklys",
    b"amnesia",
    b"detect monsters",
    b"paralysis",
    b"shape changers",
    b"nemesis",
];

/// Word pairs that don't fit the formulas.
/// C: one_off[]
const ONE_OFF: [(&[u8], &[u8]); 22] = [
    (b"child", b"children"),
    (b"cubus", b"cubi"),
    (b"culus", b"culi"),
    (b"Cyclops", b"Cyclopes"),
    (b"djinni", b"djinn"),
    (b"erinys", b"erinyes"),
    (b"foot", b"feet"),
    (b"fungus", b"fungi"),
    (b"goose", b"geese"),
    (b"knife", b"knives"),
    (b"labrum", b"labra"),
    (b"louse", b"lice"),
    (b"mouse", b"mice"),
    (b"mumak", b"mumakil"),
    (b"nemesis", b"nemeses"),
    (b"ovum", b"ova"),
    (b"ox", b"oxen"),
    (b"passerby", b"passersby"),
    (b"rtex", b"rtices"),
    (b"serum", b"sera"),
    (b"staff", b"staves"),
    (b"tooth", b"teeth"),
];

/// Words spelled the same in singular and plural, or left plural.
/// C: as_is[]
const AS_IS: [&[u8]; 33] = [
    b"boots",
    b"shoes",
    b"gloves",
    b"lenses",
    b"scales",
    b"eyes",
    b"gauntlets",
    b"iron bars",
    b"bison",
    b"deer",
    b"elk",
    b"fish",
    b"fowl",
    b"tuna",
    b"yaki",
    b"-hai",
    b"krill",
    b"manes",
    b"moose",
    b"ninja",
    b"sheep",
    b"ronin",
    b"roshi",
    b"shito",
    b"tengu",
    b"ki-rin",
    b"Nazgul",
    b"gunyoki",
    b"piranha",
    b"samurai",
    b"shuriken",
    b"haggis",
    b"Bordeaux",
];

/// Whether `base_text` ends in a "man" or "men" word that does not change
/// between singular and plural.
/// C: objnam.c:badman()
fn is_invariant_man_word(base_text: &[u8], to_plural: bool) -> bool {
    const NO_MEN: [&[u8]; 36] = [
        b"albu",
        b"antihu",
        b"anti",
        b"ata",
        b"auto",
        b"bildungsro",
        b"cai",
        b"cay",
        b"ceru",
        b"corner",
        b"decu",
        b"des",
        b"dura",
        b"fir",
        b"hanu",
        b"het",
        b"infrahu",
        b"inhu",
        b"nonhu",
        b"otto",
        b"out",
        b"prehu",
        b"protohu",
        b"subhu",
        b"superhu",
        b"talis",
        b"unhu",
        b"sha",
        b"hu",
        b"un",
        b"le",
        b"re",
        b"so",
        b"to",
        b"at",
        b"a",
    ];
    const NO_MAN: [&[u8]; 31] = [
        b"abdo", b"acu", b"agno", b"ceru", b"cogno", b"cycla", b"fleh", b"grava", b"hegu",
        b"preno", b"sonar", b"speci", b"dai", b"exa", b"fla", b"sta", b"teg", b"tegu", b"vela",
        b"da", b"hy", b"lu", b"no", b"nu", b"ra", b"ru", b"se", b"vi", b"ya", b"o", b"a",
    ];
    if base_text.len() < 4 {
        return false;
    }
    let list: &[&[u8]] = if to_plural { &NO_MEN } else { &NO_MAN };
    list.iter().any(|word| {
        let spot = base_text.len() as isize - (word.len() as isize + 3);
        !differs_at_ignore_case_n(base_text, spot, word, word.len())
            && (spot == 0 || base_text[spot as usize - 1] == b' ')
    })
}

/// Singular or plural forms that the formulas get wrong; may change `s`,
/// which ends at the end of the word being changed. True if decided.
/// C: objnam.c:singplur_lookup()
fn singular_plural_lookup(s: &mut Vec<u8>, to_plural: bool, alt_as_is: Option<&[&[u8]]>) -> bool {
    let end = s.len() as isize;
    let base_length = s.len();
    let ends = |s: &[u8], word: &[u8]| !differs_at_ignore_case(s, end - word.len() as isize, word);
    if AS_IS.iter().any(|w| ends(s, w)) || alt_as_is.is_some_and(|l| l.iter().any(|w| ends(s, w))) {
        return true;
    }
    if base_length > 5 && ends(s, b"craft") {
        return true;
    }
    if compare_ignore_case(s, b"slice") == 0 || compare_ignore_case(s, b"mongoose") == 0 {
        if to_plural {
            copy_case(s, base_length, b"s");
        }
        return true;
    }
    if to_plural
        && base_length > 2
        && compare_ignore_case(&s[base_length - 2..], b"ox") == 0
        && !(base_length > 5 && compare_ignore_case(&s[base_length - 6..], b"muskox") == 0)
    {
        copy_case(s, base_length, b"es");
        return true;
    }
    if to_plural {
        if base_length > 2
            && compare_ignore_case(&s[base_length - 3..], b"man") == 0
            && is_invariant_man_word(s, true)
        {
            copy_case(s, base_length, b"s");
            return true;
        }
    } else if base_length > 2
        && compare_ignore_case(&s[base_length - 3..], b"men") == 0
        && is_invariant_man_word(s, false)
    {
        return true;
    }
    for &(sing, plural) in &ONE_OFF {
        let (same, other) = if to_plural {
            (plural, sing)
        } else {
            (sing, plural)
        };
        if ends(s, same) {
            return true;
        }
        if ends(s, other) {
            copy_case(s, base_length - other.len(), same);
            return true;
        }
    }
    false
}

/// Where a compound phrase such as " of " starts in `s`.
/// C: objnam.c:singplur_compound()
fn singular_plural_compound(s: &[u8]) -> Option<usize> {
    const COMPOUNDS: [&[u8]; 18] = [
        b" of ",
        b" labeled ",
        b" called ",
        b" named ",
        b" above",
        b" versus ",
        b" from ",
        b" in ",
        b" on ",
        b" a la ",
        b" with",
        b" de ",
        b" d'",
        b" du ",
        b" au ",
        b"-in-",
        b"-at-",
        b"",
    ];
    (0..s.len()).find(|&p| {
        matches!(s[p], b' ' | b'-')
            && COMPOUNDS[..17]
                .iter()
                .any(|c| compare_ignore_case_n(&s[p..], c, c.len() as i32) == 0)
    })
}

/// The singular of `text`; for "foo of bar", only "foo" changes.
/// C: objnam.c:makesingular()
pub fn make_singular(text: &[u8]) -> Vec<u8> {
    let start = text.iter().take_while(|&&c| c == b' ').count();
    let text = &text[start..];
    // C reports an empty string with impossible().
    if text.is_empty() {
        return Vec::new();
    }
    // makeplural() of pronouns isn't reversible; force a singular one.
    let pronoun: Option<&[u8]> =
        if compare_ignore_case(b"they", text) == 0 || compare_ignore_case(b"them", text) == 0 {
            Some(b"it")
        } else if compare_ignore_case(b"their", text) == 0 {
            Some(b"its")
        } else {
            None
        };
    if let Some(pronoun) = pronoun {
        let mut s = pronoun.to_vec();
        if text[0] == crate::support::util::upper_char(text[0]) {
            s[0] = crate::support::util::upper_char(s[0]);
        }
        return s;
    }
    let mut base = text.to_vec();
    let excess = singular_plural_compound(&base).map(|p| {
        let excess = text[p..].to_vec();
        base.truncate(p);
        excess
    });
    'bottom: {
        if singular_plural_lookup(&mut base, false, Some(&SPECIAL_SUBJS)) {
            break 'bottom;
        }
        let p = base.len() as isize;
        let at = |i: isize| lower_char(base[(p - i) as usize]);
        if p >= 1 && at(1) == b's' {
            if p >= 2 && at(2) == b'e' {
                if p >= 3 && at(3) == b'i' {
                    // "ies"
                    let mins = !differs_at_ignore_case(&base, p - 7, b"cookies")
                        || (!differs_at_ignore_case(&base, p - 4, b"pies")
                            && (p - 4 == 0 || base[(p - 5) as usize] == b' '))
                        || (!differs_at_ignore_case(&base, p - 6, b"genies")
                            && (p - 6 == 0 || base[(p - 7) as usize] == b' '))
                        || !differs_at_ignore_case(&base, p - 5, b"mbies")
                        || !differs_at_ignore_case(&base, p - 5, b"yries");
                    if !mins {
                        copy_case(&mut base, (p - 3) as usize, b"y");
                        break 'bottom;
                    }
                } else {
                    // Wolves, but f to ves isn't fully reversible.
                    if p - 4 >= 0
                        && b"lraeiou".contains(&at(4))
                        && !differs_at_ignore_case(&base, p - 3, b"ves")
                    {
                        if differs_at_ignore_case(&base, p - 6, b"cloves")
                            && differs_at_ignore_case(&base, p - 6, b"nerves")
                        {
                            copy_case(&mut base, (p - 3) as usize, b"f");
                            break 'bottom;
                        }
                    } else if [
                        (4, &b"eses"[..]),
                        (4, b"oxes"),
                        (4, b"nxes"),
                        (4, b"ches"),
                        (4, b"uses"),
                        (4, b"shes"),
                        (4, b"sses"),
                        (5, b"atoes"),
                        (7, b"dingoes"),
                        (7, b"Aleaxes"),
                    ]
                    .iter()
                    .any(|&(n, w)| !differs_at_ignore_case(&base, p - n, w))
                    {
                        // Drop "es".
                        base.truncate((p - 2) as usize);
                        break 'bottom;
                    }
                }
            } else if !differs_at_ignore_case(&base, p - 2, b"us") {
                // Lotus, fungus, but not tengus or hezrous.
                if differs_at_ignore_case(&base, p - 6, b"tengus")
                    && differs_at_ignore_case(&base, p - 7, b"hezrous")
                {
                    break 'bottom;
                }
            } else if !differs_at_ignore_case(&base, p - 2, b"ss")
                || !differs_at_ignore_case(&base, p - 5, b" lens")
                || (p - 4 == 0 && compare_ignore_case(&base, b"lens") == 0)
            {
                break 'bottom;
            }
            // mins: drop "s".
            base.truncate((p - 1) as usize);
        } else {
            if !differs_at_ignore_case(&base, p - 3, b"men") && !is_invariant_man_word(&base, false)
            {
                copy_case(&mut base, (p - 2) as usize, b"an");
                break 'bottom;
            }
            // matzot -> matzo, algae -> alga
            if !differs_at_ignore_case(&base, p - 6, b"matzot")
                || !differs_at_ignore_case(&base, p - 2, b"ae")
                || !differs_at_ignore_case(&base, p - 4, b"eaux")
            {
                base.truncate((p - 1) as usize);
                break 'bottom;
            }
            // balactheria -> balactherium
            if p - 4 >= 0
                && compare_ignore_case(&base[(p - 2) as usize..], b"ia") == 0
                && b"lr".contains(&at(3))
                && at(4) == b'e'
            {
                copy_case(&mut base, (p - 1) as usize, b"um");
            }
        }
    }
    if let Some(excess) = excess {
        base.extend_from_slice(&excess);
    }
    base
}

/// Whether `base_text` ends in a "ch" word said with a k-sound, which takes
/// "s" rather than "es".
/// C: objnam.c:ch_ksound()
fn change_k_sound(base_text: &[u8]) -> bool {
    const CH_K: [&[u8]; 19] = [
        b"monarch",
        b"poch",
        b"tech",
        b"mech",
        b"stomach",
        b"psych",
        b"amphibrach",
        b"anarch",
        b"atriarch",
        b"azedarach",
        b"broch",
        b"gastrotrich",
        b"isopach",
        b"loch",
        b"oligarch",
        b"peritrich",
        b"sandarach",
        b"sumach",
        b"symposiarch",
    ];
    base_text.len() >= 4
        && CH_K.iter().any(|w| {
            !differs_at_ignore_case(base_text, base_text.len() as isize - w.len() as isize, w)
        })
}

/// The plural of `text`; for "foo of bar", only "foo" changes.
/// C: objnam.c:makeplural()
pub fn make_plural(text: &[u8]) -> Vec<u8> {
    const VOWELS: &[u8] = b"aeiouAEIOU";
    let start = text.iter().take_while(|&&c| c == b' ').count();
    let text = &text[start..];
    // C reports an empty string with impossible().
    if text.is_empty() {
        return b"s".to_vec();
    }
    // Pronouns; "her" and "it" are ambiguous.
    const GENDERS: [(&[u8], &[u8], &[u8]); 3] = [
        (b"he", b"him", b"his"),
        (b"she", b"her", b"her"),
        (b"it", b"it", b"its"),
    ];
    for (he, him, his) in GENDERS {
        let plural: Option<&[u8]> = if compare_ignore_case(he, text) == 0 {
            Some(b"they")
        } else if compare_ignore_case(him, text) == 0 {
            Some(b"them")
        } else if compare_ignore_case(his, text) == 0 {
            Some(b"their")
        } else {
            None
        };
        if let Some(plural) = plural {
            let mut s = plural.to_vec();
            if text[0] == crate::support::util::upper_char(text[0]) {
                s[0] = crate::support::util::upper_char(s[0]);
            }
            return s;
        }
    }
    let mut s = text.to_vec();
    // "pair of" stays.
    if starts_with_ignore_case(&s, b"pair of ") {
        return s;
    }
    let excess = singular_plural_compound(&s).map(|spot| {
        let excess = text[spot..].to_vec();
        s.truncate(spot);
        excess
    });
    // Strip blanks from the end; spot is the last character.
    while s.len() > 1 && s.last() == Some(&b' ') {
        s.pop();
    }
    'bottom: {
        let len = s.len();
        let spot = len as isize - 1;
        let ends = |s: &[u8], back: isize, word: &[u8]| {
            spot - back >= 0 && compare_ignore_case(&s[(spot - back) as usize..], word) == 0
        };
        // Single letters.
        if len == 1 || !crate::support::util::letter(s[spot as usize]) {
            s.extend_from_slice(b"'s");
            break 'bottom;
        }
        // Words that need no change.
        const ALREADY_PLURAL: [&[u8]; 3] = [b"ae", b"eaux", b"matzot"];
        if singular_plural_lookup(&mut s, true, Some(&ALREADY_PLURAL)) {
            break 'bottom;
        }
        if (len == 2 && compare_ignore_case(&s, b"ya") == 0) || (len >= 3 && ends(&s, 2, b" ya")) {
            break 'bottom;
        }
        // man/men ("Wiped out all cavemen."), but not shamans or humans.
        if len >= 3 && ends(&s, 2, b"man") && !is_invariant_man_word(&s, true) {
            copy_case(&mut s, len - 2, b"en");
            break 'bottom;
        }
        if lower_char(s[spot as usize]) == b'f' {
            let low_char = lower_char(s[spot as usize - 1]);
            if len >= 3 && ends(&s, 2, b"erf") {
                // "nerf" and "serf" just take "s".
            } else if b"lr".contains(&low_char) || VOWELS.contains(&low_char) {
                copy_case(&mut s, len - 1, b"ves");
                break 'bottom;
            }
        }
        // ium/ia (mycelia, baluchitheria)
        if len >= 3 && ends(&s, 2, b"ium") {
            copy_case(&mut s, len - 3, b"ia");
            break 'bottom;
        }
        // algae, larvae, hyphae
        if (len >= 4 && ends(&s, 3, b"alga"))
            || (len >= 5 && (ends(&s, 4, b"hypha") || ends(&s, 4, b"larva")))
            || (len >= 6 && ends(&s, 5, b"amoeba"))
            || (len >= 8 && ends(&s, 7, b"vertebra"))
        {
            copy_case(&mut s, len, b"e");
            break 'bottom;
        }
        // fungus/fungi, but buses, lotuses, wumpuses
        if len > 3
            && ends(&s, 1, b"us")
            && !((len >= 5 && ends(&s, 4, b"lotus")) || (len >= 6 && ends(&s, 5, b"wumpus")))
        {
            copy_case(&mut s, len - 2, b"i");
            break 'bottom;
        }
        // sis/ses (nemesis)
        if len >= 3 && ends(&s, 2, b"sis") {
            copy_case(&mut s, len - 2, b"es");
            break 'bottom;
        }
        // -eau/-eaux, but bureaus
        if len >= 3 && ends(&s, 2, b"eau") && differs_at_ignore_case(&s, spot - 5, b"bureau") {
            copy_case(&mut s, len, b"x");
            break 'bottom;
        }
        // matzoh/matzot
        if len >= 6 && (ends(&s, 5, b"matzoh") || ends(&s, 5, b"matzah")) {
            copy_case(&mut s, len - 2, b"ot");
            break 'bottom;
        }
        if len >= 5 && (ends(&s, 4, b"matzo") || ends(&s, 4, b"matza")) {
            copy_case(&mut s, len - 1, b"ot");
            break 'bottom;
        }
        let low_char = lower_char(s[spot as usize]);
        // codex/spadix/neocortex, but indexes
        if len >= 5
            && (ends(&s, 2, b"dex") || ends(&s, 2, b"dix") || ends(&s, 2, b"tex"))
            && !ends(&s, 4, b"index")
        {
            copy_case(&mut s, len - 2, b"ices");
            break 'bottom;
        }
        // Ends in z, x, s, ch, sh: add "es".
        if b"zxs".contains(&low_char)
            || (len >= 2
                && low_char == b'h'
                && b"cs".contains(&lower_char(s[spot as usize - 1]))
                && !(len >= 4 && lower_char(s[spot as usize - 1]) == b'c' && change_k_sound(&s)))
            || (len >= 4 && ends(&s, 2, b"ato"))
            || (len >= 5 && ends(&s, 4, b"dingo"))
        {
            copy_case(&mut s, len, b"es");
            break 'bottom;
        }
        // y after a consonant: "ies".
        if low_char == b'y' && !VOWELS.contains(&lower_char(s[spot as usize - 1])) {
            copy_case(&mut s, len - 1, b"ies");
            break 'bottom;
        }
        copy_case(&mut s, len, b"s");
    }
    if let Some(excess) = excess {
        s.extend_from_slice(&excess);
    }
    s
}

/// A name the player or a bones file gave slime molds.
/// C: struct fruit
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fruit {
    /// C: fname
    pub name: Vec<u8>,
    /// Kept in a slime mold's `Object::special`.
    /// C: fid
    pub id: i32,
}

/// Whether `u_str`, from the player, names `o_str`, from `objects[]`:
/// ignoring case, spaces and hyphens, with some variant spellings and,
/// with `retry_inverted`, "foo of bar" against "bar foo".
/// C: objnam.c:wishymatch()
pub fn wish_match(u_str: &[u8], o_str: &[u8], retry_inverted: bool) -> bool {
    const DETECT_SP: &[u8] = b"detect ";
    const SP_DETECTION: &[u8] = b" detection";
    let fuzzy = |a: &[u8], b: &[u8]| fuzzy_match(a, b, b" -", true);
    if fuzzy(u_str, o_str) {
        return true;
    }
    if retry_inverted {
        let inverted = |s: &[u8], of: usize| {
            let mut buf = s[of + 4..].to_vec();
            buf.push(b' ');
            buf.extend_from_slice(&s[..of]);
            buf
        };
        match (
            find_substring_ignore_case(u_str, b" of "),
            find_substring_ignore_case(o_str, b" of "),
        ) {
            (Some(u_of), None) if fuzzy(&inverted(u_str, u_of), o_str) => return true,
            (None, Some(o_of)) if fuzzy(u_str, &inverted(o_str, o_of)) => return true,
            _ => {}
        }
    }
    if o_str.starts_with(b"dwarvish ") {
        if compare_ignore_case_n(u_str, b"dwarven ", 8) == 0 {
            return fuzzy(&u_str[8..], &o_str[9..]);
        }
    } else if o_str.starts_with(b"elven ") {
        if compare_ignore_case_n(u_str, b"elvish ", 7) == 0 {
            return fuzzy(&u_str[7..], &o_str[6..]);
        } else if compare_ignore_case_n(u_str, b"elfin ", 6) == 0 {
            return fuzzy(&u_str[6..], &o_str[6..]);
        }
    } else if find_substring_ignore_case(o_str, b"helm").is_some()
        && find_substring_ignore_case(u_str, b"helmet").is_some()
    {
        let buf = crate::support::util::substitute(u_str, b"helmet", b"helm");
        return wish_match(&buf, o_str, true);
    } else if find_substring_ignore_case(o_str, b"gauntlets").is_some()
        && find_substring_ignore_case(u_str, b"gloves").is_some()
    {
        let buf = crate::support::util::substitute(u_str, b"gloves", b"gauntlets");
        return wish_match(&buf, o_str, true);
    } else if o_str.starts_with(DETECT_SP) {
        // "<foo> detection" against "detect <foo>"
        if let Some(p) = find_substring_ignore_case(u_str, SP_DETECTION)
            && p + SP_DETECTION.len() == u_str.len()
        {
            let mut buf = DETECT_SP.to_vec();
            buf.extend_from_slice(&u_str[..p]);
            // "detect monster" -> "detect monsters"
            if compare_ignore_case(&u_str[..p], b"monster") == 0 {
                buf.push(b's');
            }
            return fuzzy(&buf, o_str);
        }
    } else if find_substring_ignore_case(o_str, SP_DETECTION).is_some() {
        // "detect <foo>s" against "<foo> detection"
        if compare_ignore_case_n(u_str, DETECT_SP, DETECT_SP.len() as i32) == 0 {
            let mut buf = make_singular(&u_str[DETECT_SP.len()..]);
            buf.extend_from_slice(SP_DETECTION);
            return fuzzy(&buf, o_str);
        }
    } else if find_substring_ignore_case(o_str, b"ability").is_some() {
        // "{potion(s),ring} of {gain,restore,sustain} abilities"
        if let Some(p) = find_substring_ignore_case(u_str, b"abilities")
            && p + b"abilities".len() == u_str.len()
        {
            let mut buf = u_str[..p].to_vec();
            buf.extend_from_slice(b"ability");
            return fuzzy(&buf, o_str);
        }
    } else if o_str == b"aluminum" && compare_ignore_case(u_str, b"aluminium") == 0 {
        return fuzzy(&u_str[9..], &o_str[8..]);
    }
    false
}

/// C: BUFSZ
const BUFSZ: usize = 256;
/// Where C's three buffers sit in [`ObjectNameParse::mem`]: the player's text,
/// `globbuf` and `fruitbuf`.
const BP_BUF: usize = 0;
const GLOBBUF: usize = BUFSZ;
const FRUITBUF: usize = 2 * BUFSZ;
/// Random tins, and the values of `contents`.
/// C: RANDOM_TIN
const RANDOM_TIN: i32 = -2;
const TIN_UNDEFINED: i32 = 0;
const TIN_EMPTY: i32 = 1;
const TIN_SPINACH: i32 = 2;
/// C: SPE_LIM
const SPE_LIM: i32 = 99;
/// C: WT_IRON_BALL_INCR
const WT_IRON_BALL_INCR: u32 = 160;

/// Class names and their classes.
/// C: wrp[], wrpsym[]
const WRP: [(&[u8], i8); 13] = [
    (b"wand", WAND_CLASS),
    (b"ring", RING_CLASS),
    (b"potion", POTION_CLASS),
    (b"scroll", SCROLL_CLASS),
    (b"gem", GEM_CLASS),
    (b"amulet", AMULET_CLASS),
    (b"spellbook", SPBOOK_CLASS),
    (b"spell book", SPBOOK_CLASS),
    (b"weapon", WEAPON_CLASS),
    (b"armor", ARMOR_CLASS),
    (b"tool", TOOL_CLASS),
    (b"food", FOOD_CLASS),
    (b"comestible", FOOD_CLASS),
];

/// Wishable subranges of objects.
/// C: o_ranges[]
const O_RANGES: [(&[u8], i8, i16, i16); 19] = [
    (b"bag", TOOL_CLASS, SACK, BAG_OF_TRICKS),
    (b"lamp", TOOL_CLASS, OIL_LAMP, MAGIC_LAMP),
    (b"candle", TOOL_CLASS, TALLOW_CANDLE, WAX_CANDLE),
    (b"horn", TOOL_CLASS, TOOLED_HORN, HORN_OF_PLENTY),
    (b"shield", ARMOR_CLASS, SMALL_SHIELD, SHIELD_OF_REFLECTION),
    (b"hat", ARMOR_CLASS, FEDORA, DUNCE_CAP),
    (b"helm", ARMOR_CLASS, ELVEN_LEATHER_HELM, HELM_OF_TELEPATHY),
    (
        b"gloves",
        ARMOR_CLASS,
        LEATHER_GLOVES,
        GAUNTLETS_OF_DEXTERITY,
    ),
    (
        b"gauntlets",
        ARMOR_CLASS,
        LEATHER_GLOVES,
        GAUNTLETS_OF_DEXTERITY,
    ),
    (b"boots", ARMOR_CLASS, LOW_BOOTS, LEVITATION_BOOTS),
    (b"shoes", ARMOR_CLASS, LOW_BOOTS, IRON_SHOES),
    (b"cloak", ARMOR_CLASS, MUMMY_WRAPPING, CLOAK_OF_DISPLACEMENT),
    (b"shirt", ARMOR_CLASS, HAWAIIAN_SHIRT, T_SHIRT),
    (
        b"dragon scales",
        ARMOR_CLASS,
        GRAY_DRAGON_SCALES,
        YELLOW_DRAGON_SCALES,
    ),
    (
        b"dragon scale mail",
        ARMOR_CLASS,
        GRAY_DRAGON_SCALE_MAIL,
        YELLOW_DRAGON_SCALE_MAIL,
    ),
    (b"sword", WEAPON_CLASS, SHORT_SWORD, KATANA),
    (b"venom", VENOM_CLASS, BLINDING_VENOM, ACID_VENOM),
    (b"gray stone", GEM_CLASS, LUCKSTONE, FLINT),
    (b"grey stone", GEM_CLASS, LUCKSTONE, FLINT),
];

/// Alternate spellings.
/// C: spellings[]
const SPELLINGS: [(&[u8], i16); 46] = [
    (b"pickax", PICK_AXE),
    (b"whip", BULLWHIP),
    (b"saber", SILVER_SABER),
    (b"silver sabre", SILVER_SABER),
    (b"smooth shield", SHIELD_OF_REFLECTION),
    (b"grey dragon scale mail", GRAY_DRAGON_SCALE_MAIL),
    (b"grey dragon scales", GRAY_DRAGON_SCALES),
    (b"iron ball", HEAVY_IRON_BALL),
    (b"lantern", BRASS_LANTERN),
    (b"mattock", DWARVISH_MATTOCK),
    (b"amulet of poison resistance", AMULET_VERSUS_POISON),
    (b"amulet of protection", AMULET_OF_GUARDING),
    (b"amulet of telepathy", AMULET_OF_ESP),
    (b"helm of esp", HELM_OF_TELEPATHY),
    (b"gauntlets of ogre power", GAUNTLETS_OF_POWER),
    (b"gauntlets of giant strength", GAUNTLETS_OF_POWER),
    (b"elven chain mail", ELVEN_MITHRIL_COAT),
    (b"silver shield", SHIELD_OF_REFLECTION),
    (b"potion of sleep", POT_SLEEPING),
    (b"scroll of recharging", SCR_CHARGING),
    (b"recharging", SCR_CHARGING),
    (b"stone", ROCK),
    (b"camera", EXPENSIVE_CAMERA),
    (b"tee shirt", T_SHIRT),
    (b"can", TIN),
    (b"can opener", TIN_OPENER),
    (b"kelp", KELP_FROND),
    (b"eucalyptus", EUCALYPTUS_LEAF),
    (b"lembas", LEMBAS_WAFER),
    (b"tripe", TRIPE_RATION),
    (b"cookie", FORTUNE_COOKIE),
    (b"pie", CREAM_PIE),
    (b"huge meatball", ENORMOUS_MEATBALL),
    (b"huge chunk of meat", ENORMOUS_MEATBALL),
    (b"marker", MAGIC_MARKER),
    (b"hook", GRAPPLING_HOOK),
    (b"grappling iron", GRAPPLING_HOOK),
    (b"grapnel", GRAPPLING_HOOK),
    (b"grapple", GRAPPLING_HOOK),
    (
        b"protection from shape shifters",
        RIN_PROTECTION_FROM_SHAPE_CHAN,
    ),
    (b"accuracy", RIN_INCREASE_ACCURACY),
    (b"box", LARGE_BOX),
    (b"luck stone", LUCKSTONE),
    (b"load stone", LOADSTONE),
    (b"touch stone", TOUCHSTONE),
    (b"flintstone", FLINT),
];

/// C: Japanese_items[]
const JAPANESE_ITEMS: [(i16, &[u8]); 13] = [
    (SHORT_SWORD, b"wakizashi"),
    (BROADSWORD, b"ninja-to"),
    (FLAIL, b"nunchaku"),
    (GLAIVE, b"naginata"),
    (LOCK_PICK, b"osaku"),
    (WOODEN_HARP, b"koto"),
    (MAGIC_HARP, b"magic koto"),
    (KNIFE, b"shito"),
    (PLATE_MAIL, b"tanko"),
    (HELMET, b"kabuto"),
    (LEATHER_GLOVES, b"yugake"),
    (FOOD_RATION, b"gunyoki"),
    (POT_BOOZE, b"sake"),
];

/// What [`Game::read_object_name`] read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Wish {
    /// An object.
    Object(ObjectId),
    /// No object matched (C null).
    Nothing,
    /// "nothing", "nil" or "none".
    /// C: no_wish
    NoWish,
    /// An artifact that the hero does not get after all.
    Denied,
}

/// How a parse step continues (C's `goto` targets).
enum Next {
    Fallthrough,
    Srch,
    Typfnd,
    Return(Wish),
    Any,
    Wiztrap,
    Retry,
}

/// C's `char *` fields are indices into [`ObjectNameParse::mem`], which
/// holds C's three buffers, so C's pointer comparisons and in-place edits
/// carry over.
/// C: struct _readobjnam_data
struct ObjectNameParse {
    mem: Vec<u8>,
    /// C: bp
    cursor: usize,
    /// C: origbp
    original_start: usize,
    /// C: oclass
    class: i8,
    /// C: un
    called: Option<usize>,
    /// C: dn
    description: Option<usize>,
    /// C: actualn
    actual_name: Option<usize>,
    name: Option<usize>,
    /// C: p
    scan: Option<usize>,
    /// C: cnt
    count: i32,
    /// C: spe
    enchantment: i32,
    /// C: spesgn
    enchantment_sign: i32,
    /// C: typ
    kind: i16,
    very: i32,
    /// C: rechrg
    recharged: i32,
    blessed: bool,
    uncursed: bool,
    /// C: iscursed
    cursed: bool,
    /// C: ispoisoned
    poisoned: bool,
    /// C: isgreased
    greased: bool,
    /// C: eroded
    erosion: i32,
    /// C: eroded2
    corrosion: i32,
    erosion_proof: bool,
    locked: bool,
    unlocked: bool,
    broken: bool,
    /// An open door, in wizard mode.
    /// C: open
    open: bool,
    /// C: doorless
    doorless: bool,
    /// Looted furniture or a disturbed grave, in wizard mode.
    /// C: looted
    looted: bool,
    real: bool,
    fake: bool,
    /// C: halfeaten
    half_eaten: bool,
    /// C: mntmp
    species: i16,
    contents: i32,
    /// C: islit
    lit: bool,
    unlabeled: bool,
    /// C: ishistoric
    historic: bool,
    /// C: isdiluted
    diluted: bool,
    trapped: i32,
    /// C: tvariety
    tin_variety: i32,
    /// C: mgend
    monster_gender: i32,
    wetness: i32,
    /// C: gsize
    glob_size: i32,
    /// C: ftype
    fruit_id: i32,
    /// The full name of an artifact, which C also keeps in `name`.
    artifact_name: Option<&'static str>,
}

impl ObjectNameParse {
    /// The C string at `at`.
    fn s(&self, at: usize) -> &[u8] {
        let end = self.mem[at..]
            .iter()
            .position(|&c| c == 0)
            .expect("NUL-terminated");
        &self.mem[at..at + end]
    }

    /// The end of the string at `at`.
    /// C: hacklib.c:eos()
    fn end_of_string(&self, at: usize) -> usize {
        at + self.s(at).len()
    }

    fn find_ignore_case(&self, at: usize, needle: &[u8]) -> Option<usize> {
        find_substring_ignore_case(self.s(at), needle).map(|i| at + i)
    }

    /// For a `monster_type` given as an index.
    /// C macro: objnam.c:BSTRCMPI()
    fn differs_at_ignore_case(&self, monster_type: isize, word: &[u8]) -> bool {
        monster_type < self.cursor as isize
            || compare_ignore_case(self.s(monster_type as usize), word) != 0
    }

    /// Writes `source` and a NUL at `at`.
    fn write_string_at(&mut self, at: usize, source: &[u8]) {
        self.mem[at..at + source.len()].copy_from_slice(source);
        self.mem[at + source.len()] = 0;
    }

    /// The number at `at`, as C's `number_at()` reads it.
    fn number_at(&self, at: usize) -> i32 {
        let s = self.s(at);
        let (negative, digits) = match s.first() {
            Some(b'-') => (true, &s[1..]),
            Some(b'+') => (false, &s[1..]),
            _ => (false, s),
        };
        let n = digits
            .iter()
            .take_while(|c| digit(**c))
            .fold(0i32, |n, &c| {
                n.wrapping_mul(10).wrapping_add(i32::from(c - b'0'))
            });
        if negative { -n } else { n }
    }
}

/// Whether `s` starts with `word`, whatever its case: C's `!strncmpi(s,
/// word, strlen(word))`.
/// C: hacklib.c:strncmpi()
pub(crate) fn starts_with_ignore_case(s: &[u8], word: &[u8]) -> bool {
    compare_ignore_case_n(s, word, word.len() as i32) == 0
}

impl Game {
    /// The object type named `name` in class `class` (any class if 0),
    /// chosen by probability among the matches; `extra_probability` is added to
    /// each one's chance. `STRANGE_OBJECT` if none.
    /// C: objnam.c:rnd_otyp_by_namedesc()
    pub fn random_type_by_name_or_description(
        &mut self,
        name: &[u8],
        class: i8,
        extra_probability: i32,
    ) -> i16 {
        if name.is_empty() {
            return STRANGE_OBJECT;
        }
        let check_of = find_substring_ignore_case(name, b" of ").is_none();
        let (low, high) = if class != 0 {
            (
                self.object_types.bases[class as usize],
                self.object_types.bases[class as usize + 1] - 1,
            )
        } else {
            (MAXOCLASSES as i32, NUM_OBJECTS as i32 - 1)
        };
        let partial = |type_name: &str| {
            check_of
                && find_substring_ignore_case(type_name.as_bytes(), b" of ")
                    .is_some_and(|of| wish_match(name, &type_name.as_bytes()[of + 4..], false))
        };
        let mut valid_objects = Vec::new();
        let mut max_probability = 0;
        for i in low..=high {
            let Some(type_name) = self.object_types.types[i as usize].name else {
                continue;
            };
            let description = self.object_types.description(i as usize);
            let i16_ = i as i16;
            if wish_match(name, type_name.as_bytes(), true)
                || (i16_ != BELL_OF_OPENING
                    && !(GLOB_OF_GRAY_OOZE..=GLOB_OF_BLACK_PUDDING).contains(&i16_)
                    && partial(type_name))
                || description.is_some_and(|d| wish_match(name, d.as_bytes(), false))
                || description.is_some_and(partial)
                || self.object_types.called_names[i as usize]
                    .as_ref()
                    .is_some_and(|called| wish_match(name, called.as_bytes(), false))
            {
                valid_objects.push(i16_);
                max_probability +=
                    i32::from(self.object_types.types[i as usize].probability) + extra_probability;
            }
        }
        if !valid_objects.is_empty() && max_probability != 0 {
            let mut prob = self.rng.below(max_probability);
            let mut i = 0;
            while i < valid_objects.len() - 1 {
                prob -= i32::from(self.object_types.types[valid_objects[i] as usize].probability)
                    + extra_probability;
                if prob < 0 {
                    break;
                }
                i += 1;
            }
            return valid_objects[i];
        }
        STRANGE_OBJECT
    }

    /// The object a player names, as when wishing; `None` text makes a
    /// random object.
    /// C: objnam.c:readobjnam()
    /// C: objnam.c:readobjnam_init()
    pub fn read_object_name(&mut self, text: Option<&[u8]>) -> Result<Wish, &'static str> {
        let mut d = ObjectNameParse {
            mem: vec![0; 3 * BUFSZ],
            cursor: BP_BUF,
            original_start: BP_BUF,
            class: 0,
            called: None,
            description: None,
            actual_name: None,
            name: None,
            scan: None,
            count: 0,
            enchantment: 0,
            enchantment_sign: 0,
            kind: 0,
            very: 0,
            recharged: 0,
            blessed: false,
            uncursed: false,
            cursed: false,
            poisoned: false,
            greased: false,
            erosion: 0,
            corrosion: 0,
            erosion_proof: false,
            locked: false,
            unlocked: false,
            broken: false,
            open: false,
            doorless: false,
            looted: false,
            real: false,
            fake: false,
            half_eaten: false,
            species: NON_PM,
            contents: TIN_UNDEFINED,
            lit: false,
            unlabeled: false,
            historic: false,
            diluted: false,
            trapped: 0,
            tin_variety: RANDOM_TIN,
            monster_gender: -1,
            wetness: 0,
            glob_size: 0,
            fruit_id: self.action_context.current_fruit,
            artifact_name: None,
        };
        let mut next = match text {
            None => Next::Any,
            Some(text) => {
                let text = crate::support::util::collapse_spaces(text);
                let text = &text[..text.len().min(BUFSZ - 1)];
                if [&b"nothing"[..], b"nil", b"none"]
                    .iter()
                    .any(|w| compare_ignore_case(text, w) == 0)
                {
                    return Ok(Wish::NoWish);
                }
                d.write_string_at(BP_BUF, text);
                d.write_string_at(FRUITBUF, text);
                if self.read_object_name_preparse(&mut d) {
                    Next::Any
                } else {
                    if d.count == 0 {
                        // 2 if makesingular() changes the string.
                        d.count = 1;
                    }
                    read_object_name_parse_charges(&mut d);
                    self.read_object_name_postparse1(&mut d)?
                }
            }
        };
        loop {
            next = match next {
                Next::Fallthrough | Next::Retry => match self.read_object_name_postparse2(&mut d) {
                    Next::Fallthrough => Next::Srch,
                    other => other,
                },
                Next::Srch => match self.read_object_name_postparse3(&mut d)? {
                    Next::Fallthrough => Next::Wiztrap,
                    other => other,
                },
                Next::Wiztrap => {
                    if self.wizard_mode && d.class == 0 {
                        let wish = crate::object::terrain_wishes::TerrainWish {
                            blessed: d.blessed,
                            looted: d.looted,
                            locked: d.locked,
                            open: d.open,
                            broken: d.broken,
                            doorless: d.doorless,
                            trapped: d.trapped,
                        };
                        let text = d.s(d.cursor).to_vec();
                        if self.wish_for_terrain(&text, wish) {
                            return Ok(Wish::Denied); // C has no object either.
                        }
                    }
                    if d.class == 0 && d.kind == 0 {
                        let base = d.s(d.cursor);
                        let skill = if starts_with_ignore_case(base, b"polearm") {
                            Some(P_POLEARMS)
                        } else if starts_with_ignore_case(base, b"hammer") {
                            Some(P_HAMMER)
                        } else {
                            None
                        };
                        if let Some(skill) = skill {
                            d.kind = self.random_weapon_of_skill(skill);
                            next = Next::Typfnd;
                            continue;
                        }
                    }
                    if d.class == 0 {
                        return Ok(Wish::Nothing);
                    }
                    Next::Any
                }
                Next::Any => {
                    if d.class == 0 {
                        d.class = WRP[self.rng.below(WRP.len() as i32) as usize].1;
                    }
                    break;
                }
                Next::Typfnd => break,
                Next::Return(wish) => return Ok(wish),
            };
        }
        self.read_object_name_type_found(&mut d)
    }

    /// C: objnam.c:readobjnam_preparse()
    fn read_object_name_preparse(&mut self, d: &mut ObjectNameParse) -> bool {
        let mut saved_base = None;
        let mut result = true;
        loop {
            let base = d.s(d.cursor).to_vec();
            if base.is_empty() {
                break;
            }
            result = false;
            let is = |w: &[u8]| starts_with_ignore_case(&base, w);
            // C sets `l` to the length of the word it matched.
            let l = std::cell::Cell::new(0);
            let pick = |words: &[&[u8]]| {
                words
                    .iter()
                    .find(|w| is(w))
                    .map(|w| l.set(w.len()))
                    .is_some()
            };
            if pick(&[b"an ", b"a "]) {
                d.count = 1;
            } else if pick(&[b"the "]) {
            } else if d.count == 0 && digit(base[0]) && base != b"0" {
                d.count = d.number_at(d.cursor);
                while digit(d.mem[d.cursor]) {
                    d.cursor += 1;
                }
                while d.mem[d.cursor] == b' ' {
                    d.cursor += 1;
                }
                l.set(0);
            } else if base[0] == b'+' || base[0] == b'-' {
                d.enchantment_sign = if base[0] == b'+' { 1 } else { -1 };
                d.cursor += 1;
                d.enchantment = d.number_at(d.cursor);
                while digit(d.mem[d.cursor]) {
                    d.cursor += 1;
                }
                while d.mem[d.cursor] == b' ' {
                    d.cursor += 1;
                }
                l.set(0);
            } else if pick(&[b"blessed ", b"holy "]) {
                (d.blessed, d.uncursed, d.cursed) = (true, false, false);
            } else if pick(&[b"cursed ", b"unholy "]) {
                (d.cursed, d.blessed, d.uncursed) = (true, false, false);
            } else if pick(&[b"uncursed "]) {
                (d.uncursed, d.blessed, d.cursed) = (true, false, false);
            } else if pick(&[
                b"rustproof ",
                b"erodeproof ",
                b"corrodeproof ",
                b"fixed ",
                b"fireproof ",
                b"rotproof ",
                b"tempered ",
                b"crackproof ",
            ]) {
                d.erosion_proof = true;
            } else if pick(&[b"lit ", b"burning "]) {
                d.lit = true;
            } else if pick(&[b"unlit ", b"extinguished "]) {
                d.lit = false;
            } else if pick(&[b"moist ", b"wet "]) {
                // Only towels can be wet.
                d.wetness = if is(b"wet ") {
                    3 + self.rng.below(3)
                } else {
                    self.rng.roll(2)
                };
            } else if pick(&[b"unlabeled ", b"unlabelled ", b"blank "]) {
                d.unlabeled = true;
            } else if pick(&[b"poisoned "]) {
                d.poisoned = true;
            } else if pick(&[b"trapped "]) {
                // Honored only in wizard mode.
                d.trapped = i32::from(self.wizard_mode);
            } else if pick(&[b"untrapped "]) {
                d.trapped = 2;
            } else if pick(&[b"locked "]) {
                (d.locked, d.unlocked, d.broken) = (true, false, false);
                (d.open, d.doorless) = (false, false);
            } else if pick(&[b"unlocked "]) {
                (d.unlocked, d.locked, d.broken) = (true, false, false);
                (d.open, d.doorless) = (false, false);
            } else if pick(&[b"broken "]) {
                (d.broken, d.locked, d.unlocked) = (true, false, false);
                (d.open, d.doorless) = (false, false);
            } else if pick(&[b"open ", b"closed "]) {
                // Wizard-mode door states; both clear the lock states.
                (d.locked, d.broken, d.doorless) = (false, false, false);
                d.open = is(b"open ");
            } else if pick(&[b"doorless "]) {
                (d.locked, d.unlocked, d.broken) = (false, false, false);
                (d.open, d.doorless) = (false, true);
            } else if pick(&[b"looted ", b"disturbed "]) {
                d.looted = true; // Wizard-mode furniture only.
            } else if pick(&[b"greased "]) {
                d.greased = true;
            } else if pick(&[b"zombifying "]) {
                // Only for corpses, which need a monster type.
            } else if pick(&[b"very "]) {
                d.very = 1;
            } else if pick(&[b"thoroughly "]) {
                d.very = 2;
            } else if pick(&[b"rusty ", b"rusted ", b"burnt ", b"burned ", b"cracked "]) {
                d.erosion = 1 + d.very;
                d.very = 0;
            } else if pick(&[b"corroded ", b"rotted "]) {
                d.corrosion = 1 + d.very;
                d.very = 0;
            } else if pick(&[b"partly eaten ", b"partially eaten "]) {
                d.half_eaten = true;
            } else if pick(&[b"historic "]) {
                d.historic = true;
            } else if pick(&[b"diluted "]) {
                d.diluted = true;
            } else if pick(&[b"empty "]) {
                d.contents = TIN_EMPTY;
            } else if pick(&[b"small "]) {
                // Part of a monster name unless it is about a glob.
                if !starts_with_ignore_case(&base[l.get()..], b"glob")
                    && find_substring_ignore_case(&base[l.get()..], b" glob").is_none()
                {
                    break;
                }
                d.glob_size = 1;
            } else if pick(&[b"medium "]) {
                d.glob_size = 2;
            } else if pick(&[b"large "]) {
                if !starts_with_ignore_case(&base[l.get()..], b"glob")
                    && find_substring_ignore_case(&base[l.get()..], b" glob").is_none()
                {
                    break;
                }
                d.glob_size = if d.very != 1 { 3 } else { 4 };
            } else if pick(&[b"real "]) {
                d.real = true;
            } else if pick(&[b"fake "]) {
                (d.fake, d.real) = (true, false);
            } else if pick(&[b"female ", b"male ", b"neuter "]) {
                d.monster_gender = if is(b"female ") {
                    FEMALE
                } else if is(b"male ") {
                    MALE
                } else {
                    NEUTRAL
                };
                if saved_base.is_some() {
                    // Remove it from after "corpse/statue/figurine of".
                    let word = &base[..l.get()];
                    let rest = crate::support::util::substitute(&base, word, b"");
                    d.write_string_at(d.cursor, &rest);
                    l.set(0);
                }
            } else if (pick(&[b"corpse ", b"statue "]) || pick(&[b"figurine "]))
                && starts_with_ignore_case(&base[l.get()..], b"of ")
            {
                // Skip "statue of [a ]" to read gender words after it.
                saved_base = Some(d.cursor);
                l.set(l.get() + 3);
                for article in [&b"a "[..], b"an ", b"the "] {
                    if starts_with_ignore_case(&base[l.get()..], article) {
                        l.set(l.get() + article.len());
                        break;
                    }
                }
            } else {
                break;
            }
            d.cursor += l.get();
        }
        if let Some(saved_base) = saved_base {
            d.cursor = saved_base;
        }
        result
    }

    /// C: objnam.c:readobjnam_postparse1()
    fn read_object_name_postparse1(
        &mut self,
        d: &mut ObjectNameParse,
    ) -> Result<Next, &'static str> {
        d.scan = d.find_ignore_case(d.cursor, b" named ");
        if let Some(p) = d.scan {
            d.mem[p] = 0;
            d.name = Some(p + 7);
        }
        d.scan = d.find_ignore_case(d.cursor, b" called ");
        if let Some(p) = d.scan {
            d.mem[p] = 0;
            d.called = Some(p + 8);
            // "helmet called telepathy" is not "helmet" (a specific type)
            if let Some(r) = O_RANGES
                .iter()
                .find(|r| compare_ignore_case(d.s(d.cursor), r.0) == 0)
            {
                d.class = r.1;
                return Ok(Next::Srch);
            }
        }
        d.scan = d.find_ignore_case(d.cursor, b" labeled ");
        if let Some(p) = d.scan {
            d.mem[p] = 0;
            d.description = Some(p + 9);
        } else {
            d.scan = d.find_ignore_case(d.cursor, b" labelled ");
            if let Some(p) = d.scan {
                d.mem[p] = 0;
                d.description = Some(p + 10);
            }
        }
        d.scan = d.find_ignore_case(d.cursor, b" of spinach");
        if let Some(p) = d.scan {
            d.mem[p] = 0;
            d.contents = TIN_SPINACH;
        }
        let yendor = self
            .object_types
            .description(AMULET_OF_YENDOR as usize)
            .expect("the Amulet has a description");
        d.scan = d.find_ignore_case(d.cursor, yendor.as_bytes());
        if let Some(p) = d.scan
            && (p == d.cursor || d.mem[p - 1] == b' ')
        {
            let mut s = d.cursor;
            for prefix in [&b"cheap "[..], b"plastic ", b"imitation "] {
                if starts_with_ignore_case(d.s(s), prefix) {
                    d.fake = true;
                    s += prefix.len();
                }
            }
            d.real = !d.fake;
            d.kind = if d.real {
                AMULET_OF_YENDOR
            } else {
                FAKE_AMULET_OF_YENDOR
            };
            return Ok(Next::Typfnd);
        }
        // Skip "pair of", "pairs of", "set of" and "sets of".
        if starts_with_ignore_case(d.s(d.cursor), b"pair of ") {
            d.cursor += 8;
            d.count *= 2;
        } else if starts_with_ignore_case(d.s(d.cursor), b"pairs of ") {
            d.cursor += 9;
            if d.count > 1 {
                d.count *= 2;
            }
        } else if starts_with_ignore_case(d.s(d.cursor), b"set of ") {
            d.cursor += 7;
        } else if starts_with_ignore_case(d.s(d.cursor), b"sets of ") {
            d.cursor += 8;
        }
        // Pudding globs, which must not be read as corpses.
        let i = d.s(d.cursor).len() as isize;
        let base = d.cursor as isize;
        d.scan = None;
        let mut globs = compare_ignore_case(d.s(d.cursor), b"glob") == 0
            || !d.differs_at_ignore_case(base + i - 5, b" glob")
            || compare_ignore_case(d.s(d.cursor), b"globs") == 0
            || !d.differs_at_ignore_case(base + i - 6, b" globs");
        if !globs {
            d.scan = d
                .find_ignore_case(d.cursor, b"glob of ")
                .or_else(|| d.find_ignore_case(d.cursor, b"globs of "));
            globs = d.scan.is_some();
        }
        if globs {
            let monster = match d.scan {
                None => d.s(d.cursor).to_vec(),
                Some(p) => {
                    let of = d.find_ignore_case(p, b" of ").expect("found above");
                    d.s(of + 4).to_vec()
                }
            };
            d.species = crate::monster::monster_type::name_to_monster(
                &String::from_utf8_lossy(&monster),
                None,
            );
            if d.species == NON_PM {
                d.species = self.rng.range(
                    i32::from(PM_BLACK_PUDDING - PM_GRAY_OOZE),
                    i32::from(PM_GRAY_OOZE),
                ) as i16;
            }
            if d.count < 2 && d.find_ignore_case(d.cursor, b"globs").is_some() {
                d.count = 2;
            }
            let name = self.monster_types[d.species as usize].names[NEUTRAL as usize]
                .expect("every monster has a neuter name");
            let glob = format!("glob of {name}");
            d.write_string_at(GLOBBUF, glob.as_bytes());
            d.cursor = GLOBBUF;
            d.species = NON_PM;
            d.class = FOOD_CLASS;
            d.actual_name = Some(d.cursor);
            d.description = None;
            return Ok(Next::Srch);
        }
        // Find a monster type using "of" (figurine of an orc, tin of orc
        // meat), but not in wands, spellbooks, gauntlets and fingers.
        if [
            &b"wand "[..],
            b"spellbook ",
            b"gauntlets ",
            b"gloves ",
            b"finger ",
        ]
        .iter()
        .all(|w| d.find_ignore_case(d.cursor, w).is_none())
        {
            d.scan = d.find_ignore_case(d.cursor, b"tin of ");
            if let Some(p) = d.scan {
                if compare_ignore_case(d.s(p + 7), b"spinach") == 0 {
                    d.contents = TIN_SPINACH;
                    d.species = NON_PM;
                } else {
                    let text = d.s(p + 7).to_vec();
                    let (variety, length) = crate::action::eat::tin_variety_named(&text);
                    d.tin_variety = variety;
                    let name = String::from_utf8_lossy(&text[length..]).into_owned();
                    d.species = crate::monster::monster_type::name_to_monster(
                        &name,
                        Some(&mut d.monster_gender),
                    );
                }
                d.kind = TIN;
                return Ok(Next::Typfnd);
            } else if let Some(p) = {
                d.scan = d.find_ignore_case(d.cursor, b" of ");
                d.scan
            } {
                let name = String::from_utf8_lossy(d.s(p + 4)).into_owned();
                d.species = crate::monster::monster_type::name_to_monster(
                    &name,
                    Some(&mut d.monster_gender),
                );
                if d.species >= LOW_PM {
                    d.mem[p] = 0;
                }
            }
        }
        // Find a monster type without "of" (red dragon scale mail, yeti corpse).
        let base = d.s(d.cursor);
        if ![
            &b"samurai sword"[..],
            b"wizard lock",
            b"death wand",
            b"master key",
            b"ninja-to",
            b"magenta",
        ]
        .iter()
        .any(|w| starts_with_ignore_case(base, w))
            && d.species < LOW_PM
            && base.len() > 2
        {
            let name = String::from_utf8_lossy(base).into_owned();
            let (species, rest) = crate::monster::monster_type::name_to_monster_plus(
                &name,
                Some(&mut d.monster_gender),
            );
            d.species = species;
            if species >= LOW_PM {
                let start_cursor = d.cursor;
                d.cursor += rest.unwrap_or(0);
                let rest = d.s(d.cursor);
                if rest.first() == Some(&b' ') {
                    d.cursor += 1;
                } else if starts_with_ignore_case(rest, b"s ")
                    || (d.cursor > d.original_start
                        && starts_with_ignore_case(d.s(d.cursor - 1), b"s' "))
                {
                    d.cursor += 2;
                } else if starts_with_ignore_case(rest, b"es ")
                    || starts_with_ignore_case(rest, b"'s ")
                {
                    d.cursor += 3;
                } else if rest.is_empty()
                    && d.actual_name.is_none()
                    && d.description.is_none()
                    && d.called.is_none()
                    && d.class == 0
                {
                    // No referent; they don't really mean a monster type.
                    d.cursor = start_cursor;
                    d.species = NON_PM;
                }
            }
        }
        // First change to singular if necessary.
        let base = d.s(d.cursor).to_vec();
        if !base.is_empty()
            && compare_ignore_case(&base, b"tricks") != 0
            && compare_ignore_case(&base, b"clothes") != 0
        {
            let singular = make_singular(&base);
            if base != singular {
                if d.count == 1 {
                    d.count = 2;
                }
                d.write_string_at(d.cursor, &singular);
            }
        }
        // Alternate spellings (pick-ax, silver sabre, &c).
        if let Some(&(_, object_type)) = SPELLINGS
            .iter()
            .find(|(spelled, _)| wish_match(d.s(d.cursor), spelled, true))
        {
            d.kind = object_type;
            return Ok(Next::Typfnd);
        }
        if starts_with_ignore_case(d.s(d.cursor), b"grey spell") {
            d.mem[d.cursor + 2] = b'a';
        }
        d.scan = d.find_ignore_case(d.cursor, b"armour");
        if let Some(p) = d.scan {
            // Drop the "u"; C leaves `p` at the new end.
            let rest = d.s(p + 5).to_vec();
            d.write_string_at(p + 4, &rest);
            d.scan = Some(d.end_of_string(p));
        }
        // Dragon scales; assumes the order of dragons.
        if compare_ignore_case(d.s(d.cursor), b"scales") == 0
            && (PM_GRAY_DRAGON..=PM_YELLOW_DRAGON).contains(&d.species)
        {
            d.kind = GRAY_DRAGON_SCALES + d.species - PM_GRAY_DRAGON;
            d.species = NON_PM;
            return Ok(Next::Typfnd);
        }
        let p = d.end_of_string(d.cursor);
        d.scan = Some(p);
        let p = p as isize;
        if !d.differs_at_ignore_case(p - 10, b"holy water") {
            if p - 12 >= d.cursor as isize && starts_with_ignore_case(d.s((p - 12) as usize), b"un")
            {
                (d.cursed, d.blessed, d.uncursed) = (true, false, false);
            } else {
                (d.blessed, d.cursed, d.uncursed) = (true, false, false);
            }
            d.kind = POT_WATER;
            return Ok(Next::Typfnd);
        }
        // "paperback" or "paperback book", but not "paperback spellbook".
        if starts_with_ignore_case(d.s(d.cursor), b"paperback") {
            let rest = d.s(d.cursor + 9);
            if rest.is_empty() || starts_with_ignore_case(rest, b" book") {
                d.kind = SPE_NOVEL;
                return Ok(Next::Typfnd);
            }
            return Ok(Next::Return(Wish::Nothing));
        }
        if d.unlabeled && !d.differs_at_ignore_case(p - 6, b"scroll") {
            d.kind = SCR_BLANK_PAPER;
            return Ok(Next::Typfnd);
        }
        if d.unlabeled && !d.differs_at_ignore_case(p - 9, b"spellbook") {
            d.kind = SPE_BLANK_PAPER;
            return Ok(Next::Typfnd);
        }
        // Food rather than the color of a gem, potion or spellbook.
        if !d.differs_at_ignore_case(p - 6, b"orange") && d.species == NON_PM {
            d.kind = ORANGE;
            return Ok(Next::Typfnd);
        }
        let base = d.s(d.cursor);
        if !d.differs_at_ignore_case(p - 10, b"gold piece")
            || !d.differs_at_ignore_case(p - 7, b"zorkmid")
            || compare_ignore_case(base, b"gold") == 0
            || compare_ignore_case(base, b"money") == 0
            || compare_ignore_case(base, b"coin") == 0
            || base.first() == Some(&b'$')
        {
            if d.count > 5000 && !self.wizard_mode {
                d.count = 5000;
            } else if d.count < 1 {
                d.count = 1;
            }
            let object = self.make_object(GOLD_PIECE, false, false);
            self.objects.get_mut(object).quantity = i64::from(d.count);
            self.objects.get_mut(object).weight = self.weight(object) as u32;
            return Ok(Next::Return(Wish::Object(object)));
        }
        // A single-character class ("/" for wand, &c).
        if base.len() == 1 {
            let i = crate::lua::obj::object_class_from_char(base[0] as i8);
            if i < MAXOCLASSES && i > ILLOBJ_CLASS && (i != VENOM_CLASS || self.wizard_mode) {
                d.class = i;
                return Ok(Next::Any);
            }
        }
        // Class names: "XXXXX potion", "scroll of XXXXX"; avoid false hits
        // such as rings for "ring mail".
        if ![
            &b"enchant "[..],
            b"destroy ",
            b"detect food",
            b"food detection",
            b"ring mail",
            b"studded leather armor",
            b"leather armor",
            b"tooled horn",
            b"food ration",
            b"meat ring",
        ]
        .iter()
        .any(|w| starts_with_ignore_case(base, w))
        {
            for &(class_word, symbol) in &WRP {
                let j = class_word.len();
                // "<class> [ of ] something"
                if starts_with_ignore_case(d.s(d.cursor), class_word) {
                    d.class = symbol;
                    if symbol != AMULET_CLASS {
                        d.cursor += j;
                        if starts_with_ignore_case(d.s(d.cursor), b" of ") {
                            d.actual_name = Some(d.cursor + 4);
                        }
                    } else {
                        d.actual_name = Some(d.cursor);
                    }
                    return Ok(Next::Srch);
                }
                // "something <class>"
                let p = d.scan.expect("set above");
                if !d.differs_at_ignore_case(p as isize - j as isize, class_word) {
                    d.class = symbol;
                    if symbol != AMULET_CLASS {
                        let p = p - j;
                        d.scan = Some(p);
                        d.mem[p] = 0;
                        if p > d.cursor && d.mem[p - 1] == b' ' {
                            d.mem[p - 1] = 0;
                        }
                    } else {
                        if starts_with_ignore_case(d.s(d.cursor), b"versus poison ") {
                            d.kind = AMULET_VERSUS_POISON;
                            return Ok(Next::Typfnd);
                        }
                        // "<shape> amulet"
                        let base = d.s(d.cursor);
                        let mut l = base.len() as isize - j as isize;
                        if l > 0 && base[(l - 1) as usize] == b' ' {
                            l -= 1;
                        }
                        let amulet_text = crate::support::util::copy_n_chars(
                            base,
                            l.min(BUFSZ as isize - 1) as i32,
                        );
                        let k =
                            self.random_type_by_name_or_description(&amulet_text, AMULET_CLASS, 0);
                        if k != STRANGE_OBJECT {
                            d.kind = k;
                            return Ok(Next::Typfnd);
                        }
                    }
                    d.actual_name = Some(d.cursor);
                    d.description = Some(d.cursor);
                    return Ok(Next::Srch);
                }
            }
        }
        if self.wizard_mode
            && (starts_with_ignore_case(d.s(d.cursor), b"bear")
                || starts_with_ignore_case(d.s(d.cursor), b"land"))
        {
            // Distinguish between trap and object for the two types of traps
            // which have corresponding objects.
            let text = d.s(d.cursor).to_vec();
            let bear = text[0].eq_ignore_ascii_case(&b'b');
            let rest = &text[4..];
            let rest = rest.strip_prefix(b" ").unwrap_or(rest); // Optional.
            let (second, kind, trap) = if bear {
                (b"trap", BEARTRAP, BEAR_TRAP)
            } else {
                (b"mine", LAND_MINE, LANDMINE)
            };
            if starts_with_ignore_case(rest, second) {
                let rest = &rest[4..];
                if d.trapped == 2 || compare_ignore_case(rest, b" object") == 0 {
                    d.kind = kind;
                    return Ok(Next::Typfnd);
                } else if d.trapped == 1 || !rest.is_empty() {
                    let name = self.trap_name(trap as u8, true);
                    d.write_string_at(d.cursor, name.as_bytes());
                    return Ok(Next::Wiztrap);
                }
                // We're going to end up matching the object name.
            }
        }
        Ok(Next::Fallthrough)
    }

    /// C: objnam.c:readobjnam_postparse2()
    fn read_object_name_postparse2(&mut self, d: &mut ObjectNameParse) -> Next {
        // "grey stone" must come before general "stone".
        if let Some(r) = O_RANGES
            .iter()
            .find(|r| compare_ignore_case(d.s(d.cursor), r.0) == 0)
        {
            d.kind = self.random_type_in_range(r.2, r.3);
            return Next::Typfnd;
        }
        let p = d.scan.expect("set by postparse1") as isize;
        if !d.differs_at_ignore_case(p - 6, b" stone") || !d.differs_at_ignore_case(p - 4, b" gem")
        {
            let cut = if compare_ignore_case(d.s((p - 4) as usize), b" gem") == 0 {
                4
            } else {
                6
            };
            d.mem[(p - cut) as usize] = 0;
            d.class = GEM_CLASS;
            d.description = Some(d.cursor);
            d.actual_name = Some(d.cursor);
            return Next::Srch;
        } else if compare_ignore_case(d.s(d.cursor), b"looking glass") == 0 {
            // Avoid a false hit on "* glass".
        } else if !d.differs_at_ignore_case(p - 6, b" glass")
            || compare_ignore_case(d.s(d.cursor), b"glass") == 0
        {
            let mut s = d.cursor;
            // "broken glass" doesn't exist.
            if d.broken || d.find_ignore_case(s, b"broken").is_some() {
                return Next::Return(Wish::Nothing);
            }
            for prefix in [&b"worthless "[..], b"piece of "] {
                if starts_with_ignore_case(d.s(s), prefix) {
                    s += prefix.len();
                }
            }
            if starts_with_ignore_case(d.s(s), b"colored ") {
                s += 8;
            } else if starts_with_ignore_case(d.s(s), b"coloured ") {
                s += 9;
            }
            if compare_ignore_case(d.s(s), b"glass") == 0 {
                // A random color, of 9.
                d.kind = FIRST_GLASS_GEM
                    + self
                        .rng
                        .below(i32::from(LAST_GLASS_GEM - FIRST_GLASS_GEM + 1))
                        as i16;
                if self.object_types.types[d.kind as usize].class == GEM_CLASS {
                    return Next::Typfnd;
                }
                d.kind = 0;
            } else {
                let mut text = b"worthless piece of ".to_vec();
                text.extend_from_slice(d.s(s));
                d.write_string_at(d.cursor, &text);
            }
        }
        d.actual_name = Some(d.cursor);
        if d.description.is_none() {
            d.description = d.actual_name;
        }
        Next::Fallthrough
    }

    /// C: objnam.c:readobjnam_postparse3()
    fn read_object_name_postparse3(
        &mut self,
        d: &mut ObjectNameParse,
    ) -> Result<Next, &'static str> {
        // Real names of gems first.
        if d.class == 0
            && let Some(actual_name) = d.actual_name
        {
            let actual = d.s(actual_name);
            for i in self.object_types.bases[GEM_CLASS as usize]..=i32::from(LAST_REAL_GEM) {
                if self.object_types.types[i as usize]
                    .name
                    .is_some_and(|type_name| compare_ignore_case(actual, type_name.as_bytes()) == 0)
                {
                    d.kind = i as i16;
                    return Ok(Next::Typfnd);
                }
            }
            // Plain "tin" could otherwise yield a "tin wand".
            if compare_ignore_case(actual, b"tin") == 0 {
                d.kind = TIN;
                return Ok(Next::Typfnd);
            }
        }
        // A null name matches nothing, without a draw.
        let name = |d: &ObjectNameParse, at: Option<usize>| {
            at.map(|at| d.s(at).to_vec()).unwrap_or_default()
        };
        let class = d.class;
        d.kind = self.random_type_by_name_or_description(&name(d, d.actual_name), class, 1);
        if d.kind == STRANGE_OBJECT && d.description != d.actual_name {
            d.kind = self.random_type_by_name_or_description(&name(d, d.description), class, 1);
        }
        if d.kind == STRANGE_OBJECT {
            d.kind = self.random_type_by_name_or_description(&name(d, d.called), class, 1);
        }
        if d.kind == STRANGE_OBJECT && Some(d.original_start) != d.actual_name {
            d.kind =
                self.random_type_by_name_or_description(&name(d, Some(d.original_start)), class, 1);
        }
        if d.kind != STRANGE_OBJECT {
            return Ok(Next::Typfnd);
        }
        d.kind = 0;
        if let Some(actual_name) = d.actual_name
            && let Some(&(item, _)) = JAPANESE_ITEMS
                .iter()
                .find(|(_, name)| compare_ignore_case(d.s(actual_name), name) == 0)
        {
            d.kind = item;
            return Ok(Next::Typfnd);
        }
        // "plate armor" with "armor" stripped: try "plate mail".
        if d.class == ARMOR_CLASS && d.find_ignore_case(d.cursor, b"mail").is_none() {
            let end = d.end_of_string(d.cursor);
            d.write_string_at(end, b" mail");
            return Ok(Next::Retry);
        }
        if compare_ignore_case(d.s(d.cursor), b"spinach") == 0 {
            d.contents = TIN_SPINACH;
            d.kind = TIN;
            return Ok(Next::Typfnd);
        }
        // Fruits come last, so that they can't shadow real objects; strip
        // the prefixes that food can have from the whole text again.
        let mut fruit_cursor = FRUITBUF;
        let (mut has_count, mut is_blessed, mut is_cursed, mut is_uncursed, mut is_half_eaten) =
            (0, false, false, false, false);
        loop {
            let f = d.s(fruit_cursor);
            if f.is_empty() {
                break;
            }
            let l;
            if starts_with_ignore_case(f, b"an ") {
                (has_count, l) = (1, 3);
            } else if starts_with_ignore_case(f, b"a ") {
                (has_count, l) = (1, 2);
            } else if has_count == 0 && digit(f[0]) {
                has_count = d.number_at(fruit_cursor);
                while digit(d.mem[fruit_cursor]) {
                    fruit_cursor += 1;
                }
                while d.mem[fruit_cursor] == b' ' {
                    fruit_cursor += 1;
                }
                l = 0;
            } else if starts_with_ignore_case(f, b"blessed ") {
                (is_blessed, l) = (true, 8);
            } else if starts_with_ignore_case(f, b"cursed ") {
                (is_cursed, l) = (true, 7);
            } else if starts_with_ignore_case(f, b"uncursed ") {
                (is_uncursed, l) = (true, 9);
            } else if starts_with_ignore_case(f, b"partly eaten ") {
                (is_half_eaten, l) = (true, 13);
            } else if starts_with_ignore_case(f, b"partially eaten ") {
                (is_half_eaten, l) = (true, 16);
            } else {
                break;
            }
            fruit_cursor += l;
        }
        let fruit_cursor = d.s(fruit_cursor).to_vec();
        for fruit in &self.fruits {
            // 1 exact, 2 singular, 3 plural; case matters.
            let fruit_kind = if fruit_cursor == fruit.name {
                1
            } else if fruit_cursor == make_singular(&fruit.name) {
                2
            } else if fruit_cursor == make_plural(&fruit.name) {
                3
            } else {
                continue;
            };
            d.kind = SLIME_MOLD;
            d.blessed = is_blessed;
            d.cursed = is_cursed;
            d.uncursed = is_uncursed;
            d.half_eaten = is_half_eaten;
            if fruit_kind == 2 && has_count == 0 {
                has_count = 1;
            } else if fruit_kind == 3 && has_count == 0 {
                has_count = 2;
            }
            d.count = has_count;
            d.fruit_id = fruit.id;
            return Ok(Next::Typfnd);
        }
        if d.class == 0
            && let Some(actual) = d.actual_name
            && let Some((name, kind)) = crate::object::artifact::find_artifact_by_name(
                &self.artifacts.list,
                d.s(actual),
                true,
            )
        {
            // It's an artifact specified by name, not type.
            d.artifact_name = Some(name);
            d.kind = kind;
            return Ok(Next::Typfnd);
        }
        // A class but no type: alternate spellings in that class.
        if d.class != 0 && d.kind == 0 {
            let class = d.class;
            if let Some(&(_, object_type)) = SPELLINGS.iter().find(|(spelled, object_type)| {
                self.object_types.types[*object_type as usize].class == class
                    && wish_match(d.s(d.cursor), spelled, true)
            }) {
                d.kind = object_type;
                return Ok(Next::Typfnd);
            }
        }
        Ok(Next::Fallthrough)
    }

    /// A random type of weapon that `skill` applies to.
    /// C: objnam.c:rnd_otyp_by_wpnskill()
    fn random_weapon_of_skill(&mut self, skill: i8) -> i16 {
        let kinds: Vec<i16> = (self.object_types.bases[WEAPON_CLASS as usize] as i16..NUM_OBJECTS)
            .take_while(|&k| self.object_types.types[k as usize].class == WEAPON_CLASS)
            .filter(|&k| self.object_types.types[k as usize].subtype == skill)
            .collect();
        if kinds.is_empty() {
            return STRANGE_OBJECT;
        }
        kinds[self.rng.below(kinds.len() as i32) as usize]
    }

    /// Makes `object`, of type `kind`, one of `species` as far as a wish can.
    /// C: objnam.c:readobjnam()
    fn set_wished_species(&mut self, object: ObjectId, kind: i16, species: i16) {
        let mut species = if species == PM_LONG_WORM_TAIL {
            PM_LONG_WORM
        } else {
            species
        };
        let no_corpse = |g: &Self, species: i16| {
            u16::from(g.monster_vitals[species as usize].flags) & G_NOCORPSE != 0
        };
        // Werecreatures in beast form are all flagged no-corpse so for corpses
        // and tins, switch to their corresponding human form.
        if kind != FIGURINE
            && self.monster_types[species as usize].is_were()
            && no_corpse(self, species)
        {
            let human = crate::monster::lycanthropy::other_were_form(species);
            if human != NON_PM {
                species = human;
            }
        }
        let t = self.monster_types[species as usize];
        let common = t.generation_flags & G_UNIQ == 0 || self.wizard_mode;
        match kind {
            TIN => {
                if self.dead_species(i32::from(species), false) {
                    self.objects.get_mut(object).corpse_species = i32::from(NON_PM); // Empty.
                } else if common && !no_corpse(self, species) && t.corpse_nutrition != 0 {
                    self.objects.get_mut(object).corpse_species = i32::from(species);
                }
            }
            CORPSE => {
                if common && !no_corpse(self, species) {
                    if t.sound == MS_GUARDIAN {
                        species = crate::monster::monster_type::genus(species, true);
                    }
                    self.set_corpse_species(object, i32::from(species));
                }
            }
            EGG => {
                // This also sets hatch timer if appropriate.
                let species = self.can_be_hatched(i32::from(species));
                self.set_corpse_species(object, species);
            }
            FIGURINE => {
                if t.generation_flags & G_UNIQ == 0
                    && (!t.is_human() || t.is_were())
                    && species != PM_MAIL_DAEMON
                {
                    self.objects.get_mut(object).corpse_species = i32::from(species);
                }
            }
            STATUE => {
                self.objects.get_mut(object).corpse_species = i32::from(species);
                if self.objects.get(object).contents.is_some() && t.is_very_small() {
                    self.delete_contents(object); // No spellbook.
                }
            }
            SCALE_MAIL if (PM_GRAY_DRAGON..=PM_YELLOW_DRAGON).contains(&species) => {
                // Dragon mail: depends on the order of objects & dragons.
                self.objects.get_mut(object).kind =
                    GRAY_DRAGON_SCALE_MAIL + species - PM_GRAY_DRAGON;
            }
            _ => {}
        }
    }

    /// Makes and adjusts the object `d` names (C's `any` and `typfnd`).
    fn read_object_name_type_found(
        &mut self,
        d: &mut ObjectNameParse,
    ) -> Result<Wish, &'static str> {
        if d.kind != 0 {
            d.class = self.object_types.types[d.kind as usize].class;
        }
        if d.kind != 0 && !self.wizard_mode {
            match d.kind {
                AMULET_OF_YENDOR => d.kind = FAKE_AMULET_OF_YENDOR,
                CANDELABRUM_OF_INVOCATION => {
                    d.kind = self.random_type_in_range(TALLOW_CANDLE, WAX_CANDLE)
                }
                BELL_OF_OPENING => d.kind = BELL,
                SPE_BOOK_OF_THE_DEAD => d.kind = SPE_BLANK_PAPER,
                MAGIC_LAMP => d.kind = OIL_LAMP,
                _ if self.object_types.types[d.kind as usize].no_wish => {
                    return Ok(Wish::Nothing);
                }
                _ => {}
            }
        }
        if d.kind == CORPSE
            && d.species >= LOW_PM
            && self.monster_types[d.species as usize].symbol == S_PUDDING
        {
            d.kind = GLOB_OF_GRAY_OOZE + (d.species - PM_GRAY_OOZE);
            d.species = NON_PM;
        }
        let object = if d.kind != 0 {
            self.make_object(d.kind, true, false)
        } else {
            self.make_random_object(d.class, false)
        };
        let o = self.objects.get(object);
        (d.kind, d.class) = (o.kind, o.class);
        let class = &self.object_types.types[d.kind as usize];
        if o.globby {
            // Asking for two globs or for two small globs produces one small
            // glob weighing 40 instead of normal 20.
            self.objects.get_mut(object).quantity = 1;
            let mut weight = self.weight(object) as u32;
            if d.glob_size > 1 {
                weight += (5 + (d.glob_size as u32 - 2) * 10) * weight;
            }
            // Limit overall weight which limits shrink-away time.
            if d.count > 1 {
                let most = self.rng.range(5, 2).min(6 - d.glob_size);
                d.count = d.count.min(most);
                weight *= d.count as u32;
            }
            self.objects.get_mut(object).weight = weight;
        } else if d.count > 0 {
            // C's is_missile() and is_ammo(), by oc_skill.
            let skill = class.subtype;
            let is_missile = (o.class == WEAPON_CLASS || o.class == TOOL_CLASS)
                && (-P_BOOMERANG..=-P_DART).contains(&skill);
            let is_ammo = (o.class == WEAPON_CLASS || o.class == GEM_CLASS)
                && (-P_CROSSBOW..=-P_BOW).contains(&skill);
            if class.merge
                && (self.wizard_mode
                    || d.count < self.rng.roll(6)
                    || (d.count <= 7 && matches!(d.kind, TALLOW_CANDLE | WAX_CANDLE))
                    || (d.count <= 20
                        && (d.kind == ROCK
                            || d.kind == FLINT
                            || is_missile
                            || (d.class == WEAPON_CLASS && is_ammo))))
            {
                self.objects.get_mut(object).quantity = i64::from(d.count);
            }
        }
        if d.lit
            && (matches!(d.kind, OIL_LAMP | MAGIC_LAMP | BRASS_LANTERN | POT_OIL)
                || matches!(d.kind, TALLOW_CANDLE | WAX_CANDLE))
        {
            // Make it viable light source.
            let hero = self.hero.position;
            self.place_object(object, hero.x, hero.y);
            self.begin_burn(object, false);
            self.extract_object(object);
        }
        let o = self.objects.get(object);
        let class = &self.object_types.types[d.kind as usize];
        let luck = self.luck();
        if d.enchantment_sign == 0 {
            d.enchantment = i32::from(o.special);
        } else if self.wizard_mode {
        } else if d.class == ARMOR_CLASS
            || d.class == WEAPON_CLASS
            || (o.class == TOOL_CLASS && class.subtype != P_NONE)
            || (d.class == RING_CLASS && class.charged)
        {
            if d.enchantment > self.rng.roll(5) && d.enchantment > i32::from(o.special) {
                d.enchantment = 0;
            }
            if d.enchantment > 2 && luck < 0 {
                d.enchantment_sign = -1;
            }
        } else {
            if d.class == WAND_CLASS || d.kind == CRYSTAL_BALL {
                if d.enchantment > 1 && d.enchantment_sign == -1 {
                    d.enchantment = 1;
                }
            } else if d.enchantment > 0 && d.enchantment_sign == -1 {
                d.enchantment = 0;
            }
            let special = i32::from(self.objects.get(object).special);
            if d.enchantment > special {
                d.enchantment = special;
            }
        }
        if d.enchantment_sign == -1 {
            d.enchantment = -d.enchantment;
        }
        match d.kind {
            TIN => {
                let o = self.objects.get_mut(object);
                o.special = 0;
                if d.contents == TIN_EMPTY {
                    o.corpse_species = i32::from(NON_PM);
                } else if d.contents == TIN_SPINACH {
                    o.corpse_species = i32::from(NON_PM);
                    o.special = 1;
                }
            }
            TOWEL => {
                if d.wetness != 0 {
                    self.objects.get_mut(object).special = d.wetness as i8;
                }
            }
            SLIME_MOLD => {
                self.objects.get_mut(object).special = d.fruit_id as i8;
            }
            SKELETON_KEY | CHEST | LARGE_BOX | HEAVY_IRON_BALL | IRON_CHAIN => {}
            STATUE | FIGURINE | CORPSE => {
                let mut gender = CORPSTAT_RANDOM;
                if d.species >= LOW_PM {
                    let t = self.monster_types[d.species as usize];
                    gender = if t.is_neuter() {
                        CORPSTAT_NEUTER
                    } else if t.is_male() || (d.monster_gender == 0 && !t.is_female()) {
                        CORPSTAT_MALE
                    } else if t.is_female() || d.monster_gender == 1 || self.rng.below(2) == 0 {
                        // Honor wish unless it conflicts.
                        CORPSTAT_FEMALE
                    } else {
                        CORPSTAT_MALE
                    };
                }
                self.objects.get_mut(object).special = gender;
                if d.historic && d.kind == STATUE {
                    self.objects.get_mut(object).special |= CORPSTAT_HISTORIC;
                }
            }
            ACID_VENOM | BLINDING_VENOM => self.objects.get_mut(object).special = 1,
            WAN_WISHING if !self.wizard_mode => {
                self.objects.get_mut(object).special = if self.rng.below(10) != 0 { -1 } else { 0 };
            }
            _ => self.objects.get_mut(object).special = d.enchantment as i8,
        }
        if d.species >= LOW_PM {
            self.set_wished_species(object, d.kind, d.species);
        }
        if d.cursed {
            self.curse(object);
        } else if d.uncursed {
            let o = self.objects.get_mut(object);
            o.blessed = false;
            o.cursed = luck < 0 && !self.wizard_mode;
        } else if d.blessed {
            let wizard = self.wizard_mode;
            let o = self.objects.get_mut(object);
            o.blessed = luck >= 0 || wizard;
            o.cursed = luck < 0 && !wizard;
        } else if d.enchantment_sign < 0 {
            self.curse(object);
        }
        if self.erosion_matters(object) {
            let flammable_or_so = self.is_flammable(object)
                || self.is_rust_prone(object)
                || self.is_crackable(object);
            let corrodeable_or_so = self.is_corrodeable(object) || self.is_rottable(object);
            let damageable =
                self.is_damageable(object) || self.objects.get(object).kind == CRYSKNIFE;
            let wizard = self.wizard_mode;
            let o = self.objects.get_mut(object);
            o.erosion = 0;
            o.corrosion = 0;
            if d.erosion != 0 && flammable_or_so {
                o.erosion = d.erosion as u8;
            }
            if d.corrosion != 0 && corrodeable_or_so {
                o.corrosion = d.corrosion as u8;
            }
            if d.erosion_proof && damageable {
                o.erosion_proof = luck >= 0 || wizard;
            }
        }
        if d.class == WAND_CLASS {
            // Prevent wishing abuse.
            if self.objects.get(object).kind == WAN_WISHING && !self.wizard_mode {
                d.recharged = 1;
            }
            self.objects.get_mut(object).recharge_count = d.recharged as u8;
        }
        if d.poisoned {
            if self.is_poisonable(object) {
                // C `opoisoned`, which shares `trapped`.
                self.objects.get_mut(object).trapped = luck >= 0;
            } else if d.class == FOOD_CLASS {
                // As old as possible.
                self.objects.get_mut(object).age = 1;
            }
        }
        let is_box = matches!(self.objects.get(object).kind, LARGE_BOX | CHEST);
        if d.trapped != 0 && (is_box || d.kind == TIN) {
            self.objects.get_mut(object).trapped = d.trapped == 1;
        }
        if d.contents == TIN_EMPTY {
            let o = self.objects.get(object);
            if matches!(o.kind, BAG_OF_TRICKS | HORN_OF_PLENTY) {
                if o.special > 0 {
                    self.objects.get_mut(object).special = 0;
                }
            } else if o.contents.is_some() {
                self.delete_contents(object);
                self.objects.get_mut(object).weight = self.weight(object) as u32;
            }
        }
        if is_box {
            let o = self.objects.get_mut(object);
            if d.locked {
                (o.locked, o.lock_broken) = (true, false);
            } else if d.unlocked {
                (o.locked, o.lock_broken) = (false, false);
            } else if d.broken {
                (o.locked, o.lock_broken) = (false, true);
            }
            if o.lock_broken {
                o.trapped = false;
            }
        }
        if d.greased {
            self.objects.get_mut(object).greased = true;
        }
        if d.diluted && self.objects.get(object).class == POTION_CLASS {
            // C `odiluted`, which is `erosion`.
            let o = self.objects.get_mut(object);
            o.erosion = u8::from(o.kind != POT_WATER);
        }
        if self.objects.get(object).kind == TIN
            && d.tin_variety >= 0
            && (self.rng.below(4) != 0 || self.wizard_mode)
        {
            self.set_tin_variety(object, d.tin_variety);
        }
        let mut object = object;
        let given = d
            .name
            .map(|name| String::from_utf8_lossy(d.s(name)).into_owned())
            .or(d.artifact_name.map(str::to_owned));
        if let Some(mut name) = given {
            if self.objects.get(object).kind == SPE_NOVEL {
                let index = self.objects.get(object).corpse_species;
                if let Some((index, title)) = self.find_novel(&name, index) {
                    self.objects.get_mut(object).corpse_species = index;
                    name = title.to_owned();
                }
            }
            // An artifact name might need capitalization fixing.
            let real = crate::object::artifact::find_artifact_by_name(
                &self.artifacts.list,
                name.as_bytes(),
                true,
            )
            .filter(|&(_, kind)| kind == self.objects.get(object).kind);
            if let Some((real, _)) = real {
                name = real.to_owned();
            }
            object = self.name_object(object, &name, ONAME_WISH);
            if self.objects.get(object).artifact != 0 || real.is_some() {
                self.objects.get_mut(object).quantity = 1;
                self.hero.conduct.artifact_wishes += 1;
            }
        }
        if self.permanently_poisoned(object) {
            self.objects.get_mut(object).trapped = true;
        }
        // More wishing abuse: don't allow wishing for certain artifacts and
        // make them pay; charge them for the wish anyway!
        let denied = self.is_quest_artifact(object)
            || (self.objects.get(object).artifact != 0 && {
                let count = self.artifact_count();
                self.rng.below(count) > 1
            });
        if denied && !self.wizard_mode {
            let name = self
                .objects
                .get(object)
                .given_name()
                .unwrap_or_default()
                .to_owned();
            self.artifact_exists(object, &name, false, 0);
            self.free_object_tree(object);
            let hands =
                String::from_utf8_lossy(&make_plural(self.body_part(HAND).as_bytes())).into_owned();
            self.print_message(&format!(
                "For a moment, you feel something in your {hands}, but it disappears!"
            ));
            return Ok(Wish::Denied);
        }
        if d.half_eaten && self.objects.get(object).class == FOOD_CLASS {
            // Skip "partly eaten" for food that couldn't take more than one
            // bite.
            let nutrition = self.object_nutrition(object);
            if nutrition > 1 {
                self.objects.get_mut(object).nutrition_left = nutrition;
                self.consume_eaten_nutrition(object, 1);
            }
        }
        let object_weight = self.weight(object) as u32;
        let o = self.objects.get_mut(object);
        o.weight = object_weight;
        if d.very != 0 && o.kind == HEAVY_IRON_BALL {
            o.weight += WT_IRON_BALL_INCR;
        }
        Ok(Wish::Object(object))
    }
}

/// C: objnam.c:readobjnam_parse_charges()
fn read_object_name_parse_charges(d: &mut ObjectNameParse) {
    let base = d.s(d.cursor);
    if base.len() > 1
        && let Some(paren) = base.iter().rposition(|&c| c == b'(')
    {
        let mut p = d.cursor + paren;
        let mut keep_trailing = true;
        let index = if p > d.cursor && d.mem[p - 1] == b' ' {
            p - 1
        } else {
            p
        };
        d.mem[index] = 0;
        p += 1;
        if starts_with_ignore_case(d.s(p), b"lit)") {
            d.lit = true;
            p += 3;
        } else {
            d.enchantment = d.number_at(p);
            while digit(d.mem[p]) {
                p += 1;
            }
            if d.mem[p] == b':' {
                p += 1;
                d.recharged = d.enchantment;
                d.enchantment = d.number_at(p);
                while digit(d.mem[p]) {
                    p += 1;
                }
            }
            if d.mem[p] != b')' {
                d.enchantment = 0;
                d.recharged = 0;
                keep_trailing = false;
            } else {
                d.enchantment_sign = 1;
            }
        }
        if keep_trailing {
            // Move what follows ')' to the end of bp.
            let rest = d.s(p + 1).to_vec();
            let end = d.end_of_string(d.cursor);
            d.write_string_at(end, &rest);
        }
        d.scan = Some(p);
    }
    if d.enchantment < 0 {
        // Cheaters get what they deserve.
        d.enchantment_sign = -1;
        d.enchantment = d.enchantment.abs();
    }
    if d.enchantment > SPE_LIM {
        d.enchantment = SPE_LIM;
    }
    if d.recharged < 0 || d.recharged > 7 {
        d.recharged = 7;
    }
}

/// Room for a fruit's name and its terminator.
/// C: PL_FSIZ
const PL_FSIZ: usize = 32;

/// Replaces unprintable characters of a name from elsewhere (a bones
/// file, an orc gang). C also strips the eighth bit for the tty
/// interface without eight-bit input, which the port does not have.
/// C: bones.c:sanitize_name()
fn sanitize_name(name: &mut [u8]) {
    for c in name.iter_mut() {
        let low = *c & 0o177;
        if low < b' ' || low == 0o177 {
            *c = b'.';
        }
    }
}

/// `name` from bones, without what could disturb the display.
/// C: bones.c:sanitize_name()
pub(crate) fn sanitized(name: &str) -> String {
    let mut bytes = name.as_bytes().to_vec();
    sanitize_name(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Game {
    /// The index in `fruits` of the fruit named `name`, or by its prefix
    /// unless `exact`; otherwise the highest fruit id.
    /// C: objnam.c:fruit_from_name()
    pub(crate) fn fruit_from_name(&self, fruit_name: &[u8], exact: bool) -> Result<usize, i32> {
        let mut highest = 0;
        for (i, f) in self.fruits.iter().enumerate() {
            if f.name == fruit_name {
                return Ok(i);
            }
            highest = highest.max(f.id);
        }
        // The longest prefix that matches.
        let longest = |found: Option<usize>, i: usize, k: usize| match found {
            Some(t) if k <= self.fruits[t].name.len() => found,
            _ => Some(i),
        };
        let mut found = None;
        if !exact {
            for (i, f) in self.fruits.iter().enumerate() {
                let k = f.name.len();
                if fruit_name.starts_with(&f.name)
                    && (fruit_name.len() == k || fruit_name[k] == b' ')
                {
                    found = longest(found, i, k);
                }
            }
        }
        if found.is_none() {
            let alt = make_singular(fruit_name);
            found = self.fruits.iter().position(|f| f.name == alt);
        }
        if found.is_none() && !exact {
            let name_length = fruit_name.len();
            for (i, f) in self.fruits.iter().enumerate() {
                let k = f.name.len();
                // Truncated at the first space past the fruit's length.
                if name_length >= k
                    && let Some(spelled) = fruit_name[k..].iter().position(|&c| c == b' ')
                {
                    let alt = make_singular(&fruit_name[..k + spelled]);
                    if f.name == alt {
                        found = longest(found, i, alt.len());
                    }
                }
            }
        }
        found.ok_or(highest)
    }

    /// The id of fruit name `s`, from a bones file or an orc gang rather
    /// than the player, added if new.
    /// C: options.c:fruitadd()
    pub(crate) fn add_fruit(&mut self, s: &[u8]) -> i32 {
        let mut alternative_name = s[..s.len().min(PL_FSIZ - 1)].to_vec();
        sanitize_name(&mut alternative_name);
        self.flags.made_fruit = true;
        let highest = match self.fruit_from_name(&alternative_name, false) {
            Ok(i) => return self.fruits[i].id,
            Err(highest) => highest,
        };
        // At most 127 named fruits; then any one will do.
        if highest >= 127 {
            return self.rng.roll(127);
        }
        self.fruits.insert(
            0,
            Fruit {
                name: alternative_name,
                id: highest + 1,
            },
        );
        highest + 1
    }
}

// Object names as messages and menus show them: xname(), doname() and the
// article and verb helpers. C returns pointers into a ring of static
// buffers (`nextobuf()`); these return owned strings, which callers can keep
// as long as they like, so the ring has no counterpart.

/// Room `object_name()` leaves in front of the name for
/// `full_object_name()`.
/// C: PREFIX
const PREFIX: usize = 80;

/// C: vowels
const VOWELS: &[u8] = b"aeiouAEIOU";

/// What a Samurai calls object type `i`, or `ordinary_name`.
/// C: objnam.c:Japanese_item_name()
fn japanese_item_name(i: i16, ordinary_name: &'static str) -> &'static str {
    JAPANESE_ITEMS
        .iter()
        .find(|(item, _)| *item == i)
        .map_or(ordinary_name, |(_, name)| {
            std::str::from_utf8(name).expect("ASCII names")
        })
}

/// A gem whose name needs " stone" after it.
/// C macro: objnam.c:GemStone()
fn gem_stone(object_type: i16, material: u8) -> bool {
    object_type == FLINT
        || (material == GEMSTONE
            && object_type != DILITHIUM_CRYSTAL
            && object_type != RUBY
            && object_type != DIAMOND
            && object_type != SAPPHIRE
            && object_type != BLACK_OPAL
            && object_type != EMERALD
            && object_type != OPAL)
}

/// The article for `s`: "a ", "an " or none.
/// C: objnam.c:just_an()
pub fn just_an(s: &str) -> &'static str {
    let b = s.as_bytes();
    let c0 = lower_char(b.first().copied().unwrap_or(0));
    if b.len() < 2 || b[1] == b' ' {
        // A single letter: a named fruit or a musical note.
        return if b"aefhilmnosx".contains(&c0) {
            "an "
        } else {
            "a "
        };
    }
    if compare_ignore_case_n(b, b"the ", 4) == 0
        || compare_ignore_case(b, b"molten lava") == 0
        || compare_ignore_case(b, b"iron bars") == 0
        || compare_ignore_case(b, b"ice") == 0
    {
        return "";
    }
    let starts = |w: &[u8]| compare_ignore_case_n(b, w, w.len() as i32) == 0;
    if (VOWELS.contains(&c0)
        // 'wun' initial sound
        && (!starts(b"one") || (b.len() > 3 && !b"-_ ".contains(&b[3])))
        // long 'u' initial sound
        && !starts(b"eu")
        && !starts(b"uke")
        && !starts(b"ukulele")
        && !starts(b"unicorn")
        && !starts(b"uranium")
        && !starts(b"useful"))
        || (c0 == b'x' && !VOWELS.contains(&lower_char(b[1])))
    {
        "an "
    } else {
        "a "
    }
}

/// `s` with "a" or "an" in front, as needed.
/// C: objnam.c:an()
pub fn an(s: &str) -> String {
    if s.is_empty() {
        return "an []".to_owned();
    }
    let mut buf = just_an(s).to_owned();
    buf.push_str(s);
    buf.truncate(crate::interface::message::BUFSZ - 1);
    buf
}

/// Adds "`prefix` called `suffix`" to `buf`, at most `size - 1` long in all.
/// C: objnam.c:xcalled()
fn called_name(buf: &mut String, size: usize, prefix: &str, suffix: &str) {
    buf.push_str(prefix);
    buf.push_str(" called ");
    let room = (size - 1).saturating_sub(buf.len());
    buf.push_str(&suffix[..suffix.len().min(room)]);
}

/// [`an`] with its first letter capitalized.
/// C: objnam.c:An()
pub fn an_upper(s: &str) -> String {
    capitalized(an(s))
}

/// `s` with its first letter capitalized.
/// C: hacklib.c:upstart()
pub(crate) fn capitalized(s: String) -> String {
    let mut b = s.into_bytes();
    if let Some(c) = b.first_mut() {
        *c = crate::support::util::upper_char(*c);
    }
    String::from_utf8(b).expect("ASCII stays UTF-8")
}

/// The present tense of `verb` (given in the plural) for subject `subject`,
/// or for a singular subject when there is none.
/// C: objnam.c:vtense()
pub fn verb_tense(subject: Option<&str>, verb: &str) -> String {
    if let Some(subject) = subject {
        let s = subject.as_bytes();
        let singular =
            compare_ignore_case_n(s, b"a ", 2) == 0 || compare_ignore_case_n(s, b"an ", 3) == 0;
        if !singular {
            let mut spot = None;
            for (i, &c) in s.iter().enumerate() {
                if c != b' ' {
                    continue;
                }
                let rest = &s[i..];
                if [
                    &b" of "[..],
                    b" from ",
                    b" called ",
                    b" named ",
                    b" labeled ",
                ]
                .iter()
                .any(|w| compare_ignore_case_n(rest, w, w.len() as i32) == 0)
                {
                    if i != 0 {
                        spot = Some(i - 1);
                    }
                    break;
                }
            }
            let spot = spot.unwrap_or(s.len().saturating_sub(1)) as isize;
            let at = |i: isize| if i >= 0 { lower_char(s[i as usize]) } else { 0 };
            if (at(spot) == b's' && spot != 0 && !b"us".contains(&at(spot - 1)))
                || !differs_at_ignore_case_n(s, spot - 3, b"eeth", 4)
                || !differs_at_ignore_case_n(s, spot - 3, b"feet", 4)
                || !differs_at_ignore_case_n(s, spot - 1, b"ia", 2)
                || !differs_at_ignore_case_n(s, spot - 1, b"ae", 2)
            {
                // Check for special cases to avoid false matches.
                let len = spot as usize + 1;
                let special = SPECIAL_SUBJS.iter().any(|spec| {
                    let length = spec.len();
                    (len == length && compare_ignore_case_n(spec, s, len as i32) == 0)
                        || (len > length
                            && s[len - length - 1] == b' '
                            && compare_ignore_case_n(spec, &s[len - length..], length as i32) == 0)
                });
                if !special {
                    return verb.to_owned();
                }
            } else if compare_ignore_case(s, b"they") == 0 || compare_ignore_case(s, b"you") == 0 {
                return verb.to_owned();
            }
        }
    }
    // The singular.
    let mut buf = verb.as_bytes().to_vec();
    let len = buf.len();
    let last = lower_char(*buf.last().unwrap_or(&0));
    if compare_ignore_case(&buf, b"are") == 0 {
        copy_case(&mut buf, 0, b"is");
    } else if compare_ignore_case(&buf, b"have") == 0 {
        copy_case(&mut buf, len - 2, b"s");
    } else if b"zxs".contains(&last)
        || (len >= 2 && last == b'h' && b"cs".contains(&lower_char(buf[len - 2])))
        || (len == 2 && last == b'o')
    {
        copy_case(&mut buf, len, b"es");
    } else if last == b'y' && len >= 2 && !VOWELS.contains(&lower_char(buf[len - 2])) {
        copy_case(&mut buf, len - 1, b"ies");
    } else {
        copy_case(&mut buf, len, b"s");
    }
    String::from_utf8(buf).expect("ASCII stays UTF-8")
}

/// "s" unless `n` is 1.
/// C macro: hack.h:plur()
pub fn plural_suffix(n: i64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

impl Game {
    /// The name of object type `object_type` the hero would see, with its
    /// description, and what the player calls it.
    /// C: objnam.c:obj_typename()
    pub fn object_type_name(&self, object_type: i16) -> String {
        self.type_name(
            object_type,
            self.object_types.called_names[object_type as usize].as_deref(),
        )
    }

    /// [`Game::object_type_name`] with the player's name `un`.
    fn type_name(&self, object_type: i16, un: Option<&str>) -> String {
        let object_class = &self.object_types.types[object_type as usize];
        let mut actual_name = object_class.name;
        let mut description = self.object_types.description(object_type as usize);
        let mut name_known = object_class.name_known;
        if self.role.species == PM_SAMURAI {
            actual_name = actual_name.map(|n| japanese_item_name(object_type, n));
            if object_type == WOODEN_HARP || object_type == MAGIC_HARP {
                description = Some("koto");
            }
        }
        let actual_name = actual_name.unwrap_or(
            if object_type > 0 && (object_type as usize) < MAXOCLASSES as usize {
                "generic"
            } else {
                "object?"
            },
        );
        let mut buf = String::new();
        let with_description = |mut buf: String| {
            if let Some(un) = un {
                let room = description.map_or(0, |description| description.len() + 3);
                called_name(&mut buf, crate::interface::message::BUFSZ - room, "", un);
            }
            if let Some(description) = description {
                buf.push_str(&format!(" ({description})"));
            }
            buf
        };
        match object_class.class {
            COIN_CLASS => return actual_name.to_owned(),
            POTION_CLASS => buf.push_str("potion"),
            SCROLL_CLASS => buf.push_str("scroll"),
            WAND_CLASS => buf.push_str("wand"),
            SPBOOK_CLASS => {
                if object_type != SPE_NOVEL {
                    buf.push_str("spellbook");
                } else {
                    buf.push_str(if name_known { "novel" } else { "book" });
                    name_known = false;
                }
            }
            RING_CLASS => buf.push_str("ring"),
            AMULET_CLASS => {
                buf.push_str(if name_known { actual_name } else { "amulet" });
                return with_description(buf);
            }
            _ => {
                if object_class.class == ARMOR_CLASS {
                    if object_class.subtype == ARM_GLOVES || object_class.subtype == ARM_BOOTS {
                        buf.push_str("pair of ");
                    } else if (GRAY_DRAGON_SCALES..=YELLOW_DRAGON_SCALES).contains(&object_type) {
                        buf.push_str("set of ");
                    }
                }
                if name_known {
                    buf.push_str(actual_name);
                    if gem_stone(object_type, object_class.material) {
                        buf.push_str(" stone");
                    }
                    return with_description(buf);
                }
                buf.push_str(description.unwrap_or(actual_name));
                if object_class.class == GEM_CLASS {
                    buf.push_str(if object_class.material == MINERAL {
                        " stone"
                    } else {
                        " gem"
                    });
                }
                if let Some(un) = un {
                    called_name(&mut buf, crate::interface::message::BUFSZ, "", un);
                }
                return buf;
            }
        }
        // Rings, scrolls, potions, wands and spellbooks.
        if name_known {
            if object_class.unique {
                buf = actual_name.to_owned();
            } else {
                buf.push_str(&format!(" of {actual_name}"));
            }
        }
        with_description(buf)
    }

    /// Whether `object`'s name is a proper name: an artifact's, once it is
    /// identified.
    /// C: objnam.c:obj_is_pname()
    pub fn object_is_proper_name(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        if o.artifact == 0 || o.given_name().is_none() {
            return false;
        }
        if !self.program_state.game_over && self.instance_flags.override_id == 0 {
            return !self.not_fully_identified(object);
        }
        true
    }

    /// The name of `object` without its count, curse state, enchantment or
    /// what the hero does with it.
    /// C: objnam.c:xname()
    pub fn object_name(&mut self, object: ObjectId) -> String {
        self.object_name_with_flags(object, false)
    }

    /// [`Game::object_name`], always singular when `singular`.
    /// C: objnam.c:xname_flags()
    /// C macro: hack.h:CXN_SINGULAR
    fn object_name_with_flags(&mut self, object: ObjectId, singular: bool) -> String {
        let o = self.objects.get(object);
        let object_type = o.kind;
        let object_class = self.object_types.types[object_type as usize];
        let mut name_known = object_class.name_known;
        let species = o.corpse_species;
        let mut actual_name = object_class.name;
        let mut description = self.object_types.description(object_type as usize);
        let un = self.object_types.called_names[object_type as usize].clone();
        let un = un.as_deref();
        let called = |buf: &mut String, prefix: &str, un: &str| {
            called_name(buf, crate::interface::message::BUFSZ - PREFIX, prefix, un);
        };
        let mut pluralize = o.quantity != 1 && !singular;

        if self.role.species == PM_SAMURAI {
            actual_name = actual_name.map(|n| japanese_item_name(object_type, n));
            if object_type == WOODEN_HARP || object_type == MAGIC_HARP {
                description = Some("koto");
            }
        }
        let actual_name = actual_name.unwrap_or(
            if object_type > 0 && (object_type as usize) < MAXOCLASSES as usize {
                "generic"
            } else {
                "object?"
            },
        );
        let description = description.unwrap_or(actual_name);

        if !name_known && object_class.uses_known && object_class.unique {
            self.objects.get_mut(object).known = false;
        }
        if !self.blind() && self.naming_from_afar == 0 {
            self.observe_object(object);
        }
        if self.role.species == PM_CLERIC {
            self.objects.get_mut(object).buc_known = true;
        }
        let o = self.objects.get(object).clone();
        let (known, description_known, buc_known) = if self.instance_flags.override_id != 0 {
            name_known = true;
            (true, true, true)
        } else {
            (o.known, o.description_known, o.buc_known)
        };
        if o.artifact != 0 && o.description_known {
            self.find_artifact(object);
        }
        if self.object_is_proper_name(object) {
            return self.object_name_with_given_name(object, String::new(), true);
        }

        let mut buf = String::new();
        match o.class {
            AMULET_CLASS => {
                buf = if !description_known {
                    "amulet".to_owned()
                } else if object_type == AMULET_OF_YENDOR || object_type == FAKE_AMULET_OF_YENDOR {
                    (if known { actual_name } else { description }).to_owned()
                } else if name_known {
                    actual_name.to_owned()
                } else if let Some(un) = un {
                    called(&mut buf, "amulet", un);
                    buf
                } else {
                    format!("{description} amulet")
                };
            }
            WEAPON_CLASS | VENOM_CLASS | TOOL_CLASS => {
                if o.class == WEAPON_CLASS && self.is_poisonable(object) && o.poisoned() {
                    buf.push_str("poisoned ");
                }
                let wet_towel = object_type == TOWEL && o.special > 0;
                if object_type == LENSES {
                    buf = "pair of ".to_owned();
                } else if wet_towel {
                    buf = (if o.special < 3 { "moist " } else { "wet " }).to_owned();
                }
                match un {
                    Some(un) if description_known && !name_known => {
                        called(&mut buf, description, un)
                    }
                    _ => buf.push_str(if !description_known || !name_known {
                        description
                    } else {
                        actual_name
                    }),
                }
                if object_type == FIGURINE && species != i32::from(NON_PM) {
                    let monster_name = self.object_monster_name(object);
                    buf.push_str(&format!(" of {}{monster_name}", just_an(monster_name)));
                } else if wet_towel && self.wizard_mode {
                    buf.push_str(&format!(" ({})", o.special));
                }
            }
            ARMOR_CLASS => {
                if (GRAY_DRAGON_SCALES..=YELLOW_DRAGON_SCALES).contains(&object_type) {
                    buf = format!("set of {actual_name}");
                } else {
                    if object_class.subtype == ARM_BOOTS || object_class.subtype == ARM_GLOVES {
                        buf.push_str("pair of ");
                    } else if object_class.subtype == ARM_SHIELD && !description_known {
                        if (ELVEN_SHIELD..=ORCISH_SHIELD).contains(&object_type) {
                            buf.push_str("shield");
                        } else if object_type == SHIELD_OF_REFLECTION {
                            buf.push_str("smooth shield");
                        }
                    }
                    if !(object_class.subtype == ARM_SHIELD
                        && !description_known
                        && ((ELVEN_SHIELD..=ORCISH_SHIELD).contains(&object_type)
                            || object_type == SHIELD_OF_REFLECTION))
                    {
                        match un {
                            Some(un) if !name_known => {
                                let name = self.armor_simple_name(object);
                                called(&mut buf, &name, un);
                            }
                            _ => buf.push_str(if name_known { actual_name } else { description }),
                        }
                    }
                }
            }
            FOOD_CLASS => {
                if object_type == SLIME_MOLD {
                    let f = self.fruits.iter().find(|f| f.id == i32::from(o.special));
                    match f {
                        None => buf.push_str("fruit"),
                        Some(f) => {
                            buf = String::from_utf8_lossy(&f.name).into_owned();
                            if pluralize {
                                let s = make_singular(buf.as_bytes());
                                buf = String::from_utf8_lossy(&make_plural(&s)).into_owned();
                                pluralize = false;
                            }
                        }
                    }
                } else {
                    if self.instance_flags.partly_eaten_hack && o.nutrition_left != 0 {
                        buf.push_str("partly eaten ");
                    }
                    if o.globby {
                        let size = if o.weight <= 100 {
                            "small"
                        } else if o.weight <= 300 {
                            "medium"
                        } else if o.weight <= 500 {
                            "large"
                        } else {
                            "very large"
                        };
                        buf.push_str(&format!("{size} {actual_name}"));
                    } else {
                        buf.push_str(actual_name);
                        if object_type == TIN && known {
                            self.tin_details(object, species, &mut buf);
                        }
                    }
                }
            }
            COIN_CLASS | CHAIN_CLASS => buf = actual_name.to_owned(),
            ROCK_CLASS => {
                if object_type == STATUE && species != i32::from(NON_PM) {
                    const CORPSTAT_HISTORIC: i8 = 0x04;
                    let statue_species_name = self.object_monster_name(object);
                    let monster_type = &self.monster_types[species as usize];
                    let article = if monster_type.type_is_proper_name() {
                        ""
                    } else if the_unique_monster(monster_type) {
                        "the "
                    } else {
                        just_an(statue_species_name)
                    };
                    buf = format!(
                        "{}{actual_name} of {article}{statue_species_name}",
                        if self.role.species == PM_ARCHEOLOGIST
                            && o.special & CORPSTAT_HISTORIC != 0
                        {
                            "historic "
                        } else {
                            ""
                        }
                    );
                } else if object_type == BOULDER && o.corpse_species == 1 {
                    // C `next_boulder`, which shares `corpse_species`.
                    buf = format!("next {actual_name}");
                    self.objects.get_mut(object).corpse_species = 0;
                } else {
                    buf = actual_name.to_owned();
                }
            }
            BALL_CLASS => {
                buf = format!(
                    "{}heavy iron ball",
                    if o.weight > object_class.weight {
                        "very "
                    } else {
                        ""
                    }
                );
            }
            POTION_CLASS => {
                // C `odiluted` shares `erosion`.
                if description_known && o.erosion != 0 {
                    buf.push_str("diluted ");
                }
                if name_known || un.is_some() || !description_known {
                    buf.push_str("potion");
                    if let Some(un) = un
                        && description_known
                        && !name_known
                    {
                        called(&mut buf, "", un);
                    } else if description_known {
                        buf.push_str(" of ");
                        if object_type == POT_WATER && buc_known && (o.blessed || o.cursed) {
                            buf.push_str(if o.blessed { "holy " } else { "unholy " });
                        }
                        buf.push_str(actual_name);
                    }
                } else {
                    buf.push_str(&format!("{description} potion"));
                }
            }
            SCROLL_CLASS => {
                buf.push_str("scroll");
                if description_known {
                    if name_known {
                        buf.push_str(&format!(" of {actual_name}"));
                    } else if let Some(un) = un {
                        called(&mut buf, "", un);
                    } else if object_class.magic {
                        buf.push_str(&format!(" labeled {description}"));
                    } else {
                        buf = format!("{description} scroll");
                    }
                }
            }
            WAND_CLASS => {
                buf = if !description_known {
                    "wand".to_owned()
                } else if name_known {
                    format!("wand of {actual_name}")
                } else if let Some(un) = un {
                    called(&mut buf, "wand", un);
                    buf
                } else {
                    format!("{description} wand")
                };
            }
            SPBOOK_CLASS => {
                buf = if object_type == SPE_NOVEL {
                    if !description_known {
                        "book".to_owned()
                    } else if name_known {
                        actual_name.to_owned()
                    } else if let Some(un) = un {
                        called(&mut buf, "novel", un);
                        buf
                    } else {
                        format!("{description} book")
                    }
                } else if !description_known {
                    "spellbook".to_owned()
                } else if name_known {
                    if object_type == SPE_BOOK_OF_THE_DEAD {
                        actual_name.to_owned()
                    } else {
                        format!("spellbook of {actual_name}")
                    }
                } else if let Some(un) = un {
                    called(&mut buf, "spellbook", un);
                    buf
                } else {
                    format!("{description} spellbook")
                };
            }
            RING_CLASS => {
                buf = if !description_known {
                    "ring".to_owned()
                } else if name_known {
                    format!("ring of {actual_name}")
                } else if let Some(un) = un {
                    called(&mut buf, "ring", un);
                    buf
                } else {
                    format!("{description} ring")
                };
            }
            GEM_CLASS => {
                let rock = if object_class.material == MINERAL {
                    "stone"
                } else {
                    "gem"
                };
                buf = if !description_known {
                    rock.to_owned()
                } else if let Some(un) = un
                    && !name_known
                {
                    called(&mut buf, rock, un);
                    buf
                } else if !name_known {
                    format!("{description} {rock}")
                } else if gem_stone(object_type, object_class.material) {
                    format!("{actual_name} stone")
                } else {
                    actual_name.to_owned()
                };
            }
            _ => panic!(
                "xname_flags: glorkum {} {} {}",
                o.class, object_type, o.special
            ),
        }
        assert!(
            buf.len() < crate::interface::message::BUFSZ - PREFIX,
            "xname: buffer overflow before appending name."
        );
        if pluralize {
            buf = String::from_utf8_lossy(&make_plural(buf.as_bytes())).into_owned();
        }
        if self.program_state.game_over && self.objects.get(object).id != 0 {
            // Disclose without breaking illiterate conduct, but mainly tip off
            // players who aren't aware that something readable is present.
            match object_type {
                T_SHIRT | ALCHEMY_SMOCK => {
                    let text = if object_type == T_SHIRT {
                        self.t_shirt_text(object)
                    } else {
                        self.apron_text(object)
                    };
                    buf.push_str(&format!(" with text \"{text}\""));
                }
                CANDY_BAR => {
                    let label = self.candy_wrapper_text(object);
                    if !label.is_empty() {
                        buf.push_str(&format!(" labeled \"{label}\""));
                    }
                }
                HAWAIIAN_SHIRT => {
                    let motif = an(self.hawaiian_motif(object));
                    buf.push_str(&format!(" with {motif} motif"));
                }
                _ => {}
            }
        }
        if self.objects.get(object).given_name().is_some() && description_known {
            buf.push_str(" named ");
            return self.object_name_with_given_name(object, buf, false);
        }
        if compare_ignore_case_n(buf.as_bytes(), b"the ", 4) == 0 {
            buf.drain(..4);
        }
        buf
    }

    /// The end of `object_name_with_flags()` (its `nameit` label): `buf` with `object`'s
    /// name added.
    fn object_name_with_given_name(
        &self,
        object: ObjectId,
        mut buf: String,
        _is_proper_name: bool,
    ) -> String {
        let o = self.objects.get(object);
        let start = buf.len();
        buf.push_str(o.given_name().expect("a named object"));
        // Downcase "The" in "<quest-artifact-item> named The ...".
        if o.artifact != 0 && buf[start..].starts_with("The ") {
            buf.replace_range(start..start + 1, "t");
        }
        if compare_ignore_case_n(buf.as_bytes(), b"the ", 4) == 0 {
            buf.drain(..4);
        }
        buf
    }

    /// Adds what tin `object` holds to `buf`, which ends with "tin".
    /// C: eat.c:tin_details()
    fn tin_details(&mut self, object: ObjectId, species: i32, buf: &mut String) {
        /// C: tintxts[].txt
        const TINTXTS: [&str; 15] = [
            "rotten",
            "homemade",
            "soup made from",
            "french fried",
            "pickled",
            "boiled",
            "smoked",
            "dried",
            "deep fried",
            "szechuan",
            "broiled",
            "stir fried",
            "sauteed",
            "candied",
            "pureed",
        ];
        const ROTTEN_TIN: i32 = 0;
        const HOMEMADE_TIN: i32 = 1;
        const SPINACH_TIN: i32 = -1;
        let r = self.tin_variety(object, true);
        if r == SPINACH_TIN {
            buf.push_str(" of spinach");
        } else if species == i32::from(NON_PM) {
            *buf = "empty tin".to_owned();
        } else {
            let o = self.objects.get(object);
            if (o.contents_known || self.instance_flags.override_id != 0) && o.special < 0 {
                if r == ROTTEN_TIN || r == HOMEMADE_TIN {
                    *buf = format!("{} {buf} of ", TINTXTS[r as usize]);
                } else {
                    buf.push_str(&format!(" of {} ", TINTXTS[r as usize]));
                }
            } else {
                buf.push_str(" of ");
            }
            let monster_type = &self.monster_types[species as usize];
            let name = monster_type.names[NEUTRAL as usize].expect("a neuter name");
            if monster_type.vegetarian() {
                buf.push_str(name);
            } else {
                buf.push_str(&format!("{name} meat"));
            }
        }
    }

    /// Whether `object` is a unique object that "the" goes with.
    /// C: objnam.c:the_unique_obj()
    pub fn the_unique_object(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let known = o.known || self.instance_flags.override_id != 0;
        if !o.description_known && self.instance_flags.override_id == 0 {
            false
        } else if o.kind == FAKE_AMULET_OF_YENDOR && !known {
            true // lie
        } else {
            self.object_types.types[o.kind as usize].unique && (known || o.kind == AMULET_OF_YENDOR)
        }
    }

    /// Adds "rusty ", "very burnt " and the like for `object` to `prefix`.
    /// C: objnam.c:add_erosion_words()
    fn add_erosion_words(&self, object: ObjectId, prefix: &mut String) {
        let o = self.objects.get(object);
        let is_crysknife = o.kind == CRYSKNIFE;
        let rust_known = if self.instance_flags.override_id == 0 {
            o.erosion_proof_known
        } else {
            true
        };
        if !self.is_damageable(object) && !is_crysknife {
            return;
        }
        let degree = |n: u8| match n {
            2 => "very ",
            3 => "thoroughly ",
            _ => "",
        };
        if o.erosion != 0 && !is_crysknife {
            prefix.push_str(degree(o.erosion));
            prefix.push_str(if self.is_rust_prone(object) {
                "rusty "
            } else if self.is_crackable(object) {
                "cracked "
            } else {
                "burnt "
            });
        }
        if o.corrosion != 0 && !is_crysknife {
            prefix.push_str(degree(o.corrosion));
            prefix.push_str(if self.is_corrodeable(object) {
                "corroded "
            } else {
                "rotted "
            });
        }
        if rust_known && o.erosion_proof {
            prefix.push_str(if is_crysknife {
                "fixed "
            } else if self.is_rust_prone(object) {
                "rustproof "
            } else if self.is_corrodeable(object) {
                "corrodeproof "
            } else if self.is_flammable(object) {
                "fireproof "
            } else if self.is_crackable(object) {
                "tempered "
            } else if self.is_rottable(object) {
                "rotproof "
            } else {
                ""
            });
        }
    }

    /// The full name of `object`: its count or article, curse state,
    /// enchantment and what the hero does with it.
    /// C: objnam.c:doname()
    pub fn full_object_name(&mut self, object: ObjectId) -> String {
        self.full_object_name_base(object, 0)
    }

    /// [`Game::full_object_name`] with a shop price for an object for sale.
    /// C: objnam.c:doname_with_price()
    pub fn full_object_name_with_price(&mut self, object: ObjectId) -> String {
        self.full_object_name_base(object, DONAME_WITH_PRICE)
    }

    /// [`Game::full_object_name`] with "some" for a count the hero has not seen.
    /// C: objnam.c:doname_vague_quan()
    pub fn full_object_name_vague_quantity(&mut self, object: ObjectId) -> String {
        self.full_object_name_base(object, DONAME_VAGUE_QUAN)
    }

    /// C: objnam.c:doname_base()
    fn full_object_name_base(&mut self, object: ObjectId, name_flags: u32) -> String {
        let with_price = name_flags & DONAME_WITH_PRICE != 0;
        let vague_quan = name_flags & DONAME_VAGUE_QUAN != 0;
        let mut base = self.object_name(object);
        let o = self.objects.get(object).clone();
        let (known, description_known, contents_known, buc_known, lock_known) =
            if self.instance_flags.override_id != 0 {
                (true, true, true, true, true)
            } else {
                (
                    o.known,
                    o.description_known,
                    o.contents_known,
                    o.buc_known,
                    o.lock_known,
                )
            };

        let mut is_poisoned = false;
        if base.starts_with("poisoned ") && o.poisoned() {
            base.drain(..9);
            is_poisoned = true;
        }
        // A fruit given an artifact's name is formatted like the artifact.
        let artifact_name = if o.kind == SLIME_MOLD {
            crate::object::artifact::find_artifact_by_name(
                &self.artifacts.list,
                base.as_bytes(),
                false,
            )
            .map(|(name, _)| name)
        } else {
            None
        };
        let fake_artifact = artifact_name.is_some();
        let force_the =
            artifact_name.is_some_and(|a| compare_ignore_case_n(a.as_bytes(), b"the ", 4) == 0);

        let mut prefix = String::new();
        if o.quantity != 1 {
            if description_known || !vague_quan {
                prefix = format!("{} ", o.quantity);
            } else {
                prefix = "some ".to_owned();
            }
        } else if o.kind == CORPSE {
            // No article: corpse_xname() supplies it.
        } else if force_the || self.object_is_proper_name(object) || self.the_unique_object(object)
        {
            if compare_ignore_case_n(base.as_bytes(), b"the ", 4) == 0 {
                base.drain(..4);
            }
            prefix = "the ".to_owned();
        } else if !fake_artifact {
            prefix = "a ".to_owned();
        }

        let is_container = Self::is_container(o.kind);
        let has_contents = o.contents.is_some();
        if contents_known
            && (if o.kind == BAG_OF_TRICKS || o.kind == HORN_OF_PLENTY {
                o.special == 0 && !known
            } else {
                (is_container || o.kind == STATUE) && !has_contents
            })
        {
            prefix.push_str("empty ");
        }

        if buc_known
            && o.class != COIN_CLASS
            && (o.kind != POT_WATER
                || !self.object_types.types[POT_WATER as usize].name_known
                || (!o.cursed && !o.blessed))
        {
            if o.cursed {
                prefix.push_str("cursed ");
            } else if o.blessed {
                prefix.push_str("blessed ");
            } else if !self.flags.implicit_uncursed
                || ((!known
                    || !self.object_types.types[o.kind as usize].charged
                    || o.class == ARMOR_CLASS
                    || o.class == RING_CLASS)
                    && o.kind != SCR_MAIL
                    && o.kind != FAKE_AMULET_OF_YENDOR
                    && o.kind != AMULET_OF_YENDOR
                    && self.role.species != PM_CLERIC)
            {
                prefix.push_str("uncursed ");
            }
        }

        let is_box = (LARGE_BOX..=CHEST).contains(&o.kind);
        if is_box && o.trapped && o.trap_known && o.description_known {
            prefix.push_str("trapped ");
        }
        if lock_known && is_box {
            prefix.push_str(if o.lock_broken {
                "broken "
            } else if o.locked {
                "locked "
            } else {
                "unlocked "
            });
        }
        if o.greased {
            prefix.push_str("greased ");
        }
        if contents_known && has_contents {
            let item_count = self.count_contents(object, false, false, true, false);
            base.push_str(&format!(
                " containing {item_count} item{}",
                plural_suffix(item_count)
            ));
        }

        let class = if self.is_weapon_tool(object) {
            WEAPON_CLASS
        } else {
            o.class
        };
        let mut ring_suffix = false;
        match class {
            AMULET_CLASS => {
                if o.worn_mask & W_AMUL != 0 {
                    base.push_str(" (being worn)");
                }
            }
            ARMOR_CLASS | WEAPON_CLASS => {
                if class == ARMOR_CLASS && o.worn_mask & W_ARMOR != 0 {
                    base.push_str(if self.worn.skin == Some(object) {
                        " (embedded in your skin)"
                    } else if self.doffing(object) {
                        " (being doffed)"
                    } else if self.donning(object) {
                        " (being donned)"
                    } else {
                        " (being worn)"
                    });
                    if Some(object) == self.worn.gloves && self.glib() {
                        // Bug-compatible with C (UB-048): the first ")" stays.
                        base.push_str("; slippery)");
                    }
                    if !self.blind() && o.lit && self.artifact_light(object) {
                        let how = self.artifact_light_description(object);
                        base.pop();
                        base.push_str(&format!(", {how} lit)"));
                    }
                }
                if is_poisoned {
                    prefix.push_str("poisoned ");
                }
                self.add_erosion_words(object, &mut prefix);
                if known {
                    prefix.push_str(&format!("{:+} ", o.special));
                }
            }
            TOOL_CLASS => {
                if o.worn_mask & (W_TOOL | W_SADDLE) != 0 {
                    base.push_str(" (being worn)");
                } else if o.kind == LEASH && o.corpse_species != 0 {
                    let pet = o.corpse_species as u32;
                    let pets = self.monsters.monster_chain(self.level.monsters);
                    let pet_found = pets.into_iter().find(|&m| {
                        let m = self.monsters.get(m);
                        m.id == pet && !m.is_dead()
                    });
                    match pet_found {
                        Some(pet) => {
                            let name = self.monster_name_never_it(pet);
                            base.push_str(&format!(" (attached to {name})"));
                        }
                        None => {
                            self.impossible(&format!("leashed monster #{pet} not found"));
                            self.objects.get_mut(object).corpse_species = 0;
                        }
                    }
                } else if o.kind == CANDELABRUM_OF_INVOCATION {
                    base.push_str(&format!(
                        " ({} of 7 candle{}{})",
                        o.special,
                        plural_suffix(i64::from(o.special)),
                        if o.lit { ", lit" } else { " attached" }
                    ));
                } else if o.kind == OIL_LAMP
                    || o.kind == MAGIC_LAMP
                    || o.kind == BRASS_LANTERN
                    || o.kind == TALLOW_CANDLE
                    || o.kind == WAX_CANDLE
                {
                    if o.kind == TALLOW_CANDLE || o.kind == WAX_CANDLE {
                        let full_burn_time =
                            20 * i64::from(self.object_types.types[o.kind as usize].cost);
                        // While it is lit its timer has the rest.
                        let mut turns_left = o.age;
                        if o.lit {
                            use crate::timer::{BURN_OBJECT, TimerArg};
                            turns_left +=
                                self.peek_timer(BURN_OBJECT, TimerArg::Object(object)) - self.moves;
                        }
                        if turns_left < full_burn_time {
                            prefix.push_str("partly used ");
                        }
                    }
                    if o.lit {
                        base.push_str(" (lit)");
                    }
                } else if self.object_types.types[o.kind as usize].charged && known {
                    base.push_str(&format!(" ({}:{})", o.recharge_count, o.special));
                }
            }
            WAND_CLASS => {
                if known {
                    base.push_str(&format!(" ({}:{})", o.recharge_count, o.special));
                }
            }
            POTION_CLASS => {
                if o.kind == POT_OIL && o.lit {
                    base.push_str(" (lit)");
                }
            }
            RING_CLASS => ring_suffix = true,
            FOOD_CLASS => {
                if o.nutrition_left != 0 {
                    prefix.push_str("partly eaten ");
                }
                if o.kind == CORPSE {
                    let corpse_name_flags =
                        (if o.quantity != 1 { 0 } else { CXN_ARTICLE }) | CXN_NOCORPSE;
                    let corpse_text = self.corpse_name(object, Some(&prefix), corpse_name_flags);
                    prefix = format!("{corpse_text} ");
                } else if o.kind == EGG {
                    if (0..i32::from(NUMMONS)).contains(&o.corpse_species)
                        && (known
                            || self.monster_vitals[o.corpse_species as usize].flags & MV_KNOWS_EGG
                                != 0)
                    {
                        let name = self.monster_types[o.corpse_species as usize].names
                            [NEUTRAL as usize]
                            .expect("a neuter name");
                        prefix.push_str(&format!("{name} "));
                        if o.special == 1 {
                            base.push_str(" (laid by you)");
                        }
                    }
                } else if o.kind == MEAT_RING {
                    ring_suffix = true;
                }
            }
            BALL_CLASS | CHAIN_CLASS => {
                self.add_erosion_words(object, &mut prefix);
                if o.worn_mask & (W_BALL | W_CHAIN) != 0 {
                    base.push_str(&format!(
                        " ({} to you)",
                        if o.worn_mask & W_BALL != 0 {
                            "chained"
                        } else {
                            "attached"
                        }
                    ));
                }
            }
            _ => {}
        }
        if ring_suffix {
            if o.worn_mask & W_RINGR != 0 {
                base.push_str(" (on right ");
            }
            if o.worn_mask & W_RINGL != 0 {
                base.push_str(" (on left ");
            }
            if o.worn_mask & W_RING != 0 {
                base.push_str(&format!("{})", self.body_part(HAND)));
            }
            if known && self.object_types.types[o.kind as usize].charged {
                prefix.push_str(&format!("{:+} ", o.special));
            }
        }

        if matches!(o.kind, STATUE | CORPSE | FIGURINE)
            && self.wizard_mode
            && self.instance_flags.wizmgender
        {
            let gender = match o.special & CORPSTAT_GENDER {
                0 => "unspecified gender",
                CORPSTAT_MALE => "male",
                CORPSTAT_FEMALE => "female",
                _ => "neuter",
            };
            base.push_str(&format!(" ({gender})"));
        }

        if o.worn_mask & W_WEP != 0 && !self.loop_state.merging_into_wielded {
            let two_weapon_primary = Some(object) == self.worn.weapon && self.hero.two_weapon;
            let tethered = o.kind == AKLYS;
            if (o.quantity != 1
                || if o.class == WEAPON_CLASS {
                    self.is_ammo(object) || self.is_missile(object)
                } else {
                    !self.is_weapon_tool(object)
                })
                && !two_weapon_primary
            {
                base.push_str(" (wielded)");
            } else {
                let hand = self.body_part(HAND);
                let hand_s = if self.bimanual(object) {
                    String::from_utf8_lossy(&make_plural(hand.as_bytes())).into_owned()
                } else {
                    format!(
                        "{} {hand}",
                        if self.hero_right_handed() {
                            "right"
                        } else {
                            "left"
                        }
                    )
                };
                base.push_str(&format!(
                    " ({} {hand_s})",
                    if tethered {
                        "tethered to"
                    } else if two_weapon_primary {
                        "wielded in"
                    } else {
                        "weapon in"
                    }
                ));
                // Describe its light in the same parentheses.
                let light = if self.blind() {
                    None
                } else if self.warned_monster_count != 0
                    && Some(object) == self.worn.weapon
                    && self.hero.properties[WARN_OF_MON].extrinsic & W_WEP != 0
                {
                    Some(self.warning_glow(o.artifact.into()))
                } else if o.lit && self.artifact_light(object) {
                    Some(format!("{} lit", self.artifact_light_description(object)))
                } else {
                    None
                };
                if let Some(light) = light {
                    base.pop();
                    base.push_str(&format!(", {light})"));
                }
            }
        }
        if o.worn_mask & W_SWAPWEP != 0 {
            if self.hero.two_weapon {
                base.push_str(&format!(
                    " (wielded in {} {})",
                    if self.hero_right_handed() {
                        "left"
                    } else {
                        "right"
                    },
                    self.body_part(HAND)
                ));
            } else {
                base.push_str(&format!(
                    " (alternate weapon{}; not wielded)",
                    plural_suffix(o.quantity)
                ));
            }
        }
        if o.worn_mask & W_QUIVER != 0 {
            let quantity_type = match o.class {
                WEAPON_CLASS => {
                    if !self.is_ammo(object) {
                        3
                    } else if self.object_types.types[o.kind as usize].subtype != -P_BOW {
                        2
                    } else {
                        1
                    }
                }
                RING_CLASS | AMULET_CLASS | WAND_CLASS | COIN_CLASS | GEM_CLASS => 2,
                _ => 3,
            };
            base.push_str(match quantity_type {
                1 => " (in quiver)",
                2 => " (in quiver pouch)",
                _ => " (at the ready)",
            });
        }

        if self.instance_flags.suppress_price == 0 {
            base.push_str(&self.price_suffix(object, with_price));
            if self.instance_flags.price_quotes {
                let kind = self.objects.get(object).kind;
                base.push_str(&self.price_quote(kind));
            }
        }

        if let Some(rest) = prefix.strip_prefix("a ") {
            let rest = rest.to_owned();
            let article = just_an(if rest.is_empty() { &base } else { &rest });
            prefix = format!("{article}{rest}");
        }
        if self.wizard_mode && self.instance_flags.wizweight {
            // C means arbitrary units of measure.
            let weight = o.weight;
            match base.strip_suffix(')').filter(|_| with_price) {
                Some(start) => base = format!("{start}, {weight} aum)"),
                None => base.push_str(&format!(" ({weight} aum)")),
            }
        }
        let mut out = prefix + &base;
        out.truncate(crate::interface::message::BUFSZ - 1);
        out
    }

    /// Whether the hero lacks some knowledge of `object`.
    /// C: objnam.c:not_fully_identified()
    pub fn not_fully_identified(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        if o.class == COIN_CLASS {
            return false;
        }
        if !o.known
            || !o.description_known
            || (!o.buc_known && o.kind != SCR_MAIL)
            || !self.object_types.types[o.kind as usize].name_known
        {
            return true;
        }
        if (!o.contents_known && (Self::is_container(o.kind) || o.kind == STATUE))
            || (!o.lock_known && (LARGE_BOX..=CHEST).contains(&o.kind))
        {
            return true;
        }
        if o.artifact != 0 && self.undiscovered_artifact(i16::from(o.artifact)) {
            return true;
        }
        if o.erosion_proof_known
            || (o.class != ARMOR_CLASS
                && o.class != WEAPON_CLASS
                && !self.is_weapon_tool(object)
                && o.class != BALL_CLASS)
        {
            false
        } else {
            self.is_damageable(object)
        }
    }

    /// `function`'s name for `object` as if there were only one; a corpse's
    /// `object_name()` becomes its `object_name_with_corpse()`.
    /// C: objnam.c:singular()
    pub fn singular(
        &mut self,
        object: ObjectId,
        function: fn(&mut Game, ObjectId) -> String,
    ) -> String {
        let name_of: fn(&mut Game, ObjectId) -> String = Game::object_name;
        let function =
            if self.objects.get(object).kind == CORPSE && std::ptr::fn_addr_eq(function, name_of) {
                Game::object_name_with_corpse as fn(&mut Game, ObjectId) -> String
            } else {
                function
            };
        let saved_quantity = self.objects.get(object).quantity;
        self.objects.get_mut(object).quantity = 1;
        let name = function(self, object);
        self.objects.get_mut(object).quantity = saved_quantity;
        name
    }

    /// `s` with "the" in front unless it is a proper name.
    /// C: objnam.c:the()
    pub fn the(&mut self, s: &str) -> String {
        if s.is_empty() {
            return "the []".to_owned();
        }
        let b = s.as_bytes();
        if compare_ignore_case_n(b, b"the ", 4) == 0 {
            let mut out = s.to_owned();
            out.replace_range(0..1, &(lower_char(b[0]) as char).to_string());
            return out;
        }
        let mut insert_the = false;
        let fruit_like_artifact = || {
            self.fruit_from_name(b, true).is_ok()
                && crate::object::artifact::find_artifact_by_name(&self.artifacts.list, b, false)
                    .is_none_or(|(a, _)| compare_ignore_case_n(a.as_bytes(), b"the ", 4) == 0)
        };
        if !b[0].is_ascii_uppercase() || fruit_like_artifact() || self.capitalized_monster_name(s) {
            insert_the = true;
        } else {
            // Probably a proper name.
            let last_space = s.rfind(' ').or_else(|| s.rfind('-'));
            if let Some(tmp) = last_space
                && !b[tmp + 1].is_ascii_uppercase()
            {
                // Capitalized adjectives; "the" unless it looks like
                // "Unique's corpse".
                insert_the = !s.contains('\'');
            } else if let Some(tmp) = last_space
                && s.find(' ').is_some_and(|first| first < tmp)
            {
                let of = find_substring_ignore_case(b, b" of ");
                let mut named = find_substring_ignore_case(b, b" named ");
                let called = find_substring_ignore_case(b, b" called ");
                if let Some(c) = called
                    && named.is_none_or(|n| c < n)
                {
                    named = Some(c);
                }
                if let Some(o) = of
                    && named.is_none_or(|n| o < n)
                {
                    insert_the = true;
                } else if named.is_none()
                    && s.len() >= 31
                    && &s[s.len() - 31..] == "Platinum Yendorian Express Card"
                {
                    insert_the = true;
                }
            }
        }
        let mut buf = if insert_the {
            "the ".to_owned()
        } else {
            String::new()
        };
        buf.push_str(s);
        buf.truncate(crate::interface::message::BUFSZ - 1);
        buf
    }

    /// [`Game::the`] capitalized.
    /// C: objnam.c:The()
    pub fn the_upper(&mut self, s: &str) -> String {
        capitalized(self.the(s))
    }

    /// The name of corpse (or glob) `object` with its monster type,
    /// `adjective` (C's curse state, "partly eaten" and the like) placed
    /// to suit the name, and the article `name_flags` asks for.
    /// C: objnam.c:corpse_xname()
    pub fn corpse_name(
        &self,
        object: ObjectId,
        adjective: Option<&str>,
        name_flags: u32,
    ) -> String {
        let o = self.objects.get(object);
        let species = o.corpse_species;
        let ignore_quan = name_flags & CXN_SINGULAR != 0;
        let mut no_prefix = name_flags & CXN_NO_PFX != 0;
        let mut the_prefix = name_flags & CXN_PFX_THE != 0;
        let mut any_prefix = name_flags & CXN_ARTICLE != 0;
        let omit_corpse = name_flags & CXN_NOCORPSE != 0;
        let glob = o.kind != CORPSE && o.globby;
        let mut possessive = false;
        let monster_name = if glob {
            self.object_types.types[o.kind as usize]
                .name
                .unwrap_or("")
                .to_owned()
        } else if species == i32::from(NON_PM) {
            "thing".to_owned()
        } else {
            let mut monster_name = self.object_monster_name(object).to_owned();
            let monster_type = &self.monster_types[species as usize];
            if the_unique_monster(monster_type) || monster_type.type_is_proper_name() {
                monster_name = String::from_utf8_lossy(&crate::support::util::s_suffix(
                    monster_name.as_bytes(),
                ))
                .into_owned();
                possessive = true;
                if monster_type.type_is_proper_name() {
                    no_prefix = true;
                } else if the_unique_monster(monster_type) && !no_prefix {
                    the_prefix = true;
                }
            }
            monster_name
        };
        if no_prefix {
            the_prefix = false;
            any_prefix = false;
        } else if the_prefix {
            any_prefix = false;
        }
        let mut name_text = String::new();
        if the_prefix {
            name_text.push_str("the ");
        }
        match adjective.filter(|a| !a.is_empty()) {
            None => name_text.push_str(&monster_name),
            Some(adj) => {
                if possessive {
                    name_text.push_str(&format!("{monster_name} {adj}"));
                } else {
                    name_text.push_str(&format!("{adj} {monster_name}"));
                }
                name_text = String::from_utf8_lossy(&crate::support::util::collapse_spaces(
                    name_text.as_bytes(),
                ))
                .into_owned();
                if adj.as_bytes()[0].is_ascii_digit() {
                    any_prefix = false;
                }
            }
        }
        if !glob && !omit_corpse {
            name_text.push_str(" corpse");
            if o.quantity > 1 && !ignore_quan {
                name_text.push('s');
                any_prefix = false;
            }
        }
        if any_prefix {
            name_text = an(&name_text);
        }
        name_text
    }

    /// [`Game::object_name`] with a corpse's monster type.
    /// C: objnam.c:cxname()
    pub fn object_name_with_corpse(&mut self, object: ObjectId) -> String {
        if self.objects.get(object).kind == CORPSE {
            return self.corpse_name(object, None, CXN_NORMAL);
        }
        self.object_name(object)
    }

    /// [`Game::object_name_with_corpse`] as if there were only one.
    /// C: objnam.c:cxname_singular()
    pub fn object_name_with_corpse_singular(&mut self, object: ObjectId) -> String {
        if self.objects.get(object).kind == CORPSE {
            return self.corpse_name(object, None, CXN_SINGULAR);
        }
        self.object_name_with_flags(object, true)
    }

    /// The name of `object` as the cause of the hero's death: fully known,
    /// without its curse state, erosion proofing, grease or poison.
    /// C: objnam.c:killer_xname()
    pub fn killer_object_name(&mut self, object: ObjectId) -> String {
        if self.objects.get(object).artifact != 0 {
            return self.bare_artifact_name(object);
        }
        let saved_object = self.objects.get(object).clone();
        {
            let o = self.objects.get_mut(object);
            o.known = true;
            o.description_known = true;
            o.buc_known = false;
            o.erosion_proof_known = false;
            o.greased = false;
            if o.kind != POT_WATER {
                o.blessed = false;
                o.cursed = false;
            } else {
                o.buc_known = true;
            }
            o.set_poisoned(false);
            if let Some(e) = o.extensions.as_mut() {
                e.name = None;
            }
        }
        let object_type = saved_object.kind;
        let saved_name_known = self.object_types.types[object_type as usize].name_known;
        self.object_types.types[object_type as usize].name_known = true;
        let mut buf = if object_type == CORPSE {
            self.corpse_name(object, None, CXN_NORMAL)
        } else if object_type == SLIME_MOLD {
            format!("deadly slime mold{}", plural_suffix(saved_object.quantity))
        } else {
            self.object_name(object)
        };
        if saved_object.quantity == 1 && !buf.contains("'s ") && !buf.contains("s' ") {
            buf = if self.object_is_proper_name(object) || self.the_unique_object(object) {
                self.the(&buf)
            } else {
                an(&buf)
            };
        }
        self.object_types.types[object_type as usize].name_known = saved_name_known;
        *self.objects.get_mut(object) = saved_object;
        buf
    }

    /// "N name verbs" for `object`: its count (if more than one), its
    /// `object_name_with_corpse()` and `verb` in the right tense.
    /// C: objnam.c:aobjnam()
    pub fn object_name_with_verb(&mut self, object: ObjectId, verb: Option<&str>) -> String {
        let quantity = self.objects.get(object).quantity;
        let mut base = self.object_name_with_corpse(object);
        if quantity != 1 {
            base = format!("{quantity} {base}");
        }
        if let Some(verb) = verb {
            base.push(' ');
            base.push_str(&self.object_tense(object, verb));
        }
        base
    }

    /// "The name verbs" for `object`.
    /// C: objnam.c:Tobjnam()
    pub fn the_object_with_verb(&mut self, object: ObjectId, verb: Option<&str>) -> String {
        let x = self.object_name(object);
        let mut base = self.the_upper(&x);
        if let Some(verb) = verb {
            base.push(' ');
            base.push_str(&self.object_tense(object, verb));
        }
        base
    }

    /// More than one, or the Eyes of the Overworld once known.
    /// C macro: obj.h:is_plural()
    pub(crate) fn is_plural(&self, o: ObjectId) -> bool {
        let o = self.objects.get(o);
        o.quantity != 1
            || (i16::from(o.artifact) == ART_EYES_OF_THE_OVERWORLD
                && !self.undiscovered_artifact(ART_EYES_OF_THE_OVERWORLD))
    }

    /// `verb` (given in the plural) in the tense `object` takes.
    /// C: objnam.c:otense()
    pub fn object_tense(&self, object: ObjectId, verb: &str) -> String {
        if !self.is_plural(object) {
            return verb_tense(None, verb);
        }
        verb.to_owned()
    }

    /// The most basic name of `object`: its type's description or, if
    /// discovered, its name, without the hero's own name for it.
    /// C: objnam.c:minimal_xname()
    pub fn minimal_object_name(&mut self, object: ObjectId) -> String {
        let o = self.objects.get(object).clone();
        let object_type = o.kind;
        let saved_name_known = self.object_types.types[object_type as usize].name_known;
        let save_un = self.object_types.called_names[object_type as usize].take();
        if self.instance_flags.override_id != 0 {
            self.object_types.types[object_type as usize].name_known = true;
        } else if !o.description_known {
            self.object_types.types[object_type as usize].name_known = false;
        }
        let mut bare = crate::object::Object {
            kind: object_type,
            class: o.class,
            description_known: o.description_known || self.instance_flags.override_id != 0,
            known: if o.class == AMULET_CLASS {
                o.known
            } else {
                !self.object_types.types[object_type as usize].uses_known
            },
            quantity: 1,
            corpse_species: if object_type != BOULDER {
                i32::from(NON_PM)
            } else {
                0
            },
            ..crate::object::Object::default()
        };
        if object_type == SLIME_MOLD {
            bare.special = o.special;
        }
        // C formats a zeroed object on its stack (o_id 0, on no list).
        bare.id = 0;
        let tmp = self.objects.insert(bare);
        let mut s = self.distant_name(tmp, Game::object_name);
        self.objects.remove(tmp);
        if let Some(rest) = s.strip_prefix("uncursed ") {
            s = rest.to_owned();
        }
        self.object_types.types[object_type as usize].name_known = saved_name_known;
        self.object_types.called_names[object_type as usize] = save_un;
        s
    }

    /// The name `function` gives object `object` seen from where the hero is:
    /// only near enough (or an artifact) does seeing it count as seeing it
    /// up close.
    /// C: objnam.c:distant_name()
    pub fn distant_name(
        &mut self,
        object: ObjectId,
        function: fn(&mut Game, ObjectId) -> String,
    ) -> String {
        let r = if self.hero.xray_range > 2 {
            self.hero.xray_range
        } else {
            2
        };
        let near_distance = (r * r) * 2 - r;
        let saved_id = self.objects.get(object).id;
        if self.program_state.game_over {
            self.objects.get_mut(object).id = 0;
        }
        let near = self
            .object_location(object)
            .is_some_and(|(object_x, object_y)| {
                self.vision.can_see_location(object_x, object_y)
                    && (self.objects.get(object).artifact != 0
                        || self.distance_to_hero(object_x, object_y) <= near_distance)
            });
        let s = if near {
            function(self, object)
        } else {
            self.naming_from_afar += 1;
            let s = function(self, object);
            self.naming_from_afar -= 1;
            s
        };
        self.objects.get_mut(object).id = saved_id;
        s
    }

    /// [`Game::minimal_object_name`], plural if there are several.
    /// C: objnam.c:simpleonames()
    pub fn simple_object_names(&mut self, object: ObjectId) -> String {
        let s = self.minimal_object_name(object);
        if self.objects.get(object).quantity != 1 {
            return String::from_utf8_lossy(&make_plural(s.as_bytes())).into_owned();
        }
        s
    }

    /// [`Game::simple_object_names`] with "a", "an" or (for a unique object
    /// known as such) "the".
    /// C: objnam.c:ansimpleoname()
    pub fn a_simple_object_name(&mut self, object: ObjectId) -> String {
        let s = self.simple_object_names(object);
        let mut object_type = self.objects.get(object).kind;
        if object_type == FAKE_AMULET_OF_YENDOR {
            object_type = AMULET_OF_YENDOR;
        }
        let object_class = &self.object_types.types[object_type as usize];
        if object_class.unique && object_class.name.is_some_and(|n| n == s) {
            self.the(&s)
        } else if self.objects.get(object).quantity == 1 {
            an(&s)
        } else {
            s
        }
    }

    /// [`Game::simple_object_names`] with "the".
    /// C: objnam.c:thesimpleoname()
    pub fn the_simple_object_name(&mut self, object: ObjectId) -> String {
        let s = self.simple_object_names(object);
        self.the(&s)
    }

    /// The actual name of `object`'s type, discovered or not.
    /// C: objnam.c:actualoname()
    pub fn actual_object_name(&mut self, object: ObjectId) -> String {
        self.instance_flags.override_id = 1;
        let result = self.minimal_object_name(object);
        self.instance_flags.override_id = 0;
        result
    }

    /// An artifact's name without "The", or else [`Game::object_name`].
    /// C: objnam.c:bare_artifactname()
    pub fn bare_artifact_name(&mut self, object: ObjectId) -> String {
        let art = self.objects.get(object).artifact;
        if art != 0 {
            let mut out =
                crate::object::artifact::artifact_name(&self.artifacts.list, i32::from(art))
                    .to_owned();
            if out.starts_with("The ") {
                out.replace_range(0..1, "t");
            }
            out
        } else {
            self.object_name(object)
        }
    }

    /// "your", "the" (or a shopkeeper's or monster's name) and a space,
    /// for `object`; nothing for a named unique monster's corpse.
    /// C: shk.c:shk_your()
    pub fn shopkeeper_your(&mut self, object: ObjectId) -> String {
        let o = self.objects.get(object).clone();
        let check_species = o.kind == CORPSE && (0..i32::from(NUMMONS)).contains(&o.corpse_species);
        if check_species && self.monster_types[o.corpse_species as usize].type_is_proper_name() {
            return String::new();
        }
        let mut buf = if check_species
            && the_unique_monster(&self.monster_types[o.corpse_species as usize])
        {
            "the".to_owned()
        } else {
            match self.object_owner_name(object) {
                Some(owner) => owner,
                // C `the_your[carried(obj)]`
                None if o.location == crate::object::OBJ_INVENT => "your".to_owned(),
                None => "the".to_owned(),
            }
        };
        buf.push(' ');
        buf
    }

    /// Whether `object` is in the hero's inventory.
    /// C macro: obj.h:carried()
    pub(crate) fn carried(&self, object: ObjectId) -> bool {
        self.objects.get(object).location == crate::object::OBJ_INVENT
    }

    /// "your name" for `object` (or "the name"); a carried, identified
    /// artifact keeps its own name.
    /// C: objnam.c:yname()
    pub fn your_object_name(&mut self, object: ObjectId) -> String {
        let s = self.object_name_with_corpse(object);
        let artifact = i16::from(self.objects.get(object).artifact);
        if !self.carried(object)
            || !self.object_is_proper_name(object)
            || artifact >= ART_ORB_OF_DETECTION
        {
            let mut out = self.shopkeeper_your(object);
            let room = crate::interface::message::BUFSZ - 1 - out.len();
            out.push_str(&s[..s.len().min(room)]);
            return out;
        }
        s
    }

    /// [`Game::your_object_name`] capitalized.
    /// C: objnam.c:Yname2()
    /// C: shk.c:Shk_Your()
    pub fn your_object_name_capitalized(&mut self, object: ObjectId) -> String {
        capitalized(self.your_object_name(object))
    }

    /// "your name verbs" for `object`.
    /// C: objnam.c:yobjnam()
    pub fn your_object_with_verb(&mut self, object: ObjectId, verb: Option<&str>) -> String {
        let s = self.object_name_with_verb(object, verb);
        let artifact = i16::from(self.objects.get(object).artifact);
        if !self.carried(object)
            || !self.object_is_proper_name(object)
            || artifact >= ART_ORB_OF_DETECTION
        {
            let mut out = self.shopkeeper_your(object);
            let room = crate::interface::message::BUFSZ - 1 - out.len();
            out.push_str(&s[..s.len().min(room)]);
            return out;
        }
        s
    }

    /// [`Game::your_object_with_verb`] capitalized.
    /// C: objnam.c:Yobjnam2()
    pub fn your_object_with_verb_capitalized(
        &mut self,
        object: ObjectId,
        verb: Option<&str>,
    ) -> String {
        capitalized(self.your_object_with_verb(object, verb))
    }

    /// "your simple name" for `object`.
    /// C: objnam.c:ysimple_name()
    pub fn your_simple_name(&mut self, object: ObjectId) -> String {
        let mut out = self.shopkeeper_your(object);
        let s = self.minimal_object_name(object);
        let room = crate::interface::message::BUFSZ - 1 - out.len();
        out.push_str(&s[..s.len().min(room)]);
        out
    }

    /// [`Game::your_simple_name`] capitalized.
    /// C: objnam.c:Ysimple_name2()
    pub fn your_simple_name_capitalized(&mut self, object: ObjectId) -> String {
        capitalized(self.your_simple_name(object))
    }

    /// [`Game::full_object_name`] capitalized.
    /// C: objnam.c:Doname2()
    pub fn full_object_name_capitalized(&mut self, object: ObjectId) -> String {
        capitalized(self.full_object_name(object))
    }

    /// The name of the type of `object_type` without the hero's name for it or
    /// its description.
    /// C: objnam.c:simple_typename()
    pub fn simple_type_name(&self, object_type: i16) -> String {
        let s = self.type_name(object_type, None);
        match s.find(" (") {
            Some(i) => s[..i].to_owned(),
            None => s,
        }
    }

    /// [`Game::simple_type_name`] as if the type were discovered, for
    /// debugging feedback.
    /// C: objnam.c:safe_typename()
    pub fn safe_type_name(&mut self, object_type: i16) -> String {
        if !(0..NUM_OBJECTS).contains(&object_type)
            || self.object_types.types[object_type as usize].name.is_none()
        {
            return format!("glorkum[{object_type}]");
        }
        let save = self.object_types.types[object_type as usize].name_known;
        self.object_types.types[object_type as usize].name_known = true;
        let result = self.simple_type_name(object_type);
        self.object_types.types[object_type as usize].name_known = save;
        result
    }

    /// The monster type named by corpse, statue or figurine `object`, in its
    /// recorded gender.
    /// C: do_name.c:obj_pmname()
    pub fn object_monster_name(&self, object: ObjectId) -> &'static str {
        const CORPSTAT_GENDER: i8 = 0x03;
        const CORPSTAT_FEMALE: i8 = 0x01;
        const CORPSTAT_MALE: i8 = 0x02;
        const CORPSTAT_RANDOM: i8 = 0x00;
        let o = self.objects.get(object);
        if (o.kind == CORPSE || o.kind == STATUE || o.kind == FIGURINE)
            && (0..i32::from(NUMMONS)).contains(&o.corpse_species)
        {
            let gender_bits = o.special & CORPSTAT_GENDER;
            let gender = if gender_bits == CORPSTAT_MALE {
                MALE
            } else if gender_bits == CORPSTAT_FEMALE {
                FEMALE
            } else {
                NEUTRAL
            };
            let mut species = o.corpse_species;
            if species == i32::from(PM_ALIGNED_CLERIC) && gender_bits == CORPSTAT_RANDOM {
                species = i32::from(PM_CLERIC);
            }
            let names = &self.monster_types[species as usize].names;
            return names[gender as usize]
                .or(names[NEUTRAL as usize])
                .expect("a name");
        }
        panic!("obj_pmname otyp:{},corpsenm:{}", o.kind, o.corpse_species);
    }

    /// What armor `armor` is called simply: "suit", "cloak", "helm" and
    /// so on.
    /// C: objnam.c:armor_simple_name()
    /// C: objnam.c:suit_simple_name()
    /// C: objnam.c:cloak_simple_name()
    /// C: objnam.c:helm_simple_name()
    /// C: objnam.c:gloves_simple_name()
    /// C: objnam.c:boots_simple_name()
    /// C: objnam.c:shield_simple_name()
    /// C: objnam.c:shirt_simple_name()
    pub fn armor_simple_name(&mut self, armor: ObjectId) -> String {
        let o = self.objects.get(armor);
        let object_type = o.kind;
        let description_known = o.description_known;
        let object_class = self.object_types.types[object_type as usize];
        match object_class.subtype {
            ARM_SUIT => {
                if (GRAY_DRAGON_SCALE_MAIL..=YELLOW_DRAGON_SCALE_MAIL).contains(&object_type) {
                    "dragon mail"
                } else if (GRAY_DRAGON_SCALES..=YELLOW_DRAGON_SCALES).contains(&object_type) {
                    "dragon scales"
                } else {
                    let n = object_class.name.unwrap_or("");
                    if n.len() > 5 && n.ends_with(" mail") {
                        "mail"
                    } else if n.len() > 7 && n.ends_with(" jacket") {
                        "jacket"
                    } else {
                        "suit"
                    }
                }
                .to_owned()
            }
            ARM_CLOAK => match object_type {
                ROBE => "robe",
                MUMMY_WRAPPING => "wrapping",
                ALCHEMY_SMOCK if object_class.name_known && description_known => "smock",
                ALCHEMY_SMOCK => "apron",
                _ => "cloak",
            }
            .to_owned(),
            // As C's `helm_simple_name()`, with obj.h:hard_helmet()
            ARM_HELM => (if object_class.material == METAL || object_class.material >= IRON {
                "helm"
            } else {
                "hat"
            })
            .to_owned(),
            ARM_GLOVES => {
                let n = if object_class.name_known {
                    object_class.name
                } else {
                    self.object_types.description(object_type as usize)
                };
                if description_known && n.is_some_and(|n| n.contains("gauntlets")) {
                    "gauntlets"
                } else {
                    "gloves"
                }
                .to_owned()
            }
            ARM_BOOTS => {
                let d = self.object_types.description(object_type as usize);
                if description_known
                    && (d.is_some_and(|d| d.contains("shoes"))
                        || (object_class.name_known
                            && object_class.name.is_some_and(|n| n.contains("shoes"))))
                {
                    "shoes"
                } else {
                    "boots"
                }
                .to_owned()
            }
            ARM_SHIELD => {
                if object_type == SHIELD_OF_REFLECTION {
                    (if description_known {
                        "silver shield"
                    } else {
                        "smooth shield"
                    })
                    .to_owned()
                } else {
                    "shield".to_owned()
                }
            }
            ARM_SHIRT => "shirt".to_owned(),
            _ => {
                let s = self.simple_object_names(armor);
                panic!("unknown armor category ({s} => {})", object_class.subtype);
            }
        }
    }

    /// What a mimic posing as an object is called.
    /// C: objnam.c:mimic_obj_name()
    pub fn mimic_object_name(&self, monster: crate::game::MonsterId) -> String {
        let m = self.monsters.get(monster);
        self.posing_object_name(m.appearance_kind(), m.appearance)
    }

    /// What someone posing as object type `appearance` is called.
    /// C: objnam.c:mimic_obj_name()
    pub(crate) fn posing_object_name(&self, appearance_type: u8, appearance: u32) -> String {
        if appearance_type == crate::monster::creation::APPEARANCE_OBJECT {
            if appearance == GOLD_PIECE as u32 {
                return "gold".to_owned();
            }
            if appearance != STRANGE_OBJECT as u32 {
                return self.simple_type_name(appearance as i16);
            }
        }
        "whatcha-may-callit".to_owned()
    }

    /// Whether `word` starts with a capitalized monster name (real or
    /// hallucinatory) that takes "the".
    /// C: rumors.c:CapitalMon()
    pub fn capitalized_monster_name(&mut self, word: &str) -> bool {
        let w = word.as_bytes();
        if w.is_empty() || w[0] == lower_char(w[0]) {
            return false;
        }
        if self.capitalized_monsters.is_none() {
            self.init_capitalized_monsters();
        }
        self.capitalized_monsters
            .as_ref()
            .expect("initialized")
            .iter()
            .any(|name| {
                let n = name.as_bytes();
                w.len() >= n.len()
                    && w.starts_with(n)
                    && (w.len() == n.len() || w[n.len()] == b' ' || w[n.len()] == b'\'')
            })
    }

    /// The capitalized monster names that take "the": those in `mons[]`
    /// (but personal names) and those in the `bogus_monster_name` file.
    /// C: rumors.c:init_CapMons()
    /// C: rumors.c:unpadline()
    /// C: do_name.c:bogon_is_pname()
    fn init_capitalized_monsters(&mut self) {
        let mut names = Vec::new();
        for (i, monster_type) in self.monster_types.iter().enumerate().skip(LOW_PM as usize) {
            if i >= NUMMONS as usize {
                break;
            }
            if monster_type.generation_flags & G_UNIQ != 0 && !the_unique_monster(monster_type) {
                continue;
            }
            for name in monster_type.names.iter().flatten() {
                let b = name.as_bytes();
                if b[0] != lower_char(b[0]) {
                    names.push((*name).to_owned());
                }
            }
        }
        let file = self.data_file("bogusmon");
        let mut lines = file.split(|&c| c == b'\n');
        lines.next(); // "don't edit" comment
        for line in lines {
            let mut x = crate::rumors::xor_crypt(line);
            while x.last() == Some(&b'_') {
                x.pop();
            }
            let (code, start) = match x.first() {
                Some(&c) if b"-_+|=".contains(&c) => (c, &x[1..]),
                _ => (0, &x[..]),
            };
            let is_proper_name = code != 0 && b"-+=".contains(&code);
            if let Some(&c0) = start.first()
                && c0 != lower_char(c0)
                && !is_proper_name
            {
                names.push(String::from_utf8_lossy(start).into_owned());
            }
        }
        self.capitalized_monsters = Some(names);
    }
}

/// `corpse_name()` and `object_name_with_flags()` options.
/// C: CXN_*
pub const CXN_NORMAL: u32 = 0;
pub const CXN_SINGULAR: u32 = 1;
pub const CXN_NO_PFX: u32 = 2;
pub const CXN_PFX_THE: u32 = 4;
pub const CXN_ARTICLE: u32 = 8;
pub const CXN_NOCORPSE: u32 = 16;

/// Whether monster type `monster_type` is unique and takes "the" ("the Oracle").
/// C: objnam.c:the_unique_pm()
pub fn the_unique_monster(monster_type: &crate::tables::MonsterType) -> bool {
    if monster_type.type_is_proper_name() {
        return false;
    }
    let index = monster_type.species_index_of();
    let mut is_unique = monster_type.generation_flags & G_UNIQ != 0;
    if index == PM_HIGH_CLERIC || index == PM_LONG_WORM_TAIL {
        is_unique = false;
    }
    if index == PM_WIZARD_OF_YENDOR {
        is_unique = true;
    }
    is_unique
}

impl Game {
    /// The hero's name for body part `part` (C `HAND` and the like) in the
    /// hero's form.
    /// C: polyself.c:body_part()
    pub fn body_part(&self, part: usize) -> &'static str {
        body_part_of(
            &self.monster_types[self.hero.current_species as usize],
            part,
        )
    }

    /// The name of monster `monster`'s body part `part`.
    /// C: polyself.c:mbodypart()
    pub fn monster_body_part(&self, monster: crate::game::MonsterId, part: usize) -> &'static str {
        body_part_of(&self.monster_type_of(monster), part)
    }

    /// The hero is right-handed.
    /// C macro: you.h:URIGHTY
    pub fn hero_right_handed(&self) -> bool {
        self.hero.handedness == crate::hero::new_hero::RIGHT_HANDED
    }

    /// The hero's fingers are slippery.
    /// C macro: youprop.h:Glib
    pub fn glib(&self) -> bool {
        self.hero.properties[GLIB].intrinsic != 0
    }
}

/// Flags of `full_object_name()`.
/// C: DONAME_WITH_PRICE, DONAME_VAGUE_QUAN, DONAME_FOR_MENU
const DONAME_WITH_PRICE: u32 = 1;
const DONAME_VAGUE_QUAN: u32 = 2;

/// The hero recognizes this monster's eggs.
/// C: MV_KNOWS_EGG
pub const MV_KNOWS_EGG: u8 = 0x08;

/// C: HAND
pub const ARM: usize = 0;
pub const EYE: usize = 1;
pub const FACE: usize = 2;
pub const HANDED: usize = 7;
pub const HAIR: usize = 14;
pub const FINGER: usize = 3;
pub const FINGERTIP: usize = 4;
pub const HEAD: usize = 8;
pub const LEG: usize = 9;
pub const FOOT: usize = 5;
pub const HAND: usize = 6;
pub const LIGHT_HEADED: usize = 10;
pub const NECK: usize = 11;
pub const SPINE: usize = 12;
pub const BLOOD: usize = 15;
pub const LUNG: usize = 16;
/// C: TOE
pub const TOE: usize = 13;
pub const NOSE: usize = 17;
pub const STOMACH: usize = 18;

/// The name of body part `part` of a monster of type `t`.
/// C: polyself.c:mbodypart()
fn body_part_of(t: &crate::tables::MonsterType, part: usize) -> &'static str {
    const HUMANOID: [&str; 19] = [
        "arm",
        "eye",
        "face",
        "finger",
        "fingertip",
        "foot",
        "hand",
        "handed",
        "head",
        "leg",
        "light headed",
        "neck",
        "spine",
        "toe",
        "hair",
        "blood",
        "lung",
        "nose",
        "stomach",
    ];
    const JELLY: [&str; 19] = [
        "pseudopod",
        "dark spot",
        "front",
        "pseudopod extension",
        "pseudopod extremity",
        "pseudopod root",
        "grasp",
        "grasped",
        "cerebral area",
        "lower pseudopod",
        "viscous",
        "middle",
        "surface",
        "pseudopod extremity",
        "ripples",
        "juices",
        "surface",
        "sensor",
        "stomach",
    ];
    const ANIMAL: [&str; 19] = [
        "forelimb",
        "eye",
        "face",
        "foreclaw",
        "claw tip",
        "rear claw",
        "foreclaw",
        "clawed",
        "head",
        "rear limb",
        "light headed",
        "neck",
        "spine",
        "rear claw tip",
        "fur",
        "blood",
        "lung",
        "nose",
        "stomach",
    ];
    const BIRD: [&str; 19] = [
        "wing",
        "eye",
        "face",
        "wing",
        "wing tip",
        "foot",
        "wing",
        "winged",
        "head",
        "leg",
        "light headed",
        "neck",
        "spine",
        "toe",
        "feathers",
        "blood",
        "lung",
        "bill",
        "stomach",
    ];
    const HORSE: [&str; 19] = [
        "foreleg",
        "eye",
        "face",
        "forehoof",
        "hoof tip",
        "rear hoof",
        "forehoof",
        "hooved",
        "head",
        "rear leg",
        "light headed",
        "neck",
        "backbone",
        "rear hoof tip",
        "mane",
        "blood",
        "lung",
        "nose",
        "stomach",
    ];
    const SPHERE: [&str; 19] = [
        "appendage",
        "optic nerve",
        "body",
        "tentacle",
        "tentacle tip",
        "lower appendage",
        "tentacle",
        "tentacled",
        "body",
        "lower tentacle",
        "rotational",
        "equator",
        "body",
        "lower tentacle tip",
        "cilia",
        "life force",
        "retina",
        "olfactory nerve",
        "interior",
    ];
    const FUNGUS: [&str; 19] = [
        "mycelium",
        "visual area",
        "front",
        "hypha",
        "hypha",
        "root",
        "strand",
        "stranded",
        "cap area",
        "rhizome",
        "sporulated",
        "stalk",
        "root",
        "rhizome tip",
        "spores",
        "juices",
        "gill",
        "gill",
        "interior",
    ];
    const VORTEX: [&str; 19] = [
        "region",
        "eye",
        "front",
        "minor current",
        "minor current",
        "lower current",
        "swirl",
        "swirled",
        "central core",
        "lower current",
        "addled",
        "center",
        "currents",
        "edge",
        "currents",
        "life force",
        "center",
        "leading edge",
        "interior",
    ];
    const SNAKE: [&str; 19] = [
        "vestigial limb",
        "eye",
        "face",
        "large scale",
        "large scale tip",
        "rear region",
        "scale gap",
        "scale gapped",
        "head",
        "rear region",
        "light headed",
        "neck",
        "length",
        "rear scale",
        "scales",
        "blood",
        "lung",
        "forked tongue",
        "stomach",
    ];
    const WORM: [&str; 19] = [
        "anterior segment",
        "light sensitive cell",
        "clitellum",
        "setae",
        "setae",
        "posterior segment",
        "segment",
        "segmented",
        "anterior segment",
        "posterior",
        "over stretched",
        "clitellum",
        "length",
        "posterior setae",
        "setae",
        "blood",
        "skin",
        "prostomium",
        "stomach",
    ];
    const SPIDER: [&str; 19] = [
        "pedipalp",
        "eye",
        "face",
        "pedipalp",
        "tarsus",
        "claw",
        "pedipalp",
        "palped",
        "cephalothorax",
        "leg",
        "spun out",
        "cephalothorax",
        "abdomen",
        "claw",
        "hair",
        "hemolymph",
        "book lung",
        "labrum",
        "digestive tract",
    ];
    const FISH: [&str; 19] = [
        "fin",
        "eye",
        "premaxillary",
        "pelvic axillary",
        "pelvic fin",
        "anal fin",
        "pectoral fin",
        "finned",
        "head",
        "peduncle",
        "played out",
        "gills",
        "dorsal fin",
        "caudal fin",
        "scales",
        "blood",
        "gill",
        "nostril",
        "stomach",
    ];
    /// Humanoids with claw attacks whose hands are no claws.
    const NOT_CLAWS: [i8; 10] = [
        S_HUMAN,
        S_MUMMY,
        S_ZOMBIE,
        S_ANGEL,
        S_NYMPH,
        S_LEPRECHAUN,
        S_QUANTMECH,
        S_VAMPIRE,
        S_ORC,
        S_GIANT,
    ];
    const FINGER: usize = 3;
    const FINGERTIP: usize = 4;
    const TOE: usize = 13;
    const NOSE: usize = 17;
    let species = t.index as i16;
    // Paw-ed monsters.
    if matches!(t.symbol, S_DOG | S_FELINE | S_RODENT) || species == PM_OWLBEAR {
        match part {
            HAND => return "paw",
            HANDED => return "pawed",
            FOOT => return "rear paw",
            ARM | LEG => return HORSE[part], // "foreleg", "rear leg"
            _ => {}                          // For other parts, use animal_parts[] below.
        }
    } else if t.symbol == S_YETI {
        // Excl. owlbear due to 'if' above.
        return HUMANOID[part];
    }
    if matches!(part, HAND | HANDED)
        && t.humanoid()
        && t.has_attack_type(AT_CLAW)
        && !NOT_CLAWS.contains(&t.symbol)
        && species != PM_STONE_GOLEM
        && species != PM_AMOROUS_DEMON
    {
        return if part == HAND { "claw" } else { "clawed" };
    }
    let arm_like = matches!(part, ARM | FINGER | FINGERTIP | HAND);
    match species {
        PM_MUMAK | PM_MASTODON if part == NOSE => return "trunk",
        PM_SHARK if part == HAIR => return "skin", // Sharks don't have scales.
        PM_JELLYFISH | PM_KRAKEN if matches!(part, ARM | FINGER | HAND | FOOT | TOE) => {
            return "tentacle";
        }
        PM_FLOATING_EYE if part == EYE => return "cornea",
        _ => {}
    }
    if t.humanoid() && (arm_like || part == HANDED) {
        return HUMANOID[part];
    }
    let parts = if t.symbol == S_COCKATRICE {
        if part == HAIR { &SNAKE } else { &BIRD }
    } else if species == PM_RAVEN {
        &BIRD
    } else if matches!(t.symbol, S_CENTAUR | S_UNICORN)
        || species == PM_KI_RIN
        || (species == PM_ROTHE && part != HAIR)
    {
        &HORSE
    } else if t.symbol == S_LIGHT {
        return if part == HANDED {
            "rayed"
        } else if arm_like {
            "ray"
        } else {
            "beam"
        };
    } else if species == PM_STALKER && part == HEAD {
        return "head";
    } else if t.symbol == S_EEL && species != PM_JELLYFISH {
        &FISH
    } else if t.symbol == S_WORM {
        &WORM
    } else if t.symbol == S_SPIDER {
        &SPIDER
    } else if t.slithy() || (t.symbol == S_DRAGON && part == HAIR) {
        &SNAKE
    } else if t.symbol == S_EYE {
        &SPHERE
    } else if matches!(t.symbol, S_JELLY | S_PUDDING | S_BLOB) || species == PM_JELLYFISH {
        &JELLY
    } else if matches!(t.symbol, S_VORTEX | S_ELEMENTAL) {
        &VORTEX
    } else if t.symbol == S_FUNGUS {
        &FUNGUS
    } else if t.humanoid() {
        &HUMANOID
    } else {
        &ANIMAL
    };
    parts[part]
}

#[cfg(test)]
mod body_part_tests {
    use super::*;
    use crate::tables::MONSTERS;

    #[test]
    fn parts_match_c() {
        let part = |species: i16, part| body_part_of(&MONSTERS[species as usize], part);
        assert_eq!(part(PM_HUMAN, HAND), "hand");
        assert_eq!(part(PM_LITTLE_DOG, HAND), "paw");
        assert_eq!(part(PM_LITTLE_DOG, LEG), "rear leg");
        assert_eq!(part(PM_PONY, FOOT), "rear hoof");
        assert_eq!(part(PM_FLOATING_EYE, EYE), "cornea");
        assert_eq!(part(PM_COCKATRICE, HAIR), "scales");
    }
}
