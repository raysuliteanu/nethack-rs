// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from insight.c and eat.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2024.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! What the hero is like: attributes, conduct, achievements, and the creatures
//! they vanquished or wiped out.
//!
//! C: insight.c

use crate::combat::monster_attacks_hero::{LEFT_SIDE, RIGHT_SIDE};
use crate::end_of_game::{ACHIEVEMENT_AMULET, ACHIEVEMENT_ASCENDED};
use crate::flags::Flags;
use crate::game::Clock;
use crate::game::Hero;
use crate::game::MonsterId;
use crate::game::{Catalog, Game, Options};
use crate::hero::role::alignment_text;
use crate::interface::window::{TextAttribute, WindowId, WindowKind};
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, MENU_ITEMFLAGS_SELECTED, NO_COLOR, PICK_NONE,
    PICK_ONE,
};
use crate::monster::names::{Article, SUPPRESS_HALLUCINATION, SUPPRESS_SADDLE};
use crate::monster::traits::Creature;
use crate::object::names::grammar::plural;
use crate::object::names::grammar::{an, capitalized, plural_suffix};
use crate::program::Program;
use nethack_data::tables::DamageType;
use nethack_data::tables::MonsterFlags2;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SkillKind;
use nethack_data::tables::Species;
use nethack_data::tables::SpeciesStatus;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;
use nethack_data::tables::{DEF_MONSYMS, GENDERS};

/// When the player looks at the hero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LookedAt {
    /// C: ENL_GAMEINPROGRESS
    Playing,
    /// The hero left the dungeon.
    /// C: ENL_GAMEOVERALIVE
    Alive,
    /// C: ENL_GAMEOVERDEAD
    Dead,
}

impl LookedAt {
    fn is_over(self) -> bool {
        self != LookedAt::Playing
    }
}

/// The window that a description of the hero goes to.
struct Report {
    window: WindowId,
    /// In a menu, and not as plain text.
    /// C: ge.en_via_menu
    in_menu: bool,
    /// C: final
    when: LookedAt,
}

/// The order of the lists of creatures.
/// C: enum vanq_order_modes
mod sort_order {
    // 0, C's VANQ_MLVL_MNDX, sorts by level.
    pub(super) const DIFFICULTY: u8 = 1;
    pub(super) const UNIQUE_FIRST: u8 = 2;
    pub(super) const ALPHABETICAL: u8 = 3;
    pub(super) const CLASS_HIGH_FIRST: u8 = 4;
    pub(super) const CLASS_LOW_FIRST: u8 = 5;
    pub(super) const MOST_FIRST: u8 = 6;
    pub(super) const FEWEST_FIRST: u8 = 7;
}

/// The key and the description of each order.
/// C: vanqorders[][]
pub(crate) const SORT_ORDERS: [(u8, &str); 8] = [
    (
        b't',
        "traditional: by monster level, by internal monster index",
    ),
    (
        b'd',
        "by monster difficulty rating, by internal monster index",
    ),
    (b'a', "alphabetically, first unique monsters, then others"),
    (
        b'A',
        "alphabetically, unique monsters and others intermixed",
    ),
    (b'C', "by monster class, high to low level within class"),
    (b'c', "by monster class, low to high level within class"),
    (
        b'n',
        "by count, high to low, by internal index within tied count",
    ),
    (
        b'z',
        "by count, low to high, by internal index within tied count",
    ),
];

/// `value` of attribute `index` as it is shown, like "18/50".
/// C: insight.c:attrval()
fn attribute_text(index: usize, value: i32) -> String {
    if index != A_STR || value <= 18 {
        value.to_string()
    } else if value > 118 {
        (value - 100).to_string()
    } else {
        format!("18/{:02}", value - 18)
    }
}

/// C: insight.c:N_times()
fn times(n: i64) -> String {
    match n {
        1 => "once".to_owned(),
        2 => "twice".to_owned(),
        3 => "thrice".to_owned(),
        _ => format!("{n} times"),
    }
}

/// A combat bonus or penalty in words.
/// C: insight.c:enlght_combatinc()
fn combat_bonus(what: &str, amount: i32, exact: bool) -> String {
    let mut size = amount.abs();
    // Protection amount is typically larger than damage or to-hit; reduce
    // magnitude by a third.
    if what == "defense" {
        size = size * 2 / 3;
    }
    let size = match size {
        0 if amount == 0 => "no".to_owned(),
        0..=3 => an("small"),
        4..=6 => an("moderate"),
        7..=12 => an("large"),
        _ => an("huge"),
    };
    let bonus = if amount >= 0 { "bonus" } else { "penalty" };
    let mut text = if what == "to hit" {
        format!("{size} {bonus} {what}")
    } else {
        format!("{size} {what} {bonus}")
    };
    if exact {
        let plus = if amount > 0 { "+" } else { "" };
        text.push_str(&format!(" ({plus}{amount})"));
    }
    text
}

/// What `species` is called without regard to its gender.
fn species_name_neutral(species: &nethack_data::tables::MonsterType) -> &'static str {
    species.names[nethack_data::tables::monster_type::NEUTRAL as usize].unwrap_or_default()
}

impl Game {
    /// A line of `report`.
    /// C: insight.c:enlght_out()
    fn report_line(&mut self, report: &Report, text: &str) {
        if report.in_menu {
            self.add_menu_text(report.window, text);
        } else {
            self.window
                .put_string(report.window, TextAttribute::NONE, text);
        }
    }

    /// A sentence of `report`, with the verb for its time.
    /// C: insight.c:enlght_line()
    fn report_fact(&mut self, report: &Report, start: &str, now: &str, past: &str, end: &str) {
        let verb = if report.when.is_over() { past } else { now };
        let mut text = format!(" {start}{verb}{end}.");
        for (words, contraction) in [
            (" are not ", " aren't "),
            (" were not ", " weren't "),
            (" have not ", " haven't "),
            (" had not ", " hadn't "),
            (" can not ", " can't "),
            (" could not ", " couldn't "),
        ] {
            text = text.replacen(words, contraction, 1);
        }
        self.report_line(report, &text);
    }

    /// C macro: insight.c:you_are()
    fn you_were(&mut self, report: &Report, what: &str) {
        self.report_fact(report, "You ", "are ", "were ", what);
    }

    /// C macro: insight.c:you_have()
    fn you_had(&mut self, report: &Report, what: &str) {
        self.report_fact(report, "You ", "have ", "had ", what);
    }

    /// C macro: insight.c:you_can()
    fn you_could(&mut self, report: &Report, what: &str) {
        self.report_fact(report, "You ", "can ", "could ", what);
    }

    /// [`Game::you_were`], with the source of property `p` in wizard mode.
    fn you_were_by(&mut self, report: &Report, what: &str, p: u8) {
        let why = self.source_of_property(p);
        self.you_were(report, &format!("{what}{why}"));
    }

    /// [`Game::report_fact`], with the source of property `p` in wizard mode.
    /// `parts` are who, what now, what in the past, and what else.
    fn report_fact_by(&mut self, report: &Report, parts: [&str; 4], p: u8) {
        let [who, now, past, what] = parts;
        let why = self.source_of_property(p);
        self.report_fact(report, who, now, past, &format!("{what}{why}"));
    }

    /// [`Game::you_had`], with the source of property `p` in wizard mode.
    fn you_had_by(&mut self, report: &Report, what: &str, p: u8) {
        let why = self.source_of_property(p);
        self.you_had(report, &format!("{what}{why}"));
    }

    /// [`Game::you_could`], with the source of property `p` in wizard mode.
    fn you_could_by(&mut self, report: &Report, what: &str, p: u8) {
        let why = self.source_of_property(p);
        self.you_could(report, &format!("{what}{why}"));
    }

    /// C macro: insight.c:you_have_been()
    fn you_had_been(&mut self, report: &Report, what: &str) {
        self.report_fact(report, "You ", "have been ", "were ", what);
    }

    /// C macro: insight.c:you_have_never()
    fn you_never(&mut self, report: &Report, what: &str) {
        self.report_fact(report, "You ", "have never ", "never ", what);
    }

    /// C macro: insight.c:you_have_X()
    fn you_did(&mut self, report: &Report, what: &str) {
        self.report_fact(report, "You ", "have ", "", what);
    }

    /// The `#attributes` command.
    /// C: insight.c:doattributes()
    pub(super) fn attributes_command(&mut self) -> crate::command::CommandResult {
        // Show more--as if final disclosure--for wizard and explore modes.
        let magic = self.options.wizard_mode || self.flags.explore;
        self.show_enlightenment(true, magic, LookedAt::Playing);
        crate::command::CommandResult::OK
    }

    /// Shows what the hero is like: what they know anyway (`basic`), and with
    /// `magic` also their powers.
    /// C: insight.c:enlightenment()
    /// C: insight.c:characteristics_enlightenment()
    pub(crate) fn show_enlightenment(&mut self, basic: bool, magic: bool, when: LookedAt) {
        let window = self.window.create_window(WindowKind::Menu);
        let report = Report {
            window,
            in_menu: !when.is_over(),
            when,
        };
        if report.in_menu {
            self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        }
        let name = capitalized(self.hero_extras.player_name.clone());
        let role = self.role_name();
        self.report_line(&report, &format!("{name} the {role}'s attributes:"));
        if basic {
            self.report_background(&report);
            self.report_basics(&report);
            let title = if when.is_over() { "Final " } else { "" };
            self.report_line(&report, "");
            self.report_line(&report, &format!("{title}Characteristics:"));
            for attribute in [A_STR, A_DEX, A_CON, A_INT, A_WIS, A_CHA] {
                self.report_characteristic(&report, magic, attribute);
            }
        }
        self.report_status(&report, magic);
        if magic {
            self.report_powers(&report);
        }
        self.report_line(&report, "");
        self.report_line(&report, "Miscellaneous:");
        if basic && (self.options.wizard_mode || self.flags.explore || when.is_over()) {
            if self.options.wizard_mode {
                self.you_were(&report, "running in debug mode");
            } else if self.flags.explore {
                self.you_were(&report, "running in explore mode");
            }
            let count = self.hero.roleplay.bones_count;
            if !self.flags.bones {
                let storing = if when == LookedAt::Dead {
                    " and storing"
                } else {
                    ""
                };
                self.you_did(
                    &report,
                    &format!("disabled loading{storing} of bones levels"),
                );
            } else if count == 0 {
                self.report_fact(
                    &report,
                    "You ",
                    "haven't encountered",
                    "didn't encounter",
                    " any bones levels",
                );
            } else {
                let s = plural_suffix(count);
                self.you_did(&report, &format!("encountered {count} bones level{s}"));
            }
        }
        let elapsed = self.clock.elapsed_time_text(&self.program);
        self.report_fact(
            &report,
            "Total elapsed playing time ",
            "is",
            "was",
            &elapsed,
        );
        if report.in_menu {
            self.window.end_menu(window, None);
            self.select_menu(window, PICK_NONE);
        } else {
            self.window.display_window(window, true);
        }
        self.destroy_window(window);
    }

    /// The line about the hero that a stethoscope and probing show.
    /// C: insight.c:ustatusline()
    /// C: insight.c:piousness()
    pub(crate) fn report_hero_status(&mut self) {
        use crate::action::eat::{SICK_NONVOMITABLE, SICK_VOMITABLE};
        let mut info = String::new();
        if self.hero.has_property(SICK) {
            info.push_str(", dying from");
            let kind = self.hero.sickness_type;
            if kind & SICK_VOMITABLE != 0 {
                info.push_str(" food poisoning");
            }
            if kind & SICK_NONVOMITABLE != 0 {
                if kind & SICK_VOMITABLE != 0 {
                    info.push_str(" and");
                }
                info.push_str(" illness");
            }
        }
        for (property, text) in [
            (STONED, ", solidifying"),
            (SLIMED, ", becoming slimy"),
            (STRANGLED, ", being strangled"),
            (VOMITING, ", nauseated"),
            (CONFUSION, ", confused"),
        ] {
            if self.hero.properties[property].intrinsic != 0 {
                info.push_str(text);
            }
        }
        if self.hero.blind() {
            info.push_str(", blind");
            let creamed = i64::from(self.hero.creamed);
            if creamed != 0 {
                let has_eyes = self.creature_type(Creature::Hero).has_eyes();
                let left =
                    self.hero.properties[BLINDED].intrinsic & crate::hero::attributes::TIMEOUT;
                if creamed < left || self.hero_extras.is_blindfolded(&self.objects) || !has_eyes {
                    info.push_str(", cover");
                }
                info.push_str("ed by sticky goop");
            }
        }
        if self.hero.properties[STUNNED].intrinsic != 0 {
            info.push_str(", stunned");
        }
        let legs = self.hero.properties[WOUNDED_LEGS];
        if (legs.intrinsic != 0 || !legs.extrinsic.is_empty()) && self.hero.steed.is_none() {
            const BOTH_SIDES: WornSlots = W_RINGL.union(W_RINGR);
            let leg = self
                .hero
                .body_part(&self.catalog, crate::monster::body_parts::LEG);
            info.push_str(", injured ");
            if legs.extrinsic & BOTH_SIDES == BOTH_SIDES {
                info.push_str(&crate::object::names::grammar::plural(leg));
            } else {
                info.push_str(leg);
            }
        }
        if self.hero.glib() {
            let fingers = self.fingers_or_gloves(true);
            info.push_str(&format!(", slippery {fingers}"));
        }
        if self.hero.trap_turns != 0 {
            info.push_str(", trapped");
        }
        if self.hero.very_fast() {
            info.push_str(", very fast");
        } else if self.hero.fast() {
            info.push_str(", fast");
        }
        if self.hero.undetected {
            info.push_str(", concealed");
        } else if self.hero.appearance_type != crate::monster::creation::APPEARANCE_NOTHING {
            info.push_str(", disguised");
        }
        if self.hero.invisible() {
            info.push_str(", invisible");
        }
        if let Some(holder) = self.hero.stuck_to {
            info.push_str(if self.hero.swallowed {
                if self
                    .monsters
                    .monster_type_of(&self.catalog, holder)
                    .digests()
                {
                    ", being digested by "
                } else {
                    ", engulfed by "
                }
            } else if !self.creature_type(Creature::Hero).sticks() {
                ", held by "
            } else {
                ", holding "
            });
            info.push_str(&self.a_monster_name(holder));
        }
        let hero = self.hero.position;
        if !self.hero.swallowed
            && let Some(region) = self.level.visible_region_at(hero.x, hero.y)
        {
            let what = if self.level.region_damage(region) != 0 {
                "poison gas"
            } else {
                "vapor"
            };
            info.push_str(&format!(", in a cloud of {what}"));
        }
        let pious = match self.hero.alignment.record {
            20.. => "piously ",
            14.. => "devoutly ",
            9.. => "fervently ",
            4.. => "stridently ",
            3 => "",
            1.. => "haltingly ",
            0 => "nominally ",
            _ => "insufficiently ",
        };
        let alignment = crate::hero::role::alignment_text(self.hero.alignment.kind);
        let h = &self.hero;
        let (level, now, most) = if self.hero.is_polymorphed() {
            (
                i32::from(self.catalog.monster_types[h.current_species.index()].level),
                h.polymorph_hit_points,
                h.polymorph_max_hit_points,
            )
        } else {
            (h.experience_level, h.hit_points, h.max_hit_points)
        };
        let text = format!(
            "Status of {} ({pious}{alignment}):  Level {level}  HP {now}({most})  AC {}{info}.",
            self.hero_extras.player_name, self.hero.armor_class
        );
        self.print_message(&text);
    }

    /// The hero's current shape, which the player wants to know before the
    /// underlying role.
    /// C: insight.c:background_enlightenment()
    fn report_current_shape(&mut self, report: &Report) {
        let form = self.creature_type(Creature::Hero);
        let mut what = String::new();
        // Here we always use current gender, not saved role gender.
        if !form.is_male() && !form.is_female() && !form.is_neuter() {
            let gender = GENDERS[usize::from(self.flags.female)].adjective;
            what = format!("{} ", gender.unwrap_or_default());
        }
        let shifted = self.hero.is_shifted_vampire(&self.catalog) && !form.is_vampire();
        if shifted {
            let vampire = &self.catalog.monster_types[self.hero.shapeshifter_species.index()];
            let name = crate::monster::names::species_name(vampire, self.flags.female);
            what = an(&format!("{what}{name} in "));
        } else {
            what.insert_str(0, "in ");
        }
        let currently = if report.when.is_over() {
            ""
        } else {
            "currently "
        };
        let name = self.hero_form_name_by_current_sex();
        self.you_were(report, &format!("{currently}{what}{name} form"));
    }

    /// What the hero's role is called.
    fn role_name(&self) -> &'static str {
        let name = &self.hero_extras.role.name;
        name.female
            .filter(|_| self.hero.own_form_is_female(&self.flags))
            .or(name.male)
            .unwrap_or_default()
    }

    /// Race, role, alignment, whereabouts and experience.
    /// C: insight.c:background_enlightenment()
    fn report_background(&mut self, report: &Report) {
        let over = report.when.is_over();
        let polymorphed = self.hero.is_polymorphed();
        let female = self.hero.own_form_is_female(&self.flags);
        let gender = |female: bool| GENDERS[usize::from(female)].adjective.unwrap_or_default();
        self.report_line(report, "");
        self.report_line(report, "Background:");
        if polymorphed {
            self.report_current_shape(report);
        }
        let started_female = self.flags.initial_gender == 1;
        // Report role; omit gender if it's redundant (eg, "female priestess").
        const ROLE_GENDERS: u16 = 0xf000;
        const ROLE_EITHER: u16 = 0x3000;
        let sex = if self.hero_extras.role.name.female.is_none()
            && (self.hero_extras.role.allow as u16 & ROLE_GENDERS == ROLE_EITHER
                || female != started_female)
        {
            format!("{} ", gender(female))
        } else {
            String::new()
        };
        let level = self.hero.experience_level;
        let rank = self.hero_extras.rank_of(level, female);
        let role = self.role_name();
        let race = &self.hero_extras.race;
        // If rank title matches role name, omit the latter ("a Wizard").
        let text = if rank.eq_ignore_ascii_case(role) {
            let noun = race.noun.unwrap_or_default();
            format!("{}, level {level} {sex}{noun}", an(rank))
        } else {
            let adjective = race.adjective.unwrap_or_default();
            format!("{}, a level {level} {sex}{adjective} {role}", an(rank))
        };
        let actually = if polymorphed { "actually " } else { "" };
        self.you_were(report, &format!("{actually}{text}"));

        // Report alignment (bypass you_are() in order to omit ending period);
        // adverb is used to distinguish between temporary change, permanent
        // change, and original alignment.
        let alignment = self.hero.alignment.kind;
        let [current, original] = self.hero.base_alignments;
        let how = if alignment != current {
            if over { "temporarily " } else { "currently " }
        } else if alignment != original {
            if over { "belatedly " } else { "now " }
        } else if self.hero.conduct.gnostic == 0 && self.clock.moves > 1000 {
            "nominally " // Atheist.
        } else {
            ""
        };
        let are = if over { "were" } else { "are" };
        let god = self.hero_extras.alignment_god_name(alignment);
        let kind = alignment_text(alignment);
        self.report_line(
            report,
            &format!(" You {are} {kind}, {how}on a mission for {god}"),
        );
        // Show the rest of this game's pantheon.
        let rivals: Vec<String> = [1, 0, -1]
            .into_iter()
            .filter(|&other| other != alignment)
            .map(|other| {
                let god = self.hero_extras.alignment_god_name(other);
                format!("{god} ({})", alignment_text(other))
            })
            .collect();
        let is = if over { "was" } else { "is" };
        self.report_line(
            report,
            &format!(" who {is} opposed by {}.", rivals.join(" and ")),
        );
        // Show original alignment,gender,race,role if any have been changed.
        let changed = current != original;
        if alignment != current {
            let text = format!("actually {}", alignment_text(current));
            self.you_were(report, &text);
        }
        if female != started_female || changed {
            let mut started = Vec::new();
            if female != started_female {
                started.push(gender(started_female));
            }
            if changed {
                started.push(alignment_text(original));
            }
            let started = started.join(" and ");
            self.report_line(report, &format!(" You started out {started}."));
        }
        // Handedness can't be changed.
        let hand = if self.hero.handedness == crate::hero::new_hero::RIGHT_HANDED {
            "right"
        } else {
            "left"
        };
        // A form without hands is only normally so.
        let normally = if self
            .hero
            .body_part(&self.catalog, crate::monster::body_parts::HANDED)
            == "handed"
        {
            ""
        } else {
            "normally "
        };
        self.you_were(report, &format!("{normally}{hand}-handed"));

        // Where we are.
        let here = self.hero.level;
        let dungeon = self.topology.dungeon(here).definition.name.clone();
        let place = if self.topology.in_endgame(here) {
            let plane = crate::dungeon::overview::endgame_level_name(self.topology.depth(here));
            let kind = if plane.starts_with("Plane") {
                "Elemental "
            } else {
                ""
            };
            format!("in the endgame, on the {kind}{plane}")
        } else if self.topology.is_named(here, "knox") {
            format!("on the {dungeon} level")
        } else {
            let dungeon = match dungeon.strip_prefix("The ") {
                Some(rest) => format!("the {rest}"),
                None => dungeon,
            };
            let level = if self.topology.in_quest(here) {
                i32::from(here.level)
            } else {
                self.topology.depth(here)
            };
            let what = if self.topology.is_named(here, "rogue") {
                ", a primitive area"
            } else if self.topology.is_named(here, "bigrm") && !self.hero.blind() {
                ", a very big room"
            } else {
                ""
            };
            format!("in {dungeon}, on level {level}{what}")
        };
        self.you_were(report, &place);

        // This is shown even if the 'time' option is off.
        let moves = self.clock.moves;
        if moves == 1 {
            self.you_had(report, "just started your adventure");
        } else {
            // "You entered the dungeon 1234 turns ago", then as now.
            let s = plural_suffix(moves);
            self.report_fact(
                report,
                "You ",
                "entered ",
                "entered ",
                &format!("the dungeon {moves} turn{s} ago"),
            );
        }
        // For gameover, these have been obtained in really_done().
        let now = nethack_data::support::calendar::LocalTime::from_epoch(self.clock.now);
        if nethack_data::support::calendar::midnight(&now) {
            self.report_fact(report, "It ", "is ", "was ", "the midnight hour");
        } else if nethack_data::support::calendar::night(&now) {
            self.report_fact(report, "It ", "is ", "was ", "nighttime");
        }
        // Other environmental factors.
        let moon = match self.flags.moon_phase {
            4 => Some("full"),
            0 => Some("new"),
            _ => None,
        };
        if let Some(moon) = moon {
            let when = if over {
                " when your adventure ended"
            } else {
                ""
            };
            self.report_fact(
                report,
                "There ",
                "is ",
                "was ",
                &format!("a {moon} moon in effect{when}"),
            );
        }
        if self.flags.friday_13th {
            // Let player know that friday13 penalty is/was in effect.
            let what = match report.when {
                LookedAt::Playing => "can happen",
                LookedAt::Alive => "could have happened",
                LookedAt::Dead => "happened",
            };
            self.report_line(report, &format!(" Bad things {what} on Friday the 13th."));
        }
        if polymorphed {
            return;
        }
        let points = self.hero.experience;
        let mut text = format!("{points} experience point{}", plural_suffix(points));
        if level < 30 && (over || self.options.wizard_mode) {
            let needed = crate::hero::attributes::experience_for_level(level) - points;
            let more = if points > 0 { "more " } else { "" };
            // Present tense is "needed", past tense "were needed".
            let were = match needed {
                _ if !over => "",
                1 => "was ",
                _ => "were ",
            };
            let to = if level < 18 { "to attain" } else { "for" };
            let next = level + 1;
            text.push_str(&format!(", {needed} {more}{were}needed {to} level {next}"));
        }
        self.you_had(report, &text);
    }

    /// Hit points, energy, armor class and money.
    /// C: insight.c:basics_enlightenment()
    fn report_basics(&mut self, report: &Report) {
        const POWER: &str = "energy points (spell power)";
        const AC_MAX: i32 = 99;
        let over = report.when.is_over();
        self.report_line(report, "");
        self.report_line(report, "Basics:");
        let most = if self.hero.is_polymorphed() {
            self.hero.polymorph_max_hit_points
        } else {
            self.hero.max_hit_points
        };
        let now = self.hero.current_hit_points().max(0);
        let text = if now == most && most > 1 {
            format!("all {most} hit points")
        } else {
            format!(
                "{now} out of {most} hit point{}",
                plural_suffix(i64::from(most))
            )
        };
        self.you_had(report, &text);
        let (now, most) = (self.hero.energy, self.hero.max_energy);
        let text = match most {
            0 => format!("no {POWER}"),
            2 if now == most => format!("both {POWER}"),
            3.. if now == most => format!("all {most} {POWER}"),
            _ => format!("{now} out of {most} {POWER}"),
        };
        self.you_had(report, &text);
        if self.hero.is_polymorphed() {
            let level = self.creature_type(Creature::Hero).level;
            let text = match level {
                // The status line shows "HD:0".
                0 => "0 hit dice (actually 1/2)".to_owned(),
                1 => "1 hit die".to_owned(),
                _ => format!("{level} hit dice"),
            };
            self.you_had(report, &text);
        }
        self.find_armor_class(); // Enforces AC_MAX cap.
        let armor_class = i32::from(self.hero.armor_class);
        let mut text = armor_class.to_string();
        if armor_class.abs() == AC_MAX {
            let which = if armor_class < 0 { "best" } else { "worst" };
            text.push_str(&format!(", the {which} possible"));
        }
        self.report_fact(report, "Your armor class ", "is ", "was ", &text);

        // Gold; similar to doprgold (#showgold) but without shop billing info.
        let money = self.hero_extras.money_count(&self.objects);
        let hidden = self.hero_extras.hidden_gold(&self.objects, over);
        let mut text = if money == 0 {
            format!(" Your wallet {} empty", if over { "was" } else { "is" })
        } else {
            let s = if over { "ed" } else { "s" };
            format!(
                " Your wallet contain{s} {money} {}",
                self.hero.currency(&mut self.rng, money)
            )
        };
        // Terminate the wallet line if appropriate, otherwise add an
        // introduction to subsequent continuation.
        text.push_str(match (hidden, money) {
            (0, _) => ".",
            (_, 0) => ", but",
            _ => ", and",
        });
        self.report_line(report, &text);
        if hidden != 0 {
            let more = if money != 0 {
                "more".to_owned()
            } else {
                self.hero.currency(&mut self.rng, hidden)
            };
            self.report_fact(
                report,
                "you ",
                "have ",
                "had ",
                &format!("{hidden} {more} stashed away in your pack"),
            );
        }
        let hero = self.hero.position;
        let text = if !self.flags.autopickup {
            "off"
        } else if self.is_costly_spot(hero.x, hero.y) {
            // Being in a shop inhibits autopickup, even 'pickup_thrown'.
            "on, but temporarily disabled while inside the shop"
        } else {
            let types = crate::options::class_symbols(&self.flags.pickup_types);
            let mut text = if types.is_empty() {
                "on for all types".to_owned()
            } else {
                format!("on for '{types}'")
            };
            if self.flags.pickup_thrown && !types.is_empty() {
                text.push_str(" plus thrown");
            }
            if !self.options.state.autopickup_exceptions.is_empty() {
                text.push_str(", with exceptions");
            }
            &text.clone()
        };
        self.report_fact(report, "Autopickup ", "is ", "was ", text);
    }

    /// One of the hero's six characteristics.
    /// C: insight.c:one_characteristic()
    fn report_characteristic(&mut self, report: &Report, magic: bool, index: usize) {
        const NAMES: [&str; 6] = [
            "strength",
            "intelligence",
            "wisdom",
            "dexterity",
            "constitution",
            "charisma",
        ];
        let over = report.when.is_over();
        let cursed = |g: &Game, item: Option<crate::game::ObjectId>, kind: ObjectTypeId| {
            item.is_some_and(|o| {
                let o = g.objects.get(o);
                o.kind == kind && o.cursed
            })
        };
        // Being polymorphed or wearing certain cursed items prevents hero from
        // reliably tracking changes to characteristics.
        let worn = self.hero_extras.worn;
        let polymorphed = self.hero.is_polymorphed();
        let mut hidden = polymorphed
            || (!self.hero.properties[FIXED_ABIL].extrinsic.is_empty()
                && self.what_holds_either_ring(RIN_SUSTAIN_ABILITY).is_some());
        hidden |= match index {
            A_STR => cursed(self, worn.gloves, GAUNTLETS_OF_POWER),
            A_CON => {
                self.hero_extras
                    .wields_artifact(&self.objects, ART_OGRESMASHER)
                    && worn.weapon.is_some_and(|w| self.objects.get(w).cursed)
            }
            A_INT | A_WIS => cursed(self, worn.helmet, DUNCE_CAP),
            _ => false,
        };
        // Note: final disclosure includes MAGICENLIGHTENTMENT.
        if magic && !polymorphed {
            hidden = false;
        }
        let current = i32::from(self.current_attribute(index));
        let mut text = attribute_text(index, current);
        if !hidden {
            // Show abase, amax, and/or attrmax if acurr doesn't match abase.
            let base = i32::from(self.hero.attributes.values[index]);
            let peak = i32::from(self.hero.attribute_max.values[index]);
            let limit = i32::from(self.hero_extras.race.attribute_max[index]);
            // Criterium for whether the limit is interesting varies.
            let usual = if index == A_STR { 118 } else { 18 };
            let mut parts = Vec::new();
            if current != base {
                parts.push(format!("base:{}", attribute_text(index, base)));
            }
            if base != peak {
                parts.push(format!("peak:{}", attribute_text(index, peak)));
            }
            if over || limit != usual {
                // More verbose if exceeding 'limit' due to magic bonus.
                let innate = if current > limit { "innate " } else { "" };
                parts.push(format!("{innate}limit:{}", attribute_text(index, limit)));
            }
            if !parts.is_empty() {
                let start = if over { "" } else { "current; " };
                text.push_str(&format!(" ({start}{})", parts.join(", ")));
            }
        }
        let subject = format!("Your {} ", NAMES[index]);
        self.report_fact(report, &subject, "is ", "was ", &text);
    }

    /// Trouble the hero is in, hunger, load and equipment.
    /// C: insight.c:status_enlightenment()
    fn report_status(&mut self, report: &Report, magic: bool) {
        let over = report.when.is_over();
        self.report_line(report, "");
        self.report_line(report, if over { "Final Status:" } else { "Status:" });
        // Not a traditional status but inherently obvious to player; more
        // detail given below (attributes section) for magic enlightenment.
        // A riding accident ends the ride before this.
        let steed = self.hero.steed.filter(|_| {
            !(report.when == LookedAt::Dead && self.context.loop_state.riding_accident)
        });
        let steed_name = steed.map(|steed| {
            let article = if self.monsters.get(steed).tameness != 0 {
                Article::Your
            } else {
                Article::The
            };
            let flags = SUPPRESS_SADDLE | SUPPRESS_HALLUCINATION;
            self.monster_name_with(steed, article, None, flags, false)
        });
        let mut you_too = "You ".to_owned();
        if self.hero.is_polymorphed() {
            let mut text = "transformed".to_owned();
            if self.hero_extras.is_genocided(&self.catalog) {
                let feel = if over { "felt" } else { "feel" };
                let inside = self.dead_inside();
                text.push_str(&format!(" and {feel} {inside} inside"));
            }
            self.you_were(report, &text);
        }
        if let Some(name) = &steed_name {
            self.you_were(report, &format!("riding {name}"));
            you_too.push_str(&format!("and {name} "));
        }
        self.report_movement_situation(report, magic, you_too);
        self.report_internal_troubles(report);
        self.report_external_troubles(report, magic, steed, steed_name);
        self.report_hunger_and_load(report, magic);
        // Current weapon(s) and corresponding skill level(s).
        self.report_weapons(report);
        self.report_armor(report);
    }

    /// Levitation, flight, water and hiding: movement situations the hero always knows of.
    /// C: insight.c:status_enlightenment()
    fn report_movement_situation(&mut self, report: &Report, magic: bool, you_too: String) {
        let hero = self.hero.position;
        if self.hero.levitation() {
            if self.hero.levitates_at_will() && magic {
                self.you_were(report, "levitating, at will");
            } else {
                let how = format!("levitating{}", self.source_of_property(LEVITATION));
                self.report_fact(report, &you_too, "are ", "were ", &how);
            }
        } else if self.flying() {
            // Can only fly when not levitating.
            let how = format!("flying{}", self.source_of_property(FLYING));
            self.report_fact(report, &you_too, "are ", "were ", &how);
        }
        if self.underwater() {
            self.you_were(report, "underwater");
        } else if self.hero.underwater {
            let how = if self.swimming() {
                "swimming"
            } else {
                "in water"
            };
            self.you_were_by(report, how, SWIMMING);
        } else if self.walks_on_water() {
            let on = if self.is_pool(hero.x, hero.y) {
                "water"
            } else {
                "lava"
            };
            self.you_were_by(report, &format!("walking on {on}"), WWALKING);
        }
        if self.hero.is_polymorphed()
            && (self.hero.undetected
                || self.hero.appearance_type != crate::monster::creation::APPEARANCE_NOTHING)
        {
            let text = self.hiding_description();
            self.you_were(report, &text);
        }
    }

    /// Internal troubles, mostly in the order that prayer ranks them.
    /// C: insight.c:status_enlightenment()
    fn report_internal_troubles(&mut self, report: &Report) {
        const I_SPECIAL: i64 = 0x2000_0000;
        let over = report.when.is_over();
        let property = |g: &Game, p: u8| g.hero.properties[p].intrinsic;
        for (p, done, doing) in [
            (STONED, " You turned into stone.", "turning to stone"),
            (SLIMED, " You turned into slime.", "turning into slime"),
        ] {
            let value = property(self, p);
            if value != 0 {
                if over && value & I_SPECIAL != 0 {
                    self.report_line(report, done);
                } else {
                    self.you_were(report, doing);
                }
            }
        }
        let strangled = property(self, STRANGLED);
        if strangled != 0 && self.hero.buried {
            self.you_were(report, "buried");
        } else if strangled != 0 {
            if over && strangled & I_SPECIAL != 0 {
                self.report_line(report, " You died from strangulation.");
            } else {
                let left = self
                    .options
                    .wizard_note(strangled & crate::hero::attributes::TIMEOUT);
                self.you_were_by(report, &format!("being strangled{left}"), STRANGLED);
            }
        }
        let sick = property(self, SICK);
        if sick != 0 {
            const SICK_VOMITABLE: u32 = 1;
            const SICK_NONVOMITABLE: u32 = 2;
            let kind = self.hero.sickness_type;
            if over && sick & I_SPECIAL != 0 {
                let what = if kind & SICK_NONVOMITABLE != 0 {
                    "terminal illness"
                } else {
                    "food poisoning"
                };
                self.report_line(report, &format!(" You died from {what}."));
            } else {
                // Unlike death due to sickness, report the two cases
                // separately because it is possible to cure one.
                if kind & SICK_NONVOMITABLE != 0 {
                    self.you_were(report, "terminally sick from illness");
                }
                if kind & SICK_VOMITABLE != 0 {
                    self.you_were(report, "terminally sick from food poisoning");
                }
            }
        }
        if property(self, VOMITING) != 0 {
            self.you_were(report, "nauseated");
        }
        if self.hero.stunned() {
            self.you_were(report, "stunned");
        }
        if self.hero.confusion() {
            self.you_were(report, "confused");
        }
        if self.hero.hallucination() {
            self.you_were(report, "hallucinating");
        }
        if self.hero.blind() {
            let blinded = property(self, BLINDED);
            let how = if blinded & FROMOUTSIDE != 0 {
                "permanently"
            } else if blinded & FROMFORM != 0 {
                "innately"
            } else if !self.hero.properties[BLINDED].extrinsic.is_empty() && blinded == 0 {
                // Better phrasing desperately wanted...
                "deliberately"
            } else {
                // Timed, possibly combined with blindfold.
                "temporarily"
            };
            let only_timed = blinded & !crate::hero::attributes::TIMEOUT == 0
                && self
                    .hero_extras
                    .worn
                    .blindfold
                    .is_none_or(|blindfold| self.objects.get(blindfold).kind == LENSES);
            let left = if only_timed {
                self.options.wizard_note(blinded)
            } else {
                String::new()
            };
            let text = format!("{how} blind{left}");
            // Avoid "you are innately blind innately".
            if self.creature_type(Creature::Hero).has_eyes() {
                self.you_were_by(report, &text, BLINDED);
            } else {
                self.you_were(report, &text);
            }
        }
        if self.hero.deaf() {
            self.you_were_by(report, "deaf", DEAF);
        }
    }

    /// External troubles, more or less: ball and chain, traps, being held, wounds.
    /// C: insight.c:status_enlightenment()
    fn report_external_troubles(
        &mut self,
        report: &Report,
        magic: bool,
        steed: Option<MonsterId>,
        steed_name: Option<String>,
    ) {
        let over = report.when.is_over();
        let hero = self.hero.position;
        let property = |g: &Game, p: u8| g.hero.properties[p].intrinsic;
        if let Some(ball) = self.hero_extras.worn.ball {
            let ball = self.a_simple_object_name(ball);
            self.you_were(report, &format!("chained to {ball}"));
        }
        if self.hero.trap_turns != 0 {
            let mut predicament = self.trap_predicament(over);
            if self.options.wizard_mode {
                predicament.push_str(&format!(" {{{}}}", self.hero.trap_turns));
            }
            if let Some(steed) = self.hero.steed {
                // A steed that threw the hero has no name yet.
                let name = steed_name.clone().unwrap_or_else(|| {
                    let article = if self.monsters.get(steed).tameness != 0 {
                        Article::Your
                    } else {
                        Article::The
                    };
                    let flags = SUPPRESS_SADDLE | SUPPRESS_HALLUCINATION;
                    self.monster_name_with(steed, article, None, flags, false)
                });
                let name = name.as_str();
                let anchored = self.hero.trap_type == crate::dungeon::trap::HOLD_BURIED_BALL;
                let (who, are, were) = if anchored {
                    (format!("You and {name} "), "are ", "were ")
                } else {
                    (format!("{} ", capitalized(name.to_owned())), "is ", "was ")
                };
                self.report_fact(report, &who, are, were, &predicament);
            } else {
                self.you_were(report, &predicament);
            }
        }
        if let Some(monster) = self.hero.stuck_to {
            let mut name = self.a_monster_name(monster);
            if name == "it" {
                name = "an unseen creature".to_owned();
            }
            if self.hero.swallowed {
                let t = self.monsters.monster_type_of(&self.catalog, monster);
                let how = if t.digests() { "swallowed" } else { "engulfed" };
                let digestion = if !t.has_damage_type(AD_DGST) {
                    ""
                } else if !over {
                    " and are being digested"
                } else if self.hero.swallow_turns == 0 {
                    " and got totally digested"
                } else {
                    " and were being digested"
                };
                let left = self.options.wizard_note(self.hero.swallow_turns.into());
                self.you_were(report, &format!("{how} by {name}{digestion}{left}"));
            } else {
                let m = self.monsters.get(monster);
                let (dx, dy) = (m.position.x - hero.x, m.position.y - hero.y);
                let where_ = crate::interface::pick_position::distance_description(dx, dy, true);
                let how =
                    if self.hero.is_polymorphed() && self.creature_type(Creature::Hero).sticks() {
                        "holding"
                    } else {
                        "held by"
                    };
                self.you_were(report, &format!("{how} {name} ({where_})"));
            }
        }
        if let Some((steed, name)) = steed.zip(steed_name.as_ref())
            && let Some(saddle) = self.monsters.which_armor(&self.objects, steed, W_SADDLE)
            && self.objects.get(saddle).cursed
        {
            let whose = crate::object::names::grammar::possessive(name);
            let saddle = self.simple_object_names(saddle);
            self.you_were(report, &format!("stuck to {whose} {saddle}"));
        }
        let legs = self.hero.properties[WOUNDED_LEGS];
        if legs.intrinsic != 0 || !legs.extrinsic.is_empty() {
            let part = crate::monster::body_parts::LEG;
            let leg = match self.hero.steed {
                Some(steed) => self.monsters.monster_body_part(&self.catalog, steed, part),
                None => self.hero.body_part(&self.catalog, part),
            };
            // When mounted, Wounded_legs applies to steed rather than to hero.
            let text = match legs.extrinsic & (LEFT_SIDE | RIGHT_SIDE) {
                LEFT_SIDE => format!("a wounded left {leg}"),
                both if both == LEFT_SIDE | RIGHT_SIDE => format!("wounded {}", plural(leg)),
                _ => format!("a wounded right {leg}"),
            };
            if self.hero.steed.is_none() {
                self.you_had(report, &text);
            } else if let Some(name) = steed_name.filter(|_| self.options.wizard_mode) {
                self.report_fact(report, &capitalized(name), " has ", " had ", &text);
            }
        }
        let timeout = crate::hero::attributes::TIMEOUT;
        if property(self, GLIB) != 0 {
            let what = self.fingers_or_gloves(true);
            let left = self.options.wizard_note(property(self, GLIB) & timeout);
            self.you_had(report, &format!("slippery {what}{left}"));
        }
        if self.hero.fumbling() && (magic || self.knows_cause(FUMBLING)) {
            let why = self.source_of_property(FUMBLING);
            self.report_fact(report, "You ", "fumble", "fumbled", &why);
        }
        if self.hero.sleepy() && (magic || self.knows_cause(SLEEPY)) {
            let why = self.source_of_property(SLEEPY);
            let left = self.options.wizard_note(property(self, SLEEPY) & timeout);
            let how = format!(" asleep uncontrollably{why}{left}");
            self.report_fact(report, "You ", "fall", "fell", &how);
        }
    }

    /// Hunger and encumbrance.
    /// C: insight.c:status_enlightenment()
    fn report_hunger_and_load(&mut self, report: &Report, magic: bool) {
        let over = report.when.is_over();
        // Hunger/nutrition.
        if self.hero.hunger() && (magic || self.knows_cause(HUNGER)) {
            let why = self.source_of_property(HUNGER);
            self.report_fact(
                report,
                "You ",
                "hunger",
                "hungered",
                &format!(" rapidly{why}"),
            );
        }
        // "Satiated" and so on.
        let hunger = crate::interface::status_line::hunger_text(self.hero.hunger_state)
            .trim()
            .to_lowercase();
        let hunger = match hunger.as_str() {
            "" => "not hungry".to_owned(),
            "weak" => "weak from severe hunger".to_owned(),
            faint if faint.starts_with("faint") => format!("{faint} due to starvation"),
            _ => hunger,
        };
        let exactly = |g: &Self, n: i32| {
            if g.options.wizard_mode {
                format!(" <{n}>")
            } else {
                String::new()
            }
        };
        let nutrition = exactly(self, self.hero.nutrition);
        self.you_were(report, &format!("{hunger}{nutrition}"));
        // Encumbrance.
        let load = self.near_capacity();
        let weight = self.inventory_weight();
        let weight = exactly(self, weight);
        let load_text = if load > 0 {
            let name = crate::interface::status_line::encumbrance_text(load).to_lowercase();
            let was = if over { "was" } else { "is" };
            let how = match load {
                1 => "slightly slowed",
                2 => "moderately slowed",
                3 => "very slowed",
                4 => "extremely slowed",
                _ => "not possible",
            };
            format!("{name}{weight}; movement {was} {how}")
        } else {
            format!("unencumbered{weight}")
        };
        self.you_were(report, &load_text);
    }

    /// The monk's suit penalty, and whether the hero wears any armor.
    /// C: insight.c:status_enlightenment()
    fn report_armor(&mut self, report: &Report) {
        let over = report.when.is_over();
        // Unlike ring of increase accuracy's effect, the monk's suit penalty
        // is too blatant to be restricted to magical enlightenment.
        if self.options.instance_flags.tux_penalty
            && !self.hero.is_polymorphed()
            && let Some(suit) = self.hero_extras.worn.body_armor
        {
            let exact = over || self.options.wizard_mode;
            let penalty = combat_bonus("to hit", -self.hero_extras.role.spell_armor, exact);
            let suit = self.armor_simple_name(suit);
            self.you_had(report, &format!("{penalty} due to your {suit}"));
        }
        // Report 'nudity'.
        let w = self.hero_extras.worn;
        let pieces = [
            w.body_armor,
            w.shirt,
            w.cloak,
            w.shield,
            w.gloves,
            w.boots,
            w.helmet,
        ];
        if pieces.iter().all(Option::is_none) {
            if self.hero.roleplay.nudist {
                self.report_fact(report, "You ", "do", "did", " not wear any armor");
            } else {
                self.you_were(report, "not wearing any armor");
            }
        }
    }

    /// C: insight.c:walking_on_water()
    fn walks_on_water(&self) -> bool {
        let hero = self.hero.position;
        !self.hero.underwater
            && !self.hero.levitation()
            && !self.flying()
            && self.hero.water_walking(&self.topology)
            && (self.is_pool(hero.x, hero.y) || self.level.is_lava(hero.x, hero.y))
    }

    /// How the hero hides, or what they mimic.
    /// C: insight.c:youhiding()
    pub(crate) fn hiding_description(&mut self) -> String {
        use crate::monster::creation::{
            APPEARANCE_FURNITURE, APPEARANCE_NOTHING, APPEARANCE_OBJECT,
        };
        let hero = self.hero.position;
        match self.hero.appearance_type {
            APPEARANCE_NOTHING => {}
            APPEARANCE_OBJECT => {
                let what = self
                    .catalog
                    .simple_type_name(&self.hero_extras, ObjectTypeId(self.hero.appearance as i16));
                return format!("mimicking {}", an(&what));
            }
            APPEARANCE_FURNITURE => return "mimicking something".to_owned(),
            _ => return "mimicking someone".to_owned(),
        }
        let you = self.creature_type(Creature::Hero);
        if you.symbol == S_EEL {
            if self.is_pool(hero.x, hero.y) {
                let water = self.water_body_name(hero.x, hero.y);
                return format!("hiding in the {water}");
            }
        } else if you.hides_under() {
            let top = self.level.objects_at[crate::dungeon::level::cell_index(hero.x, hero.y)];
            if let Some(top) = top {
                return format!("hiding underneath {}", self.a_simple_object_name(top));
            }
        } else if you.is_clinger() || self.flying() {
            return format!("hiding on the {}", self.ceiling(hero));
        } else if self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::HOLD_PIT
        {
            let spiked = self
                .level
                .trap_at(hero)
                .is_some_and(|t| i32::from(self.level.traps[t].kind) == SPIKED_PIT);
            let spiked = if spiked { "spiked " } else { "" };
            return format!("hiding in a {spiked}pit");
        } else {
            return format!("hiding on the {}", self.surface(hero.x, hero.y));
        }
        "hiding".to_owned()
    }

    /// What holds the hero.
    /// C: insight.c:trap_predicament()
    pub(super) fn trap_predicament(&mut self, over: bool) -> String {
        match self.hero.trap_type {
            crate::dungeon::trap::HOLD_BURIED_BALL => {
                return "tethered to something buried".to_owned();
            }
            crate::dungeon::trap::HOLD_LAVA => {
                let lava = if over {
                    "lava"
                } else {
                    self.hero
                        .hallucination_liquid(&self.program, &mut self.rng, "lava")
                };
                return format!("sinking into {lava}");
            }
            crate::dungeon::trap::HOLD_IN_FLOOR => {
                let hero = self.hero.position;
                let surface = self.surface(hero.x, hero.y);
                return format!("stuck in {}", self.catalog.the(&mut self.program, surface));
            }
            _ => {}
        }
        match self.level.trap_at(self.hero.position) {
            Some(trap) => {
                let kind = self.level.traps[trap].kind;
                format!("trapped in {}", an(&self.trap_name(kind, false)))
            }
            None => "trapped".to_owned(),
        }
    }

    /// Whether the hero knows that something worn gives them property `p`.
    /// C: insight.c:cause_known()
    fn knows_cause(&self, p: u8) -> bool {
        // Simpler than from_what()/what_gives(); we don't care about artifacts
        // or non-worn items.
        let mask = W_ARMOR | W_AMUL | W_RING | W_TOOL;
        self.objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .map(|o| self.objects.get(o))
            .any(|o| {
                let class = &self.catalog.object_types.types[o.kind.index()];
                o.worn_mask.intersects(mask)
                    && class.property == p
                    && class.name_known
                    && o.description_known
            })
    }

    /// What the hero wields, and how well.
    /// C: insight.c:weapon_insight()
    fn report_weapons(&mut self, report: &Report) {
        let over = report.when.is_over();
        // Report being weaponless; distinguish whether gloves are worn.
        let text = match self.hero_extras.worn.weapon {
            None => self.empty_handed().to_owned(),
            // Two-weaponing implies hands and a weapon or wep-tool (not other
            // odd stuff) in each hand.
            Some(_) if self.hero.two_weapon => "wielding two weapons at once".to_owned(),
            Some(weapon) => {
                let o = self.objects.get(weapon);
                let (kind, quantity, wet) = (o.kind, o.quantity, o.special > 0);
                // Report most weapons by their skill class (so a katana will
                // be described as a long sword, for instance); mattock, hook,
                // and aklys are exceptions.
                let what = match kind {
                    SHIELD_OF_REFLECTION => self.armor_simple_name(weapon),
                    TOWEL if wet => "wet towel".to_owned(),
                    _ => self.objects.weapon_description(&self.catalog, weapon),
                };
                if ["armor", "food", "venom"]
                    .iter()
                    .any(|w| what.eq_ignore_ascii_case(w))
                {
                    format!("wielding some {what}")
                } else if quantity == 1 {
                    format!("wielding {}", an(&what))
                } else {
                    format!("wielding {}", plural(&what))
                }
            }
        };
        self.you_were(report, &text);

        // Skill with current weapon. Might help players who've never noticed
        // #enhance or decided that it was pointless.
        let skill = self
            .objects
            .weapon_type(&self.catalog, self.hero_extras.worn.weapon);
        let ammunition = self
            .hero_extras
            .worn
            .weapon
            .is_some_and(|w| self.objects.is_ammo(&self.catalog, w));
        if skill == P_NONE || ammunition {
            return;
        }
        let level = self.hero.skill_level(skill);
        let has = !matches!(level, P_UNSKILLED | P_SKILLED);
        let how = if level == P_ISRESTRICTED {
            "no".to_owned() // Restricted.
        } else {
            self.hero.skill_level_name(skill).to_lowercase()
        };
        let with = if has { "skill with" } else { "in" };
        let name = self.hero_extras.skill_name(skill);
        let mut text = format!("{how} {with} {name}");
        if self.hero.two_weapon {
            self.report_two_weapon_skill(report, skill, &text);
            return;
        }
        if self.hero.can_advance(&self.options, skill) {
            let enhance = if over {
                "could have enhanced"
            } else {
                "can enhance"
            };
            text.push_str(&format!(" and {enhance} that"));
        }
        if has {
            self.you_had(report, &text);
        } else {
            self.you_were(report, &text);
        }
    }

    /// The skill with two weapons, the first needing `first`, in which the
    /// hero is as `text` tells.
    /// C: insight.c:weapon_insight()
    fn report_two_weapon_skill(&mut self, report: &Report, first: SkillKind, text: &str) {
        let second = self
            .objects
            .weapon_type(&self.catalog, self.hero_extras.worn.swap_weapon);
        let level_name = |g: &Self, skill: SkillKind| g.hero.skill_level_name(skill).to_lowercase();
        let both = self.hero.skill_level(P_TWO_WEAPON_COMBAT);
        let (both, both_name) = if both == P_ISRESTRICTED {
            (P_UNSKILLED, "restricted".to_owned())
        } else {
            (both, level_name(self, P_TWO_WEAPON_COMBAT))
        };
        // Which of the remarks so far the one about the second weapon adds to.
        let (mut also_limited, mut also_limits, mut also_equal) = ("", "", false);
        for skill in [first, second] {
            let is_second = skill == second && first != second;
            let level = self.hero.skill_level(skill);
            let has = level != P_UNSKILLED && level != P_SKILLED;
            let name = self.hero_extras.skill_name(skill);
            match both.cmp(&level) {
                std::cmp::Ordering::Less => {
                    let start = format!("Your skill in {name} ");
                    let end =
                        format!(" {also_limited}limited by being {both_name} with two weapons");
                    self.report_fact(report, &start, "is", "was", &end);
                    also_limited = "also ";
                }
                std::cmp::Ordering::Greater => {
                    let how = if level > P_ISRESTRICTED {
                        format!("being {}", level_name(self, skill))
                    } else {
                        "having no skill".to_owned()
                    };
                    let end = format!(" {also_limits}limited by {how} with {name}");
                    self.report_fact(report, "Your two weapon skill ", "is", "was", &end);
                    also_limits = "also ";
                }
                std::cmp::Ordering::Equal => {
                    let with = if has { "skill with" } else { "in" };
                    let what = if is_second {
                        format!("{} {with} {name} and two weapons", level_name(self, skill))
                    } else {
                        format!("{text} and two weapons")
                    };
                    if also_equal {
                        let (now, past) = if has {
                            ("have", "had")
                        } else {
                            ("are", "were")
                        };
                        self.report_fact(report, "You also ", now, past, &format!(" {what}"));
                    } else if has {
                        self.you_had(report, &what);
                    } else {
                        self.you_were(report, &what);
                    }
                    also_equal = true;
                }
            }
            if first == second {
                break;
            }
        }
        let mut advancing = Vec::new();
        if self.hero.can_advance(&self.options, first) {
            advancing.push(self.hero_extras.skill_name(first));
        }
        if second != first && self.hero.can_advance(&self.options, second) {
            advancing.push(self.hero_extras.skill_name(second));
        }
        if self.hero.can_advance(&self.options, P_TWO_WEAPON_COMBAT) {
            advancing.push("two weapons");
        }
        let which = match advancing[..] {
            [] => return,
            [one] => format!(" skill with {one}"),
            [one, two] => format!(" skills with {one} and also with {two}"),
            _ => format!(
                " skills with {}, and two weapons",
                advancing[..2].join(", ")
            ),
        };
        self.report_fact(report, "You ", "can enhance", "could have enhanced", &which);
    }

    /// What protects the hero's things from damage of kind `damage_type`.
    /// C: insight.c:item_resistance_message()
    fn report_item_protection(&mut self, report: &Report, damage_type: DamageType, what: &str) {
        let Some(chance) = self.item_protection(damage_type) else {
            return;
        };
        let (now, past) = if chance < 99 {
            ("are somewhat", "were somewhat")
        } else {
            ("are", "were")
        };
        let why = self.source_of_item_protection(damage_type);
        let what = format!(" protected from {what}{why}");
        self.report_fact(report, "Your items ", now, past, &what);
    }

    /// The hero's powers.
    /// C: insight.c:attributes_enlightenment()
    fn report_powers(&mut self, report: &Report) {
        let over = report.when.is_over();
        self.report_line(report, "");
        self.report_line(
            report,
            if over {
                "Final Attributes:"
            } else {
                "Attributes:"
            },
        );
        match self.hero.events.hand_of_elbereth {
            1 => self.you_were(report, "the Hand of Elbereth"),
            2 => self.you_were(report, "the Envoy of Balance"),
            3 => self.you_were(report, "the Glory of Arioch"),
            _ => {}
        }
        // Note: piousness 20 matches MIN_QUEST_ALIGN.
        let record = self.hero.alignment.record;
        let piety = match record {
            20.. => "piously aligned",
            14.. => "devoutly aligned",
            9.. => "fervently aligned",
            4.. => "stridently aligned",
            3 => "aligned",
            1.. => "haltingly aligned",
            0 => "nominally aligned",
            -3.. => "strayed",
            -8.. => "sinned",
            _ => "transgressed",
        };
        if record >= 0 {
            self.you_were(report, piety);
        } else {
            self.you_had(report, piety);
        }
        if self.options.wizard_mode {
            self.report_fact(
                report,
                "Your alignment ",
                "is",
                "was",
                &format!(" {record}"),
            );
        }

        self.report_resistances(report);
        self.report_senses(report);
        self.report_appearance_and_behavior(report);
        self.report_transportation(report);
        self.report_physical_attributes(report);
        self.report_shape_changes(report);
        self.report_movement_and_protection(report);
        self.report_luck_and_prayer(report);
        // Named fruit and so on come after this in debugging builds only.
        self.report_deaths(report);
    }

    /// The hero's resistances to troubles.
    /// C: insight.c:attributes_enlightenment()
    /// C: eat.c:temp_resist()
    fn report_resistances(&mut self, report: &Report) {
        if self.hero.properties[INVULNERABLE].intrinsic != 0 {
            self.you_were_by(report, "invulnerable", INVULNERABLE);
        }
        let has = |g: &Game, p: u8| g.hero.has_property(p);
        if has(self, ANTIMAGIC) {
            self.you_were_by(report, "magic-protected", ANTIMAGIC);
        }
        if has(self, FIRE_RES) {
            self.you_were_by(report, "fire resistant", FIRE_RES);
        }
        self.report_item_protection(report, AD_FIRE, "fire");
        if has(self, COLD_RES) {
            self.you_were_by(report, "cold resistant", COLD_RES);
        }
        self.report_item_protection(report, AD_COLD, "cold");
        if has(self, SLEEP_RES) {
            self.you_were_by(report, "sleep resistant", SLEEP_RES);
        }
        if has(self, DISINT_RES) {
            self.you_were_by(report, "disintegration resistant", DISINT_RES);
        }
        self.report_item_protection(report, AD_DISN, "disintegration");
        if has(self, SHOCK_RES) {
            self.you_were_by(report, "shock resistant", SHOCK_RES);
        }
        self.report_item_protection(report, AD_ELEC, "electric shocks");
        if has(self, POISON_RES) {
            self.you_were_by(report, "poison resistant", POISON_RES);
        }
        let briefly = |g: &Game, p: u8| {
            let prop = g.hero.properties[p];
            let timed = prop.intrinsic & crate::hero::attributes::TIMEOUT != 0
                && prop.intrinsic & !crate::hero::attributes::TIMEOUT == 0
                && prop.extrinsic.is_empty();
            if timed { "temporarily " } else { "" }
        };
        if has(self, ACID_RES) {
            let how = briefly(self, ACID_RES);
            self.you_were_by(report, &format!("{how}acid resistant"), ACID_RES);
        }
        self.report_item_protection(report, AD_ACID, "acid");
        if has(self, DRAIN_RES) {
            self.you_were_by(report, "level-drain resistant", DRAIN_RES);
        }
        if self.resists_sickness() {
            self.you_were_by(report, "immune to sickness", SICK_RES);
        }
        if has(self, STONE_RES) {
            let how = briefly(self, STONE_RES);
            self.you_were_by(report, &format!("{how}petrification resistant"), STONE_RES);
        }
        if has(self, HALLUC_RES) {
            self.report_fact_by(
                report,
                ["You ", "resist", "resisted", " hallucinations"],
                HALLUC_RES,
            );
        }
        if self.hero.senses_edibility {
            self.you_could(report, "recognize detrimental food");
        }
    }

    /// The hero's vision and other senses.
    /// C: insight.c:attributes_enlightenment()
    fn report_senses(&mut self, report: &Report) {
        let over = report.when.is_over();
        let has = |g: &Game, p: u8| g.hero.has_property(p);
        let sight = self.hero.properties[BLINDED];
        if (sight.intrinsic != 0 || !sight.extrinsic.is_empty()) && !sight.blocked.is_empty() {
            let why = self.blocker_of_property(BLINDED);
            self.you_could(report, &format!("see{why}")); // Eyes of the Overworld.
        }
        if has(self, BLND_RES) && !self.hero.blind() {
            self.you_were_by(report, "not subject to light-induced blindness", BLND_RES);
        }
        if has(self, SEE_INVIS) {
            if !self.hero.blind() {
                self.report_fact_by(report, ["You ", "see", "saw", " invisible"], SEE_INVIS);
            } else if sight.intrinsic & FROMOUTSIDE == 0 {
                self.report_fact(
                    report,
                    "You ",
                    "will see",
                    "would have seen",
                    " invisible when not blind",
                );
            } else {
                self.report_fact(
                    report,
                    "You ",
                    "would see",
                    "would have seen",
                    " invisible if not blind",
                );
            }
        }
        if has(self, TELEPAT) {
            self.you_were_by(report, "telepathic", TELEPAT);
        }
        if has(self, WARNING) {
            self.you_were_by(report, "warned", WARNING);
        }
        if has(self, WARN_OF_MON) {
            let warned = self.context.action.warning_type.clone();
            if !warned.object.is_empty() {
                let whom = if warned.object.intersects(M2_ORC) {
                    "orcs"
                } else if warned.object.intersects(M2_ELF) {
                    "elves"
                } else if warned.object.intersects(M2_DEMON) {
                    "demons"
                } else {
                    "something"
                };
                let text = format!("aware of the presence of {whom}");
                self.you_were_by(report, &text, WARN_OF_MON);
            }
            if !warned.polymorphed.is_empty() {
                const HUMANS_AND_ELVES: MonsterFlags2 = M2_HUMAN.union(M2_ELF);
                let has = |flag: MonsterFlags2| warned.polymorphed.intersects(flag);
                let whom = if warned.polymorphed.contains(HUMANS_AND_ELVES) {
                    "humans and elves"
                } else if has(M2_HUMAN) {
                    "humans"
                } else if has(M2_ELF) {
                    "elves"
                } else if has(M2_ORC) {
                    "orcs"
                } else if has(M2_DEMON) {
                    "demons"
                } else {
                    "certain monsters"
                };
                self.you_were(report, &format!("aware of the presence of {whom}"));
            }
            if warned.species_index > Species(0) {
                let species = self.catalog.monster_types[warned.species_index.index()];
                let name = plural(species_name_neutral(&species));
                let text = format!("aware of the presence of {name}");
                self.you_were_by(report, &text, WARN_OF_MON);
            }
        }
        if has(self, WARN_UNDEAD) {
            self.you_were_by(report, "warned of undead", WARN_UNDEAD);
        }
        if has(self, SEARCHING) {
            self.you_had_by(report, "automatic searching", SEARCHING);
        }
        if self.hero.clairvoyant() {
            self.you_were_by(report, "clairvoyant", CLAIRVOYANT);
        } else if has(self, CLAIRVOYANT) {
            let why =
                self.blocker_of_property(CLAIRVOYANT)
                    .replacen(" because of ", " if not for ", 1);
            self.report_fact(
                report,
                "You ",
                "could be",
                "could have been",
                &format!(" clairvoyant{why}"),
            );
        }
        if has(self, INFRAVISION) {
            self.you_had_by(report, "infravision", INFRAVISION);
        }
        if has(self, DETECT_MONSTERS) {
            let left =
                self.hero.properties[DETECT_MONSTERS].intrinsic & crate::hero::attributes::TIMEOUT;
            let left = if left == 0 {
                String::new()
            } else {
                self.options.wizard_note(left)
            };
            self.you_were(report, &format!("sensing the presence of monsters{left}"));
        }
        if self.hero.confusing_touch != 0 {
            let hits = match self.hero.confusing_touch {
                _ if over || !self.options.wizard_mode => String::new(),
                1 => " (next hit only)".to_owned(),
                hits => format!(" (next {hits} hits)"),
            };
            self.report_fact(
                report,
                "You ",
                "will confuse",
                "would have confused",
                &format!(" monsters when hitting them{hits}"),
            );
        }
    }

    /// How the hero looks to others and how they behave.
    /// C: insight.c:attributes_enlightenment()
    fn report_appearance_and_behavior(&mut self, report: &Report) {
        let has = |g: &Game, p: u8| g.hero.has_property(p);
        if !self.hero.properties[ADORNED].extrinsic.is_empty() {
            let how = match self.worn_ring_bonus(RIN_ADORNMENT) {
                1.. => "more ",
                0 => "",
                _ => "less ",
            };
            self.you_were_by(report, &format!("{how}charismatic"), ADORNED);
        }
        let invisible = self.hero.invisible();
        if invisible && !has(self, SEE_INVIS) {
            self.you_were_by(report, "invisible", INVIS);
        } else if invisible {
            self.you_were_by(report, "invisible to others", INVIS);
        } else if has(self, INVIS) {
            // Ordinarily "visible" is redundant.
            let why = self.blocker_of_property(INVIS);
            self.you_were(report, &format!("visible{why}"));
        }
        if self.hero.displaced() {
            self.you_were_by(report, "displaced", DISPLACED);
        }
        if self.hero.stealth() {
            self.you_were_by(report, "stealthy", STEALTH);
        } else if has(self, STEALTH) {
            let how = if self.hero.properties[STEALTH].blocked == WornSlots::FROM_OUTSIDE {
                " stealthy if not mounted"
            } else {
                " stealthy"
            };
            self.report_fact(report, "You ", "would be", "would have been", how);
        }
        if has(self, AGGRAVATE_MONSTER) {
            self.report_fact_by(
                report,
                ["You aggravate", "", "d", " monsters"],
                AGGRAVATE_MONSTER,
            );
        }
        if has(self, CONFLICT) {
            self.report_fact_by(report, ["You cause", "", "d", " conflict"], CONFLICT);
        }
    }

    /// The sum of the enchantments of the rings of kind `kind` the hero wears.
    /// C: insight.c:attributes_enlightenment()
    fn worn_ring_bonus(&self, kind: ObjectTypeId) -> i32 {
        [
            self.hero_extras.worn.left_ring,
            self.hero_extras.worn.right_ring,
        ]
        .into_iter()
        .flatten()
        .map(|r| self.objects.get(r))
        .filter(|r| r.kind == kind)
        .map(|r| i32::from(r.special))
        .sum()
    }

    /// How the hero can move about.
    /// C: insight.c:attributes_enlightenment()
    fn report_transportation(&mut self, report: &Report) {
        let has = |g: &Game, p: u8| g.hero.has_property(p);
        if has(self, JUMPING) {
            self.you_could_by(report, "jump", JUMPING);
        }
        if has(self, TELEPORT) {
            self.you_could_by(report, "teleport", TELEPORT);
        }
        if has(self, TELEPORT_CONTROL) {
            self.you_had_by(report, "teleport control", TELEPORT_CONTROL);
        }
        // Actively levitating handled earlier as a status condition.
        let blocked = self.hero.properties[LEVITATION].blocked;
        if !blocked.is_empty() && has(self, LEVITATION) {
            // Levitation is blocked: being trapped, or terrain.
            let trapped = blocked.contains(WornSlots::SPECIAL);
            let terrain = blocked.contains(WornSlots::FROM_OUTSIDE);
            let why = match (trapped, terrain) {
                (true, true) => " if not trapped and if surroundings permitted",
                (true, false) => " if not trapped",
                (false, true) => " if surroundings permitted",
                (false, false) => "",
            };
            self.report_fact(
                report,
                "You ",
                "would levitate",
                "would have levitated",
                why,
            );
        }
        // Actively flying handled earlier as a status condition.
        let blocked = std::mem::take(&mut self.hero.properties[FLYING].blocked);
        let would_fly = !blocked.is_empty() && self.flying();
        self.hero.properties[FLYING].blocked = blocked;
        if would_fly {
            // Wording quibble: for past tense, "hadn't been" would sound
            // better than "weren't".
            let why = if self.hero.levitation() {
                " if you weren't levitating"
            } else if blocked == WornSlots::SPECIAL {
                " if you weren't trapped"
            } else if blocked == WornSlots::FROM_OUTSIDE {
                " if surroundings permitted"
            } else {
                " if circumstances permitted"
            };
            self.report_fact(report, "You ", "would fly", "would have flown", why);
        }
        // Including this might bring attention to the fact that ceiling
        // clinging has inconsistencies...
        if self.creature_type(Creature::Hero).is_clinger() {
            let hero_level = self.hero.level;
            let lid = self.topology.has_ceiling(hero_level);
            if !lid || self.hero.underwater {
                let no_lid = if lid { "" } else { "there was one" };
                let and = if !lid && self.hero.underwater {
                    " and "
                } else {
                    ""
                };
                let water = if self.underwater() {
                    "you weren't underwater"
                } else if self.hero.underwater {
                    "you weren't in the water"
                } else {
                    ""
                };
                let why = format!(" to the ceiling if {no_lid}{and}{water}");
                self.report_fact(report, "You ", "could cling", "could have clung", &why);
            } else {
                self.you_could(report, "cling to the ceiling");
            }
        }
        if self.hero.water_walking(&self.topology) && !self.walks_on_water() {
            self.you_could_by(report, "walk on water", WWALKING);
        }
        // Actively swimming (in water but not under it) handled earlier.
        if self.swimming() && (self.underwater() || !self.hero.underwater) {
            self.you_could_by(report, "swim", SWIMMING);
        }
        if self.hero.breathless(&self.catalog) {
            self.you_could_by(report, "survive without air", MAGICAL_BREATHING);
        } else if self.hero.amphibious(&self.catalog) {
            self.you_could_by(report, "breathe water", MAGICAL_BREATHING);
        }
        if has(self, PASSES_WALLS) {
            self.you_could_by(report, "walk through walls", PASSES_WALLS);
        }
    }

    /// The hero's combat bonuses, protection and spell casting.
    /// C: insight.c:attributes_enlightenment()
    /// C: insight.c:enlght_halfdmg()
    fn report_physical_attributes(&mut self, report: &Report) {
        let over = report.when.is_over();
        let has = |g: &Game, p: u8| g.hero.has_property(p);
        if has(self, REGENERATION) {
            {
                let why = self.source_of_property(REGENERATION);
                self.report_fact(report, "You regenerate", "", "d", &why);
            }
        }
        if has(self, SLOW_DIGESTION) {
            self.you_had_by(report, "slower digestion", SLOW_DIGESTION);
        }
        let exact = over || self.options.wizard_mode;
        let to_hit = i32::from(self.hero.to_hit_bonus);
        if to_hit != 0 {
            let mut text = combat_bonus("to hit", to_hit, exact);
            if self.options.instance_flags.tux_penalty && !self.hero.is_polymorphed() {
                let penalty = self.hero_extras.role.spell_armor;
                let how = if to_hit < 0 {
                    "increasing"
                } else if to_hit < 4 * penalty / 5 {
                    "partly offsetting"
                } else if to_hit < penalty {
                    "nearly offsetting"
                } else {
                    "overcoming"
                };
                text.push_str(&format!(" {how} your suit's penalty"));
            }
            self.you_had(report, &text);
        }
        let damage = i32::from(self.hero.damage_bonus);
        if damage != 0 {
            let text = combat_bonus("damage", damage, exact);
            self.you_had(report, &text);
        }
        if self.hero.spell_protection != 0 || has(self, PROTECTION) {
            let mut protection = self.worn_ring_bonus(RIN_PROTECTION);
            if self
                .hero_extras
                .worn
                .amulet
                .is_some_and(|a| self.objects.get(a).kind == AMULET_OF_GUARDING)
            {
                protection += 2;
            }
            if self.hero.properties[PROTECTION].intrinsic & INTRINSIC != 0 {
                protection += self.hero.divine_protection;
            }
            protection += i32::from(self.hero.spell_protection);
            if protection != 0 {
                let text = combat_bonus("defense", protection, exact);
                self.you_had(report, &text);
            }
        }
        match self.magic_negation(Creature::Hero) {
            ..=0 => {}
            // Magic cancellation factor, conferred by worn armor.
            1 => self.you_were(report, "warded"),
            2 => self.you_were(report, "guarded"),
            _ => self.you_were(report, "protected"),
        }
        for (p, what) in [(HALF_PHDAM, "physical"), (HALF_SPDAM, "spell")] {
            if has(self, p) {
                let how = if exact { "half" } else { "reduced" };
                let why = self.source_of_property(p);
                let text = format!(" {how} {what} damage{why}");
                self.report_fact(report, "You ", "take", "took", &text);
            }
        }
        if self.hero_extras.wears_wet_towel(&self.objects) {
            let text = " reduced poison gas damage";
            self.report_fact(report, "You ", "take", "took", text);
        }
        if self.hero_extras.spell_count() != 0 {
            // Skip if no spells are known yet. Greatly simplified edition of
            // percent_success(spell.c); just metallic armor and robe.
            let metal = self
                .hero_extras
                .worn
                .body_armor
                .is_some_and(|suit| self.objects.is_metallic(&self.catalog, suit));
            let robe = self
                .hero_extras
                .worn
                .cloak
                .is_some_and(|c| self.objects.get(c).kind == ROBE);
            let how = match (metal, robe) {
                (true, true) => " impaired by metallic armor, mitigated by your robe",
                (true, false) => " impaired by metallic armor",
                (false, true) => " enhanced by wearing a robe",
                (false, false) => "",
            };
            if !how.is_empty() {
                self.report_fact(report, "Your spell casting ", "is", "was", how);
            }
        }
    }

    /// Polymorph, lycanthropy and other changes of shape.
    /// C: insight.c:attributes_enlightenment()
    fn report_shape_changes(&mut self, report: &Report) {
        let over = report.when.is_over();
        let has = |g: &Game, p: u8| g.hero.has_property(p);
        if has(self, PROT_FROM_SHAPE_CHANGERS) {
            self.you_were_by(
                report,
                "protected from shape changers",
                PROT_FROM_SHAPE_CHANGERS,
            );
        }
        if self.hero.unchanging() {
            if !self.hero.is_polymorphed() {
                self.you_could_by(report, "not change from your current form", UNCHANGING);
            }
            // Blocked shape changes.
            let what = if self.hero.polymorph() {
                if over {
                    "have polymorphed"
                } else {
                    "polymorph"
                }
            } else if self.hero.lycanthropy >= Species(0) {
                if over {
                    "have changed shape"
                } else {
                    "change shape"
                }
            } else {
                ""
            };
            if !what.is_empty() {
                // Omit from_what(UNCHANGING); too verbose.
                let text = format!("would {what} periodically");
                let why = " if not locked into your current form";
                self.report_fact(report, "You ", &text, &text, why);
            }
        } else if self.hero.polymorph() {
            self.you_were_by(report, "polymorphing periodically", POLYMORPH);
        }
        if has(self, POLYMORPH_CONTROL) {
            self.you_had_by(report, "polymorph control", POLYMORPH_CONTROL);
        }
        let form = self.hero.current_species;
        let lycanthropy = self.hero.lycanthropy;
        if self.hero.is_polymorphed()
            && form != lycanthropy
            // Dying of turning into slime is not worth mentioning again.
            && !(report.when == LookedAt::Dead && form == PM_GREEN_SLIME && !self.hero.unchanging())
        {
            let name = self.hero_form_name_by_current_sex();
            let is_vampire = self.creature_type(Creature::Hero).is_vampire();
            let text = if self.hero.is_shifted_vampire(&self.catalog) && !is_vampire {
                let vampire = &self.catalog.monster_types[self.hero.shapeshifter_species.index()];
                let vampire = crate::monster::names::species_name(vampire, self.flags.female);
                format!("polymorphed into {} in {name} form", an(vampire))
            } else {
                format!("polymorphed into {}", an(name))
            };
            let left = self
                .options
                .wizard_note(self.hero.polymorph_turns_left.into());
            self.you_were(report, &format!("{text}{left}"));
        }
        if self.creature_type(Creature::Hero).lays_eggs() && self.flags.female {
            self.you_could(report, "lay eggs");
        }
        if lycanthropy >= Species(0) {
            let species = self.catalog.monster_types[lycanthropy.index()];
            let name = an(crate::monster::names::species_name(
                &species,
                self.flags.female,
            ));
            let beast = if form == lycanthropy {
                let left = self
                    .options
                    .wizard_note(self.hero.polymorph_turns_left.into());
                format!(" in beast form{left}")
            } else {
                String::new()
            };
            self.you_were(report, &format!("{name}{beast}"));
        }
        if self.hero.unchanging() && self.hero.is_polymorphed() {
            self.you_could_by(report, "not change from your current form", UNCHANGING);
        }
        if self.hero_hates_silver() {
            self.you_were(report, "harmed by silver");
        }
    }

    /// The hero's speed and protection not from armor.
    /// C: insight.c:attributes_enlightenment()
    fn report_movement_and_protection(&mut self, report: &Report) {
        let has = |g: &Game, p: u8| g.hero.has_property(p);
        if self.hero.fast() {
            let how = if self.hero.very_fast() {
                "very fast"
            } else {
                "fast"
            };
            self.you_were_by(report, how, FAST);
        }
        if has(self, REFLECTING) {
            self.you_had_by(report, "reflection", REFLECTING);
        }
        if has(self, FREE_ACTION) {
            self.you_had_by(report, "free action", FREE_ACTION);
        }
        if !self.hero.properties[FIXED_ABIL].extrinsic.is_empty() {
            self.you_had_by(report, "fixed abilities", FIXED_ABIL);
        }
        if has(self, LIFESAVED) {
            self.report_fact(report, "Your life ", "will be", "would have been", " saved");
        }
    }

    /// The hero's luck, their god's anger and whether they can pray.
    /// C: insight.c:attributes_enlightenment()
    fn report_luck_and_prayer(&mut self, report: &Report) {
        let over = report.when.is_over();
        let luck = self.luck();
        if luck != 0 {
            let how = match luck.abs() {
                10.. => "extremely ",
                5.. => "very ",
                _ => "",
            };
            let un = if luck < 0 { "un" } else { "" };
            let exactly = self.options.wizard_note(luck.into());
            self.you_were(report, &format!("{how}{un}lucky{exactly}"));
        } else if self.options.wizard_mode {
            self.report_fact(report, "Your luck ", "is", "was", " zero");
        }
        match self.hero.luck_bonus {
            1.. => self.you_had(report, "extra luck"),
            0 => {}
            _ => self.you_had(report, "reduced luck"),
        }
        if self
            .hero_extras
            .carrying(&self.objects, LUCKSTONE)
            .is_some()
            || self.stone_luck(true) != 0
        {
            let bonus = self.stone_luck(false);
            let text = " not time out for you";
            if bonus <= 0 {
                self.report_fact(report, "Bad luck ", "does", "did", text);
            }
            if bonus >= 0 {
                self.report_fact(report, "Good luck ", "does", "did", text);
            }
        }
        if self.hero.god_anger != 0 {
            let how = match self.hero.god_anger {
                7.. => "extremely ",
                4.. => "very ",
                _ => "",
            };
            let god = self
                .hero_extras
                .alignment_god_name(self.hero.alignment.kind);
            let exactly = self.options.wizard_note(self.hero.god_anger.into());
            self.report_fact(
                report,
                god,
                " is",
                " was",
                &format!(" {how}angry with you{exactly}"),
            );
        } else {
            // We need to suppress this when the game is over, because death
            // can change the value calculated by can_pray().
            if !over {
                let not = if self.hero_can_pray(false) {
                    ""
                } else {
                    "not "
                };
                let timeout = self.options.wizard_note(self.hero.prayer_timeout.into());
                self.you_could(report, &format!("{not}safely pray{timeout}"));
            }
        }
    }

    /// How often the hero has died.
    /// C: insight.c:attributes_enlightenment()
    fn report_deaths(&mut self, report: &Report) {
        let deaths = self.hero.deaths;
        let text = match report.when {
            LookedAt::Dead => {
                if deaths > 1 {
                    let ordinal = nethack_data::support::util::ordinal_suffix(deaths);
                    format!("are dead ({deaths}{ordinal} time!)")
                } else {
                    "are dead".to_owned()
                }
            }
            LookedAt::Playing if deaths == 0 => return,
            LookedAt::Playing => format!("have been killed {}", times(i64::from(deaths))),
            LookedAt::Alive if deaths == 0 => "survived".to_owned(),
            LookedAt::Alive => {
                format!("survived after being killed {}", times(i64::from(deaths)))
            }
        };
        self.report_fact(report, "You ", &text, &text, "");
    }

    /// The `#conduct` command.
    /// C: insight.c:doconduct()
    pub(super) fn conduct_command(&mut self) -> crate::command::CommandResult {
        self.show_conduct(LookedAt::Playing);
        crate::command::CommandResult::OK
    }

    /// Shows the challenges that the hero has kept to, and achievements.
    /// C: insight.c:show_conduct()
    /// C: insight.c:sokoban_in_play()
    pub(crate) fn show_conduct(&mut self, when: LookedAt) {
        let window = self.window.create_window(WindowKind::Menu);
        let report = &Report {
            window,
            in_menu: false,
            when,
        };
        self.report_line(report, "Voluntary challenges:");
        let options = self.hero.roleplay;
        let rerolled = if !options.reroll {
            " Character rerolling was not enabled.".to_owned()
        } else if options.reroll_count == 0 {
            " Your character was not rerolled.".to_owned()
        } else {
            format!(
                " Your character was rerolled {}.",
                times(options.reroll_count)
            )
        };
        self.report_line(report, &rerolled);
        if options.blind {
            self.you_had_been(report, "blind from birth");
        }
        if options.deaf {
            self.you_had_been(report, "deaf from birth");
        }
        // Note: we don't report "you are without possessions" unless the game
        // started with the pauper option set.
        if options.pauper {
            let now = if self.hero_extras.inventory.is_some() {
                "started"
            } else {
                "are"
            };
            let text = " without possessions";
            self.report_fact(report, "You ", now, "started out", text);
        }
        // Nudist is far more than a subset of possessionless, and a much more
        // impressive accomplishment.
        if options.nudist {
            self.you_had_been(report, "faithfully nudist");
        }
        let conduct = self.hero.conduct;
        if conduct.food == 0 {
            self.report_fact(report, "You ", "have gone", "went", " without food");
            // But beverages are okay.
        } else if conduct.unvegan == 0 {
            self.you_did(report, "followed a strict vegan diet");
        } else if conduct.unvegetarian == 0 {
            self.you_had_been(report, "vegetarian");
        }
        if conduct.gnostic == 0 {
            self.you_had_been(report, "an atheist");
        }
        if conduct.weapon_hits == 0 {
            self.you_never(report, "hit with a wielded weapon");
        } else if self.options.wizard_mode {
            let hits = conduct.weapon_hits;
            let s = plural_suffix(hits);
            self.you_did(report, &format!("hit with a wielded weapon {hits} time{s}"));
        }
        if conduct.kills == 0 {
            self.you_had_been(report, "a pacifist");
        }
        if conduct.literate == 0 {
            self.you_had_been(report, "illiterate");
        } else if self.options.wizard_mode {
            let count = conduct.literate;
            let s = plural_suffix(count);
            self.you_did(report, &format!("read items or engraved {count} time{s}"));
        }
        if conduct.pets == 0 {
            self.you_never(report, "had a pet");
        }
        let genocided = self.catalog.count_wiped_out(G_GENOD);
        if genocided == 0 {
            self.you_never(report, "genocided any monsters");
        } else {
            let s = plural_suffix(genocided);
            self.you_did(
                report,
                &format!("genocided {genocided} type{s} of monster{s}"),
            );
        }
        if conduct.polymorphed_objects == 0 {
            self.you_never(report, "polymorphed an object");
        } else if self.options.wizard_mode {
            let count = conduct.polymorphed_objects;
            let s = plural_suffix(count);
            self.you_did(report, &format!("polymorphed {count} item{s}"));
        }
        if conduct.polymorphed_self == 0 {
            self.you_never(report, "changed form");
        } else if self.options.wizard_mode {
            let count = conduct.polymorphed_self;
            let s = plural_suffix(count);
            self.you_did(report, &format!("changed form {count} time{s}"));
        }
        let (wishes, artifacts) = (conduct.wishes, conduct.artifact_wishes);
        if wishes == 0 {
            self.you_did(report, "attempted no wishes");
        } else {
            let plural_es = if wishes > 1 { "es" } else { "" };
            let mut text = format!("attempted {wishes} wish{plural_es}");
            if artifacts != 0 {
                // If wisharti == wishes: 1 wish (for an artifact), 2 wishes
                // (both for artifacts), N wishes (all for artifacts).
                let how = match artifacts {
                    _ if artifacts != wishes => format!("{artifacts} "),
                    3.. => "all ".to_owned(),
                    2 => "both ".to_owned(),
                    _ => String::new(),
                };
                let what = if artifacts == 1 {
                    "an artifact"
                } else {
                    "artifacts"
                };
                text.push_str(&format!(" ({how}for {what})"));
            }
            let failed = conduct.failed_wishes;
            if failed != 0 {
                let plural_es = if failed > 1 { "es" } else { "" };
                text.push_str(&format!(", {failed} failed wish{plural_es}"));
            }
            self.you_did(report, &text);
            if artifacts == 0 {
                let text = " for any artifacts";
                self.report_fact(report, "You ", "have not wished", "did not wish", text);
            }
        }
        // Only report Sokoban conduct if the Sokoban branch has been entered.
        use crate::action::stairs::ACHIEVEMENT_SOKOBAN;
        if self.hero.achievements.contains(&ACHIEVEMENT_SOKOBAN) {
            let cheats = conduct.sokoban_cheats;
            if cheats == 0 {
                self.report_fact(
                    report,
                    "You ",
                    "have not violated",
                    "did not violate",
                    " any of the special Sokoban rules",
                );
            } else {
                let text = format!(" the special Sokoban rules {}", times(cheats));
                self.report_fact(report, "You ", "have violated", "violated", &text);
            }
        }
        self.report_achievements(report);
        self.window.display_window(window, true);
        self.destroy_window(window);
    }

    /// C: insight.c:show_achievements()
    fn report_achievements(&mut self, report: &Report) {
        // Unfortunately we can't show the achievements (at least not all of
        // them) while the game is in progress because it would give away the
        // ID of Mines' End and Sokoban prizes.
        if !(report.when.is_over() || self.options.wizard_mode) {
            return;
        }
        // Ascending comes last and the Amulet, which was delivered then, next to
        // last.
        if self.hero.remove_achievement(ACHIEVEMENT_ASCENDED) {
            if self.hero.remove_achievement(ACHIEVEMENT_AMULET) {
                self.record_achievement(ACHIEVEMENT_AMULET);
            }
            self.record_achievement(ACHIEVEMENT_ASCENDED);
        }
        let achieved: Vec<i8> = self
            .hero
            .achievements
            .iter()
            .copied()
            .take_while(|&a| a != 0)
            .collect();
        if achieved.is_empty() {
            return;
        }
        // C takes a dumplog's window for none, so leaves this out.
        if report.window != WindowId::ERROR {
            self.report_line(report, ""); // Separator.
        }
        let s = plural_suffix(achieved.len() as i64);
        self.report_line(report, &format!("Achievement{s}:"));
        let items = self.hero.special_items;
        for achievement in achieved {
            let (had, plain) = match achievement.unsigned_abs() {
                1 => (Some((items.bell, " the Bell of Opening")), ""),
                2 => (None, "entered Gehennom"),
                3 => (Some((items.menorah, " the Candelabrum of Invocation")), ""),
                4 => (Some((items.book, " the Book of the Dead")), ""),
                5 => (None, "gained access to Moloch's Sanctum"),
                7 => (None, "reached the Elemental Planes"),
                8 => (None, "reached the Astral Plane"),
                10 => (None, "completed the Gnomish Mines"),
                11 => (None, "completed Sokoban"),
                12 => (None, "defeated Medusa"),
                15 => (None, "entered the Gnomish Mines"),
                16 => (None, "entered Minetown"),
                17 => (None, "entered a shop"),
                18 => (None, "entered a temple"),
                19 => (None, "consulted the Oracle of Delphi"),
                20 => (None, "read from a Discworld novel"),
                21 => (None, "entered Sokoban"),
                22 => (None, "entered the Big Room"),
                31 => (
                    None,
                    "learned the tune to open and close the Castle's drawbridge",
                ),
                6 => {
                    let now = if items.amulet {
                        "have"
                    } else {
                        "have obtained"
                    };
                    let past = if self.hero.events.ascended {
                        "delivered"
                    } else if items.amulet {
                        "had"
                    } else {
                        "had obtained"
                    };
                    self.report_fact(report, "You ", now, past, " the Amulet of Yendor");
                    continue;
                }
                13 => {
                    let without = " without being able to see";
                    self.report_fact(report, "You ", "are exploring", "explored", without);
                    continue;
                }
                14 => {
                    self.report_fact(report, "You ", "have gone", "went", " without any armor");
                    continue;
                }
                9 => {
                    // The ultimate achievement...
                    self.report_line(report, " You ascended!");
                    continue;
                }
                rank => {
                    // The first rank achievement is 23.
                    let level = crate::interface::status_line::rank_to_level(i32::from(rank) - 22);
                    let title = self.hero_extras.rank_of(level, achievement < 0);
                    self.you_did(report, &format!("attained the rank of {title}"));
                    continue;
                }
            };
            match had {
                Some((has, what)) => {
                    let (now, past) = if has {
                        ("have", "had")
                    } else {
                        ("have handled", "handled")
                    };
                    self.report_fact(report, "You ", now, past, what);
                }
                None => self.you_did(report, plain),
            }
        }
    }

    /// Asks how to sort a list of creatures; `vanquished`, or wiped out. False
    /// if the player gives up.
    /// C: insight.c:set_vanq_order()
    pub(crate) fn choose_creature_order(&mut self, vanquished: bool) -> bool {
        use sort_order::*;
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        let now = self.flags.vanquished_sort_mode;
        let mut lines = Vec::new();
        for (order, (key, description)) in (0u8..).zip(SORT_ORDERS) {
            // Skip these entries: 'A' and 'C' are there for completeness.
            if matches!(order, ALPHABETICAL | CLASS_HIGH_FIRST)
                || (!vanquished && matches!(order, MOST_FIRST | FEWEST_FIRST))
            {
                continue;
            }
            // Unique monsters can't be genocided so "alphabetically, unique
            // separate" and "alphabetically, unique intermixed" are the same.
            let text = if !vanquished && order == UNIQUE_FIRST {
                "alphabetically"
            } else {
                description
            };
            let flags = if order == now {
                MENU_ITEMFLAGS_SELECTED
            } else {
                MENU_ITEMFLAGS_NONE
            };
            self.add_menu(
                window,
                crate::display::NO_GLYPH,
                key,
                0,
                TextAttribute::NONE.0,
                NO_COLOR,
                text,
                flags,
                true,
            );
            lines.push(order);
        }
        let what = if vanquished {
            "vanquished monster counts (also genocided types)"
        } else {
            "genocided monster types (also vanquished counts)"
        };
        self.window
            .end_menu(window, Some(&format!("Sort order for {what}")));
        let picks = self.select_menu(window, PICK_ONE);
        self.destroy_window(window);
        let Some(picks) = picks else {
            return false;
        };
        let mut chosen = picks.iter().map(|p| lines[p.line]);
        if let Some(first) = chosen.next() {
            // Skip preselected entry if we have more than one item chosen.
            let choice = chosen.next().filter(|_| first == now).unwrap_or(first);
            self.flags.vanquished_sort_mode = choice;
        }
        true
    }

    /// The `#vanquished` command.
    /// C: insight.c:dovanquished()
    pub(super) fn vanquished_command(&mut self) -> crate::command::CommandResult {
        let sorts = std::mem::take(&mut self.options.instance_flags.menu_requested);
        if sorts {
            self.choose_creature_order(true);
        }
        self.list_vanquished(b'y', false);
        crate::command::CommandResult::OK
    }

    /// Lists the creatures that died, if the player wants to, asking
    /// first if `ask`; the answer is `default` unless they give another: true if they want to see nothing more.
    /// C: insight.c:list_vanquished()
    pub(crate) fn list_vanquished(&mut self, default: u8, ask: bool) -> bool {
        use sort_order::*;
        // Get totals first.
        let mut species: Vec<usize> = (0..NUMMONS as usize)
            .filter(|&i| self.catalog.monster_vitals[i].died != 0)
            .collect();
        if species.is_empty() {
            if !self.program.state.game_over {
                self.print_message("No creatures have been vanquished.");
            } else if self.options.instance_flags.in_dumplog {
                self.dump_line("No creatures were vanquished.");
            }
            return false;
        }
        let total: i64 = species
            .iter()
            .map(|&i| i64::from(self.catalog.monster_vitals[i].died))
            .sum();
        let several = species.len() > 1;
        // 'A' menu_requested is handled by the caller.
        let answer = if ask {
            // 'a' in the choices is only offered for two or more.
            let choices = if several { "ynaq" } else { "ynq\x1ba" };
            let query = "Do you want an account of creatures vanquished?";
            let default = if default == b'a' && !several {
                b'y'
            } else {
                default
            };
            self.ask_yes_no_without_menu(query, choices, default)
        } else {
            default
        };
        if answer == b'q' {
            return true;
        }
        if !matches!(answer, b'y' | b'a') {
            return false;
        }
        if answer == b'a' && several && !self.choose_creature_order(true) {
            return false;
        }
        let order = self.flags.vanquished_sort_mode;
        let by_class = several && matches!(order, CLASS_LOW_FIRST | CLASS_HIGH_FIRST);
        let window = self.window.create_window(WindowKind::Menu);
        let put = |g: &mut Game, text: &str| {
            g.window.put_string(window, TextAttribute::NONE, text);
        };
        let dumping = self.options.instance_flags.in_dumplog;
        put(self, "Vanquished creatures:");
        if !dumping {
            put(self, "");
        }
        self.catalog.sort_creatures(&mut species, order);
        let heading = if ask {
            TextAttribute::NONE
        } else {
            TextAttribute(self.options.instance_flags.menu_headings.attribute)
        };
        let (mut last_class, mut after_rider, mut after_unique) = (None, false, false);
        for i in species {
            let t = self.catalog.monster_types[i];
            let died = i64::from(self.catalog.monster_vitals[i].died);
            let rider = t.is_rider();
            if by_class && (last_class != Some(t.symbol) || (after_rider && !rider)) {
                let text = if rider {
                    "Rider".to_owned()
                } else {
                    class_heading(t.symbol)
                };
                after_rider = rider;
                self.window.put_string(window, heading, &text);
                last_class = Some(t.symbol);
            }
            let name = species_name_neutral(&t);
            let text = if self.catalog.is_unique_species(i) {
                after_unique = true;
                let the = if t.type_is_proper_name() { "" } else { "the " };
                let count = if died > 1 {
                    format!(" ({})", times(died))
                } else {
                    String::new()
                };
                format!("{the}{name}{count}")
            } else {
                if order == UNIQUE_FIRST && after_unique {
                    put(self, "");
                    after_unique = false;
                }
                // Trolls or undead might have come back, but we don't keep
                // track of that.
                if died == 1 {
                    an(name)
                } else {
                    format!("{died:3} {}", plural(name))
                }
            };
            // Number of leading spaces to match 3 digit prefix.
            let indent = if text.starts_with("the ") {
                0
            } else if text.starts_with("an ") {
                1
            } else if text.starts_with("a ") {
                2
            } else if !text.as_bytes()[2].is_ascii_digit() {
                4
            } else {
                0
            } + usize::from(by_class);
            put(self, &format!("{}{text}", " ".repeat(indent)));
        }
        if several {
            if !dumping {
                put(self, "");
            }
            put(self, &format!("{total} creatures vanquished."));
        }
        self.window.display_window(window, true);
        self.destroy_window(window);
        false
    }

    /// The `#genocided` command.
    /// C: insight.c:dogenocided()
    pub(super) fn genocided_command(&mut self) -> crate::command::CommandResult {
        let sorts = self.options.instance_flags.menu_requested;
        self.list_wiped_out(if sorts { b'a' } else { b'y' }, false);
        crate::command::CommandResult::OK
    }

    /// Lists the species that are no more, asking first if `ask`; `answer` is
    /// the default: true if the player wants to see nothing more.
    /// C: insight.c:list_genocided()
    /// C: insight.c:num_gone()
    pub(crate) fn list_wiped_out(&mut self, answer: u8, ask: bool) -> bool {
        use sort_order::*;
        let genociding = answer == b'g';
        let answer = if genociding { b'y' } else { answer };
        // Extinct species are only told of when the game is over.
        let both = !genociding
            && (self.program.state.game_over || self.options.wizard_mode || self.flags.explore);
        let genocided = self.catalog.count_wiped_out(G_GENOD);
        let extinct = if both {
            self.catalog.count_wiped_out(G_EXTINCT)
        } else {
            0
        };
        let mask = G_GENOD
            | if both {
                G_EXTINCT
            } else {
                SpeciesStatus::empty()
            };
        let mut species: Vec<usize> = (0..NUMMONS as usize)
            .filter(|&i| {
                !self.catalog.is_unique_species(i)
                    && self.catalog.monster_vitals[i].flags.intersects(mask)
            })
            .collect();
        if species.is_empty() {
            if !self.program.state.game_over {
                let yet = if genociding { " yet" } else { "" };
                self.print_message(&format!("No creatures have been genocided{yet}."));
            } else if self.options.instance_flags.in_dumplog {
                self.dump_line("No species were genocided or became extinct.");
            }
            return false;
        }
        let several = species.len() > 1;
        let answer = if ask {
            let first = if extinct != 0 && genocided == 0 {
                "extinct "
            } else {
                ""
            };
            let last = match (genocided != 0, extinct != 0) {
                (true, true) => " genocided and extinct",
                (true, false) => " genocided",
                _ => "",
            };
            let query = format!("Do you want a list of {first}species{last}?");
            let choices = if several { "ynaq" } else { "ynq\x1ba" };
            self.ask_yes_no_without_menu(&query, choices, answer)
        } else {
            answer
        };
        if answer == b'q' {
            return true;
        }
        if !matches!(answer, b'y' | b'a') {
            return false;
        }
        let mut by_class = false;
        if several {
            if answer == b'a' && !self.choose_creature_order(false) {
                return false;
            }
            let order = match self.flags.vanquished_sort_mode {
                MOST_FIRST | FEWEST_FIRST => ALPHABETICAL,
                order => order,
            };
            self.catalog.sort_creatures(&mut species, order);
            by_class = matches!(order, CLASS_LOW_FIRST | CLASS_HIGH_FIRST);
        }
        let window = self.window.create_window(WindowKind::Menu);
        let put = |g: &mut Game, text: &str| {
            g.window.put_string(window, TextAttribute::NONE, text);
        };
        let title = match (genocided != 0, extinct != 0) {
            (true, true) => "Genocided or extinct species:",
            (true, false) => "Genocided species:",
            _ => "Extinct species:",
        };
        let dumping = self.options.instance_flags.in_dumplog;
        put(self, title);
        if !dumping {
            put(self, "");
        }
        let heading = if ask {
            TextAttribute::NONE
        } else {
            TextAttribute(self.options.instance_flags.menu_headings.attribute)
        };
        let mut last_class = None;
        for i in species {
            let t = self.catalog.monster_types[i];
            if by_class && last_class != Some(t.symbol) {
                let text = class_heading(t.symbol);
                self.window.put_string(window, heading, &text);
                last_class = Some(t.symbol);
            }
            let name = plural(species_name_neutral(&t));
            // "Extinct" is unfortunate terminology.
            let gone = self.catalog.monster_vitals[i].flags & (G_GENOD | G_EXTINCT);
            let how = if gone == G_EXTINCT { " (extinct)" } else { "" };
            put(self, &format!(" {name}{how}"));
        }
        if !dumping {
            put(self, "");
        }
        if genocided > 0 {
            put(self, &format!("{genocided} species genocided."));
        }
        if extinct > 0 {
            put(self, &format!("{extinct} species extinct."));
        }
        self.window.display_window(window, true);
        self.destroy_window(window);
        false
    }
}

/// The heading for the creatures of class `symbol`.
fn class_heading(symbol: i8) -> String {
    let text = DEF_MONSYMS[symbol as usize].explanation;
    capitalized(text.unwrap_or_default().to_owned())
}

impl Clock {
    /// How long the game has been played.
    /// C: insight.c:fmt_elapsed_time()
    fn elapsed_time_text(&self, program: &Program) -> String {
        let mut elapsed = self.play_time.total;
        if !program.state.game_over {
            elapsed += self.now - self.play_time.counted_until;
        }
        let parts = [
            (elapsed / 86_400, "day"),
            (elapsed / 3_600 % 24, "hour"),
            (elapsed / 60 % 60, "minute"),
            (elapsed % 60, "second"),
        ];
        let parts: Vec<String> = parts
            .into_iter()
            .filter(|&(count, _)| count != 0)
            .map(|(count, unit)| {
                let ending = crate::object::names::grammar::plural_suffix(count);
                format!("{count} {unit}{ending}")
            })
            .collect();
        match parts.split_last() {
            None => " none".to_owned(),
            Some((last, [])) => format!(" {last}"),
            Some((last, rest)) => format!(" {} and {last}", rest.join(", ")),
        }
    }
}

impl Hero {
    /// Whether the hero is female when in their own form, which is what names
    /// and pictures their other forms go by.
    /// C macro: you.h:Ugender
    pub(crate) fn own_form_is_female(&self, flags: &Flags) -> bool {
        if self.is_polymorphed() {
            self.own_female
        } else {
            flags.female
        }
    }
}

impl Options {
    /// " (n)", which only a wizard-mode player sees.
    fn wizard_note(&self, n: i64) -> String {
        if self.wizard_mode {
            format!(" ({n})")
        } else {
            String::new()
        }
    }
}

impl Catalog {
    /// Sorts `species` by `order`.
    /// C: insight.c:vanqsort_cmp()
    fn sort_creatures(&self, species: &mut [usize], order: u8) {
        use sort_order::*;
        let unique = |i: usize| self.is_unique_species(i);
        // Lizards, eels and so on follow zombies, in this order.
        let class = |i: usize| -> i32 {
            const PUNCTUATION: [i8; 6] = [S_LIZARD, S_EEL, S_GOLEM, S_GHOST, S_DEMON, S_HUMAN];
            let symbol = self.monster_types[i].symbol;
            match PUNCTUATION.iter().position(|&s| s == symbol) {
                Some(place) if symbol > S_ZOMBIE => i32::from(S_ZOMBIE) + 1 + place as i32,
                _ => i32::from(symbol),
            }
        };
        let name = |i: usize| species_name_neutral(&self.monster_types[i]).to_ascii_lowercase();
        let level = |i: usize| self.monster_types[i].level;
        species.sort_by(|&a, &b| {
            let believed_y = match order {
                DIFFICULTY => self.monster_types[b]
                    .difficulty
                    .cmp(&self.monster_types[a].difficulty),
                UNIQUE_FIRST => unique(b)
                    .cmp(&unique(a))
                    .then_with(|| name(a).cmp(&name(b))),
                ALPHABETICAL => name(a).cmp(&name(b)),
                CLASS_HIGH_FIRST | CLASS_LOW_FIRST => {
                    // Riders are in the same class as major demons, yet
                    // have fewer levels than some of them; put them first.
                    let rider = |i: usize| self.monster_types[i].is_rider();
                    let levels = level(a).cmp(&level(b));
                    class(a).cmp(&class(b)).then(rider(b).cmp(&rider(a))).then(
                        if order == CLASS_HIGH_FIRST {
                            levels.reverse()
                        } else {
                            levels
                        },
                    )
                }
                MOST_FIRST | FEWEST_FIRST => {
                    let died = |i: usize| self.monster_vitals[i].died;
                    let more = died(b).cmp(&died(a));
                    if order == FEWEST_FIRST {
                        more.reverse()
                    } else {
                        more
                    }
                }
                _ => level(b).cmp(&level(a)),
            };
            believed_y.then(a.cmp(&b))
        });
    }

    /// C macro: insight.c:UniqCritterIndx()
    fn is_unique_species(&self, species: usize) -> bool {
        self.monster_types[species]
            .generation_flags
            .intersects(G_UNIQ)
            && species != PM_HIGH_CLERIC.index()
    }

    /// How many kinds of monsters have been wiped out in the way `flag`.
    /// C: insight.c:num_genocides()
    /// C: insight.c:num_extinct()
    pub(crate) fn count_wiped_out(&self, flag: SpeciesStatus) -> i64 {
        (0..NUMMONS as usize)
            .filter(|&i| {
                let gone = self.monster_vitals[i].flags & (G_GENOD | G_EXTINCT);
                if flag == G_GENOD {
                    gone.intersects(G_GENOD)
                } else {
                    !self.is_unique_species(i) && gone == G_EXTINCT
                }
            })
            .count() as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strength_above_eighteen_is_shown_in_parts() {
        assert_eq!(attribute_text(A_STR, 18), "18");
        assert_eq!(attribute_text(A_STR, 23), "18/05");
        assert_eq!(attribute_text(A_STR, 118), "18/100");
        assert_eq!(attribute_text(A_STR, 119), "19");
        assert_eq!(attribute_text(A_DEX, 20), "20");
    }

    #[test]
    fn a_bonus_is_named_by_its_size() {
        assert_eq!(
            combat_bonus("to hit", -5, false),
            "a moderate penalty to hit"
        );
        // Protection counts for two thirds.
        assert_eq!(
            combat_bonus("defense", 5, true),
            "a small defense bonus (+5)"
        );
    }

    /// C's N_times() in insight.c.
    #[test]
    fn counts_are_once_twice_thrice_or_times() {
        for (n, text) in [
            (0, "0 times"),
            (1, "once"),
            (2, "twice"),
            (3, "thrice"),
            (4, "4 times"),
            (-1, "-1 times"),
        ] {
            assert_eq!(times(n), text, "{n}");
        }
    }

    /// C's enlght_combatinc() in insight.c: small to 3, moderate to 6, large
    /// to 12, huge beyond, defense counting two thirds; "no" for none; the
    /// amount in parentheses when the game is over or in wizard mode.
    #[test]
    fn combat_bonuses_are_named_by_size_and_kind() {
        for (what, amount, exact, text) in [
            ("to hit", 0, false, "no bonus to hit"),
            ("to hit", 3, false, "a small bonus to hit"),
            ("to hit", 4, true, "a moderate bonus to hit (+4)"),
            ("damage", 7, false, "a large damage bonus"),
            ("damage", 12, false, "a large damage bonus"),
            ("damage", -13, true, "a huge damage penalty (-13)"),
            ("defense", 1, false, "a small defense bonus"),
            ("defense", 10, false, "a moderate defense bonus"),
            ("defense", -19, false, "a large defense penalty"),
            ("defense", 20, false, "a huge defense bonus"),
            ("damage", 0, true, "no damage bonus (0)"),
        ] {
            assert_eq!(combat_bonus(what, amount, exact), text, "{what} {amount}");
        }
    }

    /// C's fmt_elapsed_time() in insight.c: the days, hours, minutes and
    /// seconds that are not 0, the last two joined by "and"; while the game
    /// goes on, the time since this session's count is added.
    #[test]
    fn play_time_is_told_in_its_units() {
        let program = Program::default();
        for (seconds, text) in [
            (0, " none"),
            (1, " 1 second"),
            (20, " 20 seconds"),
            (960, " 16 minutes"),
            (905, " 15 minutes and 5 seconds"),
            (3660, " 1 hour and 1 minute"),
            (7201, " 2 hours and 1 second"),
            (86_400, " 1 day"),
            (4510, " 1 hour, 15 minutes and 10 seconds"),
            (260_740, " 3 days, 25 minutes and 40 seconds"),
            (93_784, " 1 day, 2 hours, 3 minutes and 4 seconds"),
        ] {
            let clock = Clock {
                play_time: crate::persistence::save::PlayTime {
                    total: seconds,
                    counted_until: 0,
                },
                now: 0,
                ..Clock::default()
            };
            assert_eq!(clock.elapsed_time_text(&program), text, "{seconds}");
        }
        let clock = Clock {
            play_time: crate::persistence::save::PlayTime {
                total: 20,
                counted_until: 40,
            },
            now: 100,
            ..Clock::default()
        };
        assert_eq!(
            clock.elapsed_time_text(&program),
            " 1 minute and 20 seconds"
        );
    }
}
