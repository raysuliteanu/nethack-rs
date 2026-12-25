// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from wintty.c, windows.c and botl.c. The Git
// history records each change and its date.
//
// Copyright (c) David Cohrs, 1991
// Copyright (c) D. Cohrs, 1993.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// NetHack may be freely redistributed.  See license for details.

//! The status lines of a text terminal: which field goes where, what is shorter
//! if there is little room, and what has to be drawn again.
//! C: wintty.c

use super::{TerminalWindowPort, TextAttribute};
use nethack_rs::interface::colors::{HL_BLINK, HL_BOLD, HL_DIM, HL_INVERSE, HL_ITALIC, HL_ULINE};
use nethack_rs::interface::status_line::conditions::{CONDITIONS, conditions_by_rank};
use nethack_rs::interface::status_line::*;
use nethack_rs::interface::window::Redraw;
use nethack_rs::interface::window_helpers::NO_COLOR;

/// The fields of each row, with two or three rows.
/// C: twolineorder[], threelineorder[]
const TWO_ROWS: [&[usize]; 2] = [
    &[
        BL_TITLE, BL_STR, BL_DX, BL_CO, BL_IN, BL_WI, BL_CH, BL_ALIGN, BL_SCORE,
    ],
    &[
        BL_LEVELDESC,
        BL_GOLD,
        BL_HP,
        BL_HPMAX,
        BL_ENE,
        BL_ENEMAX,
        BL_AC,
        BL_XP,
        BL_EXP,
        BL_HD,
        BL_TIME,
        BL_HUNGER,
        BL_CAP,
        BL_CONDITION,
        BL_WEAPON,
        BL_ARMOR,
        BL_TERRAIN,
        BL_VERS,
    ],
];
const THREE_ROWS: [&[usize]; 3] = [
    &[
        BL_TITLE, BL_STR, BL_DX, BL_CO, BL_IN, BL_WI, BL_CH, BL_SCORE,
    ],
    &[
        BL_ALIGN, BL_GOLD, BL_HP, BL_HPMAX, BL_ENE, BL_ENEMAX, BL_AC, BL_XP, BL_EXP, BL_HD,
        BL_HUNGER, BL_CAP,
    ],
    &[
        BL_LEVELDESC,
        BL_TIME,
        BL_CONDITION,
        BL_WEAPON,
        BL_ARMOR,
        BL_TERRAIN,
        BL_VERS,
    ],
];
/// How the burden of the hero reads, shorter from row to row.
/// C: encvals[]
const BURDENS: [[&str; 6]; 3] = [
    [
        "",
        "Burdened",
        "Stressed",
        "Strained",
        "Overtaxed",
        "Overloaded",
    ],
    ["", "Burden", "Stress", "Strain", "Overtax", "Overload"],
    ["", "Brd", "Strs", "Strn", "Ovtx", "Ovld"],
];
/// The length of the title as a bar of hit points.
const BAR_LENGTH: usize = 30;

/// Where a field is, and how it looks.
/// C: struct tty_status_fields
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Field {
    color: i32,
    attributes: i32,
    x: i32,
    y: i32,
    length: i32,
    is_known: bool,
    is_changed: bool,
    is_redrawn: bool,
}

impl Default for Field {
    fn default() -> Self {
        Self {
            color: NO_COLOR,
            attributes: 0,
            x: 0,
            y: 0,
            length: 0,
            is_known: false,
            is_changed: false,
            is_redrawn: false,
        }
    }
}

/// What the status lines are to show, and what they show.
#[derive(Debug, Default)]
pub(super) struct StatusDisplay {
    /// C: status_vals[]
    texts: [Vec<u8>; MAXBLSTATS],
    /// C: status_fieldfmt[]
    formats: [String; MAXBLSTATS],
    /// C: status_activefields[]
    enabled: [bool; MAXBLSTATS],
    /// C: tty_status[NOW], tty_status[BEFORE]
    now: [Field; MAXBLSTATS],
    before: [Field; MAXBLSTATS],
    /// C: tty_condition_bits
    conditions: u32,
    /// C: tty_colormasks
    condition_styles: Option<ConditionStyles>,
    /// C: hpbar_percent, hpbar_crit_hp
    bar_percent: i32,
    is_bar_critical: bool,
    /// The last column of each row, now and before.
    /// C: finalx[]
    ends: [[i32; 2]; 3],
    /// C: cond_shrinklvl, enc_shrinklvl, dlvl_shrinklvl
    condition_shortening: usize,
    burden_shortening: usize,
    level_shortening: usize,
    /// C: enclev
    burden: usize,
    /// There is too much to show.
    /// C: truncation_expected
    is_cut_short: bool,
}

impl StatusDisplay {
    /// C: windows.c:genl_status_enablefield()
    /// C: wintty.c:tty_status_enablefield()
    pub(super) fn enable(&mut self, field: usize, format: &str, enabled: bool) {
        self.formats[field] = format.to_owned();
        self.enabled[field] = enabled;
    }

    /// The window is new, and so empty.
    pub(super) fn forget_screen(&mut self) {
        self.before = Default::default();
        self.ends = Default::default();
    }

    /// C: wintty.c:set_condition_length()
    fn measure_conditions(&mut self) {
        let at = self.condition_shortening;
        let shown = (CONDITIONS.iter().enumerate()).filter(|(i, _)| self.conditions & 1 << i != 0);
        let length: usize = shown.map(|(_, it)| 1 + it.names[at].len()).sum();
        self.now[BL_CONDITION].length = length as i32;
    }

    /// C: wintty.c:shrink_enc()
    fn shorten_burden(&mut self, level: usize) {
        self.burden_shortening = level;
        self.texts[BL_CAP] = format!(" {}", BURDENS[level][self.burden]).into_bytes();
        self.now[BL_CAP].length = self.texts[BL_CAP].len() as i32;
    }

    /// Writes "Dl:" for "Dlvl:", or the other way round.
    /// C: wintty.c:shrink_dlvl()
    fn shorten_level(&mut self, level: usize) {
        let text = &mut self.texts[BL_LEVELDESC];
        if let Some(at) = text.iter().position(|&c| c == b':') {
            self.level_shortening = level;
            let name: &[u8] = if level == 0 { b"Dlvl" } else { b"Dl" };
            text.splice(..at, name.iter().copied());
            self.now[BL_LEVELDESC].length = text.len() as i32;
        }
    }
}

/// `text` in a format with one `%s`, which can have a width, as in "%-30.30s".
fn formatted(format: &str, text: &[u8]) -> Vec<u8> {
    let Some((start, rest)) = format.split_once('%') else {
        return format.as_bytes().to_vec();
    };
    let (width, end) = rest.split_once('s').unwrap_or((rest, ""));
    let mut out = start.as_bytes().to_vec();
    if width == "-30.30" {
        out.extend(&text[..text.len().min(BAR_LENGTH)]);
        out.resize(start.len() + BAR_LENGTH, b' ');
    } else {
        out.extend(text);
    }
    out.extend(end.replace("%%", "%").bytes());
    out
}

/// The attributes in `mask`, in the order that they start in.
fn attributes_of(mask: i32) -> impl DoubleEndedIterator<Item = TextAttribute> {
    [
        (HL_BOLD, TextAttribute::BOLD),
        (HL_DIM, TextAttribute::DIM),
        (HL_ITALIC, TextAttribute::ITALIC),
        (HL_ULINE, TextAttribute::ULINE),
        (HL_BLINK, TextAttribute::BLINK),
        (HL_INVERSE, TextAttribute::INVERSE),
    ]
    .into_iter()
    .filter(move |(bit, _)| mask & bit != 0)
    .map(|(_, attribute)| attribute)
}

impl TerminalWindowPort {
    /// The fields of each row.
    fn status_layout(&self) -> &'static [&'static [usize]] {
        if self.settings.status_rows() == 3 {
            &THREE_ROWS
        } else {
            &TWO_ROWS
        }
    }

    /// C: wintty.c:tty_status_update()
    pub(super) fn update_status(
        &mut self,
        field: i32,
        value: Option<&str>,
        percent: i32,
        color: i32,
        condition_styles: Option<&ConditionStyles>,
    ) {
        if field == BL_RESET || field == BL_FLUSH {
            self.render_status(field == BL_RESET);
            // This ends C's bot(), which then forgets that the status lines
            // were to be drawn again (disp.botlx), as clearing them asks.
            if self.redraw == Redraw::StatusLater {
                self.redraw = Redraw::None;
            }
            return;
        }
        let Ok(id) = usize::try_from(field) else {
            return;
        };
        if id >= MAXBLSTATS || !self.status.enabled[id] {
            return;
        }
        let value = value.unwrap_or_default();
        let attributes = self.capabilities.possible_attributes(color >> 8 & 0xff);
        let is_first = self.status_layout().iter().any(|row| row[0] == id);
        let gold = self.settings.gold_symbol;
        let shows_bar = self.settings.shows_hit_point_bar;
        let status = &mut self.status;
        status.now[id].is_known = true;
        status.now[id].is_changed = true;
        if id == BL_CONDITION {
            let mask = value.trim_start_matches("0x");
            status.conditions = u32::from_str_radix(mask, 16).unwrap_or(0);
            status.condition_styles = condition_styles.cloned();
            status.is_cut_short = false;
            return;
        }
        let mut text = value.as_bytes().to_vec();
        if id == BL_GOLD && text.starts_with(b"\\G") && text.len() >= 10 {
            text.splice(..10, [gold]); // The symbol for gold.
        }
        let format = status.formats[id].as_str();
        let format = if is_first {
            format.strip_prefix(' ').unwrap_or(format)
        } else {
            format
        };
        let mut text = formatted(format, &text);
        if text == b" " {
            text.clear();
        }
        if matches!(id, BL_LEVELDESC | BL_HUNGER) {
            while text.len() > 1 && text.last() == Some(&b' ') {
                text.pop();
            }
        }
        let now = &mut status.now[id];
        now.color = color & 0xff;
        now.attributes = attributes;
        now.length = text.len() as i32;
        status.texts[id] = text;
        match id {
            BL_HP if shows_bar => {
                status.bar_percent = percent;
                status.is_bar_critical = self.settings.is_hero_dying;
                let blink = if status.is_bar_critical { HL_BLINK } else { 0 };
                let title = &mut status.now[BL_TITLE];
                title.color = color & 0xff;
                title.attributes = self.capabilities.possible_attributes(HL_INVERSE | blink);
                title.is_changed = true;
            }
            BL_LEVELDESC => status.level_shortening = 0,
            BL_TITLE if shows_bar => status.now[id].length = BAR_LENGTH as i32 + 2,
            BL_CAP => {
                status.burden_shortening = 0;
                let word = value.trim();
                let at = BURDENS[0].iter().position(|&burden| burden == word);
                status.burden = at.unwrap_or(0);
            }
            _ => {}
        }
    }

    /// Draws what has changed, or with `all` everything.
    /// C: wintty.c:make_things_fit()
    pub(super) fn render_status(&mut self, all: bool) {
        if self.status_window.is_none() || self.is_cut_off() {
            return;
        }
        let rows = self.status_layout().len();
        self.status.condition_shortening = 0;
        if self.status.burden_shortening > 0 && rows == 2 {
            self.status.shorten_burden(0);
        }
        if self.status.level_shortening > 0 {
            self.status.shorten_level(0);
        }
        self.status.measure_conditions();
        let mut fits = false;
        let mut other_ways = 0;
        for attempt in 0..6 {
            let Some(length) = self.place_fields(all) else {
                break;
            };
            if length < self.columns {
                fits = true;
                break;
            }
            if attempt < 2 {
                self.status.condition_shortening = attempt + 1;
                self.status.measure_conditions();
                continue;
            }
            match other_ways {
                0 | 1 if rows == 2 => self.status.shorten_burden(other_ways + 1),
                0 | 1 => {}
                2 => self.status.shorten_level(1),
                _ => {
                    self.status.is_cut_short = true;
                    break;
                }
            }
            other_ways += 1;
        }
        if fits || self.status.is_cut_short {
            self.draw_status();
        }
    }

    /// Finds out where each field goes and which ones have to be drawn: the
    /// length of the last row, or `None` if some are not known yet.
    /// C: wintty.c:check_fields()
    /// C: wintty.c:check_windowdata()
    fn place_fields(&mut self, all: bool) -> Option<i32> {
        let window = self.status_window?;
        if !self.status_cleared {
            self.clear(window);
            self.status_cleared = true;
        }
        let mut all_known = true;
        let mut x = 1;
        for (y, row) in self.status_layout().iter().enumerate() {
            x = 1;
            let mut draws_rest = false;
            let shown = self.window(window).lines[y].clone();
            let shown = shown.map_or_else(Vec::new, |(_, text)| text);
            for &id in *row {
                let status = &mut self.status;
                if !status.enabled[id] {
                    continue;
                }
                let before = status.before[id];
                let now = &mut status.now[id];
                all_known &= now.is_known;
                (now.x, now.y) = (x, y as i32);
                now.is_redrawn = false;
                // If a field moves, so does what is to its right.
                if now.x + now.length != before.x + before.length {
                    draws_rest = true;
                } else {
                    now.is_redrawn = now.length != before.length || now.x != before.x;
                    draws_rest &= now.is_redrawn;
                }
                let start = (x - 1) as usize;
                let is_same = all_known
                    && !draws_rest
                    && !all
                    && !now.is_redrawn
                    && id != BL_CONDITION
                    && (now.color, now.attributes) == (before.color, before.attributes)
                    && (!now.is_changed || {
                        let text = &status.texts[id];
                        let length = text.len().min(shown.len().saturating_sub(start));
                        shown.get(start..start + length) == Some(&text[..length])
                    });
                now.is_redrawn |= all || draws_rest || (now.is_changed && !is_same);
                x += now.length;
            }
        }
        all_known.then_some(x - 1)
    }

    /// Writes `text` in row `y` of the status lines, as far as it fits.
    /// C: wintty.c:tty_putstatusfield()
    fn write_status(&mut self, text: &[u8], x: i32, y: i32) {
        let id = self.status_window.expect("there are status lines");
        let (columns, rows) = (self.window(id).columns, self.window(id).used_rows);
        if !(1..columns).contains(&x) || !(0..rows).contains(&y) {
            return;
        }
        if (x, y) != (self.window(id).x, self.window(id).y) {
            self.move_cursor(id, x, y);
        }
        let room = (columns - x) as usize;
        let text = &text[..text.len().min(room)];
        self.send(text);
        self.x += text.len() as i32;
        let window = self.window(id);
        window.x += text.len() as i32;
        if let Some((_, line)) = &mut window.lines[y as usize] {
            let start = x as usize - 1;
            line[start..start + text.len()].copy_from_slice(text);
        }
    }

    fn start_style(&mut self, attributes: i32, color: i32) {
        for attribute in attributes_of(attributes) {
            self.start_attribute(attribute);
        }
        if color != NO_COLOR {
            self.start_color(color);
        }
    }

    fn end_style(&mut self, attributes: i32, color: i32) {
        if color != NO_COLOR {
            self.end_color();
        }
        for attribute in attributes_of(attributes).rev() {
            self.end_attribute(attribute);
        }
    }

    /// Fills row `y` with blanks from column `x` up to column `end`.
    fn blank_status(&mut self, x: i32, end: i32, y: i32) {
        let id = self.status_window.expect("there are status lines");
        for x in x..end {
            let line = self.window(id).lines[y as usize].as_ref();
            let is_blank = line
                .and_then(|(_, text)| text.get(x as usize - 1))
                .is_none_or(|&byte| byte == b' ');
            if !is_blank {
                self.write_status(b" ", x, y);
            }
        }
    }

    /// C: wintty.c:render_status()
    fn draw_status(&mut self) {
        let window = self.status_window.expect("there are status lines");
        let columns = self.window(window).columns;
        for (y, row) in self.status_layout().iter().enumerate() {
            if self.is_cut_off() {
                return;
            }
            let y = y as i32;
            self.move_cursor(window, 1, y);
            let fields: Vec<usize> = row
                .iter()
                .copied()
                .filter(|&id| self.status.enabled[id])
                .collect();
            let mut end = self.status.ends[y as usize][0];
            for &id in &fields {
                let now = self.status.now[id];
                let mut x = now.x;
                if !now.is_redrawn {
                    x += now.length;
                } else if id == BL_CONDITION {
                    x = self.draw_conditions(x, y);
                } else if id == BL_TITLE && self.settings.shows_hit_point_bar {
                    x = self.draw_bar(x, y);
                } else {
                    if id == BL_VERS && row.last() == Some(&BL_VERS) {
                        x = self.align_version_right(x, y);
                    }
                    x = self.draw_field(id, x, y);
                }
                end = x - 1;
                let now = &mut self.status.now[id];
                now.is_changed = false;
                now.is_redrawn = false;
                self.status.before[id] = *now;
            }
            let before = self.status.ends[y as usize][1];
            if (end < before || before == 0) && end + 1 < columns {
                self.move_cursor(window, end + 1, y);
                self.clear_line();
            }
            self.status.ends[y as usize] = [end, end];
        }
    }

    /// C: wintty.c:render_status()
    fn draw_field(&mut self, id: usize, mut x: i32, y: i32) -> i32 {
        let text = self.status.texts[id].clone();
        let mut text = &text[..];
        let now = self.status.now[id];
        let highlights = self.settings.highlights_status;
        if highlights {
            while let Some(rest) = text.strip_prefix(b" ") {
                self.write_status(b" ", x, y);
                x += 1;
                text = rest;
            }
            if id == BL_EXP
                && let Some(rest) = text.strip_prefix(b"/")
            {
                self.write_status(b"/", x, y);
                x += 1;
                text = rest;
            }
            self.start_style(now.attributes, now.color);
        }
        self.write_status(text, x, y);
        if highlights {
            self.end_style(now.attributes, now.color);
        }
        x + text.len() as i32
    }

    /// Puts the version at the end of its row.
    /// C: wintty.c:render_status()
    fn align_version_right(&mut self, x: i32, y: i32) -> i32 {
        let window = self.status_window.expect("there are status lines");
        let columns = self.window(window).columns;
        let start = columns - self.status.now[BL_VERS].length;
        if x >= start {
            return x;
        }
        self.blank_status(x, start, y);
        self.status.now[BL_VERS].x = start;
        start
    }

    /// The title, whose first part shows how many hit points are left.
    /// C: wintty.c:render_status()
    fn draw_bar(&mut self, x: i32, y: i32) -> i32 {
        let mut bar = self.status.texts[BL_TITLE].clone();
        bar.resize(BAR_LENGTH, b' ');
        self.status.texts[BL_TITLE].clone_from(&bar);
        if self.status.is_bar_critical {
            fill_with_dashes(&mut bar);
        }
        let percent = self.status.bar_percent;
        let split = if percent < 100 {
            let least = usize::from(percent > 0);
            (BAR_LENGTH * percent.max(0) as usize / 100).clamp(least, BAR_LENGTH - 1)
        } else {
            BAR_LENGTH
        };
        let (full, empty) = bar.split_at(split);
        let title = self.status.now[BL_TITLE];
        let color = if self.settings.highlights_status {
            title.color
        } else {
            NO_COLOR
        };
        self.write_status(b"[", x, y);
        let mut attributes = 0;
        if !full.is_empty() {
            attributes = title.attributes;
            self.start_style(attributes, color);
            self.write_status(full, x + 1, y);
            self.end_style(attributes, color);
        }
        if !empty.is_empty() {
            let blink = attributes & HL_BLINK;
            self.start_style(blink, NO_COLOR);
            self.write_status(empty, x + 1 + split as i32, y);
            self.end_style(blink, NO_COLOR);
        }
        self.write_status(b"]", x + 1 + BAR_LENGTH as i32, y);
        x + BAR_LENGTH as i32 + 2
    }

    /// C: wintty.c:render_status()
    /// C: wintty.c:condcolor()
    /// C: wintty.c:condattr()
    fn draw_conditions(&mut self, x: i32, y: i32) -> i32 {
        let window = self.status_window.expect("there are status lines");
        let columns = self.window(window).columns;
        let mut x = x;
        let length = self.status.now[BL_CONDITION].length;
        if y == 2 && self.status.conditions != 0 {
            // In line with the hunger above, or else at the end of the row.
            let hunger = self.status.before[BL_HUNGER];
            let start = if hunger.y < y && x < hunger.x && hunger.x + length < columns - 1 {
                hunger.x
            } else if x + length < columns - 1 {
                columns - length
            } else {
                x
            };
            if x < start {
                self.blank_status(x, start, y);
                x = start;
                self.status.now[BL_CONDITION].x = x;
                self.move_cursor(window, x, y);
            }
        }
        for at in conditions_by_rank() {
            if self.status.conditions & 1 << at == 0 {
                continue;
            }
            self.write_status(b" ", x, y);
            x += 1;
            let (attributes, color) = if self.settings.highlights_status {
                self.condition_style(1 << at)
            } else {
                (0, NO_COLOR)
            };
            self.start_style(attributes, color);
            let name = CONDITIONS[at].names[self.status.condition_shortening];
            self.write_status(name.as_bytes(), x, y);
            x += name.len() as i32;
            self.end_style(attributes, color);
        }
        x.min(columns)
    }

    /// How the condition with bit `mask` is highlighted.
    /// C: wintty.c:condcolor()
    /// C: wintty.c:condattr()
    fn condition_style(&self, mask: u32) -> (i32, i32) {
        const ATTRIBUTES: usize = nethack_rs::interface::colors::COLOR_COUNT as usize + 2;
        let Some(styles) = &self.status.condition_styles else {
            return (0, NO_COLOR);
        };
        let has = |style: usize| styles[style] & u64::from(mask) != 0;
        let color =
            (0..nethack_rs::interface::colors::COLOR_COUNT).find(|&color| has(color as usize));
        let bits = [HL_BOLD, HL_DIM, HL_ITALIC, HL_ULINE, HL_BLINK, HL_INVERSE];
        let set = bits.iter().enumerate().filter(|(i, _)| has(ATTRIBUTES + i));
        (set.map(|(_, bit)| bit).sum(), color.unwrap_or(NO_COLOR))
    }
}

/// Fills the blanks at the end of a title with "- - -".
/// C: botl.c:repad_with_dashes()
fn fill_with_dashes(text: &mut [u8]) {
    let mut end = text.len();
    while end >= 2 && text[end - 1] == b' ' && text[end - 2] == b' ' {
        text[end - 1] = b'-';
        end -= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_have_their_width() {
        assert_eq!(formatted("%-30.30s", b"Ann").len(), 30);
        assert_eq!(formatted(" St:%s", b"18/05"), b" St:18/05");
        assert_eq!(formatted("(%s)", b"7"), b"(7)");
    }

    #[test]
    fn a_dying_heros_title_ends_in_dashes() {
        let mut title = *b"Ann the Digger    ";
        fill_with_dashes(&mut title);
        assert_eq!(&title, b"Ann the Digger - -");
    }
}
