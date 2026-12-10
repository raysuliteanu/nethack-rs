//! Engravings (`engrave.c`): the parts level creation needs.

use crate::game::Game;

/// C engraving types (`engr_type`).
pub const DUST: i8 = 1;
pub const ENGRAVE: i8 = 2;
pub const BURN: i8 = 3;
pub const MARK: i8 = 4;
pub const ENGR_BLOOD: i8 = 5;
pub const HEADSTONE: i8 = 6;
pub const N_ENGRAVE: i8 = 6;

/// An engraving; the original C type is `struct engr`. `Level::engravings`
/// holds C's `head_engr` list, newest first.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Engraving {
    pub x: i16,
    pub y: i16,
    /// C `engr_txt[actual_text]`: what is there now.
    pub actual: String,
    /// C `engr_txt[remembered_text]`: what the hero last read.
    pub remembered: String,
    /// C `engr_txt[pristine_text]`: the text as engraved.
    pub pristine: String,
    /// C `engr_time`: the turn the engraving was (will be) finished.
    pub time: i64,
    pub kind: i8,
    /// An "Elbereth" made with the level, which guards objects.
    pub guardobjects: bool,
    pub nowipeout: bool,
    pub eread: bool,
    pub erevealed: bool,
    /// How many leading spaces of `actual` and `remembered` C has moved
    /// its pointers past, which a checkpoint puts back (UB-023).
    pub actual_skip: usize,
    pub remembered_skip: usize,
}

impl Engraving {
    /// Puts back the leading spaces passed over, as saving a level does.
    /// C: engrave.c:save_engravings()
    ///
    /// Upstream bug UB-023 (docs/upstream-bugs.md): bug-compatible with C,
    /// whose checkpoint resets the text pointers of engravings that stay
    /// in play.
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

/// C `rubouts[]`: what a wiped character can turn into.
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
    pub fn can_reach_floor(&self, check_pit: bool) -> bool {
        use crate::tables::ids::{AT_HUGS, MZ_HUGE, P_BASIC, P_RIDING};
        let you = &self.monsters[self.hero.umonnum as usize];
        let on_planes = self.topology.is_named(self.hero.level, "air")
            || self.topology.is_named(self.hero.level, "water");
        if self.hero.uswallow
            || self.hero.ustuck.is_some_and(|m| {
                !you.sticks() && self.monsters[self.monsts.get(m).data as usize].attacktype(AT_HUGS)
            })
            || (self.levitation() && !on_planes)
        {
            return false;
        }
        if self.hero.usteed.is_some()
            && self.hero.weapon_skills.0[P_RIDING as usize].skill < i16::from(P_BASIC)
        {
            return false;
        }
        if self.hero.uundetected && you.ceiling_hider() {
            return false;
        }
        if self.flying() || you.size >= MZ_HUGE {
            return true;
        }
        if check_pit && let Some(t) = self.t_at(self.hero.position) {
            let trap = &self.level.traps[t];
            let is_pit = trap.ttyp == crate::tables::ids::PIT as u8
                || trap.ttyp == crate::tables::ids::SPIKED_PIT as u8;
            let is_hole = trap.ttyp == crate::tables::ids::HOLE as u8
                || trap.ttyp == crate::tables::ids::TRAPDOOR as u8;
            // C: trap.c:uteetering_at_seen_pit(), uescaped_shaft()
            let teetering =
                is_pit && trap.seen && !(self.hero.utrap != 0 && self.hero.utraptype == 2);
            if teetering || (is_hole && trap.seen) {
                return false;
            }
        }
        true
    }

    /// The index in `Level::engravings` of the engraving at (`x`, `y`).
    /// C: engrave.c:engr_at()
    pub fn engr_at(&self, x: i16, y: i16) -> Option<usize> {
        self.level
            .engravings
            .iter()
            .position(|ep| ep.x == x && ep.y == y)
    }

    /// C: engrave.c:del_engr()
    pub fn del_engr(&mut self, index: usize) {
        self.level.engravings.remove(index);
    }

    /// C: engrave.c:del_engr_at()
    pub fn del_engr_at(&mut self, x: i16, y: i16) {
        if let Some(index) = self.engr_at(x, y) {
            self.del_engr(index);
        }
    }

    /// Engraves `s` at (`x`, `y`), replacing any engraving there. A type of
    /// 0 or less picks a random one.
    /// C: engrave.c:make_engr_at()
    pub fn make_engr_at(
        &mut self,
        x: i16,
        y: i16,
        s: &str,
        pristine_s: Option<&str>,
        e_time: i64,
        e_type: i8,
    ) {
        if let Some(index) = self.engr_at(x, y) {
            self.del_engr(index);
        }
        let mut ep = Engraving {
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
            assert!(self.in_mklev, "exercise() is not ported yet");
            ep.guardobjects = true;
        }
        ep.kind = if e_type > 0 {
            e_type
        } else {
            self.rng.rnd(i32::from(N_ENGRAVE) - 1) as i8
        };
        self.level.engravings.insert(0, ep);
    }

    /// Wears away `cnt` characters of the engraving at (`x`, `y`).
    /// C: engrave.c:wipe_engr_at()
    pub fn wipe_engr_at(&mut self, x: i16, y: i16, mut cnt: i16, magical: bool) {
        let Some(index) = self.engr_at(x, y) else {
            return;
        };
        let ep = &self.level.engravings[index];
        // Headstones and some specially marked engravings are indelible.
        if ep.kind == HEADSTONE || ep.nowipeout {
            return;
        }
        if ep.kind != BURN || self.is_ice(x, y) || (magical && self.rng.rn2(2) == 0) {
            let kind = self.level.engravings[index].kind;
            if kind != DUST && kind != ENGR_BLOOD {
                cnt = if self.rng.rn2(1 + 50 / (i32::from(cnt) + 1)) != 0 {
                    0
                } else {
                    1
                };
            }
            let mut text = std::mem::take(&mut self.level.engravings[index].actual).into_bytes();
            self.wipeout_text(&mut text, i32::from(cnt), 0);
            // C advances its pointer past leading spaces.
            let start = text.iter().position(|&c| c != b' ').unwrap_or(text.len());
            let text = String::from_utf8_lossy(&text[start..]).into_owned();
            if text.is_empty() {
                self.del_engr(index);
            } else {
                let ep = &mut self.level.engravings[index];
                ep.actual = text;
                ep.actual_skip += start;
            }
        }
    }

    /// Degrades `cnt` characters of `engr`, randomly or, with a nonzero
    /// `seed`, reproducibly.
    /// C: engrave.c:wipeout_text()
    pub fn wipeout_text(&mut self, engr: &mut Vec<u8>, mut cnt: i32, mut seed: u32) {
        const BUFSZ: u32 = 256;
        let lth = engr.len();
        if lth != 0 && cnt > 0 {
            while cnt > 0 {
                cnt -= 1;
                // Pick the next character.
                let (nxt, use_rubout) = if seed == 0 {
                    let nxt = self.rng.rn2(lth as i32) as usize;
                    (nxt, self.rng.rn2(4))
                } else {
                    let nxt = seed as usize % lth;
                    seed = seed * 31 % (BUFSZ - 1);
                    (nxt, (seed & 3) as i32)
                };
                let s = engr[nxt];
                if s == b' ' {
                    continue;
                }
                // Rub out unreadable and small punctuation marks.
                if b"?.,'`-|_".contains(&s) {
                    engr[nxt] = b' ';
                    continue;
                }
                let rubout = (use_rubout != 0)
                    .then(|| RUBOUTS.iter().find(|(from, _)| *from == s))
                    .flatten();
                engr[nxt] = match rubout {
                    Some((_, to)) => {
                        let j = if seed == 0 {
                            self.rng.rn2(to.len() as i32) as usize
                        } else {
                            seed = seed * 31 % (BUFSZ - 1);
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
        while engr.last() == Some(&b' ') {
            engr.pop();
        }
    }
}

impl Game {
    /// Rubs out some of an engraving under the hero.
    /// C: engrave.c:u_wipe_engr()
    pub fn u_wipe_engr(&mut self, cnt: i32) {
        if self.can_reach_floor(true) {
            let (x, y) = (self.hero.position.x, self.hero.position.y);
            self.wipe_engr_at(x, y, cnt as i16, false);
        }
    }
}

impl Game {
    /// Tells the hero about an engraving at (`x`, `y`), and reads it.
    /// C: engrave.c:read_engr_at()
    pub fn read_engr_at(&mut self, x: i16, y: i16) {
        let Some(ep) = self.engr_at(x, y) else {
            return;
        };
        if self.level.engravings[ep].actual.is_empty() {
            return;
        }
        let eloc = self.surface(x, y);
        let blind = self.blind();
        let mut sensed = false;
        match self.level.engravings[ep].kind {
            DUST => {
                if !blind {
                    sensed = true;
                    let what = if self.is_ice(x, y) { "frost" } else { "dust" };
                    self.pline(&format!("Something is written here in the {what}."));
                }
            }
            ENGRAVE | HEADSTONE => {
                if !blind || self.can_reach_floor(true) {
                    sensed = true;
                    self.pline(&format!("Something is engraved here on the {eloc}."));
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
                    self.pline(&format!("Some text has been {how} into the {eloc} here."));
                }
            }
            MARK => {
                if !blind {
                    sensed = true;
                    self.pline(&format!("There's some graffiti on the {eloc} here."));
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
        // C: BUFSZ less "You feel the words: \"\"." and its NUL.
        const MAXELEN: usize = 256 - 24;
        let engr = &self.level.engravings[ep];
        let mut et = engr.actual.clone();
        if et.len() > MAXELEN {
            et.truncate(MAXELEN);
        }
        let elen = et.len();
        let last = et.as_bytes().last().copied();
        // Skip the period only for original punctuation, not a degraded
        // character.
        let endpunct = if elen < 2
            || !(engr
                .pristine
                .as_bytes()
                .get(engr.actual_skip + elen - 1)
                .copied()
                == last
                && last.is_some_and(|c| b".!?".contains(&c)))
        {
            "."
        } else {
            ""
        };
        let verb = if blind { "feel the words" } else { "read" };
        self.you(&format!("{verb}: \"{et}\"{endpunct}"));
        let engr = &mut self.level.engravings[ep];
        engr.remembered = engr.actual.clone();
        engr.eread = true;
        engr.erevealed = true;
        if self.context.run > 0 {
            self.nomul(0);
        }
    }

    /// What the hero would call the ground at (`x`, `y`).
    /// C: dungeon.c:surface()
    pub fn surface(&self, x: i16, y: i16) -> &'static str {
        use crate::level::Terrain;
        let levtyp = self.surface_at(x, y);
        assert!(
            !(self.u_at(x, y) && self.hero.uswallow),
            "an engulfer's surface is Phase 8.3"
        );
        assert!(!self.hallucination(), "hliquid() is not ported yet");
        let uz = self.hero.level;
        if matches!(levtyp, Terrain::Air | Terrain::Cloud) {
            if self.topology.is_named(uz, "water") {
                "air bubble"
            } else if levtyp == Terrain::Cloud {
                "cloud"
            } else {
                "air"
            }
        } else if self.is_pool(x, y) {
            if self.underwater() && !self.topology.is_named(uz, "water") {
                "bottom"
            } else {
                "water"
            }
        } else if self.is_ice(x, y) {
            "ice"
        } else if self.is_lava(x, y) {
            "lava"
        } else if self.terrain_at(x, y) == Terrain::DrawbridgeDown {
            "bridge"
        } else if levtyp == Terrain::Altar {
            "altar"
        } else if levtyp == Terrain::Grave {
            "headstone"
        } else if levtyp == Terrain::Fountain {
            "fountain"
        } else if self
            .level
            .stairs
            .iter()
            .any(|s| s.position == crate::level::Coord { x, y })
        {
            "stairs"
        } else if levtyp.is_wall() || levtyp == Terrain::SecretDoor {
            // The surface while passing through walls.
            "wall"
        } else if levtyp == Terrain::Door {
            // Even a closed door.
            "doorway"
        } else if levtyp.is_room() && !self.topology.is_named(uz, "earth") {
            "floor"
        } else {
            "ground"
        }
    }
}
