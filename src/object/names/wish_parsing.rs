// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from objnam.c and hacklib.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// NetHack may be freely redistributed.  See license for details.

//! Reading the name of an object: what the hero wishes for, or names when
//! asked for an object type.
//! C: objnam.c
//! C: hacklib.c

use super::grammar::{make_plural, make_singular};
use super::{BUFSZ, JAPANESE_ITEMS};
use crate::game::Catalog;
use crate::game::Options;
use crate::game::STATUS_NO_CORPSE;
use crate::game::{Game, ObjectId};
use crate::monster::body_parts::HAND;
use nethack_data::rng::GameRng;
use nethack_data::support::util::{
    compare_ignore_case, compare_ignore_case_n, digit, find_substring_ignore_case, fuzzy_match,
};
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SkillKind;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;
use nethack_data::tables::monster_type::{FEMALE, MALE, NEUTRAL};

/// Whether `u_str`, from the player, names `o_str`, from `objects[]`:
/// ignoring case, spaces and hyphens, with some variant spellings and,
/// with `retry_inverted`, "foo of bar" against "bar foo".
/// C: objnam.c:wishymatch()
fn wish_match(u_str: &[u8], o_str: &[u8], retry_inverted: bool) -> bool {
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
        let buf = nethack_data::support::util::substitute_ignore_case(u_str, b"helmet", b"helm");
        return wish_match(&buf, o_str, true);
    } else if find_substring_ignore_case(o_str, b"gauntlets").is_some()
        && find_substring_ignore_case(u_str, b"gloves").is_some()
    {
        let buf =
            nethack_data::support::util::substitute_ignore_case(u_str, b"gloves", b"gauntlets");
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
const O_RANGES: [(&[u8], i8, ObjectTypeId, ObjectTypeId); 19] = [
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
const SPELLINGS: [(&[u8], ObjectTypeId); 52] = [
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
    (b"amulet of flight", AMULET_OF_FLYING),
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
    (b"scroll of identification", SCR_IDENTIFY),
    (b"spellbook of identification", SPE_IDENTIFY),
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
    (b"ring of constitution", RIN_GAIN_CONSTITUTION),
    (b"ring of strength", RIN_GAIN_STRENGTH),
    (b"ring of damage", RIN_INCREASE_DAMAGE),
    (b"box", LARGE_BOX),
    (b"luck stone", LUCKSTONE),
    (b"load stone", LOADSTONE),
    (b"touch stone", TOUCHSTONE),
    (b"flintstone", FLINT),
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
    /// C: &pseudoobj[pseudo_failedwish]
    Denied,
    /// A wizard-mode wish for a trap or terrain, made or not.
    /// C: &pseudoobj[pseudo_terrain], &pseudoobj[pseudo_failedterrain]
    Terrain,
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
    kind: ObjectTypeId,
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
    /// A corpse that will rise as a zombie.
    /// C: zombify
    zombify: bool,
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
    species: Species,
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
            .expect("every string is written with its NUL (write_string_at())");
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
pub(in crate::object) fn starts_with_ignore_case(s: &[u8], word: &[u8]) -> bool {
    compare_ignore_case_n(s, word, word.len() as i32) == 0
}

impl Game {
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
            kind: ObjectTypeId(0),
            very: 0,
            recharged: 0,
            blessed: false,
            uncursed: false,
            cursed: false,
            poisoned: false,
            greased: false,
            zombify: false,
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
            fruit_id: self.context.action.current_fruit,
            artifact_name: None,
        };
        let mut next = match text {
            None => Next::Any,
            Some(text) => {
                let text = nethack_data::support::util::collapse_spaces(text);
                let text = &text[..text.len().min(BUFSZ - 1)];
                if [&b"nothing"[..], b"nil", b"none"]
                    .iter()
                    .any(|w| compare_ignore_case(text, w) == 0)
                {
                    return Ok(Wish::NoWish);
                }
                d.write_string_at(BP_BUF, text);
                d.write_string_at(FRUITBUF, text);
                if self
                    .options
                    .read_object_name_preparse(&mut self.rng, &mut d)
                {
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
                Next::Fallthrough | Next::Retry => match self
                    .catalog
                    .read_object_name_postparse2(&mut self.rng, &mut d)
                {
                    Next::Fallthrough => Next::Srch,
                    other => other,
                },
                Next::Srch => match self
                    .catalog
                    .read_object_name_postparse3(&mut self.rng, &mut d)?
                {
                    Next::Fallthrough => Next::Wiztrap,
                    other => other,
                },
                Next::Wiztrap => {
                    if self.options.wizard_mode && d.class == 0 {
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
                            return Ok(Wish::Terrain);
                        }
                    }
                    if d.class == 0 && d.kind == ObjectTypeId(0) {
                        let base = d.s(d.cursor);
                        let skill = if starts_with_ignore_case(base, b"polearm") {
                            Some(P_POLEARMS)
                        } else if starts_with_ignore_case(base, b"hammer") {
                            Some(P_HAMMER)
                        } else {
                            None
                        };
                        if let Some(skill) = skill {
                            d.kind = self.catalog.random_weapon_of_skill(&mut self.rng, skill);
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

    /// C: objnam.c:readobjnam_postparse1()
    fn read_object_name_postparse1(
        &mut self,
        d: &mut ObjectNameParse,
    ) -> Result<Next, &'static str> {
        // Each step settles where parsing goes next, or falls through to the
        // next step.
        match self.read_object_name_phrases(d)? {
            Next::Fallthrough => {}
            next => return Ok(next),
        }
        match self.read_amulet_of_yendor(d)? {
            Next::Fallthrough => {}
            next => return Ok(next),
        }
        Self::skip_pair_or_set_of(d);
        match self.read_glob(d)? {
            Next::Fallthrough => {}
            next => return Ok(next),
        }
        match self.read_monster_type(d)? {
            Next::Fallthrough => {}
            next => return Ok(next),
        }
        match self.read_singular_and_spelling(d)? {
            Next::Fallthrough => {}
            next => return Ok(next),
        }
        match self.read_specific_names(d)? {
            Next::Fallthrough => {}
            next => return Ok(next),
        }
        match self.read_object_class(d)? {
            Next::Fallthrough => {}
            next => return Ok(next),
        }
        self.read_wizard_mode_trap(d)
    }

    /// Cuts off " named ", " called " and " labeled " phrases and " of
    /// spinach", noting what they say.
    /// C: objnam.c:readobjnam_postparse1()
    fn read_object_name_phrases(&mut self, d: &mut ObjectNameParse) -> Result<Next, &'static str> {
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
        Ok(Next::Fallthrough)
    }

    /// The Amulet of Yendor, real or ("cheap", "plastic", "imitation") fake.
    /// C: objnam.c:readobjnam_postparse1()
    fn read_amulet_of_yendor(&mut self, d: &mut ObjectNameParse) -> Result<Next, &'static str> {
        let yendor = self
            .catalog
            .object_types
            .description(AMULET_OF_YENDOR.index())
            .expect("the Amulet of Yendor's description is a description that exists");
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
        Ok(Next::Fallthrough)
    }

    /// Skips "pair of", "pairs of", "set of" and "sets of".
    /// C: objnam.c:readobjnam_postparse1()
    fn skip_pair_or_set_of(d: &mut ObjectNameParse) {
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
    }

    /// Pudding globs, which must not be read as corpses.
    /// C: objnam.c:readobjnam_postparse1()
    fn read_glob(&mut self, d: &mut ObjectNameParse) -> Result<Next, &'static str> {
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
                    let of = d
                        .find_ignore_case(p, b" of ")
                        .expect("the text at p starts with \"glob of \" or \"globs of \"");
                    d.s(of + 4).to_vec()
                }
            };
            d.species = crate::monster::monster_type::name_to_monster(
                &String::from_utf8_lossy(&monster),
                None,
            );
            if d.species == NON_PM {
                d.species = Species(self.rng.range(
                    i32::from(PM_BLACK_PUDDING.0 - PM_GRAY_OOZE.0),
                    i32::from(PM_GRAY_OOZE.0),
                ) as i16);
            }
            if d.count < 2 && d.find_ignore_case(d.cursor, b"globs").is_some() {
                d.count = 2;
            }
            let name = self.catalog.monster_types[d.species.index()].names[NEUTRAL as usize]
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
        Ok(Next::Fallthrough)
    }

    /// The monster type the name mentions, with or without "of".
    /// C: objnam.c:readobjnam_postparse1()
    fn read_monster_type(&mut self, d: &mut ObjectNameParse) -> Result<Next, &'static str> {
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
                    let (variety, length) = crate::action::eat::tins::tin_variety_named(&text);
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
        Ok(Next::Fallthrough)
    }

    /// Makes the name singular and reads alternate spellings.
    /// C: objnam.c:readobjnam_postparse1()
    fn read_singular_and_spelling(
        &mut self,
        d: &mut ObjectNameParse,
    ) -> Result<Next, &'static str> {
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
        Ok(Next::Fallthrough)
    }

    /// Names that settle the type at once: dragon scales, holy water,
    /// paperbacks, blank paper, oranges and gold.
    /// C: objnam.c:readobjnam_postparse1()
    fn read_specific_names(&mut self, d: &mut ObjectNameParse) -> Result<Next, &'static str> {
        // Dragon scales; assumes the order of dragons.
        if compare_ignore_case(d.s(d.cursor), b"scales") == 0
            && (PM_GRAY_DRAGON..=PM_YELLOW_DRAGON).contains(&d.species)
        {
            d.kind = ObjectTypeId(GRAY_DRAGON_SCALES.0 + d.species.0 - PM_GRAY_DRAGON.0);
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
            if d.count > 5000 && !self.options.wizard_mode {
                d.count = 5000;
            } else if d.count < 1 {
                d.count = 1;
            }
            let object = self.make_object(GOLD_PIECE, false, false);
            self.objects.get_mut(object).quantity = i64::from(d.count);
            self.objects.get_mut(object).weight = self.objects.weight(&self.catalog, object) as u32;
            return Ok(Next::Return(Wish::Object(object)));
        }
        Ok(Next::Fallthrough)
    }

    /// An object class, as its symbol or its name.
    /// C: objnam.c:readobjnam_postparse1()
    fn read_object_class(&mut self, d: &mut ObjectNameParse) -> Result<Next, &'static str> {
        let base = d.s(d.cursor);
        // A single-character class ("/" for wand, &c).
        if base.len() == 1 {
            let i = crate::lua::obj::object_class_from_char(base[0] as i8);
            if i < MAXOCLASSES && i > ILLOBJ_CLASS && (i != VENOM_CLASS || self.options.wizard_mode)
            {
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
                let p = d
                    .scan
                    .expect("read_specific_names(), which runs before, sets it");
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
                        let amulet_text = nethack_data::support::util::copy_n_chars(
                            base,
                            l.min(BUFSZ as isize - 1) as i32,
                        );
                        let k = self.catalog.random_type_by_name_or_description(
                            &mut self.rng,
                            &amulet_text,
                            AMULET_CLASS,
                            0,
                        );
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
        Ok(Next::Fallthrough)
    }

    /// In wizard mode, a bear trap or land mine as a trap rather than an
    /// object.
    /// C: objnam.c:readobjnam_postparse1()
    fn read_wizard_mode_trap(&mut self, d: &mut ObjectNameParse) -> Result<Next, &'static str> {
        if self.options.wizard_mode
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

    /// Makes `object`, of type `kind`, one of `species` as far as a wish can.
    /// C: objnam.c:readobjnam()
    fn set_wished_species(
        &mut self,
        object: ObjectId,
        kind: ObjectTypeId,
        species: Species,
        zombify: bool,
    ) {
        let mut species = if species == PM_LONG_WORM_TAIL {
            PM_LONG_WORM
        } else {
            species
        };
        let no_corpse = |g: &Self, species: Species| {
            g.catalog.monster_vitals[species.index()]
                .flags
                .intersects(STATUS_NO_CORPSE)
        };
        // Werecreatures in beast form are all flagged no-corpse so for corpses
        // and tins, switch to their corresponding human form.
        if kind != FIGURINE
            && self.catalog.monster_types[species.index()].is_were()
            && no_corpse(self, species)
        {
            let human = crate::monster::lycanthropy::other_were_form(species);
            if human != NON_PM {
                species = human;
            }
        }
        let t = self.catalog.monster_types[species.index()];
        let common = !t.generation_flags.intersects(G_UNIQ) || self.options.wizard_mode;
        match kind {
            TIN => {
                if self.catalog.dead_species(i32::from(species.0), false) {
                    self.objects.get_mut(object).corpse_species = i32::from(NON_PM.0); // Empty.
                } else if common && !no_corpse(self, species) && t.corpse_nutrition != 0 {
                    self.objects.get_mut(object).corpse_species = i32::from(species.0);
                }
            }
            CORPSE => {
                if common && !no_corpse(self, species) {
                    if t.sound == MS_GUARDIAN {
                        species = crate::monster::monster_type::genus(species, true);
                    }
                    self.set_corpse_species(object, i32::from(species.0));
                }
                let monster_type = &self.catalog.monster_types[species.index()];
                if zombify
                    && crate::object::creation::zombie_form(monster_type) != i32::from(NON_PM.0)
                {
                    let when = self.rng.range(5, 10);
                    let arg = crate::timer::TimerArg::Object(object);
                    self.start_timer(
                        i64::from(when),
                        crate::timer::TIMER_OBJECT,
                        crate::timer::ZOMBIFY_MON,
                        arg,
                    );
                }
            }
            EGG => {
                // This also sets hatch timer if appropriate.
                let species = self
                    .catalog
                    .can_be_hatched(&mut self.rng, i32::from(species.0));
                self.set_corpse_species(object, species);
            }
            FIGURINE => {
                if !t.generation_flags.intersects(G_UNIQ)
                    && (!t.is_human() || t.is_were())
                    && species != PM_MAIL_DAEMON
                {
                    self.objects.get_mut(object).corpse_species = i32::from(species.0);
                }
            }
            STATUE => {
                self.objects.get_mut(object).corpse_species = i32::from(species.0);
                if self.objects.get(object).contents.is_some() && t.is_very_small() {
                    self.delete_contents(object); // No spellbook.
                }
            }
            SCALE_MAIL if (PM_GRAY_DRAGON..=PM_YELLOW_DRAGON).contains(&species) => {
                // Dragon mail: depends on the order of objects & dragons.
                self.objects.get_mut(object).kind =
                    ObjectTypeId(GRAY_DRAGON_SCALE_MAIL.0 + species.0 - PM_GRAY_DRAGON.0);
            }
            _ => {}
        }
    }

    /// Makes and adjusts the object `d` names (C's `any` and `typfnd`).
    fn read_object_name_type_found(
        &mut self,
        d: &mut ObjectNameParse,
    ) -> Result<Wish, &'static str> {
        if d.kind != ObjectTypeId(0) {
            d.class = self.catalog.object_types.types[d.kind.index()].class;
        }
        if d.kind != ObjectTypeId(0) && !self.options.wizard_mode {
            match d.kind {
                AMULET_OF_YENDOR => d.kind = FAKE_AMULET_OF_YENDOR,
                CANDELABRUM_OF_INVOCATION => {
                    d.kind =
                        self.catalog
                            .random_type_in_range(&mut self.rng, TALLOW_CANDLE, WAX_CANDLE)
                }
                BELL_OF_OPENING => d.kind = BELL,
                SPE_BOOK_OF_THE_DEAD => d.kind = SPE_BLANK_PAPER,
                MAGIC_LAMP => d.kind = OIL_LAMP,
                _ if self.catalog.object_types.types[d.kind.index()].no_wish => {
                    return Ok(Wish::Nothing);
                }
                _ => {}
            }
        }
        if d.kind == CORPSE
            && d.species >= LOW_PM
            && self.catalog.monster_types[d.species.index()].symbol == S_PUDDING
        {
            d.kind = ObjectTypeId(GLOB_OF_GRAY_OOZE.0 + (d.species.0 - PM_GRAY_OOZE.0));
            d.species = NON_PM;
        }
        let object = if d.kind != ObjectTypeId(0) {
            self.make_object(d.kind, true, false)
        } else {
            self.make_random_object(d.class, false)
        };
        let o = self.objects.get(object);
        (d.kind, d.class) = (o.kind, o.class);
        self.set_wished_quantity(object, d);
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
        let luck = self.luck();
        self.adjust_wished_enchantment(object, d, luck);
        self.set_wished_special(object, d);
        if d.species >= LOW_PM {
            self.set_wished_species(object, d.kind, d.species, d.zombify);
        }
        self.apply_wished_curse_and_erosion(object, d, luck);
        self.apply_wished_details(object, d, luck);
        let object = self.name_wished_object(object, d);
        if self.objects.is_permanently_poisoned(object) {
            self.objects.get_mut(object).trapped = true;
        }
        if self.deny_wished_artifact(object) {
            return Ok(Wish::Denied);
        }
        if d.half_eaten && self.objects.get(object).class == FOOD_CLASS {
            // Skip "partly eaten" for food that couldn't take more than one
            // bite.
            let nutrition = self.objects.object_nutrition(&self.catalog, object);
            if nutrition > 1 {
                self.objects.get_mut(object).nutrition_left = nutrition;
                self.consume_eaten_nutrition(object, 1);
            }
        }
        let object_weight = self.objects.weight(&self.catalog, object) as u32;
        let o = self.objects.get_mut(object);
        o.weight = object_weight;
        if d.very != 0 && o.kind == HEAVY_IRON_BALL {
            o.weight += WT_IRON_BALL_INCR;
        }
        Ok(Wish::Object(object))
    }

    /// Sets how many of the wished-for object there are, or a glob's weight.
    /// C: objnam.c:readobjnam()
    fn set_wished_quantity(&mut self, object: ObjectId, d: &mut ObjectNameParse) {
        let o = self.objects.get(object);
        let class = &self.catalog.object_types.types[d.kind.index()];
        if o.globby {
            // Asking for two globs or for two small globs produces one small
            // glob weighing 40 instead of normal 20.
            self.objects.get_mut(object).quantity = 1;
            let mut weight = self.objects.weight(&self.catalog, object) as u32;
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
                && (-P_BOOMERANG.0..=-P_DART.0).contains(&skill);
            let is_ammo = (o.class == WEAPON_CLASS || o.class == GEM_CLASS)
                && (-P_CROSSBOW.0..=-P_BOW.0).contains(&skill);
            if class.merge
                && (self.options.wizard_mode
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
    }

    /// Limits the enchantment or charges wished for to what the wish grants.
    /// C: objnam.c:readobjnam()
    fn adjust_wished_enchantment(&mut self, object: ObjectId, d: &mut ObjectNameParse, luck: i32) {
        let o = self.objects.get(object);
        let class = &self.catalog.object_types.types[d.kind.index()];
        if d.enchantment_sign == 0 {
            d.enchantment = i32::from(o.special);
        } else if self.options.wizard_mode {
        } else if d.class == ARMOR_CLASS
            || d.class == WEAPON_CLASS
            || (o.class == TOOL_CLASS && class.subtype != P_NONE.0)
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
    }

    /// Sets the object's special value by its kind: tin contents, wetness,
    /// fruit, gender, charges or enchantment.
    /// C: objnam.c:readobjnam()
    fn set_wished_special(&mut self, object: ObjectId, d: &ObjectNameParse) {
        match d.kind {
            TIN => {
                let o = self.objects.get_mut(object);
                o.special = 0;
                if d.contents == TIN_EMPTY {
                    o.corpse_species = i32::from(NON_PM.0);
                } else if d.contents == TIN_SPINACH {
                    o.corpse_species = i32::from(NON_PM.0);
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
                    let t = self.catalog.monster_types[d.species.index()];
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
            WAN_WISHING if !self.options.wizard_mode => {
                self.objects.get_mut(object).special = if self.rng.below(10) != 0 { -1 } else { 0 };
            }
            _ => self.objects.get_mut(object).special = d.enchantment as i8,
        }
    }

    /// Makes the object cursed, uncursed or blessed, and eroded or proofed,
    /// as wished.
    /// C: objnam.c:readobjnam()
    fn apply_wished_curse_and_erosion(&mut self, object: ObjectId, d: &ObjectNameParse, luck: i32) {
        if d.cursed {
            self.curse(object);
        } else if d.uncursed {
            let o = self.objects.get_mut(object);
            o.blessed = false;
            o.cursed = luck < 0 && !self.options.wizard_mode;
        } else if d.blessed {
            let wizard = self.options.wizard_mode;
            let o = self.objects.get_mut(object);
            o.blessed = luck >= 0 || wizard;
            o.cursed = luck < 0 && !wizard;
        } else if d.enchantment_sign < 0 {
            self.curse(object);
        }
        if self.objects.erosion_matters(&self.catalog, object) {
            let flammable_or_so = self.objects.is_flammable(&self.catalog, object)
                || self.objects.is_rust_prone(&self.catalog, object)
                || self.objects.is_crackable(&self.catalog, object);
            let corrodeable_or_so = self.objects.is_corrodeable(&self.catalog, object)
                || self.objects.is_rottable(&self.catalog, object);
            let damageable = self.objects.is_damageable(&self.catalog, object)
                || self.objects.get(object).kind == CRYSKNIFE;
            let wizard = self.options.wizard_mode;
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
    }

    /// Applies the rest of what was wished: charges used, poison, traps,
    /// emptiness, locks, grease, dilution and the variety of a tin.
    /// C: objnam.c:readobjnam()
    fn apply_wished_details(&mut self, object: ObjectId, d: &mut ObjectNameParse, luck: i32) {
        if d.class == WAND_CLASS {
            // Prevent wishing abuse.
            if self.objects.get(object).kind == WAN_WISHING && !self.options.wizard_mode {
                d.recharged = 1;
            }
            self.objects.get_mut(object).recharge_count = d.recharged as u8;
        }
        if d.poisoned {
            if self.objects.is_poisonable(&self.catalog, object) {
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
                self.objects.get_mut(object).weight =
                    self.objects.weight(&self.catalog, object) as u32;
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
            && (self.rng.below(4) != 0 || self.options.wizard_mode)
        {
            self.objects
                .set_tin_variety(&self.catalog, &mut self.rng, object, d.tin_variety);
        }
    }

    /// Gives the object the name wished for, which may make it an artifact;
    /// returns the object, which naming may replace.
    /// C: objnam.c:readobjnam()
    fn name_wished_object(&mut self, mut object: ObjectId, d: &ObjectNameParse) -> ObjectId {
        let given = d
            .name
            .map(|name| String::from_utf8_lossy(d.s(name)).into_owned())
            .or(d.artifact_name.map(str::to_owned));
        if let Some(mut name) = given {
            if self.objects.get(object).kind == SPE_NOVEL {
                let index = self.objects.get(object).corpse_species;
                if let Some((index, title)) =
                    self.catalog.find_novel(&mut self.program, &name, index)
                {
                    self.objects.get_mut(object).corpse_species = index;
                    name = title.to_owned();
                }
            }
            // An artifact name might need capitalization fixing.
            let real = crate::object::artifact::find_artifact_by_name(
                &self.catalog.artifacts.list,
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
        object
    }

    /// Takes away a quest artifact or, by chance, another artifact wished
    /// for, still charging the wish; returns whether it did.
    /// C: objnam.c:readobjnam()
    fn deny_wished_artifact(&mut self, object: ObjectId) -> bool {
        // More wishing abuse: don't allow wishing for certain artifacts and
        // make them pay; charge them for the wish anyway!
        let denied = self.objects.is_quest_artifact(&self.hero_extras, object)
            || (self.objects.get(object).artifact != 0 && {
                let count = self.catalog.artifact_count();
                self.rng.below(count) > 1
            });
        if denied && !self.options.wizard_mode {
            let name = self
                .objects
                .get(object)
                .given_name()
                .unwrap_or_default()
                .to_owned();
            self.objects
                .artifact_exists(&mut self.catalog, object, &name, false, 0);
            self.free_object_tree(object);
            let hands = String::from_utf8_lossy(&make_plural(
                self.hero.body_part(&self.catalog, HAND).as_bytes(),
            ))
            .into_owned();
            self.print_message(&format!(
                "For a moment, you feel something in your {hands}, but it disappears!"
            ));
            self.hero.conduct.failed_wishes += 1;
            return true;
        }
        false
    }
}

impl Options {
    /// C: objnam.c:readobjnam_preparse()
    fn read_object_name_preparse(&self, rng: &mut GameRng, d: &mut ObjectNameParse) -> bool {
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
                    3 + rng.below(3)
                } else {
                    rng.roll(2)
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
                d.zombify = true;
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
                    let rest = nethack_data::support::util::substitute(&base, word, b"");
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
}

impl Catalog {
    /// The object type named `name` in class `class` (any class if 0),
    /// chosen by probability among the matches; `extra_probability` is added to
    /// each one's chance. `STRANGE_OBJECT` if none: not an `Option`, as
    /// most callers store it where `STRANGE_OBJECT` means unknown.
    /// C: objnam.c:rnd_otyp_by_namedesc()
    pub(crate) fn random_type_by_name_or_description(
        &self,
        rng: &mut GameRng,
        name: &[u8],
        class: i8,
        extra_probability: i32,
    ) -> ObjectTypeId {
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
            let kind = ObjectTypeId(i as i16);
            if wish_match(name, type_name.as_bytes(), true)
                || (kind != BELL_OF_OPENING
                    && !(GLOB_OF_GRAY_OOZE..=GLOB_OF_BLACK_PUDDING).contains(&kind)
                    && partial(type_name))
                || description.is_some_and(|d| wish_match(name, d.as_bytes(), false))
                || description.is_some_and(partial)
                || self.object_types.called_names[i as usize]
                    .as_ref()
                    .is_some_and(|called| wish_match(name, called.as_bytes(), false))
            {
                valid_objects.push(kind);
                max_probability +=
                    i32::from(self.object_types.types[i as usize].probability) + extra_probability;
            }
        }
        if !valid_objects.is_empty() && max_probability != 0 {
            let mut prob = rng.below(max_probability);
            let mut i = 0;
            while i < valid_objects.len() - 1 {
                prob -= i32::from(self.object_types.types[valid_objects[i].index()].probability)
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

    /// C: objnam.c:readobjnam_postparse2()
    fn read_object_name_postparse2(&self, rng: &mut GameRng, d: &mut ObjectNameParse) -> Next {
        // "grey stone" must come before general "stone".
        if let Some(r) = O_RANGES
            .iter()
            .find(|r| compare_ignore_case(d.s(d.cursor), r.0) == 0)
        {
            d.kind = self.random_type_in_range(rng, r.2, r.3);
            return Next::Typfnd;
        }
        let p = d
            .scan
            .expect("postparse1 falls through only after read_specific_names() sets it")
            as isize;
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
                d.kind = ObjectTypeId(
                    FIRST_GLASS_GEM.0
                        + rng.below(i32::from(LAST_GLASS_GEM.0 - FIRST_GLASS_GEM.0 + 1)) as i16,
                );
                if self.object_types.types[d.kind.index()].class == GEM_CLASS {
                    return Next::Typfnd;
                }
                d.kind = ObjectTypeId(0);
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
        &self,
        rng: &mut GameRng,
        d: &mut ObjectNameParse,
    ) -> Result<Next, &'static str> {
        // Real names of gems first.
        if d.class == 0
            && let Some(actual_name) = d.actual_name
        {
            let actual = d.s(actual_name);
            for i in self.object_types.bases[GEM_CLASS as usize]..=i32::from(LAST_REAL_GEM.0) {
                if self.object_types.types[i as usize]
                    .name
                    .is_some_and(|type_name| compare_ignore_case(actual, type_name.as_bytes()) == 0)
                {
                    d.kind = ObjectTypeId(i as i16);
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
        d.kind = self.random_type_by_name_or_description(rng, &name(d, d.actual_name), class, 1);
        if d.kind == STRANGE_OBJECT && d.description != d.actual_name {
            d.kind =
                self.random_type_by_name_or_description(rng, &name(d, d.description), class, 1);
        }
        if d.kind == STRANGE_OBJECT {
            d.kind = self.random_type_by_name_or_description(rng, &name(d, d.called), class, 1);
        }
        if d.kind == STRANGE_OBJECT && Some(d.original_start) != d.actual_name {
            d.kind = self.random_type_by_name_or_description(
                rng,
                &name(d, Some(d.original_start)),
                class,
                1,
            );
        }
        if d.kind != STRANGE_OBJECT {
            return Ok(Next::Typfnd);
        }
        d.kind = ObjectTypeId(0);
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
        if d.class != 0 && d.kind == ObjectTypeId(0) {
            let class = d.class;
            if let Some(&(_, object_type)) = SPELLINGS.iter().find(|(spelled, object_type)| {
                self.object_types.types[object_type.index()].class == class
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
    fn random_weapon_of_skill(&self, rng: &mut GameRng, skill: SkillKind) -> ObjectTypeId {
        let kinds: Vec<ObjectTypeId> = (self.object_types.bases[WEAPON_CLASS as usize] as i16
            ..NUM_OBJECTS)
            .map(ObjectTypeId)
            .take_while(|&k| self.object_types.types[k.index()].class == WEAPON_CLASS)
            .filter(|&k| self.object_types.types[k.index()].subtype == skill.0)
            .collect();
        if kinds.is_empty() {
            return STRANGE_OBJECT;
        }
        kinds[rng.below(kinds.len() as i32) as usize]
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
