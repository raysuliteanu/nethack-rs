// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from detect.c, do.c and trap.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Searching (`detect.c`): the `s` command and automatic searching, which
//! find hidden doors, passages and traps next to the hero. The detection
//! spells and objects are in `detection.rs`.
//! C: detect.c
//! C: do.c

use crate::command::{ECMD_OK, ECMD_TIME};
use crate::dungeon::level::{Coord, Terrain};
use crate::dungeon::teleport::is_on_map;
use crate::game::{Game, MonsterId};
use crate::tables::DEFSYMS;
use crate::tables::ids::*;

/// C: halu_trapnames[]
const HALU_TRAPNAMES: [&str; 62] = [
    "bottomless pit",
    "polymorphism trap",
    "devil teleporter",
    "falling boulder trap",
    "anti-anti-magic field",
    "weeping gas trap",
    "queasy board",
    "electrified web",
    "owlbear trap",
    "sand mine",
    "vacillating triangle",
    "death trap",
    "disintegration trap",
    "ice trap",
    "monochrome trap",
    "axeblade trap",
    "pool of boiling oil",
    "pool of quicksand",
    "field of caltrops",
    "buzzsaw trap",
    "spiked floor",
    "revolving wall",
    "uneven floor",
    "finger trap",
    "jack-in-a-box",
    "yellow snow",
    "booby trap",
    "rat trap",
    "poisoned nail",
    "snare",
    "whirlpool",
    "trip wire",
    "roach motel (tm)",
    "negative space",
    "tensor field",
    "singularity",
    "imperial fleet",
    "black hole",
    "thermal detonator",
    "event horizon",
    "entoptic phenomenon",
    "sweet-smelling gas vent",
    "phone booth",
    "exploding runes",
    "never-ending elevator",
    "slime pit",
    "warp zone",
    "illusory floor",
    "pile of poo",
    "honey trap",
    "tourist trap",
    "banana peel",
    "garden rake",
    "whoopie cushion",
    "box and stick trap",
    "fly trap",
    "legal trap",
    "pit of snakes",
    "pollywog trap",
    "slippery slope",
    "thirst trap",
    "suntrap",
];

/// What came of looking for a hidden monster.
/// C: the result of mfind0()
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HiddenMonster {
    /// It is still unseen, where the hero knew of one.
    /// C: -1
    StillUnseen,
    /// C: 0
    NotHidden,
    /// C: 1
    Found,
}

impl Game {
    /// Luck with a luckstone's bonus.
    /// C macro: you.h:Luck
    pub(crate) fn luck(&self) -> i32 {
        i32::from(self.hero.luck) + i32::from(self.hero.luck_bonus)
    }

    /// Searches the spots next to the hero; `automatic` is true for the
    /// automatic search of a hero with the searching intrinsic.
    /// C: detect.c:dosearch0()
    pub(crate) fn search(&mut self, automatic: bool) -> i32 {
        if self.hero.swallowed {
            if !automatic {
                self.message_no_repeat("What are you looking for?  The exit?");
            }
            return 1;
        }
        // An artifact that helps searching does so by its enchantment.
        let mut spot_found = self
            .worn
            .weapon
            .filter(|&w| {
                self.is_artifact(w) && self.get_artifact(w).special_effects & SPFX_SEARCH != 0
            })
            .map_or(0, |w| i32::from(self.objects.get(w).special));
        if self
            .worn
            .blindfold
            .is_some_and(|b| self.objects.get(b).kind == LENSES)
            && !self.blind()
        {
            // Lenses help searching.
            spot_found += 2;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        for x in hero_x - 1..hero_x + 2 {
            for y in hero_y - 1..hero_y + 2 {
                if !is_on_map(x, y) || self.hero_at(x, y) {
                    continue;
                }
                if !automatic && (self.blind() || self.visible_region_at(x, y).is_some()) {
                    self.feel_location(x, y);
                }
                let at = Coord { x, y };
                let terrain = self.level.cell(at).expect("on the map").terrain;
                if terrain == Terrain::SecretDoor {
                    let luck = self.luck();
                    if self.rng.luck_adjusted(7 - spot_found, luck) != 0 {
                        continue;
                    }
                    self.secret_door_to_door(at);
                    self.recalculate_block_point(x, y);
                    self.exercise(A_WIS, true);
                    self.set_multi_turn(0);
                    // Make sure it shows up.
                    self.feel_location(x, y);
                    self.set_message_location(x, y);
                    self.you("find a hidden door.");
                } else if terrain == Terrain::SecretCorridor {
                    let luck = self.luck();
                    if self.rng.luck_adjusted(7 - spot_found, luck) != 0 {
                        continue;
                    }
                    self.level.cell_mut(at).expect("on the map").terrain = Terrain::Corridor;
                    self.unblock_point(x, y);
                    self.exercise(A_WIS, true);
                    self.set_multi_turn(0);
                    self.feel_or_update_location(x, y);
                    self.set_message_location(x, y);
                    self.you("find a hidden passage.");
                } else {
                    // Be careful not to find anything in a secret door or
                    // corridor.
                    let monster = self.monster_at_position(x, y);
                    if let Some(monster) = monster.filter(|_| !automatic) {
                        match self.find_hidden_monster(monster, false) {
                            HiddenMonster::StillUnseen => continue,
                            HiddenMonster::Found => return 1,
                            HiddenMonster::NotHidden => {}
                        }
                    }
                    // Whether an invisible monster has moved; blind,
                    // feel_location() did it.
                    if !automatic && monster.is_none() && !self.blind() {
                        self.unmap_invisible(x, y);
                    }
                    if let Some(trap) = self.trap_at(at)
                        && !self.level.traps[trap].seen
                    {
                        let luck = self.luck();
                        if self.rng.luck_adjusted(8, luck) == 0 {
                            self.set_multi_turn(0);
                            if i32::from(self.level.traps[trap].kind) == STATUE_TRAP {
                                if self.statue_trap_goes_off(trap, at, false).is_some() {
                                    self.exercise(A_WIS, true);
                                }
                                return 1;
                            }
                            self.find_trap(trap);
                        }
                    }
                }
            }
        }
        1
    }

    /// The hero looks for monster `monster`, which may be hidden, because of
    /// `via_warning` or by searching.
    /// C: detect.c:mfind0()
    fn find_hidden_monster(&mut self, monster: MonsterId, via_warning: bool) -> HiddenMonster {
        if via_warning && self.warning_of(monster) == 0 {
            return HiddenMonster::StillUnseen;
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.x, m.y);
        let found = if m.appearance_kind() != crate::monster::creation::APPEARANCE_NOTHING {
            self.reveal_mimic(monster);
            true
        } else {
            let mut found = !self.can_spot_monster(monster);
            let t = self.monster_type_of(monster);
            if self.monsters.get(monster).undetected
                && (t.is_hider() || t.hides_under() || t.symbol == S_EEL)
            {
                if via_warning && found {
                    self.set_message_location(x, y);
                    let how = if self.blind() {
                        "to check nearby"
                    } else {
                        "look close by"
                    };
                    self.your(&format!("danger sense causes you to take a second {how}."));
                    let messages = self.windows.message;
                    self.window.display_window(messages, false); // Flush messages.
                }
                self.monsters.get_mut(monster).undetected = false;
                found = true;
            }
            self.update_location(x, y);
            found
        };
        if !found {
            return HiddenMonster::NotHidden;
        }
        let remembered = self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph;
        if !self.can_spot_monster(monster) && crate::display::glyph_is_invisible(remembered) {
            // Found invisible monster in a square which already has an 'I' in
            // it. Logically, this should still take time and lead to
            // feel_unseen_monster. But if we did that, there would be no way
            // to find hidden doors next to one.
            return HiddenMonster::StillUnseen;
        }
        self.exercise(A_WIS, true);
        if !self.can_spot_monster(monster) {
            self.map_invisible(x, y);
            self.set_message_location(x, y);
            self.you_feel("an unseen monster!");
        } else if !self.senses_monster(monster) {
            self.set_message_location(x, y);
            let name = if self.monsters.get(monster).tameness != 0 {
                self.monster_name_your(monster)
            } else {
                self.a_monster_name(monster)
            };
            self.you(&format!("find {name}."));
        }
        HiddenMonster::Found
    }

    /// The `s` command.
    /// C: detect.c:dosearch()
    pub(crate) fn search_command(&mut self) -> i32 {
        let mut flag = self.loop_state.already_found_count;
        let prevented = self.command_safety_prevention(
            "Searching",
            "another search",
            "You already found a monster.",
            &mut flag,
        );
        self.loop_state.already_found_count = flag;
        if prevented {
            return ECMD_OK;
        }
        if self.search(false) != 0 {
            ECMD_TIME
        } else {
            ECMD_OK
        }
    }

    /// Reveals a hidden monster next to the hero that warning senses.
    /// C: detect.c:warnreveal()
    pub(crate) fn reveal_warned_monsters(&mut self) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        for x in hero_x - 1..=hero_x + 1 {
            for y in hero_y - 1..=hero_y + 1 {
                if !is_on_map(x, y) || self.hero_at(x, y) {
                    continue;
                }
                if let Some(monster) = self.monster_at_position(x, y)
                    && self.monsters.get(monster).undetected
                {
                    self.find_hidden_monster(monster, true);
                }
            }
        }
    }

    /// The hero finds trap `trap`.
    /// C: detect.c:find_trap()
    pub(super) fn find_trap(&mut self, trap: usize) {
        self.level.traps[trap].seen = true;
        self.exercise(A_WIS, true);
        let Coord { x, y } = self.level.traps[trap].position;
        self.feel_or_update_location(x, y);
        let trap_type = self.level.traps[trap].kind;
        let trap_glyph = self.map_symbol_glyph(S_arrow_trap + u32::from(trap_type) - 1);
        let mut cleared = false;
        if self.hallucination()
            || self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph != trap_glyph
        {
            // Too much clutter to see the find otherwise.
            self.clear_screen();
            self.map_trap(trap, true);
            self.display_self();
            cleared = true;
        }
        self.set_message_location(x, y);
        let name = self.trap_name(trap_type, false);
        self.you(&format!(
            "find {}.",
            crate::object::names::grammar::an(&name)
        ));
        if cleared {
            let map = self.windows.map;
            self.window.display_window(map, true);
            self.redraw_screen();
        }
    }

    /// The name of trap type `kind`; `override_` ignores hallucination.
    /// C: trap.c:trapname()
    /// C macro: rm.h:trap_to_defsym()
    pub fn trap_name(&mut self, trap_type: u8, override_: bool) -> String {
        let mut trap_type = trap_type;
        if self.hallucination() && !override_ {
            let real = TRAPNUM as usize;
            let total = real + HALU_TRAPNAMES.len();
            let i = self.rng.below_on_display_rng(total as i32 + 1) as usize;
            if i == total {
                // Like "tourist trap".
                let female = self.hero_own_form_is_female();
                let role = if self.rng.below(3) != 0 {
                    let name = &self.role.name;
                    name.female
                        .filter(|_| female)
                        .or(name.male)
                        .expect("a role name")
                } else {
                    self.rank_of(self.hero.experience_level, female)
                };
                return format!("{role} trap").to_lowercase();
            }
            if i >= real {
                return HALU_TRAPNAMES[i - real].to_owned();
            }
            if i != 0 {
                trap_type = i as u8;
            }
        }
        let symbol = S_arrow_trap + u32::from(trap_type) - 1;
        DEFSYMS[symbol as usize]
            .explanation
            .unwrap_or_default()
            .to_owned()
    }

    /// Whether to refuse a command that only passes time next to a
    /// monster or in danger, with the `safe_wait` option; `found_count`
    /// counts the refusals.
    /// C: do.c:cmd_safety_prevention()
    fn command_safety_prevention(
        &mut self,
        capitalized_verb: &str,
        command_description: &str,
        act: &str,
        found_count: &mut i32,
    ) -> bool {
        if self.flags.safe_wait && !self.instance_flags.menu_requested && self.multi_turn == 0 {
            let mut buf = String::new();
            let first = *found_count == 0;
            *found_count += 1;
            if self.instance_flags.cmdassist || first {
                let key = self
                    .key_bindings
                    .command_by_function(crate::command::command_function("reqmenu"));
                buf = format!(
                    "  Use '{}' prefix to force {command_description}.",
                    crate::command::visible_control(key)
                );
            }
            if self.monster_nearby() {
                self.message_no_repeat(&format!("{act}{buf}"));
                return true;
            } else if self.dangerous_properties() {
                self.message_no_repeat(&format!(
                    "{capitalized_verb} doesn't feel like a good idea right now."
                ));
                return true;
            }
        }
        *found_count = 0;
        false
    }

    /// C: do.c:danger_uprops()
    fn dangerous_properties(&self) -> bool {
        let p = &self.hero.properties;
        p[STONED].intrinsic != 0
            || p[SLIMED].intrinsic != 0
            || p[STRANGLED].intrinsic != 0
            || p[SICK].intrinsic != 0
    }

    /// The `.` command: rest a move.
    /// C: do.c:donull()
    pub(crate) fn wait_command(&mut self) -> i32 {
        let mut flag = self.loop_state.did_nothing_count;
        let prevented = self.command_safety_prevention(
            "Waiting",
            "a no-op (to rest)",
            "Are you waiting to get hit?",
            &mut flag,
        );
        self.loop_state.did_nothing_count = flag;
        if prevented {
            return ECMD_OK;
        }
        ECMD_TIME
    }
}
