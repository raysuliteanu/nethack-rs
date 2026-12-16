# Naming cleanup: open questions

Questions raised during the naming cleanup (see "Naming" in `AGENTS.md`).
Each has the choice made so far, with the answer inline. Settled answers
are marked in bold. Items deferred to post-port are tracked from "After
parity" in `porting-plan.md`; delete this file once they are done.

## Modules

1. `do_c.rs` (C `do.c`) holds stairs and level changes, plus dropping and
   falling objects. Renamed to `stairs_and_dropping.rs`. Split it, or a
   better name?
   For now it's fine.
   **Done.**
2. `mon.rs` (C `mon.c`) is renamed `monster_turn.rs` for what it holds now
   (movement allotments, the monster turn). `mon.c` also covers death and
   other lifecycle code that will land somewhere; `monster.rs` has
   `mongone()` and `dmonsfree()` already. OK?
   ok
   **Done.**
3. Kept as they are because they are game words or already clear: `apply`,
   `artifact`, `calendar`, `container`, `corridor`, `detect`, `display`,
   `dungeon`, `dungeon_init`, `eat`, `engrave`, `flags`, `game`, `level`,
   `light`, `lock`, `lua`, `pickup`, `potion`, `read`, `region`, `rng`,
   `role`, `rumors`, `save`, `sounds`, `spell`, `startup`, `symbols`,
   `teleport`, `trap`, `vision`, `weapon`, `wield`, `window`, `worm`,
   `worn`, `write`, `zap`, `c_qsort`. Any of these you want renamed?
   no, they're fine
   **Done.**
4. The `lua/` submodules `des.rs` and `obj.rs` are named after the Lua
   tables scripts call (`des`, `obj`), so they keep those names.
   `nhcore.rs` became `core_state.rs` (`core` would shadow the `core`
   crate). OK?
    ok
   **Done.**

## Types

1. `Coordxy`, `XInt8`, `XInt16` (`lib.rs`) are aliases for C's `coordxy`,
   `xint8`, `xint16` (`i16`, `i8`, `i16`). Kept for now. Replace them with
   the plain integer types, or give `Coordxy` a descriptive name?
   for now this is ok
   **Done.**
2. Kept: `Rect`/`RectList` (`Rect` is a common Rust name), `Tm` (libc's
   `struct tm`), `Lifelists` (a birdwatcher's "life list" of monsters seen
   and photographed), the `lua_*`/`luaL_Reg` FFI types (Lua's C API).
   ok
   **Done.**
3. C `struct Align` (an entry of `aligns[]`, the alignment choices at
   character creation) became `AlignmentChoice`, since `Alignment` is the
   dungeon alignment enum. OK?
   ok
   **Done.**
4. C `struct edog`, `emin`, `epri`, `eshk` became `PetMemory`,
   `MinionInfo`, `PriestInfo`, `ShopkeeperInfo`; `mextra` and `oextra`
   became `MonsterExtensions` and `ObjectExtensions`. OK?
   ok
   **Done.**
5. C `victual_info` became `MealInfo`; the other `ActionContext` members
   keep their `*Info` names (`DigInfo`, `TinInfo`, ...). OK?
   ok
   **Done.**

## Fields

 1. `Flags` and `InstanceFlags` (C `flags`, `iflags`): most fields are
    named after the options players set in their config (`autopickup`,
    `pickup_burden`, `menu_style`, ...), so they keep those names for now.
    Some `iflags` fields are internal (`purge_monsters`, `in_lua`, the
    `wc_*`/`wc2_*` window capabilities). Rename the internal ones, all of
    them, or none?
    rename internal ones as needed
   **Done: the internal fields are renamed (`pickup` is `autopickup`, `purge_monsters` is `monsters_to_purge`, ...); option-named fields keep their names.**
 2. `ObjectType::oc1` and `oc2` (C `oc_oc1`, `oc_oc2`) are overloaded: to-hit
    bonus or armor class, and spellbook level or magic cancellation. Kept.
    Better names?
    let's discuss options
   **Done: the fields are `extra1`, `extra2`, read through `to_hit_bonus()`, `armor_class()`, `magic_cancellation()` and `spell_level()`.**
 3. `Object::spe` became `special` (enchantment, charges, candles, and a
    dozen other uses). `enchantment` reads better in most places but is
    wrong for wands and tins. OK?
    ok
   **Done.**
 4. `Object::otyp` became `kind` (an index into `objects[]`) and
    `Monster::data` became `species` (the current form). OK?
    ok
   **Done.**
 5. `Monster::mux`/`muy` became `believed_hero_x`/`believed_hero_y`
    (where the monster thinks the hero is; migration reuses them for the
    destination level). OK?
    ok
   **Done.**
 6. `Game::multi` became `multi_turn` (commands still to repeat if
    positive, turns the hero is helpless if negative). Better name?
    multi_turn is ok
   **Done.**
 7. `Hero::youmonst_cham` and `Hero::mcham` became `shapeshifter_species`
    and `vampire_species`. OK?
    ok
   **Done.**

## Functions

 1. Commands (C `do*()`) take a `_command` suffix: `doapply()` is
    `apply_command()`, `dodown()` is `down_command()`, `ddoinv()` is
    `inventory_command()`. OK, or another convention?
    ok
   **Done.**
 2. Object names (`objnam.c`): `xname` is `object_name`, `doname` is
    `full_object_name`, `yname` is `your_object_name`, `aobjnam` is
    `object_name_with_verb`, `tobjnam` is `the_object_with_verb`, and C's
    capitalizing variants (`Doname2()`, `Yname2()`, ...) take a
    `_capitalized` suffix. OK?
    ok
   **Done.**
 3. `pline()` and its family became `print_message()`,
    `print_message_the()`, `print_message_at()`, `urgent_message()`, ...
    OK?
    ok
   **Done.**
 4. The window port trait methods were renamed too (`getlin` is
    `get_line`, `curs` is `set_cursor`, `nh_poskey` is `poll_key`,
    `init_nhwindows` is `init_window_port`). OK?
    ok
   **Done.**
 5. Lua callbacks: `lspo_*` (the `des.*` functions) are `des_*`, and
    `l_obj_*` are `obj_*`, after the Lua names scripts use. OK?
    ok
   **Done.**
 6. `mondata.h` predicates: `nohands` is `has_no_hands`, `bigmonst` is
    `is_big`, `notake` is `cant_pick_up`, `polyok` is
    `can_polymorph_into`, `attacktype` is `has_attack_type`, ... OK?
    ok
   **Done.**
 7. The dice helpers `rn2`, `rnd`, `rn1`, `rnl`, `rne`, `rnz` and `d` keep
    their names: they are NetHack's own vocabulary and appear in the RNG
    trace tooling. Rename them?
    let's discuss
   **Done: `below`, `roll`, `range`, `dice`, `luck_adjusted`, `exponential` and `rnz_distribution`.**
 8. `special_level.rs`'s `mkgrave()` became `make_room_grave()` because
    `special_rooms.rs` already has `make_grave()`; several such pairs got
    a qualifier (`make_level_corridors()` next to `Level::make_corridors()`,
    `set_terrain_of()`, `level_terrain_at()`). Worth merging or
    distinguishing better post-port?
    we can do this post-port
   **Deferred to post-port.**

## Variables and constants

 1. Only the common C local names were renamed: `otmp`, `obj`, `mtmp`,
    `mon`, `croom`, `mndx`, `mnum`, `cnt`, `otyp`, `oclass`, `lev`, `sym`,
    `ux`, `uy` and `ptr`. Others remain (`typ`, `pm`, `mx`/`my`, `ox`/`oy`,
    `xx`/`yy`, `nx`/`ny`, `buf`, `tmp`, ...). Another pass, and for which?
    let's discuss
   **Done: `typ`, `pm`, `mx`/`my`, `ox`/`oy` and `nx`/`ny` are renamed by what each holds (`terrain`, `species`, `monster_x`, `object_x`, `next_x`, `mid_x`, `origin_x`, ...); the few whose meaning is local (maze cell widths, some parameters) keep their names. `xx`/`yy`, `buf` and `tmp` stay.**
 2. Constants mirror C macro families (`PM_*`, `S_*`, `AD_*`, `AT_*`,
    `D_*`, `W_*`, `MS_*`, `MM_*`, `G_*`, `M1_*`, `SPFX_*`, `BL_*`, ...;
    about 2600 outside the generated tables). Only `M_AP_*` became
    `APPEARANCE_*`. Which families, if any, should be expanded?
    let's discuss
   **Deferred to post-port: the game-vocabulary families (`PM_*`, `ART_*`, object names, `S_*`, `AD_*`, `AT_*`, `M1_*`..`M3_*`, `SPFX_*`) keep their names; the others (`D_*`, `W_*`, `MM_*`, `G_*`, `BL_*`, `LR_*`, `MIGR_*`, ...) are named when they become enums or bitflag types after parity.**
 3. `Monster::species` (C `data`) and `Monster::species_index` (C `mnum`)
    hold the same index, as C's pointer and number do. Keep both until
    the save codec (Phase 10) settles it?
    ok
   **Done.**
 4. Comments that name C items keep the C names. Some backticked names in
    comments were left alone because they are ambiguous (`otyp`, `mnum`,
    `spe` mean different things in different places). Those can be
    reviewed by hand if you want.
    ok let's review each situation
   **Done: doc comments that named a renamed parameter now use its new name (93 lines, plus a few by hand); references that are really to C read as C references (`o_id`, the `wizard`/`discover` globals, the `align` option).**
 5. The files ported up to Phase 8 still had other abbreviated C names for
    locals, parameters and some functions and fields (`uwep`, `ltyp`,
    `seenv`, `invlet`, `bot()`, `t_at()`, `gameover`, ...).
   **Done: spelled out by what each holds (`weapon`, `terrain`, `seen_angles`, `inventory_letter`, `update_status_lines()`, `trap_at()`, `game_over`). Constants, `xx`/`yy`, `buf` and `tmp` stay, as decided above. `C:` markers were checked against the C source.**
