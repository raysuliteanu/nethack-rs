// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from dungeon.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! What the hero remembers of the levels they have been on, and the overview
//! that lists it.
//!
//! C: dungeon.c

use crate::dungeon::init::BranchType;
use crate::dungeon::level::{COLNO, ROOM_OFFSET, ROWNO, RoomKind, Terrain};
use crate::dungeon::{DungeonState, DungeonTopology, LevelAddress};
use crate::end_of_game::Death;
use crate::game::Game;
use crate::interface::window::{WindowId, WindowKind};
use crate::interface::window_helpers::{MENU_BEHAVE_STANDARD, PICK_NONE, PICK_ONE};
use crate::object::names::grammar::{an, capitalized, plural_suffix};
use crate::persistence::save_layout::{
    LayoutFields, SaveError, SaveReader, SaveWriter, SavedLayout,
};
use nethack_data::support::coord::Coord;
use nethack_data::tables::SHTYPES;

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
    /// The room's index in C.
    /// C: svr.rooms[]
    index: usize,
    /// A shop or temple without its owner.
    untended: bool,
}

/// What the hero knows of a level.
/// C: struct mapseen
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct SeenLevel {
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
    /// The drawbridge that the castle's tune works.
    /// C: castletune
    has_drawbridge: bool,
    vibrating_square: bool,
    /// The hero cannot come back here.
    /// C: notreachable
    unreachable: bool,
    /// The hero knows where one of `dead_heroes` died.
    /// C: knownbones
    known_bones: bool,
    /// Those who died here and left bones, the last one first.
    /// C: final_resting_place
    pub(crate) dead_heroes: Vec<crate::persistence::save_structs::DeadHero>,
    /// What the player calls it.
    /// C: custom
    pub(crate) annotation: Option<String>,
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

/// The name of the level of the endgame at `depth`, which is negative.
/// C: dungeon.c:endgamelevelname()
pub(crate) fn endgame_level_name(depth: i32) -> String {
    match depth {
        -5 => "Astral Plane".to_owned(),
        -4 => "Plane of Water".to_owned(),
        -3 => "Plane of Fire".to_owned(),
        -2 => "Plane of Air".to_owned(),
        -1 => "Plane of Earth".to_owned(),
        _ => format!("unknown plane #{depth}"),
    }
}

impl Game {
    /// Notes what the hero now knows of the level they are on.
    /// C: dungeon.c:recalc_mapseen()
    /// C: dungeon.c:update_mapseen_for()
    /// C: dungeon.c:count_feat_lastseentyp()
    pub(crate) fn note_level_features(&mut self) {
        let here = self.hero.level;
        if here.level <= 0 {
            return; // The hero died outside the dungeon.
        }
        let named = |g: &Game, name: &str| g.topology.is_named(here, name);
        if std::mem::take(&mut self.dungeon_state.seen_level(here).unreachable)
            && self.topology.in_quest(here)
        {
            // Reached it; the Eye of the Aethiopica?
            for (address, seen) in &mut self.dungeon_state.seen_levels {
                seen.unreachable &= address.dungeon != here.dungeon;
            }
        }
        let mut seen = self.dungeon_state.seen_level(here).clone();
        seen.has_drawbridge = false;
        seen.sokoban_solved = self.topology.in_sokoban(here) && !self.sokoban_rules();
        // This way, a blind hero does not learn of it.
        if !self.hero.blind() {
            seen.big_room = named(self, "bigrm");
        }
        seen.rogue_level = named(self, "rogue");
        seen.oracle = false; // Recalculated during room traversal below.
        let events = self.hero.events;
        seen.quest_summons = self.hero.at_quest_entrance(&self.topology)
            && events.quest_called
            && !(events.quest_completed
                || events.quest_expelled
                || self.hero_extras.quest_status.leader_is_dead);
        seen.questing = named(self, "x-strt") && self.hero_extras.quest_status.got_quest;
        // Track rooms the hero is in.
        let rooms = self.hero.rooms;
        for &room in crate::hero::movement::room_chars(&rooms) {
            let index = usize::from(room - ROOM_OFFSET);
            let Some(kind) = self.level.room_by_c_index(index).map(|r| r.kind) else {
                continue;
            };
            let untended = if kind >= RoomKind::Shop {
                !self
                    .shopkeeper_of(room)
                    .is_some_and(|shopkeeper| self.in_own_shop(shopkeeper))
            } else {
                kind == RoomKind::Temple
                    && !self
                        .find_priest(room)
                        .is_some_and(|priest| self.in_own_temple(priest))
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
        if !self.hero.levitation() {
            let hero = self.hero.position;
            self.update_last_seen_terrain(hero);
        }
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let index = crate::dungeon::level::cell_index(x, y);
                match self.level.memory[index].last_seen_terrain {
                    Terrain::Tree => count_one(&mut features.trees),
                    Terrain::Fountain => count_one(&mut features.fountains),
                    Terrain::Throne => count_one(&mut features.thrones),
                    Terrain::Sink => count_one(&mut features.sinks),
                    Terrain::Grave => count_one(&mut features.graves),
                    Terrain::Altar => {
                        let alignment = crate::monster::priest::altar_alignment(
                            self.level.altar_mask_at(&self.monsters, x, y),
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
                    // Possibly a lowered drawbridge's open portcullis.
                    Terrain::Door if self.level.is_drawbridge_wall(x, y) => {
                        seen.castle |= named(self, "castle");
                        seen.has_drawbridge |= named(self, "castle");
                    }
                    Terrain::DrawbridgeWall | Terrain::DrawbridgeDown => {
                        seen.castle |= named(self, "castle");
                        seen.has_drawbridge |= named(self, "castle");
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
            if seen.sanctum {
                let mut above = here;
                above.level -= 1;
                if let Some(above) = self.dungeon_state.seen_levels.get_mut(&above) {
                    above.vibrating_square = false;
                }
            }
        } else if self.topology.is_invocation_level(here) {
            let square = self
                .level
                .traps
                .iter()
                .find(|t| i32::from(t.kind) == nethack_data::tables::ids::VIBRATING_SQUARE);
            seen.vibrating_square = match square {
                Some(square) => square.seen,
                // No trap implies that invocation has been performed.
                None => {
                    let sanctum = self.topology.named_levels["sanctum"];
                    !self
                        .dungeon_state
                        .seen_levels
                        .get(&sanctum)
                        .is_some_and(|s| s.sanctum)
                }
            };
        }
        if seen.dead_heroes.is_empty() {
            seen.dead_heroes.clone_from(&self.level.dead_heroes);
        }
        // Past heroes are known by the map where each died: there is no
        // guarantee of either a grave or a ghost.
        seen.known_bones = false;
        for dead in &mut seen.dead_heroes {
            let at = crate::dungeon::level::cell_index(dead.position.x, dead.position.y);
            if self.level.memory[at].last_seen_terrain != Terrain::Stone {
                dead.known = true;
                seen.known_bones = true;
            }
        }
        seen.features = features;
        *self.dungeon_state.seen_level(here) = seen;
    }

    /// The hero entered room `index` and was told what it is.
    /// C: dungeon.c:room_discovered()
    pub(crate) fn note_room(&mut self, index: usize) {
        let here = self.hero.level;
        let seen = self.dungeon_state.seen_level(here);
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
    pub(crate) fn note_temple(&mut self) {
        let here = self.hero.level;
        let valley = self.topology.is_named(here, "valley");
        let sanctum = self.topology.is_named(here, "sanctum");
        let seen = self.dungeon_state.seen_level(here);
        seen.valley |= valley;
        seen.sanctum |= sanctum && !valley;
    }

    /// Whether the overview lists `level`, while the game is played.
    /// C: dungeon.c:interest_mapseen()
    fn level_is_interesting(&self, level: LevelAddress, seen: &SeenLevel) -> bool {
        let here = self.hero.level;
        if level == here {
            return true;
        }
        let tutorial = self.topology.special_dungeons.tutorial;
        if seen.unreachable || (here.dungeon == tutorial) != (level.dungeon == tutorial) {
            return false;
        }
        if here.dungeon == tutorial {
            return true;
        }
        let automatic = seen.oracle
            || seen.big_room
            || seen.rogue_level
            || seen.castle
            || seen.valley
            || seen.sanctum
            || seen.vibrating_square
            || seen.quest_summons
            || seen.questing
            // When in Sokoban, list all sokoban levels visited; when not in
            // it, list any visited Sokoban level which remains unsolved.
            || (self.topology.in_sokoban(level)
                && (self.topology.in_sokoban(here) || !seen.sokoban_solved));
        if automatic {
            return true;
        }
        if self.topology.in_endgame(here) {
            return self.topology.in_endgame(level);
        }
        seen.features.are_interesting()
            || (!seen.dead_heroes.is_empty() && (seen.known_bones || self.options.wizard_mode))
            || seen.annotation.is_some()
            || seen.branch.is_some()
            || level.level == self.topology.dungeon(level).deepest_reached
    }

    /// The `#overview` command.
    /// C: dungeon.c:dooverview()
    pub(crate) fn overview_command(&mut self) -> crate::command::CommandResult {
        let picks = std::mem::take(&mut self.options.instance_flags.menu_requested);
        self.list_seen_levels(None, picks);
        crate::command::CommandResult::OK
    }

    /// The `#annotate` command.
    /// C: dungeon.c:donamelevel()
    pub(crate) fn annotate_command(&mut self) -> crate::command::CommandResult {
        if self.options.instance_flags.menu_requested {
            return self.overview_command();
        }
        self.ask_for_annotation(self.hero.level);
        crate::command::CommandResult::OK
    }

    /// Asks what to call `level`.
    /// C: dungeon.c:query_annotation()
    fn ask_for_annotation(&mut self, level: LevelAddress) {
        let Some(seen) = self.dungeon_state.seen_levels.get(&level) else {
            return;
        };
        let query = if let Some(old) = &seen.annotation {
            let more = if old.len() > 30 { "..." } else { "" };
            let old: String = old.chars().take(30).collect();
            format!("Replace annotation \"{old}{more}\" with?")
        } else {
            let what = if level == self.hero.level {
                "this dungeon level".to_owned()
            } else {
                let branch = level.dungeon != self.hero.level.dungeon;
                let what = self.topology.level_description(level, branch);
                what.replacen("Dlvl:", "level ", 1).trim().to_owned()
            };
            format!("What do you want to call {what}?")
        };
        let answer = self.ask_line(&query);
        if answer.is_empty() || answer.starts_with('\x1b') {
            return;
        }
        // Strip leading and trailing spaces, compress out consecutive spaces.
        let name = nethack_data::support::util::collapse_spaces(answer.as_ref());
        let name = String::from_utf8_lossy(&name).into_owned();
        self.dungeon_state
            .seen_levels
            .get_mut(&level)
            .expect("found above, and asking for the name changes no seen level")
            .annotation = Some(name).filter(|name| !name.is_empty() && name != " ");
    }

    /// Reminds the player of what they call this level.
    /// C: dungeon.c:print_level_annotation()
    /// C: dungeon.c:get_annotation()
    pub(crate) fn recall_annotation(&mut self) {
        let here = self.hero.level;
        let seen = self.dungeon_state.seen_levels.get(&here);
        if let Some(name) = seen.and_then(|seen| seen.annotation.clone()) {
            self.you(&format!("remember this level as {name}."));
        }
    }

    /// Lists the levels the hero has been on: all of them if the hero died,
    /// with `death` as how and the story.
    /// C: dungeon.c:show_overview()
    /// C: dungeon.c:traverse_mapseenchn()
    pub(crate) fn show_overview(&mut self, death: Option<(Death, &str)>) {
        self.list_seen_levels(death, false);
    }

    /// Lists the levels the hero has been on; the player may pick one to
    /// annotate if `picks`.
    /// C: dungeon.c:show_overview()
    /// C: dungeon.c:traverse_mapseenchn()
    fn list_seen_levels(&mut self, death: Option<(Death, &str)>, picks: bool) {
        // Lazy intialization: the present level might have changed.
        self.note_level_features();
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        // The endgame comes first. If game is over or we're not in the endgame
        // yet, show the dungeon.
        let in_endgame = self.topology.in_endgame(self.hero.level);
        let mut listed: Vec<(LevelAddress, SeenLevel)> = Vec::new();
        for endgame in [true, false] {
            if if endgame {
                !in_endgame
            } else {
                in_endgame && death.is_none()
            } {
                continue;
            }
            for (&level, seen) in &self.dungeon_state.seen_levels {
                if self.topology.in_endgame(level) == endgame {
                    listed.push((level, seen.clone()));
                }
            }
        }
        let mut last_dungeon = None;
        // The level that each line picks.
        let mut lines = Vec::new();
        for (level, seen) in listed {
            // Only report interesting levels, unless the game is over.
            if death.is_none() && !self.level_is_interesting(level, &seen) {
                continue;
            }
            if last_dungeon != Some(level.dungeon) {
                self.show_dungeon_heading(window, level);
                last_dungeon = Some(level.dungeon);
                lines.push(None);
            }
            lines.push(Some(level));
            let more = self.show_seen_level(window, level, &seen, death, picks);
            lines.extend(std::iter::repeat_n(None, more));
        }
        self.window.end_menu(window, None);
        let picked = self.select_menu(window, if picks { PICK_ONE } else { PICK_NONE });
        if let Some(level) = picked
            .unwrap_or_default()
            .first()
            .and_then(|pick| lines.get(pick.line).copied().flatten())
        {
            self.ask_for_annotation(level);
        }
        self.destroy_window(window);
    }

    /// C: dungeon.c:print_mapseen()
    fn show_dungeon_heading(&mut self, window: WindowId, level: LevelAddress) {
        let start = self.topology.overview_depth_start(level);
        let dungeon = self.topology.dungeon(level);
        let name = &dungeon.definition.name;
        let (reached, entry) = (
            i32::from(dungeon.deepest_reached),
            i32::from(dungeon.entry_level),
        );
        let text = if reached == entry || self.topology.in_endgame(level) {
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
    /// C: dungeon.c:shop_string()
    /// C: dungeon.c:tunesuffix()
    /// C: dungeon.c:br_string2()
    fn show_seen_level(
        &mut self,
        window: WindowId,
        level: LevelAddress,
        seen: &SeenLevel,
        death: Option<(Death, &str)>,
        picks: bool,
    ) -> usize {
        const TAB: &str = "   ";
        const PREFIX: &str = "      ";
        let here = level == self.hero.level;
        // Calculate level number.
        let number = self.topology.overview_depth_start(level) + i32::from(level.level) - 1;
        let tab = if picks { "" } else { TAB };
        let mut text = if self.topology.in_endgame(level) {
            format!("{tab}{}:", endgame_level_name(number))
        } else {
            format!("{tab}Level {number}:")
        };
        if self.options.wizard_mode {
            // The name in dungeon.lua, for clarity.
            let special = self.topology.special_levels.iter();
            if let Some(special) = special.clone().find(|s| s.address == level) {
                text.push_str(&format!(" [{}]", special.definition.name));
            }
        }
        if let Some(annotation) = &seen.annotation {
            text.push_str(&format!(" \"{annotation}\""));
        }
        let mut extra_lines = 0;
        if here {
            let are = match death {
                None | Some((Death::Ascended, _)) => "are",
                Some((Death::Escaped, _)) => "left from",
                Some(_) => "were",
            };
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
                    text.push_str(&format!(
                        " to {}",
                        self.hero_extras.alignment_god_name(mine)
                    ));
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
            let text = capitalized(parts.join(", "));
            self.add_menu_text(window, &format!("{PREFIX}{text}."));
            extra_lines += 1;
        }

        // We assume that these are mutually exclusive.
        let quest_home = self.topology.is_named(level, "x-strt");
        let leader = self
            .catalog
            .quest_figure_name(self.hero_extras.role.leader_species);
        let castle;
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
            castle = if self.hero.events.quest_completed {
                format!("Completed quest for {leader}.")
            } else if seen.questing {
                format!("Given quest by {leader}.")
            } else if seen.unreachable {
                "Home (no way back...).".to_owned()
            } else {
                "Home.".to_owned()
            };
            &castle
        } else if seen.fort {
            "Fort Ludios."
        } else if seen.castle {
            let tune = match self.hero.events.heard_tune {
                2 => format!("notes \"{}\"", self.topology.castle_tune),
                _ => "5-note tune".to_owned(),
            };
            castle = if seen.has_drawbridge && self.hero.events.heard_tune != 0 {
                format!("The castle (play {tune} to open or close drawbridge).")
            } else {
                "The castle.".to_owned()
            };
            &castle
        } else if seen.valley {
            "Valley of the Dead."
        } else if seen.vibrating_square {
            "Gateway to Moloch's Sanctum."
        } else if seen.sanctum {
            "Moloch's Sanctum."
        } else {
            ""
        };
        if !special.is_empty() {
            self.add_menu_text(window, &format!("{PREFIX}{special}"));
            extra_lines += 1;
        }
        // Quest entrance is not mutually-exclusive with bigroom or rogue
        // level.
        if seen.quest_summons {
            self.add_menu_text(window, &format!("{PREFIX}Summoned by {leader}."));
            extra_lines += 1;
        }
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
            extra_lines += 1;
        }
        // Print out bones details.
        let dead: Vec<_> = seen
            .dead_heroes
            .iter()
            .filter(|dead| dead.known || self.options.wizard_mode || death.is_some())
            .map(|dead| format!("{}, {}", dead.who, dead.how))
            .collect();
        let died_here = death.filter(|(how, _)| here && how.hero_died());
        if died_here.is_some() || !dead.is_empty() {
            self.add_menu_text(window, &format!("{PREFIX}Final resting place for"));
            extra_lines += 1;
        }
        if let Some((_, story)) = died_here {
            // Disclosure occurs before bones creation, so the hero's own
            // grave is not there yet.
            let story = format!("{story} ");
            let story = story
                .replacen(" himself", " yourself", 1)
                .replacen(" herself", " yourself", 1)
                .replacen(" his ", " your ", 1)
                .replacen(" her ", " your ", 1);
            let end = if dead.is_empty() { '.' } else { ',' };
            let text = format!("{PREFIX}{TAB}you, {}{end}", story.trim_end());
            self.add_menu_text(window, &text);
            extra_lines += 1;
        }
        for (index, text) in dead.iter().enumerate() {
            let end = if index + 1 == dead.len() { '.' } else { ',' };
            self.add_menu_text(window, &format!("{PREFIX}{TAB}{text}{end}"));
            extra_lines += 1;
        }
        extra_lines
    }
}

impl DungeonState {
    /// The hero took a way from level `from` to level `to`, and knows of it if
    /// it leads into another dungeon.
    /// C: dungeon.c:recbranch_mapseen()
    pub(crate) fn note_branch(
        &mut self,
        topology: &DungeonTopology,
        from: LevelAddress,
        to: LevelAddress,
    ) {
        if from.dungeon == to.dungeon {
            return;
        }
        // We only care about forward branches.
        let branch = topology
            .connections
            .iter()
            .position(|b| b.end1 == from && b.end2 == to);
        if branch.is_some() {
            self.seen_level(from).branch = branch;
        }
    }
}

impl DungeonTopology {
    /// The depth at which the overview starts to count `level`'s dungeon.
    fn overview_depth_start(&self, level: LevelAddress) -> i32 {
        // Calculate level number: the Quest and Fort Ludios count their own.
        if self.in_quest(level) || self.is_named(level, "knox") {
            1
        } else {
            self.dungeon(level).depth_start.unwrap_or(1)
        }
    }
}

impl DungeonState {
    /// What the hero knows of `level`.
    /// C: dungeon.c:init_mapseen()
    /// C: dungeon.c:find_mapseen()
    pub(super) fn seen_level(&mut self, level: LevelAddress) -> &mut SeenLevel {
        self.seen_levels.entry(level).or_default()
    }

    /// The hero cannot get back to any level that they have been on, or to none
    /// of dungeon `only`.
    /// C: dungeon.c:remdun_mapseen()
    pub(crate) fn forget_dungeons(&mut self, only: Option<i16>) {
        for (address, seen) in &mut self.seen_levels {
            if only.is_none_or(|only| only == address.dungeon) {
                seen.unreachable = true;
            }
        }
    }
}

/// How many rooms and subrooms C remembers for a level.
/// C: SIZE(mapseen.msrooms)
const SEEN_ROOMS: usize = 82;

impl SavedLayout for Features {
    const SIZE: usize = 4;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        for count in [
            &mut self.fountains,
            &mut self.sinks,
            &mut self.altars,
            &mut self.thrones,
            &mut self.graves,
            &mut self.trees,
        ] {
            f.small_bits(2, count);
        }
        f.unused_bits(6); // water, lava, ice
        f.small_bits(2, &mut self.shops);
        f.small_bits(2, &mut self.temples);
        // 0 is for none and for several.
        let mut alignment = match self.altar_alignment {
            Some(-1) => 1,
            Some(0) => 2,
            Some(1) => 3,
            _ => 0,
        };
        f.bits(2, &mut alignment);
        self.altar_alignment = match alignment {
            1..=3 => Some(alignment as i8 - 2),
            _ => None,
        };
        let shop_base = RoomKind::Shop as u32;
        let mut shop = match self.shop {
            None | Some(ShopSeen::Several) => 0,
            Some(ShopSeen::Untended) => shop_base - 1,
            Some(ShopSeen::Kind(kind)) => shop_base + kind as u32,
        };
        f.bits(5, &mut shop);
        self.shop = match shop {
            0 if self.shops == 0 => None,
            0 => Some(ShopSeen::Several),
            kind if kind >= shop_base && ((kind - shop_base) as usize) < SHTYPES.len() => {
                Some(ShopSeen::Kind((kind - shop_base) as usize))
            }
            _ => Some(ShopSeen::Untended),
        };
    }
}

/// What C keeps as `struct mapseen_flags`.
struct SeenFlags<'a>(&'a mut SeenLevel);

impl SavedLayout for SeenFlags<'_> {
    const SIZE: usize = 4;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        let seen = &mut *self.0;
        f.bit(&mut seen.unreachable);
        f.unused_bits(1); // forgot
        for flag in [
            &mut seen.known_bones,
            &mut seen.oracle,
            &mut seen.sokoban_solved,
            &mut seen.big_room,
            &mut seen.castle,
            &mut seen.has_drawbridge,
            &mut seen.valley,
            &mut seen.sanctum,
            &mut seen.fort,
            &mut seen.rogue_level,
            &mut seen.quest_summons,
            &mut seen.questing,
            &mut seen.vibrating_square,
        ] {
            f.bit(flag);
        }
    }
}

/// C: struct mapseen_rooms
#[derive(Default)]
struct SavedRoom {
    seen: bool,
    untended: bool,
}

impl SavedLayout for SavedRoom {
    const SIZE: usize = 4;
    fn fields(&mut self, f: &mut LayoutFields<'_>) {
        f.bit(&mut self.seen);
        f.bit(&mut self.untended);
    }
}

/// Checks the sizes of the parts of C `struct mapseen` that files have, for the
/// tests that know C's.
pub fn check_saved_sizes(features: usize, flags: usize, rooms: usize) {
    crate::persistence::save_layout::field_offsets(&mut Features::default());
    crate::persistence::save_layout::field_offsets(&mut SeenFlags(&mut SeenLevel::default()));
    crate::persistence::save_layout::field_offsets(&mut SavedRoom::default());
    assert_eq!(
        [Features::SIZE, SeenFlags::SIZE, SavedRoom::SIZE],
        [features, flags, rooms],
        "the saved parts of struct mapseen have C's sizes"
    );
}

impl DungeonState {
    /// Writes what the hero knows of each level.
    /// C: dungeon.c:save_mapseen()
    pub(crate) fn save_seen_levels(&mut self, topology: &DungeonTopology, writer: &mut SaveWriter) {
        let no_branch = topology.connections.len();
        writer.i32(self.seen_levels.len() as i32);
        for (&(mut address), seen) in &mut self.seen_levels {
            writer.i32(seen.branch.unwrap_or(no_branch) as i32);
            writer.structure(&mut address);
            writer.structure(&mut seen.features);
            writer.structure(&mut SeenFlags(seen));
            let name = seen.annotation.as_deref().unwrap_or_default();
            writer.i32(name.len() as i32);
            writer.bytes(name.as_bytes());
            for index in 0..SEEN_ROOMS {
                let known = seen.rooms.iter().find(|room| room.index == index);
                writer.structure(&mut SavedRoom {
                    seen: known.is_some(),
                    untended: known.is_some_and(|room| room.untended),
                });
            }
            writer.dead_heroes(&seen.dead_heroes);
        }
    }

    /// C: dungeon.c:load_mapseen()
    pub(crate) fn restore_seen_levels(
        &mut self,
        topology: &DungeonTopology,
        reader: &mut SaveReader,
    ) -> Result<(), SaveError> {
        self.seen_levels.clear();
        for _ in 0..reader.count()? {
            let branch = reader.count()?;
            let address = reader.structure(LevelAddress::default())?;
            let mut seen = SeenLevel {
                branch: (branch < topology.connections.len()).then_some(branch),
                features: reader.structure(Features::default())?,
                ..SeenLevel::default()
            };
            reader.structure(SeenFlags(&mut seen))?;
            let length = reader.count()?;
            if length > 0 {
                seen.annotation = Some(reader.text(length)?);
            }
            for index in 0..SEEN_ROOMS {
                let room = reader.structure(SavedRoom::default())?;
                if room.seen {
                    seen.rooms.push(SeenRoom {
                        index,
                        untended: room.untended,
                    });
                }
            }
            seen.dead_heroes = reader.dead_heroes()?;
            self.seen_levels.insert(address, seen);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's endgamelevelname() in dungeon.c: the five planes by their
    /// negative depth, and "unknown plane" with the number for any other.
    #[test]
    fn endgame_levels_are_named_by_depth() {
        let cases = [
            (-5, "Astral Plane"),
            (-4, "Plane of Water"),
            (-3, "Plane of Fire"),
            (-2, "Plane of Air"),
            (-1, "Plane of Earth"),
            (0, "unknown plane #0"),
            (-6, "unknown plane #-6"),
        ];
        for (depth, name) in cases {
            assert_eq!(endgame_level_name(depth), name);
        }
    }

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
