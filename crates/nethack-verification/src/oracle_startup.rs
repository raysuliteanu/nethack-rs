//! The C shim oracle's startup (`oracle/shim_oracle.c`): its command line and
//! defaults, the options it puts in `NETHACKOPTIONS`, its way from startup to
//! the move loop, and the supplies that a replay's hero is given before the
//! first command. It builds on the game's own [`StartupOptions`].

use nethack_rs::game::{Game, NewGameError};
use nethack_rs::rng::RngObserver;
use nethack_rs::startup::StartupOptions;
use nethack_rs::window::{HeadlessWindowPort, WindowPort};

/// The C oracle's game options. An empty role, race, gender or alignment
/// leaves that choice to `role_init()`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OracleOptions {
    /// The seed, which the oracle takes from `NETHACK_ORACLE_SEED`.
    pub seed: u64,
    /// `-u`.
    pub player_name: String,
    /// `-p`, `-r`, and the `gender` and `align` options.
    pub role: String,
    pub race: String,
    pub gender: String,
    pub alignment: String,
    /// When the game starts, from the oracle's fixed clock.
    pub birthday: i64,
    /// More `NETHACKOPTIONS` (the oracle's `NETHACK_ORACLE_OPTIONS`),
    /// comma-separated.
    pub options: String,
    /// The contents of the player's `.nethackrc`, if there is one.
    pub options_file: Option<Vec<u8>>,
    /// The oracle's `NETHACK_ORACLE_NO_MONSTERS`: `debug_mongen` from
    /// before `new_game()`, so that no monster is made.
    pub no_monsters: bool,
    /// The oracle's `NETHACK_ORACLE_SUPPLIES`: what the hero gets before the
    /// first command, separated by semicolons: things by the names that wishes
    /// use, or by what it starts with
    ///
    /// - `!`: one object of exactly that name, or `Schroedinger's Box`;
    /// - `@`: a monster next to the hero;
    /// - `*`: a tame one with a saddle;
    /// - `&`: the form that the hero takes;
    /// - `^`: a trap and `=`: terrain, next to the hero;
    /// - `~`: a number of the hero's, as in `~level=14`;
    /// - `>`: the level that the game goes to, by its name, or `invocation`.
    pub supplies: String,
    /// The oracle's `NETHACK_ORACLE_PROMPTS`: the script answers prompts
    /// and menus.
    pub prompts: bool,
    /// The oracle's `NETHACK_ORACLE_WIZARD`: `-D`.
    pub wizard: bool,
    /// The directory for the game's files; in memory if there is none.
    pub playground: Option<std::path::PathBuf>,
    /// See [`Game::dump_log_format`].
    pub dump_log_format: Option<String>,
    /// See [`Game::live_log_kinds`].
    pub live_log_kinds: i64,
}

/// The oracle's fixed clock, in seconds since the epoch (2024-03-01 12:00
/// UTC); the shim oracle's `NHRS_DEFAULT_TIME`.
pub const DEFAULT_BIRTHDAY: i64 = 1_709_294_400;

impl Default for OracleOptions {
    /// The oracle's defaults: seed 1, a lawful male human Archeologist.
    fn default() -> Self {
        Self {
            seed: 1,
            player_name: "Oracle".to_owned(),
            role: "Arc".to_owned(),
            race: "Human".to_owned(),
            gender: "male".to_owned(),
            alignment: "lawful".to_owned(),
            birthday: DEFAULT_BIRTHDAY,
            options: String::new(),
            options_file: None,
            no_monsters: false,
            supplies: String::new(),
            prompts: false,
            wizard: false,
            playground: None,
            dump_log_format: None,
            live_log_kinds: 0,
        }
    }
}

impl OracleOptions {
    /// Takes `--seed N`, `--role R`, `--race R`, `--gender G`,
    /// `--align A`, `--options O`, `--options-file F`, `--supplies S`, `--playground DIRECTORY`,
    /// `--time T` (of the whole run, in seconds since the epoch),
    /// `--dumplog FORMAT` and `--livelog KINDS` (C's `DUMPLOGFILE` and `LIVELOG`,
    /// which the replays give in place of `sysconf`),
    /// `--no-monsters`, `--wizard` and `--prompts` from the front of `args`, in
    /// any order; the rest are left for the caller.
    pub fn from_args(
        args: &mut std::iter::Peekable<impl Iterator<Item = String>>,
    ) -> Result<Self, String> {
        let mut options = Self::default();
        while let Some(flag) = args.next_if(|arg| arg.starts_with("--")) {
            if flag == "--prompts" {
                options.prompts = true;
                continue;
            }
            if flag == "--wizard" {
                options.wizard = true;
                continue;
            }
            if flag == "--no-monsters" {
                options.no_monsters = true;
                continue;
            }
            let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
            match flag.as_str() {
                "--seed" => {
                    options.seed = value
                        .parse()
                        .map_err(|error| format!("--seed {value}: {error}"))?;
                }
                "--role" => options.role = value,
                "--race" => options.race = value,
                "--gender" => options.gender = value,
                "--align" => options.alignment = value,
                "--supplies" => options.supplies = value,
                "--playground" => options.playground = Some(value.into()),
                "--livelog" => {
                    options.live_log_kinds = value
                        .parse()
                        .map_err(|error| format!("--livelog {value}: {error}"))?;
                }
                "--dumplog" => options.dump_log_format = Some(value),
                "--time" => {
                    options.birthday = value
                        .parse()
                        .map_err(|error| format!("--time {value}: {error}"))?;
                }
                "--options" => options.options = value,
                "--options-file" => {
                    let bytes = std::fs::read(&value);
                    options.options_file =
                        Some(bytes.map_err(|error| format!("--options-file {value}: {error}"))?);
                }
                _ => return Err(format!("unknown option {flag}")),
            }
        }
        Ok(options)
    }

    /// The game's startup options for these: `NETHACKOPTIONS` as the shim
    /// oracle puts it together, which always turns the tutorial off.
    pub fn startup_options(&self) -> StartupOptions {
        let mut options = "!tutorial".to_owned();
        if !self.options.is_empty() {
            options += &format!(",{}", self.options);
        }
        StartupOptions {
            seed: self.seed,
            player_name: self.player_name.clone(),
            role: self.role.clone(),
            race: self.race.clone(),
            gender: self.gender.clone(),
            alignment: self.alignment.clone(),
            birthday: self.birthday,
            options,
            options_file: self.options_file.clone(),
            no_monsters: self.no_monsters,
            wizard: self.wizard,
            playground: self.playground.clone(),
            dump_log_format: self.dump_log_format.clone(),
            live_log_kinds: self.live_log_kinds,
        }
    }

    /// The game state when C calls `new_game()`, as the oracle sets it up
    /// ([`StartupOptions::game`]).
    pub fn game(&self) -> Game {
        self.game_with_window(Box::<HeadlessWindowPort>::default(), None)
    }

    /// As [`Self::game`], with the window port that also shows mistakes in the
    /// options. As in the oracle, the player's own configuration file is not
    /// read. `rng_observer`, if given, observes the core stream from when it
    /// is seeded.
    pub fn game_with_window(
        &self,
        window: Box<dyn WindowPort>,
        rng_observer: Option<Box<dyn RngObserver>>,
    ) -> Game {
        let mut game = self
            .startup_options()
            .game_with_window(window, rng_observer);
        game.supplies.clone_from(&self.supplies);
        game
    }

    /// Goes from startup to the move loop: with the saved game of this player
    /// if there is one, or else with a new game.
    pub fn start(&self, game: &mut Game) -> Result<(), NewGameError> {
        game.init_windows();
        game.init_sound_display_windows();
        game.start_level_files();
        let resuming = game.restore_saved_game();
        if !resuming {
            // C asks the player here, through the window port; the oracle's
            // options settle every choice.
            game.window.player_selection();
            // The oracle's fixed seed is C's strong seed: mklev() reseeds from
            // it.
            game.new_game(
                std::path::Path::new(nethack_rs::REFERENCE_DAT_DIR),
                self.wizard,
                Some(self.seed),
            )?;
        }
        game.strong_seed = Some(self.seed);
        game.move_loop_preamble(resuming);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nethack_rs::role::{ROLE_NONE, alignment_from_name, race_from_name, role_from_name};

    fn parse(args: &[&str]) -> Result<(OracleOptions, Vec<String>), String> {
        let mut args = args.iter().map(|&arg| arg.to_owned()).peekable();
        let options = OracleOptions::from_args(&mut args)?;
        Ok((options, args.collect()))
    }

    #[test]
    fn options_come_before_the_other_arguments() {
        let (options, rest) =
            parse(&["--role", "Val", "--seed", "7", "--race", "", "out.txt"]).expect("valid");
        assert_eq!(options.seed, 7);
        assert_eq!(options.role, "Val");
        assert_eq!(options.race, "");
        assert_eq!(options.gender, "male");
        assert_eq!(rest, ["out.txt"]);
        assert!(parse(&["--seed"]).is_err());
        assert!(parse(&["--colour", "red"]).is_err());
        let (options, rest) =
            parse(&["--no-monsters", "--options", "pettype:none", "x"]).expect("valid");
        assert!(options.no_monsters);
        assert_eq!(options.game().preferred_pet, b'n');
        assert_eq!(rest, ["x"]);
        assert!(parse(&["--options"]).is_err());
    }

    #[test]
    fn empty_options_are_left_to_role_init() {
        let options = OracleOptions {
            role: "Val".to_owned(),
            race: String::new(),
            gender: String::new(),
            alignment: String::new(),
            ..OracleOptions::default()
        };
        let game = options.game();
        assert_eq!(game.flags.initial_role, role_from_name("Valkyrie"));
        assert_eq!(game.flags.initial_race, ROLE_NONE);
        assert_eq!(game.flags.initial_gender, ROLE_NONE);
        assert_eq!(game.flags.initial_alignment, ROLE_NONE);

        let game = OracleOptions::default().game();
        assert_eq!(game.player_name, "Oracle");
        assert_eq!(game.flags.initial_race, race_from_name("human"));
        assert_eq!((game.flags.initial_gender, game.flags.female), (0, false));
        assert_eq!(game.flags.initial_alignment, alignment_from_name("lawful"));
    }
}
