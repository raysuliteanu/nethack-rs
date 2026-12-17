//! The status lines through the window port (`botl.c`): the values of each
//! status field, which of them changed since the last update, and the
//! `status_update` calls that report them. Status highlighting rules, the
//! hit point bar and the optional fields (score, time, experience points,
//! version, weapon, armor, terrain) are Phase 6.4; they stay off here, as
//! in the oracle's options.
//!
//! C: botl.c

use crate::game::Game;
use crate::tables::ids::*;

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
pub const NO_COLOR: i32 = 8;

/// How a status field's value compares, as `initblstats[]` uses it.
/// C: enum any_types
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StatusValueKind {
    Int,
    Long,
    Str,
    Mask32,
}

/// Each field and its type, in C's order (which is the order fields are
/// reported in).
/// C: initblstats[]
const INITBLSTATS: [(usize, StatusValueKind); MAXBLSTATS] = [
    (BL_TITLE, StatusValueKind::Str),
    (BL_STR, StatusValueKind::Int),
    (BL_DX, StatusValueKind::Int),
    (BL_CO, StatusValueKind::Int),
    (BL_IN, StatusValueKind::Int),
    (BL_WI, StatusValueKind::Int),
    (BL_CH, StatusValueKind::Int),
    (BL_ALIGN, StatusValueKind::Str),
    (BL_SCORE, StatusValueKind::Long),
    (BL_CAP, StatusValueKind::Int),
    (BL_GOLD, StatusValueKind::Long),
    (BL_ENE, StatusValueKind::Int),
    (BL_ENEMAX, StatusValueKind::Int),
    (BL_XP, StatusValueKind::Int),
    (BL_AC, StatusValueKind::Int),
    (BL_HD, StatusValueKind::Int),
    (BL_TIME, StatusValueKind::Long),
    (BL_HUNGER, StatusValueKind::Int),
    (BL_HP, StatusValueKind::Int),
    (BL_HPMAX, StatusValueKind::Int),
    (BL_LEVELDESC, StatusValueKind::Str),
    (BL_EXP, StatusValueKind::Long),
    (BL_CONDITION, StatusValueKind::Mask32),
    (BL_VERS, StatusValueKind::Str),
    (BL_WEAPON, StatusValueKind::Str),
    (BL_ARMOR, StatusValueKind::Str),
    (BL_TERRAIN, StatusValueKind::Str),
];

/// What hunger state `state` is called, padded to the same width.
pub fn hunger_text(state: u32) -> &'static str {
    HU_STAT[state as usize]
}

/// What a load of class `load` is called.
pub fn encumbrance_text(load: i32) -> &'static str {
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
const HU_STAT: [&str; 7] = [
    "Satiated", "        ", "Hungry  ", "Weak    ", "Fainting", "Fainted ", "Starved ",
];

/// Each condition's index, which is also its bit in the condition mask.
/// C: enum blconditions
const BL_BAREH: usize = 0;
const BL_BLIND: usize = 1;
const BL_CONF: usize = 3;
const BL_DEAF: usize = 4;
const BL_FLY: usize = 6;
const BL_FOODPOIS: usize = 7;
const BL_GLOWHANDS: usize = 8;
const BL_GRAB: usize = 9;
const BL_HALLU: usize = 10;
const BL_HELD: usize = 11;
const BL_INLAVA: usize = 13;
const BL_LEV: usize = 14;
const BL_RIDE: usize = 16;
const BL_SLIME: usize = 18;
const BL_STONE: usize = 20;
const BL_STRNGL: usize = 21;
const BL_STUN: usize = 22;
const BL_SUBMERGED: usize = 23;
const BL_TERMILL: usize = 24;
const BL_TETHERED: usize = 25;
const BL_TRAPPED: usize = 26;
const BL_HOLDING: usize = 29;
const CONDITION_COUNT: usize = 30;

/// Whether each condition is shown, at the defaults: the opt-out
/// conditions.
/// C: condtests[].enabled
const CONDTEST_ENABLED: [bool; CONDITION_COUNT] = {
    let mut e = [false; CONDITION_COUNT];
    let opt_out = [
        BL_BLIND,
        BL_CONF,
        BL_DEAF,
        5, /* elf_iron */
        BL_FLY,
        BL_FOODPOIS,
        BL_GRAB,
        BL_HALLU,
        BL_INLAVA,
        BL_LEV,
        BL_RIDE,
        BL_SLIME,
        BL_STONE,
        BL_STRNGL,
        BL_STUN,
        BL_TERMILL,
    ];
    let mut i = 0;
    while i < opt_out.len() {
        e[opt_out[i]] = true;
        i += 1;
    }
    e
};
const _: () = assert!(BL_BAREH == 0 && !CONDTEST_ENABLED[BL_BAREH]);

/// One status field's value, without what highlighting needs.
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
}

/// The status line's state: C `gb.blstats[2][]`, `gn.now_or_before_idx`,
/// `gu.update_all`, `gb.blinit` and `eval_notify_windowport_field()`'s
/// statics.
#[derive(Clone, Debug, Default)]
pub struct StatusLines {
    /// C: stats
    fields: [[StatusField; MAXBLSTATS]; 2],
    /// C: now_or_before_idx
    current_index: usize,
    pub update_all: bool,
    /// C: blinit
    pub initialized: bool,
    /// C: oldrndencode
    old_random_encoding: i32,
    /// C: oldgoldsym
    old_gold_symbol: u8,
    /// No status updates while a prompt or menu is
    /// up.
    /// C: gb.bot_disabled
    pub disabled: bool,
}

/// The lowest experience level of rank `rank`.
/// C: botl.c:rank_to_xlev()
pub fn rank_to_level(rank: i32) -> i32 {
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
pub fn percentage(value: i64, max: i64) -> i32 {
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
    /// The title of a player monster of type `species` at `level`.
    /// C: botl.c:rank_of()
    pub fn rank_title_of(&self, level: i32, species: i16, female: bool) -> &'static str {
        let role = crate::tables::ROLES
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
    pub fn rank_of(&self, level: i32, female: bool) -> &'static str {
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

    /// The strength as the status line shows it.
    /// C: botl.c:get_strength_str()
    fn strength_text(&self) -> String {
        let strength = i32::from(self.current_attribute(A_STR));
        if strength > 18 {
            if strength > crate::attributes::str18(100) {
                format!("{:2}", strength - 100)
            } else if strength < crate::attributes::str18(100) {
                format!("18/{:02}", strength - 18)
            } else {
                "18/**".to_owned()
            }
        } else {
            strength.to_string()
        }
    }

    /// The hero's level as the status line names it, with a trailing
    /// space (`dflgs` 1).
    /// C: botl.c:describe_level()
    pub fn describe_level(&self) -> String {
        format!("{} ", self.level_description(self.hero.level, false))
    }

    /// What `level` is called, with the name of its dungeon if `with_branch`.
    /// C: botl.c:describe_level()
    pub(crate) fn level_description(
        &self,
        level: crate::dungeon::LevelAddress,
        with_branch: bool,
    ) -> String {
        let depth = self.topology.depth(level);
        let name = &self.topology.dungeon(level).definition.name;
        if self.topology.is_named(level, "knox") {
            return name.clone();
        }
        if self.topology.in_endgame(level) {
            let plane = crate::dungeon_overview::endgame_level_name(depth);
            // Just keep the element.
            return if with_branch {
                plane
            } else {
                plane.replacen("Plane of ", "", 1)
            };
        }
        let text = if self.topology.in_quest(level) {
            format!("Home {}", level.level)
        } else if with_branch {
            format!("level {depth}")
        } else if level.dungeon == self.topology.special_dungeons.tutorial {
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

    /// Sets up the status line and tells the window port.
    /// C: botl.c:status_initialize()
    /// C: botl.c:init_blstats()
    pub fn status_initialize(&mut self, reassessment: bool) {
        if !reassessment {
            assert!(
                !self.status_lines.initialized,
                "2nd status_initialize with full init."
            );
            self.status_lines.fields = Default::default();
            self.window.status_init();
            self.status_lines.initialized = true;
        } else {
            assert!(
                self.status_lines.initialized,
                "status 'reassess' before init"
            );
        }
        // C then enables each field (status_enablefield()), which the
        // shim window port does not report.
        self.status_lines.update_all = true;
        self.display_state.redraw_status = true;
    }

    /// Updates the status lines, if they can be shown now.
    /// C: botl.c:bot()
    pub fn update_status_lines(&mut self) {
        if self.status_lines.disabled {
            return;
        }
        if self.hero.hit_points != -1
            && self.instance_flags.status_updates
            && !self.suppress_map_output()
        {
            self.update_status_via_window_port();
        }
        self.display_state.update_status = false;
        self.display_state.redraw_status = false;
        self.display_state.update_status_time = false;
    }

    /// The hero's rank, or what they have turned into.
    /// C: botl.c:do_statusline1()
    fn status_title(&self) -> String {
        if !self.hero_polymorphed() {
            return self
                .rank_of(self.hero.experience_level, self.flags.female)
                .to_owned();
        }
        let form = self.monster_types[self.hero.current_species as usize];
        // Capitalize the monster's name.
        let mut start = true;
        crate::monster_names::species_name(&form, self.hero_own_form_is_female())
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
    pub(crate) fn first_status_line(&self) -> String {
        let mut name = self.player_name.clone();
        if let Some(first) = name.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        name.truncate(name.floor_char_boundary(10)); // C BOTL_NSIZ
        let title = self.status_title();
        let width = (self.max_rank_title_length + 15) as usize;
        let named = format!("{name} the {title}  ");
        let at = |attribute| self.current_attribute(attribute);
        let alignment = match self.hero.alignment.kind {
            -1 => "Chaotic",
            0 => "Neutral",
            _ => "Lawful",
        };
        format!(
            "{named:<width$}St:{} Dx:{} Co:{} In:{} Wi:{} Ch:{}  {alignment}",
            self.strength_text(),
            at(A_DEX),
            at(A_CON),
            at(A_INT),
            at(A_WIS),
            at(A_CHA)
        )
    }

    /// The second status line as one text, for the dumplog. The options that
    /// add to it (`showexp`, `time` and `showvers`) are Phase 11.2.
    /// C: botl.c:do_statusline2()
    pub(crate) fn second_status_line(&mut self) -> String {
        use crate::eat::{SICK_NONVOMITABLE, SICK_VOMITABLE};
        use crate::level::COLNO;
        let polymorphed = self.hero_polymorphed();
        let place = format!(
            "{}$:{:<2}",
            self.describe_level(),
            self.money_count().clamp(0, 999_999)
        );
        let most = if polymorphed {
            self.hero.polymorph_max_hit_points
        } else {
            self.hero.max_hit_points
        };
        let health = format!(
            "HP:{}({}) Pw:{}({}) AC:{:<2}",
            self.current_hit_points().clamp(0, 9999),
            most.min(9999),
            self.hero.energy.min(9999),
            self.hero.max_energy.min(9999),
            self.hero.armor_class
        );
        let experience = if polymorphed {
            let form = self.monster_types[self.hero.current_species as usize];
            format!("HD:{}", form.level)
        } else {
            format!("Xp:{}", self.hero.experience_level)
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
            (self.blind(), "Blind"),
            (self.deaf(), "Deaf"),
            (self.stunned(), "Stun"),
            (self.confusion(), "Conf"),
            (self.hallucination(), "Hallu"),
            (self.levitation(), "Lev"),
            (self.flying(), "Fly"),
            (self.hero.steed.is_some(), "Ride"),
        ]
        .into_iter()
        .filter(|&(applies, _)| applies)
        .map(|(_, name)| format!(" {name}"))
        .collect();
        // If they do not all fit, the least important parts go to the end.
        // The turn counter would go before the conditions.
        let width = place.len() + health.len() + conditions.len() + 3;
        let line = if width + experience.len() < COLNO {
            return format!("{place} {health} {experience}  {conditions}");
        } else if width + experience.len() <= COLNO {
            format!("{place} {health} {experience} {conditions} ")
        } else if width - 1 <= COLNO {
            format!("{place} {health} {conditions} {experience} ")
        } else {
            format!("{health} {conditions} {place} {experience} ")
        };
        let line = crate::util::collapse_spaces(line.as_bytes());
        String::from_utf8_lossy(&line).into_owned()
    }

    /// C: botl.c:bot_via_windowport()
    fn update_status_via_window_port(&mut self) {
        assert!(self.status_lines.initialized, "bot before init.");
        let polymorphed = self.hero_polymorphed();
        let form = self.monster_types[self.hero.current_species as usize];
        let index = 1 - self.status_lines.current_index;
        self.status_lines.current_index = index;

        let mut stats: [StatusField; MAXBLSTATS] = Default::default();
        let mut name = self.player_name.clone();
        if let Some(first) = name.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        let title = self.status_title();
        let mut padded_name = name;
        let len = padded_name.len() + " the ".len() + title.len();
        if len > 30 {
            let i = 30 - (" the ".len() + title.len()) as i32;
            padded_name.truncate(i.max(10) as usize); // C BOTL_NSIZ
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
        let hit_points = self.current_hit_points().max(0);
        let most = if polymorphed {
            self.hero.polymorph_max_hit_points
        } else {
            self.hero.max_hit_points
        };
        stats[BL_HP].raw_value = i64::from(hit_points);
        stats[BL_HP].value = i64::from(hit_points.min(9999));
        stats[BL_HPMAX].raw_value = i64::from(most);
        stats[BL_HPMAX].value = i64::from(most.min(9999));
        stats[BL_LEVELDESC].text = self.describe_level();
        let money = self.money_count().max(0);
        stats[BL_GOLD].raw_value = money;
        stats[BL_GOLD].value = money.min(999_999);
        let gold_symbol =
            if self.instance_flags.in_dumplog || self.instance_flags.invisible_gold_symbol {
                "$".to_owned()
            } else {
                self.encode_glyph(GOLD_PIECE as i32 + GLYPH_OBJ_OFF)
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
        stats[BL_TIME].value = self.moves;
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
        stats[BL_TERRAIN].value = i64::from(crate::level::Terrain::Cloud as u8) + 1; // MAX_TYPE
        stats[BL_CONDITION].value = self.condition_mask() as i64;
        self.status_lines.fields[index] = stats;
        self.evaluate_and_notify_status(index);
    }

    /// The conditions the status line shows, as C's `BL_MASK_*` bits:
    /// those that apply and are enabled (C `condtests[].enabled`, at the
    /// defaults; the options that change them are Phase 11.2).
    /// C: botl.c:bot_via_windowport()
    fn condition_mask(&self) -> u64 {
        // What is worn does not count for these.
        let prop = |p: u8| self.hero.properties[p].intrinsic != 0;
        let mut tests = [false; CONDITION_COUNT];
        if self.hero.trap_turns != 0 {
            let enabled = |c: usize| CONDTEST_ENABLED[c];
            if enabled(BL_INLAVA) {
                tests[BL_INLAVA] = self.hero.trap_type == crate::trap::TT_LAVA;
            }
            if enabled(BL_TETHERED) {
                tests[BL_TETHERED] = self.hero.trap_type == crate::trap::TT_BURIEDBALL;
            }
            if enabled(BL_TRAPPED) {
                tests[BL_TRAPPED] = !tests[BL_INLAVA] && !tests[BL_TETHERED];
            }
        }
        if let Some(stuck) = self.hero.stuck_to {
            if self.hero.swallowed {
                tests[BL_HELD] = CONDTEST_ENABLED[BL_HELD];
            } else if self.hero_polymorphed()
                && self.monster_types[self.hero.current_species as usize].sticks()
            {
                tests[BL_HOLDING] = CONDTEST_ENABLED[BL_HOLDING];
            } else {
                let eel =
                    self.monster_types[self.monsters.get(stuck).species as usize].symbol == S_EEL;
                if CONDTEST_ENABLED[BL_GRAB] {
                    tests[BL_GRAB] = eel;
                }
                if CONDTEST_ENABLED[BL_HELD] {
                    tests[BL_HELD] = !tests[BL_GRAB];
                }
            }
        }
        if prop(SICK) {
            use crate::eat::{SICK_NONVOMITABLE, SICK_VOMITABLE};
            tests[BL_FOODPOIS] = self.hero.sickness_type & SICK_VOMITABLE != 0;
            tests[BL_TERMILL] = self.hero.sickness_type & SICK_NONVOMITABLE != 0;
        }
        tests[BL_BLIND] = self.blind();
        tests[BL_CONF] = prop(CONFUSION);
        tests[BL_DEAF] = self.deaf();
        tests[BL_FLY] = self.flying();
        tests[BL_GLOWHANDS] = self.hero.confusing_touch != 0;
        tests[BL_HALLU] = self.hallucination();
        tests[BL_LEV] = self.levitation();
        tests[BL_RIDE] = self.hero.steed.is_some();
        tests[BL_SLIME] = prop(SLIMED);
        tests[BL_STONE] = prop(STONED);
        tests[BL_STRNGL] = prop(STRANGLED);
        tests[BL_STUN] = prop(STUNNED);
        tests[BL_SUBMERGED] = self.underwater();
        // The opt-in tests (barehanded, icy, slippery, wounded legs, and
        // how the hero is helpless) and the always-false iron test are
        // off.
        let mut mask = 0;
        for (i, &test) in tests.iter().enumerate() {
            if CONDTEST_ENABLED[i] && test {
                mask |= 1u64 << i;
            }
        }
        mask
    }

    /// The symbol shown for gold.
    /// C: gs.showsyms[COIN_CLASS + SYM_OFF_O]
    fn gold_symbol(&self) -> u8 {
        self.symbols.shown_symbols[crate::symbols::SYM_OFF_O + COIN_CLASS as usize]
    }

    /// Notes whether the gold symbol is a blank, in which case the status
    /// line shows "$" instead.
    /// C: botl.c:check_gold_symbol()
    pub fn check_gold_symbol(&mut self) {
        self.instance_flags.invisible_gold_symbol = self.gold_symbol() <= b' ';
    }

    /// The hero's rank title.
    /// C: botl.c:rank()
    pub fn rank(&self) -> &'static str {
        self.rank_of(self.hero.experience_level, self.flags.female)
    }

    /// How far the hero is toward the next experience level, in percent.
    /// C: botl.c:exp_percentage()
    pub fn experience_percentage(&self) -> i32 {
        if self.hero.experience_level >= 30 {
            return 0;
        }
        let level_start = crate::attributes::experience_for_level(self.hero.experience_level - 1);
        let experience_gained = self.hero.experience - level_start;
        let next_level_experience =
            crate::attributes::experience_for_level(self.hero.experience_level) - level_start;
        if experience_gained == next_level_experience - 1 {
            100
        } else {
            percentage(experience_gained, next_level_experience)
        }
    }

    /// Whether the experience percentage changed enough to pick another
    /// highlight rule; with no highlight rules, never.
    /// C: botl.c:exp_percent_changing()
    pub fn experience_percent_changing(&self) -> bool {
        false
    }

    /// The encumbrance the status line shows.
    /// C: botl.c:stat_cap_indx()
    pub fn encumbrance_index(&self) -> i32 {
        self.status_lines.fields[self.status_lines.current_index][BL_CAP].value as i32
    }

    /// The hunger state the status line shows.
    /// C: botl.c:stat_hunger_indx()
    pub fn hunger_index(&self) -> i32 {
        self.status_lines.fields[self.status_lines.current_index][BL_HUNGER].value as i32
    }

    /// Ends the status display: the shim's `status_finish` is C's
    /// `genl_status_finish()`, which does nothing; then the fields are
    /// forgotten.
    /// C: botl.c:status_finish()
    pub fn status_finish(&mut self) {
        self.status_lines.fields = Default::default();
    }

    /// Updates only the turn counter on the status line, when only time
    /// has passed. C also skips this while the status display is
    /// disabled, which nothing ported does.
    /// C: botl.c:timebot()
    pub fn update_time_status(&mut self) {
        if self.status_lines.disabled {
            return;
        }
        if self.flags.time && self.instance_flags.status_updates && !self.suppress_map_output() {
            self.status_update_time();
        }
        self.display_state.update_status_time = false;
    }

    /// Reports the turn counter, then flushes the status window.
    /// C: botl.c:stat_update_time()
    fn status_update_time(&mut self) {
        let index = self.status_lines.current_index;
        self.status_lines.fields[index][BL_TIME].value = self.moves;
        self.evaluate_status_field(BL_TIME, StatusValueKind::Long, index);
        // The shim window port asks for flushes (C WC2_FLUSH_STATUS).
        self.window.status_update(BL_FLUSH, None, 0, 0, NO_COLOR);
    }

    /// Sends the fields that changed (all of them after a full redraw)
    /// to the window port, then a reset or flush.
    /// C: botl.c:evaluate_and_notify_windowport()
    fn evaluate_and_notify_status(&mut self, index: usize) {
        let mut updated = 0;
        let polymorphed = self.hero_polymorphed();
        for (field, value_kind) in INITBLSTATS {
            let f = &self.flags;
            let skip = (field == BL_SCORE && !f.showscore)
                || (field == BL_EXP && !f.showexp)
                || (field == BL_TIME && !f.time)
                || (field == BL_HD && !polymorphed)
                || (matches!(field, BL_XP | BL_EXP) && polymorphed)
                || (field == BL_VERS && !f.showvers)
                || (field == BL_TERRAIN && !f.terrainstatus)
                || (field == BL_WEAPON && !f.weaponstatus)
                || (field == BL_ARMOR && !f.armorstatus);
            if skip {
                continue;
            }
            if self.evaluate_status_field(field, value_kind, index) {
                updated += 1;
            }
        }
        // The shim window port asks for both resets and flushes.
        if self.display_state.redraw_status {
            self.window.status_update(BL_RESET, None, 0, 0, NO_COLOR);
        } else if updated != 0 {
            self.window.status_update(BL_FLUSH, None, 0, 0, NO_COLOR);
        }
        self.display_state.update_status = false;
        self.display_state.redraw_status = false;
        self.display_state.update_status_time = false;
        self.status_lines.update_all = false;
    }

    /// Reports field `field` if it changed or everything is being redrawn.
    /// With no highlighting rules the color is always `NO_COLOR` and the
    /// percentage 0.
    /// C: botl.c:eval_notify_windowport_field()
    /// C: botl.c:compare_blstats()
    fn evaluate_status_field(
        &mut self,
        field: usize,
        value_kind: StatusValueKind,
        index: usize,
    ) -> bool {
        let current = &self.status_lines.fields[index][field];
        let previous = &self.status_lines.fields[1 - index][field];
        let mut change = if self.status_lines.update_all {
            0
        } else {
            let raw = matches!(field, BL_HP | BL_HPMAX | BL_ENE | BL_ENEMAX | BL_GOLD);
            let (a1, a2) = if raw {
                (previous.raw_value, current.raw_value)
            } else {
                (previous.value, current.value)
            };
            match value_kind {
                StatusValueKind::Int | StatusValueKind::Long => (a2 - a1).signum() as i32,
                StatusValueKind::Str => match previous.text.cmp(&current.text) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                },
                StatusValueKind::Mask32 => i32::from(a1 != a2),
            }
        };
        assert!(
            !self.instance_flags.wc2_hitpointbar,
            "the hit point bar is not ported yet"
        );
        if field == BL_GOLD
            && (self.action_context.random_encoding != self.status_lines.old_random_encoding
                || self.status_lines.old_gold_symbol != self.gold_symbol())
        {
            self.status_lines.update_all = true;
            self.status_lines.old_random_encoding = self.action_context.random_encoding;
            self.status_lines.old_gold_symbol = self.gold_symbol();
        }
        if self.status_lines.update_all {
            change = 0;
        }
        if self.status_lines.update_all || change != 0 {
            // For the fields whose text is not set yet.
            let current = &self.status_lines.fields[index][field];
            let value = match value_kind {
                StatusValueKind::Mask32 => format!("{:x}", current.value),
                StatusValueKind::Int | StatusValueKind::Long
                    if !matches!(field, BL_STR | BL_GOLD | BL_HUNGER | BL_CAP) =>
                {
                    current.value.to_string()
                }
                _ => current.text.clone(),
            };
            self.window
                .status_update(field as i32, Some(&value), change, 0, NO_COLOR);
            return true;
        }
        false
    }
}
