//! Vision and the map display match C: on a new game's first level,
//! `vision_reset()` and then `vision_recalc(0)` with the hero on every
//! walkable spot give the same could-see and in-sight table, row bounds,
//! seen angles, remembered glyphs, remembered light, last-seen terrain and
//! glyph buffer (through `update_location()`), and `clear_path()` agrees between
//! many pairs of points.

use std::path::Path;

use nethack_data::support::coord::Coord;
use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::dungeon::level::{COLNO, ROWNO, Terrain};
use nethack_rs::game::Game;
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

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
        (*(&raw mut g::iflags)).wc_color = game.options.instance_flags.wc_color.into();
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
                    game.display.vision.could_see_bits_at(x as i16, y as i16),
                    "{context}: viz_array[{y}][{x}]"
                );
            }
            assert_eq!(
                (*gv.viz_rmin.add(y), *gv.viz_rmax.add(y)),
                game.display.vision.row_bounds(y),
                "{context}: row {y} bounds"
            );
        }
        let svl = &*(&raw const g::svl);
        let gg = &*(&raw const g::gg);
        for x in 0..COLNO {
            for y in 0..ROWNO {
                let loc = &svl.level.locations[x][y];
                let mem = game.level.memory[x * ROWNO + y];
                assert_eq!(loc.seenv, mem.seen_angles, "{context}: seenv at ({x}, {y})");
                assert_eq!(loc.glyph, mem.glyph, "{context}: glyph at ({x}, {y})");
                assert_eq!(
                    loc.waslit() != 0,
                    mem.was_lit,
                    "{context}: waslit at ({x}, {y})"
                );
                assert_eq!(
                    svl.lastseentyp[x][y], mem.last_seen_terrain as i8,
                    "{context}: lastseentyp at ({x}, {y})"
                );
                assert_eq!(
                    gg.gbuf[y][x].glyphinfo.glyph,
                    game.display.glyph_buffer.borrow().rows[y][x].glyph,
                    "{context}: glyph buffer at ({x}, {y})"
                );
            }
        }
    }
}

fn vision_matches(role: &str, seeds: std::ops::RangeInclusive<u64>) {
    let mut oracle = Oracle::new();
    let data_dir = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    let (mut seen_total, mut recalcs) = (0, 0);
    // SAFETY: the oracle owns the C globals.
    unsafe { c::status_initialize(0) };
    for seed in seeds {
        let options = OracleOptions {
            seed,
            role: role.to_owned(),
            race: String::new(),
            gender: String::new(),
            alignment: String::new(),
            ..OracleOptions::default()
        };
        oracle.newgame(&options);
        let mut game = options.game();
        game.new_game_prelude(data_dir, false)
            .expect("Rust newgame");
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
        rng_trace::start(&mut game.rng);
        game.hero_init_misc();
        game.core_init(data_dir).expect("Rust l_nhcore_init");
        game.make_level(data_dir, None).expect("Rust mklev");
        game.hero_on_up_stairs();
        game.vision_reset();
        game.display.clear_glyph_buffer();
        assert_same_draws(&draws, &rng_trace::take(&mut game.rng), &context);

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
        for (i, spot) in spots.into_iter().enumerate() {
            place_hero(&mut game, spot.x, spot.y);
            // SAFETY: as above.
            unsafe { c::vision_recalc(0) };
            game.recalculate_vision(0);
            assert_same_vision(&game, &format!("{context}, hero at {spot:?}"));
            if i % 5 == 0 {
                variants_match(&mut game, &format!("{context}, hero at {spot:?}"));
            }
            // Not trivially equal: the hero always sees their own spot.
            assert!(
                game.display.vision.can_see_location(spot.x, spot.y),
                "{context}: hero not in sight"
            );
            seen_total += (0..COLNO as i16)
                .flat_map(|x| (0..ROWNO as i16).map(move |y| (x, y)))
                .filter(|&(x, y)| game.display.vision.can_see_location(x, y))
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
                game.display.vision.clear_path(x1, y1, x2, y2),
                "{context}: clear_path(({x1}, {y1}), ({x2}, {y2}))"
            );
        }
    }
    eprintln!("{role}: {recalcs} recalculations, {seen_total} positions in sight");
}

thread_local! {
    /// The spots C's do_clear_area() called its function on.
    static C_VISITS: std::cell::RefCell<Vec<(i16, i16)>> = const { std::cell::RefCell::new(Vec::new()) };
}

unsafe extern "C" fn record_visit(x: c::coordxy, y: c::coordxy, _arg: *mut std::ffi::c_void) {
    C_VISITS.with(|v| v.borrow_mut().push((x, y)));
}

/// Vision for a blind hero, a hero in a pit and one with x-ray vision,
/// then do_clear_area() around the hero and around spots near the hero,
/// match C; the normal vision is restored afterwards.
fn variants_match(game: &mut Game, context: &str) {
    use nethack_rs::dungeon::trap::{HOLD_NONE, HOLD_PIT};
    let blinded = nethack_data::tables::ids::BLINDED;
    // SAFETY: the oracle owns the C globals.
    let u = unsafe { &mut *(&raw mut g::u) };

    u.uprops[blinded as usize].intrinsic = 1;
    game.hero.properties[blinded].intrinsic = 1;
    unsafe { c::vision_recalc(0) };
    game.recalculate_vision(0);
    assert_same_vision(game, &format!("{context}, blind"));
    u.uprops[blinded as usize].intrinsic = 0;
    game.hero.properties[blinded].intrinsic = 0;

    u.utrap = 1;
    u.utraptype = HOLD_PIT.0;
    game.hero.trap_turns = 1;
    game.hero.trap_type = HOLD_PIT;
    unsafe { c::vision_recalc(0) };
    game.recalculate_vision(0);
    assert_same_vision(game, &format!("{context}, in a pit"));
    u.utrap = 0;
    u.utraptype = HOLD_NONE.0;
    game.hero.trap_turns = 0;
    game.hero.trap_type = HOLD_NONE;

    let save_xray = u.xray_range;
    u.xray_range = 3;
    game.hero.xray_range = 3;
    unsafe { c::vision_recalc(0) };
    game.recalculate_vision(0);
    assert_same_vision(game, &format!("{context}, x-ray"));
    u.xray_range = save_xray;
    game.hero.xray_range = save_xray;
    unsafe { c::vision_recalc(0) };
    game.recalculate_vision(0);
    assert_same_vision(game, &format!("{context}, restored"));

    let (hero_x, hero_y) = (game.hero.position.x, game.hero.position.y);
    for (dx, dy, range) in [(0, 0, 5), (2, 1, 4), (-3, 0, 6), (0, -2, 1)] {
        let (x, y) = (hero_x + dx, hero_y + dy);
        if !(1..COLNO as i16).contains(&x) || !(0..ROWNO as i16).contains(&y) {
            continue;
        }
        C_VISITS.with(|v| v.borrow_mut().clear());
        // SAFETY: record_visit only appends to C_VISITS.
        unsafe {
            c::do_clear_area(x, y, range, Some(record_visit), std::ptr::null_mut());
        }
        let mut rust_visits = Vec::new();
        game.do_clear_area(x, y, range, false, |_, x, y| rust_visits.push((x, y)));
        let c_visits = C_VISITS.with(|v| v.borrow().clone());
        assert_eq!(
            c_visits, rust_visits,
            "{context}: do_clear_area({x}, {y}, {range})"
        );
    }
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

/// On the Rogue level, vision is rogue_vision()'s: rooms and the spots
/// next to the hero, from every walkable spot.
#[test]
fn rogue_level_vision_matches() {
    let mut oracle = Oracle::new();
    let data_dir = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    // SAFETY: the oracle owns the C globals.
    unsafe { c::status_initialize(0) };
    let mut recalcs = 0;
    for seed in 1..=10 {
        let options = OracleOptions {
            seed,
            ..OracleOptions::default()
        };
        oracle.newgame(&options);
        let mut game = options.game();
        game.new_game_prelude(data_dir, false)
            .expect("Rust newgame");
        game.init_artifacts();
        // SAFETY: as above.
        unsafe { reset_c_game(&game) };
        let rogue = game.topology.named_levels["rogue"];
        let context = format!("seed {seed}, Rogue level {rogue:?}");
        // Distinct turns per game: C's align_shift() caches by turn and
        // level in statics that outlive a game.
        game.clock.moves = 1 + seed as i64 * 10_000;
        // SAFETY: as above.
        unsafe { (*(&raw mut g::svm)).moves = game.clock.moves };
        // SAFETY: the game is set up as newgame() leaves it here;
        // u_init_misc() puts the hero on level 1.
        let ((), draws) = oracle.call(|| unsafe {
            c::u_init_misc();
            let u = &mut *(&raw mut g::u);
            u.uz.dnum = rogue.dungeon;
            u.uz.dlevel = rogue.level;
            c::l_nhcore_init();
            c::mklev();
            c::u_on_upstairs();
            c::vision_reset();
            c::clear_glyph_buffer();
        });
        rng_trace::start(&mut game.rng);
        game.hero_init_misc();
        game.hero.level = rogue;
        game.core_init(data_dir).expect("Rust l_nhcore_init");
        game.make_level(data_dir, None).expect("Rust mklev");
        game.hero_on_up_stairs();
        game.vision_reset();
        game.display.clear_glyph_buffer();
        assert_same_draws(&draws, &rng_trace::take(&mut game.rng), &context);
        assert!(
            game.topology.is_named(game.hero.level, "rogue"),
            "{context}: not the Rogue level"
        );
        eprintln!(
            "{context}: {} draws, {} rooms",
            draws.len(),
            game.level.rooms.len()
        );

        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let cell = game.level.cell(Coord { x, y }).expect("on the map");
                if cell.terrain < Terrain::Door {
                    continue;
                }
                place_hero(&mut game, x, y);
                // SAFETY: as above.
                unsafe { c::vision_recalc(0) };
                game.recalculate_vision(0);
                assert_same_vision(&game, &format!("{context}, hero at ({x}, {y})"));
                assert!(
                    game.display.vision.can_see_location(x, y),
                    "{context}: hero at ({x}, {y}) not in sight"
                );
                recalcs += 1;
            }
        }
    }
    assert!(recalcs > 1000, "only {recalcs} recalculations");
}

/// Sets property `prop`'s intrinsic to `on` on both sides.
fn set_intrinsic(game: &mut Game, prop: u8, on: bool) {
    // SAFETY: the oracle owns the C globals.
    let u = unsafe { &mut *(&raw mut g::u) };
    u.uprops[prop as usize].intrinsic = i64::from(on) as _;
    game.hero.properties[prop].intrinsic = i64::from(on);
}

/// A full redraw (docrt()) of a new game's first level matches C, with
/// the hero on many spots, normally and while hallucinating (the display
/// RNG), detecting monsters, blind and telepathic, and warned; the display
/// RNG is left in the same state.
fn redraw_matches(oracle: &mut Oracle, role: &str, seeds: std::ops::RangeInclusive<u64>) {
    use nethack_data::tables::ids::{BLINDED, DETECT_MONSTERS, HALLUC, TELEPAT, WARNING};
    let data_dir = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    // SAFETY: the oracle owns the C globals.
    unsafe { c::status_initialize(0) };
    for seed in seeds {
        let options = OracleOptions {
            seed,
            role: role.to_owned(),
            race: String::new(),
            gender: String::new(),
            alignment: String::new(),
            ..OracleOptions::default()
        };
        oracle.newgame(&options);
        let mut game = options.game();
        game.new_game_prelude(data_dir, false)
            .expect("Rust newgame");
        game.init_artifacts();
        game.status_initialize(false);
        // SAFETY: as above.
        unsafe { reset_c_game(&game) };
        let context = format!("{role} seed {seed}");
        // SAFETY: the game is set up as newgame() leaves it here.
        let ((), draws) = oracle.call(|| unsafe {
            c::u_init_misc();
            c::l_nhcore_init();
            c::reset_glyphmap(c::glyphmap_change_triggers_gm_newgame);
            c::mklev();
            c::u_on_upstairs();
            c::vision_reset();
            c::clear_glyph_buffer();
        });
        rng_trace::start(&mut game.rng);
        game.hero_init_misc();
        game.core_init(data_dir).expect("Rust l_nhcore_init");
        game.reset_glyph_map(nethack_rs::display::GlyphMapTrigger::NewGame);
        game.make_level(data_dir, None).expect("Rust mklev");
        game.hero_on_up_stairs();
        game.vision_reset();
        game.display.clear_glyph_buffer();
        assert_same_draws(&draws, &rng_trace::take(&mut game.rng), &context);
        // SAFETY: as above.
        unsafe { (*(&raw mut g::svc)).context.warnlevel = 1 };
        game.context.action.warning_level = 1;

        let start = game.hero.position;
        let mut spots = vec![start];
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let cell = game.level.cell(Coord { x, y }).expect("on the map");
                if cell.terrain >= Terrain::Door && (x * 7 + y) % 11 == 0 {
                    spots.push(Coord { x, y });
                }
            }
        }
        let variants: [(&str, &[u8]); 5] = [
            ("normal", &[]),
            ("hallucinating", &[HALLUC]),
            ("detecting monsters", &[DETECT_MONSTERS]),
            ("blind and telepathic", &[BLINDED, TELEPAT]),
            ("warned", &[WARNING]),
        ];
        for spot in spots {
            place_hero(&mut game, spot.x, spot.y);
            for (name, props) in variants {
                for &p in props {
                    set_intrinsic(&mut game, p, true);
                }
                // SAFETY: as above.
                unsafe { c::docrt() };
                game.redraw_screen();
                let ctx = format!("{context}, hero at {spot:?}, {name}");
                assert_same_vision(&game, &ctx);
                // SAFETY: as above.
                let c_next = unsafe { c::rn2_on_display_rng(1_000_000) };
                assert_eq!(
                    c_next,
                    game.rng.below_on_display_rng(1_000_000),
                    "{ctx}: display RNG"
                );
                for &p in props {
                    set_intrinsic(&mut game, p, false);
                }
            }

            // Under water: only the water next to the hero shows.
            // SAFETY: as above.
            unsafe { (*(&raw mut g::u)).set_uinwater(1) };
            game.hero.underwater = true;
            unsafe {
                c::vision_recalc(0);
                c::docrt();
            }
            game.recalculate_vision(0);
            game.redraw_screen();
            assert_same_vision(&game, &format!("{context}, hero at {spot:?}, under water"));
            unsafe { (*(&raw mut g::u)).set_uinwater(0) };
            game.hero.underwater = false;
            unsafe {
                c::vision_recalc(0);
                c::docrt();
            }
            game.recalculate_vision(0);
            game.redraw_screen();

            // Temporary glyphs: a beam, a flash and a tether that comes
            // back, along the row through the hero.
            let path: Vec<(i16, i16)> = (1..6)
                .map(|d| (spot.x + d, spot.y))
                .filter(|&(x, _)| x < COLNO as i16)
                .collect();
            let zap = nethack_rs::display::zap_direction_glyph(1, 0, 1) as i16;
            for (style, end) in [
                (nethack_rs::display::DISP_BEAM, 0),
                (nethack_rs::display::DISP_FLASH, 0),
                (
                    nethack_rs::display::DISP_TETHER,
                    nethack_rs::display::BACKTRACK,
                ),
            ] {
                // SAFETY: as above.
                unsafe { c::tmp_at(style, zap) };
                game.temporary_glyph_at(style, zap);
                for &(x, y) in &path {
                    unsafe { c::tmp_at(x, y) };
                    game.temporary_glyph_at(x, y);
                    assert_same_vision(&game, &format!("{context}, tmp_at {style} at ({x}, {y})"));
                }
                unsafe { c::tmp_at(nethack_rs::display::DISP_END, end) };
                game.temporary_glyph_at(nethack_rs::display::DISP_END, end);
                assert_same_vision(&game, &format!("{context}, tmp_at {style} ended"));
            }
        }
    }
}

#[test]
fn redraws_match_c() {
    let mut oracle = Oracle::new();
    redraw_matches(&mut oracle, "Arc", 1..=8);
    redraw_matches(&mut oracle, "Val", 9..=12);
}
