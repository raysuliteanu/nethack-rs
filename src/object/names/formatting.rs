// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from objnam.c, eat.c, shk.c, do_name.c and
// rumors.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Pasi Kallinen, 2018.
// NetHack may be freely redistributed.  See license for details.

//! Object names as messages and menus show them: `xname()`, `doname()` and
//! their variants.
//! C: objnam.c
//! C: eat.c
//! C: shk.c
//! C: do_name.c
//! C: rumors.c

use super::JAPANESE_ITEMS;
use super::grammar::{
    an, capitalized, just_an, make_plural, make_singular, plural_suffix, verb_tense,
};
use crate::end_of_game::game_panic;
use crate::game::Catalog;
use crate::game::HeroExtras;
use crate::game::{Game, ObjectId};
use crate::monster::body_parts::HAND;
use crate::object::Object;
use crate::object::ObjectStore;
use crate::object::creation::is_container;
use crate::program::Program;
use nethack_data::support::util::{compare_ignore_case_n, find_substring_ignore_case, lower_char};
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ObjectType;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SpeciesStatus;
use nethack_data::tables::ids::*;
use nethack_data::tables::monster_type::{FEMALE, MALE, NEUTRAL};

// Object names as messages and menus show them: xname(), doname() and their
// variants (the article and verb helpers are in `grammar.rs`). C returns pointers into a ring of static
// buffers (`nextobuf()`); these return owned strings, which callers can keep
// as long as they like, so the ring has no counterpart.

/// Room `object_name()` leaves in front of the name for
/// `full_object_name()`.
/// C: PREFIX
const PREFIX: usize = 80;

/// What a Samurai calls object type `i`, or `ordinary_name`.
/// C: objnam.c:Japanese_item_name()
fn japanese_item_name(i: ObjectTypeId, ordinary_name: &'static str) -> &'static str {
    JAPANESE_ITEMS
        .iter()
        .find(|(item, _)| *item == i)
        .map_or(ordinary_name, |(_, name)| {
            std::str::from_utf8(name).expect("the table's names are ASCII")
        })
}

/// A gem whose name needs " stone" after it.
/// C macro: objnam.c:GemStone()
fn gem_stone(object_type: ObjectTypeId, material: u8) -> bool {
    object_type == FLINT
        || (material == GEMSTONE
            && object_type != DILITHIUM_CRYSTAL
            && object_type != RUBY
            && object_type != DIAMOND
            && object_type != SAPPHIRE
            && object_type != BLACK_OPAL
            && object_type != EMERALD
            && object_type != OPAL)
}

/// Adds "`prefix` called `suffix`" to `buf`, at most `size - 1` long in all.
/// C: objnam.c:xcalled()
fn called_name(buf: &mut String, size: usize, prefix: &str, suffix: &str) {
    buf.push_str(prefix);
    buf.push_str(" called ");
    let room = (size - 1).saturating_sub(buf.len());
    buf.push_str(&suffix[..suffix.len().min(room)]);
}

/// What object_name_with_flags() knows of the object it names, as far as
/// the hero knows it.
/// C: objnam.c:xname_flags()
struct ObjectNaming<'a> {
    object: ObjectId,
    object_type: ObjectTypeId,
    object_class: ObjectType,
    actual_name: &'static str,
    /// The appearance of the object's kind.
    description: &'static str,
    /// What the player calls the object's kind.
    called_as: Option<&'a str>,
    species: i32,
    name_known: bool,
    known: bool,
    description_known: bool,
    buc_known: bool,
}

impl Game {
    /// Whether `object`'s name is a proper name: an artifact's, once it is
    /// identified.
    /// C: objnam.c:obj_is_pname()
    pub(crate) fn object_is_proper_name(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        if o.artifact == 0 || o.given_name().is_none() {
            return false;
        }
        if !self.program.state.game_over && self.options.instance_flags.override_id == 0 {
            return !self.objects.not_fully_identified(&self.catalog, object);
        }
        true
    }

    /// The name of `object` without its count, curse state, enchantment or
    /// what the hero does with it.
    /// C: objnam.c:xname()
    pub fn object_name(&mut self, object: ObjectId) -> String {
        self.object_name_with_flags(object, false)
    }

    /// [`Game::object_name`], always singular when `singular`.
    /// C: objnam.c:xname_flags()
    /// C macro: hack.h:CXN_SINGULAR
    fn object_name_with_flags(&mut self, object: ObjectId, singular: bool) -> String {
        let o = self.objects.get(object);
        let object_type = o.kind;
        let object_class = self.catalog.object_types.types[object_type.index()];
        let mut name_known = object_class.name_known;
        let species = o.corpse_species;
        let mut actual_name = object_class.name;
        let mut description = self.catalog.object_types.description(object_type.index());
        let un = self.catalog.object_types.called_names[object_type.index()].clone();
        let un = un.as_deref();
        let mut pluralize = o.quantity != 1 && !singular;

        if self.hero_extras.role.species == PM_SAMURAI {
            actual_name = actual_name.map(|n| japanese_item_name(object_type, n));
            if object_type == WOODEN_HARP || object_type == MAGIC_HARP {
                description = Some("koto");
            }
        }
        let actual_name = actual_name.unwrap_or(
            if object_type > ObjectTypeId(0) && object_type.index() < MAXOCLASSES as usize {
                "generic"
            } else {
                "object?"
            },
        );
        let description = description.unwrap_or(actual_name);

        if !name_known && object_class.uses_known && object_class.unique {
            self.objects.get_mut(object).known = false;
        }
        if !self.hero.blind() && self.context.naming_from_afar == 0 {
            self.observe_object(object);
        }
        if self.hero_extras.role.species == PM_CLERIC {
            self.objects.get_mut(object).buc_known = true;
        }
        let o = self.objects.get(object).clone();
        let (known, description_known, buc_known) = if self.options.instance_flags.override_id != 0
        {
            name_known = true;
            (true, true, true)
        } else {
            (o.known, o.description_known, o.buc_known)
        };
        if o.artifact != 0 && o.description_known {
            self.find_artifact(object);
        }
        if self.object_is_proper_name(object) {
            return self
                .objects
                .object_name_with_given_name(object, String::new(), true);
        }

        let naming = ObjectNaming {
            object,
            object_type,
            object_class,
            actual_name,
            description,
            called_as: un,
            species,
            name_known,
            known,
            description_known,
            buc_known,
        };
        let mut buf;
        match o.class {
            AMULET_CLASS | POTION_CLASS | SCROLL_CLASS | WAND_CLASS | SPBOOK_CLASS | RING_CLASS
            | GEM_CLASS => buf = self.name_of_jewel_or_magic_item(&o, &naming),
            _ => (buf, pluralize) = self.name_of_physical_item(&o, &naming, pluralize),
        }
        if buf.len() >= crate::interface::message::BUFSZ - PREFIX {
            game_panic("xname: buffer overflow before appending name.");
        }
        if pluralize {
            buf = String::from_utf8_lossy(&make_plural(buf.as_bytes())).into_owned();
        }
        if self.program.state.game_over && self.objects.get(object).id != 0 {
            // Disclose without breaking illiterate conduct, but mainly tip off
            // players who aren't aware that something readable is present.
            match object_type {
                T_SHIRT | ALCHEMY_SMOCK => {
                    let text = if object_type == T_SHIRT {
                        self.objects
                            .t_shirt_text(&self.clock, &mut self.rng, object)
                    } else {
                        self.objects.apron_text(&self.clock, &mut self.rng, object)
                    };
                    buf.push_str(&format!(" with text \"{text}\""));
                }
                CANDY_BAR => {
                    let label = self.objects.candy_wrapper_text(object);
                    if !label.is_empty() {
                        buf.push_str(&format!(" labeled \"{label}\""));
                    }
                }
                HAWAIIAN_SHIRT => {
                    let motif = an(self.objects.hawaiian_motif(&self.clock, object));
                    buf.push_str(&format!(" with {motif} motif"));
                }
                _ => {}
            }
        }
        if self.objects.get(object).given_name().is_some() && description_known {
            buf.push_str(" named ");
            return self.objects.object_name_with_given_name(object, buf, false);
        }
        if compare_ignore_case_n(buf.as_bytes(), b"the ", 4) == 0 {
            buf.drain(..4);
        }
        buf
    }

    /// The name of an amulet, potion, scroll, wand, spellbook, ring or gem:
    /// its kind's name, what the hero calls it, or its appearance.
    /// C: objnam.c:xname_flags()
    fn name_of_jewel_or_magic_item(&self, o: &Object, naming: &ObjectNaming) -> String {
        let ObjectNaming {
            object_type,
            object_class,
            actual_name,
            description,
            called_as: un,
            name_known,
            known,
            description_known,
            buc_known,
            ..
        } = *naming;
        let called = |buf: &mut String, prefix: &str, un: &str| {
            called_name(buf, crate::interface::message::BUFSZ - PREFIX, prefix, un);
        };
        let mut buf = String::new();
        match o.class {
            AMULET_CLASS => {
                buf = if !description_known {
                    "amulet".to_owned()
                } else if object_type == AMULET_OF_YENDOR || object_type == FAKE_AMULET_OF_YENDOR {
                    (if known { actual_name } else { description }).to_owned()
                } else if name_known {
                    actual_name.to_owned()
                } else if let Some(un) = un {
                    called(&mut buf, "amulet", un);
                    buf
                } else {
                    format!("{description} amulet")
                };
            }
            POTION_CLASS => {
                // C `odiluted` shares `erosion`.
                if description_known && o.erosion != 0 {
                    buf.push_str("diluted ");
                }
                if name_known || un.is_some() || !description_known {
                    buf.push_str("potion");
                    if let Some(un) = un
                        && description_known
                        && !name_known
                    {
                        called(&mut buf, "", un);
                    } else if description_known {
                        buf.push_str(" of ");
                        if object_type == POT_WATER && buc_known && (o.blessed || o.cursed) {
                            buf.push_str(if o.blessed { "holy " } else { "unholy " });
                        }
                        buf.push_str(actual_name);
                    }
                } else {
                    buf.push_str(&format!("{description} potion"));
                }
            }
            SCROLL_CLASS => {
                buf.push_str("scroll");
                if description_known {
                    if name_known {
                        buf.push_str(&format!(" of {actual_name}"));
                    } else if let Some(un) = un {
                        called(&mut buf, "", un);
                    } else if object_class.magic {
                        buf.push_str(&format!(" labeled {description}"));
                    } else {
                        buf = format!("{description} scroll");
                    }
                }
            }
            WAND_CLASS => {
                buf = if !description_known {
                    "wand".to_owned()
                } else if name_known {
                    format!("wand of {actual_name}")
                } else if let Some(un) = un {
                    called(&mut buf, "wand", un);
                    buf
                } else {
                    format!("{description} wand")
                };
            }
            SPBOOK_CLASS => {
                buf = if object_type == SPE_NOVEL {
                    if !description_known {
                        "book".to_owned()
                    } else if name_known {
                        actual_name.to_owned()
                    } else if let Some(un) = un {
                        called(&mut buf, "novel", un);
                        buf
                    } else {
                        format!("{description} book")
                    }
                } else if !description_known {
                    "spellbook".to_owned()
                } else if name_known {
                    if object_type == SPE_BOOK_OF_THE_DEAD {
                        actual_name.to_owned()
                    } else {
                        format!("spellbook of {actual_name}")
                    }
                } else if let Some(un) = un {
                    called(&mut buf, "spellbook", un);
                    buf
                } else {
                    format!("{description} spellbook")
                };
            }
            RING_CLASS => {
                buf = if !description_known {
                    "ring".to_owned()
                } else if name_known {
                    format!("ring of {actual_name}")
                } else if let Some(un) = un {
                    called(&mut buf, "ring", un);
                    buf
                } else {
                    format!("{description} ring")
                };
            }
            GEM_CLASS => {
                let rock = if object_class.material == MINERAL {
                    "stone"
                } else {
                    "gem"
                };
                buf = if !description_known {
                    rock.to_owned()
                } else if let Some(un) = un
                    && !name_known
                {
                    called(&mut buf, rock, un);
                    buf
                } else if !name_known {
                    format!("{description} {rock}")
                } else if gem_stone(object_type, object_class.material) {
                    format!("{actual_name} stone")
                } else {
                    actual_name.to_owned()
                };
            }
            _ => unreachable!("the caller matches the jewel and magic classes"),
        }
        buf
    }

    /// The name of a weapon, venom, tool, armor, food, coins, chain, rock or
    /// ball, and whether it is still to be made plural.
    /// C: objnam.c:xname_flags()
    fn name_of_physical_item(
        &mut self,
        o: &Object,
        naming: &ObjectNaming,
        mut pluralize: bool,
    ) -> (String, bool) {
        let ObjectNaming {
            object,
            object_type,
            object_class,
            actual_name,
            description,
            called_as: un,
            species,
            name_known,
            known,
            description_known,
            ..
        } = *naming;
        let called = |buf: &mut String, prefix: &str, un: &str| {
            called_name(buf, crate::interface::message::BUFSZ - PREFIX, prefix, un);
        };
        let mut buf = String::new();
        match o.class {
            WEAPON_CLASS | VENOM_CLASS | TOOL_CLASS => {
                if o.class == WEAPON_CLASS
                    && self.objects.is_poisonable(&self.catalog, object)
                    && o.poisoned()
                {
                    buf.push_str("poisoned ");
                }
                let wet_towel = object_type == TOWEL && o.special > 0;
                if object_type == LENSES {
                    buf = "pair of ".to_owned();
                } else if wet_towel {
                    buf = (if o.special < 3 { "moist " } else { "wet " }).to_owned();
                }
                match un {
                    Some(un) if description_known && !name_known => {
                        called(&mut buf, description, un)
                    }
                    _ => buf.push_str(if !description_known || !name_known {
                        description
                    } else {
                        actual_name
                    }),
                }
                if object_type == FIGURINE && species != i32::from(NON_PM.0) {
                    let monster_name = self.objects.object_monster_name(&self.catalog, object);
                    buf.push_str(&format!(" of {}{monster_name}", just_an(monster_name)));
                } else if wet_towel && self.options.wizard_mode {
                    buf.push_str(&format!(" ({})", o.special));
                }
            }
            ARMOR_CLASS => {
                if (GRAY_DRAGON_SCALES..=YELLOW_DRAGON_SCALES).contains(&object_type) {
                    buf = format!("set of {actual_name}");
                } else {
                    if object_class.subtype == ARM_BOOTS || object_class.subtype == ARM_GLOVES {
                        buf.push_str("pair of ");
                    } else if object_class.subtype == ARM_SHIELD && !description_known {
                        if (ELVEN_SHIELD..=ORCISH_SHIELD).contains(&object_type) {
                            buf.push_str("shield");
                        } else if object_type == SHIELD_OF_REFLECTION {
                            buf.push_str("smooth shield");
                        }
                    }
                    if !(object_class.subtype == ARM_SHIELD
                        && !description_known
                        && ((ELVEN_SHIELD..=ORCISH_SHIELD).contains(&object_type)
                            || object_type == SHIELD_OF_REFLECTION))
                    {
                        match un {
                            Some(un) if !name_known => {
                                let name = self.armor_simple_name(object);
                                called(&mut buf, &name, un);
                            }
                            _ => buf.push_str(if name_known { actual_name } else { description }),
                        }
                    }
                }
            }
            FOOD_CLASS => {
                if object_type == SLIME_MOLD {
                    let f = self
                        .catalog
                        .fruits
                        .iter()
                        .find(|f| f.id == i32::from(o.special));
                    match f {
                        None => buf.push_str("fruit"),
                        Some(f) => {
                            buf = String::from_utf8_lossy(&f.name).into_owned();
                            if pluralize {
                                let s = make_singular(buf.as_bytes());
                                buf = String::from_utf8_lossy(&make_plural(&s)).into_owned();
                                pluralize = false;
                            }
                        }
                    }
                } else {
                    if self.options.instance_flags.partly_eaten_hack && o.nutrition_left != 0 {
                        buf.push_str("partly eaten ");
                    }
                    if o.globby {
                        let size = if o.weight <= 100 {
                            "small"
                        } else if o.weight <= 300 {
                            "medium"
                        } else if o.weight <= 500 {
                            "large"
                        } else {
                            "very large"
                        };
                        buf.push_str(&format!("{size} {actual_name}"));
                    } else {
                        buf.push_str(actual_name);
                        if object_type == TIN && known {
                            self.tin_details(object, species, &mut buf);
                        }
                    }
                }
            }
            COIN_CLASS | CHAIN_CLASS => buf = actual_name.to_owned(),
            ROCK_CLASS => {
                if object_type == STATUE && species != i32::from(NON_PM.0) {
                    let statue_species_name =
                        self.objects.object_monster_name(&self.catalog, object);
                    let monster_type = &self.catalog.monster_types[species as usize];
                    let article = if monster_type.type_is_proper_name() {
                        ""
                    } else if the_unique_monster(monster_type) {
                        "the "
                    } else {
                        just_an(statue_species_name)
                    };
                    buf = format!(
                        "{}{actual_name} of {article}{statue_species_name}",
                        if self.hero_extras.role.species == PM_ARCHEOLOGIST
                            && o.special & CORPSTAT_HISTORIC != 0
                        {
                            "historic "
                        } else {
                            ""
                        }
                    );
                } else if object_type == BOULDER && o.corpse_species == 1 {
                    // C `next_boulder`, which shares `corpse_species`.
                    buf = format!("next {actual_name}");
                    self.objects.get_mut(object).corpse_species = 0;
                } else {
                    buf = actual_name.to_owned();
                }
            }
            BALL_CLASS => {
                buf = format!(
                    "{}heavy iron ball",
                    if o.weight > object_class.weight {
                        "very "
                    } else {
                        ""
                    }
                );
            }
            // Only a damaged file gives an object a class without a name.
            _ => {
                buf = format!("glorkum {} {} {}", o.class, object_type.0, o.special);
                self.impossible(&format!("xname_flags: {buf}"));
            }
        }
        (buf, pluralize)
    }

    /// Adds what tin `object` holds to `buf`, which ends with "tin".
    /// C: eat.c:tin_details()
    fn tin_details(&mut self, object: ObjectId, species: i32, buf: &mut String) {
        /// C: tintxts[].txt
        const TINTXTS: [&str; 15] = [
            "rotten",
            "homemade",
            "soup made from",
            "french fried",
            "pickled",
            "boiled",
            "smoked",
            "dried",
            "deep fried",
            "szechuan",
            "broiled",
            "stir fried",
            "sauteed",
            "candied",
            "pureed",
        ];
        const ROTTEN_TIN: i32 = 0;
        const HOMEMADE_TIN: i32 = 1;
        const SPINACH_TIN: i32 = -1;
        let r = self.objects.tin_variety(&mut self.rng, object, true);
        if r == SPINACH_TIN {
            buf.push_str(" of spinach");
        } else if species == i32::from(NON_PM.0) {
            *buf = "empty tin".to_owned();
        } else {
            let o = self.objects.get(object);
            if (o.contents_known || self.options.instance_flags.override_id != 0) && o.special < 0 {
                if r == ROTTEN_TIN || r == HOMEMADE_TIN {
                    *buf = format!("{} {buf} of ", TINTXTS[r as usize]);
                } else {
                    buf.push_str(&format!(" of {} ", TINTXTS[r as usize]));
                }
            } else {
                buf.push_str(" of ");
            }
            let monster_type = &self.catalog.monster_types[species as usize];
            let name =
                monster_type.names[NEUTRAL as usize].expect("every monster type has a neuter name");
            if monster_type.vegetarian() {
                buf.push_str(name);
            } else {
                buf.push_str(&format!("{name} meat"));
            }
        }
    }

    /// Whether `object` is a unique object that "the" goes with.
    /// C: objnam.c:the_unique_obj()
    pub(crate) fn the_unique_object(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let known = o.known || self.options.instance_flags.override_id != 0;
        if !o.description_known && self.options.instance_flags.override_id == 0 {
            false
        } else if o.kind == FAKE_AMULET_OF_YENDOR && !known {
            true // lie
        } else {
            self.catalog.object_types.types[o.kind.index()].unique
                && (known || o.kind == AMULET_OF_YENDOR)
        }
    }

    /// Adds "rusty ", "very burnt " and the like for `object` to `prefix`.
    /// C: objnam.c:add_erosion_words()
    fn add_erosion_words(&self, object: ObjectId, prefix: &mut String) {
        let o = self.objects.get(object);
        let is_crysknife = o.kind == CRYSKNIFE;
        let rust_known = if self.options.instance_flags.override_id == 0 {
            o.erosion_proof_known
        } else {
            true
        };
        if !self.objects.is_damageable(&self.catalog, object) && !is_crysknife {
            return;
        }
        let degree = |n: u8| match n {
            2 => "very ",
            3 => "thoroughly ",
            _ => "",
        };
        if o.erosion != 0 && !is_crysknife {
            prefix.push_str(degree(o.erosion));
            prefix.push_str(if self.objects.is_rust_prone(&self.catalog, object) {
                "rusty "
            } else if self.objects.is_crackable(&self.catalog, object) {
                "cracked "
            } else {
                "burnt "
            });
        }
        if o.corrosion != 0 && !is_crysknife {
            prefix.push_str(degree(o.corrosion));
            prefix.push_str(if self.objects.is_corrodeable(&self.catalog, object) {
                "corroded "
            } else {
                "rotted "
            });
        }
        if rust_known && o.erosion_proof {
            prefix.push_str(if is_crysknife {
                "fixed "
            } else if self.objects.is_rust_prone(&self.catalog, object) {
                "rustproof "
            } else if self.objects.is_corrodeable(&self.catalog, object) {
                "corrodeproof "
            } else if self.objects.is_flammable(&self.catalog, object) {
                "fireproof "
            } else if self.objects.is_crackable(&self.catalog, object) {
                "tempered "
            } else if self.objects.is_rottable(&self.catalog, object) {
                "rotproof "
            } else {
                ""
            });
        }
    }

    /// The full name of `object`: its count or article, curse state,
    /// enchantment and what the hero does with it.
    /// C: objnam.c:doname()
    pub fn full_object_name(&mut self, object: ObjectId) -> String {
        self.full_object_name_base(object, 0)
    }

    /// [`Game::full_object_name`] with a shop price for an object for sale.
    /// C: objnam.c:doname_with_price()
    pub(crate) fn full_object_name_with_price(&mut self, object: ObjectId) -> String {
        self.full_object_name_base(object, DONAME_WITH_PRICE)
    }

    /// [`Game::full_object_name`] with the gender of a corpse that
    /// [`Context::mark_puzzling_corpses`] marked.
    /// C: objnam.c:doname_with_cgender()
    pub fn full_object_name_with_gender(&mut self, object: ObjectId) -> String {
        self.full_object_name_base(object, DONAME_FORCE_GENDER)
    }

    /// [`Game::full_object_name_with_price`] with the gender of a corpse
    /// that [`Context::mark_puzzling_corpses`] marked.
    /// C: objnam.c:doname_with_price_and_cgender()
    pub fn full_object_name_with_price_and_gender(&mut self, object: ObjectId) -> String {
        self.full_object_name_base(object, DONAME_WITH_PRICE | DONAME_FORCE_GENDER)
    }

    /// [`Game::full_object_name`] with "some" for a count the hero has not seen.
    /// C: objnam.c:doname_vague_quan()
    pub(crate) fn full_object_name_vague_quantity(&mut self, object: ObjectId) -> String {
        self.full_object_name_base(object, DONAME_VAGUE_QUAN)
    }

    /// C: objnam.c:doname_base()
    fn full_object_name_base(&mut self, object: ObjectId, name_flags: u32) -> String {
        let with_price = name_flags & DONAME_WITH_PRICE != 0;
        let vague_quan = name_flags & DONAME_VAGUE_QUAN != 0;
        let with_corpse_genders = name_flags & DONAME_FORCE_GENDER != 0;
        let mut base = self.object_name(object);
        let o = self.objects.get(object).clone();
        let (known, description_known, contents_known, buc_known, lock_known) =
            if self.options.instance_flags.override_id != 0 {
                (true, true, true, true, true)
            } else {
                (
                    o.known,
                    o.description_known,
                    o.contents_known,
                    o.buc_known,
                    o.lock_known,
                )
            };

        let mut is_poisoned = false;
        if base.starts_with("poisoned ") && o.poisoned() {
            base.drain(..9);
            is_poisoned = true;
        }
        // A fruit given an artifact's name is formatted like the artifact.
        let artifact_name = if o.kind == SLIME_MOLD {
            crate::object::artifact::find_artifact_by_name(
                &self.catalog.artifacts.list,
                base.as_bytes(),
                false,
            )
            .map(|(name, _)| name)
        } else {
            None
        };
        let fake_artifact = artifact_name.is_some();
        let force_the =
            artifact_name.is_some_and(|a| compare_ignore_case_n(a.as_bytes(), b"the ", 4) == 0);

        let mut prefix = String::new();
        if o.quantity != 1 {
            if description_known || !vague_quan {
                prefix = format!("{} ", o.quantity);
            } else {
                prefix = "some ".to_owned();
            }
        } else if o.kind == CORPSE {
            // No article: corpse_xname() supplies it.
        } else if force_the || self.object_is_proper_name(object) || self.the_unique_object(object)
        {
            if compare_ignore_case_n(base.as_bytes(), b"the ", 4) == 0 {
                base.drain(..4);
            }
            prefix = "the ".to_owned();
        } else if !fake_artifact {
            prefix = "a ".to_owned();
        }

        let has_contents = o.contents.is_some();
        prefix = self.add_condition_words(&o, contents_known, known, buc_known, lock_known, prefix);
        if contents_known && has_contents {
            let item_count = self.count_contents(object, false, false, true, false);
            base.push_str(&format!(
                " containing {item_count} item{}",
                plural_suffix(item_count)
            ));
        }

        (prefix, base) = self.add_class_words(
            object,
            &o,
            known,
            is_poisoned,
            with_corpse_genders,
            (prefix, base),
        );

        if matches!(o.kind, STATUE | CORPSE | FIGURINE)
            && self.options.wizard_mode
            && self.options.instance_flags.wizmgender
        {
            let gender = match o.special & CORPSTAT_GENDER {
                0 => "unspecified gender",
                CORPSTAT_MALE => "male",
                CORPSTAT_FEMALE => "female",
                _ => "neuter",
            };
            base.push_str(&format!(" ({gender})"));
        }

        base = self.add_weapon_slot_words(object, &o, base);

        if self.options.instance_flags.suppress_price == 0 {
            let suffix = self.price_suffix(object, with_price);
            // Prices quoted before go after a name with no price, of an
            // object whose look is known; for an object asked about for its
            // price, the hero must have seen it even with `override_id`.
            let seen = if with_price {
                o.description_known
            } else {
                description_known
            };
            let quotes = suffix.is_empty()
                && self.options.instance_flags.price_quotes
                && seen
                && !self.catalog.object_types.types[o.kind.index()].name_known;
            base.push_str(&suffix);
            if quotes {
                base.push_str(&self.catalog.price_quote(o.kind));
            }
        }

        if let Some(rest) = prefix.strip_prefix("a ") {
            let rest = rest.to_owned();
            let article = just_an(if rest.is_empty() { &base } else { &rest });
            prefix = format!("{article}{rest}");
        }
        if self.options.wizard_mode && self.options.instance_flags.wizweight {
            // C means arbitrary units of measure.
            let weight = o.weight;
            match base.strip_suffix(')').filter(|_| with_price) {
                Some(start) => base = format!("{start}, {weight} aum)"),
                None => base.push_str(&format!(" ({weight} aum)")),
            }
        }
        let mut out = prefix + &base;
        out.truncate(crate::interface::message::BUFSZ - 1);
        out
    }

    /// Adds to `prefix` the words for the object's condition: empty,
    /// cursed or blessed, trapped, locked, greased.
    /// C: objnam.c:doname_base()
    fn add_condition_words(
        &self,
        o: &Object,
        contents_known: bool,
        known: bool,
        buc_known: bool,
        lock_known: bool,
        mut prefix: String,
    ) -> String {
        let is_container = is_container(o.kind);
        let has_contents = o.contents.is_some();
        if contents_known
            && (if o.kind == BAG_OF_TRICKS || o.kind == HORN_OF_PLENTY {
                o.special == 0 && !known
            } else {
                (is_container || o.kind == STATUE) && !has_contents
            })
        {
            prefix.push_str("empty ");
        }

        if buc_known
            && o.class != COIN_CLASS
            && (o.kind != POT_WATER
                || !self.catalog.object_types.types[POT_WATER.index()].name_known
                || (!o.cursed && !o.blessed))
        {
            if o.cursed {
                prefix.push_str("cursed ");
            } else if o.blessed {
                prefix.push_str("blessed ");
            } else if !self.flags.implicit_uncursed
                || ((!known
                    || !self.catalog.object_types.types[o.kind.index()].charged
                    || o.class == ARMOR_CLASS
                    || o.class == RING_CLASS)
                    && o.kind != SCR_MAIL
                    && o.kind != FAKE_AMULET_OF_YENDOR
                    && o.kind != AMULET_OF_YENDOR
                    && self.hero_extras.role.species != PM_CLERIC)
            {
                prefix.push_str("uncursed ");
            }
        }

        let is_box = (LARGE_BOX..=CHEST).contains(&o.kind);
        if is_box && o.trapped && o.trap_known && o.description_known {
            prefix.push_str("trapped ");
        }
        if lock_known && is_box {
            prefix.push_str(if o.lock_broken {
                "broken "
            } else if o.locked {
                "locked "
            } else {
                "unlocked "
            });
        }
        if o.greased {
            prefix.push_str("greased ");
        }
        prefix
    }

    /// Adds to the prefix and the base name what the object's class
    /// shows: worn, erosion, enchantment, charges, lit, eaten, attached.
    /// C: objnam.c:doname_base()
    fn add_class_words(
        &mut self,
        object: ObjectId,
        o: &Object,
        known: bool,
        is_poisoned: bool,
        with_corpse_genders: bool,
        (mut prefix, mut base): (String, String),
    ) -> (String, String) {
        let class = if self.objects.is_weapon_tool(&self.catalog, object) {
            WEAPON_CLASS
        } else {
            o.class
        };
        let mut ring_suffix = false;
        match class {
            AMULET_CLASS => {
                if o.worn_mask.contains(W_AMUL) {
                    base.push_str(" (being worn)");
                }
            }
            ARMOR_CLASS | WEAPON_CLASS => {
                if class == ARMOR_CLASS && o.worn_mask.intersects(W_ARMOR) {
                    base.push_str(if self.hero_extras.worn.skin == Some(object) {
                        " (embedded in your skin)"
                    } else if self.hero_extras.doffing(&self.context, object) {
                        " (being doffed)"
                    } else if self.hero_extras.donning(&self.context, object) {
                        " (being donned)"
                    } else {
                        " (being worn)"
                    });
                    if Some(object) == self.hero_extras.worn.gloves && self.hero.glib() {
                        // Bug-compatible with C (UB-048): the first ")" stays.
                        base.push_str("; slippery)");
                    }
                    if !self.hero.blind() && o.lit && self.objects.artifact_light(object) {
                        let how = self
                            .objects
                            .artifact_light_description(&self.hero_extras, object);
                        base.pop();
                        base.push_str(&format!(", {how} lit)"));
                    }
                }
                if is_poisoned {
                    prefix.push_str("poisoned ");
                }
                self.add_erosion_words(object, &mut prefix);
                if known {
                    prefix.push_str(&format!("{:+} ", o.special));
                }
            }
            TOOL_CLASS => {
                if o.worn_mask.intersects(W_TOOL | W_SADDLE) {
                    base.push_str(" (being worn)");
                } else if o.kind == LEASH && o.corpse_species != 0 {
                    let pet = o.corpse_species as u32;
                    let pets = self.monsters.monster_chain(self.level.monsters);
                    let pet_found = pets.into_iter().find(|&m| {
                        let m = self.monsters.get(m);
                        m.id == pet && !m.is_dead()
                    });
                    match pet_found {
                        Some(pet) => {
                            let name = self.monster_name_never_it(pet);
                            base.push_str(&format!(" (attached to {name})"));
                        }
                        None => {
                            self.impossible(&format!("leashed monster #{pet} not found"));
                            self.objects.get_mut(object).corpse_species = 0;
                        }
                    }
                } else if o.kind == CANDELABRUM_OF_INVOCATION {
                    base.push_str(&format!(
                        " ({} of 7 candle{}{})",
                        o.special,
                        plural_suffix(i64::from(o.special)),
                        if o.lit { ", lit" } else { " attached" }
                    ));
                } else if o.kind == OIL_LAMP
                    || o.kind == MAGIC_LAMP
                    || o.kind == BRASS_LANTERN
                    || o.kind == TALLOW_CANDLE
                    || o.kind == WAX_CANDLE
                {
                    if o.kind == TALLOW_CANDLE || o.kind == WAX_CANDLE {
                        let full_burn_time =
                            20 * i64::from(self.catalog.object_types.types[o.kind.index()].cost);
                        // While it is lit its timer has the rest.
                        let mut turns_left = o.age;
                        if o.lit {
                            use crate::timer::{BURN_OBJECT, TimerArg};
                            turns_left += self
                                .level_extras
                                .peek_timer(BURN_OBJECT, TimerArg::Object(object))
                                - self.clock.moves;
                        }
                        if turns_left < full_burn_time {
                            prefix.push_str("partly used ");
                        }
                    }
                    if o.lit {
                        base.push_str(" (lit)");
                    }
                } else if self.catalog.object_types.types[o.kind.index()].charged && known {
                    base.push_str(&format!(" ({}:{})", o.recharge_count, o.special));
                }
            }
            WAND_CLASS => {
                if known {
                    base.push_str(&format!(" ({}:{})", o.recharge_count, o.special));
                }
            }
            POTION_CLASS => {
                if o.kind == POT_OIL && o.lit {
                    base.push_str(" (lit)");
                }
            }
            RING_CLASS => ring_suffix = true,
            FOOD_CLASS => {
                if o.nutrition_left != 0 {
                    prefix.push_str("partly eaten ");
                }
                if o.kind == CORPSE {
                    let mut corpse_name_flags =
                        (if o.quantity != 1 { 0 } else { CXN_ARTICLE }) | CXN_NOCORPSE;
                    // A letter outside a-z and A-Z is never marked.
                    if with_corpse_genders
                        && inventory_letter_index(o.inventory_letter)
                            .is_some_and(|i| self.context.loop_state.puzzling_letters & 1 << i != 0)
                    {
                        corpse_name_flags |= CXN_ADDGNDR;
                    }
                    let corpse_text = self.objects.corpse_name(
                        &self.catalog,
                        object,
                        Some(&prefix),
                        corpse_name_flags,
                    );
                    prefix = format!("{corpse_text} ");
                } else if o.kind == EGG {
                    if (0..i32::from(NUMMONS)).contains(&o.corpse_species)
                        && (known
                            || self.catalog.monster_vitals[o.corpse_species as usize]
                                .flags
                                .intersects(MV_KNOWS_EGG))
                    {
                        let name = self.catalog.monster_types[o.corpse_species as usize].names
                            [NEUTRAL as usize]
                            .expect("every monster type has a neuter name");
                        prefix.push_str(&format!("{name} "));
                        if o.special == 1 {
                            base.push_str(" (laid by you)");
                        }
                    }
                } else if o.kind == MEAT_RING {
                    ring_suffix = true;
                }
            }
            BALL_CLASS | CHAIN_CLASS => {
                self.add_erosion_words(object, &mut prefix);
                if o.worn_mask.intersects(W_BALL | W_CHAIN) {
                    base.push_str(&format!(
                        " ({} to you)",
                        if o.worn_mask.contains(W_BALL) {
                            "chained"
                        } else {
                            "attached"
                        }
                    ));
                }
            }
            _ => {}
        }
        if ring_suffix {
            if o.worn_mask.contains(W_RINGR) {
                base.push_str(" (on right ");
            }
            if o.worn_mask.contains(W_RINGL) {
                base.push_str(" (on left ");
            }
            if o.worn_mask.intersects(W_RING) {
                base.push_str(&format!("{})", self.hero.body_part(&self.catalog, HAND)));
            }
            if known && self.catalog.object_types.types[o.kind.index()].charged {
                prefix.push_str(&format!("{:+} ", o.special));
            }
        }
        (prefix, base)
    }

    /// Adds to `base` whether the object is wielded, the alternate weapon
    /// or quivered.
    /// C: objnam.c:doname_base()
    fn add_weapon_slot_words(&mut self, object: ObjectId, o: &Object, mut base: String) -> String {
        if o.worn_mask.contains(W_WEP) && !self.context.loop_state.merging_into_wielded {
            let two_weapon_primary =
                Some(object) == self.hero_extras.worn.weapon && self.hero.two_weapon;
            let tethered = o.kind == AKLYS;
            if (o.quantity != 1
                || if o.class == WEAPON_CLASS {
                    self.objects.is_ammo(&self.catalog, object)
                        || self.objects.is_missile(&self.catalog, object)
                } else {
                    !self.objects.is_weapon_tool(&self.catalog, object)
                })
                && !two_weapon_primary
            {
                base.push_str(" (wielded)");
            } else {
                let hand = self.hero.body_part(&self.catalog, HAND);
                let hand_s = if self.objects.bimanual(&self.catalog, object) {
                    String::from_utf8_lossy(&make_plural(hand.as_bytes())).into_owned()
                } else {
                    format!(
                        "{} {hand}",
                        if self.hero.is_right_handed() {
                            "right"
                        } else {
                            "left"
                        }
                    )
                };
                base.push_str(&format!(
                    " ({} {hand_s})",
                    if tethered {
                        "tethered to"
                    } else if two_weapon_primary {
                        "wielded in"
                    } else {
                        "weapon in"
                    }
                ));
                // Describe its light in the same parentheses.
                let light = if self.hero.blind() {
                    None
                } else if self.context.warned_monster_count != 0
                    && Some(object) == self.hero_extras.worn.weapon
                    && self.hero.properties[WARN_OF_MON].extrinsic.contains(W_WEP)
                {
                    Some(self.hero.warning_glow(
                        &self.context,
                        &mut self.rng,
                        ArtifactNumber(o.artifact.into()),
                    ))
                } else if o.lit && self.objects.artifact_light(object) {
                    Some(format!(
                        "{} lit",
                        self.objects
                            .artifact_light_description(&self.hero_extras, object)
                    ))
                } else {
                    None
                };
                if let Some(light) = light {
                    base.pop();
                    base.push_str(&format!(", {light})"));
                }
            }
        }
        if o.worn_mask.contains(W_SWAPWEP) {
            if self.hero.two_weapon {
                base.push_str(&format!(
                    " (wielded in {} {})",
                    if self.hero.is_right_handed() {
                        "left"
                    } else {
                        "right"
                    },
                    self.hero.body_part(&self.catalog, HAND)
                ));
            } else {
                base.push_str(&format!(
                    " (alternate weapon{}; not wielded)",
                    plural_suffix(o.quantity)
                ));
            }
        }
        if o.worn_mask.contains(W_QUIVER) {
            let quantity_type = match o.class {
                WEAPON_CLASS => {
                    if !self.objects.is_ammo(&self.catalog, object) {
                        3
                    } else if self.catalog.object_types.types[o.kind.index()].subtype != -P_BOW.0 {
                        2
                    } else {
                        1
                    }
                }
                RING_CLASS | AMULET_CLASS | WAND_CLASS | COIN_CLASS | GEM_CLASS => 2,
                _ => 3,
            };
            base.push_str(match quantity_type {
                1 => " (in quiver)",
                2 => " (in quiver pouch)",
                _ => " (at the ready)",
            });
        }
        base
    }

    /// `function`'s name for `object` as if there were only one; a corpse's
    /// `object_name()` becomes its `object_name_with_corpse()`.
    /// C: objnam.c:singular()
    pub(crate) fn singular(
        &mut self,
        object: ObjectId,
        function: fn(&mut Game, ObjectId) -> String,
    ) -> String {
        let name_of: fn(&mut Game, ObjectId) -> String = Game::object_name;
        let function =
            if self.objects.get(object).kind == CORPSE && std::ptr::fn_addr_eq(function, name_of) {
                Game::object_name_with_corpse as fn(&mut Game, ObjectId) -> String
            } else {
                function
            };
        let saved_quantity = self.objects.get(object).quantity;
        self.objects.get_mut(object).quantity = 1;
        let name = function(self, object);
        self.objects.get_mut(object).quantity = saved_quantity;
        name
    }

    /// [`Game::object_name`] with a corpse's monster type.
    /// C: objnam.c:cxname()
    pub fn object_name_with_corpse(&mut self, object: ObjectId) -> String {
        if self.objects.get(object).kind == CORPSE {
            return self
                .objects
                .corpse_name(&self.catalog, object, None, CXN_NORMAL);
        }
        self.object_name(object)
    }

    /// [`Game::object_name_with_corpse`] as if there were only one.
    /// C: objnam.c:cxname_singular()
    pub(in crate::object) fn object_name_with_corpse_singular(
        &mut self,
        object: ObjectId,
    ) -> String {
        if self.objects.get(object).kind == CORPSE {
            return self
                .objects
                .corpse_name(&self.catalog, object, None, CXN_SINGULAR);
        }
        self.object_name_with_flags(object, true)
    }

    /// The name of `object` as the cause of the hero's death: fully known,
    /// without its curse state, erosion proofing, contents, grease or poison.
    /// C: objnam.c:killer_xname()
    pub fn killer_object_name(&mut self, object: ObjectId) -> String {
        if self.objects.get(object).artifact != 0 {
            return self.bare_artifact_name(object);
        }
        let saved_object = self.objects.get(object).clone();
        {
            let o = self.objects.get_mut(object);
            o.known = true;
            o.description_known = true;
            o.buc_known = false;
            o.erosion_proof_known = false;
            o.contents_known = false;
            o.greased = false;
            if o.kind != POT_WATER {
                o.blessed = false;
                o.cursed = false;
            } else {
                o.buc_known = true;
            }
            o.set_poisoned(false);
            if let Some(e) = o.extensions.as_mut() {
                e.name = None;
            }
        }
        let object_type = saved_object.kind;
        let saved_name_known = self.catalog.object_types.types[object_type.index()].name_known;
        self.catalog.object_types.types[object_type.index()].name_known = true;
        let mut buf = if object_type == CORPSE {
            self.objects
                .corpse_name(&self.catalog, object, None, CXN_NORMAL)
        } else if object_type == SLIME_MOLD {
            format!("deadly slime mold{}", plural_suffix(saved_object.quantity))
        } else {
            self.object_name(object)
        };
        if saved_object.quantity == 1 && !buf.contains("'s ") && !buf.contains("s' ") {
            buf = if self.object_is_proper_name(object) || self.the_unique_object(object) {
                self.catalog.the(&mut self.program, &buf)
            } else {
                an(&buf)
            };
        }
        self.catalog.object_types.types[object_type.index()].name_known = saved_name_known;
        *self.objects.get_mut(object) = saved_object;
        buf
    }

    /// "N name verbs" for `object`: its count (if more than one), its
    /// `object_name_with_corpse()` and `verb` in the right tense.
    /// C: objnam.c:aobjnam()
    pub fn object_name_with_verb(&mut self, object: ObjectId, verb: Option<&str>) -> String {
        let quantity = self.objects.get(object).quantity;
        let mut base = self.object_name_with_corpse(object);
        if quantity != 1 {
            base = format!("{quantity} {base}");
        }
        if let Some(verb) = verb {
            // The name is shortened if need be so that the verb fits.
            let tense = self.objects.object_tense(&self.catalog, object, verb);
            let room = crate::interface::message::BUFSZ.saturating_sub(2 + tense.len());
            base.truncate(base.floor_char_boundary(room));
            base.push(' ');
            base.push_str(&tense);
        }
        base
    }

    /// "The name verbs" for `object`.
    /// C: objnam.c:Tobjnam()
    pub fn the_object_with_verb(&mut self, object: ObjectId, verb: Option<&str>) -> String {
        let x = self.object_name(object);
        let mut base = self.catalog.the_upper(&mut self.program, &x);
        if let Some(verb) = verb {
            base.push(' ');
            base.push_str(&self.objects.object_tense(&self.catalog, object, verb));
        }
        base
    }

    /// The most basic name of `object`: its type's description or, if
    /// discovered, its name, without the hero's own name for it.
    /// C: objnam.c:minimal_xname()
    fn minimal_object_name(&mut self, object: ObjectId) -> String {
        let o = self.objects.get(object).clone();
        let object_type = o.kind;
        let saved_name_known = self.catalog.object_types.types[object_type.index()].name_known;
        let save_un = self.catalog.object_types.called_names[object_type.index()].take();
        if self.options.instance_flags.override_id != 0 {
            self.catalog.object_types.types[object_type.index()].name_known = true;
        } else if !o.description_known {
            self.catalog.object_types.types[object_type.index()].name_known = false;
        }
        let mut bare = crate::object::Object {
            kind: object_type,
            class: o.class,
            description_known: o.description_known || self.options.instance_flags.override_id != 0,
            known: if o.class == AMULET_CLASS {
                o.known
            } else {
                !self.catalog.object_types.types[object_type.index()].uses_known
            },
            quantity: 1,
            corpse_species: if object_type != BOULDER {
                i32::from(NON_PM.0)
            } else {
                0
            },
            ..crate::object::Object::default()
        };
        if object_type == SLIME_MOLD {
            bare.special = o.special;
        }
        // C formats a zeroed object on its stack (o_id 0, on no list).
        bare.id = 0;
        let tmp = self.objects.insert(bare);
        let mut s = self.distant_name(tmp, Game::object_name);
        self.objects.remove(tmp);
        if let Some(rest) = s.strip_prefix("uncursed ") {
            s = rest.to_owned();
        }
        self.catalog.object_types.types[object_type.index()].name_known = saved_name_known;
        self.catalog.object_types.called_names[object_type.index()] = save_un;
        s
    }

    /// The name `function` gives object `object` seen from where the hero is:
    /// only near enough (or an artifact) does seeing it count as seeing it
    /// up close.
    /// C: objnam.c:distant_name()
    pub(crate) fn distant_name(
        &mut self,
        object: ObjectId,
        function: fn(&mut Game, ObjectId) -> String,
    ) -> String {
        let r = if self.hero.xray_range > 2 {
            self.hero.xray_range
        } else {
            2
        };
        let near_distance = (r * r) * 2 - r;
        let saved_id = self.objects.get(object).id;
        if self.program.state.game_over {
            self.objects.get_mut(object).id = 0;
        }
        let near = self
            .object_location(object)
            .is_some_and(|(object_x, object_y)| {
                self.display.vision.can_see_location(object_x, object_y)
                    && (self.objects.get(object).artifact != 0
                        || self.hero.distance_to(object_x, object_y) <= near_distance)
            });
        let s = if near {
            function(self, object)
        } else {
            self.context.naming_from_afar += 1;
            let s = function(self, object);
            self.context.naming_from_afar -= 1;
            s
        };
        self.objects.get_mut(object).id = saved_id;
        s
    }

    /// [`Game::minimal_object_name`], plural if there are several.
    /// C: objnam.c:simpleonames()
    pub(crate) fn simple_object_names(&mut self, object: ObjectId) -> String {
        let s = self.minimal_object_name(object);
        if self.objects.get(object).quantity != 1 {
            return String::from_utf8_lossy(&make_plural(s.as_bytes())).into_owned();
        }
        s
    }

    /// [`Game::simple_object_names`] with "a", "an" or (for a unique object
    /// known as such) "the".
    /// C: objnam.c:ansimpleoname()
    pub fn a_simple_object_name(&mut self, object: ObjectId) -> String {
        let s = self.simple_object_names(object);
        let mut object_type = self.objects.get(object).kind;
        if object_type == FAKE_AMULET_OF_YENDOR {
            object_type = AMULET_OF_YENDOR;
        }
        let object_class = &self.catalog.object_types.types[object_type.index()];
        if object_class.unique && object_class.name.is_some_and(|n| n == s) {
            self.catalog.the(&mut self.program, &s)
        } else if self.objects.get(object).quantity == 1 {
            an(&s)
        } else {
            s
        }
    }

    /// [`Game::simple_object_names`] with "the".
    /// C: objnam.c:thesimpleoname()
    pub fn the_simple_object_name(&mut self, object: ObjectId) -> String {
        let s = self.simple_object_names(object);
        self.catalog.the(&mut self.program, &s)
    }

    /// The actual name of `object`'s type, discovered or not.
    /// C: objnam.c:actualoname()
    pub(crate) fn actual_object_name(&mut self, object: ObjectId) -> String {
        self.options.instance_flags.override_id = 1;
        let result = self.minimal_object_name(object);
        self.options.instance_flags.override_id = 0;
        result
    }

    /// An artifact's name without "The", or else [`Game::object_name`].
    /// C: objnam.c:bare_artifactname()
    pub fn bare_artifact_name(&mut self, object: ObjectId) -> String {
        let art = self.objects.get(object).artifact;
        if art != 0 {
            let mut out = crate::object::artifact::artifact_name(
                &self.catalog.artifacts.list,
                i32::from(art),
            )
            .to_owned();
            if out.starts_with("The ") {
                out.replace_range(0..1, "t");
            }
            out
        } else {
            self.object_name(object)
        }
    }

    /// "your", "the" (or a shopkeeper's or monster's name) and a space,
    /// for `object`; nothing for a named unique monster's corpse.
    /// C: shk.c:shk_your()
    pub(crate) fn shopkeeper_your(&mut self, object: ObjectId) -> String {
        self.owner_prefix(object, false)
    }

    /// [`Game::shopkeeper_your`] as a shopkeeper says it: "my " for what
    /// they own.
    /// C: shk.c:my_your()
    pub(crate) fn shopkeeper_my_your(&mut self, object: ObjectId) -> String {
        self.owner_prefix(object, true)
    }

    /// C: shk.c:shk_your()
    /// C: shk.c:my_your()
    fn owner_prefix(&mut self, object: ObjectId, shopkeeper_says_my: bool) -> String {
        let o = self.objects.get(object).clone();
        let check_species = o.kind == CORPSE && (0..i32::from(NUMMONS)).contains(&o.corpse_species);
        if check_species
            && self.catalog.monster_types[o.corpse_species as usize].type_is_proper_name()
        {
            return String::new();
        }
        let mut buf = if check_species
            && the_unique_monster(&self.catalog.monster_types[o.corpse_species as usize])
        {
            "the".to_owned()
        } else {
            match self.object_owner_name(object, shopkeeper_says_my) {
                Some(owner) => owner,
                // C `the_your[carried(obj)]`
                None if o.location == crate::object::OBJ_INVENT => "your".to_owned(),
                None => "the".to_owned(),
            }
        };
        buf.push(' ');
        buf
    }

    /// "your name" for `object` (or "the name"); a carried, identified
    /// artifact keeps its own name.
    /// C: objnam.c:yname()
    pub fn your_object_name(&mut self, object: ObjectId) -> String {
        let s = self.object_name_with_corpse(object);
        let artifact = ArtifactNumber(i16::from(self.objects.get(object).artifact));
        if !self.objects.carried(object)
            || !self.object_is_proper_name(object)
            || artifact >= ART_ORB_OF_DETECTION
        {
            let mut out = self.shopkeeper_your(object);
            let room = crate::interface::message::BUFSZ - 1 - out.len();
            out.push_str(&s[..s.len().min(room)]);
            return out;
        }
        s
    }

    /// [`Game::your_object_name`] as the shopkeeper who owns `object` says
    /// it: "my name" rather than "Asidonhopo's name".
    /// C: objnam.c:my_your_name()
    pub fn my_your_name(&mut self, object: ObjectId) -> String {
        let s = self.object_name_with_corpse(object);
        let artifact = ArtifactNumber(i16::from(self.objects.get(object).artifact));
        if !self.objects.carried(object)
            || !self.object_is_proper_name(object)
            || artifact >= ART_ORB_OF_DETECTION
        {
            let mut out = self.shopkeeper_my_your(object);
            let room = crate::interface::message::BUFSZ - 1 - out.len();
            out.push_str(&s[..s.len().min(room)]);
            return out;
        }
        s
    }

    /// [`Game::your_object_name`] capitalized.
    /// C: objnam.c:Yname2()
    /// C: shk.c:Shk_Your()
    pub fn your_object_name_capitalized(&mut self, object: ObjectId) -> String {
        capitalized(self.your_object_name(object))
    }

    /// "your name verbs" for `object`.
    /// C: objnam.c:yobjnam()
    pub fn your_object_with_verb(&mut self, object: ObjectId, verb: Option<&str>) -> String {
        let s = self.object_name_with_verb(object, verb);
        let artifact = ArtifactNumber(i16::from(self.objects.get(object).artifact));
        if !self.objects.carried(object)
            || !self.object_is_proper_name(object)
            || artifact >= ART_ORB_OF_DETECTION
        {
            let mut out = self.shopkeeper_your(object);
            let room = crate::interface::message::BUFSZ - 1 - out.len();
            out.push_str(&s[..s.len().min(room)]);
            return out;
        }
        s
    }

    /// [`Game::your_object_with_verb`] capitalized.
    /// C: objnam.c:Yobjnam2()
    pub(crate) fn your_object_with_verb_capitalized(
        &mut self,
        object: ObjectId,
        verb: Option<&str>,
    ) -> String {
        capitalized(self.your_object_with_verb(object, verb))
    }

    /// "your simple name" for `object`.
    /// C: objnam.c:ysimple_name()
    pub(crate) fn your_simple_name(&mut self, object: ObjectId) -> String {
        let mut out = self.shopkeeper_your(object);
        let s = self.minimal_object_name(object);
        let room = crate::interface::message::BUFSZ - 1 - out.len();
        out.push_str(&s[..s.len().min(room)]);
        out
    }

    /// [`Game::your_simple_name`] capitalized.
    /// C: objnam.c:Ysimple_name2()
    pub fn your_simple_name_capitalized(&mut self, object: ObjectId) -> String {
        capitalized(self.your_simple_name(object))
    }

    /// [`Game::full_object_name`] capitalized.
    /// C: objnam.c:Doname2()
    pub fn full_object_name_capitalized(&mut self, object: ObjectId) -> String {
        capitalized(self.full_object_name(object))
    }

    /// What armor `armor` is called simply: "suit", "cloak", "helm" and
    /// so on.
    /// C: objnam.c:armor_simple_name()
    /// C: objnam.c:suit_simple_name()
    /// C: objnam.c:cloak_simple_name()
    /// C: objnam.c:helm_simple_name()
    /// C: objnam.c:gloves_simple_name()
    /// C: objnam.c:boots_simple_name()
    /// C: objnam.c:shield_simple_name()
    /// C: objnam.c:shirt_simple_name()
    pub(crate) fn armor_simple_name(&mut self, armor: ObjectId) -> String {
        let o = self.objects.get(armor);
        let object_type = o.kind;
        let description_known = o.description_known;
        let object_class = self.catalog.object_types.types[object_type.index()];
        match object_class.subtype {
            ARM_SUIT => {
                if (GRAY_DRAGON_SCALE_MAIL..=YELLOW_DRAGON_SCALE_MAIL).contains(&object_type) {
                    "dragon mail"
                } else if (GRAY_DRAGON_SCALES..=YELLOW_DRAGON_SCALES).contains(&object_type) {
                    "dragon scales"
                } else {
                    let n = object_class.name.unwrap_or("");
                    if n.len() > 5 && n.ends_with(" mail") {
                        "mail"
                    } else if n.len() > 7 && n.ends_with(" jacket") {
                        "jacket"
                    } else {
                        "suit"
                    }
                }
                .to_owned()
            }
            ARM_CLOAK => match object_type {
                ROBE => "robe",
                MUMMY_WRAPPING => "wrapping",
                ALCHEMY_SMOCK if object_class.name_known && description_known => "smock",
                ALCHEMY_SMOCK => "apron",
                _ => "cloak",
            }
            .to_owned(),
            // As C's `helm_simple_name()`, with obj.h:hard_helmet()
            ARM_HELM => (if object_class.material == METAL || object_class.material >= IRON {
                "helm"
            } else {
                "hat"
            })
            .to_owned(),
            ARM_GLOVES => {
                let n = if object_class.name_known {
                    object_class.name
                } else {
                    self.catalog.object_types.description(object_type.index())
                };
                if description_known && n.is_some_and(|n| n.contains("gauntlets")) {
                    "gauntlets"
                } else {
                    "gloves"
                }
                .to_owned()
            }
            ARM_BOOTS => {
                let d = self.catalog.object_types.description(object_type.index());
                if description_known
                    && (d.is_some_and(|d| d.contains("shoes"))
                        || (object_class.name_known
                            && object_class.name.is_some_and(|n| n.contains("shoes"))))
                {
                    "shoes"
                } else {
                    "boots"
                }
                .to_owned()
            }
            ARM_SHIELD => {
                if object_type == SHIELD_OF_REFLECTION {
                    (if description_known {
                        "silver shield"
                    } else {
                        "smooth shield"
                    })
                    .to_owned()
                } else {
                    "shield".to_owned()
                }
            }
            ARM_SHIRT => "shirt".to_owned(),
            // Only a damaged file gives armor another category, or an
            // armor's class to an object of another type.
            _ => {
                let s = self.simple_object_names(armor);
                // C prints the category as unsigned.
                let category = i32::from(object_class.subtype) as u32;
                self.impossible(&format!("unknown armor category ({s} => {category})"));
                s
            }
        }
    }

    /// What a mimic posing as an object is called.
    /// C: objnam.c:mimic_obj_name()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn mimic_object_name(&self, monster: crate::game::MonsterId) -> String {
        let m = self.monsters.get(monster);
        self.catalog
            .posing_object_name(&self.hero_extras, m.appearance_kind(), m.appearance)
    }
}

impl Catalog {
    /// `s` with "the" in front unless it is a proper name.
    /// C: objnam.c:the()
    pub fn the(&mut self, program: &mut Program, s: &str) -> String {
        if s.is_empty() {
            return "the []".to_owned();
        }
        let b = s.as_bytes();
        if compare_ignore_case_n(b, b"the ", 4) == 0 {
            let mut out = s.to_owned();
            out.replace_range(0..1, &(lower_char(b[0]) as char).to_string());
            return out;
        }
        let mut insert_the = false;
        let fruit_like_artifact = || {
            self.fruit_from_name(b, true).is_ok()
                && crate::object::artifact::find_artifact_by_name(&self.artifacts.list, b, false)
                    .is_none_or(|(a, _)| compare_ignore_case_n(a.as_bytes(), b"the ", 4) == 0)
        };
        if !b[0].is_ascii_uppercase()
            || fruit_like_artifact()
            || self.capitalized_monster_name(program, s)
        {
            insert_the = true;
        } else {
            // Probably a proper name.
            let last_space = s.rfind(' ').or_else(|| s.rfind('-'));
            if let Some(tmp) = last_space
                && !b[tmp + 1].is_ascii_uppercase()
            {
                // Capitalized adjectives; "the" unless it looks like
                // "Unique's corpse".
                insert_the = !s.contains('\'');
            } else if let Some(tmp) = last_space
                && s.find(' ').is_some_and(|first| first < tmp)
            {
                let of = find_substring_ignore_case(b, b" of ");
                let mut named = find_substring_ignore_case(b, b" named ");
                let called = find_substring_ignore_case(b, b" called ");
                if let Some(c) = called
                    && named.is_none_or(|n| c < n)
                {
                    named = Some(c);
                }
                if let Some(o) = of
                    && named.is_none_or(|n| o < n)
                {
                    insert_the = true;
                } else if named.is_none()
                    && s.len() >= 31
                    && &s[s.len() - 31..] == "Platinum Yendorian Express Card"
                {
                    insert_the = true;
                }
            }
        }
        let mut buf = if insert_the {
            "the ".to_owned()
        } else {
            String::new()
        };
        buf.push_str(s);
        buf.truncate(crate::interface::message::BUFSZ - 1);
        buf
    }

    /// [`Catalog::the`] capitalized.
    /// C: objnam.c:The()
    pub(crate) fn the_upper(&mut self, program: &mut Program, s: &str) -> String {
        capitalized(self.the(program, s))
    }

    /// Whether `word` starts with a capitalized monster name (real or
    /// hallucinatory) that takes "the".
    /// C: rumors.c:CapitalMon()
    pub(crate) fn capitalized_monster_name(&mut self, program: &mut Program, word: &str) -> bool {
        let w = word.as_bytes();
        if w.is_empty() || w[0] == lower_char(w[0]) {
            return false;
        }
        if self.capitalized_monsters.is_none() {
            self.init_capitalized_monsters(program);
        }
        self.capitalized_monsters
            .as_ref()
            .expect("they were made above if missing")
            .iter()
            .any(|name| {
                let n = name.as_bytes();
                w.len() >= n.len()
                    && w.starts_with(n)
                    && (w.len() == n.len() || w[n.len()] == b' ' || w[n.len()] == b'\'')
            })
    }

    /// The capitalized monster names that take "the": those in `mons[]`
    /// (but personal names) and those in the `bogus_monster_name` file.
    /// C: rumors.c:init_CapMons()
    /// C: rumors.c:unpadline()
    /// C: do_name.c:bogon_is_pname()
    fn init_capitalized_monsters(&mut self, program: &mut Program) {
        let mut names = Vec::new();
        for (i, monster_type) in self.monster_types.iter().enumerate().skip(LOW_PM.index()) {
            if i >= NUMMONS as usize {
                break;
            }
            if monster_type.generation_flags.intersects(G_UNIQ) && !the_unique_monster(monster_type)
            {
                continue;
            }
            for name in monster_type.names.iter().flatten() {
                let b = name.as_bytes();
                if b[0] != lower_char(b[0]) {
                    names.push((*name).to_owned());
                }
            }
        }
        // C silently leaves out the made-up names if it cannot open the file.
        let file = program.data_file("bogusmon").unwrap_or_default();
        let mut lines = file.split(|&c| c == b'\n');
        lines.next(); // "don't edit" comment
        for line in lines {
            let mut x = nethack_data::support::util::xor_crypt(line);
            while x.last() == Some(&b'_') {
                x.pop();
            }
            let (code, start) = match x.first() {
                Some(&c) if b"-_+|=".contains(&c) => (c, &x[1..]),
                _ => (0, &x[..]),
            };
            let is_proper_name = code != 0 && b"-+=".contains(&code);
            if let Some(&c0) = start.first()
                && c0 != lower_char(c0)
                && !is_proper_name
            {
                names.push(String::from_utf8_lossy(start).into_owned());
            }
        }
        self.capitalized_monsters = Some(names);
    }

    /// The name of object type `object_type` the hero would see, with its
    /// description, and what the player calls it.
    /// C: objnam.c:obj_typename()
    pub(crate) fn object_type_name(
        &self,
        hero_extras: &HeroExtras,
        object_type: ObjectTypeId,
    ) -> String {
        self.type_name(
            hero_extras,
            object_type,
            self.object_types.called_names[object_type.index()].as_deref(),
        )
    }

    /// [`Catalog::object_type_name`] with the player's name `un`.
    fn type_name(
        &self,
        hero_extras: &HeroExtras,
        object_type: ObjectTypeId,
        un: Option<&str>,
    ) -> String {
        let object_class = &self.object_types.types[object_type.index()];
        let mut actual_name = object_class.name;
        let mut description = self.object_types.description(object_type.index());
        let mut name_known = object_class.name_known;
        if hero_extras.role.species == PM_SAMURAI {
            actual_name = actual_name.map(|n| japanese_item_name(object_type, n));
            if object_type == WOODEN_HARP || object_type == MAGIC_HARP {
                description = Some("koto");
            }
        }
        let actual_name = actual_name.unwrap_or(
            if object_type > ObjectTypeId(0) && object_type.index() < MAXOCLASSES as usize {
                "generic"
            } else {
                "object?"
            },
        );
        let mut buf = String::new();
        let with_description = |mut buf: String| {
            if let Some(un) = un {
                let room = description.map_or(0, |description| description.len() + 3);
                called_name(&mut buf, crate::interface::message::BUFSZ - room, "", un);
            }
            if let Some(description) = description {
                buf.push_str(&format!(" ({description})"));
            }
            buf
        };
        match object_class.class {
            COIN_CLASS => return actual_name.to_owned(),
            POTION_CLASS => buf.push_str("potion"),
            SCROLL_CLASS => buf.push_str("scroll"),
            WAND_CLASS => buf.push_str("wand"),
            SPBOOK_CLASS => {
                if object_type != SPE_NOVEL {
                    buf.push_str("spellbook");
                } else {
                    buf.push_str(if name_known { "novel" } else { "book" });
                    name_known = false;
                }
            }
            RING_CLASS => buf.push_str("ring"),
            AMULET_CLASS => {
                buf.push_str(if name_known { actual_name } else { "amulet" });
                return with_description(buf);
            }
            _ => {
                if object_class.class == ARMOR_CLASS {
                    if object_class.subtype == ARM_GLOVES || object_class.subtype == ARM_BOOTS {
                        buf.push_str("pair of ");
                    } else if (GRAY_DRAGON_SCALES..=YELLOW_DRAGON_SCALES).contains(&object_type) {
                        buf.push_str("set of ");
                    }
                }
                if name_known {
                    buf.push_str(actual_name);
                    if gem_stone(object_type, object_class.material) {
                        buf.push_str(" stone");
                    }
                    return with_description(buf);
                }
                buf.push_str(description.unwrap_or(actual_name));
                if object_class.class == GEM_CLASS {
                    buf.push_str(if object_class.material == MINERAL {
                        " stone"
                    } else {
                        " gem"
                    });
                }
                if let Some(un) = un {
                    called_name(&mut buf, crate::interface::message::BUFSZ, "", un);
                }
                return buf;
            }
        }
        // Rings, scrolls, potions, wands and spellbooks.
        if name_known {
            if object_class.unique {
                buf = actual_name.to_owned();
            } else {
                buf.push_str(&format!(" of {actual_name}"));
            }
        }
        with_description(buf)
    }

    /// The name of the type of `object_type` without the hero's name for it or
    /// its description.
    /// C: objnam.c:simple_typename()
    pub(crate) fn simple_type_name(
        &self,
        hero_extras: &HeroExtras,
        object_type: ObjectTypeId,
    ) -> String {
        let s = self.type_name(hero_extras, object_type, None);
        match s.find(" (") {
            Some(i) => s[..i].to_owned(),
            None => s,
        }
    }

    /// [`Catalog::simple_type_name`] as if the type were discovered, for
    /// debugging feedback.
    /// C: objnam.c:safe_typename()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn safe_type_name(&mut self, hero_extras: &HeroExtras, object_type: ObjectTypeId) -> String {
        if !(0..NUM_OBJECTS).contains(&object_type.0)
            || self.object_types.types[object_type.index()].name.is_none()
        {
            return format!("glorkum[{}]", object_type.0);
        }
        let save = self.object_types.types[object_type.index()].name_known;
        self.object_types.types[object_type.index()].name_known = true;
        let result = self.simple_type_name(hero_extras, object_type);
        self.object_types.types[object_type.index()].name_known = save;
        result
    }

    /// What someone posing as object type `appearance` is called.
    /// C: objnam.c:mimic_obj_name()
    pub(crate) fn posing_object_name(
        &self,
        hero_extras: &HeroExtras,
        appearance_type: u8,
        appearance: u32,
    ) -> String {
        if appearance_type == crate::monster::creation::APPEARANCE_OBJECT {
            if appearance == GOLD_PIECE.0 as u32 {
                return "gold".to_owned();
            }
            if appearance != STRANGE_OBJECT.0 as u32 {
                return self.simple_type_name(hero_extras, ObjectTypeId(appearance as i16));
            }
        }
        "whatcha-may-callit".to_owned()
    }
}

impl ObjectStore {
    /// Whether the hero lacks some knowledge of `object`.
    /// C: objnam.c:not_fully_identified()
    pub(crate) fn not_fully_identified(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        if o.class == COIN_CLASS {
            return false;
        }
        if !o.known
            || !o.description_known
            || (!o.buc_known && o.kind != SCR_MAIL)
            || !catalog.object_types.types[o.kind.index()].name_known
        {
            return true;
        }
        if (!o.contents_known && (is_container(o.kind) || o.kind == STATUE))
            || (!o.lock_known && (LARGE_BOX..=CHEST).contains(&o.kind))
        {
            return true;
        }
        if o.artifact != 0 && catalog.undiscovered_artifact(ArtifactNumber(i16::from(o.artifact))) {
            return true;
        }
        if o.erosion_proof_known
            || (o.class != ARMOR_CLASS
                && o.class != WEAPON_CLASS
                && !self.is_weapon_tool(catalog, object)
                && o.class != BALL_CLASS)
        {
            false
        } else {
            self.is_damageable(catalog, object)
        }
    }

    /// The name of corpse (or glob) `object` with its monster type,
    /// `adjective` (C's curse state, "partly eaten" and the like) placed
    /// to suit the name, and the article `name_flags` asks for.
    /// C: objnam.c:corpse_xname()
    pub(crate) fn corpse_name(
        &self,
        catalog: &Catalog,
        object: ObjectId,
        adjective: Option<&str>,
        name_flags: u32,
    ) -> String {
        let o = self.get(object);
        let species = o.corpse_species;
        let ignore_quan = name_flags & CXN_SINGULAR != 0;
        let mut no_prefix = name_flags & CXN_NO_PFX != 0;
        let mut the_prefix = name_flags & CXN_PFX_THE != 0;
        let mut any_prefix = name_flags & CXN_ARTICLE != 0;
        let omit_corpse = name_flags & CXN_NOCORPSE != 0;
        let gender_prefix = name_flags & CXN_ADDGNDR != 0;
        let glob = o.kind != CORPSE && o.globby;
        let mut possessive = false;
        let monster_name = if glob {
            catalog.object_types.types[o.kind.index()]
                .name
                .unwrap_or("")
                .to_owned()
        } else if species == i32::from(NON_PM.0) {
            "thing".to_owned()
        } else {
            let mut monster_name = self.object_monster_name(catalog, object).to_owned();
            let monster_type = &catalog.monster_types[species as usize];
            if the_unique_monster(monster_type) || monster_type.type_is_proper_name() {
                monster_name = String::from_utf8_lossy(&nethack_data::support::util::s_suffix(
                    monster_name.as_bytes(),
                ))
                .into_owned();
                possessive = true;
                if monster_type.type_is_proper_name() {
                    no_prefix = true;
                } else if the_unique_monster(monster_type) && !no_prefix {
                    the_prefix = true;
                }
            }
            monster_name
        };
        if no_prefix {
            the_prefix = false;
            any_prefix = false;
        } else if the_prefix {
            any_prefix = false;
        }
        let mut name_text = String::new();
        if the_prefix {
            name_text.push_str("the ");
        }
        let gender = if gender_prefix && o.special & CORPSTAT_MALE != 0 {
            "male "
        } else if gender_prefix && o.special & CORPSTAT_FEMALE != 0 {
            "female "
        } else {
            ""
        };
        match adjective.filter(|a| !a.is_empty()) {
            None => name_text.push_str(&format!("{gender}{monster_name}")),
            Some(adj) => {
                if possessive {
                    name_text.push_str(&format!("{monster_name} {gender}{adj}"));
                } else {
                    name_text.push_str(&format!("{adj} {gender}{monster_name}"));
                }
                name_text = String::from_utf8_lossy(&nethack_data::support::util::collapse_spaces(
                    name_text.as_bytes(),
                ))
                .into_owned();
                if adj.as_bytes()[0].is_ascii_digit() {
                    any_prefix = false;
                }
            }
        }
        if !glob && !omit_corpse {
            name_text.push_str(" corpse");
            if o.quantity > 1 && !ignore_quan {
                name_text.push('s');
                any_prefix = false;
            }
        }
        if any_prefix {
            name_text = an(&name_text);
        }
        name_text
    }

    /// More than one, or the Eyes of the Overworld once known.
    /// C macro: obj.h:is_plural()
    pub(crate) fn is_plural(&self, catalog: &Catalog, o: ObjectId) -> bool {
        let o = self.get(o);
        o.quantity != 1
            || (ArtifactNumber(i16::from(o.artifact)) == ART_EYES_OF_THE_OVERWORLD
                && !catalog.undiscovered_artifact(ART_EYES_OF_THE_OVERWORLD))
    }

    /// `verb` (given in the plural) in the tense `object` takes.
    /// C: objnam.c:otense()
    pub(crate) fn object_tense(&self, catalog: &Catalog, object: ObjectId, verb: &str) -> String {
        if !self.is_plural(catalog, object) {
            return verb_tense(None, verb);
        }
        verb.to_owned()
    }

    /// The monster type named by corpse, statue or figurine `object`, in its
    /// recorded gender.
    /// C: do_name.c:obj_pmname()
    pub(crate) fn object_monster_name(&self, catalog: &Catalog, object: ObjectId) -> &'static str {
        let o = self.get(object);
        if (o.kind == CORPSE || o.kind == STATUE || o.kind == FIGURINE)
            && (0..i32::from(NUMMONS)).contains(&o.corpse_species)
        {
            let gender_bits = o.special & CORPSTAT_GENDER;
            let gender = if gender_bits == CORPSTAT_MALE {
                MALE
            } else if gender_bits == CORPSTAT_FEMALE {
                FEMALE
            } else {
                NEUTRAL
            };
            let mut species = o.corpse_species;
            if species == i32::from(PM_ALIGNED_CLERIC.0) && gender_bits == CORPSTAT_RANDOM {
                species = i32::from(PM_CLERIC.0);
            }
            let names = &catalog.monster_types[species as usize].names;
            return names[gender as usize]
                .or(names[NEUTRAL as usize])
                .expect("every monster type has a neuter name");
        }
        unreachable!(
            "obj_pmname otyp:{},corpsenm:{}: callers pass a corpse, statue or figurine of a species; \
             C reports others with impossible()",
            o.kind.0, o.corpse_species
        );
    }

    /// The end of `object_name_with_flags()` (its `nameit` label): `buf` with `object`'s
    /// name added.
    fn object_name_with_given_name(
        &self,
        object: ObjectId,
        mut buf: String,
        _is_proper_name: bool,
    ) -> String {
        let o = self.get(object);
        let start = buf.len();
        buf.push_str(
            o.given_name()
                .expect("callers check that the object has a name"),
        );
        // Downcase "The" in "<quest-artifact-item> named The ...".
        if o.artifact != 0 && buf[start..].starts_with("The ") {
            buf.replace_range(start..start + 1, "t");
        }
        if compare_ignore_case_n(buf.as_bytes(), b"the ", 4) == 0 {
            buf.drain(..4);
        }
        buf
    }
}

/// `corpse_name()` and `object_name_with_flags()` options.
/// C: CXN_*
pub(crate) const CXN_NORMAL: u32 = 0;
pub(crate) const CXN_SINGULAR: u32 = 1;
pub(crate) const CXN_NO_PFX: u32 = 2;
pub(crate) const CXN_PFX_THE: u32 = 4;
pub(crate) const CXN_ARTICLE: u32 = 8;
const CXN_NOCORPSE: u32 = 16;
const CXN_ADDGNDR: u32 = 32;

/// Where inventory letter `letter` sits in the list of the 52 letters
/// (A to Z, then a to z), if it is one of them.
pub(crate) fn inventory_letter_index(letter: i8) -> Option<usize> {
    match letter as u8 {
        letter @ b'A'..=b'Z' => Some(usize::from(letter - b'A')),
        letter @ b'a'..=b'z' => Some(usize::from(letter - b'a') + 26),
        _ => None,
    }
}

/// Whether monster type `monster_type` is unique and takes "the" ("the Oracle").
/// C: objnam.c:the_unique_pm()
pub(crate) fn the_unique_monster(monster_type: &nethack_data::tables::MonsterType) -> bool {
    if monster_type.type_is_proper_name() {
        return false;
    }
    let index = monster_type.species_index_of();
    let mut is_unique = monster_type.generation_flags.intersects(G_UNIQ);
    if index == PM_HIGH_CLERIC || index == PM_LONG_WORM_TAIL {
        is_unique = false;
    }
    if index == PM_WIZARD_OF_YENDOR {
        is_unique = true;
    }
    is_unique
}

/// Flags of `full_object_name()`.
/// C: DONAME_WITH_PRICE, DONAME_VAGUE_QUAN, DONAME_FOR_MENU, DONAME_FORCE_GENDER
const DONAME_WITH_PRICE: u32 = 1;
const DONAME_VAGUE_QUAN: u32 = 2;
const DONAME_FORCE_GENDER: u32 = 8;

/// The hero recognizes this monster's eggs.
/// C: MV_KNOWS_EGG
pub(crate) const MV_KNOWS_EGG: SpeciesStatus = SpeciesStatus::from_bits_retain(0x08);
