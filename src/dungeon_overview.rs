//! What the hero remembers of the levels they have been on, and the overview
//! that lists it.
//!
//! C: dungeon.c

use crate::dungeon::LevelAddress;
use crate::dungeon_init::BranchType;
use crate::end_of_game::Death;
use crate::game::Game;
use crate::level::{COLNO, Coord, ROOM_OFFSET, ROWNO, RoomKind, Terrain};
use crate::object_names::{an, plural_suffix, upstart_string};
use crate::tables::SHTYPES;
use crate::window::{WindowId, WindowKind};
use crate::window_helpers::{MENU_BEHAVE_STANDARD, PICK_NONE};

/// Features of a level, each counted up to 3 ("many").
/// C: struct mapseen_feat
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Features {
    /// C: nfount
    fountains: u8,
    /// C: nsink
    sinks: u8,
    /// C: naltar
    altars: u8,
    /// C: nthrone
    thrones: u8,
    /// C: ngrave
    graves: u8,
    /// C: ntree
    trees: u8,
    /// C: nshop
    shops: u8,
    /// C: ntemple
    temples: u8,
    /// The alignment of the altars, if they all have the same.
    /// C: msalign
    altar_alignment: Option<i8>,
    /// What the only kind of shop sells: the index in [`SHTYPES`].
    /// C: shoptype
    shop: Option<ShopSeen>,
}

/// The shops the hero has seen on a level.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ShopSeen {
    Untended,
    Kind(usize),
    Several,
}

/// A room of a level that the hero has been in.
/// C: struct mapseen_rooms
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct SeenRoom {
    /// C's index in `svr.rooms`.
    index: usize,
    /// A shop or temple without its owner.
    untended: bool,
}

/// What the hero knows of a level.
/// C: struct mapseen
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SeenLevel {
    features: Features,
    rooms: Vec<SeenRoom>,
    /// The index in `DungeonTopology::connections` of the branch the hero took
    /// from here.
    /// C: br
    branch: Option<usize>,
    oracle: bool,
    /// C: sokosolved
    sokoban_solved: bool,
    /// C: bigroom
    big_room: bool,
    /// C: roguelevel
    rogue_level: bool,
    castle: bool,
    valley: bool,
    /// C: msanctum
    sanctum: bool,
    /// C: ludios
    fort: bool,
    quest_summons: bool,
    questing: bool,
    /// What the player calls it.
    /// C: custom
    pub annotation: Option<String>,
}

impl Features {
    /// C macro: dungeon.c:OF_INTEREST()
    fn are_interesting(&self) -> bool {
        [
            self.fountains,
            self.sinks,
            self.thrones,
            self.altars,
            self.graves,
            self.trees,
            self.shops,
            self.temples,
        ]
        .iter()
        .any(|&n| n != 0)
    }
}

/// One more of something, but three are "many".
fn count_one(n: &mut u8) {
    *n = (*n + 1).min(3);
}

/// How many `what` there are, like "a fountain" and "some sinks".
/// C: dungeon.c:seen_string()
fn how_many(n: u8, what: &str) -> String {
    let count = match n {
        1 if what.starts_with(['a', 'e', 'i', 'o', 'u']) => "an",
        1 => "a",
        2 => "some",
        _ => "many",
    };
    format!("{count} {what}{}", plural_suffix(i64::from(n)))
}

impl Game {
    fn seen_level(&mut self, level: LevelAddress) -> &mut SeenLevel {
        self.seen_levels
            .entry((level.dungeon, level.level))
            .or_default()
    }

    /// Notes what the hero now knows of the level they are on.
    /// C: dungeon.c:recalc_mapseen()
    /// C: dungeon.c:count_feat_lastseentyp()
    pub fn note_level_features(&mut self) {
        let here = self.hero.level;
        let named = |g: &Game, name: &str| g.topology.is_named(here, name);
        let mut seen = self.seen_level(here).clone();
        seen.sokoban_solved = self.topology.in_sokoban(here) && !self.sokoban_rules();
        // This way, a blind hero does not learn of it.
        if !self.blind() {
            seen.big_room = named(self, "bigrm");
        }
        seen.rogue_level = named(self, "rogue");
        seen.oracle = false; // Recalculated during room traversal below.
        let events = self.hero.events;
        seen.quest_summons = self.at_quest_entrance()
            && events.quest_called
            && !(events.quest_completed || events.quest_expelled);
        // Track rooms the hero is in.
        let rooms = self.hero.rooms;
        for &room in crate::hero_movement::room_chars(&rooms) {
            let index = usize::from(room - ROOM_OFFSET);
            let Some(kind) = self.level.room_by_c_index(index).map(|r| r.kind) else {
                continue;
            };
            let untended = if kind >= RoomKind::Shop {
                !self
                    .shopkeeper_of(room)
                    .is_some_and(|shopkeeper| self.in_his_shop(shopkeeper))
            } else {
                kind == RoomKind::Temple
                    && !self
                        .find_priest(room)
                        .is_some_and(|priest| self.in_his_temple(priest))
            };
            match seen.rooms.iter_mut().find(|r| r.index == index) {
                Some(known) => known.untended = untended,
                None => seen.rooms.push(SeenRoom { index, untended }),
            }
        }
        // Recalculate room knowledge: for now, just shops and temples.
        let mut features = Features::default();
        seen.rooms.sort_by_key(|r| r.index);
        for known in &seen.rooms {
            let Some(room) = self.level.room_by_c_index(known.index) else {
                continue;
            };
            if room.kind >= RoomKind::Shop {
                let shop = ShopSeen::Kind(room.kind as usize - RoomKind::Shop as usize);
                if known.untended {
                    features.shop = Some(ShopSeen::Untended);
                } else if features.shops == 0 {
                    features.shop = Some(shop);
                } else if features.shop != Some(shop) {
                    features.shop = Some(ShopSeen::Several);
                }
                count_one(&mut features.shops);
            } else if room.kind == RoomKind::Temple {
                count_one(&mut features.temples);
            } else if room.original_kind == RoomKind::Delphi {
                seen.oracle = true;
            }
        }
        // Update the hero's own spot, which might have changed under them.
        if !self.levitation() {
            let hero = self.hero.position;
            self.update_last_seen_terrain(hero.x, hero.y);
        }
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let index = crate::level::cell_index(x, y);
                match self.level.memory[index].last_seen_terrain {
                    Terrain::Tree => count_one(&mut features.trees),
                    Terrain::Fountain => count_one(&mut features.fountains),
                    Terrain::Throne => count_one(&mut features.thrones),
                    Terrain::Sink => count_one(&mut features.sinks),
                    Terrain::Grave => count_one(&mut features.graves),
                    Terrain::Altar => {
                        let alignment = crate::priest::altar_alignment(
                            self.level
                                .cell(Coord { x, y })
                                .expect("on the map")
                                .door_flags,
                        );
                        if features.altars == 0 {
                            features.altar_alignment = Some(alignment);
                        } else if features.altar_alignment != Some(alignment) {
                            features.altar_alignment = None;
                        }
                        count_one(&mut features.altars);
                    }
                    // Fort Ludios is known by its throne room's door.
                    Terrain::Door if named(self, "knox") => {
                        let throne = (y - 1..=y + 1).any(|near| {
                            self.level
                                .cell(Coord { x: x - 4, y: near })
                                .is_ok_and(|c| c.terrain == Terrain::Throne)
                        });
                        seen.fort |= throne;
                    }
                    Terrain::DrawbridgeWall | Terrain::DrawbridgeDown => {
                        seen.castle |= named(self, "castle");
                    }
                    _ => {}
                }
            }
        }
        // Valley and sanctum: known once the temple's altar is.
        if named(self, "valley") {
            seen.valley |= features.altars > 0;
        } else if named(self, "sanctum") {
            seen.sanctum |= features.altars > 0;
        }
        // C also tells of the vibrating square's level, and of bones found
        // (Phases 9.1 and 10.5).
        seen.features = features;
        *self.seen_level(here) = seen;
    }

    /// The hero entered room `index` and was told what it is.
    /// C: dungeon.c:room_discovered()
    pub fn note_room(&mut self, index: usize) {
        let here = self.hero.level;
        let seen = self.seen_level(here);
        if !seen.rooms.iter().any(|r| r.index == index) {
            seen.rooms.push(SeenRoom {
                index,
                untended: false,
            });
            self.note_level_features();
        }
    }

    /// The hero entered the temple of the level.
    /// C: dungeon.c:mapseen_temple()
    pub fn note_temple(&mut self) {
        let here = self.hero.level;
        let valley = self.topology.is_named(here, "valley");
        let sanctum = self.topology.is_named(here, "sanctum");
        let seen = self.seen_level(here);
        seen.valley |= valley;
        seen.sanctum |= sanctum && !valley;
    }

    /// The hero took a way from level `from` to level `to`, and knows of it if
    /// it leads into another dungeon.
    /// C: dungeon.c:recbranch_mapseen()
    pub fn note_branch(&mut self, from: LevelAddress, to: LevelAddress) {
        if from.dungeon == to.dungeon {
            return;
        }
        // We only care about forward branches.
        let branch = self
            .topology
            .connections
            .iter()
            .position(|b| b.end1 == from && b.end2 == to);
        if branch.is_some() {
            self.seen_level(from).branch = branch;
        }
    }

    /// Whether the overview lists `level`, while the game is played.
    /// C: dungeon.c:interest_mapseen()
    fn level_is_interesting(&self, level: LevelAddress, seen: &SeenLevel) -> bool {
        let here = self.hero.level;
        level == here
            || seen.oracle
            || seen.big_room
            || seen.rogue_level
            || seen.castle
            || seen.valley
            || seen.sanctum
            || seen.quest_summons
            || seen.questing
            // When in Sokoban, list all sokoban levels visited; when not in
            // it, list any visited Sokoban level which remains unsolved.
            || (self.topology.in_sokoban(level)
                && (self.topology.in_sokoban(here) || !seen.sokoban_solved))
            || seen.features.are_interesting()
            || seen.annotation.is_some()
            || seen.branch.is_some()
            || level.level == self.topology.dungeon(level).deepest_reached
    }

    /// The `#overview` command.
    /// C: dungeon.c:dooverview()
    pub fn overview_command(&mut self) -> i32 {
        assert!(
            !self.instance_flags.menu_requested,
            "annotating levels from the overview (query_annotation()) is Phase 9.4"
        );
        self.show_overview(None);
        crate::command::ECMD_OK
    }

    /// Lists the levels the hero has been on: all of them if the hero died,
    /// with `death` as how and the story.
    /// C: dungeon.c:show_overview()
    /// C: dungeon.c:traverse_mapseenchn()
    pub fn show_overview(&mut self, death: Option<(Death, &str)>) {
        // Lazy intialization: the present level might have changed.
        self.note_level_features();
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        assert!(
            !self.topology.in_endgame(self.hero.level),
            "the overview of the endgame is Phase 10.6"
        );
        let mut last_dungeon = None;
        for ((dungeon, number), seen) in self.seen_levels.clone() {
            let level = LevelAddress {
                dungeon,
                level: number,
            };
            // Only report interesting levels, unless the game is over.
            if death.is_none() && !self.level_is_interesting(level, &seen) {
                continue;
            }
            if last_dungeon != Some(dungeon) {
                self.show_dungeon_heading(window, level);
                last_dungeon = Some(dungeon);
            }
            self.show_seen_level(window, level, &seen, death);
        }
        self.window.end_menu(window, None);
        self.select_menu(window, PICK_NONE);
        self.window.destroy_window(window);
    }

    /// The depth at which the overview starts to count `level`'s dungeon.
    fn overview_depth_start(&self, level: LevelAddress) -> i32 {
        // Calculate level number: the Quest and Fort Ludios count their own.
        if self.topology.in_quest(level) || self.topology.is_named(level, "knox") {
            1
        } else {
            self.topology.dungeon(level).depth_start.unwrap_or(1)
        }
    }

    /// C: dungeon.c:print_mapseen()
    fn show_dungeon_heading(&mut self, window: WindowId, level: LevelAddress) {
        let start = self.overview_depth_start(level);
        let dungeon = self.topology.dungeon(level);
        let name = &dungeon.definition.name;
        let (reached, entry) = (
            i32::from(dungeon.deepest_reached),
            i32::from(dungeon.entry_level),
        );
        let text = if reached == entry {
            // Suppress the negative numbers in the endgame.
            format!("{name}:")
        } else if self.topology.builds_up(level) {
            format!(
                "{name}: levels {} up to {}",
                start + entry - 1,
                start + reached - 1
            )
        } else {
            format!("{name}: levels {start} to {}", start + reached - 1)
        };
        self.add_menu_heading(window, &text);
    }

    /// C: dungeon.c:print_mapseen()
    fn show_seen_level(
        &mut self,
        window: WindowId,
        level: LevelAddress,
        seen: &SeenLevel,
        death: Option<(Death, &str)>,
    ) {
        const TAB: &str = "   ";
        const PREFIX: &str = "      ";
        let here = level == self.hero.level;
        // Calculate level number.
        let number = self.overview_depth_start(level) + i32::from(level.level) - 1;
        let mut text = format!("{TAB}Level {number}:");
        if let Some(annotation) = &seen.annotation {
            text.push_str(&format!(" \"{annotation}\""));
        }
        if here {
            let are = if death.is_some() { "were" } else { "are" };
            text.push_str(&format!(" <- You {are} here."));
        }
        self.add_menu_text(window, &text);

        let f = &seen.features;
        if f.are_interesting() {
            // List interests in an order vaguely corresponding to how
            // important they are.
            let mut parts = Vec::new();
            if f.shops > 1 {
                parts.push(how_many(f.shops, "shop"));
            } else if f.shops == 1 {
                // C: shop_string()
                parts.push(an(match f.shop {
                    Some(ShopSeen::Untended) => "untended shop",
                    Some(ShopSeen::Kind(kind)) => {
                        SHTYPES[kind].annotation.unwrap_or(SHTYPES[kind].name)
                    }
                    _ => "shop?",
                }));
            }
            if f.altars > 0 || f.temples > 0 {
                // Temples + non-temple altars get munged into just "altars".
                let mut text = match (f.temples, f.altars) {
                    (0, altars) => how_many(altars, "altar"),
                    (temples, 0) => how_many(temples, "temple"),
                    (temples, altars) => format!(
                        "{} and {}",
                        how_many(temples, "temple"),
                        how_many(altars, "altar")
                    ),
                };
                // Only print out altar's god if they are all to your god.
                let mine = self.hero.alignment.kind;
                if f.altar_alignment == Some(mine) {
                    text.push_str(&format!(" to {}", self.alignment_god_name(mine)));
                }
                parts.push(text);
            }
            for (n, what) in [
                (f.thrones, "throne"),
                (f.fountains, "fountain"),
                (f.sinks, "sink"),
                (f.graves, "grave"),
                (f.trees, "tree"),
            ] {
                if n != 0 {
                    parts.push(how_many(n, what));
                }
            }
            // Capitalize afterwards.
            let text = upstart_string(parts.join(", "));
            self.add_menu_text(window, &format!("{PREFIX}{text}."));
        }

        // We assume that these are mutually exclusive.
        let quest_home = self.topology.is_named(level, "qstart");
        let special = if seen.oracle {
            "Oracle of Delphi."
        } else if self.topology.in_sokoban(level) {
            if seen.sokoban_solved {
                "Solved."
            } else {
                "Unsolved."
            }
        } else if seen.big_room {
            "A very big room."
        } else if seen.rogue_level {
            "A primitive area."
        } else if quest_home {
            assert!(
                !self.hero.events.quest_completed && !seen.questing,
                "the quest in the overview is Phase 9.4"
            );
            "Home."
        } else if seen.fort {
            "Fort Ludios."
        } else if seen.castle {
            assert!(
                self.hero.events.heard_tune == 0,
                "the castle's tune in the overview is Phase 9.4"
            );
            "The castle."
        } else if seen.valley {
            "Valley of the Dead."
        } else if seen.sanctum {
            "Moloch's Sanctum."
        } else {
            ""
        };
        if !special.is_empty() {
            self.add_menu_text(window, &format!("{PREFIX}{special}"));
        }
        // Quest entrance is not mutually-exclusive with bigroom or rogue
        // level.
        assert!(
            !seen.quest_summons,
            "the quest's summons in the overview are Phase 9.4"
        );
        if let Some(branch) = seen.branch {
            // Print out branches.
            let b = &self.topology.connections[branch];
            let (end, up) = (b.end2, b.end1_up);
            let how = match b.kind {
                BranchType::Portal
                    if self.hero.events.quest_expelled
                        && end.dungeon == self.topology.special_dungeons.quest =>
                {
                    "Sealed portal"
                }
                BranchType::Portal => "Portal",
                BranchType::NoEnd1 => "Connection",
                BranchType::NoEnd2 if up => "One way stairs up",
                BranchType::NoEnd2 => "One way stairs down",
                BranchType::Stair if up => "Stairs up",
                BranchType::Stair => "Stairs down",
            };
            let name = &self.topology.dungeon(end).definition.name;
            // Since mapseen objects are printed out in increasing order of
            // dlevel, clarify which level this branch is going to if the
            // branch goes upwards.
            let to = if up && !self.topology.in_endgame(end) {
                format!(", level {}", self.topology.depth(end))
            } else {
                String::new()
            };
            let text = format!("{PREFIX}{how} to {name}{to}.");
            self.add_menu_text(window, &text);
        }
        // Print out bones' heroes; none are known yet (Phase 10.5).
        if here && let Some((_, story)) = death {
            self.add_menu_text(window, &format!("{PREFIX}Final resting place for"));
            // Disclosure occurs before bones creation, so the hero's own
            // grave is not there yet.
            let story = format!("{story} ");
            let story = story
                .replacen(" himself", " yourself", 1)
                .replacen(" herself", " yourself", 1)
                .replacen(" his ", " your ", 1)
                .replacen(" her ", " your ", 1);
            let text = format!("{PREFIX}{TAB}you, {}.", story.trim_end());
            self.add_menu_text(window, &text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_are_counted_up_to_many() {
        let mut n = 0;
        for _ in 0..5 {
            count_one(&mut n);
        }
        assert_eq!(how_many(n, "fountain"), "many fountains");
        assert_eq!(how_many(1, "altar"), "an altar");
        assert_eq!(how_many(1, "sink"), "a sink");
        assert_eq!(how_many(2, "tree"), "some trees");
    }
}
