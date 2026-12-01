//! `Game::role_init` and `Game::rigid_role_checks` match C for every
//! combination of role, race, gender and alignment options, with and
//! without a role filter: the resulting choices, the hero's role and race,
//! the quest monsters, the pantheon and the RNG draws.

use std::ffi::c_char;

use nethack_oracle::tables::{c_monsters, c_objects, c_race, c_role};
use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::game::Game;
use nethack_rs::role::{self as r, NUM_ROLES, ROLE_NONE, ROLE_RANDOM, RoleFilter};

#[test]
fn role_constants_match_c() {
    assert_eq!(r::ROLE_NONE, g::ROLE_NONE);
    assert_eq!(r::ROLE_RANDOM, g::ROLE_RANDOM);
    assert_eq!(r::ROLE_RACEMASK as u16 as u32, g::ROLE_RACEMASK);
    assert_eq!(r::ROLE_GENDMASK as u16 as u32, g::ROLE_GENDMASK);
    assert_eq!(r::ROLE_ALIGNMASK as u16 as u32, g::ROLE_ALIGNMASK);
    assert_eq!(r::ROLE_GENDERS as u32, g::ROLE_GENDERS);
    assert_eq!(r::ROLE_ALIGNS as u32, g::ROLE_ALIGNS);
    assert_eq!(NUM_ROLES as u32, g::NUM_ROLES);
    // C enum types are signed or unsigned depending on the lane.
    assert_eq!(i64::from(r::PM_CLERIC), i64::from(c::monnums_PM_CLERIC));
    assert_eq!(i64::from(r::MS_LEADER), i64::from(c::ms_sounds_MS_LEADER));
    assert_eq!(i64::from(r::MS_NEMESIS), i64::from(c::ms_sounds_MS_NEMESIS));
    assert_eq!(
        i64::from(r::P_CLERIC_SPELL),
        i64::from(c::p_skills_P_CLERIC_SPELL)
    );
    let m2 = [
        (r::M2_MALE, g::M2_MALE),
        (r::M2_FEMALE, g::M2_FEMALE),
        (r::M2_NEUTER, g::M2_NEUTER),
        (r::M2_HOSTILE, g::M2_HOSTILE),
        (r::M2_PEACEFUL, g::M2_PEACEFUL),
        (r::M2_STALK, g::M2_STALK),
        (r::M2_NASTY, g::M2_NASTY),
    ];
    for (rust, c) in m2 {
        assert_eq!(rust, u64::from(c));
    }
    let m3 = [
        (r::M3_WANTSARTI, g::M3_WANTSARTI),
        (r::M3_WAITFORU, g::M3_WAITFORU),
        (r::M3_CLOSE, g::M3_CLOSE),
    ];
    for (rust, c) in m3 {
        assert_eq!(u32::from(rust), c);
    }
}

/// The role options of one case.
#[derive(Clone, Copy, Debug)]
struct Choices {
    role: i32,
    race: i32,
    gend: i32,
    align: i32,
    female: bool,
}

/// Role filters: none, some roles excluded, and humans and lawfuls excluded.
fn filters() -> [RoleFilter; 3] {
    let mut roles = RoleFilter::default();
    for excluded in [0, 3, 12] {
        roles.roles[excluded] = true;
    }
    let human_lawful = RoleFilter {
        mask: nethack_rs::tables::RACES[0].selfmask | nethack_rs::tables::ALIGNS[0].allow,
        ..RoleFilter::default()
    };
    [RoleFilter::default(), roles, human_lawful]
}

/// Every combination of the given option values.
fn all_choices(roles: &[i32], races: &[i32], gends: &[i32], aligns: &[i32]) -> Vec<Choices> {
    let mut all = Vec::new();
    for &role in roles {
        for &race in races {
            for &gend in gends {
                for &align in aligns {
                    for female in [false, true] {
                        all.push(Choices {
                            role,
                            race,
                            gend,
                            align,
                            female,
                        });
                    }
                }
            }
        }
    }
    all
}

/// Starts a C game from the compiled tables with `choices`, `rfilter` and
/// player name `plname`.
fn load_c(choices: Choices, rfilter: &RoleFilter, plname: &str) {
    // SAFETY: the oracle owns the C globals.
    unsafe {
        c::objects_globals_init();
        c::monst_globals_init();
        let flags = &mut *(&raw mut g::flags);
        flags.initrole = choices.role;
        flags.initrace = choices.race;
        flags.initgend = choices.gend;
        flags.initalign = choices.align;
        flags.female = choices.female.into();
        flags.pantheon = -1;
        let svp = &mut *(&raw mut g::svp);
        svp.plname = [0; g::PL_NSIZ as usize];
        for (to, &from) in svp.plname.iter_mut().zip(plname.as_bytes()) {
            *to = from as c_char;
        }
        svp.pl_character = [0; g::PL_CSIZ as usize];
        let gr = &mut *(&raw mut g::gr);
        gr.rfilter.roles = rfilter.roles.map(Into::into);
        gr.rfilter.mask = rfilter.mask;
    }
}

fn rust_game(seed: u64, choices: Choices, rfilter: &RoleFilter, plname: &str) -> Game {
    let mut game = Game::new(seed, seed);
    game.flags.initrole = choices.role;
    game.flags.initrace = choices.race;
    game.flags.initgend = choices.gend;
    game.flags.initalign = choices.align;
    game.flags.female = choices.female;
    game.flags.pantheon = -1;
    game.plname = plname.to_owned();
    game.rfilter = *rfilter;
    game.rng.start_trace();
    game
}

fn c_text(text: &[c_char]) -> String {
    assert!(text.contains(&0), "C names are NUL-terminated");
    // SAFETY: the array holds a NUL, so the string ends inside it.
    unsafe { std::ffi::CStr::from_ptr(text.as_ptr()) }
        .to_str()
        .expect("names are UTF-8")
        .to_owned()
}

/// Compares the role options in C `flags` with `game`'s.
fn assert_same_choices(game: &Game, context: &str) {
    // SAFETY: the oracle owns the C globals.
    let flags = unsafe { &*(&raw const g::flags) };
    assert_eq!(
        (
            flags.initrole,
            flags.initrace,
            flags.initgend,
            flags.initalign,
            flags.female != 0,
            flags.pantheon,
        ),
        (
            game.flags.initrole,
            game.flags.initrace,
            game.flags.initgend,
            game.flags.initalign,
            game.flags.female,
            game.flags.pantheon,
        ),
        "{context}: role, race, gender, alignment, female, pantheon"
    );
}

#[test]
fn role_init_matches_c() {
    let mut oracle = Oracle::new();
    let roles: Vec<i32> = (-2..NUM_ROLES as i32 + 1).collect();
    let races: Vec<i32> = (-1..6).collect();
    let cases = all_choices(&roles, &races, &[-1, 0, 1, 2], &[-1, 0, 1, 2, 3]);
    let names = [
        "Oracle",
        "Oracle-Pri-elf-fem-cha",
        "Or,acle-wiz-@",
        "Oracle--x-",
    ];
    let mut seed = 0;
    for (case, &choices) in cases.iter().enumerate() {
        for (filter_index, rfilter) in filters().iter().enumerate() {
            let plname = names[(case + filter_index) % names.len()];
            seed += 1;
            let context = format!("seed {seed}, {choices:?}, filter {filter_index}, {plname:?}");
            load_c(choices, rfilter, plname);
            oracle.seed(seed, seed);
            // SAFETY: role_init() reads the options set above and the
            // compiled tables; the name is not empty, so it asks nothing.
            let ((), c_draws) = oracle.call(|| unsafe { c::role_init() });

            let mut game = rust_game(seed, choices, rfilter, plname);
            game.role_init();
            assert_same_draws(&c_draws, &game.rng.take_trace(), &context);
            assert_same_choices(&game, &context);

            // SAFETY: as above.
            let (gu, svp, svq) = unsafe {
                (
                    &*(&raw const g::gu),
                    &*(&raw const g::svp),
                    &*(&raw const g::svq),
                )
            };
            assert_eq!(c_text(&svp.plname), game.plname, "{context}: plname");
            assert_eq!(
                c_text(&svp.pl_character),
                game.pl_character,
                "{context}: pl_character"
            );
            assert_eq!(c_role(&gu.urole), game.urole, "{context}: urole");
            assert_eq!(c_race(&gu.urace), game.urace, "{context}: urace");
            let status = &svq.quest_status;
            assert_eq!(
                (status.ldrgend(), status.nemgend(), status.godgend()),
                (
                    game.quest_status.ldrgend.into(),
                    game.quest_status.nemgend.into(),
                    game.quest_status.godgend.into()
                ),
                "{context}: leader, nemesis and god genders"
            );
            assert!(c_monsters() == game.monsters, "{context}: mons[]");
            assert!(c_objects() == game.objects.classes, "{context}: objects[]");
        }
    }
}

#[test]
fn rigid_role_checks_match_c() {
    let mut oracle = Oracle::new();
    let roles: Vec<i32> = (-2..NUM_ROLES as i32).collect();
    let cases = all_choices(
        &roles,
        &[-2, -1, 0, 1, 2, 3, 4],
        &[-2, -1, 0, 1],
        &[-2, -1, 0, 1, 2],
    );
    let mut seed = 0;
    for &choices in &cases {
        for (filter_index, rfilter) in filters().iter().enumerate() {
            seed += 1;
            let context = format!("seed {seed}, {choices:?}, filter {filter_index}");
            load_c(choices, rfilter, "Oracle");
            oracle.seed(seed, seed);
            // SAFETY: rigid_role_checks() reads and sets the role options.
            let ((), c_draws) = oracle.call(|| unsafe { c::rigid_role_checks() });

            let mut game = rust_game(seed, choices, rfilter, "Oracle");
            game.rigid_role_checks();
            assert_same_draws(&c_draws, &game.rng.take_trace(), &context);
            assert_same_choices(&game, &context);
        }
    }
    assert!(
        cases
            .iter()
            .any(|c| c.role == ROLE_RANDOM && c.race == ROLE_NONE)
    );
}
