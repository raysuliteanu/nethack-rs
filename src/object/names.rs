// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from objnam.c, bones.c and options.c. The
// Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985,1993.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Michael Allison, 2008.
// NetHack may be freely redistributed.  See license for details.

//! Object names (`objnam.c`): singular forms and reading a wished-for
//! object's name.
//!
//! C: objnam.c

use crate::flags::Flags;
use crate::game::Catalog;
use grammar::make_singular;
use nethack_data::rng::GameRng;
use nethack_data::support::util::compare_ignore_case;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;
pub(crate) mod formatting;
pub mod grammar;
pub mod wish_parsing;

/// True unless `s[at..]` exists and equals `word`, ignoring case.
/// C macro: objnam.c:BSTRCMPI()
fn differs_at_ignore_case(s: &[u8], at: isize, word: &[u8]) -> bool {
    at < 0 || compare_ignore_case(&s[at as usize..], word) != 0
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

/// C: BUFSZ
const BUFSZ: usize = 256;

/// C: Japanese_items[]
const JAPANESE_ITEMS: [(ObjectTypeId, &[u8]); 13] = [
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

impl Catalog {
    /// The id of fruit name `s`, from a bones file or an orc gang rather
    /// than the player, added if new.
    /// C: options.c:fruitadd()
    pub(crate) fn add_fruit(&mut self, flags: &mut Flags, rng: &mut GameRng, s: &[u8]) -> i32 {
        let mut alternative_name = s[..s.len().min(PL_FSIZ - 1)].to_vec();
        sanitize_name(&mut alternative_name);
        flags.made_fruit = true;
        let highest = match self.fruit_from_name(&alternative_name, false) {
            Ok(i) => return self.fruits[i].id,
            Err(highest) => highest,
        };
        // At most 127 named fruits; then any one will do.
        if highest >= 127 {
            return rng.roll(127);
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
}
