//! The dungeon in the text format of the C oracle's dungeon dump, for
//! comparison.

use std::fmt::Write as _;

use nethack_rs::dungeon::init::{BranchType, LEVEL_NAMES};
use nethack_rs::dungeon::{Alignment, DungeonTopology};

/// Stable text representation used by the C/Rust differential test.
pub fn dump_dungeon(topology: &DungeonTopology) -> String {
    let mut output = String::new();
    for dungeon in &topology.dungeons {
        writeln!(
            output,
            "D {} {} {} {} {} {}",
            dungeon.index,
            dungeon.level_count,
            dungeon.entry_level,
            dungeon
                .depth_start
                .expect("all dungeon depths are resolved"),
            dungeon.ledger_start,
            dungeon.deepest_reached
        )
        .expect("writing to a string cannot fail");
    }
    for level in &topology.special_levels {
        writeln!(
            output,
            "L {} {} {} {} {} {} {} {} {} {} {} {}",
            level.definition.name,
            level.address.dungeon,
            level.address.level,
            level.definition.bone_id.map_or(0, |bone| bone as u32),
            alignment_code(level.flags.alignment),
            level.definition.random_variants,
            u8::from(level.flags.town),
            u8::from(level.flags.hellish),
            u8::from(level.flags.maze_like),
            u8::from(level.flags.rogue_like),
            u8::from(level.flags.unconnected),
            0
        )
        .expect("writing to a string cannot fail");
    }
    for branch in &topology.connections {
        writeln!(
            output,
            "B {} {} {} {} {} {} {}",
            branch.id,
            branch_type_code(branch.kind),
            branch.end1.dungeon,
            branch.end1.level,
            branch.end2.dungeon,
            branch.end2.level,
            u8::from(branch.end1_up)
        )
        .expect("writing to a string cannot fail");
    }
    writeln!(output, "T {}", topology.castle_tune).expect("writing to a string cannot fail");
    writeln!(
        output,
        "Q {} {} {} {} {}",
        topology.special_dungeons.quest,
        topology.special_dungeons.sokoban,
        topology.special_dungeons.mines,
        topology.special_dungeons.tower,
        topology.special_dungeons.tutorial
    )
    .expect("writing to a string cannot fail");
    for name in LEVEL_NAMES {
        if let Some(address) = topology.named_levels.get(name) {
            writeln!(output, "N {name} {} {}", address.dungeon, address.level)
                .expect("writing to a string cannot fail");
        }
    }
    output
}

fn branch_type_code(kind: BranchType) -> u8 {
    match kind {
        BranchType::Stair => 0,
        BranchType::NoEnd1 => 1,
        BranchType::NoEnd2 => 2,
        BranchType::Portal => 3,
    }
}

fn alignment_code(alignment: Option<Alignment>) -> u8 {
    match alignment.unwrap_or(Alignment::Unaligned) {
        Alignment::Unaligned => 0,
        Alignment::Chaotic => 1,
        Alignment::Neutral => 2,
        Alignment::Lawful => 4,
    }
}
