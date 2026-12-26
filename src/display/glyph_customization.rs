// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from glyphs.c, utf8map.c and coloratt.c. The
// Git history records each change and its date.
//
// Copyright (c) Michael Allison, 2021.
// Copyright (c) Pasi Kallinen, 2024
// NetHack may be freely redistributed.  See license for details.

//! Colors and Unicode characters that symbol sets and players give to single
//! glyphs, and the names of glyphs (`G_...`).
//! C: glyphs.c
//! C: utf8map.c

use std::collections::HashMap;

use crate::display::symbols::{GraphicsSet, SYM_MON, SYM_OC, SYM_PCHAR, SymbolHandling};
use crate::display::{Display, glyph_is_monster, glyph_map_symbol, glyph_species};
use crate::game::Game;
use crate::game::Options;
use crate::interface::pick_position::glyph_is_object;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;
use nethack_data::tables::{LOADSYMS, OBJECTS};

/// The customizations of one symbol set.
/// C: struct symset_customization
#[derive(Clone, Debug, Default)]
pub(crate) struct Customizations {
    /// Glyphs and their colors, and the symbol set they came with.
    /// C: custom_nhcolor
    colors: (String, Vec<(i32, u32)>),
    /// Glyphs and their characters.
    /// C: custom_ureps
    characters: (String, Vec<(i32, u32)>),
}

/// What a name names.
/// C: struct find_struct
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NamedGlyphs {
    One(i32),
    /// Every glyph of a map symbol, of a class of monsters or of an object.
    MapSymbol(u32),
    MonsterClass(i8),
    Object(i32),
}

/// Remembers `value` for `glyph` in the list that came with set `name`.
/// C: glyphs.c:add_custom_nhcolor_entry()
/// C: glyphs.c:find_matching_customization()
/// C: utf8map.c:add_custom_urep_entry()
fn remember(list: &mut (String, Vec<(i32, u32)>), name: &str, glyph: i32, value: u32) {
    if list.1.is_empty() {
        name.clone_into(&mut list.0);
    }
    let known = (list.0 == name)
        .then(|| list.1.iter_mut().find(|(known, _)| *known == glyph))
        .flatten();
    match known {
        Some((_, old)) => *old = value,
        None => list.1.push((glyph, value)),
    }
}

/// The code point that `text` gives as `U+` and up to seven hexadecimal
/// digits (C stops reading after the seventh), or 0.
/// C: utf8map.c:unicode_val()
fn code_point(text: &str) -> u32 {
    let Some(digits) = text
        .strip_prefix(['U', 'u'])
        .and_then(|t| t.strip_prefix('+'))
    else {
        return 0;
    };
    let end = digits
        .bytes()
        .take(7)
        .take_while(u8::is_ascii_hexdigit)
        .count();
    u32::from_str_radix(&digits[..end], 16).unwrap_or(0)
}

/// `text` as part of a glyph's name: in lower case, with "_" for what is
/// neither letter nor digit.
/// C: glyphs.c:fix_glyphname()
fn as_glyph_name(text: &str) -> String {
    text.bytes()
        .map(|c| match c {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => char::from(c.to_ascii_lowercase()),
            _ => '_',
        })
        .collect()
}

/// The name of object type `kind` in glyph names; `None` for types that have
/// none.
fn object_glyph_name(kind: i32) -> Option<String> {
    let kind = ObjectTypeId(kind as i16);

    if (kind > SCR_STINKING_CLOUD && kind < SCR_MAIL) || (kind > WAN_LIGHTNING && kind < GOLD_PIECE)
    {
        return None;
    }
    let prefix = match kind {
        _ if (WAN_LIGHT..=WAN_LIGHTNING).contains(&kind) => "wand of ",
        SPE_BLANK_PAPER => "",
        _ if kind >= SPE_DIG && kind < SPE_BLANK_PAPER => "spellbook of ",
        _ if (SCR_ENCHANT_ARMOR..=SCR_STINKING_CLOUD).contains(&kind) => "scroll of ",
        // Like C, "flask of nwater" (UB-088).
        POT_WATER => "flask of n",
        _ if kind >= POT_GAIN_ABILITY && kind < POT_WATER => "potion of ",
        _ if (RIN_ADORNMENT..=RIN_PROTECTION_FROM_SHAPE_CHAN).contains(&kind) => "ring of ",

        LAND_MINE => "unset ",
        _ => "",
    };
    let name = match kind {
        SCR_BLANK_PAPER => "blank scroll",
        SPE_BLANK_PAPER => "blank spellbook",
        SLIME_MOLD => "slime mold",
        _ => {
            let object = &OBJECTS[kind.index()];
            object.name.or(object.description).unwrap_or_default()
        }
    };
    Some(format!("{prefix}{name}"))
}

/// The name of map symbol `symbol`, without its "S_".
/// C: glyphs.c:get_cmap_offset()
fn map_symbol_name(symbol: u32) -> &'static str {
    LOADSYMS
        .iter()
        .filter(|known| known.range == SYM_PCHAR)
        .nth(symbol as usize)
        .and_then(|known| known.name)
        .map_or("", |name| &name[2..])
}

/// The name of `glyph`, which starts with "G_"; `None` for a glyph that has
/// none.
/// C: glyphs.c:compose_glyph_name()
pub(crate) fn glyph_name(glyph: i32) -> Option<String> {
    let monster = |offset: i32| nethack_data::tables::monster_identifier(offset as usize);
    // Each range of glyphs for monsters, the highest first.
    let of_monsters = [
        (GLYPH_STATUE_FEM_PILETOP_OFF, "piletop_statue_of_female_"),
        (GLYPH_STATUE_MALE_PILETOP_OFF, "piletop_statue_of_male_"),
        (GLYPH_BODY_PILETOP_OFF, "piletop_body_"),
        (GLYPH_OBJ_PILETOP_OFF, ""),
        (GLYPH_STATUE_FEM_OFF, "statue_of_female_"),
        (GLYPH_STATUE_MALE_OFF, "statue_of_male_"),
        (GLYPH_WARNING_OFF, ""),
        (GLYPH_OBJ_OFF, ""),
        (GLYPH_RIDDEN_FEM_OFF, "ridden_female_"),
        (GLYPH_RIDDEN_MALE_OFF, "ridden_male_"),
        (GLYPH_BODY_OFF, "body_"),
        (GLYPH_DETECT_FEM_OFF, "detected_female_"),
        (GLYPH_DETECT_MALE_OFF, "detected_male_"),
        (GLYPH_INVIS_OFF, ""),
        (GLYPH_PET_FEM_OFF, "pet_female_"),
        (GLYPH_PET_MALE_OFF, "pet_male_"),
        (GLYPH_MON_FEM_OFF, "female_"),
        (GLYPH_MON_MALE_OFF, "male_"),
    ];
    let text = if glyph >= GLYPH_NOTHING_OFF {
        "nothing".to_owned()
    } else if glyph >= GLYPH_UNEXPLORED_OFF {
        "unexplored".to_owned()
    } else if (GLYPH_CMAP_STONE_OFF..GLYPH_WARNING_OFF).contains(&glyph) {
        map_glyph_name(glyph)?
    } else {
        let &(start, prefix) = of_monsters
            .iter()
            .find(|&&(start, _)| glyph >= start)
            .expect("the last range starts at glyph 0, and callers pass no negative glyph");
        let offset = glyph - start;
        match start {
            GLYPH_OBJ_PILETOP_OFF => format!("piletop_{}", object_glyph_name(offset)?),
            GLYPH_OBJ_OFF => object_glyph_name(offset)?,
            GLYPH_WARNING_OFF => format!("warning{offset}"),
            GLYPH_INVIS_OFF => "invisible".to_owned(),
            _ => format!("{prefix}{}", monster(offset)),
        }
    };
    Some(format!("G_{}", as_glyph_name(&text)))
}

/// The name of a glyph of the map, an effect, a swallowing monster or an
/// explosion; `None` for the stomach of a monster that cannot engulf.
/// C: glyphs.c:compose_glyph_name()
fn map_glyph_name(glyph: i32) -> Option<String> {
    const ALTARS: [&str; 4] = ["unaligned", "chaotic", "neutral", "lawful"];
    const ZAPS: [&str; 8] = [
        "missile",
        "fire",
        "frost",
        "sleep",
        "death",
        "lightning",
        "poison gas",
        "acid",
    ];
    const SWALLOW_SIDES: [&str; 8] = [
        "top left",
        "top center",
        "top right",
        "middle left",
        "middle right",
        "bottom left",
        "bottom center",
        "bottom right",
    ];
    const EXPLOSIONS: [&str; 7] = [
        "dark", "noxious", "muddy", "wet", "magical", "fiery", "frosty",
    ];
    const EXPLOSION_SIDES: [&str; 9] = ["tl", "tc", "tr", "ml", "mc", "mr", "bl", "bc", "br"];
    let symbol = glyph_map_symbol(glyph);
    let name = map_symbol_name(symbol);
    if glyph >= GLYPH_EXPLODE_OFF {
        let offset = (glyph - GLYPH_EXPLODE_OFF) as usize;
        return Some(format!(
            "{} expl_{}",
            EXPLOSIONS[offset / 9],
            EXPLOSION_SIDES[offset % 9]
        ));
    }
    if glyph >= GLYPH_SWALLOW_OFF {
        let offset = (glyph - GLYPH_SWALLOW_OFF) as usize;
        if !nethack_data::tables::MONSTERS[offset / 8].has_attack_type(AT_ENGL) {
            return None;
        }
        let monster = nethack_data::tables::monster_identifier(offset / 8);
        return Some(format!("swallow {monster} {}", SWALLOW_SIDES[offset % 8]));
    }
    if glyph >= GLYPH_CMAP_C_OFF {
        return Some(name.to_owned());
    }
    if glyph >= GLYPH_ZAP_OFF {
        let offset = (glyph - GLYPH_ZAP_OFF) as usize;
        return Some(format!("{} zap {name}", ZAPS[offset / 4]));
    }
    if glyph >= GLYPH_CMAP_B_OFF {
        return Some(name.to_owned());
    }
    if glyph >= GLYPH_ALTAR_OFF {
        let offset = (glyph - GLYPH_ALTAR_OFF) as usize;
        return Some(match ALTARS.get(offset) {
            Some(god) => format!("{god}_{name}"),
            None => "altar other".to_owned(),
        });
    }
    if glyph >= GLYPH_CMAP_A_OFF {
        return Some(name.to_owned());
    }
    if glyph >= GLYPH_CMAP_MAIN_OFF {
        const BRANCHES: [&str; 5] = ["main", "mines", "gehennom", "knox", "sokoban"];
        let offset = (glyph - GLYPH_CMAP_MAIN_OFF) as usize;
        return Some(format!("{name}_{}", BRANCHES[offset / 11]));
    }
    Some("stone substrate".to_owned())
}

/// The object type that `glyph` shows: an object, a body or a statue.
/// C macro: display.h:glyph_to_obj()
fn object_kind_of(glyph: i32) -> Option<i32> {
    match glyph {
        GLYPH_OBJ_OFF..GLYPH_CMAP_OFF => Some(glyph - GLYPH_OBJ_OFF),
        GLYPH_OBJ_PILETOP_OFF..GLYPH_BODY_PILETOP_OFF => Some(glyph - GLYPH_OBJ_PILETOP_OFF),
        GLYPH_BODY_OFF..GLYPH_RIDDEN_OFF
        | GLYPH_BODY_PILETOP_OFF..GLYPH_STATUE_MALE_PILETOP_OFF => Some(i32::from(CORPSE.0)),
        GLYPH_STATUE_OFF..GLYPH_PILETOP_OFF
        | GLYPH_STATUE_MALE_PILETOP_OFF..GLYPH_UNEXPLORED_OFF => Some(i32::from(STATUE.0)),
        _ => None,
    }
}

impl Game {
    /// As `add_glyph_customization_to()`, for the set whose file was read last.
    pub(crate) fn add_glyph_customization(&mut self, text: &str) -> bool {
        // C keeps the number of the last set read, which is the primary one
        // unless the Rogue level's was read since.
        let set = self.display.last_symbol_set_read;
        self.add_glyph_customization_to(text, set)
    }

    /// Reads a customization, `name:U+code/color`, with either part, for the
    /// glyphs that have the name. False if there are none.
    /// C: glyphs.c:glyphrep_to_custom_map_entries()
    /// C: glyphs.c:glyph_find_core()
    /// C: glyphs.c:to_custom_symset_entry_callback()
    /// C: glyphs.c:match_glyph()
    /// C: glyphs.c:glyphrep()
    pub(super) fn add_glyph_customization_to(&mut self, text: &str, set: GraphicsSet) -> bool {
        let mut name = text;
        let mut character = None;
        let mut color_text = None;
        // The last of each counts, as in C.
        let mut rest = text;
        let mut first = true;
        let mut separator = ' ';
        while !rest.is_empty() || separator != ' ' {
            let end = rest.find([':', '/']);
            let part = &rest[..end.unwrap_or(rest.len())];
            if first {
                name = part;
                first = false;
            } else if separator == ':' {
                character = Some(part);
            } else {
                color_text = Some(part);
            }
            let Some(end) = end else { break };
            separator = char::from(rest.as_bytes()[end]);
            rest = &rest[end + 1..];
        }
        let name = name.strip_prefix(' ').unwrap_or(name);
        let code = character.map_or(0, |text| code_point(text.trim_start_matches(' ')));
        // Black is marked, to tell it from no color.
        let color = color_text
            .map(|text| text.strip_prefix(' ').unwrap_or(text))
            .and_then(crate::interface::colors::color_from_text)
            .map_or(0, |color| {
                if color == 0 {
                    crate::interface::colors::BASIC_COLOR
                } else {
                    color
                }
            });
        let Some(named) = self.display.named_glyphs(name) else {
            return false;
        };
        let glyphs: Vec<i32> = match named {
            NamedGlyphs::One(glyph) => vec![glyph],
            _ => (0..MAX_GLYPH)
                .filter(|&glyph| match named {
                    NamedGlyphs::MapSymbol(symbol) => glyph_map_symbol(glyph) == symbol,
                    NamedGlyphs::MonsterClass(class) => {
                        glyph_is_monster(glyph)
                            && glyph_species(glyph).is_some_and(|species| {
                                self.catalog.monster_types[species.index()].symbol == class
                            })
                    }
                    NamedGlyphs::Object(object) => {
                        glyph_is_object(glyph) && object_kind_of(glyph) == Some(object)
                    }
                    NamedGlyphs::One(_) => false,
                })
                .collect(),
        };
        let is_character =
            code != 0 && nethack_data::support::util::unicode_to_utf8(code as i32).is_some();
        let set_name = self.display.symbols.sets[set as usize].name.clone();
        for glyph in glyphs {
            if !is_character && color == 0 {
                continue;
            }
            let Some(set_name) = &set_name else {
                // C says so once for characters and once for colors.
                for (bit, given) in [(1, is_character), (2, color != 0)] {
                    if given && self.display.customization_complaints & bit == 0 {
                        self.display.customization_complaints |= bit;
                        self.config_error("Unimplemented customization feature, ignoring for now");
                    }
                }
                continue;
            };
            let customizations = &mut self.display.symbols.customizations[set as usize];
            if is_character {
                remember(&mut customizations.characters, set_name, glyph, code);
            }
            if color != 0 {
                remember(&mut customizations.colors, set_name, glyph, color);
            }
        }
        true
    }

    /// Once the appearances of objects are shuffled, gives each object the
    /// customization of what it looks like.
    /// C: glyphs.c:maybe_shuffle_customizations()
    /// C: glyphs.c:shuffle_customizations()
    pub(crate) fn shuffle_customizations(&mut self) {
        if !std::mem::take(&mut self.options.instance_flags.pending_customizations) {
            return;
        }
        let appearances: Vec<usize> = (self.catalog.object_types.description_index.iter())
            .map(|&at| at as usize)
            .collect();
        for start in [GLYPH_OBJ_OFF, GLYPH_OBJ_PILETOP_OFF] {
            let start = start as usize;
            let before = self.display.glyph_map[start..start + appearances.len()].to_vec();
            for (kind, &appearance) in appearances.iter().enumerate() {
                let entry = &mut self.display.glyph_map[start + kind];
                entry.character = before[appearance].character;
                entry.custom_color = before[appearance].custom_color;
                entry.terminal_color = before[appearance].terminal_color;
            }
        }
    }
}

impl Display {
    /// Puts the customizations of set `set` into the glyph map.
    /// C: glyphs.c:apply_customizations()
    /// C: utf8map.c:set_map_u()
    /// C: coloratt.c:set_map_customcolor()
    pub(crate) fn apply_customizations(
        &mut self,
        options: &mut Options,
        set: GraphicsSet,
        characters: bool,
        colors: bool,
    ) {
        let customizations = &self.symbols.customizations[set as usize];
        let is_unicode = self.symbols.sets[set as usize].handling == SymbolHandling::Utf8;
        if options.instance_flags.customsymbols && characters && is_unicode {
            for &(glyph, code) in &customizations.characters.1 {
                self.glyph_map[glyph as usize].character = char::from_u32(code);
            }
        }
        if options.instance_flags.customcolors && colors {
            for &(glyph, color) in &customizations.colors.1 {
                let entry = &mut self.glyph_map[glyph as usize];
                entry.custom_color = color;
                entry.terminal_color = crate::interface::colors::closest_terminal_color(color);
            }
        }
        options.instance_flags.pending_customizations =
            !customizations.characters.1.is_empty() || !customizations.colors.1.is_empty();
    }

    /// C: glyphs.c:reset_customcolors()
    pub(crate) fn reset_custom_colors(&mut self, options: &mut Options) {
        self.clear_custom_colors();
        self.apply_customizations(options, self.symbols.current_graphics, false, true);
    }

    /// C: utf8map.c:reset_customsymbols()
    pub(crate) fn reset_custom_symbols(&mut self, options: &mut Options) {
        self.clear_custom_characters();
        self.apply_customizations(options, self.symbols.current_graphics, true, false);
    }

    /// The glyphs that `id` names, a glyph's own name or a symbol's. Glyph
    /// names are looked up in an index made the first time; where two glyphs
    /// have one name, the first counts.
    /// C: glyphs.c:parse_id()
    /// C: glyphs.c:find_glyph_in_hashtable()
    /// C: glyphs.c:populate_glyphname_hash_indices()
    /// C: glyphs.c:cmp_glyphname_entry()
    /// C: glyphs.c:glyph_hash()
    fn named_glyphs(&mut self, id: &str) -> Option<NamedGlyphs> {
        if id.starts_with("G_") {
            let names = self.glyph_names.get_or_insert_with(|| {
                let mut names = HashMap::new();
                for glyph in 0..MAX_GLYPH {
                    if let Some(name) = glyph_name(glyph) {
                        names.entry(name.to_ascii_lowercase()).or_insert(glyph);
                    }
                }
                names
            });
            return names
                .get(&id.to_ascii_lowercase())
                .map(|&glyph| NamedGlyphs::One(glyph));
        }
        let name = id.strip_prefix("S_")?;
        let position = |range: i32| {
            LOADSYMS
                .iter()
                .filter(|known| known.range == range)
                .position(|known| {
                    known
                        .name
                        .is_some_and(|known| known[2..].eq_ignore_ascii_case(name))
                })
        };
        if let Some(symbol) = position(SYM_PCHAR) {
            return Some(NamedGlyphs::MapSymbol(symbol as u32));
        }
        if let Some(class) = position(SYM_OC) {
            // C compares the class's number with those of objects, so that a
            // class names one object (UB-089, bug-compatible with C).
            return Some(NamedGlyphs::Object(class as i32));
        }
        position(SYM_MON).map(|class| NamedGlyphs::MonsterClass(class as i8 + 1))
    }

    /// C: glyphs.c:clear_all_glyphmap_colors()
    pub(super) fn clear_custom_colors(&mut self) {
        for entry in &mut self.glyph_map {
            entry.custom_color = 0;
            entry.terminal_color = 0;
        }
    }

    /// C: utf8map.c:free_all_glyphmap_u()
    pub(super) fn clear_custom_characters(&mut self) {
        for entry in &mut self.glyph_map {
            entry.character = None;
        }
        for entry in self.glyph_buffer.borrow_mut().rows.iter_mut().flatten() {
            entry.glyph_map.character = None;
        }
    }
}

/// The names of all glyphs, each with its number, after the commit the
/// source came from (`git_hash`) if the build knows it.
/// C: glyphs.c:dump_all_glyphnames()
/// C: glyphs.c:parse_id()
pub(crate) fn all_glyph_names(git_hash: Option<&str>) -> String {
    let header = git_hash.map(|hash| format!("NetHack Git SHA: {hash}\n\n"));
    header
        .into_iter()
        .chain(
            (0..MAX_GLYPH)
                .filter_map(|glyph| glyph_name(glyph).map(|name| format!("({glyph:04}) {name}\n"))),
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_have_names() {
        let name = |glyph| glyph_name(glyph).expect("a name");
        assert_eq!(name(GLYPH_MON_MALE_OFF), "G_male_giant_ant");
        assert_eq!(name(GLYPH_CMAP_STONE_OFF), "G_stone_substrate");
        assert_eq!(name(GLYPH_NOTHING_OFF), "G_nothing");
        assert_eq!(name(GLYPH_WARNING_OFF + 3), "G_warning3");
    }

    #[test]
    fn codes_are_hexadecimal() {
        assert_eq!(code_point("U+2591"), 0x2591);
        assert_eq!(code_point("u+41 "), 0x41);
        assert_eq!(code_point("2591"), 0);
    }

    /// C's unicode_val() in utf8map.c: "U+" or "u+" and then hexadecimal
    /// digits of either case, read up to the first other character or the
    /// seventh digit; anything else is 0.
    #[test]
    fn code_points_stop_at_the_first_other_character() {
        let cases = [
            ("U+abcDEF", 0xab_cdef),
            ("U+0041", 0x41),
            ("U+1234567", 0x123_4567),
            ("U+12345678", 0x123_4567),
            ("U+0001F600", 0x1F60),
            ("U+12G4", 0x12),
            ("U+", 0),
            ("U+G1", 0),
            ("U-41", 0),
            ("X+41", 0),
            ("", 0),
        ];
        for (text, value) in cases {
            assert_eq!(code_point(text), value, "{text:?}");
        }
    }

    /// C's fix_glyphname() in glyphs.c: capitals become small letters,
    /// digits stay, and everything else that is not a small letter becomes
    /// an underscore.
    #[test]
    fn glyph_names_keep_only_small_letters_and_digits() {
        let cases = [
            ("Giant Ant", "giant_ant"),
            ("S_vwall2", "s_vwall2"),
            ("flask of nwater", "flask_of_nwater"),
            ("a-b'c.d", "a_b_c_d"),
            ("", ""),
        ];
        for (text, name) in cases {
            assert_eq!(as_glyph_name(text), name, "{text:?}");
        }
    }

    /// C's compose_glyph_name() in glyphs.c, for monsters, bodies and
    /// statues: each kind of glyph adds its own prefix to the monster's
    /// name.
    #[test]
    fn monster_body_and_statue_glyphs_are_named_by_kind() {
        let archeologist = i32::from(PM_ARCHEOLOGIST.0);
        let cases = [
            (GLYPH_MON_FEM_OFF + archeologist, "G_female_archeologist"),
            (GLYPH_PET_MALE_OFF, "G_pet_male_giant_ant"),
            (GLYPH_PET_FEM_OFF, "G_pet_female_giant_ant"),
            (GLYPH_INVIS_OFF, "G_invisible"),
            (GLYPH_DETECT_FEM_OFF, "G_detected_female_giant_ant"),
            (GLYPH_RIDDEN_MALE_OFF, "G_ridden_male_giant_ant"),
            (GLYPH_BODY_OFF + archeologist, "G_body_archeologist"),
            (GLYPH_BODY_PILETOP_OFF, "G_piletop_body_giant_ant"),
            (GLYPH_STATUE_FEM_OFF, "G_statue_of_female_giant_ant"),
            (
                GLYPH_STATUE_MALE_PILETOP_OFF,
                "G_piletop_statue_of_male_giant_ant",
            ),
            (GLYPH_UNEXPLORED_OFF, "G_unexplored"),
        ];
        for (glyph, name) in cases {
            assert_eq!(glyph_name(glyph).as_deref(), Some(name), "glyph {glyph}");
        }
    }

    /// C's compose_glyph_name() in glyphs.c, for objects: wands, scrolls,
    /// potions and rings get their class's words, water is "flask of n"
    /// water (UB-088), the blank papers and slime mold have names of their
    /// own, and the unused scroll and wand slots have no name.
    #[test]
    fn object_glyphs_are_named_with_their_class() {
        let object = |kind: ObjectTypeId| GLYPH_OBJ_OFF + i32::from(kind.0);
        let cases = [
            (GLYPH_OBJ_OFF, Some("G_strange_object")),
            (object(WAN_LIGHT), Some("G_wand_of_light")),
            (object(POT_WATER), Some("G_flask_of_nwater")),
            (object(SCR_BLANK_PAPER), Some("G_blank_scroll")),
            (object(SPE_BLANK_PAPER), Some("G_blank_spellbook")),
            (object(SCR_MAIL), Some("G_mail")),
            (object(SLIME_MOLD), Some("G_slime_mold")),
            (
                GLYPH_OBJ_PILETOP_OFF + i32::from(LAND_MINE.0),
                Some("G_piletop_unset_land_mine"),
            ),
            (object(SCR_STINKING_CLOUD) + 1, None),
            (object(SCR_MAIL) - 1, None),
            (object(WAN_LIGHTNING) + 1, None),
        ];
        for (glyph, name) in cases {
            assert_eq!(glyph_name(glyph).as_deref(), name, "glyph {glyph}");
        }
    }

    /// C's compose_glyph_name() in glyphs.c, for the map: walls name their
    /// branch, altars their alignment, zaps their beam, swallow glyphs their
    /// monster (none for one that cannot engulf) and explosions their kind.
    #[test]
    fn map_glyphs_are_named_by_their_set() {
        let fog_cloud = i32::from(PM_FOG_CLOUD.0);
        let cases = [
            (GLYPH_CMAP_MAIN_OFF + 1, Some("G_hwall_main")),
            (GLYPH_CMAP_MINES_OFF, Some("G_vwall_mines")),
            (GLYPH_CMAP_SOKO_OFF + 10, Some("G_trwall_sokoban")),
            (GLYPH_CMAP_A_OFF, Some("G_ndoor")),
            (GLYPH_ALTAR_OFF, Some("G_unaligned_altar")),
            (GLYPH_ALTAR_OFF + 3, Some("G_lawful_altar")),
            (GLYPH_ALTAR_OFF + 4, Some("G_altar_other")),
            (GLYPH_CMAP_B_OFF, Some("G_grave")),
            (GLYPH_ZAP_OFF + 4 + 3, Some("G_fire_zap_rslant")),
            (GLYPH_ZAP_OFF + 4 * 7, Some("G_acid_zap_vbeam")),
            (GLYPH_CMAP_C_OFF, Some("G_digbeam")),
            (
                GLYPH_SWALLOW_OFF + (fog_cloud << 3),
                Some("G_swallow_fog_cloud_top_left"),
            ),
            (
                GLYPH_SWALLOW_OFF + (fog_cloud << 3) + 7,
                Some("G_swallow_fog_cloud_bottom_right"),
            ),
            (GLYPH_SWALLOW_OFF, None), // a giant ant cannot engulf
            (GLYPH_EXPLODE_OFF + 9 * 5 + 4, Some("G_fiery_expl_mc")),
            (GLYPH_EXPLODE_OFF, Some("G_dark_expl_tl")),
        ];
        for (glyph, name) in cases {
            assert_eq!(glyph_name(glyph).as_deref(), name, "glyph {glyph}");
        }
    }

    /// C's glyph_to_obj() in display.h: bodies are corpses and statues
    /// statues, in their pile-top forms too; other glyphs are no object.
    #[test]
    fn object_of_a_glyph_counts_bodies_and_statues() {
        let corpse = Some(i32::from(CORPSE.0));
        let statue = Some(i32::from(STATUE.0));
        let cases = [
            (GLYPH_OBJ_OFF, Some(0)),
            (GLYPH_OBJ_OFF + 5, Some(5)),
            (GLYPH_CMAP_OFF - 1, Some(i32::from(NUM_OBJECTS) - 1)),
            (GLYPH_OBJ_PILETOP_OFF + 7, Some(7)),
            (GLYPH_BODY_OFF, corpse),
            (GLYPH_BODY_PILETOP_OFF + 3, corpse),
            (GLYPH_STATUE_MALE_OFF, statue),
            (GLYPH_STATUE_FEM_OFF + 3, statue),
            (GLYPH_STATUE_FEM_PILETOP_OFF, statue),
            (GLYPH_CMAP_OFF, None),
            (GLYPH_MON_OFF, None),
            (GLYPH_UNEXPLORED_OFF, None),
        ];
        for (glyph, kind) in cases {
            assert_eq!(object_kind_of(glyph), kind, "glyph {glyph}");
        }
    }
}
