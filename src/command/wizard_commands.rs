// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from wizcmds.c, dig.c, spell.c, timeout.c,
// read.c, cmd.c, dungeon.c and sp_lev.c. The Git history records each change
// and its date.
//
// Copyright (c) Robert Patrick Rankin, 2024.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2012.
// Copyright (c) M. Stephenson 1988
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) 1989 by Jean-Christophe Collet
// NetHack may be freely redistributed.  See license for details.

//! The commands of wizard mode, with which a game can be set up and looked
//! into for testing.
//!
//! C: wizcmds.c

use crate::command::CommandResult;
use crate::command::wizard_reports::TIMED_PROPERTIES;
use crate::dungeon::level::{COLNO, ROWNO, Terrain};
use crate::end_of_game::{Death, Killer, game_panic};
use crate::game::{Game, MonsterId};
use crate::hero::attributes::TIMEOUT;
use crate::interface::window::{TextAttribute, WindowKind};
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, PICK_ANY, PICK_ONE,
};
use crate::monster::body_parts::ARM;
use crate::monster::items::{MIGR_EXACT_XY, MIGR_RANDOM};
use crate::monster::names::{Article, SUPPRESS_HALLUCINATION, SUPPRESS_IT, SUPPRESS_SADDLE};
use crate::object::names::grammar::{capitalized, plural_suffix};
use nethack_data::support::coord::Coord;
use nethack_data::tables::DEFSYMS;
use nethack_data::tables::GenerationFlags;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// What kills a hero whom the player makes ill.
pub(crate) const INTRINSIC_COMMAND: &str = "#wizintrinsic";

/// How long `#wizintrinsic` gives a property for, unless told otherwise.
/// C: DEFAULT_TIMEOUT_INCR
const DEFAULT_TIMEOUT_INCREASE: i64 = 30;

/// What the player wants to create.
/// C: struct _create_particular_data
#[derive(Clone, Debug, Default)]
struct MonsterRequest {
    /// C: quan
    count: i32,
    /// What was asked for, or the hero's species if any will do.
    /// C: which
    species: Species,
    /// C: monclass
    class: Option<i8>,
    /// C: fem
    female: Option<bool>,
    /// The species goes by another gender than the one asked for.
    /// C: genderconf
    gender_conflict: bool,
    /// C: randmonst
    random: bool,
    /// How many segments a long worm's tail gets, if the player said so.
    /// C: worm_segs
    worm_segments: i32,
    tame: bool,
    /// Peaceful or hostile, if the player said so.
    /// C: makepeaceful, makehostile
    peaceful: Option<bool>,
    sleeping: bool,
    saddled: bool,
    invisible: bool,
    hidden: bool,
}

/// What the kinds of terrain are called, by number.
/// C: levltyp[]
const TERRAIN_NAMES: [&str; 38] = [
    "stone",
    "vertical wall",
    "horizontal wall",
    "top-left corner wall",
    "top-right corner wall",
    "bottom-left corner wall",
    "bottom-right corner wall",
    "cross wall",
    "tee-up wall",
    "tee-down wall",
    "tee-left wall",
    "tee-right wall",
    "drawbridge wall",
    "tree",
    "secret door",
    "secret corridor",
    "pool",
    "moat",
    "water",
    "drawbridge up",
    "lava pool",
    "lava wall",
    "iron bars",
    "door",
    "corridor",
    "room",
    "stairs",
    "ladder",
    "fountain",
    "throne",
    "sink",
    "grave",
    "altar",
    "ice",
    "drawbridge down",
    "air",
    "cloud",
    // Not a real terrain type, but used for undiggable stone.
    "unreachable/undiggable",
];

/// The character that stands for terrain number `kind`.
fn terrain_code(kind: u8) -> char {
    char::from(match kind {
        0..10 => b'0' + kind,
        10..36 => b'a' + kind - 10,
        _ => b'A' + kind - 36,
    })
}

impl Game {
    /// Shows `lines` in a window of their own.
    fn show_text(&mut self, lines: &[String], blocking: bool) {
        let window = self.window.create_window(WindowKind::Text);
        for line in lines {
            self.window.put_string(window, TextAttribute::NONE, line);
        }
        self.window.display_window(window, blocking);
        self.destroy_window(window);
    }

    /// Shows the kind of terrain everywhere on the level, as codes.
    /// C: wizcmds.c:wiz_map_levltyp()
    pub(super) fn show_terrain_codes(&mut self) {
        let terrain = |g: &Game, x, y| {
            g.level
                .cell(Coord { x, y })
                .expect("the loops cover only the map")
                .terrain
        };
        let mut lines: Vec<String> = (0..ROWNO as i16)
            .map(|y| {
                let mut row: String = (1..COLNO as i16)
                    .map(|x| match terrain(self, x, y) {
                        Terrain::Stone if !self.level.may_dig(x, y) => '*',
                        kind => terrain_code(kind as u8),
                    })
                    .collect();
                if terrain(self, 0, y) != Terrain::Stone || self.level.may_dig(0, y) {
                    row.push('!');
                }
                row
            })
            .collect();
        let mut about = self.level_summary();
        // Limit the line length to map width.
        about.truncate(COLNO - 1);
        lines.push(about);
        self.show_text(&lines, true);
    }

    /// Where the level is and what it has, in one line.
    /// C: wizcmds.c:wiz_map_levltyp()
    fn level_summary(&self) -> String {
        let here = self.hero.level;
        let level = &self.level;
        let mut text = format!("D:{},L:{}", here.dungeon, here.level);
        let special = self
            .topology
            .special_levels
            .iter()
            .find(|s| s.address == here);
        if let Some(special) = special {
            text += &format!(" \"{}\"", special.definition.name);
            for (has, what) in [
                (special.flags.maze_like, " mazelike"),
                (special.flags.hellish, " hellish"),
                (special.flags.town, " town"),
                (special.flags.rogue_like, " roguelike"),
            ] {
                text += if has { what } else { "" };
            }
        }
        for (count, symbol) in [
            (level.fountain_count, S_fountain),
            (level.sink_count, S_sink),
        ] {
            if count != 0 {
                let symbol = char::from(DEFSYMS[symbol as usize].symbol);
                text += &format!(" {symbol}:{count}");
            }
        }
        for (has, what) in [
            (level.has_vault, " vault"),
            (level.has_shop, " shop"),
            (level.has_temple, " temple"),
            (level.has_court, " throne"),
            (level.has_zoo, " zoo"),
            (level.has_morgue, " morgue"),
            (level.has_barracks, " barracks"),
            (level.has_beehive, " hive"),
            (level.has_swamp, " swamp"),
            (level.no_teleport, " noTport"),
            (level.hard_floor, " noDig"),
            (level.no_magic_mapping, " noMMap"),
            (!level.hero_memory, " noMem"),
            (level.short_sighted, " shortsight"),
            (level.graveyard, " graveyard"),
            (level.is_maze, " maze"),
            (level.is_cavernous, " cave"),
            (level.arboreal, " tree"),
            (level.sokoban_rules, " sokoban-rules"),
            (self.topology.is_invocation_level(here), " invoke"),
            (self.hero.is_wizards_tower_level(&self.topology), " tower"),
        ] {
            text += if has { what } else { "" };
        }
        // The branch, for completeness' sake.
        let topology = &self.topology;
        text += if here.dungeon == 0 {
            " dungeon"
        } else if topology.in_mines(here) {
            " mines"
        } else if topology.in_sokoban(here) {
            " sokoban"
        } else if topology.in_quest(here) {
            " quest"
        } else if topology.is_named(here, "knox") {
            " ludios"
        } else if here.dungeon == 1 {
            " gehennom"
        } else if topology.in_v_tower(here) {
            " vlad"
        } else if topology.in_endgame(here) {
            " endgame"
        } else {
            let name = topology.dungeon(here).definition.name.as_str();
            let has_article = name
                .get(..4)
                .is_some_and(|s| s.eq_ignore_ascii_case("the "));
            return format!("{text} {}", if has_article { &name[4..] } else { name });
        };
        text
    }

    /// Shows what the codes for terrain mean, in two columns.
    /// C: wizcmds.c:wiz_levltyp_legend()
    pub(super) fn show_terrain_code_legend(&mut self) {
        let entry = |kind: usize| {
            let name = TERRAIN_NAMES[kind];
            let code = if name.starts_with("unreachable") {
                '*'
            } else {
                terrain_code(kind as u8)
            };
            format!(" {code} - {name:<28}")
        };
        let half = TERRAIN_NAMES.len() / 2;
        let mut lines = vec!["#terrain encodings:".to_owned(), String::new()];
        lines.extend((0..half).map(|i| entry(i) + &entry(i + half)));
        self.show_text(&lines, true);
    }
}

impl Game {
    /// The `#wizwish` command.
    /// C: wizcmds.c:wiz_wish()
    pub(super) fn wish_command(&mut self) -> CommandResult {
        let verbose = std::mem::replace(&mut self.flags.verbose, false);
        self.make_wish();
        self.flags.verbose = verbose;
        self.encumbrance_message();
        CommandResult::OK
    }

    /// The `#wizidentify` command: an inventory in which everything is known.
    /// C: wizcmds.c:wiz_identify()
    pub(super) fn identify_command(&mut self) -> CommandResult {
        const CONTROL_I: i32 = 0x09;
        let key = self
            .options
            .key_bindings
            .command_by_function(crate::command::command_function("wizidentify"));
        self.options.instance_flags.override_id = if key != 0 { i32::from(key) } else { CONTROL_I };
        self.display_inventory(b"", false);
        self.options.instance_flags.override_id = 0;
        CommandResult::OK
    }

    /// The `#wizmap` command: the hero knows the level, with its traps.
    /// C: wizcmds.c:wiz_map()
    pub(super) fn map_command(&mut self) -> CommandResult {
        let confusion = std::mem::take(&mut self.hero.properties[CONFUSION].intrinsic);
        let hallucination = std::mem::take(&mut self.hero.properties[HALLUC].intrinsic);
        for trap in 0..self.level.traps.len() {
            self.level.traps[trap].seen = true;
            self.map_trap(trap, true);
        }
        for engraving in 0..self.level.engravings.len() {
            self.map_engraving(engraving, true);
        }
        self.options.accessibility.notices_blocked += 1;
        self.map_level();
        self.options.accessibility.notices_blocked -= 1;
        self.hero.properties[CONFUSION].intrinsic = confusion;
        self.hero.properties[HALLUC].intrinsic = hallucination;
        CommandResult::OK
    }

    /// The `#wizgenesis` command.
    /// C: wizcmds.c:wiz_genesis()
    pub(super) fn genesis_command(&mut self) -> CommandResult {
        let off = std::mem::replace(&mut self.options.instance_flags.debug_mongen, false);
        self.create_chosen_monster();
        self.options.instance_flags.debug_mongen = off;
        CommandResult::OK
    }

    /// The `#wizdetect` command.
    /// C: wizcmds.c:wiz_detect()
    pub(super) fn detect_hidden_command(&mut self) -> CommandResult {
        self.find_hidden();
        CommandResult::OK
    }

    /// The `#wizlevelport` command.
    /// C: wizcmds.c:wiz_level_tele()
    pub(super) fn level_teleport_command(&mut self) -> CommandResult {
        self.level_teleport_hero();
        CommandResult::OK
    }

    /// The `#polyself` command.
    /// C: wizcmds.c:wiz_polyself()
    pub(super) fn polymorph_command(&mut self) -> CommandResult {
        self.polymorph_hero(crate::hero::polymorph::PolymorphOptions {
            controlled: true,
            ..Default::default()
        });
        CommandResult::OK
    }

    /// The `#panic` command.
    /// C: wizcmds.c:wiz_panic()
    pub(super) fn panic_command(&mut self) -> CommandResult {
        if self.ask_carefully(true, "Do you want to call panic() and end your game?") {
            game_panic("Crash test (#panic).");
        }
        CommandResult::OK
    }

    /// The `#debugfuzzer` command.
    /// C: wizcmds.c:wiz_fuzzer()
    pub(super) fn fuzzer_command(&mut self) -> CommandResult {
        self.print_message("The fuzz tester will make NetHack execute random keypresses.");
        self.there("is no conventional way out of this mode.");
        if self.ask_carefully(true, "Do you want to start fuzz testing?") {
            unreachable!(
                "fuzz testing is Phase 12.1: the port does not start it; C turns on the fuzzer"
            );
        }
        CommandResult::OK
    }

    /// The `#levelchange` command: the hero's experience level.
    /// C: wizcmds.c:wiz_level_change()
    pub(super) fn change_experience_level_command(&mut self) -> CommandResult {
        let answer = self.ask_line("To what experience level do you want to be set?");
        let Ok(level) = answer.trim().parse::<i32>() else {
            self.print_message("Never mind.");
            return CommandResult::OK;
        };
        let old = self.hero.experience_level;
        let most = MAXULEV as i32;
        if level == old {
            self.you("are already that experienced.");
        } else if level < old {
            if old == 1 {
                self.you("are already as inexperienced as you can get.");
                return CommandResult::OK;
            }
            while self.hero.experience_level > level.max(1) {
                self.lose_experience_level(Some(crate::hero::attributes::LEVEL_CHANGE));
            }
        } else {
            if old >= most {
                self.you("are already as experienced as you can get.");
                return CommandResult::OK;
            }
            while self.hero.experience_level < level.min(most) {
                self.gain_experience_level(false);
            }
        }
        // Blessed full healing or restore ability won't fix any lost levels.
        self.hero.max_experience_level = self.hero.experience_level;
        CommandResult::OK
    }

    /// The `#wizfliplevel` command.
    /// C: wizcmds.c:wiz_flip_level()
    pub(super) fn flip_level_command(&mut self) -> CommandResult {
        const PROMPT: &str = "Flip 0=randomly, 1=vertically, 2=horizontally, 3=both:";
        match self.ask_yes_no(PROMPT, "0123", 0, true) {
            b'0' => self.flip_level_randomly(3, true),
            way @ b'1'..=b'3' => self.flip_level(i32::from(way - b'0'), true),
            _ => {
                self.print_message("Never mind.");
                return CommandResult::OK;
            }
        }
        self.redraw_screen();
        CommandResult::OK
    }

    /// The `#wizbury` command: buries what lies around the hero.
    /// C: dig.c:wiz_debug_cmd_bury()
    pub(super) fn bury_command(&mut self) -> CommandResult {
        let hero = self.hero.position;
        let pile = |g: &Self, x, y| {
            let top = g.level.objects_at[crate::dungeon::level::cell_index(x, y)];
            g.objects.next_here_chain(top).len()
        };
        let (mut before, mut after) = (0, 0);
        for x in hero.x - 1..=hero.x + 1 {
            for y in hero.y - 1..=hero.y + 1 {
                if crate::dungeon::level::is_on_map(x, y) {
                    before += pile(self, x, y);
                    self.bury_objects(x, y);
                    after += pile(self, x, y);
                }
            }
        }
        let buried = before - after;
        if before == 0 {
            self.print_message("No objects here or adjacent to bury.");
        } else if buried == 0 {
            self.print_message("No objects buried.");
        } else {
            let s = plural_suffix(buried as i64);
            self.print_message(&format!("{buried} object{s} buried."));
        }
        CommandResult::OK
    }

    /// The `#wizcast` command: casts any spell.
    /// C: spell.c:dowizcast()
    pub(super) fn cast_any_command(&mut self) -> CommandResult {
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        for kind in (SPE_DIG.0..SPE_BLANK_PAPER.0).map(ObjectTypeId) {
            let name = self.catalog.object_types.types[kind.index()]
                .name
                .unwrap_or_default();
            self.add_choice(win, 0, name, MENU_ITEMFLAGS_NONE);
        }
        self.window.end_menu(win, Some("Cast which spell?"));
        let picks = self.select_menu(win, PICK_ONE);
        self.destroy_window(win);
        let Some(pick) = picks.as_ref().and_then(|p| p.first()) else {
            return CommandResult::OK;
        };
        let spell = ObjectTypeId(SPE_DIG.0 + pick.line as i16);

        self.perform_spell(spell, false, 0)
    }

    /// The `#wiztelekinesis` command: hurls monsters, or the hero.
    /// C: wizcmds.c:wiz_telekinesis()
    pub(super) fn telekinesis_command(&mut self) -> CommandResult {
        let mut at = self.hero.position;
        self.print_message("Pick a monster to hurtle.");
        loop {
            if self.get_position(&mut at, true, Some("a monster")) < 0 || at.x < 1 {
                return CommandResult::CANCEL;
            }
            let monster = self.level.monster_at_position(at.x, at.y);
            let seen = monster.is_some_and(|m| self.can_spot_monster(m));
            if seen || self.hero.is_at(at.x, at.y) {
                if !self.get_direction(Some("which direction?")) {
                    return CommandResult::CANCEL;
                }
                let (dx, dy) = (self.hero.dx, self.hero.dy);
                if let Some(monster) = monster {
                    self.monster_hurtles(monster, dx, dy, 6);
                    if self.monsters.is_alive(monster) && self.can_spot_monster(monster) {
                        let m = self.monsters.get(monster);
                        at = m.position;
                    }
                } else {
                    self.hurtle(dx, dy, 6, false);
                    at = self.hero.position;
                }
            }
            if self.hero.level_change_flags != crate::action::stairs::UTOTYPE_NONE {
                return CommandResult::OK;
            }
        }
    }

    /// The `#wizsmell` command.
    /// C: wizcmds.c:wiz_smell()
    pub(super) fn smell_command(&mut self) -> CommandResult {
        let mut at = self.hero.position;
        if !self
            .creature_type(crate::monster::traits::Creature::Hero)
            .olfaction()
        {
            self.you("are incapable of detecting odors in your present form.");
            return CommandResult::OK;
        }
        self.you("can move the cursor to a monster that you want to smell.");
        loop {
            self.print_message("Pick a monster to smell.");
            if self.get_position(&mut at, true, Some("a monster")) < 0 || at.x < 0 {
                return CommandResult::CANCEL;
            }
            let here = self.hero.is_at(at.x, at.y);
            let monster = if here {
                self.hero.steed
            } else {
                self.level.monster_at_position(at.x, at.y)
            };
            let is_hero = here && monster.is_none();
            let species = if is_hero {
                Some(self.hero.current_species)
            } else {
                monster.map(|m| self.monsters.get(m).species)
            };
            let glyph = self.glyph_at(at.x, at.y);
            if let Some(species) = species {
                if is_hero {
                    let arm = self.hero.body_part(&self.catalog, ARM);
                    self.you(&format!("surreptitiously sniff under your {arm}."));
                }
                if !self.hero_smells_species(species) {
                    let who = if is_hero {
                        "You seem"
                    } else {
                        "That monster seems"
                    };
                    self.print_message(&format!("{who} to not give off any smell."));
                }
                if !crate::display::glyph_is_monster(glyph) {
                    self.map_invisible(at.x, at.y);
                }
            } else {
                self.you("don't smell any monster there.");
                if crate::display::glyph_is_invisible(glyph) {
                    self.unmap_invisible(at.x, at.y);
                }
            }
        }
    }

    /// The `#wizkill` command: slays monsters, as the hero's deed unless with
    /// the `m` prefix.
    /// C: wizcmds.c:wiz_kill()
    pub(super) fn kill_command(&mut self) -> CommandResult {
        let here = self.hero.level;
        let mut at = self.hero.position;
        let mut prompt = "Pick first monster to slay:";
        loop {
            self.print_message(prompt);
            prompt = "Next monster:";
            let verbose = std::mem::replace(&mut self.flags.verbose, false);
            let describe = std::mem::replace(&mut self.options.instance_flags.autodescribe, true);
            let answer = self.get_position(&mut at, true, Some("a monster"));
            self.flags.verbose = verbose;
            self.options.instance_flags.autodescribe = describe;
            if answer < 0 || at.x < 1 {
                break;
            }
            let monster = if self.hero.is_at(at.x, at.y) {
                match self.pick_steed_or_suicide() {
                    Some(steed) => Some(steed),
                    None => break,
                }
            } else if self.hero.swallowed {
                let hero = self.hero.position;
                self.hero
                    .stuck_to
                    .filter(|_| (at.x - hero.x).abs() <= 1 && (at.y - hero.y).abs() <= 1)
            } else {
                self.level.monster_at_position(at.x, at.y)
            };
            self.unmap_invisible(at.x, at.y);
            let Some(monster) = monster else {
                self.there("is no monster there.");
                break;
            };
            self.slay_chosen_monster(monster);
            if self.hero.level_change_flags != crate::action::stairs::UTOTYPE_NONE
                || self.hero.level != here
            {
                break;
            }
        }
        self.free_dead_monsters();
        CommandResult::OK
    }

    /// The player chose the hero's own place for `#wizkill`: the steed, if it
    /// is to die, or the hero.
    /// C: wizcmds.c:wiz_kill()
    fn pick_steed_or_suicide(&mut self) -> Option<MonsterId> {
        if let Some(steed) = self.hero.steed {
            let name = self.monster_name(steed);
            match self.ask_yes_no(&format!("Kill {name}?"), "ynq", b'q', true) {
                b'y' => return Some(steed),
                b'q' => return None,
                _ => {}
            }
        }
        let question = if self.hero_extras.role.species == PM_SAMURAI {
            "Perform seppuku?"
        } else {
            "Commit suicide?"
        };
        if self.ask_carefully(true, question) {
            let his = if self.flags.female { "her" } else { "his" };
            self.hero_dies(Death::Died, Killer::By(&format!("{his} own player")));
        }
        None
    }

    /// C: wizcmds.c:wiz_kill()
    fn slay_chosen_monster(&mut self, monster: MonsterId) {
        let tame = self.monsters.get(monster).tameness != 0;
        let engulfer = self.hero.swallowed && self.hero.stuck_to == Some(monster);
        let seen = self.can_spot_monster(monster) || engulfer;
        let mut suppress = SUPPRESS_IT | SUPPRESS_HALLUCINATION;
        if tame && self.monsters.monster_has_given_name(monster) {
            suppress |= SUPPRESS_SADDLE;
        }
        let article = match (tame, seen) {
            (true, _) => Article::Your,
            (false, true) => Article::The,
            (false, false) => Article::A,
        };
        let adjective = match (tame, seen) {
            (true, true) => Some("poor"),
            (true, false) => Some("poor, unseen"),
            (false, true) => None,
            (false, false) => Some("unseen"),
        };
        let name = self.monster_name_with(monster, article, adjective, suppress, false);
        let nonliving = self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .nonliving();
        if !self.options.instance_flags.menu_requested {
            // Normal case: hero is credited/blamed.
            let verb = if nonliving { "destroy" } else { "kill" };
            self.you(&format!("{verb} {name}!"));
            self.hero_kills_monster(monster, crate::monster::death::XKILL_NOMSG);
        } else {
            self.context.action.monster_moving = true;
            let how = if nonliving { "destroyed" } else { "killed" };
            self.print_message(&format!("{} is {how}.", capitalized(name)));
            self.monster_killed(monster, None, i32::from(AD_PHYS.0));
            self.context.action.monster_moving = false;
        }
    }

    /// The `#wizintrinsic` command: gives the hero properties for a while.
    /// C: wizcmds.c:wiz_intrinsic()
    /// C: timeout.c:property_by_index()
    pub(super) fn intrinsic_command(&mut self) -> CommandResult {
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        let mut lines = Vec::new();
        if self.options.instance_flags.cmdassist {
            self.add_menu_text(
                win,
                &format!(
                    "[Precede any selection with a count to increment by other than \
                     {DEFAULT_TIMEOUT_INCREASE}.]"
                ),
            );
            lines.push(None);
        }
        for (property, name) in TIMED_PROPERTIES {
            if property == HALLUC_RES {
                continue; // Grayswandir vs hallucination; ought to be redone.
            }
            if property == FIRE_RES {
                self.add_menu_text(win, "--");
                lines.push(None);
            }
            let turns = self.hero.properties[property].intrinsic & TIMEOUT;
            let text = if turns != 0 {
                format!("{name:<27} [{turns}]")
            } else {
                name.to_owned()
            };
            self.add_choice(win, 0, &text, MENU_ITEMFLAGS_NONE);
            lines.push(Some((property, name)));
        }
        self.window.end_menu(win, Some("Which intrinsics?"));
        let picks = self.select_menu(win, PICK_ANY);
        self.destroy_window(win);
        for pick in picks.unwrap_or_default() {
            let turns = if pick.count == -1 {
                DEFAULT_TIMEOUT_INCREASE
            } else {
                pick.count
            };
            if let Some((property, name)) = lines[pick.line]
                && turns > 0
            {
                self.give_property_for(property, name, turns);
            }
        }
        self.redraw_screen();
        CommandResult::OK
    }

    /// The hero gets property `property`, called `name`, for `turns` more turns.
    /// C: wizcmds.c:wiz_intrinsic()
    fn give_property_for(&mut self, property: u8, name: &str, turns: i64) {
        let intrinsic = self.hero.properties[property].intrinsic;
        let old = intrinsic & TIMEOUT;
        let mut new = old + turns;
        if matches!(property, SICK | SLIMED | STONED) && old > 0 {
            new = old; // Avoid delaying the hero's doom.
        }
        let still = |g: &Self| {
            if g.hero.properties[property].intrinsic != 0 {
                " still"
            } else {
                ""
            }
        };
        match property {
            BLINDED => self.make_blinded(new, true),
            DEAF => self.make_deaf(new, true),
            HALLUC => {
                self.make_hallucinated(new, true, WornSlots::empty());
            }
            SICK => {
                let kind = if self.rng.below(2) == 0 {
                    crate::action::eat::SICK_VOMITABLE
                } else {
                    crate::action::eat::SICK_NONVOMITABLE
                };
                self.make_sick(new, Some(INTRINSIC_COMMAND), true, kind);
            }
            SLIMED => {
                let text = format!("You are{} turning into slime.", still(self));
                self.make_slimed(new, Some(&text));
            }
            STONED => {
                let text = format!("You are{} turning into stone.", still(self));
                self.make_stoned(new, Some(&text), Some(Killer::By(INTRINSIC_COMMAND)));
            }
            STUNNED => self.make_stunned(new, true),
            VOMITING => {
                let text = format!("You are{} vomiting.", still(self));
                self.make_vomiting(new, false);
                self.print_message(&text);
            }
            _ => {
                if property == WARN_OF_MON && !self.hero.has_property(WARN_OF_MON) {
                    let warning = &mut self.context.action.warning_type;
                    warning.species_index = PM_GRID_BUG;
                    warning.species = Some(PM_GRID_BUG.index());
                }
                if property == GLIB {
                    self.make_glib(new);
                } else {
                    self.hero.increment_intrinsic_timeout(property, turns);
                }
                self.display.state.update_status = true; // With the message.
                let how = if old != 0 { "increased by" } else { "set to" };
                self.print_message(&format!("Timeout for {name} {how} {turns}."));
            }
        }
        // This has to be after the timeout has changed.
        if property == LEVITATION || property == FLYING {
            self.float_vs_flight();
        } else if property == PROT_FROM_SHAPE_CHANGERS {
            self.freeze_shape_changers();
        }
        if matches!(property, WWALKING | LEVITATION | FLYING) && self.hero.underwater {
            self.pool_effects(false);
        }
    }

    /// Asks the player for a monster to create, and does.
    /// C: read.c:create_particular()
    pub(crate) fn create_chosen_monster(&mut self) -> bool {
        const TRIES: i32 = 5;
        let mut prompt = "Create what kind of monster?".to_owned();
        let mut hinted = false;
        for attempt in 0..TRIES {
            let answer = self.ask_line(&prompt);
            let answer = nethack_data::support::util::collapse_spaces(answer.as_bytes());
            let answer = String::from_utf8_lossy(&answer).into_owned();
            if answer.starts_with('\x1b') {
                return false;
            }
            if let Some(request) = self.parse_monster_request(&answer) {
                return self.create_requested_monsters(request);
            }
            // No good; try again...
            if !answer.is_empty() || hinted || attempt == TRIES - 1 {
                self.print_message("I've never heard of such monsters.");
            } else {
                self.print_message("Try again (type * for random, ESC to cancel).");
                hinted = true;
            }
            // When a second try is needed, expand the prompt.
            if attempt == 0 {
                prompt.push_str(" [type name or symbol]");
            }
        }
        self.print_message("That's enough tries!");
        false
    }

    /// What the player means by `text`, such as "3 hostile invisible orcs".
    /// C: read.c:create_particular_parse()
    fn parse_monster_request(&mut self, text: &str) -> Option<MonsterRequest> {
        let first_count = 1 + self.context.multi_turn.max(0);
        let mut request = MonsterRequest {
            count: first_count,
            species: self.hero_extras.role.species,
            ..Default::default()
        };
        // Blank out `word` where it first is, whatever it is part of.
        let take_from = |text: &mut String, word: &str| {
            let Some(at) = text.to_ascii_lowercase().find(word) else {
                return false;
            };
            text.replace_range(at..at + word.len(), &" ".repeat(word.len()));
            true
        };
        let mut text = text.to_owned();
        // A quantity, or the segments of a long worm's tail.
        if text.starts_with(|c: char| c.is_ascii_digit()) {
            request.count = nethack_data::support::util::leading_integer(&text);
            let rest = text
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start_matches(' ');
            let rest = rest.strip_prefix('-').unwrap_or(rest);
            text = rest.to_owned();
            if take_from(&mut text, "segment ") {
                request.worm_segments = request.count;
                request.count = first_count;
            }
        }
        let most = ((COLNO - 1) * ROWNO) as i32;
        if !(1..=most).contains(&request.count) {
            request.count = most - self.monster_census(false);
        }
        let mut take = |word: &str| take_from(&mut text, word);
        request.saddled = take("saddled ");
        request.sleeping = take("sleeping ");
        request.invisible = take("invisible ");
        request.hidden = take("hidden ");
        if take("female ") {
            request.female = Some(true);
        }
        if take("male ") {
            request.female = Some(false);
        }
        let text = nethack_data::support::util::collapse_spaces(text.as_bytes());
        let text = String::from_utf8_lossy(&text).into_owned();
        let mut name = text.as_str();
        for (word, tame, peaceful) in [
            ("tame ", true, None),
            ("peaceful ", false, Some(true)),
            ("hostile ", false, Some(false)),
        ] {
            if name
                .get(..word.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(word))
            {
                name = &name[word.len()..];
                (request.tame, request.peaceful) = (tame, peaceful);
                break;
            }
        }
        // Decide whether a valid monster was chosen.
        if self.options.wizard_mode && matches!(name, "*" | "random") {
            request.random = true;
            return Some(request);
        }
        let mut gender = nethack_data::tables::monster_type::NEUTRAL;
        let species = crate::monster::monster_type::name_to_monster(name, Some(&mut gender));
        let named_female = match gender {
            nethack_data::tables::monster_type::NEUTRAL => None,
            gender => Some(gender != 0),
        };
        if request.female.is_none() {
            request.female = named_female;
        } else if named_female.is_some() && named_female != request.female {
            request.gender_conflict = true;
        }
        if species != NON_PM {
            request.species = species;
            return Some(request);
        }
        let (class, species) = self.catalog.name_to_monster_class(name);
        if species != NON_PM {
            request.species = species;
            return Some(request);
        }
        let class = class?;
        if class == S_invisible {
            request.species = PM_STALKER; // Not an actual monster class.
        } else {
            request.class = Some(class);
        }
        Some(request)
    }

    /// Creates what the player asked for: whether anything was made.
    /// C: read.c:create_particular_creation()
    fn create_requested_monsters(&mut self, request: MonsterRequest) -> bool {
        let chosen = (!request.random).then_some(request.species);
        let mut species = chosen;
        if let Some(wanted) = chosen
            && let Some(other) = crate::monster::revival::revives_as_other(
                &self.catalog.monster_types,
                wanted,
                false,
                false,
            )
        {
            species = Some(other);
            if wanted != PM_LONG_WORM_TAIL {
                // Wizard mode can override handling of special monsters.
                let name = |g: &Self, species: Species| {
                    let names = &g.catalog.monster_types[species.index()].names;
                    names[nethack_data::tables::monster_type::NEUTRAL as usize].unwrap_or_default()
                };
                let question = format!(
                    "Creating {} instead; force {}?",
                    name(self, other),
                    name(self, wanted)
                );
                if self.ask_yes_or_no(&question) == b'y' {
                    species = Some(wanted);
                }
            }
        }
        let mut any = false;
        for _ in 0..request.count {
            if let Some(class) = request.class {
                species = self.random_species_of_class(class, GenerationFlags::empty());
            } else if request.random {
                species = self.random_species();
            }
            let one_gender = species.is_some_and(|s| {
                let t = &self.catalog.monster_types[s.index()];
                t.is_male() || t.is_female()
            });
            let mut flags = match request.female {
                Some(_) if one_gender && !request.gender_conflict => NO_MM_FLAGS,
                Some(true) => MM_FEMALE,
                Some(false) => MM_MALE,
                None => NO_MM_FLAGS,
            };
            if !request.gender_conflict {
                flags |= MM_NOEXCLAM; // No surprise.
            }
            if request.invisible {
                flags |= MM_MINVIS;
            }
            let worm = request.species == PM_LONG_WORM && request.worm_segments != 0;
            if worm {
                flags |= MM_NOTAIL;
            }
            let hero = self.hero.position;
            let Some(monster) = self.make_monster(species, hero, flags) else {
                // Quit trying if creation failed and is going to repeat.
                if request.class.is_none() && !request.random {
                    break;
                }
                continue;
            };
            if worm {
                let at = self.monsters.get(monster).position;
                self.level
                    .init_worm(&self.monsters, monster, request.worm_segments);
                self.place_worm_tail_randomly(monster, at);
            }
            self.adjust_requested_monster(monster, &request);
            any = true;
            let shapeshifter = self.monsters.get(monster).shapeshifter_species;
            if let Some(wanted) = chosen
                && shapeshifter != NON_PM
                && shapeshifter != wanted
            {
                self.change_shape(monster, Some(wanted), false, false);
            }
        }
        any
    }

    /// C: read.c:create_particular_creation()
    fn adjust_requested_monster(&mut self, monster: MonsterId, request: &MonsterRequest) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        if request.tame {
            self.tame_monster(monster, None, false);
        } else if let Some(peaceful) = request.peaceful {
            let m = self.monsters.get_mut(monster);
            m.tameness = 0;
            m.peaceful = peaceful;
            self.set_malign(monster);
        }
        if request.saddled
            && self.monsters.can_saddle(&self.catalog, monster)
            && self
                .monsters
                .which_armor(&self.objects, monster, W_SADDLE)
                .is_none()
        {
            self.put_saddle_on_monster(None, monster);
        }
        if request.hidden {
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            let covered = self.level.objects_at[crate::dungeon::level::cell_index(x, y)].is_some();
            if (t.is_hider() && t.symbol != S_MIMIC)
                || (t.hides_under() && covered)
                || (t.symbol == S_EEL && self.is_pool(x, y))
            {
                self.monsters.get_mut(monster).undetected = true;
            }
        }
        if request.sleeping {
            self.monsters.get_mut(monster).sleeping = true;
        }
        if (request.hidden || request.invisible) && !self.can_spot_monster(monster) {
            self.flash_monster(monster);
        }
    }

    /// The `#migratemons` command: lists the monsters on their way elsewhere.
    /// C: wizcmds.c:wiz_migrate_mons()
    pub(super) fn list_migrating_command(&mut self) -> CommandResult {
        use crate::dungeon::LevelAddress;
        let here = self.hero.level;
        let next = if self.topology.is_named(here, "castle") {
            self.topology.named_levels["valley"]
        } else if here.level < self.topology.dungeon(here).level_count {
            let depth = self.topology.depth(here);
            self.topology.get_level(here, depth + 1)
        } else {
            LevelAddress::default()
        };
        self.list_migrating_monsters(next);
        if next == LevelAddress::default() {
            self.print_message("Can't get there from here.");
            return CommandResult::OK;
        }
        let answer = self.ask_line("How many random monsters to migrate to next level? [0]");
        if answer.is_empty() || answer.starts_with('\x1b') {
            return CommandResult::OK;
        }
        // Less than none stands for those that are here already.
        let wanted = nethack_data::support::util::leading_integer(&answer);
        let most = ((COLNO - 1) * ROWNO) as u32;
        let off = std::mem::replace(&mut self.options.instance_flags.debug_mongen, false);
        for _ in 0..wanted.unsigned_abs().min(most) {
            let monster = if wanted > 0 {
                let species = self.random_species();
                self.make_monster(species, Coord { x: 0, y: 0 }, MM_NOMSG)
            } else {
                self.level.monsters
            };
            if let Some(monster) = monster {
                self.migrate_to_level(monster, next, MIGR_RANDOM);
            }
        }
        self.options.instance_flags.debug_mongen = off;
        CommandResult::OK
    }

    /// Lists the migrating monsters that the player asks for; `next` is the
    /// level below.
    /// C: wizcmds.c:list_migrating_mons()
    /// C: wizcmds.c:migrsort_cmp()
    fn list_migrating_monsters(&mut self, next: crate::dungeon::LevelAddress) {
        let here = self.hero.level;
        let mut travelers: Vec<(char, MonsterId)> = self
            .monsters
            .monster_chain(self.off_level_lists.migrating_monsters)
            .into_iter()
            .map(|id| {
                let m = self.monsters.get(id);
                let to = (m.believed_hero_position.x, m.believed_hero_position.y);
                let mark = if to == (here.dungeon, here.level) {
                    'c'
                } else if to == (next.dungeon, next.level) {
                    'n'
                } else {
                    'o'
                };
                (mark, id)
            })
            .collect();
        if travelers.is_empty() {
            self.print_message("No monsters currently migrating.");
            return;
        }
        let count = |mark| travelers.iter().filter(|t| t.0 == mark).count();
        let (now, below, others) = (count('c'), count('n'), count('o'));
        self.print_message(&format!(
            "{now} mon{} pending for current level, {below} for next level, {others} for others.",
            plural_suffix(now as i64)
        ));
        let (mut choices, mut unseen) = (String::new(), String::new());
        for (mark, count) in [('c', now), ('n', below), ('o', others)] {
            if count != 0 {
                choices.push(mark);
            } else {
                unseen.push(mark);
            }
        }
        choices.push_str("a q");
        if !unseen.is_empty() {
            choices.push_str(&format!("\x1b{unseen}"));
        }
        let answer = char::from(self.ask_yes_no("List which?", &choices, b'q', true));
        if answer == 'q' {
            return;
        }
        travelers.retain(|t| answer == 'a' || t.0 == answer);
        if travelers.is_empty() || !"cnoa".contains(answer) {
            self.print_message("None.");
            return;
        }
        let s = plural_suffix(travelers.len() as i64);
        let mut lines = vec![
            match answer {
                'c' => format!("Monster{s} migrating to current level:"),
                'n' => format!("Monster{s} migrating to next level:"),
                'o' => format!("Monster{s} migrating to 'other' levels:"),
                _ => "All migrating monsters:".to_owned(),
            },
            String::new(),
        ];
        travelers.sort_by_key(|t| {
            let m = self.monsters.get(t.1);
            (m.believed_hero_position.x, m.believed_hero_position.y, m.id)
        });
        for (_, id) in travelers {
            let mut line = format!(
                "  {}",
                self.monsters.minimal_monster_name(&self.catalog, id)
            );
            if let Some(name) = self.monsters.monster_given_name(id) {
                line.push_str(&format!(" named {name}"));
            }
            let m = self.monsters.get(id);
            if matches!(answer, 'o' | 'a') {
                line.push_str(&format!(
                    " to {}:{}",
                    m.believed_hero_position.x, m.believed_hero_position.y
                ));
            }
            if m.track[0].x == MIGR_EXACT_XY {
                line.push_str(&format!(" at <{},{}>", m.track[1].x, m.track[1].y));
            }
            lines.push(line);
        }
        self.show_text(&lines, false);
    }

    /// The `#wizmakemap` command: makes the level anew.
    /// C: wizcmds.c:wiz_makemap()
    pub(super) fn remake_level_command(&mut self) -> CommandResult {
        let hero = self.hero.position;
        let in_tower = self.in_wizards_tower(hero);
        self.discard_level();
        let data_dir = self.program.data_dir.clone();
        let strong_seed = self.program.strong_seed;
        self.make_level(&data_dir, strong_seed).unwrap_or_else(|e| {
            unreachable!("mklev: {e:?}: the game's own scripts and tables make a level")
        });
        self.arrive_on_remade_level(in_tower);
        CommandResult::OK
    }

    /// The hero's level is about to be replaced; only pets next to the hero
    /// are kept.
    /// C: cmd.c:makemap_prepost()
    /// C: dungeon.c:rm_mapseen()
    fn discard_level(&mut self) {
        use crate::command::chronicle::{MINES_PRIZE, SOKOBAN_PRIZE};
        self.discard_level_monsters();
        let here = self.hero.level;
        self.dungeon_state.seen_levels.remove(&here);
        if self.topology.is_named(here, "minend") {
            if self.hero.remove_achievement(MINES_PRIZE) {
                self.print_message("Mine's-end achievement revoked.");
            }
            self.context.action.achievements.mines_prize_id = 0;
        } else if self.topology.is_named(here, "soko1") {
            if self.hero.remove_achievement(SOKOBAN_PRIZE) {
                self.print_message("Soko-prize achievement revoked.");
            }
            self.context.action.achievements.sokoban_prize_id = 0;
        }
        if self.hero_extras.worn.ball.is_some() {
            self.release_ball(false);
            self.lift_ball_and_chain();
        }
        // Reset lock picking unless it's for a carried container, and digging
        // if it was taking place on this level.
        self.context.abandon_lock_of(&self.objects, None);
        if self.context.action.digging.level == here {
            self.context.action.digging = crate::action_context::DigInfo::default();
        }
        self.options.instance_flags.travel_destination = Coord { x: 0, y: 0 };
        self.context.action.polearm.hit_monster = None;
        self.free_hero_from_trap(false);
        self.check_special_room(true);
        self.level_extras.up_destination = Default::default();
        self.level_extras.down_destination = Default::default();
        self.hero.set_stuck_to(&mut self.display, None);
        self.hero.underwater = false;
        self.hero.undetected = false;
        self.free_dead_monsters();
        self.save_level_and_free();
    }

    /// C: wizcmds.c:makemap_remove_mons()
    fn discard_level_monsters(&mut self) {
        self.gather_followers(true);
        for monster in self.monsters.monster_chain(self.level.monsters) {
            // If already dead, it will be freed with the rest.
            if !self.monsters.get(monster).is_dead() {
                self.remove_monster_without_trace(monster, false);
            }
        }
        let here = self.hero.level;
        for monster in self
            .monsters
            .monster_chain(self.off_level_lists.migrating_monsters)
        {
            let m = self.monsters.get(monster);
            let belongs = m.extensions.as_ref().is_some_and(|x| {
                let shop = x.shopkeeper.as_ref().map(|s| s.shop_level);
                let shrine = x.priest.as_ref().map(|p| p.shrine_level);
                let vault = x.guard.as_ref().map(|g| g.level);
                (m.is_shopkeeper && shop == Some(here))
                    || (m.is_priest && shrine == Some(here))
                    || (m.is_guard && vault == Some(here))
            });
            if belongs {
                self.remove_monster_without_trace(monster, true);
            }
        }
        self.free_dead_monsters();
    }

    /// Takes `monster` out of the game as if it never was, from among the
    /// migrating ones with `migrating`.
    /// C: wizcmds.c:makemap_unmakemon()
    fn remove_monster_without_trace(&mut self, monster: MonsterId, migrating: bool) {
        let species = self.monsters.get(monster).species;
        let unique = self.catalog.monster_types[species.index()]
            .generation_flags
            .intersects(G_UNIQ);
        let vitals = &mut self.catalog.monster_vitals[species.index()];
        if unique {
            vitals.flags &= !G_EXTINCT;
        }
        vitals.born = vitals.born.saturating_sub(1);
        let here = self.hero.level;
        let m = self.monsters.get_mut(monster);
        let shop = m.extensions.as_ref().and_then(|x| x.shopkeeper.as_ref());
        if m.is_guard {
            m.is_guard = false; // After this, it can be removed.
        } else if m.is_dead() {
            return; // Already set to be discarded.
        } else if m.is_shopkeeper && shop.is_some_and(|s| s.shop_level == here) {
            self.settle_bill(Some(monster));
        }
        if migrating {
            let chain = self
                .monsters
                .monster_chain(self.off_level_lists.migrating_monsters);
            let next = self.monsters.get(monster).next;
            match chain.iter().position(|&m| m == monster) {
                Some(0) => self.off_level_lists.migrating_monsters = next,
                Some(at) => self.monsters.get_mut(chain[at - 1]).next = next,
                None => {}
            }
            let first = self.level.monsters;
            let m = self.monsters.get_mut(monster);
            m.state |= crate::monster::MON_OFFMAP;
            m.state &= !(crate::monster::MON_MIGRATING
                | crate::monster::MON_LIMBO
                | crate::monster::MON_ENDGAME_MIGRATING
                | crate::monster::TERRAIN_FALLOUT_MASK);
            m.next = first;
            self.level.monsters = Some(monster);
        }
        self.remove_monster(monster);
    }

    /// The hero arrives on the level made in place of the old one.
    /// C: cmd.c:makemap_prepost()
    fn arrive_on_remade_level(&mut self, in_tower: bool) {
        self.vision_reset();
        self.display.vision.full_recalc = true;
        self.clear_screen();
        let up = self.hero.special_items.amulet;
        self.hero_on_random_spot(up, in_tower);
        self.place_arriving_monsters();
        self.kill_genocided_monsters();
        let at = self.hero.position;
        if let Some(monster) = self.level.monster_at_position(at.x, at.y) {
            self.hero_collides_with_monster(monster);
        }
        self.hero_extras.init_track();
        if self.hero_extras.worn.ball.is_some() {
            self.lift_ball_and_chain();
            self.place_ball_and_chain();
        }
        self.redraw_screen();
        self.flush_screen(true);
        if let Some(message) = self.level_extras.level_message.take() {
            self.deliver_by_message(&message);
        }
        self.check_special_room(false);
        self.save_current_state();
    }

    /// The `#wizloaddes` command: replaces the level by one that a script
    /// makes.
    /// C: wizcmds.c:wiz_load_splua()
    /// C: sp_lev.c:lspo_reset_level()
    /// C: sp_lev.c:lspo_finalize_level()
    pub(super) fn load_level_script_command(&mut self) -> CommandResult {
        let Some(name) = self.ask_for_script("Load which des lua file?") else {
            return CommandResult::CANCEL;
        };
        let tower = |g: &Self| {
            let hero = g.hero.position;
            g.in_wizards_tower(hero)
        };
        self.options.instance_flags.lua_testing = true;
        self.discard_level();
        self.level_generation.making_level = true;
        self.init_level_objects();
        self.clear_level_structures();
        let data_dir = self.program.data_dir.clone();
        if let Err(error) = self.load_special(&data_dir, &name) {
            self.level_generation.level_script = None;
            self.impossible(&format!("{error}"));
        }
        let in_tower = tower(self);
        self.finish_scripted_level().unwrap_or_else(|e| {
            unreachable!(
                "fixing up the level: {e:?}: finishing a level fails only on a path not ported"
            )
        });
        self.arrive_on_remade_level(in_tower);
        self.options.instance_flags.lua_testing = false;
        CommandResult::OK
    }

    /// The `#wizloadlua` command: runs a Lua script.
    /// C: wizcmds.c:wiz_load_lua()
    pub(super) fn load_script_command(&mut self) -> CommandResult {
        let Some(name) = self.ask_for_script("Load which lua file?") else {
            return CommandResult::CANCEL;
        };
        let data_dir = self.program.data_dir.clone();
        if let Err(error) = crate::lua::LuaEngine::run_script(self, &data_dir, &name) {
            self.impossible(&format!("{error}"));
        }
        CommandResult::OK
    }

    /// Asks for the name of a Lua script.
    fn ask_for_script(&mut self, question: &str) -> Option<String> {
        let mut name = self.ask_line(question);
        if name.is_empty() || name.starts_with('\x1b') {
            return None;
        }
        if !name.ends_with(".lua") {
            // C appends to a buffer of BUFSZ (256) bytes.
            if name.len() + 4 >= 256 {
                self.print_message("That file name is too long.");
                return None;
            }
            name.push_str(".lua");
        }
        Some(name)
    }
}
