# Changelog

What changed for players in each release. What the port supports, how it was
checked and the known differences from C are in
[docs/compatibility.md](docs/compatibility.md).

## 0.3.0 (2026-12-24)

This is the first release that matches NetHack 5.0.1.

### Added

- Display effects pause with a timed delay by default
- The #saveoptions command is gone, as in NetHack 5.0.1
- The Tourist quest has new speeches and Ankh-Morpork's residents
- The Monk quest's locate level is a lit cave with lava or water
- Themed rooms include a room of meat, sometimes with a flesh golem
- The tutorial shows how to drop several items and list spells
- The game uses Lua 5.5.1, as NetHack 5.0.1 does
- Wizard mode can create a long worm with a tail of a given length
- Wizard mode's #timeout names the species of each rotting corpse
- Wizard mode's level teleport takes a special level's file name
- Wizard mode's #wizthrowranges lists how far each object is thrown
- --dumpglyphnames replaces --dumpglyphids, and --version:paste is gone
- Mention_decor in the options file can turn the tutorial's off

### Fixed

- Wands of stasis are rarer; locking and probing are more common
- No monsters are generated in Fort Ludios' vault and treasuries
- A jellyfish on Medusa's island starts in the water, not on land
- Typos in the encyclopedia and the history are fixed
- Entering the tutorial explains that your AC changed
- Random monsters, altars and temples follow the dungeon's alignment
- Corpses stay safe to eat longer, and Riders revive later
- Special levels place temple altars and flip long worms as in 5.0.1
- A shapeshifter whose new form cannot cross water meets it at once
- New games start with NetHack 5.0.1's items and status lines
- #untrap remembers a box found not to be trapped and passes it by
- Death by an exploding chest no longer names the chest
- Monsters do not fear Sokoban's rolling boulder traps
- Falling into lava spares up to four items a caller still holds
- The iron ball pulls the hero only where regions let the hero go
- A drawbridge moves a long worm with its tail
- An engraving a wand makes vanish leaves the map at once
- Kicking a tree whose bees have swarmed warns of no buzzing
- A bag of holding blowing up stays put instead of falling down a hole
- A denied artifact wish counts as a wish, and as a failed one
- A wand destroyed while being zapped is not identified by the zap
- Probing shows what eggs are, as it does tins, as in NetHack 5.0.1
- Misses and resurrections name a pet as "your" pet
- A ghost drawn back into its body keeps its name and memories
- T-shirts can quote Asidonhopo on the namesake of his enemy
- A blind fall downstairs leaves the right things under ball and chain
- A spellbook destroyed while being studied stops the studying
- Gaining a level while polymorphed raises the form's hit points
- Explosions name a shapeshifter's exploding form
- A change of form undone on the way stops there
- Light cannot blind a monster put to sleep for a while
- Spellcasters summon fewer insects, and rest after summoning
- A fleeing monster hemmed in only by other monsters stays put
- A monster that eats a pyrolisk egg is caught in its explosion
- A vault guard says "Well, begone." only when the hero is near
- A monster revived in water or lava meets it at once
- Inside an engulfer, slow digestion protects fully
- An unconscious hero cannot catch a thrown object, as in NetHack 5.0.1
- A temple priest in another form is named for it
- A demon prince meeting a deaf demon hero signs something
- Erinyes stop at level 49, as in NetHack 5.0.1
- A shapeshifter killed by changing back stays dead
- Entering an untended shop no longer forgets the shop you were in
- The menu for paying a bill shows each item's symbol
- SYMBOLS glyph names for piles and engulfers' stomachs follow 5.0.1
- A thrown aklys and its tether are drawn only where the hero sees
- Status highlight rules for weapons and experience level follow 5.0.1
- A SYMBOLS line too long to save again is refused
- The dumplog overwrites only an ordinary file of the player's
- In menus an item's own letter wins over a menu command's key
- Terminal resizes, long messages and custom colors follow 5.0.1
- Wishes know "amulet of flight", "ring of strength" and other names
- Looting and tipping prompts name the container
- Thrown and fired objects fly as far as in NetHack 5.0.1
- A stethoscope names a mimic by what it is
- A box disarmed with a lock pick is known to be untrapped
- Trying to name an unknown artifact identifies it
- A corpse about to rise as a zombie is more often tainted
- A mute shopkeeper looks apprehensive about a wielded shop weapon
- A monster that stops to put on armor is no longer asleep meanwhile
- A probed trapped box is no longer "trapped trapped"
- Object lists tell apart corpses that differ only in gender
- An object that joins a pile where it lands is still named afterwards
- The conduct screen tells of wishes attempted and failed
- The menu of what to do at a spot offers more commands
- A missile that misses a pet calls it your pet, as in NetHack 5.0.1
- Changing a key's command says what it was bound to before
- A wished-for magic portal leaves the hero feeling nostalgic
- Quest.lua is loaded once a game, as in NetHack 5.0.1
- A silent monster you talk to makes no sound
- A hallucinating hero does not notice a monster as their pet
- A leash's item menu offers to attach or detach it
- Minetown's shops and temples count as part of the town again
- Failing to swap places with a pet stops a run, as in NetHack 5.0.1
- A monster placed as a level is made does not change who owes a shop
- #wizcustom separates its columns with tabs when menu_tab_sep is on
- #wizloadlua and #wizloaddes add ".lua" to a file name that lacks it
- The game says it is NetHack 5.0.1 in its version, logs and scores
- An unreadable options file is reported as "Couldn't open requested"
- The help on menu keys says "Enter a target string"
- With menu_tab_sep, the disclose menu separates names with a tab
- Timed_delay starts on, and map_mode may be set more than once
- An unwritable score file is warned about without waiting for a key
- Entering the endgame after a kill no longer reports "dmonsfree"
- The menu controls help lists the last key given to a menu command
- Games and bones are saved as NetHack 5.0.1's; 5.0.0's are still read
- A pet left on another level grows hungry across a save and restore
- Things left free in a shop stay free on the hero's return
- Monsters from a bones file arrive with no movement saved up
- A monster asleep for a set time stays unblindable after a restore
- The crash-recovery checkpoint names the hero's steed and engulfer
- A game saved because the program failed is restored by the next game
- #chat says nothing to a mimic posing as an object
- #version without an installed options file says NetHack 5.0.1
- After a wizard-mode death, the status lines update once more

## 0.2.0 (2026-12-24)

This is the last release that matches NetHack 5.0.0. The next one moves to 5.0.1.

### Fixed

- Refuse bones and saves with an impossible shape-shifter species
- Turn panics in every native Lua function into Lua errors
- Let the hero past a shopkeeper through a broken shop door, as in C
- Refuse save files with an impossible menu style
- Refuse save files with impossible skill advances
- Refuse save and bones files with objects of impossible species
- Refuse save and bones files with impossible mimics
- Refuse save and bones files with impossible artifacts
- Refuse save, level and bones files with impossible remembered glyphs
- Refuse save files with impossible pickup_burden, runmode or vanquished order
- Refuse save files with an impossible pantheon
- Refuse save and bones files with objects of impossible classes

## 0.1.1 (2026-12-19)

Tag `v0.1.1`; the version is the crate's (`Cargo.toml`). The game plays as
in 0.1.0; what changed is around it.

- **NetHack's license:** each file derived from NetHack's source now says so
  at its top, with the copyright lines of the C files it comes from, as the
  NetHack General Public License asks of a modified NetHack; `LICENSE` says
  that the port is one, and names Lua's MIT license. `just check` keeps the
  notices in place.
- **Windows:** supported through WSL 2 with the Linux build, and tested there
  (the `wsl` workflow, started by hand); WSL 1 is not supported.
- **The README** says that the port is unofficial and where to report its
  bugs, and how it was made: with AI coding agents, checked against the C
  engine. A bug report form asks what a report needs, among it whether C
  5.0.0 does the same.
- ADRs 0014 (the terminal's bytes are a required surface) and 0015 (the data
  files and Lua kept in the repository) are accepted, and CI compares the data
  files with C's build on every Linux lane.
- **Linux:** the game no longer reads `~/Library/Preferences/NetHack Defaults`,
  which C reads on macOS only.

## 0.1.0 (2026-12-18)

Tag `v0.1.0`; the version is the crate's (`Cargo.toml`). The first release
of the port: a Rust program that replaces the C `nethack` of a NetHack 5.0.0
tty installation (`NetHack-5.0.0_Release`, commit `16ff591`), with the
player's options file, saved games, bones and score files, and the same
screens and terminal output under the same seeds
([ADR 0005](docs/adr/0005-platform-lanes.md),
[ADR 0014](docs/adr/0014-tty-byte-stream.md)).
