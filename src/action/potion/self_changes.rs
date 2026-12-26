// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from do_name.c, attrib.c, mon.c, polyself.c,
// eat.c, hack.c and invent.c. The Git history records each change and its
// date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright 1988, 1989, 1990, 1992, M. Stephenson
// Copyright (c) Derek S. Ray, 2015.
// Copyright (C) 1987, 1988, 1989 by Ken Arromdee
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Hallucinated words, and the changes of the hero's self that things
//! worn or drunk make: alignment, sex, floating, hit points.
//! C: do_name.c
//! C: attrib.c
//! C: mon.c
//! C: polyself.c
//! C: eat.c
//! C: hack.c
//! C: invent.c

use crate::game::Hero;
use crate::game::{Catalog, Game};
use crate::program::Program;
use nethack_data::rng::GameRng;
use nethack_data::tables::AttackKind;
use nethack_data::tables::DamageType;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// C: hcolors[]
const HCOLORS: [&str; 74] = [
    "ultraviolet",
    "infrared",
    "bluish-orange",
    "reddish-green",
    "dark white",
    "light black",
    "sky blue-pink",
    "pinkish-cyan",
    "indigo-chartreuse",
    "salty",
    "sweet",
    "sour",
    "bitter",
    "umami",
    "striped",
    "spiral",
    "swirly",
    "plaid",
    "checkered",
    "argyle",
    "paisley",
    "blotchy",
    "guernsey-spotted",
    "polka-dotted",
    "square",
    "round",
    "triangular",
    "cabernet",
    "sangria",
    "fuchsia",
    "wisteria",
    "lemon-lime",
    "strawberry-banana",
    "peppermint",
    "romantic",
    "incandescent",
    "octarine",
    "excitingly dull",
    "mauve",
    "electric",
    "neon",
    "fluorescent",
    "phosphorescent",
    "translucent",
    "opaque",
    "psychedelic",
    "iridescent",
    "rainbow-colored",
    "polychromatic",
    "colorless",
    "colorless green",
    "dancing",
    "singing",
    "loving",
    "loudy",
    "noisy",
    "clattery",
    "silent",
    "apocyan",
    "infra-pink",
    "opalescent",
    "violant",
    "tuneless",
    "viridian",
    "aureolin",
    "cinnabar",
    "purpurin",
    "gamboge",
    "madder",
    "bistre",
    "ecru",
    "fulvous",
    "tekhelet",
    "selective yellow",
];

/// C: hliquids[]
const HLIQUIDS: [&str; 40] = [
    "yoghurt",
    "oobleck",
    "clotted blood",
    "diluted water",
    "purified water",
    "instant coffee",
    "tea",
    "herbal infusion",
    "liquid rainbow",
    "creamy foam",
    "mulled wine",
    "bouillon",
    "nectar",
    "grog",
    "flubber",
    "ketchup",
    "slow light",
    "oil",
    "vinaigrette",
    "liquid crystal",
    "honey",
    "caramel sauce",
    "ink",
    "aqueous humour",
    "milk substitute",
    "fruit juice",
    "glowing lava",
    "gastric acid",
    "mineral water",
    "cough syrup",
    "quicksilver",
    "sweet vitriol",
    "grey goo",
    "pink slime",
    "cosmic latte",
    "bone oil",
    "custard",
    "lard",
    "vinegar",
    "creosote",
];

// Hallucinated words (do_name.c), and changes of the hero's self that
// things worn or drunk make.
impl Game {
    /// Changes the hero's alignment to `new`: a helm of opposite
    /// alignment going on (`helm_on`) or coming off.
    /// C: attrib.c:uchangealign()
    pub(in crate::action) fn hero_change_alignment(&mut self, new: i8, helm_on: bool) {
        let old = self.hero.alignment.kind;
        self.hero.divine_protection = 0;
        self.display.state.update_status = true;
        self.hero.alignment.kind = new;
        let hallucinating = self.hero.hallucination();
        let adjective = crate::hero::role::alignment_text(new);
        if helm_on {
            self.adjust_alignment(-7);
            let how = if hallucinating { "wildly" } else { "briefly" };
            self.your(&format!("mind oscillates {how}."));
            let n = self.rng.below(2) + 3;
            self.make_confused(i64::from(n), false);
            let astral = self.topology.is_named(self.hero.level, "astral");
            if astral || (self.rng.below(50) as u32) < self.hero.alignment.abuse {
                self.summon_furies(if astral { 0 } else { 1 });
            }
            // Taking it back off isn't logged.
            let text = format!("used a helm to turn {adjective}");
            self.live_log(crate::command::chronicle::LOG_ALIGNMENT, &text);
        } else {
            let how = if hallucinating {
                "much of a muchness"
            } else {
                "back in sync with your body"
            };
            self.your(&format!("mind is {how}."));
        }
        if self.hero.alignment.kind != old {
            self.hero.alignment.record = 0;
            self.retouch_equipment(crate::object::artifact_powers::DropUntouchable::Nothing);
        }
    }

    /// The hero converts to alignment `new` at an altar.
    /// C: attrib.c:uchangealign(), for A_CG_CONVERT
    pub(crate) fn hero_converts(&mut self, new: i8) {
        let old = self.hero.alignment.kind;
        self.hero.divine_protection = 0; // Lose divine protection.
        self.display.state.update_status = true;
        let adjective = crate::hero::role::alignment_text(new);
        let text = format!("permanently converted to {adjective}");
        self.live_log(crate::command::chronicle::LOG_ALIGNMENT, &text);
        self.hero.base_alignments[0] = new;
        // Worn helm of opposite alignment might block change.
        let blocked = self
            .hero_extras
            .worn
            .helmet
            .is_some_and(|helmet| self.objects.get(helmet).kind == HELM_OF_OPPOSITE_ALIGNMENT);
        if !blocked {
            self.hero.alignment.kind = new;
        }
        let changed = self.hero.alignment.kind != old;
        let sudden = if changed { "sudden " } else { "" };
        self.you(&format!("have a {sudden}sense of a new direction."));
        if changed {
            self.hero.alignment.record = 0; // Slate is wiped clean.
            self.retouch_equipment(crate::object::artifact_powers::DropUntouchable::Nothing);
        }
    }

    /// Changes the hero's sex.
    /// C: polyself.c:change_sex()
    pub(crate) fn change_sex(&mut self) {
        // Some monsters are always of one sex and their sex can't be changed.
        let t = &self.catalog.monster_types[self.hero.current_species.index()];
        let polymorphed = self.hero.is_polymorphed();
        if !polymorphed || (!t.is_male() && !t.is_female() && !t.is_neuter()) {
            self.flags.female = !self.flags.female;
        }
        if polymorphed {
            self.hero.own_female = !self.hero.own_female; // Also change saved sex.
        }
        let name = &self.hero_extras.role.name;
        let own_female = if polymorphed {
            self.hero.own_female
        } else {
            self.flags.female
        };
        let name = if own_female {
            name.female.or(name.male)
        } else {
            name.male
        };
        self.hero_extras.role_name = name.expect("every role has a male name").to_owned();
        if !polymorphed {
            self.hero.current_species = self.hero.original_species;
        } else if self.hero.current_species == PM_AMOROUS_DEMON {
            self.flags.female = !self.flags.female;
            self.set_hero_as_monster();
        }
    }

    /// A hero who mimics gold does so as an orange while hallucinating.
    /// C: eat.c:eatmupdate()
    pub(super) fn update_mimicked_food(&mut self) {
        if self.context.loop_state.after_move != Some(crate::game_loop::AfterMove::StopMimicking)
            || self.hero.appearance_type != crate::monster::creation::APPEARANCE_OBJECT
        {
            return;
        }
        let hallucinating = self.hero.hallucination();
        let (message, appearance) = match ObjectTypeId(self.hero.appearance as i16) {
            // Revert from hallucinatory to "normal" mimicking.
            ORANGE if !hallucinating => ("You now prefer mimicking yourself.", GOLD_PIECE),
            GOLD_PIECE if hallucinating => ("Your rind escaped intact.", ORANGE),
            _ => return,
        };
        // Replace end-of-mimicking message, and update current image.
        self.context.loop_state.can_move_message = Some(message.to_owned());
        self.hero.appearance = appearance.0 as u32;
        let hero = self.hero.position;
        self.update_location(hero.x, hero.y);
    }

    /// Warns a hero who is nearly dead.
    /// C: hack.c:maybe_wail()
    pub(crate) fn maybe_wail(&mut self) {
        const POWERS: [u8; 12] = [
            TELEPORT,
            SEE_INVIS,
            POISON_RES,
            COLD_RES,
            SHOCK_RES,
            FIRE_RES,
            SLEEP_RES,
            DISINT_RES,
            TELEPORT_CONTROL,
            STEALTH,
            FAST,
            INVIS,
        ];
        if self.clock.moves <= self.context.loop_state.wail_message_turn + 50 {
            return;
        }
        self.context.loop_state.wail_message_turn = self.clock.moves;
        let role = self.hero_extras.role.species;
        let namesake = role == PM_WIZARD || role == PM_VALKYRIE;
        let last = self.hero.hit_points == 1;
        if namesake || self.hero_extras.race.species == PM_ELF {
            let who = if namesake {
                self.hero_extras.role.name.male.unwrap_or_default()
            } else {
                "Elf"
            };
            let powers = POWERS
                .iter()
                .filter(|&&p| self.hero.properties[p].intrinsic & INTRINSIC != 0)
                .count();
            self.print_message(&if last {
                format!("{who} is about to die.")
            } else if powers >= 4 {
                format!("{who}, all your powers will be lost...")
            } else {
                format!("{who}, your life force is running out.")
            });
        } else {
            self.you_hear(if last {
                "the wailing of the Banshee..."
            } else {
                "the howling of the CwnAnnwn..."
            });
        }
    }

    /// Learns about things picked up while blind.
    /// C: invent.c:learn_unseen_invent()
    pub(super) fn learn_unseen_inventory(&mut self) {
        if self.hero.blind() {
            return;
        }
        let cleric = self.hero_extras.role.species == PM_CLERIC;
        let archeologist = self.hero_extras.role.species == PM_ARCHEOLOGIST;
        let mut updated = false;
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            let o = self.objects.get(object);
            if o.description_known
                && (o.buc_known || !cleric)
                && (o.class != SCROLL_CLASS || !archeologist)
            {
                continue;
            }
            updated = true;
            self.object_name(object);
            self.note_item_now_carried(object);
        }
        if updated {
            self.update_inventory();
        }
    }
}

impl Hero {
    /// Liquid `preferred`, or perhaps a silly one for a hallucinating hero.
    /// C: do_name.c:hliquid()
    pub(crate) fn hallucination_liquid(
        &self,
        program: &Program,
        rng: &mut GameRng,
        preferred: &'static str,
    ) -> &'static str {
        if !self.hallucination() || program.state.game_over {
            return preferred;
        }
        let i = rng.below_on_display_rng(HLIQUIDS.len() as i32 + 1);
        HLIQUIDS.get(i as usize).copied().unwrap_or(preferred)
    }

    /// Color `preferred`, or a silly one for a hallucinating hero.
    /// C: do_name.c:hcolor()
    pub(crate) fn hallucination_color(
        &self,
        rng: &mut GameRng,
        preferred: Option<&'static str>,
    ) -> &'static str {
        match preferred {
            Some(color) if !self.hallucination() => color,
            _ => HCOLORS[rng.below_on_display_rng(HCOLORS.len() as i32) as usize],
        }
    }

    /// A random color.
    /// C: do_name.c:rndcolor()
    pub(in crate::action) fn random_color(&self, rng: &mut GameRng) -> &'static str {
        const CLR_MAX: i32 = 16;
        const NO_COLOR: i32 = 8;
        /// C: c_obj_colors[]
        const COLORS: [&str; 16] = [
            "black",
            "red",
            "green",
            "brown",
            "blue",
            "magenta",
            "cyan",
            "gray",
            "transparent",
            "orange",
            "bright green",
            "yellow",
            "bright blue",
            "bright magenta",
            "bright cyan",
            "white",
        ];
        let k = rng.below(CLR_MAX);
        if self.hallucination() {
            self.hallucination_color(rng, None)
        } else if k == NO_COLOR {
            "colorless"
        } else {
            COLORS[k as usize]
        }
    }
}

impl Catalog {
    /// The more the hero has abused their alignment, the fiercer erinyes are.
    /// C: mon.c:adj_erinys()
    pub(crate) fn enrage_erinyes(&mut self, abuse: u32) {
        let t = &mut self.monster_types[PM_ERINYS.index()];
        for (limit, flag) in [
            (5, M1_SEE_INVIS),
            (10, M1_AMPHIBIOUS),
            (15, M1_FLY),
            (25, M1_REGEN),
            (30, M1_TPORT_CNTRL),
            (40, M1_TPORT),
        ] {
            if abuse > limit {
                t.flags1 |= flag;
            }
        }
        if abuse > 20 {
            t.attacks[0].dice_count = 3; // More powerful attack.
        }
        let mut attack = |index: usize, kind: AttackKind, damage_type: DamageType| {
            t.attacks[index] = nethack_data::tables::Attack {
                kind,
                damage_type: damage_type as _,
                dice_count: 3,
                dice_sides: 4,
            };
        };
        if abuse > 35 {
            attack(1, AT_WEAP, AD_DRST);
        }
        if abuse > 50 {
            attack(2, AT_MAGC, AD_SPEL);
        }
        // Also adjust level and difficulty; a level of 50 or more has a
        // special meaning, so don't exceed 49.
        t.level = (7 + abuse).min(49) as i8;
        t.difficulty = (10 + abuse / 3).min(25) as _;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's adj_erinys() in mon.c: from abuse above 5, 10, 15, 25, 30 and
    /// 40 erinyes see invisible, swim, fly, regenerate, control and then
    /// have teleportitis; above 20 the weapon attack has 3 dice, above 35
    /// they gain a poisonous weapon attack (3d4) and above 50 a spell
    /// (3d4); their level is 7 + abuse up to 49, their difficulty
    /// 10 + abuse / 3 up to 25.
    #[test]
    fn abuse_makes_erinyes_fiercer() {
        let base = Catalog::default().monster_types[PM_ERINYS.index()];
        // C NO_ATTK.
        let none = nethack_data::tables::Attack {
            kind: AT_NONE,
            damage_type: AD_PHYS,
            dice_count: 0,
            dice_sides: 0,
        };
        let poison = nethack_data::tables::Attack {
            kind: AT_WEAP,
            damage_type: AD_DRST,
            dice_count: 3,
            dice_sides: 4,
        };
        let spell = nethack_data::tables::Attack {
            kind: AT_MAGC,
            damage_type: AD_SPEL,
            dice_count: 3,
            dice_sides: 4,
        };
        // (abuse, flags gained, first attack's dice, second, third, level,
        // difficulty)
        let cases = [
            (
                0,
                nethack_data::tables::MonsterFlags1::empty(),
                2,
                none,
                none,
                7,
                10,
            ),
            (
                5,
                nethack_data::tables::MonsterFlags1::empty(),
                2,
                none,
                none,
                12,
                11,
            ),
            (6, M1_SEE_INVIS, 2, none, none, 13, 12),
            (
                16,
                M1_SEE_INVIS | M1_AMPHIBIOUS | M1_FLY,
                2,
                none,
                none,
                23,
                15,
            ),
            (
                21,
                M1_SEE_INVIS | M1_AMPHIBIOUS | M1_FLY,
                3,
                none,
                none,
                28,
                17,
            ),
            (
                36,
                M1_SEE_INVIS | M1_AMPHIBIOUS | M1_FLY | M1_REGEN | M1_TPORT_CNTRL,
                3,
                poison,
                none,
                43,
                22,
            ),
            (
                51,
                M1_SEE_INVIS | M1_AMPHIBIOUS | M1_FLY | M1_REGEN | M1_TPORT_CNTRL | M1_TPORT,
                3,
                poison,
                spell,
                49,
                25,
            ),
        ];
        for (abuse, gained, dice, second, third, level, difficulty) in cases {
            let mut catalog = Catalog::default();
            catalog.enrage_erinyes(abuse);
            let t = catalog.monster_types[PM_ERINYS.index()];
            assert_eq!(t.flags1, base.flags1 | gained, "abuse {abuse}");
            assert_eq!(t.attacks[0].dice_count, dice, "abuse {abuse}");
            assert_eq!(t.attacks[0].dice_sides, 4, "abuse {abuse}");
            assert_eq!(t.attacks[1], second, "abuse {abuse}");
            assert_eq!(t.attacks[2], third, "abuse {abuse}");
            assert_eq!(t.level, level, "abuse {abuse}");
            assert_eq!(i32::from(t.difficulty), difficulty, "abuse {abuse}");
        }
    }
}
