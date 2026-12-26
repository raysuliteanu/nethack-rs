// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from sfstruct.c. The Git history records
// each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2025.
// NetHack may be freely redistributed.  See license for details.

//! The fields of the C structs that save, bones and level files hold, each
//! listed once, in C's order ([`crate::persistence::save_layout`]).
//! C: sfstruct.c

use crate::action::engrave::Engraving;
use crate::action_context::{
    AchievementTracking, ActionContext, BookInfo, DigInfo, EngraveInfo, Lifelists, MealInfo,
    NovelTracking, ObjectSplit, PolearmInfo, TakeoffInfo, TinInfo, TributeInfo, WarningTypeInfo,
};
use crate::display::light::{LS_MONSTER, LS_OBJECT, LightId, LightSource};
use crate::dungeon::init::{Branch, BranchType, PlacedLevel};
use crate::dungeon::level::{
    Bubble, Cell, Damage, Level, MapMemory, Room, RoomKind, Stairway, Terrain,
};
use crate::dungeon::trap::{TRAP_C_SIZE, Trap};
use crate::dungeon::{Alignment, Dungeon, LevelAddress, LevelFlags};
use crate::flags::{Flags, ParanoidConfirmations};
use crate::game::{
    Hero, HeroAlignment, HeroEvents, HeroSpecialItems, MonsterId, MonsterVitals, ObjectId,
};
use crate::hero::attributes::{Attributes, Property};
use crate::hero::ball_and_chain::BallOrder;
use crate::hero::new_hero::{KnownSpell, RoleplayOptions, Skill};
use crate::hero::role::QuestStatus;
use crate::level_generation::rooms::Rect;
use crate::level_generation::special_level::DestinationArea;
use crate::monster::pet::Conduct;
use crate::monster::vault::{CorridorSpot, GoldCrime, GuardInfo, MAX_CORRIDOR};
use crate::monster::{
    BILLSZ, BillEntry, BillState, EPRI_C_SIZE, ESHK_C_SIZE, MONST_C_SIZE, MinionInfo, Monster,
    PetMemory, PriestInfo, RemnantInfo, ShopkeeperInfo,
};
use crate::object::artifact::ArtifactState;
use crate::object::names::Fruit;
use crate::object::types::{ObjectTypes, QuotedPrices};
use crate::object::{OBJ_C_SIZE, Object};
use crate::persistence::save_layout::{LayoutFields, SavedLayout};
use crate::timer::{TIMER_GLOBAL, TIMER_LEVEL, TIMER_MONSTER, TIMER_OBJECT, Timer, TimerArg};
use nethack_data::support::coord::Coord;
use nethack_data::tables::MonsterFlags2;
use nethack_data::tables::MonsterStrategy;
use nethack_data::tables::SpeciesStatus;
use nethack_data::tables::WornSlots;

/// The hero's monster id.
/// C: gy.youmonst.m_id
const HERO_MONSTER_ID: u32 = 1;

/// What `Object::contents` and its like hold between reading a struct and
/// reading what its pointer promises: something follows.
const FOLLOWS: u32 = 0;

/// Lists fields by the [`LayoutFields`] method that places each.
macro_rules! list {
    ($f:ident, $s:ident; $($method:ident: $($($field:ident).+),+;)*) => {
        $($($f.$method(&mut $s.$($field).+);)+)*
    };
}

/// A field that C keeps in another number type than the port does.
macro_rules! converted {
    ($f:ident.$method:ident($place:expr) as $type:ty) => {{
        let mut value = $place as $type;
        $f.$method(&mut value);
        $place = value as _;
    }};
}

/// A link that is kept as an id, of which a file only tells whether it is
/// there.
fn link<T: Copy>(f: &mut LayoutFields<'_>, value: &mut Option<T>, follows: T) {
    let mut set = value.is_some();
    f.pointer(&mut set);
    if f.reading() {
        *value = set.then_some(follows);
    }
}

/// Worn slots, kept as C's `long` with every bit.
fn worn_slots(f: &mut LayoutFields<'_>, value: &mut WornSlots) {
    let mut bits = value.bits();
    f.i64(&mut bits);
    *value = WornSlots::from_bits_retain(bits);
}

fn terrain(f: &mut LayoutFields<'_>, value: &mut Terrain) {
    let mut code = *value as i8;
    f.i8(&mut code);
    match u8::try_from(code).ok().and_then(Terrain::from_c) {
        Some(terrain) => *value = terrain,
        None => f.fail("kind of terrain"),
    }
}

impl SavedLayout for Object {
    const SIZE: usize = OBJ_C_SIZE;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.unused_pointer(); // nobj
        f.unused_pointer(); // v: where it is
        link(f, &mut self.contents, ObjectId(FOLLOWS));
        list!(f, self; u32: id; i16: position.x, position.y;);
        f.i16(&mut self.kind.0);
        list!(f, self;
            u32: weight; i64: quantity;
            i8: special, class, inventory_letter, artifact, location;
            i16: timer_count;
            bit: cursed, blessed, unpaid, no_charge;
        );
        f.small_bits(3, &mut self.recharge_count);
        list!(f, self;
            bit: lit, known, description_known, buc_known, erosion_proof_known,
                contents_known, lock_known, trap_known, no_merge;
        );
        f.small_bits(2, &mut self.erosion);
        f.small_bits(2, &mut self.corrosion);
        list!(f, self;
            bit: erosion_proof, locked, lock_broken, trapped, globby, greased, in_use,
                bypass, previously_picked_up, ghostly;
        );
        f.small_bits(3, &mut self.how_lost);
        list!(f, self;
            bit: named_how; i32: corpse_species, use_count; u32: nutrition_left;
            i64: age;
        );
        worn_slots(f, &mut self.worn_mask);
        list!(f, self;
            u32: lua_reference_count; i16: migrating_from_dungeon, migrating_from_level;
        );
        let mut extended = self.extensions.is_some();
        f.pointer(&mut extended);
        if f.reading() {
            self.extensions = extended.then(Default::default);
        }
    }
}

impl SavedLayout for Monster {
    const SIZE: usize = MONST_C_SIZE;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.unused_pointer(); // nmon
        f.unused_pointer(); // data
        list!(f, self; u32: id;);
        f.i16(&mut self.species_index.0);
        f.i16(&mut self.shapeshifter_species.0);
        list!(f, self;
            i16: movement; u8: level;
            i8: alignment; i16: position.x, position.y, believed_hero_position.x, believed_hero_position.y;
        );
        for place in &mut self.track {
            f.coord(place);
        }
        list!(f, self;
            i32: hit_points, max_hit_points; u32: appearance; u8: appearance_type;
            i8: tameness; u16: intrinsics, extrinsics; u64: seen_resistances;
            i32: special_attack_timeout;
            bit: female, invisible, invisibility_blocked, permanently_invisible, cancelled,
                buried, undetected, can_see;
        );
        f.small_bits(2, &mut self.speed);
        f.small_bits(2, &mut self.permanent_speed);
        list!(f, self; bit: revived, cloned, deserves_retaliation, fleeing;);
        f.small_bits(7, &mut self.flee_timeout);
        f.bit(&mut self.sleeping);
        f.small_bits(7, &mut self.blinded_timeout);
        f.bit(&mut self.stunned);
        f.small_bits(7, &mut self.frozen_timeout);
        list!(f, self;
            bit: can_move, confused, peaceful, trapped, leashed, is_shopkeeper, is_minion,
                is_guard, is_priest, is_wizard;
        );
        f.small_bits(5, &mut self.worm_number);
        list!(f, self;
            bit: temporarily_lit, ever_seen, spotted, wand_experienced,
                made_by_level_generation, timed_sleep;
        );
        let mut strategy = self.strategy.bits();
        f.u64(&mut strategy);
        self.strategy = MonsterStrategy::from_bits_retain(strategy);
        list!(f, self;
            coord: goal;
            i64: traps_seen, last_move, state, migration_flags, spare1;
        );
        link(f, &mut self.inventory, ObjectId(FOLLOWS));
        link(f, &mut self.weapon, ObjectId(FOLLOWS));
        worn_slots(f, &mut self.worn_mask);
        list!(f, self; i16: weapon_check; i32: eating_timeout;);
        let mut extended = self.extensions.is_some();
        f.pointer(&mut extended);
        if f.reading() {
            self.extensions = extended.then(Default::default);
        }
    }
}

impl SavedLayout for MinionInfo {
    const SIZE: usize = 8;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; u32: owner_id; i8: alignment; bool: renegade;);
    }
}

impl SavedLayout for PriestInfo {
    const SIZE: usize = EPRI_C_SIZE;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            u32: owner_id; i8: shrine_alignment, shrine_room; coord: shrine_position;
            level_address: shrine_level; u32: cheapskate_count;
            i64: intone_time, enter_time, hostile_time, peaceful_time;
        );
    }
}

impl SavedLayout for BillEntry {
    const SIZE: usize = crate::monster::BILL_X_C_SIZE;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; u32: object_id; bool: used_up; i64: price, quantity;);
    }
}

/// The `bill_p` of a shopkeeper who was away when the hero came in.
const AWAY: i64 = -1000;

impl SavedLayout for ShopkeeperInfo {
    const SIZE: usize = ESHK_C_SIZE;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            u32: owner_id; i64: robbed, credit, debit, loan; i32: shop_type; i8: shop_room;
        );
        f.unused(1, 1);
        list!(f, self;
            bool: following, surcharge, dismiss_kops; coord: usual_position, door;
            level_address: shop_level; i32: bill_count;
        );
        debug_assert_eq!(self.bill.len(), BILLSZ);
        for entry in self.bill.iter_mut() {
            f.nested(8, entry);
        }
        // Of this pointer, one value means something: that he was away.
        let mut bill = match self.bill_state {
            BillState::None => 0,
            BillState::Active => 1,
            BillState::Away => AWAY,
        };
        f.pointer_value(&mut bill);
        self.bill_state = match bill {
            0 => BillState::None,
            AWAY => BillState::Away,
            _ => BillState::Active,
        };
        list!(f, self; i64: break_turn; bool: peaceful_at_break; i32: visit_count;);
        f.text(32, &mut self.customer);
        f.text(32, &mut self.name);
    }
}

impl SavedLayout for PetMemory {
    const SIZE: usize = 64;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            u32: owner_id; i64: drop_time; u32: drop_distance; i32: training;
            i64: whistle_time, hungry_time; coord: previous_goal;
            i32: abuse, revivals, max_hit_points_penalty; bit: killed_by_hero;
        );
    }
}

impl SavedLayout for RemnantInfo {
    const SIZE: usize = 28;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; u32: owner_id; u8: role, race;);
        f.nested(4, &mut self.alignment);
        list!(f, self;
            u8: death_level; i8: luck;
        );
        f.i16(&mut self.species.0);
        list!(f, self; bit: female, demigod, crowned;);
    }
}

impl SavedLayout for CorridorSpot {
    const SIZE: usize = 6;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.coord(&mut self.position);
        terrain(f, &mut self.terrain);
        f.u8(&mut self.flags);
    }
}

impl SavedLayout for GuardInfo {
    const SIZE: usize = 640;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.u32(&mut self.owner_id);
        let mut counts =
            [self.corridor_start, self.corridor.len(), self.vault_room].map(|n| n as i32);
        for n in &mut counts {
            f.i32(n);
        }
        list!(f, self; coord: goal, last_position; level_address: level;);
        converted!(f.i8(self.warnings) as i8);
        converted!(f.i8(self.gold_demands) as i8);
        f.bit(&mut self.done);
        let mut witness = match self.witness {
            None => 0,
            Some(GoldCrime::Eaten) => 1,
            Some(GoldCrime::Destroyed) => 2,
        };
        f.bits(2, &mut witness);
        self.witness = match witness {
            0 => None,
            1 => Some(GoldCrime::Eaten),
            _ => Some(GoldCrime::Destroyed),
        };
        f.unused_bits(5);
        let unused = CorridorSpot {
            position: Coord { x: 0, y: 0 },
            terrain: Terrain::Stone,
            flags: 0,
        };
        self.corridor.resize(MAX_CORRIDOR, unused);
        for spot in &mut self.corridor {
            f.nested(2, spot);
        }
        match counts.map(usize::try_from) {
            [Ok(start), Ok(end), Ok(room)] if end <= MAX_CORRIDOR => {
                self.corridor_start = start;
                self.corridor.truncate(end);
                self.vault_room = room;
            }
            _ => f.fail("guard's corridor"),
        }
    }
}

impl SavedLayout for Timer {
    const SIZE: usize = 48;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.unused_pointer(); // next
        list!(f, self; i64: timeout; u64: id; i16: kind, function_index;);
        // Objects and monsters are written as their ids.
        let mut argument = match self.argument {
            TimerArg::Object(ObjectId(id)) | TimerArg::Monster(MonsterId(id)) => i64::from(id),
            TimerArg::Location(at) => i64::from(at.x) << 16 | i64::from(at.y),
            TimerArg::Global(value) => value,
        };
        f.i64(&mut argument);
        match self.kind {
            TIMER_OBJECT => self.argument = TimerArg::Object(ObjectId(argument as u32)),
            TIMER_MONSTER => self.argument = TimerArg::Monster(MonsterId(argument as u32)),
            TIMER_LEVEL => {
                self.argument = TimerArg::Location(Coord {
                    x: (argument >> 16) as i16,
                    y: argument as i16,
                });
            }
            TIMER_GLOBAL => self.argument = TimerArg::Global(argument),
            _ => f.fail("kind of timer"),
        }
        f.bit(&mut matches!(self.kind, TIMER_OBJECT | TIMER_MONSTER));
    }
}

/// C: LSF_NEEDS_FIXUP
const LIGHT_HAS_ID: i16 = 0x2;

impl SavedLayout for LightSource {
    const SIZE: usize = 32;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.unused_pointer(); // next
        list!(f, self; i16: position.x, position.y, range;);
        let mut flags = self.flags | LIGHT_HAS_ID;
        f.i16(&mut flags);
        self.flags = flags & !LIGHT_HAS_ID;
        f.i16(&mut self.kind);
        let mut id = match self.id {
            LightId::Object(ObjectId(id)) | LightId::Monster(MonsterId(id)) => id,
            LightId::Hero => HERO_MONSTER_ID,
            LightId::Flash => 0,
        };
        let mut wide = u64::from(id);
        f.u64(&mut wide);
        id = wide as u32;
        self.id = match self.kind {
            LS_OBJECT => LightId::Object(ObjectId(id)),
            LS_MONSTER if id == HERO_MONSTER_ID => LightId::Hero,
            LS_MONSTER => LightId::Monster(MonsterId(id)),
            _ => return f.fail("kind of light source"),
        };
    }
}

/// What a file holds for one place of the map.
/// C: struct rm
#[derive(Clone, Copy, Debug, Default)]
pub struct SavedPlace {
    pub(crate) cell: Cell,
    pub(crate) memory: MapMemory,
}

impl SavedLayout for SavedPlace {
    const SIZE: usize = 8;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.i32(&mut self.memory.glyph);
        terrain(f, &mut self.cell.terrain);
        f.u8(&mut self.memory.seen_angles);
        f.small_bits(5, &mut self.cell.door_flags);
        list!(f, self; bit: cell.horizontal, cell.lit, memory.was_lit;);
        f.small_bits(6, &mut self.cell.room_no);
        list!(f, self; bit: cell.edge, cell.can_dig;);
    }
}

/// A level's own flags.
/// C: struct levelflags
pub struct FlagsOfLevel<'a>(pub &'a mut Level);

impl SavedLayout for FlagsOfLevel<'_> {
    const SIZE: usize = 16;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        let level = &mut *self.0;
        list!(f, level;
            u8: fountain_count, sink_count;
            bit: has_shop, has_vault, has_zoo, has_court, has_morgue, has_beehive,
                has_barracks, has_temple, has_swamp, no_teleport, hard_floor,
                no_magic_mapping, hero_memory, short_sighted, graveyard, sokoban_rules,
                is_maze, is_cavernous, arboreal, has_town, wizard_bones, corridor_maze,
                random_monster_generation, death_drops, no_auto_search, fumaroles, stormy;
            i8: temperature; i64: stasis_until;
        );
    }
}

fn room_kind(f: &mut LayoutFields<'_>, value: &mut RoomKind) {
    let mut code = *value as u8;
    f.u8(&mut code);
    match RoomKind::from_c(code) {
        Some(kind) => *value = kind,
        None => f.fail("kind of room"),
    }
}

/// The most subrooms a room has.
/// C: MAX_SUBROOMS
const MAX_SUBROOMS: usize = 24;

impl SavedLayout for Room {
    const SIZE: usize = 224;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; i16: low_x, high_x, low_y, high_y;);
        room_kind(f, &mut self.kind);
        room_kind(f, &mut self.original_kind);
        list!(f, self; bool: lit; i8: fill; bool: needs_joining;);
        converted!(f.u8(self.door_count) as u8);
        converted!(f.i32(self.first_door) as i32);
        // The subrooms themselves follow.
        let mut subrooms = self.subrooms.len() as u8;
        f.u8(&mut subrooms);
        if f.reading() {
            self.subrooms = vec![0; usize::from(subrooms)];
            if self.subrooms.len() > MAX_SUBROOMS {
                f.fail("number of subrooms");
            }
        }
        f.bool(&mut self.irregular);
        converted!(f.u8(self.index) as u8);
        for _ in 0..MAX_SUBROOMS {
            f.unused_pointer();
        }
        f.unused_pointer(); // resident
    }
}

impl SavedLayout for Stairway {
    const SIZE: usize = 24;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            coord: position; level_address: destination; bool: up, is_ladder, traversed;
        );
        f.unused_pointer(); // next
    }
}

impl SavedLayout for DestinationArea {
    const SIZE: usize = 16;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            i16: low_x, low_y, high_x, high_y, excluded_low_x, excluded_low_y,
                excluded_high_x, excluded_high_y;
        );
    }
}

/// A hero who died on a level whose bones are this one.
/// C: struct cemetery
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DeadHero {
    /// Another hero, who died there before, follows in the file.
    /// C: next
    pub(crate) another_follows: bool,
    /// The name, role, race, gender and alignment.
    /// C: who
    pub(crate) who: String,
    /// C: how
    pub(crate) how: String,
    /// As `YYYYMMDDhhmmss`.
    /// C: when
    pub(crate) when: String,
    /// Where the hero died.
    /// C: frpx, frpy
    pub(crate) position: Coord,
    /// The current hero knows of it.
    /// C: bonesknown
    pub(crate) known: bool,
}

impl SavedLayout for DeadHero {
    const SIZE: usize = 184;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.pointer(&mut self.another_follows);
        f.text(49, &mut self.who);
        f.text(101, &mut self.how);
        f.text(15, &mut self.when);
        list!(f, self; coord: position; bool: known;);
    }
}

impl SavedLayout for Damage {
    const SIZE: usize = 32;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.unused_pointer(); // next
        list!(f, self; i64: when, cost; coord: place; i8: terrain; u8: flags;);
    }
}

impl SavedLayout for Trap {
    const SIZE: usize = TRAP_C_SIZE;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.unused_pointer(); // ntrap
        list!(f, self; coord: position; level_address: destination; coord: launch;);
        f.small_bits(5, &mut self.kind);
        list!(f, self; bit: seen, once, made_by_hero;);
        // A union of C shorts.
        let [a, b, c, d] = self.launch_info;
        let mut launch = [u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])];
        for half in &mut launch {
            f.u16(half);
        }
        let ([a, b], [c, d]) = (launch[0].to_le_bytes(), launch[1].to_le_bytes());
        self.launch_info = [a, b, c, d];
    }
}

/// What a file holds for an engraving besides its texts.
/// C: struct engr
#[derive(Clone, Debug, Default)]
pub struct SavedEngraving {
    pub(crate) engraving: Engraving,
    /// The size of each text with its NUL.
    /// C: engr_szeach
    pub(crate) text_size: u32,
}

impl SavedLayout for SavedEngraving {
    const SIZE: usize = 64;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.unused_pointer(); // nxt_engr
        for _ in 0..3 {
            f.unused_pointer(); // engr_txt
        }
        // The room for the texts is always three times the size of one.
        let mut room = 3 * self.text_size;
        list!(f, self; i16: engraving.position.x, engraving.position.y; u32: text_size;);
        f.u32(&mut room);
        list!(f, self;
            i64: engraving.time; i8: engraving.kind;
            bit: engraving.guards_objects, engraving.no_wipeout, engraving.read,
                engraving.revealed;
        );
    }
}

impl SavedLayout for Bubble {
    const SIZE: usize = 40;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; i16: top_left.x, top_left.y; i8: dx, dy; bytes: bitmap;);
        for _ in 0..3 {
            f.unused_pointer(); // prev, next, cons
        }
    }
}

impl SavedLayout for Rect {
    const SIZE: usize = 8;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; i16: low_x, low_y, high_x, high_y;);
    }
}

/// C: union any, holding an `int`
#[derive(Clone, Copy, Debug, Default)]
pub struct SavedArgument(pub(crate) i32);

impl SavedLayout for SavedArgument {
    const SIZE: usize = 8;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        let mut wide = i64::from(self.0 as u32);
        f.i64(&mut wide);
        self.0 = wide as i32;
    }
}

impl SavedLayout for ArtifactState {
    const SIZE: usize = 4;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            bit: exists, found, gift, wish, named, via_dip, level_defined, bones, random;
        );
    }
}

impl SavedLayout for KnownSpell {
    const SIZE: usize = 8;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.i16(&mut self.id.0);
        list!(f, self; i16: level; i32: retention;);
    }
}

impl SavedLayout for QuestStatus {
    const SIZE: usize = 8;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; bit: first_start, met_leader;);
        let mut not_ready = self.not_ready as u32;
        f.bits(3, &mut not_ready);
        self.not_ready = not_ready as i32;
        list!(f, self; bit: leader_angry, got_quest, killed_leader, first_locate;);
        f.unused_bits(2); // met_intermed, got_final
        let mut visits = self.goal_visits as u32;
        f.bits(3, &mut visits);
        self.goal_visits = visits as i32;
        list!(f, self;
            bit: met_nemesis, killed_nemesis, in_battle, cheater, touched_artifact;
        );
        f.unused_bits(1); // offered_artifact
        f.bit(&mut self.got_thanks);
        f.small_bits(2, &mut self.leader_gender);
        f.small_bits(2, &mut self.nemesis_gender);
        f.small_bits(2, &mut self.god_gender);
        list!(f, self; bit: leader_is_dead; u32: leader_id;);
    }
}

impl SavedLayout for MonsterVitals {
    const SIZE: usize = 4;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; u8: born, died;);
        let mut flags = self.flags.bits();
        f.u8(&mut flags);
        self.flags = SpeciesStatus::from_bits_retain(flags);
        list!(f, self; bit: seen_up_close, photographed;);
    }
}

impl SavedLayout for Fruit {
    const SIZE: usize = 48;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.text_bytes(32, &mut self.name);
        f.i32(&mut self.id);
        f.unused_pointer(); // nextf
    }
}

/// What killed, or will kill, the hero.
/// C: struct kinfo
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SavedKiller {
    /// C: next
    pub(crate) another_follows: bool,
    /// C: id
    pub(crate) property: i32,
    /// `KILLED_BY_AN`, `KILLED_BY` or `NO_KILLER_PREFIX`.
    /// C: format
    pub(crate) format: i32,
    pub(crate) name: String,
}

impl SavedLayout for SavedKiller {
    const SIZE: usize = 272;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; pointer: another_follows; i32: property, format;);
        f.text(256, &mut self.name);
    }
}

/// An entry of the log of major events, without its text.
/// C: struct gamelog_line
#[derive(Clone, Copy, Debug, Default)]
pub struct SavedLogEntry {
    pub(crate) turn: i64,
    pub(crate) flags: i64,
}

impl SavedLayout for SavedLogEntry {
    const SIZE: usize = 32;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; i64: turn, flags;);
        f.unused_pointer(); // text
        f.unused_pointer(); // next
    }
}

impl SavedLayout for LevelFlags {
    const SIZE: usize = 4;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; bit: town, hellish, maze_like, rogue_like;);
        let mut alignment = match self.alignment {
            None | Some(Alignment::Unaligned) => 0,
            Some(Alignment::Chaotic) => 1,
            Some(Alignment::Neutral) => 2,
            Some(Alignment::Lawful) => 4,
        };
        f.bits(3, &mut alignment);
        self.alignment = match alignment {
            0 => None,
            1 => Some(Alignment::Chaotic),
            2 => Some(Alignment::Neutral),
            4 => Some(Alignment::Lawful),
            _ => return f.fail("dungeon alignment"),
        };
        f.bit(&mut self.unconnected);
    }
}

/// C's letter for a level's bones; a missing one is NUL.
fn bone_id(f: &mut LayoutFields<'_>, value: &mut Option<char>) {
    let mut letter = value.map_or(0, |c| c as u8);
    f.u8(&mut letter);
    *value = (letter != 0).then_some(char::from(letter));
}

impl SavedLayout for Dungeon {
    const SIZE: usize = 92;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        let definition = &mut self.definition;
        f.text(24, &mut definition.name);
        f.optional_text(15, &mut definition.proto_file);
        f.optional_text(15, &mut definition.fill_level);
        f.optional_text(15, &mut definition.theme_rooms);
        bone_id(f, &mut definition.bone_id);
        f.nested(4, &mut definition.flags);
        list!(f, self; i16: entry_level, level_count, deepest_reached; i32: ledger_start;);
        let mut depth = self.depth_start.unwrap_or(0);
        f.i32(&mut depth);
        self.depth_start = Some(depth);
    }
}

impl SavedLayout for PlacedLevel {
    const SIZE: usize = 40;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.unused_pointer(); // next
        f.level_address(&mut self.address);
        f.text(15, &mut self.definition.name);
        bone_id(f, &mut self.definition.bone_id);
        converted!(f.u8(self.definition.random_variants) as u8);
        f.nested(4, &mut self.flags);
    }
}

impl SavedLayout for Branch {
    const SIZE: usize = 32;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.unused_pointer(); // next
        f.u32(&mut self.id);
        let mut kind = match self.kind {
            BranchType::Stair => 0,
            BranchType::NoEnd1 => 1,
            BranchType::NoEnd2 => 2,
            BranchType::Portal => 3,
        };
        f.i32(&mut kind);
        self.kind = match kind {
            0 => BranchType::Stair,
            1 => BranchType::NoEnd1,
            2 => BranchType::NoEnd2,
            3 => BranchType::Portal,
            _ => return f.fail("kind of branch"),
        };
        list!(f, self; level_address: end1, end2; bool: end1_up;);
    }
}

/// One object type of a game.
/// C: struct objclass
pub struct SavedObjectType<'a> {
    pub types: &'a mut ObjectTypes,
    pub index: usize,
}

/// Prices seen: until there are some, the lowest is the highest number and the
/// highest is 0.
fn prices(f: &mut LayoutFields<'_>, value: &mut Option<(i64, i64)>) {
    let (mut low, mut high) = value.unwrap_or((-1, 0));
    f.i64(&mut low);
    f.i64(&mut high);
    *value = (low != -1).then_some((low, high));
}

impl SavedLayout for SavedObjectType<'_> {
    const SIZE: usize = 72;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        let index = self.index;
        let mut name_index = index as i16;
        f.i16(&mut name_index);
        if usize::try_from(name_index) != Ok(index) {
            f.fail("object type");
        }
        let description = &mut self.types.description_index[index];
        f.i16(description);
        // C reads the description through this; a game moves descriptions
        // only among types that have one.
        let objects = &nethack_data::tables::OBJECTS;
        match usize::try_from(*description)
            .ok()
            .and_then(|d| objects.get(d))
        {
            None => f.fail("object description"),
            Some(o)
                if f.reading()
                    && o.description.is_none()
                    && objects[index].description.is_some() =>
            {
                f.fail("object description");
            }
            Some(_) => {}
        }
        let called = &mut self.types.called_names[index];
        let mut has_name = called.is_some();
        f.pointer(&mut has_name);
        if f.reading() {
            *called = has_name.then(String::new);
        }
        let encountered = &mut self.types.encountered[index];
        let t = &mut self.types.types[index];
        list!(f, t; bit: name_known, merge, uses_known;);
        f.bit(encountered);
        list!(f, t; bit: magic, charged, unique, no_wish, big, tough;);
        f.unused_bits(6);
        f.small_bits(3, &mut t.direction);
        f.small_bits(5, &mut t.material);
        list!(f, t;
            i8: subtype; u8: property; i8: class, delay; u8: color; i16: probability;
            u32: weight; i16: cost; i8: small_damage, large_damage, extra1, extra2;
            u16: nutrition;
        );
        // C indexes the hero's properties and the class tables with these.
        let classes = 0..nethack_data::tables::ids::MAXOCLASSES;
        if t.property > nethack_data::tables::ids::LAST_PROP || !classes.contains(&t.class) {
            f.fail("object type");
        }
        // A spellbook's level, which C's spells index and multiply with; no
        // game changes this field of any type.
        if f.reading() && t.extra2 != objects[index].extra2 {
            f.fail("object type");
        }
        let QuotedPrices { to_buy, to_sell } = &mut self.types.quoted_prices[index];
        prices(f, to_sell);
        prices(f, to_buy);
    }
}

impl SavedLayout for Attributes {
    const SIZE: usize = 6;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.chars(&mut self.values);
    }
}

impl SavedLayout for HeroAlignment {
    const SIZE: usize = 12;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; i8: kind; i32: record; u32: abuse;);
    }
}

impl SavedLayout for Property {
    const SIZE: usize = 24;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        worn_slots(f, &mut self.extrinsic);
        worn_slots(f, &mut self.blocked);
        list!(f, self; i64: intrinsic;);
    }
}

impl SavedLayout for HeroEvents {
    const SIZE: usize = 4;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            bit: minor_oracle, major_oracle, read_tribute, quest_called, quest_expelled,
                quest_completed;
        );
        f.small_bits(2, &mut self.heard_tune);
        list!(f, self; bit: opened_drawbridge, invoked, gehennom_entered;);
        f.small_bits(2, &mut self.hand_of_elbereth);
        list!(f, self; bit: demigod, felt_vibration, ascended, amulet_wish;);
    }
}

impl SavedLayout for HeroSpecialItems {
    const SIZE: usize = 4;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; bit: amulet, bell, book, menorah, quest_artifact;);
    }
}

impl SavedLayout for Conduct {
    const SIZE: usize = 144;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            i64: unvegetarian, unvegan, food, gnostic, weapon_hits, kills, literate,
                polymorphed_objects, polymorphed_self, wishes, artifact_wishes,
                hf_reserved1, sokoban_cheats, pets, reserved1, reserved2, reserved3,
                failed_wishes;
        );
    }
}

impl SavedLayout for RoleplayOptions {
    const SIZE: usize = 24;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; bool: blind, nudist, deaf, pauper, reroll;);
        f.unused(3, 1);
        list!(f, self; i64: bones_count, reroll_count;);
    }
}

impl SavedLayout for Skill {
    const SIZE: usize = 6;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; i16: skill, max_skill; u16: advance;);
    }
}

impl SavedLayout for Hero {
    const SIZE: usize = 2760;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            coord: position; i32: dx, dy, dz;
            i16: travel_goal.x, travel_goal.y, previous_position.x, previous_position.y;
            level_address: level, previous_level, destination_level;
        );
        converted!(f.u8(self.level_change_flags) as u8);
        list!(f, self;
            level_address: came_from; bool: moved;
            i32: running_turn, experience_level, max_experience_level, peak_experience_level;
            u32: trap_turns;
        );
        f.u32(&mut self.trap_type.0);
        list!(f, self;
            bytes: rooms, previous_rooms, entered_rooms, shops, previous_shops,
                entered_shops, left_shops;
            i32: nutrition; u32: hunger_state;
        );
        for property in &mut self.properties.0 {
            f.nested(8, property);
        }
        f.u32(&mut self.confusing_touch);
        f.bits(2, &mut self.sickness_type);
        list!(f, self;
            i32: night_vision_range, xray_range, unblind_telepathy_range,
                glyph_under_ball, glyph_under_chain;
        );
        let mut order = match self.ball_order {
            BallOrder::Apart => 0,
            BallOrder::ChainOnTop => 1,
            BallOrder::BallOnTop => 2,
        };
        f.i32(&mut order);
        self.ball_order = match order {
            0 => BallOrder::Apart,
            1 => BallOrder::ChainOnTop,
            2 => BallOrder::BallOnTop,
            _ => return f.fail("ball and chain"),
        };
        list!(f, self;
            int: ball_and_chain_felt;
        );
        f.int(&mut self.original_species.0);
        f.int(&mut self.current_species.0);
        list!(f, self;
            i32: polymorph_hit_points, polymorph_max_hit_points, polymorph_turns_left;
        );
        f.nested(1, &mut self.own_attributes);
        f.nested(1, &mut self.own_attribute_max);
        f.int(&mut self.lycanthropy.0);
        list!(f, self;
            u32: creamed, swallow_turns;
            bit: swallowed, underwater, undetected, own_female, invulnerable, buried,
                senses_edibility;
        );
        f.small_bits(1, &mut self.handedness);
        f.u32(&mut self.intervention_countdown);
        f.nested(4, &mut self.events);
        f.nested(4, &mut self.special_items);
        f.nested(8, &mut self.conduct);
        f.nested(8, &mut self.roleplay);
        for attributes in [
            &mut self.attributes,
            &mut self.attribute_exercise,
            &mut self.attribute_bonus,
            &mut self.attribute_max,
            &mut self.attribute_temporary,
            &mut self.attribute_timeouts,
        ] {
            f.nested(1, attributes);
        }
        f.nested(4, &mut self.alignment);
        f.chars(&mut self.base_alignments);
        list!(f, self;
            i8: luck, luck_bonus, to_hit_bonus, damage_bonus, armor_class;
            u8: spell_protection;
        );
        converted!(f.u8(self.spell_protection_timeout) as u8);
        converted!(f.u8(self.spell_protection_period) as u8);
        list!(f, self;
            i32: hit_points, max_hit_points, peak_hit_points, energy, max_energy, peak_energy;
        );
        for increase in self
            .hit_point_increases
            .iter_mut()
            .chain(&mut self.energy_increases)
        {
            f.i16(increase);
        }
        list!(f, self;
            i32: god_anger, gifts, divine_protection, prayer_timeout; i64: starting_gold;
        );
        f.unused(8, 8); // uspare1
        list!(f, self;
            i64: experience, score_experience, cleansed_at, fell_asleep_at;
            i32: vault_turns;
        );
        // The monsters are found again by the ids after the pointers, but until
        // then C takes a hero with a steed pointer for a rider.
        f.pointer(&mut self.saved_stuck_to.is_some());
        f.pointer(&mut self.saved_steed.is_some());
        for id in [&mut self.saved_stuck_to, &mut self.saved_steed] {
            let mut number = id.map_or(0, |m| m.0);
            f.u32(&mut number);
            *id = (number != 0).then_some(MonsterId(number));
        }
        list!(f, self;
            i64: gallop_turns; i32: riding_turns, deaths; int: rises_as;
            i32: skill_slots, skills_advanced;
        );
        for skill in &mut self.skill_record.0 {
            f.i16(skill);
        }
        for skill in self.weapon_skills.iter_mut() {
            f.nested(2, skill);
        }
        list!(f, self; bool: two_weapon;);
        f.i16(&mut self.vampire_species.0);
        list!(f, self; i16: movement; chars: achievements;);
        f.unused_pointer(); // umonst
    }
}

impl SavedLayout for DigInfo {
    const SIZE: usize = 32;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            i32: effort; level_address: level; coord: position; i64: last_dig_time;
            bool: down, chew, warned, quiet;
        );
    }
}

/// A pointer to an object whose id comes next, by which it is found again.
fn object_by_id(f: &mut LayoutFields<'_>, object: &mut Option<ObjectId>, id: &mut u32) {
    f.pointer(&mut object.is_some());
    f.u32(id);
    if f.reading() {
        *object = None;
    }
}

impl SavedLayout for MealInfo {
    const SIZE: usize = 32;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        object_by_id(f, &mut self.piece, &mut self.piece_id);
        list!(f, self;
            i32: used_time, required_time, nutrition_modifier;
            bit: can_choke, full_warning, eating, do_reset;
        );
    }
}

impl SavedLayout for EngraveInfo {
    const SIZE: usize = 288;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.chars(&mut self.text);
        // Neither can be found again, so C goes on with stale pointers.
        f.pointer(&mut self.next_char.is_some());
        f.pointer(&mut self.stylus.is_some());
        if f.reading() {
            (self.next_char, self.stylus) = (None, None);
        }
        list!(f, self; i8: kind; coord: position; i32: action_count;);
    }
}

impl SavedLayout for TinInfo {
    const SIZE: usize = 24;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        object_by_id(f, &mut self.tin, &mut self.tin_id);
        list!(f, self; i32: used_time, required_time;);
    }
}

impl SavedLayout for BookInfo {
    const SIZE: usize = 16;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        object_by_id(f, &mut self.book, &mut self.book_id);
        f.i8(&mut self.delay);
    }
}

impl SavedLayout for TakeoffInfo {
    const SIZE: usize = 56;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        worn_slots(f, &mut self.mask);
        worn_slots(f, &mut self.what);
        list!(f, self; i32: delay; bool: cancelled_donning; chars: disrobing;);
    }
}

impl SavedLayout for WarningTypeInfo {
    const SIZE: usize = 32;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        let mut object = self.object.bits();
        f.u64(&mut object);
        self.object = MonsterFlags2::from_bits_retain(object);
        let mut polymorphed = self.polymorphed.bits();
        f.u64(&mut polymorphed);
        self.polymorphed = MonsterFlags2::from_bits_retain(polymorphed);
        f.pointer(&mut self.species.is_some());
        f.i16(&mut self.species_index.0);
        if f.reading() {
            let species = usize::try_from(self.species_index.0).ok();
            self.species = species.filter(|&s| s < nethack_data::tables::ids::NUMMONS as usize);
        }
    }
}

impl SavedLayout for PolearmInfo {
    const SIZE: usize = 16;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.pointer(&mut self.hit_monster.is_some());
        f.u32(&mut self.monster_id);
        if f.reading() {
            self.hit_monster = None;
        }
    }
}

impl SavedLayout for ObjectSplit {
    const SIZE: usize = 8;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; u32: parent_id, child_id;);
    }
}

impl SavedLayout for TributeInfo {
    const SIZE: usize = 16;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        converted!(f.u64(self.tribute_size) as u64);
        list!(f, self; bool: enabled; bit: book_stocked, death_notice;);
    }
}

impl SavedLayout for NovelTracking {
    const SIZE: usize = 40;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; u32: id; i32: count; chars: passages;);
    }
}

impl SavedLayout for AchievementTracking {
    const SIZE: usize = 20;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            u32: mines_prize_id, sokoban_prize_id, castle_prize_id;
        );
        f.i16(&mut self.mines_prize_type.0);
        f.i16(&mut self.sokoban_prize_type.0);
        f.i16(&mut self.castle_prize_type.0);
        list!(f, self; bool: minetown_reached;);
    }
}

impl SavedLayout for Lifelists {
    const SIZE: usize = 16;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self; i64: total_seen_upclose, total_photographed;);
    }
}

impl SavedLayout for ActionContext {
    const SIZE: usize = 704;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            u32: next_id, wizard_count, run_mode, starting_pet_id;
            i32: current_fruit, mysterious_force, random_encoding, starting_pet_species,
                warning_level;
            i64: next_attribute_check, seer_turn, snickersnee_turn, stethoscope_sequence;
            bool: travel, travel_first_step, force_fight, no_pickup, made_amulet,
                monster_moving, hero_moved, multi_turn_move, bypasses, door_opened,
                resume_wish;
            u64: tips;
        );
        f.nested(8, &mut self.digging);
        f.nested(8, &mut self.meal);
        f.nested(8, &mut self.engraving);
        f.nested(8, &mut self.tin);
        f.nested(8, &mut self.spellbook);
        f.nested(8, &mut self.takeoff);
        f.nested(8, &mut self.warning_type);
        f.nested(8, &mut self.polearm);
        f.nested(4, &mut self.object_split);
        f.nested(8, &mut self.tribute);
        f.nested(4, &mut self.novel);
        f.nested(4, &mut self.achievements);
        f.nested(8, &mut self.lifelist);
        f.chars(&mut self.jingle);
    }
}

impl SavedLayout for Flags {
    const SIZE: usize = 208;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        list!(f, self;
            bool: acoustics, armorstatus, autodig, autoquiver, autoopen, beginner, biff, bones,
                confirm, dark_room, debug, end_own, explore, female, friday_13th, gold_x,
                help, tips, tutorial, ignintr, implicit_uncursed, insurance_checkpoint,
                invlet_constant, legacy, lit_corridor, mention_decor, mention_walls, nap,
                no_pickup_dropped, null, autopickup, pickup_stolen, pickup_thrown,
                pushweapon, quick_farsight, rest_on_space, safe_pet, safe_wait, showexp,
                showscore, showvers, silent, sortpack, sparkle, standout, terrainstatus,
                time, tombstone, verbose, weaponstatus;
            i32: end_top, end_around; u32: autounlock, moon_phase; u64: suppress_alert;
        );
        let mut paranoia_bits = self.paranoia_bits.bits();
        f.u32(&mut paranoia_bits);
        self.paranoia_bits = ParanoidConfirmations::from_bits_retain(paranoia_bits);
        list!(f, self;
            u32: versinfo; i32: pickup_burden, pile_limit;
            i8: discoveries_sort, sortloot; u8: vanquished_sort_mode;
            chars: inventory_order, pickup_types, end_disclose;
        );
        f.i8(&mut self.menu_style.0);
        list!(f, self;
            bool: made_fruit;
            i32: initial_role, initial_race, initial_gender, initial_alignment, random_all,
                pantheon;
            bool: lootabc, showrace, travel_command;
            i32: runmode, reserved1, reserved2, reserved3, reserved4, reserved5, reserved6,
                reserved7, reserved8;
        );
    }
}

/// The dungeon levels with names, in the order of C's `struct dgn_topology`,
/// before and after the numbers of the special dungeons.
const LEVELS_BEFORE_DUNGEONS: [&str; 20] = [
    "oracle", "bigrm", "rogue", "medusa", "castle", "valley", "wizard1", "wizard2", "wizard3",
    "juiblex", "orcus", "baalz", "asmodeus", "fakewiz1", "sanctum", "earth", "water", "fire",
    "air", "astral",
];
const LEVELS_AFTER_DUNGEONS: [&str; 6] = ["x-strt", "x-loca", "x-goal", "knox", "minend", "soko1"];

/// The levels and dungeons that the game looks for by name.
/// C: struct dgn_topology
pub struct NamedPlaces<'a>(pub &'a mut crate::dungeon::DungeonTopology);

/// Where the level called `name` is; zeros if this game has none.
fn named_level(
    f: &mut LayoutFields<'_>,
    topology: &mut crate::dungeon::DungeonTopology,
    name: &str,
) {
    let mut address = topology.named_levels.get(name).copied().unwrap_or_default();
    f.level_address(&mut address);
    if f.reading() && address != LevelAddress::default() {
        topology.named_levels.insert(name.to_owned(), address);
    }
}

impl SavedLayout for NamedPlaces<'_> {
    const SIZE: usize = 114;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        let topology = &mut *self.0;
        for name in LEVELS_BEFORE_DUNGEONS {
            named_level(f, topology, name);
        }
        let special = &mut topology.special_dungeons;
        list!(f, special; i16: tower, sokoban, mines, quest, tutorial;);
        for name in LEVELS_AFTER_DUNGEONS {
            named_level(f, topology, name);
        }
    }
}
