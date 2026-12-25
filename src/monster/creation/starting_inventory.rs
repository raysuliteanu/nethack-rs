// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from makemon.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! The weapons and other inventory monsters are made with
//! (`m_initweap()`, `m_initinv()`).
//! C: makemon.c

use crate::game::{A_LAWFUL, Game, MonsterId};
use nethack_data::support::util::sign_of;
use nethack_data::tables::MonsterType;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

impl Game {
    /// Gives an armed monster its weapons (and some its armor).
    /// C: makemon.c:m_initweap()
    pub(super) fn give_monster_weapons(&mut self, monster: MonsterId) {
        let monster_type = self.monsters.monster_type_of(&self.catalog, monster);
        let species = monster_type.species_index_of();
        if self.topology.is_named(self.hero.level, "rogue") {
            return;
        }
        let mut handled = true;
        match monster_type.symbol {
            S_GIANT => {
                if self.rng.below(2) != 0 {
                    self.give_monster_object(
                        monster,
                        if species != PM_ETTIN { BOULDER } else { CLUB },
                    );
                }
                if species != PM_ETTIN && self.rng.below(5) == 0 {
                    let object_type = if self.rng.below(2) != 0 {
                        TWO_HANDED_SWORD
                    } else {
                        BATTLE_AXE
                    };
                    self.give_monster_object(monster, object_type);
                }
            }
            S_HUMAN => self.give_human_weapons(monster, &monster_type, species),
            S_ANGEL => {
                if monster_type.humanoid() {
                    let weapon_type = if self.rng.below(3) != 0 {
                        LONG_SWORD
                    } else {
                        SILVER_MACE
                    };
                    let name = if weapon_type == LONG_SWORD {
                        "Sunsword"
                    } else {
                        "Demonbane"
                    };
                    let mut object = self.make_object(weapon_type, false, false);
                    let m = self.monster(monster);
                    let alignment = if m.is_minion {
                        m.extensions
                            .as_ref()
                            .and_then(|x| x.minion)
                            .map_or(0, |e| e.alignment)
                    } else {
                        monster_type.alignment
                    };
                    if (self.rng.below(20) == 0 || monster_type.is_lord())
                        && sign_of(i32::from(alignment)) == i32::from(A_LAWFUL)
                    {
                        object = self.name_object(object, name, ONAME_RANDOM);
                    }
                    self.bless(object);
                    let special =
                        self.rng.below(4) + if weapon_type == SILVER_MACE { 3 } else { 0 };
                    let o = self.objects.get_mut(object);
                    o.erosion_proof = true;
                    o.special = special as i8;
                    self.monster_pick_up(monster, object);
                    let shield = if self.rng.below(4) == 0 || monster_type.is_lord() {
                        SHIELD_OF_REFLECTION
                    } else {
                        LARGE_SHIELD
                    };
                    let object = self.make_object(shield, false, false);
                    let o = self.objects.get_mut(object);
                    o.erosion_proof = true;
                    o.special = 0;
                    self.monster_pick_up(monster, object);
                }
            }
            S_HUMANOID => {
                if species == PM_HOBBIT {
                    match self.rng.below(3) {
                        0 => {
                            self.give_monster_object(monster, DAGGER);
                        }
                        1 => {
                            self.give_monster_object(monster, ELVEN_DAGGER);
                        }
                        _ => {
                            self.give_monster_object(monster, SLING);
                            let object_type = if self.rng.below(4) == 0 { FLINT } else { ROCK };
                            self.give_monster_missiles(monster, object_type, 6);
                        }
                    }
                    if self.rng.below(10) == 0 {
                        self.give_monster_object(monster, ELVEN_MITHRIL_COAT);
                    }
                    if self.rng.below(10) == 0 {
                        self.give_monster_object(monster, DWARVISH_CLOAK);
                    }
                } else if monster_type.is_dwarf() {
                    if self.rng.below(7) != 0 {
                        self.give_monster_object(monster, DWARVISH_CLOAK);
                    }
                    if self.rng.below(7) != 0 {
                        self.give_monster_object(monster, IRON_SHOES);
                    }
                    if self.rng.below(4) == 0 {
                        self.give_monster_object(monster, DWARVISH_SHORT_SWORD);
                        if self.rng.below(2) != 0 {
                            self.give_monster_object(monster, DWARVISH_MATTOCK);
                        } else {
                            let object_type = if self.rng.below(2) != 0 {
                                AXE
                            } else {
                                DWARVISH_SPEAR
                            };
                            self.give_monster_object(monster, object_type);
                            self.give_monster_object(monster, DWARVISH_ROUNDSHIELD);
                        }
                        self.give_monster_object(monster, DWARVISH_IRON_HELM);
                        if self.rng.below(3) == 0 {
                            self.give_monster_object(monster, DWARVISH_MITHRIL_COAT);
                        }
                    } else {
                        let object_type = if self.rng.below(3) == 0 {
                            PICK_AXE
                        } else {
                            DAGGER
                        };
                        self.give_monster_object(monster, object_type);
                    }
                }
            }
            S_KOP => {
                if self.rng.below(4) == 0 {
                    self.give_monster_missiles(monster, CREAM_PIE, 2);
                }
                if self.rng.below(3) == 0 {
                    let object_type = if self.rng.below(2) != 0 {
                        CLUB
                    } else {
                        RUBBER_HOSE
                    };
                    self.give_monster_object(monster, object_type);
                }
            }
            S_ORC => {
                if self.rng.below(2) != 0 {
                    self.give_monster_object(monster, ORCISH_HELM);
                }
                let kind = if species != PM_ORC_CAPTAIN {
                    species
                } else if self.rng.below(2) != 0 {
                    PM_MORDOR_ORC
                } else {
                    PM_URUK_HAI
                };
                match kind {
                    PM_MORDOR_ORC => {
                        for object_type in [SCIMITAR, ORCISH_SHIELD, KNIFE, ORCISH_CHAIN_MAIL] {
                            if self.rng.below(3) == 0 {
                                self.give_monster_object(monster, object_type);
                            }
                        }
                    }
                    PM_URUK_HAI => {
                        for object_type in [ORCISH_CLOAK, ORCISH_SHORT_SWORD, IRON_SHOES] {
                            if self.rng.below(3) == 0 {
                                self.give_monster_object(monster, object_type);
                            }
                        }
                        if self.rng.below(3) == 0 {
                            self.give_monster_object(monster, ORCISH_BOW);
                            self.give_monster_missiles(monster, ORCISH_ARROW, 12);
                        }
                        if self.rng.below(3) == 0 {
                            self.give_monster_object(monster, URUK_HAI_SHIELD);
                        }
                    }
                    _ => {
                        if species != PM_ORC_SHAMAN && self.rng.below(2) != 0 {
                            let object_type = if species == PM_GOBLIN || self.rng.below(2) == 0 {
                                ORCISH_DAGGER
                            } else {
                                SCIMITAR
                            };
                            self.give_monster_object(monster, object_type);
                        }
                    }
                }
            }
            S_OGRE => {
                let chance = match species {
                    PM_OGRE_TYRANT => 3,
                    PM_OGRE_LEADER => 6,
                    _ => 12,
                };
                let object_type = if self.rng.below(chance) == 0 {
                    BATTLE_AXE
                } else {
                    CLUB
                };
                self.give_monster_object(monster, object_type);
            }
            S_TROLL => {
                if self.rng.below(2) == 0 {
                    let object_type =
                        [RANSEUR, PARTISAN, GLAIVE, SPETUM][self.rng.below(4) as usize];
                    self.give_monster_object(monster, object_type);
                }
            }
            S_KOBOLD => {
                if self.rng.below(4) == 0 {
                    self.give_monster_missiles(monster, DART, 12);
                }
            }
            S_CENTAUR => {
                if self.rng.below(2) != 0 {
                    if species == PM_FOREST_CENTAUR {
                        self.give_monster_object(monster, BOW);
                        self.give_monster_missiles(monster, ARROW, 12);
                    } else {
                        self.give_monster_object(monster, CROSSBOW);
                        self.give_monster_missiles(monster, CROSSBOW_BOLT, 12);
                    }
                }
            }
            S_WRAITH => {
                self.give_monster_object(monster, KNIFE);
                self.give_monster_object(monster, LONG_SWORD);
            }
            S_ZOMBIE => {
                if self.rng.below(4) == 0 {
                    self.give_monster_object(monster, LEATHER_ARMOR);
                }
                if self.rng.below(4) == 0 {
                    let object_type = if self.rng.below(3) != 0 {
                        KNIFE
                    } else {
                        SHORT_SWORD
                    };
                    self.give_monster_object(monster, object_type);
                }
            }
            S_LIZARD => {
                if species == PM_SALAMANDER {
                    let object_type = if self.rng.below(7) != 0 {
                        SPEAR
                    } else if self.rng.below(3) != 0 {
                        TRIDENT
                    } else {
                        STILETTO
                    };
                    self.give_monster_object(monster, object_type);
                }
            }
            S_DEMON => {
                match species {
                    PM_BALROG => {
                        self.give_monster_object(monster, BULLWHIP);
                        self.give_monster_object(monster, BROADSWORD);
                    }
                    PM_ORCUS => {
                        self.give_monster_object(monster, WAN_DEATH);
                    }
                    PM_HORNED_DEVIL => {
                        let object_type = if self.rng.below(4) != 0 {
                            TRIDENT
                        } else {
                            BULLWHIP
                        };
                        self.give_monster_object(monster, object_type);
                    }
                    PM_DISPATER => {
                        self.give_monster_object(monster, WAN_STRIKING);
                    }
                    PM_YEENOGHU => {
                        self.give_monster_object(monster, FLAIL);
                    }
                    _ => {}
                }
                // Djinn and mail daemons get nothing more; real demons go
                // on to the general case.
                handled = !monster_type.is_demon();
            }
            _ => handled = false,
        }
        if !handled {
            let bias = i32::from(monster_type.is_lord())
                + i32::from(monster_type.is_prince()) * 2
                + i32::from(monster_type.extra_nasty());
            let strong = monster_type.is_strong();
            match self.rng.roll(14 - 2 * bias) {
                1 => {
                    if strong {
                        self.give_monster_object(monster, BATTLE_AXE);
                    } else {
                        self.give_monster_missiles(monster, DART, 12);
                    }
                }
                2 => {
                    if strong {
                        self.give_monster_object(monster, TWO_HANDED_SWORD);
                    } else {
                        self.give_monster_object(monster, CROSSBOW);
                        self.give_monster_missiles(monster, CROSSBOW_BOLT, 12);
                    }
                }
                3 => {
                    self.give_monster_object(monster, BOW);
                    self.give_monster_missiles(monster, ARROW, 12);
                }
                4 => {
                    if strong {
                        self.give_monster_object(monster, LONG_SWORD);
                    } else {
                        self.give_monster_missiles(monster, DAGGER, 3);
                    }
                }
                5 => {
                    let object_type = if strong { LUCERN_HAMMER } else { AKLYS };
                    self.give_monster_object(monster, object_type);
                }
                _ => {}
            }
        }
        if i32::from(self.monster(monster).level) > self.rng.below(75) {
            let object_type = self.random_offensive_item(monster);
            self.give_monster_object(monster, object_type);
        }
    }

    /// The human part of [`Game::give_monster_weapons`].
    fn give_human_weapons(
        &mut self,
        monster: MonsterId,
        monster_type: &MonsterType,
        species: Species,
    ) {
        if monster_type.is_mercenary() {
            let (mut w1, mut w2) = (ObjectTypeId(0), ObjectTypeId(0));
            match species {
                PM_WATCHMAN | PM_SOLDIER => {
                    if self.rng.below(3) == 0 {
                        loop {
                            w1 = ObjectTypeId(self.rng.range(
                                i32::from(BEC_DE_CORBIN.0 - PARTISAN.0) + 1,
                                i32::from(PARTISAN.0),
                            ) as i16);
                            if self.catalog.object_types.types[w1.index()].subtype == P_POLEARMS.0 {
                                break;
                            }
                        }
                        w2 = if self.rng.below(2) != 0 {
                            DAGGER
                        } else {
                            KNIFE
                        };
                    } else {
                        w1 = if self.rng.below(2) != 0 {
                            SPEAR
                        } else {
                            SHORT_SWORD
                        };
                    }
                }
                PM_SERGEANT => w1 = if self.rng.below(2) != 0 { FLAIL } else { MACE },
                PM_LIEUTENANT => {
                    w1 = if self.rng.below(2) != 0 {
                        BROADSWORD
                    } else {
                        LONG_SWORD
                    }
                }
                PM_CAPTAIN | PM_WATCH_CAPTAIN => {
                    w1 = if self.rng.below(2) != 0 {
                        LONG_SWORD
                    } else {
                        SILVER_SABER
                    };
                }
                _ => {
                    if self.rng.below(4) == 0 {
                        w1 = DAGGER;
                    }
                    if self.rng.below(7) == 0 {
                        w2 = SPEAR;
                    }
                }
            }
            if w1 != ObjectTypeId(0) {
                self.give_monster_object(monster, w1);
            }
            if w2 == ObjectTypeId(0) && w1 != DAGGER && self.rng.below(4) == 0 {
                w2 = KNIFE;
            }
            if w2 != ObjectTypeId(0) {
                self.give_monster_object(monster, w2);
            }
        } else if monster_type.is_elf() {
            if self.rng.below(2) != 0 {
                let object_type = if self.rng.below(2) != 0 {
                    ELVEN_MITHRIL_COAT
                } else {
                    ELVEN_CLOAK
                };
                self.give_monster_object(monster, object_type);
            }
            if self.rng.below(2) != 0 {
                self.give_monster_object(monster, ELVEN_LEATHER_HELM);
            } else if self.rng.below(4) == 0 {
                self.give_monster_object(monster, ELVEN_BOOTS);
            }
            if self.rng.below(2) != 0 {
                self.give_monster_object(monster, ELVEN_DAGGER);
            }
            match self.rng.below(3) {
                0 => {
                    if self.rng.below(4) == 0 {
                        self.give_monster_object(monster, ELVEN_SHIELD);
                    }
                    if self.rng.below(3) != 0 {
                        self.give_monster_object(monster, ELVEN_SHORT_SWORD);
                    }
                    self.give_monster_object(monster, ELVEN_BOW);
                    self.give_monster_missiles(monster, ELVEN_ARROW, 12);
                }
                1 => {
                    self.give_monster_object(monster, ELVEN_BROADSWORD);
                    if self.rng.below(2) != 0 {
                        self.give_monster_object(monster, ELVEN_SHIELD);
                    }
                }
                _ => {
                    if self.rng.below(2) != 0 {
                        self.give_monster_object(monster, ELVEN_SPEAR);
                        self.give_monster_object(monster, ELVEN_SHIELD);
                    }
                }
            }
            if species == PM_ELVEN_MONARCH {
                if self.rng.below(3) != 0
                    || (self.level_generation.making_level
                        && self.topology.is_named(self.hero.level, "earth"))
                {
                    self.give_monster_object(monster, PICK_AXE);
                }
                if self.rng.below(50) == 0 {
                    self.give_monster_object(monster, CRYSTAL_BALL);
                }
            }
        } else if monster_type.sound == MS_PRIEST
            || self
                .hero_extras
                .quest_monster_represents_role(monster_type, PM_CLERIC)
        {
            let object = self.make_object(MACE, false, false);
            let special = self.rng.roll(3);
            self.objects.get_mut(object).special = special as i8;
            if self.rng.below(2) == 0 {
                self.curse(object);
            }
            self.monster_pick_up(monster, object);
        } else if species == PM_NINJA {
            let object_type = if self.rng.below(4) != 0 {
                SHURIKEN
            } else {
                DART
            };
            self.give_monster_object(monster, object_type);
            let object_type = if self.rng.below(4) != 0 {
                SHORT_SWORD
            } else {
                AXE
            };
            self.give_monster_object(monster, object_type);
        } else if monster_type.sound == MS_GUARDIAN {
            match species {
                PM_STUDENT | PM_ATTENDANT | PM_ABBOT | PM_ACOLYTE | PM_GUIDE | PM_APPRENTICE => {
                    if self.rng.below(2) != 0 {
                        let object_type = if self.rng.below(3) != 0 {
                            DAGGER
                        } else {
                            KNIFE
                        };
                        self.give_monster_object(monster, object_type);
                    }
                    if self.rng.below(5) != 0 {
                        let object_type = if self.rng.below(3) != 0 {
                            LEATHER_JACKET
                        } else {
                            LEATHER_CLOAK
                        };
                        self.give_monster_object(monster, object_type);
                    }
                    if self.rng.below(3) != 0 {
                        let object_type = if self.rng.below(3) != 0 {
                            LOW_BOOTS
                        } else {
                            HIGH_BOOTS
                        };
                        self.give_monster_object(monster, object_type);
                    }
                    if self.rng.below(3) != 0 {
                        self.give_monster_object(monster, POT_HEALING);
                    }
                }
                PM_CHIEFTAIN | PM_PAGE | PM_ROSHI | PM_WARRIOR => {
                    let object_type = if self.rng.below(3) != 0 {
                        LONG_SWORD
                    } else {
                        SHORT_SWORD
                    };
                    self.give_monster_object(monster, object_type);
                    let object_type = if self.rng.below(3) != 0 {
                        CHAIN_MAIL
                    } else {
                        LEATHER_ARMOR
                    };
                    self.give_monster_object(monster, object_type);
                    if self.rng.below(2) != 0 {
                        let object_type = if self.rng.below(2) != 0 {
                            LOW_BOOTS
                        } else {
                            HIGH_BOOTS
                        };
                        self.give_monster_object(monster, object_type);
                    }
                    if self.rng.below(3) == 0 {
                        self.give_monster_object(monster, LEATHER_CLOAK);
                    }
                    if self.rng.below(3) == 0 {
                        self.give_monster_object(monster, BOW);
                        self.give_monster_missiles(monster, ARROW, 12);
                    }
                }
                PM_HUNTER => {
                    let object_type = if self.rng.below(3) != 0 {
                        SHORT_SWORD
                    } else {
                        DAGGER
                    };
                    self.give_monster_object(monster, object_type);
                    if self.rng.below(2) != 0 {
                        let object_type = if self.rng.below(2) != 0 {
                            LEATHER_JACKET
                        } else {
                            LEATHER_ARMOR
                        };
                        self.give_monster_object(monster, object_type);
                    }
                    self.give_monster_object(monster, BOW);
                    self.give_monster_missiles(monster, ARROW, 12);
                }
                PM_THUG => {
                    self.give_monster_object(monster, CLUB);
                    let object_type = if self.rng.below(3) != 0 {
                        DAGGER
                    } else {
                        KNIFE
                    };
                    self.give_monster_object(monster, object_type);
                    if self.rng.below(2) != 0 {
                        self.give_monster_object(monster, LEATHER_GLOVES);
                    }
                    let object_type = if self.rng.below(2) != 0 {
                        LEATHER_JACKET
                    } else {
                        LEATHER_ARMOR
                    };
                    self.give_monster_object(monster, object_type);
                }
                PM_NEANDERTHAL => {
                    self.give_monster_object(monster, CLUB);
                    self.give_monster_object(monster, LEATHER_ARMOR);
                }
                _ => {}
            }
        }
    }

    /// A box with a cat that may be alive.
    /// C: makemon.c:m_initinv()
    pub fn make_schroedingers_box(&mut self) -> crate::game::ObjectId {
        let object = self.make_object(LARGE_BOX, false, false);
        let cat_corpse = self.make_object(CORPSE, true, false);
        self.objects.get_mut(object).special = 1;
        self.set_corpse_species(cat_corpse, i32::from(PM_HOUSECAT.0));
        self.stop_timer(
            crate::timer::ROT_CORPSE,
            crate::timer::TimerArg::Object(cat_corpse),
        );
        self.add_to_container(object, cat_corpse);
        self.objects.get_mut(object).weight = self.objects.weight(&self.catalog, object) as u32;
        object
    }

    /// Gives a new monster its other starting items.
    /// C: makemon.c:m_initinv()
    pub(super) fn give_monster_inventory(&mut self, monster: MonsterId) {
        let monster_type = self.monsters.monster_type_of(&self.catalog, monster);
        let species = monster_type.species_index_of();
        if self.topology.is_named(self.hero.level, "rogue") {
            return;
        }
        match monster_type.symbol {
            S_HUMAN => {
                if monster_type.is_mercenary() {
                    let mut armor_class = match species {
                        PM_GUARD => -1,
                        PM_SOLDIER => 3,
                        PM_SERGEANT => 0,
                        PM_LIEUTENANT => -2,
                        PM_CAPTAIN => -3,
                        PM_WATCHMAN => 3,
                        PM_WATCH_CAPTAIN => -2,
                        _ => 0,
                    };
                    let object = if armor_class < -1 && self.rng.below(5) != 0 {
                        let object_type = if self.rng.below(5) != 0 {
                            PLATE_MAIL
                        } else {
                            CRYSTAL_PLATE_MAIL
                        };
                        self.give_monster_object(monster, object_type)
                    } else if armor_class < 3 && self.rng.below(5) != 0 {
                        let object_type = if self.rng.below(3) != 0 {
                            SPLINT_MAIL
                        } else {
                            BANDED_MAIL
                        };
                        self.give_monster_object(monster, object_type)
                    } else if self.rng.below(5) != 0 {
                        let object_type = if self.rng.below(3) != 0 {
                            RING_MAIL
                        } else {
                            STUDDED_LEATHER_ARMOR
                        };
                        self.give_monster_object(monster, object_type)
                    } else {
                        self.give_monster_object(monster, LEATHER_ARMOR)
                    };
                    if let Some(object) = object {
                        armor_class += self.objects.armor_bonus(&self.catalog, object);
                    }
                    for (first, second) in [
                        (HELMET, DENTED_POT),
                        (SMALL_SHIELD, LARGE_SHIELD),
                        (LOW_BOOTS, HIGH_BOOTS),
                        (LEATHER_GLOVES, LEATHER_CLOAK),
                    ] {
                        let object = if armor_class < 10 && self.rng.below(3) != 0 {
                            self.give_monster_object(monster, first)
                        } else if armor_class < 10 && self.rng.below(2) != 0 {
                            self.give_monster_object(monster, second)
                        } else {
                            None
                        };
                        if let Some(object) = object {
                            armor_class += self.objects.armor_bonus(&self.catalog, object);
                        }
                    }
                    if species == PM_WATCH_CAPTAIN {
                    } else if species == PM_WATCHMAN {
                        if self.rng.below(3) != 0 {
                            self.give_monster_object(monster, TIN_WHISTLE);
                        }
                    } else if species == PM_GUARD {
                        let object = self.make_object(TIN_WHISTLE, true, false);
                        self.curse(object);
                        self.monster_pick_up(monster, object);
                    } else {
                        if self.rng.below(3) == 0 {
                            self.give_monster_object(monster, K_RATION);
                        }
                        if self.rng.below(2) == 0 {
                            self.give_monster_object(monster, C_RATION);
                        }
                        if species != PM_SOLDIER && self.rng.below(3) == 0 {
                            self.give_monster_object(monster, BUGLE);
                        }
                    }
                } else if species == PM_SHOPKEEPER {
                    self.give_monster_object(monster, SKELETON_KEY);
                    let start = self.rng.below(4);
                    let items = [
                        WAN_MAGIC_MISSILE,
                        POT_EXTRA_HEALING,
                        POT_HEALING,
                        WAN_STRIKING,
                    ];
                    for &object_type in &items[start as usize..] {
                        self.give_monster_object(monster, object_type);
                    }
                } else if monster_type.sound == MS_PRIEST
                    || self
                        .hero_extras
                        .quest_monster_represents_role(&monster_type, PM_CLERIC)
                {
                    let object_type = if self.rng.below(7) != 0 {
                        ROBE
                    } else if self.rng.below(3) != 0 {
                        CLOAK_OF_PROTECTION
                    } else {
                        CLOAK_OF_MAGIC_RESISTANCE
                    };
                    self.give_monster_object(monster, object_type);
                    self.give_monster_object(monster, SMALL_SHIELD);
                    let amount = i64::from(self.rng.range(10, 20));
                    self.give_monster_gold(monster, amount);
                } else if self
                    .hero_extras
                    .quest_monster_represents_role(&monster_type, PM_MONK)
                {
                    let object_type = if self.rng.below(11) != 0 {
                        ROBE
                    } else {
                        CLOAK_OF_MAGIC_RESISTANCE
                    };
                    self.give_monster_object(monster, object_type);
                }
            }
            S_NYMPH => {
                if self.rng.below(2) == 0 {
                    self.give_monster_object(monster, MIRROR);
                }
                if self.rng.below(2) == 0 {
                    self.give_monster_object(monster, POT_OBJECT_DETECTION);
                }
            }
            S_GIANT => {
                if species == PM_MINOTAUR {
                    if self.rng.below(8) == 0
                        || (self.level_generation.making_level
                            && self.topology.is_named(self.hero.level, "earth"))
                    {
                        self.give_monster_object(monster, WAN_DIGGING);
                    }
                } else if monster_type.is_giant() {
                    let mut count = self.rng.below(i32::from(self.monster(monster).level / 2));
                    while count > 0 {
                        let object_type = self.catalog.random_type_in_range(
                            &mut self.rng,
                            DILITHIUM_CRYSTAL,
                            ObjectTypeId(LUCKSTONE.0 - 1),
                        );

                        let object = self.make_object(object_type, false, false);
                        let quantity = i64::from(self.rng.range(2, 3));
                        self.objects.get_mut(object).quantity = quantity;
                        self.objects.get_mut(object).weight =
                            self.objects.weight(&self.catalog, object) as u32;
                        self.monster_pick_up(monster, object);
                        count -= 1;
                    }
                }
            }
            S_WRAITH => {
                if species == PM_NAZGUL {
                    let object = self.make_object(RIN_INVISIBILITY, false, false);
                    self.curse(object);
                    self.monster_pick_up(monster, object);
                }
            }
            S_LICH => {
                if species == PM_MASTER_LICH && self.rng.below(13) == 0 {
                    let object_type = if self.rng.below(7) != 0 {
                        ATHAME
                    } else {
                        WAN_NOTHING
                    };
                    self.give_monster_object(monster, object_type);
                } else if species == PM_ARCH_LICH && self.rng.below(3) == 0 {
                    // Upstream bug UB-022: bug-compatible with C, whose
                    // mksobj() arguments draw in the lane's order.
                    let draw_object_type = |game: &mut Game| {
                        if game.rng.below(3) != 0 {
                            ATHAME
                        } else {
                            QUARTERSTAFF
                        }
                    };
                    let (object_type, artifact) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                        let artifact = self.rng.below(13) == 0;
                        (draw_object_type(self), artifact)
                    } else {
                        let object_type = draw_object_type(self);
                        (object_type, self.rng.below(13) == 0)
                    };
                    let object = self.make_object(object_type, true, artifact);
                    if self.objects.get(object).special < 2 {
                        let special = self.rng.roll(3);
                        self.objects.get_mut(object).special = special as i8;
                    }
                    if self.rng.below(4) == 0 {
                        self.objects.get_mut(object).erosion_proof = true;
                    }
                    self.monster_pick_up(monster, object);
                }
            }
            S_MUMMY => {
                if self.rng.below(7) != 0 {
                    self.give_monster_object(monster, MUMMY_WRAPPING);
                }
            }
            S_QUANTMECH => {
                if self.rng.below(20) == 0 && species == PM_QUANTUM_MECHANIC {
                    let object = self.make_schroedingers_box();
                    self.monster_pick_up(monster, object);
                }
            }
            S_LEPRECHAUN => {
                let difficulty = self.hero.level_difficulty(&self.topology);
                let amount = i64::from(self.rng.dice(difficulty, 30));
                self.give_monster_gold(monster, amount);
            }
            S_DEMON => {
                if species == PM_ICE_DEVIL && self.rng.below(4) == 0 {
                    self.give_monster_object(monster, SPEAR);
                } else if species == PM_ASMODEUS {
                    self.give_monster_object(monster, WAN_COLD);
                    self.give_monster_object(monster, WAN_FIRE);
                }
            }
            S_GNOME => {
                let chance = if self.topology.in_mines(self.hero.level)
                    && self.level_generation.making_level
                {
                    20
                } else {
                    60
                };
                if self.rng.below(chance) == 0 {
                    let object_type = if self.rng.below(4) != 0 {
                        TALLOW_CANDLE
                    } else {
                        WAX_CANDLE
                    };
                    let object = self.make_object(object_type, true, false);
                    self.objects.get_mut(object).quantity = 1;
                    self.objects.get_mut(object).weight =
                        self.objects.weight(&self.catalog, object) as u32;
                    let m = self.monster(monster);
                    let lit = self.level.cell(m.position).is_ok_and(|c| c.lit);
                    if !self.monster_pick_up(monster, object) && !lit {
                        self.begin_burn(object, false);
                    }
                }
            }
            _ => {}
        }
        if species == PM_SOLDIER && self.rng.below(13) != 0 {
            return;
        }
        if i32::from(self.monster(monster).level) > self.rng.below(50) {
            let object_type = self.random_defensive_item(monster);
            self.give_monster_object(monster, object_type);
        }
        if i32::from(self.monster(monster).level) > self.rng.below(100) {
            let object_type = self.random_misc_item(monster);
            self.give_monster_object(monster, object_type);
        }
        let inventory = self.monster(monster).inventory;
        let has_gold = self
            .objects
            .object_chain(inventory)
            .into_iter()
            .any(|o| self.objects.get(o).kind == GOLD_PIECE);
        if monster_type.likes_gold() && !has_gold && self.rng.below(5) == 0 {
            let difficulty = self.hero.level_difficulty(&self.topology);
            let amount = i64::from(
                self.rng
                    .dice(difficulty, if inventory.is_some() { 5 } else { 10 }),
            );
            self.give_monster_gold(monster, amount);
        }
    }
}
