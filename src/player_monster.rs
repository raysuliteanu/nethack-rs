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
    /// Makes a player monster of role `ptr` at (`x`, `y`) with a role's
    /// weapon and a few useful items. The level loader never asks for
    /// the endgame's special ones (C `special`), with their names,
    /// fake Amulets, armor and riches.
    /// C: mplayer.c:mk_mplayer()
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
        let m_lev = self.rng.rnd(16);
        let hp = self.rng.d(m_lev, 10) + 30;
        let m = self.monsters.get_mut(monster);
        m.level = m_lev as u8;
        (m.hit_points, m.max_hit_points) = (hp, hp);
        m.peaceful = false;
        // Peaceful may have changed again.
        self.set_malign(monster);

        // Default equipment, much of it overridden below; armor is
        // only worn by the special ones.
        let mut weapon = if self.rng.rn2(2) == 0 {
            LONG_SWORD
        } else {
            self.rnd_class(SPEAR, BULLWHIP)
        };
        let _armor = self.rnd_class(GRAY_DRAGON_SCALE_MAIL, YELLOW_DRAGON_SCALE_MAIL);
        let _cloak = if self.rng.rn2(8) == 0 {
            STRANGE_OBJECT
        } else {
            self.rnd_class(OILSKIN_CLOAK, CLOAK_OF_DISPLACEMENT)
        };
        let _helm = if self.rng.rn2(8) == 0 {
            STRANGE_OBJECT
        } else {
            self.rnd_class(ELVEN_LEATHER_HELM, HELM_OF_TELEPATHY)
        };
        let _shield = if self.rng.rn2(8) == 0 {
            STRANGE_OBJECT
        } else {
            self.rnd_class(ELVEN_SHIELD, SHIELD_OF_REFLECTION)
        };
        // The role's choices; those of armor only draw numbers here.
        match monster_type {
            PM_ARCHEOLOGIST => {
                if self.rng.rn2(2) != 0 {
                    weapon = BULLWHIP;
                }
            }
            PM_BARBARIAN => {
                if self.rng.rn2(2) != 0 {
                    weapon = if self.rng.rn2(2) != 0 {
                        TWO_HANDED_SWORD
                    } else {
                        BATTLE_AXE
                    };
                }
                if self.rng.rn2(2) != 0 {
                    self.rnd_class(PLATE_MAIL, CHAIN_MAIL);
                }
            }
            PM_CAVE_DWELLER => {
                if self.rng.rn2(4) != 0 {
                    weapon = MACE;
                } else if self.rng.rn2(2) != 0 {
                    weapon = CLUB;
                }
            }
            PM_HEALER => {
                if self.rng.rn2(4) != 0 {
                    weapon = QUARTERSTAFF;
                } else if self.rng.rn2(2) != 0 {
                    weapon = if self.rng.rn2(2) != 0 {
                        UNICORN_HORN
                    } else {
                        SCALPEL
                    };
                }
                if self.rng.rn2(4) != 0 {
                    self.rng.rn2(2);
                }
                self.rng.rn2(2);
            }
            PM_KNIGHT => {
                if self.rng.rn2(4) != 0 {
                    weapon = LONG_SWORD;
                }
                if self.rng.rn2(2) != 0 {
                    self.rnd_class(PLATE_MAIL, CHAIN_MAIL);
                }
            }
            PM_MONK => {
                weapon = if self.rng.rn2(3) == 0 {
                    SHURIKEN
                } else {
                    STRANGE_OBJECT
                };
                self.rng.rn2(2);
            }
            PM_CLERIC => {
                if self.rng.rn2(2) != 0 {
                    weapon = MACE;
                }
                if self.rng.rn2(2) != 0 {
                    self.rnd_class(PLATE_MAIL, CHAIN_MAIL);
                }
                self.rng.rn2(4);
                if self.rng.rn2(4) != 0 {
                    self.rng.rn2(2);
                }
                self.rng.rn2(2);
            }
            PM_RANGER => {
                if self.rng.rn2(2) != 0 {
                    weapon = ELVEN_DAGGER;
                }
            }
            PM_ROGUE => {
                if self.rng.rn2(2) != 0 {
                    weapon = if self.rng.rn2(2) != 0 {
                        SHORT_SWORD
                    } else {
                        ORCISH_DAGGER
                    };
                }
            }
            PM_SAMURAI => {
                if self.rng.rn2(2) != 0 {
                    weapon = KATANA;
                }
            }
            PM_TOURIST => {}
            PM_VALKYRIE => {
                if self.rng.rn2(2) != 0 {
                    weapon = WAR_HAMMER;
                }
                if self.rng.rn2(2) != 0 {
                    self.rnd_class(PLATE_MAIL, CHAIN_MAIL);
                }
            }
            PM_WIZARD => {
                if self.rng.rn2(4) != 0 {
                    weapon = if self.rng.rn2(2) != 0 {
                        QUARTERSTAFF
                    } else {
                        ATHAME
                    };
                }
                if self.rng.rn2(2) != 0 {
                    self.rng.rn2(2);
                }
                self.rng.rn2(4);
            }
            _ => unreachable!("is_mplayer() admits only the roles"),
        }
        if weapon != STRANGE_OBJECT {
            let object = self.make_object(weapon, true, false);
            let spe = self.rng.rn2(4) as i8;
            let o = self.objects.get_mut(object);
            (o.erosion, o.corrosion) = (0, 0);
            o.special = spe;
            if self.rng.rn2(3) == 0 {
                self.objects.get_mut(object).erodeproof = true;
            } else if self.rng.rn2(2) == 0 {
                self.objects.get_mut(object).greased = true;
            }
            // Usually more of a stackable weapon.
            let o = self.objects.get(object);
            let class = &self.object_types.types[o.kind as usize];
            if class.merge && o.artifact == 0 && RWEP.contains(&o.kind) {
                // C: obj.h:is_spear()
                let spear = o.class == WEAPON_CLASS && class.subtype == P_SPEAR;
                let more = self.rng.rn2(if spear { 4 } else { 8 });
                self.objects.get_mut(object).quantity += i64::from(more);
            }
            let owt = self.weight(object) as u32;
            self.objects.get_mut(object).weight = owt;
            // Player monsters know better than to overenchant Magicbane.
            if self.objects.get(object).artifact == ART_MAGICBANE as i8 {
                let spe = self.rng.rnd(4) as i8;
                self.objects.get_mut(object).special = spe;
            }
            self.monster_pick_up(monster, object);
        }
        for pick in [
            Game::rnd_offensive_item,
            Game::rnd_defensive_item,
            Game::random_misc_item,
        ] {
            let quan = self.rng.rnd(3);
            for _ in 0..quan {
                let object_type = pick(self, monster);
                self.give_monster_object(monster, object_type);
            }
        }
        Some(monster)
    }
}
