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

/// Text attributes corresponding to C `ATR_*` constants.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum TextAttribute {
    None = 0,
    Bold = 1,
    Dim = 2,
    Italic = 3,
    Underline = 4,
    Blink = 5,
    Inverse = 7,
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
    },
    EndMenu {
        id: WindowId,
    },
    /// `ctrl_nhwindow()`; the shim records only that it was called.
    Ctrl {
        id: WindowId,
    },
    Cliparound {
        x: i16,
        y: i16,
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

    /// Equivalent to `win_start_menu` and `win_end_menu` (with no prompt).
    fn start_menu(&mut self, id: WindowId);
    fn end_menu(&mut self, id: WindowId);

    /// Equivalent to `win_ctrl_nhwindow`, as `adjust_menu_promptstyle()`
    /// calls it.
    fn ctrl_window(&mut self, id: WindowId);

    /// Equivalent to `win_cliparound`: keep (`x`, `y`) in view.
    fn cliparound(&mut self, x: i16, y: i16);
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

    fn start_menu(&mut self, id: WindowId) {
        self.record(WindowEvent::StartMenu { id });
    }

    fn end_menu(&mut self, id: WindowId) {
        self.record(WindowEvent::EndMenu { id });
    }

    fn ctrl_window(&mut self, id: WindowId) {
        self.record(WindowEvent::Ctrl { id });
    }

    fn cliparound(&mut self, x: i16, y: i16) {
        self.record(WindowEvent::Cliparound { x, y });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_port_captures_lifecycle_and_replays_input() {
        let mut port = HeadlessWindowPort::new();
        let map = port.create_window(WindowKind::Map);
        port.put_string(map, TextAttribute::None, "Welcome to NetHack");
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
                    attribute: TextAttribute::None,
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
