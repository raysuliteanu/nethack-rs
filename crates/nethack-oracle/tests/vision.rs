//! Vision and the map display match C: on a new game's first level,
//! `vision_reset()` and then `vision_recalc(0)` with the hero on every
//! walkable spot give the same could-see and in-sight table, row bounds,
//! seen angles, remembered glyphs, remembered light, last-seen terrain and
//! glyph buffer (through `newsym()`), and `clear_path()` agrees between
//! many pairs of points.

use std::path::Path;

use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::game::Game;
use nethack_rs::level::{COLNO, Coord, ROWNO, Terrain};
use nethack_rs::startup::StartupOptions;

/// What a new process has and an earlier game in this one changed: no
/// inventory, equipment, spells or hero; the option defaults the new game
/// reads; no kept Lua states.
///
/// # Safety
///
/// The oracle owns the C globals.
unsafe fn reset_c_game(game: &Game) {
    // SAFETY: as the caller promises.
    unsafe {
        (*(&raw mut g::gi)).invent = std::ptr::null_mut();
        for p in [
            &raw mut g::uarm,
            &raw mut g::uarmc,
            &raw mut g::uarmh,
            &raw mut g::uarms,
            &raw mut g::uarmg,
            &raw mut g::uarmf,
            &raw mut g::uarmu,
            &raw mut g::uamul,
            &raw mut g::uleft,
            &raw mut g::uright,
            &raw mut g::ublindf,
            &raw mut g::uwep,
            &raw mut g::uswapwep,
            &raw mut g::uquiver,
            &raw mut g::uball,
            &raw mut g::uchain,
        ] {
            *p = std::ptr::null_mut();
        }
        (*(&raw mut g::svs)).spl_book = std::mem::zeroed();
        (*(&raw mut g::gy)).youmonst = std::mem::zeroed();
        (*(&raw mut g::svm)).moves = 0;
        (*(&raw mut g::gl)).lastinvnr = 51;
        (*(&raw mut g::gp)).petname_used = 0;
        *(&raw mut g::u) = std::mem::zeroed();
        let flags = &mut *(&raw mut g::flags);
        flags.invlet_constant = game.flags.invlet_constant.into();
        flags.pickup_thrown = game.flags.pickup_thrown.into();
        flags.weaponstatus = game.flags.weaponstatus.into();
        flags.armorstatus = game.flags.armorstatus.into();
        flags.bones = game.flags.bones.into();
        flags.verbose = game.flags.verbose.into();
        // The display options a new game's map reads.
        flags.dark_room = game.flags.dark_room.into();
        flags.lit_corridor = game.flags.lit_corridor.into();
        flags.showrace = game.flags.showrace.into();
        (*(&raw mut g::iflags)).wc_color = game.iflags.wc_color.into();
        // The in-process oracle has no strong seed; the Rust side is told
        // the same (no reseeding in mklev()).
        g::has_strong_rngseed = 0;
        c::free_luathemes(c::lua_theme_group_all_themes);
        c::l_nhcore_done();
    }
}

/// Puts the hero at (`x`, `y`) on both sides.
fn place_hero(game: &mut Game, x: i16, y: i16) {
    game.hero.position = Coord { x, y };
    // SAFETY: the oracle owns the C globals.
    unsafe {
        let u = &mut *(&raw mut g::u);
        u.ux = x;
        u.uy = y;
    }
}

#[allow(clippy::needless_range_loop)] // C arrays indexed [x][y] and [y][x]
fn assert_same_vision(game: &Game, context: &str) {
    // SAFETY: the oracle owns the C globals; viz_array has ROWNO rows of
    // COLNO entries and the bounds ROWNO entries.
    unsafe {
        let gv = &*(&raw const g::gv);
        for y in 0..ROWNO {
            let row = *gv.viz_array.add(y);
            for x in 0..COLNO {
                assert_eq!(
                    *row.add(x),
                    game.vision.viz(x as i16, y as i16),
                    "{context}: viz_array[{y}][{x}]"
                );
            }
            assert_eq!(
                (*gv.viz_rmin.add(y), *gv.viz_rmax.add(y)),
                game.vision.row_bounds(y),
                "{context}: row {y} bounds"
            );
        }
        let svl = &*(&raw const g::svl);
        let gg = &*(&raw const g::gg);
        for x in 0..COLNO {
            for y in 0..ROWNO {
                let loc = &svl.level.locations[x][y];
                let mem = game.level.memory[x * ROWNO + y];
                assert_eq!(loc.seenv, mem.seenv, "{context}: seenv at ({x}, {y})");
                assert_eq!(loc.glyph, mem.glyph, "{context}: glyph at ({x}, {y})");
                assert_eq!(
                    loc.waslit() != 0,
                    mem.waslit,
                    "{context}: waslit at ({x}, {y})"
                );
                assert_eq!(
                    svl.lastseentyp[x][y], mem.lastseentyp as i8,
                    "{context}: lastseentyp at ({x}, {y})"
                );
                assert_eq!(
                    gg.gbuf[y][x].glyphinfo.glyph, game.gbuf.rows[y][x].glyph,
                    "{context}: glyph buffer at ({x}, {y})"
                );
            }
        }
    }
}

fn vision_matches(role: &str, seeds: std::ops::RangeInclusive<u64>) {
    let mut oracle = Oracle::new();
    let data_dir = Path::new(nethack_rs::REFERENCE_DAT_DIR);
    let (mut seen_total, mut recalcs) = (0, 0);
    // SAFETY: the oracle owns the C globals.
    unsafe { c::status_initialize(0) };
    for seed in seeds {
        let options = StartupOptions {
            seed,
            role: role.to_owned(),
            race: String::new(),
            gender: String::new(),
            align: String::new(),
            ..StartupOptions::default()
        };
        oracle.newgame(&options);
        let mut game = options.game();
        game.newgame_prelude(data_dir, false).expect("Rust newgame");
        game.init_artifacts();
        // SAFETY: as above.
        unsafe { reset_c_game(&game) };
        let context = format!("{role} seed {seed}");

        // SAFETY: the game is set up as newgame() leaves it here.
        let ((), draws) = oracle.call(|| unsafe {
            c::u_init_misc();
            c::l_nhcore_init();
            c::mklev();
            c::u_on_upstairs();
            c::vision_reset();
            // init_sound_disp_gamewindows() clears it in a real game.
            c::clear_glyph_buffer();
        });
        game.rng.start_trace();
        game.u_init_misc();
        game.l_nhcore_init(data_dir).expect("Rust l_nhcore_init");
        game.mklev(data_dir, None).expect("Rust mklev");
        game.u_on_upstairs();
        game.vision_reset();
        game.clear_glyph_buffer();
        assert_same_draws(&draws, &game.rng.take_trace(), &context);

        let start = game.hero.position;
        let mut spots = vec![start];
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let cell = game.level.cell(Coord { x, y }).expect("on the map");
                if cell.terrain >= Terrain::Door && (Coord { x, y }) != start {
                    spots.push(Coord { x, y });
                }
            }
        }
        for spot in spots {
            place_hero(&mut game, spot.x, spot.y);
            // SAFETY: as above.
            unsafe { c::vision_recalc(0) };
            game.vision_recalc(0);
            assert_same_vision(&game, &format!("{context}, hero at {spot:?}"));
            // Not trivially equal: the hero always sees their own spot.
            assert!(
                game.vision.cansee(spot.x, spot.y),
                "{context}: hero not in sight"
            );
            seen_total += (0..COLNO as i16)
                .flat_map(|x| (0..ROWNO as i16).map(move |y| (x, y)))
                .filter(|&(x, y)| game.vision.cansee(x, y))
                .count();
            recalcs += 1;
        }

        // SAFETY: as above.
        let mut lcg = seed;
        for _ in 0..2000 {
            let mut next = |n: u64| {
                lcg = lcg
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                ((lcg >> 33) % n) as i32
            };
            let (x1, y1) = (next(COLNO as u64 - 1) + 1, next(ROWNO as u64));
            let (x2, y2) = (next(COLNO as u64 - 1) + 1, next(ROWNO as u64));
            // SAFETY: as above.
            let c_clear = unsafe { c::clear_path(x1, y1, x2, y2) } != 0;
            assert_eq!(
                c_clear,
                game.vision.clear_path(x1, y1, x2, y2),
                "{context}: clear_path(({x1}, {y1}), ({x2}, {y2}))"
            );
        }
    }
    eprintln!("{role}: {recalcs} recalculations, {seen_total} positions in sight");
}

macro_rules! role_tests {
    ($($name:ident: $role:expr,)*) => {
        $(
            #[test]
            fn $name() {
                vision_matches($role, 1..=50);
            }
        )*
    };
}

role_tests! {
    archeologist: "Arc",
    priest: "Pri",
    samurai: "Sam",
    valkyrie: "Val",
    wizard: "Wiz",
}
