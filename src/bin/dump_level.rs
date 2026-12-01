use std::fmt::Write as _;
use std::path::Path;

use nethack_rs::dungeon::LevelAddress;
use nethack_rs::level::Level;
use nethack_rs::rng::RngStream;
use nethack_rs::startup::StartupOptions;

/// Generates level 1 with the level-generation steps ported so far and
/// writes it in the C oracle's level dump format, for `just level-compare`.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "usage: dump_level [--seed N] [--role R] [--race R] [--gender G] \
                         [--align A] OUTPUT [RNG_TRACE]";
    let mut args = std::env::args().skip(1).peekable();
    // The same seed and role options as the C oracle's.
    let options = StartupOptions::from_args(&mut args)?;
    let output = args.next().ok_or(USAGE)?;
    let rng_trace = args.next();

    // C newgame() as far as it is ported. C runs more of it before
    // mklev(), which starts by reseeding both streams from the game seed.
    let mut game = options.game();
    game.newgame(Path::new(nethack_rs::REFERENCE_DAT_DIR), false)?;
    game.rng
        .reseed_random(RngStream::Core, true, || options.seed);
    game.rng
        .reseed_random(RngStream::Display, true, || options.seed);
    if rng_trace.is_some() {
        game.rng.start_trace();
    }

    // C makelevel() for an ordinary level, as far as it is ported.
    let address = LevelAddress {
        dungeon: 0,
        level: 1,
    };
    let mut level = Level::default();
    level.make_rooms(&mut game.rng)?;
    level.generate_stairs(address, game.topology.dungeons[0].num_levels, &mut game.rng)?;
    level.makecorridors(&mut game.rng);
    std::fs::write(output, level.dump(address))?;

    if let Some(path) = rng_trace {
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
