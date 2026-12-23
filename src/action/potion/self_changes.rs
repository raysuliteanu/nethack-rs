// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from do_name.c, attrib.c, mon.c, polyself.c,
// eat.c, trap.c, hack.c and invent.c. The Git history records each change and
// its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright 1988, 1989, 1990, 1992, M. Stephenson
// Copyright (c) Derek S. Ray, 2015.
// Copyright (C) 1987, 1988, 1989 by Ken Arromdee
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Hallucinated words, and the changes of the hero's self that things
//! worn or drunk make: alignment, sex, floating, hit points.
//! C: do_name.c
//! C: attrib.c
//! C: mon.c
//! C: polyself.c
//! C: eat.c
//! C: trap.c
//! C: hack.c
//! C: invent.c

use crate::game::Game;
use crate::monster::traits::Creature;
use crate::tables::ids::*;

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
    pub(crate) fn hallucination_color(&mut self, preferred: Option<&'static str>) -> &'static str {
        match preferred {
            Some(color) if !self.hallucination() => color,
            _ => HCOLORS[self.rng.below_on_display_rng(HCOLORS.len() as i32) as usize],
        }
    }

    /// A random color.
    /// C: do_name.c:rndcolor()
    pub(in crate::action) fn random_color(&mut self) -> &'static str {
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
    pub(crate) fn hallucination_liquid(&mut self, preferred: &'static str) -> &'static str {
        if !self.hallucination() || self.program_state.game_over {
            return preferred;
        }
        let i = self.rng.below_on_display_rng(HLIQUIDS.len() as i32 + 1);
        HLIQUIDS.get(i as usize).copied().unwrap_or(preferred)
    }

    /// Changes the hero's alignment to `new`: a helm of opposite
    /// alignment going on (`helm_on`) or coming off.
    /// C: attrib.c:uchangealign()
    pub(in crate::action) fn hero_change_alignment(&mut self, new: i8, helm_on: bool) {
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
    pub(crate) fn adjust_alignment(&mut self, n: i32) {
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
    pub(crate) fn change_sex(&mut self) {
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
    pub(super) fn update_mimicked_food(&mut self) {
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
    pub(crate) fn float_up(&mut self) {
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
    pub(crate) fn float_down(&mut self, intrinsic_mask: i64, extrinsic_mask: i64) -> bool {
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
    pub(crate) fn lose_hit_points<'a>(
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
    pub(super) fn learn_unseen_inventory(&mut self) {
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
