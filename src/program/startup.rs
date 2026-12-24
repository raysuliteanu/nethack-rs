// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from rnd.c and options.c. The Git history
// records each change and its date.
//
// Copyright (c) 2004 by Robert Patrick Rankin
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2008.
// NetHack may be freely redistributed.  See license for details.

//! The process startup before `new_game()` for a program that sets a game up
//! itself rather than from a command line: the RNG seed, and the player name
//! and role options, which go through the game's own option parser.

use crate::game::Game;
use crate::hero::role::{race_from_name, role_from_name};
use nethack_data::rng::{RngObserver, RngStream};

/// The options of a game set up before `new_game()`. An empty role, race,
/// gender or alignment leaves that choice to `role_init()`. The defaults are
/// seed 0, the clock at the epoch, no options, every choice left to
/// `role_init()` and no name, for which the game asks the player.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StartupOptions {
    /// The seed of both RNG streams.
    /// C: sys_random_seed()
    pub seed: u64,
    /// The player's name, as `-u` gives it.
    /// C: plname
    pub player_name: String,
    /// The role and race, as `-p` and `-r` give them, and the `gender` and
    /// `align` options.
    pub role: String,
    pub race: String,
    pub gender: String,
    /// C: align
    pub alignment: String,
    /// When the game starts, in seconds since the epoch; the game's clock
    /// stays there.
    /// C: ubirthday
    pub birthday: i64,
    /// More `NETHACKOPTIONS`, comma-separated.
    pub options: String,
    /// The contents of the player's `.nethackrc`, if there is one.
    pub options_file: Option<Vec<u8>>,
    /// `debug_mongen` from before `new_game()`, so that no monster is made.
    pub no_monsters: bool,
    /// Wizard mode, as `-D` asks for it.
    /// C macro: flag.h:wizard
    pub wizard: bool,
    /// The directory for the game's files; in memory if there is none.
    pub playground: Option<std::path::PathBuf>,
    /// Where the game's data files are; the current directory if none.
    pub data_directory: Option<std::path::PathBuf>,
    /// See [`Options::dump_log_format`](crate::game::Options::dump_log_format).
    pub dump_log_format: Option<String>,
    /// See [`Options::live_log_kinds`](crate::game::Options::live_log_kinds).
    pub live_log_kinds: i64,
}

impl StartupOptions {
    /// The game state when C calls `new_game()`: both RNG streams seeded
    /// from the seed and the options applied as C's command line and option
    /// parsing set them.
    /// C: rnd.c:init_random()
    /// C: options.c:set_playmode()
    #[cfg_attr(not(test), expect(dead_code, reason = "only tests call it yet"))]
    pub(crate) fn game(&self) -> Game {
        self.game_with_window(
            Box::<crate::interface::window::HeadlessWindowPort>::default(),
            None,
        )
    }

    /// As [`Self::game`], with the window port that also shows mistakes in the
    /// options. The player's own configuration file is not read; `options_file`
    /// stands in for it. `rng_observer`, if given, observes the core stream
    /// from when it is seeded.
    pub fn game_with_window(
        &self,
        window: Box<dyn crate::interface::window::WindowPort>,
        rng_observer: Option<Box<dyn RngObserver>>,
    ) -> Game {
        let mut game = Game::new(0, 0);
        if let Some(directory) = &self.data_directory {
            game.program.data_dir.clone_from(directory);
        }
        game.window = window;
        game.rng.init_random(RngStream::Core, || self.seed);
        game.rng.init_random(RngStream::Display, || self.seed);
        if let Some(observer) = rng_observer {
            game.rng.set_observer(observer);
        }
        game.init_options();
        game.options.set_config_file_name(".nethackrc");
        if let Some(bytes) = &self.options_file {
            game.read_default_config(bytes);
        }
        // The gender and alignment, then the other options.
        let gender = (!self.gender.is_empty()).then(|| format!("gender:{}", self.gender));
        let alignment = (!self.alignment.is_empty()).then(|| format!("align:{}", self.alignment));
        let options = [gender, alignment, Some(self.options.clone())]
            .into_iter()
            .flatten()
            .filter(|option| !option.is_empty())
            .collect::<Vec<_>>()
            .join(",");
        game.read_environment_options("NETHACKOPTIONS", &options);
        game.settle_options();
        game.hero_extras.player_name = if self.wizard {
            "wizard".to_owned()
        } else {
            self.player_name.clone()
        };
        game.clock.birthday = self.birthday;
        game.clock.now = self.birthday;
        // `-p` and `-r` ignore a name that matches nothing or "random".
        let role = role_from_name(&self.role);
        if role >= 0 {
            game.flags.initial_role = role;
        }
        let race = race_from_name(&self.race);
        if race >= 0 {
            game.flags.initial_race = race;
        }
        game.options.instance_flags.debug_mongen = self.no_monsters;
        game.options
            .dump_log_format
            .clone_from(&self.dump_log_format);
        game.options.live_log_kinds = self.live_log_kinds;
        if let Some(directory) = &self.playground {
            crate::program::playground::share_files_with_group();
            game.program.playground =
                crate::program::playground::Playground::directory(directory.clone());
        }
        game
    }
}
