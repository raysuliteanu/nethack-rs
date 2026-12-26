// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from allmain.c, windows.c, files.c, mkobj.c,
// cmd.c, track.c, detect.c, do_wear.c, eat.c, spell.c, engrave.c, do.c,
// apply.c, dig.c, lock.c, pray.c, steal.c, shk.c, mkmaze.c, mon.c, trap.c and
// hack.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) D. Cohrs, 1993.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2015.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) M. Stephenson 1988
// Copyright (c) Michael Allison, 2012.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Benson I. Margulies, Mike Stephenson, Steve Linhart, 1989.
// Copyright (c) Pasi Kallinen, 2018.
// NetHack may be freely redistributed.  See license for details.

//! The start of play and the move loop (`allmain.c`).
//!
//! C: allmain.c

use nethack_data::support::coord::Coord;
use std::path::Path;

use crate::game::{Game, HeroExtras, NewGameError, ObjectId};
use crate::lua::core_state::{NHCORE_RESTORE_OLD_GAME, NHCORE_START_NEW_GAME};
use crate::object::names::wish_parsing::Wish;
use nethack_data::support::calendar::{LocalTime, friday_13th, phase_of_the_moon};
use nethack_data::tables::Species;
use nethack_data::tables::ids::{COIN_CLASS, PM_CLERIC};

/// C: FULL_MOON, NEW_MOON
const NEW_MOON: i32 = 0;
pub(crate) const FULL_MOON: i32 = 4;

/// Movement points per turn at speed 12.
/// C: NORMAL_SPEED
pub(crate) const NORMAL_SPEED: i32 = 12;

impl Game {
    /// Creates the game's windows and shows the empty message and map
    /// windows. C first starts the sound library and maybe a splash
    /// screen, which the oracle has neither of.
    /// C: allmain.c:init_sound_disp_gamewindows()
    /// C: windows.c:adjust_menu_promptstyle()
    pub fn init_sound_display_windows(&mut self) {
        use crate::interface::window::WindowKind;
        self.interface.windows.message = self.window.create_window(WindowKind::Message);
        self.status_initialize(false);
        self.interface.windows.map = self.window.create_window(WindowKind::Map);
        self.interface.windows.inventory = self.window.create_window(WindowKind::Menu);
        self.adjust_menu_prompt_style();
        self.window.start_menu(self.interface.windows.inventory, 0);
        self.window.end_menu(self.interface.windows.inventory, None);
        self.window
            .display_window(self.interface.windows.message, false);
        self.display.clear_glyph_buffer();
        self.window
            .display_window(self.interface.windows.map, false);
    }

    /// The rest of C `newgame()` after the starting pet: the starting
    /// inventory, attributes, skills and discoveries, the legacy text,
    /// and `welcome()`.
    ///
    /// C redraws the screen and the status line after the inventory
    /// (`redraw_screen()`, `flush_screen()`, `update_status_lines()`), shows the legacy text, and
    /// `welcome()` greets the hero; those come with Phase 5.5.4 to 5.5.6.
    /// C has no `reroll` or wizard-mode kit here unless the options ask.
    /// C: allmain.c:newgame()
    pub(crate) fn new_game_after_pet(&mut self, data_dir: &Path) -> Result<(), NewGameError> {
        let mut last_reroll_time = None;
        let mut rerolls_this_second = 0;
        loop {
            self.hero_init_inventory_attributes();
            self.redraw_screen();
            self.flush_screen(true);
            self.update_status_lines();
            last_reroll_time.get_or_insert(self.clock.now);
            if !self.hero.roleplay.reroll || !self.asks_for_reroll() {
                break;
            }
            // Too many rerolls in a second ask whether to go on.
            if self.options.system.max_reroll_rate > 0 {
                let mut stops = false;
                loop {
                    if last_reroll_time != Some(self.clock.now) {
                        last_reroll_time = Some(self.clock.now);
                        rerolls_this_second = 1;
                    } else if rerolls_this_second >= self.options.system.max_reroll_rate {
                        if !self.ask_carefully(true, "Continue rerolling?") {
                            stops = true;
                            break;
                        }
                        continue;
                    } else {
                        rerolls_this_second += 1;
                    }
                    break;
                }
                if stops {
                    break;
                }
            }
            self.hero.roleplay.reroll_count += 1;
        }
        self.hero_init_skills_discoveries();
        if self.options.wizard_mode {
            self.read_wizard_kit();
            self.deliver_objects(false);
        }
        if self.flags.legacy {
            let message_id = if self.hero.roleplay.pauper {
                "pauper_legacy"
            } else {
                "legacy"
            };
            self.show_quest_text(data_dir, message_id)?;
        }
        self.program.state.something_worth_saving = true;
        self.save_current_state();
        self.welcome(true);
        self.options.accessibility.notices_blocked -= 1; // Now monsters can be noticed.
        if self.options.accessibility.map_changes {
            self.look_around_command();
        } else {
            self.notice_all_monsters(true);
        }
        Ok(())
    }

    /// Gives the hero the things that the file named by `WIZKIT` wishes for, one on
    /// a line.
    /// C: files.c:read_wizkit()
    /// C: files.c:fopen_wizkit_file()
    /// C: files.c:proc_wizkit_line()
    fn read_wizard_kit(&mut self) {
        let Some(text) = self.wizard_kit_text() else {
            return;
        };
        self.options.begin_config_errors(true, "WIZKIT", false);
        self.parse_config_text(&text, |game, line| {
            match game.read_object_name(Some(line.as_bytes())) {
                Ok(Wish::Object(object)) => {
                    game.context.remember_wish(&game.options, line);
                    game.add_kit_object(object);
                    true
                }
                Ok(Wish::NoWish | Wish::Denied | Wish::Terrain) => true,
                Ok(Wish::Nothing) | Err(_) => {
                    let start: String = line.chars().take(60).collect();
                    game.config_error(&format!("Bad wizkit item: \"{start}\""));
                    false
                }
            }
        });
        self.end_config_errors();
    }

    /// What is in the file that `WIZKIT` names, there or in the home directory.
    /// C: files.c:fopen_wizkit_file()
    fn wizard_kit_text(&mut self) -> Option<String> {
        let wanted = crate::options::environment_variable("WIZKIT");
        if let Some(name) = wanted.filter(|name| !name.is_empty()) {
            self.options.state.wizard_kit = name;
        }
        let name = self.options.state.wizard_kit.clone();
        if name.is_empty() {
            return None;
        }
        let code = |error: &std::io::Error| error.raw_os_error().unwrap_or(0);
        // The player names the file, so it is read with the player's rights.
        match crate::program::configuration::read_as_player(&name) {
            Ok(text) => return Some(String::from_utf8_lossy(&text).into_owned()),
            Err(error) => {
                let text = format!(
                    "Couldn't open requested wizkit file {name} ({}).",
                    code(&error)
                );
                self.window.raw_print(&text);
                self.window.wait_synch();
            }
        }
        let home = crate::options::environment_variable("HOME");
        let path = home.map_or(name.clone(), |home| format!("{home}/{name}"));
        match crate::program::configuration::read_as_player(&path) {
            Ok(text) => Some(String::from_utf8_lossy(&text).into_owned()),
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    let text = format!(
                        "Couldn't open default gw.wizkit file {path} ({}).",
                        code(&error)
                    );
                    self.window.raw_print(&text);
                    self.window.wait_synch();
                }
                None
            }
        }
    }

    /// Puts `object` in the inventory, or if that is full has it arrive with the
    /// hero.
    /// C: files.c:wizkit_addinv()
    fn add_kit_object(&mut self, object: ObjectId) {
        self.observe_object(object);
        if self.hero_extras.role.species == PM_CLERIC {
            self.objects.get_mut(object).buc_known = true;
        }
        let is_gold = self.objects.get(object).class == COIN_CLASS;
        if !is_gold
            && self.hero_extras.inventory_count(&self.objects, false) >= 52
            && self.merge_choice(object).is_none()
        {
            self.add_to_migration(object);
            let o = self.objects.get_mut(object);
            o.position = Coord { x: 0, y: 1 }; // The first level.
            // C keeps a migrating object's destination in its worn mask.
            o.worn_mask = nethack_data::tables::WornSlots::from_bits_retain(
                crate::action::drop::MIGR_WITH_HERO
                    | crate::action::drop::MIGR_NOBREAK
                    | crate::action::drop::MIGR_NOSCATTER,
            );
        } else {
            self.add_to_inventory(object);
        }
    }

    /// Greets the hero of a new or a restored game, after the core Lua state's
    /// hook for it. A returning hero is described by their innate form, with
    /// the alignment and sex only if they have changed.
    /// C: allmain.c:welcome()
    pub(crate) fn welcome(&mut self, new_game: bool) {
        self.core_call(if new_game {
            NHCORE_START_NEW_GAME
        } else {
            NHCORE_RESTORE_OLD_GAME
        });
        if !new_game && self.hero.is_polymorphed() && self.hero_extras.is_genocided(&self.catalog) {
            // Death via self-genocide is pending.
            let dead = self.dead_inside();
            self.print_message(&format!("You're back, but you still feel {dead} inside."));
            return;
        }
        if self.hero.hallucination() {
            self.print_message("NetHack is filmed in front of an undead studio audience.");
        }
        let female = if self.hero.is_polymorphed() {
            self.hero.own_female
        } else {
            self.flags.female
        };
        let [current, original] = self.hero.base_alignments;
        let adrift = self.hero.alignment.kind != current;
        let mut buf = String::new();
        if adrift {
            let alignment = crate::hero::role::alignment_text(self.hero.alignment.kind);
            buf = format!(" adrift {alignment}");
        } else if new_game || original != current {
            buf = format!(" {}", crate::hero::role::alignment_text(current));
        }
        const ROLE_MALE: i16 = 0x1000;
        const ROLE_FEMALE: i16 = 0x2000;
        let tells_gender = if new_game {
            self.hero_extras.role.allow & crate::hero::role::ROLE_GENDMASK
                == (ROLE_MALE | ROLE_FEMALE)
        } else {
            i32::from(female) != self.flags.initial_gender
        };
        if self.hero_extras.role.name.female.is_none() && tells_gender {
            let adjective = nethack_data::tables::GENDERS[usize::from(female)].adjective;
            buf.push_str(&format!(" {}", adjective.unwrap_or_default()));
        }
        let role_name = match (female, self.hero_extras.role.name.female) {
            (true, Some(f)) => f,
            _ => self.hero_extras.role.name.male.unwrap_or_default(),
        };
        buf.push_str(&format!(
            " {} {}",
            self.hero_extras.race.adjective.unwrap_or_default(),
            role_name
        ));
        let hello = self.hero_extras.hello(&self.monsters, None);
        let name = &self.hero_extras.player_name;
        let msg = if new_game {
            format!("{hello} {name}, welcome to NetHack!  You are a{buf}.")
        } else {
            format!("{hello} {name}, the{buf}, welcome back to NetHack!")
        };
        self.print_message(&msg);
        if !new_game {
            // In Gehennom, as when first entering it.
            self.hellish_smoke_message();
            self.recall_annotation();
            return;
        }
        // So that there is always a major event.
        let text = format!(
            "{} the{buf} entered the dungeon",
            self.hero_extras.player_name
        );
        self.live_log(crate::command::chronicle::LOG_ACHIEVEMENT, &text);
    }

    /// Starts the move loop: the moon and Friday the 13th and, for a new game,
    /// its random encoding, the starting gear's effects, autopickup where the
    /// hero stands, and the hero's first movement points.
    /// C: allmain.c:moveloop_preamble()
    pub fn move_loop_preamble(&mut self, resuming: bool) {
        if resuming && self.options.instance_flags.deferred_x {
            self.explore_mode_command();
        }
        // C starts `hero_sequence` at this too, for turn 1.
        self.context.loop_state.hero_sequence = self.clock.moves << 3;
        let now = LocalTime::from_epoch(self.clock.now);
        self.flags.moon_phase = phase_of_the_moon(&now) as u32;
        match self.flags.moon_phase as i32 {
            FULL_MOON => {
                self.you("are lucky!  Full moon tonight.");
                self.hero.change_luck(1);
            }
            NEW_MOON => self.print_message("Be careful!  New moon tonight."),
            _ => {}
        }
        self.flags.friday_13th = friday_13th(&now);
        if self.flags.friday_13th {
            self.print_message("Watch out!  Bad things can happen on Friday the 13th.");
            self.hero.change_luck(-1);
        }

        if !resuming {
            self.program.state.beyond_savefile_load = true;
            self.context.action.random_encoding = self.rng.roll(9000);
            self.set_wear_all();
            // Nothing carried counts as just picked up any more.
            for o in self.objects.object_chain(self.hero_extras.inventory) {
                self.objects.get_mut(o).previously_picked_up = false;
            }
            self.pickup(1);
            self.context.action.seer_turn = i64::from(self.rng.roll(30));
            self.hero.movement = NORMAL_SPEED as i16;
            self.hero_extras.init_track();
        }
        self.display.state.redraw_status = true;
        if resuming {
            let nethack_data::support::coord::Coord { x, y } = self.hero.position;
            self.read_engraving_at(x, y); // Subset of pickup().
            self.catch_up_shop_repairs();
        }
        self.encumbrance_message();
        if std::mem::take(&mut self.context.defer_see_monsters) {
            self.see_monsters();
        }
        self.hero.previous_level.level = self.hero.level.level;
        self.context.action.hero_moved = false;
        self.program.state.in_move_loop = true;
        if self.options.instance_flags.perm_invent {
            self.update_inventory();
        }
    }

    /// Takes the hero of a new game to the tutorial, if the player wants that.
    /// C: allmain.c:maybe_do_tutorial()
    pub(crate) fn offer_tutorial(&mut self) {
        let tutorial = self
            .topology
            .special_levels
            .iter()
            .find(|level| level.definition.name.eq_ignore_ascii_case("tut-1"));
        let Some(tutorial) = tutorial.map(|level| level.address) else {
            return;
        };
        if self.ask_for_tutorial() {
            self.hero.came_from = self.hero.level;
            self.options.instance_flags.no_followers = true;
            let text = Some("Entering the tutorial.");
            self.hero
                .schedule_level_change(&mut self.context, tutorial, 0, text, None);
            self.do_deferred_level_change();
            self.recalculate_vision(0);
            self.redraw_screen();
            self.options.instance_flags.no_followers = false;
        } else {
            // No tutorial, so the player's mention_decor counts now.
            self.read_player_config_for(crate::options::OptionId::MentionDecor);
        }
    }

    /// One pass of the move loop: if the hero's last command took time,
    /// the turns that pass until the hero can move again; then refreshes
    /// what the hero sees and reads and runs a command, or carries on an
    /// occupation, a count or a run.
    /// C: allmain.c:moveloop_core()
    /// C: mkobj.c:clear_splitobjs()
    pub fn move_loop_core(&mut self) {
        self.window.get_event();
        self.shuffle_customizations();
        self.free_dead_objects();
        if self.context.action.bypasses {
            self.clear_bypasses();
        }
        // C's sanity_check() runs only with the sanity_check option or
        // the fuzzer.
        if self.context.action.resume_wish {
            self.make_wish(); // Player resumed game after dropping connection.
        }

        if self.context.action.hero_moved {
            // Actual time passed.
            self.hero.movement -= NORMAL_SPEED as i16;
            loop {
                // The hero can't move this turn.
                self.encumbrance_message();
                self.context.action.monster_moving = true;
                if self.context.loop_state.pending_terrain_effects != 0 {
                    self.terrain_effects();
                    self.context.loop_state.pending_terrain_effects = 0;
                }
                let mut monsters_can_move;
                loop {
                    monsters_can_move = self.move_monsters();
                    if self.hero.movement >= NORMAL_SPEED as i16 {
                        break; // it's now the hero's turn
                    }
                    if !monsters_can_move {
                        break;
                    }
                }
                self.context.action.monster_moving = false;
                // After the monsters' moves, which may change the load.
                self.context.loop_state.encumbrance = self.near_capacity();

                if !monsters_can_move && self.hero.movement < NORMAL_SPEED as i16 {
                    self.new_turn();
                }
                if self.hero.movement >= NORMAL_SPEED as i16 {
                    break;
                }
            }

            // Once per action that took the hero time.
            self.context.loop_state.hero_sequence += 1;
            self.encumbrance_message();
            if self.options.instance_flags.highlight_delta != 0 {
                self.end_highlights();
            }
            if self.clock.moves >= self.context.action.seer_turn {
                if (self.hero.special_items.amulet || self.hero.clairvoyant())
                    && !self.topology.in_endgame(self.hero.level)
                    && !self.hero.clairvoyance_blocked()
                {
                    self.map_vicinity(None);
                }
                // On average again 30 turns from now.
                self.context.action.seer_turn =
                    self.clock.moves + i64::from(self.rng.range(31, 15));
            }
            if self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::HOLD_LAVA {
                self.sink_into_lava();
            } else if !self.hero.moved {
                // When/if hero escapes from lava, he can't just stay there.
                self.pool_effects(false);
            }
            if self.underwater() {
                self.under_water(0);
            } else if self.hero.buried {
                self.under_ground(0);
            }
            self.see_nearby_monsters();
        }

        // Once per input.
        self.context.action.object_split.parent_id = 0;
        self.context.action.object_split.child_id = 0;
        // The Amulet of Yendor gives a wish when initially picked up.
        if self.hero.special_items.amulet && !self.hero.events.amulet_wish {
            self.hero.events.amulet_wish = true;
            let messages = self.interface.windows.message;
            self.window.display_window(messages, true);
            self.urgent_message("The Amulet is bestowing a wish upon you!");
            self.make_wish();
        }
        self.find_armor_class();
        if !self.context.action.multi_turn_move || self.hero.blind() {
            if self.hero.hallucination() {
                // Everything looks different again.
                self.see_monsters();
                self.see_objects();
                self.see_traps();
                if self.hero.swallowed {
                    self.swallowed(false);
                }
            } else if self.hero.unblind_telepathy()
                || self.hero.warning()
                || self.hero.warn_of_monster()
                || self.level.any_visible_region()
            {
                self.see_monsters();
            }
            if self.display.vision.full_recalc {
                self.recalculate_vision(0);
            }
        }
        if self.display.state.update_status || self.display.state.redraw_status {
            self.update_status_lines();
            self.cursor_on_hero();
        } else if self.display.state.update_status_time {
            self.update_time_status();
            self.cursor_on_hero();
        }
        self.monster_every_turn_effect(crate::monster::traits::Creature::Hero);
        self.context.action.hero_moved = true;

        if self.context.multi_turn >= 0 && self.context.loop_state.occupation.is_some() {
            let occupation = self
                .context
                .loop_state
                .occupation
                .expect("is_some() was checked above");
            if self.run_occupation(occupation) == 0 {
                self.context.loop_state.occupation = None;
            }
            if self.monster_nearby() {
                self.stop_occupation();
                self.context.reset_eat();
            }
            self.run_mode_delay_output();
            return;
        }

        self.hero.moved = false;
        if self.context.multi_turn > 0 {
            self.look_around();
            self.run_mode_delay_output();
            if self.context.multi_turn == 0 {
                // lookaround() may clear multi.
                self.context.action.hero_moved = false;
                return;
            }
            if self.context.action.multi_turn_move {
                if self.context.multi_turn < crate::dungeon::level::COLNO as i32 {
                    self.context.multi_turn -= 1;
                    if self.context.multi_turn == 0 {
                        self.end_running(true);
                    }
                }
                self.move_hero();
            } else {
                self.context.multi_turn -= 1;
                assert!(
                    self.context.command_count != 0,
                    "a repeat has a count; C's nhassert() reports otherwise with impossible()"
                );
                let key = self.context.command_key;
                self.run_command(key);
            }
        } else if self.context.multi_turn == 0 {
            if cfg!(target_os = "linux") {
                self.check_mail_status();
            }
            self.run_command(0);
        }
        if self.hero.level_change_flags != 0 {
            // Change level after rhack().
            self.do_deferred_level_change();
        }
        if self.display.vision.full_recalc {
            self.recalculate_vision(0);
        }
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        self.bring_into_view(x, y);
        // When running in non-tport mode, domove() does this.
        if (self.context.action.run_mode == 0 || self.flags.runmode == RUN_TPORT)
            && self.context.multi_turn != 0
            && (if !self.context.action.travel {
                self.context.multi_turn % 7 == 0
            } else {
                self.clock.moves % 7 == 0
            })
        {
            if self.flags.time && self.context.action.run_mode != 0 {
                self.display.state.update_status = true;
            }
            let map = self.interface.windows.map;
            self.window.display_window(map, false);
        }
        self.run_core_callbacks(crate::lua::core_state::NHCB_END_TURN, "moveloop_core");
    }

    /// The part of the move loop when both the hero and the monsters are
    /// out of movement: a new turn, with everything that happens once a
    /// turn.
    /// C: allmain.c:moveloop_core()
    fn new_turn(&mut self) {
        self.context.loop_state.lycanthropy_changes = 0;
        self.monster_distress();
        // Reallocate movement to the monsters, which leaves their list as it is.
        for m in self.monsters.monster_chain(self.level.monsters) {
            let monsters_moved = self.monster_movement(m, true);
            self.monsters.get_mut(m).movement += monsters_moved;
        }
        // Occasionally another monster; it loses its first turn.
        self.maybe_generate_random_monster();
        let load = self.context.loop_state.encumbrance;
        self.hero_movement_amount(load);
        self.record_hero_track();

        self.clock.moves += 1;
        // Never let 'moves' wrap.
        if self.clock.moves >= 1_000_000_000 {
            let messages = self.interface.windows.message;
            self.window.display_window(messages, true);
            self.urgent_message("The dungeon capitulates.");
            self.end_game_alive(crate::end_of_game::Death::Escaped);
        }
        self.context.loop_state.hero_sequence = self.clock.moves << 3;
        if self.flags.time && self.context.action.run_mode == 0 {
            self.display.state.update_status_time = true;
        }

        // Once-per-turn things.
        self.core_call(crate::lua::core_state::NHCORE_MOVELOOP_TURN);
        if self.hero.glib() {
            self.slippery_fingers();
        }
        self.process_timeouts();
        self.run_regions();
        if self.hero.prayer_timeout != 0 {
            self.hero.prayer_timeout -= 1;
        }
        if self.hero.invulnerable {
            // In tip-top shape for now.
            self.context.loop_state.encumbrance = crate::hero::movement::UNENCUMBERED;
        } else if if !self.hero.is_polymorphed() {
            self.hero.hit_points < self.hero.max_hit_points
        } else {
            self.hero.polymorph_hit_points < self.hero.polymorph_max_hit_points
                || self.catalog.monster_types[self.hero.current_species.index()].symbol
                    == nethack_data::tables::ids::S_EEL
        } {
            let load = self.context.loop_state.encumbrance;
            self.regenerate_hit_points(load);
        }
        // Moving around while encumbered is hard work.
        if self.context.loop_state.encumbrance > crate::hero::movement::MOD_ENCUMBER
            && self.hero.moved
        {
            let period =
                if self.context.loop_state.encumbrance < crate::hero::movement::EXT_ENCUMBER {
                    30
                } else {
                    10
                };
            if self.clock.moves % period == 0 {
                self.overexert_hit_points();
            }
        }
        let load = self.context.loop_state.encumbrance;
        self.regenerate_energy(load);

        if !self.hero.invulnerable {
            if self.hero.teleportation() && self.rng.below(85) == 0 {
                let old = self.hero.position;
                self.teleport_hero(None);
                if self.hero.position != old {
                    if self.leashed_pet_is_away() {
                        self.pull_on_leashes(old);
                    }
                    // Clear the keystrokes that would be repeated.
                    self.context.loop_state.canned_queue.clear();
                    self.context.loop_state.repeat_queue.clear();
                }
            }
            // A delayed change may not be valid any more.
            if (self.context.loop_state.change == 1 && !self.hero.polymorph())
                || (self.context.loop_state.change == 2
                    && self.hero.lycanthropy == nethack_data::tables::ids::NON_PM)
            {
                self.context.loop_state.change = 0;
            }
            if self.hero.polymorph() && self.rng.below(100) == 0 {
                self.context.loop_state.change = 1;
            } else if self.hero.lycanthropy >= nethack_data::tables::ids::LOW_PM
                && !self.hero.is_polymorphed()
                && self.rng.below(80 - 20 * i32::from(self.clock.night())) == 0
            {
                self.context.loop_state.change = 2;
            }
            if self.context.loop_state.change != 0
                && !self.hero.unchanging()
                && self.context.multi_turn >= 0
            {
                self.stop_occupation();
                if self.context.loop_state.change == 1 {
                    self.polymorph_hero(crate::hero::polymorph::PolymorphOptions::default());
                } else {
                    self.hero_turns_beast();
                }
                self.context.loop_state.change = 0;
            }
        }

        if self.hero.searching() && !self.level.no_auto_search && self.context.multi_turn >= 0 {
            self.search(true);
        }
        if self.hero.warning() {
            self.reveal_warned_monsters();
        }
        if self.context.loop_state.lycanthropy_changes != 0 {
            // Update innate intrinsics (mainly Drain_resistance).
            self.set_hero_as_monster();
        }
        self.master_key_trap_warning();
        self.ambient_sounds();
        self.do_storms();
        self.get_hungry();
        self.hero_extras.age_spells();
        self.check_exercise();
        self.in_vault();
        if self.hero.special_items.amulet {
            self.amulet_turn();
        }
        let dexterity = i32::from(self.current_attribute(nethack_data::tables::ids::A_DEX));
        if self.rng.below(40 + dexterity * 3) == 0 {
            let count = self.rng.roll(3);
            self.hero_wipe_engraving(count);
        }
        if self.hero.events.demigod && !self.hero.invulnerable {
            let hero = &mut self.hero;
            hero.intervention_countdown = hero.intervention_countdown.saturating_sub(1);
            if hero.intervention_countdown == 0 {
                self.wizard_intervenes();
                self.hero.intervention_countdown = self.rng.range(200, 50) as u32;
            }
        }
        // Vision is updated as bubbles move.
        self.drifting_things_move();

        // When immobile, the count is in turns.
        if self.context.multi_turn < 0 {
            self.run_mode_delay_output();
            self.context.multi_turn += 1;
            if self.context.multi_turn == 0 {
                self.end_multi_turn(None);
                // If unmul() caused a level change, take it now.
                if self.hero.level_change_flags != 0 {
                    self.do_deferred_level_change();
                }
            }
        }
    }

    /// A small chance of a new random monster.
    /// C: allmain.c:maybe_generate_rnd_mon()
    fn maybe_generate_random_monster(&mut self) {
        let hero_level = self.hero.level;
        let deeper_than_castle = self
            .topology
            .named_levels
            .get("castle")
            .is_some_and(|&castle| self.topology.depth(hero_level) > self.topology.depth(castle));
        let n = if self.hero.events.demigod {
            25
        } else if deeper_than_castle {
            50
        } else {
            70
        };
        if self.rng.below(n) == 0 {
            self.make_monster(
                None,
                Coord { x: 0, y: 0 },
                nethack_data::tables::ids::NO_MM_FLAGS,
            );
        }
    }

    /// How much the hero moves this turn: the form's speed, intrinsic or
    /// extrinsic speed, and the load.
    /// C: allmain.c:u_calc_moveamt()
    fn hero_movement_amount(&mut self, load: i32) {
        let mut move_amount =
            i32::from(self.catalog.monster_types[self.hero.current_species.index()].speed);
        if let Some(steed) = self.hero.steed.filter(|_| self.hero.moved) {
            // Your speed doesn't augment steed's speed.
            move_amount = i32::from(self.monster_movement(steed, true));
        } else if self.hero.very_fast() {
            // A free action on 2/3 of turns.
            if self.rng.below(3) != 0 {
                move_amount += NORMAL_SPEED;
            }
        } else if self.hero.fast() {
            // A free action on 1/3 of turns.
            if self.rng.below(3) == 0 {
                move_amount += NORMAL_SPEED;
            }
        }
        match load {
            crate::hero::movement::UNENCUMBERED => {}
            crate::hero::movement::SLT_ENCUMBER => move_amount -= move_amount / 4,
            crate::hero::movement::MOD_ENCUMBER => move_amount -= move_amount / 2,
            crate::hero::movement::HVY_ENCUMBER => move_amount -= (move_amount * 3) / 4,
            crate::hero::movement::EXT_ENCUMBER => move_amount -= (move_amount * 7) / 8,
            _ => {}
        }
        self.hero.movement += move_amount as i16;
        if self.hero.movement < 0 {
            self.hero.movement = 0;
        }
    }

    /// Maybe heals the hero a hit point.
    /// C: allmain.c:regen_hp()
    fn regenerate_hit_points(&mut self, load: i32) {
        let encumbrance_ok = load < crate::hero::movement::MOD_ENCUMBER || !self.hero.moved;
        let mut reached_full = false;
        if self.hero.is_polymorphed() {
            let (x, y) = (self.hero.position.x, self.hero.position.y);
            let hit_points = self.hero.polymorph_hit_points;
            let most = self.hero.polymorph_max_hit_points;
            let t = self.creature_type(crate::monster::traits::Creature::Hero);
            let heal = if hit_points < 1 {
                self.return_to_own_form(); // Shouldn't happen...
                0
            } else if t.symbol == nethack_data::tables::ids::S_EEL
                && !self.is_pool(x, y)
                && !self.topology.is_named(self.hero.level, "water")
                && !self.hero.breathless(&self.catalog)
            {
                // Eel out of water loses hp, similar to monster eels; as hp
                // gets lower, rate of further loss slows down.
                let regenerates = self
                    .hero
                    .has_property(nethack_data::tables::ids::REGENERATION);
                let halved = self
                    .hero
                    .has_property(nethack_data::tables::ids::HALF_PHDAM);
                let loses = hit_points > 1
                    && !regenerates
                    && self.rng.below(hit_points) > self.rng.below(8)
                    && (!halved || self.clock.moves % 2 == 0);
                -i32::from(loses)
            } else if hit_points < most
                && (self.hero.can_regenerate() || (encumbrance_ok && self.clock.moves % 20 == 0))
            {
                1
            } else {
                0
            };
            if heal != 0 {
                self.display.state.update_status = true;
                self.hero.polymorph_hit_points += heal;
                reached_full = self.hero.polymorph_hit_points == self.hero.polymorph_max_hit_points;
            }
        } else if self.hero.hit_points < self.hero.max_hit_points
            && (encumbrance_ok || self.hero.can_regenerate())
        {
            let level_change = self.hero.experience_level
                + i32::from(self.current_attribute(nethack_data::tables::ids::A_CON));
            let mut heal = i32::from(level_change > self.rng.below(100));
            if self.hero.can_regenerate() {
                heal += 1;
            }
            if self.hero.sleepy() && self.hero.fell_asleep_at != 0 {
                heal += 1;
            }
            if heal != 0 {
                self.display.state.update_status = true;
                self.hero.hit_points += heal;
                if self.hero.hit_points > self.hero.max_hit_points {
                    self.hero.hit_points = self.hero.max_hit_points;
                }
                // Stop a voluntary multi-turn activity if now fully
                // healed.
                reached_full = self.hero.hit_points == self.hero.max_hit_points;
            }
        }
        if reached_full {
            self.interrupt_multi_turn("You are in full health.");
        }
    }

    /// Maybe restores some of the hero's magical energy.
    /// C: allmain.c:regen_pw()
    fn regenerate_energy(&mut self, load: i32) {
        let period = (i64::from(nethack_data::tables::ids::MAXULEV as i32) + 8
            - i64::from(self.hero.experience_level))
            * if self.hero_extras.role.species == nethack_data::tables::ids::PM_WIZARD {
                3
            } else {
                4
            }
            / 6;
        if self.hero.energy < self.hero.max_energy
            && ((load < crate::hero::movement::MOD_ENCUMBER && self.clock.moves % period == 0)
                || self.hero.energy_regeneration())
        {
            let mut upper = (i32::from(self.current_attribute(nethack_data::tables::ids::A_WIS))
                + i32::from(self.current_attribute(nethack_data::tables::ids::A_INT)))
                / 15
                + 1;
            if !self.hero.properties[nethack_data::tables::ids::MAGICAL_BREATHING]
                .extrinsic
                .is_empty()
            {
                upper += 2;
            }
            self.hero.energy += self.rng.range(upper, 1);
            if self.hero.energy > self.hero.max_energy {
                self.hero.energy = self.hero.max_energy;
            }
            self.display.state.update_status = true;
            if self.hero.energy == self.hero.max_energy {
                self.interrupt_multi_turn("You feel full of energy.");
            }
        }
    }

    /// Stops a voluntary multi-turn activity, with message `msg`.
    /// C: allmain.c:interrupt_multi()
    fn interrupt_multi_turn(&mut self, msg: &str) {
        if self.context.multi_turn > 0
            && !self.context.action.travel
            && self.context.action.run_mode == 0
        {
            self.set_multi_turn(0);
            if self.flags.verbose {
                self.message_no_repeat(msg);
            }
        }
    }

    /// Stops what the hero is busy doing, saying so.
    /// C: allmain.c:stop_occupation()
    pub(crate) fn stop_occupation(&mut self) {
        if self.context.loop_state.occupation.is_some() {
            if !self.maybe_finished_meal(true) {
                let text = self
                    .context
                    .loop_state
                    .occupation_text
                    .clone()
                    .unwrap_or_default();
                self.you(&format!("stop {text}."));
            }
            self.context.loop_state.occupation = None;
            // In case u.uhs changed.
            self.display.state.update_status = true;
            self.set_multi_turn(0);
        } else if self.context.multi_turn >= 0 {
            self.set_multi_turn(0);
        }
        self.context.loop_state.canned_queue.clear();
    }

    /// Runs one turn of occupation `occupation`; 0 when it is done.
    /// C: cmd.c:timed_occupation()
    fn run_occupation(&mut self, occupation: Occupation) -> i32 {
        let result = match occupation.action {
            OccupationAction::Search => self.search_command().bits(),
            OccupationAction::Wait => self.wait_command().bits(),
            OccupationAction::Engrave => self.engrave(),
            OccupationAction::Eat => self.eat_food(),
            OccupationAction::OpenTin => self.open_tin(),
            OccupationAction::Learn => self.learn(),
            OccupationAction::TakeOff => self.take_off(),
            OccupationAction::SetTrap => self.set_trap(),
            OccupationAction::WipeOff => self.wipe_off(),
            OccupationAction::Dig => i32::from(self.dig()),
            OccupationAction::PickLock => self.pick_at_lock(),
            OccupationAction::ForceLock => self.force_at_lock(),
        };
        if !occupation.timed {
            return result;
        }
        if self.context.multi_turn > 0 {
            self.context.multi_turn -= 1;
        }
        i32::from(self.context.multi_turn > 0)
    }

    /// Remembers where the hero is, for monsters that follow.
    /// C: track.c:settrack()
    pub(crate) fn record_hero_track(&mut self) {
        let stealthy = |o: Option<crate::game::ObjectId>| {
            o.is_some_and(|o| self.objects.get(o).kind == nethack_data::tables::ids::RIN_STEALTH)
        };
        if stealthy(self.hero_extras.worn.left_ring) || stealthy(self.hero_extras.worn.right_ring) {
            return;
        }
        if (self.hero_extras.track_count as usize) < UTSZ {
            self.hero_extras.track_count += 1;
        }
        if self.hero_extras.track_index as usize == UTSZ {
            self.hero_extras.track_index = 0;
        }
        self.hero_extras.track[self.hero_extras.track_index as usize] = self.hero.position;
        self.hero_extras.track_index += 1;
    }
}

impl HeroExtras {
    /// Forgets the hero's trail.
    /// C: track.c:initrack()
    pub(crate) fn init_track(&mut self) {
        self.track_count = 0;
        self.track_index = 0;
        self.track = [nethack_data::support::coord::Coord { x: 0, y: 0 }; UTSZ];
    }
}

/// How many of the hero's past positions are kept.
/// C: UTSZ
pub(crate) const UTSZ: usize = 100;

/// The `runmode` option's values.
/// C: RUN_TPORT, RUN_LEAP, RUN_STEP, RUN_CRAWL
pub(crate) const RUN_TPORT: i32 = 0;
pub(crate) const RUN_LEAP: i32 = 1;
#[expect(dead_code, reason = "a value of C's option that nothing uses yet")]
const RUN_STEP: i32 = 2;
pub(crate) const RUN_CRAWL: i32 = 3;

/// What the hero is busy doing over several turns; C keeps a function
/// pointer in `go.occupation`, which is `timed_occupation()` with the
/// function in `timed_occ_fn` for one repeated by a count.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Occupation {
    /// C: func
    pub(crate) action: OccupationAction,
    pub(crate) timed: bool,
}

/// An occupation's function.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OccupationAction {
    /// C: detect.c:dosearch()
    Search,
    /// C: do_wear.c:take_off()
    TakeOff,
    /// C: eat.c:eatfood()
    Eat,
    /// C: eat.c:opentin()
    OpenTin,
    /// C: spell.c:learn()
    Learn,
    /// C: engrave.c:engrave()
    Engrave,
    /// C: do.c:donull()
    Wait,
    /// C: apply.c:set_trap()
    SetTrap,
    /// C: do.c:wipeoff()
    WipeOff,
    /// C: dig.c:dig()
    Dig,
    /// C: lock.c:picklock()
    PickLock,
    /// C: lock.c:forcelock()
    ForceLock,
}

/// What the hero does when a helpless spell ends; C keeps a function
/// pointer in `ga.afternmv`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AfterMove {
    /// C: do_wear.c:Armor_on() and the like
    ArmorOn(crate::action::wear::ArmorSlot),
    /// C: eat.c:Hear_again()
    HearAgain,
    /// C: eat.c:unfaint()
    Unfaint,
    /// C: pray.c:prayer_done()
    FinishPrayer,
    /// C: do_wear.c:Armor_off() and the like
    ArmorOff(crate::action::wear::ArmorSlot),
    /// C: steal.c:stealarm()
    ArmorStolen,
    /// C: steal.c:unstolenarm()
    ArmorKept,
    /// A monster of this type is digested.
    /// C: eat.c:Finish_digestion()
    FinishDigestion(Species),
    /// C: eat.c:eatmdone()
    StopMimicking,
}

/// The move loop's state that C keeps in globals and statics outside
/// `struct you` and the context.
#[derive(Clone, Debug, Default)]
pub(crate) struct LoopState {
    /// The terrain effects some monster still has to face
    /// (`NONFLYER_VS_LIQUID`, `CANDROWN_VS_LIQUID`).
    /// C: gp.pending_terrain_effects
    pub(crate) pending_terrain_effects: i64,
    /// Where the player clicked, or looked through a menu; not on the map if
    /// nowhere.
    /// C: gc.clicklook_cc
    pub(crate) click_position: nethack_data::support::coord::Coord,
    /// The parameter that the key typed last gives its command.
    /// C: gc.cmd_bind->param
    pub(crate) command_parameter: Option<String>,
    /// `#whatdoes` has said how to get more help.
    /// C: once, a static of dowhatdoes()
    pub(crate) explained_key_help: bool,
    /// The hero died falling off their steed.
    /// C: svk.killer.name
    pub(crate) riding_accident: bool,
    /// The player chose to eat the iron bars where the hero is.
    /// C: &pseudoobj[pseudo_hands], from floorfood()
    pub(crate) eats_iron_bars: bool,
    pub(crate) prayer: crate::hero::prayer::Prayer,
    /// What the player wished for in wizard mode, oldest first.
    /// C: wish_history[]
    pub(crate) wish_history: Vec<String>,
    /// C: go.occupation, go.occtxt, go.occtime
    pub(crate) occupation: Option<Occupation>,
    /// C: go.occtxt
    pub(crate) occupation_text: Option<String>,
    /// C: go.occtime
    pub(crate) occupation_time: i32,
    /// Why the hero cannot move.
    /// C: gm.multi_reason
    pub(crate) multi_reason: Option<String>,
    /// The id of the monster that caused that, and what it was then.
    /// C: gm.multireasonbuf
    pub(crate) helpless_cause: Option<(u32, String)>,
    /// A teleportation trap is moving the hero, who may land on another.
    /// C: in_tele_trap
    pub(crate) in_teleport_trap: bool,
    /// The message when the hero can move again; `None`
    /// is C's null pointer, which gives the default message.
    /// C: gn.nomovemsg
    pub(crate) can_move_message: Option<String>,
    /// C: ga.afternmv
    pub(crate) after_move: Option<AfterMove>,
    /// Distinct each time the hero moves.
    /// C: gh.hero_seq
    pub(crate) hero_sequence: i64,
    /// The hero's load when the turn began.
    /// C: mvl_wtcap
    pub(crate) encumbrance: i32,
    pub(crate) change: i32,
    /// C: gw.were_changes
    pub(crate) lycanthropy_changes: i64,
    /// A serial number, new each time the hero's form is installed.
    /// C: gu.uasmon_generation
    pub(crate) form_generation: u64,
    /// C: gs.somebody_can_move
    pub(crate) somebody_can_move: bool,
    /// C: gd.domove_succeeded
    pub(crate) move_succeeded: i64,
    /// C: gk.kickedloc
    pub(crate) kicked_location: nethack_data::support::coord::Coord,
    /// C: gi.in_doagain
    pub(crate) repeating_command: bool,
    /// Oldest first: what `^A` repeats (`CQ_REPEAT`), and commands to run
    /// next (`CQ_CANNED`).
    /// C: gc.command_queue[]
    pub(crate) repeat_queue: std::collections::VecDeque<crate::command::QueuedCommand>,
    pub(crate) canned_queue: std::collections::VecDeque<crate::command::QueuedCommand>,
    /// The command `#` ran, by index in `EXTCMDLIST`.
    /// C: ge.ext_tlist
    pub(crate) extended_command: Option<usize>,
    /// `hero_entered_shop()`'s static `empty_shops`.
    pub(crate) empty_shops: crate::hero::movement::RoomString,
    /// The hunger state at the start of a meal.
    /// C: force_save_hs
    pub(crate) force_save_hunger_state: bool,
    /// C: save_hs
    pub(crate) saved_hunger_state: Option<u32>,
    /// How often searching and waiting were refused next to a monster.
    /// C: already_found_flag
    pub(crate) already_found_count: i32,
    /// When a shopkeeper last asked the hero to pay.
    /// C: gf.followmsg
    pub(crate) dunning_time: i64,
    /// When a shopkeeper last saw the hero pick up a digging tool.
    /// C: shk.c:pick_pick(), `pickmovetime`
    pub(crate) pick_notice_time: i64,
    /// How the hero answers offers in a shop.
    pub(crate) selling: crate::shop::dealings::Selling,
    /// The id of the armor that the hero takes off for a thief.
    /// C: gs.stealoid
    pub(crate) stolen_object_id: u32,
    /// Nothing has been put in the container yet.
    /// C: gs.sellobj_first
    pub(crate) first_sale: bool,
    /// Who takes the dead hero's things, and where they put them.
    /// C: gr.repo
    pub(crate) repossessor: Option<(crate::game::MonsterId, nethack_data::support::coord::Coord)>,
    /// The lock that the hero works on.
    /// C: gx.xlock
    pub(crate) lock_work: crate::action::lock::LockWork,
    /// The boulder that is rolling, and where it started.
    /// C: gl.launchplace
    pub(crate) rolling_boulder:
        Option<(crate::game::ObjectId, nethack_data::support::coord::Coord)>,
    /// The hero has been told that they hit what they dig.
    /// C: gd.did_dig_msg
    pub(crate) did_dig_message: bool,
    /// C: gd.did_nothing_flag
    pub(crate) did_nothing_count: i32,
    /// C: gm.mkot_trap_warn_count
    pub(crate) master_key_trap_warn_count: i32,
    /// The boulder last pushed, and when.
    /// C: bldrpush_oid
    pub(crate) pushed_boulder_id: u32,
    /// C: gb.bldrpushtime
    pub(crate) boulder_push_time: i64,
    /// The load when pickup last told of it.
    /// C: gp.pickup_encumbrance
    pub(crate) pickup_encumbrance: i32,
    /// What is told of was just added to the wielded stack.
    /// C: gm.mrg_to_wielded
    pub(crate) merging_into_wielded: bool,
    /// The classes that a menu of objects shows, and its filters.
    /// C: gv.valid_menu_classes
    pub(crate) menu_classes: crate::object::pickup::MenuClasses,
    /// The container being used.
    /// C: gc.current_container
    pub(crate) current_container: Option<crate::game::ObjectId>,
    /// C: ga.abort_looting
    pub(crate) abort_looting: bool,
    /// The inventory letters, one bit each by `inventory_letter_index()`,
    /// of corpses that look alike in the list being shown but did not
    /// stack, because their genders differ.
    /// C: gp.puzzling_ilets, gp.puzzling_criteria
    pub(crate) puzzling_letters: u64,
    /// What accessories are called in a list of things in use, when that
    /// was changed.
    /// C: inuse_headers[4]
    pub(crate) in_use_label: Option<&'static str>,
    /// The stylus of `context.engraving` is C's `&pseudoobj[pseudo_hands]`.
    pub(crate) engraving_by_hand: bool,
    /// C: gi.item_action_in_progress
    pub(crate) item_action_in_progress: bool,
    /// When the hero last heard they were dying.
    /// C: gw.wailmsg
    pub(crate) wail_message_turn: i64,
    /// The trap the hero is setting.
    /// C: gt.trapinfo
    pub(crate) trap_setting: crate::action::apply::TrapSetting,
    /// C: gj.jumping_is_magic
    pub(crate) jumping_is_magic: i32,
    /// C: gp.polearm_range_min, gp.polearm_range_max
    pub(crate) polearm_range: (i32, i32),
    /// What the hero is zapping.
    /// The hero was under water when they put on boots.
    /// C: gw.wasinwater
    pub(crate) was_in_water: bool,
    /// The bubble of the Plane of Water that the hero is in.
    /// C: hero_bubble
    pub(crate) hero_bubble: Option<usize>,
    /// Which way bubbles are gone through, which alternates.
    /// C: mkmaze.c: static up of movebubbles()
    pub(crate) bubbles_go_up: bool,
    /// When the hero last felt besieged.
    /// C: mon.c: static msgmv of elemental_clog()
    pub(crate) besieged_at: i64,
    /// Describing what the hero is over is not put off until they trip.
    /// C: gd.decor_fumble_override
    pub(crate) decor_fumble_override: bool,
    /// The hero sees ice below them although they levitate.
    /// C: gd.decor_levitate_override
    pub(crate) decor_levitate_override: bool,
    /// C: gc.current_wand
    pub(crate) current_wand: Option<crate::game::ObjectId>,
    /// Polymorphing has destroyed something.
    /// C: go.obj_zapped
    pub(crate) object_zapped: bool,
    /// The material of what polymorphing destroyed.
    /// C: gp.poly_zapped
    pub(crate) polymorph_zapped: Option<u8>,
    /// A scroll did something telling.
    /// C: gk.known
    pub(crate) effect_known: bool,
    /// A message has said water is water.
    /// C: gm.mentioned_water
    pub(crate) mentioned_water: bool,
    /// How many potions of acid, seen and unseen, have exploded, while
    /// things get wet.
    /// C: ga.acid_ctx
    pub(crate) acid_booms: Option<(u32, u32)>,
    /// Where `erode_object()` takes the object to be.
    /// C: gb.bhitpos
    pub(crate) erode_spot: Option<nethack_data::support::coord::Coord>,
    /// Whether `eat_ok()` and `drink_ok()` let the hero choose something
    /// else.
    /// C: getobj_else
    pub(crate) allow_other_choice: bool,
    /// The hero's equipment is being checked.
    /// C: nesting
    pub(crate) retouching_equipment: bool,
    /// When the hero last ate brains.
    /// C: ate_brains
    pub(crate) ate_brains: i64,
    /// What delayed deaths are from, by property.
    /// C: svk.killer.next
    pub(crate) delayed_killers: Vec<crate::end_of_game::DelayedKiller>,
    /// C: ga.A_first_hint
    pub(crate) a_command_first_hint: i32,
    /// C: ga.A_second_hint
    pub(crate) a_command_second_hint: i32,
    /// The spots travel has passed this time.
    /// C: gt.travelmap
    pub(crate) travel_map: Option<Vec<bool>>,
    /// The level change is by a ladder.
    /// C: ga.at_ladder
    pub(crate) at_ladder: bool,
    /// Messages around a deferred level change.
    /// C: dfr_pre_msg
    pub(crate) deferred_pre_message: Option<String>,
    /// C: gd.dfr_post_msg
    pub(crate) deferred_post_message: Option<String>,
    /// What the hero has thrown, while it flies.
    /// C: gt.thrownobj
    pub(crate) thrown_object: Option<crate::game::ObjectId>,
    /// The object that the hero has kicked, while it moves.
    /// C: gk.kickedobj
    pub(crate) kicked_object: Option<crate::game::ObjectId>,
    /// A thrown weapon that comes back to the hero.
    /// C: iflags.returning_missile
    pub(crate) returning_missile: Option<crate::game::ObjectId>,
    /// The monster that is stealing what the hero takes off.
    /// C: gs.stealmid
    pub(crate) thief_id: u32,
    /// The monster that the hero last saw hide.
    /// C: gl.last_hider
    pub(crate) last_hider_id: u32,
    /// The number of who may put the lifted ball and chain down, or 0.
    /// C: bcrestriction
    pub(crate) ball_restriction: i32,
    /// A land mine is going off under the hero's steed.
    /// C: trap.c:trapeffect_landmine(), `recursive_mine`
    pub(crate) mine_exploding: bool,
    /// The hero is getting off a steed.
    /// C: gi.in_steed_dismounting
    pub(crate) dismounting: bool,
    /// Where arriving is having its effects.
    /// C: hack.c:spoteffects(), `inspoteffects` and the like
    pub(crate) arriving: crate::hero::movement::arrival::ArrivalGuard,
}
