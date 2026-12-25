// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from cfgfiles.c, hackperm.c, unixunix.c and
// options.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Alex Smith, 2026.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2015.
// Copyright (c) Michael Allison, 2008.
// NetHack may be freely redistributed.  See license for details.

//! Configuration files: the system's `sysconf`, the player's `.nethackrc` and
//! the `NETHACKOPTIONS` variable, and telling the player what is wrong in
//! them.
//! C: cfgfiles.c

use std::io::ErrorKind;
use std::path::Path;

use crate::display::symbols::GraphicsSet;
use crate::game::{Game, Options};
use crate::interface::message::BUFSZ;
use crate::options::{
    ChangedBy, OptionPhase, PET_NAME_SIZE, PLAYER_NAME_SIZE, environment_variable, matches_name,
};
use crate::program::Program;
use crate::program::playground::FileKind;
use nethack_data::rng::GameRng;
use nethack_data::support::util::leading_integer;

/// The longest line of a configuration file, with C's newline and NUL.
const LINE_SIZE: usize = 4 * BUFSZ;

/// What is being read, for complaints about it.
/// C: struct _config_error_frame
#[derive(Clone, Debug)]
struct ErrorFrame {
    line_number: usize,
    /// C: num_errors
    error_count: usize,
    /// The line has been shown with an earlier complaint.
    /// C: origline_shown
    line_shown: bool,
    /// Do not show lines: the file might be one that the player should not
    /// read.
    /// C: secure
    is_secret: bool,
    /// C: origline
    line: String,
    source: String,
}

/// The state of reading configuration files.
#[derive(Clone, Debug, Default)]
pub(crate) struct ConfigState {
    /// The player's configuration file.
    /// C: configfile[]
    pub(crate) file_name: String,
    /// Innermost last.
    /// C: config_error_data
    frames: Vec<ErrorFrame>,
    /// Complaints about what a Lua script sets, newest first: the line's
    /// number and what is wrong.
    /// C: config_error_msg
    pub(crate) script_errors: Vec<(usize, String)>,
    /// The section that `CHOOSE` took, and the one being read.
    /// C: gc.config_section_chosen, gc.config_section_current
    chosen_section: Option<String>,
    current_section: Option<String>,
    /// The file that `--nethackrc` names.
    /// C: gc.cmdline_rcfile
    pub(crate) command_line_file: Option<String>,
    /// Statements that are passed over, a bit each: `OPTIONS` is bit 0, then
    /// those of [`STATEMENTS`] in order.
    /// C: disregarded_config_lines[]
    pub(crate) disregarded_statements: u64,
    /// Unknown statements and options are passed over without a word.
    /// C: ignore_errors_on_unmatched
    pub(crate) ignores_unknown: bool,
    /// A line that is no statement is passed over without a word.
    /// C: ignore_statement_errors
    pub(crate) ignores_statement_errors: bool,
}

impl Program {
    /// Where files of `kind` go, if the build lets the configuration say so;
    /// otherwise the line is ignored. C reads the configuration in the
    /// playground, so it has one.
    fn set_directory(&mut self, kind: FileKind, value: &str) -> bool {
        if crate::program::playground::NOCWD_ASSUMPTIONS
            && let Some(prefixes) = self.playground.prefixes_mut()
        {
            prefixes.set_from_configuration(kind, value);
            // C opens its data files by DATAPREFIX.
            if let Some(directory) = prefixes.get(FileKind::Data) {
                self.data_dir = directory.into();
            }
        }
        true
    }
}

/// What a statement of a configuration file does with its value; false if
/// the value is wrong.
type Statement = fn(&mut Game, &str) -> bool;

const _: () = assert!(
    STATEMENTS.len() < 64,
    "disregarded_statements has a bit for each statement"
);

/// Every statement but `OPTIONS`: its name, how much of it must be given,
/// whether only `sysconf` can have it, and what it does.
/// C: config_line_stmt[]
const STATEMENTS: &[(&str, usize, bool, Statement)] = &[
    ("AUTOPICKUP_EXCEPTION", 5, false, |game, value| {
        game.read_autopickup_exception(value);
        true
    }),
    ("BINDINGS", 4, false, Game::parse_bindings),
    ("AUTOCOMPLETE", 5, false, |game, value| {
        game.parse_completions(value, true);
        true
    }),
    ("MSGTYPE", 7, false, Game::read_message_rule),
    // Where files are, in a build with NOCWD_ASSUMPTIONS.
    ("HACKDIR", 4, false, |game, value| {
        game.program.set_directory(FileKind::Hack, value)
    }),
    ("LEVELDIR", 4, false, |game, value| {
        game.program.set_directory(FileKind::Level, value)
    }),
    ("LEVELS", 4, false, |game, value| {
        game.program.set_directory(FileKind::Level, value)
    }),
    ("SAVEDIR", 4, false, |game, value| {
        game.program.set_directory(FileKind::Save, value)
    }),
    ("BONESDIR", 5, false, |game, value| {
        game.program.set_directory(FileKind::Bones, value)
    }),
    ("DATADIR", 4, false, |game, value| {
        game.program.set_directory(FileKind::Data, value)
    }),
    ("SCOREDIR", 4, false, |game, value| {
        game.program.set_directory(FileKind::Score, value)
    }),
    ("LOCKDIR", 4, false, |game, value| {
        game.program.set_directory(FileKind::Lock, value)
    }),
    ("CONFIGDIR", 4, false, |game, value| {
        game.program.set_directory(FileKind::Config, value)
    }),
    ("TROUBLEDIR", 4, false, |game, value| {
        game.program.set_directory(FileKind::Trouble, value)
    }),
    ("NAME", 4, false, |game, value| {
        game.hero_extras.player_name = limited(value, PLAYER_NAME_SIZE);
        true
    }),
    ("ROLE", 4, false, set_role),
    ("CHARACTER", 4, false, set_role),
    ("dogname", 3, false, |game, value| {
        game.hero_extras.dog_name = limited(value, PET_NAME_SIZE);
        true
    }),
    ("catname", 3, false, |game, value| {
        game.hero_extras.cat_name = limited(value, PET_NAME_SIZE);
        true
    }),
    ("WIZARDS", 7, true, |game, value| {
        game.options.system.wizards = Some(value.to_owned());
        // A later "*" keeps the list of an earlier line, as in C.
        if !value.is_empty() && value != "*" {
            game.options.system.formatted_wizards = Some(crate::program::unix::alternatives(value));
        }
        true
    }),
    ("SHELLERS", 8, true, |game, value| {
        game.options.system.shell_users = Some(value.to_owned());
        true
    }),
    ("MSGHANDLER", 9, true, |game, value| {
        game.options.system.message_handler = Some(value.to_owned());
        true
    }),
    ("EXPLORERS", 7, true, |game, value| {
        game.options.system.explorers = Some(value.to_owned());
        true
    }),
    // For C's debugging builds.
    ("DEBUGFILES", 5, true, ignored),
    ("DUMPLOGFILE", 7, true, |game, value| {
        // Only the Linux build of C writes a dumplog.
        if cfg!(target_os = "linux") {
            game.options.dump_log_format = Some(value.to_owned());
        }
        true
    }),
    ("GENERICUSERS", 12, true, |game, value| {
        game.options.system.generic_users = Some(value.to_owned());
        true
    }),
    ("BONES_POOLS", 10, true, |game, value| {
        game.options.bones_pools = i64::from(leading_integer(value).clamp(0, 10));
        true
    }),
    ("SUPPORT", 7, true, |game, value| {
        game.options.system.support = Some(value.to_owned());
        true
    }),
    ("RECOVER", 7, true, |game, value| {
        game.options.system.recover = Some(value.to_owned());
        true
    }),
    ("CHECK_SAVE_UID", 14, true, |game, value| {
        game.options.system.checks_save_owner = leading_integer(value) != 0;
        true
    }),
    ("CHECK_PLNAME", 12, true, |game, value| {
        game.options.system.checks_player_name = leading_integer(value) != 0;
        true
    }),
    ("SEDUCE", 6, true, |game, value| {
        game.options.system.seduce = leading_integer(value) != 0;
        true
    }),
    ("HIDEUSAGE", 9, true, |game, value| {
        game.options.system.hides_usage = leading_integer(value) != 0;
        true
    }),
    ("MAXPLAYERS", 10, true, |game, value| {
        let count = leading_integer(value);
        game.options.system.max_players =
            game.number_in(count, 0..=25, "MAXPLAYERS (maximum is 25)", 5);
        true
    }),
    ("MAX_REROLL_RATE", 10, true, |game, value| {
        game.options.system.max_reroll_rate = game.number_in(
            leading_integer(value),
            0..=255,
            "MAX_REROLL_RATE (maximum is 255)",
            10,
        );
        true
    }),
    ("PERSMAX", 7, true, |game, value| {
        let count = leading_integer(value);
        game.options.system.entries_per_player =
            game.number_in(count, 1..=i32::MAX, "PERSMAX (minimum is 1)", 0);
        true
    }),
    ("PERS_IS_UID", 11, true, |game, value| {
        let number = leading_integer(value);
        game.options.system.player_is_user =
            game.number_in(number, 0..=1, "PERS_IS_UID (must be 0 or 1)", 0) != 0;
        true
    }),
    ("ENTRYMAX", 8, true, |game, value| {
        let count = leading_integer(value);
        game.options.system.most_entries =
            game.number_in(count, 10..=i32::MAX, "ENTRYMAX (minimum is 10)", 10);
        true
    }),
    ("POINTSMIN", 9, true, |game, value| {
        let points = leading_integer(value);
        game.options.system.least_points =
            game.number_in(points, 1..=i32::MAX, "POINTSMIN (minimum is 1)", 100);
        true
    }),
    ("MAX_STATUENAME_RANK", 10, true, |game, value| {
        let rank = leading_integer(value);
        game.options.system.ranks_for_names =
            game.number_in(rank, 1..=i32::MAX, "MAX_STATUENAME_RANK (minimum is 1)", 10);
        true
    }),
    ("LIVELOG", 7, true, |game, value| match c_integer(value) {
        kinds @ 0..=0xffff => {
            game.options.live_log_kinds = kinds;
            true
        }
        _ => {
            game.config_error("Illegal value for LIVELOG (must be between 0 and 0xFFFF).");
            false
        }
    }),
    ("PANICTRACE_LIBC", 15, true, |game, value| {
        game.number_in(
            leading_integer(value),
            0..=2,
            "PANICTRACE_LIBC (not 0,1,2)",
            0,
        );
        true
    }),
    ("PANICTRACE_GDB", 14, true, |game, value| {
        game.number_in(
            leading_integer(value),
            0..=2,
            "PANICTRACE_GDB (not 0,1,2)",
            0,
        );
        true
    }),
    ("CRASHREPORTURL", 13, true, |game, value| {
        game.options.system.crash_report_url = Some(value.to_owned());
        true
    }),
    ("GDBPATH", 7, true, |game, value| {
        game.check_file("GDBPATH", value)
    }),
    ("GREPPATH", 7, true, |game, value| {
        game.check_file("GREPPATH", value)
    }),
    ("ACCESSIBILITY", 13, true, |game, value| {
        let number = leading_integer(value);
        game.options.system.accessibility =
            game.number_in(number, 0..=1, "ACCESSIBILITY (not 0,1)", 0) != 0;
        true
    }),
    ("PORTABLE_DEVICE_PATHS", 8, true, |game, _| {
        game.config_error("PORTABLE_DEVICE_PATHS is not supported");
        true
    }),
    ("BOULDER", 3, false, |game, value| {
        let numbers = game.numbers_in(value, 1, "BOULDER");
        if let Some(&symbol) = numbers.first().filter(|&&symbol| symbol != 0) {
            let at = crate::display::symbols::SYM_BOULDER + crate::display::symbols::SYM_OFF_X;
            game.display.symbols.override_primary_symbols[at] = symbol;
        }
        true
    }),
    ("MENUCOLOR", 9, false, Game::read_menu_color_rule),
    ("HILITE_STATUS", 6, false, |game, value| {
        game.parse_status_highlight(value, true)
    }),
    ("WARNINGS", 5, false, |game, value| {
        let numbers = game.numbers_in(value, crate::display::symbols::WARNCOUNT, "WARNINGS");
        game.display.assign_warning_symbols(&numbers);
        true
    }),
    ("ROGUESYMBOLS", 4, false, |game, value| {
        let good = game.parse_symbols(value, GraphicsSet::Rogue);
        if good {
            game.display.switch_symbols(true);
        } else {
            game.config_error(&format!("Error in ROGUESYMBOLS definition '{value}'"));
        }
        good
    }),
    ("SYMBOLS", 4, false, |game, value| {
        let good = game.parse_symbols(value, GraphicsSet::Primary);
        if good {
            game.display.switch_symbols(true);
        } else {
            game.config_error(&format!("Error in SYMBOLS definition '{value}'"));
        }
        good
    }),
    ("WIZKIT", 6, false, |game, value| {
        game.options.state.wizard_kit = limited(value, 128);
        true
    }),
    ("QT_TILEWIDTH", 12, false, ignored),
    ("QT_TILEHEIGHT", 13, false, ignored),
    ("QT_FONTSIZE", 11, false, ignored),
    ("QT_COMPACT", 10, false, ignored),
];

fn ignored(_: &mut Game, _: &str) -> bool {
    true
}

/// C: cfgfiles.c:cnf_line_ROLE()
fn set_role(game: &mut Game, value: &str) -> bool {
    let role = crate::hero::role::role_from_name(value);
    if role >= 0 {
        game.flags.initial_role = role;
    }
    true
}

/// As much of `text` as fits in `size` bytes with a NUL.
fn limited(text: &str, size: usize) -> String {
    text[..text.floor_char_boundary(size - 1)].to_owned()
}

/// The number at the start of `text` as C writes it: decimal, `0x` and
/// hexadecimal, or 0 and octal.
fn c_integer(text: &str) -> i64 {
    let text = text.trim_start();
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let (base, digits) = match text.as_bytes() {
        [b'0', b'x' | b'X', d, ..] if d.is_ascii_hexdigit() => (16, &text[2..]),
        [b'0', ..] => (8, text),
        _ => (10, text),
    };
    let value = digits
        .chars()
        .map_while(|c| c.to_digit(base))
        .fold(0i64, |value, d| {
            value
                .saturating_mul(i64::from(base))
                .saturating_add(i64::from(d))
        });
    sign * value
}

/// Text that the player wrote: UTF-8, or, if it is not, a character for each
/// byte.
pub fn decode_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&byte| char::from(byte)).collect(),
    }
}

/// Reads a file that the player names. The game may be allowed to read files that
/// the player is not; a link at the usual place may lead to one, too.
/// C: hackperm.c:fopen_userfile()
/// C: hackperm.c:nh_drop_privs()
/// C: hackperm.c:nh_regain_privs()
pub(crate) fn read_as_player(path: &str) -> std::io::Result<Vec<u8>> {
    crate::program::unix::with_player_rights(|| std::fs::read(path))
}

/// The name in a line that starts a section, `[name]`, or `None` if it is
/// another kind of line. An empty name ends all sections.
/// C: cfgfiles.c:is_config_section()
fn section_name(line: &str) -> Option<&str> {
    let is_space = [' ', '\t'];
    let rest = line.trim_matches(is_space).strip_prefix('[')?;
    let (name, after) = rest.split_once(']')?;
    let after = after.trim_start_matches(' ');
    (after.is_empty() || after.starts_with('#')).then(|| name.trim_matches(is_space))
}

/// What merges the lines of a configuration file, and what it has so far.
/// C: struct _cnf_parser_state
struct LineReader {
    /// Every statement was good.
    /// C: rv
    all_good: bool,
    /// The line before was too long; skip to its end.
    skips_rest: bool,
    /// Lines that go on with the next one, joined.
    /// C: buf
    joined: Option<String>,
}

impl Game {
    /// Ends what `begin_config_errors()` began, and returns how many
    /// complaints there were.
    /// C: cfgfiles.c:config_error_done()
    pub(crate) fn end_config_errors(&mut self) -> usize {
        let Some(frame) = self.options.config.frames.last().cloned() else {
            return 0;
        };
        let count = frame.error_count;
        if count != 0 {
            let place = if frame.source == "command line" {
                "on"
            } else {
                "in"
            };
            let source = if frame.source.is_empty() {
                &self.options.config.file_name
            } else {
                &frame.source
            };
            let s = if count == 1 { "" } else { "s" };
            let text = format!("\n{count} error{s} {place} {source}.\n");
            self.print_message(&text);
            self.window.wait_synch();
        }
        self.options.config.frames.pop();
        count
    }

    /// Tells the player what is wrong with a configuration file or an option,
    /// with its line.
    /// C: cfgfiles.c:config_error_add()
    /// C: cfgfiles.c:vconfig_error_add()
    /// C: cfgfiles.c:config_erradd()
    pub(crate) fn config_error(&mut self, text: &str) {
        let text = if text.is_empty() {
            "Unknown error"
        } else {
            &text[..text.floor_char_boundary(BUFSZ - 1)]
        };
        let period = if text.ends_with(['.', '!', '?']) {
            ""
        } else {
            "."
        };
        let in_script = self.options.instance_flags.in_lua;
        let Some(frame) = self.options.config.frames.last_mut() else {
            // The player gave the value in the game, or it is very early.
            let source = if self.options.instance_flags.window_initialized {
                ""
            } else {
                "config_error_add: "
            };
            self.print_message(&format!("{source}{text}{period}"));
            self.window.wait_synch();
            return;
        };
        if in_script {
            let complaint = (frame.line_number, text.to_owned());
            self.options.config.script_errors.insert(0, complaint);
            return;
        }
        frame.error_count += 1;
        let line = (!frame.line_shown && !frame.is_secret).then(|| format!("\n{}", frame.line));
        frame.line_shown |= line.is_some();
        let start = if frame.is_secret { "Error:" } else { " *" };
        let number = if frame.line_number > 0 && !frame.is_secret {
            format!("Line {}: ", frame.line_number)
        } else {
            String::new()
        };
        if let Some(line) = line {
            self.print_message(&line);
        }
        self.print_message(&format!("{start} {number}{text}{period}"));
    }

    /// `number` if it is in `range`; else complains about `what` and gives
    /// `otherwise`.
    fn number_in(
        &mut self,
        number: i32,
        range: std::ops::RangeInclusive<i32>,
        what: &str,
        otherwise: i32,
    ) -> i32 {
        if range.contains(&number) {
            return number;
        }
        self.config_error(&format!("Illegal value in {what}"));
        otherwise
    }

    /// C: cfgfiles.c:cnf_line_GDBPATH()
    /// C: cfgfiles.c:cnf_line_GREPPATH()
    /// C: unixunix.c:file_exists()
    fn check_file(&mut self, statement: &str, path: &str) -> bool {
        let exists = Path::new(path).exists();
        if !exists {
            self.config_error(&format!("File specified in {statement} does not exist"));
        }
        exists
    }

    /// Up to `most` numbers from `text`, for statement `name`.
    /// C: cfgfiles.c:get_uchars()
    fn numbers_in(&mut self, text: &str, most: usize, name: &str) -> Vec<u8> {
        let mut numbers = Vec::new();
        for word in text
            .split([' ', '\t', '\n'])
            .filter(|word| !word.is_empty())
        {
            if numbers.len() == most {
                break;
            }
            if !word.bytes().all(|c| c.is_ascii_digit()) {
                self.window.raw_print(&format!("Syntax error in {name}"));
                self.window.wait_synch();
                break;
            }
            let number = word.bytes().fold(0u32, |n, c| {
                n.wrapping_mul(10).wrapping_add(u32::from(c - b'0'))
            });
            numbers.push(number as u8);
        }
        numbers
    }

    /// Reads one statement, `NAME=value`. False if it is wrong.
    /// C: cfgfiles.c:parse_config_line()
    /// C: cfgfiles.c:find_optparam()
    /// C: cfgfiles.c:cnf_line_OPTIONS()
    /// C: cfgfiles.c:cnf_line_AUTOPICKUP_EXCEPTION()
    /// C: cfgfiles.c:cnf_line_BINDINGS()
    /// C: cfgfiles.c:cnf_line_AUTOCOMPLETE()
    /// C: cfgfiles.c:cnf_line_MSGTYPE()
    /// C: cfgfiles.c:cnf_line_HACKDIR()
    /// C: cfgfiles.c:cnf_line_LEVELDIR()
    /// C: cfgfiles.c:cnf_line_SAVEDIR()
    /// C: cfgfiles.c:cnf_line_BONESDIR()
    /// C: cfgfiles.c:cnf_line_DATADIR()
    /// C: cfgfiles.c:cnf_line_SCOREDIR()
    /// C: cfgfiles.c:cnf_line_LOCKDIR()
    /// C: cfgfiles.c:cnf_line_CONFIGDIR()
    /// C: cfgfiles.c:cnf_line_TROUBLEDIR()
    /// C: cfgfiles.c:cnf_line_NAME()
    /// C: cfgfiles.c:cnf_line_dogname()
    /// C: cfgfiles.c:cnf_line_catname()
    /// C: cfgfiles.c:cnf_line_WIZARDS()
    /// C: cfgfiles.c:cnf_line_SHELLERS()
    /// C: cfgfiles.c:cnf_line_MSGHANDLER()
    /// C: cfgfiles.c:cnf_line_EXPLORERS()
    /// C: cfgfiles.c:cnf_line_DEBUGFILES()
    /// C: cfgfiles.c:cnf_line_DUMPLOGFILE()
    /// C: cfgfiles.c:cnf_line_GENERICUSERS()
    /// C: cfgfiles.c:cnf_line_BONES_POOLS()
    /// C: cfgfiles.c:cnf_line_SUPPORT()
    /// C: cfgfiles.c:cnf_line_RECOVER()
    /// C: cfgfiles.c:cnf_line_CHECK_SAVE_UID()
    /// C: cfgfiles.c:cnf_line_CHECK_PLNAME()
    /// C: cfgfiles.c:cnf_line_SEDUCE()
    /// C: cfgfiles.c:cnf_line_HIDEUSAGE()
    /// C: cfgfiles.c:cnf_line_MAXPLAYERS()
    /// C: cfgfiles.c:cnf_line_MAX_REROLL_RATE()
    /// C: cfgfiles.c:cnf_line_PERSMAX()
    /// C: cfgfiles.c:cnf_line_PERS_IS_UID()
    /// C: cfgfiles.c:cnf_line_ENTRYMAX()
    /// C: cfgfiles.c:cnf_line_POINTSMIN()
    /// C: cfgfiles.c:cnf_line_MAX_STATUENAME_RANK()
    /// C: cfgfiles.c:cnf_line_LIVELOG()
    /// C: cfgfiles.c:cnf_line_PANICTRACE_LIBC()
    /// C: cfgfiles.c:cnf_line_PANICTRACE_GDB()
    /// C: cfgfiles.c:cnf_line_CRASHREPORTURL()
    /// C: cfgfiles.c:cnf_line_ACCESSIBILITY()
    /// C: cfgfiles.c:cnf_line_PORTABLE_DEVICE_PATHS()
    /// C: cfgfiles.c:cnf_line_BOULDER()
    /// C: cfgfiles.c:cnf_line_MENUCOLOR()
    /// C: cfgfiles.c:cnf_line_HILITE_STATUS()
    /// C: cfgfiles.c:cnf_line_WARNINGS()
    /// C: cfgfiles.c:cnf_line_ROGUESYMBOLS()
    /// C: cfgfiles.c:cnf_line_SYMBOLS()
    /// C: cfgfiles.c:cnf_line_WIZKIT()
    /// C: cfgfiles.c:cnf_line_QT_TILEWIDTH()
    /// C: cfgfiles.c:cnf_line_QT_TILEHEIGHT()
    /// C: cfgfiles.c:cnf_line_QT_FONTSIZE()
    /// C: cfgfiles.c:cnf_line_QT_COMPACT()
    fn parse_config_line(&mut self, line: &str) -> bool {
        let line = line.trim_start_matches([' ', '\t']);
        let collapsed = crate::interface::colors::collapsed(line);
        let Some((_, value)) = collapsed.split_once(['=', ':']) else {
            if !self.options.config.ignores_statement_errors {
                self.config_error("Not a config statement, missing '='");
            }
            return false;
        };
        let value = value.strip_prefix(' ').unwrap_or(value);
        let disregarded =
            |index: usize| self.options.config.disregarded_statements >> index & 1 != 0;
        if matches_name(&collapsed, "OPTIONS", 4, true) && !disregarded(0) {
            // Spaces in values count, so this has the line as it is.
            let (_, value) = line
                .split_once(['=', ':'])
                .expect("the collapsed line has a separator, so the line has one");
            return self.parse_options(value, true, true);
        }
        let in_system_config =
            self.options.instance_flags.config_file_source == ChangedBy::InSystemConfig as i32;
        let found =
            STATEMENTS
                .iter()
                .enumerate()
                .find(|&(index, &(name, shortest, system_only, _))| {
                    (in_system_config || !system_only)
                        && matches_name(&collapsed, name, shortest, true)
                        && !disregarded(index + 1)
                });
        match found {
            Some((_, (.., run))) => run(self, value),
            None => {
                if !self.options.config.ignores_unknown {
                    self.config_error("Unknown config statement");
                }
                false
            }
        }
    }

    /// Whether `line` is the start of a section, or in one that was not
    /// chosen.
    /// C: cfgfiles.c:handle_config_section()
    fn skips_section_line(&mut self, line: &str) -> bool {
        if let Some(name) = section_name(line) {
            self.options.config.current_section = None;
            if self.options.config.chosen_section.is_none() {
                self.config_error(&format!("Section \"[{name}]\" without CHOOSE"));
            } else if name.is_empty() {
                self.options.config.chosen_section = None;
            } else {
                self.options.config.current_section = Some(name.to_owned());
            }
            return true;
        }
        self.options.config.current_section.is_some()
            && self.options.config.current_section != self.options.config.chosen_section
    }

    /// Reads the lines of `text`, and calls `read_line` for each that says
    /// something: not for comments, and once for lines that a backslash joins.
    /// False if anything is wrong.
    /// C: cfgfiles.c:parse_conf_file()
    /// C: cfgfiles.c:cnf_parser_init()
    /// C: cfgfiles.c:cnf_parser_done()
    pub(crate) fn parse_config_text(
        &mut self,
        text: &str,
        read_line: fn(&mut Self, &str) -> bool,
    ) -> bool {
        self.options.forget_config_sections();
        let mut reader = LineReader {
            all_good: true,
            skips_rest: false,
            joined: None,
        };
        // C reads pieces of limited size.
        let mut rest = text;
        while !rest.is_empty() {
            let end = rest.find('\n').map_or(rest.len(), |at| at + 1);
            let end = end.min(rest.floor_char_boundary(LINE_SIZE - 1));
            let (piece, after) = rest.split_at(end);
            rest = after;
            if !self.parse_config_piece(&mut reader, piece, read_line) {
                break;
            }
        }
        self.options.forget_config_sections();
        reader.all_good
    }

    /// Reads a line, or a part of one that is too long. False to read no
    /// more.
    /// C: cfgfiles.c:parse_conf_buf()
    fn parse_config_piece(
        &mut self,
        reader: &mut LineReader,
        piece: &str,
        read_line: fn(&mut Self, &str) -> bool,
    ) -> bool {
        let line = piece.strip_suffix('\n');
        if reader.skips_rest {
            reader.skips_rest = line.is_none();
            return true;
        }
        let Some(line) = line.or((piece.len() < LINE_SIZE - 2).then_some(piece)) else {
            self.config_error("Line too long, skipping");
            reader.skips_rest = true;
            return true;
        };
        let (line, goes_on) = match line.strip_suffix('\\') {
            Some(line) => (line, true),
            None => (line, false),
        };
        let line = line.trim_end_matches([' ', '\t', '\r']);
        if !self.options.next_config_line(line) {
            reader.all_good = false;
            return false;
        }
        let line = line.trim_start_matches([' ', '\t']);
        let is_ignored = line.is_empty() || line.starts_with('#');
        let had_start = reader.joined.is_some();
        if !is_ignored {
            let joined = match reader.joined.take() {
                Some(start) => format!("{start} {line}"),
                None => line.to_owned(),
            };
            reader.joined = Some(limited(&joined, LINE_SIZE));
        }
        if goes_on || (is_ignored && !had_start) {
            return true;
        }
        let Some(line) = reader.joined.take() else {
            return true;
        };
        if self.skips_section_line(&line) {
            return true;
        }
        if matches_name(&line, "CHOOSE", 6, true) {
            match line.split_once(['=', ':']) {
                None => {
                    self.config_error("Format is CHOOSE=section1,section2,...");
                    reader.all_good = false;
                }
                Some((_, sections)) => {
                    self.options.choose_config_section(&mut self.rng, sections);
                    if self.options.config.chosen_section.is_none() {
                        self.config_error("No config section to choose");
                        reader.all_good = false;
                    }
                }
            }
            return true;
        }
        if !read_line(self, &line) {
            reader.all_good = false;
        }
        true
    }

    /// Applies configuration text, a statement per line, as a level script
    /// asks with `nh.parse_config()`.
    /// C: cfgfiles.c:parse_conf_str()
    pub(crate) fn parse_config(&mut self, text: &str) -> bool {
        self.options
            .begin_config_errors(false, "parse_conf_str", false);
        let good = self.parse_config_text(text, Self::parse_config_line);
        self.end_config_errors();
        good
    }

    /// Reads configuration file `path`, whose text is `text`. False if
    /// something in it is wrong.
    /// C: cfgfiles.c:read_config_file()
    fn read_config_text(&mut self, text: &str, source: ChangedBy) -> bool {
        self.options.forget_options_seen();
        self.options.forget_config_sections();
        self.options.instance_flags.config_file_source = source as i32;
        let good = self.parse_config_text(text, Self::parse_config_line);
        self.options.forget_options_seen();
        good
    }

    /// Reads the system's configuration file, which must be there and right.
    /// C: cfgfiles.c:assure_syscf_file()
    /// C: cfgfiles.c:fopen_sysconf()
    /// C: options.c:initoptions_init()
    /// C: options.c:initoptions()
    pub(crate) fn read_system_config(&mut self) {
        let Some(path) = self.options.system_config_file.clone() else {
            return;
        };
        // The system's file is the administrator's, so it is read with the
        // game's rights, but only by a full name: the player may have chosen
        // the directory that a relative one is in.
        let text = path.to_string_lossy();
        let bytes = if text.starts_with('/') {
            std::fs::read(&path)
        } else {
            read_as_player(&text)
        };
        let Ok(bytes) = bytes else {
            self.window.raw_print("Unable to open SYSCF_FILE.\n");
            self.end_program_with(1);
        };
        let name = path.display().to_string();
        self.options.begin_config_errors(true, &name, false);
        self.options.state.phase = OptionPhase::SystemConfig;
        self.options.config.file_name = name;
        let good = self.read_config_text(&decode_text(&bytes), ChangedBy::InSystemConfig);
        if self.end_config_errors() != 0
            && !good
            && !self.options.instance_flags.init_options_no_terminate
        {
            self.end_program_with(1);
        }
    }

    /// Finds the player's configuration file: `named`, or else the usual one,
    /// and reads it.
    /// C: cfgfiles.c:fopen_config_file()
    fn open_player_config(&mut self, named: Option<&str>) -> Option<Vec<u8>> {
        let home = environment_variable("HOME");
        if let Some(name) = named.filter(|name| !name.is_empty()) {
            let path = match (name.strip_prefix("~/"), &home) {
                (Some(rest), Some(home)) => format!("{home}/{rest}"),
                _ => name.to_owned(),
            };
            self.options.set_config_file_name(&path);
            match read_as_player(&path) {
                Ok(bytes) => return Some(bytes),
                Err(error) => {
                    let path = self.options.config.file_name.clone();
                    let code = error.raw_os_error().unwrap_or(0);
                    let text = format!("Couldn't open requested config file {path} ({code}).");
                    self.raw_print_message(&text);
                    self.window.wait_synch();
                }
            }
        }
        let default = home
            .as_ref()
            .map_or(".nethackrc".to_owned(), |home| format!("{home}/.nethackrc"));
        self.options.set_config_file_name(&default);
        let mut error = match read_as_player(&default) {
            Ok(bytes) => return Some(bytes),
            Err(error) => error,
        };
        // C looks in these places on macOS only (`__APPLE__`).
        if cfg!(target_os = "macos")
            && let Some(home) = &home
        {
            for name in ["NetHack Defaults", "NetHack Defaults.txt"] {
                let other = format!("{home}/Library/Preferences/{name}");
                if let Ok(bytes) = read_as_player(&other) {
                    self.options.set_config_file_name(&other);
                    return Some(bytes);
                }
            }
            match read_as_player(&default) {
                Ok(bytes) => return Some(bytes),
                Err(again) => error = again,
            }
        }
        if error.kind() != ErrorKind::NotFound {
            let code = error.raw_os_error().unwrap_or(0);
            let details = error.to_string();
            let details = details.split(" (os error").next().unwrap_or_default();
            self.raw_print_message(&format!(
                "Couldn't open default config file {default} {details}({code})."
            ));
            self.window.wait_synch();
        }
        None
    }

    /// Reads the player's options: from the file that the command line or the
    /// environment names, or the usual one, and then from the environment.
    /// C: cfgfiles.c:rcfile()
    pub(crate) fn read_player_config(&mut self) {
        self.options.state.phase = OptionPhase::Environment;
        let (variable, options) = ["NETHACKOPTIONS", "HACKOPTIONS"]
            .into_iter()
            .find_map(|name| {
                let value = std::env::var_os(name)?;
                let bytes = std::os::unix::ffi::OsStrExt::as_bytes(value.as_os_str());
                Some((name, Some(decode_text(bytes))))
            })
            .unwrap_or(("HACKOPTIONS", None));
        let is_file_name = options
            .as_deref()
            .is_some_and(|options| options.starts_with(['/', '\\', '@']));
        let (source, mut file, extra) =
            if let Some(file) = self.options.config.command_line_file.clone() {
                (
                    "command line",
                    Some(file),
                    options.filter(|_| !is_file_name),
                )
            } else if is_file_name {
                let name = options.unwrap_or_default();
                let name = name.strip_prefix('@').unwrap_or(&name).to_owned();
                (variable, Some(name), None)
            } else {
                ("", None, options)
            };
        self.options.state.phase = OptionPhase::ConfigFile;
        if let Some(name) = file.take_if(|name| name.len() >= BUFSZ / 2) {
            self.options.begin_config_errors(true, source, false);
            self.config_error(&format!(
                "nethackrc file name \"{name:.40}\"... too long; using default"
            ));
            self.end_config_errors();
        }
        // Lines of a file that the player names are secret: the game might be
        // allowed to read files that the player is not.
        let is_secret = file.is_some();
        let name = file.as_deref().unwrap_or_default();
        self.options.begin_config_errors(true, name, is_secret);
        if let Some(bytes) = self.open_player_config(file.as_deref()) {
            self.read_config_text(&decode_text(&bytes), ChangedBy::InConfig);
        }
        self.end_config_errors();
        if let Some(options) = extra {
            self.read_environment_options(variable, &options);
        }
        self.options.config.command_line_file = None;
    }

    /// Reads `bytes`, the contents of the usual configuration file.
    /// C: cfgfiles.c:rcfile()
    pub(super) fn read_default_config(&mut self, bytes: &[u8]) {
        self.options.state.phase = OptionPhase::ConfigFile;
        self.options.begin_config_errors(true, "", false);
        self.read_config_text(&decode_text(bytes), ChangedBy::InConfig);
        self.end_config_errors();
    }

    /// Reads `options`, the value of environment variable `variable`.
    /// C: cfgfiles.c:rcfile()
    pub(super) fn read_environment_options(&mut self, variable: &str, options: &str) {
        self.options.state.phase = OptionPhase::Environment;
        self.options.begin_config_errors(false, variable, false);
        self.parse_options(options, true, false);
        self.end_config_errors();
    }
}

impl Options {
    /// Begins to count complaints about `source`, until
    /// `end_config_errors()`.
    /// C: cfgfiles.c:config_error_init()
    pub(crate) fn begin_config_errors(&mut self, _from_file: bool, source: &str, is_secret: bool) {
        self.config.frames.push(ErrorFrame {
            line_number: 0,
            error_count: 0,
            line_shown: false,
            is_secret,
            line: String::new(),
            source: limited(source, BUFSZ),
        });
    }

    /// Notes the line that complaints are now about. False if no more lines
    /// should be read.
    /// C: cfgfiles.c:config_error_nextline()
    fn next_config_line(&mut self, line: &str) -> bool {
        let Some(frame) = self.config.frames.last_mut() else {
            return false;
        };
        if frame.error_count != 0 && frame.is_secret {
            return false;
        }
        frame.line_number += 1;
        frame.line_shown = false;
        line.clone_into(&mut frame.line);
        true
    }

    /// C: cfgfiles.c:heed_all_config_statements()
    pub(crate) fn heed_all_config_statements(&mut self) {
        self.config.disregarded_statements = 0;
    }

    /// C: cfgfiles.c:disregard_all_config_statements()
    pub(crate) fn disregard_all_config_statements(&mut self) {
        self.config.disregarded_statements = (1 << (STATEMENTS.len() + 1)) - 1;
    }

    /// C: cfgfiles.c:free_config_sections()
    fn forget_config_sections(&mut self) {
        self.config.chosen_section = None;
        self.config.current_section = None;
    }

    /// C: cfgfiles.c:set_configfile_name()
    pub(super) fn set_config_file_name(&mut self, name: &str) {
        self.config.file_name = limited(name, BUFSZ);
    }

    /// Takes one of the sections that `text` lists, at random.
    /// C: cfgfiles.c:choose_random_part()
    fn choose_config_section(&mut self, rng: &mut GameRng, text: &str) {
        let count = text.matches(',').count() as i32 + 1;
        let chosen = rng.below(count) as usize;
        let section = text
            .split(',')
            .nth(chosen)
            .filter(|section| !section.is_empty())
            .map(str::to_owned);
        self.config.chosen_section = section;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_lines_can_have_a_comment() {
        assert_eq!(section_name(" [ wizard ] # mine"), Some("wizard"));
        assert_eq!(section_name("[]"), Some(""));
        assert_eq!(section_name("[a] b"), None);
        assert_eq!(section_name("OPTIONS=[x]"), None);
    }

    #[test]
    fn numbers_are_read_as_c_writes_them() {
        assert_eq!(c_integer("0x1F junk"), 31);
        assert_eq!(c_integer("017"), 15);
        assert_eq!(c_integer("-5"), -5);
        assert_eq!(c_integer("x"), 0);
    }

    #[test]
    fn lines_go_on_after_a_backslash() {
        let mut game = Game::new(1, 1);
        game.options.begin_config_errors(false, "test", false);
        let good = game.parse_config_text(
            "# comment\nOPTIONS=!autopickup, \\\n  time\nCHOOSE=a\n[a]\nOPTIONS=showexp\n\
             [b]\nOPTIONS=!verbose\n[]\nOPTIONS=number_pad:0",
            Game::parse_config_line,
        );
        assert_eq!(game.end_config_errors(), 0);
        assert!(good && game.flags.time && game.flags.showexp);
        assert!(game.flags.verbose);
    }
}
