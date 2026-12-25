// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from windows.c, end.c and hackperm.c. The
// Git history records each change and its date.
//
// Copyright (c) D. Cohrs, 1993.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Alex Smith, 2026.
// NetHack may be freely redistributed.  See license for details.

//! The dumplog: a text file that tells all about a game that has ended, where
//! `sysconf` (C `DUMPLOGFILE`) says to write one. What the game shows at its
//! end goes to the file through a window port that stands in for the real one.
//!
//! C: windows.c
//! C: end.c

use std::cell::Cell;
use std::fs::File;
use std::io::Write as _;
use std::rc::Rc;

use crate::command::enlightenment::LookedAt;
use crate::display::{GlyphInfo, NO_GLYPH};
use crate::end_of_game::Death;
use crate::flags::ColorAttr;
use crate::game::Clock;
use crate::game::Game;
use crate::game::HeroExtras;
use crate::interface::Interface;
use crate::interface::status_line::ConditionStyles;
use crate::interface::window::{
    HeadlessWindowPort, Input, InputEnded, MenuPick, PortSettings, Redraw, Signal, TextAttribute,
    WindowId, WindowKind, WindowPort,
};
use nethack_data::support::calendar::{LocalTime, yyyymmddhhmmss};
use nethack_data::support::util::BUFSZ;
use nethack_data::tables::{ALIGNS, GENDERS};

/// The dumplog being written.
/// C: dumplog_file
pub(crate) struct DumpLog {
    file: Rc<File>,
    /// What goes to the windows goes to the file instead.
    redirected: Rc<Cell<bool>>,
}

/// Writes `line` to the dumplog. Like C, goes on with the end of the game if
/// that fails.
fn write_line(mut file: &File, line: &str) {
    let _ = file.write_all(format!("{line}\n").as_bytes());
}

/// The game's window port while there is a dumplog: what is shown in windows
/// and menus goes to the file while the output is redirected.
struct DumpLogWindows {
    port: Box<dyn WindowPort>,
    file: Rc<File>,
    redirected: Rc<Cell<bool>>,
}

/// Functions that C does not redirect.
macro_rules! forward {
    ($($name:ident($($argument:ident: $type:ty),*) $(-> $result:ty)?;)*) => {
        $(fn $name(&mut self, $($argument: $type),*) $(-> $result)? {
            self.port.$name($($argument),*)
        })*
    };
}

impl WindowPort for DumpLogWindows {
    fn name(&self) -> &'static str {
        self.port.name()
    }

    fn typed_number(&self) -> i64 {
        self.port.typed_number()
    }

    fn can_suspend(&self) -> bool {
        self.port.can_suspend()
    }

    fn capabilities(&self) -> (u64, u64) {
        self.port.capabilities()
    }

    /// C: windows.c:dump_create_nhwindow()
    fn create_window(&mut self, kind: WindowKind) -> WindowId {
        if self.redirected.get() {
            return WindowId::ERROR;
        }
        self.port.create_window(kind)
    }

    /// C: windows.c:dump_clear_nhwindow()
    fn clear_window(&mut self, id: WindowId) {
        if !self.redirected.get() {
            self.port.clear_window(id);
        }
    }

    /// C: windows.c:dump_display_nhwindow()
    fn display_window(&mut self, id: WindowId, blocking: bool) {
        if !self.redirected.get() {
            self.port.display_window(id, blocking);
        }
    }

    /// C: windows.c:dump_destroy_nhwindow()
    fn destroy_window(&mut self, id: WindowId) {
        if !self.redirected.get() {
            self.port.destroy_window(id);
        }
    }

    /// C: windows.c:dump_putstr()
    fn put_string(&mut self, id: WindowId, attribute: TextAttribute, text: &str) {
        if self.redirected.get() {
            write_line(&self.file, text);
        } else {
            self.port.put_string(id, attribute, text);
        }
    }

    /// C: windows.c:dump_putstr()
    fn put_symbols(&mut self, id: WindowId, attribute: TextAttribute, text: &[u8]) {
        if self.redirected.get() {
            write_line(&self.file, &String::from_utf8_lossy(text));
        } else {
            self.port.put_symbols(id, attribute, text);
        }
    }

    /// C: windows.c:dump_start_menu()
    fn start_menu(&mut self, id: WindowId, behavior: u64) {
        if !self.redirected.get() {
            self.port.start_menu(id, behavior);
        }
    }

    /// C: windows.c:dump_add_menu()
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
        if !self.redirected.get() {
            self.port.add_menu(
                id,
                glyph,
                accelerator,
                group,
                attribute,
                color,
                text,
                item_flags,
                selectable,
            );
        } else if glyph.glyph == NO_GLYPH {
            write_line(&self.file, &format!(" {text}"));
        } else {
            let letter = char::from(accelerator);
            write_line(&self.file, &format!("  {letter} - {text}"));
        }
    }

    /// C: windows.c:dump_end_menu()
    fn end_menu(&mut self, id: WindowId, prompt: Option<&str>) {
        if self.redirected.get() {
            write_line(&self.file, prompt.unwrap_or_default());
        } else {
            self.port.end_menu(id, prompt);
        }
    }

    /// C: windows.c:dump_select_menu()
    fn select_menu(&mut self, id: WindowId, how: i32) -> Result<Option<Vec<MenuPick>>, InputEnded> {
        if self.redirected.get() {
            return Ok(Some(Vec::new()));
        }
        self.port.select_menu(id, how)
    }

    fn color_count(&self) -> i32 {
        self.port.color_count()
    }

    fn rows(&self) -> i32 {
        self.port.rows()
    }

    fn base_window(&self) -> Option<WindowId> {
        self.port.base_window()
    }

    fn asks_itself(&self) -> bool {
        self.port.asks_itself()
    }

    forward! {
        update_settings(settings: &PortSettings);
        set_reading_early_options(reading: bool);
        has_colors() -> bool;
        take_redraw() -> Redraw;
        take_signal() -> Option<Signal>;
        begin_prompt();
        ask_name() -> Option<String>;
        set_extended_commands(commands: Vec<(&'static str, bool)>);
        read_char() -> Option<u8>;
        set_cursor(id: WindowId, x: i16, y: i16);
        print_glyph(id: WindowId, x: i16, y: i16, glyph: &GlyphInfo, background: &GlyphInfo,
            frame_color: u8);
        preference_changed(option: &str);
        set_prompt_style(style: &ColorAttr);
        suspend();
        resume();
        use_number_pad(mode: i32);
        set_menu_keys(keys: &[(u8, u8)]);
        enable_status_field(field: usize, name: &str, format: &str, enabled: bool);
        status_init();
        ctrl_window(id: WindowId);
        bring_into_view(x: i16, y: i16);
        status_update(field: i32, value: Option<&str>, changed: i32, percent: i32, color: i32,
            condition_styles: Option<&ConditionStyles>);
        put_message_history(text: Option<&str>, restoring: bool);
        message_menu(let_: u8, how: i32, message: &str) -> u8;
        mark_synch();
        wait_synch();
        get_message_history(init: bool) -> Option<String>;
        init_window_port();
        exit_windows(farewell: Option<&str>);
        get_event();
        poll_key() -> Input;
        player_selection();
        raw_print(text: &str);
        raw_print_bold(text: &str);
        delay_output();
        update_inventory();
        ring_bell();
        show_previous_message();
        show_file(name: &str);
        ask_yes_no(query: &str, choices: &str, default_answer: u8) -> Result<u8, InputEnded>;
        get_line(query: &str) -> Result<String, InputEnded>;
        get_extended_command() -> Result<Option<String>, InputEnded>;
    }
}

/// The text "yyyy-mm-dd hh:mm:ss" for `time`.
fn date_and_time(time: i64) -> String {
    let text = yyyymmddhhmmss(&LocalTime::from_epoch(time));
    let part = |range| text.get(range).unwrap_or_default();
    format!(
        "{}-{}-{} {}:{}:{}",
        part(0..4),
        part(4..6),
        part(6..8),
        part(8..10),
        part(10..12),
        part(12..14)
    )
}

impl Game {
    /// Starts the dumplog, if there is to be one and its file can be written.
    /// C: windows.c:dump_open_log()
    pub(crate) fn open_dump_log(&mut self) {
        let Some(format) = &self.options.dump_log_format else {
            return;
        };
        // C runs in the playground, so that is where a relative name leads.
        let name = self.hero_extras.dump_log_name(&self.clock, format);
        let path = self.program.playground.path_in_root(&name);
        let Some(path) = path else {
            return;
        };
        let file = match create_user_file(&path) {
            Ok(file) => file,
            Err(error) => {
                // Only the administrator can do anything about this.
                let reason = format!(
                    "can't create \"{name}\": {}",
                    crate::program::unix::error_text(&error)
                );
                self.log_trouble("dumplog", &reason);
                return;
            }
        };
        let file = Rc::new(file);
        let redirected = Rc::new(Cell::new(false));
        let port = std::mem::replace(&mut self.window, Box::new(HeadlessWindowPort::new()));
        self.window = Box::new(DumpLogWindows {
            port,
            file: file.clone(),
            redirected: redirected.clone(),
        });
        self.interface.dump_log = Some(DumpLog { file, redirected });
    }

    /// Makes `show` write to the dumplog, if there is one, what it would show in
    /// windows.
    /// C: windows.c:dump_redirect()
    pub(crate) fn with_dump_log(&mut self, show: impl FnOnce(&mut Game)) {
        let Some(log) = &self.interface.dump_log else {
            return;
        };
        let redirected = log.redirected.clone();
        redirected.set(true);
        self.options.instance_flags.in_dumplog = true;
        show(self);
        redirected.set(false);
        self.options.instance_flags.in_dumplog = false;
    }

    /// Writes `line` where output is redirected to the dumplog.
    pub(crate) fn dump_line(&mut self, line: &str) {
        self.window
            .put_string(WindowId::ERROR, TextAttribute::NONE, line);
    }

    /// The hero's name, alignment, gender, race and role.
    /// C: end.c:dump_everything()
    fn character_summary(&self) -> String {
        let female = self.flags.female;
        let alignment = &ALIGNS[(1 - self.hero.alignment.kind) as usize];
        let role = &self.hero_extras.role.name;
        format!(
            "{}, {} {} {} {}",
            self.hero_extras.player_name,
            alignment.adjective.unwrap_or_default(),
            GENDERS[usize::from(female)].adjective.unwrap_or_default(),
            self.hero_extras.race.adjective.unwrap_or_default(),
            role.female
                .filter(|_| female)
                .or(role.male)
                .unwrap_or_default()
        )
    }

    /// Writes all about the game that ended `how`, as `story` tells, to the
    /// dumplog.
    /// C: end.c:dump_everything()
    pub(crate) fn dump_everything(&mut self, how: Death, story: &str) {
        self.with_dump_log(|game| game.write_dump(how, story));
    }

    /// C: end.c:dump_everything()
    fn write_dump(&mut self, how: Death, story: &str) {
        self.display.symbols.init_symbols(); // Revert to the default symbol set.
        self.dump_line(&crate::program::version::full_version());
        self.dump_line("");
        let (began, ended) = (
            date_and_time(self.clock.birthday),
            date_and_time(self.clock.now),
        );
        self.dump_line(&format!("Game began {began}, ended {ended}."));
        self.dump_line("");
        let character = self.character_summary();
        self.dump_line(&character);
        self.dump_line("");

        // Info about current game state.
        self.dump_map();
        let status = self.first_status_line();
        self.dump_line(&status);
        let status = self.second_status_line();
        self.dump_line(&status);
        self.dump_line("");
        self.dump_last_messages();
        self.dump_line("");
        self.dump_line("Inventory:");
        self.display_inventory(&[], true);
        let carried = self.objects.object_chain(self.hero_extras.inventory);
        self.show_contents(&carried, true);
        let when = if how.hero_died() {
            LookedAt::Dead
        } else {
            LookedAt::Alive
        };
        self.show_enlightenment(true, true, when);
        self.dump_line("");

        // Overview of the game up to this point.
        self.show_game_log(true);
        self.dump_line("");
        self.dump_spells(); // Ends with a blank line.
        self.dump_skills(); // Ends with a blank line.
        self.show_conduct(when);
        self.dump_line("");
        self.show_overview(Some((how, story)));
        self.dump_line("");
        self.list_vanquished(b'y', false);
        self.dump_line("");
        self.list_wiped_out(b'y', false);
        self.dump_line("");
    }

    /// C: end.c:dump_plines()
    fn dump_last_messages(&mut self) {
        self.dump_line("Latest messages:");
        let state = &self.interface.message_state;
        let (recent, oldest) = state
            .saved_messages
            .split_at(state.saved_message_index.min(state.saved_messages.len()));
        let lines: Vec<String> = oldest
            .iter()
            .chain(recent)
            .flatten()
            .map(|line| {
                let line = line.split('\n').next().unwrap_or_default();
                let end = line.floor_char_boundary(BUFSZ - 2);
                format!(" {}", &line[..end])
            })
            .collect();
        for line in lines {
            self.dump_line(&line);
        }
    }
}

impl HeroExtras {
    /// The file name that `format` stands for, for a game that ends now: after
    /// each "%", a letter says what goes there.
    /// C: windows.c:dump_fmtstr(), with full substitution
    pub(crate) fn dump_log_name(&self, clock: &Clock, format: &str) -> String {
        let date = |time| yyyymmddhhmmss(&LocalTime::from_epoch(time));
        let mut name = String::new();
        let mut rest = format.chars();
        while let Some(c) = rest.next() {
            if name.len() >= BUFSZ - 1 {
                break;
            }
            if c != '%' {
                name.push(c);
                continue;
            }
            let field = match rest.next() {
                None | Some('%') => "%".to_owned(),
                Some('t') => clock.birthday.to_string(),
                Some('T') => clock.now.to_string(),
                Some('d') => date(clock.birthday),
                Some('D') => date(clock.now),
                Some('v') => crate::program::playground::VERSION.to_owned(),
                Some('u') => crate::program::playground::user_id().to_string(),
                Some('n') if self.player_name.is_empty() => "unknown".to_owned(),
                Some('n') => self.player_name.clone(),
                Some('N') => self.player_name.chars().next().unwrap_or('u').to_string(),
                Some(_) => break,
            };
            if name.len() + field.len() >= BUFSZ - 1 {
                break;
            }
            // Characters that could make trouble in a file name.
            name.push_str(&field.replace([' ', '/', '\\'], "_"));
        }
        name
    }
}

impl Interface {
    /// C: windows.c:dump_close_log()
    pub(crate) fn close_dump_log(&mut self) {
        self.dump_log = None;
    }

    /// Writes `line` to the dumplog, if there is one.
    /// C: windows.c:dump_forward_putstr()
    pub(crate) fn write_to_dump_log(&self, line: &str) {
        if let Some(log) = &self.dump_log {
            write_line(&log.file, line);
        }
    }
}

/// Creates the file at `path` for the player, or empties it if it is an
/// ordinary file of the player's with no other name: a dumplog may go where
/// others can make files, who could have put a link or a fifo there.
/// C: hackperm.c:fcreate_userfile()
fn create_user_file(path: &std::path::Path) -> std::io::Result<File> {
    use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
    match File::options()
        .write(true)
        .create_new(true)
        .mode(0o666)
        .open(path)
    {
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        result => return result,
    }
    // Not truncated until it has been checked.
    let file = File::options()
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    // SAFETY: getuid() cannot fail.
    let player = unsafe { libc::getuid() };
    let is_own_plain_file = file.metadata().is_ok_and(|metadata| {
        metadata.file_type().is_file() && metadata.uid() == player && metadata.nlink() == 1
    }) && clear_nonblocking(&file)
        && file.set_len(0).is_ok();
    if is_own_plain_file {
        Ok(file)
    } else {
        Err(std::io::Error::from_raw_os_error(libc::EEXIST))
    }
}

/// Makes writes to `file` wait again; false if that failed.
fn clear_nonblocking(file: &File) -> bool {
    use std::os::fd::AsRawFd as _;
    let descriptor = file.as_raw_fd();
    // SAFETY: `descriptor` is open, and `file` owns it.
    let flags = unsafe { libc::fcntl(descriptor, libc::F_GETFL, 0) };
    // SAFETY: as above.
    flags != -1
        && unsafe { libc::fcntl(descriptor, libc::F_SETFL, flags & !libc::O_NONBLOCK) } != -1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_filled_in_as_in_c() {
        let mut game = Game::new(1, 1);
        game.hero_extras.player_name = "A b/c".to_owned();
        game.clock.birthday = 1_709_294_400;
        game.clock.now = game.clock.birthday + 60;
        let name = |format: &str| game.hero_extras.dump_log_name(&game.clock, format);
        assert_eq!(name("/tmp/a b.%n.%N.%v"), "/tmp/a b.A_b_c.A.5.0.1");
        assert_eq!(name("%t-%T"), "1709294400-1709294460");
        assert_eq!(name("%%-%"), "%-%");
        // An unknown field ends the name.
        assert_eq!(name("a%xb"), "a");
        // A field that does not fit does too.
        let long = "x".repeat(250);
        assert_eq!(name(&format!("{long}%t")), long);
        game.hero_extras.player_name.clear();
        assert_eq!(
            game.hero_extras.dump_log_name(&game.clock, "%n%N"),
            "unknownu"
        );
    }

    #[test]
    fn output_goes_to_the_dumplog_only_while_redirected() {
        let port = HeadlessWindowPort::new();
        let events = port.event_log();
        let path = std::env::temp_dir().join(format!("nethack-rs-dump-{}", std::process::id()));
        let file = Rc::new(File::create(&path).expect("a temporary file"));
        let redirected = Rc::new(Cell::new(true));
        let mut windows = DumpLogWindows {
            port: Box::new(port),
            file,
            redirected: redirected.clone(),
        };
        let menu = windows.create_window(WindowKind::Menu);
        assert_eq!(menu, WindowId::ERROR);
        windows.start_menu(menu, 0);
        let blank = GlyphInfo {
            glyph: NO_GLYPH,
            tty_char: b' ',
            glyph_map: Default::default(),
        };
        windows.add_menu(menu, &blank, 0, 0, 0, 0, "Weapons", 0, false);
        let dagger = GlyphInfo { glyph: 1, ..blank };
        windows.add_menu(menu, &dagger, b'a', 0, 0, 0, "a dagger", 0, true);
        windows.end_menu(menu, None);
        assert_eq!(windows.select_menu(menu, 0), Ok(Some(Vec::new())));
        windows.put_string(menu, TextAttribute::NONE, "text");
        assert!(events.borrow().is_empty());
        redirected.set(false);
        windows.put_string(menu, TextAttribute::NONE, "shown");
        assert_eq!(events.borrow().len(), 1);
        let text = std::fs::read_to_string(&path).expect("the dumplog");
        std::fs::remove_file(&path).expect("the file was made here");
        assert_eq!(text, " Weapons\n  a - a dagger\n\ntext\n");
    }
}
