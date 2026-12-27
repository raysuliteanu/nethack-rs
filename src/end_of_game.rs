// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from end.c, rip.c, shknam.c, dothrow.c,
// invent.c, bones.c, windows.c, role.c and topten.c. The Git history records
// each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2017.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985,1993.
// Copyright (c) D. Cohrs, 1993.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985-1999.
// NetHack may be freely redistributed.  See license for details.

//! The end of the game: what killed the hero, the questions asked then, the
//! score and the tombstone.
//!
//! C: end.c
//! C: rip.c

use crate::dungeon::DungeonTopology;
use crate::flags::{Flags, PARANOID_QUIT};
use crate::game::{Context, Game, Hero, MonsterId, ObjectId};
use crate::interface::message::PLNMSG_OK_DONT_DIE;
use crate::interface::window::{TextAttribute, WindowId, WindowKind};
use crate::monster::creation::APPEARANCE_MONSTER;
use crate::monster::names::species_name;
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::names::grammar::an;
use nethack_data::support::calendar::LocalTime;
use nethack_data::support::util::BUFSZ;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// C: ACH_AMUL
pub(crate) const ACHIEVEMENT_AMULET: i8 = 6;
/// C: ACH_UWIN
pub(crate) const ACHIEVEMENT_ASCENDED: i8 = 9;

/// What killed the hero, and how the story tells it.
/// C: struct kinfo
#[derive(Clone, Copy, Debug)]
pub enum Killer<'a> {
    /// "killed by a" something.
    /// C: KILLED_BY_AN
    An(&'a str),
    /// "killed by" something.
    /// C: KILLED_BY
    By(&'a str),
    /// The whole story.
    /// C: NO_KILLER_PREFIX
    Plain(&'a str),
}

/// What will have killed the hero, once a property runs out.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DelayedKiller {
    /// C: id
    pub(crate) property: u8,
    /// It is told without an article.
    pub(crate) proper: bool,
    pub(crate) name: String,
}

impl DelayedKiller {
    pub(crate) fn as_killer(&self) -> Killer<'_> {
        if self.name.is_empty() {
            Killer::Plain("killed by petrification")
        } else if self.proper {
            Killer::By(&self.name)
        } else {
            Killer::An(&self.name)
        }
    }
}

impl<'a> Killer<'a> {
    /// The same way to tell of `name`.
    fn with_name(self, name: &str) -> Killer<'_> {
        match self {
            Killer::An(_) => Killer::An(name),
            Killer::By(_) => Killer::By(name),
            Killer::Plain(_) => Killer::Plain(name),
        }
    }

    /// What it is, without how it is told.
    pub(crate) fn name(self) -> &'a str {
        match self {
            Killer::An(name) | Killer::By(name) | Killer::Plain(name) => name,
        }
    }
}

impl<'a> From<&'a str> for Killer<'a> {
    fn from(name: &'a str) -> Self {
        Killer::An(name)
    }
}

impl<'a> From<&'a String> for Killer<'a> {
    fn from(name: &'a String) -> Self {
        Killer::An(name)
    }
}

/// How the game ended; the hero lives in the cases after `Genocided`. A panic
/// (C `PANICKED`) ends the program in its own way.
/// C: enum game_end_types
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Death {
    /// C: DIED
    Died,
    /// C: CHOKING
    Choked,
    /// C: POISONING
    Poisoned,
    /// C: STARVING
    Starved,
    /// C: DROWNING
    Drowned,
    /// C: BURNING
    Burned,
    /// Sunk into lava.
    /// C: DISSOLVED
    Dissolved,
    /// C: CRUSHING
    Crushed,
    /// C: STONING
    Petrified,
    /// C: TURNED_SLIME
    Slimed,
    /// C: GENOCIDED
    Genocided,
    /// The game's files were tampered with.
    /// C: TRICKED
    Tricked,
    /// C: QUIT
    Quit,
    /// C: ESCAPED
    Escaped,
    /// C: ASCENDED
    Ascended,
}

impl Death {
    /// C: killed_by_prefix[]
    fn prefix(self) -> &'static str {
        match self {
            Death::Died => "killed by ",
            Death::Poisoned => "poisoned by ",
            Death::Starved => "died of ",
            Death::Burned => "burned by ",
            Death::Dissolved => "dissolved in ",
            Death::Crushed => "crushed to death by ",
            Death::Choked => "choked on ",
            Death::Drowned => "drowned in ",
            Death::Petrified => "petrified by ",
            Death::Slimed => "turned to slime by ",
            Death::Genocided => "killed by ",
            Death::Tricked | Death::Quit | Death::Escaped | Death::Ascended => "",
        }
    }

    pub(crate) fn hero_died(self) -> bool {
        self <= Death::Genocided
    }

    /// "when you ..."
    /// C: ends[]
    fn verb(self) -> &'static str {
        match self {
            Death::Died => "died",
            Death::Poisoned => "were poisoned",
            Death::Starved => "starved",
            Death::Burned => "burned",
            Death::Dissolved => "dissolved in the lava",
            Death::Crushed => "were crushed",
            Death::Choked => "choked",
            Death::Drowned => "drowned",
            Death::Petrified => "turned to stone",
            Death::Slimed => "turned into slime",
            Death::Genocided => "were genocided",
            Death::Tricked => "were tricked",
            Death::Quit => "quit",
            Death::Escaped => "escaped",
            Death::Ascended => "ascended",
        }
    }
}

/// C: rip_txt[]
const TOMBSTONE: [&str; 15] = [
    "                       ----------",
    "                      /          \\",
    "                     /    REST    \\",
    "                    /      IN      \\",
    "                   /     PEACE      \\",
    "                  /                  \\",
    "                  |                  |",
    "                  |                  |",
    "                  |                  |",
    "                  |                  |",
    "                  |                  |",
    "                  |                  |",
    "                  |       1001       |",
    "                 *|     *  *  *      | *",
    "        _________)/\\\\_//(\\/(/\\)/\\//\\/|_)_______",
];
/// The middle of the stone's face.
/// C: STONE_LINE_CENT
const STONE_CENTER: usize = 28;
/// How much fits on a line of it.
/// C: STONE_LINE_LEN
const STONE_WIDTH: usize = 16;
const NAME_LINE: usize = 6;
const GOLD_LINE: usize = 7;
const DEATH_LINE: usize = 8;
const YEAR_LINE: usize = 12;

/// Splits `story` into lines that fit on the tombstone.
/// C: rip.c:genl_outrip()
fn story_lines(story: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest: Vec<char> = story.chars().collect();
    for _ in DEATH_LINE..YEAR_LINE {
        let mut end = rest.len();
        if end > STONE_WIDTH {
            // The last space that leaves a line that fits.
            end = (1..=STONE_WIDTH)
                .rev()
                .find(|&i| rest[i] == ' ')
                .unwrap_or(STONE_WIDTH);
        }
        lines.push(rest[..end].iter().collect());
        let skip = usize::from(rest.get(end) == Some(&' '));
        rest.drain(..(end + skip).min(rest.len()));
    }
    lines
}

/// Writes `text` in the middle of line `line` of the stone.
/// C: rip.c:center()
fn engrave_stone(stone: &mut [Vec<char>], line: usize, text: &str) {
    let text: Vec<char> = text.chars().collect();
    let start = STONE_CENTER - text.len().div_ceil(2);
    stone[line][start..start + text.len()].copy_from_slice(&text);
}

/// Stops the game where C calls `panic()`: a state that C itself gives up
/// on. The program then ends as C's does, saving what it can (see
/// `Game::fail()`), and `message` is C's text.
///
/// Only for C's own panics. What cannot happen in the port says so with
/// `.expect()` or `unreachable!()` and its reason; `just panic-check` keeps
/// the two apart.
/// C: end.c:panic()
#[track_caller]
pub(crate) fn game_panic(message: impl std::fmt::Display) -> ! {
    GAME_PANICKING.set(true);
    panic!("{message}")
}

thread_local! {
    /// Marks the panic unwinding now as C's own, for code that catches
    /// panics and must let these go on (`guard()` in `lua.rs`).
    static GAME_PANICKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the panic unwinding now came from [`game_panic()`] (or
/// [`resume_game_panic()`]), clearing the mark. Called with no panic in
/// flight, it clears a mark left by a game panic that was caught. Public for
/// the fuzz targets, which let C's own panics pass.
pub fn take_game_panic() -> bool {
    GAME_PANICKING.replace(false)
}

/// Goes on unwinding a [`game_panic()`] that was caught and held, still as
/// C's panic.
pub(crate) fn resume_game_panic(payload: Box<dyn std::any::Any + Send>) -> ! {
    GAME_PANICKING.set(true);
    std::panic::resume_unwind(payload)
}

fn plural_ending(n: i64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

impl Game {
    /// What the story of the hero's death calls monster `monster`, and whether
    /// that goes without an article.
    /// C: end.c:done_in_by()
    /// C: shknam.c:shkname_is_pname()
    fn killer_name(&mut self, monster: MonsterId) -> (String, bool) {
        let m = self.monsters.get(monster).clone();
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let real = if (LOW_PM.0..NUMMONS).contains(&m.shapeshifter_species.0) {
            self.catalog.monster_types[m.shapeshifter_species.index()]
        } else {
            t
        };
        let mimics = m.appearance_kind() == APPEARANCE_MONSTER;
        let imitates = real.index != t.index || mimics;
        let mut name = String::new();
        let mut unique = false;
        // "Killed by the high priest of Crom" is okay, "killed by the high
        // priest" alone isn't.
        if t.generation_flags.intersects(G_UNIQ)
            && (!imitates || mimics)
            && !(m.species == PM_HIGH_CLERIC && !m.is_priest)
        {
            if !t.type_is_proper_name() {
                name.push_str("the ");
            }
            unique = true;
        }
        let given = self.monsters.monster_given_name(monster).map(str::to_owned);
        // _the_ <invisible> <distorted> ghost of Dudley
        if m.species == PM_GHOST && given.is_some() {
            name.push_str("the ");
            unique = true;
        }
        if m.invisible {
            name.push_str("invisible ");
        }
        if self.hero.hallucination() && self.can_spot_monster(monster) {
            name.push_str("hallucinogen-distorted ");
        }
        if imitates {
            let real_name = species_name(&real, m.female);
            let vampire = m.is_vampire_shapeshifter();
            let shape_type = if mimics {
                self.catalog.monster_types[m.appearance as usize]
            } else {
                t
            };
            let mut shape = species_name(&shape_type, m.female);
            if !mimics && vampire && real_name.contains("vampire") && shape == "vampire bat" {
                // Use "vampire in bat form" in preference to redundant looking
                // "vampire in vampire bat form".
                shape = "bat";
            }
            let shape = if vampire || shape_type.type_is_proper_name() {
                shape.to_owned()
            } else if crate::object::names::formatting::the_unique_monster(&shape_type) {
                format!("the {shape}")
            } else {
                an(shape)
            };
            // Omit "called" to avoid excessive verbosity.
            name.push_str(&if vampire {
                format!("{real_name} in {shape} form")
            } else if mimics {
                format!("{real_name} disguised as {shape}")
            } else {
                format!("{real_name} imitating {shape}")
            });
        } else if m.species == PM_GHOST {
            name.push_str("ghost");
            if let Some(given) = given {
                name.push_str(&format!(" of {given}"));
            }
        } else if m.is_shopkeeper {
            let shopkeeper = self.shopkeeper_name(monster);
            let proper = self
                .monsters
                .shop_of(monster)
                .name
                .starts_with(['-', '+', '=']);
            let title = match (proper, m.female) {
                (true, _) => "",
                (_, true) => "Ms. ",
                _ => "Mr. ",
            };
            name.push_str(&format!("{title}{shopkeeper}, the shopkeeper"));
            unique = true;
        } else if m.is_priest || m.is_minion {
            // This suppresses "the" prefix plus "invisible", and it overrides
            // the effect of hallucination on priestname().
            name.push_str(&self.monster_exact_name(monster));
        } else {
            name.push_str(species_name(&t, m.female));
            if let Some(given) = given {
                let x = self.monsters.get(monster).extensions.as_ref();
                let remnant = x.is_some_and(|x| x.remnant.is_some());
                let called = if remnant { "of" } else { "called" };
                name.push_str(&format!(" {called} {given}"));
            }
        }
        (name, unique)
    }

    /// Monster `monster` has killed the hero.
    /// C: end.c:done_in_by()
    pub(crate) fn hero_killed_by_monster(&mut self, monster: MonsterId, how: Death) {
        self.you(if how == Death::Petrified {
            "turn to stone..."
        } else {
            "die..."
        });
        self.window.mark_synch(); // Flush buffered screen output.
        let m = self.monsters.get(monster).clone();
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let (name, unique) = self.killer_name(monster);
        // Might need to fix up multi_reason if the monster caused the reason:
        // "killed by a ghoul, while paralyzed".
        if let Some((id, reason)) = &self.context.loop_state.helpless_cause
            && *id == m.id
            && self.context.loop_state.multi_reason.as_ref() == Some(reason)
        {
            let what = reason.split(' ').next().unwrap_or_default().to_owned();
            self.context.loop_state.multi_reason = Some(what);
        }
        // What the hero may rise as.
        self.hero.rises_as = if t.symbol == S_WRAITH {
            PM_WRAITH.0
        } else if t.symbol == S_MUMMY
            && let Some(mummy) = self.hero_extras.race.mummy_species
        {
            mummy.0
        } else if self.makes_zombies(Creature::Monster(monster))
            && let Some(zombie) = self.hero_extras.race.zombie_species
        {
            zombie.0
        } else if t.symbol == S_VAMPIRE && self.hero_extras.race.species == PM_HUMAN {
            PM_VAMPIRE.0
        } else if m.species == PM_GHOUL {
            PM_GHOUL.0
        } else {
            self.hero.rises_as
        };
        // This could happen if a high-end vampire kills the hero when ordinary
        // vampires are genocided; ditto for wraiths.
        let rises_as = self.hero.rises_as;
        if rises_as >= LOW_PM.0
            && self.catalog.monster_vitals[rises_as as usize]
                .flags
                .intersects(G_GENOD)
        {
            self.hero.rises_as = NON_PM.0;
        }
        self.hero_dies(
            how,
            if unique {
                Killer::By(&name)
            } else {
                Killer::An(&name)
            },
        );
    }

    /// The hero dies of `killer`. Returns only if their life is saved.
    /// C: end.c:done()
    pub(crate) fn hero_dies(&mut self, how: Death, killer: Killer) {
        self.context.loop_state.riding_accident = matches!(
            killer,
            Killer::An("riding accident") | Killer::By("riding accident")
        );
        self.display.state.redraw_status = true; // Force full status update.
        self.update_status_lines();
        self.hero.deaths += 1;
        if self.hero.hit_points != 0
            || (self.hero.is_polymorphed() && self.hero.polymorph_hit_points != 0)
        {
            self.hero.hit_points = 0;
            self.hero.polymorph_hit_points = 0;
            self.display.state.update_status = true;
        }
        if self.hero.has_property(LIFESAVED) {
            self.print_message("But wait...");
            self.make_known(AMULET_OF_LIFE_SAVING);
            let glows = if self.hero.blind() {
                "feels warm"
            } else {
                "begins to glow"
            };
            self.your(&format!("medallion {glows}!"));
            if how == Death::Choked {
                self.you("vomit ...");
            }
            self.you_feel("much better!");
            self.print_message_the("medallion crumbles to dust!");
            if let Some(amulet) = self.hero_extras.worn.amulet {
                self.use_up(amulet);
            }
            self.adjust_attribute(A_CON, -1, 1);
            self.save_life(how);
            if how != Death::Genocided {
                let story = self.context.story_of_death(how, killer, false, BUFSZ - 1);
                let text = format!("averted death ({story})");
                self.live_log(crate::command::chronicle::LOG_LIFE_SAVING, &text);
                return;
            }
            self.print_message("Unfortunately you are still genocided...");
        }
        // Explore and wizard modes offer the player to keep playing.
        if (self.options.wizard_mode || self.flags.explore)
            && !self.ask_if(crate::flags::PARANOID_DIE, "Die?")
        {
            let how_not = if how == Death::Choked { "choke" } else { "die" };
            self.print_message(&format!("OK, so you don't {how_not}."));
            self.options.instance_flags.last_msg = PLNMSG_OK_DONT_DIE;
            self.save_life(how);
            return;
        }
        self.end_game(how, killer);
    }

    /// The game ends with the hero alive, unless it is too late for them to
    /// quit.
    /// C: end.c:done()
    pub(crate) fn end_game_alive(&mut self, how: Death) -> ! {
        if how == Death::Quit && self.program.state.output_stopped {
            self.display.state.update_status = false;
            self.display.state.redraw_status = false;
            self.display.state.update_status_time = false;
        } else {
            self.display.state.redraw_status = true; // Force full status update.
            self.update_status_lines();
        }
        let killer = match how {
            Death::Tricked => Killer::An("trickery"),
            Death::Quit => Killer::Plain("quit"),
            Death::Escaped => Killer::Plain("escaped"),
            Death::Ascended => Killer::Plain("ascended"),
            _ => unreachable!("callers pass only deaths without a killer, not {how:?}"),
        };
        self.end_game(how, killer)
    }

    /// The `#quit` command, which can also be a way out of the tutorial.
    /// C: end.c:done2()
    pub(crate) fn quit_command(&mut self) -> crate::command::CommandResult {
        let resumes_play = self.hero.level.dungeon == self.topology.special_dungeons.tutorial
            && self.ask_yes_or_no("Switch from the tutorial back to regular play?") == b'y';
        if resumes_play || !self.ask_if(PARANOID_QUIT, "Really quit without saving?") {
            let messages = self.interface.windows.message;
            self.clear_window(messages);
            self.cursor_on_hero();
            self.window.wait_synch();
            if self.context.multi_turn > 0 {
                self.set_multi_turn(0);
            }
            if self.context.multi_turn == 0 {
                self.hero.invulnerable = false;
                self.hero.fell_asleep_at = 0;
            }
            if resumes_play {
                self.read_player_config_for(crate::options::OptionId::MentionDecor);
                let text = Some("Resuming regular play.");
                let arrival = crate::action::stairs::UTOTYPE_ATSTAIRS;
                self.hero.schedule_level_change(
                    &mut self.context,
                    self.hero.came_from,
                    arrival,
                    text,
                    None,
                );
            }
            return crate::command::CommandResult::OK;
        }
        if self.options.wizard_mode {
            match self.ask_yes_no("Dump core?", "ynq", b'q', true) {
                b'y' => {
                    self.window.exit_windows(None);
                    std::process::abort();
                }
                b'q' => self.program.state.output_stopped = true,
                _ => {}
            }
        }
        self.end_game_alive(Death::Quit)
    }

    /// The hero lives on after dying.
    /// C: end.c:savelife()
    /// C: dothrow.c:endmultishot()
    fn save_life(&mut self, how: Death) {
        let healed = 50 + 10 * (i32::from(self.current_attribute(A_CON)) / 2);
        let least = self.hero.least_max_hit_points(10);
        if self.hero.max_hit_points < least {
            self.hero.set_own_max_hit_points(&mut self.display, least);
        }
        self.hero.hit_points = self.hero.max_hit_points.min(healed);
        if self.hero.is_polymorphed() {
            // Unchanging, or death which bypasses losing hit points.
            self.hero.polymorph_hit_points = self.hero.polymorph_max_hit_points.min(healed);
        }
        if self.hero.nutrition < 500 || how == Death::Choked {
            self.init_hero_hunger();
        }
        // Cure impending doom of sickness hero won't have time to fix.
        if self.hero.properties[SICK].intrinsic & crate::hero::attributes::TIMEOUT == 1 {
            self.make_sick(0, None, false, crate::action::eat::SICK_ALL);
        }
        self.context.loop_state.can_move_message =
            Some("You survived that attempt on your life.".to_owned());
        self.context.action.hero_moved = false;
        self.context.multi_turn = -1; // Can't move again during the current turn.
        let doing = if self.hero_extras.role.species == PM_TOURIST {
            "being toyed with by Fate"
        } else {
            "attempting to cheat Death"
        };
        self.context.loop_state.multi_reason = Some(doing.to_owned());
        if self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::HOLD_LAVA {
            self.free_hero_from_trap(false);
        }
        self.display.state.update_status = true;
        self.hero.rises_as = NON_PM.0;
        self.hero.properties[UNCHANGING].intrinsic = 0;
        self.cursor_on_hero();
        if !self.context.action.monster_moving {
            // As C's `endmultishot()`: the current shot is the last.
            let volley = &mut self.context.fight_state.volley;
            volley.count = volley.count.min(volley.index);
        }
        if let Some(monster) = self.hero.stuck_to {
            if self.hero.swallowed {
                // Might drop hero onto a trap that kills them all over again.
                self.expel_hero(monster, true);
            } else {
                if self.hero.is_polymorphed() && self.creature_type(Creature::Hero).sticks() {
                    let name = self.monster_name(monster);
                    self.you(&format!("release {name}."));
                } else {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} releases you."));
                }
                self.unstick_monster(monster);
            }
        }
    }

    /// The game is over.
    /// C: end.c:really_done()
    /// C: end.c:fixup_death()
    /// C macro: integer.h:nowrap_add()
    /// C: invent.c:free_pickinv_cache()
    fn end_game(&mut self, mut how: Death, mut killer: Killer) -> ! {
        /// C: ACH_BLND
        const ACHIEVEMENT_BLIND: i8 = 13;
        /// C: ACH_NUDE
        const ACHIEVEMENT_NUDIST: i8 = 14;
        self.program.state.game_over = true;
        self.program.state.something_worth_saving = false;
        self.display.vision.initialized = false; // Render it inoperative.
        self.place_objects_in_limbo();
        self.clock.play_time.total += self.clock.now - self.clock.play_time.counted_until;
        self.clock.play_time.counted_until = self.clock.now;
        // Only show blind and nudist if some tangible progress has been made;
        // always show ascension last.
        if self.hero.achievements[0] != 0 || !self.flags.beginner {
            if self.hero.roleplay.blind {
                self.record_achievement(ACHIEVEMENT_BLIND);
            }
            if self.hero.roleplay.nudist {
                self.record_achievement(ACHIEVEMENT_NUDIST);
            }
        }
        if how == Death::Ascended {
            self.record_achievement(ACHIEVEMENT_ASCENDED);
        }
        self.open_dump_log();
        // Sometimes you die on the first move. Life's not fair.
        if self.clock.moves <= 1 && how.hero_died() {
            let zorkmids = self.hero.currency(&mut self.rng, 200);
            self.print_message(&format!("Do not pass Go.  Do not collect 200 {zorkmids}."));
        }
        self.window.wait_synch(); // Flush screen output.
        // From here an interrupt stops the report, and a hangup ends it.
        self.program.state.ending = true;
        let leaves_bones = how < Death::Genocided && self.can_leave_bones();
        if leaves_bones {
            self.place_rolling_boulder();
        }
        if matches!(how, Death::Burned | Death::Dissolved) {
            self.hero.rises_as = crate::persistence::bones::LEAVES_NO_CORPSE; // Corpse burns up too.
        } else if how == Death::Petrified {
            self.hero.rises_as = crate::persistence::bones::LEAVES_STATUE;
        } else if how == Death::Slimed
            && !self.catalog.monster_vitals[PM_GREEN_SLIME.index()]
                .flags
                .intersects(G_GENOD)
        {
            self.hero.rises_as = PM_GREEN_SLIME.0;
        }
        if how == Death::Quit && self.hero.hit_points < 1 {
            how = Death::Died;
            self.hero.deaths += 1;
            killer = Killer::Plain("quit while already on Charon's boat");
        }
        if how == Death::Starved
            && self.context.loop_state.multi_reason.as_deref() == Some("fainted from lack of food")
        {
            self.context.loop_state.multi_reason = Some("fainted".to_owned());
        } else if how == Death::Petrified
            && self.context.loop_state.multi_reason.as_deref() == Some("getting stoned")
        {
            // It prevented any last-second recovery, but it was not the cause.
            self.context.loop_state.multi_reason = None;
            self.context.multi_turn = 0;
        }
        // These affect score and/or bones.
        let taken = self.settle_debts_at_death(how == Death::Escaped, how == Death::Quit);
        self.pay_vault_guard();
        self.dismiss_foreign_priests();
        self.delete_level_files();
        let messages = self.interface.windows.message;
        self.window.display_window(messages, false);
        // This is needed for both inventory disclosure and the dump log, so it
        // is done whether or not the player wants to see.
        let mut has_cat = false;
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            let kind = self.objects.get(object).kind;
            self.discover_object(kind, true, true, false);
            self.objects.mark_as_identified(object);
            if self.objects.is_schroedingers_box(object) {
                if has_cat {
                    self.objects.get_mut(object).special = 0; // The cat is dead.
                } else {
                    // A living cat stays in its box.
                    self.observe_quantum_cat(object, false);
                    has_cat = self.objects.is_schroedingers_box(object);
                }
            }
        }
        self.disclose_ending(how, killer, taken);
        let story = self.context.story_of_death(how, killer, true, BUFSZ - 1);
        self.live_log(crate::command::chronicle::LOG_DUMP, &story);
        self.dump_everything(how, &story);
        let alive = matches!(how, Death::Escaped | Death::Ascended);
        if alive {
            self.gather_followers(true); // Pets count for the score.
        }
        if leaves_bones && taken {
            self.finish_settling_debts();
        }
        // Grave creation should be after disclosure so it doesn't have this
        // grave in the current level's features for #overview.
        let corpse = if leaves_bones {
            self.bury_hero(&story)
        } else {
            None
        };

        // Calculate score.
        let deepest = i64::from(self.topology.deepest_level_reached(false));
        let gold = self.hero_extras.money_count(&self.objects)
            + self.hero_extras.hidden_gold(&self.objects, true);
        let mut gain = (gold - self.hero.starting_gold).max(0);
        if how.hero_died() {
            gain -= gain / 10;
        }
        gain += 50 * (deepest - 1);
        if deepest > 20 {
            gain += 1000 * if deepest > 30 { 10 } else { deepest - 20 };
        }
        self.hero.add_to_score(gain);
        let [current, original] = self.hero.base_alignments;
        if how == Death::Ascended && self.hero.alignment.kind == original {
            // Less for those who converted and wear a helm of opposite
            // alignment.
            let score = self.hero.score_experience;
            self.hero.add_to_score(if current == original {
                score
            } else {
                score / 2
            });
        }

        let rises_as = self.hero.rises_as;
        if (LOW_PM.0..NUMMONS).contains(&rises_as) && !self.program.state.output_stopped {
            // Give this feedback even if bones aren't going to be created.
            let t = self.catalog.monster_types[rises_as as usize];
            let what = an(species_name(&t, self.hero.own_form_is_female(&self.flags)));
            let how = if rises_as == PM_GREEN_SLIME.0 {
                "revenant persists"
            } else {
                "body rises from the dead"
            };
            self.your(&format!("{how} as {what}..."));
            self.window.display_window(messages, false);
        }

        if leaves_bones
            && (!self.options.wizard_mode
                || self.ask_if(crate::flags::PARANOID_BONES, "Save bones?"))
        {
            self.leave_bones(how, killer, corpse);
        }
        // Clean up unneeded windows.
        self.window.wait_synch();
        let windows = self.interface.windows;
        for cached in [
            self.interface.cached_pick_inventory_window,
            windows.inventory,
        ] {
            if cached != WindowId::ERROR {
                self.destroy_window(cached);
            }
        }
        self.window.display_window(messages, true);
        self.destroy_window(windows.map);
        if windows.status != WindowId::ERROR {
            self.destroy_window(windows.status);
        }
        self.destroy_window(windows.message);
        self.interface.windows.map = WindowId::ERROR;
        self.interface.windows.status = WindowId::ERROR;
        self.interface.windows.message = WindowId::ERROR;
        let stopped = self.program.state.output_stopped;
        let end = if !stopped || self.flags.tombstone {
            Some(self.window.create_window(WindowKind::Text))
        } else {
            None
        };
        if let Some(end) = end
            && how < Death::Genocided
            && self.flags.tombstone
        {
            self.show_tombstone(end, how, killer, gold);
        }
        if how.hero_died() {
            self.with_dump_log(|g| g.show_tombstone(WindowId::ERROR, how, killer, gold));
        }
        let mut name = killer.name().to_owned();
        if self.hero.special_items.amulet {
            name.push_str(" (with the Amulet)");
        } else if how == Death::Escaped {
            if self.topology.is_named(self.hero.level, "astral") {
                // Offered the Amulet to the wrong god.
                name.push_str(" (in celestial disgrace)");
            } else if self
                .hero_extras
                .carrying(&self.objects, FAKE_AMULET_OF_YENDOR)
                .is_some()
            {
                name.push_str(" (with a fake Amulet)");
            }
        }
        let killer = killer.with_name(&name);
        self.show_epitaph(end, how, gold, has_cat);
        if let Some(end) = end {
            if !stopped {
                self.window.display_window(end, true);
            }
            self.destroy_window(end);
        }
        self.interface.close_dump_log();
        self.window.exit_windows(None);
        self.record_score(how, killer, stopped);
        if stopped {
            self.window.raw_print("");
            self.window.raw_print("");
        }
        self.free_dead_monsters();
        self.leave_program();
    }

    /// The program ends, once the game is over or saved. C exits the process;
    /// here the end hook does (ADR 0011).
    /// C: end.c:nh_terminate()
    pub(crate) fn leave_program(&mut self) -> ! {
        self.program.state.in_move_loop = false;
        self.core_call(crate::lua::core_state::NHCORE_GAME_EXIT);
        self.core_script.close();
        self.end_program();
    }

    /// As `end_program()`, with exit status `status`.
    pub(crate) fn end_program_with(&mut self, status: i32) -> ! {
        self.program.exit_status = status;
        self.end_program();
    }

    /// Hands over to the end hook, which ends the process.
    pub(crate) fn end_program(&mut self) -> ! {
        if let Some(hook) = self.interface.end_hook.take() {
            hook(self);
        }
        unreachable!("the game is over: the end hook ends the process (ADR 0011)");
    }

    /// A file of the game is not what it should be. Returns only in wizard
    /// mode.
    /// C: end.c:done(), with TRICKED
    pub(crate) fn end_by_trickery(&mut self, why: &str) {
        if !why.is_empty() {
            self.log_trouble("trickery", why);
        }
        if self.options.wizard_mode {
            self.you("are a very tricky wizard, it seems.");
            return;
        }
        self.end_game_alive(Death::Tricked);
    }

    /// Things in flight or being used up when the hero dies are settled.
    /// C: end.c:done_object_cleanup()
    pub(crate) fn place_objects_in_limbo(&mut self) {
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            if self.objects.get(object).in_use {
                self.use_up(object);
            }
        }
        let hero = self.hero.position;
        let (mut x, mut y) = (hero.x + self.hero.dx as i16, hero.y + self.hero.dy as i16);
        if !crate::dungeon::level::is_on_map(x, y) || !self.level.accessible(x, y) {
            (x, y) = (hero.x, hero.y);
        }
        let missiles = [
            self.context.loop_state.thrown_object.take(),
            self.context.loop_state.kicked_object.take(),
        ];
        for object in missiles.into_iter().flatten() {
            if self.objects.contains(object)
                && self.objects.get(object).location == crate::object::OBJ_FREE
            {
                self.place_object(object, x, y);
                self.stack_object(object);
            }
        }
        if self.hero_extras.chain_is_free(&self.objects) {
            self.place_ball_and_chain_for(None);
        }
        // Disclosure uses an ordinary window.
        if std::mem::take(&mut self.options.instance_flags.perm_invent) {
            self.close_permanent_inventory();
        }
    }

    /// Takes the permanent inventory window away.
    /// C: invent.c:perm_invent_toggled()
    fn close_permanent_inventory(&mut self) {
        let window = std::mem::replace(&mut self.interface.windows.inventory, WindowId::ERROR);
        if window != WindowId::ERROR {
            self.destroy_window(window);
        }
    }

    /// Whether the hero's level may be kept as bones.
    /// C: bones.c:can_make_bones()
    fn can_leave_bones(&mut self) -> bool {
        let here = self.hero.level;
        let outside = here.dungeon == 0 && here.level <= 0;
        if !self.flags.bones
            || outside
            || self.topology.no_bones_on_level(here)
            || self.hero.swallowed
        {
            return false;
        }
        // No bones on non-branches with portals.
        if self.topology.is_branch_level(here).is_none()
            && self
                .level
                .traps
                .iter()
                .any(|t| i32::from(t.kind) == MAGIC_PORTAL)
        {
            return false;
        }
        // Fewer ghosts on low levels.
        let depth = self.topology.depth(here);
        depth > 0
            && (self.rng.below(1 + (depth >> 2)) != 0 || self.options.wizard_mode)
            && !self.flags.explore
    }

    /// What the player wants to see of the game that ended, until they want no
    /// more output.
    /// C: end.c:disclose()
    /// C: end.c:should_query_disclose_option()
    fn disclose_ending(&mut self, how: Death, killer: Killer, taken: bool) {
        if !self.program.state.output_stopped {
            self.program.state.output_stopped = self.show_disclosures(how, killer, taken);
        }
    }

    /// Asks for each thing to show; true if the player wants no more output.
    /// C: end.c:disclose()
    fn show_disclosures(&mut self, how: Death, killer: Killer, taken: bool) -> bool {
        use crate::command::enlightenment::LookedAt;
        let when = if how.hero_died() {
            LookedAt::Dead
        } else {
            LookedAt::Alive
        };
        let (ask, default) = self.flags.disclosure('i');
        if self.hero_extras.inventory.is_some() {
            let query = if taken && how == Death::Quit {
                "Do you want to see what you had when you quit?"
            } else if taken {
                "Do you want to see what you had when you died?"
            } else {
                "Do you want your possessions identified?"
            };
            match self.ask_to_disclose(ask, query, default) {
                b'y' => {
                    self.options.instance_flags.force_invmenu = false;
                    self.display_inventory(&[], true);
                    let carried = self.objects.object_chain(self.hero_extras.inventory);
                    self.show_contents(&carried, true);
                }
                b'q' => return true,
                _ => {}
            }
        }
        let (ask, default) = self.flags.disclosure('a');
        match self.ask_to_disclose(ask, "Do you want to see your attributes?", default) {
            b'y' => self.show_enlightenment(true, true, when),
            b'q' => return true,
            _ => {}
        }
        let (ask, default) = self.flags.disclosure('v');
        if self.list_vanquished(default, ask) {
            return true;
        }
        let (ask, default) = self.flags.disclosure('g');
        if self.list_wiped_out(default, ask) {
            return true;
        }
        let achieved = self.hero.achievements.iter().any(|&a| a != 0);
        let query = if achieved {
            "Do you want to see your conduct and achievements?"
        } else {
            "Do you want to see your conduct?"
        };
        let (ask, default) = self.flags.disclosure('c');
        match self.ask_to_disclose(ask, query, default) {
            b'y' => self.show_conduct(when),
            b'q' => return true,
            _ => {}
        }
        let (ask, default) = self.flags.disclosure('o');
        match self.ask_to_disclose(ask, "Do you want to see the dungeon overview?", default) {
            b'y' => {
                let story = self.context.story_of_death(how, killer, true, BUFSZ - 1);
                self.show_overview(Some((how, &story)));
                false
            }
            answer => answer == b'q',
        }
    }

    /// Asks `query` if `ask`, else answers `default` at once.
    fn ask_to_disclose(&mut self, ask: bool, query: &str, default: u8) -> u8 {
        if ask {
            self.ask_yes_no(query, "ynq", default, true)
        } else {
            default
        }
    }

    /// Draws the tombstone in window `window`.
    /// C: rip.c:genl_outrip()
    fn show_tombstone(&mut self, window: WindowId, how: Death, killer: Killer, gold: i64) {
        let story = self.context.story_of_death(how, killer, false, BUFSZ - 1);
        let now = LocalTime::from_epoch(self.clock.now);
        let dumping = self.options.instance_flags.in_dumplog;
        let mut stone: Vec<Vec<char>> = TOMBSTONE
            .iter()
            .map(|line| line.chars().collect())
            .collect();
        let name: String = self
            .hero_extras
            .player_name
            .chars()
            .take(STONE_WIDTH)
            .collect();
        engrave_stone(&mut stone, NAME_LINE, &name);
        let gold = gold.clamp(0, 999_999_999);
        engrave_stone(&mut stone, GOLD_LINE, &format!("{gold} Au"));
        for (i, line) in story_lines(&story).iter().enumerate() {
            engrave_stone(&mut stone, DEATH_LINE + i, line);
        }
        let year = nethack_data::support::calendar::yyyymmdd(&now) / 10_000 % 10_000;
        engrave_stone(&mut stone, YEAR_LINE, &format!("{year:4}"));
        let heading = if dumping { "Game over:" } else { "" };
        self.window.put_string(window, TextAttribute::NONE, heading);
        for line in stone {
            let line: String = line.into_iter().collect();
            self.window.put_string(window, TextAttribute::NONE, &line);
        }
        self.window.put_string(window, TextAttribute::NONE, "");
        if !dumping {
            self.window.put_string(window, TextAttribute::NONE, "");
        }
    }

    /// Writes `line` in the dumplog and, unless the player wants no more
    /// output, in window `window`.
    /// C: windows.c:dump_forward_putstr()
    fn write_ending(&mut self, window: Option<WindowId>, line: &str) {
        self.interface.write_to_dump_log(line);
        if let Some(window) = window.filter(|_| !self.program.state.output_stopped) {
            self.window.put_string(window, TextAttribute::NONE, line);
        }
    }

    /// Writes how the game went in window `window`.
    /// C: end.c:really_done()
    /// C: role.c:Goodbye()
    fn show_epitaph(&mut self, window: Option<WindowId>, how: Death, gold: i64, has_cat: bool) {
        let goodbye = match self.hero_extras.role.species {
            PM_KNIGHT => "Fare thee well",
            PM_SAMURAI => "Sayonara",
            PM_TOURIST => "Aloha",
            PM_VALKYRIE => "Farvel",
            _ => "Goodbye",
        };
        let name = &self.hero_extras.role.name;
        let title = match (how == Death::Ascended, self.flags.female) {
            (true, true) => "Demigoddess",
            (true, false) => "Demigod",
            (false, female) => name
                .female
                .filter(|_| female)
                .or(name.male)
                .unwrap_or_default(),
        };
        let line = format!("{goodbye} {} the {title}...", self.hero_extras.player_name);
        self.write_ending(window, &line);
        self.write_ending(window, "");
        let verb = how.verb();
        if matches!(how, Death::Escaped | Death::Ascended) {
            self.show_escape(window, how, has_cat);
        } else {
            let here = self.hero.level;
            let end = if here.dungeon == 0 && here.level <= 0 {
                // Level teleported out of the dungeon.
                let what = if here.level < 0 { "passed away" } else { verb };
                format!("You {what} beyond the confines of the dungeon")
            } else {
                let place = if self.topology.is_named(here, "astral") {
                    "The Astral Plane".to_owned()
                } else {
                    self.topology.dungeon(here).definition.name.clone()
                };
                let one_level = self.topology.is_named(here, "knox");
                let depth = if self.topology.in_endgame(here) || one_level {
                    String::new()
                } else if self.topology.in_quest(here) {
                    format!(" on dungeon level {}", here.level)
                } else {
                    format!(" on dungeon level {}", self.topology.depth(here))
                };
                format!("You {verb} in {place}{depth}")
            };
            let score = self.hero.score_experience;
            let line = format!("{end} with {score} point{},", plural_ending(score));
            self.write_ending(window, &line);
        }
        let (moves, level, most) = (
            self.clock.moves,
            self.hero.experience_level,
            self.hero.max_hit_points,
        );
        let lines = [
            format!(
                "and {gold} piece{} of gold, after {moves} move{}.",
                plural_ending(gold),
                plural_ending(moves)
            ),
            format!(
                "You were level {level} with a maximum of {most} hit point{} when you {verb}.",
                plural_ending(i64::from(most))
            ),
            String::new(),
        ];
        for line in lines {
            self.write_ending(window, &line);
        }
    }

    /// Tells who left the dungeon with the hero, and lists the valuables they
    /// took, which all add to the score.
    /// C: end.c:really_done()
    /// C: end.c:sort_valuables()
    fn show_escape(&mut self, window: Option<WindowId>, how: Death, has_cat: bool) {
        let mut valuables = Valuables::default();
        self.objects
            .count_valuables(self.hero_extras.inventory, &mut valuables);
        for &(kind, count) in valuables.gems.iter().chain(&valuables.amulets) {
            let cost = i64::from(self.catalog.object_types.types[kind.index()].cost);
            self.hero.add_to_score(count * cost);
        }
        let artifacts = self.objects.carried_artifacts(self.hero_extras.inventory);
        for &artifact in &artifacts {
            let value = self.objects.artifact_value(&self.catalog, artifact);
            self.hero.add_to_score(value * 5 / 2);
        }

        // Pets that came along are at (0, 0), and must be seen to be named.
        let seen = self.display.vision.could_see_bits_at(0, 0) | crate::display::vision::IN_SIGHT;
        self.display.vision.set_could_see_bits_at(0, 0, seen);
        let pets = self
            .monsters
            .monster_chain(self.off_level_lists.following_pets);
        let mut who = "You".to_owned();
        for &pet in &pets {
            let name = self.monster_name(pet);
            who.push_str(&format!(" and {name}"));
            let m = self.monsters.get(pet);
            if m.tameness != 0 {
                self.hero.add_to_score(m.hit_points.into());
            }
        }
        if has_cat {
            let cat = self.catalog.monster_types[PM_HOUSECAT.index()];
            let level = self.adjusted_level(&cat);
            let hit_points = self.rng.dice(level, 8);
            self.hero.add_to_score(hit_points.into());
            who.push_str(" and Schroedinger's cat");
        }
        if pets.is_empty() && !has_cat {
            who.push(' ');
        } else {
            self.write_ending(window, &who);
            who.clear();
        }
        let fate = if how == Death::Ascended {
            "went to your reward"
        } else {
            "escaped from the dungeon"
        };
        let score = self.hero.score_experience;
        let line = format!("{who}{fate} with {score} point{},", plural_ending(score));
        self.write_ending(window, &line);
        let window = window.filter(|_| !self.program.state.output_stopped);
        if let Some(window) = window {
            self.list_artifacts(window, &artifacts);
        }
        self.with_dump_log(|game| game.list_artifacts(WindowId::ERROR, &artifacts));
        if window.is_none() {
            return;
        }

        // The most first.
        valuables.gems.sort_by_key(|&(_, count)| -count);
        valuables.amulets.sort_by_key(|&(_, count)| -count);
        for (kind, count) in valuables.gems.into_iter().chain(valuables.amulets) {
            let t = self.catalog.object_types.types[kind.index()];
            let line = if t.class != GEM_CLASS || kind <= LAST_REAL_GEM {
                let object = self.make_object(kind, false, false);
                self.discover_object(kind, true, true, false);
                let o = self.objects.get_mut(object);
                o.description_known = true;
                o.known = true; // For fake amulets.
                if let Some(x) = o.extensions.as_mut() {
                    x.name = None;
                }
                o.quantity = count;
                let value = count * i64::from(t.cost);
                let (name, zorkmids) = self.in_call_order(
                    |g| g.object_name(object),
                    |g| g.hero.currency(&mut g.rng, 2),
                );
                self.free_object_tree(object);
                format!("{count:8} {name} (worth {value} {zorkmids}),")
            } else {
                let ending = plural_ending(count);
                format!("{count:8} worthless piece{ending} of colored glass,")
            };
            self.write_ending(window, &line);
        }
    }

    /// Lists `artifacts`, with what they are worth, in window `window`.
    /// C: end.c:artifact_score()
    fn list_artifacts(&mut self, window: WindowId, artifacts: &[ObjectId]) {
        for &artifact in artifacts {
            let value = self.objects.artifact_value(&self.catalog, artifact);
            let kind = self.objects.get(artifact).kind;
            self.discover_object(kind, true, true, false);
            self.objects.mark_as_identified(artifact);
            let the = if self.the_unique_object(artifact) {
                "The "
            } else {
                ""
            };
            let number = self.objects.get(artifact).artifact;
            let name = if number != 0 {
                crate::object::artifact::artifact_name(
                    &nethack_data::tables::ARTIFACTS,
                    number.into(),
                )
            } else {
                self.catalog.object_types.types[kind.index()]
                    .name
                    .unwrap_or_default()
            };
            let zorkmids = self.hero.currency(&mut self.rng, value);
            let points = value * 5 / 2;
            let line = format!("{the}{name} (worth {value} {zorkmids} and {points} points)");
            self.window.put_string(window, TextAttribute::NONE, &line);
        }
    }
}

impl Hero {
    /// C macro: integer.h:nowrap_add()
    fn add_to_score(&mut self, points: i64) {
        self.score_experience = self.score_experience.saturating_add(points);
    }
}

impl ObjectStore {
    /// Counts amulets and gems among `first` and what follows it.
    /// C: end.c:get_valuables()
    fn count_valuables(&self, first: Option<ObjectId>, valuables: &mut Valuables) {
        for object in self.object_chain(first) {
            let o = self.get(object);
            let (list, kind) = if o.contents.is_some() {
                self.count_valuables(o.contents, valuables);
                continue;
            } else if o.artifact != 0 {
                continue;
            } else if o.class == AMULET_CLASS {
                (&mut valuables.amulets, o.kind)
            } else if o.class == GEM_CLASS && o.kind <= LAST_GLASS_GEM {
                // All glass counts as one kind.
                (
                    &mut valuables.gems,
                    o.kind.min(ObjectTypeId(LAST_REAL_GEM.0 + 1)),
                )
            } else {
                continue;
            };
            match list.binary_search_by_key(&kind, |&(kind, _)| kind) {
                Ok(at) => list[at].1 += o.quantity,
                Err(at) => list.insert(at, (kind, o.quantity)),
            }
        }
    }

    /// The artifacts, and tools of the invocation, among `first`, what follows
    /// it and what they hold.
    /// C: end.c:artifact_score()
    fn carried_artifacts(&self, first: Option<ObjectId>) -> Vec<ObjectId> {
        let mut found = Vec::new();
        for object in self.object_chain(first) {
            let o = self.get(object);
            if o.artifact != 0
                || matches!(
                    o.kind,
                    BELL_OF_OPENING | SPE_BOOK_OF_THE_DEAD | CANDELABRUM_OF_INVOCATION
                )
            {
                found.push(object);
            }
            found.extend(self.carried_artifacts(o.contents));
        }
        found
    }
}

impl Context {
    /// The story of how the hero died of `killer`, in up to `room` characters;
    /// with `helpless`, also what they could not help doing then, if it fits.
    /// C: topten.c:formatkiller()
    pub(crate) fn story_of_death(
        &self,
        how: Death,
        killer: Killer,
        helpless: bool,
        room: usize,
    ) -> String {
        let mut story: String = killer_story(how, killer).chars().take(room).collect();
        if helpless && self.multi_turn < 0 {
            let left = room - story.chars().count();
            let reason = self.loop_state.multi_reason.as_ref();
            let full = reason.map(|reason| format!(", while {reason}"));
            let full = full.filter(|text| text.len() < left);
            let brief = || Some(", while helpless".to_owned());
            if let Some(text) = full.or_else(brief).filter(|text| text.len() < left) {
                story.push_str(&text);
            }
        }
        story
    }

    /// Remembers that delayed death `prop` would be from `killer`.
    /// C: end.c:delayed_killer()
    pub(crate) fn delayed_killer(&mut self, prop: u8, killer: Killer) {
        self.free_killer(prop);
        self.loop_state.delayed_killers.push(DelayedKiller {
            property: prop,
            proper: matches!(killer, Killer::By(_)),
            name: killer.name().to_owned(),
        });
    }
}

/// Amulets and gems that the hero carries out of the dungeon: how many of each
/// type.
/// C: struct val_list
#[derive(Default)]
struct Valuables {
    gems: Vec<(ObjectTypeId, i64)>,
    amulets: Vec<(ObjectTypeId, i64)>,
}

/// The story of how the hero died of `killer`.
/// C: topten.c:formatkiller(), without the helplessness
fn killer_story(how: Death, killer: Killer) -> String {
    let story = match killer {
        Killer::An(name) => format!("{}{}", how.prefix(), an(name)),
        Killer::By(name) => format!("{}{name}", how.prefix()),
        Killer::Plain(name) => name.to_owned(),
    };
    // So that names can't confuse the fields of the score files.
    story
        .chars()
        .map(|c| match c {
            ',' => ';',
            '=' => '_',
            '\t' => ' ',
            c => c,
        })
        .collect()
}

impl DungeonTopology {
    /// C: bones.c:no_bones_level()
    pub fn no_bones_on_level(&self, level: crate::dungeon::LevelAddress) -> bool {
        let dungeon = self.dungeon(level);
        self.is_special(level)
            .is_some_and(|special| special.definition.bone_id.is_none())
            || dungeon.definition.bone_id.is_none()
            // No bones on the last or multiway branch levels in any dungeon
            // (level 1 isn't multiway).
            || self.is_bottom_level(level)
            || (self.is_branch_level(level).is_some() && level.level > 1)
            // No bones in the invocation level.
            || (self.in_hell(level) && level.level == dungeon.level_count - 1)
    }
}

impl Flags {
    /// Whether to ask before showing what `category` stands for, and the
    /// answer, or what it is by default; option `disclose` says.
    /// C: end.c:should_query_disclose_option()
    fn disclosure(&self, category: char) -> (bool, u8) {
        let at = crate::options::DISCLOSURES
            .iter()
            .position(|&known| char::from(known) == category)
            .expect("callers pass one of DISCLOSURES");
        match self.end_disclose[at] as u8 {
            b'+' => (false, b'y'),
            b'#' => (false, b'a'),
            b'-' => (false, b'n'),
            b'y' => (true, b'y'),
            b'?' => (true, b'a'),
            _ => (true, b'n'),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_story_is_split_at_spaces_to_fit_the_stone() {
        // From a C trace of a game ended by a sewer rat.
        let story = killer_story(Death::Died, Killer::An("sewer rat"));
        assert_eq!(story, "killed by a sewer rat");
        assert_eq!(story_lines(&story), ["killed by a", "sewer rat", "", ""]);
    }

    #[test]
    fn a_word_longer_than_the_stone_is_cut() {
        let lines = story_lines("abcdefghijklmnopqrstuvwxyz");
        assert_eq!(lines, ["abcdefghijklmnop", "qrstuvwxyz", "", ""]);
    }

    #[test]
    fn the_name_is_centered_as_in_c() {
        let mut stone: Vec<Vec<char>> = TOMBSTONE
            .iter()
            .map(|line| line.chars().collect())
            .collect();
        engrave_stone(&mut stone, NAME_LINE, "Oracle");
        engrave_stone(&mut stone, GOLD_LINE, "0 Au");
        let line = |i: usize| stone[i].iter().collect::<String>();
        assert_eq!(line(NAME_LINE), "                  |      Oracle      |");
        assert_eq!(line(GOLD_LINE), "                  |       0 Au       |");
    }
}
