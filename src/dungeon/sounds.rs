// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from sounds.c, mon.c, mkroom.c, shk.c,
// timeout.c and spell.c. The Git history records each change and its date.
//
// Copyright (c) 1989 Janet Walz, Mike Threepoint
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) M. Stephenson 1988
// NetHack may be freely redistributed.  See license for details.

//! Background sounds (`sounds.c`): what the hero hears each turn from the
//! level's fountains, sinks and special rooms.
//! C: sounds.c

/// The sound library, which is none.
/// C: soundprocs
pub(crate) const SOUND_LIBRARY: &str = "nosound";

use crate::dungeon::level::{Coord, ROOM_OFFSET, RoomKind, Terrain};
use crate::game::{Game, MonsterId};
use crate::object::names::body_parts::{HAIR, HEAD, NECK};
use crate::object::names::grammar::verb_tense;
use crate::tables::ids::{MS_ANIMAL, PM_ORACLE, S_ANT};

impl Game {
    /// Whether monster `monster` is in a room of kind `kind`.
    /// C: sounds.c:mon_in_room()
    fn monster_in_room(&self, monster: MonsterId, kind: RoomKind) -> bool {
        let m = self.monsters.get(monster);
        let room = self
            .level
            .cell(Coord { x: m.x, y: m.y })
            .map_or(0, |c| c.room_no);
        room >= ROOM_OFFSET
            && self
                .level
                .room_by_c_index(usize::from(room - ROOM_OFFSET))
                .is_some_and(|r| r.kind == kind)
    }

    /// Lets the first monster that `sound` is right for make it; whether there
    /// was one.
    /// C: mon.c:get_iter_mons()
    pub(crate) fn monster_sounds(&mut self, sound: fn(&mut Self, MonsterId) -> bool) -> bool {
        self.monsters
            .monster_chain(self.level.monsters)
            .into_iter()
            .any(|m| {
                let monster = self.monsters.get(m);
                !monster.is_dead() && !monster.is_off_map() && sound(self, m)
            })
    }

    /// C: sounds.c:throne_mon_sound()
    fn throne_room_sounds(&mut self, monster: MonsterId) -> bool {
        let t = self.monster_type_of(monster);
        if !(self.monsters.get(monster).sleeping || t.is_lord() || t.is_prince())
            || t.is_animal()
            || !self.monster_in_room(monster, RoomKind::Court)
        {
            return false;
        }
        match self.rng.below(3) + i32::from(self.hallucination()) {
            0 => self.you_hear("the tones of courtly conversation."),
            1 => self.you_hear("a sceptre pounded in judgment."),
            2 => {
                let his = if self.flags.female { "her" } else { "his" };
                self.print_message(&format!("Someone shouts \"Off with {his} head!\""));
            }
            _ => self.you_hear("Queen Beruthiel's cats!"),
        }
        true
    }

    /// C: sounds.c:beehive_mon_sound()
    fn beehive_sounds(&mut self, monster: MonsterId) -> bool {
        let t = self.monster_type_of(monster);
        if t.symbol != S_ANT || !t.is_flyer() || !self.monster_in_room(monster, RoomKind::Beehive) {
            return false;
        }
        match self.rng.below(2) + i32::from(self.hallucination()) {
            0 => self.you_hear("a low buzzing."),
            1 => self.you_hear("an angry drone."),
            _ => {
                let bonnet = if self.worn.helmet.is_some() {
                    "bonnet"
                } else {
                    "(nonexistent) bonnet"
                };
                self.you_hear(&format!("bees in your {bonnet}!"));
            }
        }
        true
    }

    /// C: sounds.c:morgue_mon_sound()
    fn morgue_sounds(&mut self, monster: MonsterId) -> bool {
        let undead = self.monster_type_of(monster).is_undead()
            || self.monsters.get(monster).is_vampire_shapeshifter();
        if !undead || !self.monster_in_room(monster, RoomKind::Morgue) {
            return false;
        }
        let hair = self.body_part(HAIR);
        match self.rng.below(2) + i32::from(self.hallucination()) {
            0 => self.you("suddenly realize it is unnaturally quiet."),
            1 => {
                let neck = self.body_part(NECK);
                let stand = verb_tense(Some(hair), "stand");
                self.print_message_the(&format!("{hair} on the back of your {neck} {stand} up."));
            }
            _ => {
                let head = self.body_part(HEAD);
                let seem = verb_tense(Some(hair), "seem");
                self.print_message_the(&format!("{hair} on your {head} {seem} to stand up."));
            }
        }
        true
    }

    /// C: sounds.c:zoo_mon_sound()
    fn zoo_sounds(&mut self, monster: MonsterId) -> bool {
        if !(self.monsters.get(monster).sleeping || self.monster_type_of(monster).is_animal())
            || !self.monster_in_room(monster, RoomKind::Zoo)
        {
            return false;
        }
        const ZOO_MSG: [&str; 3] = [
            "a sound reminiscent of an elephant stepping on a peanut.",
            "a sound reminiscent of a seal barking.",
            "Doctor Dolittle!",
        ];
        let i = self.rng.below(2) as usize + usize::from(self.hallucination());
        self.you_hear(ZOO_MSG[i]);
        true
    }

    /// C: sounds.c:temple_priest_sound()
    fn temple_sounds(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        if !m.is_priest || m.is_helpless() || !self.in_his_temple(monster) {
            return false;
        }
        let memory = m
            .extensions
            .as_ref()
            .and_then(|x| x.priest.as_ref())
            .expect("a priest has one");
        let (altar, room, alignment) = (
            memory.shrine_position,
            memory.shrine_room,
            memory.shrine_alignment,
        );
        let rooms = self.hero.rooms;
        // Hero must be outside this temple.
        if i64::from(self.temple_occupied(&rooms)) == i64::from(room) {
            return false;
        }
        // What it takes: a priest who can speak, or not seeing the altar.
        const TEMPLE_MSG: [(bool, bool, &str); 4] = [
            (true, false, "someone praising "),
            (true, false, "someone beseeching "),
            (false, true, "an animal carcass being offered in sacrifice."),
            (true, false, "a strident plea for donations."),
        ];
        let choices = 3 + i32::from(self.hallucination());
        let speechless = self.monster_type_of(monster).sound <= MS_ANIMAL;
        let in_sight =
            self.can_see_monster(monster) || self.vision.can_see_location(altar.x, altar.y);
        let mut message = "";
        for _ in 0..50 {
            let (speech, unseen, text) = TEMPLE_MSG[self.rng.below(choices) as usize];
            message = text;
            if !(speech && speechless) && !(unseen && in_sight) {
                break; // It is acceptable.
            }
        }
        if message.ends_with(' ') {
            let hallucinating = self.hallucination();
            let god = self.god_name_perhaps_hallucinated(alignment, hallucinating);
            self.you_hear(&format!("{message}{god}."));
        } else {
            self.you_hear(message);
        }
        true
    }

    /// C: sounds.c:oracle_sound()
    fn oracle_sounds(&mut self, monster: MonsterId) -> bool {
        if self.monsters.get(monster).species != PM_ORACLE {
            return false;
        }
        // Don't produce silly effects when she's clearly visible.
        if self.hallucination() || !self.can_see_monster(monster) {
            const ORACLE_MSG: [&str; 5] = [
                "a strange wind.",     // Jupiter at Dodona
                "convulsive ravings.", // Apollo at Delphi
                "snoring snakes.",     // Aesculapius at Epidaurus
                "someone say \"No more woodchucks!\"",
                "a loud ZOT!", // Both rec.humor.oracle
            ];
            let i = self.rng.below(3) as usize + 2 * usize::from(self.hallucination());
            self.you_hear(ORACLE_MSG[i]);
        }
        true
    }

    /// The sounds of a barracks with sleeping or many soldiers; whether there
    /// were any.
    /// C: sounds.c:dosounds()
    fn barracks_sounds(&mut self) -> bool {
        let mut awake = 0;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if m.is_dead()
                || !self.monster_type_of(monster).is_mercenary()
                || !self.monster_in_room(monster, RoomKind::Barracks)
            {
                continue;
            }
            // Sleeping implies not-yet-disturbed (usually).
            if !m.sleeping {
                awake += 1;
                if awake <= 5 {
                    continue;
                }
            }
            const BARRACKS_MSG: [&str; 4] = [
                "blades being honed.",
                "loud snoring.",
                "dice being thrown.",
                "General MacArthur!",
            ];
            let i = self.rng.below(3) as usize + usize::from(self.hallucination());
            self.you_hear(BARRACKS_MSG[i]);
            return true;
        }
        false
    }

    /// Gives the level's ambient sounds.
    /// C: sounds.c:dosounds()
    pub(crate) fn ambient_sounds(&mut self) {
        if self.deaf() || !self.flags.acoustics || self.hero.swallowed || self.underwater() {
            return;
        }
        let hallucinating = usize::from(self.hallucination());
        if self.level.fountain_count != 0 && self.rng.below(400) == 0 {
            const FOUNTAIN_MSG: [&str; 4] = [
                "bubbling water.",
                "water falling on coins.",
                "the splashing of a naiad.",
                "a soda fountain!",
            ];
            let i = self.rng.below(3) as usize + hallucinating;
            self.you_hear(FOUNTAIN_MSG[i]);
        }
        if self.level.sink_count != 0 && self.rng.below(300) == 0 {
            const SINK_MSG: [&str; 3] =
                ["a slow drip.", "a gurgling noise.", "dishes being washed!"];
            let i = self.rng.below(2) as usize + hallucinating;
            self.you_hear(SINK_MSG[i]);
        }
        if self.level.has_court
            && self.rng.below(200) == 0
            && self.monster_sounds(Self::throne_room_sounds)
        {
            return;
        }
        if self.level.has_swamp && self.rng.below(200) == 0 {
            const SWAMP_MSG: [&str; 3] =
                ["hear mosquitoes!", "smell marsh gas!", "hear Donald Duck!"];
            let i = self.rng.below(2) as usize + hallucinating;
            self.you(SWAMP_MSG[i]);
            return;
        }
        if self.level.has_vault && self.rng.below(200) == 0 {
            let Some(vault) = self.search_special(Some(RoomKind::Vault)) else {
                // Strange...
                self.level.has_vault = false;
                return;
            };
            if self.guard_is_heard() {
                match self.rng.below(2) as usize + hallucinating {
                    1 => {
                        let room = self
                            .level
                            .room_by_c_index(vault)
                            .expect("search_special() found it");
                        let (low_x, high_x, low_y, high_y) =
                            (room.low_x, room.high_x, room.low_y, room.high_y);
                        let mut gold_in_vault = false;
                        for room_x in low_x..=high_x {
                            for room_y in low_y..=high_y {
                                if self.gold_at(room_x, room_y).is_some() {
                                    gold_in_vault = true;
                                }
                            }
                        }
                        let hero_rooms = self.hero.rooms;
                        if i32::from(self.vault_occupied(&hero_rooms))
                            != vault as i32 + i32::from(ROOM_OFFSET)
                        {
                            if gold_in_vault {
                                self.you_hear(if hallucinating == 0 {
                                    "someone counting gold coins."
                                } else {
                                    "the quarterback calling the play."
                                });
                            } else {
                                self.you_hear("someone searching.");
                            }
                        } else {
                            self.you_hear("the footsteps of a guard on patrol.");
                        }
                    }
                    0 => self.you_hear("the footsteps of a guard on patrol."),
                    _ => self.you_hear("Ebenezer Scrooge!"),
                }
            }
            return;
        }
        if self.level.has_beehive
            && self.rng.below(200) == 0
            && self.monster_sounds(Self::beehive_sounds)
        {
            return;
        }
        if self.level.has_morgue
            && self.rng.below(200) == 0
            && self.monster_sounds(Self::morgue_sounds)
        {
            return;
        }
        if self.level.has_barracks && self.rng.below(200) == 0 && self.barracks_sounds() {
            return;
        }
        if self.level.has_zoo && self.rng.below(200) == 0 && self.monster_sounds(Self::zoo_sounds) {
            return;
        }
        if self.level.has_shop && self.rng.below(200) == 0 {
            if self.search_special(None).is_none() {
                // Strange...
                self.level.has_shop = false;
                return;
            }
            self.shop_sounds();
            return;
        }
        let hero_level = self.hero.level;
        if self.level.has_temple
            && self.rng.below(200) == 0
            && !(self.topology.is_named(hero_level, "astral")
                || self.topology.is_named(hero_level, "sanctum"))
            && self.monster_sounds(Self::temple_sounds)
        {
            return;
        }
        if self.topology.is_named(hero_level, "oracle") && self.rng.below(400) == 0 {
            self.monster_sounds(Self::oracle_sounds);
        }
    }

    /// The C index of the first room of kind `kind`, or of any shop with
    /// `None`.
    /// C: mkroom.c:search_special()
    /// C macro: mkroom.h:ANY_SHOP
    pub(crate) fn search_special(&self, kind: Option<RoomKind>) -> Option<usize> {
        let matches = |k: RoomKind| match kind {
            Some(kind) => k == kind,
            None => k >= RoomKind::Shop,
        };
        let rooms = self.level.rooms.len();
        (0..rooms)
            .find(|&i| {
                self.level
                    .room_by_c_index(i)
                    .is_some_and(|r| matches(r.kind))
            })
            .or_else(|| {
                self.level
                    .subrooms
                    .iter()
                    .position(|r| matches(r.kind))
                    .map(|i| crate::dungeon::level::SUBROOM_BASE + i)
            })
    }
}

impl Game {
    /// Noises from a tended shop the hero isn't in.
    /// C: sounds.c:dosounds()
    /// C: shk.c:tended_shop()
    /// C: shk.c:noisy_shop()
    fn shop_sounds(&mut self) {
        const NOISES: [&str; 3] = [
            "someone cursing shoplifters.",
            "the chime of a cash register.",
            "Neiman and Marcus arguing!",
        ];
        let Some(room) = self.search_special(None) else {
            return;
        };
        let room = room as u8 + crate::dungeon::level::ROOM_OFFSET;
        let Some(shopkeeper) = self
            .shop_resident(room)
            .filter(|&shopkeeper| self.in_his_shop(shopkeeper))
        else {
            return;
        };
        if self.hero_shops().contains(&room) {
            return;
        }
        let noise = self.rng.below(2) as usize + usize::from(self.hallucination());
        self.you_hear(NOISES[noise]);
        let m = self.monsters.get(shopkeeper);
        let (x, y) = (m.x, m.y);
        self.wake_monsters_near(x, y, 11 * 11);
    }

    /// Lightning on a stormy level (the Plane of Air).
    /// C: timeout.c:do_storms()
    pub(crate) fn do_storms(&mut self) {
        if !self.level.stormy || self.rng.below(8) != 0 {
            return;
        }
        // The number of strikes is 8 - log2(strikes).
        let mut strikes = self.rng.roll(64);
        while strikes <= 64 {
            let mut tries = 0;
            let from = loop {
                let x = self.rng.roll(crate::dungeon::level::COLNO as i32 - 1) as i16;
                let y = self.rng.below(crate::dungeon::level::ROWNO as i32) as i16;
                tries += 1;
                if tries >= 100 {
                    break None;
                } else if self.terrain_at(x, y) == Terrain::Cloud {
                    break Some(Coord { x, y });
                }
            };
            if let Some(from) = from {
                let dx = self.rng.below(3) - 1;
                let dy = self.rng.below(3) - 1;
                if dx != 0 || dy != 0 {
                    self.ray_flies(crate::combat::rays::Ray {
                        kind: -15, // A monster's lightning bolt.
                        dice: 8,
                        from,
                        direction: (dx, dy),
                        report_hits: true,
                        report_misses: false,
                        misses: false,
                        shooter: None, // Unspecified attacker.
                        from_horn: false,
                    });
                }
            }
            strikes *= 2;
        }
        let here = self.hero.position;
        if self.terrain_at(here.x, here.y) == Terrain::Cloud {
            // Inside a cloud during a thunderstorm is deafening. Even if
            // already deaf, we sense the thunder's vibrations.
            self.print_message("Kaboom!!!  Boom!!  Boom!!");
            let turns = self.rng.range(20, 30);
            self.increment_intrinsic_timeout(crate::tables::ids::DEAF, turns.into());
            self.display_state.update_status = true;
            if !self.hero.invulnerable {
                self.stop_occupation();
                self.set_multi_turn(-3);
                self.loop_state.multi_reason = Some("hiding from thunderstorm".to_owned());
                self.loop_state.can_move_message = None;
            }
        } else {
            self.you_hear("a rumbling noise.");
        }
    }

    /// Spell knowledge fades a turn.
    /// C: spell.c:age_spells()
    pub(crate) fn age_spells(&mut self) {
        for spell in self
            .spellbook
            .iter_mut()
            .take(crate::hero::new_hero::MAXSPELL)
            .take_while(|s| s.id != crate::hero::new_hero::NO_SPELL)
        {
            if spell.retention != 0 {
                spell.retention -= 1;
            }
        }
    }
}
