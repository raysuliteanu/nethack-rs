use std::fmt::Write as _;
use std::path::Path;

use nethack_rs::dungeon::DungeonTopology;
use nethack_rs::lua::LuaEngine;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let output = args
        .next()
        .ok_or("usage: dump_dungeon OUTPUT [RNG_TRACE]")?;
    let rng_trace = args.next();

    let mut engine = LuaEngine::new(1, 1)?;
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
