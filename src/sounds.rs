//! Background sounds (`sounds.c`): what the hero hears each turn from the
//! level's fountains, sinks and special rooms. Monster sounds and chatting
//! are Phase 9.3.

use crate::game::Game;
use crate::level::{ROOM_OFFSET, RoomKind};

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

    /// Whether any special room's monsters make a sound; the level has
    /// no monsters until Phase 8.
    /// C: mon.c:get_iter_mons()
    fn iterated_monster_sound(&self) -> bool {
        assert!(
            self.level.monsters.is_none(),
            "monster sounds are Phase 9.3"
        );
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
        if self.level.has_court && self.rng.below(200) == 0 && self.iterated_monster_sound() {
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
        if self.level.has_beehive && self.rng.below(200) == 0 && self.iterated_monster_sound() {
            return;
        }
        if self.level.has_morgue && self.rng.below(200) == 0 && self.iterated_monster_sound() {
            return;
        }
        if self.level.has_barracks && self.rng.below(200) == 0 {
            assert!(
                self.level.monsters.is_none(),
                "barracks sounds are Phase 9.3"
            );
        }
        if self.level.has_zoo && self.rng.below(200) == 0 && self.iterated_monster_sound() {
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
            && self.iterated_monster_sound()
        {
            return;
        }
        if self.topology.is_named(uz, "oracle") && self.rng.below(400) == 0 {
            self.iterated_monster_sound();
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
