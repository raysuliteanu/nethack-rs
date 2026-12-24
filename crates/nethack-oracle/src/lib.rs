// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from mklev.c and rnd.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Alex Smith, 2017.
// Copyright (c) 2004 by Robert Patrick Rankin
// NetHack may be freely redistributed.  See license for details.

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

pub mod state;
pub mod tables;
pub mod things;

use std::ffi::{CStr, c_char, c_int};
use std::sync::Mutex;

use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals::{self as g, MAX_SUBROOMS, MAXNROFROOMS};
use nethack_rs::dungeon::level::{
    COLNO, Cell, Level, LevelObject, ObjectKind, ROWNO, Room, RoomKind, Stairway, Terrain,
};
use nethack_rs::game::{Game, Hero};
use nethack_verification::rng_trace::RngDraw;

/// C functions declared `staticfn` in their source file, so missing from the
/// headers. The oracle build defines `NOSTATICFN`, which makes them external.
pub mod staticfn {
    use std::ffi::c_int;

    use nethack_oracle_sys::boolean;

    unsafe extern "C" {
        /// C: mklev.c:alloc_doors()
        pub fn alloc_doors();
        /// C: mklev.c:generate_stairs()
        pub fn generate_stairs();
        /// C: mklev.c:join()
        pub fn join(a: c_int, b: c_int, nxcor: boolean);
        /// C: mklev.c:makerooms()
        pub fn makerooms();
        /// C: mklev.c:makelevel()
        pub fn makelevel();
        /// C: mklev.c:make_niches()
        pub fn make_niches();
        /// C: mklev.c:mk_knox_portal()
        pub fn mk_knox_portal(x: nethack_oracle_sys::coordxy, y: nethack_oracle_sys::coordxy);
        /// C: mklev.c:makevtele()
        pub fn makevtele();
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

/// What C `initoptions_init()` does to the object names: the slime mold is
/// named "fruit", so that wishing for "fruit" gives the player's fruit.
///
/// # Safety
///
/// The caller owns the C globals.
unsafe fn rename_fruit() {
    // SAFETY: the caller owns the C globals.
    unsafe {
        (*(&raw mut g::obj_descr))[nethack_data::tables::ids::SLIME_MOLD.index()].oc_name =
            c"fruit".as_ptr();
    }
}

impl Oracle {
    /// Claims the C engine and initializes its globals as C startup does.
    pub fn new() -> Self {
        c::claim_process();
        // SAFETY: the engine was just claimed, so nothing else uses the C
        // globals. These are the global-state steps of C early_init(), then
        // from newgame() init_objects(), which object creation needs, and
        // vision_init(), which placing a boulder needs. Their draws come
        // before any test seeds the RNG. The shim window port with no
        // callback makes every window call a no-op, so display code that C
        // runs along the way (such as cliparound()) does nothing.
        unsafe {
            c::decl_globals_init();
            c::objects_globals_init();
            c::monst_globals_init();
            c::choose_windows(c"shim".as_ptr());
            rename_fruit();
            c::init_objects();
            c::vision_init();
            // initoptions_init() sets up the key bindings.
            c::reset_commands(1);
        }
        Self(())
    }

    /// Starts a C game as `nethack_rs::game::Game::new_game` does, then
    /// runs `init_artifacts()`: the steps of C `newgame()` before the first
    /// level, from `game`'s seed state and options. Call it on a `game`
    /// fresh from `OracleOptions::game()`, before its own `new_game_prelude()`.
    ///
    /// C reads `dungeon.lua` from libnh's `nhdat`, so this changes the
    /// process's directory to libnh's `dat/`.
    pub fn newgame(&mut self, options: &nethack_verification::oracle_startup::OracleOptions) {
        unsafe extern "C" {
            fn dlb_init() -> c::boolean;
        }
        let game = options.game();
        std::env::set_current_dir(c::DAT_DIR).expect("libnh dat directory");
        self.seed(options.seed, options.seed);
        // SAFETY: the oracle owns the C globals; these are the steps of C
        // newgame() up to init_dungeons(), then init_artifacts().
        unsafe {
            assert!(dlb_init() != 0, "dlb_init");
            // A new process starts with no timers; an earlier game in this
            // one may have left some (leaked here, as tests end soon).
            (*(&raw mut g::gt)).timer_base = std::ptr::null_mut();
            (*(&raw mut g::svt)).timer_id = 1;
            // init_dungeons() keeps the branch list and the named special
            // levels it does not place; a new process has neither.
            c::save_dungeon(std::ptr::null_mut(), 0, 1);
            let svd = &mut *(&raw mut g::svd);
            svd.dungeon_topology = std::mem::zeroed();
            svd.dungeons = std::mem::zeroed();
            svd.disco = std::mem::zeroed();
            // Long worms' tails live in statics of worm.c that outlive a
            // game here; end them as leaving the level would.
            let mut monster = (*(&raw const g::svl)).level.monlist;
            while !monster.is_null() {
                if (*monster).wormno() != 0 {
                    c::wormgone(monster);
                }
                monster = (*monster).nmon;
            }
            // Nor objects, monsters or traps on the level (leaked here).
            let level = &mut (*(&raw mut g::svl)).level;
            level.objects = std::mem::zeroed();
            level.monsters = std::mem::zeroed();
            level.objlist = std::ptr::null_mut();
            level.buriedobjlist = std::ptr::null_mut();
            level.monlist = std::ptr::null_mut();
            (*(&raw mut g::gf)).ftrap = std::ptr::null_mut();
            g::head_engr = std::ptr::null_mut();
            (*(&raw mut g::gl)).light_base = std::ptr::null_mut();
            // Leaving the Plane of Water or Air, savelev() frees its
            // bubbles (unsetup_waterlevel()); they leak here.
            (*(&raw mut g::svb)).bbubbles = std::ptr::null_mut();
            (*(&raw mut g::ge)).ebubbles = std::ptr::null_mut();
            // Leaving a level, savelev() zeroes the rooms, whose
            // needfill add_room() then leaves alone (UB-020).
            (*(&raw mut g::svr)).rooms = std::mem::zeroed();
            // goto_level() clears the arrival areas before it makes a
            // level, so no earlier level's may restrict rloc().
            (*(&raw mut g::svu)).updest = std::mem::zeroed();
            (*(&raw mut g::svd)).dndest = std::mem::zeroed();
            // Nor the vibrating square's place.
            (*(&raw mut g::svi)).inv_pos = std::mem::zeroed();
            // Nor regions (leaked here).
            (*(&raw mut g::svn)).n_regions = 0;
            // Nor migrating objects and monsters, such as Orcish Town's
            // loot (leaked here).
            (*(&raw mut g::gm)).migrating_objs = std::ptr::null_mut();
            (*(&raw mut g::gm)).migrating_mons = std::ptr::null_mut();
            (*(&raw mut g::svq)).quest_status = std::mem::zeroed();
            c::objects_globals_init();
            rename_fruit();
            c::monst_globals_init();
            let flags = &mut *(&raw mut g::flags);
            flags.initrole = game.flags.initial_role;
            flags.initrace = game.flags.initial_race;
            flags.initgend = game.flags.initial_gender;
            flags.initalign = game.flags.initial_alignment;
            flags.female = game.flags.female.into();
            let svp = &mut *(&raw mut g::svp);
            svp.plname = [0; g::PL_NSIZ as usize];
            for (to, &from) in svp
                .plname
                .iter_mut()
                .zip(game.hero_extras.player_name.as_bytes())
            {
                *to = from as std::ffi::c_char;
            }
            let context = &mut (*(&raw mut g::svc)).context;
            // C startup leaves the context zeroed (see option_defaults.rs).
            *context = std::mem::zeroed();
            context.ident = 2;
            context.warnlevel = 1;
            context.next_attrib_check = 600;
            // C's initoptions_finish() adds the player's fruit (leaking any
            // from an earlier game here).
            (*(&raw mut g::gf)).ffruit = std::ptr::null_mut();
            for (to, &from) in svp.pl_fruit.iter_mut().zip(b"slime mold\0") {
                *to = from as std::ffi::c_char;
            }
            c::fruitadd(svp.pl_fruit.as_mut_ptr(), std::ptr::null_mut());
            context.tribute.enabled = 1;
            context.tribute.tributesz = size_of::<c::tribute_info>();
            let svm = &mut *(&raw mut g::svm);
            let mons = &*(&raw const g::mons);
            svm.mvitals = std::mem::zeroed();
            for (vitals, target_monster) in svm.mvitals.iter_mut().zip(mons) {
                vitals.mvflags = (u32::from(target_monster.geno) & g::G_NOCORPSE) as u8;
            }
            c::init_objects();
            flags.pantheon = -1;
            c::role_init();
            c::init_dungeons();
            c::init_artifacts();
        }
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
            c_dungeon.num_dunlevs = dungeon.level_count;
            c_dungeon.dunlev_ureached = dungeon.deepest_reached;
            c_dungeon.ledger_start = dungeon.ledger_start;
            c_dungeon.depth_start = dungeon.depth_start.unwrap_or(0);
        }
        self.load_level(&game.level);
        self.load_hero(&game.hero);
        // SAFETY: the oracle owns the C globals.
        unsafe { g::ubirthday = game.clock.birthday as _ };
    }

    /// The fields of C `u` that [`Hero`] models.
    pub fn load_hero(&mut self, hero: &Hero) {
        // SAFETY: the oracle owns the C globals.
        let u = unsafe { &mut *(&raw mut g::u) };
        u.ux = hero.position.x;
        u.uy = hero.position.y;
        u.uz.dnum = hero.level.dungeon;
        u.uz.dlevel = hero.level.level;
        u.ulevel = hero.experience_level;
        u.ualign.type_ = hero.alignment.kind;
        u.umonster = hero.original_species.0.into();
        u.ualignbase = hero.base_alignments;
        u.uenmax = hero.max_energy;
        u.ucamefrom.dnum = hero.came_from.dungeon;
        u.ucamefrom.dlevel = hero.came_from.level;
        u.ualign.record = hero.alignment.record;
        u.ualign.abuse = hero.alignment.abuse;
        let have = &hero.special_items;
        u.uhave.set_amulet(have.amulet.into());
        u.uhave.set_bell(have.bell.into());
        u.uhave.set_book(have.book.into());
        u.uhave.set_menorah(have.menorah.into());
        u.uhave.set_questart(have.quest_artifact.into());
        u.umonnum = hero.current_species.0.into();
        u.acurr.a = hero.attributes.values;
        u.aexe.a = hero.attribute_exercise.values;
        u.abon.a = hero.attribute_bonus.values;
        u.amax.a = hero.attribute_max.values;
        u.atemp.a = hero.attribute_temporary.values;
        u.atime.a = hero.attribute_timeouts.values;
        u.uhp = hero.hit_points;
        u.uhpmax = hero.max_hit_points;
        u.uhppeak = hero.peak_hit_points;
        u.uen = hero.energy;
        u.uenpeak = hero.peak_energy;
        u.uhpinc = hero.hit_point_increases;
        u.ueninc = hero.energy_increases;
        for (to, from) in u.uprops.iter_mut().zip(&hero.properties.0) {
            to.extrinsic = from.extrinsic.bits() as _;
            to.blocked = from.blocked.bits() as _;
            to.intrinsic = from.intrinsic as _;
        }
        let rp = &hero.roleplay;
        u.uroleplay.blind = rp.blind.into();
        u.uroleplay.nudist = rp.nudist.into();
        u.uroleplay.deaf = rp.deaf.into();
        u.uroleplay.pauper = rp.pauper.into();
        u.uroleplay.reroll = rp.reroll.into();
        u.uroleplay.numbones = rp.bones_count as _;
        u.uroleplay.numrerolls = rp.reroll_count as _;
        u.uz0.dnum = hero.previous_level.dungeon;
        u.uz0.dlevel = hero.previous_level.level;
        u.utolev.dnum = hero.destination_level.dungeon;
        u.utolev.dlevel = hero.destination_level.level;
        u.umoved = hero.moved.into();
        u.umortality = hero.deaths;
        u.ugrave_arise = hero.rises_as.into();
        u.ulycn = hero.lycanthropy.0.into();
        u.ulevelmax = hero.max_experience_level;
        u.uhunger = hero.nutrition;
        u.uhs = hero.hunger_state;
        u.ublesscnt = hero.prayer_timeout;
        u.ublessed = hero.divine_protection;
        u.nv_range = hero.night_vision_range;
        u.xray_range = hero.xray_range;
        u.unblind_telepat_range = hero.unblind_telepathy_range;
        u.set_uhandedness(hero.handedness.into());
        u.set_usick_type(hero.sickness_type);
        u.set_uedibility(u32::from(hero.senses_edibility));
        u.ulevelpeak = hero.peak_experience_level;
        u.weapon_slots = hero.skill_slots;
        u.skills_advanced = hero.skills_advanced;
        u.skill_record = hero.skill_record.0;
        u.umconf = hero.confusing_touch;
        u.uhitinc = hero.to_hit_bonus;
        u.udaminc = hero.damage_bonus;
        u.uspellprot = hero.spell_protection;
        u.mcham = hero.vampire_species.0;
        u.utrap = hero.trap_turns;
        u.utraptype = hero.trap_type.0;
        u.umoney0 = hero.starting_gold as _;
        u.twoweap = hero.two_weapon.into();
        for (to, from) in u.weapon_skills.iter_mut().zip(hero.weapon_skills.iter()) {
            to.skill = from.skill;
            to.max_skill = from.max_skill;
            to.advance = from.advance;
        }
        u.uac = hero.armor_class;
        u.uluck = hero.luck;
        u.moreluck = hero.luck_bonus;
        u.urooms = hero.rooms.map(|c| c as _);
        u.urooms0 = hero.previous_rooms.map(|c| c as _);
        u.uentered = hero.entered_rooms.map(|c| c as _);
        u.ushops = hero.shops.map(|c| c as _);
        u.ushops0 = hero.previous_shops.map(|c| c as _);
        u.ushops_entered = hero.entered_shops.map(|c| c as _);
        u.ushops_left = hero.left_shops.map(|c| c as _);
        u.umovement = hero.movement;
        u.ux0 = hero.previous_position.x;
        u.uy0 = hero.previous_position.y;
        u.uexp = hero.experience;
        assert!(
            hero.stuck_to.is_none() && hero.steed.is_none(),
            "load_hero: a stuck or riding hero is not supported"
        );
        u.ustuck = std::ptr::null_mut();
        u.usteed = std::ptr::null_mut();
        u.set_uswallow(hero.swallowed.into());
        u.set_uinwater(hero.underwater.into());
        u.set_uburied(hero.buried.into());
        u.set_uundetected(hero.undetected.into());
        u.bc_felt = hero.ball_and_chain_felt.into();
        u.dx = hero.dx;
        u.dy = hero.dy;
        u.dz = hero.dz;
        u.uconduct.unvegetarian = hero.conduct.unvegetarian as _;
        u.uconduct.unvegan = hero.conduct.unvegan as _;
        u.uconduct.food = hero.conduct.food as _;
        u.uconduct.gnostic = hero.conduct.gnostic as _;
        u.uconduct.weaphit = hero.conduct.weapon_hits as _;
        u.uconduct.killer = hero.conduct.kills as _;
        u.uconduct.literate = hero.conduct.literate as _;
        u.uconduct.polypiles = hero.conduct.polymorphed_objects as _;
        u.uconduct.polyselfs = hero.conduct.polymorphed_self as _;
        u.uconduct.wishes = hero.conduct.wishes as _;
        u.uconduct.wisharti = hero.conduct.artifact_wishes as _;
        u.uconduct.hf_reserved1 = hero.conduct.hf_reserved1 as _;
        u.uconduct.sokocheat = hero.conduct.sokoban_cheats as _;
        u.uconduct.pets = hero.conduct.pets as _;
        u.uconduct.reserved1 = hero.conduct.reserved1 as _;
        u.uconduct.reserved2 = hero.conduct.reserved2 as _;
        u.uconduct.reserved3 = hero.conduct.reserved3 as _;
        // 5.0.1 calls the spare `failed_wishes`; the port has not caught up.
        u.uconduct.failed_wishes = hero.conduct.reserved4 as _;
        // SAFETY: as above.
        unsafe { (*(&raw mut g::gy)).youmonst.cham = hero.shapeshifter_species.0 };
    }

    pub fn hero(&self) -> Hero {
        use nethack_rs::hero::attributes::{Attributes, Properties, Property};
        // SAFETY: the oracle owns the C globals.
        let u = unsafe { &*(&raw const g::u) };
        Hero {
            saved_steed: None,
            saved_stuck_to: None,
            level: nethack_rs::dungeon::LevelAddress {
                dungeon: u.uz.dnum,
                level: u.uz.dlevel,
            },
            position: Coord { x: u.ux, y: u.uy },
            experience_level: u.ulevel,
            alignment: nethack_rs::game::HeroAlignment {
                kind: u.ualign.type_,
                record: u.ualign.record,
                abuse: u.ualign.abuse,
            },
            special_items: nethack_rs::game::HeroSpecialItems {
                amulet: u.uhave.amulet() != 0,
                bell: u.uhave.bell() != 0,
                book: u.uhave.book() != 0,
                menorah: u.uhave.menorah() != 0,
                quest_artifact: u.uhave.questart() != 0,
            },
            original_species: Species(u.umonster as i16),
            base_alignments: u.ualignbase,
            max_energy: u.uenmax,
            came_from: nethack_rs::dungeon::LevelAddress {
                dungeon: u.ucamefrom.dnum,
                level: u.ucamefrom.dlevel,
            },
            current_species: Species(u.umonnum as i16),
            attributes: Attributes { values: u.acurr.a },
            attribute_exercise: Attributes { values: u.aexe.a },
            attribute_bonus: Attributes { values: u.abon.a },
            attribute_max: Attributes { values: u.amax.a },
            attribute_temporary: Attributes { values: u.atemp.a },
            attribute_timeouts: Attributes { values: u.atime.a },
            hit_points: u.uhp,
            max_hit_points: u.uhpmax,
            peak_hit_points: u.uhppeak,
            energy: u.uen,
            peak_energy: u.uenpeak,
            hit_point_increases: u.uhpinc,
            energy_increases: u.ueninc,
            properties: Properties(u.uprops.map(|p| Property {
                extrinsic: WornSlots::from_bits_retain(p.extrinsic),
                blocked: WornSlots::from_bits_retain(p.blocked),
                intrinsic: p.intrinsic,
            })),
            roleplay: nethack_rs::hero::new_hero::RoleplayOptions {
                blind: u.uroleplay.blind != 0,
                nudist: u.uroleplay.nudist != 0,
                deaf: u.uroleplay.deaf != 0,
                pauper: u.uroleplay.pauper != 0,
                reroll: u.uroleplay.reroll != 0,
                bones_count: u.uroleplay.numbones,
                reroll_count: u.uroleplay.numrerolls,
            },
            previous_level: nethack_rs::dungeon::LevelAddress {
                dungeon: u.uz0.dnum,
                level: u.uz0.dlevel,
            },
            destination_level: nethack_rs::dungeon::LevelAddress {
                dungeon: u.utolev.dnum,
                level: u.utolev.dlevel,
            },
            moved: u.umoved != 0,
            deaths: u.umortality,
            rises_as: u.ugrave_arise as i16,
            lycanthropy: Species(u.ulycn as i16),
            max_experience_level: u.ulevelmax,
            nutrition: u.uhunger,
            hunger_state: u.uhs,
            prayer_timeout: u.ublesscnt,
            divine_protection: u.ublessed,
            night_vision_range: u.nv_range,
            xray_range: u.xray_range,
            unblind_telepathy_range: u.unblind_telepat_range,
            handedness: u.uhandedness() as u8,
            sickness_type: u.usick_type(),
            senses_edibility: u.uedibility() != 0,
            peak_experience_level: u.ulevelpeak,
            skill_slots: u.weapon_slots,
            skills_advanced: u.skills_advanced,
            skill_record: nethack_rs::hero::new_hero::SkillRecord(u.skill_record),
            confusing_touch: u.umconf,
            to_hit_bonus: u.uhitinc,
            damage_bonus: u.udaminc,
            spell_protection: u.uspellprot,
            // SAFETY: the oracle owns the C globals.
            shapeshifter_species: Species(unsafe { (*(&raw const g::gy)).youmonst.cham }),
            vampire_species: Species(u.mcham),
            trap_turns: u.utrap,
            trap_type: nethack_rs::dungeon::trap::HeroHold(u.utraptype),
            starting_gold: u.umoney0,
            two_weapon: u.twoweap != 0,
            weapon_skills: nethack_rs::hero::new_hero::Skills(u.weapon_skills.map(|s| {
                nethack_rs::hero::new_hero::Skill {
                    skill: s.skill,
                    max_skill: s.max_skill,
                    advance: s.advance,
                }
            })),
            armor_class: u.uac,
            luck: u.uluck,
            luck_bonus: u.moreluck,
            rooms: u.urooms.map(tables::c_char_byte),
            previous_rooms: u.urooms0.map(tables::c_char_byte),
            entered_rooms: u.uentered.map(tables::c_char_byte),
            shops: u.ushops.map(tables::c_char_byte),
            previous_shops: u.ushops0.map(tables::c_char_byte),
            entered_shops: u.ushops_entered.map(tables::c_char_byte),
            left_shops: u.ushops_left.map(tables::c_char_byte),
            movement: u.umovement,
            previous_position: Coord { x: u.ux0, y: u.uy0 },
            experience: u.uexp,
            swallowed: u.uswallow() != 0,
            stuck_to: {
                assert!(u.ustuck.is_null(), "hero(): a stuck hero is not supported");
                None
            },
            steed: {
                assert!(u.usteed.is_null(), "hero(): a riding hero is not supported");
                None
            },
            underwater: u.uinwater() != 0,
            buried: u.uburied() != 0,
            undetected: u.uundetected() != 0,
            ball_and_chain_felt: u.bc_felt as u8,
            ball_order: match u.bc_order {
                1 => nethack_rs::hero::ball_and_chain::BallOrder::ChainOnTop,
                2 => nethack_rs::hero::ball_and_chain::BallOrder::BallOnTop,
                _ => nethack_rs::hero::ball_and_chain::BallOrder::Apart,
            },
            glyph_under_ball: u.bglyph,
            glyph_under_chain: u.cglyph,
            gifts: u.ugifts,
            riding_turns: u.urideturns,
            dx: u.dx,
            dy: u.dy,
            dz: u.dz,
            events: nethack_rs::game::HeroEvents {
                minor_oracle: u.uevent.minor_oracle() != 0,
                major_oracle: u.uevent.major_oracle() != 0,
                read_tribute: u.uevent.read_tribute() != 0,
                quest_called: u.uevent.qcalled() != 0,
                quest_expelled: u.uevent.qexpelled() != 0,
                quest_completed: u.uevent.qcompleted() != 0,
                heard_tune: u.uevent.uheard_tune() as u8,
                opened_drawbridge: u.uevent.uopened_dbridge() != 0,
                invoked: u.uevent.invoked() != 0,
                gehennom_entered: u.uevent.gehennom_entered() != 0,
                hand_of_elbereth: u.uevent.uhand_of_elbereth() as u8,
                demigod: u.uevent.udemigod() != 0,
                felt_vibration: u.uevent.uvibrated() != 0,
                ascended: u.uevent.ascended() != 0,
                amulet_wish: u.uevent.amulet_wish() != 0,
            },
            invulnerable: u.uinvulnerable() != 0,
            fell_asleep_at: u.usleep,
            running_turn: u.last_str_turn,
            level_change_flags: i32::from(u.utotype),
            vault_turns: u.uinvault,
            creamed: u.ucreamed,
            spell_protection_timeout: u32::from(u.usptime),
            spell_protection_period: u32::from(u.uspmtime),
            gallop_turns: u.ugallop,
            polymorph_turns_left: u.mtimedone,
            own_attributes: Attributes { values: u.macurr.a },
            own_attribute_max: Attributes { values: u.mamax.a },
            own_female: u.mfemale() != 0,
            // SAFETY: the oracle owns the C globals.
            appearance_type: unsafe { (*(&raw const g::gy)).youmonst.m_ap_type },
            // SAFETY: as above.
            appearance: unsafe { (*(&raw const g::gy)).youmonst.mappearance },
            // SAFETY: as above; data is null or points into mons[].
            form_speed: unsafe {
                let data = (*(&raw const g::gy)).youmonst.data;
                data.as_ref().map_or(0, |data| data.mmove.into())
            },
            swallow_turns: u.uswldtim,
            intervention_countdown: u.udg_cnt,
            polymorph_hit_points: u.mh,
            polymorph_max_hit_points: u.mhmax,
            god_anger: u.ugangr,
            travel_goal: Coord { x: u.tx, y: u.ty },
            cleansed_at: u.ucleansed,
            score_experience: u.urexp,
            achievements: u.uachieved,
            conduct: {
                let c = &u.uconduct;
                nethack_rs::monster::pet::Conduct {
                    unvegetarian: c.unvegetarian,
                    unvegan: c.unvegan,
                    food: c.food,
                    gnostic: c.gnostic,
                    weapon_hits: c.weaphit,
                    kills: c.killer,
                    literate: c.literate,
                    polymorphed_objects: c.polypiles,
                    polymorphed_self: c.polyselfs,
                    wishes: c.wishes,
                    artifact_wishes: c.wisharti,
                    hf_reserved1: c.hf_reserved1,
                    sokoban_cheats: c.sokocheat,
                    pets: c.pets,
                    reserved1: c.reserved1,
                    reserved2: c.reserved2,
                    reserved3: c.reserved3,
                    reserved4: c.failed_wishes,
                }
            },
        }
    }

    /// Copies `level` into C `svl.level.locations`, `svr.rooms`,
    /// `gs.subrooms`, `gs.smeq`, `svd.doors`, `gs.stairs` and the floor
    /// objects (`fobj`).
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
                // SAFETY: struct rm is plain data; all zeroes is C's empty
                // location (STONE).
                *rm = unsafe { std::mem::zeroed() };
                rm.typ = cell.terrain as c::schar;
                rm.set_roomno(cell.room_no.into());
                rm.set_edge(cell.edge.into());
                rm.set_horizontal(cell.horizontal.into());
                rm.set_lit(cell.lit.into());
                rm.set_flags(cell.door_flags.into());
                rm.set_candig(cell.can_dig.into());
            }
        }

        svl.level.flags.nfountains = level.fountain_count;
        svl.level.flags.nsinks = level.sink_count;
        svl.level.flags.set_has_vault(level.has_vault.into());
        svl.level.flags.set_has_shop(level.has_shop.into());
        svl.level.flags.set_has_zoo(level.has_zoo.into());
        svl.level.flags.set_has_court(level.has_court.into());
        svl.level.flags.set_has_morgue(level.has_morgue.into());
        svl.level.flags.set_graveyard(level.graveyard.into());
        svl.level.flags.set_has_beehive(level.has_beehive.into());
        svl.level.flags.set_has_barracks(level.has_barracks.into());
        svl.level.flags.set_has_temple(level.has_temple.into());
        svl.level.flags.set_has_swamp(level.has_swamp.into());
        svl.level.flags.set_hardfloor(level.hard_floor.into());
        svl.level.flags.set_is_maze_lev(level.is_maze.into());
        svl.level.flags.set_corrmaze(level.corridor_maze.into());
        svl.level
            .flags
            .set_is_cavernous_lev(level.is_cavernous.into());
        svl.level.flags.set_arboreal(level.arboreal.into());
        svl.level.flags.set_noteleport(level.no_teleport.into());
        svl.level.flags.set_nommap(level.no_magic_mapping.into());
        svl.level.flags.set_hero_memory(level.hero_memory.into());
        svl.level.flags.set_shortsighted(level.short_sighted.into());
        svl.level
            .flags
            .set_sokoban_rules(level.sokoban_rules.into());
        svl.level.flags.set_has_town(level.has_town.into());
        svl.level
            .flags
            .set_rndmongen(level.random_monster_generation.into());
        svl.level.flags.set_deathdrops(level.death_drops.into());
        svl.level
            .flags
            .set_noautosearch(level.no_auto_search.into());
        svl.level.flags.set_fumaroles(level.fumaroles.into());
        svl.level.flags.set_stormy(level.stormy.into());
        svl.level.flags.temperature = level.temperature;
        assert!(
            level.engravings.is_empty(),
            "the oracle cannot load engravings yet"
        );
        // SAFETY: the oracle owns the C globals; any earlier engravings are
        // leaked, as a new level would not have them.
        unsafe { g::head_engr = std::ptr::null_mut() };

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

        for (c_smeq, &smeq) in gs.smeq.iter_mut().zip(&level.connected_room) {
            *c_smeq = smeq as c_int;
        }

        // SAFETY: the oracle owns the C globals; alloc_doors() grows
        // svd.doors whenever gd.doorindex reaches its allocation.
        unsafe {
            let svd = &mut *(&raw mut g::svd);
            let gd = &mut *(&raw mut g::gd);
            gd.doorindex = 0;
            for door in &level.doors {
                staticfn::alloc_doors();
                *svd.doors.add(gd.doorindex as usize) = c::coord {
                    x: door.x,
                    y: door.y,
                };
                gd.doorindex += 1;
            }
        }

        // SAFETY: the oracle owns the C globals. Each floor object is taken
        // off its lists before it is freed; mksobj_at() makes and places a
        // new one, as C level generation does.
        unsafe {
            let svl = &mut *(&raw mut g::svl);
            while !svl.level.objlist.is_null() {
                let object = svl.level.objlist;
                c::obj_extract_self(object);
                c::dealloc_obj(object);
            }
            for object in &level.objects {
                let object_type = match object.kind {
                    ObjectKind::Boulder => c::objects_nums_BOULDER,
                };
                c::mksobj_at(
                    object_type as c_int,
                    object.position.x,
                    object.position.y,
                    0,
                    0,
                );
            }
        }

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
    /// the oracle maps: every cell, the rooms and subrooms, the doors,
    /// `connected_room`, the stairs, the traps and the floor objects (oldest first, the reverse of `fobj`).
    /// `rects` is not mapped yet and keeps `expected`'s value: C keeps it in
    /// `static` variables of rect.c.
    /// Like [`Oracle::level`], for a level whose objects live in a game's
    /// object store, which callers compare separately: the legacy boulder
    /// list `Level::objects` keeps `expected`'s value.
    pub fn game_level(&self, expected: &Level) -> Level {
        let mut level = self.level(expected);
        level.objects = expected.objects.clone();
        level
    }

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
        // SAFETY: as above.
        let inv_pos = unsafe { (*(&raw const g::svi)).inv_pos };
        level.invocation_position = (inv_pos.x != 0).then_some(Coord {
            x: inv_pos.x,
            y: inv_pos.y,
        });
        for (x, column) in svl.level.locations.iter().enumerate() {
            for (y, rm) in column.iter().enumerate() {
                let cell = level.cell_mut(coord(x, y)).expect("in bounds");
                *cell = Cell {
                    terrain: terrain(rm.typ),
                    room_no: rm.roomno() as u8,
                    edge: rm.edge() != 0,
                    horizontal: rm.horizontal() != 0,
                    lit: rm.lit() != 0,
                    door_flags: rm.flags() as u8,
                    can_dig: rm.candig() != 0,
                };
            }
        }

        level.fountain_count = svl.level.flags.nfountains;
        level.sink_count = svl.level.flags.nsinks;
        level.has_vault = svl.level.flags.has_vault() != 0;
        level.has_shop = svl.level.flags.has_shop() != 0;
        level.has_zoo = svl.level.flags.has_zoo() != 0;
        level.has_court = svl.level.flags.has_court() != 0;
        level.has_morgue = svl.level.flags.has_morgue() != 0;
        level.graveyard = svl.level.flags.graveyard() != 0;
        level.has_beehive = svl.level.flags.has_beehive() != 0;
        level.has_barracks = svl.level.flags.has_barracks() != 0;
        level.has_temple = svl.level.flags.has_temple() != 0;
        level.has_swamp = svl.level.flags.has_swamp() != 0;
        level.hard_floor = svl.level.flags.hardfloor() != 0;
        level.is_maze = svl.level.flags.is_maze_lev() != 0;
        level.corridor_maze = svl.level.flags.corrmaze() != 0;
        level.is_cavernous = svl.level.flags.is_cavernous_lev() != 0;
        level.arboreal = svl.level.flags.arboreal() != 0;
        level.no_teleport = svl.level.flags.noteleport() != 0;
        level.no_magic_mapping = svl.level.flags.nommap() != 0;
        level.hero_memory = svl.level.flags.hero_memory() != 0;
        level.short_sighted = svl.level.flags.shortsighted() != 0;
        level.sokoban_rules = svl.level.flags.sokoban_rules() != 0;
        level.has_town = svl.level.flags.has_town() != 0;
        level.random_monster_generation = svl.level.flags.rndmongen() != 0;
        level.death_drops = svl.level.flags.deathdrops() != 0;
        level.no_auto_search = svl.level.flags.noautosearch() != 0;
        level.fumaroles = svl.level.flags.fumaroles() != 0;
        level.stormy = svl.level.flags.stormy() != 0;
        level.temperature = svl.level.flags.temperature;

        level.engravings.clear();
        // SAFETY: the C engraving list is well formed and its texts are
        // NUL-terminated.
        let mut ep = unsafe { g::head_engr };
        while !ep.is_null() {
            let e = unsafe { &*ep };
            let text = |i: usize| {
                unsafe { std::ffi::CStr::from_ptr(e.engr_txt[i]) }
                    .to_string_lossy()
                    .into_owned()
            };
            // How far C has moved text `i`'s pointer into its buffer; the
            // buffers follow the struct (C engr_text_space()).
            let skip = |i: usize| {
                let start = ep.wrapping_add(1) as usize + i * e.engr_szeach as usize;
                e.engr_txt[i] as usize - start
            };
            level
                .engravings
                .push(nethack_rs::action::engrave::Engraving {
                    position: nethack_data::support::coord::Coord {
                        x: e.engr_x,
                        y: e.engr_y,
                    },
                    actual: text(0),
                    remembered: text(1),
                    pristine: text(2),
                    time: e.engr_time,
                    kind: e.engr_type,
                    guards_objects: e.guardobjects() != 0,
                    no_wipeout: e.nowipeout() != 0,
                    read: e.eread() != 0,
                    revealed: e.erevealed() != 0,
                    actual_skip: skip(0),
                    remembered_skip: skip(1),
                });
            ep = e.nxt_engr;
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

        for (smeq, &c_smeq) in level.connected_room.iter_mut().zip(&gs.smeq) {
            *smeq = c_smeq as usize;
        }
        // SAFETY: the oracle owns the C globals, and svd.doors has
        // gd.doorindex entries.
        level.doors = unsafe {
            let svd = &*(&raw const g::svd);
            let gd = &*(&raw const g::gd);
            (0..gd.doorindex as usize)
                .map(|index| {
                    let door = *svd.doors.add(index);
                    Coord {
                        x: door.x,
                        y: door.y,
                    }
                })
                .collect()
        };

        level.objects.clear();
        let mut object = svl.level.objlist;
        // Level::objects is the legacy boulder list of the Level-only
        // corridor API; see `game_level` for levels with an object store.
        while !object.is_null() {
            // SAFETY: the C floor list is well formed.
            let o = unsafe { &*object };
            if u32::try_from(o.otyp).ok() == Some(c::objects_nums_BOULDER) {
                level.objects.push(LevelObject {
                    kind: ObjectKind::Boulder,
                    position: Coord { x: o.ox, y: o.oy },
                });
            }
            object = o.nobj;
        }
        level.objects.reverse();

        level.traps.clear();
        let mut c_trap = unsafe { (*(&raw const g::gf)).ftrap };
        while !c_trap.is_null() {
            // SAFETY: the C trap list is well formed.
            let trap = unsafe { &*c_trap };
            let launch_info =
                unsafe { std::slice::from_raw_parts((&raw const trap.vl).cast::<u8>(), 4) }
                    .try_into()
                    .expect("vlaunchinfo is four bytes");
            level.traps.push(nethack_rs::dungeon::trap::Trap {
                position: Coord {
                    x: trap.tx,
                    y: trap.ty,
                },
                destination: nethack_rs::dungeon::LevelAddress {
                    dungeon: trap.dst.dnum,
                    level: trap.dst.dlevel,
                },
                launch: Coord {
                    x: trap.launch.x,
                    y: trap.launch.y,
                },
                kind: trap.ttyp() as u8,
                seen: trap.tseen() != 0,
                once: trap.once() != 0,
                made_by_hero: trap.madeby_u() != 0,
                launch_info,
            });
            c_trap = trap.ntrap;
        }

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
pub fn assert_same_draws(c_draws: &[Draw], rust_draws: &[RngDraw], context: &str) {
    for (index, (c, rust)) in c_draws.iter().zip(rust_draws).enumerate() {
        let same = i64::from(c.bound) == i64::from(rust.bound)
            && i64::from(c.result) == i64::from(rust.result);
        if !same {
            // The draws before it, which usually show where the paths split.
            let before: String = (index.saturating_sub(24)..index)
                .map(|i| {
                    format!(
                        "\n  #{i}: rn2({}) = {} in {} | {}",
                        c_draws[i].bound,
                        c_draws[i].result,
                        c_draws[i].caller,
                        rust_draws[i].caller
                    )
                })
                .collect();
            panic!(
                "{context}: draw {index} differs: C rn2({}) = {} in {}, Rust rn2({}) = {} at {}\n\
                 previous draws (C caller | Rust caller):{before}",
                c.bound, c.result, c.caller, rust.bound, rust.result, rust.caller
            );
        }
    }
    let common = c_draws.len().min(rust_draws.len());
    let c_extra: Vec<String> = c_draws[common..]
        .iter()
        .take(5)
        .map(|d| format!("rn2({}) = {} in {}", d.bound, d.result, d.caller))
        .collect();
    let rust_extra: Vec<String> = rust_draws[common..]
        .iter()
        .take(5)
        .map(|d| format!("rn2({}) = {} at {}", d.bound, d.result, d.caller))
        .collect();
    assert_eq!(
        c_draws.len(),
        rust_draws.len(),
        "{context}: C made {} draws, Rust {}; the first {common} agree. \
         Next C draws: {c_extra:?}; next Rust draws: {rust_extra:?}",
        c_draws.len(),
        rust_draws.len(),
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
        c_level.doors, rust.doors,
        "{context}: doors: C left, Rust right"
    );
    assert_eq!(
        c_level.objects, rust.objects,
        "{context}: objects: C left, Rust right"
    );
    assert_eq!(
        c_level.connected_room, rust.connected_room,
        "{context}: smeq: C left, Rust right"
    );
    assert_eq!(
        c_level.stairs, rust.stairs,
        "{context}: stairs: C left, Rust right"
    );
    assert_eq!(
        c_level.traps, rust.traps,
        "{context}: traps: C left, Rust right"
    );
    assert_eq!(
        c_level.engravings, rust.engravings,
        "{context}: engravings: C left, Rust right"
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
    c_room.lx = room.low_x;
    c_room.hx = room.high_x;
    c_room.ly = room.low_y;
    c_room.hy = room.high_y;
    c_room.rtype = room.kind as u8 as c::schar;
    c_room.orig_rtype = room.original_kind as u8 as c::schar;
    c_room.rlit = room.lit.into();
    c_room.needfill = room.fill;
    c_room.needjoining = room.needs_joining.into();
    c_room.doorct = room.door_count as c::schar;
    c_room.fdoor = room.first_door as c_int;
    c_room.nsubrooms = room.subrooms.len() as c::schar;
    c_room.irregular = room.irregular.into();
    c_room.roomnoidx = room.index as c::schar;
    for (slot, &index) in c_room.sbrooms.iter_mut().zip(&room.subrooms) {
        // SAFETY: subroom indices are below MAXNROFROOMS.
        *slot = unsafe { subrooms.add(index) };
    }
}

fn read_room(c_room: &c::mkroom, subrooms: *mut c::mkroom) -> Room {
    let kind = RoomKind::from_c(c_room.rtype as u8)
        .unwrap_or_else(|| panic!("unknown C room type {}", c_room.rtype));
    Room {
        low_x: c_room.lx,
        high_x: c_room.hx,
        low_y: c_room.ly,
        high_y: c_room.hy,
        kind,
        original_kind: RoomKind::from_c(c_room.orig_rtype as u8)
            .unwrap_or_else(|| panic!("unknown C room type {}", c_room.orig_rtype)),
        fill: c_room.needfill,
        needs_joining: c_room.needjoining != 0,
        irregular: c_room.irregular != 0,
        index: c_room.roomnoidx as usize,
        lit: c_room.rlit != 0,
        door_count: c_room.doorct as usize,
        first_door: c_room.fdoor as usize,
        subrooms: c_room.sbrooms[..c_room.nsubrooms as usize]
            .iter()
            // SAFETY: every sbrooms entry points into gs.subrooms.
            .map(|&room| unsafe { room.offset_from(subrooms) } as usize)
            .collect(),
    }
}
