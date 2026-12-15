//! Background sounds (`sounds.c`): what the hero hears each turn from the
//! level's fountains, sinks and special rooms.

use crate::game::{Game, MonsterId};
use crate::level::{Coord, ROOM_OFFSET, RoomKind};
use crate::object_names::{HAIR, HEAD, NECK, verb_tense};
use crate::tables::ids::{MS_ANIMAL, PM_ORACLE, S_ANT};

impl Game {
    /// C: vault.c:vault_occupied()
    pub fn vault_occupied(&self, rooms: &crate::hero_movement::RoomString) -> u8 {
        rooms
            .iter()
            .take_while(|&&c| c != 0)
            .copied()
            .find(|&c| {
                self.level
                    .room_by_c_index(usize::from(c - ROOM_OFFSET))
                    .is_some_and(|room| room.kind == RoomKind::Vault)
            })
            .unwrap_or(0)
    }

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
    fn monster_sounds(&mut self, sound: fn(&mut Self, MonsterId) -> bool) -> bool {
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
    pub fn ambient_sounds(&mut self) {
        if self.deaf() || !self.flags.acoustics || self.hero.swallowed || self.underwater() {
            return;
        }
        let hallu = usize::from(self.hallucination());
        if self.level.fountain_count != 0 && self.rng.below(400) == 0 {
            const FOUNTAIN_MSG: [&str; 4] = [
                "bubbling water.",
                "water falling on coins.",
                "the splashing of a naiad.",
                "a soda fountain!",
            ];
            let i = self.rng.below(3) as usize + hallu;
            self.you_hear(FOUNTAIN_MSG[i]);
        }
        if self.level.sink_count != 0 && self.rng.below(300) == 0 {
            const SINK_MSG: [&str; 3] =
                ["a slow drip.", "a gurgling noise.", "dishes being washed!"];
            let i = self.rng.below(2) as usize + hallu;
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
            let i = self.rng.below(2) as usize + hallu;
            self.you(SWAMP_MSG[i]);
            return;
        }
        if self.level.has_vault && self.rng.below(200) == 0 {
            let Some(vault) = self.search_special(Some(RoomKind::Vault)) else {
                // Strange...
                self.level.has_vault = false;
                return;
            };
            // C: vault.c:gd_sound(); no guard exists until Phase 8.6.
            let urooms = self.hero.rooms;
            if self.vault_occupied(&urooms) == 0 {
                // C: findgd()
                let guards = [self.level.monsters, self.migrating_monsters]
                    .into_iter()
                    .flat_map(|head| self.monsters.monster_chain(head))
                    .any(|m| self.monsters.get(m).is_guard);
                assert!(!guards, "finding the vault's guard (findgd()) is Phase 8.6");
                match self.rng.below(2) as usize + hallu {
                    1 => {
                        let room = self
                            .level
                            .room_by_c_index(vault)
                            .expect("search_special() found it");
                        let (lx, hx, ly, hy) = (room.low_x, room.high_x, room.low_y, room.high_y);
                        let mut gold_in_vault = false;
                        for vx in lx..=hx {
                            for vy in ly..=hy {
                                if self.g_at(vx, vy).is_some() {
                                    gold_in_vault = true;
                                }
                            }
                        }
                        let urooms = self.hero.rooms;
                        if i32::from(self.vault_occupied(&urooms))
                            != vault as i32 + i32::from(ROOM_OFFSET)
                        {
                            if gold_in_vault {
                                self.you_hear(if hallu == 0 {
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
        let uz = self.hero.level;
        if self.level.has_temple
            && self.rng.below(200) == 0
            && !(self.topology.is_named(uz, "astral") || self.topology.is_named(uz, "sanctum"))
            && self.monster_sounds(Self::temple_sounds)
        {
            return;
        }
        if self.topology.is_named(uz, "oracle") && self.rng.below(400) == 0 {
            self.monster_sounds(Self::oracle_sounds);
        }
    }

    /// The C index of the first room of kind `kind`, or of any shop with
    /// `None` (C `ANY_SHOP`).
    /// C: mkroom.c:search_special()
    pub fn search_special(&self, kind: Option<RoomKind>) -> Option<usize> {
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
                    .map(|i| crate::level::SUBROOM_BASE + i)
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
        let room = room as u8 + crate::level::ROOM_OFFSET;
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
    pub fn do_storms(&mut self) {
        if !self.level.stormy || self.rng.below(8) != 0 {
            return;
        }
        panic!("thunderstorms are Phase 9");
    }

    /// The Master Key of Thievery, wielded bare-handed, warns of traps.
    /// C: artifact.c:mkot_trap_warn()
    pub fn master_key_trap_warning(&mut self) {
        let wields_mkot = self.worn.weapon.is_some_and(|w| {
            i16::from(self.objects.get(w).artifact)
                == crate::tables::ids::ART_MASTER_KEY_OF_THIEVERY
        });
        assert!(
            !(self.worn.gloves.is_none() && wields_mkot),
            "the Master Key's trap warning is Phase 9.3"
        );
        self.loop_state.master_key_trap_warn_count = 0;
    }

    /// Spell knowledge fades a turn.
    /// C: spell.c:age_spells()
    pub fn age_spells(&mut self) {
        for spell in self
            .spellbook
            .iter_mut()
            .take(crate::new_hero::MAXSPELL)
            .take_while(|s| s.id != crate::new_hero::NO_SPELL)
        {
            if spell.retention != 0 {
                spell.retention -= 1;
            }
        }
    }

    /// Counts the hero's turns in a vault, and sends a guard after a
    /// while.
    /// C: vault.c:invault()
    pub fn in_vault(&mut self) {
        let urooms = self.hero.rooms;
        let vaultroom = self.vault_occupied(&urooms);
        if vaultroom == 0 {
            self.hero.vault_turns = 0;
            return;
        }
        panic!("the vault guard (invault()) is Phase 8.6");
    }
}
