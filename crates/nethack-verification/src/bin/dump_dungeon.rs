use std::path::Path;

use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "usage: dump_dungeon [--seed N] [--role R] [--race R] [--gender G] \
                         [--align A] OUTPUT [RNG_TRACE]";
    let mut args = std::env::args().skip(1).peekable();
    // The same seed and role options as the C oracle's.
    let options = OracleOptions::from_args(&mut args)?;
    let output = args.next().ok_or(USAGE)?;
    let rng_trace = args.next();

    // The new game up to the end of init_dungeons(), as C newgame() runs it.
    let mut game = options.game();
    if rng_trace.is_some() {
        rng_trace::start(&mut game.rng);
    }
    game.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)?;
    std::fs::write(
        output,
        nethack_verification::dungeon_dump::dump_dungeon(&game.topology),
    )?;

    if let Some(path) = rng_trace {
        // Same "bound result caller" lines as the C oracle's RND() trace,
        // without its marks.
        std::fs::write(path, rng_trace::draws_text(&rng_trace::take(&mut game.rng)))?;
    }
    Ok(())
}
