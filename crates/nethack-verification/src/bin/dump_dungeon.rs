use std::fmt::Write as _;
use std::path::Path;

use nethack_rs::startup::StartupOptions;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "usage: dump_dungeon [--seed N] [--role R] [--race R] [--gender G] \
                         [--align A] OUTPUT [RNG_TRACE]";
    let mut args = std::env::args().skip(1).peekable();
    // The same seed and role options as the C oracle's.
    let options = StartupOptions::from_args(&mut args)?;
    let output = args.next().ok_or(USAGE)?;
    let rng_trace = args.next();

    // The new game up to the end of init_dungeons(), as C newgame() runs it.
    let mut game = options.game();
    if rng_trace.is_some() {
        game.rng.start_trace();
    }
    game.new_game_prelude(Path::new(nethack_rs::REFERENCE_DAT_DIR), false)?;
    std::fs::write(output, game.topology.render())?;

    if let Some(path) = rng_trace {
        // Same "bound result caller" lines as the C oracle's RND() trace.
        let mut text = String::new();
        for draw in game.rng.take_trace() {
            writeln!(
                text,
                "{} {} {}:{}",
                draw.bound,
                draw.result,
                draw.caller.file(),
                draw.caller.line()
            )?;
        }
        std::fs::write(path, text)?;
    }
    Ok(())
}
