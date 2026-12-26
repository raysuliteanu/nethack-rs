// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from botl.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// NetHack may be freely redistributed.  See license for details.

//! Rules for highlighting status fields: reading them, and which applies.
//! C: botl.c

use std::fmt::Write as _;
use std::rc::Rc;

use super::{
    BL_AC, BL_ALIGN, BL_CAP, BL_CH, BL_CONDITION, BL_HP, BL_HUNGER, BL_STR, BL_TITLE,
    CONDITION_COUNT, CONDITIONS, ENC_STAT, MAXBLSTATS, NO_COLOR, STATUS_FIELDS, StatusValueKind,
};
use crate::game::Context;
use crate::game::Game;
use crate::interface::Interface;
use crate::interface::colors::{
    HL_BLINK, HL_BOLD, HL_DIM, HL_INVERSE, HL_ITALIC, HL_NONE, HL_ULINE, HL_UNDEF, color_name,
};
use crate::interface::window::TextAttribute;
use crate::interface::window_helpers::QBUFSZ;
use nethack_data::support::util::{fuzzy_match, leading_integer};

/// How many turns a temporary highlight lasts unless the player says.
pub(super) const HIGHLIGHT_TURNS: i64 = 3;

/// The least number that is not a color.
/// C: CLR_MAX
const COLOR_COUNT: i32 = 16;

/// The conditions, as masks, for each color; and, from `COLOR_COUNT` + 2, for
/// each attribute of `STYLE_ATTRIBUTES`.
/// C: gc.cond_hilites[]
pub type ConditionStyles = [u64; CONDITION_STYLE_COUNT];
/// C: BL_ATTCLR_MAX
pub(in crate::interface) const CONDITION_STYLE_COUNT: usize = COLOR_COUNT as usize + 8;

/// The attributes of highlights.
/// C: enum hlattribs
const STYLE_ATTRIBUTES: [(TextAttribute, i32, &str); 6] = [
    (TextAttribute::BOLD, HL_BOLD, "bold"),
    (TextAttribute::DIM, HL_DIM, "dim"),
    (TextAttribute::ITALIC, HL_ITALIC, "italic"),
    (TextAttribute::ULINE, HL_ULINE, "underline"),
    (TextAttribute::BLINK, HL_BLINK, "blink"),
    (TextAttribute::INVERSE, HL_INVERSE, "inverse"),
];

/// The name of each alignment and hunger state in rules.
pub(super) const ALIGNMENT_NAMES: [&str; 3] = ["chaotic", "neutral", "lawful"];
pub(super) const HUNGER_NAMES: [&str; 7] = [
    "Satiated", "", "Hungry", "Weak", "Fainting", "Fainted", "Starved",
];

/// How a value compares with a rule's.
/// C: enum relationships
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Relation {
    Equal,
    Less,
    LessOrEqual,
    GreaterOrEqual,
    Greater,
}

impl Relation {
    pub(super) fn sign(self) -> &'static str {
        match self {
            Self::Equal => "=",
            Self::Less => "<",
            Self::LessOrEqual => "<=",
            Self::GreaterOrEqual => ">=",
            Self::Greater => ">",
        }
    }

    /// The relation that `text` starts with, if any.
    pub(super) fn from_sign(text: &str) -> Option<Self> {
        [
            Self::LessOrEqual,
            Self::GreaterOrEqual,
            Self::Less,
            Self::Greater,
            Self::Equal,
        ]
        .into_iter()
        .find(|relation| text.starts_with(relation.sign()))
    }
}

/// When a rule applies.
/// C: hilite_s.behavior
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum When {
    /// C: BL_TH_VAL_PERCENTAGE
    Percent(Relation, i32),
    /// C: BL_TH_VAL_ABSOLUTE
    Number(Relation, i64),
    /// For a while after the value goes up (`Greater`), down (`Less`) or
    /// either.
    /// C: BL_TH_UPDOWN
    Changed(Relation),
    /// C: BL_TH_TEXTMATCH
    Text(String),
    /// C: BL_TH_ALWAYS_HILITE
    Always,
    /// C: BL_TH_CRITICALHP
    CriticalHitPoints,
}

/// How to show a status field, and when.
/// C: struct hilite_s
#[derive(Clone, Debug)]
pub(super) struct HighlightRule {
    /// C: fld
    pub(super) field: usize,
    pub(super) when: When,
    /// The color, and 256 times the attributes (`HL_*`).
    /// C: coloridx
    pub(super) style: i32,
}

/// C: fieldids_alias[]
const FIELD_ALIASES: [(&str, usize); 20] = {
    use super::*;
    [
        ("encumbrance", BL_CAP),
        ("experience-points", BL_EXP),
        ("dx", BL_DX),
        ("co", BL_CO),
        ("con", BL_CO),
        ("points", BL_SCORE),
        ("cap", BL_CAP),
        ("pw", BL_ENE),
        ("pw-max", BL_ENEMAX),
        ("xl", BL_XP),
        ("xplvl", BL_XP),
        ("ac", BL_AC),
        ("hit-dice", BL_HD),
        ("turns", BL_TIME),
        ("hp", BL_HP),
        ("hp-max", BL_HPMAX),
        ("dgn", BL_LEVELDESC),
        ("xp", BL_EXP),
        ("exp", BL_EXP),
        ("flags", BL_CONDITION),
    ]
};

/// Names for several conditions at once, by the conditions' short names.
/// C: condition_aliases[]
const CONDITION_ALIASES: [(&str, &[&str]); 6] = [
    ("strangled", &["Strngl"]),
    ("all", &[]),
    (
        "major_troubles",
        &[
            "FoodPois", "Grab", "InLava", "Slime", "Stone", "Strngl", "TermIll",
        ],
    ),
    (
        "minor_troubles",
        &["Blind", "Conf", "Deaf", "Hallu", "Parlyz", "Submrg", "Stun"],
    ),
    ("movement", &["Lev", "Fly", "Ride"]),
    (
        "opt_in",
        &[
            "Bare", "Busy", "Glow", "Held", "Icy", "Parlyz", "Zzz", "Slip", "Submrg", "Teth",
            "Trap", "Out", "WLegs", "UHold",
        ],
    ),
];

fn same_name(first: &str, second: &str) -> bool {
    fuzzy_match(first.as_bytes(), second.as_bytes(), b" -_", true)
}

fn starts_with_name(text: &str, start: &str) -> bool {
    text.get(..start.len())
        .is_some_and(|text| text.eq_ignore_ascii_case(start))
}

/// The field that `name` names, if only one.
/// C: botl.c:fldname_to_bl_indx()
fn field_by_name(name: &str) -> Option<usize> {
    if name.is_empty() {
        return None;
    }
    let only = |found: Vec<usize>| (found.len() == 1).then(|| found[0]);
    let fields = || STATUS_FIELDS.iter();
    let exact: Vec<_> = fields()
        .filter(|info| same_name(info.name, name))
        .map(|info| info.field)
        .collect();
    if !exact.is_empty() {
        return only(exact);
    }
    let aliases: Vec<_> = FIELD_ALIASES
        .iter()
        .filter(|(alias, _)| same_name(alias, name))
        .map(|&(_, field)| field)
        .collect();
    if !aliases.is_empty() {
        return only(aliases);
    }
    only(
        fields()
            .filter(|info| starts_with_name(info.name, name))
            .map(|info| info.field)
            .collect(),
    )
}

/// The mask of the conditions that an alias stands for.
fn alias_mask(names: &[&str]) -> u64 {
    (0..CONDITION_COUNT)
        .filter(|&at| names.is_empty() || names.contains(&CONDITIONS[at].names[0]))
        .fold(0, |mask, at| mask | 1 << at)
}

/// What conditions `mask` are called in a rule.
/// C: botl.c:conditionbitmask2str()
pub(super) fn condition_names(mask: u64) -> String {
    // The first alias is for one condition, whose own name does.
    let alias = CONDITION_ALIASES[1..]
        .iter()
        .rfind(|(_, names)| alias_mask(names) == mask);
    if let Some((alias, _)) = alias {
        return (*alias).to_owned();
    }
    let names: Vec<&str> = (0..CONDITION_COUNT)
        .filter(|at| mask & 1 << at != 0)
        .map(|at| CONDITIONS[at].names[0])
        .collect();
    names.join("+")
}

/// The conditions that `name` names, or 0.
/// C: botl.c:match_str2conditionbitmask()
fn condition_mask_for_name(name: &str) -> u64 {
    if name.is_empty() {
        return 0;
    }
    let exact = (0..CONDITION_COUNT)
        .filter(|&at| same_name(CONDITIONS[at].names[0], name))
        .fold(0, |mask, at| mask | 1 << at);
    if exact != 0 {
        return exact;
    }
    let of_aliases = |is_named: &dyn Fn(&str) -> bool| {
        CONDITION_ALIASES
            .iter()
            .filter(|(alias, _)| is_named(alias))
            .fold(0, |mask, (_, names)| mask | alias_mask(names))
    };
    match of_aliases(&|alias| same_name(alias, name)) {
        0 => of_aliases(&|alias| starts_with_name(alias, name)),
        mask => mask,
    }
}

/// Splits `text` at each "+" and "&". `None` if there are too many parts.
/// C: botl.c:splitsubfields()
fn split_parts(text: &str) -> Option<Vec<&str>> {
    const MOST: usize = 16;
    let mut parts: Vec<&str> = text.split(['+', '&']).collect();
    if parts.len() > 1 {
        if parts.len() >= MOST {
            return None;
        }
        if parts.last() == Some(&"") {
            parts.pop();
        }
    }
    Some(parts)
}

/// Whether `text` is a number, perhaps after a relation and before "%".
/// C: botl.c:is_ltgt_percentnumber()
fn is_threshold(text: &str) -> bool {
    let text = text.strip_prefix(['<', '>']).unwrap_or(text);
    let text = text.strip_prefix('=').unwrap_or(text);
    let text = text.strip_prefix(['-', '+']).unwrap_or(text);
    let text = text.strip_suffix('%').unwrap_or(text);
    !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit())
}

/// The number in `text` as C reads one for a field of kind `kind`.
/// C: botl.c:s_to_anything()
pub(super) fn field_number(text: &str, kind: StatusValueKind) -> i64 {
    if kind != StatusValueKind::Long {
        return i64::from(leading_integer(text));
    }
    let text = text.trim_start();
    let digits = text.trim_start_matches(['-', '+']);
    let value = digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0i64, |value, c| {
            value.saturating_mul(10).saturating_add(i64::from(c - b'0'))
        });
    if text.starts_with('-') { -value } else { value }
}

/// Whether the text of a title rule is for a hero who is polymorphed.
/// C: botl.c:noneoftheabove()
fn is_for_other_titles(text: &str) -> bool {
    let is =
        |other: &str, ignored: &[u8]| fuzzy_match(text.as_bytes(), other.as_bytes(), ignored, true);
    is("none of the above", b"\" -_")
        || is("(polymorphed)", b"\"()")
        || is("none of the above (polymorphed)", b"\" -_()")
}

/// The names of highlight attributes `attributes`, or `None` if there are
/// none.
/// C: botl.c:hlattr2attrname()
fn attribute_names(attributes: i32) -> Option<String> {
    if attributes == HL_UNDEF {
        return None;
    }
    if attributes == HL_NONE {
        return Some("normal".to_owned());
    }
    let names: Vec<&str> = STYLE_ATTRIBUTES
        .iter()
        .filter(|(_, bit, _)| attributes & bit != 0)
        .map(|&(.., name)| name)
        .collect();
    Some(names.join("+"))
}

/// A color and highlight attributes as a rule has them.
/// C: botl.c:split_clridx()
pub(super) fn style_text(style: i32) -> String {
    let mut text = color_name(style & 0xff).replace(' ', "-");
    if let Some(names) = attribute_names(style >> 8 & 0xff) {
        let _ = write!(text, "&{names}");
    }
    text
}

impl HighlightRule {
    /// The rule as an option has it.
    /// C: botl.c:status_hilite2str()
    pub(super) fn text(&self) -> String {
        let when = match &self.when {
            When::Percent(relation, number) => format!("{}{number}%", relation.sign()),
            // Only 32 bits, as in C.
            When::Number(relation, number) => format!("{}{}", relation.sign(), *number as i32),
            When::Changed(Relation::Less) => "down".to_owned(),
            When::Changed(Relation::Greater) => "up".to_owned(),
            When::Changed(_) => "changed".to_owned(),
            When::Text(text) => text.clone(),
            When::Always => "always".to_owned(),
            When::CriticalHitPoints => "criticalhp".to_owned(),
        };
        let name = STATUS_FIELDS[self.field].name;
        format!("{name}/{when}/{}", style_text(self.style))
    }
}

/// A rule's text in the list of all rules, and what it is for.
/// C: struct _status_hilite_line_str
pub(super) struct HighlightLine {
    pub(super) field: usize,
    /// `None` for conditions.
    pub(super) rule: Option<Rc<HighlightRule>>,
    /// C: mask
    pub(super) conditions: u64,
    pub(super) text: String,
}

/// The best of the thresholds that a value meets.
struct BestThreshold {
    exact: bool,
    least: i64,
    most: i64,
}

impl BestThreshold {
    /// Whether the value `value` meets the threshold `relation` `number`
    /// better than those before.
    fn improves(&mut self, value: i64, relation: Relation, number: i64) -> bool {
        if relation == Relation::Equal && value == number {
            self.exact = true;
            return true;
        }
        if self.exact {
            return false;
        }
        match relation {
            Relation::Less if value < number && number <= self.least => self.least = number,
            Relation::LessOrEqual if value <= number && number <= self.least => {
                self.least = number;
            }
            Relation::Greater if value > number && number >= self.most => self.most = number,
            Relation::GreaterOrEqual if value >= number && number >= self.most => {
                self.most = number;
            }
            _ => return false,
        }
        true
    }
}

impl Game {
    /// The rule for field `field` in the values at `index`, when its number is
    /// `value`, it changed by `change` and is `percent` of what it can be.
    /// C: botl.c:get_hilite()
    pub(super) fn highlight_rule(
        &self,
        index: usize,
        field: usize,
        value: i64,
        change: i32,
        percent: i32,
    ) -> Option<Rc<HighlightRule>> {
        // LARGEST_INT, for fields of type int
        let widest = if STATUS_FIELDS[field].kind == StatusValueKind::Int {
            32767
        } else {
            i64::MAX
        };
        let mut best = BestThreshold {
            exact: false,
            least: widest,
            most: -widest,
        };
        let mut best_percent = BestThreshold {
            exact: false,
            least: 101,
            most: -1,
        };
        let mut exact_text = false;
        let (mut directed, mut changed) = (false, false);
        let (mut thresholded, mut critical) = (false, false);
        let mut found = None;
        for rule in &self.interface.status_lines.rules[field] {
            // Critically low hit points count most, then changes, then
            // thresholds. Of several, the last or the closest one counts.
            let is_change = matches!(rule.when, When::Changed(_));
            if (critical && rule.when != When::CriticalHitPoints)
                || ((directed || changed) && !is_change)
                || (thresholded && rule.when == When::Always)
            {
                continue;
            }
            let applies = match &rule.when {
                When::Percent(relation, number) => {
                    let number = i64::from(*number);
                    let applies = best_percent.improves(i64::from(percent), *relation, number);
                    // C has one flag for both kinds of threshold.
                    best.exact |= best_percent.exact;
                    thresholded |= applies;
                    applies
                }
                When::Number(relation, number) => {
                    let applies = best.improves(value, *relation, *number);
                    best_percent.exact |= best.exact;
                    thresholded |= applies;
                    applies
                }
                When::Changed(relation) => match relation {
                    Relation::Less if change < 0 => {
                        directed = true;
                        true
                    }
                    Relation::Greater if change > 0 => {
                        directed = true;
                        true
                    }
                    Relation::Equal if change != 0 && !directed => {
                        changed = true;
                        true
                    }
                    _ => false,
                },
                When::Text(text) => {
                    let mut shown = self.interface.status_lines.fields[index][field]
                        .text
                        .as_str();
                    if field == BL_TITLE {
                        // Only the title after "<name> the ".
                        let start = self.hero_extras.player_name.len() + " the ".len();
                        shown = shown.get(start..).unwrap_or_default();
                    }
                    if text.is_empty() {
                        false
                    } else if fuzzy_match(text.as_bytes(), shown.as_bytes(), b"\" -_", true) {
                        exact_text = true;
                        true
                    } else {
                        !exact_text
                            && field == BL_TITLE
                            && self.hero.is_polymorphed()
                            && is_for_other_titles(text)
                    }
                }
                When::Always => true,
                When::CriticalHitPoints => {
                    let applies = field == BL_HP && self.hero.hit_points_are_critical(false);
                    if applies {
                        critical = true;
                        (directed, changed, thresholded) = (false, false, false);
                    }
                    applies
                }
            };
            if applies {
                found = Some(rule);
            }
        }
        found.cloned()
    }

    /// Asks for a status update if a temporary highlight has ended.
    /// C: botl.c:status_eval_next_unhilite()
    pub(crate) fn end_highlights(&mut self) {
        self.interface.status_lines.highlight_turn = self.clock.moves;
        let mut next = 0;
        for field in 0..MAXBLSTATS {
            if std::mem::take(&mut self.interface.status_lines.reported[field]) {
                self.interface.status_lines.highlight_ends[field] =
                    if self.interface.has_temporary_highlight(field) {
                        self.clock.moves + self.options.instance_flags.highlight_delta
                    } else {
                        0
                    };
                self.display.state.update_status = true;
            }
            if self.display.state.update_status {
                continue;
            }
            let end = self.interface.status_lines.highlight_ends[field];
            if end > 0
                && (next == 0 || end < next)
                && self
                    .interface
                    .highlight_ends_by(&self.context, field, end + 1)
            {
                next = end;
                if next < self.clock.moves {
                    self.display.state.update_status = true;
                }
            }
        }
    }

    /// Shows all status fields again after the rules changed.
    /// C: botl.c:reset_status_hilites()
    pub(crate) fn reset_status_highlights(&mut self) {
        if self.options.instance_flags.highlight_delta != 0 {
            self.interface.status_lines.highlight_ends = [0; MAXBLSTATS];
            self.interface.status_lines.update_all = true;
        }
        self.display.state.redraw_status = true;
    }

    /// Reads rules that option `hilite_status` or statement `HILITE_STATUS`
    /// gives: `field/when/style`, with spaces between rules. False if one of
    /// them is wrong.
    /// C: botl.c:parse_status_hl1()
    pub(crate) fn parse_status_highlight(&mut self, text: &str, _from_file: bool) -> bool {
        const MOST_PARTS: usize = 21;
        let mut parts = vec![String::new()];
        for c in text.chars() {
            let last = parts.len() - 1;
            if parts[last].len() >= QBUFSZ - 2 {
                break;
            }
            match c.to_ascii_lowercase() {
                // Titles can have spaces.
                ' ' if parts.len() == 2 && parts[0] == "title" => parts[1].push(' '),
                ' ' => {
                    if parts.len() > 1 && !self.read_highlight_rules(&parts) {
                        return false;
                    }
                    parts = vec![String::new()];
                }
                '/' if parts.len() == MOST_PARTS => break,
                '/' => parts.push(String::new()),
                c => parts[last].push(c),
            }
        }
        if parts.len() > 1 && !self.read_highlight_rules(&parts) {
            return false;
        }
        if self.options.instance_flags.highlight_delta == 0 {
            self.options.instance_flags.highlight_delta = HIGHLIGHT_TURNS;
        }
        true
    }

    /// Reads the rules for one field, whose name is the first part.
    /// C: botl.c:parse_status_hl2()
    fn read_highlight_rules(&mut self, parts: &[String]) -> bool {
        let name = parts[0].as_str();
        if same_name("characteristics", name) && field_by_name(name).is_none() {
            return (BL_STR..=BL_CH).all(|field| self.read_field_rules(field, parts));
        }
        match field_by_name(name) {
            None => {
                self.config_error(&format!("Unknown status field '{name}'"));
                false
            }
            Some(BL_CONDITION) => self.read_condition_rules(parts),
            Some(field) => self.read_field_rules(field, parts),
        }
    }

    /// C: botl.c:parse_status_hl2()
    fn read_field_rules(&mut self, field: usize, parts: &[String]) -> bool {
        let part = |at: usize| parts.get(at).map_or("", String::as_str);
        let mut at = 1;
        while !part(at).is_empty() {
            let text = part(at);
            let when = if part(at + 1).is_empty() || text == "always" {
                // "field/style" means always.
                if part(at + 1).is_empty() {
                    at -= 1;
                }
                When::Always
            } else {
                match self.read_highlight_condition(field, text) {
                    Some(when) => when,
                    None => return false,
                }
            };
            let Some(style) = self.read_highlight_style(part(at + 1)) else {
                return false;
            };
            self.interface
                .add_highlight_rule(HighlightRule { field, when, style });
            at += 2;
        }
        at > 1
    }

    /// Reads when a rule applies. `None` if it is wrong.
    /// C: botl.c:parse_status_hl2()
    /// C: botl.c:is_fld_arrayvalues()
    /// C: botl.c:has_ltgt_percentnumber()
    fn read_highlight_condition(&mut self, field: usize, text: &str) -> Option<When> {
        let info = &STATUS_FIELDS[field];
        let is_text = info.kind == StatusValueKind::Str;
        // What the status line shows, which can end with spaces.
        let one_of = |names: &[&str]| {
            let found = names.iter().find(|name| name.eq_ignore_ascii_case(text))?;
            Some(When::Text((*found).to_owned()))
        };
        let known = match field {
            BL_CAP => one_of(&ENC_STAT[1..]),
            BL_ALIGN => one_of(&ALIGNMENT_NAMES),
            BL_HUNGER => one_of(&HUNGER_NAMES),
            _ => None,
        };
        match text {
            "up" | "down" | "changed" => {
                return Some(When::Changed(match text {
                    "up" if !is_text => Relation::Greater,
                    "down" if !is_text => Relation::Less,
                    _ => Relation::Equal,
                }));
            }
            "criticalhp" if field == BL_HP => return Some(When::CriticalHitPoints),
            _ if known.is_some() => return known,
            _ => {}
        }
        if !is_threshold(text) {
            if is_text {
                let text = &text[..text.floor_char_boundary(super::MAXVALWIDTH - 1)];
                return Some(When::Text(text.trim().to_owned()));
            }
            let is_almost = text.bytes().all(|c| b"<>=-+0123456789%".contains(&c));
            self.config_error(&if is_almost {
                format!("Wrong format '{text}', expected a threshold number or percent")
            } else {
                format!("Unknown behavior '{text}'")
            });
            return None;
        }
        let is_percent = text.contains('%');
        let relation = Relation::from_sign(text).unwrap_or(Relation::Equal);
        let kind = if is_percent {
            StatusValueKind::Int
        } else {
            info.kind
        };
        let digits = text.replace(['%', '<', '>', '=', '+'], "");
        let number = if is_text && !is_percent {
            0
        } else {
            field_number(&digits, kind)
        };
        let least = match relation {
            _ if field == BL_AC && kind == StatusValueKind::Int => -128,
            Relation::Greater => -1,
            Relation::Less => 1,
            _ => 0,
        };
        let most = match kind {
            StatusValueKind::Int if is_percent && relation == Relation::Less => 101,
            StatusValueKind::Int if is_percent => 100,
            StatusValueKind::Int => 32767,
            _ => i64::MAX,
        };
        let is_number = matches!(kind, StatusValueKind::Int | StatusValueKind::Long);
        if is_number && !(least..=most).contains(&number) {
            let sign = relation.sign();
            let percent = if is_percent { "%" } else { "" };
            self.config_error(&format!(
                "hilite_status threshold '{sign}{number}{percent}' is out of range"
            ));
            return None;
        }
        if is_text {
            self.config_error(&format!(
                "Field '{}' does not support numeric values",
                info.name
            ));
            return None;
        }
        if !is_percent {
            return Some(When::Number(relation, number));
        }
        if info.whole.is_none() {
            self.config_error(&format!("Cannot use percent with '{}'", info.name));
            return None;
        }
        // C means to allow ">-1%" and "<101%", but compares the number where it
        // means the relation (UB-092, bug-compatible with C).
        if number <= -1
            || number >= 101
            || (number == 0 && relation == Relation::Less)
            || (number == 100 && relation == Relation::Greater)
        {
            self.config_error(&format!(
                "hilite_status: invalid percentage value '{}{number}%'",
                relation.sign()
            ));
            return None;
        }
        Some(When::Percent(relation, number as i32))
    }

    /// Reads a rule's color and attributes. `None` if they are wrong.
    /// C: botl.c:parse_status_hl2()
    fn read_highlight_style(&mut self, text: &str) -> Option<i32> {
        let mut color = None;
        let mut attributes = HL_UNDEF;
        let parts = split_parts(text)?;
        for part in parts {
            match self.read_attribute(part, false) {
                Some(attribute) if attribute == TextAttribute::NONE.0 => attributes = HL_NONE,
                Some(attribute) => attributes |= highlight_bit(attribute),
                None => {
                    let new = self.read_color(part).unwrap_or(COLOR_COUNT);
                    if new >= COLOR_COUNT || color.is_some() {
                        let old = color.unwrap_or(-1);
                        self.config_error(&format!("bad color '{new} {old}'"));
                        return None;
                    }
                    color = Some(new);
                }
            }
        }
        Some(color.unwrap_or(NO_COLOR) | attributes << 8)
    }

    /// Reads rules for conditions, `condition/names/style`.
    /// C: botl.c:parse_condition()
    /// C: botl.c:str2conditionbitmask()
    fn read_condition_rules(&mut self, parts: &[String]) -> bool {
        let part = |at: usize| parts.get(at).map_or("", String::as_str);
        if part(1).is_empty() {
            self.config_error("Missing condition(s)");
            return false;
        }
        // Like C, a style without a color takes that of the one before.
        let mut color = NO_COLOR;
        let mut at = 1;
        while !part(at).is_empty() {
            let mut mask = 0;
            for name in split_parts(part(at)).unwrap_or_default() {
                let named = condition_mask_for_name(name);
                if named == 0 {
                    self.config_error(&format!("Unknown condition '{name}'"));
                    return false;
                }
                mask |= named;
            }
            if mask == 0 {
                return false;
            }
            if part(at + 1).is_empty() {
                self.config_error("Missing color+attribute");
                return false;
            }
            for name in split_parts(part(at + 1)).unwrap_or_default() {
                if let Some(attribute) = self.read_attribute(name, false) {
                    let bits = if attribute == TextAttribute::NONE.0 {
                        HL_NONE
                    } else {
                        highlight_bit(attribute)
                    };
                    self.interface.style_conditions(mask, bits);
                } else if let Some(new) = self.read_color(name) {
                    color = new;
                } else {
                    self.config_error(&format!("bad color {COLOR_COUNT}"));
                    return false;
                }
            }
            self.interface.status_lines.condition_styles[color as usize] |= mask;
            at += 2;
        }
        true
    }
}

impl Interface {
    /// Whether the temporary highlight of `field` ends before `turn`.
    /// C: botl.c:hilite_reset_needed()
    pub(super) fn highlight_ends_by(&self, context: &Context, field: usize, turn: i64) -> bool {
        let end = self.status_lines.highlight_ends[field];
        context.multi_turn == 0 && self.has_temporary_highlight(field) && end != 0 && end < turn
    }

    /// Whether the rule that applies to `field` is for a change.
    /// C macro: botl.c:Is_Temp_Hilite()
    fn has_temporary_highlight(&self, field: usize) -> bool {
        let rule = self.status_lines.applied_rules[field].as_ref();
        rule.is_some_and(|rule| matches!(rule.when, When::Changed(_)))
    }

    /// Forgets all rules but those for conditions.
    /// C: botl.c:clear_status_hilites()
    pub(crate) fn clear_status_highlights(&mut self) {
        self.status_lines.rules = Default::default();
        self.status_lines.applied_rules = Default::default();
    }

    /// C: botl.c:status_hilite_add_threshold()
    pub(super) fn add_highlight_rule(&mut self, rule: HighlightRule) {
        self.status_lines.rules[rule.field].push(Rc::new(rule));
    }

    /// Gives conditions `mask` attributes `attributes`, or takes all away for
    /// `HL_NONE`.
    pub(super) fn style_conditions(&mut self, mask: u64, attributes: i32) {
        let styles = &mut self.status_lines.condition_styles[COLOR_COUNT as usize + 2..];
        for (conditions, (_, bit, _)) in styles.iter_mut().zip(STYLE_ATTRIBUTES) {
            if attributes == HL_NONE {
                *conditions &= !mask;
            } else if attributes & bit != 0 {
                *conditions |= mask;
            }
        }
    }

    /// Gives conditions `mask` the color `color`.
    pub(super) fn color_conditions(&mut self, mask: u64, color: i32) {
        self.status_lines.condition_styles[color as usize] |= mask;
    }

    /// Takes all colors and attributes away from conditions `mask`.
    pub(super) fn clear_condition_styles(&mut self, mask: u64) {
        for conditions in &mut self.status_lines.condition_styles {
            *conditions &= !mask;
        }
    }

    /// Every rule as text, those for conditions last.
    /// C: botl.c:status_hilite_linestr_gather()
    /// C: botl.c:status_hilite_linestr_add()
    pub(super) fn highlight_lines(&self) -> Vec<HighlightLine> {
        let mut lines = Vec::new();
        for (field, rules) in self.status_lines.rules.iter().enumerate() {
            for rule in rules {
                let mut text = rule.text();
                if field != BL_TITLE {
                    text.retain(|c| c != ' ');
                }
                lines.push(HighlightLine {
                    field,
                    rule: Some(rule.clone()),
                    conditions: 0,
                    text,
                });
            }
        }
        for (conditions, style) in self.condition_rules() {
            let names = condition_names(conditions);
            let text = format!("condition/{names}/{}", style_text(style));
            lines.push(HighlightLine {
                field: BL_CONDITION,
                rule: None,
                conditions,
                text: text.replace(' ', ""),
            });
        }
        lines
    }

    /// The conditions that have each style, as masks.
    /// C: botl.c:status_hilite_linestr_gather_conditions()
    fn condition_rules(&self) -> Vec<(u64, i32)> {
        let styles = &self.status_lines.condition_styles;
        let mut rules: Vec<(u64, i32)> = Vec::new();
        for mask in (0..CONDITION_COUNT).map(|at| 1u64 << at) {
            let color = (0..COLOR_COUNT).find(|&color| styles[color as usize] & mask != 0);
            let color = color.unwrap_or(NO_COLOR);
            let attributes = styles[COLOR_COUNT as usize + 2..]
                .iter()
                .zip(STYLE_ATTRIBUTES)
                .filter(|(conditions, _)| **conditions & mask != 0)
                .fold(0, |all, (_, (_, bit, _))| all | bit);
            let attributes = if attributes == 0 { HL_NONE } else { attributes };
            if color == NO_COLOR && attributes == HL_NONE {
                continue;
            }
            let style = color | attributes << 8;
            match rules.iter_mut().find(|(_, known)| *known == style) {
                Some((conditions, _)) => *conditions |= mask,
                None => rules.push((mask, style)),
            }
        }
        rules
    }

    /// How many rules there are.
    /// C: botl.c:count_status_hilites()
    pub(crate) fn status_highlight_count(&self) -> usize {
        self.highlight_lines().len()
    }

    /// All rules as statements of a configuration file.
    /// C: botl.c:all_options_statushilites()
    pub(crate) fn status_highlight_settings(&self) -> String {
        let mut text = String::new();
        for line in self.highlight_lines() {
            let _ = writeln!(text, "OPTIONS=hilite_status: {:.230}", line.text);
        }
        text
    }
}

/// The bit of `HL_*` for a text attribute.
fn highlight_bit(attribute: i32) -> i32 {
    STYLE_ATTRIBUTES
        .iter()
        .find(|(known, ..)| known.0 == attribute)
        .map_or(HL_UNDEF, |&(_, bit, _)| bit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(text: &str) -> (bool, Vec<String>) {
        let mut game = Game::new(1, 1);
        let good = game.parse_status_highlight(text, true);
        let lines = game.interface.highlight_lines();
        (good, lines.into_iter().map(|line| line.text).collect())
    }

    #[test]
    fn rules_read_as_they_were_written() {
        for text in [
            "hitpoints/<50%/yellow",
            "hitpoints/criticalhp/red&bold+inverse",
            "gold/up/light-green",
            "title/always/blue",
            "condition/major_troubles/orange&blink",
        ] {
            assert_eq!(rules(text), (true, vec![text.to_owned()]));
        }
        assert_eq!(rules("hp/red").1, ["hitpoints/always/red"]);
        assert_eq!(rules("characteristics/up/green").1.len(), 6);
    }

    #[test]
    fn a_rule_for_the_weapon_is_listed_as_the_weapons() {
        assert_eq!(rules("weapon/red").1, ["weapon/always/red"]);
    }

    #[test]
    fn wrong_rules_are_refused() {
        for text in [
            "nothing/red",
            "hitpoints/<0%/red",
            "strength/<5%/red",
            "title/5/red",
            "gold/up/mauve",
            "condition/nothing/red",
        ] {
            assert!(!rules(text).0, "{text}");
        }
    }

    #[test]
    fn the_closest_threshold_applies() {
        let mut game = Game::new(1, 1);
        assert!(
            game.parse_status_highlight(
                "hitpoints/<50%/yellow/<30%/red/always/green/up/blue",
                true
            )
        );
        let color = |change, percent| {
            game.highlight_rule(0, BL_HP, 5, change, percent)
                .map(|rule| color_name(rule.style & 0xff))
        };
        assert_eq!(color(0, 40), Some("yellow"));
        assert_eq!(color(0, 20), Some("red"));
        assert_eq!(color(0, 80), Some("green"));
        assert_eq!(color(1, 20), Some("blue"));
    }

    /// C's fldname_to_bl_indx() in botl.c: a field's name (ignoring case,
    /// spaces, hyphens and underscores), else an alias, else the start of
    /// exactly one name.
    #[test]
    fn fields_are_found_by_name_alias_or_one_prefix() {
        use crate::interface::status_line::{
            BL_CO, BL_DX, BL_ENEMAX, BL_EXP, BL_HD, BL_HPMAX, BL_TIME, BL_XP,
        };
        for (name, field) in [
            ("hitpoints", Some(BL_HP)),
            ("Hit Points", Some(BL_HP)),
            ("hitpoints max", Some(BL_HPMAX)),
            ("power_max", Some(BL_ENEMAX)),
            ("hd", Some(BL_HD)),
            ("hp", Some(BL_HP)),
            ("hit dice", Some(BL_HD)),
            ("xp", Some(BL_EXP)),
            ("exp", Some(BL_EXP)),
            ("dx", Some(BL_DX)),
            // The alias, though "constitution" and "condition" start so.
            ("co", Some(BL_CO)),
            ("str", Some(BL_STR)),
            ("hu", Some(BL_HUNGER)),
            ("TIME", Some(BL_TIME)),
            ("experience-l", Some(BL_XP)),
            ("experience l", None),
            ("e", None),
            ("h", None),
            ("c", None),
            ("t", None),
            ("", None),
            ("nothing", None),
        ] {
            assert_eq!(field_by_name(name), field, "{name:?}");
        }
    }

    const MOVEMENT: u64 = 1 << 6 | 1 << 14 | 1 << 16;
    const MAJOR_TROUBLES: u64 = 1 << 7 | 1 << 9 | 1 << 13 | 1 << 18 | 1 << 20 | 1 << 21 | 1 << 24;
    const MINOR_TROUBLES: u64 = 1 << 1 | 1 << 3 | 1 << 4 | 1 << 10 | 1 << 15 | 1 << 22 | 1 << 23;
    const OPT_IN: u64 = 1
        | 1 << 2
        | 1 << 8
        | 1 << 11
        | 1 << 12
        | 1 << 15
        | 1 << 17
        | 1 << 19
        | 1 << 23
        | 1 << 25
        | 1 << 26
        | 1 << 27
        | 1 << 28
        | 1 << 29;
    const ALL: u64 = (1 << 30) - 1;

    /// C's match_str2conditionbitmask() in botl.c: conditions by their
    /// names, else by aliases, else by the start of aliases, every match
    /// adding its conditions. Bits are C's `BL_MASK_*`.
    #[test]
    fn conditions_are_found_by_name_alias_or_alias_prefix() {
        for (name, mask) in [
            ("blind", 1 << 1),
            ("BLIND", 1 << 1),
            ("zzz", 1 << 17),
            ("Strngl", 1 << 21),
            ("strangled", 1 << 21),
            ("major troubles", MAJOR_TROUBLES),
            ("Major-Troubles", MAJOR_TROUBLES),
            ("movement", MOVEMENT),
            ("mo", MOVEMENT),
            ("m", MAJOR_TROUBLES | MINOR_TROUBLES | MOVEMENT),
            ("s", 1 << 21),
            ("o", OPT_IN),
            ("all", ALL),
            // Only aliases are matched by their start.
            ("bl", 0),
            ("nothing", 0),
            ("", 0),
        ] {
            assert_eq!(condition_mask_for_name(name), mask, "{name:?}");
        }
    }

    /// C's conditionbitmask2str() in botl.c: the last alias (but the first,
    /// "strangled") with exactly the mask, else the names joined by "+" in
    /// the order of the table.
    #[test]
    fn condition_masks_are_named_by_an_alias_or_joined() {
        for (mask, text) in [
            (0, ""),
            (1 << 1, "Blind"),
            (1 << 1 | 1 << 3, "Blind+Conf"),
            (1 << 14 | 1 << 6, "Fly+Lev"),
            (1 << 21, "Strngl"),
            (MOVEMENT, "movement"),
            (MAJOR_TROUBLES, "major_troubles"),
            (MINOR_TROUBLES, "minor_troubles"),
            (OPT_IN, "opt_in"),
            (ALL, "all"),
        ] {
            assert_eq!(condition_names(mask), text, "{mask:#x}");
        }
    }

    /// C's splitsubfields() in botl.c: parts between "+" and "&", without an
    /// empty last one; 15 separators or more are too many.
    #[test]
    fn parts_are_split_at_plus_and_ampersand() {
        let parts = |text| split_parts(text).map(|parts| parts.join("|"));
        for (text, split) in [
            ("bold", Some("bold")),
            ("", Some("")),
            ("bold+inverse", Some("bold|inverse")),
            ("red&bold+dim", Some("red|bold|dim")),
            ("bold+", Some("bold")),
            ("+bold", Some("|bold")),
            ("a++b", Some("a||b")),
            ("+", Some("")),
        ] {
            assert_eq!(parts(text).as_deref(), split, "{text:?}");
        }
        let fourteen_separators = vec!["a"; 15].join("+");
        assert_eq!(
            split_parts(&fourteen_separators).map(|parts| parts.len()),
            Some(15)
        );
        let fifteen_separators = vec!["a"; 16].join("+");
        assert_eq!(split_parts(&fifteen_separators), None);
    }

    /// C's is_ltgt_percentnumber() in botl.c: `[<>]?=?[-+]?[0-9]+%?`.
    #[test]
    fn thresholds_are_a_relation_a_number_and_perhaps_percent() {
        for (text, is) in [
            ("50", true),
            ("<50%", true),
            ("<=50%", true),
            (">=-5", true),
            ("=+5%", true),
            ("5%", true),
            ("", false),
            ("<", false),
            ("%", false),
            ("-%", false),
            ("50%%", false),
            ("5a", false),
            ("=<5", false),
            ("--5", false),
            ("%5", false),
            ("- 5", false),
        ] {
            assert_eq!(is_threshold(text), is, "{text:?}");
        }
    }

    /// C's s_to_anything() in botl.c: atol() for a long field, atoi() for
    /// the others.
    #[test]
    fn numbers_are_read_as_c_reads_ints_and_longs() {
        for (text, kind, number) in [
            (" 42", StatusValueKind::Long, 42),
            ("-17x", StatusValueKind::Long, -17),
            ("+5", StatusValueKind::Long, 5),
            ("9999999999", StatusValueKind::Long, 9_999_999_999),
            ("abc", StatusValueKind::Long, 0),
            ("", StatusValueKind::Long, 0),
            ("12abc", StatusValueKind::Int, 12),
            (" +7", StatusValueKind::Int, 7),
            ("-3", StatusValueKind::Int, -3),
            ("x1", StatusValueKind::Int, 0),
        ] {
            assert_eq!(field_number(text, kind), number, "{text:?}");
        }
    }

    /// C's noneoftheabove() in botl.c: the three spellings of the title
    /// rule for a polymorphed hero.
    #[test]
    fn polymorphed_titles_have_three_spellings() {
        for (text, is) in [
            ("None of the above", true),
            ("\"none-of_the above\"", true),
            ("noneoftheabove", true),
            ("(polymorphed)", true),
            ("Polymorphed", true),
            ("none of the above (polymorphed)", true),
            ("none", false),
            ("polymorph", false),
            ("none of the above polymorphed!", false),
        ] {
            assert_eq!(is_for_other_titles(text), is, "{text:?}");
        }
    }

    /// C's split_clridx() and hlattr2attrname() in botl.c, as
    /// status_hilite2str() writes them: the color's name with hyphens, then
    /// "&" and the attributes, "normal" for HL_NONE alone.
    #[test]
    fn a_style_reads_as_its_color_and_attributes() {
        for (style, text) in [
            (1, "red"),
            (8, "no-color"),
            (9 | HL_BOLD << 8, "orange&bold"),
            (12 | (HL_BOLD | HL_INVERSE) << 8, "light-blue&bold+inverse"),
            (HL_NONE << 8, "black&normal"),
            (2 | (HL_NONE | HL_BOLD) << 8, "green&bold"),
            (
                15 | (HL_BOLD | HL_DIM | HL_ITALIC | HL_ULINE | HL_BLINK | HL_INVERSE) << 8,
                "white&bold+dim+italic+underline+blink+inverse",
            ),
        ] {
            assert_eq!(style_text(style), text, "{style:#x}");
        }
    }
}
