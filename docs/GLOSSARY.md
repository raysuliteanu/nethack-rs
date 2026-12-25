# Glossary

This glossary defines the project's shared domain language. Names in
parentheses identify the principal Rust types or fields associated with a
term; the definitions describe the domain concept rather than every field of
those types.

Porting, compatibility, and persistence vocabulary lives in
[ARCHITECTURE.md](ARCHITECTURE.md).

## Game and character

- **Game (`Game`)** — All mutable state for one run: hero, dungeon, active
  level, entities, options, RNG, timers, and Lua state.
- **Hero (`Hero`)** — The player character's current state, including
  position, experience level, alignment, and quest-item possession.
- **Role (`Role`)** — The hero's class, such as Archeologist or Wizard;
  determines attributes, starting monster form, quest, and related rules.
- **Race (`Race`)** — The hero's ancestry, such as human, elf, or dwarf;
  constrains roles and supplies racial attributes and monster forms.
- **Gender (`Gender`)** — A character-choice category whose availability can
  depend on role and race.
- **Alignment (`Alignment`, `HeroAlignment`)** — Lawful, neutral, chaotic, or
  unaligned affiliation; the hero additionally has an alignment record and
  abuse counter.
- **Quest (`QuestStatus`)** — The role-specific dungeon and storyline,
  including its leader, nemesis, artifact, and progress state.
- **Turn (`Clock::moves`)** — The game-time counter used by timers and ongoing
  actions; not necessarily equivalent to one hero command.
- **Action Context (`ActionContext`)** — Saved state for ongoing activities such
  as eating, digging, reading, and engraving, plus other cross-subsystem
  context.
- **Artifact (`Artifact`, `Artifacts`)** — A unique named object definition
  and its per-game existence, origin, and discovery state; an individual
  artifact is still an `Object`.

## Dungeon and topology

`DungeonTopology` describes where levels are and how dungeons connect; it
does not store their generated maps. A `Dungeon` records its level count
and entry level, not a collection of `Level` values. For example, the
Castle's `LevelDefinition` describes where it may go, its `PlacedLevel`
records where it landed in this run, and `Game::level` holds its map only
while the Castle is the active level.

```mermaid
classDiagram
    Game *-- DungeonTopology : world layout
    Game *-- Level : active map
    Game *-- Hero
    Hero *-- LevelAddress : current level
    DungeonTopology *-- "0..*" Dungeon : dungeons
    DungeonTopology *-- "0..*" LevelDefinition : special-level declarations
    DungeonTopology *-- "0..*" PlacedLevel : placed special levels
    DungeonTopology *-- "0..*" Branch : connections
    Dungeon *-- DungeonDefinition : configuration
    PlacedLevel *-- LevelDefinition : definition
    PlacedLevel *-- LevelAddress : assigned address
    Branch *-- "2" LevelAddress : endpoints
    LevelAddress ..> Dungeon : identifies by index
    class LevelAddress {
        dungeon: i16
        level: i16
    }
```

- **Dungeon (`Dungeon`)** — A named sequence of levels, such as the Dungeons
  of Doom or Gnomish Mines, with its own size, entry point, depth, and flags.
- **Dungeon Topology (`DungeonTopology`)** — The initialized world graph:
  dungeons, placed special levels, branches, named locations, and related
  locations.
- **Level Address (`LevelAddress`)** — A logical level identifier consisting
  of a dungeon index and a level number within that dungeon.
- **Depth (`DungeonTopology::depth`)** — A level's calculated distance below
  the surface; distinct from its dungeon-relative level number.
- **Ledger Number (`DungeonTopology::ledger_no`)** — A level's flattened,
  persistent number across all dungeons, used for identities such as level
  files.
- **Level (`Level`)** — The generated state of the active map: cells, rooms,
  stairs, traps, entities, effects, and level flags.
- **Active Level** — The one `Level` currently resident in `Game`; other
  visited levels are normally persisted and restored when needed.
- **Level Definition (`LevelDefinition`)** — The Lua declaration of a special
  level, including its name, placement range, variants, chance, and flags.
- **Placed Level (`PlacedLevel`)** — A level definition after topology
  initialization has assigned it a concrete `LevelAddress` and inherited
  flags.
- **Special Level** — A named, placed level, generally generated from a Lua
  script or one of its variants; distinct from a special room.
- **Ordinary Level** — A procedurally generated level, normally using rooms
  and corridors rather than a named special-level script.
- **Branch (`BranchDefinition`, `Branch`)** — A directed topology connection
  between two level endpoints, commonly joining different dungeons.
- **Stairway (`Stairway`)** — A generated stair or ladder at a map coordinate,
  with a direction and destination level address.
- **Portal** — A non-stair connection between levels, represented in topology
  by a portal branch and on maps by portal features or traps.

## Map and level generation

- **Coordinate (`Coord`)** — An `(x, y)` position on the 80×21 map; distinct
  from a `LevelAddress`.
- **Cell / Location (`Cell`)** — One map position's actual terrain and
  associated room, lighting, door, edge, and digging flags.
- **Terrain (`Terrain`)** — What is physically at a cell, such as stone, wall,
  floor, water, stairs, or altar; distinct from its displayed or remembered
  appearance.
- **Room (`Room`)** — A rectangular or irregular map area with bounds, kind,
  lighting, doors, fill state, and optional subrooms.
- **Room Kind (`RoomKind`)** — A room's functional classification, such as
  ordinary, themed, shop, temple, zoo, or vault.
- **Subroom (`RoomHandle::Subroom`)** — A room nested within another room but
  stored in the level's separate subroom collection.
- **Special Room** — A room with specialized generation or behavior, such as a
  shop, temple, zoo, beehive, or barracks.
- **Theme / Themed Room (`RoomKind::Themed`)** — A Lua-selected room design
  with particular geometry and contents; not a visual or user-interface theme.
- **Themed-Room State (`LuaThemes`)** — A dungeon's persistent Lua interpreter
  state, retained across levels so themed-room callbacks and RNG use match
  NetHack.
- **Shop (`RoomKind::Shop` and shop-specific kinds)** — A special room
  containing merchandise and associated shopkeeper, billing, and repair state.
- **Vault (`RoomKind::Vault`)** — A special secured room, typically containing
  gold, whose space may be reserved during ordinary room generation.
- **Niche** — A very small room or recess created during ordinary generation,
  sometimes inaccessible behind iron bars.
- **Corridor** — A passage connecting rooms or map areas, represented by
  corridor terrain rather than a `Room`.
- **Maze (`Level::is_maze`)** — A level organized around maze passages;
  the `corridor_maze` variant uses corridors without conventional walls.
- **Cavern (`Level::is_cavernous`)** — An irregular, generated cave map,
  typically smoothed and optionally walled and joined.
- **Rogue Level** — The special Rogue-style level generated using its
  distinctive 3×3 section layout.
- **Selection (`Selection`)** — A set of map coordinates constructed and
  manipulated by Lua level-generation scripts.
- **Level Region (`LevelRegion`)** — A scripted area used to place stairs,
  branches, portals, teleports, or arrivals, optionally excluding an inner
  area.
- **Destination Area (`DestArea`)** — The outer and inner rectangles
  describing where arrivals from above or below may land.
- **Effect Region (`Region`)** — A shaped, potentially temporary area with
  gameplay callbacks and membership tracking, such as a gas cloud.
- **Exclusion Zone (`ExclusionZone`)** — A rectangular area from which
  specified placement or teleportation activity is excluded.
- **Trap (`Trap`)** — A positioned map trap with a type and optional
  destination or launch information.
- **Engraving (`Engraving`)** — Text written at a map location, retaining its
  pristine, current, and hero-remembered forms.
- **Light Source (`LightSource`)** — Light emitted by an object or monster at
  a position and radius; not merely a cell's `lit` flag.
- **Bubble (`Bubble`)** — A moving air bubble or cloud shape used by the
  Planes of Water and Air.
- **Map Fragment (`MapFragment`)** — Script-supplied map geometry and metadata
  that can be placed at an origin within a level.

## Objects

- **Object (`Object`)** — An individual item instance with identity, type,
  quantity, condition, location, ownership, and optional extended data.
- **Object Type (`ObjectType`, `otyp`)** — The definition of a kind of
  object, such as a particular potion or weapon; `ObjectTypes` holds the
  per-game table.
- **Object Class (`Object::class`)** — A broad item category such as armor, potion,
  scroll, or wand.
- **Object Identity (`ObjectId`)** — The stable identifier used to reference
  an object without storing a pointer to it.
- **Object Store (`ObjectStore`)** — The ID-keyed owner of all object
  instances; gameplay lists link objects by ID.
- **Object Extension (`ObjectExtensions`)** — Optional object data such as an individual
  name, associated corpse or statue monster, or mail command.
- **Inventory (`HeroExtras::inventory`, `Monster::inventory`)** — The ordered chain of
  objects carried by the hero or a monster.
- **Object Stack (`Object::next_here`, `Level::objects_at`)** — The ordered chain of
  objects occupying the same floor coordinate.
- **Container (`Object::contents`, `Object::container`)** — An object that owns a chain of
  contained objects, or the relationship identifying an object's container.
- **Buried Object (`Level::buried_objects`)** — An object hidden beneath the
  map and kept on the active level's separate buried-object chain.
- **Migrating Object (`OffLevelLists::migrating_objects`)** — An object in transit between
  levels, held outside the active level's floor lists.
- **Shop Bill (`BillEntry`, `OffLevelLists::bill_objects`)** — Records of unpaid or consumed
  merchandise and the objects associated with shop accounting.
- **Object Discovery (`ObjectTypes::disco`)** — The per-game record of object
  types whose identities the hero has discovered.

## Monsters

- **Monster (`Monster`)** — An individual creature instance with identity,
  current form, health, position, status, inventory, and optional extended
  data.
- **Monster Type (`MonsterType`, `mnum`)** — The species template containing
  attacks, resistances, flags, difficulty, and other intrinsic properties.
- **Monster Identity (`MonsterId`)** — The stable identifier used to reference
  a monster without storing a pointer to it.
- **Monster Store (`MonsterStore`)** — The ID-keyed owner of all monster
  instances; active and migrating lists link monsters by ID.
- **Monster Vitals (`MonsterVitals`)** — Per-species records such as numbers
  born and killed, extinction or genocide flags, and observation state.
- **Monster Extension (`MonsterExtensions`)** — Optional role-specific data, including a
  given name or minion, priest, or shopkeeper state.
- **Migrating Monster (`OffLevelLists::migrating_monsters`)** — A monster moving toward
  another level, held outside the active level's monster list.
- **Long Worm (`Worms`)** — A monster with a head and a separately tracked
  chain of tail segments occupying multiple map coordinates.

## Runtime and interface

- **Level Script** — A Lua program that describes or customizes a special
  level through the `des`, `selection`, `obj`, and `nh` APIs.
- **Lua Engine (`LuaEngine`)** — The embedded Lua runtime through which
  dungeon definitions and level scripts access `Game`.
- **Timer (`Timer`)** — An event scheduled for a later turn and attached to
  the game, a level location, an object, or a monster.
- **Game RNG (`GameRng`)** — NetHack's pair of independent random-number
  generators, one for gameplay and one for display-only choices.
- **Core RNG Stream (`RngStream::Core`)** — The random stream whose draws
  affect gameplay and dungeon generation.
- **Display RNG Stream (`RngStream::Display`)** — The separate stream for
  presentation-only randomness, which must not alter gameplay outcomes.
- **Command (`Command`)** — A named player command and its static properties.
- **Key Binding (`KeyBinding`, `KeyBindings`)** — The association between
  input keys and commands.
- **Window Port (`WindowPort`)** — The engine-facing user-interface
  abstraction for windows, output, and input. C has several, among them tty,
  curses, X11 and Qt; this project has tty and a headless one for tests.
- **TTY Port (`TerminalWindowPort`)** — The window port for a text terminal,
  NetHack's classic interface, which places the text on the screen itself.
- **Curses Interface** — C's window port that draws with a curses library's
  windows (`win/curses`); not part of this project, and not the same as
  ncurses.
- **ncurses** — The system library in which the TTY port looks up the
  terminal's control codes (`crates/nethack-tty/src/capabilities.rs`); its window
  functions are not used. See
  [ARCHITECTURE.md](ARCHITECTURE.md#ncurses-and-the-curses-interface).
- **Window Event (`WindowEvent`)** — A captured UI operation used by the
  headless window port and replay comparisons.
