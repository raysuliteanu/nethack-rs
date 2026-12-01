//! In-process differential testing of nethack-rs against the C engine
//! (ADR 0001, option B).
//!
//! A test builds a Rust [`Game`], copies it into the C globals with
//! [`Oracle::load_game`], runs the C function under [`Oracle::call`] (which
//! records the C RNG draws), runs the Rust port from the same state, then
//! compares the results with [`Oracle::level`]/[`Oracle::hero`],
//! [`assert_same_level`] and [`assert_same_draws`]. A comparison passes only when both the state and
//! the RNG trace match.
//!
//! Only the state that the Rust port models is mapped; see [`Oracle::level`]
//! for what is compared.

// `&mut *(&raw mut STATIC)` is how edition 2024 borrows a C global without
// the denied `static_mut_refs`; clippy's suggested `STATIC` would be one.
#![allow(clippy::deref_addrof)]

use std::ffi::{CStr, c_char, c_int};
use std::sync::Mutex;

use nethack_oracle_sys as c;
use nethack_oracle_sys::globals::{self as g, MAX_SUBROOMS, MAXNROFROOMS};
use nethack_rs::game::{Game, Hero};
use nethack_rs::level::{COLNO, Cell, Coord, Level, ROWNO, Room, RoomKind, Stairway, Terrain};
use nethack_rs::rng::RngDraw;

/// C functions declared `staticfn` in their source file, so missing from the
/// headers. The oracle build defines `NOSTATICFN`, which makes them external.
pub mod staticfn {
    unsafe extern "C" {
        /// C: mklev.c:generate_stairs()
        pub fn generate_stairs();
    }
}

/// One C core RNG draw, as the oracle trace records it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Draw {
    pub bound: i32,
    pub result: i32,
    /// The C function that made the draw.
    pub caller: String,
}

static DRAWS: Mutex<Vec<Draw>> = Mutex::new(Vec::new());

extern "C" fn record_draw(bound: c_int, result: c_int, caller: *const c_char) {
    // SAFETY: the C trace passes `__func__` or a literal.
    let caller = unsafe { CStr::from_ptr(caller) }
        .to_string_lossy()
        .into_owned();
    // A panic must not unwind into C, so a poisoned lock is still used.
    let mut draws = DRAWS.lock().unwrap_or_else(|poison| poison.into_inner());
    draws.push(Draw {
        bound,
        result,
        caller,
    });
}

/// The C engine of this process. There is one per process
/// ([`nethack_oracle_sys::claim_process`]).
pub struct Oracle(());

impl Oracle {
    /// Claims the C engine and initializes its globals as C startup does.
    pub fn new() -> Self {
        c::claim_process();
        // SAFETY: the engine was just claimed, so nothing else uses the C
        // globals; decl_globals_init() is the first step of C startup.
        unsafe { c::decl_globals_init() };
        Self(())
    }

    /// Seeds the C core and display RNG streams.
    /// C: rnd.c:init_isaac64()
    pub fn seed(&mut self, core: u64, display: u64) {
        // SAFETY: both functions are RNG streams init_isaac64() accepts.
        unsafe {
            c::init_isaac64(core as _, Some(c::rn2));
            c::init_isaac64(display as _, Some(c::rn2_on_display_rng));
        }
    }

    /// Runs `f`, which calls C, and returns the C core RNG draws it made.
    pub fn call<R>(&mut self, f: impl FnOnce() -> R) -> (R, Vec<Draw>) {
        DRAWS
            .lock()
            .expect("no draw was recorded with a panic")
            .clear();
        // SAFETY: the hook is a plain function pointer that C reads on
        // every draw, and only this process's single oracle sets it.
        unsafe { g::nhrs_rng_trace_hook = Some(record_draw) };
        let result = f();
        // SAFETY: as above.
        unsafe { g::nhrs_rng_trace_hook = None };
        let draws = std::mem::take(&mut *DRAWS.lock().expect("draw lock"));
        (result, draws)
    }

    /// Copies the parts of `game` that the port models into the C globals:
    /// the dungeons' level counts, the active level and the hero.
    pub fn load_game(&mut self, game: &Game) {
        // SAFETY: the oracle owns the C globals (see `new`).
        let svd = unsafe { &mut *(&raw mut g::svd) };
        let svn = unsafe { &mut *(&raw mut g::svn) };
        assert!(game.topology.dungeons.len() <= svd.dungeons.len());
        svn.n_dgns = game.topology.dungeons.len() as c_int;
        for (dungeon, c_dungeon) in game.topology.dungeons.iter().zip(&mut svd.dungeons) {
            c_dungeon.entry_lev = dungeon.entry_level;
            c_dungeon.num_dunlevs = dungeon.num_levels;
            c_dungeon.dunlev_ureached = dungeon.deepest_reached;
            c_dungeon.ledger_start = dungeon.ledger_start;
            c_dungeon.depth_start = dungeon.depth_start.unwrap_or(0);
        }
        self.load_level(&game.level);
        self.load_hero(&game.hero);
    }

    /// C `u.ux`, `u.uy`, `u.uz`.
    pub fn load_hero(&mut self, hero: &Hero) {
        // SAFETY: the oracle owns the C globals.
        let u = unsafe { &mut *(&raw mut g::u) };
        u.ux = hero.position.x;
        u.uy = hero.position.y;
        u.uz.dnum = hero.level.dungeon;
        u.uz.dlevel = hero.level.level;
    }

    pub fn hero(&self) -> Hero {
        // SAFETY: the oracle owns the C globals.
        let u = unsafe { &*(&raw const g::u) };
        Hero {
            level: nethack_rs::dungeon::LevelAddress {
                dungeon: u.uz.dnum,
                level: u.uz.dlevel,
            },
            position: Coord { x: u.ux, y: u.uy },
        }
    }

    /// Copies `level` into C `svl.level.locations`, `svr.rooms`,
    /// `gs.subrooms` and `gs.stairs`.
    pub fn load_level(&mut self, level: &Level) {
        // SAFETY: the oracle owns the C globals; `stairway_free_all` and
        // `stairway_add` manage the C stairway list.
        let (svl, svr, svn, gs, gn) = unsafe {
            (
                &mut *(&raw mut g::svl),
                &mut *(&raw mut g::svr),
                &mut *(&raw mut g::svn),
                &mut *(&raw mut g::gs),
                &mut *(&raw mut g::gn),
            )
        };
        for (x, column) in svl.level.locations.iter_mut().enumerate() {
            for (y, rm) in column.iter_mut().enumerate() {
                let cell = level.cell(coord(x, y)).expect("in bounds");
                assert!(
                    !cell.occupied,
                    "the oracle cannot model occupied cells yet ({x}, {y})"
                );
                // SAFETY: struct rm is plain data; all zeroes is C's empty
                // location (STONE).
                *rm = unsafe { std::mem::zeroed() };
                rm.typ = cell.terrain as c::schar;
                rm.set_roomno(cell.room_no.into());
                rm.set_edge(cell.edge.into());
                rm.set_horizontal(cell.horizontal.into());
                rm.set_lit(cell.lit.into());
                rm.set_flags(cell.doormask.into());
            }
        }

        let max_rooms = MAXNROFROOMS as usize;
        assert!(level.rooms.len() <= max_rooms, "too many rooms");
        assert!(level.subrooms.len() <= max_rooms, "too many subrooms");
        let subrooms = gs.subrooms;
        for (index, room) in level.rooms.iter().enumerate() {
            load_room(&mut svr.rooms[index], room, subrooms);
        }
        svr.rooms[level.rooms.len()].hx = -1;
        svn.nroom = level.rooms.len() as c_int;
        for (index, room) in level.subrooms.iter().enumerate() {
            // SAFETY: gs.subrooms is &svr.rooms[MAXNROFROOMS + 1], which has
            // room for MAXNROFROOMS subrooms and a terminator.
            load_room(unsafe { &mut *subrooms.add(index) }, room, subrooms);
        }
        // SAFETY: as above.
        unsafe { (*subrooms.add(level.subrooms.len())).hx = -1 };
        gn.nsubroom = level.subrooms.len() as c_int;

        // SAFETY: frees the C list, then rebuilds it with C's own allocator.
        // stairway_add() pushes on the head, so add the tail first.
        unsafe {
            c::stairway_free_all();
            for stairway in level.stairs.iter().rev() {
                let mut destination = c::d_level {
                    dnum: stairway.destination.dungeon,
                    dlevel: stairway.destination.level,
                };
                c::stairway_add(
                    stairway.position.x,
                    stairway.position.y,
                    stairway.up.into(),
                    stairway.is_ladder.into(),
                    &mut destination,
                );
                (*gs.stairs).u_traversed = stairway.traversed.into();
            }
        }
    }

    /// Reads the C level back into a copy of `expected`, overwriting what
    /// the oracle maps: every cell except `occupied`, which C computes
    /// rather than stores, the rooms and subrooms, and the stairs. Fields it
    /// does not map yet (`rects`, `doors`, `objects`, `smeq`) keep
    /// `expected`'s values, so a comparison with `expected` checks only the
    /// mapped state.
    pub fn level(&self, expected: &Level) -> Level {
        // SAFETY: the oracle owns the C globals.
        let (svl, svr, svn, gs, gn) = unsafe {
            (
                &*(&raw const g::svl),
                &*(&raw const g::svr),
                &*(&raw const g::svn),
                &*(&raw const g::gs),
                &*(&raw const g::gn),
            )
        };
        let mut level = expected.clone();
        for (x, column) in svl.level.locations.iter().enumerate() {
            for (y, rm) in column.iter().enumerate() {
                let cell = level.cell_mut(coord(x, y)).expect("in bounds");
                *cell = Cell {
                    terrain: terrain(rm.typ),
                    room_no: rm.roomno() as u8,
                    edge: rm.edge() != 0,
                    // Not C state: C computes occupied() from traps and
                    // terrain, and the Rust flag has no C field to read.
                    occupied: cell.occupied,
                    horizontal: rm.horizontal() != 0,
                    lit: rm.lit() != 0,
                    doormask: rm.flags() as u8,
                };
            }
        }

        let subrooms = gs.subrooms;
        level.rooms = svr.rooms[..svn.nroom as usize]
            .iter()
            .map(|room| read_room(room, subrooms))
            .collect();
        level.subrooms = (0..gn.nsubroom as usize)
            // SAFETY: gs.subrooms has nsubroom initialized entries.
            .map(|index| read_room(unsafe { &*subrooms.add(index) }, subrooms))
            .collect();

        level.stairs.clear();
        let mut stairway = gs.stairs;
        while !stairway.is_null() {
            // SAFETY: the C list is well formed and owned by the oracle.
            let s = unsafe { &*stairway };
            level.stairs.push(Stairway {
                position: Coord { x: s.sx, y: s.sy },
                destination: nethack_rs::dungeon::LevelAddress {
                    dungeon: s.tolev.dnum,
                    level: s.tolev.dlevel,
                },
                up: s.up != 0,
                is_ladder: s.isladder != 0,
                traversed: s.u_traversed != 0,
            });
            stairway = s.next;
        }
        level
    }
}

impl Default for Oracle {
    fn default() -> Self {
        Self::new()
    }
}

/// Asserts that C and Rust made the same core draws, and reports the first
/// difference with both callers.
#[track_caller]
pub fn assert_same_draws(c_draws: &[Draw], rust_draws: &[RngDraw]) {
    for (index, (c, rust)) in c_draws.iter().zip(rust_draws).enumerate() {
        let same = i64::from(c.bound) == i64::from(rust.bound)
            && i64::from(c.result) == i64::from(rust.result);
        assert!(
            same,
            "draw {index} differs: C rn2({}) = {} in {}, Rust rn2({}) = {} at {}",
            c.bound, c.result, c.caller, rust.bound, rust.result, rust.caller
        );
    }
    assert_eq!(
        c_draws.len(),
        rust_draws.len(),
        "C made {} draws, Rust {}; the first {} agree",
        c_draws.len(),
        rust_draws.len(),
        c_draws.len().min(rust_draws.len())
    );
}

/// Asserts that the C level, read back over `rust` with [`Oracle::level`],
/// equals `rust`, and reports the first differing cell, room or stairway.
#[track_caller]
pub fn assert_same_level(c_level: &Level, rust: &Level, context: &str) {
    for x in 0..COLNO {
        for y in 0..ROWNO {
            let position = coord(x, y);
            let c_cell = c_level.cell(position).expect("in bounds");
            let rust_cell = rust.cell(position).expect("in bounds");
            assert_eq!(
                c_cell, rust_cell,
                "{context}: cell ({x}, {y}): C left, Rust right"
            );
        }
    }
    assert_eq!(
        c_level.rooms, rust.rooms,
        "{context}: rooms: C left, Rust right"
    );
    assert_eq!(
        c_level.subrooms, rust.subrooms,
        "{context}: subrooms: C left, Rust right"
    );
    assert_eq!(
        c_level.stairs, rust.stairs,
        "{context}: stairs: C left, Rust right"
    );
    assert!(
        c_level == rust,
        "{context}: levels differ outside the mapped state"
    );
}

fn coord(x: usize, y: usize) -> Coord {
    Coord {
        x: x as i16,
        y: y as i16,
    }
}

fn terrain(typ: c::schar) -> Terrain {
    Terrain::from_c(typ as u8).unwrap_or_else(|| panic!("unknown C levl typ {typ}"))
}

fn load_room(c_room: &mut c::mkroom, room: &Room, subrooms: *mut c::mkroom) {
    assert!(room.subrooms.len() <= MAX_SUBROOMS as usize);
    // SAFETY: struct mkroom is plain data and null pointers are valid.
    *c_room = unsafe { std::mem::zeroed() };
    c_room.lx = room.lx;
    c_room.hx = room.hx;
    c_room.ly = room.ly;
    c_room.hy = room.hy;
    c_room.rtype = match room.kind {
        RoomKind::Ordinary => c::roomtype_types_OROOM as c::schar,
        RoomKind::Themed => c::roomtype_types_THEMEROOM as c::schar,
    };
    c_room.orig_rtype = c_room.rtype;
    c_room.rlit = room.rlit.into();
    c_room.needjoining = room.needjoining.into();
    c_room.doorct = room.doorct as c::schar;
    c_room.fdoor = room.fdoor as c_int;
    c_room.nsubrooms = room.subrooms.len() as c::schar;
    c_room.irregular = room.irregular.into();
    c_room.roomnoidx = room.roomnoidx as c::schar;
    for (slot, &index) in c_room.sbrooms.iter_mut().zip(&room.subrooms) {
        // SAFETY: subroom indices are below MAXNROFROOMS.
        *slot = unsafe { subrooms.add(index) };
    }
}

fn read_room(c_room: &c::mkroom, subrooms: *mut c::mkroom) -> Room {
    let kind = match u32::try_from(c_room.rtype).ok() {
        Some(c::roomtype_types_OROOM) => RoomKind::Ordinary,
        Some(c::roomtype_types_THEMEROOM) => RoomKind::Themed,
        _ => panic!("room type {} is not modeled yet", c_room.rtype),
    };
    Room {
        lx: c_room.lx,
        hx: c_room.hx,
        ly: c_room.ly,
        hy: c_room.hy,
        kind,
        needjoining: c_room.needjoining != 0,
        irregular: c_room.irregular != 0,
        roomnoidx: c_room.roomnoidx as usize,
        rlit: c_room.rlit != 0,
        doorct: c_room.doorct as usize,
        fdoor: c_room.fdoor as usize,
        subrooms: c_room.sbrooms[..c_room.nsubrooms as usize]
            .iter()
            // SAFETY: every sbrooms entry points into gs.subrooms.
            .map(|&room| unsafe { room.offset_from(subrooms) } as usize)
            .collect(),
    }
}
