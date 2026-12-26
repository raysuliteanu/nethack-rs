// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from coloratt.c, windows.c and hacklib.c.
// The Git history records each change and its date.
//
// Copyright (c) Pasi Kallinen, 2024
// Copyright (c) D. Cohrs, 1993.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// NetHack may be freely redistributed.  See license for details.

//! The names of colors and text attributes, choosing them from menus, and the
//! patterns that color menu lines.
//! C: coloratt.c

use std::rc::Rc;

use crate::display::{CLR_BLACK, CLR_WHITE};
use crate::flags::ColorAttr;
use crate::game::{Game, Options};
use crate::interface::window::TextAttribute;
use crate::interface::window_helpers::{MenuChoice, NO_COLOR, PICK_ANY, PICK_ONE};
use nethack_data::support::regular_expression::Pattern;
use nethack_data::support::util::{digit, fuzzy_match, leading_integer};

/// One more than the last of the sixteen colors.
/// C: CLR_MAX
pub const COLOR_COUNT: i32 = 16;

/// Set in a color that is one of the sixteen, not red, green and blue.
/// C: NH_BASIC_COLOR
pub const BASIC_COLOR: u32 = 0x100_0000;

/// The names of the sixteen colors and of no color, then their other names.
/// C: colornames[]
const COLOR_NAMES: [(&str, i32); 16] = [
    ("black", 0),
    ("red", 1),
    ("green", 2),
    ("brown", 3),
    ("blue", 4),
    ("magenta", 5),
    ("cyan", 6),
    ("gray", 7),
    ("orange", 9),
    ("light green", 10),
    ("yellow", 11),
    ("light blue", 12),
    ("light magenta", 13),
    ("light cyan", 14),
    ("white", 15),
    ("no color", NO_COLOR),
];
const COLOR_ALIASES: [(&str, i32); 10] = [
    ("transparent", NO_COLOR),
    ("purple", 5),
    ("light purple", 13),
    ("bright purple", 13),
    ("grey", 7),
    ("bright red", 9),
    ("bright green", 10),
    ("bright blue", 12),
    ("bright magenta", 13),
    ("bright cyan", 14),
];

/// The names of the text attributes, then their other names.
/// C: attrnames[]
const ATTRIBUTE_NAMES: [(&str, TextAttribute); 7] = [
    ("none", TextAttribute::NONE),
    ("bold", TextAttribute::BOLD),
    ("dim", TextAttribute::DIM),
    ("italic", TextAttribute::ITALIC),
    ("underline", TextAttribute::ULINE),
    ("blink", TextAttribute::BLINK),
    ("inverse", TextAttribute::INVERSE),
];
const ATTRIBUTE_ALIASES: [(&str, TextAttribute); 3] = [
    ("normal", TextAttribute::NONE),
    ("uline", TextAttribute::ULINE),
    ("reverse", TextAttribute::INVERSE),
];

/// Text attributes as a set, which status highlights use. Plain `i32`: they
/// are packed into one integer with a color, so a type would only add a
/// conversion at each pack and unpack.
/// C: HL_*
pub(super) const HL_UNDEF: i32 = 0x00;
pub(super) const HL_NONE: i32 = 0x01;
pub const HL_BOLD: i32 = 0x02;
pub const HL_DIM: i32 = 0x04;
pub const HL_ITALIC: i32 = 0x08;
pub const HL_ULINE: i32 = 0x10;
pub const HL_BLINK: i32 = 0x20;
pub const HL_INVERSE: i32 = 0x40;

/// Every color that has a name: the sixteen, whose red, green and blue are
/// only for display elsewhere, then those that are just red, green and blue.
/// C: colortable[]
const NAMED_COLORS: [(&str, u32); 155] = [
    ("black", 0x000000),
    ("red", 0xFF0000),
    ("green", 0x228B22),
    ("brown", 0xA52A2A),
    ("blue", 0x0000FF),
    ("magenta", 0xFF00FF),
    ("cyan", 0x00FFFF),
    ("gray", 0x808080),
    ("nocolor", 0x000000),
    ("orange", 0xFFA500),
    ("bright-green", 0x008000),
    ("yellow", 0xFFFF00),
    ("bright-blue", 0xADD8E6),
    ("bright-magenta", 0x9370DB),
    ("light-cyan", 0xE0FFFF),
    ("white", 0xFFFFFF),
    ("maroon", 0x800000),
    ("dark-red", 0x8B0000),
    ("brown", 0xA52A2A),
    ("firebrick", 0xB22222),
    ("crimson", 0xDC143C),
    ("red", 0xFF0000),
    ("tomato", 0xFF6347),
    ("coral", 0xFF7F50),
    ("indian-red", 0xCD5C5C),
    ("light-coral", 0xF08080),
    ("dark-salmon", 0xE9967A),
    ("salmon", 0xFA8072),
    ("light-salmon", 0xFFA07A),
    ("orange-red", 0xFF4500),
    ("dark-orange", 0xFF8C00),
    ("orange", 0xFFA500),
    ("gold", 0xFFD700),
    ("dark-golden-rod", 0xB8860B),
    ("golden-rod", 0xDAA520),
    ("pale-golden-rod", 0xEEE8AA),
    ("dark-khaki", 0xBDB76B),
    ("khaki", 0xF0E68C),
    ("olive", 0x808000),
    ("yellow", 0xFFFF00),
    ("yellow-green", 0x9ACD32),
    ("dark-olive-green", 0x556B2F),
    ("olive-drab", 0x6B8E23),
    ("lawn-green", 0x7CFC00),
    ("chart-reuse", 0x7FFF00),
    ("green-yellow", 0xADFF2F),
    ("dark-green", 0x006400),
    ("green", 0x008000),
    ("forest-green", 0x228B22),
    ("lime", 0x00FF00),
    ("lime-green", 0x32CD32),
    ("light-green", 0x90EE90),
    ("pale-green", 0x98FB98),
    ("dark-sea-green", 0x8FBC8F),
    ("medium-spring-green", 0x00FA9A),
    ("spring-green", 0x00FF7F),
    ("sea-green", 0x2E8B57),
    ("medium-aqua-marine", 0x66CDAA),
    ("medium-sea-green", 0x3CB371),
    ("light-sea-green", 0x20B2AA),
    ("dark-slate-gray", 0x2F4F4F),
    ("teal", 0x008080),
    ("dark-cyan", 0x008B8B),
    ("aqua", 0x00FFFF),
    ("cyan", 0x00FFFF),
    ("light-cyan", 0xE0FFFF),
    ("dark-turquoise", 0x00CED1),
    ("turquoise", 0x40E0D0),
    ("medium-turquoise", 0x48D1CC),
    ("pale-turquoise", 0xAFEEEE),
    ("aqua-marine", 0x7FFFD4),
    ("powder-blue", 0xB0E0E6),
    ("cadet-blue", 0x5F9EA0),
    ("steel-blue", 0x4682B4),
    ("corn-flower-blue", 0x6495ED),
    ("deep-sky-blue", 0x00BFFF),
    ("dodger-blue", 0x1E90FF),
    ("light-blue", 0xADD8E6),
    ("sky-blue", 0x87CEEB),
    ("light-sky-blue", 0x87CEFA),
    ("midnight-blue", 0x191970),
    ("navy", 0x000080),
    ("dark-blue", 0x00008B),
    ("medium-blue", 0x0000CD),
    ("blue", 0x0000FF),
    ("royal-blue", 0x4169E1),
    ("blue-violet", 0x8A2BE2),
    ("indigo", 0x4B0082),
    ("dark-slate-blue", 0x483D8B),
    ("slate-blue", 0x6A5ACD),
    ("medium-slate-blue", 0x7B68EE),
    ("medium-purple", 0x9370DB),
    ("dark-magenta", 0x8B008B),
    ("dark-violet", 0x9400D3),
    ("dark-orchid", 0x9932CC),
    ("medium-orchid", 0xBA55D3),
    ("purple", 0x800080),
    ("thistle", 0xD8BFD8),
    ("plum", 0xDDA0DD),
    ("violet", 0xEE82EE),
    ("magenta", 0xFF00FF),
    ("orchid", 0xDA70D6),
    ("medium-violet-red", 0xC71585),
    ("pale-violet-red", 0xDB7093),
    ("deep-pink", 0xFF1493),
    ("hot-pink", 0xFF69B4),
    ("light-pink", 0xFFB6C1),
    ("pink", 0xFFC0CB),
    ("antique-white", 0xFAEBD7),
    ("beige", 0xF5F5DC),
    ("bisque", 0xFFE4C4),
    ("blanched-almond", 0xFFEBCD),
    ("wheat", 0xF5DEB3),
    ("corn-silk", 0xFFF8DC),
    ("lemon-chiffon", 0xFFFACD),
    ("light-golden-rod-yellow", 0xFAFAD2),
    ("light-yellow", 0xFFFFE0),
    ("saddle-brown", 0x8B4513),
    ("sienna", 0xA0522D),
    ("chocolate", 0xD2691E),
    ("peru", 0xCD853F),
    ("sandy-brown", 0xF4A460),
    ("burly-wood", 0xDEB887),
    ("tan", 0xD2B48C),
    ("rosy-brown", 0xBC8F8F),
    ("moccasin", 0xFFE4B5),
    ("navajo-white", 0xFFDEAD),
    ("peach-puff", 0xFFDAB9),
    ("misty-rose", 0xFFE4E1),
    ("lavender-blush", 0xFFF0F5),
    ("linen", 0xFAF0E6),
    ("old-lace", 0xFDF5E6),
    ("papaya-whip", 0xFFEFD5),
    ("sea-shell", 0xFFF5EE),
    ("mint-cream", 0xF5FFFA),
    ("slate-gray", 0x708090),
    ("light-slate-gray", 0x778899),
    ("light-steel-blue", 0xB0C4DE),
    ("lavender", 0xE6E6FA),
    ("floral-white", 0xFFFAF0),
    ("alice-blue", 0xF0F8FF),
    ("ghost-white", 0xF8F8FF),
    ("honeydew", 0xF0FFF0),
    ("ivory", 0xFFFFF0),
    ("azure", 0xF0FFFF),
    ("snow", 0xFFFAFA),
    ("black", 0x000000),
    ("dim-gray", 0x696969),
    ("gray", 0x808080),
    ("dark-gray", 0xA9A9A9),
    ("silver", 0xC0C0C0),
    ("light-gray", 0xD3D3D3),
    ("gainsboro", 0xDCDCDC),
    ("white-smoke", 0xF5F5F5),
    ("white", 0xFFFFFF),
];

/// A pattern for menu lines, and how to show those that match.
/// C: struct menucoloring
#[derive(Clone, Debug)]
pub(crate) struct MenuColorRule {
    pub(crate) pattern: Rc<Pattern>,
    pub(crate) style: ColorAttr,
}

/// The attribute `name` names, or `None`.
fn find_attribute(name: &str) -> Option<TextAttribute> {
    ATTRIBUTE_NAMES
        .iter()
        .chain(&ATTRIBUTE_ALIASES)
        .find(|(known, _)| fuzzy_match(name.as_bytes(), known.as_bytes(), b" -_", true))
        .map(|&(_, attribute)| attribute)
}

/// The color `name` names, or the number at its start, or `None`.
fn find_color(name: &str) -> Option<i32> {
    let found = COLOR_NAMES
        .iter()
        .chain(&COLOR_ALIASES)
        .find(|(known, _)| fuzzy_match(name.as_bytes(), known.as_bytes(), b" -_", true))
        .map(|&(_, color)| color);
    found
        .or_else(|| {
            let starts_with_digit = name.as_bytes().first().is_some_and(|&c| digit(c));
            starts_with_digit.then(|| leading_integer(name))
        })
        .filter(|color| (0..COLOR_COUNT).contains(color))
}

/// C: coloratt.c:attr2attrname()
pub(crate) fn attribute_name(attribute: i32) -> &'static str {
    ATTRIBUTE_NAMES
        .iter()
        .find(|(_, known)| known.0 == attribute)
        .map_or("", |&(name, _)| name)
}

/// C: coloratt.c:clr2colorname()
pub(crate) fn color_name(color: i32) -> &'static str {
    COLOR_NAMES
        .iter()
        .find(|&&(_, known)| known == color)
        .map_or("", |&(name, _)| name)
}

/// C: coloratt.c:color_attr_to_str()
pub(crate) fn style_name(style: &ColorAttr) -> String {
    format!(
        "{}&{}",
        color_name(style.color),
        attribute_name(style.attribute)
    )
}

/// A color by name, as `#rrggbb`, or `None`. One of the sixteen has
/// `BASIC_COLOR` set.
/// C: coloratt.c:check_enhanced_colors()
/// C: coloratt.c:colortable_to_int32()
pub(crate) fn enhanced_color(text: &str) -> Option<u32> {
    if let Some(color) = find_color(text) {
        return Some(color as u32 | BASIC_COLOR);
    }
    if let Some(digits) = text.strip_prefix('#') {
        // As C's sscanf("#%02x%02x%02x%c") reads it: each part skips white
        // space, then takes an optional sign and hexadecimal digits, two
        // characters at most; '-' negates it as an unsigned int.
        let mut rest = digits.as_bytes();
        let mut parts = [0u32; 3];
        let mut complete = true;
        for part in &mut parts {
            while let [b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r', after @ ..] = rest {
                rest = after;
            }
            let sign = usize::from(matches!(rest.first(), Some(b'+' | b'-')));
            let length = rest[sign..]
                .iter()
                .take(2 - sign)
                .take_while(|c| c.is_ascii_hexdigit())
                .count();
            if length == 0 {
                complete = false;
                break;
            }
            let value = rest[sign..sign + length].iter().fold(0, |value, &c| {
                value * 16
                    + char::from(c)
                        .to_digit(16)
                        .expect("take_while() kept only hexadecimal digits")
            });
            *part = if rest[0] == b'-' {
                value.wrapping_neg()
            } else {
                value
            };
            rest = &rest[sign + length..];
        }
        if complete {
            let [r, g, b] = parts;
            let color = (r << 16) | (g << 8) | b;
            // C returns the int32 -1, its "no color", for trailing text and
            // for parts whose bits make -1.
            return (rest.is_empty() && color != u32::MAX).then_some(color);
        }
    }
    let other_spelling =
        nethack_data::support::util::find_substring_ignore_case(text.as_bytes(), b"grey")
            .map(|at| format!("{}gray{}", &text[..at], &text[at + 4..]));
    let is = |name: &str| {
        let same = |text: &str| fuzzy_match(text.as_bytes(), name.as_bytes(), b" -_", true);
        same(text) || other_spelling.as_deref().is_some_and(same)
    };
    let at = NAMED_COLORS.iter().position(|&(name, _)| is(name))?;
    Some(if at < COLOR_COUNT as usize {
        at as u32 | BASIC_COLOR
    } else {
        NAMED_COLORS[at].1
    })
}

/// What color `color` is called.
/// C: coloratt.c:wc_color_name()
pub(crate) fn enhanced_color_name(color: u32) -> String {
    if color & BASIC_COLOR != 0 {
        return NAMED_COLORS[(color & !BASIC_COLOR) as usize].0.to_owned();
    }
    NAMED_COLORS[COLOR_COUNT as usize..]
        .iter()
        .find(|&&(_, value)| value == color)
        .map_or_else(|| format!("#{color:06x}"), |&(name, _)| name.to_owned())
}

/// Whether `text` has only hexadecimal digits and hyphens.
/// C: coloratt.c:onlyhexdigits()
fn only_hex_digits(text: &str) -> bool {
    text.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-')
}

/// A color as `r-g-b` in decimal, or by name.
/// C: coloratt.c:rgbstr_to_int32()
pub(crate) fn color_from_text(text: &str) -> Option<u32> {
    if text.is_empty() {
        return None;
    }
    if !only_hex_digits(text) {
        return enhanced_color(text);
    }
    if !text.bytes().all(|c| digit(c) || c == b'-') {
        return None;
    }
    // C overwrites the last part each time it finds another hyphen.
    let mut parts = text.split('-');
    let (r, g) = (parts.next()?, parts.next()?);
    let b = parts.next_back()?;
    let value = |part: &str| {
        (1..4)
            .contains(&part.len())
            .then(|| leading_integer(part) as u32)
    };
    Some((value(r)? << 16) | (value(g)? << 8) | value(b)?)
}

/// How far apart two colors look.
/// C: coloratt.c:color_distance()
fn color_distance(first: u32, second: u32) -> i32 {
    let part = |color: u32, shift: u32| ((color >> shift) & 0xff) as i32;
    let mean_red = (part(first, 16) + part(second, 16)) / 2;
    let difference = |shift| part(first, shift) - part(second, shift);
    let (r, g, b) = (difference(16), difference(8), difference(0));
    (((512 + mean_red) * r * r) >> 8) + 4 * g * g + (((767 - mean_red) * b * b) >> 8)
}

/// The red, green and blue of number `index` of a terminal's 256 colors, from
/// 16 on: a cube, then grays.
/// C: color_256_definitions[]
fn terminal_color(index: u16) -> u32 {
    const LEVELS: [u32; 6] = [0x00, 0x5f, 0x87, 0xaf, 0xd7, 0xff];
    if index >= 232 {
        (8 + 10 * (u32::from(index) - 232)) * 0x01_0101
    } else {
        let place = usize::from(index) - 16;
        (LEVELS[place / 36] << 16) | (LEVELS[place / 6 % 6] << 8) | LEVELS[place % 6]
    }
}

/// The number of the one of a terminal's 256 colors that looks most like
/// `color`.
/// C: coloratt.c:closest_color()
pub(crate) fn closest_terminal_color(color: u32) -> u16 {
    let exact = (16..256).find(|&index| terminal_color(index) == color);
    exact.unwrap_or_else(|| {
        (16..256)
            .min_by_key(|&index| color_distance(color, terminal_color(index)))
            .expect("16..256 is not empty")
    })
}

impl Game {
    /// Reads a color's name, and complains if there is none such.
    /// C: coloratt.c:match_str2clr()
    pub(super) fn read_color(&mut self, name: &str) -> Option<i32> {
        let color = find_color(name);
        if color.is_none() {
            self.config_error(&format!("Unknown color '{name:.60}'"));
        }
        color
    }

    /// Reads a text attribute's name; `complain` if there is none such.
    /// C: coloratt.c:match_str2attr()
    pub(crate) fn read_attribute(&mut self, name: &str, complain: bool) -> Option<i32> {
        let attribute = find_attribute(name);
        if attribute.is_none() && complain {
            self.config_error(&format!("Unknown text attribute '{name:.50}'"));
        }
        attribute.map(|attribute| attribute.0)
    }

    /// Reads a color and an attribute, with "&" between them, in either order,
    /// or only one of them.
    /// C: coloratt.c:color_attr_parse_str()
    pub(crate) fn read_style(&mut self, text: &str) -> Option<ColorAttr> {
        if let Some((first, second)) = text.split_once('&') {
            let mut color = self.read_color(first);
            let mut attribute = self.read_attribute(second, true);
            if color.is_none() && attribute.is_none() {
                color = self.read_color(second);
                attribute = self.read_attribute(first, true);
            }
            return Some(ColorAttr {
                color: color?,
                attribute: attribute?,
            });
        }
        if let Some(attribute) = self.read_attribute(text, false) {
            return Some(ColorAttr {
                color: NO_COLOR,
                attribute,
            });
        }
        Some(ColorAttr {
            color: self.read_color(text)?,
            attribute: TextAttribute::NONE.0,
        })
    }

    /// Asks for a color and an attribute, where `style` is what they are now.
    /// C: coloratt.c:query_color_attr()
    pub(crate) fn ask_style(&mut self, style: &ColorAttr, prompt: &str) -> Option<ColorAttr> {
        Some(ColorAttr {
            color: self.ask_color(Some(prompt), style.color)?,
            attribute: self.ask_attribute(Some(prompt), style.attribute)?,
        })
    }

    /// Asks for a text attribute. `None` if the player gives up.
    /// C: coloratt.c:query_attr()
    pub(crate) fn ask_attribute(&mut self, prompt: Option<&str>, default: i32) -> Option<i32> {
        let choices = ATTRIBUTE_NAMES.map(|(name, attribute)| MenuChoice {
            attribute: attribute.0,
            selected: attribute.0 == default,
            ..MenuChoice::new(0, name)
        });
        let prompt = prompt.unwrap_or("Pick an attribute");
        let picks = self.choose_from_menu(&choices, prompt, PICK_ONE)?;
        let picked = |at: usize| ATTRIBUTE_NAMES[picks[at]].1.0;
        Some(match picks.len() {
            // The one selected already was chosen, which toggled it off.
            0 => default,
            2 if picked(0) == default => picked(1),
            _ => picked(0),
        })
    }

    /// Asks for any number of text attributes, as `HL_*`. `None` if the player
    /// gives up or chooses nothing.
    /// C: coloratt.c:query_attr()
    pub(super) fn ask_attributes(&mut self, prompt: &str) -> Option<i32> {
        let choices = ATTRIBUTE_NAMES.map(|(name, attribute)| MenuChoice {
            attribute: attribute.0,
            selected: attribute == TextAttribute::NONE,
            ..MenuChoice::new(0, name)
        });
        let picks = self.choose_from_menu(&choices, prompt, PICK_ANY)?;
        if picks.is_empty() {
            return None;
        }
        // "None" was selected already; it does not count if there are others.
        const BITS: [i32; 7] = [
            HL_NONE, HL_BOLD, HL_DIM, HL_ITALIC, HL_ULINE, HL_BLINK, HL_INVERSE,
        ];
        let many = picks.len() > 1;
        let chosen = picks.iter().filter(|&&at| !(many && at == 0));
        Some(chosen.fold(0, |all, &at| all | BITS[at]))
    }

    /// Asks for a color. `None` if the player gives up.
    /// C: coloratt.c:query_color()
    pub(crate) fn ask_color(&mut self, prompt: Option<&str>, default: i32) -> Option<i32> {
        // Show each name in its color.
        let saved = self.options.use_color_name_patterns();
        let choices = COLOR_NAMES.map(|(name, color)| MenuChoice {
            selected: color == default,
            ..MenuChoice::new(0, name)
        });
        let picks = self.choose_from_menu(&choices, prompt.unwrap_or("Pick a color"), PICK_ONE);
        (
            self.options.instance_flags.use_menu_color,
            self.options.state.menu_color_rules,
        ) = saved;
        let picks = picks?;
        let picked = |at: usize| COLOR_NAMES[picks[at]].1;
        Some(match picks.len() {
            // The one selected already was chosen, which toggled it off.
            0 => default,
            2 if picked(0) == NO_COLOR => picked(1),
            _ => picked(0),
        })
    }

    /// Colors menu lines that match `text` from now on, and turns menu colors
    /// on. The newest rule counts first.
    /// C: coloratt.c:add_menu_coloring_parsed()
    pub(crate) fn add_menu_color_rule(&mut self, text: &str, style: ColorAttr) -> bool {
        match Pattern::new(text) {
            Ok(pattern) => {
                let pattern = Rc::new(pattern);
                self.options
                    .state
                    .menu_color_rules
                    .insert(0, MenuColorRule { pattern, style });
                self.options.instance_flags.use_menu_color = true;
                true
            }
            Err(why) => {
                self.config_error(&format!("Menucolor regex error: {why}"));
                false
            }
        }
    }

    /// Reads a rule for menu colors: `"pattern"=color&attribute`.
    /// C: coloratt.c:add_menu_coloring()
    pub(crate) fn read_menu_color_rule(&mut self, text: &str) -> bool {
        let text = &text[..text.floor_char_boundary(crate::interface::message::BUFSZ - 1)];
        let Some((pattern, style)) = text.split_once('=') else {
            self.config_error("Malformed MENUCOLOR");
            return false;
        };
        let style = collapsed(style);
        let (color, attribute) = match style.split_once('&') {
            Some((color, attribute)) => (color, Some(attribute)),
            None => (&*style, None),
        };
        let Some(color) = self.read_color(color) else {
            return false;
        };
        let attribute = match attribute {
            None => TextAttribute::NONE.0,
            Some(name) => match self.read_attribute(name, true) {
                Some(attribute) => attribute,
                None => return false,
            },
        };
        // Leave out quotes, if there are matching ones.
        let unquoted = pattern
            .chars()
            .next()
            .filter(|quote| matches!(quote, '"' | '\''))
            .and_then(|quote| {
                let rest = pattern.trim_end_matches(|c: char| c.is_ascii_whitespace());
                rest[1..].strip_suffix(quote)
            });
        self.add_menu_color_rule(unquoted.unwrap_or(pattern), ColorAttr { color, attribute })
    }
}

impl Options {
    /// Replaces the player's patterns for menu colors with the names of the
    /// colors, and returns what they were. Black and white are left out, since
    /// one of them is likely to be the background.
    /// C: coloratt.c:basic_menu_colors()
    fn use_color_name_patterns(&mut self) -> (bool, Vec<MenuColorRule>) {
        let rules = COLOR_NAMES
            .iter()
            .filter(|&&(_, color)| {
                ![i32::from(CLR_BLACK), i32::from(CLR_WHITE), NO_COLOR].contains(&color)
            })
            .map(|&(name, color)| MenuColorRule {
                pattern: Rc::new(Pattern::new(name).expect("the color names are valid patterns")),
                style: ColorAttr {
                    color,
                    attribute: TextAttribute::NONE.0,
                },
            })
            // The light colors first, whose names have the others' in them.
            .rev()
            .collect();
        (
            std::mem::replace(&mut self.instance_flags.use_menu_color, true),
            std::mem::replace(&mut self.state.menu_color_rules, rules),
        )
    }

    /// The style of menu line `text`, if a pattern matches it.
    /// C: windows.c:get_menu_coloring()
    pub(super) fn menu_line_style(&self, text: &str) -> Option<ColorAttr> {
        self.state
            .menu_color_rules
            .iter()
            .find(|rule| rule.pattern.matches(text))
            .map(|rule| rule.style.clone())
    }
}

/// `text` with runs of spaces as one, and none at either end.
/// C: hacklib.c:mungspaces()
pub fn collapsed(text: &str) -> String {
    let bytes = nethack_data::support::util::collapse_spaces(text.as_bytes());
    String::from_utf8(bytes).expect("removing ASCII spaces keeps UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_have_several_names() {
        assert_eq!(find_color("light-blue"), Some(12));
        assert_eq!(find_color("Bright Blue"), Some(12));
        assert_eq!(find_color("5"), Some(5));
        assert_eq!(find_color("16"), None);
        assert_eq!(find_color("reed"), None);
        assert_eq!(find_attribute("uline"), Some(TextAttribute::ULINE));
    }

    #[test]
    fn enhanced_colors_are_names_or_numbers() {
        assert_eq!(enhanced_color("red"), Some(1 | BASIC_COLOR));
        assert_eq!(enhanced_color("#ff8000"), Some(0x00ff_8000));
        assert_eq!(enhanced_color("#ff80001"), None);
        assert_eq!(enhanced_color("dark-slate-grey"), Some(0x2f4f4f));
        assert_eq!(color_from_text("255-128-0"), Some(0x00ff_8000));
        assert_eq!(color_from_text("255-128"), None);
        assert_eq!(color_from_text("abc"), None);
        assert_eq!(enhanced_color_name(0xff6347), "tomato");
        assert_eq!(enhanced_color_name(0x010203), "#010203");
        assert_eq!(enhanced_color_name(8 | BASIC_COLOR), "nocolor");
    }

    #[test]
    fn terminal_colors_are_a_cube_and_grays() {
        assert_eq!(terminal_color(16), 0);
        assert_eq!(terminal_color(208), 0xff8700);
        assert_eq!(terminal_color(255), 0xeeeeee);
        assert_eq!(closest_terminal_color(0xff8800), 208);
    }

    /// C's color_distance() in coloratt.c: red weighs more where the reds
    /// are high, blue where they are low, and green four times.
    #[test]
    fn color_distance_weighs_each_part_by_the_mean_red() {
        for (first, second, distance) in [
            (0x12_3456, 0x12_3456, 0),
            (0x00_0000, 0xff_0000, 162_308),
            (0xff_0000, 0x00_0000, 162_308),
            (0x00_0000, 0x00_ff00, 260_100),
            (0x00_0000, 0x00_00ff, 194_820),
            (0xff_ffff, 0x00_0000, 584_970),
            (0xff_0000, 0xfe_0000, 2),
            (0x01_0000, 0x00_0000, 2),
            (0x00_0100, 0x00_0000, 4),
            (0x00_0001, 0x00_0000, 2),
        ] {
            assert_eq!(
                color_distance(first, second),
                distance,
                "{first:06x} {second:06x}"
            );
        }
    }

    /// C's closest_color() in coloratt.c: an exact match among the 256, else
    /// the nearest by color_distance().
    #[test]
    fn the_closest_terminal_color_is_exact_or_nearest() {
        for (color, index) in [
            (0x00_0000, 16),
            (0xff_ffff, 231),
            (0x08_0808, 232),
            (0xee_eeee, 255),
            (0x00_0001, 16),
            (0x7f_7f7f, 244),
            (0x0d_0d0d, 232),
        ] {
            assert_eq!(closest_terminal_color(color), index, "{color:06x}");
        }
    }

    /// C's rgbstr_to_int32() in coloratt.c: three hyphenated parts of one to
    /// three decimal digits, the last part after the last hyphen; any other
    /// text is tried as a color name.
    #[test]
    fn color_text_has_three_short_decimal_parts() {
        for (text, color) in [
            ("0-0-0", Some(0)),
            ("12-34-56", Some(0x0c_2238)),
            ("1-2-3-4", Some(0x01_0204)),
            ("999-0-0", Some(999 << 16)),
            ("", None),
            ("1--3", None),
            ("1-2-", None),
            ("-1-2-3", None),
            ("1234-5-6", None),
            ("ff-00-00", None),
            ("red", Some(1 | BASIC_COLOR)),
            // Not hexadecimal, so a name, which atoi() reads as color 1.
            ("1-2-3x", Some(1 | BASIC_COLOR)),
            ("16-x", None),
        ] {
            assert_eq!(color_from_text(text), color, "{text:?}");
        }
    }

    /// C's check_enhanced_colors() in coloratt.c: "#rrggbb" with nothing
    /// after it; text that does not scan as three parts is tried as a name.
    #[test]
    fn hex_colors_have_three_parts_and_nothing_after() {
        for (text, color) in [
            ("#ABCDEF", Some(0xab_cdef)),
            ("#000000", Some(0)),
            ("#fff", None),
            ("#ff8000 ", None),
            ("#1g2233", None),
        ] {
            assert_eq!(enhanced_color(text), color, "{text:?}");
        }
    }

    /// C's check_enhanced_colors() in coloratt.c scans "#%02x%02x%02x%c":
    /// each part skips white space, then takes at most two characters, a
    /// sign counting as one; a minus negates the part as an unsigned int,
    /// whose bits run into the parts before it. A total of -1 is C's "no
    /// color"; a character after the third part refuses the text without
    /// trying it as a name.
    #[test]
    fn hex_color_parts_are_read_as_scanf_reads_them() {
        for (text, color) in [
            ("#+1+2+3", Some(0x01_0203)),
            ("# 1 2 3", Some(0x01_0203)),
            ("#1 2 3", Some(0x01_0203)),
            ("#\t1\n2\x0b3", Some(0x01_0203)),
            ("#+f+f+f", Some(0x0f_0f0f)),
            ("#12345", Some(0x12_3405)),
            ("#ff80 0", Some(0x00ff_8000)),
            ("#-0-0-0", Some(0)),
            ("#-1ff00", Some(u32::MAX << 8)),
            ("#-1-1-1", None),
            ("# +1 -1 ff", None),
            ("#+-12", None),
            ("#++1", None),
            ("#+", None),
            ("# ", None),
            ("#0x1234", None),
            ("#12340x", None),
            ("#12-g", None),
            ("#12 34 56 ", None),
            ("#1234567", None),
        ] {
            assert_eq!(enhanced_color(text), color, "{text:?}");
        }
    }

    /// C's clr2colorname(), attr2attrname() and color_attr_to_str() in
    /// coloratt.c: the first name in each table, not an alias.
    #[test]
    fn colors_and_attributes_go_by_their_first_names() {
        assert_eq!(color_name(12), "light blue");
        assert_eq!(color_name(5), "magenta");
        assert_eq!(color_name(8), "no color");
        assert_eq!(attribute_name(0), "none");
        assert_eq!(attribute_name(4), "underline");
        assert_eq!(attribute_name(7), "inverse");
        let style = ColorAttr {
            color: 12,
            attribute: 4,
        };
        assert_eq!(style_name(&style), "light blue&underline");
    }
}
