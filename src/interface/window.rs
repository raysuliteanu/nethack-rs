// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from windows.c and winprocs.h. The Git
// history records each change and its date.
//
// Copyright (c) D. Cohrs, 1993.
// Copyright (c) David Cohrs, 1992
// NetHack may be freely redistributed.  See license for details.

//! The initial window-port boundary and a headless implementation.
//!
//! The trait is an incremental Rust representation of C `struct window_procs`.
//! Callbacks are added as the engine needs them rather than mirroring the whole
//! interface before it is used.
//! C: windows.c
//! C: winprocs.h

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use crate::display::GlyphInfo;
use crate::flags::ColorAttr;
use crate::interface::status_line::ConditionStyles;

/// A window identifier.
/// C: winid
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowId(i32);

impl WindowId {
    /// Equivalent to C `WIN_ERR`.
    pub(crate) const ERROR: Self = Self(-1);

    /// The window that a port calls `id`.
    pub(super) fn new(id: i32) -> Self {
        Self(id)
    }

    /// Returns the integer representation used by the C interface.
    pub fn as_raw(self) -> i32 {
        self.0
    }
}

/// Window kinds corresponding to C `NHW_*` constants.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum WindowKind {
    Message = 1,
    Status = 2,
    Map = 3,
    Menu = 4,
    Text = 5,
    PermanentInventory = 6,
}

/// Text attributes: C's `ATR_*` values, a style and its flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextAttribute(pub i32);

impl TextAttribute {
    pub const NONE: Self = Self(0);
    pub(super) const BOLD: Self = Self(1);
    pub(super) const DIM: Self = Self(2);
    pub(super) const ITALIC: Self = Self(3);
    pub(super) const ULINE: Self = Self(4);
    pub(super) const BLINK: Self = Self(5);
    pub(crate) const INVERSE: Self = Self(7);
    /// Shown even after --More-- was dismissed with ESC.
    /// C: ATR_URGENT
    pub(super) const URGENT: Self = Self(16);
    /// Kept out of the port's message history.
    /// C: ATR_NOHISTORY
    pub(super) const NOHISTORY: Self = Self(32);
}

/// Window operations captured by [`HeadlessWindowPort`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WindowEvent {
    Create {
        id: WindowId,
        kind: WindowKind,
    },
    Display {
        id: WindowId,
        blocking: bool,
    },
    Destroy {
        id: WindowId,
    },
    PutString {
        id: WindowId,
        attribute: TextAttribute,
        text: String,
    },
    Clear {
        id: WindowId,
    },
    Curs {
        id: WindowId,
        x: i16,
        y: i16,
    },
    PrintGlyph {
        id: WindowId,
        x: i16,
        y: i16,
        glyph: i32,
        tty_char: u8,
    },
    StatusInit,
    StartMenu {
        id: WindowId,
        behavior: u64,
    },
    /// `add_menu()`, without the item's identifier: `glyph` is the item's
    /// glyph (C `NO_GLYPH` for none), `accelerator` and `group` its keys
    /// (0 for none), and `item_flags` C's `MENU_ITEMFLAGS_*`.
    AddMenu {
        id: WindowId,
        glyph: i32,
        accelerator: u8,
        group: u8,
        attribute: i32,
        color: i32,
        item_flags: u32,
        text: String,
    },
    EndMenu {
        id: WindowId,
        prompt: Option<String>,
    },
    /// `select_menu()` with C's `PICK_*` mode `how`.
    SelectMenu {
        id: WindowId,
        how: i32,
        /// With scripted prompts, how many items were picked (-1 if the
        /// menu was cancelled).
        picked: Option<i32>,
    },
    /// `ask_yes_no()`: the question, the answers allowed and the default,
    /// which is the answer this port gives.
    YnFunction {
        query: String,
        choices: String,
        answer: u8,
    },
    /// `getlin()`: with scripted prompts, the question and the answer.
    Getlin {
        prompt: Option<(String, String)>,
    },
    /// `get_extended_command()`, recorded by name only.
    GetExtCmd,
    /// `delay_output()` and `update_inventory()`, recorded by name only.
    DelayOutput,
    UpdateInventory,
    /// `use_number_pad()`, recorded by name only.
    NumberPad,
    /// `ring_bell()`, recorded by name only.
    Bell,
    /// `show_previous_message()`, recorded by name only.
    PreviousMessage,
    /// `show_file()`: the name of the file.
    ShowFile {
        name: String,
    },
    /// A key read by `poll_key()`.
    NhPoskey {
        value: u8,
    },
    /// `ctrl_nhwindow()`; the shim records only that it was called.
    Ctrl {
        id: WindowId,
    },
    Cliparound {
        x: i16,
        y: i16,
    },
    /// `status_update()`: the field, its text (`None` for a reset or
    /// flush), its change, percentage and color.
    StatusUpdate {
        field: i32,
        value: Option<String>,
        changed: i32,
        percent: i32,
        color: i32,
    },
    PutMsgHistory {
        text: Option<String>,
        restoring: bool,
    },
    MarkSynch,
    WaitSynch,
    MessageMenu,
    GetMsgHistory {
        init: bool,
    },
    InitNhWindows,
    ExitNhWindows,
    PlayerSelection,
    GetNhEvent,
    RawPrint {
        text: String,
        bold: bool,
    },
}

/// What the player does at a prompt for a key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    Key(u8),
    /// On the map, with mouse button 1 or 2.
    Click {
        x: i16,
        y: i16,
        button: usize,
    },
}

/// What happened to the terminal instead of a key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Signal {
    /// The player pressed `^C`.
    Interrupt,
    /// There will be no more input.
    HangUp,
}

/// What the game has to draw again after it called a port, which can't call the
/// game. Each includes those before it.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum Redraw {
    #[default]
    None,
    /// The status lines, when the game next updates them.
    /// C: disp.botlx
    StatusLater,
    /// The status lines, now.
    Status,
    /// The map as it is, because another part of it is in view.
    Map,
    /// The whole screen.
    Screen,
}

/// What a port on a terminal has to know of the options and of the game.
#[derive(Clone, Debug, Default)]
pub struct PortSettings {
    /// C: flags.standout
    pub(crate) standout: bool,
    /// Keys come at once, without return.
    /// C: iflags.cbreak
    pub(crate) cbreak: bool,
    /// C: flags.silent
    pub(crate) silent: bool,
    /// How animations are slowed down: by sleeping, or with padding.
    /// C: flags.nap, flags.null
    pub(crate) naps: bool,
    pub(crate) pads: bool,
    /// How many messages are remembered, and how `^P` shows them.
    /// C: iflags.msg_history, iflags.prevmsg_window
    pub(crate) message_history: i32,
    pub(crate) message_history_style: u8,
    /// C: iflags.wc2_statuslines
    pub(crate) status_lines: i32,
    /// C: iflags.menu_overlay
    pub(crate) menu_overlay: bool,
    /// C: iflags.menuobjsyms, iflags.use_menu_glyphs
    pub(crate) menu_object_symbols: i32,
    pub(crate) use_menu_glyphs: bool,
    /// C: iflags.menuinvertmode
    pub(crate) menu_invert_mode: i32,
    /// C: iflags.wc_color, iflags.wc_inverse, iflags.wc2_darkgray
    pub(crate) use_color: bool,
    pub(crate) use_inverse: bool,
    pub(crate) dark_gray: bool,
    /// C: iflags.hilite_pet, iflags.wc2_petattr, iflags.hilite_pile
    pub(crate) highlights_pets: bool,
    pub(crate) pet_attribute: i32,
    pub(crate) highlights_piles: bool,
    /// C: iflags.wizmgender, in wizard mode
    pub(crate) marks_females: bool,
    /// C: iflags.wc_eight_bit_input
    pub(crate) eight_bit: bool,
    /// What the symbols of the map are for.
    pub(crate) handling: crate::display::symbols::SymbolHandling,
    /// C: gc.Cmd.num_pad
    pub(crate) num_pad: bool,
    /// C: iflags.hilite_delta, iflags.wc2_hitpointbar
    pub(crate) highlights_status: bool,
    pub(crate) shows_hit_point_bar: bool,
    /// The hero has few hit points left.
    pub(crate) is_hero_dying: bool,
    /// The map's symbol for gold.
    pub(crate) gold_symbol: u8,
    /// C: program_state.in_role_selection
    pub(crate) in_role_selection: bool,
    /// Where the hero is on the map, once placed, for the cursor.
    /// C: u.ux, u.uy
    pub(crate) hero_position: Option<(i16, i16)>,
    /// The key for extended commands, as it is shown.
    pub(crate) command_prompt: String,
    pub(crate) data_directory: std::path::PathBuf,
}

impl PortSettings {
    /// C macro: wintty.c:StatusRows()
    pub(super) fn status_rows(&self) -> i32 {
        if self.status_lines <= 2 { 2 } else { 3 }
    }
}

/// The port's input ended in the middle of a prompt, so the run is over
/// (ADR 0011).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputEnded;

/// One item picked from a menu.
/// C: menu_item
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MenuPick {
    /// Which of the menu's lines it is, counting every `add_menu()`.
    pub(crate) line: usize,
    /// The count typed before picking it, or -1.
    pub(crate) count: i64,
}

/// Initial engine-facing subset of C `struct window_procs`.
pub trait WindowPort {
    /// C: name
    fn name(&self) -> &'static str;

    /// What the port can do: C's `WC_*` and `WC2_*` bits.
    /// C: wincap, wincap2
    fn capabilities(&self) -> (u64, u64);

    /// Option `option` has changed.
    /// C: win_preference_update
    fn preference_changed(&mut self, option: &str);

    /// Whether the digits of the keypad come as digits.
    /// C: win_number_pad
    fn use_number_pad(&mut self, mode: i32);

    /// Which keys `keys` stand for which commands in menus.
    /// C: gm.mapped_menu_cmds, gm.mapped_menu_op
    fn set_menu_keys(&mut self, keys: &[(u8, u8)]);

    /// Tells a port that asks its own questions what it has to know.
    fn update_settings(&mut self, _settings: &PortSettings) {}

    /// Tells the port whether the first command-line options are being
    /// read, when it must not stop for a key.
    /// C: program_state.early_options
    fn set_reading_early_options(&mut self, _reading: bool) {}

    /// Whether the terminal the port draws on has colors.
    fn has_colors(&mut self) -> bool {
        false
    }

    /// What the game has to draw again now.
    fn take_redraw(&mut self) -> Redraw {
        Redraw::None
    }

    /// What the last `poll_key()` returned for, if that was no key.
    fn take_signal(&mut self) -> Option<Signal> {
        None
    }

    /// How many rows the screen has, if the port knows.
    fn rows(&self) -> i32 {
        0
    }

    /// The window that covers the whole screen, if the port has one.
    fn base_window(&self) -> Option<WindowId> {
        None
    }

    /// Asks for the hero's name; `None` if the player keeps giving none.
    /// C: win_askname
    fn ask_name(&mut self) -> Option<String> {
        None
    }

    /// How many colors the terminal has.
    /// C: iflags.colorcount
    fn color_count(&self) -> i32 {
        0
    }

    /// Whether the player answers questions on the message line, so that the
    /// game shows them there, after `begin_prompt()`.
    fn asks_itself(&self) -> bool {
        false
    }

    /// A question follows.
    fn begin_prompt(&mut self) {}

    /// The extended commands that the player can give, and whether each
    /// completes.
    fn set_extended_commands(&mut self, _commands: Vec<(&'static str, bool)>) {}

    /// As `put_string()`, for text that can have symbols of the map, as bytes.
    /// C: win_putmixed
    fn put_symbols(&mut self, id: WindowId, attribute: TextAttribute, text: &[u8]) {
        self.put_string(id, attribute, &String::from_utf8_lossy(text));
    }

    /// C: win_create_nhwindow
    fn create_window(&mut self, kind: WindowKind) -> WindowId;

    /// C: win_display_nhwindow
    fn display_window(&mut self, id: WindowId, blocking: bool);

    /// C: win_destroy_nhwindow
    fn destroy_window(&mut self, id: WindowId);

    /// C: win_putstr
    fn put_string(&mut self, id: WindowId, attribute: TextAttribute, text: &str);

    /// Reads one raw input byte, equivalent to `win_nhgetch` when input is
    /// available. Headless callers receive `None` when their queue is empty.
    fn read_char(&mut self) -> Option<u8>;

    /// C: win_clear_nhwindow
    fn clear_window(&mut self, id: WindowId);

    /// C: win_curs
    fn set_cursor(&mut self, id: WindowId, x: i16, y: i16);

    /// Draws `glyph` at (`x`, `y`) of map window `id`, over `background`, with
    /// `frame_color` (or `NO_COLOR`) behind it.
    /// C: win_print_glyph
    fn print_glyph(
        &mut self,
        id: WindowId,
        x: i16,
        y: i16,
        glyph: &GlyphInfo,
        background: &GlyphInfo,
        frame_color: u8,
    );

    /// C: win_status_init
    fn status_init(&mut self);

    /// With C's `MENU_BEHAVE_*` bits.
    /// C: win_start_menu
    fn start_menu(&mut self, id: WindowId, behavior: u64);

    /// See [`WindowEvent::AddMenu`]. The item's identifier is the returned
    /// selection's, which this port's `select_menu` never returns, so it is
    /// not passed.
    /// C: win_add_menu
    #[allow(clippy::too_many_arguments)]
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
    );

    /// C: win_end_menu
    fn end_menu(&mut self, id: WindowId, prompt: Option<&str>);

    /// The number of items picked, or -1 when the menu is dismissed.
    /// C: win_select_menu
    fn select_menu(&mut self, id: WindowId, how: i32) -> Result<Option<Vec<MenuPick>>, InputEnded>;

    /// As `adjust_menu_promptstyle()` calls it.
    /// C: win_ctrl_nhwindow
    fn ctrl_window(&mut self, id: WindowId);

    /// Keep (`x`, `y`) in view.
    /// C: win_cliparound
    fn bring_into_view(&mut self, x: i16, y: i16);

    /// Whether status field `field` is shown, and how: `format` has `%s` for
    /// the value. Only ports that lay the status lines out care.
    /// C: win_status_enablefield
    fn enable_status_field(&mut self, field: usize, name: &str, format: &str, enabled: bool);

    /// `value` is the field's text (for the conditions, their mask in hex),
    /// `None` for a reset or flush. `condition_styles` comes with the
    /// conditions only.
    /// C: win_status_update
    fn status_update(
        &mut self,
        field: i32,
        value: Option<&str>,
        changed: i32,
        percent: i32,
        color: i32,
        condition_styles: Option<&ConditionStyles>,
    );

    /// C: win_putmsghistory
    fn put_message_history(&mut self, text: Option<&str>, restoring: bool);

    /// Shows the only choice `let_` of a menu as a message, and returns it
    /// if picked, else 0.
    /// C: win_message_menu
    fn message_menu(&mut self, let_: u8, how: i32, message: &str) -> u8;

    /// C: win_mark_synch
    fn mark_synch(&mut self);

    /// C: win_wait_synch
    fn wait_synch(&mut self);

    /// The next saved message, if any.
    /// C: win_getmsghistory
    fn get_message_history(&mut self, init: bool) -> Option<String>;

    /// C: win_init_nhwindows
    fn init_window_port(&mut self);

    /// The windows are no longer needed. The port says `farewell` after
    /// putting the screen away, or else an empty line.
    /// C: win_exit_nhwindows
    fn exit_windows(&mut self, farewell: Option<&str>);

    /// Lets the port handle pending events.
    /// C: win_get_nh_event
    fn get_event(&mut self);

    /// The next key or click, waiting for it. A port whose input ends finishes the
    /// run itself (ADR 0011).
    /// C: win_nh_poskey
    fn poll_key(&mut self) -> Input;

    /// The hero's role, race, gender and alignment are already settled by
    /// the options here.
    /// C: win_player_selection
    fn player_selection(&mut self);

    /// Text shown outside the windows.
    /// C: win_raw_print
    fn raw_print(&mut self, text: &str);

    /// Text in bold outside the windows.
    /// C: win_raw_print_bold
    fn raw_print_bold(&mut self, text: &str);

    /// Pauses so an animation shows.
    /// C macro: winprocs.h:nh_delay_output()
    /// C: win_delay_output
    fn delay_output(&mut self);

    /// The style of the prompts of menus from now on.
    /// C: win_ctrl_nhwindow, with set_menu_promptstyle
    fn set_prompt_style(&mut self, style: &ColorAttr);

    /// Whether the player can suspend the program.
    /// C: win_can_suspend
    fn can_suspend(&self) -> bool;

    /// Gives the terminal back for a while.
    /// C: win_suspend_nhwindows
    fn suspend(&mut self);

    /// Takes the terminal again.
    /// C: win_resume_nhwindows
    fn resume(&mut self);

    /// Refreshes a permanent inventory window.
    /// C: win_update_inventory
    fn update_inventory(&mut self);

    /// C: win_nhbell
    fn ring_bell(&mut self);

    /// Shows an earlier message again.
    /// C: win_doprev_message
    fn show_previous_message(&mut self);

    /// Shows the text file `name`.
    /// C: win_display_file
    fn show_file(&mut self, name: &str);

    /// The number typed as the last answer of `ask_yes_no()`, if that is '#'.
    /// C: yn_number
    fn typed_number(&self) -> i64 {
        0
    }

    /// Asks `query`, allowing the answers in `choices`, with default `default_answer`.
    /// C: win_yn_function
    fn ask_yes_no(
        &mut self,
        query: &str,
        choices: &str,
        default_answer: u8,
    ) -> Result<u8, InputEnded>;

    /// Asks `query` for a line of text. ESC answers "\x1b".
    /// C: win_getlin
    fn get_line(&mut self, query: &str) -> Result<String, InputEnded>;

    /// The name of an extended command, or `None`.
    /// C: win_get_ext_cmd
    fn get_extended_command(&mut self) -> Result<Option<String>, InputEnded>;
}

/// A window port that records output and supplies scripted input. Its
/// event log is shared, so a driver can read it while the game owns the
/// port.
#[derive(Debug, Default)]
pub struct HeadlessWindowPort {
    events: Rc<RefCell<Vec<WindowEvent>>>,
    /// Shared, so that a driver can add keys while the game owns the port.
    input: Rc<RefCell<VecDeque<u8>>>,
    next_id: i32,
    /// Prompts and menus take their answers from the input rather than from
    /// their defaults.
    pub scripted_prompts: bool,
    /// How much input has been used, which a driver can read while the
    /// game owns the port.
    consumed: Rc<Cell<usize>>,
    /// The lines of the menu being built.
    menu: Vec<MenuLine>,
    /// Keys a prompt took before the input ended. If the driver adds more and
    /// the prompt is asked again, it starts over with them.
    unanswered: Vec<u8>,
}

/// A line of the menu being built.
#[derive(Clone, Copy, Debug)]
struct MenuLine {
    selectable: bool,
    /// C: ch
    selector: u8,
    group: u8,
    selected: bool,
    count: i64,
}

impl HeadlessWindowPort {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues bytes that subsequent [`WindowPort::read_char`] calls return.
    pub fn push_input(&mut self, input: &[u8]) {
        self.input.borrow_mut().extend(input);
    }

    /// The keys still to be used; a driver can add to them.
    pub fn input_queue(&self) -> Rc<RefCell<VecDeque<u8>>> {
        self.input.clone()
    }

    /// Returns a copy of all captured events.
    #[cfg(test)]
    fn events(&self) -> Vec<WindowEvent> {
        self.events.borrow().clone()
    }

    /// Removes and returns the captured events.
    pub fn take_events(&mut self) -> Vec<WindowEvent> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    /// The shared event log, which stays readable after the port is moved
    /// into a game.
    pub fn event_log(&self) -> Rc<RefCell<Vec<WindowEvent>>> {
        Rc::clone(&self.events)
    }

    /// The shared count of input used.
    pub fn consumed(&self) -> Rc<Cell<usize>> {
        Rc::clone(&self.consumed)
    }

    /// The next key of input, if any.
    fn next_key(&mut self) -> Option<u8> {
        let key = self.input.borrow_mut().pop_front();
        if key.is_some() {
            self.consumed.set(self.consumed.get() + 1);
        }
        key
    }

    /// Asks a prompt with `ask`, which can be asked again if the input ends.
    fn prompt<T>(
        &mut self,
        ask: impl FnOnce(&mut Self) -> Result<T, InputEnded>,
    ) -> Result<T, InputEnded> {
        let keys = std::mem::take(&mut self.unanswered);
        let start = self.consumed.get() - keys.len();
        self.consumed.set(start);
        for &key in keys.iter().rev() {
            self.input.borrow_mut().push_front(key);
        }
        let queued: Vec<u8> = self.input.borrow().iter().copied().collect();
        let menu = self.menu.clone();
        let answer = ask(self);
        if answer.is_err() {
            self.unanswered = queued;
            self.menu = menu;
        }
        answer
    }

    /// A line of input up to a newline, or ESC alone.
    fn prompt_line(&mut self) -> Result<String, InputEnded> {
        let mut line = String::new();
        loop {
            match self.next_key().ok_or(InputEnded)? {
                0x1b => return Ok("\x1b".to_owned()),
                b'\n' => return Ok(line),
                c if line.len() < 255 => line.push(char::from(c)),
                _ => {}
            }
        }
    }

    /// Picks from the menu by the shim oracle's rules (`prompt_menu()`).
    fn prompt_menu(&mut self, how: i32) -> Result<Option<Vec<MenuPick>>, InputEnded> {
        use crate::interface::window_helpers::{PICK_ANY, PICK_NONE, PICK_ONE};
        if how == PICK_NONE {
            return Ok(Some(Vec::new()));
        }
        let mut letters = (b'a'..=b'z').chain(b'A'..=b'Z');
        for line in self
            .menu
            .iter_mut()
            .filter(|l| l.selectable && l.selector == 0)
        {
            line.selector = letters.next().unwrap_or(0);
        }
        let mut count = 0i64;
        let mut done = false;
        while !done {
            let c = self.next_key().ok_or(InputEnded)?;
            match c {
                0x1b => return Ok(None),
                b'\n' | b' ' => break,
                b'0'..=b'9' => {
                    count = count * 10 + i64::from(c - b'0');
                    continue;
                }
                _ => {}
            }
            let mut hit = false;
            for i in 0..self.menu.len() {
                let line = self.menu[i];
                if !line.selectable {
                    continue;
                }
                if how == PICK_ANY && (c == b',' || c == b'-') {
                    self.menu[i].selected = c == b',';
                    self.menu[i].count = -1;
                } else if c == line.selector || (c == line.group && (!hit || how == PICK_ANY)) {
                    hit = true;
                    if how == PICK_ONE {
                        self.menu.iter_mut().for_each(|l| l.selected = false);
                        self.menu[i].selected = true;
                        done = true;
                    } else {
                        self.menu[i].selected = !line.selected;
                    }
                    self.menu[i].count = if count != 0 { count } else { -1 };
                    if c == line.selector || done {
                        break;
                    }
                }
            }
            count = 0;
        }
        Ok(Some(
            self.menu
                .iter()
                .enumerate()
                .filter(|(_, l)| l.selected)
                .map(|(line, l)| MenuPick {
                    line,
                    count: l.count,
                })
                .collect(),
        ))
    }

    fn record(&self, event: WindowEvent) {
        self.events.borrow_mut().push(event);
    }
}

impl WindowPort for HeadlessWindowPort {
    fn name(&self) -> &'static str {
        "shim"
    }

    /// Like the shim oracle's. The options that depend on them are not there.
    fn capabilities(&self) -> (u64, u64) {
        use crate::options::capabilities::*;
        (
            ASCII_MAP | MOUSE_SUPPORT | COLOR | HILITE_PET | INVERSE | EIGHT_BIT_INPUT,
            SELECT_SAVED
                | HILITE_STATUS
                | HIT_POINT_BAR
                | FLUSH_STATUS
                | RESET_STATUS
                | DARK_GRAY
                | SUPPRESS_HISTORY
                | STATUS_LINES,
        )
    }

    fn preference_changed(&mut self, _option: &str) {}

    fn set_prompt_style(&mut self, _style: &ColorAttr) {}

    fn can_suspend(&self) -> bool {
        false
    }

    fn suspend(&mut self) {}

    fn resume(&mut self) {}

    fn use_number_pad(&mut self, _mode: i32) {
        self.record(WindowEvent::NumberPad);
    }

    fn set_menu_keys(&mut self, _keys: &[(u8, u8)]) {}

    fn enable_status_field(&mut self, _field: usize, _name: &str, _format: &str, _enabled: bool) {}

    fn create_window(&mut self, kind: WindowKind) -> WindowId {
        let id = WindowId(self.next_id);
        self.next_id += 1;
        self.record(WindowEvent::Create { id, kind });
        id
    }

    fn display_window(&mut self, id: WindowId, blocking: bool) {
        self.record(WindowEvent::Display { id, blocking });
    }

    fn destroy_window(&mut self, id: WindowId) {
        self.record(WindowEvent::Destroy { id });
    }

    fn put_string(&mut self, id: WindowId, attribute: TextAttribute, text: &str) {
        self.record(WindowEvent::PutString {
            id,
            attribute,
            text: text.to_owned(),
        });
    }

    fn read_char(&mut self) -> Option<u8> {
        self.next_key()
    }

    fn clear_window(&mut self, id: WindowId) {
        self.record(WindowEvent::Clear { id });
    }

    fn set_cursor(&mut self, id: WindowId, x: i16, y: i16) {
        self.record(WindowEvent::Curs { id, x, y });
    }

    fn print_glyph(
        &mut self,
        id: WindowId,
        x: i16,
        y: i16,
        glyph: &GlyphInfo,
        _background: &GlyphInfo,
        _frame_color: u8,
    ) {
        let GlyphInfo {
            glyph, tty_char, ..
        } = *glyph;
        self.record(WindowEvent::PrintGlyph {
            id,
            x,
            y,
            glyph,
            tty_char,
        });
    }

    fn status_init(&mut self) {
        self.record(WindowEvent::StatusInit);
    }

    fn start_menu(&mut self, id: WindowId, behavior: u64) {
        self.menu.clear();
        self.record(WindowEvent::StartMenu { id, behavior });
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
        self.menu.push(MenuLine {
            selectable,
            selector: accelerator,
            group,
            selected: item_flags & 1 != 0,
            count: -1,
        });
        self.record(WindowEvent::AddMenu {
            id,
            glyph: glyph.glyph,
            accelerator,
            group,
            attribute,
            color,
            item_flags,
            text: text.to_owned(),
        });
    }

    fn end_menu(&mut self, id: WindowId, prompt: Option<&str>) {
        self.record(WindowEvent::EndMenu {
            id,
            prompt: prompt.map(str::to_owned),
        });
    }

    /// Like the shim oracle's, every menu is dismissed without a pick
    /// unless prompts are scripted.
    fn select_menu(&mut self, id: WindowId, how: i32) -> Result<Option<Vec<MenuPick>>, InputEnded> {
        let picks = if self.scripted_prompts {
            self.prompt(|port| port.prompt_menu(how))?
        } else {
            None
        };
        let picked = picks.as_ref().map_or(-1, |p| p.len() as i32);
        self.record(WindowEvent::SelectMenu {
            id,
            how,
            picked: self.scripted_prompts.then_some(picked),
        });
        Ok(picks)
    }

    fn ctrl_window(&mut self, id: WindowId) {
        self.record(WindowEvent::Ctrl { id });
    }

    fn bring_into_view(&mut self, x: i16, y: i16) {
        self.record(WindowEvent::Cliparound { x, y });
    }

    fn status_update(
        &mut self,
        field: i32,
        value: Option<&str>,
        changed: i32,
        percent: i32,
        color: i32,
        _condition_styles: Option<&ConditionStyles>,
    ) {
        self.record(WindowEvent::StatusUpdate {
            field,
            value: value.map(str::to_owned),
            changed,
            percent,
            color,
        });
    }

    fn put_message_history(&mut self, text: Option<&str>, restoring: bool) {
        self.record(WindowEvent::PutMsgHistory {
            text: text.map(str::to_owned),
            restoring,
        });
    }

    /// Like the shim oracle's, always picks.
    fn message_menu(&mut self, let_: u8, _how: i32, _message: &str) -> u8 {
        self.record(WindowEvent::MessageMenu);
        let_
    }

    fn mark_synch(&mut self) {
        self.record(WindowEvent::MarkSynch);
    }

    fn wait_synch(&mut self) {
        self.record(WindowEvent::WaitSynch);
    }

    /// The shim keeps no history, as this port does not.
    fn get_message_history(&mut self, init: bool) -> Option<String> {
        self.record(WindowEvent::GetMsgHistory { init });
        None
    }

    fn init_window_port(&mut self) {
        self.record(WindowEvent::InitNhWindows);
    }

    fn exit_windows(&mut self, _farewell: Option<&str>) {
        self.record(WindowEvent::ExitNhWindows);
    }

    fn player_selection(&mut self) {
        self.record(WindowEvent::PlayerSelection);
    }

    fn get_event(&mut self) {
        self.record(WindowEvent::GetNhEvent);
    }

    /// The next queued key; running out is a bug in the caller's script
    /// (ADR 0011).
    fn poll_key(&mut self) -> Input {
        let value = self
            .next_key()
            .expect("the headless window port ran out of input");
        self.record(WindowEvent::NhPoskey { value });
        Input::Key(value)
    }

    fn raw_print(&mut self, text: &str) {
        self.record(WindowEvent::RawPrint {
            text: text.to_owned(),
            bold: false,
        });
    }

    fn raw_print_bold(&mut self, text: &str) {
        self.record(WindowEvent::RawPrint {
            text: text.to_owned(),
            bold: true,
        });
    }

    fn delay_output(&mut self) {
        self.record(WindowEvent::DelayOutput);
    }

    fn update_inventory(&mut self) {
        self.record(WindowEvent::UpdateInventory);
    }

    fn ring_bell(&mut self) {
        self.record(WindowEvent::Bell);
    }

    fn show_previous_message(&mut self) {
        self.record(WindowEvent::PreviousMessage);
    }

    fn show_file(&mut self, name: &str) {
        self.record(WindowEvent::ShowFile {
            name: name.to_owned(),
        });
    }

    /// Like the shim oracle's, answers with the default unless prompts are
    /// scripted (its `prompt_yn()`).
    fn ask_yes_no(
        &mut self,
        query: &str,
        choices: &str,
        default_answer: u8,
    ) -> Result<u8, InputEnded> {
        let answer = if !self.scripted_prompts {
            default_answer
        } else if choices.is_empty() {
            self.next_key().ok_or(InputEnded)?
        } else {
            let allowed = choices.as_bytes();
            self.prompt(|port| {
                loop {
                    match port.next_key().ok_or(InputEnded)? {
                        0x1b if allowed.contains(&b'q') => break Ok(b'q'),
                        0x1b if allowed.contains(&b'n') => break Ok(b'n'),
                        0x1b | b' ' | b'\r' | b'\n' => break Ok(default_answer),
                        c if allowed.contains(&c) => break Ok(c),
                        _ => {}
                    }
                }
            })?
        };
        self.record(WindowEvent::YnFunction {
            query: query.to_owned(),
            choices: choices.to_owned(),
            answer,
        });
        Ok(answer)
    }

    /// Like the shim oracle's, answers with an empty line unless prompts
    /// are scripted.
    fn get_line(&mut self, query: &str) -> Result<String, InputEnded> {
        if !self.scripted_prompts {
            self.record(WindowEvent::Getlin { prompt: None });
            return Ok(String::new());
        }
        let line = self.prompt(Self::prompt_line)?;
        self.record(WindowEvent::Getlin {
            prompt: Some((query.to_owned(), line.clone())),
        });
        Ok(line)
    }

    /// Like the shim oracle's, names no command unless prompts are
    /// scripted.
    fn get_extended_command(&mut self) -> Result<Option<String>, InputEnded> {
        let name = if self.scripted_prompts {
            Some(self.prompt(Self::prompt_line)?)
        } else {
            None
        };
        self.record(WindowEvent::GetExtCmd);
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_asked_again_keeps_the_keys_it_took() {
        let mut port = HeadlessWindowPort::new();
        port.scripted_prompts = true;
        port.push_input(b"ab");
        assert!(port.get_line("Name?").is_err());
        assert_eq!(port.consumed().get(), 2);
        port.push_input(b"c\n");
        assert_eq!(port.get_line("Name?").ok().as_deref(), Some("abc"));
        assert_eq!(port.consumed().get(), 4);
    }

    #[test]
    fn headless_port_captures_lifecycle_and_replays_input() {
        let mut port = HeadlessWindowPort::new();
        let map = port.create_window(WindowKind::Map);
        port.put_string(map, TextAttribute::NONE, "Welcome to NetHack");
        port.display_window(map, false);
        port.destroy_window(map);

        port.push_input(b"h.");
        assert_eq!(port.read_char(), Some(b'h'));
        assert_eq!(port.read_char(), Some(b'.'));
        assert_eq!(port.read_char(), None);

        assert_eq!(
            port.events(),
            [
                WindowEvent::Create {
                    id: map,
                    kind: WindowKind::Map,
                },
                WindowEvent::PutString {
                    id: map,
                    attribute: TextAttribute::NONE,
                    text: "Welcome to NetHack".to_owned(),
                },
                WindowEvent::Display {
                    id: map,
                    blocking: false,
                },
                WindowEvent::Destroy { id: map },
            ]
        );
        assert_eq!(map.as_raw(), 0);
        assert_eq!(WindowId::ERROR.as_raw(), -1);
    }

    #[test]
    fn take_events_drains_the_capture() {
        let mut port = HeadlessWindowPort::new();
        port.create_window(WindowKind::Message);
        assert_eq!(port.take_events().len(), 1);
        assert!(port.events().is_empty());
    }
}
