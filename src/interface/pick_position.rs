// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from getpos.c, hack.c, selvar.c and cmd.c.
// The Git history records each change and its date.
//
// Copyright (c) Pasi Kallinen, 2023.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) 2024 by Pasi Kallinen
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Picking a map position with the cursor (`getpos.c`): moving it with the
//! movement keys, jumping to monsters, objects, doors and the like or to a
//! map symbol, describing each spot it passes (`autodescribe`), and
//! picking a spot.
//!
//! C: getpos.c

use crate::command::{
    MV_RUN, MV_RUSH, MV_WALK, command_function, direction_from_delta, visible_control,
};
use crate::display::{glyph_is_map_symbol, glyph_is_monster, glyph_map_symbol};
use crate::dungeon::level::{COLNO, Level, ROWNO, Terrain};
use crate::game::{Game, Hero, Options};
use crate::interface::key_bindings::SpecialKey;
use crate::interface::message::{NO_CURS_ON_U, OVERRIDE_MSGTYPE, SUPPRESS_HISTORY};
use crate::interface::window::{Input, TextAttribute, WindowId, WindowKind};
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, NO_COLOR, PICK_ONE,
};
use nethack_data::support::coord::Coord;
use nethack_data::tables::DEFSYMS;
use nethack_data::tables::ids::*;

/// How a position was picked.
/// C: enum getpos_retval
const LOOK_TRADITIONAL: i32 = 0;
pub(crate) const LOOK_QUICK: i32 = 1;
pub(crate) const LOOK_ONCE: i32 = 2;
pub(crate) const LOOK_VERBOSE: i32 = 3;

/// C: TIP_GETPOS
const TIP_GETPOS: u32 = 3;
/// C: TIP_ENHANCE
pub(crate) const TIP_ENHANCE: u32 = 0;
/// C: TIP_SWIM
pub(crate) const TIP_SWIM: u32 = 1;
/// C: TIP_UNTRAP_MON
pub(crate) const TIP_UNTRAP_MONSTER: u32 = 2;

/// What `m`, `o`, `d`, `x`, `a` and `z` jump to.
/// C: enum gloctypes
const GLOC_MONS: usize = 0;
const GLOC_OBJS: usize = 1;
const GLOC_DOOR: usize = 2;
const GLOC_EXPLORE: usize = 3;
pub(crate) const GLOC_INTERESTING: usize = 4;
const GLOC_VALID: usize = 5;
const NUM_GLOCS: usize = 6;

/// C: enum getloc_filters
pub(crate) const GFILTER_VIEW: i32 = 1;
const GFILTER_AREA: i32 = 2;
const NUM_GFILTER: i32 = 3;

/// The `whatis_coord` option's values.
/// C: GPCOORDS_*
/// C: GPCOORDS_NONE
pub(crate) const GPCOORDS_NONE: u8 = b'n';
pub(crate) const GPCOORDS_MAP: u8 = b'm';
pub(crate) const GPCOORDS_COMPASS: u8 = b'c';
pub(super) const GPCOORDS_COMFULL: u8 = b'f';
pub(crate) const GPCOORDS_SCREEN: u8 = b's';

/// C: gloc_descr[][]
const GLOC_DESCR: [[&str; 4]; NUM_GLOCS] = [
    [
        "any monsters",
        "monster",
        "next/previous monster",
        "monsters",
    ],
    ["any items", "item", "next/previous object", "objects"],
    [
        "any doors",
        "door",
        "next/previous door or doorway",
        "doors or doorways",
    ],
    [
        "any unexplored areas",
        "unexplored area",
        "unexplored location",
        "locations next to unexplored locations",
    ],
    [
        "anything interesting",
        "interesting thing",
        "anything interesting",
        "anything interesting",
    ],
    [
        "any valid locations",
        "valid location",
        "valid location",
        "valid locations",
    ],
];

/// C: gloc_filtertxt[]
const GLOC_FILTERTXT: [&str; 3] = ["", " in view", " in this area"];

/// C: enum getposHiliteState
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum HighlightState {
    #[default]
    NormalMap = 0,
    GoodposSymbol = 1,
    Background = 2,
}

/// A caller's test of valid spots and its way of marking them.
/// C: getpos_getvalid
/// C: getpos_hilitefunc
pub(crate) type ValidPositionTest = fn(&Game, i16, i16) -> bool;
pub(crate) type HighlightValidPositions = fn(&mut Game, bool);

/// `getpos.c`'s state: the caller's valid-spot test and marker, the marking
/// state, the window port's map frame color and C `gg.getposx`,
/// `gg.getposy`.
/// C: getpos_hilite_state, defaultHiliteState
/// C: gw.wsettings.map_frame_color
#[derive(Clone, Debug, Default)]
pub(crate) struct PositionPickerState {
    /// C: getpos_getvalid
    pub(crate) valid_position_test: Option<ValidPositionTest>,
    /// C: getpos_hilitefunc
    pub(crate) highlight_valid_positions: Option<HighlightValidPositions>,
    /// C: hilite_state
    pub(crate) highlight_state: HighlightState,
    /// C: defaultHiliteState
    pub(crate) default_highlight_state: HighlightState,
    pub(crate) map_frame_color: Option<u8>,
    /// Where the cursor is.
    /// C: gg.getposx, gg.getposy
    pub(crate) cursor: Coord,
}

/// C macro: sym.h:is_cmap_room()
fn is_map_symbol_room(c: u32) -> bool {
    (S_room..=S_darkroom).contains(&c)
}
/// C macro: sym.h:is_cmap_furniture()
fn is_map_symbol_furniture(c: u32) -> bool {
    (S_upstair..=S_fountain).contains(&c)
}
/// C macro: sym.h:is_cmap_wall()
fn is_map_symbol_wall(c: u32) -> bool {
    c <= S_trwall
}
/// C macro: sym.h:is_cmap_corr()
fn is_map_symbol_corridor(c: u32) -> bool {
    (S_corr..=S_litcorr).contains(&c)
}
/// C macro: sym.h:is_cmap_water()
fn is_map_symbol_water(c: u32) -> bool {
    c == S_pool || c == S_water
}
/// C macro: sym.h:is_cmap_lava()
fn is_map_symbol_lava(c: u32) -> bool {
    c == S_lava || c == S_lavawall
}
/// C macro: sym.h:is_cmap_door()
fn is_map_symbol_door(c: u32) -> bool {
    (S_vodoor..=S_hcdoor).contains(&c)
}
/// C macro: sym.h:is_cmap_drawbridge()
fn is_map_symbol_drawbridge(c: u32) -> bool {
    (S_vodbridge..=S_hcdbridge).contains(&c)
}
/// C macro: sym.h:is_cmap_trap()
fn is_map_symbol_trap(c: u32) -> bool {
    (S_arrow_trap..S_arrow_trap + TRAPNUM as u32 - 1).contains(&c)
}
/// C macro: sym.h:is_cmap_engraving()
fn is_map_symbol_engraving(c: u32) -> bool {
    c == S_engroom || c == S_engrcorr
}
/// C macro: display.h:glyph_is_warning()
pub(crate) fn glyph_is_warning(glyph: i32) -> bool {
    use nethack_data::tables::ids::{GLYPH_STATUE_OFF, GLYPH_WARNING_OFF};
    (GLYPH_WARNING_OFF..GLYPH_STATUE_OFF).contains(&glyph)
}

/// C macro: display.h:glyph_is_object()
pub(crate) fn glyph_is_object(glyph: i32) -> bool {
    (GLYPH_BODY_OFF..GLYPH_RIDDEN_OFF).contains(&glyph)
        || (GLYPH_OBJ_OFF..GLYPH_CMAP_OFF).contains(&glyph)
        || (GLYPH_STATUE_OFF..GLYPH_UNEXPLORED_OFF).contains(&glyph)
}

/// Moves (`cursor_x`, `cursor_y`) by (`dx`, `dy`), shortened to stay on the map with
/// a diagonal keeping its slope.
/// C: getpos.c:truncate_to_map()
fn truncate_to_map(cursor_x: &mut i16, cursor_y: &mut i16, dx: i16, dy: i16) {
    let (mut dx, mut dy) = (dx, dy);
    if *cursor_x + dx < 1 {
        dy -= dy.signum() * (1 - (*cursor_x + dx));
        dx = 1 - *cursor_x;
    } else if *cursor_x + dx > COLNO as i16 - 1 {
        dy += dy.signum() * ((COLNO as i16 - 1) - (*cursor_x + dx));
        dx = (COLNO as i16 - 1) - *cursor_x;
    }
    if *cursor_y + dy < 0 {
        dx -= dx.signum() * (0 - (*cursor_y + dy));
        dy = -*cursor_y;
    } else if *cursor_y + dy > ROWNO as i16 - 1 {
        dx += dx.signum() * ((ROWNO as i16 - 1) - (*cursor_y + dy));
        dy = (ROWNO as i16 - 1) - *cursor_y;
    }
    *cursor_x += dx;
    *cursor_y += dy;
}

/// How far and which way (`dx`, `dy`) is: "here", a compass direction,
/// or "3n,5e" (full words with `full_direction`).
/// C: getpos.c:dxdy_to_dist_descr()
pub(crate) fn distance_description(dx: i16, dy: i16, full_direction: bool) -> String {
    if dx == 0 && dy == 0 {
        return "here".to_owned();
    }
    if let Some(destination) = direction_from_delta(i32::from(dx), i32::from(dy)) {
        return crate::command::direction_name(Some(destination)).to_owned();
    }
    const DIRNAMES: [[&str; 2]; 4] = [["n", "north"], ["s", "south"], ["w", "west"], ["e", "east"]];
    let f = usize::from(full_direction);
    let mut buf = String::new();
    if dy != 0 {
        let dy = dy.clamp(-9999, 9999);
        buf.push_str(&format!(
            "{}{}{}",
            dy.abs(),
            DIRNAMES[usize::from(dy > 0)][f],
            if dx != 0 { "," } else { "" }
        ));
    }
    if dx != 0 {
        let dx = dx.clamp(-9999, 9999);
        buf.push_str(&format!(
            "{}{}",
            dx.abs(),
            DIRNAMES[2 + usize::from(dx > 0)][f]
        ));
    }
    buf
}

impl Options {
    fn special_key(&self, key: SpecialKey) -> u8 {
        self.key_bindings.special_key(key)
    }

    /// How the key for `key` is shown.
    fn special_key_text(&self, key: SpecialKey) -> String {
        visible_control(self.special_key(key))
    }
}

impl Game {
    /// Shows tip `tip` the first time it applies, if tips are on.
    /// C: hack.c:handle_tip()
    pub(crate) fn handle_tip(&mut self, tip: u32) -> bool {
        const NUM_TIPS: u32 = 4;
        if !self.flags.tips {
            return false;
        }
        if tip < NUM_TIPS && self.context.action.tips & (1 << tip) == 0 {
            self.context.action.tips |= 1 << tip;
            match tip {
                TIP_GETPOS => {
                    self.core_call(crate::lua::core_state::NHCORE_GETPOS_TIP);
                }
                TIP_ENHANCE => {
                    self.print_message("(Tip: use the #enhance command to advance them.)");
                }
                TIP_SWIM => {
                    let prefix = crate::command::command_function("reqmenu");
                    let key = self.options.key_bindings.command_by_function(prefix);
                    let key = crate::command::visible_control(key);
                    self.print_message(&format!(
                        "(Tip: use '{key}' prefix to step in if you really want to.)"
                    ));
                }
                TIP_UNTRAP_MONSTER => {
                    self.print_message("(Tip: perhaps #untrap would help?)");
                }
                _ => self.impossible(&format!("Unknown tip in handle_tip({tip})")),
            }
            return true;
        }
        false
    }

    /// Sets the caller's way to mark valid spots and its test of them,
    /// redrawing the spots whose marking changes.
    /// C: getpos.c:getpos_sethilite()
    /// C: selvar.c:selection_force_newsyms()
    pub(crate) fn set_position_highlight(
        &mut self,
        highlight: Option<HighlightValidPositions>,
        is_valid: Option<ValidPositionTest>,
    ) {
        let old_test = self.interface.position_picker.valid_position_test;
        let old_frame = self.interface.position_picker.map_frame_color;
        self.interface.position_picker.default_highlight_state =
            if self.options.instance_flags.bgcolors {
                HighlightState::Background
            } else {
                HighlightState::NormalMap
            };
        let same = match (is_valid, old_test) {
            (Some(a), Some(b)) => std::ptr::fn_addr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.interface.position_picker.highlight_state =
                self.interface.position_picker.default_highlight_state;
        }
        let mut selection = self.valid_positions_selection(old_test);
        self.interface.position_picker.highlight_valid_positions = highlight;
        self.interface.position_picker.valid_position_test = is_valid;
        selection.extend(self.valid_positions_selection(is_valid));
        // C HI_ZAP for the background, else NO_COLOR.
        self.interface.position_picker.map_frame_color =
            (self.interface.position_picker.highlight_state == HighlightState::Background)
                .then_some(12);
        if !same || self.interface.position_picker.map_frame_color != old_frame {
            // As C's `selection_force_newsyms()`, column by column.
            selection.sort_by_key(|c| (c.x, c.y));
            selection.dedup();
            for c in selection {
                self.update_location_forced(c.x, c.y);
            }
        }
    }

    /// The spots `is_valid` accepts.
    /// C: getpos.c:getpos_getvalids_selection()
    fn valid_positions_selection(&self, is_valid: Option<ValidPositionTest>) -> Vec<Coord> {
        let Some(f) = is_valid else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                if f(self, x, y) {
                    out.push(Coord { x, y });
                }
            }
        }
        out
    }

    /// Steps the marking of valid spots: none, the goodpos symbol, and
    /// (with `bgcolors`) a background color.
    /// C: getpos.c:getpos_toggle_hilite_state()
    fn toggle_position_highlight(&mut self) {
        let f = self
            .interface
            .position_picker
            .highlight_valid_positions
            .expect("the caller checks there is one");
        if self.interface.position_picker.highlight_state == HighlightState::GoodposSymbol {
            f(self, false);
        }
        let n = if self.options.instance_flags.bgcolors {
            3
        } else {
            2
        };
        self.interface.position_picker.highlight_state =
            match (self.interface.position_picker.highlight_state as i32 + 1) % n {
                0 => HighlightState::NormalMap,
                1 => HighlightState::GoodposSymbol,
                _ => HighlightState::Background,
            };
        let (h, v) = (
            self.interface.position_picker.highlight_valid_positions,
            self.interface.position_picker.valid_position_test,
        );
        self.set_position_highlight(h, v);
        if self.interface.position_picker.highlight_state == HighlightState::GoodposSymbol {
            f(self, true);
        }
    }

    /// Whether the caller accepts (`x`, `y`).
    /// C: getpos.c:mapxy_valid()
    pub(crate) fn map_position_valid(&self, x: i16, y: i16) -> bool {
        self.interface
            .position_picker
            .valid_position_test
            .is_some_and(|f| f(self, x, y))
    }

    /// One help line for a pair of jump keys.
    /// C: getpos.c:getpos_help_keyxhelp()
    fn position_key_help(
        &mut self,
        window: WindowId,
        next_key: u8,
        previous_key: u8,
        location_kind: usize,
    ) {
        let mut move_cursor_to = "move the cursor to ";
        let mut filter_text =
            GLOC_FILTERTXT[self.options.instance_flags.location_filter as usize].to_owned();
        if location_kind == GLOC_EXPLORE {
            move_cursor_to = "move the cursor next to an ";
            if self.options.instance_flags.location_use_menu {
                filter_text = filter_text.replacen("this area", "area", 1);
            }
        }
        let use_menu = usize::from(self.options.instance_flags.location_use_menu);
        let summary = format!(
            "Use '{}'/'{}' to {}{}{filter_text}.",
            visible_control(next_key),
            visible_control(previous_key),
            if self.options.instance_flags.location_use_menu {
                "get a menu of "
            } else {
                move_cursor_to
            },
            GLOC_DESCR[location_kind][2 + use_menu]
        );
        self.window
            .put_string(window, TextAttribute::NONE, &summary);
    }

    /// The `?` help in getpos.
    /// C: getpos.c:getpos_help()
    fn position_help(&mut self, force: bool, goal: &str) {
        const FASTMOVEMODE: [&str; 2] = ["8 units at a time", "skipping same glyphs"];
        use crate::action::detection::{TER_DETECT, TER_MAP, TER_MON, TER_OBJ};
        let window = self.window.create_window(WindowKind::Menu);
        let key = |g: &Game, name: &str| {
            visible_control(
                g.options
                    .key_bindings
                    .command_by_function(command_function(name)),
            )
        };
        let put = |g: &mut Game, s: &str| g.window.put_string(window, TextAttribute::NONE, s);
        let s = format!(
            "Use '{}', '{}', '{}', '{}' to move the cursor to {goal}.",
            key(self, "movewest"),
            key(self, "movesouth"),
            key(self, "movenorth"),
            key(self, "moveeast")
        );
        put(self, &s);
        let s = format!(
            "Use '{}', '{}', '{}', '{}' to fast-move the cursor, {}.",
            key(self, "runwest"),
            key(self, "runsouth"),
            key(self, "runnorth"),
            key(self, "runeast"),
            FASTMOVEMODE[usize::from(self.options.instance_flags.location_move_skip)]
        );
        put(self, &s);
        let s = format!(
            "(or prefix normal move with '{}' or '{}' to fast-move)",
            key(self, "run"),
            key(self, "rush")
        );
        put(self, &s);
        put(self, "Or enter a background symbol (ex. '<').");
        let s = format!(
            "Use '{}' to move the cursor on yourself.",
            self.options.special_key_text(SpecialKey::PositionSelf)
        );
        put(self, &s);
        let mode = self.options.instance_flags.terrain_mode;
        if mode == 0 || mode & TER_MON != 0 {
            self.position_key_help(
                window,
                self.options.special_key(SpecialKey::NextMonster),
                self.options.special_key(SpecialKey::PreviousMonster),
                GLOC_MONS,
            );
        }
        // C compares the goal pointer with what_is_a_location.
        let doing_what_is = goal == crate::command::look::WHAT_IS_A_LOCATION;
        let not_monster = goal != "a monster";
        if not_monster {
            if mode == 0 || mode & TER_OBJ != 0 {
                self.position_key_help(
                    window,
                    self.options.special_key(SpecialKey::NextObject),
                    self.options.special_key(SpecialKey::PreviousObject),
                    GLOC_OBJS,
                );
            }
            if mode == 0 || mode & TER_MAP != 0 {
                self.position_key_help(
                    window,
                    self.options.special_key(SpecialKey::NextDoor),
                    self.options.special_key(SpecialKey::PreviousDoor),
                    GLOC_DOOR,
                );
                self.position_key_help(
                    window,
                    self.options.special_key(SpecialKey::NextUnexplored),
                    self.options.special_key(SpecialKey::PreviousUnexplored),
                    GLOC_EXPLORE,
                );
                self.position_key_help(
                    window,
                    self.options.special_key(SpecialKey::NextInteresting),
                    self.options.special_key(SpecialKey::PreviousInteresting),
                    GLOC_INTERESTING,
                );
            }
            let s = format!(
                "Use '{}' to change fast-move mode to {}.",
                self.options.special_key_text(SpecialKey::ToggleSkipping),
                FASTMOVEMODE[usize::from(!self.options.instance_flags.location_move_skip)]
            );
            put(self, &s);
            if mode == 0 || mode & TER_DETECT == 0 {
                let s = format!(
                    "Use '{}' to toggle menu listing for possible targets.",
                    self.options.special_key_text(SpecialKey::ToggleMenu)
                );
                put(self, &s);
                let s = format!(
                    "Use '{}' to change the mode of limiting possible targets.",
                    self.options.special_key_text(SpecialKey::ToggleFilter)
                );
                put(self, &s);
            }
        }
        if mode == 0 {
            if not_monster {
                if self.interface.position_picker.valid_position_test.is_some() {
                    let s = format!(
                        "Use '{}' or '{}' to move to valid locations.",
                        self.options.special_key_text(SpecialKey::NextValid),
                        self.options.special_key_text(SpecialKey::PreviousValid)
                    );
                    put(self, &s);
                }
                if self
                    .interface
                    .position_picker
                    .highlight_valid_positions
                    .is_some()
                {
                    let s = format!(
                        "Use '{}' to toggle marking of valid locations.",
                        self.options.special_key_text(SpecialKey::ShowValid)
                    );
                    put(self, &s);
                }
                let s = format!(
                    "Use '{}' to toggle automatic description.",
                    self.options.special_key_text(SpecialKey::ToggleDescription)
                );
                put(self, &s);
                // C formats a whatis_coord reminder here under cmdassist
                // but never shows it.
            }
            let key_text = if doing_what_is {
                format!(
                    "'{}' or '{}' or '{}' or '{}'",
                    self.options.special_key_text(SpecialKey::Pick),
                    self.options.special_key_text(SpecialKey::PickQuickly),
                    self.options.special_key_text(SpecialKey::PickOnce),
                    self.options.special_key_text(SpecialKey::PickVerbosely)
                )
            } else {
                format!("'{}'", self.options.special_key_text(SpecialKey::Pick))
            };
            put(
                self,
                &format!("Type a {key_text} when you are at the right place."),
            );
            if doing_what_is {
                let s = format!(
                    "  '{}' describe current spot, show 'more info', move to another spot.",
                    self.options.special_key_text(SpecialKey::PickVerbosely)
                );
                put(self, &s);
                let s = format!(
                    "  '{}' describe current spot,{} move to another spot;",
                    self.options.special_key_text(SpecialKey::Pick),
                    if self.flags.help && !force {
                        " prompt if 'more info',"
                    } else {
                        ""
                    }
                );
                put(self, &s);
                let s = format!(
                    "  '{}' describe current spot, move to another spot;",
                    self.options.special_key_text(SpecialKey::PickQuickly)
                );
                put(self, &s);
                let s = format!(
                    "  '{}' describe current spot, stop looking at things;",
                    self.options.special_key_text(SpecialKey::PickOnce)
                );
                put(self, &s);
            }
        }
        if !force {
            put(self, "Type Space or Escape when you're done.");
        }
        put(self, "");
        self.window.display_window(window, true);
        self.destroy_window(window);
    }

    /// The area around the hero for the "in this area" filter: the seen
    /// spots joined to the hero's that look like it.
    /// C: getpos.c:gloc_filter_init()
    /// C: getpos.c:gloc_filter_floodfill()
    /// C: getpos.c:gloc_filter_floodfill_matcharea()
    /// C: getpos.c:gloc_filter_done()
    fn init_location_filter(&mut self) -> Option<Vec<Vec<bool>>> {
        if self.options.instance_flags.location_filter != GFILTER_AREA {
            return None;
        }
        let mut map = vec![vec![false; ROWNO]; COLNO];
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let here = self
            .level
            .cell(self.hero.position)
            .expect("the hero is on the map")
            .terrain;
        let start = if here == Terrain::Door {
            let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
            ((dx != 0 || dy != 0) && crate::dungeon::level::is_on_map(hero_x + dx, hero_y + dy))
                .then_some((hero_x + dx, hero_y + dy))
        } else {
            Some((hero_x, hero_y))
        };
        if let Some((start_x, start_y)) = start {
            let match_glyph = self.back_to_glyph(start_x, start_y);
            let mut matches = |x: i16, y: i16| {
                if self.level.seen_angles_at(Coord { x, y }) == 0 {
                    return false;
                }
                let glyph = self.back_to_glyph(x, y);
                glyph == match_glyph
                    || location_filter_classify_glyph(glyph)
                        == location_filter_classify_glyph(match_glyph)
            };
            // Without diagonals; the
            // set it marks does not depend on the order it visits spots.
            let mut stack = vec![(start_x, start_y)];
            while let Some((x, y)) = stack.pop() {
                if !crate::dungeon::level::is_on_map(x, y)
                    || map[x as usize][y as usize]
                    || !matches(x, y)
                {
                    continue;
                }
                map[x as usize][y as usize] = true;
                stack.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
            }
        }
        Some(map)
    }

    /// Whether (`x`, `y`) is a spot of kind `location_kind` for the jump keys,
    /// within the filter in effect (`area` for the area filter).
    /// C: getpos.c:gather_locs_interesting()
    pub(crate) fn location_is_interesting(
        &self,
        x: i16,
        y: i16,
        location_kind: usize,
        area: Option<&Vec<Vec<bool>>>,
    ) -> bool {
        if self.options.instance_flags.location_filter == GFILTER_VIEW
            && !self.display.vision.can_see_location(x, y)
        {
            return false;
        }
        if self.options.instance_flags.location_filter == GFILTER_AREA {
            let same = |x: i16, y: i16| {
                crate::dungeon::level::is_on_map(x, y)
                    && area.is_some_and(|a| a[x as usize][y as usize])
            };
            if !same(x, y)
                && !same(x - 1, y)
                && !same(x, y - 1)
                && !same(x + 1, y)
                && !same(x, y + 1)
            {
                return false;
            }
        }
        let glyph = self.glyph_at(x, y);
        let symbol = if glyph_is_map_symbol(glyph) {
            glyph_map_symbol(glyph)
        } else {
            u32::MAX
        };
        let unexplored = |x: i16, y: i16| {
            crate::dungeon::level::is_on_map(x, y)
                && self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph
                    == crate::display::GLYPH_UNEXPLORED
                && self.level.seen_angles_at(Coord { x, y }) == 0
        };
        match location_kind {
            GLOC_OBJS => {
                glyph_is_object(glyph)
                    && glyph != i32::from(BOULDER.0) + GLYPH_OBJ_OFF
                    && glyph != i32::from(ROCK.0) + GLYPH_OBJ_OFF
            }
            GLOC_DOOR => {
                glyph_is_map_symbol(glyph)
                    && (is_map_symbol_door(symbol)
                        || is_map_symbol_drawbridge(symbol)
                        || symbol == S_ndoor)
            }
            GLOC_EXPLORE => {
                // C also tests glyph_is_nothing() on the symbol, which is
                // never true.
                glyph_is_map_symbol(glyph)
                    && (is_map_symbol_door(symbol)
                        || is_map_symbol_drawbridge(symbol)
                        || symbol == S_ndoor
                        || is_map_symbol_room(symbol)
                        || is_map_symbol_corridor(symbol))
                    && (unexplored(x + 1, y)
                        || unexplored(x - 1, y)
                        || unexplored(x, y + 1)
                        || unexplored(x, y - 1))
            }
            GLOC_VALID if self.interface.position_picker.valid_position_test.is_some() => {
                self.map_position_valid(x, y)
            }
            GLOC_VALID | GLOC_INTERESTING => {
                self.location_is_interesting(x, y, GLOC_DOOR, area)
                    || !((glyph_is_map_symbol(glyph)
                        && (is_map_symbol_wall(symbol)
                            || symbol == S_tree
                            || symbol == S_bars
                            || symbol == S_ice
                            || symbol == S_air
                            || symbol == S_cloud
                            || is_map_symbol_lava(symbol)
                            || is_map_symbol_water(symbol)
                            || symbol == S_ndoor
                            || is_map_symbol_room(symbol)
                            || is_map_symbol_corridor(symbol)))
                        || glyph == GLYPH_NOTHING_OFF
                        || glyph == crate::display::GLYPH_UNEXPLORED)
                    || self.level.known_vibrating_square_at(x, y)
            }
            _ => {
                glyph_is_monster(glyph)
                    && glyph != i32::from(PM_LONG_WORM_TAIL.0) + GLYPH_MON_MALE_OFF
                    && glyph != i32::from(PM_LONG_WORM_TAIL.0) + GLYPH_MON_FEM_OFF
            }
        }
    }

    /// The hero's spot and the spots of kind `location_kind`, nearest first.
    /// C: getpos.c:gather_locs()
    /// C: getpos.c:cmp_coord_distu()
    fn gather_locations(&mut self, location_kind: usize) -> Vec<Coord> {
        let area = self.init_location_filter();
        let mut out = Vec::new();
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                if self.hero.is_at(x, y)
                    || self.location_is_interesting(x, y, location_kind, area.as_ref())
                {
                    out.push(Coord { x, y });
                }
            }
        }
        // A total order, so any sort gives C's qsort() result.
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        out.sort_by_key(|c| ((hero_x - c.x).abs().max((hero_y - c.y).abs()), c.y, c.x));
        out
    }

    /// Describes the spot under the cursor as it moves.
    /// C: getpos.c:auto_describe()
    pub(crate) fn auto_describe(&mut self, cursor_x: i16, cursor_y: i16) {
        let at = Coord {
            x: cursor_x,
            y: cursor_y,
        };
        let (found, _out, first_match, _species) = self.do_screen_description(at, true, 0);
        if found != 0 {
            let symbol_text = self.hero.coordinate_description(
                Coord {
                    x: cursor_x,
                    y: cursor_y,
                },
                self.options.instance_flags.position_coordinates as u8,
            );
            let invalid = self.options.instance_flags.autodescribe
                && self.interface.position_picker.valid_position_test.is_some()
                && !self.map_position_valid(cursor_x, cursor_y);
            let no_path = self.options.instance_flags.location_travel_mode
                && !self.is_valid_travel_point(cursor_x, cursor_y);
            self.custom_message(
                SUPPRESS_HISTORY | OVERRIDE_MSGTYPE | NO_CURS_ON_U,
                &format!(
                    "{first_match}{}{symbol_text}{}{}",
                    if symbol_text.is_empty() { "" } else { " " },
                    if invalid { " (invalid target)" } else { "" },
                    if no_path { " (no travel path)" } else { "" }
                ),
            );
            let win_map = self.interface.windows.map;
            self.window.set_cursor(win_map, cursor_x, cursor_y);
            self.flush_screen(false);
        }
    }

    /// Asks with a menu for one of the interesting spots in view.
    /// C: cmd.c:dotravel()
    pub(crate) fn pick_interesting_position(&mut self) -> Option<Coord> {
        let filter = std::mem::replace(
            &mut self.options.instance_flags.location_filter,
            GFILTER_VIEW,
        );
        let picked = self.position_menu(GLOC_INTERESTING);
        self.options.instance_flags.location_filter = filter;
        picked
    }

    /// A menu of the spots of kind `location_kind` to jump to.
    /// C: getpos.c:getpos_menu()
    fn position_menu(&mut self, location_kind: usize) -> Option<Coord> {
        let all_locations = self.gather_locations(location_kind);
        if all_locations.len() < 2 {
            let verb = if self.options.instance_flags.location_filter == GFILTER_VIEW {
                "see"
            } else {
                "detect"
            };
            self.you(&format!("cannot {verb} {}.", GLOC_DESCR[location_kind][0]));
            return None;
        }
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        let mut spots = Vec::new();
        for c in &all_locations[1..] {
            let (found, _out, first_match, _species) = self.do_screen_description(*c, true, 0);
            if found != 0 {
                let symbol_text = self.hero.coordinate_description(
                    *c,
                    self.options.instance_flags.position_coordinates as u8,
                );
                let full = format!(
                    "{first_match}{}{symbol_text}",
                    if symbol_text.is_empty() { "" } else { " " }
                );
                self.add_menu(
                    window,
                    crate::display::NO_GLYPH,
                    0,
                    0,
                    TextAttribute::NONE.0,
                    NO_COLOR,
                    &full,
                    MENU_ITEMFLAGS_NONE,
                    true,
                );
                spots.push(*c);
            }
        }
        let prompt = format!(
            "Pick {}{}{}",
            crate::object::names::grammar::an(GLOC_DESCR[location_kind][1]),
            GLOC_FILTERTXT[self.options.instance_flags.location_filter as usize],
            if self.options.instance_flags.location_travel_mode {
                " for travel destination"
            } else {
                ""
            }
        );
        self.window.end_menu(window, Some(&prompt));
        let picked = self.select_menu(window, PICK_ONE);
        self.destroy_window(window);
        picked.and_then(|p| p.first().map(|p| spots[p.line]))
    }

    /// `^R` in getpos: redraws the map, keeping the marking of valid
    /// spots.
    /// C: getpos.c:getpos_refresh()
    fn position_refresh(&mut self) {
        if let Some(f) = self.interface.position_picker.highlight_valid_positions
            && self.interface.position_picker.highlight_state == HighlightState::GoodposSymbol
        {
            f(self, false);
            self.interface.position_picker.highlight_state =
                self.interface.position_picker.default_highlight_state;
        }
        self.redraw_screen_with_flags(crate::display::redraw::DOCRT_REFRESH);
        if self
            .interface
            .position_picker
            .highlight_valid_positions
            .is_some()
            && self.interface.position_picker.highlight_state == HighlightState::Background
        {
            let (h, v) = (
                self.interface.position_picker.highlight_valid_positions,
                self.interface.position_picker.valid_position_test,
            );
            self.set_position_highlight(h, v);
        }
    }

    /// Moves the cursor to the next spot (right then down, wrapping)
    /// showing map symbol `c`, or says there is none. `None` if `c` is no
    /// map symbol.
    fn find_symbol_position(
        &mut self,
        c: u8,
        cursor_x: &mut i16,
        cursor_y: &mut i16,
        msg_given: &mut bool,
    ) -> Option<bool> {
        let mut matching = [0u8; MAXPCHARS as usize];
        let mut k = 0u8;
        for symbol_index in 0..MAXPCHARS {
            if is_map_symbol_wall(symbol_index)
                || is_map_symbol_room(symbol_index)
                || is_map_symbol_corridor(symbol_index)
                || is_map_symbol_door(symbol_index)
                || symbol_index == S_ndoor
            {
                continue;
            }
            if c == DEFSYMS[symbol_index as usize].symbol
                || c == self.display.symbols.shown_symbols[symbol_index as usize]
                || (c == b'^' && is_map_symbol_trap(symbol_index))
                || (c == self.display.symbols.shown_symbols[S_engroom as usize]
                    && is_map_symbol_engraving(symbol_index))
            {
                k += 1;
                matching[symbol_index as usize] = k;
            }
        }
        if k == 0 {
            return None;
        }
        let matches =
            |g: i32| glyph_is_map_symbol(g) && matching[glyph_map_symbol(g) as usize] != 0;
        for pass in 0..=1 {
            let low_y = if pass == 0 { *cursor_y } else { 0 };
            let high_y = if pass == 0 {
                ROWNO as i16 - 1
            } else {
                *cursor_y
            };
            for map_y in low_y..=high_y {
                let low_x = if pass == 0 && map_y == low_y {
                    *cursor_x + 1
                } else {
                    1
                };
                let high_x = if pass == 1 && map_y == high_y {
                    *cursor_x
                } else {
                    COLNO as i16 - 1
                };
                for map_x in low_x..=high_x {
                    let index = crate::dungeon::level::cell_index(map_x, map_y);
                    let found = matches(self.glyph_at(map_x, map_y))
                        || (self.level.hero_memory
                            && self.options.instance_flags.terrain_mode == 0
                            && matches(self.level.memory[index].glyph))
                        || (c == b'~' && self.level.known_vibrating_square_at(map_x, map_y))
                        || (self.level.seen_angles_at(Coord { x: map_x, y: map_y }) != 0
                            && matches(self.back_to_glyph(map_x, map_y)));
                    if found {
                        *cursor_x = map_x;
                        *cursor_y = map_y;
                        if *msg_given {
                            let win = self.interface.windows.message;
                            self.clear_window(win);
                            *msg_given = false;
                        }
                        return Some(true);
                    }
                }
            }
        }
        self.print_message(&format!("Can't find dungeon feature '{}'.", c as char));
        *msg_given = true;
        Some(false)
    }

    /// Lets the player move the cursor from `cursor` and pick a position,
    /// which goes back in `cursor`; `goal` says what to pick and `force`
    /// insists on a pick. Returns how it was picked (C `LOOK_*`), or -1
    /// if the player escaped.
    /// C: getpos.c:getpos()
    /// C: cmd.c:lock_mouse_buttons()
    pub(crate) fn get_position(
        &mut self,
        cursor: &mut Coord,
        force: bool,
        goal: Option<&str>,
    ) -> i32 {
        // A queued direction is the spot next to the hero.
        if !self.context.loop_state.repeating_command
            && let Some(queued) = self.context.pop_queued_command()
        {
            if let crate::command::QueuedCommand::Dir(dx, dy, 0) = queued {
                cursor.x = self.hero.position.x + i16::from(dx);
                cursor.y = self.hero.position.y + i16::from(dy);
                return 0;
            }
            self.context.loop_state.canned_queue.clear();
            return -1;
        }
        let special = |key| self.options.key_bindings.special_key(key);
        let pick_keys = [
            (special(SpecialKey::Pick), LOOK_TRADITIONAL),
            (special(SpecialKey::PickQuickly), LOOK_QUICK),
            (special(SpecialKey::PickOnce), LOOK_ONCE),
            (special(SpecialKey::PickVerbosely), LOOK_VERBOSE),
        ];
        let jump_keys = [
            SpecialKey::NextMonster,
            SpecialKey::PreviousMonster,
            SpecialKey::NextObject,
            SpecialKey::PreviousObject,
            SpecialKey::NextDoor,
            SpecialKey::PreviousDoor,
            SpecialKey::NextUnexplored,
            SpecialKey::PreviousUnexplored,
            SpecialKey::NextInteresting,
            SpecialKey::PreviousInteresting,
            SpecialKey::NextValid,
            SpecialKey::PreviousValid,
        ]
        .map(special);
        /// C: quitchars[]
        const QUITCHARS: &[u8] = b" \r\n\x1b";
        let result;
        let mut msg_given = true;
        let (hero_dx, hero_dy, hero_dz) = (self.hero.dx, self.hero.dy, self.hero.dz);
        let mut all_locations: [Option<Vec<Coord>>; NUM_GLOCS] = Default::default();
        let mut cursor_index = [0usize; NUM_GLOCS];

        // The tip overwrites the prompt in the message window.
        let mut show_goal_msg = self.handle_tip(TIP_GETPOS);
        let goal = goal.unwrap_or("desired location");
        if self.flags.verbose {
            self.print_message(&format!(
                "(For instructions type a '{}')",
                self.options.special_key_text(SpecialKey::PositionHelp)
            ));
            msg_given = true;
        }
        let (mut cursor_x, mut cursor_y) = (cursor.x, cursor.y);
        self.interface.position_picker.cursor.x = cursor_x;
        self.interface.position_picker.cursor.y = cursor_y;
        self.bring_into_view(cursor_x, cursor_y);
        let win_map = self.interface.windows.map;
        self.window.set_cursor(win_map, cursor_x, cursor_y);
        self.flush_screen(false);
        // Clicks pick a position here instead of running commands.
        let mouse_buttons = std::mem::take(&mut self.options.key_bindings.mouse_buttons);
        let run_key = self
            .options
            .key_bindings
            .command_by_function(command_function("run"));
        let rush_key = self
            .options
            .key_bindings
            .command_by_function(command_function("rush"));
        loop {
            if show_goal_msg {
                self.print_message(&format!("Move cursor to {goal}:"));
                self.window.set_cursor(win_map, cursor_x, cursor_y);
                self.flush_screen(false);
                show_goal_msg = false;
            } else if self.options.instance_flags.autodescribe && !msg_given {
                self.auto_describe(cursor_x, cursor_y);
            }
            let mut rush_or_run = false;
            let Some((mut c, mut clicked)) = self.read_position_key() else {
                result = -1;
                break;
            };
            if self.options.instance_flags.autodescribe {
                msg_given = false;
            }
            if c == self.options.special_key(SpecialKey::Escape) {
                cursor_x = -10;
                cursor_y = -10;
                msg_given = true;
                result = -1;
                break;
            }
            if c == run_key || c == rush_key {
                match self.read_position_input() {
                    Input::Key(key) => c = key,
                    Input::Click { x, y, .. } => {
                        clicked = Some((x, y));
                        c = 0;
                    }
                }
                rush_or_run = true;
            }
            if c == 0 {
                let (x, y) = clicked.unwrap_or((-1, -1));
                if !crate::dungeon::level::is_on_map(x, y) {
                    continue;
                }
                (cursor_x, cursor_y) = (x, y);
                result = 0;
                break;
            }
            if let Some(&(_, outcome)) = pick_keys.iter().find(|(k, _)| *k == c) {
                result = outcome;
                break;
            }
            let walk = self.hero.movement_command(&self.options, c, MV_WALK);
            if walk && !rush_or_run {
                let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
                truncate_to_map(&mut cursor_x, &mut cursor_y, dx, dy);
            } else if (walk && rush_or_run)
                || self.hero.movement_command(&self.options, c, MV_RUSH)
                || self.hero.movement_command(&self.options, c, MV_RUN)
            {
                let (dx, dy) = self.fast_move_offset(cursor_x, cursor_y);
                truncate_to_map(&mut cursor_x, &mut cursor_y, dx, dy);
            } else if c == self.options.special_key(SpecialKey::PositionHelp) || c == 0x12 {
                // '?' or ^R (C redraw_cmd()); both redraw.
                if c == self.options.special_key(SpecialKey::PositionHelp) {
                    self.position_help(force, goal);
                }
                self.position_refresh();
                self.window.set_cursor(win_map, cursor_x, cursor_y);
                show_goal_msg = true;
            } else if c == self.options.special_key(SpecialKey::ShowValid) {
                if self
                    .interface
                    .position_picker
                    .highlight_valid_positions
                    .is_some()
                {
                    self.toggle_position_highlight();
                    self.window.set_cursor(win_map, cursor_x, cursor_y);
                }
                show_goal_msg = true;
            } else if c == self.options.special_key(SpecialKey::ToggleDescription) {
                if !self.toggle_autodescribe() {
                    show_goal_msg = true;
                }
                msg_given = true;
            } else if c == self.options.special_key(SpecialKey::ToggleFilter) {
                self.toggle_location_filter();
                all_locations = Default::default();
                cursor_index = [0; NUM_GLOCS];
                msg_given = true;
            } else if c == self.options.special_key(SpecialKey::ToggleMenu) {
                self.toggle_location_menu();
                msg_given = true;
            } else if c == self.options.special_key(SpecialKey::PositionSelf) {
                cursor_index = [0; NUM_GLOCS];
                cursor_x = self.hero.position.x;
                cursor_y = self.hero.position.y;
            } else if c == self.options.special_key(SpecialKey::ToggleSkipping) {
                self.toggle_move_skipping();
                msg_given = true;
            } else if let Some(key_index) = jump_keys.iter().position(|&k| k == c) {
                let location_kind = key_index >> 1;
                if self.options.instance_flags.location_use_menu {
                    if let Some(picked_spot) = self.position_menu(location_kind) {
                        cursor_x = picked_spot.x;
                        cursor_y = picked_spot.y;
                    }
                } else {
                    if all_locations[location_kind].is_none() {
                        all_locations[location_kind] = Some(self.gather_locations(location_kind));
                        cursor_index[location_kind] = 0;
                    }
                    let locations = all_locations[location_kind]
                        .as_ref()
                        .expect("they were gathered above if missing");
                    let n = locations.len();
                    cursor_index[location_kind] = if key_index & 1 == 0 {
                        (cursor_index[location_kind] + 1) % n
                    } else if cursor_index[location_kind] == 0 {
                        n - 1
                    } else {
                        cursor_index[location_kind] - 1
                    };
                    cursor_x = locations[cursor_index[location_kind]].x;
                    cursor_y = locations[cursor_index[location_kind]].y;
                }
            } else {
                let mut moved_on = false;
                if !QUITCHARS.contains(&c) {
                    match self.find_symbol_position(c, &mut cursor_x, &mut cursor_y, &mut msg_given)
                    {
                        Some(_) => moved_on = true,
                        None => {
                            let note = self.unknown_direction_note(force);
                            self.print_message(&format!(
                                "Unknown direction: '{}' ({note}).",
                                visible_control(c)
                            ));
                            msg_given = true;
                        }
                    }
                }
                if !moved_on && !force {
                    self.print_message("Done.");
                    msg_given = false;
                    cursor_x = -1;
                    cursor_y = 0;
                    result = 0;
                    break;
                }
            }
            self.interface.position_picker.cursor.x = cursor_x;
            self.interface.position_picker.cursor.y = cursor_y;
            self.bring_into_view(cursor_x, cursor_y);
            self.window.set_cursor(win_map, cursor_x, cursor_y);
            self.flush_screen(false);
        }
        if msg_given {
            let win = self.interface.windows.message;
            self.clear_window(win);
        }
        cursor.x = cursor_x;
        cursor.y = cursor_y;
        self.interface.position_picker.cursor.x = 0;
        self.interface.position_picker.cursor.y = 0;
        self.set_position_highlight(None, None);
        self.options.key_bindings.mouse_buttons = mouse_buttons;
        self.hero.dx = hero_dx;
        self.hero.dy = hero_dy;
        self.hero.dz = hero_dz;
        result
    }

    /// The next key for get_position(), queued or read, or 0 with the spot
    /// clicked; `None` if a queued command is not a key.
    /// C: getpos.c:getpos()
    fn read_position_key(&mut self) -> Option<(u8, Option<(i16, i16)>)> {
        let mut clicked = None;
        let key = match self.context.pop_queued_command() {
            Some(crate::command::QueuedCommand::Key(key)) => key,
            Some(_) => {
                self.context.loop_state.canned_queue.clear();
                return None;
            }
            None => {
                let key = match self.read_position_input() {
                    Input::Key(key) => key,
                    Input::Click { x, y, .. } => {
                        clicked = Some((x, y));
                        0
                    }
                };
                if self.options.instance_flags.remember_getpos
                    && !self.context.loop_state.repeating_command
                {
                    let key = crate::command::QueuedCommand::Key(key);
                    self.context.loop_state.repeat_queue.push_back(key);
                }
                key
            }
        };
        Some((key, clicked))
    }

    /// How far running or rushing moves the cursor from (`cursor_x`,
    /// `cursor_y`): eight steps, or with `location_move_skip` to the end of
    /// the terrain like the cursor's.
    /// C: getpos.c:getpos()
    fn fast_move_offset(&self, cursor_x: i16, cursor_y: i16) -> (i16, i16) {
        let (saved_dx, saved_dy) = (self.hero.dx as i16, self.hero.dy as i16);
        if self.options.instance_flags.location_move_skip {
            let glyph = self.glyph_at(cursor_x, cursor_y);
            let (mut dx, mut dy) = (saved_dx, saved_dy);
            while crate::dungeon::level::is_on_map(cursor_x + dx, cursor_y + dy)
                && glyph == self.glyph_at(cursor_x + dx, cursor_y + dy)
                && crate::dungeon::level::is_on_map(
                    cursor_x + dx + saved_dx,
                    cursor_y + dy + saved_dy,
                )
                && glyph == self.glyph_at(cursor_x + dx + saved_dx, cursor_y + dy + saved_dy)
            {
                dx += saved_dx;
                dy += saved_dy;
            }
            (dx, dy)
        } else {
            (8 * saved_dx, 8 * saved_dy)
        }
    }

    /// Turns `autodescribe` on or off and says so; returns whether it is on.
    /// C: getpos.c:getpos()
    fn toggle_autodescribe(&mut self) -> bool {
        self.options.instance_flags.autodescribe = !self.options.instance_flags.autodescribe;
        self.print_message(&format!(
            "Automatic description {}is {}.",
            if self.flags.verbose {
                "of features under cursor "
            } else {
                ""
            },
            if self.options.instance_flags.autodescribe {
                "on"
            } else {
                "off"
            }
        ));
        self.options.instance_flags.autodescribe
    }

    /// Moves on to the next filter of the targets the jump keys go to, and
    /// says which it is.
    /// C: getpos.c:getpos()
    fn toggle_location_filter(&mut self) {
        const VIEW_FILTERS: [&str; 3] = [
            "Not limiting targets",
            "Limiting targets to those in sight",
            "Limiting targets to those in same area",
        ];
        self.options.instance_flags.location_filter =
            (self.options.instance_flags.location_filter + 1) % NUM_GFILTER;
        self.print_message(&format!(
            "{}.",
            VIEW_FILTERS[self.options.instance_flags.location_filter as usize]
        ));
    }

    /// Turns the menu of targets for the jump keys on or off and says so.
    /// C: getpos.c:getpos()
    fn toggle_location_menu(&mut self) {
        self.options.instance_flags.location_use_menu =
            !self.options.instance_flags.location_use_menu;
        self.print_message(&format!(
            "{} a menu to show possible targets{}.",
            if self.options.instance_flags.location_use_menu {
                "Using"
            } else {
                "Not using"
            },
            if self.options.instance_flags.location_use_menu {
                " for 'm|M', 'o|O', 'd|D', and 'x|X'"
            } else {
                ""
            }
        ));
    }

    /// Turns `location_move_skip` on or off and says so.
    /// C: getpos.c:getpos()
    fn toggle_move_skipping(&mut self) {
        self.options.instance_flags.location_move_skip =
            !self.options.instance_flags.location_move_skip;
        self.print_message(&format!(
            "{}kipping over similar terrain when fastmoving the cursor.",
            if self.options.instance_flags.location_move_skip {
                "S"
            } else {
                "Not s"
            }
        ));
    }

    /// What to tell the player who typed a key that is no direction: that
    /// picking was aborted, or, when a pick is `force`d, the keys to use.
    /// C: getpos.c:getpos()
    fn unknown_direction_note(&self, force: bool) -> String {
        if !force {
            "aborted".to_owned()
        } else {
            let key = |g: &Game, name: &str| {
                visible_control(
                    g.options
                        .key_bindings
                        .command_by_function(command_function(name)),
                )
            };
            format!(
                "use '{}', '{}', '{}', '{}' or '{}'",
                key(self, "movewest"),
                key(self, "movesouth"),
                key(self, "movenorth"),
                key(self, "moveeast"),
                self.options.special_key_text(SpecialKey::Pick)
            )
        }
    }
}

/// The kind of terrain glyph `glyph` shows, for the area filter:
/// floor, wall, corridor, water, lava, or 0.
/// C: getpos.c:gloc_filter_classify_glyph()
fn location_filter_classify_glyph(glyph: i32) -> i32 {
    if !glyph_is_map_symbol(glyph) {
        return 0;
    }
    let c = glyph_map_symbol(glyph);
    if is_map_symbol_room(c) || is_map_symbol_furniture(c) {
        1
    } else if is_map_symbol_wall(c) || c == S_tree {
        2
    } else if is_map_symbol_corridor(c) {
        3
    } else if is_map_symbol_water(c) {
        4
    } else if is_map_symbol_lava(c) {
        5
    } else {
        0
    }
}

impl Level {
    /// Whether (`x`, `y`) is the known vibrating square.
    /// C: getpos.c:known_vibrating_square_at()
    /// C: hack.c:invocation_pos()
    fn known_vibrating_square_at(&self, x: i16, y: i16) -> bool {
        let position = Coord { x, y };
        // As C's `invocation_pos()`; the vibrating square is the only
        // trap of its kind on its level.
        self.trap_at(position).is_some_and(|t| {
            let trap = &self.traps[t];
            trap.kind == VIBRATING_SQUARE as u8 && trap.seen
        })
    }
}

impl Hero {
    /// `at` as the `whatis_coord` option `coordinate_mode` describes it.
    /// C: getpos.c:coord_desc()
    pub(crate) fn coordinate_description(&self, at: Coord, coordinate_mode: u8) -> String {
        let Coord { x, y } = at;
        match coordinate_mode {
            GPCOORDS_COMFULL | GPCOORDS_COMPASS => {
                let (dx, dy) = (x - self.position.x, y - self.position.y);
                format!(
                    "({})",
                    distance_description(dx, dy, coordinate_mode == GPCOORDS_COMFULL)
                )
            }
            GPCOORDS_MAP => format!("<{x},{y}>"),
            GPCOORDS_SCREEN => format!("[{:02},{:02}]", y + 2, x),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_stay_on_the_map_keeping_the_slope() {
        let (mut x, mut y) = (3, 2);
        truncate_to_map(&mut x, &mut y, -8, -8);
        assert_eq!((x, y), (1, 0));
        let (mut x, mut y) = (75, 10);
        truncate_to_map(&mut x, &mut y, 8, 0);
        assert_eq!((x, y), (79, 10));
    }

    #[test]
    fn distances_are_described_like_c() {
        assert_eq!(distance_description(0, 0, false), "here");
        assert_eq!(distance_description(-1, -1, true), "northwest");
        assert_eq!(distance_description(3, -5, false), "5n,3e");
        assert_eq!(distance_description(-2, 7, true), "7south,2west");
    }

    /// C's truncate_to_map() in getpos.c: a step past an edge stops at it,
    /// and a diagonal one is shortened on both axes.
    #[test]
    fn steps_past_any_edge_stop_at_it() {
        for ((x, y), (dx, dy), end) in [
            ((5, 5), (3, -2), (8, 3)),
            ((78, 18), (8, 8), (79, 19)),
            ((40, 10), (0, -20), (40, 0)),
            ((40, 18), (-8, 8), (38, 20)),
            ((2, 1), (-8, -8), (1, 0)),
            ((1, 10), (-8, 0), (1, 10)),
        ] {
            let (mut cursor_x, mut cursor_y) = (x, y);
            truncate_to_map(&mut cursor_x, &mut cursor_y, dx, dy);
            assert_eq!((cursor_x, cursor_y), end, "({x},{y}) by ({dx},{dy})");
        }
    }

    /// C's dxdy_to_dist_descr() in getpos.c: one step is a direction's name,
    /// longer distances are counted, each at most 9999.
    #[test]
    fn far_distances_are_counted_north_or_south_first() {
        for ((dx, dy, full), text) in [
            ((0, -1, false), "north"),
            ((1, 1, false), "southeast"),
            ((2, 0, true), "2east"),
            ((0, 2, false), "2s"),
            ((1, 2, false), "2s,1e"),
            ((-3, -3, true), "3north,3west"),
            ((0, -12_000, false), "9999n"),
            ((12_000, 1, false), "1s,9999e"),
        ] {
            assert_eq!(distance_description(dx, dy, full), text, "({dx},{dy})");
        }
    }

    /// C's gloc_filter_classify_glyph() in getpos.c: floor and furniture,
    /// walls (stone among them) and trees, corridors, water and lava; the
    /// rest, and glyphs that are not map symbols, are 0.
    #[test]
    fn terrain_glyphs_fall_in_five_kinds_for_the_area_filter() {
        let first_symbol_glyph = |symbol: u32| GLYPH_CMAP_A_OFF + (symbol - S_ndoor) as i32;
        let second_symbol_glyph = |symbol: u32| GLYPH_CMAP_B_OFF + (symbol - S_grave) as i32;
        for (glyph, kind) in [
            (first_symbol_glyph(S_room), 1),
            (first_symbol_glyph(S_darkroom), 1),
            (first_symbol_glyph(S_upstair), 1),
            (GLYPH_ALTAR_OFF, 1),
            (second_symbol_glyph(S_grave), 1),
            (second_symbol_glyph(S_fountain), 1),
            (GLYPH_CMAP_STONE_OFF, 2),
            (GLYPH_CMAP_MAIN_OFF, 2),
            (GLYPH_CMAP_MINES_OFF + (S_hwall - S_vwall) as i32, 2),
            (first_symbol_glyph(S_tree), 2),
            (first_symbol_glyph(S_corr), 3),
            (first_symbol_glyph(S_litcorr), 3),
            (second_symbol_glyph(S_pool), 4),
            (second_symbol_glyph(S_water), 4),
            (second_symbol_glyph(S_lava), 5),
            (second_symbol_glyph(S_lavawall), 5),
            (first_symbol_glyph(S_engroom), 0),
            (first_symbol_glyph(S_vodoor), 0),
            (second_symbol_glyph(S_ice), 0),
            (GLYPH_MON_OFF, 0),
        ] {
            assert_eq!(location_filter_classify_glyph(glyph), kind, "glyph {glyph}");
        }
    }
}
