//! Levels in the text format of the C oracle's level dump
//! (`oracle/patches/0003-oracle-dump-level.patch`), for comparison.

use std::fmt::Write as _;

use nethack_data::support::coord::Coord;
use nethack_rs::dungeon::LevelAddress;
use nethack_rs::dungeon::level::{COLNO, Level, ROWNO, Terrain};
use nethack_rs::game::Game;

/// The level in the text format of the C oracle's level dump, with the
/// level's own objects.
pub fn dump_level(level: &Level, address: LevelAddress) -> String {
    let mut text = String::new();
    let mut line = |args: std::fmt::Arguments| {
        text.write_fmt(args).expect("writing to a String");
        text.push('\n');
    };
    line(format_args!("level {} {}", address.dungeon, address.level));
    for y in 0..ROWNO {
        for x in 0..COLNO {
            let cell = level
                .cell(Coord {
                    x: x as i16,
                    y: y as i16,
                })
                .expect("every map position is on the level");
            if cell.terrain == Terrain::Stone
                && cell.room_no == 0
                && cell.door_flags == 0
                && !cell.lit
                && !cell.horizontal
                && !cell.edge
            {
                continue;
            }
            line(format_args!(
                "cell {x} {y} typ={} roomno={} flags={} lit={} horizontal={} edge={}",
                cell.terrain as u8,
                cell.room_no,
                cell.door_flags,
                u8::from(cell.lit),
                u8::from(cell.horizontal),
                u8::from(cell.edge)
            ));
        }
    }
    let rooms = level.rooms.iter().enumerate().map(|room| ("room", room));
    let subrooms = level
        .subrooms
        .iter()
        .enumerate()
        .map(|room| ("subroom", room));
    for (label, (index, room)) in rooms.chain(subrooms) {
        let region_type = room.kind as u8;
        line(format_args!(
            "{label} {index} lx={} ly={} hx={} hy={} rtype={region_type} rlit={} \
             needjoining={} doorct={} fdoor={} irregular={} roomnoidx={} nsubrooms={}",
            room.low_x,
            room.low_y,
            room.high_x,
            room.high_y,
            u8::from(room.lit),
            u8::from(room.needs_joining),
            room.door_count,
            room.first_door,
            u8::from(room.irregular),
            room.index,
            room.subrooms.len()
        ));
    }
    for (index, door) in level.doors.iter().enumerate() {
        line(format_args!("door {index} {} {}", door.x, door.y));
    }
    for stairway in &level.stairs {
        line(format_args!(
            "stairs {} {} up={} ladder={} to={},{}",
            stairway.position.x,
            stairway.position.y,
            u8::from(stairway.up),
            u8::from(stairway.is_ladder),
            stairway.destination.dungeon,
            stairway.destination.level
        ));
    }
    // C walks fobj, newest object first.
    for object in level.objects.iter().rev() {
        let name = nethack_data::tables::OBJECTS[object.kind.index()]
            .name
            .unwrap_or_default();
        line(format_args!(
            "object {name} {} {}",
            object.position.x, object.position.y
        ));
    }
    text
}

/// The game's current level in the C oracle's level dump format, with the
/// floor objects from the object store, newest first like C's `fobj`.
pub fn dump_game_level(game: &Game, address: LevelAddress) -> String {
    let mut level = game.level.clone();
    level.objects.clear();
    let mut text = dump_level(&level, address);
    for object in game.objects.object_chain(game.level.floor_objects) {
        let o = game.objects.get(object);
        let name = game.catalog.object_types.types[o.kind.index()]
            .name
            .expect("every object type has a name");
        writeln!(text, "object {name} {} {}", o.position.x, o.position.y)
            .expect("writing to a String");
    }
    text
}
