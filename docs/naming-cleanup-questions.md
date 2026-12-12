# Naming cleanup: open questions

Questions raised during the naming cleanup (see "Naming" in `AGENTS.md`).
Each has the choice made so far; answer inline and the change will be
revisited. This file is deleted once every question is settled.

## Modules

1. `do_c.rs` (C `do.c`) holds stairs and level changes, plus dropping and
   falling objects. Renamed to `stairs_and_dropping.rs`. Split it, or a
   better name?
2. `mon.rs` (C `mon.c`) is renamed `monster_turn.rs` for what it holds now
   (movement allotments, the monster turn). `mon.c` also covers death and
   other lifecycle code that will land somewhere; `monster.rs` has
   `mongone()` and `dmonsfree()` already. OK?
3. Kept as they are because they are game words or already clear: `apply`,
   `artifact`, `calendar`, `container`, `corridor`, `detect`, `display`,
   `dungeon`, `dungeon_init`, `eat`, `engrave`, `flags`, `game`, `level`,
   `light`, `lock`, `lua`, `pickup`, `potion`, `read`, `region`, `rng`,
   `role`, `rumors`, `save`, `sounds`, `spell`, `startup`, `symbols`,
   `teleport`, `trap`, `vision`, `weapon`, `wield`, `window`, `worm`,
   `worn`, `write`, `zap`, `c_qsort`. Any of these you want renamed?
4. The `lua/` submodules `des.rs` and `obj.rs` are named after the Lua
   tables scripts call (`des`, `obj`), so they keep those names.
   `nhcore.rs` became `core_state.rs` (`core` would shadow the `core`
   crate). OK?

## Types

5. `Coordxy`, `XInt8`, `XInt16` (`lib.rs`) are aliases for C's `coordxy`,
   `xint8`, `xint16` (`i16`, `i8`, `i16`). Kept for now. Replace them with
   the plain integer types, or give `Coordxy` a descriptive name?
6. Kept: `Rect`/`RectList` (`Rect` is a common Rust name), `Tm` (libc's
   `struct tm`), `Lifelists` (a birdwatcher's "life list" of monsters seen
   and photographed), the `lua_*`/`luaL_Reg` FFI types (Lua's C API).
7. C `struct Align` (an entry of `aligns[]`, the alignment choices at
   character creation) became `AlignmentChoice`, since `Alignment` is the
   dungeon alignment enum. OK?
8. C `struct edog`, `emin`, `epri`, `eshk` became `PetMemory`,
   `MinionInfo`, `PriestInfo`, `ShopkeeperInfo`; `mextra` and `oextra`
   became `MonsterExtensions` and `ObjectExtensions`. OK?
9. C `victual_info` became `MealInfo`; the other `ActionContext` members
   keep their `*Info` names (`DigInfo`, `TinInfo`, ...). OK?
