use std::path::Path;

use nethack_rs::dungeon::DungeonTopology;
use nethack_rs::lua::LuaEngine;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = std::env::args()
        .nth(1)
        .ok_or("usage: dump_dungeon OUTPUT")?;
    let mut engine = LuaEngine::new(1, 1)?;
    engine.load_baseline_data(Path::new("target/reference/NetHack-5.0.0/dat"))?;
    let topology = DungeonTopology::from_lua(&mut engine, false, "Arc")?;
    std::fs::write(output, topology.render())?;
    Ok(())
}
