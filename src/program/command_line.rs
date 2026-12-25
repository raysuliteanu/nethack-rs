// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from unixmain.c, earlyarg.c, hack.c,
// windows.c, unixtty.c, files.c, cfgfiles.c, unixunix.c, allmain.c, version.c,
// end.c and report.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) D. Cohrs, 1993.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2015.
// Copyright (c) Michael Allison, 2018.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2024
// NetHack may be freely redistributed.  See license for details.

//! How the program starts on Unix: the command line, the playground, the
//! options, who plays, and a saved or a new game.
//! C: unixmain.c
//! C: earlyarg.c

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::display::GlyphBuffer;
use crate::display::symbols::GraphicsSet;
use crate::game::Game;
use crate::hero::role::{race_from_name, role_from_name};
use crate::interface::window::WindowPort;
use crate::program::Program;
use nethack_data::tables::ObjectTypeId;

/// Where the game's files are, unless `NETHACKDIR`, `HACKDIR` or `-d` say
/// otherwise; `just install` sets it.
/// C: HACKDIR
const PLAYGROUND: &str = match option_env!("NETHACK_HACKDIR") {
    Some(directory) => directory,
    None => "/usr/games/lib/nethackdir",
};
/// The system's configuration, in the playground.
/// C: SYSCF_FILE
const SYSTEM_CONFIG: &str = "sysconf";
/// The help for the command line.
/// C: USAGEHELP
const USAGE_HELP: &str = "usagehlp";

/// The options that C reads before anything else, which can end the program.
/// C: enum earlyarg, earlyopts[]
const EARLY_OPTIONS: [(&str, usize, bool); 8] = [
    ("debug", 5, true),
    ("version", 4, true),
    ("showpaths", 8, false),
    ("dumpenums", 9, false),
    ("dumpglyphnames", 12, false),
    ("dumpmongen", 10, false),
    ("dumpweights", 11, false),
    ("bidshow", 7, false),
];

/// What the first look at the command line found.
#[derive(Debug, Default)]
struct EarlyChoices {
    /// The playground, from `-d`.
    directory: Option<String>,
    /// C: gc.cmdline_rcfile
    options_file: Option<String>,
    /// C: gc.cmdline_windowsys
    window_type: Option<String>,
    /// C: gd.deferred_showpaths
    shows_paths: bool,
}

/// Whether `argument` asks for early option `index`, as `-name` or `--name`.
/// C: earlyarg.c:argcheck()
fn asks_for(argument: &str, index: usize) -> Option<&str> {
    let (name, minimum, takes_value) = EARLY_OPTIONS[index];
    let rest = argument.strip_prefix('-')?;
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    crate::options::matches_name(rest, name, minimum, takes_value).then_some(rest)
}

/// What C's `lopt()` finds for `-name`, whose value may be the next argument:
/// the value and how many arguments it took, or `None` if it is no such
/// option.
/// C: earlyarg.c:lopt()
fn option_value(
    arguments: &[String],
    at: usize,
    name: &str,
    one_letter: bool,
    needs_value: bool,
) -> Option<(String, usize)> {
    let argument = &arguments[at];
    let full = argument.strip_prefix('-').map_or(argument.as_str(), |_| {
        let rest = &argument[1..];
        if rest.starts_with('-') && rest.len() > 2 && !rest[2..].starts_with(['=', ':']) {
            rest
        } else {
            argument.as_str()
        }
    });
    if full.as_bytes().get(1) != name.as_bytes().get(1) {
        return None;
    }
    let separator = full.find(['=', ':']);
    let length = separator.unwrap_or(full.len());
    let mut value = if (length > 2 || one_letter) && name.starts_with(&full[..length]) {
        separator.map(|at| full[at + 1..].to_owned())
    } else if one_letter && separator.is_none() {
        Some(full[2..].to_owned())
    } else {
        return None;
    };
    let mut used = 1;
    if value.as_deref().is_none_or(str::is_empty) {
        let next = arguments.get(at + 1).filter(|next| !next.starts_with('-'));
        value = match next {
            Some(next) if needs_value => {
                used = 2;
                Some(next.clone())
            }
            _ if needs_value => return None,
            _ => Some("[nothing]".to_owned()),
        };
    }
    value.map(|value| (value, used))
}

impl Game {
    /// Handles the options that are read before the others, which can end the
    /// program; takes them out of `arguments`.
    /// C: earlyarg.c:early_options()
    /// C: earlyarg.c:consume_arg()
    /// C: earlyarg.c:consume_two_args()
    fn early_options(
        &mut self,
        arguments: &mut Vec<String>,
        directory: Option<String>,
    ) -> EarlyChoices {
        let mut choices = EarlyChoices {
            directory,
            ..EarlyChoices::default()
        };
        if arguments
            .iter()
            .any(|argument| asks_for(argument, 4).is_some())
        {
            dump_glyph_names();
        }
        self.options
            .begin_config_errors(false, "command line", false);
        if arguments.get(1).is_some_and(|argument| argument == "?") {
            self.show_usage(&choices);
        }
        let mut at = 1;
        while at < arguments.len() {
            let argument = arguments[at].clone();
            let mut used = 0;
            if argument.starts_with('-') {
                let rest = argument.trim_start_matches('-');
                match rest.as_bytes().first() {
                    Some(b'b') if asks_for(&argument, 7).is_some() => {
                        println!("No crash report is available.");
                        std::process::exit(0);
                    }
                    Some(b'd') => {
                        if asks_for(&argument, 0).is_some() {
                            used = 1;
                        } else if asks_for(&argument, 3).is_some() {
                            self.dump_enums();
                        } else if asks_for(&argument, 4).is_some() {
                            dump_glyph_names();
                        } else if asks_for(&argument, 5).is_some() {
                            print!(
                                "{}",
                                crate::monster::creation::species_choice::monster_order_text(
                                    &self.catalog.monster_types
                                )
                            );
                            std::process::exit(0);
                        } else if asks_for(&argument, 6).is_some() {
                            self.dump_weights();
                        } else {
                            match option_value(arguments, at, "-directory", true, true) {
                                None => {
                                    self.fail_early("Flag -d must be followed by a directory name.")
                                }
                                Some((value, count)) if !value.starts_with('e') => {
                                    choices.directory = Some(value);
                                    used = count;
                                }
                                Some(_) => {}
                            }
                        }
                    }
                    Some(b'h' | b'?') => {
                        let help = option_value(arguments, at, "-help", false, false);
                        let question = option_value(arguments, at, "-?", true, false);
                        if help.is_some() || question.is_some() {
                            self.show_usage(&choices);
                        }
                    }
                    Some(b'n') => {
                        // A second dash is allowed, as for every long name.
                        let name = argument.strip_prefix('-').filter(|name| {
                            let bytes = name.as_bytes();
                            bytes.len() > 2 && bytes[0] == b'-' && !matches!(bytes[2], b'=' | b':')
                        });
                        let value = if name.unwrap_or(&argument) == "-no-nethackrc" {
                            Some(("/dev/null".to_owned(), 1))
                        } else {
                            let value = option_value(arguments, at, "-nethackrc", false, true);
                            if value.is_none() {
                                self.config_error(&format!("Unknown option: {argument:.60}"));
                            }
                            value
                        };
                        if let Some((file, count)) = value {
                            choices.options_file = Some(file);
                            used = count;
                        }
                    }
                    Some(b's') => {
                        if asks_for(&argument, 2).is_some() {
                            choices.shows_paths = true;
                            break;
                        }
                        let one_letter = !argument.starts_with("--");
                        if option_value(arguments, at, "-scores", one_letter, false).is_some() {
                            self.end_config_errors();
                            self.list_scores_and_end(&choices, &arguments[at..]);
                        }
                    }
                    Some(b'u') => {
                        if option_value(arguments, at, "-usage", false, false).is_some() {
                            self.show_usage(&choices);
                        }
                    }
                    Some(b'v') => {
                        if let Some(rest) = asks_for(&argument, 1) {
                            self.program.show_version(rest);
                        }
                    }
                    Some(b'w') => {
                        let value = option_value(arguments, at, "-windowtype", true, true);
                        if value.is_none() {
                            self.config_error(&format!("Unknown option: {argument:.60}"));
                        }
                        // C leaves the window type's arguments for later.
                        choices.window_type = value.map(|(value, _)| value);
                    }
                    _ => {}
                }
            }
            if used == 0 {
                at += 1;
            } else {
                arguments.drain(at..at + used);
            }
        }
        self.end_config_errors();
        choices
    }

    /// C: earlyarg.c:dump_enums()
    fn dump_enums(&self) -> ! {
        if let Some(hash) = crate::program::version::GIT_HASH {
            println!("/* NetHack Git SHA: {hash} */");
        }
        for names in nethack_data::tables::ENUM_NAMES {
            println!("enum {} = {{", names.title);
            for &(name, value, comment) in names.entries {
                let comment = if names.as_characters {
                    let shown = u8::try_from(value).ok().filter(|c| (32..=126).contains(c));
                    format!("    /* '{}' */", shown.map_or(' ', char::from))
                } else if let Some(comment) = comment {
                    format!("    /* {comment} */")
                } else {
                    String::new()
                };
                println!("    {name:<27} = {value:3},{comment}");
            }
            println!("}};");
            println!();
        }
        println!();
        std::process::exit(0);
    }

    /// Lists the weight of every monster's body and every object, by name.
    /// C: hack.c:dump_weights()
    /// C: hack.c:cmp_weights()
    fn dump_weights(&mut self) -> ! {
        let mut entries = Vec::new();
        for species in 0..nethack_data::tables::ids::NUMMONS as usize {
            if species == nethack_data::tables::ids::PM_LONG_WORM_TAIL.index() {
                continue;
            }
            let monster = self.catalog.monster_types[species];
            let name = monster.names[2].unwrap_or_default();
            let unique = monster
                .generation_flags
                .intersects(nethack_data::tables::ids::G_UNIQ);
            let named = if self
                .catalog
                .capitalized_monster_name(&mut self.program, name)
            {
                self.catalog.the(&mut self.program, name)
            } else if unique {
                name.to_owned()
            } else {
                crate::object::names::grammar::an(name)
            };
            entries.push((
                format!("{:07}the body of {named}", monster.corpse_weight),
                monster.corpse_weight,
            ));
        }
        for kind in (0..nethack_data::tables::ids::NUM_OBJECTS).map(ObjectTypeId) {
            let info = &self.catalog.object_types.types[kind.index()];
            let weight = info.weight;
            if weight == 0 || (info.name.is_none() && kind != nethack_data::tables::ids::SLIME_MOLD)
            {
                continue;
            }
            let unique = info.unique;
            self.catalog.object_types.types[kind.index()].name_known = true;
            let name = if kind == nethack_data::tables::ids::SLIME_MOLD {
                "slime mold".to_owned()
            } else {
                self.catalog.simple_type_name(&self.hero_extras, kind)
            };
            let named = if unique {
                self.catalog.the(&mut self.program, &name)
            } else {
                crate::object::names::grammar::an(&name)
            };
            entries.push((format!("{weight:07}{named}"), weight));
        }
        entries.sort();
        println!("int all_weights[] = {{");
        let count = entries.len();
        for (at, (name, weight)) in entries.iter().enumerate() {
            let comma = if at == count - 1 { " " } else { "," };
            println!("    {weight:7}{comma} /* {:<49} */", &name[7..]);
        }
        println!("}};");
        println!();
        std::process::exit(0);
    }

    /// Shows the help for the command line, and ends.
    /// C: earlyarg.c:opt_usage()
    /// C: windows.c:genl_display_file()
    fn show_usage(&mut self, choices: &EarlyChoices) -> ! {
        self.change_to_playground(choices.directory.as_deref(), true);
        match crate::program::data_library::read(&self.program.data_dir, USAGE_HELP) {
            Ok(text) => print!("{}", String::from_utf8_lossy(&text)),
            Err(_) => println!("Cannot open \"{USAGE_HELP}\"."),
        }
        std::process::exit(0);
    }

    /// Lists scores, as `-s` asks, and ends.
    /// C: earlyarg.c:scores_only()
    fn list_scores_and_end(&mut self, choices: &EarlyChoices, arguments: &[String]) -> ! {
        self.change_to_playground(choices.directory.as_deref(), false);
        self.options.instance_flags.init_options_no_terminate = true;
        self.init_options();
        self.finish_options();
        self.options.instance_flags.init_options_no_terminate = false;
        self.hero_extras.name_after_user();
        // With no game, the dungeons are loaded for their names, which the
        // list gives.
        if self.topology.dungeons.is_empty() {
            let data_dir = self.program.data_dir.clone();
            let file_code = self.hero_extras.role.file_code.unwrap_or_default();
            let _ = self.init_dungeons(&data_dir, false, file_code);
        }
        let program = self.program.name.clone();
        // What follows "-s" in the same argument is one of the list's.
        let mut wanted = arguments[1..].to_vec();
        if !arguments[0].starts_with("--") && arguments[0].len() > 2 {
            wanted.insert(0, arguments[0][2..].to_owned());
        }
        self.list_scores(&program, &wanted);
        std::process::exit(0);
    }

    /// Ends the program before the game, and says why.
    /// C: unixtty.c:error()
    fn fail_early(&mut self, why: &str) -> ! {
        println!("{why}");
        std::process::exit(1);
    }

    /// Goes to the playground, `directory` if the player gives one. With
    /// `writes`, warns if the scores can't be written there.
    /// C: unixmain.c:chdirx()
    /// C: files.c:check_recordfile()
    fn change_to_playground(&mut self, directory: Option<&str>, writes: bool) {
        // A playground that the player chooses gets none of the game's rights.
        if directory.is_some_and(|directory| directory != PLAYGROUND) {
            crate::program::unix::give_up_own_privileges();
        }
        let directory = directory.unwrap_or(PLAYGROUND);
        if let Err(error) = std::env::set_current_dir(directory) {
            eprintln!("{directory}: {}", crate::program::unix::error_text(&error));
            self.fail_early(&format!("Cannot chdir to {directory}."));
        }
        use crate::program::playground::FileKind;
        let mut playground = crate::program::playground::Playground::directory(".");
        // The game's own playground keeps the files that games change apart, if
        // it was built so.
        if directory == PLAYGROUND
            && let Some(variable) = crate::program::playground::VARIABLE_PLAYGROUND
        {
            let prefixes = playground.prefixes_mut().expect("a directory");
            prefixes.set(FileKind::Score, variable);
            if writes {
                for kind in [
                    FileKind::Level,
                    FileKind::Save,
                    FileKind::Bones,
                    FileKind::Lock,
                    FileKind::Trouble,
                ] {
                    prefixes.set(kind, variable);
                }
            }
        }
        self.program.playground = playground;
        self.program.data_dir = PathBuf::from(".");
        self.options.system_config_file = Some(PathBuf::from(SYSTEM_CONFIG));
        if writes {
            let record = self.program.playground.path("record").expect("a directory");
            let opened = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(record);
            if opened.is_err() {
                let name = self.program.playground.qualified_name("record");
                // C still handles the early options here, so the tty port's
                // wait_synch() does not wait.
                println!("Warning: cannot write scoreboard file '{name}'");
            }
        }
    }

    /// Shows where the game's files are.
    /// C: files.c:reveal_paths()
    /// C: files.c:do_deferred_showpaths()
    /// C: earlyarg.c:after_opt_showpaths()
    /// C: earlyarg.c:opt_terminate()
    /// C: cfgfiles.c:get_configfile()
    /// C: cfgfiles.c:get_default_configfile()
    fn reveal_paths(&mut self) -> ! {
        let name = if self.program.name.is_empty() {
            "NetHack"
        } else {
            &self.program.name
        };
        let possessive = crate::object::names::grammar::possessive(name);
        let prefixes_in_use = crate::program::playground::PREFIXES_IN_USE;
        // " (in sysconfdir)" and the like, where the build has prefixes.
        let place = |kind: crate::program::playground::FileKind| {
            if prefixes_in_use {
                format!(" (in {})", kind.name())
            } else {
                String::new()
            }
        };
        if let Some(hash) = crate::program::version::GIT_HASH {
            println!("NetHack Git Secure Hash: {hash}");
        }
        if prefixes_in_use {
            println!("Variable playground locations:");
            let prefixes = self.program.playground.prefixes();
            for kind in crate::program::playground::FileKind::ALL {
                let value = prefixes.get(kind).unwrap_or("not set");
                println!("    [{:<10}]=\"{value}\"", kind.name());
            }
        }
        let in_system_config = place(crate::program::playground::FileKind::SystemConfig);
        println!("{possessive} system configuration file{in_system_config}:");
        // SYSCF_FILE, which the hints file gives in full.
        println!("    \"{PLAYGROUND}/{SYSTEM_CONFIG}\"");
        let is_missing = !Path::new(SYSTEM_CONFIG).exists();
        if is_missing {
            println!("NOTE: The system configuration file above is missing or inaccessible!");
        }
        if let Ok(here) = std::env::current_dir() {
            println!("The loadable symbols file:");
            println!("    \"{}/symbols\"", here.display());
        }
        let in_data = place(crate::program::playground::FileKind::Data);
        println!("Basic data files{in_data} are collected inside:");
        println!("    \"nhdat\"");
        match self.options.dump_log_format.clone() {
            // macOS's hints file leaves DUMPLOG out, and with it this part.
            _ if !cfg!(target_os = "linux") => {}
            Some(format) if !format.is_empty() && !is_missing => {
                println!("Your end-of-game disclosure file:");
                println!(
                    "    \"{}\"",
                    self.hero_extras.dump_log_name(&self.clock, &format)
                );
            }
            _ => {
                let why = if is_missing {
                    "system configuration file is missing; no DUMPLOGFILE setting"
                } else {
                    "DUMPLOGFILE is not set in system configuration file"
                };
                println!("No end-of-game disclosure file ({why}).");
            }
        }
        let in_config = place(crate::program::playground::FileKind::Config);
        println!("Your personal configuration file{in_config}:");
        let home = crate::options::environment_variable("HOME");
        let mut file = home
            .as_ref()
            .map_or(String::new(), |home| format!("{home}/"));
        let start = file.len();
        file.push_str(".nethackrc");
        if cfg!(target_os = "macos") && home.is_some() {
            let readable = |path: &str| crate::program::unix::is_readable_by_player(path);
            if !readable(&file) {
                file.truncate(start);
                file.push_str("Library/Preferences/NetHack Defaults");
                if !readable(&file) {
                    file.push_str(".txt");
                    if !readable(&file) {
                        file.truncate(start);
                        file.push_str(".nethackrc");
                    }
                }
            }
        }
        println!("    \"{file}\"");
        println!();
        std::process::exit(0);
    }

    /// Reads the options of the command line that are left.
    /// C: unixmain.c:process_options()
    fn command_line_options(&mut self, arguments: &[String]) {
        self.options
            .begin_config_errors(false, "command line", false);
        let mut at = 1;
        let mut last_option = None;
        while at < arguments.len() && arguments[at].starts_with('-') {
            let original = arguments[at].clone();
            last_option = Some(original.clone());
            let mut argument = original.as_str();
            let bytes = argument.as_bytes();
            // A second dash is allowed for names of two or more letters.
            if bytes.len() > 3 && bytes[1] == b'-' && !matches!(bytes[3], b'=' | b':') {
                argument = &argument[1..];
            }
            let length = match argument.len() {
                n if n < 6 && argument.starts_with("-no-") => 6,
                n => n.max(4),
            };
            let prefix_of = |name: &str| {
                let part = &argument[..length.min(argument.len())];
                name.len() >= part.len() && name[..part.len()].eq_ignore_ascii_case(part)
            };
            let next_value = |at: &mut usize| {
                *at += 1;
                arguments.get(*at).cloned()
            };
            let unknown = format!("Unknown option: {original:.60}");
            match argument.as_bytes().get(1) {
                Some(b'D' | b'd') => {
                    if argument == "-D" || argument.eq_ignore_ascii_case("-debug") {
                        (self.flags.debug, self.flags.explore) = (true, false);
                    } else if prefix_of("-DECgraphics") {
                        self.load_symbol_set("DECGraphics", GraphicsSet::Primary);
                        self.display.switch_symbols(true);
                    } else {
                        self.config_error(&unknown);
                    }
                }
                Some(b'X') => (self.flags.explore, self.flags.debug) = (true, false),
                Some(b'n') => match argument {
                    "-n" | "-no-news" => self.options.instance_flags.news = false,
                    "-news" => self.options.instance_flags.news = true,
                    _ => {}
                },
                Some(b'u') => {
                    let name = if argument.len() > 2 {
                        Some(argument[2..].to_owned())
                    } else {
                        next_value(&mut at)
                    };
                    match name {
                        Some(name) => {
                            let end =
                                name.floor_char_boundary(crate::options::PLAYER_NAME_SIZE - 1);
                            self.hero_extras.player_name = name[..end].to_owned();
                            self.hero_extras.user_name_length = 0;
                        }
                        None => self.config_error("Character name expected after -u"),
                    }
                }
                Some(b'I' | b'i') => {
                    if prefix_of("-IBMgraphics") {
                        self.load_symbol_set("IBMGraphics", GraphicsSet::Primary);
                        self.load_symbol_set("RogueIBM", GraphicsSet::Rogue);
                        self.display.switch_symbols(true);
                    } else {
                        self.config_error(&unknown);
                    }
                }
                Some(b'l') => {
                    // "-loglua" logs the memory of Lua's sandbox, which this port
                    // does not count.
                    if !argument.starts_with("-loglua") {
                        self.config_error(&unknown);
                    }
                }
                Some(b'p' | b'r') => {
                    let is_role = argument.as_bytes()[1] == b'p';
                    let value = if argument.len() > 2 {
                        Some(argument[2..].to_owned())
                    } else {
                        next_value(&mut at)
                    };
                    if let Some(value) = value {
                        if is_role {
                            let role = role_from_name(&value);
                            if role >= 0 {
                                self.flags.initial_role = role;
                            }
                        } else {
                            let race = race_from_name(&value);
                            if race >= 0 {
                                self.flags.initial_race = race;
                            }
                        }
                    }
                }
                Some(b'@') => self.flags.random_all = 1,
                Some(b'-') => self.config_error(&unknown),
                _ => {
                    // "-Val" plays a Valkyrie.
                    let role = role_from_name(&original[1..]);
                    if role >= 0 {
                        self.flags.initial_role = role;
                    }
                }
            }
            at += 1;
        }
        // Upstream bug UB-111 (docs/upstream-bugs.md): bug-compatible with C,
        // which names the last option before the argument left over, not the
        // argument, and says nothing if there was none.
        if at < arguments.len()
            && let Some(last_option) = last_option
        {
            self.config_error(&format!("Unknown option: {last_option:.60}"));
        }
        self.end_config_errors();
    }

    /// Asks what to do about a game that ended in a panic.
    /// C: files.c:check_panic_save()
    /// C: unixunix.c:ask_about_panic_save()
    fn ask_about_panic_save(&mut self) {
        let name = format!("{}.e", self.program.save_file_name(&self.hero_extras));
        let compressed = format!("{name}{}", crate::program::playground::COMPRESSED_END);
        if self.program.playground.read(&compressed).is_err()
            && self.program.playground.read(&name).is_err()
        {
            return;
        }
        self.print_message("There is no regular save file but there is a panic one.");
        self.print_message("It might be recoverable with demi-divine intervention.");
        let answer = self.ask_yes_no("Start a new game instead?", "yn\x1bq", b'n', false);
        if answer != b'y' {
            self.delete_level_file(0);
            self.window.exit_windows(None);
            self.end_program_with(0);
        }
    }

    /// Plays: a saved game of the player's, or a new one.
    /// C: unixmain.c:main()
    /// C: allmain.c:moveloop()
    fn play(&mut self) -> ! {
        let mut has_chosen = false;
        loop {
            // A hero renamed while being chosen may have a saved game.
            if !self.hero_extras.player_name.is_empty() {
                self.start_level_files();
            }
            if !self.hero_extras.player_name.is_empty() && self.restore_saved_game() {
                self.announce_play_mode();
                self.move_loop_preamble(true);
                break;
            }
            let needs_lock = self.hero_extras.player_name.is_empty();
            let renamed = self.options.instance_flags.rename_in_progress;
            if !renamed || self.options.instance_flags.defer_player_name || needs_lock {
                if !std::mem::replace(&mut has_chosen, true) && !self.choose_hero() {
                    self.quit_before_game("");
                }
                if needs_lock && !self.hero_extras.player_name.is_empty() {
                    continue;
                }
                if self.options.instance_flags.rename_in_progress {
                    if self.program.numbered_lock.is_none() {
                        self.delete_level_file(0);
                        self.start_level_files();
                    }
                    self.options.instance_flags.rename_in_progress = false;
                    continue;
                }
            }
            self.ask_about_panic_save();
            if self.program.game_id.is_empty() {
                self.program.game_id = new_game_id();
            }
            let data_dir = self.program.data_dir.clone();
            let wizard = self.options.wizard_mode;
            if let Err(error) = self.new_game(&data_dir, wizard, Some(0)) {
                panic!("{error}");
            }
            self.announce_play_mode();
            self.move_loop_preamble(false);
            self.offer_tutorial();
            break;
        }
        // The one option that waited for the tutorial.
        self.read_player_config_for(crate::options::OptionId::MentionDecor);
        loop {
            self.move_loop_core();
        }
    }
}

impl Program {
    /// Prints the version, or with `:dump` what save files have to match.
    /// C: earlyarg.c:argcheck()
    /// C: version.c:early_version_info()
    /// C: version.c:dump_version_info()
    /// C: unixmain.c:port_insert_pastebuf()
    fn show_version(&self, argument: &str) -> ! {
        let extra = argument.split_once([':', '=']).map(|(_, extra)| extra);
        let matches = |name: &str, length| {
            extra.is_some_and(|extra| crate::options::matches_name(extra, name, length, false))
        };
        let copies = matches("copy", 4);
        if matches("dump", 4) {
            let name = &self.name;
            let name = &name[name.len().saturating_sub(33)..];
            let (number, features, sanity) = crate::persistence::save_header::version_numbers();
            // C prints the numbers as they are, with eight digits at least.
            println!("{name:<12.33} {number:08x} {features:08x} {sanity:08x}");
        } else if extra.is_some() && !copies && !matches("show", 4) {
            let dashes = if argument.starts_with('-') { "-" } else { "" };
            println!(
                "-{dashes}version can only be extended with -{dashes}version:copy or :dump or :show.\n"
            );
        } else {
            let text = crate::program::version::version_lines();
            println!("{text}");
            if copies {
                copy_to_paste_buffer(&text);
            }
        }
        std::process::exit(0);
    }
}

/// A random UUID for a new game, which its save and bones carry; written as
/// each system's library writes it.
/// C: unixmain.c:get_nhuuid()
fn new_game_id() -> String {
    let mut bytes = [0u8; 16];
    for (at, byte) in nethack_data::rng::system_seed()
        .to_le_bytes()
        .into_iter()
        .chain(nethack_data::rng::system_seed().to_le_bytes())
        .enumerate()
    {
        bytes[at] = byte;
    }
    // Version 4, the random kind, of the variant that RFC 4122 describes.
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    let text = format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    );
    if cfg!(target_os = "macos") {
        text.to_ascii_uppercase()
    } else {
        text
    }
}

/// Lists every glyph that has a name, with its number, and ends the program.
/// C: earlyarg.c:dump_glyphnames()
fn dump_glyph_names() -> ! {
    print!(
        "{}",
        crate::display::glyph_customization::all_glyph_names(super::version::GIT_HASH)
    );
    std::process::exit(0);
}

/// Puts `text` where the system keeps what is copied, for bug reports.
/// C: unixmain.c:port_insert_pastebuf()
fn copy_to_paste_buffer(text: &str) {
    if !cfg!(target_os = "macos") {
        println!("Paste buffer copy is not available.\n");
        return;
    }
    let text = text.strip_suffix('\n').unwrap_or(text);
    // The player's rights, not the game's, start the program.
    let started = crate::program::unix::with_player_rights(|| {
        std::process::Command::new("/usr/bin/pbcopy")
            .stdin(std::process::Stdio::piped())
            .spawn()
    });
    let copied = started.and_then(|mut child| {
        if let Some(input) = child.stdin.as_mut() {
            std::io::Write::write_all(input, text.as_bytes())?;
        }
        child.wait().map(|_| ())
    });
    if let Err(error) = copied {
        let code = error.raw_os_error().unwrap_or(0);
        let text = crate::program::unix::error_text(&error);
        println!("Unable to start pbcopy: {text} ({code})\n");
    }
}

/// Runs the game with the command line `arguments`, and does not return.
/// The game's windows are those of the port that `make_port` makes for the
/// map it is given.
/// C: unixmain.c:main()
/// C: allmain.c:early_init()
pub fn run(
    mut arguments: Vec<String>,
    make_port: impl FnOnce(Rc<RefCell<GlyphBuffer>>) -> Box<dyn WindowPort>,
) -> ! {
    let map = Default::default();
    let mut game = Game::new(0, 0);
    game.display.glyph_buffer = std::rc::Rc::clone(&map);
    game.window = make_port(map);
    game.program.name = arguments.first().cloned().unwrap_or_default();
    crate::program::playground::share_files_with_group();
    game.interface.end_hook = Some(Box::new(|game: &mut Game| {
        std::process::exit(game.program.exit_status);
    }));
    game.interface.input_hook = Some(Box::new(|game: &mut Game| {
        game.clock.now = nethack_data::support::calendar::current_time();
    }));
    game.clock.now = nethack_data::support::calendar::current_time();
    game.clock.birthday = game.clock.now;
    let directory = ["NETHACKDIR", "HACKDIR"]
        .into_iter()
        .find_map(crate::options::environment_variable);
    game.window.set_reading_early_options(true);
    let choices = game.early_options(&mut arguments, directory);
    game.change_to_playground(choices.directory.as_deref(), true);
    game.window.set_reading_early_options(false);
    if choices.shows_paths {
        game.options.instance_flags.init_options_no_terminate = true;
        game.init_options();
        game.reveal_paths();
    }
    game.options.state.command_line_window_type = choices.window_type;
    game.options.config.command_line_file = choices.options_file;
    // The random numbers are seeded first: options can use them.
    game.rng.uses_system_seeds = true;
    game.rng.init_random(
        nethack_data::rng::RngStream::Core,
        nethack_data::rng::system_seed,
    );
    game.rng.init_random(
        nethack_data::rng::RngStream::Display,
        nethack_data::rng::system_seed,
    );
    crate::program::unix::check_linux_console();
    game.init_options();
    game.finish_options();
    let has_colors = game.window.has_colors();
    game.options.start_linux_console(has_colors);
    if game.hero_extras.name_after_user() {
        game.hero_extras.user_name_length = game.hero_extras.player_name.len();
    }
    game.command_line_options(&arguments);
    game.init_windows();
    if cfg!(target_os = "linux") {
        game.program.get_mail_status();
    }
    game.set_play_mode();
    let length = game.hero_extras.user_name_length;
    game.player_name_suffix_after(length);
    if game.options.wizard_mode {
        // Files are named after the hero, not by letter.
        game.options.system.max_players = 0;
    }
    game.init_sound_display_windows();
    // A failure of the port ends the game as C's panic() does. Rust's own
    // report would land on the game's screen, so it waits for that.
    std::panic::set_hook(Box::new(|failure| {
        let text = failure
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| failure.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let place = failure
            .location()
            .map(ToString::to_string)
            .unwrap_or_default();
        let trace = format!(
            "{text} at {place}\n{}",
            std::backtrace::Backtrace::force_capture()
        );
        *FAILURE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((text, trace));
    }));
    let Err(_) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| game.play()));
    let (text, trace) = FAILURE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
        .unwrap_or_default();
    game.fail(&text, &trace);
}

/// What the port's failure said, and where in the port it was.
static FAILURE: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

impl Game {
    /// Ends the program because it has failed, saving the game for the player
    /// to send in, as an error save file.
    /// C: end.c:panic()
    /// C: end.c:NH_abort()
    /// C: report.c:NH_panictrace_libc()
    fn fail(&mut self, text: &str, trace: &str) -> ! {
        if std::mem::replace(&mut self.program.state.failing, true) {
            std::process::abort();
        }
        self.interface.status_lines.disabled = true;
        if self.options.instance_flags.window_initialized {
            self.window.raw_print("\r\nOops...");
            self.window.wait_synch();
            self.window.exit_windows(None);
            self.options.instance_flags.window_initialized = false;
        }
        let state = &self.program.state;
        println!(
            "{}",
            if state.game_over {
                "Postgame wrapup disrupted."
            } else if !state.something_worth_saving {
                "Program initialization has failed."
            } else {
                "Suddenly, the dungeon collapses."
            }
        );
        if !self.options.wizard_mode {
            let rebuild = if self.program.state.something_worth_saving {
                "\nand it may be possible to rebuild."
            } else {
                "."
            };
            if let Some(support) = &self.options.system.support {
                println!("To report this error, {support}{rebuild}");
            } else if let Some(wizards) = self.options.system.formatted_wizards.clone() {
                println!("To report this error, contact {wizards}{rebuild}");
            } else {
                println!("Report error to \"wizard\"{rebuild}");
            }
        }
        if self.program.state.something_worth_saving
            && self.options.instance_flags.debug_fuzzer == 0
        {
            self.program.state.error_save = true;
            if self.save_game()
                && let Some(recover) = self.options.system.recover.clone()
            {
                println!("{recover}");
            }
        }
        println!("{text}");
        self.log_trouble("panic", text);
        // C's sysconf asks for a trace by PANICTRACE_LIBC; the port's trace is
        // its own.
        println!("  Generating more information you may report:\n");
        println!("{trace}");
        std::process::abort();
    }
}
