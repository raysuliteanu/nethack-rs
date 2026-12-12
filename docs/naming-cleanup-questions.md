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
