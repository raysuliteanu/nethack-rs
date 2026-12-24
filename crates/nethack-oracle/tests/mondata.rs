//! The monster-type predicates match C for every monster type: the
//! `mondata.h` macros (through `oracle/mondata_macros.c`) and the pure
//! `mondata.c` functions.

use std::ffi::c_int;

use nethack_data::tables::ids::{AD_ANY, AT_ANY, NUMMONS};
use nethack_data::tables::{AttackKind, DamageType, MONSTERS};
use nethack_oracle::tables::load_compiled_tables;
use nethack_oracle_sys as c;
use nethack_rs::monster::monster_type::{
    big_little_match, big_to_little, damage_type_seen_resistance, little_to_big, same_race,
};

unsafe extern "C" {
    fn nhrs_verysmall(mndx: c_int) -> c_int;
    fn nhrs_bigmonst(mndx: c_int) -> c_int;
    fn nhrs_immune_poisongas(mndx: c_int) -> c_int;
    fn nhrs_is_flyer(mndx: c_int) -> c_int;
    fn nhrs_is_floater(mndx: c_int) -> c_int;
    fn nhrs_is_clinger(mndx: c_int) -> c_int;
    fn nhrs_is_swimmer(mndx: c_int) -> c_int;
    fn nhrs_breathless(mndx: c_int) -> c_int;
    fn nhrs_amphibious(mndx: c_int) -> c_int;
    fn nhrs_cant_drown(mndx: c_int) -> c_int;
    fn nhrs_passes_walls(mndx: c_int) -> c_int;
    fn nhrs_amorphous(mndx: c_int) -> c_int;
    fn nhrs_noncorporeal(mndx: c_int) -> c_int;
    fn nhrs_tunnels(mndx: c_int) -> c_int;
    fn nhrs_needspick(mndx: c_int) -> c_int;
    fn nhrs_hides_under(mndx: c_int) -> c_int;
    fn nhrs_is_hider(mndx: c_int) -> c_int;
    fn nhrs_ceiling_hider(mndx: c_int) -> c_int;
    fn nhrs_haseyes(mndx: c_int) -> c_int;
    fn nhrs_eyecount(mndx: c_int) -> c_int;
    fn nhrs_nohands(mndx: c_int) -> c_int;
    fn nhrs_nolimbs(mndx: c_int) -> c_int;
    fn nhrs_notake(mndx: c_int) -> c_int;
    fn nhrs_has_head(mndx: c_int) -> c_int;
    fn nhrs_has_horns(mndx: c_int) -> c_int;
    fn nhrs_is_whirly(mndx: c_int) -> c_int;
    fn nhrs_flaming(mndx: c_int) -> c_int;
    fn nhrs_is_silent(mndx: c_int) -> c_int;
    fn nhrs_unsolid(mndx: c_int) -> c_int;
    fn nhrs_mindless(mndx: c_int) -> c_int;
    fn nhrs_humanoid(mndx: c_int) -> c_int;
    fn nhrs_is_animal(mndx: c_int) -> c_int;
    fn nhrs_slithy(mndx: c_int) -> c_int;
    fn nhrs_is_wooden(mndx: c_int) -> c_int;
    fn nhrs_thick_skinned(mndx: c_int) -> c_int;
    fn nhrs_hug_throttles(mndx: c_int) -> c_int;
    fn nhrs_digests(mndx: c_int) -> c_int;
    fn nhrs_enfolds(mndx: c_int) -> c_int;
    fn nhrs_slimeproof(mndx: c_int) -> c_int;
    fn nhrs_lays_eggs(mndx: c_int) -> c_int;
    fn nhrs_eggs_in_water(mndx: c_int) -> c_int;
    fn nhrs_regenerates(mndx: c_int) -> c_int;
    fn nhrs_perceives(mndx: c_int) -> c_int;
    fn nhrs_can_teleport(mndx: c_int) -> c_int;
    fn nhrs_control_teleport(mndx: c_int) -> c_int;
    fn nhrs_telepathic(mndx: c_int) -> c_int;
    fn nhrs_is_armed(mndx: c_int) -> c_int;
    fn nhrs_acidic(mndx: c_int) -> c_int;
    fn nhrs_poisonous(mndx: c_int) -> c_int;
    fn nhrs_carnivorous(mndx: c_int) -> c_int;
    fn nhrs_herbivorous(mndx: c_int) -> c_int;
    fn nhrs_metallivorous(mndx: c_int) -> c_int;
    fn nhrs_polyok(mndx: c_int) -> c_int;
    fn nhrs_is_shapeshifter(mndx: c_int) -> c_int;
    fn nhrs_is_undead(mndx: c_int) -> c_int;
    fn nhrs_is_were(mndx: c_int) -> c_int;
    fn nhrs_is_elf(mndx: c_int) -> c_int;
    fn nhrs_is_dwarf(mndx: c_int) -> c_int;
    fn nhrs_is_gnome(mndx: c_int) -> c_int;
    fn nhrs_is_orc(mndx: c_int) -> c_int;
    fn nhrs_is_human(mndx: c_int) -> c_int;
    fn nhrs_is_bat(mndx: c_int) -> c_int;
    fn nhrs_is_bird(mndx: c_int) -> c_int;
    fn nhrs_is_giant(mndx: c_int) -> c_int;
    fn nhrs_is_golem(mndx: c_int) -> c_int;
    fn nhrs_is_domestic(mndx: c_int) -> c_int;
    fn nhrs_is_demon(mndx: c_int) -> c_int;
    fn nhrs_is_mercenary(mndx: c_int) -> c_int;
    fn nhrs_is_male(mndx: c_int) -> c_int;
    fn nhrs_is_female(mndx: c_int) -> c_int;
    fn nhrs_is_neuter(mndx: c_int) -> c_int;
    fn nhrs_is_wanderer(mndx: c_int) -> c_int;
    fn nhrs_always_hostile(mndx: c_int) -> c_int;
    fn nhrs_always_peaceful(mndx: c_int) -> c_int;
    fn nhrs_extra_nasty(mndx: c_int) -> c_int;
    fn nhrs_strongmonst(mndx: c_int) -> c_int;
    fn nhrs_can_breathe(mndx: c_int) -> c_int;
    fn nhrs_cantwield(mndx: c_int) -> c_int;
    fn nhrs_could_twoweap(mndx: c_int) -> c_int;
    fn nhrs_cantweararm(mndx: c_int) -> c_int;
    fn nhrs_throws_rocks(mndx: c_int) -> c_int;
    fn nhrs_type_is_pname(mndx: c_int) -> c_int;
    fn nhrs_is_lord(mndx: c_int) -> c_int;
    fn nhrs_is_prince(mndx: c_int) -> c_int;
    fn nhrs_is_ndemon(mndx: c_int) -> c_int;
    fn nhrs_is_dlord(mndx: c_int) -> c_int;
    fn nhrs_is_dprince(mndx: c_int) -> c_int;
    fn nhrs_is_minion(mndx: c_int) -> c_int;
    fn nhrs_likes_gold(mndx: c_int) -> c_int;
    fn nhrs_likes_gems(mndx: c_int) -> c_int;
    fn nhrs_likes_objs(mndx: c_int) -> c_int;
    fn nhrs_likes_magic(mndx: c_int) -> c_int;
    fn nhrs_webmaker(mndx: c_int) -> c_int;
    fn nhrs_is_unicorn(mndx: c_int) -> c_int;
    fn nhrs_is_longworm(mndx: c_int) -> c_int;
    fn nhrs_is_covetous(mndx: c_int) -> c_int;
    fn nhrs_infravision(mndx: c_int) -> c_int;
    fn nhrs_infravisible(mndx: c_int) -> c_int;
    fn nhrs_is_displacer(mndx: c_int) -> c_int;
    fn nhrs_is_mplayer(mndx: c_int) -> c_int;
    fn nhrs_is_watch(mndx: c_int) -> c_int;
    fn nhrs_is_rider(mndx: c_int) -> c_int;
    fn nhrs_is_placeholder(mndx: c_int) -> c_int;
    fn nhrs_is_reviver(mndx: c_int) -> c_int;
    fn nhrs_unique_corpstat(mndx: c_int) -> c_int;
    fn nhrs_emits_light(mndx: c_int) -> c_int;
    fn nhrs_likes_lava(mndx: c_int) -> c_int;
    fn nhrs_pm_invisible(mndx: c_int) -> c_int;
    fn nhrs_likes_fire(mndx: c_int) -> c_int;
    fn nhrs_touch_petrifies(mndx: c_int) -> c_int;
    fn nhrs_flesh_petrifies(mndx: c_int) -> c_int;
    fn nhrs_passes_rocks(mndx: c_int) -> c_int;
    fn nhrs_is_mind_flayer(mndx: c_int) -> c_int;
    fn nhrs_is_vampire(mndx: c_int) -> c_int;
    fn nhrs_hates_light(mndx: c_int) -> c_int;
    fn nhrs_weirdnonliving(mndx: c_int) -> c_int;
    fn nhrs_nonliving(mndx: c_int) -> c_int;
    fn nhrs_completelyburns(mndx: c_int) -> c_int;
    fn nhrs_completelyrots(mndx: c_int) -> c_int;
    fn nhrs_completelyrusts(mndx: c_int) -> c_int;
    fn nhrs_vegan(mndx: c_int) -> c_int;
    fn nhrs_vegetarian(mndx: c_int) -> c_int;
    fn nhrs_corpse_eater(mndx: c_int) -> c_int;
}

/// Compares predicate `$name` for every monster type, C first.
macro_rules! assert_bool_macros {
    ($(($c:ident, $name:ident)),* $(,)?) => {
        for mndx in 0..NUMMONS {
            let ptr = &MONSTERS[mndx as usize];
            $(
                // SAFETY: each wrapper only reads mons[mndx].
                let c_value = unsafe { $c(c_int::from(mndx)) } != 0;
                assert_eq!(c_value, ptr.$name(), "{}({mndx})", stringify!($name));
            )*
        }
    };
}

#[test]
fn mondata_macros_match_c() {
    load_compiled_tables();
    assert_bool_macros!(
        (nhrs_verysmall, is_very_small),
        (nhrs_bigmonst, is_big),
        (nhrs_immune_poisongas, immune_poison_gas),
        (nhrs_is_flyer, is_flyer),
        (nhrs_is_floater, is_floater),
        (nhrs_is_clinger, is_clinger),
        (nhrs_is_swimmer, is_swimmer),
        (nhrs_breathless, breathless),
        (nhrs_amphibious, amphibious),
        (nhrs_cant_drown, cant_drown),
        (nhrs_passes_walls, passes_walls),
        (nhrs_amorphous, amorphous),
        (nhrs_noncorporeal, noncorporeal),
        (nhrs_tunnels, tunnels),
        (nhrs_needspick, needs_pick),
        (nhrs_hides_under, hides_under),
        (nhrs_is_hider, is_hider),
        (nhrs_ceiling_hider, ceiling_hider),
        (nhrs_haseyes, has_eyes),
        (nhrs_nohands, has_no_hands),
        (nhrs_nolimbs, has_no_limbs),
        (nhrs_notake, cant_pick_up),
        (nhrs_has_head, has_head),
        (nhrs_has_horns, has_horns),
        (nhrs_is_whirly, is_whirly),
        (nhrs_flaming, flaming),
        (nhrs_is_silent, is_silent),
        (nhrs_unsolid, unsolid),
        (nhrs_mindless, mindless),
        (nhrs_humanoid, humanoid),
        (nhrs_is_animal, is_animal),
        (nhrs_slithy, slithy),
        (nhrs_is_wooden, is_wooden),
        (nhrs_thick_skinned, thick_skinned),
        (nhrs_hug_throttles, hug_throttles),
        (nhrs_digests, digests),
        (nhrs_enfolds, enfolds),
        (nhrs_slimeproof, slimeproof),
        (nhrs_lays_eggs, lays_eggs),
        (nhrs_eggs_in_water, eggs_in_water),
        (nhrs_regenerates, regenerates),
        (nhrs_perceives, perceives),
        (nhrs_can_teleport, can_teleport),
        (nhrs_control_teleport, control_teleport),
        (nhrs_telepathic, telepathic),
        (nhrs_is_armed, is_armed),
        (nhrs_acidic, acidic),
        (nhrs_poisonous, poisonous),
        (nhrs_carnivorous, carnivorous),
        (nhrs_herbivorous, herbivorous),
        (nhrs_metallivorous, metallivorous),
        (nhrs_polyok, can_polymorph_into),
        (nhrs_is_shapeshifter, is_shapeshifter),
        (nhrs_is_undead, is_undead),
        (nhrs_is_were, is_were),
        (nhrs_is_elf, is_elf),
        (nhrs_is_dwarf, is_dwarf),
        (nhrs_is_gnome, is_gnome),
        (nhrs_is_orc, is_orc),
        (nhrs_is_human, is_human),
        (nhrs_is_bat, is_bat),
        (nhrs_is_bird, is_bird),
        (nhrs_is_giant, is_giant),
        (nhrs_is_golem, is_golem),
        (nhrs_is_domestic, is_domestic),
        (nhrs_is_demon, is_demon),
        (nhrs_is_mercenary, is_mercenary),
        (nhrs_is_male, is_male),
        (nhrs_is_female, is_female),
        (nhrs_is_neuter, is_neuter),
        (nhrs_is_wanderer, is_wanderer),
        (nhrs_always_hostile, always_hostile),
        (nhrs_always_peaceful, always_peaceful),
        (nhrs_extra_nasty, extra_nasty),
        (nhrs_strongmonst, is_strong),
        (nhrs_can_breathe, can_breathe),
        (nhrs_cantwield, cant_wield),
        (nhrs_could_twoweap, could_two_weapon),
        (nhrs_cantweararm, cant_wear_armor),
        (nhrs_throws_rocks, throws_rocks),
        (nhrs_type_is_pname, type_is_proper_name),
        (nhrs_is_lord, is_lord),
        (nhrs_is_prince, is_prince),
        (nhrs_is_ndemon, is_ordinary_demon),
        (nhrs_is_dlord, is_demon_lord),
        (nhrs_is_dprince, is_demon_prince),
        (nhrs_is_minion, is_minion),
        (nhrs_likes_gold, likes_gold),
        (nhrs_likes_gems, likes_gems),
        (nhrs_likes_objs, likes_objects),
        (nhrs_likes_magic, likes_magic),
        (nhrs_webmaker, webmaker),
        (nhrs_is_unicorn, is_unicorn),
        (nhrs_is_longworm, is_long_worm),
        (nhrs_is_covetous, is_covetous),
        (nhrs_infravision, infravision),
        (nhrs_infravisible, infravisible),
        (nhrs_is_displacer, is_displacer),
        (nhrs_is_mplayer, is_player_monster),
        (nhrs_is_watch, is_watch),
        (nhrs_is_rider, is_rider),
        (nhrs_is_placeholder, is_placeholder),
        (nhrs_is_reviver, is_reviver),
        (nhrs_unique_corpstat, unique_corpse_statue),
        (nhrs_likes_lava, likes_lava),
        (nhrs_pm_invisible, species_invisible),
        (nhrs_likes_fire, likes_fire),
        (nhrs_touch_petrifies, touch_petrifies),
        (nhrs_flesh_petrifies, flesh_petrifies),
        (nhrs_passes_rocks, passes_rocks),
        (nhrs_is_mind_flayer, is_mind_flayer),
        (nhrs_is_vampire, is_vampire),
        (nhrs_hates_light, hates_light),
        (nhrs_weirdnonliving, is_weird_nonliving),
        (nhrs_nonliving, nonliving),
        (nhrs_completelyburns, completely_burns),
        (nhrs_completelyrots, completely_rots),
        (nhrs_completelyrusts, completely_rusts),
        (nhrs_vegan, vegan),
        (nhrs_vegetarian, vegetarian),
        (nhrs_corpse_eater, corpse_eater),
    );
    for species in 0..NUMMONS {
        let ptr = &MONSTERS[species as usize];
        let species = c_int::from(species);
        // SAFETY: as above.
        unsafe {
            assert_eq!(
                nhrs_eyecount(species),
                ptr.eye_count(),
                "eyecount({species})"
            );
            assert_eq!(
                nhrs_emits_light(species),
                ptr.emits_light(),
                "emits_light({species})"
            );
        }
    }
}

#[test]
fn mondata_functions_match_c() {
    load_compiled_tables();
    for species in 0..NUMMONS {
        let rust = &MONSTERS[species as usize];
        // SAFETY: the tables are loaded and these functions only read them.
        unsafe {
            let ptr = (&raw mut nethack_oracle_sys::globals::mons)
                .cast::<c::permonst>()
                .add(species as usize);
            let context = format!("mons[{species}]");
            for atyp in AT_ANY..=255 {
                assert_eq!(
                    c::attacktype(ptr, atyp) != 0,
                    // AT_ANY (-1) is no attack type, which no attack has.
                    u8::try_from(atyp).is_ok_and(|kind| rust.has_attack_type(AttackKind(kind))),
                    "{context} attacktype {atyp}"
                );
            }
            for dtyp in AD_ANY..=255 {
                assert_eq!(
                    c::dmgtype(ptr, dtyp) != 0,
                    // AD_ANY (-1) is no damage type, which no attack has.
                    u8::try_from(dtyp).is_ok_and(|damage| rust.has_damage_type(DamageType(damage))),
                    "{context} dmgtype {dtyp}"
                );
            }
            assert_eq!(
                c::noattacks(ptr) != 0,
                rust.has_no_attacks(),
                "{context} noattacks"
            );
            assert_eq!(
                c::poly_when_stoned(ptr) != 0,
                rust.polymorphs_when_stoned(false),
                "{context}"
            );
            assert_eq!(
                c::ranged_attk(ptr) != 0,
                rust.has_ranged_attack(),
                "{context} ranged_attk"
            );
            assert_eq!(
                c::hates_silver(ptr) != 0,
                rust.hates_silver(),
                "{context} hates_silver"
            );
            assert_eq!(
                c::hates_blessings(ptr) != 0,
                rust.hates_blessings(),
                "{context}"
            );
            assert_eq!(
                c::passes_bars(ptr) != 0,
                rust.passes_bars(),
                "{context} passes_bars"
            );
            assert_eq!(
                c::sliparm(ptr) != 0,
                rust.slips_out_of_armor(),
                "{context} sliparm"
            );
            assert_eq!(
                c::breakarm(ptr) != 0,
                rust.breaks_armor(),
                "{context} breakarm"
            );
            assert_eq!(c::sticks(ptr) != 0, rust.sticks(), "{context} sticks");
            assert_eq!(
                c::cantvomit(ptr) != 0,
                rust.cant_vomit(),
                "{context} cantvomit"
            );
            assert_eq!(c::num_horns(ptr), rust.horn_count(), "{context} num_horns");
        }
    }
}

#[test]
fn mondata_pairs_and_growth_match_c() {
    load_compiled_tables();
    let mons = (&raw mut nethack_oracle_sys::globals::mons).cast::<c::permonst>();
    for m1 in 0..NUMMONS {
        let m = c_int::from(m1);
        // SAFETY: these functions only read the loaded tables.
        unsafe {
            assert_eq!(c::little_to_big(m), little_to_big(m), "little_to_big({m})");
            assert_eq!(c::big_to_little(m), big_to_little(m), "big_to_little({m})");
            assert_eq!(
                c::olfaction(mons.add(m1 as usize)) != 0,
                MONSTERS[m1 as usize].olfaction()
            );
            for m2 in 0..NUMMONS {
                let n = c_int::from(m2);
                assert_eq!(
                    c::same_race(mons.add(m1 as usize), mons.add(m2 as usize)) != 0,
                    same_race(&MONSTERS[m1 as usize], &MONSTERS[m2 as usize]),
                    "same_race({m}, {n})"
                );
                assert_eq!(
                    c::big_little_match(m, n) != 0,
                    big_little_match(m, n),
                    "big_little_match({m}, {n})"
                );
            }
        }
    }
    for adtyp in 0..=255u8 {
        // SAFETY: a pure conversion.
        assert_eq!(
            unsafe { c::cvt_adtyp_to_mseenres(adtyp) },
            damage_type_seen_resistance(DamageType(adtyp))
        );
    }
}

/// C string results compare as Rust strings.
unsafe fn c_text(p: *const std::ffi::c_char) -> String {
    // SAFETY: the caller passes a C string.
    unsafe { std::ffi::CStr::from_ptr(p) }
        .to_string_lossy()
        .into_owned()
}

#[test]
fn mondata_strength_and_verbs_match_c() {
    load_compiled_tables();
    let mons = (&raw mut nethack_oracle_sys::globals::mons).cast::<c::permonst>();
    for species in 0..NUMMONS {
        let rust = &MONSTERS[species as usize];
        let context = format!("mons[{species}]");
        // SAFETY: these functions only read the loaded tables.
        unsafe {
            let ptr = mons.add(species as usize);
            assert_eq!(
                c::mstrength(ptr),
                rust.monster_strength(),
                "{context} mstrength"
            );
            for def in ["walk", "Walk", "run", "Run"] {
                let cdef = std::ffi::CString::new(def).expect("no NUL");
                assert_eq!(
                    c_text(c::locomotion(ptr, cdef.as_ptr())),
                    rust.locomotion(def),
                    "{context} locomotion {def}"
                );
                assert_eq!(
                    c_text(c::stagger(ptr, cdef.as_ptr())),
                    rust.stagger(def),
                    "{context} stagger {def}"
                );
            }
            for i in 0..rust.attacks.len() {
                let attack = (&raw mut (*ptr).mattk).cast::<c::attack>().add(i);
                assert_eq!(
                    c_text(c::on_fire(ptr, attack)),
                    rust.on_fire(&rust.attacks[i]),
                    "{context} on_fire attack {i}"
                );
            }
            let mut cloud = std::ptr::null();
            let what = c_text(c::msummon_environ(ptr, &mut cloud));
            assert_eq!(
                (what.as_str(), c_text(cloud).as_str()),
                rust.summon_environment(),
                "{context} msummon_environ"
            );
        }
    }
    for prop in 0..=255u8 {
        // SAFETY: a pure conversion.
        assert_eq!(
            unsafe { c::cvt_prop_to_mseenres(prop) },
            nethack_rs::monster::monster_type::property_seen_resistance(prop),
            "cvt_prop_to_mseenres({prop})"
        );
    }
}

/// `name_to_monster_plus` gives C's type, rest of input and gender for every
/// monster name in many forms, the alternate spellings and rank titles.
#[test]
fn name_to_monplus_matches_c() {
    load_compiled_tables();
    let mut names: Vec<String> = Vec::new();
    for m in MONSTERS.iter().take(NUMMONS as usize) {
        for name in m.names.into_iter().flatten() {
            for form in [
                name.to_owned(),
                name.to_uppercase(),
                format!("{name} corpse"),
                format!("{name}s"),
                format!("{name}es figurine"),
                format!("{name}'s"),
                format!("a {name}"),
                format!("the {name} statue"),
                format!("{}ies", name.trim_end_matches('y')),
                format!("{}ves", name.trim_end_matches('f')),
                name[..name.len() / 2].to_owned(),
            ] {
                names.push(form);
            }
        }
    }
    for role in nethack_data::tables::ROLES.iter() {
        for rank in role.rank {
            names.extend(rank.male.map(|t| format!("{t} of Foo")));
            names.extend(rank.female.map(str::to_owned));
        }
    }
    names.extend(
        [
            "grey dragon",
            "master mindflayers",
            "high priestess",
            "elf lady's",
            "incubi",
            "succubi corpse",
            "fire vortices",
            "energy vortices x",
            "zombies",
            "ettin zombie corpse",
            "ettin",
            "werewolf",
            "human werewolf",
            "wolf werewolf",
            "invisible stalker",
            "genie",
            "ki rin",
            "Erinyes",
            "masterlich",
            "master of thieves",
            "an elf",
            "",
            "x",
            "the",
            "a ",
        ]
        .map(str::to_owned),
    );
    for name in names {
        for initial in [-1, 0, 2] {
            let cname = std::ffi::CString::new(name.as_str()).expect("no NUL");
            let mut c_rest: *const std::ffi::c_char = std::ptr::null();
            let mut c_gender = initial;
            // SAFETY: a lookup in the loaded tables; the rest points into
            // `cname`.
            let c_pm = unsafe { c::name_to_monplus(cname.as_ptr(), &mut c_rest, &mut c_gender) };
            let c_offset =
                (!c_rest.is_null()).then(|| unsafe { c_rest.offset_from(cname.as_ptr()) } as usize);
            let mut gender = initial;
            let (pm, offset) =
                nethack_rs::monster::monster_type::name_to_monster_plus(&name, Some(&mut gender));
            assert_eq!(
                (c_pm, c_offset, c_gender),
                (i32::from(pm.0), offset, gender),
                "name_to_monplus({name:?}), gender from {initial}"
            );
        }
    }
}
