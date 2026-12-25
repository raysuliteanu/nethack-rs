// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mplayer.c. The Git history records each
// change and its date.
//
// Copyright (c) Michael Allison, 2023.
// Copyright (c) Izchak Miller, 1992.
// NetHack may be freely redistributed.  See license for details.

//! Player monsters: monsters of the hero's roles, as quest levels place.
//!
//! C: mplayer.c

use crate::game::{Game, MonsterId};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// Whose names player monsters in the endgame bear.
/// C: developers
const DEVELOPERS: [&str; 58] = [
    "Alex", "Dave", "Dean", "Derek", "Eric", "Izchak", "Janet", "Jessie", "Ken", "Kevin",
    "Michael", "Mike", "Pasi", "Pat", "Patric", "Paul", "Sean", "Steve", "Timo", "Warwick", "Bill",
    "Eric", "Keizo", "Ken", "Kevin", "Michael", "Mike", "Paul", "Stephen", "Steve", "Timo",
    "Yitzhak", "Andy", "Gregg", "Janne", "Keni", "Mike", "Olaf", "Richard", "Andy", "Chris",
    "Dean", "Jon", "Jonathan", "Kevin", "Wang", "Eric", "Marvin", "Warwick", "Alex", "Dion",
    "Michael", "Helge", "Ron", "Timo", "Joshua", "Pat", "",
];

/// C `weapon.c:rwep[]`: the weapons a monster may throw.
const RWEP: [ObjectTypeId; 24] = [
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
    /// weapon and a few useful items. The endgame's `special` ones have
    /// names, fake Amulets, armor and riches.
    /// C: mplayer.c:mk_mplayer()
    /// C macro: obj.h:is_spear()
    pub(crate) fn make_player_monster(
        &mut self,
        monster_type: Species,
        x: i16,
        y: i16,
        special: bool,
    ) -> Option<MonsterId> {
        if !self.catalog.monster_types[monster_type.index()].is_player_monster() {
            return None;
        }
        if let Some(m) = self.level.monster_at_position(x, y) {
            // Insurance.
            self.relocate_monster(m);
        }
        let special = special && self.topology.in_endgame(self.hero.level);
        let flags = if special { MM_NOMSG } else { NO_MM_FLAGS };
        let monster = self.make_monster(Some(monster_type), Coord { x, y }, flags)?;
        let (level, hit_points) = if special {
            let level = self.rng.range(16, 15);
            (level, self.rng.dice(level, 10) + 30 + self.rng.roll(30))
        } else {
            let level = self.rng.roll(16);
            (level, self.rng.dice(level, 10) + 30)
        };
        let m = self.monsters.get_mut(monster);
        m.level = level as u8;
        (m.hit_points, m.max_hit_points) = (hit_points, hit_points);
        if special {
            let name = self.player_monster_name(monster);
            self.monsters.name_monster(monster, &name);
            // That's why they are "stuck" in the endgame :-)
            self.give_monster_object(monster, FAKE_AMULET_OF_YENDOR);
        }
        self.monsters.get_mut(monster).peaceful = false;
        // Peaceful may have changed again.
        self.set_malign(monster);

        // Default equipment, much of it overridden below; armor is
        // only worn by the special ones.
        let mut weapon = if self.rng.below(2) == 0 {
            LONG_SWORD
        } else {
            self.catalog
                .random_type_in_range(&mut self.rng, SPEAR, BULLWHIP)
        };
        let mut armor = self.catalog.random_type_in_range(
            &mut self.rng,
            GRAY_DRAGON_SCALE_MAIL,
            YELLOW_DRAGON_SCALE_MAIL,
        );
        let mut cloak = if self.rng.below(8) == 0 {
            STRANGE_OBJECT
        } else {
            self.catalog
                .random_type_in_range(&mut self.rng, OILSKIN_CLOAK, CLOAK_OF_DISPLACEMENT)
        };
        let mut helmet = if self.rng.below(8) == 0 {
            STRANGE_OBJECT
        } else {
            self.catalog
                .random_type_in_range(&mut self.rng, ELVEN_LEATHER_HELM, HELM_OF_TELEPATHY)
        };
        let mut shield = if self.rng.below(8) == 0 {
            STRANGE_OBJECT
        } else {
            self.catalog
                .random_type_in_range(&mut self.rng, ELVEN_SHIELD, SHIELD_OF_REFLECTION)
        };
        // The role's choices; armor is only worn by the special ones.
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
                    shield = STRANGE_OBJECT;
                }
                if self.rng.below(2) != 0 {
                    armor =
                        self.catalog
                            .random_type_in_range(&mut self.rng, PLATE_MAIL, CHAIN_MAIL);
                }
                if helmet == HELM_OF_BRILLIANCE {
                    helmet = STRANGE_OBJECT;
                }
            }
            PM_CAVE_DWELLER => {
                if self.rng.below(4) != 0 {
                    weapon = MACE;
                } else if self.rng.below(2) != 0 {
                    weapon = CLUB;
                }
                if helmet == HELM_OF_BRILLIANCE {
                    helmet = STRANGE_OBJECT;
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
                    helmet = helmet_for_the_mind(&mut self.rng);
                }
                if self.rng.below(2) != 0 {
                    shield = STRANGE_OBJECT;
                }
            }
            PM_KNIGHT => {
                if self.rng.below(4) != 0 {
                    weapon = LONG_SWORD;
                }
                if self.rng.below(2) != 0 {
                    armor =
                        self.catalog
                            .random_type_in_range(&mut self.rng, PLATE_MAIL, CHAIN_MAIL);
                }
            }
            PM_MONK => {
                weapon = if self.rng.below(3) == 0 {
                    SHURIKEN
                } else {
                    STRANGE_OBJECT
                };
                armor = STRANGE_OBJECT;
                cloak = ROBE;
                if self.rng.below(2) != 0 {
                    shield = STRANGE_OBJECT;
                }
            }
            PM_CLERIC => {
                if self.rng.below(2) != 0 {
                    weapon = MACE;
                }
                if self.rng.below(2) != 0 {
                    armor =
                        self.catalog
                            .random_type_in_range(&mut self.rng, PLATE_MAIL, CHAIN_MAIL);
                }
                if self.rng.below(4) != 0 {
                    cloak = ROBE;
                }
                if self.rng.below(4) != 0 {
                    helmet = helmet_for_the_mind(&mut self.rng);
                }
                if self.rng.below(2) != 0 {
                    shield = STRANGE_OBJECT;
                }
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
                    armor =
                        self.catalog
                            .random_type_in_range(&mut self.rng, PLATE_MAIL, CHAIN_MAIL);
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
                    armor = if self.rng.below(2) != 0 {
                        BLACK_DRAGON_SCALE_MAIL
                    } else {
                        SILVER_DRAGON_SCALE_MAIL
                    };
                    cloak = CLOAK_OF_MAGIC_RESISTANCE;
                }
                if self.rng.below(4) != 0 {
                    helmet = HELM_OF_BRILLIANCE;
                }
                shield = STRANGE_OBJECT;
            }
            _ => unreachable!("is_mplayer() admits only the roles"),
        }
        if weapon != STRANGE_OBJECT {
            let mut object = self.make_object(weapon, true, false);
            let enchantment = if special {
                self.rng.range(5, 4)
            } else {
                self.rng.below(4)
            };
            let o = self.objects.get_mut(object);
            (o.erosion, o.corrosion) = (0, 0);
            o.special = enchantment as i8;
            if self.rng.below(3) == 0 {
                self.objects.get_mut(object).erosion_proof = true;
            } else if self.rng.below(2) == 0 {
                self.objects.get_mut(object).greased = true;
            }
            if special && self.rng.below(2) != 0 {
                object = self.make_artifact(object, 99, false);
            }
            // Usually more of a stackable weapon.
            let o = self.objects.get(object);
            let class = &self.catalog.object_types.types[o.kind.index()];
            if class.merge && o.artifact == 0 && RWEP.contains(&o.kind) {
                let spear = o.class == WEAPON_CLASS && class.subtype == P_SPEAR.0;
                let more = self.rng.below(if spear { 4 } else { 8 });
                self.objects.get_mut(object).quantity += i64::from(more);
            }
            let weight = self.objects.weight(&self.catalog, object) as u32;
            self.objects.get_mut(object).weight = weight;
            // Player monsters know better than to overenchant Magicbane.
            if self.objects.get(object).artifact == ART_MAGICBANE.0 as i8 {
                let enchantment = self.rng.roll(4) as i8;
                self.objects.get_mut(object).special = enchantment;
            }
            self.monster_pick_up(monster, object);
        }
        if special {
            self.equip_special_player_monster(monster, weapon, [armor, cloak, helmet, shield]);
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

    /// Dresses `monster`, who wields a `weapon`, in `armor`, and makes them
    /// rich.
    /// C: mplayer.c:mk_mplayer()
    fn equip_special_player_monster(
        &mut self,
        monster: MonsterId,
        weapon: ObjectTypeId,
        armor: [ObjectTypeId; 4],
    ) {
        if self.rng.below(10) == 0 {
            let stone = if self.rng.below(3) != 0 {
                LUCKSTONE
            } else {
                LOADSTONE
            };
            self.give_monster_object(monster, stone);
        }
        for kind in armor {
            self.give_player_monster_armor(monster, kind);
        }
        // Valkyrie: wimpy weapon or Mjollnir.
        if weapon == WAR_HAMMER {
            self.give_player_monster_armor(monster, GAUNTLETS_OF_POWER);
        } else if self.rng.below(8) != 0 {
            let gloves = self.catalog.random_type_in_range(
                &mut self.rng,
                LEATHER_GLOVES,
                GAUNTLETS_OF_DEXTERITY,
            );
            self.give_player_monster_armor(monster, gloves);
        }
        if self.rng.below(8) != 0 {
            let boots =
                self.catalog
                    .random_type_in_range(&mut self.rng, LOW_BOOTS, LEVITATION_BOOTS);
            self.give_player_monster_armor(monster, boots);
        }
        self.monster_wear(monster, true);
        // Give them some gems, gold and other treasures.
        let gems = if self.rng.below(3) != 0 {
            self.rng.below(3)
        } else {
            self.rng.below(16)
        };
        for _ in 0..gems {
            let gem = self
                .catalog
                .random_type_in_range(&mut self.rng, DILITHIUM_CRYSTAL, JADE);
            self.give_monster_object(monster, gem);
        }
        let gold = self.rng.below(1000);
        self.give_monster_gold(monster, gold.into());
        for _ in 0..self.rng.below(10) {
            let object = self.make_random_object(RANDOM_CLASS, false);
            self.monster_pick_up(monster, object);
        }
    }

    /// Gives `monster` a piece of armor of type `kind`, if any.
    /// C: mplayer.c:mk_mplayer_armor()
    fn give_player_monster_armor(&mut self, monster: MonsterId, kind: ObjectTypeId) {
        if kind == STRANGE_OBJECT {
            return;
        }
        let object = self.make_object(kind, false, false);
        let o = self.objects.get_mut(object);
        (o.erosion, o.corrosion) = (0, 0);
        if self.rng.below(3) == 0 {
            self.objects.get_mut(object).erosion_proof = true;
        }
        if self.rng.below(3) == 0 {
            self.curse(object);
        }
        if self.rng.below(3) == 0 {
            self.bless(object);
        }
        // Most players who get to the endgame who have cursed equipment have
        // it because the wizard or other monsters cursed it, so its chances
        // of having plusses is the same as usual.
        let enchantment = if self.rng.below(10) == 0 {
            -self.rng.roll(3)
        } else if self.rng.below(3) != 0 {
            self.rng.below(5)
        } else {
            self.rng.range(4, 4)
        };
        self.objects.get_mut(object).special = enchantment as i8;
        self.monster_pick_up(monster, object);
    }

    /// A developer's name that no player monster on the level bears, if one is
    /// found.
    /// C: mplayer.c:dev_name()
    fn unused_developer_name(&mut self) -> Option<&'static str> {
        // C tries up to 100 names.
        for _ in 0..100 {
            let index = self.rng.below(DEVELOPERS.len() as i32) as usize;
            let name = DEVELOPERS[index];
            let used = self
                .monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .any(|m| {
                    let given = self
                        .monsters
                        .get(m)
                        .extensions
                        .as_ref()
                        .and_then(|x| x.given_name.as_deref());
                    self.monsters
                        .monster_type_of(&self.catalog, m)
                        .is_player_monster()
                        && given.unwrap_or_default().starts_with(name)
                });
            if !used {
                return Some(name);
            }
        }
        None
    }

    /// The name and title of player monster `monster`, whose sex it settles.
    /// C: mplayer.c:get_mplname()
    fn player_monster_name(&mut self, monster: MonsterId) -> String {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let female = t.is_female();
        let name = match self.unused_developer_name() {
            None if female => "Eve",
            None => "Adam",
            Some(name) if female && name != "Janet" => {
                if self.rng.below(2) != 0 {
                    "Maud"
                } else {
                    "Eve"
                }
            }
            Some(name) => name,
        };
        let female = female || name == "Janet";
        self.monsters.get_mut(monster).female = female;
        let level = i32::from(self.monsters.get(monster).level);
        let title = self
            .hero_extras
            .rank_title_of(level, Species(t.index as i16), female);
        format!("{name} the {title}")
    }

    /// Makes `count` player monsters, if there is room.
    /// C: mplayer.c:create_mplayers()
    pub(crate) fn make_player_monsters(&mut self, count: i32, special: bool) {
        use crate::dungeon::level::{COLNO, ROWNO};
        for _ in 0..count {
            let species = Species(self.rng.range(
                i32::from(PM_WIZARD.0 - PM_ARCHEOLOGIST.0 + 1),
                i32::from(PM_ARCHEOLOGIST.0),
            ) as i16);
            let t = self.catalog.monster_types[species.index()];
            let model = crate::monster::Monster {
                species,
                movement: t.speed.into(),
                ..Default::default()
            };
            // Roll for an available location.
            let mut tries = 0;
            let (x, y) = loop {
                let x = self.rng.range(COLNO as i32 - 4, 2) as i16;
                let y = self.rng.roll(ROWNO as i32 - 2) as i16;
                let good = self.good_position(x, y, Some(&model), NO_MM_FLAGS);
                // C counts a try only for a bad place.
                if good {
                    break (x, y);
                }
                tries += 1;
                if tries > 51 {
                    break (x, y);
                }
            };
            // If no place is found in 50 tries, don't bother to continue.
            if tries > 50 {
                return;
            }
            self.make_player_monster(species, x, y, special);
        }
    }
}

/// C: mplayer.c:mk_mplayer()
fn helmet_for_the_mind(rng: &mut GameRng) -> ObjectTypeId {
    if rng.below(2) != 0 {
        HELM_OF_BRILLIANCE
    } else {
        HELM_OF_TELEPATHY
    }
}
