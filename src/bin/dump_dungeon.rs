use std::fmt::Write as _;
use std::path::Path;

use nethack_rs::dungeon::DungeonTopology;
use nethack_rs::lua::LuaEngine;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "usage: dump_dungeon [--seed N] OUTPUT [RNG_TRACE]";
    let mut args = std::env::args().skip(1).peekable();
    // The seed both RNG streams start from, like the oracle's reset at the
    // start of init_dungeons().
    let mut seed = 1;
    if args.peek().is_some_and(|arg| arg == "--seed") {
        args.next();
        seed = args.next().ok_or(USAGE)?.parse()?;
    }
    let output = args.next().ok_or(USAGE)?;
    let rng_trace = args.next();

    let mut engine = LuaEngine::new(seed, seed)?;
    if rng_trace.is_some() {
        engine.rng_mut().start_trace();
    }
    engine.load_baseline_data(Path::new(nethack_rs::REFERENCE_DAT_DIR))?;
    let topology = DungeonTopology::from_lua(&mut engine, false, "Arc")?;
    std::fs::write(output, topology.render())?;

    if let Some(path) = rng_trace {
        // Same "bound result caller" lines as the C oracle's RND() trace.
        let mut text = String::new();
        for draw in engine.rng_mut().take_trace() {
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
