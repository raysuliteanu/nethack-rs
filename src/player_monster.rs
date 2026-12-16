//! Player monsters: monsters of the hero's roles, as quest levels place.
//!
//! C: mplayer.c

use crate::game::{Game, MonsterId};
use crate::tables::ids::*;

/// C `weapon.c:rwep[]`: the weapons a monster may throw.
const RWEP: [i16; 24] = [
    DWARVISH_SPEAR,
    SILVER_SPEAR,
    ELVEN_SPEAR,
    SPEAR,
    ORCISH_SPEAR,
    JAVELIN,
    SHURIKEN,
    YA,
    SILVER_ARROW,
    ELVEN_ARROW,
    ARROW,
    ORCISH_ARROW,
    CROSSBOW_BOLT,
    SILVER_DAGGER,
    ELVEN_DAGGER,
    DAGGER,
    ORCISH_DAGGER,
    KNIFE,
    FLINT,
    ROCK,
    LOADSTONE,
    LUCKSTONE,
    DART,
    CREAM_PIE,
];

impl Game {
    /// Makes a player monster of role `monster_type` at (`x`, `y`) with a role's
    /// weapon and a few useful items. The level loader never asks for
    /// the endgame's special ones (C `special`), with their names,
    /// fake Amulets, armor and riches.
    /// C: mplayer.c:mk_mplayer()
    /// C macro: obj.h:is_spear()
    pub(crate) fn make_player_monster(
        &mut self,
        monster_type: i16,
        x: i16,
        y: i16,
    ) -> Option<MonsterId> {
        if !self.monster_types[monster_type as usize].is_player_monster() {
            return None;
        }
        if let Some(m) = self.monster_at_position(x, y) {
            // Insurance.
            self.relocate_monster(m);
        }
        let monster = self.make_monster(Some(monster_type), x, y, NO_MM_FLAGS)?;
        let level = self.rng.roll(16);
        let hit_points = self.rng.dice(level, 10) + 30;
        let m = self.monsters.get_mut(monster);
        m.level = level as u8;
        (m.hit_points, m.max_hit_points) = (hit_points, hit_points);
        m.peaceful = false;
        // Peaceful may have changed again.
        self.set_malign(monster);

        // Default equipment, much of it overridden below; armor is
        // only worn by the special ones.
        let mut weapon = if self.rng.below(2) == 0 {
            LONG_SWORD
        } else {
            self.random_type_in_range(SPEAR, BULLWHIP)
        };
        let _armor = self.random_type_in_range(GRAY_DRAGON_SCALE_MAIL, YELLOW_DRAGON_SCALE_MAIL);
        let _cloak = if self.rng.below(8) == 0 {
            STRANGE_OBJECT
        } else {
            self.random_type_in_range(OILSKIN_CLOAK, CLOAK_OF_DISPLACEMENT)
        };
        let _helm = if self.rng.below(8) == 0 {
            STRANGE_OBJECT
        } else {
            self.random_type_in_range(ELVEN_LEATHER_HELM, HELM_OF_TELEPATHY)
        };
        let _shield = if self.rng.below(8) == 0 {
            STRANGE_OBJECT
        } else {
            self.random_type_in_range(ELVEN_SHIELD, SHIELD_OF_REFLECTION)
        };
        // The role's choices; those of armor only draw numbers here.
        match monster_type {
            PM_ARCHEOLOGIST => {
                if self.rng.below(2) != 0 {
                    weapon = BULLWHIP;
                }
            }
            PM_BARBARIAN => {
                if self.rng.below(2) != 0 {
                    weapon = if self.rng.below(2) != 0 {
                        TWO_HANDED_SWORD
                    } else {
                        BATTLE_AXE
                    };
                }
                if self.rng.below(2) != 0 {
                    self.random_type_in_range(PLATE_MAIL, CHAIN_MAIL);
                }
            }
            PM_CAVE_DWELLER => {
                if self.rng.below(4) != 0 {
                    weapon = MACE;
                } else if self.rng.below(2) != 0 {
                    weapon = CLUB;
                }
            }
            PM_HEALER => {
                if self.rng.below(4) != 0 {
                    weapon = QUARTERSTAFF;
                } else if self.rng.below(2) != 0 {
                    weapon = if self.rng.below(2) != 0 {
                        UNICORN_HORN
                    } else {
                        SCALPEL
                    };
                }
                if self.rng.below(4) != 0 {
                    self.rng.below(2);
                }
                self.rng.below(2);
            }
            PM_KNIGHT => {
                if self.rng.below(4) != 0 {
                    weapon = LONG_SWORD;
                }
                if self.rng.below(2) != 0 {
                    self.random_type_in_range(PLATE_MAIL, CHAIN_MAIL);
                }
            }
            PM_MONK => {
                weapon = if self.rng.below(3) == 0 {
                    SHURIKEN
                } else {
                    STRANGE_OBJECT
                };
                self.rng.below(2);
            }
            PM_CLERIC => {
                if self.rng.below(2) != 0 {
                    weapon = MACE;
                }
                if self.rng.below(2) != 0 {
                    self.random_type_in_range(PLATE_MAIL, CHAIN_MAIL);
                }
                self.rng.below(4);
                if self.rng.below(4) != 0 {
                    self.rng.below(2);
                }
                self.rng.below(2);
            }
            PM_RANGER => {
                if self.rng.below(2) != 0 {
                    weapon = ELVEN_DAGGER;
                }
            }
            PM_ROGUE => {
                if self.rng.below(2) != 0 {
                    weapon = if self.rng.below(2) != 0 {
                        SHORT_SWORD
                    } else {
                        ORCISH_DAGGER
                    };
                }
            }
            PM_SAMURAI => {
                if self.rng.below(2) != 0 {
                    weapon = KATANA;
                }
            }
            PM_TOURIST => {}
            PM_VALKYRIE => {
                if self.rng.below(2) != 0 {
                    weapon = WAR_HAMMER;
                }
                if self.rng.below(2) != 0 {
                    self.random_type_in_range(PLATE_MAIL, CHAIN_MAIL);
                }
            }
            PM_WIZARD => {
                if self.rng.below(4) != 0 {
                    weapon = if self.rng.below(2) != 0 {
                        QUARTERSTAFF
                    } else {
                        ATHAME
                    };
                }
                if self.rng.below(2) != 0 {
                    self.rng.below(2);
                }
                self.rng.below(4);
            }
            _ => unreachable!("is_mplayer() admits only the roles"),
        }
        if weapon != STRANGE_OBJECT {
            let object = self.make_object(weapon, true, false);
            let special = self.rng.below(4) as i8;
            let o = self.objects.get_mut(object);
            (o.erosion, o.corrosion) = (0, 0);
            o.special = special;
            if self.rng.below(3) == 0 {
                self.objects.get_mut(object).erosion_proof = true;
            } else if self.rng.below(2) == 0 {
                self.objects.get_mut(object).greased = true;
            }
            // Usually more of a stackable weapon.
            let o = self.objects.get(object);
            let class = &self.object_types.types[o.kind as usize];
            if class.merge && o.artifact == 0 && RWEP.contains(&o.kind) {
                let spear = o.class == WEAPON_CLASS && class.subtype == P_SPEAR;
                let more = self.rng.below(if spear { 4 } else { 8 });
                self.objects.get_mut(object).quantity += i64::from(more);
            }
            let weight = self.weight(object) as u32;
            self.objects.get_mut(object).weight = weight;
            // Player monsters know better than to overenchant Magicbane.
            if self.objects.get(object).artifact == ART_MAGICBANE as i8 {
                let special = self.rng.roll(4) as i8;
                self.objects.get_mut(object).special = special;
            }
            self.monster_pick_up(monster, object);
        }
        for pick in [
            Game::random_offensive_item,
            Game::random_defensive_item,
            Game::random_misc_item,
        ] {
            let quantity = self.rng.roll(3);
            for _ in 0..quantity {
                let object_type = pick(self, monster);
                self.give_monster_object(monster, object_type);
            }
        }
        Some(monster)
    }
}
