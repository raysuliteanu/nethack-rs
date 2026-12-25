// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from termcap.c, tcap.h and unixtty.c. The
// Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1989.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2015.
// Copyright (c) Michael Allison, 2006.
// NetHack may be freely redistributed.  See license for details.

//! What the terminal understands, from the terminfo database. This is the only
//! module that calls the curses library (ADR 0010).
//! C: termcap.c
//! C: tcap.h

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int, c_long};

use nethack_rs::interface::colors::{COLOR_COUNT, HL_BLINK, HL_BOLD, HL_DIM, HL_ULINE};
use nethack_rs::interface::window::TextAttribute;
use nethack_rs::interface::window_helpers::NO_COLOR;

/// C: CLR_BLUE, CLR_GRAY
const BLUE: i32 = 4;
const GRAY: i32 = 7;

unsafe extern "C" {
    static mut PC: c_char;
    static mut ospeed: std::ffi::c_short;
    fn tgetent(buffer: *mut c_char, name: *const c_char) -> c_int;
    fn tgetflag(id: *const c_char) -> c_int;
    fn tgetnum(id: *const c_char) -> c_int;
    fn tgetstr(id: *const c_char, area: *mut *mut c_char) -> *mut c_char;
    fn tgoto(capability: *const c_char, column: c_int, row: c_int) -> *mut c_char;
    fn tparm(capability: *const c_char, ...) -> *mut c_char;
    fn tputs(text: *const c_char, lines: c_int, put: extern "C" fn(c_int) -> c_int) -> c_int;
    #[link_name = "has_colors"]
    fn terminal_has_colors() -> bool;
}

/// Tells the terminal library how fast the terminal is, which padding depends
/// on, as a number of the old table of speeds.
/// C: unixtty.c:speednum()
pub(super) fn set_output_speed(speed: libc::speed_t) {
    let speeds = [
        libc::B0,
        libc::B50,
        libc::B75,
        libc::B110,
        libc::B134,
        libc::B150,
        libc::B200,
        libc::B300,
        libc::B600,
        libc::B1200,
        libc::B1800,
        libc::B2400,
        libc::B4800,
        libc::B9600,
        libc::B19200,
        libc::B38400,
    ];
    let number = speeds.iter().position(|&known| known == speed).unwrap_or(0);
    // SAFETY: the library reads this only when it pads, on this thread.
    unsafe { ospeed = number as std::ffi::c_short };
}

/// What [`set_output_speed`] set.
pub(super) fn output_speed() -> i32 {
    // SAFETY: as in `set_output_speed()`.
    i32::from(unsafe { ospeed })
}

/// Whether the terminal that `tgetent()` looked up shows colors.
pub(crate) fn has_colors() -> bool {
    // SAFETY: only reads what the terminal database said.
    unsafe { terminal_has_colors() }
}

thread_local! {
    /// What `tputs()` sends.
    static PADDED: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// C: termcap.c:xputc()
extern "C" fn collect(byte: c_int) -> c_int {
    PADDED.with_borrow_mut(|padded| padded.push(byte as u8));
    byte
}

/// `text` with its padding worked out for this terminal.
/// C: termcap.c:xputs()
fn with_padding(text: &CStr) -> Vec<u8> {
    PADDED.with_borrow_mut(Vec::clear);
    // SAFETY: the text ends with a NUL, and `collect()` takes any byte.
    unsafe { tputs(text.as_ptr(), 1, collect) };
    PADDED.take()
}

fn name(id: &str) -> CString {
    CString::new(id).expect("capabilities have no NUL in their names")
}

/// The string that the terminal has for `id`.
fn string(id: &str) -> Option<CString> {
    // SAFETY: without an area, the library returns memory of its own, which
    // stays until it is called for another terminal.
    unsafe {
        let text = tgetstr(name(id).as_ptr(), std::ptr::null_mut());
        (!text.is_null()).then(|| CStr::from_ptr(text).to_owned())
    }
}

fn number(id: &str) -> i32 {
    // SAFETY: the name is a string.
    unsafe { tgetnum(name(id).as_ptr()) }
}

fn flag(id: &str) -> bool {
    // SAFETY: the name is a string.
    unsafe { tgetflag(name(id).as_ptr()) > 0 }
}

/// `capability` for one parameter.
fn filled_in(capability: &CStr, value: i32) -> Vec<u8> {
    // SAFETY: the capability takes one number; the library's result stays until
    // its next call. It ignores parameters that the capability lacks.
    unsafe {
        let none: c_long = 0;
        let text = tparm(
            capability.as_ptr(),
            c_long::from(value),
            none,
            none,
            none,
            none,
            none,
            none,
            none,
            none,
        );
        if text.is_null() {
            return Vec::new();
        }
        CStr::from_ptr(text).to_bytes().to_vec()
    }
}

/// The text after a delay in front of it.
fn without_delay(text: &CStr) -> CString {
    let bytes = text.to_bytes();
    let start = bytes.iter().position(|byte| !byte.is_ascii_digit());
    CString::new(&bytes[start.unwrap_or(bytes.len())..]).expect("it had no NUL")
}

/// The terminal's control sequences. Those that it lacks are `None`.
#[derive(Debug, Default)]
pub(super) struct Capabilities {
    /// C: HO, CL, CE, CD, UP, XD, BC, ND, CM
    pub(crate) home: Option<CString>,
    pub(crate) clear_screen: CString,
    pub(crate) clear_to_line_end: Option<CString>,
    pub(crate) clear_to_screen_end: Option<CString>,
    pub(crate) up: Option<CString>,
    pub(crate) down: Option<CString>,
    pub(crate) left: CString,
    pub(crate) right: Option<CString>,
    move_to: Option<CString>,
    /// C: SO, SE
    pub(crate) standout: (CString, CString),
    /// What starts and ends the use of the whole screen.
    /// C: TI, VS, VE, TE
    start_screen: [Option<CString>; 2],
    end_screen: Option<CString>,
    /// Keypads send escape sequences, or digits.
    /// C: KS, KE
    keypad_sequences: Option<CString>,
    keypad_digits: Option<CString>,
    /// C: US, UE, ZH, ZR, MR, MB, MD, MH, ME
    underline: (Option<CString>, Option<CString>),
    italic: (Option<CString>, Option<CString>),
    inverse: Option<CString>,
    blink: Option<CString>,
    bold: Option<CString>,
    dim: Option<CString>,
    end_attributes: CString,
    /// C: nh_VI, nh_VE
    cursor_hidden: Option<CString>,
    cursor_shown: Option<CString>,
    /// Emphasis and the end of everything, without delays.
    /// C: HI, HE
    emphasis: CString,
    pub(crate) normal: CString,
    /// What switches to line-drawing characters and back.
    /// C: AS, AE
    graphics: (Option<CString>, Option<CString>),
    /// `normal` also leaves the line-drawing characters.
    /// C: HE_resets_AS
    pub(crate) normal_ends_graphics: bool,
    /// The start of each color.
    /// C: hilites[]
    colors: Vec<CString>,
    /// C: iflags.colorcount
    pub(crate) color_count: i32,
    /// An underscore leaves what it is written over.
    /// C: ul_hack
    pub(crate) underscore_overstrikes: bool,
    /// The size that the database has, for lack of a better one.
    pub(crate) size: (i32, i32),
}

impl Capabilities {
    /// Looks up terminal `name`, the value of `$TERM`.
    /// C: termcap.c:term_startup()
    pub(super) fn look_up(name: Option<&str>, dark_gray: bool) -> Result<Self, String> {
        let name = name.ok_or("Can't get TERM.")?;
        let unknown = format!("Unknown terminal type: {name}.");
        let terminal = CString::new(name).map_err(|_| unknown.clone())?;
        // SAFETY: the library ignores the buffer, and takes a null one.
        if unsafe { tgetent(std::ptr::null_mut(), terminal.as_ptr()) } < 1 {
            return Err(unknown);
        }
        if let Some(padding) = string("pc").and_then(|text| text.to_bytes().first().copied()) {
            // SAFETY: the library reads this only in `tputs()`, on this thread.
            unsafe { PC = padding as c_char };
        }
        let Some(left) = string("le") else {
            return Err("Terminal must backspace.".to_owned());
        };
        if flag("os") {
            return Err("NetHack can't have OS.".to_owned());
        }
        let (home, up, move_to) = (string("ho"), string("up"), string("cm"));
        if move_to.is_none() && up.is_none() && home.is_none() {
            return Err("NetHack needs CM or UP or HO.".to_owned());
        }
        let mut standout = (string("so"), string("se"));
        let mut underline = (string("us"), string("ue"));
        if standout.0.is_none() || standout.1.is_none() || number("sg") > 0 {
            standout = (Some(CString::default()), Some(CString::default()));
            underline = standout.clone();
        }
        let standout = (
            standout.0.unwrap_or_default(),
            standout.1.unwrap_or_default(),
        );
        let end_attributes = string("me").unwrap_or_else(|| standout.1.clone());
        let mut cursor = (string("vi"), string("ve"));
        if cursor.0.is_none() || cursor.1.is_none() {
            cursor = (None, None);
        }
        let mut it = Self {
            home,
            clear_to_line_end: string("ce"),
            clear_to_screen_end: string("cd"),
            up,
            down: string("xd"),
            left,
            right: string("nd"),
            move_to,
            start_screen: [string("ti"), string("eA")],
            end_screen: string("te"),
            keypad_sequences: string("ks"),
            keypad_digits: string("ke"),
            underline,
            italic: (string("ZH"), string("ZR")),
            inverse: string("mr"),
            blink: string("mb"),
            bold: string("md"),
            dim: string("mh"),
            cursor_hidden: cursor.0,
            cursor_shown: cursor.1,
            emphasis: without_delay(&standout.0),
            normal: without_delay(&end_attributes),
            graphics: (string("as"), string("ae")),
            underscore_overstrikes: flag("ul"),
            size: (number("co"), number("li")),
            standout,
            end_attributes,
            ..Self::default()
        };
        it.set_up_colors(dark_gray);
        it.clear_screen = string("cl").ok_or("NetHack needs CL.")?;
        Ok(it)
    }

    /// Works out how to start each color.
    /// C: termcap.c:init_hilite()
    /// C: termcap.c:indexed_color_count()
    fn set_up_colors(&mut self, dark_gray: bool) {
        /// The terminal's number for each of the game's colors that are neither
        /// black, gray nor white; the bright one is 8 more.
        const COLORS: [i32; 6] = [1, 2, 3, 4, 5, 6];
        const BRIGHT: i32 = 8;
        const WHITE: i32 = 7;
        self.color_count = number("Co");
        // A terminal of 24-bit colors can have fewer that go by number, which
        // ncurses gives as "CO".
        let count = Some(number("CO"))
            .filter(|&count| count > 0)
            .unwrap_or(self.color_count);
        self.colors = vec![self.emphasis.clone(); COLOR_COUNT as usize];
        self.colors[GRAY as usize] = CString::default();
        self.colors[NO_COLOR as usize] = CString::default();
        let start = string("AF").or_else(|| string("Sf"));
        let bold = self.bold.clone().unwrap_or_default();
        let Some(start) = start.filter(|_| count >= 8 && !bold.is_empty()) else {
            return;
        };
        let many = count >= 16;
        let color = |number: i32, bright: bool| {
            let mut text = Vec::new();
            if many {
                text = filled_in(&start, if bright { number | BRIGHT } else { number });
            } else {
                if bright {
                    text.extend(bold.to_bytes());
                }
                text.extend(filled_in(&start, number));
            }
            CString::new(text).unwrap_or_default()
        };
        for number in COLORS {
            self.colors[number as usize] = color(number, false);
            self.colors[(number | BRIGHT) as usize] = color(number, true);
        }
        self.colors[(WHITE | BRIGHT) as usize] = color(WHITE, true);
        self.colors[0] = if dark_gray {
            color(0, true)
        } else {
            // Black on black would be invisible.
            self.colors[BLUE as usize].clone()
        };
    }

    /// Whether the cursor can be put anywhere at once.
    pub(super) fn moves_anywhere(&self) -> bool {
        self.move_to.is_some()
    }

    /// What puts the cursor at (`x`, `y`), from 0.
    /// C: termcap.c:cmov()
    pub(super) fn move_to(&self, x: i32, y: i32) -> Vec<u8> {
        let Some(move_to) = &self.move_to else {
            return Vec::new();
        };
        // SAFETY: the library's result stays until its next call.
        let text = unsafe {
            let text = tgoto(move_to.as_ptr(), x, y);
            if text.is_null() {
                return Vec::new();
            }
            CStr::from_ptr(text).to_owned()
        };
        sequence(&text)
    }

    /// What begins to use the whole screen.
    /// C: termcap.c:term_start_screen()
    pub(super) fn start_screen(&self) -> Vec<u8> {
        let parts = self.start_screen.iter().flatten();
        parts.flat_map(|text| sequence(text)).collect()
    }

    /// C: termcap.c:term_end_screen()
    pub(super) fn end_screen(&self) -> Vec<u8> {
        self.end_screen.as_deref().map(sequence).unwrap_or_default()
    }

    /// What makes the keypad send digits, or escape sequences.
    /// C: termcap.c:tty_number_pad()
    pub(super) fn keypad(&self, digits: bool) -> Vec<u8> {
        let text = if digits {
            &self.keypad_digits
        } else {
            &self.keypad_sequences
        };
        text.as_deref().map(sequence).unwrap_or_default()
    }

    /// Sets up the line-drawing characters of DEC terminals: what to send for
    /// that.
    /// C: termcap.c:tty_decgraphics_termcap_fixup()
    pub(super) fn load_line_drawing(&mut self) -> Vec<u8> {
        let text = |text: &str| CString::new(text).ok();
        // Some terminals' entries lack these.
        let graphics = &mut self.graphics;
        graphics.0 = graphics.0.take().or_else(|| text("\x0e"));
        graphics.1 = graphics.1.take().or_else(|| text("\x0f"));
        self.keypad_sequences = self.keypad_sequences.take().or_else(|| text("\x1b="));
        self.keypad_digits = self.keypad_digits.take().or_else(|| text("\x1b>"));
        let end = self.graphics.1.clone().unwrap_or_default();
        let core = after_delay(end.to_bytes());
        let has = |text: &CStr| {
            let text = text.to_bytes();
            core.is_empty() || text.windows(core.len()).any(|part| part == core)
        };
        self.normal_ends_graphics |= has(&self.normal) || has(&self.end_attributes);
        // Load the characters as the second set, and go to the first.
        let mut output = b"\x1b)0".to_vec();
        output.extend(sequence(&end));
        output.extend(sequence(&end));
        output
    }

    /// What switches to line-drawing characters, or back.
    /// C: termcap.c:graph_on()
    /// C: termcap.c:graph_off()
    pub(super) fn graphics(&self, on: bool) -> Vec<u8> {
        let text = if on {
            &self.graphics.0
        } else {
            &self.graphics.1
        };
        text.as_deref().map(sequence).unwrap_or_default()
    }

    /// What starts attribute `attribute`, or the closest that the terminal has.
    /// C: termcap.c:s_atr2str()
    pub(super) fn start_attribute(&self, attribute: TextAttribute) -> &CStr {
        let bold = || present(&self.bold).unwrap_or(&self.emphasis);
        match attribute {
            TextAttribute::ITALIC => present(&self.italic.0)
                .or_else(|| present(&self.underline.0))
                .unwrap_or_else(bold),
            TextAttribute::BLINK => present(&self.blink).unwrap_or_else(bold),
            TextAttribute::ULINE => present(&self.underline.0).unwrap_or_else(bold),
            TextAttribute::BOLD => bold(),
            TextAttribute::INVERSE => present(&self.inverse).unwrap_or_default(),
            TextAttribute::DIM => present(&self.dim).unwrap_or_default(),
            _ => Default::default(),
        }
    }

    /// C: termcap.c:e_atr2str()
    pub(super) fn end_attribute(&self, attribute: TextAttribute) -> &CStr {
        let normal = || {
            if self.normal.is_empty() {
                self.end_attributes.as_c_str()
            } else {
                self.normal.as_c_str()
            }
        };
        match attribute {
            TextAttribute::ITALIC => present(&self.italic.1)
                .filter(|_| present(&self.italic.0).is_some())
                .or_else(|| present(&self.underline.1))
                .unwrap_or_else(normal),
            TextAttribute::ULINE => present(&self.underline.1).unwrap_or_else(normal),
            TextAttribute::BOLD | TextAttribute::BLINK => normal(),
            TextAttribute::DIM | TextAttribute::INVERSE => &self.end_attributes,
            _ => Default::default(),
        }
    }

    /// Of attributes `mask` (`HL_*`), those that the terminal can show, or what
    /// it shows instead.
    /// C: termcap.c:term_attr_fixup()
    pub(super) fn possible_attributes(&self, mask: i32) -> i32 {
        let mut mask = mask;
        for (attribute, text) in [(HL_ULINE, &self.underline.0), (HL_BLINK, &self.blink)] {
            if mask & attribute != 0 && present(text).is_none() {
                mask = mask & !attribute | HL_BOLD;
            }
        }
        if present(&self.dim).is_none() {
            mask &= !HL_DIM;
        }
        mask
    }

    /// What starts color `color`.
    /// C: termcap.c:term_start_color()
    pub(super) fn start_color(&self, color: i32) -> &CStr {
        if color == NO_COLOR {
            return &self.normal;
        }
        let color = usize::try_from(color).ok();
        color
            .and_then(|color| self.colors.get(color))
            .map(CString::as_c_str)
            .unwrap_or_default()
    }

    /// C: termcap.c:term_start_raw_bold()
    /// C: termcap.c:term_end_raw_bold()
    pub(super) fn emphasis(&self) -> (&CStr, &CStr) {
        (&self.emphasis, &self.normal)
    }

    /// What shows the cursor, or hides it.
    /// C: termcap.c:term_curs_set()
    pub(super) fn cursor(&self, shown: bool) -> Option<&CStr> {
        if shown {
            self.cursor_shown.as_deref()
        } else {
            self.cursor_hidden.as_deref()
        }
    }
}

/// `text` as it is sent to the terminal.
pub(super) fn sequence(text: &CStr) -> Vec<u8> {
    let bytes = text.to_bytes();
    let is_padded =
        bytes.first().is_some_and(u8::is_ascii_digit) || bytes.windows(2).any(|pair| pair == b"$<");
    if is_padded {
        with_padding(text)
    } else {
        bytes.to_vec()
    }
}

/// What lets the terminal do nothing for 50 milliseconds.
pub(super) fn pause() -> Vec<u8> {
    with_padding(c"$<50>")
}

fn present(text: &Option<CString>) -> Option<&CStr> {
    text.as_deref().filter(|text| !text.is_empty())
}

/// `text` after a delay of the old form, as in "12.5*".
fn after_delay(text: &[u8]) -> &[u8] {
    let digits = |text: &[u8]| text.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let mut rest = &text[digits(text)..];
    if rest.len() == text.len() {
        return text;
    }
    if rest.first() == Some(&b'.') {
        rest = &rest[1..];
        if rest.first().is_some_and(u8::is_ascii_digit) {
            rest = &rest[1..];
        }
    }
    rest.strip_prefix(b"*").unwrap_or(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg_attr(miri, ignore = "calls the terminal library (C), which Miri cannot run")]
    fn an_xterm_is_known() {
        let it = Capabilities::look_up(Some("xterm-256color"), true);
        let it = it.expect("every system knows it");
        assert_eq!(it.move_to(4, 2), b"\x1b[3;5H");
        assert_eq!(it.color_count, 256);
        assert_eq!(it.start_color(1), c"\x1b[31m");
        assert_eq!(it.start_color(9), c"\x1b[91m");
        assert_eq!(it.start_color(GRAY), c"");
        assert_eq!(it.start_attribute(TextAttribute::INVERSE), c"\x1b[7m");
    }

    #[test]
    fn delays_are_skipped() {
        assert_eq!(after_delay(b"\x0f"), b"\x0f");
        assert_eq!(after_delay(b"12.5*\x0f"), b"\x0f");
        assert_eq!(after_delay(b"3\x0f"), b"\x0f");
        assert_eq!(without_delay(c"20\x1b[7m").as_c_str(), c"\x1b[7m");
    }
}
