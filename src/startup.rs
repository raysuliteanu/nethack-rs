//! The process startup before `new_game()`, as far as the oracle drivers
//! need it: the RNG seed and the player name and role options that the C
//! oracle (`oracle/shim_oracle.c`) passes on its command line and in
//! `NETHACKOPTIONS`. Option parsing proper is ported in Phase 11.

use crate::game::Game;
use crate::object_names::Wish;
use crate::rng::RngStream;
use crate::role::{alignment_from_name, gender_from_name, race_from_name, role_from_name};
use crate::tables::ids::{NO_MM_FLAGS, NON_PM};

/// The C oracle's game options. An empty role, race, gender or alignment
/// leaves that choice to `role_init()`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StartupOptions {
    /// C `sys_random_seed()`, which the oracle takes from
    /// `NETHACK_ORACLE_SEED`.
    pub seed: u64,
    /// `-u`.
    /// C: plname
    pub player_name: String,
    /// `-p`, `-r`, and the `gender` and `align` options.
    pub role: String,
    pub race: String,
    pub gender: String,
    /// C: align
    pub alignment: String,
    /// When the game starts (C `ubirthday`), from the oracle's fixed clock.
    pub birthday: i64,
    /// More `NETHACKOPTIONS` (the oracle's `NETHACK_ORACLE_OPTIONS`),
    /// comma-separated. Only the options the replays use are taken.
    pub options: String,
    /// The oracle's `NETHACK_ORACLE_NO_MONSTERS`: `debug_mongen` from
    /// before `new_game()`, so that no monster is made.
    pub no_monsters: bool,
    /// The oracle's `NETHACK_ORACLE_SUPPLIES`: what the hero gets before the
    /// first command, separated by semicolons: things by the names that wishes
    /// use, and with a leading `@` monsters next to the hero.
    pub supplies: String,
    /// The oracle's `NETHACK_ORACLE_PROMPTS`: the script answers prompts
    /// and menus.
    pub prompts: bool,
}

/// The oracle's fixed clock, in seconds since the epoch (2024-03-01 12:00
/// UTC); the shim oracle's `NHRS_DEFAULT_TIME`.
pub const DEFAULT_BIRTHDAY: i64 = 1_709_294_400;

impl Default for StartupOptions {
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
            no_monsters: false,
            supplies: String::new(),
            prompts: false,
        }
    }
}

impl StartupOptions {
    /// Takes `--seed N`, `--role R`, `--race R`, `--gender G`,
    /// `--align A`, `--options O`, `--supplies S`, `--no-monsters` and
    /// `--prompts` from the front of `args`, in any order; the rest are left
    /// for the caller.
    pub fn from_args(
        args: &mut std::iter::Peekable<impl Iterator<Item = String>>,
    ) -> Result<Self, String> {
        let mut options = Self::default();
        while let Some(flag) = args.next_if(|arg| arg.starts_with("--")) {
            if flag == "--prompts" {
                options.prompts = true;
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
                "--options" => {
                    options.check_options(&value)?;
                    options.options = value;
                }
                _ => return Err(format!("unknown option {flag}")),
            }
        }
        Ok(options)
    }

    /// Gives the hero of `game` what `supplies` lists; the drivers call this
    /// when the first command is asked for.
    pub fn supply(supplies: &str, game: &mut Game) {
        for name in supplies.split(';').filter(|name| !name.is_empty()) {
            if let Some(monster) = name.strip_prefix('@') {
                let species = crate::monster_type::name_to_monster(monster, None);
                if species != NON_PM {
                    let at = game.hero.position;
                    game.make_monster(Some(species), at.x, at.y, NO_MM_FLAGS);
                }
            } else if let Wish::Object(object) = game
                .read_object_name(Some(name.as_bytes()))
                .expect("a supply's name is one the port can read")
            {
                let what = game.full_object_name(object);
                game.hold_another_object(object, Some(&format!("You drop {what}.")), None);
            }
        }
    }

    /// Checks that every option in `options` is one `game()` applies.
    fn check_options(&self, options: &str) -> Result<(), String> {
        for option in options.split(',').filter(|o| !o.is_empty()) {
            match option.split_once(':') {
                Some(("pettype", "none")) => {}
                _ => return Err(format!("option {option} is not supported")),
            }
        }
        Ok(())
    }

    /// The game state when C calls `new_game()`: both RNG streams seeded
    /// from the seed (C `init_random()`) and the options applied as C's
    /// command line and option parsing set them.
    pub fn game(&self) -> Game {
        let mut game = Game::new(0, 0);
        // C's initoptions_init() sets up the commands first.
        game.reset_initial_commands();
        game.rng.init_random(RngStream::Core, || self.seed);
        game.rng.init_random(RngStream::Display, || self.seed);
        // C's initoptions_finish() adds the player's fruit, "slime mold"
        // until the port reads the fruit option, which becomes the current
        // fruit. Its check against food names does nothing then (UB-015).
        game.fruits = vec![crate::object_names::Fruit {
            name: b"slime mold".to_vec(),
            id: 1,
        }];
        game.action_context.current_fruit = 1;
        // Then it renames the slime mold, so that wishing for "fruit" gives
        // the player's fruit.
        game.object_types.types[crate::tables::ids::SLIME_MOLD as usize].name = Some("fruit");
        game.player_name.clone_from(&self.player_name);
        game.birthday = self.birthday;
        game.now = self.birthday;
        // `-p` and `-r` ignore a name that matches nothing or "random".
        let role = role_from_name(&self.role);
        if role >= 0 {
            game.flags.initial_role = role;
        }
        let race = race_from_name(&self.race);
        if race >= 0 {
            game.flags.initial_race = race;
        }
        // The `gender` and `align` options take any match; `gender` also
        // sets `female`.
        if !self.gender.is_empty() {
            game.flags.initial_gender = gender_from_name(&self.gender);
            game.flags.female = game.flags.initial_gender != 0;
        }
        if !self.alignment.is_empty() {
            game.flags.initial_alignment = alignment_from_name(&self.alignment);
        }
        // C: options.c:optfn_pettype()
        for option in self.options.split(',') {
            if option == "pettype:none" {
                game.preferred_pet = b'n';
            }
        }
        game.instance_flags.debug_mongen = self.no_monsters;
        game
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::role::ROLE_NONE;

    fn parse(args: &[&str]) -> Result<(StartupOptions, Vec<String>), String> {
        let mut args = args.iter().map(|&arg| arg.to_owned()).peekable();
        let options = StartupOptions::from_args(&mut args)?;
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
        assert!(parse(&["--options", "pettype:cat"]).is_err());
    }

    #[test]
    fn empty_options_are_left_to_role_init() {
        let options = StartupOptions {
            role: "Val".to_owned(),
            race: String::new(),
            gender: String::new(),
            alignment: String::new(),
            ..StartupOptions::default()
        };
        let game = options.game();
        assert_eq!(game.flags.initial_role, role_from_name("Valkyrie"));
        assert_eq!(game.flags.initial_race, ROLE_NONE);
        assert_eq!(game.flags.initial_gender, ROLE_NONE);
        assert_eq!(game.flags.initial_alignment, ROLE_NONE);

        let game = StartupOptions::default().game();
        assert_eq!(game.player_name, "Oracle");
        assert_eq!(game.flags.initial_race, race_from_name("human"));
        assert_eq!((game.flags.initial_gender, game.flags.female), (0, false));
        assert_eq!(game.flags.initial_alignment, alignment_from_name("lawful"));
    }
}
