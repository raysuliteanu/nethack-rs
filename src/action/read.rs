// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from read.c, do_wear.c, weapon.c, makemon.c,
// wield.c, potion.c, light.c, trap.c, dungeon.c and invent.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2009.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Dean Luick, 1994
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Reading things (`read.c`): the `r` command, and what scrolls do.
//! C: read.c

use crate::action::engrave::wipeout_text;
use crate::command::CommandResult;
use crate::display::{DISP_BEAM, DISP_END};
use crate::dungeon::level::{Level, Terrain};
use crate::end_of_game::game_panic;
use crate::game::Clock;
use crate::game::HeroExtras;
use crate::game::{Game, ObjectId};
use crate::interface::menu_styles::ClassChoice;
use crate::interface::window_helpers::PICK_ANY;
use crate::monster::body_parts::{HAND, HEAD};
use crate::object::ObjectStore;
use crate::object::erosion::{EF_DESTROY, EF_PAY, ErosionOutcome, ErosionType};
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::grammar::plural;
use crate::object::names::grammar::{an, verb_tense};
use crate::object::pickup::ObjectListFlags;
use crate::shop::goods::Alteration;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SkillKind;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// What T-shirts say.
/// C: shirt_msgs[]
const SHIRT_MSGS: [&str; 71] = [
    "I explored the Dungeons of Doom and all I got was this lousy T-shirt!",
    "Is that Mjollnir in your pocket or are you just happy to see me?",
    "It's not the size of your sword, it's how #enhance'd you are with it.",
    "Madame Elvira's House O' Succubi Lifetime Customer",
    "Madame Elvira's House O' Succubi Employee of the Month",
    "Ludios Vault Guards Do It In Small, Dark Rooms",
    "Yendor Military Soldiers Do It In Large Groups",
    "I survived Yendor Military Boot Camp",
    "Ludios Accounting School Intra-Mural Lacrosse Team",
    "Oracle(TM) Fountains 10th Annual Wet T-Shirt Contest",
    "Hey, black dragon!  Disintegrate THIS!",
    "I'm With Stupid -->",
    "Don't blame me, I voted for Izchak!",
    "Don't Panic",
    "Furinkan High School Athletic Dept.",
    "Hel-LOOO, Nurse!",
    "=^.^=",
    "100% goblin hair - do not wash",
    "Aberzombie and Fitch",
    "cK -- Cockatrice touches the Kop",
    "Don't ask me, I only adventure here",
    "Down with pants!",
    "d, your dog or a killer?",
    "FREE PUG AND NEWT!",
    "Go team ant!",
    "Got newt?",
    "Hello, my darlings!",
    "Hey!  Nymphs!  Steal This T-Shirt!",
    "I <3 Dungeon of Doom",
    "I <3 Maud",
    "I am a Valkyrie.  If you see me running, try to keep up.",
    "I am not a pack rat - I am a collector",
    "I bounced off a rubber tree",
    "Plunder Island Brimstone Beach Club",
    "If you can read this, I can hit you with my polearm",
    "I'm confused!",
    "I scored with the princess",
    "I want to live forever or die in the attempt.",
    "Lichen Park",
    "LOST IN THOUGHT - please send search party",
    "Meat is Mordor",
    "Minetown Better Business Bureau",
    "Minetown Watch",
    "Ms. Palm's House of Negotiable Affection--A Very Reputable House Of Disrepute",
    "Protection Racketeer",
    "Real men love Crom",
    "Somebody stole my Mojo!",
    "The Hellhound Gang",
    "The Werewolves",
    "They Might Be Storm Giants",
    "Weapons don't kill people, I kill people",
    "White Zombie",
    "You're killing me!",
    "Anhur State University - Home of the Fighting Fire Ants!",
    "FREE HUGS",
    "Serial Ascender",
    "Real men are valkyries",
    "Young Men's Cavedigging Association",
    "Occupy Fort Ludios",
    "I couldn't afford this T-shirt so I stole it!",
    "Mind flayers suck",
    "I'm not wearing any pants",
    "Down with the living!",
    "Pudding farmer",
    "Vegetarian",
    "Hello, I'm War!",
    "It is better to light a candle than to curse the darkness",
    "It is easier to curse the darkness than to light a candle",
    "rock--paper--scissors--lizard--Spock!",
    "/Valar morghulis/ -- /Valar dohaeris/",
    "Asidonhopo once said: the namesake of my enemy is my enemy",
];

/// What Hawaiian shirts are patterned with.
/// C: hawaiian_motifs[]
const HAWAIIAN_MOTIFS: [&str; 16] = [
    "flamingo",
    "parrot",
    "toucan",
    "bird of paradise",
    "sea turtle",
    "tropical fish",
    "jellyfish",
    "giant eel",
    "water nymph",
    "plumeria",
    "orchid",
    "hibiscus flower",
    "palm tree",
    "hula dancer",
    "sailboat",
    "ukulele",
];

/// What Hawaiian shirts are patterned on.
/// C: hawaiian_bgs[]
const HAWAIIAN_BGS: [&str; 11] = [
    "purple",
    "yellow",
    "red",
    "blue",
    "orange",
    "black",
    "green",
    "abstract",
    "geometric",
    "patterned",
    "naturalistic",
];

/// What aprons (alchemy smocks) say.
/// C: apron_msgs[]
const APRON_MSGS: [&str; 10] = [
    "Kiss the cook",
    "I'm making SCIENCE!",
    "Don't mess with the chef",
    "Don't make me poison you",
    "Gehennom's Kitchen",
    "Rat: The other white meat",
    "If you can't stand the heat, get out of Gehennom!",
    "If we weren't meant to eat animals, why are they made out of meat?",
    "If you don't like the food, I'll stab you",
    "I am an alchemist; if you see me running, try to catch up...",
];

/// What candy bars' wrappers say.
/// C: candy_wrappers[]
const CANDY_WRAPPERS: [&str; 13] = [
    "",
    "Apollo",
    "Moon Crunchy",
    "Snacky Cake",
    "Chocolate Nuggie",
    "The Small Bar",
    "Crispy Yum Yum",
    "Nilla Crunchie",
    "Berry Bar",
    "Choco Nummer",
    "Om-nom",
    "Fruity Oaty",
    "Wonka Bar",
];

/// What credit cards say.
/// C: card_msgs[]
const CARD_MSGS: [&str; 14] = [
    "Leprechaun Gold Tru$t - Shamrock Card",
    "Magic Memory Vault Charge Card",
    "Larn National Bank",
    "First Bank of Omega",
    "Bank of Zork - Frobozz Magic Card",
    "Ankh-Morpork Merchant's Guild Barter Card",
    "Ankh-Morpork Thieves' Guild Unlimited Transaction Card",
    "Ransmannsby Moneylenders Association",
    "Bank of Gehennom - 99% Interest Card",
    "Yendorian Express - Copper Card",
    "Yendorian Express - Silver Card",
    "Yendorian Express - Gold Card",
    "Yendorian Express - Mithril Card",
    "Yendorian Express - Platinum Card",
];

/// The monsters a magic marker's shade of red is named after.
/// C: red_mons[]
const RED_MONS: [Species; 14] = [
    PM_FIRE_ANT,
    PM_PYROLISK,
    PM_HELL_HOUND,
    PM_IMP,
    PM_LARGE_MIMIC,
    PM_LEOCROTTA,
    PM_SCORPION,
    PM_XAN,
    PM_GIANT_BAT,
    PM_WATER_MOCCASIN,
    PM_FLESH_GOLEM,
    PM_BARBED_DEVIL,
    PM_MARILITH,
    PM_PIRANHA,
];

/// The most an enchantment can be.
/// C: SPE_LIM
const SPE_LIM: i32 = 99;

/// C: read.c:read_ok()
fn read_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        None => ObjectSuitability::Exclude,
        Some(o) if matches!(game.objects.get(o).class, SCROLL_CLASS | SPBOOK_CLASS) => {
            ObjectSuitability::Suggest
        }
        Some(_) => ObjectSuitability::Downplay,
    }
}

/// C: read.c:charge_ok()
pub(crate) fn charge_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return ObjectSuitability::Exclude;
    };
    let o = game.objects.get(object);
    let object_class = &game.catalog.object_types.types[o.kind.index()];
    let known = o.description_known && object_class.name_known;
    if o.class == WAND_CLASS || (o.class == RING_CLASS && object_class.charged && known) {
        ObjectSuitability::Suggest
    } else if game.objects.is_weapon_tool(&game.catalog, object) {
        ObjectSuitability::Exclude
    } else if o.class == TOOL_CLASS {
        if matches!(o.kind, BRASS_LANTERN | OIL_LAMP)
            || (o.kind == MAGIC_LAMP && !object_class.name_known)
            || (object_class.charged && known)
        {
            ObjectSuitability::Suggest
        } else if object_class.charged {
            ObjectSuitability::Downplay
        } else {
            ObjectSuitability::Exclude
        }
    } else {
        ObjectSuitability::ExcludeSelectable
    }
}

/// C: do_wear.c:any_worn_armor_ok()
fn any_worn_armor_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        Some(o) if game.objects.get(o).worn_mask.intersects(W_ARMOR) => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Exclude,
    }
}

impl Game {
    /// Learns what scrolls of type `object_type` are: whether that is news.
    /// C: read.c:learnscrolltyp()
    fn learn_scroll_type(&mut self, object_type: ObjectTypeId) -> bool {
        if self.catalog.object_types.types[object_type.index()].name_known {
            return false;
        }
        self.make_known(object_type);
        self.more_experienced(0, 10);
        true
    }

    /// Learns what scroll `object` is.
    /// C: read.c:learnscroll()
    pub(crate) fn learn_scroll(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        if o.class != SPBOOK_CLASS {
            let object_type = o.kind;
            self.learn_scroll_type(object_type);
        }
    }

    /// The `r` command.
    /// C: read.c:doread()
    pub(crate) fn read_command(&mut self) -> CommandResult {
        self.context.loop_state.effect_known = false;
        if self.check_capacity(None) {
            return CommandResult::OK;
        }
        let Some(Chosen::Object(scroll)) = self.get_object("read", read_ok, false, true) else {
            return CommandResult::CANCEL;
        };
        self.objects.get_mut(scroll).previously_picked_up = false;
        let o = self.objects.get(scroll);
        let (object_type, class) = (o.kind, o.class);
        if class != SCROLL_CLASS && class != SPBOOK_CLASS {
            return self.read_thing(scroll);
        }
        if self.hero.blind() && object_type != SPE_BOOK_OF_THE_DEAD {
            let what = if object_type == SPE_NOVEL {
                "words"
            } else if class == SPBOOK_CLASS {
                "mystic runes"
            } else if !o.description_known {
                "formula on the scroll"
            } else {
                ""
            };
            if !what.is_empty() {
                self.print_message(&format!("Being blind, you cannot read the {what}."));
                return CommandResult::OK;
            }
        }
        if object_type == SCR_MAIL
            && self.hero.conduct.literate == 0
            && self.objects.get(scroll).special == 0
            && self.ask_yes_or_no("Reading mail will violate \"illiterate\" conduct.  Read anyway?")
                != b'y'
        {
            return CommandResult::OK;
        }
        if !matches!(
            object_type,
            SPE_BOOK_OF_THE_DEAD | SPE_NOVEL | SPE_BLANK_PAPER | SCR_BLANK_PAPER
        ) {
            let what = match class {
                SPBOOK_CLASS => "a book",
                _ => "a scroll",
            };
            self.becomes_literate(&format!("reading {what}"));
        }
        if class == SPBOOK_CLASS {
            return if self.study_book(scroll) {
                CommandResult::TIME
            } else {
                CommandResult::OK
            };
        }
        let confused = self.hero.confusion() && object_type != SCR_MAIL;
        self.objects.get_mut(scroll).in_use = true;
        if object_type != SCR_BLANK_PAPER {
            let silently = !self.can_chant(crate::monster::traits::Creature::Hero);
            let no_disappearing = object_type == SCR_FIRE
                || (object_type == SCR_REMOVE_CURSE && self.objects.get(scroll).cursed);
            if self.hero.blind() {
                let verb = if silently { "cogitate" } else { "pronounce" };
                self.print_message(&if no_disappearing {
                    format!("You {verb} the formula on the scroll.")
                } else {
                    format!("As you {verb} the formula on it, the scroll disappears.")
                });
            } else {
                self.print_message(if no_disappearing {
                    "You read the scroll."
                } else {
                    "As you read the scroll, it disappears."
                });
            }
            if confused {
                let verb = if silently {
                    "misunderstand"
                } else {
                    "mispronounce"
                };
                self.print_message(&if self.hero.hallucination() {
                    "Being so trippy, you screw up...".to_owned()
                } else {
                    format!("Being confused, you {verb} the magic words...")
                });
            }
        }
        if !self.scroll_effects(scroll) {
            if !self.catalog.object_types.types[object_type.index()].name_known {
                if self.context.loop_state.effect_known {
                    self.learn_scroll(scroll);
                } else {
                    self.try_call(scroll);
                }
            }
            self.objects.get_mut(scroll).in_use = false;
            if object_type != SCR_BLANK_PAPER {
                self.use_up(scroll);
            }
        }
        CommandResult::TIME
    }

    /// Reads `object`, which is neither a scroll nor a book.
    /// C: read.c:doread()
    fn read_thing(&mut self, object: ObjectId) -> CommandResult {
        const FIND_ANY_BRAILLE: &str = "feel any Braille writing.";
        let o = self.objects.get(object);
        let (object_type, o_id) = (o.kind, o.id);
        let blind = self.hero.blind();
        let verbose = self.flags.verbose;
        match object_type {
            FORTUNE_COOKIE => {
                if verbose {
                    self.you("break up the cookie and throw away the pieces.");
                }
                let truth = self.objects.blessing_sign(object);
                self.read_fortune_cookie(truth);
                if !blind {
                    self.becomes_literate("reading a fortune cookie");
                }
                self.use_up(object);
                return CommandResult::TIME;
            }
            T_SHIRT | ALCHEMY_SMOCK | HAWAIIAN_SHIRT => {
                if blind {
                    self.you_cant(FIND_ANY_BRAILLE);
                    return CommandResult::OK;
                }
                if self.hero_extras.worn.shirt == Some(object)
                    && let Some(suit) = self.hero_extras.worn.body_armor
                {
                    let suit = self.armor_simple_name(suit);
                    self.your(&format!("shirt is obscured by your {suit}."));
                    return CommandResult::OK;
                }
                if object_type == HAWAIIAN_SHIRT {
                    let what = if verbose { "The design" } else { "It" };
                    let design = self.objects.hawaiian_design(&self.clock, object);
                    self.print_message(&format!("{what} features {design}."));
                    return CommandResult::TIME;
                }
                let what = if object_type == T_SHIRT {
                    "a T-shirt"
                } else {
                    "an apron"
                };
                self.becomes_literate(&format!("reading {what}"));
                let message = if object_type == T_SHIRT {
                    self.objects
                        .t_shirt_text(&self.clock, &mut self.rng, object)
                } else {
                    self.objects.apron_text(&self.clock, &mut self.rng, object)
                };
                let mut end_punctuation = "";
                if verbose {
                    if !message.is_empty() && !message.ends_with(['.', '!', '?']) {
                        end_punctuation = ".";
                    }
                    self.print_message("It reads:");
                }
                self.print_message(&format!("\"{message}\"{end_punctuation}"));
            }
            DUNCE_CAP | CORNUTHAUM if self.hero_extras.role.species == PM_TOURIST => {
                let name = self.simple_object_names(object);
                if !o_id.is_multiple_of(3) {
                    self.you_cant(&format!("find anything to read on this {name}."));
                    return CommandResult::OK;
                }
                let what = if blind {
                    "You feel lettering"
                } else {
                    "There is writing"
                };
                let text = if object_type == DUNCE_CAP {
                    "DUNCE"
                } else {
                    "WIZZARD"
                };
                self.print_message(&format!("{what} on the {name}.  It reads:  {text}."));
                let what = if object_type == DUNCE_CAP {
                    "a dunce cap"
                } else {
                    "a cornuthaum"
                };
                self.becomes_literate(&format!("reading {what}"));
                self.try_call(object);
            }
            CREDIT_CARD => {
                if blind {
                    self.you("feel the embossed numbers:");
                } else {
                    if verbose {
                        self.print_message("It reads:");
                    }
                    // The last message is for an artifact.
                    let last = CARD_MSGS.len() - 1;
                    let artifact = self.objects.get(object).artifact != 0;
                    let msg = CARD_MSGS[if artifact { last } else { o_id as usize % last }];
                    self.print_message(&format!("\"{msg}\""));
                }
                let id = i64::from(o_id as i32);
                let dot = if verbose || blind { "." } else { "" };
                self.print_message(&format!(
                    "\"{}0{} {}{}1 0{}{}0\"{dot}",
                    id % 89 + 10,
                    id % 4,
                    i64::from(o_id) * 499 % 899_999 + 100_000,
                    id % 10,
                    i32::from(id % 3 == 0),
                    (o_id as i32).wrapping_mul(7) % 10
                ));
                self.becomes_literate("reading a credit card");
            }
            CAN_OF_GREASE => {
                let name = self.singular(object, Game::object_name);
                self.print_message(&format!("This {name} has no label."));
                return CommandResult::OK;
            }
            MAGIC_MARKER => {
                if blind {
                    self.you_cant(FIND_ANY_BRAILLE);
                    return CommandResult::OK;
                }
                if verbose {
                    self.print_message("It reads:");
                }
                let species = RED_MONS[o_id as usize % RED_MONS.len()];
                let name = self.catalog.monster_types[species.index()].names[2]
                    .expect("every monster type has a neutral name");
                let mut name = name.as_bytes().to_vec();
                nethack_data::support::util::capitalize_words(&mut name);
                let name = String::from_utf8_lossy(&name);
                self.print_message(&format!(
                    "\"Magic Marker(TM) {name} Red Ink Marker Pen.  Water Soluble.\""
                ));
                self.becomes_literate("reading a magic marker");
            }
            CANDY_BAR => {
                if blind {
                    self.you_cant(FIND_ANY_BRAILLE);
                    return CommandResult::OK;
                }
                let wrapper = self.objects.candy_wrapper_text(object);
                if wrapper.is_empty() {
                    self.print_message("The candy bar's wrapper is blank.");
                    return CommandResult::OK;
                }
                self.print_message(&format!("The wrapper reads: \"{wrapper}\"."));
                self.becomes_literate("reading a candy bar wrapper");
            }
            _ if self.objects.get(object).class == COIN_CLASS => {
                if blind {
                    self.you("feel the embossed words:");
                } else if verbose {
                    self.you("read:");
                }
                self.print_message("\"1 Zorkmid.  857 GUE.  In Frobs We Trust.\"");
                self.becomes_literate("reading a coin's engravings");
            }
            _ if ArtifactNumber(i16::from(self.objects.get(object).artifact))
                == ART_ORB_OF_FATE =>
            {
                if blind {
                    self.you("feel the engraved signature:");
                } else {
                    self.print_message("It is signed:");
                }
                self.print_message("\"Odin.\"");
                self.becomes_literate("reading the divine signature of Odin");
            }
            _ => {
                self.print_message("That is a silly thing to read.");
                return CommandResult::OK;
            }
        }
        CommandResult::TIME
    }

    /// `object` loses its charges.
    /// C: read.c:stripspe()
    fn strip_charges(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        if o.blessed || o.special <= 0 {
            self.print_message("Nothing happens.");
            return;
        }
        let name = self.your_object_with_verb_capitalized(object, Some("vibrate"));
        self.print_message(&format!("{name} briefly."));
        self.pay_for_alteration(object, Alteration::Uncharge);
        let o = self.objects.get_mut(object);
        o.special = 0;
        if o.kind == OIL_LAMP || o.kind == BRASS_LANTERN {
            o.age = 0;
        }
    }

    /// `object` glows briefly.
    /// C: read.c:p_glow1()
    fn glow_message(&mut self, object: ObjectId) {
        let glow = if self.hero.blind() { "vibrate" } else { "glow" };
        let name = self.your_object_with_verb_capitalized(object, Some(glow));
        self.print_message(&format!("{name} briefly."));
    }

    /// `object` glows `color` for a moment, `how`.
    /// C: read.c:p_glow2()
    /// C: read.c:p_glow3()
    fn glow_color_message(&mut self, object: ObjectId, how: &str, color: &'static str) {
        let blind = self.hero.blind();
        let color = if blind {
            String::new()
        } else {
            format!(
                " {}",
                self.hero.hallucination_color(&mut self.rng, Some(color))
            )
        };
        let glow = if blind { "vibrate" } else { "glow" };
        let name = self.your_object_with_verb_capitalized(object, Some(glow));
        self.print_message(&format!("{name}{how}{color} for a moment."));
    }

    /// Recharges `object`: -1 cursed, 1 blessed.
    /// C: read.c:recharge()
    pub(crate) fn recharge(&mut self, object: ObjectId, curse_bless: i32) {
        let (is_cursed, is_blessed) = (curse_bless < 0, curse_bless > 0);
        let o = self.objects.get(object);
        let (object_type, class) = (o.kind, o.class);
        let object_class = self.catalog.object_types.types[object_type.index()];
        if class == WAND_CLASS {
            let limit = if object_type == WAN_WISHING {
                1
            } else if object_class.direction != crate::object::types::NODIR {
                8
            } else {
                15
            };
            if o.special == -1 {
                self.objects.get_mut(object).special = 0;
            }
            let n = i32::from(self.objects.get(object).recharge_count);
            if n > 0 && (object_type == WAN_WISHING || n * n * n > self.rng.below(7 * 7 * 7)) {
                let change = self.rng.roll(limit);
                self.wand_explode(object, change);
                return;
            }
            self.objects.get_mut(object).recharge_count = (n + 1) as u8;
            if is_cursed {
                self.strip_charges(object);
            } else {
                let mut n = if limit == 1 {
                    1
                } else {
                    self.rng.range(5, limit + 1 - 5)
                };
                if !is_blessed {
                    n = self.rng.roll(n);
                }
                let o = self.objects.get_mut(object);
                if i32::from(o.special) < n {
                    o.special = n as i8;
                } else {
                    o.special += 1;
                }
                let special = i32::from(o.special);
                if object_type == WAN_WISHING && special > 3 {
                    self.wand_explode(object, 1);
                    return;
                }
                if limit == 1 {
                    self.glow_color_message(object, " feebly", "blue");
                } else if special >= limit {
                    self.glow_color_message(object, "", "blue");
                } else {
                    self.glow_message(object);
                }
            }
        } else if class == RING_CLASS && object_class.charged {
            let s = if is_blessed {
                self.rng.roll(3)
            } else if is_cursed {
                -self.rng.roll(2)
            } else {
                1
            };
            let is_on = self.hero_extras.worn.left_ring == Some(object)
                || self.hero_extras.worn.right_ring == Some(object);
            let special = i32::from(self.objects.get(object).special);
            if special > self.rng.below(7) || special <= -5 {
                let name = self.your_object_with_verb_capitalized(object, Some("pulsate"));
                let explode = self.objects.object_tense(&self.catalog, object, "explode");
                self.print_message(&format!("{name} momentarily, then {explode}!"));
                if is_on {
                    self.ring_off(object, true);
                }
                let damage = self.rng.roll(3 * special.abs());
                self.use_up(object);
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, "exploding ring");
                return;
            }
            let mask = self.objects.get(object).worn_mask & W_RING;
            let name = self.your_object_name_capitalized(object);
            let counter = if s < 0 { "counter" } else { "" };
            self.print_message(&format!("{name} spins {counter}clockwise for a moment."));
            if s < 0 {
                self.pay_for_alteration(object, Alteration::Disenchant);
            }
            if is_on {
                self.ring_off(object, false);
            }
            self.objects.get_mut(object).special += s as i8;
            if is_on {
                self.set_worn(Some(object), mask);
                self.ring_on(object);
            }
            if s > 0 {
                self.bill_higher_price(object);
            }
        } else if class == TOOL_CLASS {
            let recharges = self.objects.get(object).recharge_count;
            if object_class.charged && recharges < 7 {
                self.objects.get_mut(object).recharge_count += 1;
            }
            if !self.recharge_tool(object, recharges, is_cursed, is_blessed) {
                self.you("have a feeling of loss.");
            }
        } else {
            self.you("have a feeling of loss.");
        }
        self.objects.cap_enchantment(object);
    }

    /// Recharges tool `object`, recharged `recharged` times before: false if it
    /// cannot be.
    /// C: read.c:recharge()
    fn recharge_tool(
        &mut self,
        object: ObjectId,
        recharges: u8,
        is_cursed: bool,
        is_blessed: bool,
    ) -> bool {
        let object_type = self.objects.get(object).kind;
        let special = i32::from(self.objects.get(object).special);
        let set = |g: &mut Game, n: i32| g.objects.get_mut(object).special = n as i8;
        match object_type {
            BELL_OF_OPENING => {
                if is_cursed {
                    self.strip_charges(object);
                } else {
                    let n = if is_blessed { self.rng.roll(3) } else { 1 };
                    set(self, special + n);
                }
                let special = i32::from(self.objects.get(object).special);
                set(self, special.min(5));
            }
            MAGIC_MARKER | TINNING_KIT | EXPENSIVE_CAMERA => {
                if is_cursed {
                    self.strip_charges(object);
                } else if recharges != 0 && object_type == MAGIC_MARKER {
                    self.objects.get_mut(object).recharge_count = 1;
                    if special < 3 {
                        self.your("marker seems permanently dried out.");
                    } else {
                        self.print_message("Nothing happens.");
                    }
                } else if is_blessed {
                    let n = self.rng.range(16, 15);
                    set(
                        self,
                        if special + n <= 50 {
                            50
                        } else if special + n <= 75 {
                            75
                        } else {
                            (special + n).min(127)
                        },
                    );
                    self.glow_color_message(object, "", "blue");
                } else {
                    let n = self.rng.range(11, 10);
                    set(
                        self,
                        if special + n <= 50 {
                            50
                        } else {
                            (special + n).min(SPE_LIM)
                        },
                    );
                    self.glow_color_message(object, "", "white");
                }
            }
            OIL_LAMP | BRASS_LANTERN => {
                if is_cursed {
                    self.strip_charges(object);
                    if self.objects.get(object).lit {
                        if !self.hero.blind() {
                            let name = self.the_object_with_verb(object, Some("go"));
                            self.print_message(&format!("{name} out!"));
                        }
                        self.end_burn(object, true);
                    }
                } else {
                    let o = self.objects.get_mut(object);
                    o.special = 1;
                    if is_blessed {
                        o.age = 1500;
                        self.glow_color_message(object, "", "blue");
                    } else {
                        o.age = (o.age + 750).min(1500);
                        self.glow_message(object);
                    }
                }
            }
            CRYSTAL_BALL => {
                let special = special.max(0);
                set(self, special);
                let (cursed, blessed) = {
                    let o = self.objects.get(object);
                    (o.cursed, o.blessed)
                };
                if is_cursed {
                    if cursed {
                        let name = self.your_object_with_verb_capitalized(object, Some("vibrate"));
                        self.print_message(&format!("{name} briefly."));
                    } else {
                        self.glow_color_message(object, "", "black");
                        self.curse(object);
                    }
                    if special > 0 {
                        self.pay_for_alteration(object, Alteration::Uncharge);
                    }
                    set(self, 0);
                } else if is_blessed {
                    set(self, 7);
                    self.glow_color_message(
                        object,
                        "",
                        if blessed { "blue" } else { "light blue" },
                    );
                    if !blessed {
                        self.bless(object);
                    }
                } else if special < 7 || cursed {
                    let n = self.rng.roll(2);
                    set(self, (special + n).min(7));
                    if cursed {
                        self.glow_color_message(object, "", "amber");
                        self.uncurse(object);
                    } else {
                        self.glow_message(object);
                    }
                } else {
                    self.print_message("Nothing happens.");
                }
            }
            HORN_OF_PLENTY | BAG_OF_TRICKS | CAN_OF_GREASE => {
                if is_cursed {
                    self.strip_charges(object);
                } else if is_blessed {
                    let n = self.rng.range(if special <= 10 { 10 } else { 5 }, 6);
                    set(self, (special + n).min(50));
                    self.glow_color_message(object, "", "blue");
                } else {
                    let n = self.rng.range(5, 2);
                    set(self, (special + n).min(50));
                    self.glow_message(object);
                }
            }
            MAGIC_FLUTE | MAGIC_HARP | FROST_HORN | FIRE_HORN | DRUM_OF_EARTHQUAKE => {
                if is_cursed {
                    self.strip_charges(object);
                } else if is_blessed {
                    let n = self.rng.dice(2, 4);
                    set(self, (special + n).min(20));
                    self.glow_color_message(object, "", "blue");
                } else {
                    let n = self.rng.roll(4);
                    set(self, (special + n).min(20));
                    self.glow_message(object);
                }
            }
            _ => return false,
        }
        true
    }

    /// Wand `object` explodes as it is charged by `change`, or as it is used
    /// (0).
    /// C: read.c:wand_explode()
    pub(super) fn wand_explode(&mut self, object: ObjectId, change: i32) {
        let explosion = if change == 0 {
            "suddenly"
        } else {
            "vibrates violently and"
        };
        let change = if change == 0 { 2 } else { change };
        let o = self.objects.get(object);
        let n = (i32::from(o.special) + change).max(2);
        let k = match o.kind {
            WAN_WISHING => 12,
            WAN_CANCELLATION | WAN_DEATH | WAN_POLYMORPH | WAN_UNDEAD_TURNING => 10,
            WAN_COLD | WAN_FIRE | WAN_LIGHTNING | WAN_MAGIC_MISSILE => 8,
            WAN_NOTHING => 4,
            _ => 6,
        };
        let damage = self.rng.dice(n, k);
        self.objects.get_mut(object).in_use = true;
        let name = self.your_object_name_capitalized(object);
        self.print_message(&format!("{name} {explosion} explodes!"));
        let damage = self.hero.maybe_half_physical_damage(damage);
        self.lose_hit_points(damage, "exploding wand");
        self.use_up(object);
        self.exercise(A_STR, false);
    }

    /// The hero forgets skill training, and their spells unless
    /// `all_spells` is false.
    /// C: read.c:forget()
    fn forget(&mut self, all_spells: bool) {
        if self.hero_extras.worn.ball.is_some() {
            self.hero.ball_and_chain_felt = 0; // Forget felt ball&chain.
        }
        if all_spells {
            self.lose_spells();
        }
        let n = self.rng.roll(if all_spells { 5 } else { 3 });
        self.drain_weapon_skill(n);
        // Forget having seen monsters (affects recognizing unseen ones by
        // sound).
        let close = [self.hero.stuck_to, self.hero.steed];
        let local = self.monsters.monster_chain(self.level.monsters);
        let migrating = self
            .monsters
            .monster_chain(self.off_level_lists.migrating_monsters);
        for monster in local.into_iter().filter(|&m| !close.contains(&Some(m))) {
            self.monsters.get_mut(monster).ever_seen = false;
        }
        for monster in migrating {
            self.monsters.get_mut(monster).ever_seen = false;
        }
    }

    /// The hero forgets training in `n` skills they have advanced.
    /// C: weapon.c:drain_weapon_skill()
    /// C macro: skills.h:practice_needed_to_advance()
    pub(crate) fn drain_weapon_skill(&mut self, n: i32) {
        let mut drained = [false; P_NUM_SKILLS as usize];
        for _ in 0..n {
            let advanced = self.hero.skills_advanced;
            if advanced == 0 {
                continue;
            }
            let i = self.rng.below(advanced) as usize;
            let record = &mut self.hero.skill_record.0;
            let skill = record[i] as usize;
            record.copy_within(i + 1..advanced as usize, i);
            self.hero.skills_advanced -= 1;
            drained[skill] = true;
            let s = &mut self.hero.weapon_skills[skill];
            if s.skill <= i16::from(P_UNSKILLED) {
                game_panic(format_args!("drain_weapon_skill ({skill})"));
            }
            s.skill -= 1;
            let level = i32::from(s.skill);
            self.hero.skill_slots += self.hero.slots_required(SkillKind(skill as i8));
            let current_advance = 20 * level * level;
            let previous_advance = 20 * (level - 1) * (level - 1);
            if i32::from(self.hero.weapon_skills[skill].advance) >= current_advance {
                let advance = previous_advance + self.rng.below(current_advance - previous_advance);
                self.hero.weapon_skills[skill].advance = advance as u16;
            }
        }
        for skill in (0..drained.len()).filter(|&s| drained[s]) {
            let some = if i32::from(self.hero.weapon_skills[skill].skill) >= i32::from(P_BASIC) {
                "some of "
            } else {
                ""
            };
            let name = self.hero_extras.skill_name(SkillKind(skill as i8));
            self.you(&format!("forget {some}your training in {name}."));
        }
    }

    /// Destroys a piece of the hero's armor: `armor`, or the outermost.
    /// False if there is none to destroy.
    /// C: do_wear.c:disintegrate_arm()
    /// C: do_wear.c:maybe_destroy_armor()
    /// C: do_wear.c:wornarm_destroyed()
    pub(crate) fn disintegrate_arm(&mut self, armor: Option<ObjectId>) -> bool {
        let w = self.hero_extras.worn;
        // What resists protects what is under it.
        let mut resisted = false;
        let mut doomed = None;
        for (i, slot) in [
            w.cloak,
            w.body_armor,
            w.shirt,
            w.helmet,
            w.gloves,
            w.boots,
            w.shield,
        ]
        .into_iter()
        .enumerate()
        {
            let Some(o) = slot.filter(|_| armor.is_none() || armor == slot) else {
                continue;
            };
            if i < 3 && resisted {
                continue;
            }
            if !self
                .objects
                .object_resists(&self.catalog, &mut self.rng, o, 0, 90)
            {
                doomed = Some((i, o));
                break;
            }
            resisted = i < 3;
        }
        let Some((i, object)) = doomed else {
            return false;
        };
        self.objects.get_mut(object).in_use = true;
        let name = self.armor_simple_name(object);
        let how = match i {
            0 => "crumbles and turns to dust!".to_owned(),
            1 => {
                let turn = verb_tense(Some(&name), "turn");
                let fall = verb_tense(Some(&name), "fall");
                let floor = self.surface(self.hero.position.x, self.hero.position.y);
                format!("{turn} to dust and {fall} to the {floor}!")
            }
            2 => "crumbles into tiny threads and falls apart!".to_owned(),
            3 => "turns to dust and is blown away!".to_owned(),
            4 => "vanish!".to_owned(),
            5 => "disintegrate!".to_owned(),
            _ => "crumbles away!".to_owned(),
        };
        self.urgent_message(&format!("Your {name} {how}"));
        self.remove_worn_item(object);
        if self
            .objects
            .object_chain(self.hero_extras.inventory)
            .contains(&object)
        {
            self.use_up(object);
        }
        if i == 4 {
            // The gloves.
            self.self_touch_as("You");
        }
        self.stop_occupation();
        true
    }

    /// Damages or destroys some of the hero's armor: whether it did.
    /// C: do_wear.c:destroy_arm()
    /// C: do_wear.c:obj_erode_type()
    pub(crate) fn destroy_arm(&mut self) -> bool {
        let hits = self.rng.below(4) + 1;
        let w = self.hero_extras.worn;
        let armors: Vec<ObjectId> = [
            w.body_armor,
            w.cloak,
            w.helmet,
            w.shield,
            w.gloves,
            w.boots,
            w.shirt,
        ]
        .into_iter()
        .flatten()
        .collect();
        if armors.is_empty() {
            return false;
        }
        let mut result = false;
        for _ in 0..hits {
            let object = armors[self.rng.below(armors.len() as i32) as usize];
            if !self.objects.erosion_matters(&self.catalog, object)
                || !self.objects.is_damageable(&self.catalog, object)
                || self.objects.get(object).erosion_proof
            {
                continue;
            }
            let kind = if self.objects.is_flammable(&self.catalog, object) {
                ErosionType::Burn
            } else if self.objects.is_rust_prone(&self.catalog, object) {
                ErosionType::Rust
            } else if self.objects.is_crackable(&self.catalog, object) {
                ErosionType::Crack
            } else if self.objects.is_rottable(&self.catalog, object) {
                ErosionType::Rot
            } else if self.objects.is_corrodeable(&self.catalog, object) {
                ErosionType::Corrode
            } else {
                continue;
            };
            let name = self.object_name(object);
            let r = self.erode_object(object, Some(&name), kind, EF_PAY | EF_DESTROY);
            result |= r != ErosionOutcome::Nothing;
            if r == ErosionOutcome::Destroyed {
                break;
            }
        }
        if result {
            self.stop_occupation();
        }
        result
    }

    /// What a scroll of mail says.
    /// C: read.c:seffect_mail()
    fn scroll_effect_mail(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let odd = o.id % 2 == 1;
        self.context.loop_state.effect_known = true;
        match o.special {
            // A "stamped scroll" that a magic marker wrote, without a stamp.
            2 => self.print_message(&format!(
                "This scroll is marked \"{}\".",
                if odd {
                    "Postage Due"
                } else {
                    "Return to Sender"
                }
            )),
            // From bones or a wish.
            1 => self.print_message(&format!(
                "This seems to be {}.",
                if odd {
                    "a chain letter threatening your luck"
                } else {
                    "junk mail addressed to the finder of the Eye of Larn"
                }
            )),
            _ if cfg!(target_os = "linux") => self.read_mail(),
            _ => self.print_message("That was a scroll of mail?"),
        }
    }

    /// What scroll (or spell) `object` does: whether that used it up.
    /// C: read.c:seffects()
    /// C: read.c:seffect_blank_paper()
    /// C: read.c:seffect_create_monster()
    /// C: read.c:seffect_teleportation()
    /// C: read.c:seffect_amnesia()
    /// C: read.c:seffect_punishment()
    /// C: read.c:seffect_stinking_cloud()
    /// C: read.c:seffect_food_detection()
    /// C: read.c:seffect_gold_detection()
    pub(crate) fn scroll_effects(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let (object_type, cursed, blessed) = (o.kind, o.cursed, o.blessed);
        if self.catalog.object_types.types[object_type.index()].magic {
            self.exercise(A_WIS, true);
        }
        let confused = self.hero.confusion();
        let gone = match object_type {
            SCR_MAIL => {
                self.scroll_effect_mail(object);
                false
            }
            SCR_ENCHANT_ARMOR => self.scroll_effect_enchant_armor(object),
            SCR_DESTROY_ARMOR => self.scroll_effect_destroy_armor(object),
            SCR_CONFUSE_MONSTER | SPE_CONFUSE_MONSTER => {
                self.scroll_effect_confuse_monster(object);
                false
            }
            SCR_SCARE_MONSTER | SPE_CAUSE_FEAR => {
                self.scroll_scares_monsters(object);
                false
            }
            SCR_BLANK_PAPER => {
                if self.hero.blind() {
                    self.you("don't remember there being any magic words on this scroll.");
                } else {
                    self.print_message("This scroll seems to be blank.");
                }
                self.context.loop_state.effect_known = true;
                false
            }
            SCR_REMOVE_CURSE | SPE_REMOVE_CURSE => {
                self.scroll_effect_remove_curse(object);
                false
            }
            SCR_CREATE_MONSTER | SPE_CREATE_MONSTER => {
                let count = 1
                    + if confused || cursed { 12 } else { 0 }
                    + if blessed || self.rng.below(73) != 0 {
                        0
                    } else {
                        self.rng.roll(4)
                    };
                let monster_type = confused.then_some(PM_ACID_BLOB);
                if self.create_critters(count, monster_type) {
                    self.context.loop_state.effect_known = true;
                }
                false
            }
            SCR_ENCHANT_WEAPON => self.scroll_effect_enchant_weapon(object),
            SCR_TAMING | SPE_CHARM_MONSTER => {
                self.scroll_tames_monsters(object);
                false
            }
            SCR_GENOCIDE => {
                self.scroll_effect_genocide(object);
                false
            }
            SCR_LIGHT => {
                self.scroll_effect_light(object);
                false
            }
            SCR_TELEPORTATION => {
                if confused || cursed {
                    self.level_teleport_hero();
                    // Gives "materialize on different/same level!" message,
                    // must be a teleport scroll.
                    self.context.loop_state.effect_known = true;
                } else {
                    self.teleport_hero(Some(object));
                }
                false
            }
            // Failing to find any uses the scroll up.
            SCR_GOLD_DETECTION if self.hero.confusion() || cursed => {
                self.detect_traps(Some(object))
            }
            SCR_GOLD_DETECTION => self.detect_gold(object),
            SCR_FOOD_DETECTION | SPE_DETECT_FOOD => self.detect_food(Some(object)),
            SCR_IDENTIFY | SPE_IDENTIFY => self.scroll_effect_identify(object),
            SCR_CHARGING => self.scroll_effect_charging(object),
            SCR_MAGIC_MAPPING | SPE_MAGIC_MAPPING => {
                self.magic_mapping(object);
                false
            }
            SCR_AMNESIA => {
                self.context.loop_state.effect_known = true;
                self.forget(!blessed);
                if self.hero.hallucination() {
                    self.your("mind releases itself from mundane concerns.");
                } else if nethack_data::support::util::compare_ignore_case_n(
                    self.hero_extras.player_name.as_bytes(),
                    b"Maud",
                    4,
                ) == 0
                {
                    self.print_message(
                        "As your mind turns inward on itself, you forget everything else.",
                    );
                } else if self.rng.below(2) != 0 {
                    self.print_message("Who was that Maud person anyway?");
                } else {
                    self.print_message("Thinking of Maud you forget everything else.");
                }
                self.exercise(A_WIS, false);
                false
            }
            SCR_FIRE => self.scroll_effect_fire(object),
            SCR_EARTH => {
                self.scroll_effect_earth(object);
                false
            }
            SCR_PUNISHMENT => {
                self.context.loop_state.effect_known = true;
                if confused || blessed {
                    self.you_feel("guilty.");
                } else {
                    self.punish(Some(object));
                }
                false
            }
            SCR_STINKING_CLOUD => {
                let known = self.catalog.object_types.types[object_type.index()].name_known;
                if !known {
                    self.you("have found a scroll of stinking cloud!");
                }
                self.context.loop_state.effect_known = true;
                self.do_stinking_cloud(object, known);
                false
            }
            // Only a damaged file gives a scroll another type.
            _ => {
                self.impossible(&format!("What weird effect is this? ({})", object_type.0));
                false
            }
        };
        if gone {
            self.update_inventory();
        }
        gone
    }

    /// Makes `count` monsters, of type `monster_type` or any: whether the hero
    /// sees any.
    /// C: makemon.c:create_critters()
    pub(super) fn create_critters(&mut self, count: i32, monster_type: Option<Species>) -> bool {
        let mut any_seen = false;
        let mut asks = self.options.wizard_mode; // The player chooses.
        for _ in 0..count {
            if asks {
                if self.create_chosen_monster() {
                    any_seen = true;
                    continue;
                }
                asks = false; // ESC will shut off prompting.
            }
            let mut at = self.hero.position;
            // If in water, try to encourage an aquatic monster by finding and
            // then specifying another wet location.
            if monster_type.is_none()
                && self.hero.underwater
                && let Some(wet) = self.nearby_position(at, PM_GIANT_EEL)
            {
                at = wet;
            }
            let Some(monster) = self.make_monster(monster_type, at, NO_MM_FLAGS) else {
                continue;
            };
            let undisguised = matches!(
                self.monsters.get(monster).appearance_kind(),
                crate::monster::creation::APPEARANCE_NOTHING
                    | crate::monster::creation::APPEARANCE_MONSTER
            );
            any_seen |=
                (undisguised && self.can_see_monster(monster)) || self.senses_monster(monster);
        }
        any_seen
    }

    /// The glow or layer that confused enchanting puts on `object`, which
    /// becomes `proof` against erosion.
    fn confused_enchanting(
        &mut self,
        object: ObjectId,
        proof: bool,
        bad: &'static str,
        layer: &str,
    ) {
        let was_proof = self.objects.get(object).erosion_proof;
        self.objects.get_mut(object).erosion_proof = false;
        if self.hero.blind() {
            self.objects.get_mut(object).erosion_proof_known = false;
            if self.hero_extras.worn.weapon == Some(object) {
                self.your("weapon feels warm for a moment.");
            } else {
                let name = self.your_object_with_verb_capitalized(object, Some("feel"));
                self.print_message(&format!("{name} warm for a moment."));
            }
        } else {
            self.objects.get_mut(object).erosion_proof_known = true;
            // C evaluates the arguments, with their draws, in either
            // order; they use different generators' strings only.
            let color = self
                .hero
                .hallucination_color(&mut self.rng, Some(if proof { "golden" } else { bad }));
            let name = self.your_object_with_verb_capitalized(object, Some("are"));
            self.print_message(&if proof {
                format!("{name} covered by a shimmering {color} {layer}!")
            } else {
                format!("{name} covered by a mottled {color} glow!")
            });
        }
        let o = self.objects.get(object);
        if proof && (o.erosion != 0 || o.corrosion != 0) {
            let o = self.objects.get_mut(object);
            o.erosion = 0;
            o.corrosion = 0;
            let verb = if self.hero.blind() { "feel" } else { "look" };
            let name = self.your_object_with_verb_capitalized(object, Some(verb));
            self.print_message(&format!("{name} as good as new!"));
        }
        if was_proof && !proof {
            // Restore it before shop charges.
            self.objects.get_mut(object).erosion_proof = true;
            self.pay_for_alteration(object, Alteration::Degrade);
        }
        self.objects.get_mut(object).erosion_proof = proof;
    }

    /// C: read.c:seffect_enchant_armor()
    fn scroll_effect_enchant_armor(&mut self, source_scroll: ObjectId) -> bool {
        let (scroll_blessed, scroll_cursed) = {
            let s = self.objects.get(source_scroll);
            (s.blessed, s.cursed)
        };
        let blind = self.hero.blind();
        let Some(object) = self.hero_extras.some_armor(&mut self.rng) else {
            let msg = if blind {
                "Your skin feels warm for a moment."
            } else {
                "Your skin glows then fades."
            };
            self.strange_feeling(Some(source_scroll), Some(msg));
            self.exercise(A_CON, !scroll_cursed);
            self.exercise(A_STR, !scroll_cursed);
            return true;
        };
        let object_type = self.objects.get(object).kind;
        let object_class = self.catalog.object_types.types[object_type.index()];
        if self.hero.confusion() {
            let layer = if object_class.subtype == ARM_SHIELD {
                "layer"
            } else {
                "shield"
            };
            self.confused_enchanting(object, !scroll_cursed, "black", layer);
            return false;
        }
        let special_armor = matches!(
            object_type,
            ELVEN_LEATHER_HELM | ELVEN_MITHRIL_COAT | ELVEN_CLOAK | ELVEN_SHIELD | ELVEN_BOOTS
        ) || (self.hero_extras.role.species == PM_WIZARD
            && object_type == CORNUTHAUM);
        let same_color = !blind
            && if scroll_cursed {
                matches!(object_type, BLACK_DRAGON_SCALE_MAIL | BLACK_DRAGON_SCALES)
            } else {
                matches!(
                    object_type,
                    SILVER_DRAGON_SCALE_MAIL | SILVER_DRAGON_SCALES | SHIELD_OF_REFLECTION
                )
            };
        let limit = if special_armor { 5 } else { 3 };
        let glow = if blind { "vibrate" } else { "glow" };
        let color = |g: &mut Game| {
            if blind || same_color {
                String::new()
            } else {
                let color = if scroll_cursed { "black" } else { "silver" };
                format!(" {}", g.hero.hallucination_color(&mut g.rng, Some(color)))
            }
        };
        let special = i32::from(self.objects.get(object).special);
        let mut s = if scroll_cursed { -special } else { special };
        if s > limit && self.rng.below(s) != 0 {
            self.objects.get_mut(object).in_use = true;
            let color = color(self);
            let name = self.your_object_name_capitalized(object);
            let glow = self.objects.object_tense(&self.catalog, object, glow);
            let evaporate = self
                .objects
                .object_tense(&self.catalog, object, "evaporate");
            self.print_message(&format!(
                "{name} violently {glow}{color} for a while, then {evaporate}."
            ));
            self.remove_worn_item(object);
            self.use_up(object);
            return false;
        }
        s = (4 - s.max(-100)) / 2;
        s += i32::from(special_armor) + i32::from(!object_class.magic) + i32::from(scroll_blessed);
        if s <= 0 {
            s = i32::from(special > 0 && self.rng.below(special) == 0);
        } else {
            s = self.rng.roll(s);
        }
        s = s.min(11);
        if scroll_cursed {
            s = -s;
        }
        if s >= 0 && (GRAY_DRAGON_SCALES..=YELLOW_DRAGON_SCALES).contains(&object_type) {
            let name = self.your_object_name_capitalized(object);
            self.print_message(&format!("{name} merges and hardens!"));
            // Don't let blessing it adjust its light, which grows as a whole
            // below.
            let was_lit = self.objects.get(object).lit;
            let old_light = self.objects.artifact_light(object).then(|| {
                self.objects
                    .artifact_light_radius(&self.hero_extras, object)
            });
            self.set_worn(None, W_ARM);
            let o = self.objects.get_mut(object);
            o.kind.0 += GRAY_DRAGON_SCALE_MAIL.0 - GRAY_DRAGON_SCALES.0;
            o.lit = false;
            if scroll_blessed {
                self.objects.get_mut(object).special += 1;
                self.objects.cap_enchantment(object);
                if !self.objects.get(object).blessed {
                    self.bless(object);
                }
            } else if self.objects.get(object).cursed {
                self.uncurse(object);
            }
            self.objects.get_mut(object).known = true;
            self.set_worn(Some(object), W_ARM);
            self.bill_higher_price(object);
            self.objects.get_mut(object).lit = was_lit;
            if let Some(old_light) = old_light {
                self.adjust_artifact_light(object, old_light);
            }
            return false;
        }
        let color = color(self);
        let name = self.your_object_name_capitalized(object);
        let violently = if s == 0 { "violently " } else { "" };
        let glow = self.objects.object_tense(&self.catalog, object, glow);
        let time = if s * s > 1 { "while" } else { "moment" };
        self.print_message(&format!("{name} {violently}{glow}{color} for a {time}."));
        if s < 0 {
            self.pay_for_alteration(object, Alteration::Disenchant);
        }
        let o = self.objects.get(object);
        let (object_cursed, object_blessed) = (o.cursed, o.blessed);
        if scroll_cursed && !object_cursed {
            self.curse(object);
        } else if scroll_blessed && !object_blessed {
            self.bless(object);
        } else if !scroll_cursed && object_cursed {
            self.uncurse(object);
        }
        if s != 0 {
            let old_special = self.objects.get(object).special;
            self.objects.get_mut(object).special = (i32::from(old_special) + s) as i8;
            self.objects.cap_enchantment(object);
            let o = self.objects.get(object);
            let (delta, known) = (o.special - old_special, o.known);
            if delta != 0 {
                self.adjust_attribute_bonus(object, delta);
            }
            self.context.loop_state.effect_known = known;
            if delta > 0 {
                self.bill_higher_price(object);
            }
        }
        if i32::from(self.objects.get(object).special) > limit
            && (special_armor || self.rng.below(7) == 0)
        {
            let name = self.your_object_with_verb_capitalized(object, Some("suddenly vibrate"));
            let how = if blind { "again" } else { "unexpectedly" };
            self.print_message(&format!("{name} {how}."));
        }
        false
    }

    /// C: read.c:seffect_destroy_armor()
    /// C: read.c:disintegrate_cursed_armor()
    /// C: do_wear.c:count_worn_armor()
    fn scroll_effect_destroy_armor(&mut self, source_scroll: ObjectId) -> bool {
        let (scroll_blessed, scroll_cursed, scroll_type) = {
            let s = self.objects.get(source_scroll);
            (s.blessed, s.cursed, s.kind)
        };
        let armor = self.hero_extras.some_armor(&mut self.rng);
        if self.hero.confusion() {
            let Some(object) = armor else {
                self.strange_feeling(Some(source_scroll), Some("Your bones itch."));
                self.exercise(A_STR, false);
                self.exercise(A_CON, false);
                return true;
            };
            let was_proof =
                std::mem::replace(&mut self.objects.get_mut(object).erosion_proof, false);
            self.glow_color_message(object, "", "purple");
            if was_proof && !scroll_cursed {
                // Restore it before shop charges.
                self.objects.get_mut(object).erosion_proof = true;
                self.pay_for_alteration(object, Alteration::Degrade);
            }
            self.objects.get_mut(object).erosion_proof = scroll_cursed;
            return false;
        }
        if scroll_cursed {
            if let Some(object) = armor.filter(|&o| self.objects.get(o).cursed) {
                let name = self.your_object_with_verb_capitalized(object, Some("vibrate"));
                self.print_message(&format!("{name}."));
                if self.objects.get(object).special >= -6 {
                    self.objects.get_mut(object).special -= 1;
                    self.adjust_attribute_bonus(object, -1);
                }
                let n = self.hero.intrinsic_timeout_of(STUNNED) + i64::from(self.rng.range(10, 10));
                self.make_stunned(n, true);
            } else if self.disintegrate_arm(armor) {
                self.context.loop_state.effect_known = true;
            }
            return false;
        }
        let w = self.hero_extras.worn;
        let worn = [
            w.body_armor,
            w.cloak,
            w.helmet,
            w.shield,
            w.gloves,
            w.boots,
            w.shirt,
        ];
        if armor.is_some() && scroll_blessed && worn.iter().flatten().count() > 1 {
            if !self.catalog.object_types.types[scroll_type.index()].name_known {
                let name = an(&self.actual_object_name(source_scroll));
                self.print_message(&format!("This is {name}!"));
            }
            self.context.loop_state.effect_known = true;
            let chosen = self.get_object("destroy", any_worn_armor_ok, false, true);
            let mut armor = armor;
            if let Some(Chosen::Object(o)) = chosen
                && any_worn_armor_ok(self, Some(o)) == ObjectSuitability::Suggest
            {
                armor = Some(o);
            }
            self.disintegrate_arm(armor);
            return false;
        }
        if scroll_blessed {
            let cursed: Vec<ObjectId> = worn
                .into_iter()
                .flatten()
                .filter(|&o| self.objects.get(o).cursed)
                .collect();
            if !cursed.is_empty() {
                let object = cursed[self.rng.below(cursed.len() as i32) as usize];
                if self.disintegrate_arm(Some(object)) {
                    self.context.loop_state.effect_known = true;
                    return false;
                }
            }
        }
        if !self.destroy_arm() {
            self.strange_feeling(Some(source_scroll), Some("Your skin itches."));
            self.exercise(A_STR, false);
            self.exercise(A_CON, false);
            return true;
        }
        self.context.loop_state.effect_known = true;
        false
    }

    /// C: read.c:seffect_confuse_monster()
    fn scroll_effect_confuse_monster(&mut self, source_scroll: ObjectId) {
        let o = self.objects.get(source_scroll);
        let (scroll_blessed, scroll_cursed, scroll) =
            (o.blessed, o.cursed, o.class == SCROLL_CLASS);
        // C `Invisible`: invisible even to the hero.
        let dull = self.hero.blind() || (self.hero.invisible() && !self.hero.see_invisible());
        let hands = plural(self.hero.body_part(&self.catalog, HAND));
        let human = self.catalog.monster_types[self.hero.current_species.index()].symbol == S_HUMAN;
        let confusion = self.hero.properties[CONFUSION].intrinsic;
        if !human || scroll_cursed {
            if confusion == 0 {
                self.you_feel("confused.");
            }
            let n = confusion + i64::from(self.rng.roll(100));
            self.make_confused(n, false);
        } else if self.hero.confusion() {
            if scroll_blessed {
                let head = self.hero.body_part(&self.catalog, HEAD);
                let what = if dull {
                    "faint buzz".to_owned()
                } else {
                    format!(
                        "{} glow",
                        self.hero.hallucination_color(&mut self.rng, Some("red"))
                    )
                };
                self.print_message(&format!("A {what} surrounds your {head}."));
                self.make_confused(0, true);
            } else {
                let what = if dull {
                    "tingle".to_owned()
                } else {
                    format!(
                        "glow {}",
                        self.hero.hallucination_color(&mut self.rng, Some("purple"))
                    )
                };
                self.your(&format!("{hands} begin to {what}."));
                let n = confusion + i64::from(self.rng.roll(100));
                self.make_confused(n, false);
            }
        } else {
            let confusing_touch = self.hero.confusing_touch != 0;
            let mut increase = if scroll { 3 } else { 0 };
            if scroll_blessed {
                if dull {
                    let how = if confusing_touch { "even more" } else { "very" };
                    self.your(&format!("{hands} tingle {how} sharply."));
                } else {
                    let how = if confusing_touch { "an even more" } else { "a" };
                    let color = self.hero.hallucination_color(&mut self.rng, Some("red"));
                    self.your(&format!("{hands} glow {how} brilliant {color}."));
                }
                increase += self.rng.range(8, 2);
            } else {
                if dull {
                    let more = if confusing_touch { " even more" } else { "" };
                    self.your(&format!("{hands} tingle{more}."));
                } else {
                    let color = self.hero.hallucination_color(&mut self.rng, Some("red"));
                    if confusing_touch {
                        self.print_message_the(&format!(
                            "{color} glow of your {hands} intensifies."
                        ));
                    } else {
                        self.your(&format!("{hands} begin to glow {color}."));
                    }
                }
                increase += self.rng.roll(2);
            }
            if self.hero.confusing_touch >= 40 {
                increase = 1;
            }
            self.hero.confusing_touch += increase as u32;
        }
    }

    /// C: read.c:seffect_remove_curse()
    fn scroll_effect_remove_curse(&mut self, source_scroll: ObjectId) {
        let o = self.objects.get(source_scroll);
        let (object_type, scroll_blessed, scroll_cursed, scroll_quantity) =
            (o.kind, o.blessed, o.cursed, o.quantity);
        let confused = self.hero.confusion();
        self.you_feel(match (self.hero.hallucination(), confused) {
            (false, false) => "like someone is helping you.",
            (false, true) => "like you need some help.",
            (true, false) => "in touch with the Universal Oneness.",
            (true, true) => "the power of the Force against you!",
        });
        if scroll_cursed {
            self.print_message_the("scroll disintegrates.");
        } else {
            let mut next = self.hero_extras.inventory;
            while let Some(object) = next {
                let o = self.objects.get(object);
                next = o.next;
                let (class, worn_mask, picked_type) = (o.class, o.worn_mask, o.kind);
                if class == COIN_CLASS || (object == source_scroll && scroll_quantity == 1) {
                    continue;
                }
                let mut worn = worn_mask.intersects(!(W_BALL | W_ART | W_ARTI));
                if worn && !scroll_blessed {
                    if self.hero_extras.worn.swap_weapon == Some(object) {
                        worn = self.hero.two_weapon;
                    } else if self.hero_extras.worn.quiver == Some(object) {
                        worn = match class {
                            WEAPON_CLASS => {
                                self.catalog.object_types.types[picked_type.index()].merge
                            }
                            GEM_CLASS => self.hero_extras.worn.weapon.is_some_and(|w| {
                                self.objects.weapon_type(&self.catalog, Some(w)) == P_SLING
                            }),
                            _ => false,
                        };
                    }
                }
                let leash = picked_type == LEASH && self.objects.get(object).corpse_species != 0;
                if !(scroll_blessed || worn || picked_type == LOADSTONE || leash) {
                    continue;
                }
                // Water's price varies by curse/bless status.
                let water = picked_type == POT_WATER;
                if confused {
                    self.bless_or_curse(object, 2);
                    let o = self.objects.get_mut(object);
                    o.buc_known = false;
                    if water && (o.cursed || o.blessed) {
                        self.bill_higher_price(object);
                    }
                } else if self.objects.get(object).cursed {
                    if water {
                        self.pay_for_alteration(object, Alteration::Uncurse);
                    }
                    self.uncurse(object);
                    if self.objects.get(object).buc_known && object_type == SCR_REMOVE_CURSE {
                        self.learn_scroll_type(SCR_REMOVE_CURSE);
                    }
                }
            }
            // If riding, treat the steed's saddle as if it were the hero's.
            if let Some(saddle) = self
                .hero
                .steed
                .and_then(|s| self.monsters.which_armor(&self.objects, s, W_SADDLE))
            {
                if confused {
                    self.bless_or_curse(saddle, 2);
                    self.objects.get_mut(saddle).buc_known = false;
                } else if self.objects.get(saddle).cursed {
                    self.uncurse(saddle);
                    let blind = self.hero.blind();
                    if !blind {
                        let glows = self.your_object_with_verb_capitalized(saddle, Some("glow"));
                        let color = self.hero.hallucination_color(&mut self.rng, Some("amber"));
                        self.print_message(&format!("{glows} {color}."));
                    }
                    let known = !blind && !self.hero.hallucination();
                    self.objects.get_mut(saddle).buc_known = known;
                }
            }
        }
        if self.hero_extras.worn.ball.is_some() && !confused {
            self.unpunish();
        }
        if self.hero.trap_turns != 0
            && self.hero.trap_type == crate::dungeon::trap::HOLD_BURIED_BALL
        {
            self.buried_ball_to_freedom();
            let leg = self
                .hero
                .body_part(&self.catalog, crate::monster::body_parts::LEG);
            self.print_message_the(&format!("clasp on your {leg} vanishes."));
        }
        self.update_inventory();
    }

    /// C: read.c:seffect_enchant_weapon()
    fn scroll_effect_enchant_weapon(&mut self, source_scroll: ObjectId) -> bool {
        let o = self.objects.get(source_scroll);
        let (scroll_blessed, scroll_cursed) = (o.blessed, o.cursed);
        let weapon = self.hero_extras.worn.weapon;
        if self.hero.confusion()
            && let Some(object) = weapon
            && self.objects.erosion_matters(&self.catalog, object)
            && self.objects.get(object).class != ARMOR_CLASS
        {
            self.confused_enchanting(object, !scroll_cursed, "purple", "shield");
            return false;
        }
        let special = weapon.map(|w| i32::from(self.objects.get(w).special));
        let s = match special {
            _ if scroll_cursed => -1,
            None => 1,
            Some(special) if special >= 9 => i32::from(self.rng.below(special) == 0),
            Some(special) if scroll_blessed => self.rng.roll(3 - special / 3),
            Some(_) => 1,
        };
        let gone = !self.change_weapon_enchantment(Some(source_scroll), s);
        if let Some(w) = self.hero_extras.worn.weapon {
            self.objects.cap_enchantment(w);
        }
        gone
    }

    /// Enchants the hero's weapon by `amount` with scroll `source_scroll` (if
    /// any): false if nothing was enchanted, which uses the scroll up.
    /// C: wield.c:chwepon()
    fn change_weapon_enchantment(&mut self, source_scroll: Option<ObjectId>, amount: i32) -> bool {
        let color = self.hero.hallucination_color(
            &mut self.rng,
            Some(if amount < 0 { "black" } else { "blue" }),
        );
        let weapon = self.hero_extras.worn.weapon.filter(|&w| {
            self.objects.get(w).class == WEAPON_CLASS
                || self.objects.is_weapon_tool(&self.catalog, w)
        });
        let Some(object) = weapon else {
            let msg = match self.hero_extras.worn.weapon {
                Some(w) if amount >= 0 && self.objects.will_weld(&self.catalog, w) => {
                    let msg = if self.hero.blind() {
                        let hand = self.hero.body_part(&self.catalog, HAND);
                        format!("Your right {hand} tingles.")
                    } else {
                        // C evaluates these in either order, with the
                        // same result.
                        let aura = an(self.hero.hallucination_color(&mut self.rng, Some("amber")));
                        let name = self.your_object_with_verb_capitalized(w, Some("glow"));
                        self.objects.get_mut(w).buc_known = !self.hero.hallucination();
                        format!("{name} with {aura} aura.")
                    };
                    self.uncurse(w);
                    self.update_inventory();
                    msg
                }
                _ => {
                    let hands = plural(self.hero.body_part(&self.catalog, HAND));
                    let verb = if amount >= 0 { "twitch" } else { "itch" };
                    format!("Your {hands} {verb}.")
                }
            };
            self.strange_feeling(source_scroll, Some(&msg));
            self.exercise(A_DEX, amount >= 0);
            return false;
        };
        let scroll = source_scroll.filter(|&s| self.objects.get(s).class == SCROLL_CLASS);
        let scroll = scroll.map(|s| {
            let s = self.objects.get(s);
            (s.kind, s.buc_known)
        });
        let o = self.objects.get(object);
        let (object_type, quantity, special, object_known) =
            (o.kind, o.quantity, i32::from(o.special), o.known);
        let sharpens = object_type == WORM_TOOTH && amount >= 0;
        if sharpens || (object_type == CRYSKNIFE && amount < 0) {
            let multiple = quantity > 1;
            let name = self.simple_object_names(object);
            let is = if multiple { "fuse, and become" } else { "is" };
            let how = if sharpens { "sharper" } else { "duller" };
            self.your(&format!("{name} {is} much {how} now."));
            if !sharpens {
                self.pay_for_alteration(object, Alteration::Degrade);
            }
            let o = self.objects.get_mut(object);
            o.kind = if sharpens { CRYSKNIFE } else { WORM_TOOTH };
            o.erosion_proof = false;
            if multiple {
                o.quantity = 1;
                let weight = self.objects.weight(&self.catalog, object) as u32;
                self.objects.get_mut(object).weight = weight;
            }
            if sharpens {
                if self.objects.get(object).cursed {
                    self.uncurse(object);
                }
                self.bill_higher_price(object);
            }
            if let Some((scroll_type, buc_known)) = scroll
                && (sharpens || buc_known)
            {
                self.make_known(scroll_type);
            }
            if multiple {
                self.encumbrance_message();
            }
            return true;
        }
        let blind = self.hero.blind();
        let o = self.objects.get(object);
        let given = o.given_name().unwrap_or_default().to_owned();
        if amount < 0
            && o.artifact != 0
            && self
                .objects
                .restrict_name(&self.catalog, object, given.as_bytes())
        {
            if !blind {
                let name = self.your_object_with_verb_capitalized(object, Some("faintly glow"));
                self.print_message(&format!("{name} {color}."));
            }
            return true;
        }
        if ((special > 5 && amount >= 0) || (special < -5 && amount < 0)) && self.rng.below(3) != 0
        {
            let msg = if blind {
                format!(
                    "{}.",
                    self.your_object_with_verb_capitalized(object, Some("evaporate"))
                )
            } else {
                let name = self.your_object_with_verb_capitalized(object, Some("violently glow"));
                let evaporate = self
                    .objects
                    .object_tense(&self.catalog, object, "evaporate");
                format!("{name} {color} for a while and then {evaporate}.")
            };
            self.print_message(&msg);
            self.use_up_all(object);
            return true;
        }
        if !blind {
            let time = if amount * amount == 1 {
                "moment"
            } else {
                "while"
            };
            let verb = if amount == 0 {
                "violently glow"
            } else {
                "glow"
            };
            let name = self.your_object_with_verb_capitalized(object, Some(verb));
            self.print_message(&format!("{name} {color} for a {time}."));
            if let Some((scroll_type, buc_known)) = scroll
                && object_known
                && (amount > 0 || (amount < 0 && buc_known))
            {
                self.make_known(scroll_type);
            }
        }
        if amount < 0 {
            self.pay_for_alteration(object, Alteration::Disenchant);
        }
        let o = self.objects.get_mut(object);
        o.special = (special + amount) as i8;
        if amount > 0 {
            if o.cursed {
                self.uncurse(object);
            }
            self.bill_higher_price(object);
        }
        // Enchantment has an additional adverse reaction on Magicbane whose
        // effects depend on its enchantment. Give an obscure clue here.
        let now = self.objects.get(object).special;
        if self
            .hero_extras
            .wields_artifact(&self.objects, ART_MAGICBANE)
            && now >= 0
        {
            let hand = self.hero.body_part(&self.catalog, HAND);
            let how = if amount > 1 && now > 1 { "flin" } else { "it" };
            self.your(&format!("right {hand} {how}ches!"));
        }
        let elven = matches!(
            object_type,
            ELVEN_ARROW
                | ELVEN_SPEAR
                | ELVEN_DAGGER
                | ELVEN_SHORT_SWORD
                | ELVEN_BROADSWORD
                | ELVEN_BOW
        );
        if self.objects.get(object).special > 5
            && (elven || self.objects.get(object).artifact != 0 || self.rng.below(7) == 0)
        {
            let name = self.your_object_with_verb_capitalized(object, Some("suddenly vibrate"));
            self.print_message(&format!("{name} unexpectedly."));
        }
        true
    }

    /// C: read.c:seffect_light()
    fn scroll_effect_light(&mut self, source_scroll: ObjectId) {
        let o = self.objects.get(source_scroll);
        let (scroll_blessed, scroll_cursed) = (o.blessed, o.cursed);
        if !self.hero.confusion() {
            if !self.hero.blind() {
                self.context.loop_state.effect_known = true;
            }
            self.light_room(!scroll_cursed, Some(source_scroll));
            if !scroll_cursed {
                // This is never 0, so the scroll is known.
                if self.light_hurts_gremlin_hero(true, 5) != 0 {
                    self.context.loop_state.effect_known = true;
                }
            }
            return;
        }
        let species = if scroll_cursed {
            PM_BLACK_LIGHT
        } else {
            PM_YELLOW_LIGHT
        };
        if self.catalog.monster_vitals[species.index()]
            .flags
            .intersects(G_GONE)
        {
            self.print_message("Tiny lights sparkle in the air momentarily.");
            return;
        }
        let light_count = self.rng.range(2, 3) + if scroll_blessed { 2 } else { 0 };
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        // Surround with cancelled tame lights which won't explode.
        let mut any_seen = false;
        for _ in 0..light_count {
            let Some(light) = self.make_monster(
                Some(species),
                Coord { x, y },
                MM_EDOG | NO_MINVENT | MM_NOMSG,
            ) else {
                continue;
            };
            self.init_pet_memory(light, true);
            let m = self.monsters.get_mut(light);
            m.sleeping = false;
            m.cancelled = true;
            let (light_x, light_y) = (m.position.x, m.position.y);
            any_seen |= self.can_spot_monster(light);
            self.update_location(light_x, light_y);
        }
        if any_seen {
            self.print_message("Lights appear all around you!");
            self.context.loop_state.effect_known = true;
        }
    }

    /// Lights (or with `on` false, darkens) the area around the hero, as
    /// `object` (a scroll, spell or wand) does.
    /// C: read.c:litroom()
    /// C: read.c:set_lit()
    pub(crate) fn light_room(&mut self, on: bool, object: Option<ObjectId>) {
        let blessed = object.is_some_and(|o| {
            let o = self.objects.get(o);
            o.class == SCROLL_CLASS && o.blessed
        });
        let hero_level = self.hero.level;
        let rogue = self.topology.is_named(hero_level, "rogue");
        let engulfer = self.hero.stuck_to.filter(|_| self.hero.swallowed);
        let no_effect =
            engulfer.is_some() || self.underwater() || self.topology.is_named(hero_level, "water");
        let blind = self.hero.blind();
        if !on {
            let mut still_lit = false;
            for o in self.objects.object_chain(self.hero_extras.inventory) {
                if self.objects.get(o).lit {
                    if self.objects.artifact_light(o) {
                        // Maybe lower its curse state if not already cursed.
                        self.scroll_changes_artifact_light(o, true);
                    } else {
                        self.snuff_lit(o);
                    }
                    still_lit |= self.objects.get(o).lit;
                }
            }
            if !blind {
                if still_lit {
                    self.print_message_the("ambient light seems dimmer.");
                } else if engulfer.is_some() {
                    self.print_message("It seems even darker in here than before.");
                } else {
                    self.you("are surrounded by darkness!");
                }
            }
        } else {
            if blessed {
                for o in self.objects.object_chain(self.hero_extras.inventory) {
                    if self.objects.get(o).lit && self.objects.artifact_light(o) {
                        self.scroll_changes_artifact_light(o, false);
                    }
                }
            }
            let here = self
                .level
                .terrain_at(self.hero.position.x, self.hero.position.y);
            if blind || (engulfer.is_none() && rogue && here == Terrain::Corridor) {
                // No feedback.
            } else if let Some(engulfer) = engulfer {
                let name = self.monster_name_upper(engulfer);
                let t = self.monsters.monster_type_of(&self.catalog, engulfer);
                let how = if t.digests() {
                    let stomach = self.monsters.monster_body_part(
                        &self.catalog,
                        engulfer,
                        crate::monster::body_parts::STOMACH,
                    );
                    format!(
                        "{} {stomach} is lit.",
                        crate::object::names::grammar::possessive(&name)
                    )
                } else if t.is_whirly() {
                    format!("{name} shines briefly.")
                } else {
                    format!("{name} glistens.")
                };
                self.print_message(&how);
            } else {
                let briefly = if no_effect { "briefly " } else { "" };
                self.print_message(&format!("A lit field {briefly}surrounds you!"));
            }
        }
        if no_effect {
            return;
        }
        let moves_ball = self.hero_extras.worn.ball.is_some() && !on && !blind;
        if moves_ball {
            self.pick_up_ball_and_chain(0);
        }
        let mut gremlins = Vec::new();
        let mut light = |g: &mut Self, x, y| {
            g.level
                .cell_mut(Coord { x, y })
                .expect("set_lit() lights spots of a room or in sight, on the map")
                .lit = on;
            if on {
                gremlins.extend(
                    g.level
                        .monster_at_position(x, y)
                        .filter(|&m| g.monsters.get(m).species == PM_GREMLIN),
                );
            } else {
                g.snuff_light_source(Coord { x, y });
            }
        };
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        if rogue {
            // Lighting must light the entire room; hallways remain dark.
            let room = self
                .level
                .cell(Coord { x, y })
                .expect("the hero's place is on the map")
                .room_no;
            // A place can name a room the level does not have (a subroom past
            // those a file holds, or from a damaged file), where C changes a
            // stale entry of its rooms array: then no room is lit.
            if let Some(room) =
                usize::from(room).checked_sub(crate::level_generation::caves::ROOMOFFSET)
                && self.level.room_by_c_index(room).is_some()
            {
                let r = self.level.room_by_c_index_mut(room);
                r.lit = on;
                let (low_y, high_y) = (r.low_y - 1, r.high_y + 1);
                for x in r.low_x - 1..=r.high_x + 1 {
                    for y in low_y..=high_y {
                        light(self, x, y);
                    }
                }
            }
        } else if object
            .is_some_and(|o| ArtifactNumber(self.objects.get(o).artifact as i16) == ART_SUNSWORD)
        {
            light(self, x, y);
        } else {
            let range = if blessed { 9 } else { 5 };
            self.do_clear_area(x, y, range, false, light);
        }
        if !blind {
            self.recalculate_vision(2);
            if moves_ball {
                self.put_back_ball_and_chain();
            }
        }
        self.display.vision.full_recalc = true;
        if !gremlins.is_empty() {
            // Can't delay vision recalculation after all: monsters who are
            // affected when hit by light can be hit by it once it is done.
            self.recalculate_vision(0);
            for gremlin in gremlins.into_iter().rev() {
                let damage = self.rng.roll(5);
                self.light_burns_gremlin(gremlin, damage);
            }
        }
    }

    /// A scroll of light curses (`worsen`) or blesses `object`, a lit artifact
    /// or dragon armor, unless it resists.
    /// C: potion.c:impact_arti_light()
    fn scroll_changes_artifact_light(&mut self, object: ObjectId, worsen: bool) {
        let o = self.objects.get(object);
        // If already worst or best it can be, do nothing.
        if (if worsen { o.cursed } else { o.blessed })
            || self
                .objects
                .object_resists(&self.catalog, &mut self.rng, object, 25, 75)
        {
            return;
        }
        let water = self.make_object(POT_WATER, true, false);
        if worsen {
            self.curse(water);
        } else {
            self.bless(water);
        }
        let seen = !self.hero.blind();
        let glows = if seen {
            self.your_object_with_verb_capitalized(object, Some("glow"))
        } else {
            String::new()
        };
        self.water_potion_dip(water, object, seen, &glows);
        self.free_object_tree(water);
    }

    /// Puts out the light of an object at `at`.
    /// C: light.c:snuff_light_source()
    pub(crate) fn snuff_light_source(&mut self, at: Coord) {
        let found =
            self.level_extras
                .lights
                .iter()
                .find_map(|light_source| match light_source.id {
                    crate::display::light::LightId::Object(o) if light_source.position == at => {
                        Some(o)
                    }
                    _ => None,
                });
        if let Some(object) = found
            && self.objects.get(object).lit
        {
            let timer = self.objects.get(object).kind != MAGIC_LAMP;
            self.end_burn(object, timer);
        }
    }

    /// C: read.c:seffect_charging()
    fn scroll_effect_charging(&mut self, source_scroll: ObjectId) -> bool {
        let o = self.objects.get(source_scroll);
        let (scroll_blessed, scroll_cursed, object_type) = (o.blessed, o.cursed, o.kind);
        if self.hero.confusion() {
            if scroll_cursed {
                self.you_feel("discharged.");
                self.hero.energy = 0;
            } else {
                self.you_feel("charged up!");
                self.hero.energy += self.rng.dice(if scroll_blessed { 6 } else { 4 }, 4);
                // One of them is the new maximum.
                let max = self.hero.energy.max(self.hero.max_energy);
                self.hero.energy = max;
                self.hero.max_energy = max;
            }
            self.display.state.update_status = true;
            return false;
        }
        if !self.catalog.object_types.types[object_type.index()].name_known {
            self.print_message("This is a charging scroll.");
            self.learn_scroll(source_scroll);
        }
        self.use_up(source_scroll);
        if let Some(Chosen::Object(object)) = self.get_object("charge", charge_ok, true, true) {
            self.recharge(object, i32::from(scroll_blessed) - i32::from(scroll_cursed));
        }
        true
    }

    /// C: read.c:seffect_fire()
    fn scroll_effect_fire(&mut self, source_scroll: ObjectId) -> bool {
        let known = self.catalog.object_types.types[SCR_FIRE.index()].name_known;
        let blessing = self.objects.blessing_sign(source_scroll);
        let mut damage = (2 * (self.rng.range(3, 3) + 2 * blessing) + 1) / 3;
        self.use_up(source_scroll);
        if !known {
            self.learn_scroll_type(SCR_FIRE);
        }
        if !self.hero.confusion() {
            if self.underwater() {
                let water = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "water");
                self.print_message_the(&format!("{water} around you vaporizes violently!"));
            }
            let mut center = self.hero.position;
            if !self.underwater() {
                if blessing > 0 {
                    if !known {
                        self.print_message("This is a scroll of fire!");
                    }
                    damage *= 5;
                    self.print_message("Where do you want to center the explosion?");
                    self.set_position_highlight(
                        Some(Game::display_stinking_cloud_positions),
                        Some(Game::can_center_cloud),
                    );
                    self.get_position(&mut center, true, Some("the desired position"));
                    if !self.can_center_cloud(center.x, center.y) {
                        center = self.hero.position; // Try to reach too far, get burned.
                    }
                }
                if self.hero.is_at(center.x, center.y) {
                    self.print_message_the("scroll erupts in a tower of flame!");
                    self.options.instance_flags.last_msg =
                        crate::interface::message::PLNMSG_TOWER_OF_FLAME;
                    self.burn_away_slime();
                }
            }
            /// C: ZT_SPELL_O_FIRE
            const FIRE_SPELL_RAY: i32 = 11;
            self.explode(
                center.x,
                center.y,
                FIRE_SPELL_RAY,
                damage,
                crate::combat::explosions::BlastSource::Scroll,
                crate::combat::explosions::BlastLook::Fiery,
                false,
            );
            return true;
        }
        let hands = plural(self.hero.body_part(&self.catalog, HAND));
        if self.underwater() {
            let water = self
                .hero
                .hallucination_liquid(&self.program, &mut self.rng, "water");
            self.print_message(&format!("A little {water} around you vaporizes."));
        } else if self.hero.has_property(FIRE_RES) {
            self.shield_effect(self.hero.position.x, self.hero.position.y);
            self.monsters_notice_resistance(nethack_data::tables::ids::M_SEEN_FIRE);
            if self.hero.blind() {
                self.you_feel(&format!("a pleasant warmth in your {hands}."));
            } else {
                self.print_message(&format!("Oh, look, what a pretty fire in your {hands}."));
            }
        } else {
            self.monsters_forget_resistance(nethack_data::tables::ids::M_SEEN_FIRE);
            self.print_message_the(&format!("scroll catches fire and you burn your {hands}."));
            self.lose_hit_points(1, "scroll of fire");
        }
        true
    }

    /// C: read.c:seffect_earth()
    /// C: trap.c:sokoban_guilt()
    /// C: dungeon.c:avoid_ceiling()
    fn scroll_effect_earth(&mut self, source_scroll: ObjectId) {
        let o = self.objects.get(source_scroll);
        let (scroll_blessed, scroll_cursed) = (o.blessed, o.cursed);
        let confused = self.hero.confusion();
        let hero_level = self.hero.level;
        let in_endgame = self.topology.in_endgame(hero_level);
        if self.topology.is_named(hero_level, "rogue")
            || (in_endgame && !self.topology.is_named(hero_level, "earth"))
        {
            return;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let place = if scroll_blessed { "around" } else { "above" };
        if self.hero.swallowed {
            self.you_hear("rumbling.");
        } else if self.topology.in_quest(hero_level) {
            let what = if scroll_blessed {
                "Avalanches"
            } else {
                "An avalanche"
            };
            let s = if scroll_blessed { "" } else { "s" };
            self.print_message(&format!("{what} of boulders materialize{s} {place} you!"));
        } else {
            let ceiling = self.ceiling(Coord {
                x: hero_x,
                y: hero_y,
            });
            self.print_message_the(&format!("{ceiling} rumbles {place} you!"));
        }
        self.context.loop_state.effect_known = true;
        if self.topology.in_sokoban(hero_level) {
            self.hero.conduct.sokoban_cheats += 1;
            self.hero.change_luck(-1);
        }
        let mut dropped = false;
        if !scroll_cursed {
            for x in hero_x - 1..=hero_x + 1 {
                for y in hero_y - 1..=hero_y + 1 {
                    if !crate::dungeon::level::is_on_map(x, y) || (x, y) == (hero_x, hero_y) {
                        continue;
                    }
                    if self.level.boulder_can_fall(x, y) {
                        self.drop_boulder_on_monster(x, y, confused, true);
                        dropped = true;
                    }
                }
            }
        }
        if !scroll_blessed {
            self.drop_boulder_on_player(confused, !scroll_cursed, false);
        } else if !dropped {
            self.print_message("But nothing else happens.");
        }
    }

    /// A boulder, or rocks, to fall.
    fn falling_rock(&mut self, confused: bool) -> ObjectId {
        let object = self.make_object(if confused { ROCK } else { BOULDER }, false, false);
        let quantity = if confused { self.rng.range(5, 2) } else { 1 };
        self.objects.get_mut(object).quantity = i64::from(quantity);
        let weight = self.objects.weight(&self.catalog, object) as u32;
        self.objects.get_mut(object).weight = weight;
        object
    }

    /// Falling `object` lands at `at`.
    fn land_falling_rock(&mut self, object: ObjectId, at: Coord) {
        let Coord { x, y } = at;
        if !self.floor_effects(object, x, y) {
            self.place_object(object, x, y);
            self.stack_object(object);
            self.update_location(x, y);
        }
    }

    /// A boulder, or rocks if `confused`, falls at (`x`, `y`), on the monster
    /// there if any; `by_hero` says whose doing it is.
    /// C: read.c:drop_boulder_on_monster()
    pub(crate) fn drop_boulder_on_monster(
        &mut self,
        x: i16,
        y: i16,
        confused: bool,
        by_hero: bool,
    ) {
        let rock = self.falling_rock(confused);
        let there = self.level.monster_at_position(x, y);
        let engulfer = there.filter(|&m| self.hero.is_engulfed_by(m));
        let victim = there.filter(|&m| {
            let t = self.monsters.monster_type_of(&self.catalog, m);
            !t.amorphous() && !t.passes_walls() && !t.noncorporeal() && !t.unsolid()
        });
        if victim.is_none() && engulfer.is_some() {
            self.free_object_tree(rock);
            // It falls through to the hero.
            self.drop_boulder_on_player(confused, true, true);
            return;
        }
        if let Some(monster) = victim {
            let helmet = self.monsters.which_armor(&self.objects, monster, W_ARMH);
            let m = self.monsters.get(monster);
            let (at_x, at_y, invisible) = (m.position.x, m.position.y, m.invisible);
            if self.display.vision.can_see_location(at_x, at_y) {
                let name = self.monster_name_upper(monster);
                let what = self.full_object_name(rock);
                self.print_message(&format!("{name} is hit by {what}!"));
                if invisible && !self.can_spot_monster(monster) {
                    self.map_invisible(at_x, at_y);
                }
            } else if engulfer.is_some() {
                let whose = crate::object::names::grammar::possessive(&self.monster_name(monster));
                let stomach = self.monsters.monster_body_part(
                    &self.catalog,
                    monster,
                    crate::monster::body_parts::STOMACH,
                );
                let head = self.hero.body_part(&self.catalog, HEAD);
                self.you_hear(&format!(
                    "something hit {whose} {stomach} over your {head}!"
                ));
            }
            let mut damage = self
                .weapon_damage(rock, crate::monster::traits::Creature::Monster(monster))
                * self.objects.get(rock).quantity as i32;
            if let Some(helmet) = helmet {
                let spotted = self.can_spot_monster(monster);
                if self.objects.hard_helmet(&self.catalog, Some(helmet)) {
                    if spotted {
                        let name = self.monster_name(monster);
                        self.print_message(&format!(
                            "Fortunately, {name} is wearing a hard helmet."
                        ));
                    } else if !self.hero.deaf() {
                        self.you_hear("a clanging sound.");
                    }
                    damage = damage.min(2);
                } else if spotted {
                    let name = self.monster_name_upper(monster);
                    let what = self.object_name(helmet);
                    let him = self.monster_him(monster);
                    self.print_message(&format!("{name}'s {what} does not protect {him}."));
                }
            }
            self.monsters.get_mut(monster).hit_points -= damage;
            if !self.monsters.get(monster).is_dead() {
                self.wake_up(monster, by_hero);
            } else if by_hero {
                self.hero_killed(monster);
            } else {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} is killed."));
                self.monster_dies(monster);
            }
            self.wake_monsters_near(x, y, 4 * 4);
        }
        // Drop the rock/boulder to the floor.
        self.land_falling_rock(rock, Coord { x, y });
    }

    /// A boulder falls on the hero.
    /// It hits an engulfer instead, unless it `fell_through`.
    /// C: read.c:drop_boulder_on_player()
    /// C: weapon.c:dmgval()
    pub(crate) fn drop_boulder_on_player(
        &mut self,
        confused: bool,
        helmet_protects: bool,
        fell_through: bool,
    ) {
        if self.hero.swallowed && !fell_through {
            let at = self.hero.position;
            return self.drop_boulder_on_monster(at.x, at.y, confused, true);
        }
        let object = self.falling_rock(confused);
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        let hits = !you.amorphous()
            && !self.hero.has_property(PASSES_WALLS)
            && !you.noncorporeal()
            && !you.unsolid();
        let mut damage = 0;
        if hits {
            let name = self.full_object_name(object);
            self.you(&format!("are hit by {name}!"));
            // As C's `dmgval()`, of a rock or boulder.
            let quantity = self.objects.get(object).quantity as i32;
            let die = if confused { 3 } else { 20 };
            damage = self.rng.roll(die) * quantity;
        }
        if let Some(helm) = self
            .hero_extras
            .worn
            .helmet
            .filter(|_| helmet_protects && hits)
        {
            if self.objects.hard_helmet(&self.catalog, Some(helm)) {
                self.print_message("Fortunately, you are wearing a hard helmet.");
                damage = damage.min(2);
            } else if self.flags.verbose {
                let name = self.your_object_name_capitalized(helm);
                self.print_message(&format!("{name} does not protect you."));
            }
        }
        self.wake_monsters_near(self.hero.position.x, self.hero.position.y, 4 * 4);
        self.land_falling_rock(object, self.hero.position);
        if damage != 0 {
            let damage = self.hero.maybe_half_physical_damage(damage);
            self.lose_hit_points(damage, "scroll of earth");
        }
    }

    /// C: read.c:seffect_identify()
    fn scroll_effect_identify(&mut self, source_scroll: ObjectId) -> bool {
        let o = self.objects.get(source_scroll);
        let (scroll_blessed, scroll_cursed) = (o.blessed, o.cursed);
        let is_scroll = o.class == SCROLL_CLASS;
        let known = !is_scroll || self.catalog.object_types.types[o.kind.index()].name_known;
        let confused = self.hero.confusion();
        if is_scroll {
            self.use_up(source_scroll);
            let only_itself = confused || (scroll_cursed && !known);
            if only_itself {
                self.you("identify this as an identify scroll.");
            } else if !known {
                self.print_message("This is an identify scroll.");
            }
            if !known {
                self.learn_scroll_type(SCR_IDENTIFY);
            }
            if only_itself {
                return true;
            }
        }
        if self.hero_extras.inventory.is_some() {
            let mut blessing = 1;
            if scroll_blessed || (!scroll_cursed && self.rng.below(5) == 0) {
                blessing = self.rng.below(5);
                if blessing == 1 && scroll_blessed && self.luck() > 0 {
                    blessing += 1;
                }
            }
            self.identify_pack(blessing, !known);
        } else {
            let other = if is_scroll { " else" } else { "" };
            self.print_message(&format!(
                "You're not carrying anything{other} to be identified."
            ));
        }
        is_scroll
    }

    /// Identifies up to `id_limit` (0 for all) of the hero's things;
    /// `learning_id` if they just learned the scroll.
    /// C: invent.c:identify_pack()
    /// C: invent.c:count_unidentified()
    pub(crate) fn identify_pack(&mut self, id_limit: i32, learning_id: bool) {
        let unid: Vec<ObjectId> = self.unidentified();
        if unid.is_empty() {
            let what = if learning_id { "the rest" } else { "all" };
            self.you(&format!(
                "have already identified {what} of your possessions."
            ));
        } else if id_limit == 0 || id_limit as usize >= unid.len() {
            // Identifying one thing may identify others, which C counts
            // too.
            let mut left = unid.len();
            for object in self.objects.object_chain(self.hero_extras.inventory) {
                if self.objects.not_fully_identified(&self.catalog, object) {
                    self.identify(object);
                    left -= 1;
                    if left == 0 {
                        break;
                    }
                }
            }
        } else {
            let mut left = id_limit;
            let mut wants_menu = self.flags.menu_style != crate::flags::MENU_TRADITIONAL;
            while !wants_menu && left > 0 {
                match self.act_on_classes(
                    crate::interface::menu_styles::Task::Identify,
                    left,
                    false,
                ) {
                    ClassChoice::Menu { .. } => wants_menu = true,
                    ClassChoice::Done(count) | ClassChoice::Finished(count) if count < 0 => break,
                    ClassChoice::Done(count) | ClassChoice::Finished(count) => left -= count,
                }
            }
            if wants_menu {
                self.menu_identify(left);
            }
        }
        self.update_inventory();
    }

    /// What the hero carries that is not fully identified.
    fn unidentified(&self) -> Vec<ObjectId> {
        self.objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .filter(|&o| self.objects.not_fully_identified(&self.catalog, o))
            .collect()
    }

    /// C: invent.c:identify()
    pub(crate) fn identify(&mut self, object: ObjectId) {
        self.fully_identify_object(object);
        self.print_inventory_item("", object, 0);
    }

    /// Identifies `id_limit` things picked from menus.
    /// C: invent.c:menu_identify()
    fn menu_identify(&mut self, id_limit: i32) {
        let mut left = id_limit;
        let mut first = true;
        let mut tries = 5;
        while left > 0 {
            let which = if first { "first" } else { "next" };
            let prompt = format!("What would you like to identify {which}?");
            let objects = self.unidentified();
            if objects.is_empty() {
                self.print_message("That was all.");
                break;
            }
            let flags = ObjectListFlags {
                use_inventory_letters: true,
                in_inventory_order: true,
                unidentified_only: true,
                ..ObjectListFlags::default()
            };
            let Some(picks) = self.query_object_list(&prompt, &objects, flags, PICK_ANY) else {
                break;
            };
            if picks.is_empty() {
                tries -= 1;
                if tries == 0 {
                    self.print_message("That's enough tries!");
                    break;
                }
                self.print_message("Choose an item; use ESC to decline.");
                continue;
            }
            for &(object, _) in picks.iter().take(left as usize) {
                self.identify(object);
                left -= 1;
            }
            if left > 0 {
                self.window.wait_synch();
            }
            first = false;
        }
    }

    /// Fills a spot the player picks with poison gas.
    /// C: read.c:do_stinking_cloud()
    fn do_stinking_cloud(&mut self, source_scroll: ObjectId, mention_stinking: bool) {
        let stinking = if mention_stinking { "stinking " } else { "" };
        self.print_message(&format!("Where do you want to center the {stinking}cloud?"));
        let mut spot = self.hero.position;
        self.set_position_highlight(
            Some(Game::display_stinking_cloud_positions),
            Some(Game::can_center_cloud),
        );
        if self.get_position(&mut spot, true, Some("the desired position")) < 0 {
            self.print_message("Never mind.");
            return;
        }
        if !self.can_center_cloud(spot.x, spot.y) {
            if self.hero.hallucination() {
                self.print_message("Ugh... someone cut the cheese.");
            } else if self.objects.get(source_scroll).class == SCROLL_CLASS {
                self.print_message("The scroll crumbles with a whiff of rotten eggs.");
            } else {
                self.print_message("You smell a whiff of rotten eggs.");
            }
            return;
        }
        let blessing = self.objects.blessing_sign(source_scroll);
        self.create_gas_cloud(spot.x, spot.y, 15 + 10 * blessing, 8 + 4 * blessing);
    }

    /// Whether gas can be at (`x`, `y`).
    /// C: read.c:valid_cloud_pos()
    /// C macro: rm.h:ACCESSIBLE()
    pub(crate) fn valid_cloud_position(&self, x: i16, y: i16) -> bool {
        crate::dungeon::level::is_on_map(x, y) && {
            // As C's `ACCESSIBLE()`, which closed doors are too.
            self.level.terrain_at(x, y) >= Terrain::Door
                || self.is_pool(x, y)
                || self.level.is_lava(x, y)
        }
    }

    /// Whether a stinking cloud can be put at (`x`, `y`).
    /// C: read.c:can_center_cloud()
    fn can_center_cloud(&self, x: i16, y: i16) -> bool {
        self.valid_cloud_position(x, y)
            && self.display.vision.can_see_location(x, y)
            && self.hero.distance_to(x, y) < 32
    }

    /// Marks where a stinking cloud can be put, or stops marking it.
    /// C: read.c:display_stinking_cloud_positions()
    fn display_stinking_cloud_positions(&mut self, on: bool) {
        if !on {
            self.temporary_glyph_at(DISP_END, 0);
            return;
        }
        let glyph = self.topology.map_symbol_glyph(&self.hero, S_goodpos);
        self.temporary_glyph_at(DISP_BEAM, glyph as i16);
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        for x in hero_x - 6..=hero_x + 6 {
            for y in hero_y - 6..=hero_y + 6 {
                if (x, y) != (hero_x, hero_y) && self.can_center_cloud(x, y) {
                    self.temporary_glyph_at(x, y);
                }
            }
        }
    }
}

impl ObjectStore {
    /// `text` on garment `object`, with what wear has rubbed out.
    /// C: read.c:erode_obj_text()
    fn erode_object_text(
        &self,
        clock: &Clock,
        rng: &mut GameRng,
        object: ObjectId,
        text: &str,
    ) -> String {
        let o = self.get(object);
        let erosion = o.erosion.max(o.corrosion) as usize;
        let seed = o.id ^ clock.birthday as u32;
        let mut buf = text.as_bytes().to_vec();
        if erosion != 0 {
            let count = buf.len() * erosion / 6;
            wipeout_text(rng, &mut buf, count as i32, seed);
        }
        String::from_utf8_lossy(&buf).into_owned()
    }

    /// What T-shirt `object` says.
    /// C: read.c:tshirt_text()
    pub fn t_shirt_text(&self, clock: &Clock, rng: &mut GameRng, object: ObjectId) -> String {
        let id = self.get(object).id as usize;
        self.erode_object_text(clock, rng, object, SHIRT_MSGS[id % SHIRT_MSGS.len()])
    }

    /// What apron `object` says.
    /// C: read.c:apron_text()
    pub(crate) fn apron_text(&self, clock: &Clock, rng: &mut GameRng, object: ObjectId) -> String {
        let id = self.get(object).id as usize;
        self.erode_object_text(clock, rng, object, APRON_MSGS[id % APRON_MSGS.len()])
    }

    /// What Hawaiian shirt `object` is patterned with.
    /// C: read.c:hawaiian_motif()
    pub(crate) fn hawaiian_motif(&self, clock: &Clock, object: ObjectId) -> &'static str {
        let motif = self.get(object).id ^ clock.birthday as u32;
        HAWAIIAN_MOTIFS[motif as usize % HAWAIIAN_MOTIFS.len()]
    }

    /// The design of Hawaiian shirt `object`.
    /// C: read.c:hawaiian_design()
    fn hawaiian_design(&self, clock: &Clock, object: ObjectId) -> String {
        let background = self.get(object).id ^ !(clock.birthday as u32);
        let background = an(HAWAIIAN_BGS[background as usize % HAWAIIAN_BGS.len()]);
        format!(
            "{} on {background} background",
            plural(self.hawaiian_motif(clock, object))
        )
    }
}

impl HeroExtras {
    /// One of the hero's pieces of armor, at random but for what covers
    /// the body.
    /// C: do_wear.c:some_armor()
    pub(crate) fn some_armor(&self, rng: &mut GameRng) -> Option<ObjectId> {
        let w = self.worn;
        let mut found = w.cloak.or(w.body_armor).or(w.shirt);
        for slot in [w.helmet, w.gloves, w.boots, w.shield] {
            if slot.is_some() && (found.is_none() || rng.below(4) == 0) {
                found = slot;
            }
        }
        found
    }
}

impl ObjectStore {
    /// Keeps `object`'s enchantment within its limits.
    /// C: read.c:cap_spe()
    fn cap_enchantment(&mut self, object: ObjectId) {
        let o = self.get_mut(object);
        o.special = i32::from(o.special).clamp(-SPE_LIM, SPE_LIM) as i8;
    }

    /// What is on candy bar `object`'s wrapper.
    /// C: read.c:candy_wrapper_text()
    pub(crate) fn candy_wrapper_text(&self, object: ObjectId) -> &'static str {
        CANDY_WRAPPERS[self.get(object).special as usize % CANDY_WRAPPERS.len()]
    }
}

impl Level {
    /// Whether a boulder can fall at (`x`, `y`).
    /// C: read.c:seffect_earth()
    pub(crate) fn boulder_can_fall(&self, x: i16, y: i16) -> bool {
        crate::dungeon::level::is_on_map(x, y) && !self.closed_door(x, y) && {
            let terrain = self.terrain_at(x, y);
            !terrain.is_obstructed() && !matches!(terrain, Terrain::Air | Terrain::Cloud)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Object;

    /// C's cap_spe() in read.c: enchantment and charges stay within
    /// -99..=99 (SPE_LIM).
    #[test]
    fn enchantment_is_capped_at_ninety_nine() {
        let mut store = ObjectStore::default();
        let object = store.insert(Object {
            id: 1,
            quantity: 1,
            ..Object::default()
        });
        for (special, capped) in [
            (0, 0),
            (7, 7),
            (-7, -7),
            (99, 99),
            (-99, -99),
            (100, 99),
            (-100, -99),
            (i8::MAX, 99),
            (i8::MIN, -99),
        ] {
            store.get_mut(object).special = special;
            store.cap_enchantment(object);
            assert_eq!(store.get(object).special, capped, "{special}");
        }
    }
}
