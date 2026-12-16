//! The end of the game: what killed the hero, the questions asked then, the
//! score and the tombstone.
//!
//! C: end.c
//! C: rip.c
//! C: topten.c

use crate::calendar::LocalTime;
use crate::game::{Game, MonsterId};
use crate::monster_creation::APPEARANCE_MONSTER;
use crate::monster_names::species_name;
use crate::monster_traits::Creature;
use crate::object_names::an;
use crate::tables::ids::*;
use crate::window::{TextAttribute, WindowId, WindowKind};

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
pub struct DelayedKiller {
    /// C: id
    pub property: u8,
    /// It is told without an article.
    pub proper: bool,
    pub name: String,
}

impl DelayedKiller {
    pub fn as_killer(&self) -> Killer<'_> {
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
    /// What it is, without how it is told.
    pub fn name(self) -> &'a str {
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

/// The player declined to die in explore or wizard mode.
/// C: PLNMSG_OK_DONT_DIE
pub(crate) const PLNMSG_OK_DONT_DIE: i32 = 7;

/// How the hero died; C has more ways (`enum game_end_types`), which come with
/// the code that causes them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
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
        }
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
        let t = self.monster_type_of(monster);
        let real = if (LOW_PM..NUMMONS).contains(&m.shapeshifter_species) {
            self.monster_types[m.shapeshifter_species as usize]
        } else {
            t
        };
        let mimics = m.appearance_kind() == APPEARANCE_MONSTER;
        let imitates = real.index != t.index || mimics;
        let mut name = String::new();
        let mut unique = false;
        // "Killed by the high priest of Crom" is okay, "killed by the high
        // priest" alone isn't.
        if t.generation_flags & G_UNIQ != 0
            && (!imitates || mimics)
            && !(m.species == PM_HIGH_CLERIC && !m.is_priest)
        {
            if !t.type_is_proper_name() {
                name.push_str("the ");
            }
            unique = true;
        }
        let given = self.monster_given_name(monster).map(str::to_owned);
        // _the_ <invisible> <distorted> ghost of Dudley
        if m.species == PM_GHOST && given.is_some() {
            name.push_str("the ");
            unique = true;
        }
        if m.invisible {
            name.push_str("invisible ");
        }
        if self.hallucination() && self.can_spot_monster(monster) {
            name.push_str("hallucinogen-distorted ");
        }
        if imitates {
            let real_name = species_name(&real, m.female);
            let vampire = m.is_vampire_shapeshifter();
            let shape_type = if mimics {
                self.monster_types[m.appearance as usize]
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
            } else if crate::object_names::the_unique_monster(&shape_type) {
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
            let proper = self.shop_of(monster).name.starts_with(['-', '+', '=']);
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
                name.push_str(&format!(" called {given}"));
            }
        }
        (name, unique)
    }

    /// Monster `monster` has killed the hero.
    /// C: end.c:done_in_by()
    pub fn hero_killed_by_monster(&mut self, monster: MonsterId, how: Death) {
        self.you(if how == Death::Petrified {
            "turn to stone..."
        } else {
            "die..."
        });
        self.window.mark_synch(); // Flush buffered screen output.
        let m = self.monsters.get(monster).clone();
        let t = self.monster_type_of(monster);
        let (name, unique) = self.killer_name(monster);
        // Might need to fix up multi_reason if the monster caused the reason:
        // "killed by a ghoul, while paralyzed".
        if let Some((id, reason)) = &self.loop_state.helpless_cause
            && *id == m.id
            && self.loop_state.multi_reason.as_ref() == Some(reason)
        {
            let what = reason.split(' ').next().unwrap_or_default().to_owned();
            self.loop_state.multi_reason = Some(what);
        }
        // What the hero may rise as.
        self.hero.rises_as = if t.symbol == S_WRAITH {
            PM_WRAITH
        } else if t.symbol == S_MUMMY && self.race.mummy_species != NON_PM {
            self.race.mummy_species
        } else if self.makes_zombies(Creature::Monster(monster))
            && self.race.zombie_species != NON_PM
        {
            self.race.zombie_species
        } else if t.symbol == S_VAMPIRE && self.race.species == PM_HUMAN {
            PM_VAMPIRE
        } else if m.species == PM_GHOUL {
            PM_GHOUL
        } else {
            self.hero.rises_as
        };
        // This could happen if a high-end vampire kills the hero when ordinary
        // vampires are genocided; ditto for wraiths.
        let rises_as = self.hero.rises_as;
        if rises_as >= LOW_PM
            && u16::from(self.monster_vitals[rises_as as usize].flags) & G_GENOD != 0
        {
            self.hero.rises_as = NON_PM;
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
    pub fn hero_dies(&mut self, how: Death, killer: Killer) {
        self.loop_state.riding_accident = matches!(
            killer,
            Killer::An("riding accident") | Killer::By("riding accident")
        );
        self.display_state.redraw_status = true; // Force full status update.
        self.update_status_lines();
        self.hero.deaths += 1;
        if self.hero.hit_points != 0
            || (self.hero_polymorphed() && self.hero.polymorph_hit_points != 0)
        {
            self.hero.hit_points = 0;
            self.hero.polymorph_hit_points = 0;
            self.display_state.update_status = true;
        }
        if self.has_property(LIFESAVED) {
            self.print_message("But wait...");
            self.make_known(AMULET_OF_LIFE_SAVING);
            let glows = if self.blind() {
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
            if let Some(amulet) = self.worn.amulet {
                self.use_up(amulet);
            }
            self.adjust_attribute(A_CON, -1, 1);
            self.save_life(how);
            if how != Death::Genocided {
                let story = killer_story(how, killer);
                let text = format!("averted death ({story})");
                self.live_log(crate::chronicle::LOG_LIFE_SAVING, &text);
                return;
            }
            self.print_message("Unfortunately you are still genocided...");
        }
        // Explore and wizard modes offer the player to keep playing.
        if (self.wizard_mode || self.flags.explore) && !self.paranoid_query("Die?") {
            let how_not = if how == Death::Choked { "choke" } else { "die" };
            self.print_message(&format!("OK, so you don't {how_not}."));
            self.instance_flags.last_msg = PLNMSG_OK_DONT_DIE;
            self.save_life(how);
            return;
        }
        self.end_game(how, killer);
    }

    /// The hero lives on after dying.
    /// C: end.c:savelife()
    /// C: dothrow.c:endmultishot()
    fn save_life(&mut self, how: Death) {
        let healed = 50 + 10 * (i32::from(self.current_attribute(A_CON)) / 2);
        let least = self.least_max_hit_points(10);
        if self.hero.max_hit_points < least {
            self.set_own_max_hit_points(least);
        }
        self.hero.hit_points = self.hero.max_hit_points.min(healed);
        if self.hero_polymorphed() {
            // Unchanging, or death which bypasses losing hit points.
            self.hero.polymorph_hit_points = self.hero.polymorph_max_hit_points.min(healed);
        }
        if self.hero.nutrition < 500 || how == Death::Choked {
            self.init_hero_hunger();
        }
        // Cure impending doom of sickness hero won't have time to fix.
        if self.hero.properties[SICK].intrinsic & crate::attributes::TIMEOUT == 1 {
            self.make_sick(0, None, false, crate::eat::SICK_ALL);
        }
        self.loop_state.can_move_message =
            Some("You survived that attempt on your life.".to_owned());
        self.action_context.hero_moved = false;
        self.multi_turn = -1; // Can't move again during the current turn.
        let doing = if self.role.species == PM_TOURIST {
            "being toyed with by Fate"
        } else {
            "attempting to cheat Death"
        };
        self.loop_state.multi_reason = Some(doing.to_owned());
        if self.hero.trap_turns != 0 && self.hero.trap_type == crate::trap::TT_LAVA {
            self.free_hero_from_trap(false);
        }
        self.display_state.update_status = true;
        self.hero.rises_as = NON_PM;
        self.hero.properties[UNCHANGING].intrinsic = 0;
        self.cursor_on_hero();
        if !self.action_context.monster_moving {
            // As C's `endmultishot()`: the current shot is the last.
            let volley = &mut self.fight_state.volley;
            volley.count = volley.count.min(volley.index);
        }
        if let Some(monster) = self.hero.stuck_to {
            if self.hero.swallowed {
                // Might drop hero onto a trap that kills them all over again.
                self.expel_hero(monster, true);
            } else {
                if self.hero_polymorphed() && self.creature_type(Creature::Hero).sticks() {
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
    fn end_game(&mut self, how: Death, killer: Killer) -> ! {
        self.program_state.game_over = true;
        self.program_state.something_worth_saving = false;
        self.vision.initialized = false; // Render it inoperative.
        self.place_objects_in_limbo();
        let now = LocalTime::from_epoch(self.now);
        // Sometimes you die on the first move. Life's not fair.
        if self.moves <= 1 {
            let zorkmids = self.currency(200);
            self.print_message(&format!("Do not pass Go.  Do not collect 200 {zorkmids}."));
        }
        self.window.wait_synch(); // Flush screen output.
        let leaves_bones = how != Death::Genocided && self.can_leave_bones();
        if leaves_bones {
            self.place_rolling_boulder();
        }
        if matches!(how, Death::Burned | Death::Dissolved) {
            self.hero.rises_as = crate::bones::LEAVES_NO_CORPSE; // Corpse burns up too.
        } else if how == Death::Petrified {
            self.hero.rises_as = crate::bones::LEAVES_STATUE;
        } else if how == Death::Slimed
            && u16::from(self.monster_vitals[PM_GREEN_SLIME as usize].flags) & G_GENOD == 0
        {
            self.hero.rises_as = PM_GREEN_SLIME;
        }
        if how == Death::Starved
            && self.loop_state.multi_reason.as_deref() == Some("fainted from lack of food")
        {
            self.loop_state.multi_reason = Some("fainted".to_owned());
        } else if how == Death::Petrified
            && self.loop_state.multi_reason.as_deref() == Some("getting stoned")
        {
            // It prevented any last-second recovery, but it was not the cause.
            self.loop_state.multi_reason = None;
            self.multi_turn = 0;
        }
        // These affect score and/or bones.
        let taken = self.settle_debts_at_death(false, false);
        self.pay_vault_guard();
        self.dismiss_foreign_priests();
        let messages = self.windows.message;
        self.window.display_window(messages, false);
        // This is needed for both inventory disclosure and the dump log, so it
        // is done whether or not the player wants to see.
        for object in self.objects.object_chain(self.inventory) {
            let kind = self.objects.get(object).kind;
            self.discover_object(kind, true, true, false);
            self.mark_as_identified(object);
            assert!(
                !self.is_schroedingers_box(object),
                "Schroedinger's cat at the end of the game is Phase 10.6"
            );
        }
        let stopped = self.disclose_ending(how, killer, taken);
        if leaves_bones && taken {
            self.finish_settling_debts();
        }
        // Grave creation should be after disclosure so it doesn't have this
        // grave in the current level's features for #overview.
        let corpse = if leaves_bones {
            let story = self.helpless_story(killer_story(how, killer));
            self.bury_hero(&story)
        } else {
            None
        };

        // Calculate score.
        let deepest = i64::from(self.topology.deepest_level_reached(false));
        let gold = self.money_count() + self.hidden_gold(true);
        let mut gain = (gold - self.hero.starting_gold).max(0);
        gain -= gain / 10;
        gain += 50 * (deepest - 1);
        if deepest > 20 {
            gain += 1000 * if deepest > 30 { 10 } else { deepest - 20 };
        }
        self.hero.score_experience = self.hero.score_experience.saturating_add(gain);

        let rises_as = self.hero.rises_as;
        if (LOW_PM..NUMMONS).contains(&rises_as) && !stopped {
            // Give this feedback even if bones aren't going to be created.
            let t = self.monster_types[rises_as as usize];
            let what = an(species_name(&t, self.hero_own_form_is_female()));
            let how = if rises_as == PM_GREEN_SLIME {
                "revenant persists"
            } else {
                "body rises from the dead"
            };
            self.your(&format!("{how} as {what}..."));
            self.window.display_window(messages, false);
        }

        if leaves_bones && (!self.wizard_mode || self.paranoid_query("Save bones?")) {
            self.leave_bones(corpse);
        }
        // Clean up unneeded windows.
        self.window.wait_synch();
        let windows = self.windows;
        for cached in [self.cached_pick_inventory_window, windows.inventory] {
            if cached != WindowId::ERROR {
                self.window.destroy_window(cached);
            }
        }
        self.window.display_window(messages, true);
        self.window.destroy_window(windows.map);
        if windows.status != WindowId::ERROR {
            self.window.destroy_window(windows.status);
        }
        self.window.destroy_window(windows.message);
        self.windows.map = WindowId::ERROR;
        self.windows.status = WindowId::ERROR;
        self.windows.message = WindowId::ERROR;
        let end = self.window.create_window(WindowKind::Text);
        if how != Death::Genocided {
            self.show_tombstone(end, &killer_story(how, killer), gold, &now);
        }
        if !stopped {
            self.show_epitaph(end, how, gold);
            self.window.display_window(end, true);
        }
        self.window.destroy_window(end);
        self.window.exit_windows();
        // C's topten() tells of each score file it cannot open; the port has
        // none yet (Phase 10.6), like a playground without them.
        let mode = if self.wizard_mode {
            Some("wizard")
        } else {
            self.flags.explore.then_some("discover")
        };
        let files = if mode.is_some() {
            &["logfile", "xlogfile"][..]
        } else {
            &["logfile", "xlogfile", "record"]
        };
        for file in files {
            self.window.raw_print(&format!(
                "Cannot open file {file}.  Is NetHack installed correctly?"
            ));
        }
        if let Some(mode) = mode {
            self.window.raw_print("");
            self.window.raw_print(&format!(
                "Since you were in {mode} mode, the score list will not be checked."
            ));
        }
        if stopped {
            self.window.raw_print("");
            self.window.raw_print("");
        }
        self.free_dead_monsters();
        // C exits the process; here the driver ends the run (ADR 0011).
        if let Some(hook) = self.end_hook.take() {
            hook(self);
        }
        panic!("the game is over");
    }

    /// Things in flight or being used up when the hero dies are settled.
    /// C: end.c:done_object_cleanup()
    fn place_objects_in_limbo(&mut self) {
        for object in self.objects.object_chain(self.inventory) {
            if self.objects.get(object).in_use {
                self.use_up(object);
            }
        }
        let hero = self.hero.position;
        let (mut x, mut y) = (hero.x + self.hero.dx as i16, hero.y + self.hero.dy as i16);
        if !crate::teleport::is_on_map(x, y) || !self.accessible(x, y) {
            (x, y) = (hero.x, hero.y);
        }
        let missiles = [
            self.loop_state.thrown_object.take(),
            self.loop_state.kicked_object.take(),
        ];
        for object in missiles.into_iter().flatten() {
            if self.objects.contains(object)
                && self.objects.get(object).location == crate::object::OBJ_FREE
            {
                self.place_object(object, x, y);
                self.stack_object(object);
            }
        }
        if self.chain_is_free() {
            self.place_ball_and_chain_for(None);
        }
    }

    /// C: bones.c:no_bones_level()
    fn no_bones_on_level(&self, level: crate::dungeon::LevelAddress) -> bool {
        let t = &self.topology;
        let dungeon = t.dungeon(level);
        t.is_special(level)
            .is_some_and(|special| special.definition.bone_id.is_none())
            || dungeon.definition.bone_id.is_none()
            // No bones on the last or multiway branch levels in any dungeon
            // (level 1 isn't multiway).
            || t.is_bottom_level(level)
            || (t.is_branch_level(level).is_some() && level.level > 1)
            // No bones in the invocation level.
            || (t.in_hell(level) && level.level == dungeon.level_count - 1)
    }

    /// Whether the hero's level may be kept as bones.
    /// C: bones.c:can_make_bones()
    fn can_leave_bones(&mut self) -> bool {
        let here = self.hero.level;
        let outside = here.dungeon == 0 && here.level <= 0;
        if !self.flags.bones || outside || self.no_bones_on_level(here) || self.hero.swallowed {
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
            && (self.rng.below(1 + (depth >> 2)) != 0 || self.wizard_mode)
            && !self.flags.explore
    }

    /// What the player wants to see of the game that ended; true if they want
    /// no more output.
    /// C: end.c:disclose()
    /// C: end.c:should_query_disclose_option()
    fn disclose_ending(&mut self, how: Death, killer: Killer, taken: bool) -> bool {
        use crate::enlightenment::LookedAt;
        let when = LookedAt::Dead;
        // As C's `should_query_disclose_option()`, with the default options
        // (others are Phase 11.2).
        let ask = |g: &mut Game, query: &str| g.ask_yes_no(query, "ynq", b'n', true);
        if self.inventory.is_some() {
            let query = if taken {
                "Do you want to see what you had when you died?"
            } else {
                "Do you want your possessions identified?"
            };
            match ask(self, query) {
                b'y' => {
                    self.display_inventory(&[], true);
                    let carried = self.objects.object_chain(self.inventory);
                    self.show_contents(&carried, true);
                }
                b'q' => return true,
                _ => {}
            }
        }
        match ask(self, "Do you want to see your attributes?") {
            b'y' => self.show_enlightenment(true, true, when),
            b'q' => return true,
            _ => {}
        }
        if self.list_vanquished(Some(b'n')) || self.list_wiped_out(b'n', true) {
            return true;
        }
        let achieved = self.hero.achievements.iter().any(|&a| a != 0);
        let query = if achieved {
            "Do you want to see your conduct and achievements?"
        } else {
            "Do you want to see your conduct?"
        };
        match ask(self, query) {
            b'y' => self.show_conduct(when),
            b'q' => return true,
            _ => {}
        }
        match ask(self, "Do you want to see the dungeon overview?") {
            b'y' => {
                let story = self.helpless_story(killer_story(how, killer));
                self.show_overview(Some((how, &story)));
                false
            }
            answer => answer == b'q',
        }
    }

    /// `story` of the hero's death, and what they could not help doing then.
    /// C: topten.c:formatkiller()
    fn helpless_story(&self, story: String) -> String {
        if self.multi_turn >= 0 {
            return story;
        }
        match &self.loop_state.multi_reason {
            Some(reason) => format!("{story}, while {reason}"),
            None => format!("{story}, while helpless"),
        }
    }

    /// Draws the tombstone in window `window`.
    /// C: rip.c:genl_outrip()
    fn show_tombstone(&mut self, window: WindowId, story: &str, gold: i64, now: &LocalTime) {
        let mut stone: Vec<Vec<char>> = TOMBSTONE
            .iter()
            .map(|line| line.chars().collect())
            .collect();
        let name: String = self.player_name.chars().take(STONE_WIDTH).collect();
        engrave_stone(&mut stone, NAME_LINE, &name);
        let gold = gold.clamp(0, 999_999_999);
        engrave_stone(&mut stone, GOLD_LINE, &format!("{gold} Au"));
        for (i, line) in story_lines(story).iter().enumerate() {
            engrave_stone(&mut stone, DEATH_LINE + i, line);
        }
        let year = crate::calendar::yyyymmdd(now) / 10_000 % 10_000;
        engrave_stone(&mut stone, YEAR_LINE, &format!("{year:4}"));
        self.window.put_string(window, TextAttribute::NONE, "");
        for line in stone {
            let line: String = line.into_iter().collect();
            self.window.put_string(window, TextAttribute::NONE, &line);
        }
        self.window.put_string(window, TextAttribute::NONE, "");
        self.window.put_string(window, TextAttribute::NONE, "");
    }

    /// Writes how the game went in window `window`.
    /// C: end.c:really_done()
    /// C: role.c:Goodbye()
    fn show_epitaph(&mut self, window: WindowId, how: Death, gold: i64) {
        let goodbye = match self.role.species {
            PM_KNIGHT => "Fare thee well",
            PM_SAMURAI => "Sayonara",
            PM_TOURIST => "Aloha",
            PM_VALKYRIE => "Farvel",
            _ => "Goodbye",
        };
        let name = &self.role.name;
        let role = name
            .female
            .filter(|_| self.flags.female)
            .or(name.male)
            .unwrap_or_default();
        let here = self.hero.level;
        let place = if self.topology.is_named(here, "astral") {
            "The Astral Plane".to_owned()
        } else {
            self.topology.dungeon(here).definition.name.clone()
        };
        let depth = if self.topology.in_endgame(here) || self.topology.is_named(here, "knox") {
            String::new()
        } else if self.topology.in_quest(here) {
            format!(" on dungeon level {}", here.level)
        } else {
            format!(" on dungeon level {}", self.topology.depth(here))
        };
        let verb = how.verb();
        let end = if here.dungeon == 0 && here.level <= 0 {
            // Level teleported out of the dungeon.
            let what = if here.level < 0 { "passed away" } else { verb };
            format!("You {what} beyond the confines of the dungeon")
        } else {
            format!("You {verb} in {place}{depth}")
        };
        let score = self.hero.score_experience;
        let (moves, level, most) = (
            self.moves,
            self.hero.experience_level,
            self.hero.max_hit_points,
        );
        let player = &self.player_name;
        let lines = [
            format!("{goodbye} {player} the {role}..."),
            String::new(),
            format!("{end} with {score} point{},", plural_ending(score)),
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
            self.window.put_string(window, TextAttribute::NONE, &line);
        }
    }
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
