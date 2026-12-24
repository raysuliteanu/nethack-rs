//! The field lists of the saved structs (ADR 0009) put every field where the
//! C headers do on this lane.

use std::collections::BTreeMap;

use nethack_data::support::coord::Coord;
use nethack_oracle_sys as c;
use nethack_rs::display::light::{LS_OBJECT, LightId, LightSource};
use nethack_rs::dungeon::init::{Branch, BranchType, PlacedLevel};
use nethack_rs::dungeon::level::{Bubble, Damage, Level, Room, Stairway};
use nethack_rs::dungeon::trap::Trap;
use nethack_rs::dungeon::{Dungeon, DungeonDefinition, DungeonTopology, LevelAddress, LevelFlags};
use nethack_rs::game::{Hero, MonsterVitals, ObjectId};
use nethack_rs::object::artifact::ArtifactState;
use nethack_rs::persistence::save_layout::{SavedLayout, field_offsets};
use nethack_rs::persistence::save_structs::*;
use nethack_rs::timer::{TIMER_LEVEL, Timer, TimerArg};

/// The offset of every field of C struct `name`, from the checks that bindgen
/// generates, which leave out bit-fields.
fn c_offsets(name: &str) -> BTreeMap<&'static str, usize> {
    let start = format!("[\"Offset of field: {name}::");
    c::BINDINGS_SOURCE
        .match_indices(&start)
        .map(|(at, _)| {
            let rest = &c::BINDINGS_SOURCE[at + start.len()..];
            let (field, rest) = rest.split_once('"').expect("a closing quote");
            let (check, _) = rest.split_once("usize];").expect("an offset");
            let offset = check.rsplit_once("- ").expect("an offset").1;
            (field, offset.trim().parse().expect("a number"))
        })
        .collect()
}

fn check<T: SavedLayout>(name: &str, c_size: usize, value: &mut T) {
    assert_eq!(T::SIZE, c_size, "sizeof(struct {name})");
    let offsets = field_offsets(value);
    let expected = c_offsets(name);
    assert!(!expected.is_empty(), "no offsets of struct {name}");
    for (field, offset) in expected {
        assert!(
            offsets.contains(&offset),
            "{name}.{field} is at {offset}; the list has {offsets:?}"
        );
    }
}

macro_rules! check {
    ($($c:ident: $value:expr),* $(,)?) => {
        $(check(stringify!($c), size_of::<c::$c>(), &mut $value);)*
    };
}

fn a_level() -> LevelAddress {
    LevelAddress::default()
}

#[test]
fn field_lists_match_the_c_headers() {
    let at = Coord { x: 1, y: 1 };
    check! {
        obj: nethack_rs::object::Object::default(),
        monst: nethack_rs::monster::Monster::default(),
        emin: nethack_rs::monster::MinionInfo::default(),
        epri: nethack_rs::monster::PriestInfo::default(),
        bill_x: nethack_rs::monster::BillEntry::default(),
        eshk: nethack_rs::monster::ShopkeeperInfo::default(),
        edog: nethack_rs::monster::PetMemory::default(),
        ebones: nethack_rs::monster::RemnantInfo::default(),
        egd: nethack_rs::monster::vault::GuardInfo::default(),
        fe: Timer {
            timeout: 1,
            id: 1,
            kind: TIMER_LEVEL,
            function_index: 0,
            argument: TimerArg::Location(at),
            needs_fixup: false,
        },
        ls_t: LightSource {
            position: Coord { x: 1, y: 1 },
            range: 1,
            flags: 0,
            kind: LS_OBJECT,
            id: LightId::Object(ObjectId(2)),
        },
        rm: SavedPlace::default(),
        levelflags: FlagsOfLevel(&mut Level::default()),
        mkroom: Room::ordinary(1, 2, 1, 2),
        stairway: Stairway {
            position: at,
            destination: a_level(),
            up: true,
            is_ladder: false,
            traversed: false,
        },
        dest_area: nethack_rs::level_generation::special_level::DestinationArea::default(),
        cemetery: DeadHero::default(),
        damage: Damage { when: 0, cost: 0, place: at, terrain: 0, flags: 0 },
        trap: Trap {
            position: at,
            destination: a_level(),
            launch: at,
            kind: 1,
            seen: false,
            once: false,
            made_by_hero: false,
            launch_info: [0; 4],
        },
        engr: SavedEngraving::default(),
        bubble: Bubble { top_left: Coord { x: 1, y: 1 }, dx: 0, dy: 0, bitmap: [0; 6] },
        nhrect: nethack_rs::level_generation::rooms::Rect { low_x: 0, low_y: 0, high_x: 0, high_y: 0 },
        any: SavedArgument::default(),
        spell: nethack_rs::hero::new_hero::KnownSpell::default(),
        q_score: nethack_rs::hero::role::QuestStatus::default(),
        mvitals: MonsterVitals::default(),
        fruit: nethack_rs::object::names::Fruit { name: Vec::new(), id: 1 },
        kinfo: SavedKiller::default(),
        gamelog_line: SavedLogEntry::default(),
        dungeon: Dungeon {
            index: 0,
            definition: definition(),
            entry_level: 1,
            level_count: 1,
            deepest_reached: 0,
            ledger_start: 0,
            depth_start: None,
        },
        s_level: PlacedLevel {
            definition: nethack_rs::dungeon::LevelDefinition {
                dungeon: 0,
                name: String::new(),
                bone_id: None,
                chain_level: None,
                base: 0,
                range: 0,
                random_variants: 0,
                chance: 0,
                flags: LevelFlags::default(),
            },
            address: a_level(),
            flags: LevelFlags::default(),
        },
        branch: Branch {
            id: 0,
            kind: BranchType::Stair,
            end1: a_level(),
            end2: a_level(),
            end1_up: false,
        },
        objclass: SavedObjectType {
            types: &mut nethack_rs::object::types::ObjectTypes::default(),
            index: 0,
        },
        dgn_topology: NamedPlaces(&mut DungeonTopology::default()),
        you: Hero::default(),
        context_info: nethack_rs::game::Game::new(1, 1).context.action_context,
        flag: nethack_rs::game::Game::new(1, 1).flags,
    }
    // These have only bit-fields.
    assert_eq!(ArtifactState::SIZE, size_of::<c::arti_info>());
    assert_eq!(LevelFlags::SIZE, size_of::<c::d_flags>());
    field_offsets(&mut ArtifactState::default());
    nethack_rs::dungeon::overview::check_saved_sizes(
        size_of::<c::mapseen_feat>(),
        size_of::<c::mapseen_flags>(),
        size_of::<c::mapseen_rooms>(),
    );
}

fn definition() -> DungeonDefinition {
    DungeonDefinition {
        name: String::new(),
        bone_id: None,
        proto_file: None,
        fill_level: None,
        theme_rooms: None,
        base: 0,
        range: 0,
        entry: 0,
        chance: 0,
        flags: LevelFlags::default(),
    }
}
