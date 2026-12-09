//! The initial window-port boundary and a headless implementation.
//!
//! The trait is an incremental Rust representation of C `struct window_procs`.
//! Callbacks are added as the engine needs them rather than mirroring the whole
//! interface before it is used.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// A window identifier; the original C type is `winid`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowId(i32);

impl WindowId {
    /// Equivalent to C `WIN_ERR`.
    pub const ERROR: Self = Self(-1);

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
    pub const BOLD: Self = Self(1);
    pub const DIM: Self = Self(2);
    pub const ITALIC: Self = Self(3);
    pub const ULINE: Self = Self(4);
    pub const BLINK: Self = Self(5);
    pub const INVERSE: Self = Self(7);
    /// C `ATR_URGENT`: shown even after --More-- was dismissed with ESC.
    pub const URGENT: Self = Self(16);
    /// C `ATR_NOHISTORY`: kept out of the port's message history.
    pub const NOHISTORY: Self = Self(32);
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
        ttychar: u8,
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
    },
    /// `yn_function()`: the question, the answers allowed and the default,
    /// which is the answer this port gives.
    YnFunction {
        query: String,
        choices: String,
        answer: u8,
    },
    /// `getlin()`, recorded by name only; the answer is empty.
    Getlin,
    /// `delay_output()` and `update_inventory()`, recorded by name only.
    DelayOutput,
    UpdateInventory,
    /// A key read by `nh_poskey()`.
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
        text: String,
        restoring: bool,
    },
    MarkSynch,
    GetMsgHistory {
        init: bool,
    },
    InitNhWindows,
    PlayerSelection,
    GetNhEvent,
    RawPrint {
        text: String,
    },
}

/// Initial engine-facing subset of C `struct window_procs`.
pub trait WindowPort {
    /// Equivalent to `win_create_nhwindow`.
    fn create_window(&mut self, kind: WindowKind) -> WindowId;

    /// Equivalent to `win_display_nhwindow`.
    fn display_window(&mut self, id: WindowId, blocking: bool);

    /// Equivalent to `win_destroy_nhwindow`.
    fn destroy_window(&mut self, id: WindowId);

    /// Equivalent to `win_putstr`.
    fn put_string(&mut self, id: WindowId, attribute: TextAttribute, text: &str);

    /// Reads one raw input byte, equivalent to `win_nhgetch` when input is
    /// available. Headless callers receive `None` when their queue is empty.
    fn read_char(&mut self) -> Option<u8>;

    /// Equivalent to `win_clear_nhwindow`.
    fn clear_window(&mut self, id: WindowId);

    /// Equivalent to `win_curs`.
    fn curs(&mut self, id: WindowId, x: i16, y: i16);

    /// Equivalent to `win_print_glyph`: draws `glyph`, shown as `ttychar`
    /// on a terminal, at (`x`, `y`) of map window `id`.
    fn print_glyph(&mut self, id: WindowId, x: i16, y: i16, glyph: i32, ttychar: u8);

    /// Equivalent to `win_status_init`.
    fn status_init(&mut self);

    /// Equivalent to `win_start_menu`, with C's `MENU_BEHAVE_*` bits.
    fn start_menu(&mut self, id: WindowId, behavior: u64);

    /// Equivalent to `win_add_menu`; see [`WindowEvent::AddMenu`]. The
    /// item's identifier is the returned selection's, which this port's
    /// `select_menu` never returns, so it is not passed.
    #[allow(clippy::too_many_arguments)]
    fn add_menu(
        &mut self,
        id: WindowId,
        glyph: i32,
        accelerator: u8,
        group: u8,
        attribute: i32,
        color: i32,
        text: &str,
        item_flags: u32,
    );

    /// Equivalent to `win_end_menu`.
    fn end_menu(&mut self, id: WindowId, prompt: Option<&str>);

    /// Equivalent to `win_select_menu`: the number of items picked, or -1
    /// when the menu is dismissed. The picks themselves are Phase 7.3.
    fn select_menu(&mut self, id: WindowId, how: i32) -> i32;

    /// Equivalent to `win_ctrl_nhwindow`, as `adjust_menu_promptstyle()`
    /// calls it.
    fn ctrl_window(&mut self, id: WindowId);

    /// Equivalent to `win_cliparound`: keep (`x`, `y`) in view.
    fn cliparound(&mut self, x: i16, y: i16);

    /// Equivalent to `win_status_update`. `value` is the field's text (for
    /// the conditions, their mask in hex), `None` for a reset or flush.
    fn status_update(
        &mut self,
        field: i32,
        value: Option<&str>,
        changed: i32,
        percent: i32,
        color: i32,
    );

    /// Equivalent to `win_putmsghistory`.
    fn putmsghistory(&mut self, text: &str, restoring: bool);

    /// Equivalent to `win_mark_synch`.
    fn mark_synch(&mut self);

    /// Equivalent to `win_getmsghistory`: the next saved message, if any.
    fn getmsghistory(&mut self, init: bool) -> Option<String>;

    /// Equivalent to `win_init_nhwindows`.
    fn init_nhwindows(&mut self);

    /// Equivalent to `win_get_nh_event`: lets the port handle pending
    /// events.
    fn get_nh_event(&mut self);

    /// Equivalent to `win_nh_poskey`: the next key, waiting for it. A port
    /// whose input ends finishes the run itself (ADR 0011).
    fn nh_poskey(&mut self) -> u8;

    /// Equivalent to `win_player_selection`: the hero's role, race, gender
    /// and alignment are already settled by the options here.
    fn player_selection(&mut self);

    /// Equivalent to `win_raw_print`: text shown outside the windows.
    fn raw_print(&mut self, text: &str);

    /// Equivalent to `win_delay_output` (C `nh_delay_output()`): pauses
    /// so an animation shows.
    fn delay_output(&mut self);

    /// Equivalent to `win_update_inventory`: refreshes a permanent
    /// inventory window.
    fn update_inventory(&mut self);

    /// Equivalent to `win_yn_function`: asks `query`, allowing the answers
    /// in `choices`, with default `def`.
    fn yn_function(&mut self, query: &str, choices: &str, def: u8) -> u8;

    /// Equivalent to `win_getlin`: asks `query` for a line of text.
    fn getlin(&mut self, query: &str) -> String;
}

/// A window port that records output and supplies scripted input. Its
/// event log is shared, so a driver can read it while the game owns the
/// port.
#[derive(Debug, Default)]
pub struct HeadlessWindowPort {
    events: Rc<RefCell<Vec<WindowEvent>>>,
    input: VecDeque<u8>,
    next_id: i32,
}

impl HeadlessWindowPort {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues bytes that subsequent [`WindowPort::read_char`] calls return.
    pub fn push_input(&mut self, input: &[u8]) {
        self.input.extend(input);
    }

    /// Returns a copy of all captured events.
    pub fn events(&self) -> Vec<WindowEvent> {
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

    fn record(&self, event: WindowEvent) {
        self.events.borrow_mut().push(event);
    }
}

impl WindowPort for HeadlessWindowPort {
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
        self.input.pop_front()
    }

    fn clear_window(&mut self, id: WindowId) {
        self.record(WindowEvent::Clear { id });
    }

    fn curs(&mut self, id: WindowId, x: i16, y: i16) {
        self.record(WindowEvent::Curs { id, x, y });
    }

    fn print_glyph(&mut self, id: WindowId, x: i16, y: i16, glyph: i32, ttychar: u8) {
        self.record(WindowEvent::PrintGlyph {
            id,
            x,
            y,
            glyph,
            ttychar,
        });
    }

    fn status_init(&mut self) {
        self.record(WindowEvent::StatusInit);
    }

    fn start_menu(&mut self, id: WindowId, behavior: u64) {
        self.record(WindowEvent::StartMenu { id, behavior });
    }

    fn add_menu(
        &mut self,
        id: WindowId,
        glyph: i32,
        accelerator: u8,
        group: u8,
        attribute: i32,
        color: i32,
        text: &str,
        item_flags: u32,
    ) {
        self.record(WindowEvent::AddMenu {
            id,
            glyph,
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

    /// Like the shim oracle's, every menu is dismissed without a pick.
    fn select_menu(&mut self, id: WindowId, how: i32) -> i32 {
        self.record(WindowEvent::SelectMenu { id, how });
        -1
    }

    fn ctrl_window(&mut self, id: WindowId) {
        self.record(WindowEvent::Ctrl { id });
    }

    fn cliparound(&mut self, x: i16, y: i16) {
        self.record(WindowEvent::Cliparound { x, y });
    }

    fn status_update(
        &mut self,
        field: i32,
        value: Option<&str>,
        changed: i32,
        percent: i32,
        color: i32,
    ) {
        self.record(WindowEvent::StatusUpdate {
            field,
            value: value.map(str::to_owned),
            changed,
            percent,
            color,
        });
    }

    fn putmsghistory(&mut self, text: &str, restoring: bool) {
        self.record(WindowEvent::PutMsgHistory {
            text: text.to_owned(),
            restoring,
        });
    }

    fn mark_synch(&mut self) {
        self.record(WindowEvent::MarkSynch);
    }

    /// The shim keeps no history, as this port does not.
    fn getmsghistory(&mut self, init: bool) -> Option<String> {
        self.record(WindowEvent::GetMsgHistory { init });
        None
    }

    fn init_nhwindows(&mut self) {
        self.record(WindowEvent::InitNhWindows);
    }

    fn player_selection(&mut self) {
        self.record(WindowEvent::PlayerSelection);
    }

    fn get_nh_event(&mut self) {
        self.record(WindowEvent::GetNhEvent);
    }

    /// The next queued key; running out is a bug in the caller's script
    /// (ADR 0011).
    fn nh_poskey(&mut self) -> u8 {
        let value = self
            .input
            .pop_front()
            .expect("the headless window port ran out of input");
        self.record(WindowEvent::NhPoskey { value });
        value
    }

    fn raw_print(&mut self, text: &str) {
        self.record(WindowEvent::RawPrint {
            text: text.to_owned(),
        });
    }

    fn delay_output(&mut self) {
        self.record(WindowEvent::DelayOutput);
    }

    fn update_inventory(&mut self) {
        self.record(WindowEvent::UpdateInventory);
    }

    /// Like the shim oracle's, answers with the default.
    fn yn_function(&mut self, query: &str, choices: &str, def: u8) -> u8 {
        self.record(WindowEvent::YnFunction {
            query: query.to_owned(),
            choices: choices.to_owned(),
            answer: def,
        });
        def
    }

    /// Like the shim oracle's, answers with an empty line.
    fn getlin(&mut self, _query: &str) -> String {
        self.record(WindowEvent::Getlin);
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
