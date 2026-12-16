//! The commands of wizard mode, with which a game can be set up and looked
//! into for testing.
//!
//! C: wizcmds.c

use crate::game::Game;
use crate::level::{COLNO, Coord, ROWNO, Terrain};
use crate::tables::DEFSYMS;
use crate::tables::ids::{S_fountain, S_sink};
use crate::window::{TextAttribute, WindowKind};

/// What the kinds of terrain are called, by number.
/// C: levltyp[]
const TERRAIN_NAMES: [&str; 38] = [
    "stone",
    "vertical wall",
    "horizontal wall",
    "top-left corner wall",
    "top-right corner wall",
    "bottom-left corner wall",
    "bottom-right corner wall",
    "cross wall",
    "tee-up wall",
    "tee-down wall",
    "tee-left wall",
    "tee-right wall",
    "drawbridge wall",
    "tree",
    "secret door",
    "secret corridor",
    "pool",
    "moat",
    "water",
    "drawbridge up",
    "lava pool",
    "lava wall",
    "iron bars",
    "door",
    "corridor",
    "room",
    "stairs",
    "ladder",
    "fountain",
    "throne",
    "sink",
    "grave",
    "altar",
    "ice",
    "drawbridge down",
    "air",
    "cloud",
    // Not a real terrain type, but used for undiggable stone.
    "unreachable/undiggable",
];

/// The character that stands for terrain number `kind`.
fn terrain_code(kind: u8) -> char {
    char::from(match kind {
        0..10 => b'0' + kind,
        10..36 => b'a' + kind - 10,
        _ => b'A' + kind - 36,
    })
}

impl Game {
    /// Shows `lines` in a window of their own.
    fn show_text(&mut self, lines: &[String], blocking: bool) {
        let window = self.window.create_window(WindowKind::Text);
        for line in lines {
            self.window.put_string(window, TextAttribute::NONE, line);
        }
        self.window.display_window(window, blocking);
        self.window.destroy_window(window);
    }

    /// Shows the kind of terrain everywhere on the level, as codes.
    /// C: wizcmds.c:wiz_map_levltyp()
    pub(crate) fn show_terrain_codes(&mut self) {
        let terrain = |g: &Game, x, y| g.level.cell(Coord { x, y }).expect("on the map").terrain;
        let mut lines: Vec<String> = (0..ROWNO as i16)
            .map(|y| {
                let mut row: String = (1..COLNO as i16)
                    .map(|x| match terrain(self, x, y) {
                        Terrain::Stone if !self.may_dig(x, y) => '*',
                        kind => terrain_code(kind as u8),
                    })
                    .collect();
                if terrain(self, 0, y) != Terrain::Stone || self.may_dig(0, y) {
                    row.push('!');
                }
                row
            })
            .collect();
        let mut about = self.level_summary();
        // Limit the line length to map width.
        about.truncate(COLNO - 1);
        lines.push(about);
        self.show_text(&lines, true);
    }

    /// Where the level is and what it has, in one line.
    /// C: wizcmds.c:wiz_map_levltyp()
    fn level_summary(&self) -> String {
        let here = self.hero.level;
        let level = &self.level;
        let mut text = format!("D:{},L:{}", here.dungeon, here.level);
        let special = self
            .topology
            .special_levels
            .iter()
            .find(|s| s.address == here);
        if let Some(special) = special {
            text += &format!(" \"{}\"", special.definition.name);
            for (has, what) in [
                (special.flags.maze_like, " mazelike"),
                (special.flags.hellish, " hellish"),
                (special.flags.town, " town"),
                (special.flags.rogue_like, " roguelike"),
            ] {
                text += if has { what } else { "" };
            }
        }
        for (count, symbol) in [
            (level.fountain_count, S_fountain),
            (level.sink_count, S_sink),
        ] {
            if count != 0 {
                let symbol = char::from(DEFSYMS[symbol as usize].symbol);
                text += &format!(" {symbol}:{count}");
            }
        }
        for (has, what) in [
            (level.has_vault, " vault"),
            (level.has_shop, " shop"),
            (level.has_temple, " temple"),
            (level.has_court, " throne"),
            (level.has_zoo, " zoo"),
            (level.has_morgue, " morgue"),
            (level.has_barracks, " barracks"),
            (level.has_beehive, " hive"),
            (level.has_swamp, " swamp"),
            (level.no_teleport, " noTport"),
            (level.hard_floor, " noDig"),
            (level.no_magic_mapping, " noMMap"),
            (!level.hero_memory, " noMem"),
            (level.short_sighted, " shortsight"),
            (level.graveyard, " graveyard"),
            (level.is_maze, " maze"),
            (level.is_cavernous, " cave"),
            (level.arboreal, " tree"),
            (level.sokoban_rules, " sokoban-rules"),
            (self.topology.is_invocation_level(here), " invoke"),
            (self.is_wizards_tower_level(), " tower"),
        ] {
            text += if has { what } else { "" };
        }
        // The branch, for completeness' sake.
        let topology = &self.topology;
        text += if here.dungeon == 0 {
            " dungeon"
        } else if topology.in_mines(here) {
            " mines"
        } else if topology.in_sokoban(here) {
            " sokoban"
        } else if topology.in_quest(here) {
            " quest"
        } else if topology.is_named(here, "knox") {
            " ludios"
        } else if here.dungeon == 1 {
            " gehennom"
        } else if topology.in_v_tower(here) {
            " vlad"
        } else if topology.in_endgame(here) {
            " endgame"
        } else {
            let name = topology.dungeon(here).definition.name.as_str();
            let has_article = name
                .get(..4)
                .is_some_and(|s| s.eq_ignore_ascii_case("the "));
            return format!("{text} {}", if has_article { &name[4..] } else { name });
        };
        text
    }

    /// Shows what the codes for terrain mean, in two columns.
    /// C: wizcmds.c:wiz_levltyp_legend()
    pub(crate) fn show_terrain_code_legend(&mut self) {
        let entry = |kind: usize| {
            let name = TERRAIN_NAMES[kind];
            let code = if name.starts_with("unreachable") {
                '*'
            } else {
                terrain_code(kind as u8)
            };
            format!(" {code} - {name:<28}")
        };
        let half = TERRAIN_NAMES.len() / 2;
        let mut lines = vec!["#terrain encodings:".to_owned(), String::new()];
        lines.extend((0..half).map(|i| entry(i) + &entry(i + half)));
        self.show_text(&lines, true);
    }
}
