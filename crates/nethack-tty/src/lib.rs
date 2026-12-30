// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from wintty.c, wintty.h, termcap.c,
// display.c, windows.c, getline.c, unixtty.c and unixunix.c. The Git history
// records each change and its date.
//
// Copyright (c) David Cohrs, 1991
// Copyright (c) David Cohrs, 1991,1992
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Dean Luick, with acknowledgements to Kevin Darcy and Dave
//     Cohrs, 1990.
// Copyright (c) D. Cohrs, 1993.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2015.
// NetHack may be freely redistributed.  See license for details.

//! The window port for text terminals: windows that share one screen, with a
//! message line on top, the map below it and the status lines at the bottom.
//!
//! C's port calls back into the game where it has to draw the map again. Here the
//! port can't reach the game that owns it. It shares the buffer of what the map
//! shows, which is all that uncovering a part of the map takes, and asks for a
//! [`Redraw`] when the game has to do more.
//! C: wintty.c
//! C: wintty.h

pub(crate) mod capabilities;
mod menus;
mod message_line;
mod modes;
mod status;

use std::cell::RefCell;
use std::ffi::CStr;
use std::io::Write as _;
use std::rc::Rc;

use capabilities::{Capabilities, sequence};
use menus::MenuItem;
use modes::Modes;
use nethack_rs::display::symbols::SymbolHandling;
use nethack_rs::display::{
    GLYPH_UNEXPLORED, GlyphBuffer, GlyphInfo, MG_BW_ENGR, MG_BW_ICE, MG_BW_LAVA, MG_BW_SINK,
    MG_DETECT, MG_FEMALE, MG_OBJPILE, MG_PET,
};
use nethack_rs::dungeon::level::{COLNO, ROWNO};
use nethack_rs::flags::ColorAttr;
use nethack_rs::interface::colors::BASIC_COLOR;
use nethack_rs::interface::status_line::ConditionStyles;
use nethack_rs::interface::window::{
    Input, InputEnded, MenuPick, PortSettings, Redraw, Signal, TextAttribute, WindowId, WindowKind,
    WindowPort,
};
use nethack_rs::interface::window_helpers::NO_COLOR;

const ESC: u8 = 0x1b;
const CTRL_P: u8 = 0x10;
/// How many windows there can be at once.
/// C: MAXWIN
const MAX_WINDOWS: usize = 20;
/// The window that covers the whole screen, below all others.
/// C: BASE_WINDOW
const BASE: usize = 0;
/// C: defmorestr[]
const MORE: &[u8] = b"--More--";
/// What closes a text window.
/// C: quitchars[]
const QUIT_KEYS: &[u8] = b" \r\n\x1b";
/// The longest message history.
/// C: MAX_MSG_HISTORY
const MAX_MESSAGE_HISTORY: i32 = 60;

/// C: NHW_*, with NHW_BASE
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Base,
    Message,
    Status,
    Map,
    Menu,
    Text,
}

/// One window.
/// C: struct WinDesc
#[derive(Debug)]
struct Window {
    kind: Kind,
    /// The player pressed ESC. For messages, no more are shown until there is
    /// new input.
    /// C: WIN_CANCELLED, WIN_STOP
    stopped: bool,
    /// C: WIN_NOSTOP
    is_urgent: bool,
    active: bool,
    /// Its place on the screen.
    /// C: offx, offy
    left: i32,
    top: i32,
    rows: i32,
    columns: i32,
    /// C: curx, cury
    x: i32,
    y: i32,
    /// How much is used. For messages: where the next goes in the history, and
    /// which `^P` shows next.
    /// C: maxrow, maxcol
    used_rows: i32,
    used_columns: i32,
    /// Lines of text with their attributes; for messages, the history.
    /// C: data
    lines: Vec<Option<(TextAttribute, Vec<u8>)>>,
    /// Shown at the end instead of "--More--".
    /// C: morestr
    end_text: Option<Vec<u8>>,
    /// C: mlist
    items: Vec<MenuItem>,
    /// Where each page starts.
    /// C: plist
    pages: Vec<usize>,
    /// How many items the player can pick.
    how: i32,
    /// The menu commands whose keys items of this menu have.
    /// C: cmd_overrides
    command_overrides: [bool; menus::MOST_MENU_COMMANDS],
}

/// What the message line holds.
/// C: ttyDisplay->toplin
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum TopLine {
    /// C: TOPLINE_EMPTY
    #[default]
    Empty,
    /// Something that the player has not seen yet.
    /// C: TOPLINE_NEED_MORE
    Unseen,
    /// C: TOPLINE_NON_EMPTY
    Seen,
    /// C: TOPLINE_SPECIAL_PROMPT
    Prompt,
}

/// Which part of the map fits on the screen.
/// C: clipx, clipxmax, clipy, clipymax
#[derive(Clone, Copy, Debug)]
struct MapView {
    x: i32,
    x_end: i32,
    y: i32,
    y_end: i32,
}

/// C: struct DisplayDesc
pub struct TerminalWindowPort {
    output: Vec<u8>,
    capabilities: Capabilities,
    modes: Option<Modes>,
    /// The terminal is ready.
    /// C: ttyDisplay
    started: bool,
    /// There is a message window, so that messages can go there.
    /// C: iflags.window_inited
    has_messages: bool,
    /// The size of the screen, and where its cursor is.
    /// C: LI, CO
    rows: i32,
    columns: i32,
    x: i32,
    y: i32,
    /// The colors in effect.
    color: i32,
    frame_color: i32,
    top_line: TopLine,
    /// The newest message, which is not in the history yet.
    /// C: gt.toplines
    top_text: Vec<u8>,
    /// Lines were written past the windows.
    /// C: rawprint
    raw_printed: bool,
    /// C: program_state.early_options
    reading_early_options: bool,
    /// C: inmore
    in_more: bool,
    /// How many prompts wait for a key.
    /// C: inread
    reading: i32,
    /// A key that also closes "--More--".
    /// C: dismiss_more
    extra_key: u8,
    /// The key that closed the last "--More--" or window.
    /// C: morc
    closing_key: u8,
    /// A menu of the character selection waits for a key, and is drawn again
    /// if the window changes its size (UB-120).
    redraws_menu: bool,
    /// The window changed its size while such a menu waited.
    menu_resized: bool,
    windows: [Option<Window>; MAX_WINDOWS],
    message: Option<usize>,
    status_window: Option<usize>,
    map: Option<usize>,
    /// The whole screen is being cleared.
    /// C: erasing_tty_screen
    erasing: bool,
    map_view: Option<MapView>,
    /// The terminal shows line-drawing characters.
    /// C: GFlag
    in_graphics: bool,
    cursor_shown: Option<bool>,
    settings: PortSettings,
    /// What the map shows.
    map_buffer: Rc<RefCell<GlyphBuffer>>,
    /// The frame colors that the map was last drawn with.
    frame_colors: Box<[[u8; COLNO]; ROWNO]>,
    /// C: gm.mapped_menu_cmds, gm.mapped_menu_op
    menu_keys: Vec<(u8, u8)>,
    prompt_style: ColorAttr,
    status: status::StatusDisplay,
    /// The status window has been cleared for its first fields.
    /// C: windowdata_init
    status_cleared: bool,
    history: message_line::HistoryCopy,
    /// The answer to "#" in the last question.
    /// C: yn_number
    number: i64,
    /// The names of the extended commands, and whether they complete.
    commands: Vec<(&'static str, bool)>,
    redraw: Redraw,
    signal: Option<Signal>,
}

impl TerminalWindowPort {
    /// A port that shows the map of `map_buffer`.
    pub fn new(map_buffer: Rc<RefCell<GlyphBuffer>>) -> Self {
        Self {
            output: Vec::new(),
            capabilities: Capabilities::default(),
            modes: None,
            started: false,
            has_messages: false,
            rows: 0,
            columns: 0,
            x: 0,
            y: 0,
            color: NO_COLOR,
            frame_color: NO_COLOR,
            top_line: TopLine::Empty,
            top_text: Vec::new(),
            raw_printed: false,
            reading_early_options: false,
            in_more: false,
            reading: 0,
            extra_key: 0,
            closing_key: 0,
            redraws_menu: false,
            menu_resized: false,
            windows: [const { None }; MAX_WINDOWS],
            message: None,
            status_window: None,
            map: None,
            erasing: false,
            map_view: None,
            in_graphics: false,
            cursor_shown: None,
            settings: PortSettings::default(),
            map_buffer,
            frame_colors: Box::new([[NO_COLOR as u8; COLNO]; ROWNO]),
            menu_keys: Vec::new(),
            prompt_style: ColorAttr {
                color: NO_COLOR,
                attribute: TextAttribute::NONE.0,
            },
            status: status::StatusDisplay::default(),
            status_cleared: false,
            history: message_line::HistoryCopy::default(),
            number: 0,
            commands: Vec::new(),
            redraw: Redraw::None,
            signal: None,
        }
    }

    fn window(&mut self, id: usize) -> &mut Window {
        self.windows
            .get_mut(id)
            .and_then(Option::as_mut)
            .unwrap_or_else(|| panic!("Bad window Id {id}"))
    }

    /// The place of a window that the game knows as `id`.
    fn place(&self, id: WindowId) -> Option<usize> {
        let at = usize::try_from(id.as_raw()).ok()?;
        self.windows.get(at)?.as_ref().map(|_| at)
    }

    fn known_place(&self, id: WindowId) -> usize {
        self.place(id)
            .unwrap_or_else(|| panic!("Bad window Id {}", id.as_raw()))
    }

    // What goes to the terminal.

    fn put(&mut self, byte: u8) {
        self.output.push(byte);
    }

    /// C: termcap.c:xputs()
    fn send(&mut self, text: &[u8]) {
        self.output.extend(text);
    }

    /// C: wintty.c:tty_mark_synch()
    fn flush(&mut self) {
        let mut screen = std::io::stdout().lock();
        // If the terminal is gone, the next read finds out.
        let _ = screen.write_all(&self.output);
        let _ = screen.flush();
        self.output.clear();
    }

    /// Sends what `choose` picks from the terminal's capabilities.
    fn send_capability<'c>(
        &'c mut self,
        choose: impl FnOnce(&'c Capabilities) -> Option<&'c CStr>,
    ) {
        if let Some(text) = choose(&self.capabilities) {
            let text = sequence(text);
            self.output.extend(text);
        }
    }

    /// C: termcap.c:term_start_attr()
    fn start_attribute(&mut self, attribute: TextAttribute) {
        self.send_capability(|it| Some(it.start_attribute(attribute)));
    }

    /// C: termcap.c:term_end_attr()
    fn end_attribute(&mut self, attribute: TextAttribute) {
        self.send_capability(|it| Some(it.end_attribute(attribute)));
    }

    /// C: termcap.c:term_start_color()
    fn start_color(&mut self, color: i32) {
        self.send_capability(|it| Some(it.start_color(color)));
    }

    /// C: termcap.c:term_end_color()
    fn end_color(&mut self) {
        self.send_capability(|it| Some(&it.normal));
    }

    /// Starts or ends the emphasis of prompts, if the player wants it.
    /// C: termcap.c:standoutbeg()
    /// C: termcap.c:standoutend()
    fn stand_out(&mut self, on: bool) {
        if self.settings.standout {
            self.send_capability(|it| Some(if on { &it.standout.0 } else { &it.standout.1 }));
        }
    }

    /// C: termcap.c:term_curs_set()
    fn show_cursor(&mut self, shown: bool) {
        if self.cursor_shown != Some(shown) {
            self.send_capability(|it| it.cursor(shown));
            self.cursor_shown = Some(shown);
        }
    }

    /// C: termcap.c:backsp()
    fn backspace(&mut self) {
        self.send_capability(|it| Some(&it.left));
    }

    // Moving the cursor. C has these in termcap.c, where they call tty_curs().

    /// C: termcap.c:cmov()
    fn jump_to(&mut self, x: i32, y: i32) {
        let text = self.capabilities.move_to(x, y);
        self.send(&text);
        (self.x, self.y) = (x, y);
    }

    /// Goes to (`x`, `y`) in small steps.
    /// C: termcap.c:nocmov()
    fn step_to(&mut self, x: i32, y: i32) {
        let jumps = self.capabilities.moves_anywhere();
        if self.y > y {
            if let Some(up) = self.capabilities.up.clone() {
                while self.y > y {
                    self.send(&sequence(&up));
                    self.y -= 1;
                }
            } else if jumps {
                self.jump_to(x, y);
            } else if self.capabilities.home.is_some() {
                self.go_home();
                self.move_cursor(BASE, x + 1, y);
            }
        } else if self.y < y {
            if let Some(down) = self.capabilities.down.clone() {
                while self.y < y {
                    self.send(&sequence(&down));
                    self.y += 1;
                }
            } else if jumps {
                self.jump_to(x, y);
            } else {
                while self.y < y {
                    self.put(b'\n');
                    self.x = 0;
                    self.y += 1;
                }
            }
        }
        if self.x < x {
            match self.capabilities.right.clone() {
                None => self.jump_to(x, y),
                Some(right) => {
                    while self.x < x {
                        self.send(&sequence(&right));
                        self.x += 1;
                    }
                }
            }
        } else {
            while self.x > x {
                self.backspace();
                self.x -= 1;
            }
        }
    }

    /// C: termcap.c:home()
    fn go_home(&mut self) {
        if self.capabilities.home.is_some() {
            self.send_capability(|it| it.home.as_deref());
        } else if self.capabilities.moves_anywhere() {
            let text = self.capabilities.move_to(0, 0);
            self.send(&text);
        } else {
            self.move_cursor(BASE, 1, 0);
        }
        (self.x, self.y) = (0, 0);
    }

    /// Moves the cursor to column `x`, from 1, and row `y` of window `id`.
    /// C: wintty.c:tty_curs()
    fn move_cursor(&mut self, id: usize, x: i32, y: i32) {
        let (old_x, old_y) = (self.x, self.y);
        let window = self.window(id);
        let x = x - 1;
        (window.x, window.y) = (x, y);
        let is_map = window.kind == Kind::Map;
        let (mut x, mut y) = (x + window.left, y + window.top);
        if is_map && let Some(view) = self.map_view {
            x -= view.x;
            y -= view.y;
        }
        if (x, y) == (old_x, old_y) {
            return;
        }
        if is_map {
            self.end_glyphs();
        }
        if self.capabilities.right.is_none() && (old_x != x || x <= 3) {
            self.jump_to(x, y);
            return;
        }
        let jumps = self.capabilities.moves_anywhere();
        let (across, down) = ((old_x - x).abs(), (old_y - y).abs());
        if down <= 3 && across <= 3 {
            self.step_to(x, y);
        } else if (x <= 3 && down <= 3) || (!jumps && x < across) {
            self.put(b'\r');
            self.x = 0;
            self.step_to(x, y);
        } else if !jumps {
            self.step_to(x, y);
        } else {
            self.jump_to(x, y);
        }
        (self.x, self.y) = (x, y);
    }

    /// Clears the rest of the line.
    /// C: termcap.c:cl_end()
    fn clear_line(&mut self) {
        if self.capabilities.clear_to_line_end.is_some() {
            self.send_capability(|it| it.clear_to_line_end.as_deref());
        } else {
            for _ in self.x + 1..self.columns {
                self.put(b' ');
            }
            self.move_cursor(BASE, self.x + 1, self.y);
        }
    }

    /// Clears the rest of the screen.
    /// C: termcap.c:cl_eos()
    fn clear_below(&mut self) {
        if self.capabilities.clear_to_screen_end.is_some() {
            self.send_capability(|it| it.clear_to_screen_end.as_deref());
        } else {
            for _ in self.y + 1..=self.rows - 2 {
                self.clear_line();
                self.put(b'\n');
            }
            self.clear_line();
            self.move_cursor(BASE, self.x + 1, self.y);
        }
    }

    /// Clears the screen, and what is remembered of it.
    /// C: termcap.c:term_clear_screen()
    /// C: wintty.c:erase_tty_screen()
    fn erase_screen(&mut self) {
        if self.capabilities.clear_screen.is_empty() {
            return;
        }
        self.send_capability(|it| Some(&it.clear_screen));
        self.go_home();
        if self.is_cut_off() || self.erasing {
            return;
        }
        self.erasing = true;
        for id in 0..MAX_WINDOWS {
            if self.windows[id].as_ref().is_some_and(|it| it.active) {
                self.clear(id);
            }
        }
        self.move_cursor(BASE, 1, 0);
        self.erasing = false;
    }

    // Glyphs.

    /// Leaves the color and the line-drawing characters of the map.
    /// C: wintty.c:end_glyphout()
    fn end_glyphs(&mut self) {
        if self.is_cut_off() {
            return;
        }
        if std::mem::take(&mut self.in_graphics) {
            let text = self.capabilities.graphics(false);
            self.send(&text);
        }
        if self.color != NO_COLOR {
            self.end_color();
            self.color = NO_COLOR;
        }
    }

    /// Writes a character of the map, which can be a line-drawing one.
    /// C: wintty.c:g_putch()
    fn put_symbol(&mut self, symbol: u8) {
        let handling = self.settings.handling;
        let is_dec = handling == SymbolHandling::Dec;
        let as_it_is = matches!(handling, SymbolHandling::Utf8 | SymbolHandling::Ibm)
            || (self.settings.eight_bit && (!is_dec || symbol & 0x7f < 0x60));
        if as_it_is {
            self.put(symbol);
        } else if symbol & 0x80 != 0 {
            if !self.in_graphics || self.capabilities.normal_ends_graphics {
                let text = self.capabilities.graphics(true);
                self.send(&text);
                self.in_graphics = true;
            }
            self.put(symbol ^ 0x80);
        } else {
            if std::mem::take(&mut self.in_graphics) {
                let text = self.capabilities.graphics(false);
                self.send(&text);
            }
            self.put(symbol);
        }
    }

    /// C: wintty.c:tty_print_glyph()
    /// C: wintty.c:g_pututf8()
    /// C: termcap.c:term_start_extracolor()
    /// C: termcap.c:term_end_extracolor()
    /// C: termcap.c:term_start_bgcolor()
    /// C: termcap.c:emit24bit()
    /// C: termcap.c:emit256()
    fn draw_glyph(&mut self, id: usize, x: i32, y: i32, glyph: &GlyphInfo, frame_color: i32) {
        if self.is_cut_off() {
            return;
        }
        if let Some(view) = self.map_view
            && (x <= view.x || y < view.y || x >= view.x_end || y >= view.y_end)
        {
            return;
        }
        let map = &glyph.glyph_map;
        let mut color = i32::from(map.color);
        let special = map.glyph_flags;
        self.move_cursor(id, x, y);
        if self.capabilities.underscore_overstrikes && glyph.tty_char == b'_' {
            self.put(b' ');
            self.backspace();
        }
        let uses_color = self.settings.use_color;
        let mut has_custom_color = false;
        if uses_color {
            if color != self.color && self.color != NO_COLOR {
                self.end_color();
            }
            if map.custom_color != 0 {
                if map.custom_color & BASIC_COLOR != 0 {
                    color = (map.custom_color & !BASIC_COLOR) as i32;
                } else if self.capabilities.color_count >= 256 {
                    let text = if self.capabilities.color_count == 256 {
                        format!("\x1b[38;5;{}m", map.terminal_color)
                    } else {
                        let [_, red, green, blue] = map.custom_color.to_be_bytes();
                        format!("\x1b[38;2;{red};{green};{blue}m")
                    };
                    self.send(text.as_bytes());
                    has_custom_color = true;
                }
            }
            if !has_custom_color {
                self.color = color;
                if color != NO_COLOR {
                    self.start_color(color);
                }
            }
        }
        // After the color, since its end can also end inverse.
        let inverse = MG_DETECT | MG_BW_LAVA | MG_BW_ICE | MG_BW_SINK | MG_BW_ENGR;
        let settings = &self.settings;
        let mut attribute = TextAttribute::NONE;
        if uses_color && frame_color != NO_COLOR {
            self.frame_color = frame_color;
            self.send(format!("\x1b[{}m", frame_color % 8 + 40).as_bytes());
        } else if special & MG_PET != 0 && settings.highlights_pets {
            attribute = TextAttribute(settings.pet_attribute);
        } else if settings.use_inverse
            && ((special & MG_OBJPILE != 0 && settings.highlights_piles)
                || (special & MG_FEMALE != 0 && settings.marks_females)
                || special & inverse != 0)
        {
            attribute = TextAttribute::INVERSE;
        }
        self.start_attribute(attribute);
        match map.character {
            Some(character) if self.settings.handling == SymbolHandling::Utf8 => {
                let mut bytes = [0; 4];
                let text = character.encode_utf8(&mut bytes);
                self.send(text.as_bytes());
            }
            _ => self.put_symbol(glyph.tty_char),
        }
        self.end_attribute(attribute);
        if uses_color {
            if self.color != NO_COLOR || self.frame_color != NO_COLOR {
                self.end_color();
                (self.color, self.frame_color) = (NO_COLOR, NO_COLOR);
            }
            if has_custom_color {
                self.send(b"\x1b[0m");
            }
        }
        self.window(id).x += 1;
        self.x += 1;
    }

    /// Draws columns `start` and on of row `y` of the map again.
    /// C: display.c:row_refresh()
    fn refresh_row(&mut self, start: i32, y: i32) {
        let Some(map) = self.map else {
            return;
        };
        let blank = GlyphBuffer::default().rows[0][0];
        let row = self.map_buffer.borrow().rows[y as usize];
        let corner = self.map_buffer.borrow().rows[0][0];
        let force = (
            corner.tty_char,
            corner.glyph_map.color,
            corner.glyph_map.glyph_flags,
        ) != (
            blank.tty_char,
            blank.glyph_map.color,
            blank.glyph_map.glyph_flags,
        );
        for x in start.max(0)..COLNO as i32 {
            let entry = row[x as usize];
            let frame_color = i32::from(self.frame_colors[y as usize][x as usize]);
            if force || entry.glyph != GLYPH_UNEXPLORED || frame_color != NO_COLOR {
                let glyph = GlyphInfo {
                    glyph: entry.glyph,
                    tty_char: entry.tty_char,
                    glyph_map: entry.glyph_map,
                };
                self.draw_glyph(map, x, y, &glyph, frame_color);
            }
        }
    }

    /// Shows what is behind the corner of the screen from column `left` and down
    /// to row `bottom`. Between the pages of a menu, `first_row` is the first that
    /// the new page leaves free.
    /// C: wintty.c:docorner()
    fn uncover_corner(&mut self, left: i32, bottom: i32, first_row: Option<i32>) {
        if self.is_cut_off() {
            return;
        }
        let top = self.map.map_or(1, |map| self.window(map).top);
        let (view_x, view_y) = self.map_view.map_or((0, 0), |view| (view.x, view.y));
        for y in first_row.unwrap_or(0)..bottom.min(self.rows) {
            self.move_cursor(BASE, left, y);
            if first_row.is_none() {
                self.clear_line();
            }
            if y >= top && y + view_y <= ROWNO as i32 {
                self.refresh_row(left + view_x, y + view_y - top);
            }
        }
        self.end_glyphs();
        if let Some(status) = self.status_window
            && bottom.min(self.rows) >= self.window(status).top
            && first_row.is_none()
        {
            self.redraw = self.redraw.max(Redraw::Status);
        }
    }

    /// Does at once, as well as the port can, what the game was to draw again.
    /// This is for prompts that go on after a window closes in front of them.
    fn settle_redraw(&mut self) {
        match std::mem::take(&mut self.redraw) {
            Redraw::None | Redraw::Map | Redraw::StatusLater => {}
            Redraw::Status => self.render_status(true),
            Redraw::Screen => self.repaint(),
        }
    }

    /// Draws the map and the status lines again from what is remembered.
    /// C: display.c:docrt_flags()
    fn repaint(&mut self) {
        self.erase_screen();
        if self.map.is_some() {
            for y in 0..ROWNO as i32 {
                self.refresh_row(1, y);
            }
            self.end_glyphs();
            self.render_status(true);
        }
    }

    // Windows.

    /// C: wintty.c:tty_create_nhwindow()
    fn create(&mut self, kind: Kind) -> usize {
        let id = self.windows.iter().position(Option::is_none);
        let id = id.expect("there are few windows at once");
        let mut window = Window {
            kind,
            stopped: false,
            is_urgent: false,
            active: false,
            left: 0,
            top: 0,
            rows: 0,
            columns: self.columns,
            x: 0,
            y: 0,
            used_rows: 0,
            used_columns: 0,
            lines: Vec::new(),
            end_text: None,
            items: Vec::new(),
            pages: Vec::new(),
            how: 0,
            command_overrides: [false; menus::MOST_MENU_COMMANDS],
        };
        match kind {
            Kind::Base => window.rows = self.rows,
            Kind::Message => {
                let length = self.settings.message_history.clamp(20, MAX_MESSAGE_HISTORY);
                window.rows = length;
                window.columns = 0;
                window.lines = vec![None; length as usize];
                self.message = Some(id);
            }
            Kind::Status => {
                let rows = self.settings.status_rows();
                window.top = (self.rows - rows).min(ROWNO as i32 + 1);
                window.rows = rows;
                window.used_rows = rows;
                window.used_columns = self.columns;
                let blank = vec![b' '; (self.columns - 1).max(0) as usize];
                window.lines = vec![Some((TextAttribute::NONE, blank)); rows as usize];
                self.status_window = Some(id);
            }
            Kind::Map => {
                window.top = 1;
                window.rows = ROWNO as i32;
                window.columns = COLNO as i32;
                self.map = Some(id);
            }
            Kind::Menu | Kind::Text => {}
        }
        self.windows[id] = Some(window);
        id
    }

    /// Takes a menu or text window off the screen.
    /// C: wintty.c:erase_menu_or_text()
    fn uncover(&mut self, id: usize, clear: bool) {
        let window = self.window(id);
        let (left, top, rows) = (window.left, window.top, window.used_rows);
        if left != 0 {
            self.uncover_corner(left, rows + 1, None);
        } else if top != 0 {
            self.move_cursor(id, 1, 0);
            self.clear_below();
        } else if clear {
            self.erase_screen();
        } else {
            self.redraw = Redraw::Screen;
        }
    }

    /// C: wintty.c:free_window_info()
    fn forget_contents(&mut self, id: usize) {
        let window = self.window(id);
        window.lines.clear();
        window.rows = window.rows.min(0);
        window.used_rows = 0;
        window.used_columns = 0;
        window.items.clear();
        window.pages.clear();
        window.end_text = None;
        window.how = 0;
    }

    /// C: wintty.c:tty_clear_nhwindow()
    fn clear(&mut self, id: usize) {
        if self.is_cut_off() {
            return;
        }
        match self.window(id).kind {
            Kind::Message => {
                if self.top_line != TopLine::Empty {
                    if !self.erasing {
                        self.go_home();
                        self.clear_line();
                        let rows = self.window(id).y;
                        if rows != 0 {
                            self.uncover_corner(1, rows + 1, None);
                        }
                    }
                    self.top_line = TopLine::Empty;
                }
            }
            Kind::Status => {
                for y in 0..self.window(id).used_rows {
                    if !self.erasing {
                        self.move_cursor(id, 1, y);
                        self.clear_line();
                    }
                    if let Some((_, line)) = &mut self.window(id).lines[y as usize] {
                        line.fill(b' ');
                    }
                }
                self.redraw = self.redraw.max(Redraw::StatusLater);
            }
            Kind::Map | Kind::Base => {
                if !self.erasing {
                    self.erase_screen();
                }
            }
            Kind::Menu | Kind::Text => {
                if !self.erasing {
                    if self.window(id).active {
                        self.uncover(id, true);
                    }
                    self.forget_contents(id);
                }
            }
        }
        let window = self.window(id);
        (window.x, window.y) = (0, 0);
    }

    /// C: wintty.c:tty_display_nhwindow()
    fn display(&mut self, id: usize, blocking: bool) {
        if self.is_cut_off() || (self.window(id).stopped && self.window(id).kind != Kind::Message) {
            return;
        }
        self.raw_printed = false;
        match self.window(id).kind {
            Kind::Message => {
                if self.window(id).stopped {
                    return;
                }
                if self.top_line == TopLine::Unseen {
                    self.ask_for_more();
                    self.top_line = TopLine::Unseen; // This was reset.
                    self.clear(id);
                } else {
                    self.top_line = TopLine::Empty;
                }
                let window = self.window(id);
                (window.x, window.y) = (0, 0);
                self.has_messages = true;
            }
            Kind::Map => {
                self.end_glyphs();
                if blocking {
                    if self.top_line != TopLine::Empty {
                        self.top_line = TopLine::Unseen;
                    }
                    if let Some(message) = self.message {
                        self.display(message, true);
                    }
                    return;
                }
                self.flush();
            }
            Kind::Base => self.flush(),
            Kind::Menu | Kind::Text => self.display_contents(id),
            Kind::Status => {}
        }
        self.window(id).active = true;
    }

    /// Shows a menu or text window, and waits until the player closes it.
    /// C: wintty.c:tty_display_nhwindow()
    fn display_contents(&mut self, id: usize) {
        let columns = self.columns;
        let window = self.window(id);
        window.active = true;
        if window.kind == Kind::Text {
            window.used_columns = columns; // It takes the full width.
            window.left = 0;
        } else {
            let left = (columns / 2).min(82).min(columns - window.used_columns - 1);
            window.left = left.max(0);
            window.top = 0;
        }
        let (rows, top) = (window.used_rows, window.top);
        if self.top_line == TopLine::Unseen
            && let Some(message) = self.message
        {
            self.display(message, true);
        }
        let overlays = self.settings.menu_overlay;
        if rows >= self.rows || !overlays {
            self.window(id).left = 0;
            if top != 0 || overlays {
                self.move_cursor(id, 1, 0);
                self.clear_below();
            } else {
                self.erase_screen();
            }
            self.top_line = TopLine::Empty;
        } else if let Some(message) = self.message {
            self.clear(message);
        }
        let window = self.window(id);
        if !window.lines.is_empty() || window.used_rows == 0 {
            self.show_text(id);
        } else {
            self.run_menu(id);
        }
    }

    /// Shows the lines of a window, page by page.
    /// C: wintty.c:process_text_window()
    fn show_text(&mut self, id: usize) {
        let lines = self.window(id).lines.clone();
        let (left, top, kind) = {
            let window = self.window(id);
            (window.left, window.top, window.kind)
        };
        let mut y = 0;
        for line in &lines {
            if self.is_cut_off() {
                self.closing_key = ESC;
                return;
            }
            if left == 0 && y + top == self.rows - 1 {
                self.move_cursor(id, 1, y);
                self.clear_line();
                self.ask_at_end(id, QUIT_KEYS);
                if self.closing_key == ESC {
                    self.window(id).stopped = true;
                    return;
                }
                if top != 0 {
                    self.move_cursor(id, 1, 0);
                    self.clear_below();
                } else {
                    self.erase_screen();
                }
                y = 0;
            }
            self.move_cursor(id, 1, y);
            y += 1;
            self.clear_line();
            let Some((attribute, text)) = line else {
                continue;
            };
            if left != 0 {
                self.put(b' ');
                self.x += 1;
            }
            self.start_attribute(*attribute);
            for (i, &byte) in text.iter().enumerate() {
                self.x += 1;
                if self.x >= self.columns {
                    break;
                }
                // A message of the history can start with a symbol of the map.
                if i == 0 && byte & 0x80 != 0 {
                    self.put_symbol(byte);
                    if self.settings.handling != SymbolHandling::Utf8 {
                        self.end_glyphs();
                    }
                } else {
                    self.put(byte);
                }
            }
            self.end_attribute(*attribute);
        }
        if kind == Kind::Text {
            self.move_cursor(BASE, 1, self.y + 1);
            self.clear_below();
        }
        let row = if kind == Kind::Text { self.rows - 1 } else { y };
        self.move_cursor(BASE, left + 1, row);
        self.clear_line();
        self.ask_at_end(id, QUIT_KEYS);
        if self.closing_key == ESC {
            self.window(id).stopped = true;
        }
    }

    /// Shows the text at the end of a page, and waits for one of `keys`.
    /// C: wintty.c:dmore()
    fn ask_at_end(&mut self, id: usize, keys: &[u8]) {
        if self.is_cut_off() {
            self.closing_key = ESC;
            return;
        }
        let window = self.window(id);
        let offset = if window.kind == Kind::Text { 1 } else { 2 };
        let text = window.end_text.clone().unwrap_or(MORE.to_vec());
        self.move_cursor(BASE, self.x + offset, self.y);
        self.stand_out(true);
        self.send(&text);
        self.x += text.len() as i32;
        self.stand_out(false);
        self.wait_for_key(keys);
    }

    /// C: wintty.c:tty_dismiss_nhwindow()
    fn dismiss(&mut self, id: usize) {
        if self.is_cut_off() {
            return;
        }
        match self.window(id).kind {
            Kind::Menu | Kind::Text => {
                if self.window(id).active {
                    // The last window of the game stays on the screen.
                    if self.has_messages && !self.erasing {
                        self.uncover(id, self.settings.in_role_selection);
                    }
                    self.window(id).active = false;
                }
            }
            kind => {
                if kind == Kind::Message && self.top_line != TopLine::Empty {
                    self.display(id, true);
                }
                self.move_cursor(BASE, 1, self.rows - 1);
                self.window(id).active = false;
            }
        }
        self.window(id).stopped = false;
        self.window(id).is_urgent = false;
    }

    /// C: wintty.c:tty_destroy_nhwindow()
    fn destroy(&mut self, id: usize) {
        if self.window(id).active {
            self.dismiss(id);
        }
        match self.window(id).kind {
            Kind::Message => {
                self.has_messages = false;
                self.message = None;
            }
            Kind::Map => {
                self.erase_screen();
                self.map = None;
            }
            Kind::Status => self.status_window = None,
            _ => {}
        }
        self.windows[id] = None;
    }

    /// C: wintty.c:tty_putstr()
    fn put_text(&mut self, id: usize, attribute: TextAttribute, text: &[u8]) {
        if self.is_cut_off() {
            return;
        }
        let kind = self.window(id).kind;
        if self.window(id).stopped && kind != Kind::Message {
            return;
        }
        let style = TextAttribute(attribute.0 & 0xf);
        let compressed;
        let text = if kind == Kind::Message {
            text
        } else {
            compressed = self.compress(text);
            &compressed
        };
        match kind {
            Kind::Message => self.put_message(id, attribute, text),
            Kind::Map | Kind::Base => {
                let (x, y) = (self.window(id).x, self.window(id).y);
                self.move_cursor(id, x + 1, y);
                self.start_attribute(style);
                for &byte in text {
                    if self.x >= self.columns - 1 {
                        if kind == Kind::Map {
                            break;
                        }
                        let window = self.window(id);
                        window.x = 0;
                        window.y += 1;
                        let y = window.y;
                        self.move_cursor(id, 1, y);
                    }
                    self.put(byte);
                    self.x += 1;
                }
                let window = self.window(id);
                window.x = 0;
                window.y += 1;
                self.end_attribute(style);
            }
            Kind::Menu | Kind::Text => self.add_line(id, attribute, text),
            Kind::Status => {}
        }
    }

    /// Adds a line to a window that is shown later.
    /// C: wintty.c:tty_putstr()
    fn add_line(&mut self, id: usize, attribute: TextAttribute, text: &[u8]) {
        let (rows, columns) = (self.rows, self.columns);
        let window = self.window(id);
        if window.kind == Kind::Text && window.y + window.top == rows - 1 {
            // Not a menu, so it can be shown a page at a time.
            window.used_columns = columns;
            self.display(id, true);
            let window = self.window(id);
            window.lines.clear();
            (window.used_rows, window.y) = (0, 0);
        }
        let window = self.window(id);
        let mut end = text.len();
        let mut rest = None;
        let length = text.len() as i32 + 1;
        window.used_columns = window.used_columns.max(length);
        if length > columns {
            let first = &text[..columns as usize];
            if let Some(at) = first.iter().rposition(|&c| c == b' ' || c == b'\n')
                && at != 0
            {
                end = at;
                rest = Some(at + 1);
            }
        }
        let y = window.y as usize;
        if window.lines.len() <= y {
            window.lines.resize(y + 1, None);
        }
        window.lines[y] = Some((attribute, text[..end].to_vec()));
        window.y += 1;
        window.used_rows = window.used_rows.max(window.y);
        if let Some(rest) = rest {
            self.put_text(id, attribute, &text[rest..]);
        }
    }

    /// `text` with single blanks, if it is too long for a line.
    /// C: wintty.c:compress_str()
    fn compress(&self, text: &[u8]) -> Vec<u8> {
        const BUFSZ: usize = 256;
        if (text.len() as i32) < self.columns && !text.contains(&b'\n') {
            return text.to_vec();
        }
        let mut out = Vec::new();
        let mut was_space = true;
        for &byte in text {
            let byte = if byte == b'\n' { b' ' } else { byte };
            if out.len() == BUFSZ - 1 {
                break;
            }
            if !(was_space && byte == b' ') {
                out.push(byte);
                was_space = byte == b' ';
            }
        }
        if (was_space && !out.is_empty()) || out.len() == BUFSZ - 1 {
            out.pop();
        }
        out
    }

    // Input.

    /// Whether the terminal is gone, so that all that is left is to go back to
    /// the game.
    /// C macro: wintty.c:HUPSKIP()
    /// C: windows.c:nhwindows_hangup()
    fn is_cut_off(&self) -> bool {
        modes::is_hung_up()
    }

    /// Waits for a key; ESC if there will be none. `None` if the player
    /// interrupts, which only `poll_key()` acts on.
    fn read_key(&mut self) -> Option<u8> {
        if self.is_cut_off() {
            return Some(ESC);
        }
        self.show_cursor(true);
        self.flush();
        if let Some(message) = self.message {
            self.window(message).stopped = false;
        }
        // A change of size while waiting shows only before the next key.
        let asks_for_key = modes::take_resize() && self.resize();
        let key = loop {
            if self.menu_resized {
                break 0;
            }
            match modes::read_byte() {
                Ok(Some(0)) => break ESC,
                Ok(Some(key)) => break key,
                Ok(None) => {
                    // Unlike C, a menu of the character selection is drawn
                    // again at once (docs/compatibility.md).
                    if self.redraws_menu && modes::take_resize() {
                        self.resize();
                    }
                    if modes::is_hung_up() {
                        break ESC;
                    }
                    if modes::is_interrupted() {
                        return None;
                    }
                }
                Err(modes::EndOfInput) => {
                    // C would go on with ESC for ever (ADR 0011).
                    modes::set_hung_up();
                    break ESC;
                }
            }
        };
        // The player pressed a key because the screen said so.
        let key = if asks_for_key {
            if let Some(message) = self.message {
                self.clear(message);
            }
            ESC
        } else {
            key
        };
        self.show_cursor(false);
        if self.top_line == TopLine::Unseen {
            self.top_line = TopLine::Seen;
        }
        Some(key)
    }

    /// The next key, whether or not the player interrupts.
    /// C: wintty.c:tty_nhgetch()
    fn next_key(&mut self) -> u8 {
        loop {
            if let Some(key) = self.read_key() {
                return key;
            }
            // C asks "Really quit?" at once, even in the middle of a prompt; here
            // that waits for the next command.
            if let Some(key) = self.read_key_after_interrupt() {
                return key;
            }
        }
    }

    /// As `read_key()`, with the interrupt kept for the next command.
    fn read_key_after_interrupt(&mut self) -> Option<u8> {
        modes::take_interrupt();
        let key = self.read_key();
        modes::note_interrupt_again();
        key
    }

    /// Waits for return, or one of `keys`, and notes which it was.
    /// C: getline.c:xwaitforspace()
    fn wait_for_key(&mut self, keys: &[u8]) {
        let extra = if self.started { self.extra_key } else { b'\n' };
        self.closing_key = 0;
        while !self.is_cut_off() {
            let key = self.next_key();
            if self.menu_resized || key == b'\n' || key == b'\r' {
                return;
            }
            if !self.settings.cbreak {
                continue;
            }
            if key == ESC {
                self.extra_key = 1;
                self.closing_key = ESC;
                return;
            }
            if keys.contains(&key) || key == extra {
                self.closing_key = key;
                return;
            }
            self.ring_bell();
        }
        self.closing_key = ESC;
    }

    /// C: wintty.c:getret()
    fn wait_for_return(&mut self) {
        // SAFETY: isatty() only asks about a descriptor.
        if unsafe { libc::isatty(libc::STDIN_FILENO) } == 0
            || self.reading_early_options
            || self.is_cut_off()
        {
            return;
        }
        self.put(b'\n');
        self.stand_out(true);
        let key = if self.settings.cbreak {
            "space"
        } else {
            "return"
        };
        self.send(format!("Hit {key} to continue: ").as_bytes());
        self.stand_out(false);
        self.wait_for_key(b" ");
    }

    // The size of the screen.

    /// The window has changed its size: draws everything again. True if a window
    /// is open in front of the map, which the player has to leave.
    /// C: wintty.c:resize_tty()
    /// C: wintty.c:winch_handler()
    fn resize(&mut self) -> bool {
        let (columns, rows) = modes::window_size();
        let new = (columns.unwrap_or(self.columns), rows.unwrap_or(self.rows));
        if !self.started || new == (self.columns, self.rows) {
            return false;
        }
        (self.columns, self.rows) = new;
        self.menu_resized = self.redraws_menu;
        let base = self.window(BASE);
        (base.columns, base.rows) = new;
        if !self.has_messages {
            return false;
        }
        let map = self
            .map
            .filter(|&map| self.windows[map].as_ref().is_some_and(|it| it.active));
        let cursor = map.map(|map| (self.window(map).x + 1, self.window(map).y));
        let mut old_top_line = std::mem::take(&mut self.top_line);
        self.erase_screen();
        self.renew_status_window();
        let mut is_covered = false;
        if map.is_some() {
            self.repaint();
            let special = [Some(BASE), self.map, self.status_window, self.message];
            is_covered = (0..MAX_WINDOWS).any(|id| {
                !special.contains(&Some(id))
                    && self.windows[id].as_ref().is_some_and(|it| it.active)
            });
            // Upstream bug UB-120 (docs/upstream-bugs.md): C asks for a key here
            // and makes it ESC, which quits the character selection; the port
            // draws such a menu again instead (docs/compatibility.md).
            is_covered &= !self.redraws_menu;
            if is_covered {
                old_top_line = TopLine::Empty;
                self.top_line = TopLine::Seen;
                self.add_to_top_line(b"Press a key to continue: ");
            }
        }
        if old_top_line != TopLine::Empty {
            let text = self.top_text.clone();
            self.add_to_top_line(&text);
            self.top_line = old_top_line;
        }
        if let (Some(map), Some((x, y))) = (map, cursor) {
            self.update_map_view(x, y);
            self.move_cursor(map, x, y);
        }
        self.redraw = Redraw::None;
        self.flush();
        is_covered
    }

    /// Works out whether the map fits.
    /// C: wintty.c:newclipping()
    fn update_map_view(&mut self, x: i32, y: i32) {
        let rows = 1 + ROWNO as i32 + self.settings.status_rows();
        if self.columns < COLNO as i32 || self.rows < rows {
            self.start_clipping();
            if x != 0 {
                self.keep_in_view(x, y);
            }
        } else {
            self.map_view = None;
        }
    }

    /// C: wintty.c:setclipped()
    fn start_clipping(&mut self) {
        self.map_view = Some(MapView {
            x: 0,
            x_end: self.columns,
            y: 0,
            y_end: self.rows - 1 - self.settings.status_rows(),
        });
    }

    /// C: wintty.c:tty_cliparound()
    fn keep_in_view(&mut self, x: i32, y: i32) {
        let Some(old) = self.map_view else {
            return;
        };
        let rows = self.rows - 1 - self.settings.status_rows();
        let mut view = old;
        if x < view.x + 5 {
            view.x = (x - 20).max(0);
            view.x_end = view.x + self.columns;
        } else if x > view.x_end - 5 {
            view.x_end = (view.x_end + 20).min(COLNO as i32);
            view.x = view.x_end - self.columns;
        }
        if y < view.y + 2 {
            view.y = (y - (view.y_end - view.y) / 2).max(0);
            view.y_end = view.y + rows;
        } else if y > view.y_end - 2 {
            view.y_end = (view.y_end + (view.y_end - view.y) / 2).min(ROWNO as i32);
            view.y = view.y_end - rows;
        }
        self.map_view = Some(view);
        if (view.x, view.y) != (old.x, old.y) {
            self.redraw = self.redraw.max(Redraw::Map);
        }
    }

    /// C: wintty.c:new_status_window()
    fn renew_status_window(&mut self) {
        if let Some(old) = self.status_window {
            self.clear(old);
            self.destroy(old);
            let new = self.create(Kind::Status);
            self.window(new).active = true;
            self.status.forget_screen();
            self.clear(new);
        }
    }

    // Beginning and end.

    /// C: unixtty.c:setftty()
    /// C: termcap.c:term_start_screen()
    fn start_screen(&mut self) {
        if let Some(modes) = &self.modes {
            modes.start();
        }
        let text = self.capabilities.start_screen();
        self.send(&text);
        if self.settings.handling == SymbolHandling::Dec {
            let text = self.capabilities.load_line_drawing();
            self.send(&text);
        }
        if self.settings.num_pad {
            let text = self.capabilities.keypad(true);
            self.send(&text);
        }
        self.show_cursor(false);
    }

    /// Gives the terminal back, then says `text`, or prints an empty line.
    /// C: wintty.c:tty_suspend_nhwindows()
    /// C: unixtty.c:settty()
    fn stop_screen(&mut self, text: Option<&str>) {
        self.show_cursor(true);
        self.erase_screen();
        let end = self.capabilities.end_screen();
        self.send(&end);
        self.flush();
        self.raw_print(text.unwrap_or(""));
        if let Some(modes) = &self.modes {
            modes.restore();
        }
    }
}

impl WindowPort for TerminalWindowPort {
    fn name(&self) -> &'static str {
        "tty"
    }

    /// C: tty_procs
    fn capabilities(&self) -> (u64, u64) {
        use nethack_rs::options::capabilities::*;
        (
            COLOR | HILITE_PET | INVERSE | EIGHT_BIT_INPUT,
            SELECT_SAVED
                | HILITE_STATUS
                | HIT_POINT_BAR
                | FLUSH_STATUS
                | RESET_STATUS
                | DARK_GRAY
                | SUPPRESS_HISTORY
                | URGENT_MESSAGES
                | STATUS_LINES
                | UNICODE
                | PET_ATTRIBUTE
                | EXTRA_COLORS
                | EXTRA_STATUS,
        )
    }

    /// C: wintty.c:tty_preference_update()
    fn preference_changed(&mut self, option: &str) {
        if option == "statuslines" && self.has_messages {
            self.renew_status_window();
            let cursor = self
                .map
                .map(|map| (self.window(map).x + 1, self.window(map).y));
            let (x, y) = cursor.unwrap_or((0, 0));
            self.update_map_view(x, y);
            self.redraw = self.redraw.max(Redraw::Status);
        }
    }

    fn set_reading_early_options(&mut self, reading: bool) {
        self.reading_early_options = reading;
    }

    fn has_colors(&mut self) -> bool {
        capabilities::has_colors()
    }

    fn update_settings(&mut self, settings: &PortSettings) {
        let loads_graphics = settings.handling == SymbolHandling::Dec
            && self.settings.handling != SymbolHandling::Dec;
        self.settings = settings.clone();
        if loads_graphics && self.started {
            let text = self.capabilities.load_line_drawing();
            self.send(&text);
        }
    }

    fn take_redraw(&mut self) -> Redraw {
        std::mem::take(&mut self.redraw)
    }

    fn color_count(&self) -> i32 {
        self.capabilities.color_count
    }

    fn asks_itself(&self) -> bool {
        true
    }

    fn rows(&self) -> i32 {
        self.rows
    }

    fn base_window(&self) -> Option<WindowId> {
        self.started.then(|| WindowId::new(BASE as i32))
    }

    /// C: wintty.c:tty_askname()
    fn ask_name(&mut self) -> Option<String> {
        const QUESTION: &[u8] = b"Who are you? ";
        const NAME_SIZE: usize = 32;
        self.put_text(BASE, TextAttribute::NONE, b"");
        for attempt in 1.. {
            if attempt > 10 {
                return None;
            }
            if attempt > 1 {
                let y = self.window(BASE).y;
                self.move_cursor(BASE, 1, y - 1);
                self.put_text(
                    BASE,
                    TextAttribute::NONE,
                    b"Enter a name for your character...",
                );
                // Erase what may be left of the last answer.
                let y = self.window(BASE).y;
                self.move_cursor(BASE, 1, y);
                self.clear_line();
            }
            self.put_text(BASE, TextAttribute::NONE, QUESTION);
            let y = self.window(BASE).y;
            self.move_cursor(BASE, QUESTION.len() as i32 + 1, y - 1);
            let mut name = Vec::new();
            loop {
                let mut key = self.next_key();
                if key == b'\n' || key == b'\r' {
                    break;
                }
                if key == ESC {
                    name.clear();
                    break;
                }
                // The usual erase keys, whatever the terminal's is.
                if key == 0x08 || key == 0x7f {
                    if name.pop().is_some() {
                        self.send(b"\x08 \x08");
                    }
                    continue;
                }
                // No digit first: the user's number goes in front of the name
                // in file names.
                let allowed = key == b'-'
                    || key == b'@'
                    || key.is_ascii_alphabetic()
                    || (key.is_ascii_digit() && !name.is_empty());
                if !allowed {
                    key = b'_';
                }
                if name.len() < NAME_SIZE - 1 {
                    self.put(key);
                    name.push(key);
                }
            }
            if !name.is_empty() {
                let y = self.window(BASE).y;
                self.move_cursor(BASE, 1, y + 1);
                return Some(String::from_utf8_lossy(&name).into_owned());
            }
        }
        None
    }

    fn set_extended_commands(&mut self, commands: Vec<(&'static str, bool)>) {
        self.commands = commands;
    }

    fn use_number_pad(&mut self, mode: i32) {
        if self.started && mode != 0 {
            let text = self.capabilities.keypad(mode > 0);
            self.send(&text);
        }
    }

    fn set_menu_keys(&mut self, keys: &[(u8, u8)]) {
        self.menu_keys = keys.to_vec();
    }

    fn create_window(&mut self, kind: WindowKind) -> WindowId {
        let kind = match kind {
            WindowKind::Message => Kind::Message,
            WindowKind::Status => Kind::Status,
            WindowKind::Map => Kind::Map,
            WindowKind::Menu | WindowKind::PermanentInventory => Kind::Menu,
            WindowKind::Text => Kind::Text,
        };
        WindowId::new(self.create(kind) as i32)
    }

    fn display_window(&mut self, id: WindowId, blocking: bool) {
        let id = self.known_place(id);
        self.display(id, blocking);
    }

    fn destroy_window(&mut self, id: WindowId) {
        let id = self.known_place(id);
        self.destroy(id);
    }

    fn put_string(&mut self, id: WindowId, attribute: TextAttribute, text: &str) {
        self.put_symbols(id, attribute, text.as_bytes());
    }

    /// C: wintty.c:tty_putmixed()
    fn put_symbols(&mut self, id: WindowId, attribute: TextAttribute, text: &[u8]) {
        match self.place(id) {
            Some(id) => self.put_text(id, attribute, text),
            None => self.raw_print(&String::from_utf8_lossy(text)),
        }
    }

    fn read_char(&mut self) -> Option<u8> {
        Some(self.next_key())
    }

    fn clear_window(&mut self, id: WindowId) {
        let id = self.known_place(id);
        self.clear(id);
    }

    fn set_cursor(&mut self, id: WindowId, x: i16, y: i16) {
        if !self.is_cut_off() {
            let id = self.known_place(id);
            self.move_cursor(id, i32::from(x), i32::from(y));
        }
    }

    fn print_glyph(
        &mut self,
        id: WindowId,
        x: i16,
        y: i16,
        glyph: &GlyphInfo,
        _background: &GlyphInfo,
        frame_color: u8,
    ) {
        self.frame_colors[y as usize][x as usize] = frame_color;
        let id = self.known_place(id);
        self.draw_glyph(
            id,
            i32::from(x),
            i32::from(y),
            glyph,
            i32::from(frame_color),
        );
    }

    /// C: wintty.c:tty_status_init()
    /// C: windows.c:genl_status_init()
    fn status_init(&mut self) {
        self.status = status::StatusDisplay::default();
        if self.status_window.is_none() {
            let id = self.create(Kind::Status);
            self.display(id, false);
        }
    }

    /// C: wintty.c:tty_start_menu()
    /// C: wintty.c:clear_menu_key_cmd_overrides()
    fn start_menu(&mut self, id: WindowId, _behavior: u64) {
        let id = self.known_place(id);
        self.clear(id);
        self.window(id).command_overrides = [false; menus::MOST_MENU_COMMANDS];
    }

    fn add_menu(
        &mut self,
        id: WindowId,
        glyph: &GlyphInfo,
        accelerator: u8,
        group: u8,
        attribute: i32,
        color: i32,
        text: &str,
        item_flags: u32,
        selectable: bool,
    ) {
        let id = self.known_place(id);
        self.add_item(
            id,
            MenuItem {
                selectable,
                count: -1,
                selected: item_flags
                    & nethack_rs::interface::window_helpers::MENU_ITEMFLAGS_SELECTED
                    != 0,
                flags: item_flags,
                selector: accelerator,
                group,
                attribute: TextAttribute(attribute),
                color,
                text: text.as_bytes().to_vec(),
                symbol: (glyph.glyph != nethack_rs::display::NO_GLYPH)
                    .then_some((glyph.tty_char, i32::from(glyph.glyph_map.color))),
                line: None,
            },
        );
    }

    fn end_menu(&mut self, id: WindowId, prompt: Option<&str>) {
        let id = self.known_place(id);
        self.lay_out_menu(id, prompt);
    }

    fn select_menu(&mut self, id: WindowId, how: i32) -> Result<Option<Vec<MenuPick>>, InputEnded> {
        let id = self.known_place(id);
        Ok(self.pick_from_menu(id, how))
    }

    /// C: wintty.c:tty_ctrl_nhwindow()
    fn ctrl_window(&mut self, _id: WindowId) {}

    fn set_prompt_style(&mut self, style: &ColorAttr) {
        self.prompt_style = style.clone();
    }

    fn bring_into_view(&mut self, x: i16, y: i16) {
        if !self.is_cut_off() {
            self.keep_in_view(i32::from(x), i32::from(y));
        }
    }

    fn enable_status_field(&mut self, field: usize, _name: &str, format: &str, enabled: bool) {
        self.status.enable(field, format, enabled);
    }

    fn status_update(
        &mut self,
        field: i32,
        value: Option<&str>,
        _changed: i32,
        percent: i32,
        color: i32,
        condition_styles: Option<&ConditionStyles>,
    ) {
        self.update_status(field, value, percent, color, condition_styles);
    }

    fn put_message_history(&mut self, text: Option<&str>, restoring: bool) {
        self.add_to_history(text.map(str::as_bytes), restoring);
    }

    fn message_menu(&mut self, let_: u8, how: i32, message: &str) -> u8 {
        self.show_message_menu(let_, how, message.as_bytes())
    }

    fn mark_synch(&mut self) {
        self.flush();
    }

    /// C: wintty.c:tty_wait_synch()
    fn wait_synch(&mut self) {
        if self.is_cut_off() {
            return;
        }
        match self.map.filter(|_| self.started && !self.raw_printed) {
            None => {
                self.wait_for_return();
                self.raw_printed = false;
            }
            Some(map) => self.display(map, false),
        }
    }

    fn get_message_history(&mut self, init: bool) -> Option<String> {
        let text = self.next_of_history(init)?;
        Some(String::from_utf8_lossy(&text).into_owned())
    }

    /// C: wintty.c:tty_init_nhwindows()
    fn init_window_port(&mut self) {
        let modes = Modes::current();
        self.settings.cbreak = true;
        self.modes = Some(modes);
        let (columns, rows) = modes::window_size();
        let terminal = std::env::var("TERM").ok();
        match Capabilities::look_up(terminal.as_deref(), self.settings.dark_gray) {
            Ok(capabilities) => self.capabilities = capabilities,
            Err(why) => {
                println!("{why}");
                std::process::exit(1);
            }
        }
        self.columns = columns.unwrap_or(self.capabilities.size.0);
        self.rows = rows.unwrap_or(self.capabilities.size.1);
        if self.columns < COLNO as i32 || self.rows < ROWNO as i32 + 3 {
            self.start_clipping();
        }
        self.start_screen();
        self.started = true;
        let base = self.create(Kind::Base);
        debug_assert_eq!(base, BASE);
        self.window(BASE).active = true;
        modes::catch_signals();
        self.clear(BASE);
        // Leave the top to the messages of the start, and room for a few lines
        // between this and the questions about the hero.
        self.move_cursor(BASE, 1, 4);
        for line in nethack_rs::program::version::copyright_lines() {
            self.put_text(BASE, TextAttribute::NONE, line.as_bytes());
        }
        self.put_text(BASE, TextAttribute::NONE, b"");
        self.display(BASE, false);
        self.move_cursor(BASE, 1, 11);
    }

    /// C: wintty.c:tty_exit_nhwindows()
    fn exit_windows(&mut self, farewell: Option<&str>) {
        if !self.started {
            return;
        }
        self.stop_screen(farewell);
        self.windows = [const { None }; MAX_WINDOWS];
        (self.map, self.message, self.status_window) = (None, None, None);
        self.started = false;
        self.has_messages = false;
        self.redraw = Redraw::None;
    }

    /// C: wintty.c:tty_get_nh_event()
    fn get_event(&mut self) {}

    /// C: wintty.c:tty_nh_poskey()
    fn poll_key(&mut self) -> Input {
        self.signal = None;
        let key = if modes::is_interrupted() {
            None
        } else {
            self.read_key()
        };
        if self.is_cut_off() {
            self.signal = Some(Signal::HangUp);
        } else if key.is_none() {
            modes::take_interrupt();
            self.signal = Some(Signal::Interrupt);
        }
        Input::Key(key.unwrap_or(ESC))
    }

    fn take_signal(&mut self) -> Option<Signal> {
        self.signal.take()
    }

    fn player_selection(&mut self) {}

    /// C: wintty.c:tty_raw_print()
    fn raw_print(&mut self, text: &str) {
        if self.is_cut_off() {
            return;
        }
        self.raw_printed = true;
        self.send(text.as_bytes());
        self.put(b'\n');
        self.flush();
    }

    /// C: wintty.c:tty_raw_print_bold()
    fn raw_print_bold(&mut self, text: &str) {
        if self.is_cut_off() {
            return;
        }
        self.raw_printed = true;
        self.send_capability(|it| Some(it.emphasis().0));
        self.send(text.as_bytes());
        self.send_capability(|it| Some(it.emphasis().1));
        self.put(b'\n');
        self.flush();
    }

    /// C: termcap.c:tty_delay_output()
    /// C: unixunix.c:msleep()
    fn delay_output(&mut self) {
        /// Tenths of milliseconds that a character takes at each speed.
        /// C: tmspc10[]
        const CHARACTER_TIMES: [i32; 15] = [
            0, 2000, 1333, 909, 743, 666, 500, 333, 166, 83, 55, 41, 20, 10, 5,
        ];
        let speed = capabilities::output_speed();
        if self.settings.naps {
            self.flush();
            std::thread::sleep(std::time::Duration::from_millis(50));
        } else if self.settings.pads {
            let text = capabilities::pause();
            self.send(&text);
        } else if speed > 0 && (speed as usize) < CHARACTER_TIMES.len() {
            let (x, y) = (self.x, self.y);
            let Some(&time) = CHARACTER_TIMES.get(speed as usize) else {
                return;
            };
            let length = self.capabilities.move_to(x, y).len() as i32;
            if length != 0 {
                // Moving the cursor where it is, often enough to take 50ms.
                let mut left = 500 + time / 2;
                while left > 0 {
                    self.jump_to(x, y);
                    left -= length * time;
                }
            }
        }
    }

    fn can_suspend(&self) -> bool {
        true
    }

    fn suspend(&mut self) {
        self.stop_screen(None);
    }

    /// C: wintty.c:tty_resume_nhwindows()
    fn resume(&mut self) {
        self.modes = Some(Modes::current());
        self.start_screen();
        self.redraw = Redraw::Screen;
    }

    /// C: wintty.c:tty_update_inventory()
    fn update_inventory(&mut self) {}

    /// C: termcap.c:tty_nhbell()
    fn ring_bell(&mut self) {
        if !self.settings.silent {
            self.put(0x07);
            self.flush();
        }
    }

    fn show_previous_message(&mut self) {
        self.show_older_messages();
    }

    /// C: wintty.c:tty_display_file()
    fn show_file(&mut self, name: &str) {
        if let Some(message) = self.message {
            self.clear(message);
        }
        let Ok(text) = nethack_rs::program::data_library::read(&self.settings.data_directory, name)
        else {
            self.go_home();
            self.raw_print("");
            self.raw_print(&format!("{name}: No such file or directory"));
            self.wait_for_return();
            self.redraw = Redraw::Screen;
            return;
        };
        let window = self.create(Kind::Text);
        if self.capabilities.clear_to_screen_end.is_some()
            && let Some(status) = self.status_window
        {
            // Below the map, if there is room.
            let top = self.window(status).top + self.settings.status_rows();
            self.window(window).top = if top + 12 > self.rows { 0 } else { top };
        }
        for line in text.split_inclusive(|&byte| byte == b'\n') {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            let line = nethack_data::support::util::expand_tabs(line);
            self.put_text(window, TextAttribute::NONE, &line);
            if self.window(window).stopped {
                break;
            }
        }
        if !text.is_empty() {
            self.display(window, false);
        }
        self.destroy(window);
    }

    fn typed_number(&self) -> i64 {
        self.number
    }

    fn begin_prompt(&mut self) {
        self.start_prompt();
    }

    fn ask_yes_no(
        &mut self,
        query: &str,
        choices: &str,
        default_answer: u8,
    ) -> Result<u8, InputEnded> {
        Ok(self.read_answer(query, choices, default_answer))
    }

    fn get_line(&mut self, query: &str) -> Result<String, InputEnded> {
        Ok(self.read_line(query, false))
    }

    /// C: getline.c:tty_get_ext_cmd()
    fn get_extended_command(&mut self) -> Result<Option<String>, InputEnded> {
        let prompt = self.settings.command_prompt.clone();
        let line = self.read_line(&prompt, true);
        let typed = nethack_rs::interface::colors::collapsed(&line);
        if typed.is_empty() || typed == "\x1b" {
            return Ok(None);
        }
        let known = self
            .commands
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(&typed));
        Ok(Some(known.map_or(typed, |(name, _)| (*name).to_owned())))
    }
}
