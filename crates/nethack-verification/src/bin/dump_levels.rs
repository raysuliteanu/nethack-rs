use std::path::Path;

use nethack_rs::dungeon::LevelAddress;
use nethack_rs::game::Game;
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

/// Builds every level of the dungeon in one game, as the C oracle's
/// all-levels driver does: level 1 as C `newgame()` makes it, then each
/// other level in dungeon order as `go_to_level()` makes a new one, without
/// arriving. Writes the levels in the C oracle's dump format and the RNG
/// trace with a `make_level` window per level, for `just level-sweep`.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "usage: dump_levels [--seed N] [--role R] [--race R] [--gender G] \
                         [--align A] OUTPUT RNG_TRACE";
    let mut args = std::env::args().skip(1).peekable();
    let options = OracleOptions::from_args(&mut args)?;
    let output = args.next().ok_or(USAGE)?;
    let mut dump = String::new();
    let rng_trace = args.next().ok_or(USAGE)?;
    let data_dir = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    // The oracle's fixed seed is C's strong seed: mklev() reseeds from it.
    let seed = Some(options.seed);

    let mut game = options.game();
    // The trace carries the same "# begin mklev" / "# end mklev" marks as
    // the C oracle's, one window per level.
    rng_trace::start(&mut game.rng);
    // C's startup before newgame(): the status line must exist for bot().
    game.init_windows();
    game.init_sound_display_windows();
    game.new_game(data_dir, false, seed)?;
    let first = LevelAddress {
        dungeon: 0,
        level: 1,
    };
    dump.push_str(&nethack_verification::level_dump::dump_game_level(
        &game, first,
    ));
    // The C driver builds the other levels when the game first asks for
    // input, then ends the run.
    game.move_loop_preamble(false);
    game.interface.input_hook = Some(Box::new(move |game: &mut Game| {
        if let Err(error) = build_other_levels(game, first, seed, dump.clone(), &output, &rng_trace)
        {
            eprintln!("dump_levels: {error}");
            std::process::exit(1);
        }
        std::process::exit(0);
    }));
    game.move_loop_core();
    Err("the game did not ask for input".into())
}

/// Builds and dumps every level but `first`, after `dump` (level 1's), and
/// writes the dump and the RNG trace.
fn build_other_levels(
    game: &mut Game,
    first: LevelAddress,
    seed: Option<u64>,
    mut dump: String,
    output: &str,
    rng_trace: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    let mut levels = Vec::new();
    for (dungeon, d) in game.topology.dungeons.iter().enumerate() {
        for level in 1..=d.level_count {
            let address = LevelAddress {
                dungeon: dungeon as i16,
                level,
            };
            // The Planes' placeholder has no level file.
            let dummy = game
                .topology
                .is_special(address)
                .is_some_and(|l| l.definition.name == "dummy");
            if address != first && !dummy {
                levels.push(address);
            }
        }
    }
    for address in levels {
        game.go_to_new_level(data_dir, address, seed)?;
        dump.push_str(&nethack_verification::level_dump::dump_game_level(
            game, address,
        ));
    }
    std::fs::write(output, dump)?;
    std::fs::write(rng_trace, rng_trace::take_text(&mut game.rng))?;
    Ok(())
}
