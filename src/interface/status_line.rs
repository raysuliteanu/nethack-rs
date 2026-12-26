// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from botl.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// NetHack may be freely redistributed.  See license for details.

//! The status lines through the window port (`botl.c`): the values of each
//! status field, which of them changed since the last update, and the
//! `status_update` calls that report them.
//!
//! C: botl.c

pub mod conditions;
mod highlight_menus;
mod highlights;

use std::rc::Rc;

use crate::display::Display;
use crate::dungeon::DungeonTopology;
use crate::flags::Flags;
use crate::game::Options;
use crate::game::{Game, Hero, HeroExtras};
use crate::interface::Interface;
use conditions::ConditionState;
pub(super) use conditions::{CONDITION_COUNT, CONDITIONS};
pub use highlights::ConditionStyles;
use highlights::HighlightRule;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// The fields stay `usize` integers rather than an enum: nearly every use
/// indexes a `[_; MAXBLSTATS]` array or loops over `0..MAXBLSTATS`, and the
/// window interface carries them as an `i32` together with `BL_FLUSH` and
/// `BL_RESET`, so an enum would add a cast at each use and check nothing.
/// C: enum statusfields
pub const BL_RESET: i32 = -2;
pub const BL_FLUSH: i32 = -1;
pub const BL_TITLE: usize = 0;
pub const BL_STR: usize = 1;
pub const BL_DX: usize = 2;
pub const BL_CO: usize = 3;
pub const BL_IN: usize = 4;
pub const BL_WI: usize = 5;
pub const BL_CH: usize = 6;
pub const BL_ALIGN: usize = 7;
pub const BL_SCORE: usize = 8;
pub const BL_CAP: usize = 9;
pub const BL_GOLD: usize = 10;
pub const BL_ENE: usize = 11;
pub const BL_ENEMAX: usize = 12;
pub const BL_XP: usize = 13;
pub const BL_AC: usize = 14;
pub const BL_HD: usize = 15;
pub const BL_TIME: usize = 16;
pub const BL_HUNGER: usize = 17;
pub const BL_HP: usize = 18;
pub const BL_HPMAX: usize = 19;
pub const BL_LEVELDESC: usize = 20;
pub const BL_EXP: usize = 21;
pub const BL_CONDITION: usize = 22;
pub const BL_WEAPON: usize = 23;
pub const BL_ARMOR: usize = 24;
pub const BL_TERRAIN: usize = 25;
pub const BL_VERS: usize = 26;
pub const MAXBLSTATS: usize = 27;

/// C: NO_COLOR
const NO_COLOR: i32 = 8;

/// How a status field's value compares, as `initblstats[]` uses it.
/// C: enum any_types
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StatusValueKind {
    Int,
    Long,
    Str,
    Mask32,
}

/// What is fixed about a status field.
/// C: struct istat_s
struct StatusFieldInfo {
    /// C: fld
    field: usize,
    /// C: fldname
    name: &'static str,
    /// How the window port shows it, with `%s` for the value.
    /// C: fldfmt
    format: &'static str,
    /// C: anytype
    kind: StatusValueKind,
    /// The field that it is a part of, for percentages.
    /// C: idxmax
    whole: Option<usize>,
}

const fn info(
    field: usize,
    name: &'static str,
    format: &'static str,
    kind: StatusValueKind,
    whole: Option<usize>,
) -> StatusFieldInfo {
    StatusFieldInfo {
        field,
        name,
        format,
        kind,
        whole,
    }
}

/// The fields, in the order that they are reported in, each at its own
/// number.
/// C: initblstats[]
const STATUS_FIELDS: [StatusFieldInfo; MAXBLSTATS] = {
    use StatusValueKind::{Int, Long, Mask32, Str};
    [
        info(BL_TITLE, "title", "%s", Str, None),
        info(BL_STR, "strength", " St:%s", Int, None),
        info(BL_DX, "dexterity", " Dx:%s", Int, None),
        info(BL_CO, "constitution", " Co:%s", Int, None),
        info(BL_IN, "intelligence", " In:%s", Int, None),
        info(BL_WI, "wisdom", " Wi:%s", Int, None),
        info(BL_CH, "charisma", " Ch:%s", Int, None),
        info(BL_ALIGN, "alignment", " %s", Str, None),
        info(BL_SCORE, "score", " S:%s", Long, None),
        info(BL_CAP, "carrying-capacity", " %s", Int, None),
        info(BL_GOLD, "gold", " %s", Long, None),
        info(BL_ENE, "power", " Pw:%s", Int, Some(BL_ENEMAX)),
        info(BL_ENEMAX, "power-max", "(%s)", Int, None),
        info(BL_XP, "experience-level", " Xp:%s", Int, Some(BL_XP)),
        info(BL_AC, "armor-class", " AC:%s", Int, None),
        info(BL_HD, "HD", " HD:%s", Int, None),
        info(BL_TIME, "time", " T:%s", Long, None),
        info(BL_HUNGER, "hunger", " %s", Int, None),
        info(BL_HP, "hitpoints", " HP:%s", Int, Some(BL_HPMAX)),
        info(BL_HPMAX, "hitpoints-max", "(%s)", Int, None),
        info(BL_LEVELDESC, "dungeon-level", "%s", Str, None),
        info(BL_EXP, "experience", "/%s", Long, Some(BL_EXP)),
        info(BL_CONDITION, "condition", "%s", Mask32, None),
        info(BL_WEAPON, "weapon", " %s", Str, None),
        info(BL_ARMOR, "armor", " %s", Str, None),
        info(BL_TERRAIN, "terrain", " %s", Str, None),
        info(BL_VERS, "version", " %s", Str, None),
    ]
};

/// What the terrain under the hero is called, by terrain type; then those
/// that `classify_terrain()` tells apart.
/// C: terrain_descr[]
const TERRAIN_NAMES: [&str; 47] = [
    "Stone",
    "Wall",
    "Wall",
    "Wall",
    "Wall",
    "Wall",
    "Wall",
    "Wall",
    "Wall",
    "Wall",
    "Wall",
    "Wall",
    "Portcullis",
    "Tree",
    "Wall",
    "Stone",
    "Pool",
    "Moat",
    "Water",
    "(gap)",
    "Lava",
    "LavaWall",
    "Bars",
    "Doorway",
    "Corridor",
    "Room",
    "Stairs",
    "Ladder",
    "Fountain",
    "Throne",
    "Sink",
    "Grave",
    "Altar",
    "Ice",
    "Bridge",
    "Air",
    "Cloud",
    "",
    "Wall",
    "Floor",
    "Ground",
    "Open-door",
    "Shut-door",
    "Swamp",
    "Submerged",
    "Sea",
    "WaterWall",
];

/// The size of a field's longest text, with C's NUL.
/// C: MAXVALWIDTH
const MAXVALWIDTH: usize = 80;

/// The most bytes of the name that a too long title keeps.
/// C: BOTL_NSIZ
const NAME_LENGTH: usize = 16;

/// What hunger state `state` is called, padded to the same width.
pub(crate) fn hunger_text(state: u32) -> &'static str {
    HU_STAT[state as usize]
}

/// What a load of class `load` is called.
pub(crate) fn encumbrance_text(load: i32) -> &'static str {
    ENC_STAT[load as usize]
}

/// C: enc_stat[], hu_stat[]
const ENC_STAT: [&str; 6] = [
    "",
    "Burdened",
    "Stressed",
    "Strained",
    "Overtaxed",
    "Overloaded",
];
pub(crate) const HU_STAT: [&str; 7] = [
    "Satiated", "        ", "Hungry  ", "Weak    ", "Fainting", "Fainted ", "Starved ",
];

/// One status field's value.
/// C: struct istat_s
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct StatusField {
    /// The numeric value (or mask).
    /// C: a
    value: i64,
    /// Before capping, for hit points, energy and gold.
    /// C: rawval
    raw_value: i64,
    /// The text.
    /// C: val
    text: String,
    /// C: percent_value
    percent: i32,
}

/// The status line's state: C `gb.blstats[2][]`, `gn.now_or_before_idx`,
/// `gu.update_all`, `gb.blinit` and `eval_notify_windowport_field()`'s
/// statics.
#[derive(Clone, Debug, Default)]
pub(crate) struct StatusLines {
    /// C: stats
    fields: [[StatusField; MAXBLSTATS]; 2],
    /// C: now_or_before_idx
    current_index: usize,
    pub(crate) update_all: bool,
    /// C: blinit
    pub(crate) initialized: bool,
    /// C: oldrndencode
    old_random_encoding: i32,
    /// C: oldgoldsym
    old_gold_symbol: u8,
    /// Each field's highlight rules, and the one that applies now.
    /// C: thresholds, hilite_rule
    rules: [Vec<Rc<HighlightRule>>; MAXBLSTATS],
    applied_rules: [Option<Rc<HighlightRule>>; MAXBLSTATS],
    /// The turn when each field's temporary highlight ends, or 0.
    /// C: time
    highlight_ends: [i64; MAXBLSTATS],
    /// The field was reported since `end_highlights()` last looked.
    /// C: chg
    reported: [bool; MAXBLSTATS],
    /// C: gb.bl_hilite_moves
    highlight_turn: i64,
    /// The conditions that each color and attribute is for.
    /// C: gc.cond_hilites[]
    condition_styles: ConditionStyles,
    pub(crate) conditions: ConditionState,
    /// No status updates while a prompt or menu is
    /// up.
    /// C: gb.bot_disabled
    pub(crate) disabled: bool,
}

/// The lowest experience level of rank `rank`.
/// C: botl.c:rank_to_xlev()
pub(crate) fn rank_to_level(rank: i32) -> i32 {
    if rank < 1 {
        1
    } else if rank < 2 {
        3
    } else if rank < 8 {
        rank * 4 - 2
    } else {
        30
    }
}

/// `value` as a percentage of `max`, never 0 for a nonzero `value`.
/// C: botl.c:percentage()
fn percentage(value: i64, max: i64) -> i32 {
    if max == 0 {
        return 0;
    }
    let result = ((100 * value) / max) as i32;
    if result == 0 && value != 0 { 1 } else { result }
}

/// C: botl.c:xlev_to_rank()
pub(crate) fn level_to_rank(experience_level: i32) -> usize {
    if experience_level <= 2 {
        0
    } else if experience_level <= 30 {
        ((experience_level + 2) / 4) as usize
    } else {
        8
    }
}

impl Game {
    /// The strength as the status line shows it.
    /// C: botl.c:get_strength_str()
    fn strength_text(&self) -> String {
        let strength = i32::from(self.current_attribute(A_STR));
        if strength > 18 {
            if strength > crate::hero::attributes::exceptional_strength(100) {
                format!("{:2}", strength - 100)
            } else if strength < crate::hero::attributes::exceptional_strength(100) {
                format!("18/{:02}", strength - 18)
            } else {
                "18/**".to_owned()
            }
        } else {
            strength.to_string()
        }
    }

    /// Sets up the status line and tells the window port.
    /// C: botl.c:status_initialize()
    /// C: botl.c:init_blstats()
    pub fn status_initialize(&mut self, reassessment: bool) {
        if !reassessment {
            assert!(
                !self.interface.status_lines.initialized,
                "2nd status_initialize with full init.; C reports it with impossible()"
            );
            self.interface.status_lines.fields = Default::default();
            self.window.status_init();
            self.interface.status_lines.initialized = true;
        } else {
            if !self.interface.status_lines.initialized {
                crate::end_of_game::game_panic("status 'reassess' before init");
            }
        }
        let polymorphed = self.hero.is_polymorphed();
        for info in &STATUS_FIELDS {
            let format = if info.field == BL_TITLE && self.options.instance_flags.wc2_hitpointbar {
                "%-30.30s"
            } else {
                info.format
            };
            let enabled = self.flags.shows_status_field(info.field, polymorphed);
            self.window
                .enable_status_field(info.field, info.name, format, enabled);
        }
        self.interface.status_lines.update_all = true;
        self.display.state.redraw_status = true;
    }

    /// Updates the status lines, if they can be shown now.
    /// C: botl.c:bot()
    pub(crate) fn update_status_lines(&mut self) {
        if self.interface.status_lines.disabled || !self.program.state.something_worth_saving {
            return;
        }
        if self.hero.hit_points != -1
            && self.options.instance_flags.status_updates
            && !self.program.suppress_map_output(&self.level_generation)
        {
            self.update_status_via_window_port();
        }
        self.display.state.update_status = false;
        self.display.state.redraw_status = false;
        self.display.state.update_status_time = false;
    }

    /// The hero's rank, or what they have turned into.
    /// C: botl.c:do_statusline1()
    fn status_title(&self) -> String {
        if !self.hero.is_polymorphed() {
            return self
                .hero_extras
                .rank_of(self.hero.experience_level, self.flags.female)
                .to_owned();
        }
        let form = self.catalog.monster_types[self.hero.current_species.index()];
        // Capitalize the monster's name.
        let mut start = true;
        crate::monster::names::species_name(&form, self.hero.own_form_is_female(&self.flags))
            .chars()
            .map(|c| {
                let first = std::mem::replace(&mut start, c == ' ');
                if first { c.to_ascii_uppercase() } else { c }
            })
            .collect()
    }

    /// The first status line as one text, which only the dumplog has here: the
    /// window ports ported take each field by itself.
    /// C: botl.c:do_statusline1()
    pub(super) fn first_status_line(&self) -> String {
        let mut name = self.hero_extras.player_name.clone();
        if let Some(first) = name.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        name.truncate(name.floor_char_boundary(NAME_LENGTH));
        let title = self.status_title();
        let width = (self.hero_extras.max_rank_title_length + 15) as usize;
        let named = format!("{name} the {title}  ");
        let alignment = match self.hero.alignment.kind {
            -1 => "Chaotic",
            0 => "Neutral",
            _ => "Lawful",
        };
        format!("{named:<width$}{}  {alignment}", self.attribute_summary())
    }

    /// The hero's six attributes in one text.
    pub(crate) fn attribute_summary(&self) -> String {
        let at = |attribute| self.current_attribute(attribute);
        format!(
            "St:{} Dx:{} Co:{} In:{} Wi:{} Ch:{}",
            self.strength_text(),
            at(A_DEX),
            at(A_CON),
            at(A_INT),
            at(A_WIS),
            at(A_CHA)
        )
    }

    /// The second status line as one text, for the dumplog.
    /// C: botl.c:do_statusline2()
    pub(super) fn second_status_line(&mut self) -> String {
        use crate::action::eat::{SICK_NONVOMITABLE, SICK_VOMITABLE};
        let polymorphed = self.hero.is_polymorphed();
        let place = format!(
            "{}$:{:<2}",
            self.hero.describe_level(&self.topology),
            self.hero_extras
                .money_count(&self.objects)
                .clamp(0, 999_999)
        );
        let most = if polymorphed {
            self.hero.polymorph_max_hit_points
        } else {
            self.hero.max_hit_points
        };
        let health = format!(
            "HP:{}({}) Pw:{}({}) AC:{:<2}",
            self.hero.current_hit_points().clamp(0, 9999),
            most.min(9999),
            self.hero.energy.min(9999),
            self.hero.max_energy.min(9999),
            self.hero.armor_class
        );
        let experience = if polymorphed {
            let form = self.catalog.monster_types[self.hero.current_species.index()];
            format!("HD:{}", form.level)
        } else {
            let level = self.hero.experience_level;
            if self.flags.showexp {
                format!("Xp:{level}/{}", self.hero.experience)
            } else {
                format!("Xp:{level}")
            }
        };
        let time = if self.flags.time {
            format!("T:{}", self.clock.moves)
        } else {
            String::new()
        };
        let version = if self.flags.showvers {
            self.flags.status_version(&self.program, true)
        } else {
            String::new()
        };
        let burden = self.near_capacity();
        // What is worn does not count for these.
        let has = |property: u8| self.hero.properties[property].intrinsic != 0;
        let sick = |kind| has(SICK) && self.hero.sickness_type & kind != 0;
        let hunger = self.hero.hunger_state;
        // The worst ones first.
        let conditions: String = [
            (has(STONED), "Stone"),
            (has(SLIMED), "Slime"),
            (has(STRANGLED), "Strngl"),
            (sick(SICK_VOMITABLE), "FoodPois"),
            (sick(SICK_NONVOMITABLE), "TermIll"),
            (hunger != NOT_HUNGRY, HU_STAT[hunger as usize]),
            (burden > 0, ENC_STAT[burden as usize]),
            (self.hero.blind(), "Blind"),
            (self.hero.deaf(), "Deaf"),
            (self.hero.stunned(), "Stun"),
            (self.hero.confusion(), "Conf"),
            (self.hero.hallucination(), "Hallu"),
            (self.hero.levitation(), "Lev"),
            (self.flying(), "Fly"),
            (self.hero.steed.is_some(), "Ride"),
        ]
        .into_iter()
        .filter(|&(applies, _)| applies)
        .map(|(_, name)| format!(" {name}"))
        .collect();
        second_status_layout([&place, &health, &experience, &time, &conditions, &version])
    }

    /// C: botl.c:bot_via_windowport()
    fn update_status_via_window_port(&mut self) {
        if !self.interface.status_lines.initialized {
            crate::end_of_game::game_panic("bot before init.");
        }
        // The port lays the fields out by options, such as hitpointbar,
        // that may have changed since it last heard.
        self.tell_port_settings();
        let polymorphed = self.hero.is_polymorphed();
        let form = self.catalog.monster_types[self.hero.current_species.index()];
        let index = 1 - self.interface.status_lines.current_index;
        self.interface.status_lines.current_index = index;

        let old = std::mem::take(&mut self.interface.status_lines.fields[index]);
        // What each field's percentage was when it was last worked out.
        let mut stats: [StatusField; MAXBLSTATS] = std::array::from_fn(|field| StatusField {
            percent: old[field].percent,
            ..StatusField::default()
        });
        let mut name = self.hero_extras.player_name.clone();
        if let Some(first) = name.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        let title = self.status_title();
        let mut padded_name = name;
        let len = padded_name.len() + " the ".len() + title.len();
        if len > 30 {
            let i = 30usize.saturating_sub(" the ".len() + title.len());
            let most = i.max(NAME_LENGTH);
            padded_name.truncate(padded_name.floor_char_boundary(most));
        }
        stats[BL_TITLE].text = format!("{:<30}", format!("{padded_name} the {title}"));
        stats[BL_STR].value = i64::from(self.current_attribute(A_STR));
        stats[BL_STR].text = self.strength_text();
        for (field, attribute) in [
            (BL_DX, A_DEX),
            (BL_CO, A_CON),
            (BL_IN, A_INT),
            (BL_WI, A_WIS),
            (BL_CH, A_CHA),
        ] {
            stats[field].value = i64::from(self.current_attribute(attribute));
        }
        stats[BL_ALIGN].text = match self.hero.alignment.kind {
            -1 => "Chaotic",
            0 => "Neutral",
            _ => "Lawful",
        }
        .to_owned();
        let hit_points = self.hero.current_hit_points().max(0);
        let most = if polymorphed {
            self.hero.polymorph_max_hit_points
        } else {
            self.hero.max_hit_points
        };
        stats[BL_HP].raw_value = i64::from(hit_points);
        stats[BL_HP].value = i64::from(hit_points.min(9999));
        stats[BL_HPMAX].raw_value = i64::from(most);
        stats[BL_HPMAX].value = i64::from(most.min(9999));
        stats[BL_LEVELDESC].text = self.hero.describe_level(&self.topology);
        let money = self.hero_extras.money_count(&self.objects).max(0);
        stats[BL_GOLD].raw_value = money;
        stats[BL_GOLD].value = money.min(999_999);
        let gold_symbol = if self.options.instance_flags.in_dumplog
            || self.options.instance_flags.invisible_gold_symbol
        {
            "$".to_owned()
        } else {
            self.context
                .encode_glyph(GOLD_PIECE.0 as i32 + GLYPH_OBJ_OFF)
        };
        stats[BL_GOLD].text = format!("{gold_symbol}:{}", stats[BL_GOLD].value);
        stats[BL_ENE].raw_value = i64::from(self.hero.energy);
        stats[BL_ENE].value = i64::from(self.hero.energy.min(9999));
        stats[BL_ENEMAX].raw_value = i64::from(self.hero.max_energy);
        stats[BL_ENEMAX].value = i64::from(self.hero.max_energy.min(9999));
        stats[BL_AC].value = i64::from(self.hero.armor_class);
        stats[BL_HD].value = if polymorphed {
            i64::from(form.level)
        } else {
            0
        };
        stats[BL_XP].value = i64::from(self.hero.experience_level);
        stats[BL_EXP].value = self.hero.experience;
        stats[BL_TIME].value = self.clock.moves;
        stats[BL_HUNGER].value = i64::from(self.hero.hunger_state);
        stats[BL_HUNGER].text = if self.hero.hunger_state != NOT_HUNGRY {
            HU_STAT[self.hero.hunger_state as usize].to_owned()
        } else {
            String::new()
        };
        let cap = self.near_capacity();
        stats[BL_CAP].value = i64::from(cap);
        stats[BL_CAP].text = ENC_STAT[cap as usize].to_owned();
        stats[BL_VERS].value = i64::from(self.flags.versinfo);
        // C has room for this much, which is the size of another field.
        let mut version = self.flags.status_version(&self.program, false);
        version.truncate(version.floor_char_boundary(19));
        stats[BL_VERS].text = version;
        stats[BL_CONDITION].value = self.condition_mask() as i64;
        if self.flags.weaponstatus {
            stats[BL_WEAPON].text = self.weapon_status();
        }
        if self.flags.armorstatus {
            stats[BL_ARMOR].text = self.armor_status();
        }
        stats[BL_TERRAIN].value = i64::from(UNKNOWN_TERRAIN);
        if self.flags.terrainstatus {
            if self.options.instance_flags.terrain_type == UNKNOWN_TERRAIN {
                self.classify_terrain();
            }
            let terrain = self.options.instance_flags.terrain_type;
            stats[BL_TERRAIN].value = i64::from(terrain);
            stats[BL_TERRAIN].text = TERRAIN_NAMES[terrain as usize].to_owned();
        }
        self.interface.status_lines.fields[index] = stats;
        self.evaluate_and_notify_status(index);
    }

    /// What the hero wields, in a word.
    /// C: botl.c:weapon_status()
    fn weapon_status(&self) -> String {
        let Some(weapon) = self.hero_extras.worn.weapon else {
            let form = &self.catalog.monster_types[self.hero.current_species.index()];
            return if self.hero_extras.worn.gloves.is_some() {
                "Empty-hnd"
            } else if form.humanoid() {
                "Bare-hnds"
            } else {
                "No-weapon"
            }
            .to_owned();
        };
        let mounted = self.hero.steed.is_some();
        let skill = self.objects.weapon_type(&self.catalog, Some(weapon));
        if self.hero.two_weapon {
            let jousts = mounted
                && (skill == P_LANCE
                    || self
                        .objects
                        .weapon_type(&self.catalog, self.hero_extras.worn.swap_weapon)
                        == P_LANCE);
            return if jousts { "Dual+joust" } else { "Dual-weps" }.to_owned();
        }
        let kind = self.objects.get(weapon).kind;
        let what = if mounted && skill == P_LANCE {
            "joust".to_owned()
        } else if kind == AKLYS {
            "aklys".to_owned()
        } else if self.objects.is_sword(&self.catalog, weapon) {
            "sword".to_owned()
        } else {
            match skill {
                P_QUARTERSTAFF => "staff".to_owned(),
                P_MORNING_STAR => "mrng-star".to_owned(),
                P_POLEARMS => "pole".to_owned(),
                P_UNICORN_HORN => "unihorn".to_owned(),
                _ => {
                    let description = self.objects.weapon_description(&self.catalog, weapon);
                    if description.eq_ignore_ascii_case("food") && kind == CREAM_PIE {
                        "pie".to_owned()
                    } else {
                        description
                    }
                }
            }
        };
        let is_weapon = self.objects.get(weapon).class == WEAPON_CLASS
            || self.objects.is_weapon_tool(&self.catalog, weapon);
        let needs_prefix = is_weapon
            && self.objects.bimanual(&self.catalog, weapon)
            && !what.starts_with('2')
            && !what
                .get(..3)
                .is_some_and(|start| start.eq_ignore_ascii_case("two"));
        let prefix = if needs_prefix { "2H-" } else { "" };
        format!(
            "{prefix}{}",
            crate::object::names::grammar::capitalized(what)
        )
        .replace(' ', "-")
    }

    /// What the hero wears: a word for one piece, a letter for each of more.
    /// C: botl.c:armor_status()
    fn armor_status(&mut self) -> String {
        let worn = self.hero_extras.worn;
        let pieces = [
            (worn.gloves, 'G', "Gloves"),
            (worn.cloak, 'C', "Cloak"),
            (worn.body_armor, 'A', "Suit"),
            (worn.shirt, 'U', "Shirt"),
            (worn.helmet, 'H', "Helm"),
            (worn.boots, 'B', "Boots"),
            (worn.shield, 'S', "Shield"),
        ];
        let on: Vec<_> = pieces
            .iter()
            .filter(|(piece, ..)| piece.is_some())
            .collect();
        let mut text = match on[..] {
            [] => "Naked".to_owned(),
            [&(Some(helmet), 'H', _)] => {
                crate::object::names::grammar::capitalized(self.armor_simple_name(helmet))
            }
            [&(_, _, name)] => name.to_owned(),
            _ => on.iter().map(|&&(_, letter, _)| letter).collect(),
        };
        // A hint that the armor protects better from magic.
        let is_kind = |piece: Option<crate::game::ObjectId>, kind| {
            piece.is_some_and(|piece| self.objects.get(piece).kind == kind)
        };
        let is_artifact = |piece: Option<crate::game::ObjectId>, artifact: ArtifactNumber| {
            piece.is_some_and(|piece| {
                ArtifactNumber(i16::from(self.objects.get(piece).artifact)) == artifact
            })
        };
        if is_kind(worn.right_ring, RIN_PROTECTION)
            || is_kind(worn.left_ring, RIN_PROTECTION)
            || is_kind(worn.amulet, AMULET_OF_GUARDING)
            || is_kind(worn.cloak, CLOAK_OF_PROTECTION)
            || is_artifact(worn.helmet, ART_MITRE_OF_HOLINESS)
            || is_artifact(worn.weapon, ART_TSURUGI_OF_MURAMASA)
        {
            text.push('+');
        }
        text
    }

    /// The hero's rank title.
    /// C: botl.c:rank()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn rank(&self) -> &'static str {
        self.hero_extras
            .rank_of(self.hero.experience_level, self.flags.female)
    }

    /// Whether the experience percentage changed enough to pick another
    /// highlight rule.
    /// C: botl.c:exp_percent_changing()
    pub(crate) fn experience_percent_changing(&self) -> bool {
        let lines = &self.interface.status_lines;
        let percent = self.hero.experience_percentage();
        if self.display.state.update_status
            || lines.rules[BL_XP].is_empty()
            || percent == lines.fields[lines.current_index][BL_XP].percent
        {
            return false;
        }
        let level = i64::from(self.hero.experience_level);
        let rule = self.highlight_rule(lines.current_index, BL_XP, level, 0, percent);
        !same_rule(rule.as_ref(), lines.applied_rules[BL_XP].as_ref())
    }

    /// Updates only the turn counter on the status line, when only time
    /// has passed. C also skips this while the status display is
    /// disabled, which nothing ported does.
    /// C: botl.c:timebot()
    pub(crate) fn update_time_status(&mut self) {
        if self.interface.status_lines.disabled {
            return;
        }
        if self.flags.time
            && self.options.instance_flags.status_updates
            && !self.program.suppress_map_output(&self.level_generation)
        {
            self.status_update_time();
        }
        self.display.state.update_status_time = false;
    }

    /// Reports the turn counter, then flushes the status window.
    /// C: botl.c:stat_update_time()
    fn status_update_time(&mut self) {
        let index = self.interface.status_lines.current_index;
        self.interface.status_lines.fields[index][BL_TIME].value = self.clock.moves;
        self.evaluate_status_field(BL_TIME, StatusValueKind::Long, index);
        // Every window port here asks for flushes (C WC2_FLUSH_STATUS).
        self.window
            .status_update(BL_FLUSH, None, 0, 0, NO_COLOR, None);
    }

    /// Sends the fields that changed (all of them after a full redraw)
    /// to the window port, then a reset or flush.
    /// C: botl.c:evaluate_and_notify_windowport()
    fn evaluate_and_notify_status(&mut self, index: usize) {
        let mut updated = 0;
        let polymorphed = self.hero.is_polymorphed();
        for info in &STATUS_FIELDS {
            if self.flags.shows_status_field(info.field, polymorphed)
                && self.evaluate_status_field(info.field, info.kind, index)
            {
                updated += 1;
            }
        }
        // Every window port here asks for both resets and flushes.
        if self.display.state.redraw_status {
            self.window
                .status_update(BL_RESET, None, 0, 0, NO_COLOR, None);
        } else if updated != 0 {
            self.window
                .status_update(BL_FLUSH, None, 0, 0, NO_COLOR, None);
        }
        self.display.state.update_status = false;
        self.display.state.redraw_status = false;
        self.display.state.update_status_time = false;
        self.interface.status_lines.update_all = false;
    }

    /// Reports field `field` if it changed, its temporary highlight ended or
    /// everything is being redrawn.
    /// C: botl.c:eval_notify_windowport_field()
    /// C: botl.c:anything_to_s()
    fn evaluate_status_field(
        &mut self,
        field: usize,
        value_kind: StatusValueKind,
        index: usize,
    ) -> bool {
        let mut change = if self.interface.status_lines.update_all {
            0
        } else {
            self.interface.status_change(field, value_kind, index)
        };
        let lines = &self.interface.status_lines;
        let whole = STATUS_FIELDS[field].whole;
        let mut percent = 0;
        if ((change != 0 || lines.update_all || field == BL_XP)
            && whole.is_some()
            && !lines.rules[field].is_empty())
            || (field == BL_HP && self.options.instance_flags.wc2_hitpointbar)
        {
            let fields = &lines.fields[index];
            percent = match whole {
                Some(BL_EXP) | None => self.hero.experience_percentage(),
                // Only hit points and energy count beyond what is shown.
                Some(whole) if field == BL_HP || field == BL_ENE => {
                    percentage(fields[field].raw_value, fields[whole].raw_value)
                }
                Some(whole) => percentage(fields[field].value, fields[whole].value),
            };
            let before = lines.fields[1 - index][field].percent;
            if percent != before {
                change = if percent < before { -1 } else { 1 };
            }
            self.interface.status_lines.fields[index][field].percent = percent;
        }
        if field == BL_GOLD
            && (self.context.action.random_encoding
                != self.interface.status_lines.old_random_encoding
                || self.interface.status_lines.old_gold_symbol != self.display.gold_symbol())
        {
            self.interface.status_lines.update_all = true;
            self.interface.status_lines.old_random_encoding = self.context.action.random_encoding;
            self.interface.status_lines.old_gold_symbol = self.display.gold_symbol();
        }
        let mut highlight_ended = false;
        if self.interface.status_lines.update_all {
            change = 0;
            self.interface.status_lines.highlight_ends[field] = 0;
        } else if change == 0 && self.interface.status_lines.highlight_ends[field] != 0 {
            highlight_ended = self.interface.highlight_ends_by(
                &self.context,
                field,
                self.interface.status_lines.highlight_turn,
            );
            if highlight_ended {
                self.interface.status_lines.highlight_ends[field] = 0;
            }
        }
        if !(self.interface.status_lines.update_all || change != 0 || highlight_ended) {
            return false;
        }
        // For the fields whose text is not set yet.
        let current = &self.interface.status_lines.fields[index][field];
        let number = current.value;
        let value = match value_kind {
            StatusValueKind::Mask32 => format!("{number:x}"),
            StatusValueKind::Int | StatusValueKind::Long
                if !matches!(field, BL_STR | BL_GOLD | BL_HUNGER | BL_CAP) =>
            {
                number.to_string()
            }
            _ => current.text.clone(),
        };
        let mut color = NO_COLOR;
        let mut styles = None;
        if value_kind == StatusValueKind::Mask32 {
            styles = Some(&self.interface.status_lines.condition_styles);
        } else if change != 0 || !value.is_empty() {
            // The percentage may have changed, but not the level.
            if change == 1 && field == BL_XP {
                change = self.interface.status_change(field, value_kind, index);
            }
            let rule = self.highlight_rule(index, field, number, change, percent);
            color = rule.as_ref().map_or(NO_COLOR, |rule| rule.style);
            self.interface.status_lines.applied_rules[field] = rule;
        }
        self.window
            .status_update(field as i32, Some(&value), change, percent, color, styles);
        self.interface.status_lines.reported[field] = true;
        true
    }
}

impl Options {
    /// Notes whether the gold symbol is a blank, in which case the status
    /// line shows "$" instead.
    /// C: botl.c:check_gold_symbol()
    pub(crate) fn check_gold_symbol(&mut self, display: &Display) {
        self.instance_flags.invisible_gold_symbol = display.gold_symbol() <= b' ';
    }
}

impl Hero {
    /// The hero's level as the status line names it, with a trailing
    /// space (`dflgs` 1).
    /// C: botl.c:describe_level()
    fn describe_level(&self, topology: &DungeonTopology) -> String {
        format!("{} ", topology.level_description(self.level, false))
    }
}

impl DungeonTopology {
    /// What `level` is called, with the name of its dungeon if `with_branch`.
    /// C: botl.c:describe_level()
    pub(crate) fn level_description(
        &self,
        level: crate::dungeon::LevelAddress,
        with_branch: bool,
    ) -> String {
        let depth = self.depth(level);
        let name = &self.dungeon(level).definition.name;
        if self.is_named(level, "knox") {
            return name.clone();
        }
        if self.in_endgame(level) {
            let plane = crate::dungeon::overview::endgame_level_name(depth);
            // Just keep the element.
            return if with_branch {
                plane
            } else {
                plane.replacen("Plane of ", "", 1)
            };
        }
        let text = if self.in_quest(level) {
            format!("Home {}", level.level)
        } else if with_branch {
            format!("level {depth}")
        } else if level.dungeon == self.special_dungeons.tutorial {
            format!("Tutorial:{depth:<2}")
        } else {
            format!("Dlvl:{depth:<2}")
        };
        if with_branch {
            format!("{text}, {}", name).replacen("The ", "the ", 1)
        } else {
            text
        }
    }
}

impl Flags {
    /// Whether the options and the hero's form call for `field`.
    /// C: botl.c:status_initialize()
    /// C: botl.c:evaluate_and_notify_windowport()
    fn shows_status_field(&self, field: usize, polymorphed: bool) -> bool {
        match field {
            BL_SCORE => self.showscore,
            BL_TIME => self.time,
            BL_EXP => self.showexp && !polymorphed,
            BL_XP => !polymorphed,
            BL_HD => polymorphed,
            BL_VERS => self.showvers,
            BL_WEAPON => self.weaponstatus,
            BL_ARMOR => self.armorstatus,
            BL_TERRAIN => self.terrainstatus,
            _ => true,
        }
    }
}

impl Hero {
    /// How far the hero is toward the next experience level, in percent.
    /// C: botl.c:exp_percentage()
    fn experience_percentage(&self) -> i32 {
        if self.experience_level >= 30 {
            return 0;
        }
        let level_start = crate::hero::attributes::experience_for_level(self.experience_level - 1);
        let experience_gained = self.experience - level_start;
        let next_level_experience =
            crate::hero::attributes::experience_for_level(self.experience_level) - level_start;
        if experience_gained == next_level_experience - 1 {
            100
        } else {
            percentage(experience_gained, next_level_experience)
        }
    }
}

impl HeroExtras {
    /// The title of a player monster of type `species` at `level`.
    /// C: botl.c:rank_of()
    pub(crate) fn rank_title_of(&self, level: i32, species: Species, female: bool) -> &'static str {
        let role = nethack_data::tables::ROLES
            .iter()
            .find(|r| r.name.male.is_some() && r.species == species)
            .unwrap_or(&self.role);
        for i in (0..=level_to_rank(level)).rev() {
            if female && let Some(f) = role.rank[i].female {
                return f;
            }
            if let Some(m) = role.rank[i].male {
                return m;
            }
        }
        role.name
            .female
            .filter(|_| female)
            .or(role.name.male)
            .unwrap_or("Player")
    }

    /// The rank title for experience level `level` of the hero's role.
    /// C: botl.c:rank_of()
    /// C: botl.c:xlev_to_rank()
    pub(crate) fn rank_of(&self, level: i32, female: bool) -> &'static str {
        let role = &self.role;
        for i in (0..=level_to_rank(level)).rev() {
            if female && let Some(f) = role.rank[i].female {
                return f;
            }
            if let Some(m) = role.rank[i].male {
                return m;
            }
        }
        if female && let Some(f) = role.name.female {
            f
        } else {
            role.name.male.unwrap_or("Player")
        }
    }
}

impl Interface {
    /// The encumbrance the status line shows.
    /// C: botl.c:stat_cap_indx()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn encumbrance_index(&self) -> i32 {
        self.status_lines.fields[self.status_lines.current_index][BL_CAP].value as i32
    }

    /// The hunger state the status line shows.
    /// C: botl.c:stat_hunger_indx()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn hunger_index(&self) -> i32 {
        self.status_lines.fields[self.status_lines.current_index][BL_HUNGER].value as i32
    }

    /// Ends the status display: the shim's `status_finish` is C's
    /// `genl_status_finish()`, which does nothing; then the fields are
    /// forgotten.
    /// C: botl.c:status_finish()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn status_finish(&mut self) {
        self.status_lines.fields = Default::default();
        self.clear_status_highlights();
    }

    /// How field `field` changed since the last update: up, down or not (0).
    /// C: botl.c:compare_blstats()
    fn status_change(&self, field: usize, value_kind: StatusValueKind, index: usize) -> i32 {
        let current = &self.status_lines.fields[index][field];
        let previous = &self.status_lines.fields[1 - index][field];
        let raw = matches!(field, BL_HP | BL_HPMAX | BL_ENE | BL_ENEMAX | BL_GOLD);
        let (before, now) = if raw {
            (previous.raw_value, current.raw_value)
        } else {
            (previous.value, current.value)
        };
        match value_kind {
            // C means to compare terrain by its number, but finds the version
            // at that place.
            _ if field == BL_VERS => (now - before).signum() as i32,
            StatusValueKind::Int | StatusValueKind::Long => (now - before).signum() as i32,
            StatusValueKind::Str => previous.text.cmp(&current.text) as i32,
            StatusValueKind::Mask32 => i32::from(before != now),
        }
    }
}

impl Display {
    /// The symbol shown for gold.
    /// C: gs.showsyms[COIN_CLASS + SYM_OFF_O]
    fn gold_symbol(&self) -> u8 {
        self.symbols.shown_symbols[crate::display::symbols::SYM_OFF_O + COIN_CLASS as usize]
    }
}

/// C: iflags.terrain_typ when it is not known, MAX_TYPE
pub(crate) const UNKNOWN_TERRAIN: i32 = 37;

/// Whether these are the same rule, not only equal ones.
fn same_rule(first: Option<&Rc<HighlightRule>>, second: Option<&Rc<HighlightRule>>) -> bool {
    match (first, second) {
        (Some(first), Some(second)) => Rc::ptr_eq(first, second),
        (None, None) => true,
        _ => false,
    }
}

/// The second status line from its parts: the place, health, experience,
/// time, conditions (each with a space before it) and version. If they do not
/// all fit across the map, the least important parts go to the end. Every
/// field keeps its separating space when it is empty, as in C.
/// C: botl.c:do_statusline2()
fn second_status_layout(parts: [&str; 6]) -> String {
    use crate::dungeon::level::COLNO;
    let [place, health, experience, time, conditions, version] = parts;
    let width = place.len() + health.len() + conditions.len() + 3;
    let line = if width + experience.len() + time.len() + version.len() < COLNO {
        return format!("{place} {health} {experience} {time} {conditions}{version}");
    } else if width + experience.len() <= COLNO {
        format!("{place} {health} {experience} {conditions} {time}{version}")
    } else if width - 1 <= COLNO {
        format!("{place} {health} {conditions} {experience} {time}{version}")
    } else {
        format!("{health} {conditions} {place} {experience} {time}{version}")
    };
    let line = nethack_data::support::util::collapse_spaces(line.as_bytes());
    String::from_utf8_lossy(&line).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_status_line_keeps_a_space_for_each_missing_field() {
        let parts = ["Dlvl:1 $:0 ", "HP:1(1) Pw:1(1) AC:8 ", "Xp:14", "", "", ""];
        assert_eq!(
            second_status_layout(parts),
            "Dlvl:1 $:0  HP:1(1) Pw:1(1) AC:8  Xp:14  "
        );
        let parts = [
            "Dlvl:1 $:0 ",
            "HP:1(1) Pw:1(1) AC:8 ",
            "Xp:1",
            "T:5",
            " Blind",
            "",
        ];
        assert_eq!(
            second_status_layout(parts),
            "Dlvl:1 $:0  HP:1(1) Pw:1(1) AC:8  Xp:1 T:5  Blind"
        );
    }

    /// C's do_statusline2() in botl.c: when the parts do not fit across the
    /// map, time goes last, then experience, then the place; the line is
    /// then put through mungspaces().
    #[test]
    fn second_status_line_moves_the_least_important_parts_last() {
        let (place, health) = ("P".repeat(30), "H".repeat(30));
        let parts = |place: &str, time, conditions| {
            [place, health.as_str(), "Xp:1", time, conditions, ""].map(str::to_owned)
        };
        let layout =
            |parts: [String; 6]| second_status_layout(parts.each_ref().map(String::as_str));
        // 30 + 30 + 4 + 3 + 6 and the four spaces make 77: all fit.
        assert_eq!(
            layout(parts(&place, "T:5", " Blind")),
            format!("{place} {health} Xp:1 T:5  Blind")
        );
        // With a longer time they make 81: time goes after the conditions.
        assert_eq!(
            layout(parts(&place, "T:12345", " Blind")),
            format!("{place} {health} Xp:1 Blind T:12345")
        );
        // Place, health and conditions fit, experience does not.
        let conditions = " Blind Deaf Stun Conf";
        let short_place = "P".repeat(25);
        assert_eq!(
            layout(parts(&short_place, "T:12345", conditions)),
            format!("{short_place} {health} Blind Deaf Stun Conf Xp:1 T:12345")
        );
        // Not even those: the place goes after the conditions.
        assert_eq!(
            layout(parts(&place, "T:12345", conditions)),
            format!("{health} Blind Deaf Stun Conf {place} Xp:1 T:12345")
        );
    }

    /// C's xlev_to_rank() in botl.c: levels 1 and 2 are rank 0, each four
    /// levels from 3 the next, and 30 is rank 8.
    #[test]
    fn experience_levels_fall_in_ranks() {
        for (level, rank) in [
            (-5, 0),
            (0, 0),
            (1, 0),
            (2, 0),
            (3, 1),
            (5, 1),
            (6, 2),
            (9, 2),
            (10, 3),
            (13, 3),
            (14, 4),
            (29, 7),
            (30, 8),
            (31, 8),
        ] {
            assert_eq!(level_to_rank(level), rank, "level {level}");
        }
    }

    /// C's rank_to_xlev() in botl.c: the lowest level of each rank.
    #[test]
    fn a_rank_starts_at_its_lowest_level() {
        for (rank, level) in [
            (-1, 1),
            (0, 1),
            (1, 3),
            (2, 6),
            (3, 10),
            (7, 26),
            (8, 30),
            (9, 30),
        ] {
            assert_eq!(rank_to_level(rank), level, "rank {rank}");
        }
    }

    /// C's percentage() in botl.c: truncated, 0 when the maximum is 0, and
    /// never 0 for a value that is not.
    #[test]
    fn a_percentage_of_a_nonzero_value_is_never_zero() {
        for (value, max, percent) in [
            (50, 100, 50),
            (999, 1000, 99),
            (100, 100, 100),
            (150, 100, 150),
            (1, 1000, 1),
            (-1, 1000, 1),
            (-50, 100, -50),
            (0, 100, 0),
            (5, 0, 0),
        ] {
            assert_eq!(percentage(value, max), percent, "{value}/{max}");
        }
    }
}
