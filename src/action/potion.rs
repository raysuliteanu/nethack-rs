// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from potion.c, do_name.c, end.c, attrib.c,
// mon.c, polyself.c, eat.c, trap.c, hack.c, invent.c, apply.c, zap.c,
// wizard.c, objnam.c, dungeon.c, stairs.c, do_wear.c, makemon.c and mkobj.c.
// The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright 1988, 1989, 1990, 1992, M. Stephenson
// Copyright (c) Derek S. Ray, 2015.
// Copyright (C) 1987, 1988, 1989 by Ken Arromdee
// Copyright (c) Robert Patrick Rankin, 2016.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) 2024 by Pasi Kallinen
// NetHack may be freely redistributed.  See license for details.

//! Potions (`potion.c`): what troubles the hero's senses, for how long,
//! drinking and dipping.
//! C: potion.c

use crate::action::eat::SICK_ALL;
use crate::command::{ECMD_CANCEL, ECMD_OK, ECMD_TIME};
use crate::dungeon::level::{RoomKind, Terrain};
use crate::end_of_game::{DelayedKiller, Killer};
use crate::game::{Game, ObjectId};
use crate::hero::attributes::TIMEOUT;
use crate::monster::traits::Creature;
use crate::object::erosion::{EF_GREASE, ErosionOutcome, ErosionType};
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::grammar::an;
use crate::tables::ids::*;

impl Game {
    /// The timeout of property `p`, as C's `HFoo & TIMEOUT`.
    pub fn intrinsic_timeout_of(&self, p: u8) -> i64 {
        self.hero.properties[p].intrinsic & TIMEOUT
    }

    /// Confuses the hero for `turns` turns, or 0 to stop it.
    /// C: potion.c:make_confused()
    pub fn make_confused(&mut self, turns: i64, talk: bool) {
        let old = self.hero.properties[CONFUSION].intrinsic;
        let talk = talk && !self.unaware();
        if turns == 0 && old != 0 && talk {
            let how = if self.hallucination() {
                "trippy"
            } else {
                "confused"
            };
            self.you_feel(&format!("less {how} now."));
        }
        if (turns != 0) != (old != 0) {
            self.display_state.update_status = true;
        }
        self.set_intrinsic_timeout(CONFUSION, turns);
    }

    /// Stuns the hero for `turns` turns, or 0 to stop it.
    /// C: potion.c:make_stunned()
    pub fn make_stunned(&mut self, turns: i64, talk: bool) {
        let old = self.hero.properties[STUNNED].intrinsic;
        let talk = talk && !self.unaware();
        if turns == 0 && old != 0 && talk {
            let how = if self.hallucination() {
                "less wobbly"
            } else {
                "a bit steadier"
            };
            self.you_feel(&format!("{how} now."));
        }
        if turns != 0 && old == 0 && talk {
            if self.hero.steed.is_some() {
                self.you("wobble in the saddle.");
            } else {
                let form = &self.monster_types[self.hero.current_species as usize];
                let verb = form.stagger("stagger");
                self.you(&format!("{verb}..."));
            }
        }
        if (turns != 0) != (old != 0) {
            self.display_state.update_status = true;
        }
        self.set_intrinsic_timeout(STUNNED, turns);
    }

    /// Blinds the hero for `turns` turns, or 0 to stop it.
    /// C: potion.c:make_blinded()
    pub fn make_blinded(&mut self, turns: i64, talk: bool) {
        let old = self.intrinsic_timeout_of(BLINDED);
        // What it would do, for a hero whose eyewear decides.
        let u_could_see = !self.blind();
        self.set_intrinsic_timeout(BLINDED, i64::from(turns != 0));
        let can_see_now = !self.blind();
        self.set_intrinsic_timeout(BLINDED, old);
        let talk = talk && !self.unaware();
        let hallucinating = self.hallucination();
        // How a change that changes nothing feels.
        let itch = |g: &mut Game, eyes: &str, vision: (&str, &str)| {
            let permanent =
                g.hero.properties[BLINDED].intrinsic & FROMOUTSIDE != 0 || g.hero.roleplay.blind;
            if permanent || !g.creature_type(Creature::Hero).has_eyes() {
                g.strange_feeling(None, None);
            } else if g
                .worn
                .blindfold
                .is_some_and(|b| g.objects.get(b).kind != LENSES)
            {
                let (eyes, verb) = g.eyes_that(eyes);
                g.your(&format!("{eyes} momentarily {verb}."));
            } else {
                let (verb, odd) = vision;
                let now = if hallucinating { odd } else { "normal" };
                g.your(&format!(
                    "vision seems to {verb} for a moment but is {now} now."
                ));
            }
        };
        if can_see_now && !u_could_see {
            if talk {
                if hallucinating {
                    self.print_message("Far out!  Everything is all cosmic again!");
                } else {
                    self.you("can see again.");
                }
            }
        } else if old != 0 && turns == 0 && talk {
            itch(self, "itch", ("brighten", "sadder"));
        }
        if u_could_see && !can_see_now {
            if talk {
                self.print_message(if hallucinating {
                    "Oh, bummer!  Everything is dark!  Help!"
                } else {
                    "A cloud of darkness falls upon you."
                });
            }
            // Before the hero goes blind, note what is under the ball & chain.
            if self.worn.ball.is_some() {
                self.remember_under_ball_and_chain(false);
            }
        } else if old == 0 && turns != 0 && talk {
            itch(self, "twitch", ("dim", "happier"));
        }
        self.set_intrinsic_timeout(BLINDED, turns);
        if u_could_see != can_see_now {
            self.toggle_blindness();
        }
    }

    /// What changes when the hero goes blind or can see again.
    /// C: potion.c:toggle_blindness()
    pub fn toggle_blindness(&mut self) {
        self.display_state.update_status = true;
        self.vision.full_recalc = true;
        self.recalculate_vision(0);
        let has = |g: &Game, p: u8| {
            let p = g.hero.properties[p];
            p.intrinsic != 0 || p.extrinsic != 0
        };
        let warning_blade =
            self.worn.weapon.is_some() && self.hero.properties[WARN_OF_MON].extrinsic & W_WEP != 0;
        if self.blind_telepathy() || has(self, INFRAVISION) || warning_blade {
            self.see_monsters();
        }
        // So that the message when it stops matches the last one.
        if warning_blade {
            self.warning_blade_glows(-1);
        }
        if !self.blind() {
            self.learn_unseen_inventory();
        }
    }

    /// Makes the hero hallucinate for `turns` turns, or 0 to stop it; or,
    /// with `mask`, gives or (`turns` 0) takes resistance to it by worn
    /// things. Whether it changed anything.
    /// C: potion.c:make_hallucinated()
    pub fn make_hallucinated(&mut self, turns: i64, talk: bool, mask: i64) -> bool {
        let old = self.hero.properties[HALLUC].intrinsic;
        let mut changed = false;
        let talk = talk && !self.unaware();
        let verb = if self.blind() { "feels" } else { "looks" };
        if mask != 0 {
            changed = old != 0;
            let result = &mut self.hero.properties[HALLUC_RES].extrinsic;
            if turns == 0 {
                *result |= mask;
            } else {
                *result &= !mask;
            }
        } else {
            if self.hero.properties[HALLUC_RES].extrinsic == 0 && (old != 0) != (turns != 0) {
                changed = true;
            }
            self.set_intrinsic_timeout(HALLUC, turns);
            if !changed && self.hero.properties[HALLUC].intrinsic == 0 && old != 0 && talk {
                if !self.creature_type(Creature::Hero).has_eyes() {
                    self.strange_feeling(None, None);
                } else if self.blind() {
                    let (eyes, itch) = self.eyes_that("itch");
                    self.your(&format!("{eyes} momentarily {itch}."));
                } else {
                    self.your("vision seems to flatten for a moment but is normal now.");
                }
            }
        }
        if changed {
            self.update_mimicked_food();
            if self.hero.swallowed {
                self.swallowed(false); // Redraw swallow display.
            } else {
                self.see_monsters();
                self.see_objects();
                self.see_traps();
            }
            self.update_inventory();
            self.display_state.update_status = true;
            if talk {
                self.print_message(&if turns == 0 {
                    format!("Everything {verb} SO boring now.")
                } else {
                    format!("Oh wow!  Everything {verb} so cosmic!")
                });
            }
        }
        changed
    }

    /// Deafens the hero for `turns` turns, or 0 to stop it.
    /// C: potion.c:make_deaf()
    pub fn make_deaf(&mut self, turns: i64, talk: bool) {
        let old = self.hero.properties[DEAF].intrinsic;
        let talk = talk && !self.unaware();
        self.set_intrinsic_timeout(DEAF, turns);
        if (turns != 0) != (old != 0) {
            self.display_state.update_status = true;
            if talk {
                self.you(if old != 0 && !self.deaf() {
                    "can hear again."
                } else {
                    "are unable to hear anything."
                });
            }
        }
    }

    /// Makes the hero's fingers slippery for `turns` turns, or 0 to stop
    /// it.
    /// C: potion.c:make_glib()
    pub fn make_glib(&mut self, turns: i64) {
        // UB-027: bug-compatible with C, which asks for a new status line
        // only when the fingers stay as they were.
        if self.glib() == (turns != 0) {
            self.display_state.update_status = true;
        }
        self.set_intrinsic_timeout(GLIB, turns);
        if self.worn.gloves.is_some() {
            self.update_inventory();
        }
    }

    /// The name of a monster there is not.
    /// C: do_name.c:bogusmon()
    pub fn bogus_monster_name(&mut self) -> String {
        self.bogus_monster_name_and_code().0
    }

    /// The name of a monster there is not, and the code in front of it for
    /// what kind of name it is, if any.
    /// C: do_name.c:bogusmon()
    fn bogus_monster_name_and_code(&mut self) -> (String, Option<u8>) {
        const MD_PAD_BOGONS: usize = 20;
        let name = self.random_text_line("bogusmon", MD_PAD_BOGONS, true);
        if name.is_empty() {
            return ("bogon".to_owned(), None);
        }
        match name.strip_prefix(['-', '_', '+', '|', '=']) {
            Some(rest) => (rest.to_owned(), Some(name.as_bytes()[0])),
            None => (name, None),
        }
    }

    /// Remembers that delayed death `prop` would be from `killer`.
    /// C: end.c:delayed_killer()
    pub fn delayed_killer(&mut self, prop: u8, killer: Killer) {
        self.free_killer(prop);
        self.loop_state.delayed_killers.push(DelayedKiller {
            property: prop,
            proper: matches!(killer, Killer::By(_)),
            name: killer.name().to_owned(),
        });
    }

    /// What delayed death `prop` would be from, if known.
    /// C: end.c:find_delayed_killer()
    pub fn delayed_killer_of(&self, prop: u8) -> Option<DelayedKiller> {
        self.loop_state
            .delayed_killers
            .iter()
            .find(|k| k.property == prop)
            .cloned()
    }

    /// Forgets the killer of delayed death `prop`.
    /// C: end.c:dealloc_killer()
    pub fn free_killer(&mut self, prop: u8) {
        self.loop_state
            .delayed_killers
            .retain(|k| k.property != prop);
    }

    /// The hero is turning to slime in `turns` turns, or no longer if 0.
    /// C: potion.c:make_slimed()
    pub fn make_slimed(&mut self, turns: i64, message: Option<&str>) {
        let was = self.hero.properties[SLIMED].intrinsic != 0;
        self.set_intrinsic_timeout(SLIMED, turns);
        if (turns != 0) != was {
            self.display_state.update_status = true;
            if let Some(message) = message {
                self.print_message(message);
            }
        }
        if self.hero.properties[SLIMED].intrinsic == 0 {
            self.free_killer(SLIMED);
            // Fake appearance is set late in turn-to-slime countdown.
            let hero = &mut self.hero;
            if hero.appearance_type == crate::monster::creation::APPEARANCE_MONSTER
                && hero.appearance == PM_GREEN_SLIME as u32
            {
                hero.appearance_type = crate::monster::creation::APPEARANCE_NOTHING;
                hero.appearance = 0;
            }
        }
    }

    /// Makes the hero sick from `cause` for `turns` turns, or 0 to cure
    /// sickness of kind `kind` (C `SICK_*`).
    /// C: potion.c:make_sick()
    pub fn make_sick(&mut self, turns: i64, cause: Option<&str>, talk: bool, kind: u32) {
        let old = self.hero.properties[SICK].intrinsic;
        if turns > 0 {
            if self.resists_sickness() {
                return;
            }
            if old == 0 {
                self.you_feel("deathly sick.");
            } else if talk {
                let how = if turns <= old / 2 { "much" } else { "even" };
                self.you_feel(&format!("{how} worse."));
            }
            self.set_intrinsic_timeout(SICK, turns);
            self.hero.sickness_type |= kind;
            self.display_state.update_status = true;
        } else if old != 0 && kind & self.hero.sickness_type != 0 {
            self.hero.sickness_type &= !kind;
            if self.hero.sickness_type != 0 {
                if talk {
                    self.you_feel("somewhat better.");
                }
                self.set_intrinsic_timeout(SICK, old * 2);
            } else {
                if talk {
                    self.you_feel("cured.  What a relief!");
                }
                self.hero.properties[SICK].intrinsic = 0;
            }
            self.display_state.update_status = true;
        }
        let known = self.delayed_killer_of(SICK).is_some();
        if self.hero.properties[SICK].intrinsic != 0 {
            self.exercise(A_CON, false);
            if turns != 0 || old == 0 || !known {
                let cause = cause.unwrap_or_default();
                let killer = if cause == crate::command::wizard_commands::INTRINSIC_COMMAND {
                    Killer::By(cause)
                } else {
                    Killer::An(cause)
                };
                self.delayed_killer(SICK, killer);
            }
        } else {
            self.free_killer(SICK);
        }
    }

    /// Makes the hero vomit in `turns` turns, or 0 to stop it.
    /// C: potion.c:make_vomiting()
    pub fn make_vomiting(&mut self, turns: i64, talk: bool) {
        let old = self.hero.properties[VOMITING].intrinsic;
        let talk = talk && !self.unaware();
        self.set_intrinsic_timeout(VOMITING, turns);
        self.display_state.update_status = true;
        if turns == 0 && old != 0 && talk {
            self.you_feel("much less nauseated now.");
        }
    }

    /// The hero turns to stone in `turns` turns because of `killer`, or no
    /// longer if 0, saying `msg`.
    /// C: potion.c:make_stoned()
    pub fn make_stoned(&mut self, turns: i64, msg: Option<&str>, killer: Option<Killer>) {
        let old = self.hero.properties[STONED].intrinsic;
        self.set_intrinsic_timeout(STONED, turns);
        if (turns != 0) != (old != 0) {
            self.display_state.update_status = true;
            if let Some(msg) = msg {
                self.print_message(msg);
            }
        }
        if self.hero.properties[STONED].intrinsic == 0 {
            self.free_killer(STONED);
        } else if old == 0
            && let Some(killer) = killer
        {
            self.delayed_killer(STONED, killer);
        }
    }

    /// A random monster's name, for a hallucinating hero.
    /// C: do_name.c:rndmonnam()
    pub fn random_monster_name(&mut self) -> String {
        self.random_monster_name_and_code().0
    }

    /// [`Game::random_monster_name`], with a made-up monster's name code.
    /// C: do_name.c:rndmonnam()
    pub fn random_monster_name_and_code(&mut self) -> (String, Option<u8>) {
        const BOGUSMONSIZE: i32 = 100;
        let name = loop {
            let name = self
                .rng
                .below_on_display_rng(i32::from(SPECIAL_PM) + BOGUSMONSIZE - i32::from(LOW_PM))
                + i32::from(LOW_PM);
            if name >= i32::from(SPECIAL_PM) {
                break name;
            }
            let monster_type = &self.monster_types[name as usize];
            if !monster_type.type_is_proper_name() && monster_type.generation_flags & G_NOGEN == 0 {
                break name;
            }
        };
        if name >= i32::from(SPECIAL_PM) {
            return self.bogus_monster_name_and_code();
        }
        let gender = self.rng.below_on_display_rng(2) as usize;
        let names = &self.monster_types[name as usize].names;
        let name = names[gender].or(names[2]).expect("a name");
        (name.to_owned(), None)
    }

    /// C: potion.c:self_invis_message()
    pub fn self_invisibility_message(&mut self) {
        let wow = if self.hallucination() {
            "Far out, man!  You"
        } else {
            "Gee!  All of a sudden, you"
        };
        let how = if self.see_invisible() {
            "can see right through yourself"
        } else {
            "can't see yourself"
        };
        self.print_message(&format!("{wow} {how}."));
    }
}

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
    /// Color `preferred`, or a silly one for a hallucinating hero.
    /// C: do_name.c:hcolor()
    pub fn hallucination_color(&mut self, preferred: Option<&'static str>) -> &'static str {
        match preferred {
            Some(color) if !self.hallucination() => color,
            _ => HCOLORS[self.rng.below_on_display_rng(HCOLORS.len() as i32) as usize],
        }
    }

    /// A random color.
    /// C: do_name.c:rndcolor()
    pub fn random_color(&mut self) -> &'static str {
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
        let k = self.rng.below(CLR_MAX);
        if self.hallucination() {
            self.hallucination_color(None)
        } else if k == NO_COLOR {
            "colorless"
        } else {
            COLORS[k as usize]
        }
    }

    /// Liquid `preferred`, or perhaps a silly one for a hallucinating hero.
    /// C: do_name.c:hliquid()
    pub fn hallucination_liquid(&mut self, preferred: &'static str) -> &'static str {
        if !self.hallucination() || self.program_state.game_over {
            return preferred;
        }
        let i = self.rng.below_on_display_rng(HLIQUIDS.len() as i32 + 1);
        HLIQUIDS.get(i as usize).copied().unwrap_or(preferred)
    }

    /// Changes the hero's alignment to `new`: a helm of opposite
    /// alignment going on (`helm_on`) or coming off.
    /// C: attrib.c:uchangealign()
    pub fn hero_change_alignment(&mut self, new: i8, helm_on: bool) {
        let old = self.hero.alignment.kind;
        self.hero.divine_protection = 0;
        self.display_state.update_status = true;
        self.hero.alignment.kind = new;
        let hallucinating = self.hallucination();
        let adjective = crate::dungeon::quest_text::alignment_text(new);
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
        self.display_state.update_status = true;
        let adjective = crate::dungeon::quest_text::alignment_text(new);
        let text = format!("permanently converted to {adjective}");
        self.live_log(crate::command::chronicle::LOG_ALIGNMENT, &text);
        self.hero.base_alignments[0] = new;
        // Worn helm of opposite alignment might block change.
        let blocked = self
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

    /// Adds `n` to the hero's alignment record.
    /// C: attrib.c:adjalign()
    pub fn adjust_alignment(&mut self, n: i32) {
        let align = &mut self.hero.alignment;
        let new = align.record.wrapping_add(n);
        if n < 0 {
            align.record = align.record.min(new);
            let abuse = align.abuse.wrapping_sub(n as u32);
            if abuse > align.abuse {
                align.abuse = abuse;
                self.enrage_erinyes(abuse);
            }
        } else if new > align.record {
            // C ALIGNLIM
            let limit = (10 + self.moves / 200) as i32;
            align.record = new.min(limit);
        }
    }

    /// The more the hero has abused their alignment, the fiercer erinyes are.
    /// C: mon.c:adj_erinys()
    pub(crate) fn enrage_erinyes(&mut self, abuse: u32) {
        let t = &mut self.monster_types[PM_ERINYS as usize];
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
        let mut attack = |index: usize, kind: i32, damage_type: i32| {
            t.attacks[index] = crate::tables::Attack {
                kind: kind as _,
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
        // Also adjust level and difficulty.
        t.level = (7 + abuse).min(50) as i8;
        t.difficulty = (10 + abuse / 3).min(25) as _;
    }

    /// Changes the hero's sex.
    /// C: polyself.c:change_sex()
    pub fn change_sex(&mut self) {
        // Some monsters are always of one sex and their sex can't be changed.
        let t = &self.monster_types[self.hero.current_species as usize];
        let polymorphed = self.hero_polymorphed();
        if !polymorphed || (!t.is_male() && !t.is_female() && !t.is_neuter()) {
            self.flags.female = !self.flags.female;
        }
        if polymorphed {
            self.hero.own_female = !self.hero.own_female; // Also change saved sex.
        }
        let name = &self.role.name;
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
        self.role_name = name.expect("a role name").to_owned();
        if !polymorphed {
            self.hero.current_species = self.hero.original_species;
        } else if self.hero.current_species == PM_AMOROUS_DEMON {
            self.flags.female = !self.flags.female;
            self.set_hero_as_monster();
        }
    }

    /// A hero who mimics gold does so as an orange while hallucinating.
    /// C: eat.c:eatmupdate()
    fn update_mimicked_food(&mut self) {
        if self.loop_state.after_move != Some(crate::game_loop::AfterMove::StopMimicking)
            || self.hero.appearance_type != crate::monster::creation::APPEARANCE_OBJECT
        {
            return;
        }
        let hallucinating = self.hallucination();
        let (message, appearance) = match self.hero.appearance as i16 {
            // Revert from hallucinatory to "normal" mimicking.
            ORANGE if !hallucinating => ("You now prefer mimicking yourself.", GOLD_PIECE),
            GOLD_PIECE if hallucinating => ("Your rind escaped intact.", ORANGE),
            _ => return,
        };
        // Replace end-of-mimicking message, and update current image.
        self.loop_state.can_move_message = Some(message.to_owned());
        self.hero.appearance = appearance as u32;
        let hero = self.hero.position;
        self.update_location(hero.x, hero.y);
    }

    /// The hero starts to levitate.
    /// C: trap.c:float_up()
    pub fn float_up(&mut self) {
        self.display_state.update_status = true;
        if self.hero.trap_turns != 0 {
            self.trap_holds_floating_hero();
            // When still trapped, float_vs_flight() below will block
            // levitation.
        } else if self.hero.underwater {
            self.spot_effects(true);
        } else if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            if self.monster_type_of(engulfer).is_animal() {
                let hero = self.hero.position;
                let surface = self.surface(hero.x, hero.y);
                self.you(&format!("float away from the {surface}."));
            } else {
                let name = self.monster_name(engulfer);
                self.you(&format!("spiral up into {name}."));
            }
        } else if self.hallucination() {
            self.print_message("Up, up, and awaaaay!  You're walking on air!");
        } else if self.topology.is_named(self.hero.level, "air") {
            self.you("gain control over your movements.");
        } else {
            self.you("start to float in the air!");
        }
        if let Some(steed) = self.hero.steed {
            let t = self.monster_type_of(steed);
            if !t.is_floater() && !t.is_flyer() {
                if self.levitates_at_will() {
                    let name = self.monster_name_upper(steed);
                    self.print_message(&format!("{name} magically floats up!"));
                } else {
                    let name = self.monster_name(steed);
                    self.you(&format!("cannot stay on {name}."));
                    self.dismount(crate::monster::death::DismountReason::Generic);
                }
            }
        }
        if self.flying() {
            self.you("are no longer able to control your flight.");
        }
        self.float_vs_flight();
        self.encumbrance_message();
    }

    /// The hero, held by a trap, starts to levitate.
    /// C: trap.c:float_up()
    fn trap_holds_floating_hero(&mut self) {
        use crate::dungeon::trap::{TT_BURIEDBALL, TT_INFLOOR, TT_LAVA, TT_PIT};
        use crate::object::names::body_parts::LEG;
        let leg = self.body_part(LEG);
        match self.hero.trap_type {
            TT_PIT => {
                self.free_hero_from_trap(false);
                let pit = self.trap_name(PIT as u8, false);
                self.you(&format!("float up, out of the {pit}!"));
                self.vision.full_recalc = true; // Vision limits change.
                let hero = self.hero.position;
                self.fill_pit(hero.x, hero.y);
            }
            // Molten or solidified lava.
            TT_LAVA | TT_INFLOOR => {
                let legs = crate::command::item_actions::plural(leg);
                self.your(&format!(
                    "body pulls upward, but your {legs} are still stuck."
                ));
            }
            TT_BURIEDBALL => {
                // Tethered.
                let at =
                    self.buried_ball_near(self.hero.position)
                        .map_or(self.hero.position, |ball| {
                            let o = self.objects.get(ball);
                            crate::dungeon::level::Coord { x: o.x, y: o.y }
                        });
                let what = if self.terrain_at(at.x, at.y).is_room() {
                    "floor"
                } else {
                    "ground"
                };
                self.you(&format!(
                    "feel lighter, but your {leg} is still chained to the {what}."
                ));
            }
            // C compares the kind of hold with a kind of trap here, which it
            // never is, so a web counts as a bear trap (UB-052,
            // bug-compatible with C).
            _ => self.you(&format!(
                "float up slightly, but your {leg} is still stuck."
            )),
        }
    }

    /// The hero stops levitating from sources `intrinsic_mask` (intrinsic) and
    /// `extrinsic_mask` (extrinsic): whether the hero came down.
    /// C: trap.c:float_down()
    pub fn float_down(&mut self, intrinsic_mask: i64, extrinsic_mask: i64) -> bool {
        use crate::dungeon::trap::{TT_BEARTRAP, TT_BURIEDBALL, TT_LAVA, TT_WEB, is_hole, is_pit};
        use crate::monster::movement::NO_TRAP_FLAGS;
        self.hero.properties[LEVITATION].intrinsic &= !intrinsic_mask;
        self.hero.properties[LEVITATION].extrinsic &= !extrinsic_mask;
        if self.levitation() {
            return false; // Maybe another ring/potion/boots.
        }
        if self.hero.properties[LEVITATION].blocked != 0 {
            // If blocked by terrain, we haven't actually been levitating so we
            // don't give any end-of-levitation feedback or side-effects, but if
            // blocking is solely due to being trapped in/on floor, do give some
            // feedback but skip other float_down() effects.
            let trapped = self.hero.properties[LEVITATION].blocked == I_SPECIAL;
            self.float_vs_flight();
            if trapped && self.hero.trap_turns != 0 {
                let what = match self.hero.trap_type {
                    TT_BEARTRAP => "trap's jaws",
                    TT_WEB => "web",
                    TT_BURIEDBALL => "chain",
                    TT_LAVA => "lava",
                    _ => "ground",
                };
                self.you(&format!(
                    "are no longer trying to float up from the {what}."
                ));
            }
            self.encumbrance_message(); // Carrying capacity might have changed.
            return false;
        }
        self.display_state.update_status = true;
        self.set_multi_turn(0); // Stop running or resting.
        if self.hero.properties[FLYING].blocked != 0 {
            // Controlled flight no longer overridden by levitation.
            self.float_vs_flight();
            if self.flying() {
                self.you("have stopped levitating and are now flying.");
                self.encumbrance_message();
                return true;
            }
        }
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            let how = if self.monster_type_of(engulfer).digests() {
                "swallowed"
            } else {
                "engulfed"
            };
            self.you(&format!("float down, but you are still {how}."));
            self.encumbrance_message();
            return true;
        }
        // The ball pulls the hero into what it hangs over.
        let ball_place = self
            .worn
            .ball
            .filter(|&ball| !self.carried(ball))
            .map(|ball| {
                let o = self.objects.get(ball);
                crate::dungeon::level::Coord { x: o.x, y: o.y }
            })
            .filter(|at| self.monster_at_position(at.x, at.y).is_none());
        let mut trap = None;
        if let Some(at) = ball_place {
            let pool = self.is_pool(at.x, at.y);
            if !pool {
                trap = self.trap_at(at);
            }
            let hole = trap.is_some_and(|t| {
                let kind = i32::from(self.level.traps[t].kind);
                is_pit(kind) || is_hole(kind)
            });
            if pool || hole {
                let hero = self.hero.position;
                self.hero.previous_x = hero.x;
                self.hero.previous_y = hero.y;
                self.hero.position = at;
                if let Some(chain) = self.worn.chain {
                    self.move_object(chain, at.x, at.y);
                }
                self.update_location(hero.x, hero.y);
                self.vision.full_recalc = true; // In case the hero moved.
            }
        }
        let mut told = false;
        // Check for falling into pool - added by GAN 10/20/86.
        if !self.flying() {
            if let Some(holder) = self.hero.stuck_to.filter(|_| !self.hero.swallowed) {
                let name = self.monster_name(holder);
                if self.creature_type(Creature::Hero).sticks() {
                    self.you(&format!("aren't able to maintain your hold on {name}."));
                } else {
                    self.print_message(&format!("Startled, {name} can no longer hold you!"));
                }
                self.set_hero_stuck_to(None);
            }
            // Kludge alert: drown() and lava_effects() print various messages
            // almost every time they're called which conflict with the "fall
            // into" message below. Thus, we want to avoid printing confusing,
            // duplicate or out-of-order messages. Use knowledge of the two
            // routines as a hack.
            let hero = self.hero.position;
            if self.is_pool(hero.x, hero.y)
                && !self.water_walking()
                && !self.swimming()
                && !self.hero.underwater
            {
                told = self.hero_enters_water();
            }
            let hero = self.hero.position;
            if self.is_lava(hero.x, hero.y) && self.instance_flags.in_lava_effects == 0 {
                self.lava_burns_hero();
                told = true;
            }
        }
        if trap.is_none() {
            trap = self.trap_at(self.hero.position);
            self.hero_lands(trap, told, extrinsic_mask);
        }
        self.encumbrance_message();
        // Levelport might be triggered by trap.
        let level = self.hero.level;
        if let Some(trap) = trap {
            let kind = i32::from(self.level.traps[trap].kind);
            let inert = kind == STATUE_TRAP
                || (is_hole(kind)
                    && (!self.can_fall_through(level) || self.hero.stuck_to.is_some()));
            if !inert && self.hero.trap_turns == 0 {
                self.trigger_trap(trap, NO_TRAP_FLAGS);
            }
        }
        let here = self.hero.level;
        if !self.is_air_plane(here)
            && !self.is_water_plane(here)
            && !self.hero.swallowed
            // Falling through trap door calls goto_level, and goto_level does
            // its own pickup() call.
            && here == level
        {
            self.pickup(1);
        }
        true
    }

    /// Tells how the hero comes down, perhaps onto `trap`, unless what
    /// happened was `told`.
    /// C: trap.c:float_down()
    fn hero_lands(&mut self, trap: Option<usize>, told: bool, extrinsic_mask: i64) {
        let level = self.hero.level;
        if self.is_air_plane(level) {
            self.you("begin to tumble in place.");
            return;
        }
        if told {
            return;
        }
        if self.is_water_plane(level) {
            self.you_feel("heavier.");
            return;
        }
        // Being in water was told of already, and getting off a steed tells its
        // own story.
        if self.hero.underwater || extrinsic_mask & W_SADDLE != 0 {
            return;
        }
        let hallucinating = self.hallucination();
        let hero = self.hero.position;
        if self.sokoban_rules() && trap.is_some() {
            // Justification elsewhere for Sokoban traps is based on air
            // currents. This is consistent with that. The unexpected additional
            // force of the air currents once levitation ceases knocks you off
            // your feet.
            if hallucinating {
                self.print_message("Bummer!  You've crashed.");
            } else {
                self.you("fall over.");
            }
            let damage = self.rng.roll(2);
            self.lose_hit_points(damage, crate::end_of_game::Killer::By("dangerous winds"));
            if self.hero.steed.is_some() {
                self.dismount(crate::monster::death::DismountReason::Fell);
            }
            self.self_touch_as("As you fall, you");
        } else if self.hero.steed.is_some_and(|steed| {
            let t = self.monster_type_of(steed);
            t.is_floater() || t.is_flyer()
        }) {
            self.you("settle more firmly in the saddle.");
        } else if hallucinating {
            let what = if self.is_pool(hero.x, hero.y) {
                "splashed down"
            } else {
                "hit the ground"
            };
            self.print_message(&format!("Bummer!  You've {what}."));
        } else {
            let what = self.surface(hero.x, hero.y);
            self.you(&format!("float gently to the {what}."));
        }
    }

    /// The hero loses `n` hit points to `killer`.
    /// C: hack.c:losehp()
    pub fn lose_hit_points<'a>(
        &mut self,
        n: i32,
        killer: impl Into<crate::end_of_game::Killer<'a>>,
    ) {
        self.display_state.update_status = true;
        self.end_running(true);
        if self.hero_polymorphed() {
            let hero = &mut self.hero;
            hero.polymorph_hit_points -= n;
            hero.polymorph_max_hit_points =
                hero.polymorph_max_hit_points.max(hero.polymorph_hit_points);
            self.show_damage(n);
            let hero = &mut self.hero;
            if hero.polymorph_hit_points < 1 {
                self.return_to_own_form();
            } else if n > 0
                && self.hero.polymorph_hit_points * 10 < self.hero.polymorph_max_hit_points
                && self.unchanging()
            {
                self.maybe_wail();
            }
            return;
        }
        self.hero.hit_points -= n;
        self.show_damage(n);
        self.hero.max_hit_points = self.hero.max_hit_points.max(self.hero.hit_points);
        if self.hero.hit_points < 1 {
            self.urgent_message("You die...");
            self.hero_dies(crate::end_of_game::Death::Died, killer.into());
        } else if n > 0 && self.hero.hit_points * 10 < self.hero.max_hit_points {
            self.maybe_wail();
        }
    }

    /// Warns a hero who is nearly dead.
    /// C: hack.c:maybe_wail()
    fn maybe_wail(&mut self) {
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
        if self.moves <= self.loop_state.wail_message_turn + 50 {
            return;
        }
        self.loop_state.wail_message_turn = self.moves;
        let role = self.role.species;
        let namesake = role == PM_WIZARD || role == PM_VALKYRIE;
        let last = self.hero.hit_points == 1;
        if namesake || self.race.species == PM_ELF {
            let who = if namesake {
                self.role.name.male.unwrap_or_default()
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
    pub fn learn_unseen_inventory(&mut self) {
        if self.blind() {
            return;
        }
        let cleric = self.role.species == PM_CLERIC;
        let archeologist = self.role.species == PM_ARCHEOLOGIST;
        let mut updated = false;
        for object in self.objects.object_chain(self.inventory) {
            let o = self.objects.get(object);
            if o.description_known
                && (o.buc_known || !cleric)
                && (o.class != SCROLL_CLASS || !archeologist)
            {
                continue;
            }
            updated = true;
            self.object_name(object);
            self.add_to_inventory_core2(object);
        }
        if updated {
            self.update_inventory();
        }
    }
}

/// How a potion's effects showed; C keeps these in `gp.potion_nothing`
/// and `gp.potion_unkn`.
#[derive(Clone, Copy, Debug, Default)]
struct PotionFeedback {
    /// Nothing much happened.
    nothing: i32,
    /// The effect did not say what the potion is.
    /// C: gp.potion_unkn
    unidentified: i32,
}

/// Which potion to drink or dip into.
/// C: potion.c:drink_ok()
fn drink_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        None if game.loop_state.allow_other_choice => ObjectSuitability::ExcludeNoninvent,
        Some(o) if game.objects.get(o).class == POTION_CLASS => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Exclude,
    }
}

/// What to dip.
/// C: potion.c:dip_ok()
fn dip_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        None => ObjectSuitability::Downplay,
        Some(o) if game.objects.get(o).class == COIN_CLASS => ObjectSuitability::Exclude,
        Some(o) if game.inaccessible_equipment(o, false) => ObjectSuitability::ExcludeInaccess,
        Some(_) => ObjectSuitability::Suggest,
    }
}

/// What to dip where there is water to wash hands in.
/// C: potion.c:dip_hands_ok()
fn dip_hands_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    if object.is_none() && game.glib() && game.can_reach_floor(false) {
        return ObjectSuitability::Suggest;
    }
    dip_ok(game, object)
}

// Drinking.
impl Game {
    /// The timeout of property `p` with `increase` more turns.
    fn intrinsic_timeout_plus(&self, p: u8, increase: i32) -> i64 {
        (self.intrinsic_timeout_of(p) + i64::from(increase)).clamp(0, TIMEOUT)
    }

    /// The `q` command.
    /// C: potion.c:dodrink()
    pub fn drink_command(&mut self) -> i32 {
        if self.hero.properties[STRANGLED].intrinsic != 0 {
            self.print_message("If you can't breathe air, how can you drink liquid?");
            return ECMD_OK;
        }
        self.loop_state.allow_other_choice = false;
        if !self.instance_flags.menu_requested {
            let here = self.terrain_at(self.hero.position.x, self.hero.position.y);
            // Is there a fountain to drink from here? Or a kitchen sink? Not as
            // low as floor level but similar restrictions apply.
            if here == Terrain::Fountain && self.can_reach_floor(false) {
                if self.y_n("Drink from the fountain?") == b'y' {
                    self.drink_from_fountain();
                    return ECMD_TIME;
                }
                self.loop_state.allow_other_choice = true;
            }
            if here == Terrain::Sink && self.can_reach_floor(false) {
                if self.y_n("Drink from the sink?") == b'y' {
                    self.drink_from_sink();
                    return ECMD_TIME;
                }
                self.loop_state.allow_other_choice = true;
            }
            // Or are you surrounded by water?
            if self.underwater() && !self.hero.swallowed {
                if self.y_n("Drink the water around you?") == b'y' {
                    self.print_message("Do you know what lives in this water?");
                    return ECMD_TIME;
                }
                self.loop_state.allow_other_choice = true;
            }
        }
        let chosen = self.get_object("drink", drink_ok, false, false);
        self.loop_state.allow_other_choice = false;
        let Some(Chosen::Object(mut object)) = chosen else {
            return ECMD_CANCEL;
        };
        if self.objects.get(object).worn_mask != 0 {
            if self.objects.get(object).quantity > 1 {
                object = self.split_object(object, 1);
                self.objects.get_mut(object).worn_mask = 0;
            } else {
                self.remove_worn_item(object);
            }
        }
        self.objects.get_mut(object).in_use = true;
        let object_type = self.objects.get(object).kind;
        let occupant = match self.object_types.description(object_type as usize) {
            Some("milky") => Some(PM_GHOST),
            Some("smoky") => Some(PM_DJINNI),
            _ => None,
        };
        if let Some(species) = occupant {
            const G_GONE: u8 = 0x03;
            let v = &self.monster_vitals[species as usize];
            let chance = 13 + 2 * i32::from(v.born);
            if v.flags & G_GONE == 0 && self.rng.below(chance) == 0 {
                if species == PM_GHOST {
                    self.ghost_appears();
                } else {
                    self.djinni_appears(object);
                }
                self.use_up(object);
                return ECMD_TIME;
            }
        }
        self.drink_potion(object)
    }

    /// The hero drinks potion `object`.
    /// C: potion.c:dopotion()
    pub fn drink_potion(&mut self, object: ObjectId) -> i32 {
        self.objects.get_mut(object).in_use = true;
        let mut feedback = PotionFeedback::default();
        if self.potion_effects(object, &mut feedback) {
            return ECMD_TIME; // Nothing detected.
        }
        if feedback.nothing != 0 {
            feedback.unidentified += 1;
            let how = if self.hallucination() {
                "normal"
            } else {
                "peculiar"
            };
            self.you(&format!(
                "have a {how} feeling for a moment, then it passes."
            ));
        }
        let o = self.objects.get(object);
        let object_type = o.kind;
        if o.description_known && !self.object_types.types[object_type as usize].name_known {
            if feedback.unidentified == 0 {
                self.make_known(object_type);
                self.more_experienced(0, 10);
            } else {
                self.try_call(object);
            }
        }
        self.use_up(object);
        ECMD_TIME
    }

    /// What spell `object`, which works as a potion does, does to the hero.
    pub fn spell_potion(&mut self, object: ObjectId) {
        self.potion_effects(object, &mut PotionFeedback::default());
    }

    /// What potion (or spell) `object` does to the hero: whether that used it
    /// up already, having found nothing to detect.
    /// C: potion.c:peffects()
    /// C: potion.c:peffect_enlightenment()
    /// C: potion.c:peffect_sleeping()
    /// C: potion.c:peffect_monster_detection()
    /// C: potion.c:peffect_object_detection()
    /// C: potion.c:peffect_confusion()
    /// C: potion.c:peffect_blindness()
    /// C: potion.c:peffect_healing()
    /// C: potion.c:peffect_extra_healing()
    /// C: potion.c:peffect_full_healing()
    /// C: potion.c:peffect_oil()
    /// C: potion.c:peffect_acid()
    /// C: potion.c:peffect_polymorph()
    fn potion_effects(&mut self, object: ObjectId, feedback: &mut PotionFeedback) -> bool {
        let o = self.objects.get(object);
        let (cursed, blessed) = (o.cursed, o.blessed);
        let blessing = self.blessing_sign(object);
        match o.kind {
            POT_RESTORE_ABILITY | SPE_RESTORE_ABILITY => {
                self.potion_effect_restore_ability(object, feedback)
            }
            POT_HALLUCINATION => self.potion_effect_hallucination(object, feedback),
            POT_WATER => self.potion_effect_water(object, feedback),
            POT_BOOZE => self.potion_effect_booze(object, feedback),
            POT_ENLIGHTENMENT => {
                if cursed {
                    feedback.unidentified += 1;
                    self.you("have an uneasy feeling...");
                    self.exercise(A_WIS, false);
                } else {
                    if blessed {
                        self.adjust_attribute(A_INT, 1, 0);
                        self.adjust_attribute(A_WIS, 1, 0);
                    }
                    self.hero_gains_insight();
                }
            }
            POT_INVISIBILITY | SPE_INVISIBILITY => {
                self.potion_effect_invisibility(object, feedback)
            }
            POT_SEE_INVISIBLE | POT_FRUIT_JUICE => {
                self.potion_effect_see_invisible(object, feedback)
            }
            POT_PARALYSIS => self.potion_effect_paralysis(blessing),
            POT_SLEEPING => {
                if self.has_property(SLEEP_RES) || self.hero.properties[FREE_ACTION].extrinsic != 0
                {
                    self.monsters_notice_resistance(crate::tables::ids::M_SEEN_SLEEP);
                    self.you("yawn.");
                } else {
                    self.you("suddenly fall asleep!");
                    self.monsters_forget_resistance(crate::tables::ids::M_SEEN_SLEEP);
                    let n = self.rng.range(10, 25 - 12 * blessing);
                    self.fall_asleep(-n, true);
                }
            }
            POT_MONSTER_DETECTION | SPE_DETECT_MONSTERS => {
                return self.potion_effect_monster_detection(object, feedback);
            }
            POT_OBJECT_DETECTION | SPE_DETECT_TREASURE => {
                if self.detect_objects(Some(object), 0) {
                    return true; // Nothing detected.
                }
                self.exercise(A_WIS, true);
            }
            POT_SICKNESS => self.potion_effect_sickness(object),
            POT_CONFUSION => {
                if self.confusion() {
                    feedback.nothing += 1;
                } else if self.hallucination() {
                    self.print_message("What a trippy feeling!");
                    feedback.unidentified += 1;
                } else {
                    self.print_message("Huh, What?  Where am I?");
                }
                let n = self.rng.range(7, 16 - 8 * blessing);
                let n = self.intrinsic_timeout_plus(CONFUSION, n);
                self.make_confused(n, false);
            }
            POT_GAIN_ABILITY => self.potion_effect_gain_ability(cursed, blessed, feedback),
            POT_SPEED | SPE_HASTE_SELF => self.potion_effect_speed(object, feedback),
            POT_BLINDNESS => {
                let p = self.hero.properties[BLINDED];
                if self.blind() || ((p.intrinsic != 0 || p.extrinsic != 0) && p.blocked != 0) {
                    feedback.nothing += 1;
                }
                let n = self.rng.range(200, 250 - 125 * blessing);
                let n = self.intrinsic_timeout_plus(BLINDED, n);
                let talk = !self.blind();
                self.make_blinded(n, talk);
            }
            POT_GAIN_LEVEL => self.potion_effect_gain_level(cursed, blessed, feedback),
            POT_HEALING => {
                self.you_feel("better.");
                let n = 8 + self.rng.dice(4 + 2 * blessing, 4);
                self.heal_up(n, i32::from(!cursed), blessed, !cursed);
                self.exercise(A_CON, true);
            }
            POT_EXTRA_HEALING => {
                self.you_feel("much better.");
                let n = 16 + self.rng.dice(4 + 2 * blessing, 8);
                let extra_max = if blessed {
                    5
                } else if !cursed {
                    2
                } else {
                    0
                };
                self.heal_up(n, extra_max, !cursed, true);
                self.make_hallucinated(0, true, 0);
                self.exercise(A_CON, true);
                self.exercise(A_STR, true);
                if blessed && self.hero.steed.is_none() {
                    self.heal_legs(0);
                }
            }
            POT_FULL_HEALING => {
                self.you_feel("completely healed.");
                self.heal_up(400, 4 + 4 * blessing, !cursed, true);
                if blessed && self.hero.experience_level < self.hero.max_experience_level {
                    self.hero.max_experience_level -= 1;
                    self.gain_experience_level(false);
                }
                self.make_hallucinated(0, true, 0);
                self.exercise(A_STR, true);
                self.exercise(A_CON, true);
                if blessed || (!cursed && self.hero.steed.is_none()) {
                    self.heal_legs(0);
                }
            }
            POT_LEVITATION | SPE_LEVITATION => {
                self.potion_effect_levitation(cursed, blessed, feedback)
            }
            POT_GAIN_ENERGY => self.potion_effect_gain_energy(cursed, blessed),
            POT_OIL => {
                let refreshing = self.objects.get(object).lit
                    && self.monster_types[self.hero.current_species as usize].likes_fire();
                if refreshing {
                    self.print_message("Ahh, a refreshing drink.");
                    self.burn_away_slime();
                } else if self.objects.get(object).lit {
                    let face = self.body_part(crate::object::names::body_parts::FACE);
                    self.you(&format!("burn your {face}."));
                    let vulnerable = !self.has_property(FIRE_RES) || self.has_property(COLD_RES);
                    let damage = self.rng.dice(if vulnerable { 4 } else { 2 }, 4);
                    self.lose_hit_points(
                        damage,
                        crate::end_of_game::Killer::By("quaffing a burning potion of oil"),
                    );
                    self.burn_away_slime();
                } else if cursed {
                    self.print_message("This tastes like castor oil.");
                } else {
                    self.print_message("That was smooth!");
                }
                self.exercise(A_WIS, refreshing);
            }
            POT_ACID => {
                if self.has_property(ACID_RES) {
                    let how = if self.hallucination() {
                        "tangy"
                    } else {
                        "sour"
                    };
                    self.print_message(&format!("This tastes {how}."));
                } else {
                    let how = if blessed {
                        " a little"
                    } else if cursed {
                        " a lot"
                    } else {
                        " like acid"
                    };
                    self.print_message(&format!("This burns{how}!"));
                    let (n, sides) = (1 + i32::from(cursed), if blessed { 4 } else { 8 });
                    let damage = self.rng.dice(n, sides);
                    let damage = self.maybe_half_physical_damage(damage);
                    self.lose_hit_points(damage, "potion of acid");
                    self.exercise(A_CON, false);
                }
                if self.hero.properties[STONED].intrinsic != 0 {
                    self.fix_petrification();
                }
                feedback.unidentified += 1;
            }
            POT_POLYMORPH => {
                let how = if self.hallucination() {
                    "normal"
                } else {
                    "strange"
                };
                self.you_feel(&format!("a little {how}."));
                if !self.unchanging() {
                    let changed = |g: &Self| g.hero.current_species != g.hero.original_species;
                    let options = crate::hero::polymorph::PolymorphOptions::default();
                    if !blessed || changed(self) {
                        self.polymorph_hero(options);
                    } else {
                        self.polymorph_hero(crate::hero::polymorph::PolymorphOptions {
                            controlled: true,
                            low_control: true,
                            ..options
                        });
                        if self.hero.polymorph_turns_left != 0 && changed(self) {
                            // C's min() macro draws again for its result
                            // (UB-044, bug-compatible with C).
                            let limit = self.rng.below(15) + 10;
                            if self.hero.polymorph_turns_left >= limit {
                                self.hero.polymorph_turns_left = self.rng.below(15) + 10;
                            }
                        }
                    }
                }
            }
            object_type => panic!("What a funny potion! ({object_type})"),
        }
        false
    }

    /// C: potion.c:peffect_restore_ability()
    fn potion_effect_restore_ability(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        feedback.unidentified += 1;
        let o = self.objects.get(object);
        let (cursed, blessed, potion) = (o.cursed, o.blessed, o.kind == POT_RESTORE_ABILITY);
        if cursed {
            self.print_message("Ulch!  This makes you feel mediocre!");
            return;
        }
        let how = if !blessed {
            "good"
        } else if self.unfixable_trouble_count(false) != 0 {
            "better"
        } else {
            "great"
        };
        self.print_message(&format!("Wow!  This makes you feel {how}!"));
        let mut i = self.rng.below(A_MAX as i32) as usize;
        for _ in 0..A_MAX {
            let limit = self.hero.attribute_max.values[i];
            if self.hero.attributes.values[i] < limit {
                self.hero.attributes.values[i] = limit;
                self.hero.attribute_exercise.values[i] =
                    self.hero.attribute_exercise.values[i].max(0);
                self.display_state.update_status = true;
                if !blessed {
                    break;
                }
            }
            i = (i + 1) % A_MAX;
        }
        if potion {
            while self.hero.experience_level < self.hero.max_experience_level {
                self.gain_experience_level(false);
                if !blessed {
                    break;
                }
            }
        }
    }

    /// How many troubles the hero has that restoring ability (or, with
    /// `is_horn`, a unicorn horn) does not help with.
    /// C: apply.c:unfixable_trouble_count()
    pub fn unfixable_trouble_count(&self, is_horn: bool) -> i32 {
        let has = |p: u8| self.has_property(p);
        // A horn only helps with what is timed.
        let unhelped = |p: u8, has: bool| {
            has && (!is_horn || self.hero.properties[p].intrinsic & !TIMEOUT != 0)
        };
        [
            has(STONED),
            has(SLIMED),
            has(STRANGLED),
            self.hero.attribute_temporary.values[A_DEX] < 0 && has(WOUNDED_LEGS),
            self.hero.attribute_temporary.values[A_STR] < 0 && self.hero.hunger_state >= WEAK,
            unhelped(SICK, has(SICK)),
            unhelped(STUNNED, self.stunned()),
            unhelped(CONFUSION, self.confusion()),
            unhelped(HALLUC, self.hallucination()),
            unhelped(VOMITING, has(VOMITING)),
            unhelped(DEAF, self.deaf()),
        ]
        .into_iter()
        .filter(|&t| t)
        .count() as i32
    }

    /// C: potion.c:peffect_hallucination()
    fn potion_effect_hallucination(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        if self.hero.properties[HALLUC_RES].extrinsic != 0 {
            feedback.nothing += 1;
            return;
        }
        if self.hallucination() {
            feedback.nothing += 1;
        }
        let o = self.objects.get(object);
        let (cursed, blessed) = (o.cursed, o.blessed);
        let blessing = self.blessing_sign(object);
        let n = self.rng.range(200, 600 - 300 * blessing);
        let n = self.intrinsic_timeout_plus(HALLUC, n);
        self.make_hallucinated(n, true, 0);
        if (blessed && self.rng.below(3) == 0) || (!cursed && self.rng.below(6) == 0) {
            self.you("perceive yourself...");
            self.show_messages();
            self.show_enlightenment(
                false,
                true,
                crate::command::enlightenment::LookedAt::Playing,
            );
            self.your("awareness re-normalizes.");
            self.exercise(A_WIS, true);
        }
    }

    /// The hero gets to know themself.
    /// C: zap.c:do_enlightenment_effect()
    pub(crate) fn hero_gains_insight(&mut self) {
        self.you_feel("self-knowledgeable...");
        self.show_messages();
        self.show_enlightenment(
            false,
            true,
            crate::command::enlightenment::LookedAt::Playing,
        );
        self.print_message_the("feeling subsides.");
        self.exercise(A_WIS, true);
    }

    /// Detects monsters with potion or spell `object`: whether that found none,
    /// which used it up.
    /// C: potion.c:peffect_monster_detection()
    fn potion_effect_monster_detection(
        &mut self,
        object: ObjectId,
        feedback: &mut PotionFeedback,
    ) -> bool {
        let o = self.objects.get(object);
        if o.blessed {
            let book = o.class == SPBOOK_CLASS;
            if self.detect_monsters() {
                feedback.nothing += 1;
            }
            feedback.unidentified += 1;
            // After a while, repeated uses become less effective.
            let more = if self.hero.properties[DETECT_MONSTERS].intrinsic & TIMEOUT >= 300 {
                1
            } else if book {
                self.rng.range(40, 21)
            } else {
                self.rng.below(100) + 100
            };
            self.increment_intrinsic_timeout(DETECT_MONSTERS, i64::from(more));
            for x in 1..crate::dungeon::level::COLNO as i16 {
                for y in 0..crate::dungeon::level::ROWNO as i16 {
                    self.unmap_invisible(x, y);
                    if self.monster_at_position(x, y).is_some() {
                        feedback.unidentified = 0;
                    }
                }
            }
            // If swallowed or underwater, fall through to uncursed case.
            if !self.hero.swallowed && !self.underwater() {
                self.see_monsters();
                if feedback.unidentified != 0 {
                    self.you_feel("lonely.");
                }
                return false;
            }
        }
        if self.detect_monsters_on_level(Some(object), 0) {
            return true; // Nothing detected.
        }
        self.exercise(A_WIS, true);
        false
    }

    /// C: potion.c:peffect_water()
    fn potion_effect_water(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        let o = self.objects.get(object);
        let (cursed, blessed) = (o.cursed, o.blessed);
        if !blessed && !cursed {
            let water = self.hallucination_liquid("water");
            self.print_message(&format!("This tastes like {water}."));
            self.hero.nutrition += self.rng.roll(10);
            self.update_hunger_state(false);
            return;
        }
        feedback.unidentified += 1;
        let lycanthropy = self.hero.lycanthropy;
        let is_lycanthrope = lycanthropy >= LOW_PM;
        let align = self.hero.alignment.kind;
        let you = self.monster_types[self.hero.current_species as usize];
        if align < 0 || you.hates_blessings() || self.hero_is_shifted_vampire() {
            if blessed {
                let acid = self.hallucination_liquid("acid");
                self.print_message(&format!("This burns like {acid}!"));
                self.exercise(A_CON, false);
                if is_lycanthrope {
                    let kind = self.monster_types[lycanthropy as usize].names
                        [crate::monster::monster_type::NEUTRAL as usize]
                        .expect("a werecreature's name");
                    let kind = crate::command::item_actions::plural(kind);
                    self.your(&format!("affinity to {kind} disappears!"));
                    if self.hero.current_species == lycanthropy {
                        self.hero_turns_back(false);
                    }
                    self.set_hero_lycanthropy(NON_PM); // Cure lycanthropy.
                }
                let damage = self.rng.dice(2, 6);
                let damage = self.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, "potion of holy water");
            } else {
                self.you_feel("quite proud of yourself.");
                let n = self.rng.dice(2, 6);
                self.heal_up(n, 0, false, false);
                if is_lycanthrope && !self.hero_polymorphed() {
                    self.hero_turns_beast();
                }
                self.exercise(A_CON, true);
            }
        } else if blessed {
            self.you_feel("full of awe.");
            self.make_sick(0, None, true, SICK_ALL);
            self.exercise(A_WIS, true);
            self.exercise(A_CON, true);
            if is_lycanthrope {
                self.hero_turns_back(true); // "Purified".
            }
        } else {
            if align > 0 {
                let acid = self.hallucination_liquid("acid");
                self.print_message(&format!("This burns like {acid}!"));
                let damage = self.rng.dice(2, 6);
                let damage = self.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, "potion of unholy water");
            } else {
                self.you_feel("full of dread.");
            }
            if is_lycanthrope && !self.hero_polymorphed() {
                self.hero_turns_beast();
            }
            self.exercise(A_CON, false);
        }
    }

    /// C: potion.c:peffect_booze()
    fn potion_effect_booze(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        feedback.unidentified += 1;
        let o = self.objects.get(object);
        // C `odiluted`
        let (diluted, cursed, blessed) = (o.erosion != 0, o.cursed, o.blessed);
        let what = if self.hallucination() {
            "dandelion wine"
        } else {
            "liquid fire"
        };
        let watered = if diluted { "watered down " } else { "" };
        self.print_message(&format!("Ooph!  This tastes like {watered}{what}!"));
        if !blessed {
            let n = self.rng.dice(2 + self.hero.hunger_state as i32, 8);
            let n = self.intrinsic_timeout_plus(CONFUSION, n);
            self.make_confused(n, false);
        }
        if !diluted {
            self.heal_up(1, 0, false, false);
        }
        self.hero.nutrition += 10 * (2 + self.blessing_sign(object));
        self.update_hunger_state(false);
        self.exercise(A_WIS, false);
        if cursed {
            self.you("pass out.");
            self.multi_turn = -self.rng.roll(15);
            self.loop_state.can_move_message = Some("You awake with a headache.".to_owned());
        }
    }

    /// C: potion.c:peffect_invisibility()
    fn potion_effect_invisibility(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        let o = self.objects.get(object);
        let (cursed, blessed) = (o.cursed, o.blessed);
        let blocked = self.hero.properties[INVIS].blocked != 0;
        if o.class == SPBOOK_CLASS
            && blocked
            && let Some(cloak) = self
                .worn
                .cloak
                .filter(|&c| self.objects.get(c).kind == MUMMY_WRAPPING)
        {
            let name = self.your_object_name(cloak);
            self.you_feel(&format!("rather itchy under {name}."));
            return;
        }
        if self.invisible() || self.blind() || blocked {
            feedback.nothing += 1;
        } else {
            self.self_invisibility_message();
        }
        let chance = if self.hero.properties[INVIS].intrinsic != 0 {
            15
        } else {
            30
        };
        if blessed && self.rng.below(chance) == 0 {
            self.hero.properties[INVIS].intrinsic |= FROMOUTSIDE;
        } else {
            let blessing = self.blessing_sign(object);
            let n = self.rng.dice(6 - 3 * blessing, 100) + 100;
            self.increment_intrinsic_timeout(INVIS, i64::from(n));
        }
        self.update_location(self.hero.position.x, self.hero.position.y);
        if cursed {
            self.print_message("For some reason, you feel your presence is known.");
            self.aggravate();
            self.hero.properties[INVIS].intrinsic &= !FROMOUTSIDE;
        }
    }

    /// The hero rouses every monster, inside the Wizard's Tower or outside as
    /// they are.
    /// C: wizard.c:aggravate()
    pub fn aggravate(&mut self) {
        let hero = self.hero.position;
        let in_tower = self.in_wizards_tower(hero.x, hero.y);
        for id in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(id);
            if m.is_dead() || in_tower != self.in_wizards_tower(m.x, m.y) {
                continue;
            }
            let m = self.monsters.get_mut(id);
            m.strategy &= !(STRAT_WAITFORU | STRAT_APPEARMSG);
            m.sleeping = false;
            if !m.can_move && self.rng.below(5) == 0 {
                let m = self.monsters.get_mut(id);
                m.frozen_timeout = 0;
                m.can_move = true;
            }
        }
    }

    /// The fruit's name, or its juice's.
    /// C: objnam.c:fruitname()
    pub fn fruit_name(&self, juice: bool) -> String {
        let name = self
            .fruits
            .iter()
            .find(|f| f.id == self.action_context.current_fruit)
            .map_or(&b"slime mold"[..], |f| &f.name);
        let of = crate::support::util::find_substring_ignore_case(name, b" of ");
        let name = of.map_or(name, |i| &name[i + 4..]);
        let name = crate::object::names::grammar::make_singular(name);
        let juice = if juice { " juice" } else { "" };
        format!("{}{juice}", String::from_utf8_lossy(&name))
    }

    /// Of see invisible, and of fruit juice, which tastes like it.
    /// C: potion.c:peffect_see_invisible()
    fn potion_effect_see_invisible(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        // C `Invisible`: invisible even to the hero.
        let msg = self.invisible() && !self.see_invisible() && !self.blind();
        let o = self.objects.get(object);
        let (object_type, diluted, cursed, blessed) = (o.kind, o.erosion != 0, o.cursed, o.blessed);
        let p = &self.hero.properties;
        let permanent_chance = 10
            - if p[INVIS].intrinsic != 0 { 3 } else { 0 }
            - if p[SEE_INVIS].intrinsic != 0 { 6 } else { 0 };
        feedback.unidentified += 1;
        let hallucinating = self.hallucination();
        if cursed {
            let how = if hallucinating { "overripe" } else { "rotten" };
            self.print_message(&format!("Yecch!  This tastes {how}."));
        } else {
            let prefix_re = if diluted { "reconstituted " } else { "" };
            let fruit = self.fruit_name(true);
            self.print_message(&if hallucinating {
                format!("This tastes like 10% real {prefix_re}{fruit} all-natural beverage.")
            } else {
                format!("This tastes like {prefix_re}{fruit}.")
            });
        }
        if object_type == POT_FRUIT_JUICE {
            self.hero.nutrition += if diluted { 5 } else { 10 } * (2 + self.blessing_sign(object));
            self.update_hunger_state(false);
            return;
        }
        if !cursed {
            self.make_blinded(0, true);
        }
        if blessed && self.rng.below(permanent_chance) == 0 {
            self.hero.properties[SEE_INVIS].intrinsic |= FROMOUTSIDE;
        } else {
            let n = self.rng.range(100, 750);
            self.increment_intrinsic_timeout(SEE_INVIS, i64::from(n));
        }
        self.set_mimic_blocking();
        self.see_monsters();
        self.update_location(self.hero.position.x, self.hero.position.y);
        if msg && !self.blind() {
            self.you("can see through yourself, but you are visible!");
            feedback.unidentified -= 1;
        }
    }

    /// C: potion.c:peffect_paralysis()
    fn potion_effect_paralysis(&mut self, blessing: i32) {
        if self.hero.properties[FREE_ACTION].extrinsic != 0 {
            self.you("stiffen momentarily.");
            return;
        }
        let hero_level = self.hero.level;
        if self.levitation()
            || self.topology.is_named(hero_level, "air")
            || self.topology.is_named(hero_level, "water")
        {
            self.you("are motionlessly suspended.");
        } else if self.hero.steed.is_some() {
            self.you("are frozen in place!");
        } else {
            let feet = crate::command::item_actions::plural(
                self.body_part(crate::object::names::body_parts::FOOT),
            );
            let floor = self.surface(self.hero.position.x, self.hero.position.y);
            self.your(&format!("{feet} are frozen to the {floor}!"));
        }
        let n = self.rng.range(10, 25 - 12 * blessing);
        self.set_multi_turn(-n);
        self.loop_state.multi_reason = Some("frozen by a potion".to_owned());
        self.loop_state.can_move_message = Some("You can move again.".to_owned());
        self.exercise(A_DEX, false);
    }

    /// C: potion.c:peffect_sickness()
    fn potion_effect_sickness(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        // C `from_sink`
        let (blessed, cursed, from_sink) = (o.blessed, o.cursed, o.corpse_species != 0);
        self.print_message("Yecch!  This stuff tastes like poison.");
        let healer = self.role.species == PM_HEALER;
        let resists = self.has_property(POISON_RES);
        if blessed {
            let juice = self.fruit_name(true);
            self.print_message(&format!("(But in fact it was mildly stale {juice}.)"));
            if !healer {
                self.lose_hit_points(1, "mildly contaminated potion");
            }
        } else {
            if resists {
                let juice = self.fruit_name(true);
                self.print_message(&format!(
                    "(But in fact it was biologically contaminated {juice}.)"
                ));
            }
            if healer {
                self.print_message("Fortunately, you have been immunized.");
            } else {
                let attribute = self.rng.below(A_MAX as i32) as usize;
                let contaminant = format!(
                    "{}contaminated {}",
                    if resists { "mildly " } else { "" },
                    if from_sink { "tap water" } else { "potion" }
                );
                if self.hero.properties[FIXED_ABIL].extrinsic == 0 {
                    self.poison_message(attribute, false);
                    let loss = if resists { 1 } else { self.rng.range(4, 3) };
                    self.adjust_attribute(attribute, -loss, 1);
                }
                let damage = if resists {
                    1 + self.rng.below(2)
                } else {
                    self.rng.roll(10) + 5 * i32::from(cursed)
                };
                let killer = if from_sink {
                    crate::end_of_game::Killer::By(&contaminant)
                } else {
                    crate::end_of_game::Killer::An(&contaminant)
                };
                self.lose_hit_points(damage, killer);
                self.exercise(A_CON, false);
            }
        }
        if self.hallucination() {
            self.you("are shocked back to your senses!");
            self.make_hallucinated(0, false, 0);
        }
    }

    /// C: potion.c:peffect_gain_ability()
    fn potion_effect_gain_ability(
        &mut self,
        cursed: bool,
        blessed: bool,
        feedback: &mut PotionFeedback,
    ) {
        if cursed {
            self.print_message("Ulch!  That potion tasted foul!");
            feedback.unidentified += 1;
        } else if self.hero.properties[FIXED_ABIL].extrinsic != 0 {
            feedback.nothing += 1;
        } else {
            // Blessed, all of them; otherwise one that can go up.
            for attribute in 0..A_MAX {
                let i = if blessed {
                    attribute
                } else {
                    self.rng.below(A_MAX as i32) as usize
                };
                let message_flag = if blessed || attribute == A_MAX - 1 {
                    0
                } else {
                    -1
                };
                if self.adjust_attribute(i, 1, message_flag) && !blessed {
                    break;
                }
            }
        }
    }

    /// C: potion.c:peffect_speed()
    fn potion_effect_speed(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        let o = self.objects.get(object);
        let (is_potion, cursed) = (o.kind == POT_SPEED, o.cursed);
        if is_potion && self.has_property(WOUNDED_LEGS) && !cursed && self.hero.steed.is_none() {
            self.heal_legs(0);
            feedback.unidentified += 1;
            return;
        }
        let blessing = self.blessing_sign(object);
        let n = self.rng.range(10, 100 + 60 * blessing);
        self.speed_up(i64::from(n));
        if is_potion && !cursed && self.hero.properties[FAST].intrinsic & INTRINSIC == 0 {
            self.your("quickness feels very natural.");
            self.hero.properties[FAST].intrinsic |= FROMOUTSIDE;
        }
    }

    /// The hero gets faster for `duration` turns.
    /// C: potion.c:speed_up()
    pub fn speed_up(&mut self, duration: i64) {
        if self.very_fast() {
            let legs = crate::command::item_actions::plural(
                self.body_part(crate::object::names::body_parts::LEG),
            );
            self.your(&format!("{legs} get new energy."));
        } else {
            let much = if self.fast() { "" } else { "much " };
            self.you(&format!("are suddenly moving {much}faster."));
        }
        self.exercise(A_DEX, true);
        self.increment_intrinsic_timeout(FAST, duration);
    }

    /// C: potion.c:peffect_gain_level()
    fn potion_effect_gain_level(
        &mut self,
        cursed: bool,
        blessed: bool,
        feedback: &mut PotionFeedback,
    ) {
        if !cursed {
            self.gain_experience_level(false);
            if blessed {
                self.hero.experience = self.random_experience(true);
            }
            return;
        }
        feedback.unidentified += 1;
        let hero_level = self.hero.level;
        let on_level_1 = self.topology.ledger_no(hero_level) == 1;
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let rises = if on_level_1 {
            self.hero.special_items.amulet
        } else {
            self.can_rise_up(x, y)
        };
        if !rises {
            self.you("have an uneasy feeling.");
            return;
        }
        let new_level = if on_level_1 {
            self.topology.named_levels["earth"]
        } else {
            let depth = self.topology.depth(hero_level);
            self.topology.get_level(hero_level, depth - 1)
        };
        if new_level == hero_level {
            self.print_message("It tasted bad.");
            return;
        }
        let ceiling = self.ceiling(x, y);
        self.you(&format!("rise up, through the {ceiling}!"));
        self.go_to_level(new_level, false, false, false);
    }

    /// Whether something at (`x`, `y`) could go up through the ceiling.
    /// C: dungeon.c:Can_rise_up()
    /// C: stairs.c:stairway_find_special_dir()
    pub fn can_rise_up(&self, x: i16, y: i16) -> bool {
        let hero_level = self.hero.level;
        // Nothing can rise up from inside the top of the Wizard's Tower.
        if self.topology.in_endgame(hero_level)
            || self.topology.in_sokoban(hero_level)
            || (self.topology.is_named(hero_level, "wizard1") && self.in_wizards_tower(x, y))
        {
            return false;
        }
        let way_out = || {
            let mut stairs = self.level.stairs.iter();
            stairs.any(|s| s.destination.dungeon != hero_level.dungeon && s.up)
        };
        hero_level.level > 1
            || (self.topology.dungeon(hero_level).entry_level == 1
                && self.topology.ledger_no(hero_level) != 1
                && way_out())
    }

    /// What is above (`x`, `y`).
    /// C: dungeon.c:ceiling()
    pub fn ceiling(&self, x: i16, y: i16) -> &'static str {
        let terrain = self.terrain_at(x, y);
        let hero_level = self.hero.level;
        if !self.level.in_rooms(x, y, Some(RoomKind::Vault)).is_empty() {
            "vault's ceiling"
        } else if !self.level.in_rooms(x, y, Some(RoomKind::Temple)).is_empty() {
            "temple's ceiling"
        } else if !self.level.in_rooms(x, y, Some(RoomKind::Shop)).is_empty() {
            "shop's ceiling"
        } else if self.topology.is_named(hero_level, "water") {
            "water above"
        } else if terrain == Terrain::Air || terrain == Terrain::Cloud {
            "sky"
        } else if self.topology.is_named(hero_level, "fire") {
            "flames above"
        } else if self.topology.in_quest(hero_level) {
            "expanse above"
        } else if self.underwater() {
            "water's surface"
        } else if (terrain >= Terrain::Room && !self.topology.is_named(hero_level, "earth"))
            || terrain.is_wall()
            || terrain == Terrain::Door
            || terrain == Terrain::SecretDoor
        {
            "ceiling"
        } else {
            "rock cavern"
        }
    }

    /// C: potion.c:peffect_levitation()
    fn potion_effect_levitation(
        &mut self,
        cursed: bool,
        blessed: bool,
        feedback: &mut PotionFeedback,
    ) {
        let blocked = self.hero.properties[LEVITATION].blocked != 0;
        if !self.levitation() && !blocked {
            self.set_intrinsic_timeout(LEVITATION, 1);
            self.float_up();
        } else {
            feedback.nothing += 1;
        }
        if cursed {
            let (x, y) = (self.hero.position.x, self.hero.position.y);
            self.hero.properties[LEVITATION].intrinsic &= !I_SPECIAL;
            let upstairs = self
                .stairway_at(x, y)
                .is_some_and(|s| self.level.stairs[s].up);
            if blocked {
            } else if upstairs {
                self.up_command();
                feedback.nothing = 0;
            } else if !self.topology.in_endgame(self.hero.level)
                || self.topology.is_named(self.hero.level, "earth")
            {
                let sides = match self.worn.helmet {
                    None => 10,
                    Some(h) if !self.hard_helmet(Some(h)) => 6,
                    Some(_) => 3,
                };
                let damage = self.rng.roll(sides);
                let head = self.body_part(crate::object::names::body_parts::HEAD);
                let ceiling = self.ceiling(x, y);
                self.you(&format!("hit your {head} on the {ceiling}."));
                let damage = self.maybe_half_physical_damage(damage);
                self.lose_hit_points(
                    damage,
                    crate::end_of_game::Killer::By("colliding with the ceiling"),
                );
                feedback.nothing = 0;
            }
        } else if blessed {
            let n = self.rng.range(50, 250);
            self.increment_intrinsic_timeout(LEVITATION, i64::from(n));
            self.hero.properties[LEVITATION].intrinsic |= I_SPECIAL;
        } else {
            let n = self.rng.range(140, 10);
            self.increment_intrinsic_timeout(LEVITATION, i64::from(n));
        }
        let here = self.terrain_at(self.hero.position.x, self.hero.position.y);
        if self.levitation() && here == Terrain::Sink {
            self.spot_effects(false);
        }
        self.float_vs_flight();
    }

    /// C: potion.c:peffect_gain_energy()
    fn potion_effect_gain_energy(&mut self, cursed: bool, blessed: bool) {
        if cursed {
            self.you_feel("lackluster.");
        } else {
            self.print_message("Magical energies course through your body.");
        }
        let dice = if blessed {
            3
        } else if !cursed {
            2
        } else {
            1
        };
        let mut count = self.rng.dice(dice, 6);
        if cursed {
            count = -count;
        }
        let h = &mut self.hero;
        h.max_energy = (h.max_energy + count).max(0);
        h.peak_energy = h.peak_energy.max(h.max_energy);
        h.energy = (h.energy + 3 * count).min(h.max_energy).max(0);
        self.display_state.update_status = true;
        self.exercise(A_WIS, true);
    }

    /// Heals the hero of `hit_points` hit points, adding `extra_max` to the most
    /// they can have if that is too many.
    /// C: potion.c:healup()
    pub fn heal_up(
        &mut self,
        hit_points: i32,
        extra_max: i32,
        cure_sickness: bool,
        cure_blindness: bool,
    ) {
        if hit_points != 0 {
            let polymorphed = self.hero_polymorphed();
            let h = &mut self.hero;
            if polymorphed {
                h.polymorph_hit_points += hit_points;
                if h.polymorph_hit_points > h.polymorph_max_hit_points {
                    h.polymorph_max_hit_points += extra_max;
                    h.polymorph_hit_points = h.polymorph_max_hit_points;
                }
            } else {
                h.hit_points += hit_points;
            }
            if !polymorphed && h.hit_points > h.max_hit_points {
                h.max_hit_points += extra_max;
                h.hit_points = h.max_hit_points;
                h.peak_hit_points = h.peak_hit_points.max(h.max_hit_points);
            }
        }
        if cure_blindness {
            self.hero.creamed = 0;
            self.make_blinded(0, true);
            self.make_deaf(0, true);
        }
        if cure_sickness {
            self.make_vomiting(0, true);
            self.make_sick(0, None, true, SICK_ALL);
        }
        self.display_state.update_status = true;
    }

    /// The hero uses up `object` to no effect, saying `text`.
    /// C: potion.c:strange_feeling()
    pub fn strange_feeling(&mut self, object: Option<ObjectId>, text: Option<&str>) {
        match text.filter(|_| !self.flags.beginner) {
            Some(text) => self.print_message(text),
            None => {
                let how = if self.hallucination() {
                    "normal"
                } else {
                    "strange"
                };
                self.you(&format!(
                    "have a {how} feeling for a moment, then it passes."
                ));
            }
        }
        let Some(object) = object else { return };
        if self.objects.get(object).description_known {
            self.try_call(object);
        }
        self.use_up(object);
    }

    /// Whether the hero's form does not breathe.
    pub(crate) fn hero_form_breathless(&self) -> bool {
        self.creature_type(Creature::Hero).breathless()
    }

    /// The hero's eye or eyes, and `verb` to go with them.
    pub(crate) fn eyes_that(&mut self, verb: &str) -> (String, String) {
        let one = self.creature_type(Creature::Hero).eye_count() == 1;
        let eye = self.body_part(crate::object::names::body_parts::EYE);
        let eyes = if one {
            eye.to_owned()
        } else {
            crate::command::item_actions::plural(eye)
        };
        let verb = crate::object::names::grammar::verb_tense(Some(&eyes), verb);
        (eyes, verb)
    }

    /// The hero breathes the vapors of potion `object`.
    /// C: potion.c:potionbreathe()
    pub fn potion_vapors(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let already_in_use = o.in_use;
        let (object_type, cursed, blessed) = (o.kind, o.cursed, o.blessed);
        self.objects.get_mut(object).in_use = true;
        let mut known = false;
        let free_action = self.hero.properties[FREE_ACTION].extrinsic != 0;
        // A wet towel over the face keeps them out.
        let towel = self.worn.blindfold.is_some_and(|b| {
            let b = self.objects.get(b);
            b.kind == TOWEL && b.special > 0
        });
        match object_type {
            _ if towel => self.print_message("Some vapor passes harmlessly around you."),
            POT_RESTORE_ABILITY | POT_GAIN_ABILITY => {
                if cursed {
                    if !self.hero_form_breathless() {
                        self.print_message("Ulch!  That potion smells terrible!");
                    } else if self.creature_type(Creature::Hero).has_eyes() {
                        let (eyes, sting) = self.eyes_that("sting");
                        self.your(&format!("{eyes} {sting}!"));
                    }
                } else {
                    let mut i = self.rng.below(A_MAX as i32) as usize;
                    for _ in 0..A_MAX {
                        if self.hero.attributes.values[i] < self.hero.attribute_max.values[i] {
                            self.hero.attributes.values[i] += 1;
                            self.display_state.update_status = true;
                            if !blessed {
                                break;
                            }
                        }
                        i = (i + 1) % A_MAX;
                    }
                }
            }
            POT_HEALING | POT_EXTRA_HEALING | POT_FULL_HEALING => {
                let n = match object_type {
                    POT_FULL_HEALING => 3,
                    POT_EXTRA_HEALING => 2,
                    _ => 1,
                };
                let hero = &mut self.hero;
                for _ in 0..n {
                    if self.monster_types[hero.current_species as usize].index
                        != i32::from(hero.original_species)
                        && hero.polymorph_hit_points < hero.polymorph_max_hit_points
                    {
                        hero.polymorph_hit_points += 1;
                        self.display_state.update_status = true;
                    }
                    if hero.hit_points < hero.max_hit_points {
                        hero.hit_points += 1;
                        self.display_state.update_status = true;
                    }
                }
                if blessed
                    || object_type == POT_FULL_HEALING
                    || (object_type == POT_EXTRA_HEALING && !cursed)
                {
                    let talk = self.hero.creamed == 0;
                    self.make_blinded(0, talk);
                    self.make_deaf(0, true);
                }
                self.exercise(A_CON, true);
            }
            POT_SICKNESS => {
                if self.role.species != PM_HEALER {
                    let hit_points = if self.hero_polymorphed() {
                        &mut self.hero.polymorph_hit_points
                    } else {
                        &mut self.hero.hit_points
                    };
                    *hit_points = (*hit_points - 5).max(1);
                    self.display_state.update_status = true;
                    self.exercise(A_CON, false);
                }
            }
            POT_HALLUCINATION => self.you("have a momentary vision."),
            POT_CONFUSION | POT_BOOZE => {
                if !self.confusion() {
                    self.you_feel("somewhat dizzy.");
                }
                let n = self.rng.roll(5);
                let n = self.intrinsic_timeout_plus(CONFUSION, n);
                self.make_confused(n, false);
            }
            POT_INVISIBILITY => {
                if !self.blind() && !self.invisible() {
                    known = true;
                    let how = if self.see_invisible() {
                        "could see right through yourself"
                    } else {
                        "couldn't see yourself"
                    };
                    self.print_message(&format!("For an instant you {how}!"));
                }
            }
            POT_PARALYSIS | POT_SLEEPING => {
                known = true;
                let sleep = object_type == POT_SLEEPING;
                if !free_action && !(sleep && self.has_property(SLEEP_RES)) {
                    if sleep {
                        self.you_feel("rather tired.");
                    } else {
                        self.print_message("Something seems to be holding you.");
                    }
                    let n = self.rng.roll(5);
                    self.set_multi_turn(-n);
                    self.loop_state.multi_reason = Some(
                        if sleep {
                            "sleeping off a magical draught"
                        } else {
                            "frozen by a potion"
                        }
                        .to_owned(),
                    );
                    self.loop_state.can_move_message = Some("You can move again.".to_owned());
                    self.exercise(A_DEX, false);
                } else {
                    self.you(if sleep {
                        "yawn."
                    } else {
                        "stiffen momentarily."
                    });
                    if sleep {
                        self.monsters_notice_resistance(crate::tables::ids::M_SEEN_SLEEP);
                    }
                }
            }
            POT_SPEED => {
                if !self.fast() {
                    self.your("knees seem more flexible now.");
                }
                let n = self.rng.roll(5);
                self.increment_intrinsic_timeout(FAST, i64::from(n));
                self.exercise(A_DEX, true);
            }
            POT_BLINDNESS => {
                if !self.blind() && !self.unaware() {
                    known = true;
                    self.print_message("It suddenly gets dark.");
                }
                let n = self.rng.roll(5);
                let n = self.intrinsic_timeout_plus(BLINDED, n);
                self.make_blinded(n, false);
                if !self.blind() && !self.unaware() {
                    self.your("vision quickly clears.");
                }
            }
            POT_WATER => {
                let lycanthropy = self.hero.lycanthropy;
                if self.hero.current_species == PM_GREMLIN {
                    self.split_monster(Creature::Hero, None);
                } else if lycanthropy >= LOW_PM {
                    // Vapor from [un]holy water will trigger transformation but
                    // won't cure lycanthropy.
                    if blessed && self.hero.current_species == lycanthropy {
                        self.hero_turns_back(false);
                    } else if cursed && !self.hero_polymorphed() {
                        self.hero_turns_beast();
                    }
                }
            }
            POT_ACID | POT_POLYMORPH => self.exercise(A_CON, false),
            _ => {}
        }
        if !already_in_use {
            self.objects.get_mut(object).in_use = false;
        }
        if self.objects.get(object).description_known {
            if known {
                self.make_known(object_type);
            } else {
                self.try_call(object);
            }
        }
    }
}

// Dipping.
impl Game {
    /// The `#dip` command.
    /// C: potion.c:dodip()
    pub fn dip_command(&mut self) -> i32 {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let here = self.terrain_at(x, y);
        let at_pool = self.is_pool(x, y);
        let into = match here {
            Terrain::Fountain => "fountain",
            Terrain::Sink => "sink",
            _ if at_pool => "pool",
            _ => "",
        };
        let at_here = !self.instance_flags.menu_requested && !into.is_empty();
        let what_ok = if at_here { dip_hands_ok } else { dip_ok };
        let Some(chosen) = self.get_object("dip", what_ok, false, true) else {
            return ECMD_CANCEL;
        };
        if let Chosen::Object(object) = chosen
            && self.refuse_inaccessible(object, "dip")
        {
            return ECMD_OK;
        }
        self.loop_state.allow_other_choice = false;
        let (name, short) = match chosen {
            Chosen::Hands => {
                let hands = crate::command::item_actions::plural(
                    self.body_part(crate::object::names::body_parts::HAND),
                );
                (format!("your {hands}"), "them")
            }
            Chosen::Object(object) => {
                // What fits in the longest prompt there could be.
                const LIMIT: usize = 50;
                let name = self.short_object_name(
                    object,
                    Game::full_object_name,
                    Some(Game::the_simple_object_name),
                    LIMIT,
                );
                let many = self.is_plural(object) || self.pair_of(object);
                (name, if many { "them" } else { "it" })
            }
        };
        let name = if self.flags.verbose {
            name
        } else {
            short.to_owned()
        };
        if at_here && self.can_reach_floor(false) {
            let into = if into == "pool" {
                self.water_body_name(x, y)
            } else {
                into.to_owned()
            };
            if self.y_n(&format!("Dip {name} into the {into}?")) == b'y' {
                self.dip_here(chosen, &into);
                return ECMD_TIME;
            }
            self.loop_state.allow_other_choice = true;
        }
        let potion = self.get_object(&format!("dip {name} into"), drink_ok, false, false);
        self.loop_state.allow_other_choice = false;
        match potion {
            Some(Chosen::Object(potion)) => self.potion_dip(chosen, potion),
            _ => ECMD_CANCEL,
        }
    }

    /// The hero dips `chosen` into the fountain, sink or water (`into`) where
    /// they are.
    /// C: potion.c:dodip()
    fn dip_here(&mut self, chosen: Chosen, into: &str) {
        use crate::action::fountain::Dipped;
        let object = match chosen {
            Chosen::Object(object) => Some(object),
            Chosen::Hands => None,
        };
        let dipped = object.map_or(Dipped::Hands, Dipped::Object);
        let forgets_pickup = |g: &mut Self| {
            if let Some(object) = object {
                g.objects.get_mut(object).previously_picked_up = false;
            }
        };
        let hero = self.hero.position;
        match self.terrain_at(hero.x, hero.y) {
            Terrain::Fountain => {
                forgets_pickup(self);
                self.dip_into_fountain(dipped);
            }
            Terrain::Sink => {
                forgets_pickup(self);
                self.dip_into_sink(dipped);
            }
            _ if self.levitation() => self.report_floating_above(into),
            _ if self.hero.steed.is_some_and(|steed| {
                !self.monster_type_of(steed).is_swimmer() && self.rides_unskilled()
            }) =>
            {
                self.rider_cant_reach(); // Not skilled enough to reach.
            }
            _ => {
                forgets_pickup(self);
                let Some(object) = object.filter(|&o| Some(o) != self.worn.gloves) else {
                    self.wash_hands();
                    return;
                };
                if self.objects.get(object).kind == POT_ACID {
                    self.objects.get_mut(object).in_use = true;
                }
                if self.water_damage(object, true)
                    != crate::object::erosion::ErosionOutcome::Destroyed
                    && self.objects.get(object).in_use
                {
                    self.use_up(object);
                }
            }
        }
    }

    /// Dips something into a potion picked from the inventory menu.
    /// C: potion.c:dip_into()
    pub fn dip_into(&mut self) -> i32 {
        self.loop_state.allow_other_choice = false;
        let Some(Chosen::Object(potion)) = self.get_object("dip", drink_ok, false, false) else {
            return ECMD_CANCEL;
        };
        let one_of = if self.is_plural(potion) {
            "one of "
        } else {
            ""
        };
        let name = self.the_simple_object_name(potion);
        let word = format!("dip into {one_of}{name}");
        let Some(chosen) = self.get_object(&word, dip_ok, false, true) else {
            return ECMD_CANCEL;
        };
        if let Chosen::Object(object) = chosen
            && self.refuse_inaccessible(object, "dip")
        {
            return ECMD_OK;
        }
        self.potion_dip(chosen, potion)
    }

    /// Whether worn `object` is covered by something else worn, saying that
    /// keeps the hero from doing `verb` to it.
    /// C: do_wear.c:inaccessible_equipment()
    pub fn refuse_inaccessible(&mut self, object: ObjectId, verb: &str) -> bool {
        if !self.inaccessible_equipment(object, false) {
            return false;
        }
        let w = &self.worn;
        let (body_armor, hero_cloak, gloves) = (w.body_armor, w.cloak, w.gloves);
        let cover = if w.body_armor == Some(object) {
            self.your_object_name(hero_cloak.expect("a cloak"))
        } else if w.shirt == Some(object) {
            match (hero_cloak, body_armor) {
                (Some(cloak), Some(suit)) => {
                    let cloak = self.your_object_name(cloak);
                    format!("{cloak} and {}", self.object_name(suit))
                }
                (cloak, suit) => self.your_object_name(cloak.or(suit).expect("a cover")),
            }
        } else {
            self.your_object_name(gloves.expect("gloves"))
        };
        let name = self.your_object_name(object);
        self.you(&format!("need to take off {cover} to {verb} {name}."));
        true
    }

    /// The hero names the potion if it is not known, and uses it up.
    /// C: potion.c:poof()
    fn poof(&mut self, potion: ObjectId) {
        if self.objects.get(potion).description_known {
            self.try_call(potion);
        }
        self.use_up(potion);
    }

    /// Dips `dipped` into potion `potion`.
    /// C: potion.c:potion_dip()
    fn potion_dip(&mut self, dipped: Chosen, potion: ObjectId) -> i32 {
        if dipped == Chosen::Object(potion) && self.objects.get(potion).quantity == 1 {
            self.print_message("That is a potion bottle, not a Klein bottle!");
            return ECMD_OK;
        }
        let Chosen::Object(object) = dipped else {
            let hand = self.body_part(crate::object::names::body_parts::HAND);
            self.you(&format!(
                "can't fit your {hand} into the mouth of the bottle!"
            ));
            return ECMD_OK;
        };
        self.objects.get_mut(object).previously_picked_up = false;
        self.objects.get_mut(potion).in_use = true;
        let p = self.objects.get(potion);
        let (potion_type, potion_quantity, potion_looks_known, potion_cursed) =
            (p.kind, p.quantity, p.description_known, p.cursed);
        let potion_diluted = p.erosion != 0;
        let o = self.objects.get(object);
        let (object_type, class) = (o.kind, o.class);
        if potion_type == POT_WATER {
            let glows = self.your_object_with_verb_capitalized(object, Some("glow"));
            let seen = self.sees_own_object_glow(object);
            if self.water_potion_dip(potion, object, seen, &glows) {
                self.poof(potion);
                return ECMD_TIME;
            }
        } else if object_type == POT_POLYMORPH || potion_type == POT_POLYMORPH {
            return self.dip_polymorph(object, potion);
        } else if class == POTION_CLASS && object_type != potion_type {
            self.mix_potions(object, potion);
            return ECMD_TIME;
        }
        if potion_type == POT_ACID
            && object_type == CORPSE
            && self.objects.get(object).corpse_species == i32::from(PM_LICHEN)
        {
            let name = self.object_name_with_corpse(object);
            let name = self.the_upper(&name);
            let turn = self.object_tense(object, "turn");
            let color = if self.blind() {
                "wrinkled"
            } else {
                self.hallucination_color(Some(if potion_diluted { "orange" } else { "red" }))
            };
            self.print_message(&format!("{name} {turn} {color} around the edges."));
            self.objects.get_mut(potion).in_use = false;
            if potion_looks_known {
                self.try_call(potion);
            }
            return ECMD_TIME;
        }
        if potion_type == POT_WATER && object_type == TOWEL {
            self.print_message_the("towel soaks it up!");
            self.poof(potion);
            return ECMD_TIME;
        }
        if self.is_poisonable(object) {
            // C `opoisoned`
            let poisoned = self.objects.get(object).trapped;
            if potion_type == POT_SICKNESS && !poisoned {
                let name = self.object_name(potion);
                let buf = if potion_quantity > 1 {
                    format!("One of {}", self.the(&name))
                } else {
                    self.the_upper(&name)
                };
                let name = self.object_name(object);
                let name = self.the(&name);
                self.print_message(&format!("{buf} forms a coating on {name}."));
                self.objects.get_mut(object).trapped = true;
                self.poof(potion);
                return ECMD_TIME;
            }
            if poisoned
                && !self.permanently_poisoned(object)
                && matches!(
                    potion_type,
                    POT_HEALING | POT_EXTRA_HEALING | POT_FULL_HEALING
                )
            {
                let name = self.object_name(object);
                let name = self.the(&name);
                self.print_message(&format!("A coating wears off {name}."));
                self.objects.get_mut(object).trapped = false;
                self.poof(potion);
                return ECMD_TIME;
            }
        }
        if potion_type == POT_ACID
            && self.erode_object(object, None, ErosionType::Corrode, EF_GREASE)
                != ErosionOutcome::Nothing
        {
            self.poof(potion);
            return ECMD_TIME;
        }
        let weapon = class == WEAPON_CLASS || self.is_weapon_tool(object);
        if potion_type == POT_OIL && self.objects.get(potion).lit {
            let hero = self.hero.position;
            self.fire_damage(object, true, hero.x, hero.y);
            self.exercise(A_WIS, false);
            if potion_looks_known {
                self.make_known(potion_type);
            }
            self.use_up(potion);
            return ECMD_TIME;
        }
        if potion_type == POT_OIL && (weapon || potion_cursed) {
            let mut exercise_wisdom = false;
            let o = self.objects.get(object);
            let (rust, corrosion) = (o.erosion, o.corrosion);
            if potion_cursed {
                let what = self.fingers_or_gloves(true);
                self.print_message_the(&format!("potion spills and covers your {what} with oil."));
                let n = self.intrinsic_timeout_of(GLIB) + i64::from(self.rng.dice(2, 10));
                self.make_glib(n);
            } else if (!self.is_rust_prone(object) && !self.is_corrodeable(object))
                || self.is_ammo(object)
                || (rust == 0 && corrosion == 0)
            {
                let name = self.your_object_name_capitalized(object);
                self.print_message(&if self.blind() {
                    format!("{name} {} oily.", self.object_tense(object, "feel"))
                } else {
                    format!(
                        "{name} {} with an oily sheen.",
                        self.object_tense(object, "gleam")
                    )
                });
            } else {
                let name = self.your_object_name_capitalized(object);
                let are = self.object_tense(object, if self.blind() { "feel" } else { "are" });
                let what = match (rust, corrosion) {
                    (1.., 1..) => "corroded and rusty",
                    (1.., _) => "rusty",
                    _ => "corroded",
                };
                self.print_message(&format!("{name} {are} less {what}."));
                let o = self.objects.get_mut(object);
                o.erosion = rust.saturating_sub(1);
                o.corrosion = corrosion.saturating_sub(1);
                exercise_wisdom = true;
            }
            self.exercise(A_WIS, exercise_wisdom);
            if potion_looks_known {
                self.make_known(potion_type);
            }
            self.use_up(potion);
            return ECMD_TIME;
        }
        if (object_type == OIL_LAMP || object_type == MAGIC_LAMP) && potion_type == POT_OIL {
            self.fill_lamp(object, potion);
            return ECMD_TIME;
        }
        self.objects.get_mut(potion).in_use = false;
        if (object_type == UNICORN_HORN || object_type == AMETHYST)
            && let mixture = self.mix_type(object, potion)
            && mixture != STRANGE_OBJECT
        {
            self.neutralize_potion(object, potion, mixture);
            return ECMD_TIME;
        }
        self.print_message("Interesting...");
        ECMD_TIME
    }

    /// Dips `object` in potion `potion`, one of which is of polymorph.
    /// C: potion.c:potion_dip()
    fn dip_polymorph(&mut self, object: ObjectId, potion: ObjectId) -> i32 {
        let object_type = self.objects.get(object).kind;
        let other = if object_type == POT_POLYMORPH {
            potion
        } else {
            object
        };
        if self.object_unpolymorphable(other) {
            self.print_message("Nothing happens.");
            self.objects.get_mut(potion).in_use = false;
            return ECMD_TIME;
        }
        if self.first_breach(|c| &mut c.polymorphed_objects) {
            let text = format!("polymorphed {} first item", self.hero_his());
            self.live_log(crate::command::chronicle::LOG_CONDUCT, &text);
        }
        match self.polymorph_object(object, STRANGE_OBJECT) {
            None => self.make_known(POT_POLYMORPH),
            Some(new) if self.objects.get(new).kind != object_type => {
                self.make_known(POT_POLYMORPH);
                self.use_up(potion);
                self.print_inventory_item("", new, 0);
            }
            Some(_) => {
                self.print_message("Nothing seems to happen.");
                self.poof(potion);
            }
        }
        ECMD_TIME
    }

    /// A ghost comes out of a bottle.
    /// C: potion.c:ghost_from_bottle()
    fn ghost_appears(&mut self) {
        let at = self.hero.position;
        if self
            .make_monster(Some(PM_GHOST), at.x, at.y, MM_NOMSG)
            .is_none()
        {
            self.print_message("This bottle turns out to be empty.");
            return;
        }
        if self.blind() {
            self.print_message("As you open the bottle, something emerges.");
            return;
        }
        let what = if self.hallucination() {
            self.random_monster_name()
        } else {
            "ghost".to_owned()
        };
        self.print_message(&format!(
            "As you open the bottle, an enormous {what} emerges!"
        ));
        if self.flags.verbose {
            self.you("are frightened to death, and unable to move.");
        }
        self.set_multi_turn(-3);
        self.loop_state.multi_reason = Some("being frightened to death".to_owned());
        self.loop_state.can_move_message = Some("You regain your composure.".to_owned());
    }

    /// A djinni comes out of bottle or lamp `object`.
    /// C: potion.c:djinni_from_bottle()
    pub(crate) fn djinni_appears(&mut self, object: ObjectId) {
        let at = self.hero.position;
        let Some(djinni) = self.make_monster(Some(PM_DJINNI), at.x, at.y, MM_NOMSG) else {
            self.print_message("It turns out to be empty.");
            return;
        };
        if self.blind() {
            self.you("smell acrid fumes.");
            self.print_message("Something speaks.");
        } else {
            let name = self.a_monster_name(djinni);
            self.print_message(&format!("In a cloud of smoke, {name} emerges!"));
            let name = self.monster_name_upper(djinni);
            self.print_message(&format!("{name} speaks."));
        }
        let mut chance = self.rng.below(5);
        let o = self.objects.get(object);
        if o.blessed {
            chance = if chance == 4 { self.rng.roll(4) } else { 0 };
        } else if o.cursed {
            chance = if chance == 0 { self.rng.below(4) } else { 4 };
        }
        match chance {
            0 => {
                self.verbalize("I am in your debt.  I will grant one wish!");
                // Give a wish and discard the monster.
                self.monster_grants_wish(djinni);
            }
            1 => {
                self.verbalize("Thank you for freeing me!");
                self.tame_monster(djinni, None, false);
            }
            2 => {
                self.verbalize("You freed me!");
                self.monsters.get_mut(djinni).peaceful = true;
                self.set_malign(djinni);
            }
            3 => {
                self.verbalize("It is about time!");
                if self.can_spot_monster(djinni) {
                    let name = self.monster_name_upper(djinni);
                    self.print_message(&format!("{name} vanishes."));
                }
                self.remove_monster(djinni);
            }
            _ => {
                self.verbalize("You disturbed me, fool!");
                self.monsters.get_mut(djinni).peaceful = false;
                self.set_malign(djinni);
            }
        }
    }

    /// Makes `limit` Furies, or with 0 as many as there can be.
    /// C: makemon.c:summon_furies()
    fn summon_furies(&mut self, limit: i32) {
        let at = self.hero.position;
        let mut made = 0;
        while (limit == 0 || made < limit)
            && self.monster_vitals[PM_ERINYS as usize].flags as u32 & (G_GENOD | G_EXTINCT) as u32
                == 0
        {
            self.make_monster(Some(PM_ERINYS), at.x, at.y, MM_ADJACENTOK | MM_NOWAIT);
            made += 1;
        }
    }

    /// Fills lamp `object` from potion of oil `potion`.
    /// C: potion.c:potion_dip()
    fn fill_lamp(&mut self, object: ObjectId, potion: ObjectId) {
        let p = self.objects.get(potion);
        let (page, potion_diluted, potion_looks_known) =
            (p.age, p.erosion != 0, p.description_known);
        let potion_lit = p.lit;
        if potion_lit || self.objects.get(object).lit {
            self.use_up(potion);
            let hero = self.hero.position;
            let damage = self.rng.dice(6, 6);
            self.explode(
                hero.x,
                hero.y,
                11,
                damage,
                crate::combat::explosions::BlastSource::Magic,
                crate::combat::explosions::BlastLook::Fiery,
                false,
            );
            self.exercise(A_WIS, false);
            return;
        }
        let o = self.objects.get_mut(object);
        if o.kind == MAGIC_LAMP && o.special == 0 {
            o.kind = OIL_LAMP;
            o.age = 0;
        }
        if o.age > 1000 {
            let name = self.your_object_name_capitalized(object);
            let are = self.object_tense(object, "are");
            self.print_message(&format!("{name} {are} full."));
            self.objects.get_mut(potion).in_use = false;
        } else {
            let name = self.your_object_name(object);
            self.you(&format!("fill {name} with oil."));
            self.charge_for_use(potion, false); // Yendorian Fuel Tax.
            let o = self.objects.get_mut(object);
            o.age = (o.age + if potion_diluted { 3 } else { 4 } * page / 2).min(1500);
            self.use_up(potion);
            self.exercise(A_WIS, true);
        }
        if potion_looks_known {
            self.make_known(POT_OIL);
        }
        self.objects.get_mut(object).special = 1;
        self.update_inventory();
    }

    /// Neutralizes a potion of `potion` into a `mixture` with `object`, a
    /// unicorn horn or an amethyst.
    /// C: potion.c:potion_dip()
    fn neutralize_potion(&mut self, object: ObjectId, potion: ObjectId, mixture: i16) {
        let p = self.objects.get(potion);
        let (old_type, old_looks_known, many) = (p.kind, p.description_known, p.quantity > 1);
        let mut old_text = String::new();
        if old_looks_known {
            let description = self.object_types.description(old_type as usize);
            old_text = format!("{} ", self.hallucination_color(description));
        }
        let single = if many {
            self.split_object(potion, 1)
        } else {
            potion
        };
        self.pay_for_alteration(single, crate::shop::goods::Alteration::Neutralize);
        let cursed = self.objects.get(object).cursed;
        let s = self.objects.get_mut(single);
        s.kind = mixture;
        s.blessed = false;
        if mixture == POT_WATER {
            s.cursed = false;
            s.erosion = 0;
        } else {
            s.cursed = cursed;
        }
        s.buc_known = false;
        s.description_known = false;
        if !self.blind() {
            if !self.hallucination() {
                self.observe_object(single);
            }
            let how = if mixture == POT_WATER && self.objects.get(single).description_known {
                "clears".to_owned()
            } else {
                let description = self.object_types.description(mixture as usize);
                format!("turns {}", self.hallucination_color(description))
            };
            let dipped = if many { " that you dipped into" } else { "" };
            self.print_message_the(&format!("{old_text}potion{dipped} {how}."));
            if old_looks_known
                && !self.object_types.types[old_type as usize].name_known
                && self.object_types.called_names[old_type as usize].is_none()
            {
                self.call_object_type_by_kind(old_type);
            }
        }
        let name = self.full_object_name(single);
        self.hold_potion(single, &format!("You juggle and drop {name}!"));
    }

    /// Dips potions `object` into potion `potion`.
    /// C: potion.c:potion_dip()
    /// C: mkobj.c:fixup_oil()
    fn mix_potions(&mut self, object: ObjectId, potion: ObjectId) {
        let mut object = object;
        let o = self.objects.get(object);
        let (quantity, diluted, object_type) = (o.quantity, o.erosion != 0, o.kind);
        let mut amount = quantity as i32;
        let mixture = self.mix_type(object, potion);
        let is_magic = |g: &Game, t: i16| g.object_types.types[t as usize].magic;
        let magic = if mixture != STRANGE_OBJECT {
            is_magic(self, mixture)
        } else {
            is_magic(self, object_type) || is_magic(self, self.objects.get(potion).kind)
        };
        let mut what = "The".to_owned();
        let most = if diluted {
            2
        } else if magic {
            3
        } else {
            7
        };
        if amount > most {
            amount = if diluted {
                2
            } else if magic {
                self.rng.roll(amount.min(8) - 2) + 2
            } else {
                self.rng.roll(amount - 6) + 6
            };
            if i64::from(amount) < quantity {
                object = self.split_object(object, i64::from(amount));
                what = format!("{} of the", self.objects.get(object).quantity);
            }
        }
        // C evaluates these arguments before it prints any of them.
        let names = self.simple_object_names(object);
        let mix = self.object_tense(object, "mix");
        let one_of = if self.objects.get(potion).quantity > 1 {
            "one of "
        } else {
            ""
        };
        let into = self.the_simple_object_name(potion);
        self.print_message(&format!("{what} {names} {mix} with {one_of}{into}..."));
        self.use_up(potion);
        let damage = amount + self.rng.roll(9);
        if self.dip_potion_explosion(object, damage) {
            return;
        }
        let unseen = self.blind() || self.hallucination();
        let o = self.objects.get_mut(object);
        o.blessed = false;
        o.cursed = false;
        o.buc_known = false;
        if unseen {
            o.description_known = false;
        }
        if mixture != STRANGE_OBJECT {
            o.kind = mixture;
        } else {
            match if diluted { 1 } else { self.rng.roll(8) } {
                1 => self.objects.get_mut(object).kind = POT_WATER,
                2 | 3 => self.objects.get_mut(object).kind = POT_SICKNESS,
                4 => {
                    let other = self.make_random_object(POTION_CLASS, false);
                    let new_terrain = self.objects.get(other).kind;
                    self.objects.get_mut(object).kind = new_terrain;
                    if new_terrain == POT_OIL {
                        let age = self.objects.get(other).age;
                        self.objects.get_mut(object).age = age;
                    }
                    self.delete_object(other, None);
                }
                _ => {
                    self.use_up_all(object);
                    let glows = if self.blind() {
                        ""
                    } else {
                        "glows brightly and "
                    };
                    self.print_message_the(&format!("mixture {glows}evaporates."));
                    return;
                }
            }
        }
        let object_type = self.objects.get(object).kind;
        self.objects.get_mut(object).erosion = u8::from(object_type != POT_WATER);
        if object_type == POT_WATER && !self.hallucination() {
            let clears = if self.blind() { "" } else { ", then clears" };
            self.print_message_the(&format!("mixture bubbles{clears}."));
        } else if !self.blind() {
            let description = self.object_types.description(object_type as usize);
            let color = self.hallucination_color(description);
            self.print_message_the(&format!("mixture looks {color}."));
        }
        self.remove_from_inventory(object);
        let name = self.full_object_name(object);
        self.hold_potion(object, &format!("You drop {name}!"));
    }

    /// Whether mixing potions `object` makes them explode.
    /// C: potion.c:dip_potion_explosion()
    fn dip_potion_explosion(&mut self, object: ObjectId, damage: i32) -> bool {
        let o = self.objects.get(object);
        let smock = self
            .worn
            .cloak
            .is_some_and(|c| self.objects.get(c).kind == ALCHEMY_SMOCK);
        if !(o.cursed
            || o.kind == POT_ACID
            || (o.kind == POT_OIL && o.lit)
            || self.rng.below(if smock { 30 } else { 10 }) == 0)
        {
            return false;
        }
        self.objects.get_mut(object).in_use = true;
        let boom = if self.deaf() { "" } else { "BOOM!  " };
        self.print_message(&format!("{boom}They explode!"));
        let hero = self.hero.position;
        self.wake_monsters_near(hero.x, hero.y, (BOLT_LIM + 1) * (BOLT_LIM + 1));
        self.exercise(A_STR, false);
        let you = self.creature_type(Creature::Hero);
        if !you.breathless() || you.has_eyes() {
            self.potion_vapors(object);
        }
        self.use_up_all(object);
        self.lose_hit_points(damage, "alchemic blast");
        true
    }

    /// Puts potion `object` in the inventory, saying `drop_msg` if it will
    /// not go.
    /// C: potion.c:hold_potion()
    fn hold_potion(&mut self, object: ObjectId, drop_msg: &str) {
        let cap = self.near_capacity();
        let save = self.flags.pickup_burden;
        self.flags.pickup_burden = save.max(cap);
        // C's obj_extract_self(), which unlike freeinv() does nothing
        // else about what is carried.
        self.extract_object(object);
        self.hold_another_object(object, Some(drop_msg), None);
        self.flags.pickup_burden = save;
        self.update_inventory();
    }

    /// Whether the hero sees `object`, which they have, glow: also their own
    /// blindfold, which they see around.
    pub(crate) fn sees_own_object_glow(&self, object: ObjectId) -> bool {
        !self.blind()
            || (self.worn.blindfold == Some(object)
                && self.hero.properties[BLINDED].extrinsic != 0
                && !self.eyes_blinded())
    }

    /// Dips `object` into potion of water `potion`, which glows if it is
    /// `seen`: whether it did anything.
    /// C: potion.c:H2Opotion_dip()
    pub(crate) fn water_potion_dip(
        &mut self,
        potion: ObjectId,
        object: ObjectId,
        seen: bool,
        object_phrase: &str,
    ) -> bool {
        let p = self.objects.get(potion);
        let (blessed, cursed, known) = (p.blessed, p.cursed, p.buc_known && p.description_known);
        let o = self.objects.get(object);
        // What to do, how it looks, and what a shop charges for it: adding a
        // blessing or a curse only raises the price.
        type Change = (
            fn(&mut Game, ObjectId),
            &'static str,
            Option<crate::shop::goods::Alteration>,
        );
        use crate::shop::goods::Alteration;
        let (function, color, cost): Change = match (blessed, cursed) {
            (true, _) if o.cursed => (Game::uncurse, "amber", Some(Alteration::Uncurse)),
            (true, _) if !o.blessed => (Game::bless, "light blue", None),
            (_, true) if o.blessed => (Game::unbless, "brown", Some(Alteration::Unbless)),
            (_, true) if !o.cursed => (Game::curse, "black", None),
            (false, false) => {
                self.loop_state.mentioned_water = false;
                let damaged = self.carried(object)
                    && self.water_damage(object, true) != ErosionOutcome::Nothing;
                if self.loop_state.mentioned_water {
                    self.make_known(POT_WATER);
                }
                return damaged;
            }
            _ => return false,
        };
        if seen {
            let color = self.hallucination_color(Some(color));
            self.print_message(&if cost.is_none() {
                format!("{object_phrase} with {} aura.", an(color))
            } else {
                format!("{object_phrase} {color}.")
            });
            self.objects.get_mut(object).buc_known = !self.hallucination();
        } else if !known {
            self.objects.get_mut(object).buc_known = false;
        }
        // Potions of water are the only shop goods whose price depends on
        // their curse/bless state.
        let o = self.objects.get(object);
        if o.unpaid && o.kind == POT_WATER {
            match cost {
                Some(cost) => self.pay_for_alteration(object, cost),
                None => self.bill_higher_price(object),
            }
        }
        function(self, object);
        true
    }

    /// What dipping `o1` into potion `o2` makes, or `STRANGE_OBJECT`.
    /// C: potion.c:mixtype()
    fn mix_type(&mut self, o1: ObjectId, o2: ObjectId) -> i16 {
        let (a, b) = (self.objects.get(o1), self.objects.get(o2));
        let (mut first_type, mut second_type) = (a.kind, b.kind);
        if a.class == POTION_CLASS
            && matches!(
                second_type,
                POT_GAIN_LEVEL
                    | POT_GAIN_ENERGY
                    | POT_HEALING
                    | POT_EXTRA_HEALING
                    | POT_FULL_HEALING
                    | POT_ENLIGHTENMENT
                    | POT_FRUIT_JUICE
            )
        {
            std::mem::swap(&mut first_type, &mut second_type);
        }
        match (first_type, second_type) {
            (POT_HEALING, POT_SPEED | POT_GAIN_LEVEL | POT_GAIN_ENERGY) => POT_EXTRA_HEALING,
            (POT_EXTRA_HEALING, POT_GAIN_LEVEL | POT_GAIN_ENERGY) => POT_FULL_HEALING,
            (POT_FULL_HEALING, POT_GAIN_LEVEL | POT_GAIN_ENERGY) => POT_GAIN_ABILITY,
            (POT_HEALING | POT_EXTRA_HEALING | POT_FULL_HEALING | UNICORN_HORN, POT_SICKNESS) => {
                POT_FRUIT_JUICE
            }
            (
                POT_HEALING | POT_EXTRA_HEALING | POT_FULL_HEALING | UNICORN_HORN,
                POT_HALLUCINATION | POT_BLINDNESS | POT_CONFUSION,
            ) => POT_WATER,
            (AMETHYST, POT_BOOZE) => POT_FRUIT_JUICE,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_CONFUSION) => {
                if self.rng.below(3) != 0 {
                    POT_BOOZE
                } else {
                    POT_ENLIGHTENMENT
                }
            }
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_HEALING) => POT_EXTRA_HEALING,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_EXTRA_HEALING) => POT_FULL_HEALING,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_FULL_HEALING) => POT_GAIN_ABILITY,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_FRUIT_JUICE) => POT_SEE_INVISIBLE,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_BOOZE) => POT_HALLUCINATION,
            (POT_FRUIT_JUICE, POT_SICKNESS) => POT_SICKNESS,
            (POT_FRUIT_JUICE, POT_ENLIGHTENMENT | POT_SPEED) => POT_BOOZE,
            (POT_FRUIT_JUICE, POT_GAIN_LEVEL | POT_GAIN_ENERGY) => POT_SEE_INVISIBLE,
            (POT_ENLIGHTENMENT, POT_LEVITATION) if self.rng.below(3) != 0 => POT_GAIN_LEVEL,
            (POT_ENLIGHTENMENT, POT_FRUIT_JUICE) => POT_BOOZE,
            (POT_ENLIGHTENMENT, POT_BOOZE) => POT_CONFUSION,
            _ => STRANGE_OBJECT,
        }
    }
}
