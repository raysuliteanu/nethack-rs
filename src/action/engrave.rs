// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from engrave.c, trap.c, dungeon.c and
// weapon.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! Engravings (`engrave.c`): making, wearing away and reading them, and
//! the `E` command.
//! C: engrave.c

use crate::command::{ECMD_CANCEL, ECMD_FAIL, ECMD_OK, ECMD_TIME};
use crate::dungeon::level::Terrain;
use crate::game::{Game, ObjectId};
use crate::interface::message::BUFSZ;
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::grammar::capitalized;
use crate::tables::ids::*;

/// Engraving types.
/// C: engr_type
pub(crate) const DUST: i8 = 1;
pub(crate) const ENGRAVE: i8 = 2;
pub(crate) const BURN: i8 = 3;
pub(crate) const MARK: i8 = 4;
pub(crate) const ENGR_BLOOD: i8 = 5;
pub(crate) const HEADSTONE: i8 = 6;
const N_ENGRAVE: i8 = 6;

/// An engraving. `Level::engravings` holds C's `head_engr` list, newest
/// first.
/// C: struct engr
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Engraving {
    pub x: i16,
    pub y: i16,
    /// What is there now.
    /// C: engr_txt[actual_text]
    pub actual: String,
    /// What the hero last read.
    /// C: engr_txt[remembered_text]
    pub remembered: String,
    /// The text as engraved.
    /// C: engr_txt[pristine_text]
    pub pristine: String,
    /// The turn the engraving was (will be) finished.
    /// C: engr_time
    pub time: i64,
    pub kind: i8,
    /// An "Elbereth" made with the level, which guards objects.
    /// C: guardobjects
    pub guards_objects: bool,
    /// C: nowipeout
    pub no_wipeout: bool,
    /// C: eread
    pub read: bool,
    /// C: erevealed
    pub revealed: bool,
    /// How many leading spaces of `actual` and `remembered` C has moved
    /// its pointers past, which a checkpoint puts back (UB-023).
    pub actual_skip: usize,
    pub remembered_skip: usize,
}

impl Engraving {
    /// Puts back the leading spaces passed over, as saving a level does.
    ///
    /// Upstream bug UB-023 (docs/upstream-bugs.md): bug-compatible with C,
    /// whose checkpoint resets the text pointers of engravings that stay
    /// in play.
    /// C: engrave.c:save_engravings()
    pub(crate) fn unskip_spaces(&mut self) {
        self.actual
            .insert_str(0, &" ".repeat(std::mem::take(&mut self.actual_skip)));
        self.remembered
            .insert_str(0, &" ".repeat(std::mem::take(&mut self.remembered_skip)));
    }

    /// Passes over the leading spaces again, as reading a level does.
    /// C: engrave.c:rest_engravings()
    pub(crate) fn skip_spaces(&mut self) {
        for (text, skip) in [
            (&mut self.actual, &mut self.actual_skip),
            (&mut self.remembered, &mut self.remembered_skip),
        ] {
            let n = text.len() - text.trim_start_matches(' ').len();
            text.drain(..n);
            *skip += n;
        }
    }
}

/// What a wiped character can turn into.
/// C: rubouts[]
const RUBOUTS: &[(u8, &[u8])] = &[
    (b'A', b"^"),
    (b'B', b"Pb["),
    (b'C', b"("),
    (b'D', b"|)["),
    (b'E', b"|FL[_"),
    (b'F', b"|-"),
    (b'G', b"C("),
    (b'H', b"|-"),
    (b'I', b"|"),
    (b'K', b"|<"),
    (b'L', b"|_"),
    (b'M', b"|"),
    (b'N', b"|\\"),
    (b'O', b"C("),
    (b'P', b"F"),
    (b'Q', b"C("),
    (b'R', b"PF"),
    (b'T', b"|"),
    (b'U', b"J"),
    (b'V', b"/\\"),
    (b'W', b"V/\\"),
    (b'Z', b"/"),
    (b'b', b"|"),
    (b'd', b"c|"),
    (b'e', b"c"),
    (b'g', b"c"),
    (b'h', b"n"),
    (b'j', b"i"),
    (b'k', b"|"),
    (b'l', b"|"),
    (b'm', b"nr"),
    (b'n', b"r"),
    (b'o', b"c"),
    (b'q', b"c"),
    (b'w', b"v"),
    (b'y', b"v"),
    (b':', b"."),
    (b';', b",:"),
    (b',', b"."),
    (b'=', b"-"),
    (b'+', b"-|"),
    (b'*', b"+"),
    (b'@', b"0"),
    (b'0', b"C("),
    (b'1', b"|"),
    (b'6', b"o"),
    (b'7', b"/"),
    (b'8', b"3o"),
];

impl Game {
    /// Whether the hero can reach the floor: not engulfed or held, not
    /// levitating (but on the Planes of Air and Water), able to lean down
    /// from a steed, not hiding on the ceiling, and (with `check_pit`)
    /// not at the edge of a known pit or hole.
    /// C: engrave.c:can_reach_floor()
    /// C: trap.c:uteetering_at_seen_pit()
    /// C: trap.c:uescaped_shaft()
    pub(crate) fn can_reach_floor(&self, check_pit: bool) -> bool {
        use crate::tables::ids::{AT_HUGS, MZ_HUGE, P_BASIC, P_RIDING};
        let you = &self.monster_types[self.hero.current_species as usize];
        let on_planes = self.topology.is_named(self.hero.level, "air")
            || self.topology.is_named(self.hero.level, "water");
        if self.hero.swallowed
            || self.hero.stuck_to.is_some_and(|m| {
                !you.sticks()
                    && self.monster_types[self.monsters.get(m).species as usize]
                        .has_attack_type(AT_HUGS)
            })
            || (self.levitation() && !on_planes)
        {
            return false;
        }
        if self.hero.steed.is_some()
            && self.hero.weapon_skills.0[P_RIDING as usize].skill < i16::from(P_BASIC)
        {
            return false;
        }
        if self.hero.undetected && you.ceiling_hider() {
            return false;
        }
        if self.flying() || you.size >= MZ_HUGE {
            return true;
        }
        if check_pit && let Some(t) = self.trap_at(self.hero.position) {
            let trap = &self.level.traps[t];
            let is_pit = trap.kind == crate::tables::ids::PIT as u8
                || trap.kind == crate::tables::ids::SPIKED_PIT as u8;
            let is_hole = trap.kind == crate::tables::ids::HOLE as u8
                || trap.kind == crate::tables::ids::TRAPDOOR as u8;
            let teetering =
                is_pit && trap.seen && !(self.hero.trap_turns != 0 && self.hero.trap_type == 2);
            if teetering || (is_hole && trap.seen) {
                return false;
            }
        }
        true
    }

    /// The index in `Level::engravings` of the engraving at (`x`, `y`).
    /// C: engrave.c:engr_at()
    pub(crate) fn engraving_at(&self, x: i16, y: i16) -> Option<usize> {
        self.level
            .engravings
            .iter()
            .position(|engraving| engraving.x == x && engraving.y == y)
    }

    /// C: engrave.c:del_engr()
    fn delete_engraving(&mut self, index: usize) {
        self.level.engravings.remove(index);
    }

    /// C: engrave.c:del_engr_at()
    pub(crate) fn delete_engraving_at(&mut self, x: i16, y: i16) {
        if let Some(index) = self.engraving_at(x, y) {
            self.delete_engraving(index);
        }
    }

    /// Engraves `s` at (`x`, `y`), replacing any engraving there. A type of
    /// 0 or less picks a random one.
    /// C: engrave.c:make_engr_at()
    pub(crate) fn make_engraving_at(
        &mut self,
        x: i16,
        y: i16,
        s: &str,
        pristine_s: Option<&str>,
        e_time: i64,
        e_type: i8,
    ) {
        if let Some(index) = self.engraving_at(x, y) {
            self.delete_engraving(index);
        }
        let mut engraving = Engraving {
            x,
            y,
            actual: s.to_owned(),
            remembered: s.to_owned(),
            pristine: pristine_s.unwrap_or(s).to_owned(),
            time: e_time,
            ..Engraving::default()
        };
        if s == "Elbereth" {
            // Made with the level, an old-style Elbereth that guards
            // objects; engraved by the hero, it exercises wisdom.
            if self.making_level {
                engraving.guards_objects = true;
            } else {
                const A_WIS: usize = 2;
                self.exercise(A_WIS, true);
            }
        }
        engraving.kind = if e_type > 0 {
            e_type
        } else {
            self.rng.roll(i32::from(N_ENGRAVE) - 1) as i8
        };
        self.level.engravings.insert(0, engraving);
    }

    /// Wears away `count` characters of the engraving at (`x`, `y`).
    /// C: engrave.c:wipe_engr_at()
    pub(crate) fn wipe_engraving_at(&mut self, x: i16, y: i16, mut count: i16, magical: bool) {
        let Some(index) = self.engraving_at(x, y) else {
            return;
        };
        let engraving = &self.level.engravings[index];
        // Headstones and some specially marked engravings are indelible.
        if engraving.kind == HEADSTONE || engraving.no_wipeout {
            return;
        }
        if engraving.kind != BURN || self.is_ice(x, y) || (magical && self.rng.below(2) == 0) {
            let kind = self.level.engravings[index].kind;
            if kind != DUST && kind != ENGR_BLOOD {
                count = if self.rng.below(1 + 50 / (i32::from(count) + 1)) != 0 {
                    0
                } else {
                    1
                };
            }
            let mut text = std::mem::take(&mut self.level.engravings[index].actual).into_bytes();
            self.wipeout_text(&mut text, i32::from(count), 0);
            // C advances its pointer past leading spaces.
            let start = text.iter().position(|&c| c != b' ').unwrap_or(text.len());
            let text = String::from_utf8_lossy(&text[start..]).into_owned();
            if text.is_empty() {
                self.delete_engraving(index);
            } else {
                let engraving = &mut self.level.engravings[index];
                engraving.actual = text;
                engraving.actual_skip += start;
            }
        }
    }

    /// Degrades `count` characters of `text`, randomly or, with a nonzero
    /// `seed`, reproducibly.
    /// C: engrave.c:wipeout_text()
    pub(crate) fn wipeout_text(&mut self, text: &mut Vec<u8>, mut count: i32, mut seed: u32) {
        const BUFSZ: u32 = 256;
        let length = text.len();
        if length != 0 && count > 0 {
            while count > 0 {
                count -= 1;
                // Pick the next character.
                let (next_char, use_rubout) = if seed == 0 {
                    let next_char = self.rng.below(length as i32) as usize;
                    (next_char, self.rng.below(4))
                } else {
                    let next_char = seed as usize % length;
                    seed = seed.wrapping_mul(31) % (BUFSZ - 1);
                    (next_char, (seed & 3) as i32)
                };
                let s = text[next_char];
                if s == b' ' {
                    continue;
                }
                // Rub out unreadable and small punctuation marks.
                if b"?.,'`-|_".contains(&s) {
                    text[next_char] = b' ';
                    continue;
                }
                let rubout = (use_rubout != 0)
                    .then(|| RUBOUTS.iter().find(|(from, _)| *from == s))
                    .flatten();
                text[next_char] = match rubout {
                    Some((_, to)) => {
                        let j = if seed == 0 {
                            self.rng.below(to.len() as i32) as usize
                        } else {
                            seed = seed.wrapping_mul(31) % (BUFSZ - 1);
                            seed as usize % to.len()
                        };
                        to[j]
                    }
                    // No rubout picked: an unreadable character.
                    None => b'?',
                };
            }
        }
        // Trim trailing spaces.
        while text.last() == Some(&b' ') {
            text.pop();
        }
    }
}

impl Game {
    /// Rubs out some of an engraving under the hero.
    /// C: engrave.c:u_wipe_engr()
    pub(crate) fn hero_wipe_engraving(&mut self, count: i32) {
        if self.can_reach_floor(true) {
            let (x, y) = (self.hero.position.x, self.hero.position.y);
            self.wipe_engraving_at(x, y, count as i16, false);
        }
    }
}

impl Game {
    /// Tells the hero about an engraving at (`x`, `y`), and reads it.
    /// C: engrave.c:read_engr_at()
    pub(crate) fn read_engraving_at(&mut self, x: i16, y: i16) {
        // Named even with nothing to read: a hallucinating hero draws for
        // what the water looks like.
        let surface_name = self.surface(x, y);
        let Some(engraving) = self.engraving_at(x, y) else {
            return;
        };
        if self.level.engravings[engraving].actual.is_empty() {
            return;
        }
        let blind = self.blind();
        let mut sensed = false;
        match self.level.engravings[engraving].kind {
            DUST => {
                if !blind {
                    sensed = true;
                    let what = if self.is_ice(x, y) { "frost" } else { "dust" };
                    self.print_message(&format!("Something is written here in the {what}."));
                }
            }
            ENGRAVE | HEADSTONE => {
                if !blind || self.can_reach_floor(true) {
                    sensed = true;
                    self.print_message(&format!(
                        "Something is engraved here on the {surface_name}."
                    ));
                }
            }
            BURN => {
                if !blind || self.can_reach_floor(true) {
                    sensed = true;
                    let how = if self.is_ice(x, y) {
                        "melted"
                    } else {
                        "burned"
                    };
                    self.print_message(&format!(
                        "Some text has been {how} into the {surface_name} here."
                    ));
                }
            }
            MARK => {
                if !blind {
                    sensed = true;
                    self.print_message(&format!(
                        "There's some graffiti on the {surface_name} here."
                    ));
                }
            }
            ENGR_BLOOD => {
                if !blind {
                    sensed = true;
                    self.you_see("a message scrawled in blood here.");
                }
            }
            _ => {
                self.impossible("Something is written in a very strange way.");
                sensed = true;
            }
        }
        if !sensed {
            return;
        }
        /// What fits a message after "You feel the words: \"\".".
        /// C: maxelen
        const MAXELEN: usize = 256 - 24;
        let text = &self.level.engravings[engraving];
        let mut engraved_text = text.actual.clone();
        if engraved_text.len() > MAXELEN {
            engraved_text.truncate(MAXELEN);
        }
        let text_length = engraved_text.len();
        let last = engraved_text.as_bytes().last().copied();
        // Skip the period only for original punctuation, not a degraded
        // character.
        let end_punctuation = if text_length < 2
            || !(text
                .pristine
                .as_bytes()
                .get(text.actual_skip + text_length - 1)
                .copied()
                == last
                && last.is_some_and(|c| b".!?".contains(&c)))
        {
            "."
        } else {
            ""
        };
        let verb = if blind { "feel the words" } else { "read" };
        self.you(&format!("{verb}: \"{engraved_text}\"{end_punctuation}"));
        let text = &mut self.level.engravings[engraving];
        text.remembered = text.actual.clone();
        text.read = true;
        text.revealed = true;
        if self.action_context.run_mode > 0 {
            self.set_multi_turn(0);
        }
    }

    /// What the hero would call the ground at (`x`, `y`).
    /// C: dungeon.c:surface()
    pub(crate) fn surface(&mut self, x: i16, y: i16) -> &'static str {
        use crate::dungeon::level::Terrain;
        let terrain = self.surface_at(x, y);
        if let Some(engulfer) = self.hero.stuck_to
            && self.hero.swallowed
            && self.hero_at(x, y)
        {
            let t = self.monster_type_of(engulfer);
            if t.is_animal() {
                return if t.digests() { "maw" } else { "husk" };
            }
        }
        let hero_level = self.hero.level;
        if matches!(terrain, Terrain::Air | Terrain::Cloud) {
            if self.topology.is_named(hero_level, "water") {
                "air bubble"
            } else if terrain == Terrain::Cloud {
                "cloud"
            } else {
                "air"
            }
        } else if self.is_pool(x, y) {
            if self.underwater() && !self.topology.is_named(hero_level, "water") {
                "bottom"
            } else {
                self.hallucination_liquid("water")
            }
        } else if self.is_ice(x, y) {
            "ice"
        } else if self.is_lava(x, y) {
            self.hallucination_liquid("lava")
        } else if self.terrain_at(x, y) == Terrain::DrawbridgeDown {
            "bridge"
        } else if terrain == Terrain::Altar {
            "altar"
        } else if terrain == Terrain::Grave {
            "headstone"
        } else if terrain == Terrain::Fountain {
            "fountain"
        } else if self
            .level
            .stairs
            .iter()
            .any(|s| s.position == crate::dungeon::level::Coord { x, y })
        {
            "stairs"
        } else if terrain.is_wall() || terrain == Terrain::SecretDoor {
            // The surface while passing through walls.
            "wall"
        } else if terrain == Terrain::Door {
            // Even a closed door.
            "doorway"
        } else if terrain.is_room() && !self.topology.is_named(hero_level, "earth") {
            "floor"
        } else {
            "ground"
        }
    }
}

/// What a blind hero writes, encrypted.
/// C: blind_writing[]
const BLIND_WRITING: [&str; 9] = [
    "Dfmibe\"E{qemr",
    "Qg`z!@qkqogc",
    "Imsibe\"La|mg$Bilwg~",
    "Kmlf0Lkh|o",
    "Qgpzoghdq!Okm~r",
    "Lcvaq!Hk{ugc$Eekke",
    "Lghkxhmvzu!Oqzuow",
    "Dfm|x!Pefel",
    "Dfsibe\"V}civkf",
];

/// How suitable `object` is to write with.
/// C: engrave.c:stylus_ok()
fn stylus_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return ObjectSuitability::Suggest;
    };
    let o = game.objects.get(object);
    if matches!(o.class, WEAPON_CLASS | WAND_CLASS | GEM_CLASS | RING_CLASS)
        || matches!(o.kind, TOWEL | MAGIC_MARKER)
    {
        ObjectSuitability::Suggest
    } else {
        ObjectSuitability::Downplay
    }
}

/// How an engraving is being made.
/// C: struct _doengrave_ctx
#[derive(Debug, Default)]
struct EngravingAttempt {
    /// The engraving here is being destroyed.
    /// C: dengr
    destroying: bool,
    /// The hero will be blinded by the flash.
    /// C: doblind
    blinding: bool,
    /// The stylus identifies itself.
    /// C: doknown
    identifies_stylus: bool,
    /// The engraving here will be overwritten.
    /// C: eow
    overwriting: bool,
    /// The hero can go on to write.
    /// C: ptext
    can_write: bool,
    /// The engraving here is being teleported away.
    /// C: teleengr
    teleporting: bool,
    /// C: zapwand
    zapping_wand: bool,
    /// C: disprefresh
    refresh_display: bool,
    kind: i8,
    /// What a wand changed the engraving to, and its pristine text.
    /// C: buf
    wand_text: String,
    /// C: ebuf
    pristine_text: String,
    /// C: post_engr_text
    post_engrave_text: String,
    frosted: bool,
    /// C: ret
    result: i32,
}

// The `E` command.
impl Game {
    /// Whether the hero can engrave here, saying why not.
    /// C: engrave.c:u_can_engrave()
    fn hero_can_engrave(&mut self) -> bool {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let terrain = self.surface_at(x, y);
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            let t = self.monster_type_of(engulfer);
            if t.is_animal() {
                self.print_message("What would you write?  \"Jonah was here\"?");
                return false;
            } else if t.is_whirly() {
                self.cant_reach_floor(x, y, false, false);
                return false;
            }
            // For amorphous engulfers, writing attempt is allowed here but
            // yields the 'jello' result later.
        } else if self.is_lava(x, y) || self.is_pool(x, y) || terrain == Terrain::Fountain {
            let what = self.surface(x, y);
            self.you_cant(&format!("write on the {what}!"));
            return false;
        }
        if matches!(terrain, Terrain::Air | Terrain::Cloud) {
            let what = if terrain == Terrain::Cloud {
                "cloud vapor"
            } else {
                "thin air"
            };
            self.you_cant(&format!("write in {what}!"));
            return false;
        }
        // C ACCESSIBLE()
        if terrain < Terrain::Door {
            self.you_cant("write here.");
            return false;
        }
        if self.monster_types[self.hero.current_species as usize].cant_wield() {
            self.you_cant("even hold anything!");
            return false;
        }
        !self.check_capacity(None)
    }

    /// Says the hero cannot reach the floor.
    /// C: engrave.c:cant_reach_floor()
    pub(crate) fn cant_reach_floor(&mut self, x: i16, y: i16, check_pit: bool, wand: bool) {
        let who = if wand {
            "The wand does nothing more, and the tip of the wand"
        } else {
            "You"
        };
        let what = if check_pit && self.can_reach_floor(false) {
            "bottom of the pit"
        } else {
            self.surface(x, y)
        };
        self.print_message(&format!("{who} can't reach the {what}."));
    }

    /// What engraving with wand `object` does.
    /// C: engrave.c:doengrave_sfx_item_WAN()
    /// C: engrave.c:blengr()
    fn engrave_with_wand(&mut self, attempt: &mut EngravingAttempt, object: ObjectId) {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let blind = self.blind();
        let surface = self.surface(x, y);
        let object_type = self.objects.get(object).kind;
        let engraving_index = self.engraving_at(x, y);
        let kind = engraving_index.map(|i| self.level.engravings[i].kind);
        match object_type {
            WAN_LIGHT
            | WAN_SECRET_DOOR_DETECTION
            | WAN_STASIS
            | WAN_CREATE_MONSTER
            | WAN_WISHING
            | WAN_ENLIGHTENMENT => self.zap_no_direction(object),
            WAN_STRIKING => {
                attempt.post_engrave_text =
                    "The wand unsuccessfully fights your attempt to write!".to_owned();
            }
            WAN_SLOW_MONSTER | WAN_SPEED_MONSTER if !blind => {
                let how = if object_type == WAN_SLOW_MONSTER {
                    "slow down"
                } else {
                    "speed up"
                };
                attempt.post_engrave_text = format!("The bugs on the {surface} {how}!");
            }
            WAN_POLYMORPH => {
                if let Some(kind) = kind {
                    if blind {
                        // The kind stays the same, to the touch.
                        if kind != 0 {
                            attempt.kind = kind;
                        }
                        let i = self.rng.below(BLIND_WRITING.len() as i32) as usize;
                        let text =
                            crate::support::util::xor_crypt_bytes(BLIND_WRITING[i].as_bytes());
                        attempt.wand_text = String::from_utf8_lossy(&text).into_owned();
                    } else {
                        attempt.kind = 0;
                        (attempt.wand_text, attempt.pristine_text) = self.random_engraving();
                    }
                    attempt.destroying = true;
                }
            }
            WAN_MAGIC_MISSILE => {
                // Like C, even for a hero who cannot reach the floor.
                attempt.can_write = true;
                if !blind {
                    attempt.post_engrave_text =
                        format!("The {surface} is riddled by bullet holes!");
                }
            }
            WAN_SLEEP | WAN_DEATH if !blind => {
                attempt.post_engrave_text = format!("The bugs on the {surface} stop moving!");
            }
            WAN_COLD | WAN_CANCELLATION | WAN_MAKE_INVISIBLE => {
                if object_type == WAN_COLD && !blind {
                    attempt.post_engrave_text = "A few ice cubes drop from the wand.".to_owned();
                }
                if object_type == WAN_COLD && kind != Some(BURN) {
                    return;
                }
                if kind.is_some_and(|k| k != HEADSTONE) {
                    if !blind {
                        self.print_message_the(&format!("engraving on the {surface} vanishes!"));
                    }
                    attempt.destroying = true;
                }
            }
            WAN_TELEPORTATION => {
                if kind.is_some_and(|k| k != HEADSTONE) {
                    if !blind {
                        self.print_message_the(&format!("engraving on the {surface} vanishes!"));
                    }
                    attempt.teleporting = true;
                }
            }
            WAN_DIGGING | WAN_FIRE | WAN_LIGHTNING => {
                attempt.can_write = true;
                attempt.kind = if object_type == WAN_DIGGING {
                    ENGRAVE
                } else {
                    BURN
                };
                let what = match object_type {
                    WAN_DIGGING => "digging",
                    WAN_FIRE => "fire",
                    _ => "lightning",
                };
                if !self.object_types.types[object_type as usize].name_known {
                    if self.flags.verbose {
                        let name = self.object_name(object);
                        self.print_message(&format!("This {name} is a wand of {what}!"));
                    }
                    attempt.identifies_stylus = true;
                }
                let deaf = self.deaf();
                attempt.post_engrave_text = match object_type {
                    WAN_DIGGING if blind && !deaf => "You hear drilling!",
                    WAN_DIGGING if blind => "You feel tremors.",
                    WAN_DIGGING => match self.terrain_at(x, y) {
                        Terrain::Grave => "Chips fly out from the headstone.",
                        _ if attempt.frosted => "Ice chips fly up from the ice surface!",
                        Terrain::DrawbridgeDown => "Splinters fly up from the bridge.",
                        _ => "Gravel flies up from the floor.",
                    },
                    WAN_FIRE if blind => "You feel the wand heat up.",
                    WAN_FIRE => "Flames fly from the wand.",
                    _ if !blind => {
                        attempt.blinding = true;
                        "Lightning arcs from the wand."
                    }
                    _ if !deaf => "You hear crackling!",
                    _ => "Your hair stands up!",
                }
                .to_owned();
            }
            _ => {}
        }
    }

    /// What engraving with `object` does: whether to go on.
    /// C: engrave.c:doengrave_sfx_item()
    fn engrave_special_effects_item(
        &mut self,
        attempt: &mut EngravingAttempt,
        object: ObjectId,
    ) -> bool {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let o = self.objects.get(object);
        let (object_type, class, special, cursed) = (o.kind, o.class, o.special, o.cursed);
        let object_class = self.object_types.types[object_type as usize];
        let kind = self
            .engraving_at(x, y)
            .map(|i| self.level.engravings[i].kind);
        match class {
            RING_CLASS | GEM_CLASS if object_class.tough => attempt.kind = ENGRAVE,
            ARMOR_CLASS if object_class.subtype == ARM_BOOTS => attempt.kind = DUST,
            ARMOR_CLASS | BALL_CLASS | ROCK_CLASS => {
                self.you_cant("engrave with such a large object!");
                attempt.can_write = false;
            }
            FOOD_CLASS | SCROLL_CLASS | SPBOOK_CLASS => {
                let name = self.your_object_name_capitalized(object);
                let how = if attempt.frosted {
                    "all frosty"
                } else {
                    "too dirty"
                };
                self.print_message(&format!("{name} would get {how}."));
                attempt.can_write = false;
            }
            WAND_CLASS => {
                if self.zappable(object) {
                    self.charge_for_use(object, false);
                    if cursed
                        && self
                            .rng
                            .below(crate::action::zap::wands::WAND_BACKFIRE_CHANCE)
                            == 0
                    {
                        self.wand_explode(object, 0);
                        attempt.result = ECMD_TIME;
                        return false;
                    }
                    attempt.zapping_wand = true;
                    if !self.can_reach_floor(true) {
                        attempt.can_write = false;
                    }
                    self.engrave_with_wand(attempt, object);
                } else {
                    attempt.can_write = false;
                    if self.can_reach_floor(true) {
                        if special < 0 {
                            attempt.zapping_wand = true;
                        } else {
                            self.print_message_the("wand is too worn out to engrave.");
                        }
                    }
                }
            }
            WEAPON_CLASS => {
                if i16::from(self.objects.get(object).artifact) == ART_FIRE_BRAND {
                    attempt.kind = BURN; // Doesn't dull the weapon.
                } else if self.is_blade(object) {
                    if self.welded(object) {
                        let name = self.your_object_name_capitalized(object);
                        let what = self.surface(x, y);
                        self.print_message(&format!("{name} can only scratch the {what}."));
                    } else if special <= -3 {
                        let name = self.your_object_with_verb_capitalized(object, Some("are"));
                        self.print_message(&format!("{name} too dull for engraving."));
                    } else {
                        attempt.kind = ENGRAVE;
                    }
                }
            }
            TOOL_CLASS if Some(object) == self.worn.blindfold => {
                self.print_message("That is a bit difficult to engrave with, don't you think?");
                attempt.result = ECMD_FAIL;
                return false;
            }
            TOOL_CLASS if object_type == MAGIC_MARKER => {
                if special <= 0 {
                    self.your("marker has dried out.");
                } else {
                    attempt.kind = MARK;
                }
            }
            TOOL_CLASS if object_type == TOWEL => {
                attempt.can_write = false;
                let dusty = if attempt.frosted { "frosty" } else { "dusty" };
                match kind {
                    Some(DUST | ENGR_BLOOD | MARK) => {
                        if special > 0 {
                            self.dry_a_towel(object, -1, true);
                        }
                        if self.blind() {
                            let name = self.your_object_with_verb_capitalized(object, Some("get"));
                            self.print_message(&format!("{name} {dusty}."));
                        } else {
                            self.you("wipe out the message here.");
                        }
                        attempt.destroying = true;
                    }
                    Some(_) => {
                        let name = self.your_object_name_capitalized(object);
                        self.print_message(&format!("{name} can't wipe out this engraving."));
                    }
                    None => {
                        let name = self.your_object_with_verb_capitalized(object, Some("get"));
                        self.print_message(&format!("{name} {dusty}."));
                    }
                }
            }
            VENOM_CLASS => self.print_message("Writing a poison pen letter?"),
            _ => {}
        }
        true
    }

    /// Whether `object` is a blade.
    /// C macro: obj.h:is_blade()
    pub(crate) fn is_blade(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        o.class == WEAPON_CLASS
            && (P_DAGGER..=P_SABER).contains(&self.object_types.types[o.kind as usize].subtype)
    }

    /// Dries towel `object`: to wetness `amount`, or by `-amount`.
    /// C: weapon.c:dry_a_towel()
    pub(crate) fn dry_a_towel(&mut self, object: ObjectId, amount: i8, verbose: bool) {
        let special = self.objects.get(object).special;
        let new_special = if amount < 0 { special + amount } else { amount };
        if new_special == special {
            return;
        }
        if new_special < special && verbose {
            let o = self.objects.get(object);
            let carrier = o
                .carrier
                .filter(|_| o.location == crate::object::OBJ_MINVENT)
                .filter(|&m| self.can_see_monster(m));
            let name = if self.carried(object) {
                Some(self.your_object_with_verb_capitalized(object, None))
            } else {
                carrier.map(|monster| {
                    let whose = self.monster_name_upper(monster);
                    let whose = crate::monster::death::possessive(&whose);
                    format!("{whose} {}", self.object_name(object))
                })
            };
            if let Some(name) = name {
                let out = if new_special == 0 { " out" } else { "" };
                self.print_message(&format!("{name} dries{out}."));
            }
        }
        self.finish_towel_change(object, new_special);
    }

    /// Makes towel `object`'s wetness `new_special`.
    /// C: weapon.c:finish_towel_change()
    pub(crate) fn finish_towel_change(&mut self, object: ObjectId, new_special: i8) {
        self.objects.get_mut(object).special = new_special.min(7);
        if self.carried(object) {
            if Some(object) == self.worn.weapon {
                self.wielding_non_weapon = new_special <= 0;
            }
            self.update_inventory();
        }
    }

    /// The `E` command.
    /// C: engrave.c:doengrave()
    /// C: engrave.c:doengrave_ctx_init()
    pub(crate) fn engrave_command(&mut self) -> i32 {
        if !self.hero_can_engrave() {
            return ECMD_FAIL;
        }
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let you = &self.monster_types[self.hero.current_species as usize];
        let writes_in_blood = you.is_demon() || you.is_vampire();
        let mut attempt = EngravingAttempt {
            can_write: true,
            kind: if writes_in_blood { ENGR_BLOOD } else { DUST },
            frosted: self.is_ice(x, y),
            result: ECMD_OK,
            ..EngravingAttempt::default()
        };
        self.multi_turn = 0;
        self.loop_state.can_move_message = None;
        let Some(stylus) = self.get_object("write with", stylus_ok, false, true) else {
            return ECMD_CANCEL;
        };
        self.engrave_with(&mut attempt, stylus);
        if attempt.refresh_display {
            self.update_location(x, y);
        }
        attempt.result
    }

    /// Wakes the undead in the grave at (`x`, `y`).
    /// C: engrave.c:disturb_grave()
    pub(super) fn disturb_grave(&mut self, x: i16, y: i16) {
        self.you("disturb the undead!");
        // In a grave, C's `disturbed` is the same bit as `horizontal`.
        let cell = self
            .level
            .cell_mut(crate::dungeon::level::Coord { x, y })
            .expect("a grave");
        cell.horizontal = true;
        self.make_monster(Some(PM_GHOUL), x, y, NO_MM_FLAGS);
        self.exercise(A_WIS, false);
    }

    /// The rest of [`Game::engrave_command`], with the stylus chosen.
    /// C: engrave.c:doengrave_ctx_verb()
    fn engrave_with(&mut self, attempt: &mut EngravingAttempt, stylus: Chosen) {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let object = match stylus {
            Chosen::Object(object) => Some(object),
            Chosen::Hands => None,
        };
        let writer = match object {
            Some(o) => self.your_object_name(o),
            None => format!(
                "your {}",
                self.body_part(crate::object::names::body_parts::FINGERTIP)
            ),
        };
        if !self.freehand()
            && object
                .is_none_or(|o| Some(o) != self.worn.weapon && self.objects.get(o).worn_mask == 0)
        {
            let hand = self.hands(false);
            self.you(&format!("have no free {hand} to write with!"));
            return;
        }
        // Other engulfers have kept the hero from trying.
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            let name = self.monster_name(engulfer);
            self.you(&format!("tickle {name} with {writer}."));
            self.your("message dissolves...");
            return;
        }
        let mut initial_msg_given = false;
        if !self.can_reach_floor(true) {
            if object.is_none_or(|o| self.objects.get(o).class != WAND_CLASS) {
                self.cant_reach_floor(x, y, true, false);
                return;
            }
            let what = self.surface(x, y);
            self.you(&format!(
                "gesture, with your wand, towards the {what} below you."
            ));
            initial_msg_given = true;
        }
        let terrain = self.terrain_at(x, y);
        if terrain == Terrain::Altar {
            if !initial_msg_given {
                self.you(&format!("make a motion towards the altar with {writer}."));
            }
            self.altar_wrath(x, y);
            return;
        }
        let grave = terrain == Terrain::Grave;
        if grave {
            let Some(_) = object else {
                let what = self.surface(x, y);
                self.you(&format!("would only make a small smudge on the {what}."));
                return;
            };
            // In a grave, C's `disturbed` is the same bit as `horizontal`.
            let at = self.hero.position;
            let cell = self.level.cell(at).expect("a grave");
            if !cell.horizontal {
                self.disturb_grave(at.x, at.y);
                return;
            }
        }
        if let Some(o) = object
            && !self.engrave_special_effects_item(attempt, o)
        {
            return;
        }
        if grave {
            if attempt.kind == ENGRAVE {
                attempt.kind = HEADSTONE;
            } else {
                // Ensures the "cannot wipe out" case.
                attempt.kind = DUST;
                attempt.destroying = false;
                attempt.teleporting = false;
                attempt.wand_text.clear();
            }
        }
        if attempt.identifies_stylus
            && let Some(o) = object
        {
            self.learn_wand(o);
            if self.object_types.types[self.objects.get(o).kind as usize].name_known {
                self.more_experienced(0, 10);
            }
        }
        if attempt.teleporting {
            let i = self.engraving_at(x, y).expect("an engraving");
            self.relocate_engraving(i);
            attempt.refresh_display = true;
        }
        if attempt.destroying {
            self.delete_engraving_at(x, y);
            attempt.refresh_display = true;
        }
        if !attempt.wand_text.is_empty() {
            let (buf, pristine_text) = (attempt.wand_text.clone(), attempt.pristine_text.clone());
            self.make_engraving_at(x, y, &buf, Some(&pristine_text), self.moves, attempt.kind);
            if !self.blind() {
                self.print_message_the(&format!("engraving now reads: \"{buf}\"."));
                let i = self.engraving_at(x, y).expect("just made");
                let engraving_index = &mut self.level.engravings[i];
                engraving_index.read = true;
                engraving_index.revealed = true;
                attempt.refresh_display = true;
            }
            attempt.can_write = false;
        }
        let mut object = object;
        if let Some(o) = object
            && attempt.zapping_wand
            && self.objects.get(o).special < 0
        {
            let name = self.object_name(o);
            let name = capitalized(self.the(&name));
            let glows = if self.blind() {
                ""
            } else {
                "glows violently, then "
            };
            self.print_message(&format!("{name} {glows}turns to dust."));
            if !grave {
                let dust = if attempt.frosted { "frost" } else { "dust" };
                self.you(&format!(
                    "are not going to get anywhere trying to write in the {dust} with your dust."
                ));
            }
            self.use_up(o);
            object = None;
            attempt.can_write = false;
        }
        if !attempt.can_write {
            if object.is_some_and(|o| self.objects.get(o).class == WAND_CLASS)
                && !self.can_reach_floor(true)
            {
                self.cant_reach_floor(x, y, true, true);
            }
            attempt.result = ECMD_TIME;
            return;
        }
        // Something is written here already.
        let old = self.engraving_at(x, y).map(|i| {
            let engraving_index = &self.level.engravings[i];
            (engraving_index.kind, engraving_index.actual.len())
        });
        if let Some((kind, len)) = old {
            let mut c = b'n';
            if attempt.kind == HEADSTONE {
                c = b'y'; // No choice, only append.
            } else if attempt.kind == kind && (!self.blind() || kind == BURN || kind == ENGRAVE) {
                let query = "Do you want to add to the current engraving?";
                c = self.ask_yes_no(query, "ynq", b'y', true);
                if c == b'q' {
                    self.print_message("Never mind.");
                    return;
                }
            }
            if c == b'n' || self.blind() {
                if matches!(kind, DUST | ENGR_BLOOD | MARK) {
                    if self.blind() {
                        // It goes once the hero is engraving.
                        attempt.overwriting = true;
                    } else {
                        let how = match kind {
                            DUST if attempt.frosted => "written in the frost",
                            DUST => "written in the dust",
                            ENGR_BLOOD => "scrawled in blood",
                            _ => "written",
                        };
                        self.you(&format!("wipe out the message that was {how} here."));
                        self.delete_engraving_at(x, y);
                        attempt.refresh_display = true;
                    }
                } else if matches!(attempt.kind, DUST | MARK | ENGR_BLOOD) {
                    let how = match kind {
                        BURN if attempt.frosted => "melted into",
                        BURN => "burned into",
                        _ => "engraved in",
                    };
                    let what = self.surface(x, y);
                    self.you(&format!(
                        "cannot wipe out the message that is {how} the {what} here."
                    ));
                    attempt.result = ECMD_TIME;
                    return;
                } else if attempt.kind != kind || c == b'n' {
                    if !self.blind() || self.can_reach_floor(true) {
                        self.you("will overwrite the current message.");
                    }
                    attempt.overwriting = true;
                }
            } else if len >= BUFSZ - 1 {
                self.there("is no room to add anything else here.");
                attempt.result = ECMD_TIME;
                return;
            }
        }
        let mut surface_name = self.surface(x, y);
        let adding = self.engraving_at(x, y).is_some() && !attempt.overwriting;
        let engrave_verb = match (attempt.kind, adding) {
            (DUST, true) => "add to the writing in",
            (DUST, false) => "write in",
            (HEADSTONE, true) => "add to the epitaph on",
            (HEADSTONE, false) => "engrave on",
            (ENGRAVE, true) => "add to the engraving in",
            (ENGRAVE, false) => "engrave in",
            (BURN, true) if attempt.frosted => "add to the text melted into",
            (BURN, true) => "add to the text burned into",
            (BURN, false) if attempt.frosted => "melt into",
            (BURN, false) => "burn into",
            (MARK, true) => "add to the graffiti on",
            (MARK, false) => "scribble on",
            (ENGR_BLOOD, true) => "add to the scrawl on",
            (ENGR_BLOOD, false) => "scrawl on",
            (_, true) => "add to the weird writing on",
            (_, false) => "write strangely on",
        };
        if attempt.kind == DUST {
            surface_name = if attempt.frosted { "frost" } else { "dust" };
        }
        let with = match object {
            Some(o) => {
                let one = if attempt.kind == ENGRAVE && self.objects.get(o).quantity > 1 {
                    "1 of "
                } else {
                    ""
                };
                format!("{one}{}", self.full_object_name(o))
            }
            None => format!(
                "your {}",
                self.body_part(crate::object::names::body_parts::FINGERTIP)
            ),
        };
        self.you(&format!("{engrave_verb} the {surface_name} with {with}."));
        let query = format!("What do you want to {engrave_verb} the {surface_name} here?");
        let answer = self.ask_line(&query);
        let mut text = crate::support::util::collapse_spaces(answer.as_bytes());
        let len = text.iter().filter(|&&c| c != b' ').count();
        if len == 0 || text.contains(&0x1b) {
            match object {
                Some(o) if attempt.zapping_wand => {
                    if !self.blind() {
                        let name = self.the_object_with_verb(o, Some("glow"));
                        let fade = self.object_tense(o, "fade");
                        self.print_message(&format!("{name}, then {fade}."));
                    }
                    attempt.result = ECMD_TIME;
                }
                _ => self.print_message("Never mind."),
            }
            return;
        }
        // An illiterate hero signs with an X.
        if len != 1 || !(text.contains(&b'x') || text.contains(&b'X')) {
            let engraved = String::from_utf8_lossy(&text).into_owned();
            self.becomes_literate(&format!("engraving \"{engraved}\""));
        }
        // The surface or the hero's mind may be unsound.
        for c in &mut text {
            if *c == b' ' {
                continue;
            }
            if (matches!(attempt.kind, DUST | ENGR_BLOOD) && self.rng.below(25) == 0)
                || (self.blind() && self.rng.below(11) == 0)
                || (self.confusion() && self.rng.below(7) == 0)
                || (self.stunned() && self.rng.below(4) == 0)
                || (self.hallucination() && self.rng.below(2) == 0)
            {
                *c = b' ' + self.rng.roll(96 - 2) as u8;
            }
        }
        if attempt.overwriting {
            self.delete_engraving_at(x, y);
            attempt.refresh_display = true;
        }
        let engraving = &mut self.action_context.engraving;
        // What follows the end of the text stays there, also in save files.
        let text = text[..text.len().min(255)].iter().chain(&[0]);
        for (to, from) in engraving.text.iter_mut().zip(text) {
            *to = *from as i8;
        }
        engraving.next_char = Some(0);
        engraving.stylus = object;
        engraving.kind = attempt.kind;
        engraving.position = self.hero.position;
        engraving.action_count = 0;
        self.loop_state.engraving_by_hand = object.is_none();
        self.set_occupation(crate::game_loop::OccupationAction::Engrave, "engraving", 0);
        if !attempt.post_engrave_text.is_empty() {
            let text = attempt.post_engrave_text.clone();
            self.print_message(&text);
        }
        if attempt.blinding && !self.resists_blinding(crate::monster::traits::Creature::Hero) {
            self.you("are blinded by the flash!");
            let n = self.rng.roll(50);
            self.make_blinded(i64::from(n), false);
            if !self.blind() {
                self.your("vision quickly clears.");
            }
        }
    }

    /// Moves engraving `index` to a random place.
    /// C: engrave.c:rloc_engr()
    pub(super) fn relocate_engraving(&mut self, index: usize) {
        let mut tries = 200;
        let (spot_x, spot_y) = loop {
            tries -= 1;
            if tries < 0 {
                return;
            }
            let spot_x = self.rng.below(crate::dungeon::level::COLNO as i32 - 3) as i16 + 2;
            let spot_y = self.rng.below(crate::dungeon::level::ROWNO as i32) as i16;
            if self.engraving_at(spot_x, spot_y).is_none()
                && self.good_position(spot_x, spot_y, None, 0)
            {
                break (spot_x, spot_y);
            }
        };
        let engraving = &mut self.level.engravings[index];
        engraving.x = spot_x;
        engraving.y = spot_y;
        self.update_location(spot_x, spot_y);
        let engraving = &mut self.level.engravings[index];
        engraving.read = false;
        engraving.revealed = false;
    }

    /// Goes on engraving, as an occupation: 1 if there is more to do.
    /// C: engrave.c:engrave()
    pub(crate) fn engrave(&mut self) -> i32 {
        let position = self.hero.position;
        let (x, y) = (position.x, position.y);
        if self.action_context.engraving.position != position {
            self.you("are unable to continue engraving.");
            return 0;
        }
        let stylus = self.action_context.engraving.stylus;
        let held = stylus.is_some_and(|s| self.objects.object_chain(self.inventory).contains(&s));
        if !self.loop_state.engraving_by_hand && !held {
            self.you("are unable to continue engraving.");
            return 0;
        }
        let stylus = if self.loop_state.engraving_by_hand {
            None
        } else {
            stylus
        };
        let kind = self.action_context.engraving.kind;
        let first_time = self.action_context.engraving.action_count == 0;
        let carving = kind == ENGRAVE || kind == HEADSTONE;
        let (class, object_type) = stylus.map_or((0, 0), |s| {
            let o = self.objects.get(s);
            (o.class, o.kind)
        });
        let dulls_weapon = carving
            && stylus.is_some_and(|s| {
                class == WEAPON_CLASS && (object_type != ATHAME || self.objects.get(s).cursed)
            });
        let marker = object_type == MAGIC_MARKER && kind == MARK;
        self.action_context.engraving.action_count += 1;
        let actions_done = self.action_context.engraving.action_count;
        let mut rate = 10;
        if carving && (dulls_weapon || class == RING_CLASS || class == GEM_CLASS) {
            rate = 1;
        } else if let Some(s) = stylus.filter(|_| marker) {
            rate = rate.min(i32::from(self.objects.get(s).special) * 2);
        }
        let mut text: Vec<u8> = self
            .action_context
            .engraving
            .text
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        let start = self
            .action_context
            .engraving
            .next_char
            .expect("something to engrave");
        let mut end = start;
        let mut left = rate;
        while end < text.len() && left > 0 {
            if text[end] != b' ' {
                left -= 1;
            }
            end += 1;
        }
        let mut truncate = false;
        if let Some(mut s) = stylus.filter(|_| dulls_weapon) {
            let mut split = false;
            let mut dulled = false;
            if self.objects.get(s).quantity > 1 {
                if first_time {
                    let name = self.your_object_name(s);
                    self.print_message(&format!("One of {name} gets dull."));
                }
                s = self.split_object(s, 1);
                self.action_context.engraving.stylus = Some(s);
                split = true;
            } else if first_time {
                let name = self.your_object_name_capitalized(s);
                self.print_message(&format!("{name} gets dull."));
            }
            if actions_done % 2 == 1 {
                if self.objects.get(s).special <= -3 {
                    truncate = true;
                } else if end < text.len() || actions_done == 1 {
                    self.objects.get_mut(s).special -= 1;
                    dulled = true;
                }
            }
            if split {
                // C's obj_extract_self(), from the inventory.
                self.remove_from_inventory(s);
                let name = self.full_object_name(s);
                self.hold_another_object(s, Some(&format!("You drop one {name}!")), None);
            } else if dulled && self.objects.get(s).known {
                self.print_inventory_item("", s, 1);
                self.update_inventory();
            }
        } else if let Some(s) = stylus.filter(|_| marker) {
            let ink_cost = (rate / 2).max(1);
            assert!(
                i32::from(self.objects.get(s).special) >= ink_cost,
                "overly dry marker valid for graffiti?"
            );
            self.objects.get_mut(s).special -= ink_cost as i8;
            self.update_inventory();
            if self.objects.get(s).special == 0 {
                self.your("marker dries out.");
                truncate = true;
            }
        }
        let ice = self.is_ice(x, y);
        let finish_verb = match kind {
            DUST if ice => "writing in the frost",
            DUST => "writing in the dust",
            HEADSTONE | ENGRAVE => "engraving",
            BURN if ice => "melting your message into the ice",
            BURN => "burning your message into the floor",
            MARK => "defacing the dungeon",
            ENGR_BLOOD => "scrawling",
            _ => "your weird engraving",
        };
        let mut buf = match self.engraving_at(x, y) {
            Some(i) => self.level.engravings[i].actual.clone(),
            None => String::new(),
        };
        let space_left = BUFSZ - buf.len() - 1;
        if end - start > space_left {
            self.you("run out of room to write.");
            end = start + space_left;
            truncate = true;
        }
        if truncate && end < text.len() {
            text.truncate(end);
            self.action_context.engraving.text[end] = 0;
            let written = String::from_utf8_lossy(&text).into_owned();
            self.you(&format!("are only able to write \"{written}\"."));
        } else {
            truncate = false;
        }
        buf.push_str(&String::from_utf8_lossy(&text[start..end]));
        let time = self.moves - i64::from(self.multi_turn);
        self.make_engraving_at(x, y, &buf, None, time, kind);
        let i = self.engraving_at(x, y).expect("just made");
        let engraving = &mut self.level.engravings[i];
        engraving.read = true;
        engraving.revealed = true;
        let more = end < text.len();
        if more {
            self.action_context.engraving.next_char = Some(end);
        } else {
            if truncate {
                self.you("cannot write any more.");
            } else if !first_time {
                self.you(&format!("finish {finish_verb}."));
            }
            self.action_context.engraving.text[0] = 0;
            self.action_context.engraving.next_char = None;
            self.action_context.engraving.stylus = None;
        }
        if first_time {
            self.update_location(x, y);
        }
        i32::from(more)
    }
}
