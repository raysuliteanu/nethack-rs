// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from version.c, date.c, mdlib.c, nhlua.c,
// wizcmds.c and report.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2018.
// Copyright (c) Michael Allison, 2021.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2015.
// Copyright (c) M. Stephenson, 1990, 1991.
// Copyright (c) Dean Luick, 1990.
// Copyright (c) 2018 by Pasi Kallinen
// Copyright (c) Robert Patrick Rankin, 2024.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2024
// NetHack may be freely redistributed.  See license for details.

//! Which version of the game this is, and what it was built with.
//! C: version.c
//! C: date.c
//! C: mdlib.c

use crate::command::CommandResult;
use crate::dungeon::level::COLNO;
use crate::flags::Flags;
use crate::game::Game;
use crate::interface::window::{TextAttribute, WindowKind};
use crate::program::Program;

/// The version of NetHack that the port plays as.
/// C: nomakedefs.version_string
const NUMBER: &str = "5.0.1";
/// C: VERSION_MAJOR, VERSION_MINOR, PATCHLEVEL
const PARTS: [u64; 3] = [5, 0, 1];

/// Where the source came from, if the build says.
/// C: nomakedefs.git_sha, git_branch, git_prefix
pub(super) const GIT_HASH: Option<&str> = option_env!("NETHACK_GIT_SHA");
pub(crate) const GIT_BRANCH: Option<&str> = option_env!("NETHACK_GIT_BRANCH");
const GIT_PREFIX: Option<&str> = option_env!("NETHACK_GIT_PREFIX");

/// When the program was built, from the build script.
/// C: nomakedefs.build_date
const BUILD_DATE: &str = env!("NETHACK_BUILD_DATE");

/// C: PORT_ID
const PORT: &str = if cfg!(target_os = "macos") {
    "MacOS"
} else {
    "Unix"
};

/// The bits of option `versinfo`.
/// C: VI_NUMBER, VI_NAME, VI_BRANCH
pub(crate) const SHOW_NUMBER: u32 = 1;
const SHOW_NAME: u32 = 2;
pub(crate) const SHOW_BRANCH: u32 = 4;

/// What C was built with, which this port does as well, as C's `makedefs`
/// lays it out.
/// C: build_opts[]
const BUILD_OPTIONS: &str = if cfg!(target_os = "macos") {
    include_str!("../../crates/nethack-data/src/tables/build_options_macos.txt")
} else {
    include_str!("../../crates/nethack-data/src/tables/build_options_linux.txt")
};

/// What replaces the marks in [`BUILD_OPTIONS`].
/// C: rt_opts[]
const MARKS: [(&str, &str); 3] = [
    (":PATMATCH:", "posixregex"),
    (":LUAVERSION:", "5.5.1"),
    (
        ":LUACOPYRIGHT:",
        "Lua 5.5.1  Copyright (C) 1994-2026 Lua.org, PUC-Rio",
    ),
];

/// A version as one number.
/// C macro: hack.h:FEATURE_NOTICE_VER()
const fn packed(parts: [u64; 3]) -> u64 {
    parts[0] << 24 | parts[1] << 16 | parts[2] << 8
}

/// The version in `text`, such as "5.0.0", or 0 if it is none.
/// C: version.c:get_feature_notice_ver()
pub(crate) fn feature_version(text: &str) -> u64 {
    let mut parts = text.splitn(3, '.');
    let mut numbers = [0; 3];
    for (at, number) in numbers.iter_mut().enumerate() {
        let Some(part) = parts.next() else {
            return 0;
        };
        // What follows the last number does not matter.
        let digits = part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if at < 2 && digits != part.len() {
            return 0;
        }
        *number = part[..digits].parse().unwrap_or(0);
    }
    packed(numbers)
}

/// C: version.c:get_current_feature_ver()
pub(crate) fn current_feature_version() -> u64 {
    packed(PARTS)
}

pub(crate) fn feature_version_text(version: u64) -> String {
    let part = |shift: u32| version >> shift & 0xff;
    format!("{}.{}.{}", part(24), part(16), part(8))
}

/// The name, the version and the date of the build.
/// C: mdlib.c:version_id_string()
fn version_and_date() -> String {
    format!("{PORT} NetHack Version {NUMBER} - last build {BUILD_DATE}.")
}

/// The long description of the version, with where the source came from if
/// that is known.
/// C: version.c:getversionstring()
pub(crate) fn full_version() -> String {
    let named = |name, value: Option<&str>| value.map(|value| format!("{name}{value}"));
    let origins: Vec<String> = [named("", GIT_HASH), named("prefix:", GIT_PREFIX)]
        .into_iter()
        .flatten()
        .collect();
    let text = version_and_date();
    if origins.is_empty() {
        return text;
    }
    let text = text.trim_end_matches('.');
    format!("{text} ({}).", origins.join(","))
}

/// What `--version` prints: the origin of the source on a line of its own.
/// C: version.c:early_version_info()
pub(super) fn version_lines() -> String {
    full_version().replacen(" (", "\n(", 1)
}

/// The lines about whom the game is by, at the start.
/// C: version.c:copyright_banner_line()
/// C: mdlib.c:bannerc_string()
pub fn copyright_lines() -> [String; 4] {
    [
        "NetHack, Copyright 1985-2026".to_owned(),
        "         By Stichting Mathematisch Centrum and M. Stephenson.".to_owned(),
        format!("         Version {NUMBER} {PORT}, built {BUILD_DATE}."),
        "         See license for details.".to_owned(),
    ]
}

/// What the game was built with, a line at a time, from `text`, the data
/// file that says so. The Lua version is that of the headers C was built
/// with; C no longer starts Lua to ask it.
/// C: version.c:doextversion()
/// C: version.c:insert_rtoption()
/// C: nhlua.c:get_lua_version()
fn build_option_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut is_prolog = true;
    for line in text.lines() {
        if !line.is_empty() && !line.starts_with(' ') {
            // A heading.
            lines.push(String::new());
            is_prolog = false;
        }
        if is_prolog || line.is_empty() {
            continue;
        }
        let mut line = line.to_owned();
        for (mark, text) in MARKS {
            line = line.replacen(mark, text, 1);
        }
        lines.push(line);
    }
    lines
}

impl Game {
    /// The `#versionshort` command.
    /// C: version.c:doversion()
    pub(crate) fn version_command(&mut self) -> CommandResult {
        if self.options.instance_flags.menu_requested {
            return self.build_options_command();
        }
        self.print_message(&full_version());
        CommandResult::OK
    }

    /// The `#version` command: shows what the game was built with.
    /// C: version.c:doextversion()
    pub(crate) fn build_options_command(&mut self) -> CommandResult {
        let window = self.window.create_window(WindowKind::Text);
        let version = full_version();
        let mut lines = vec![version.clone()];
        if version.len() >= COLNO
            && let Some((start, origin)) = version.rsplit_once(" (")
            && !origin.starts_with('x')
        {
            lines = vec![start.to_owned(), format!(" ({origin}")];
        }
        // C reads the file that its build made, as each installation has it
        // (Homebrew's, built with VAR_PLAYGROUND, lists a "variable
        // playground"); the port's own copy is that of the C reference build.
        let installed = crate::program::data_library::read(&self.program.data_dir, "options").ok();
        let text = installed.map_or(BUILD_OPTIONS.into(), |bytes| {
            String::from_utf8_lossy(&bytes).into_owned()
        });
        lines.extend(build_option_lines(&text));
        for line in lines {
            self.window.put_string(window, TextAttribute::NONE, &line);
        }
        self.window.display_window(window, false);
        self.destroy_window(window);
        CommandResult::OK
    }

    /// The `#wizshownhuuid` command.
    /// C: wizcmds.c:wiz_show_nhuuid()
    pub(crate) fn show_game_id_command(&mut self) -> CommandResult {
        let text = format!(
            "The NHUUID for this game is {{ {} }}.",
            self.program.game_id
        );
        self.print_message(&text);
        CommandResult::OK
    }

    /// The `#bugreport` command. C opens a form for its developers, which is
    /// not for mistakes of this port, so here it always says that it cannot.
    /// C: report.c:dobugreport()
    pub(crate) fn report_bug_command(&mut self) -> CommandResult {
        let place = self.options.system.crash_report_url.as_deref();
        let place = place
            .filter(|place| !place.is_empty())
            .unwrap_or("https://www.nethack.org/");
        let text = format!("Unable to send bug report.  Please visit {place} instead.");
        self.print_message(&text);
        CommandResult::OK
    }
}

impl Flags {
    /// What the status line shows of the version, as option `versinfo` says;
    /// with a space before if `indent`.
    /// C: version.c:status_version()
    pub(crate) fn status_version(&self, program: &Program, indent: bool) -> String {
        let shows = |bit| self.versinfo & bit != 0;
        let mut name =
            Some(program.name.as_str()).filter(|name| shows(SHOW_NAME) && !name.is_empty());
        let branch = GIT_BRANCH.filter(|_| shows(SHOW_BRANCH));
        let mut shows_number = shows(SHOW_NUMBER);
        match (name, branch) {
            (Some(program), Some(branch)) => {
                let starts = branch.get(..program.len());
                if starts.is_some_and(|start| start.eq_ignore_ascii_case(program)) {
                    name = None;
                }
            }
            (None, None) => shows_number = true,
            _ => {}
        }
        let number = shows_number.then_some(NUMBER);
        let parts: Vec<&str> = [name, branch, number].into_iter().flatten().collect();
        let start = if indent { " " } else { "" };
        format!("{start}{}", parts.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_have_three_numbers() {
        assert_eq!(feature_version("3.7.0"), packed([3, 7, 0]));
        assert_eq!(feature_version("5.0"), 0);
        assert_eq!(feature_version("5.x.0"), 0);
        assert_eq!(feature_version_text(current_feature_version()), NUMBER);
    }

    #[test]
    fn marks_in_the_options_are_replaced() {
        let text = build_option_lines(BUILD_OPTIONS).join("\n");
        assert!(text.contains("posixregex,"));
        assert!(text.contains("Lua 5.5.1  Copyright"));
        assert!(text.starts_with("\nOptions compiled into this edition:"));
    }

    /// C 5.0.1 takes the Lua version from its headers; 5.0.0 started Lua,
    /// whose `nhlib.lua` shuffles with the game's random numbers.
    #[test]
    fn version_command_draws_no_random_numbers() {
        let mut game = Game::new(1, 1);
        let mut expected = Game::new(1, 1);
        game.program.data_dir = crate::REFERENCE_DAT_DIR.into();
        game.init_windows();
        game.build_options_command();
        assert_eq!(game.rng.below(1000), expected.rng.below(1000));
    }
}
