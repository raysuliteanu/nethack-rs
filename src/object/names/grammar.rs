// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from objnam.c and hacklib.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// NetHack may be freely redistributed.  See license for details.

//! Singular and plural forms, articles and verb tenses.
//! C: objnam.c
//! C: hacklib.c

use super::differs_at_ignore_case;
use super::wish_parsing::starts_with_ignore_case;
use nethack_data::support::util::{
    compare_ignore_case, compare_ignore_case_n, copy_case, lower_char,
};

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
        if text[0] == nethack_data::support::util::upper_char(text[0]) {
            s[0] = nethack_data::support::util::upper_char(s[0]);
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
            if text[0] == nethack_data::support::util::upper_char(text[0]) {
                s[0] = nethack_data::support::util::upper_char(s[0]);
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
        if len == 1 || !nethack_data::support::util::letter(s[spot as usize]) {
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

/// C: vowels
const VOWELS: &[u8] = b"aeiouAEIOU";

/// The article for `s`: "a ", "an " or none.
/// C: objnam.c:just_an()
pub(super) fn just_an(s: &str) -> &'static str {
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
pub(crate) fn an(s: &str) -> String {
    if s.is_empty() {
        return "an []".to_owned();
    }
    let mut buf = just_an(s).to_owned();
    buf.push_str(s);
    buf.truncate(crate::interface::message::BUFSZ - 1);
    buf
}

/// [`an`] with its first letter capitalized.
/// C: objnam.c:An()
pub(crate) fn an_upper(s: &str) -> String {
    capitalized(an(s))
}

/// `s` with its first letter capitalized.
/// C: hacklib.c:upstart()
pub(crate) fn capitalized(s: String) -> String {
    let mut b = s.into_bytes();
    if let Some(c) = b.first_mut() {
        *c = nethack_data::support::util::upper_char(*c);
    }
    String::from_utf8(b).expect("upper_char() changes only ASCII letters")
}

/// The present tense of `verb` (given in the plural) for subject `subject`,
/// or for a singular subject when there is none.
/// C: objnam.c:vtense()
pub(crate) fn verb_tense(subject: Option<&str>, verb: &str) -> String {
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
    String::from_utf8(buf).expect("only ASCII endings replace ASCII letters")
}

/// "s" unless `n` is 1.
/// C macro: hack.h:plur()
pub(crate) fn plural_suffix(n: i64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

pub(crate) fn plural(s: &str) -> String {
    String::from_utf8_lossy(&make_plural(s.as_bytes())).into_owned()
}

/// `name` in the possessive.
/// C: hacklib.c:s_suffix()
pub(crate) fn possessive(name: &str) -> String {
    String::from_utf8_lossy(&nethack_data::support::util::s_suffix(name.as_bytes())).into_owned()
}
