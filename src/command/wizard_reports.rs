// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from wizcmds.c, dungeon.c, timeout.c,
// light.c, region.c, rumors.c, insight.c, glyphs.c, engrave.c and worm.c. The
// Git history records each change and its date.
//
// Copyright (c) Robert Patrick Rankin, 2024.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Dean Luick, 1994
// Copyright (c) 1996 by Jean-Christophe Collet
// Copyright (c) Michael Allison, 2024.
// Copyright (c) Michael Allison, 2021.
// Copyright (c) Robert Patrick Rankin, 2009.
// NetHack may be freely redistributed.  See license for details.

//! What wizard mode's commands tell about the game's inner state: memory use,
//! timers, lights, vision, the dungeon, and how likely things are.
//!
//! C: wizcmds.c
//! C: dungeon.c
//! C: timeout.c
//! C: light.c
//! C: region.c
//! C: rumors.c

use crate::display::light::{LS_MONSTER, LS_OBJECT, LightId};
use crate::display::symbols::GraphicsSet;
use crate::display::vision::{COULD_SEE, IN_SIGHT, TEMP_LIT};
use crate::dungeon::LevelAddress;
use crate::dungeon::init::BranchType;
use crate::dungeon::level::Level;
use crate::dungeon::level::{COLNO, ROWNO, Terrain};
use crate::game::Options;
use crate::game::{Game, Hero, MonsterId, ObjectId};
use crate::hero::attributes::TIMEOUT;
use crate::interface::window::{TextAttribute, WindowId, WindowKind};
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, NO_COLOR, PICK_NONE, PICK_ONE,
};
use crate::monster::MonsterStore;
use crate::object::names::grammar::plural;
use crate::object::names::grammar::plural_suffix;
use crate::timer::{TIMER_GLOBAL, TIMER_LEVEL, TIMER_MONSTER, TIMER_OBJECT, TimerArg};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;
use nethack_data::tables::monster_type::NEUTRAL;

/// Properties with a timeout, by interest in how it counts down, and what they
/// are called. The player can give the hero any of them with `#wizintrinsic`.
/// C: propertynames[]
pub(super) const TIMED_PROPERTIES: [(u8, &str); 68] = [
    (INVULNERABLE, "invulnerable"),
    (STONED, "petrifying"),
    (SLIMED, "becoming slime"),
    (STRANGLED, "strangling"),
    (SICK, "fatally sick"),
    (STUNNED, "stunned"),
    (CONFUSION, "confused"),
    (HALLUC, "hallucinating"),
    (BLINDED, "blinded"),
    (DEAF, "deafness"),
    (VOMITING, "vomiting"),
    (GLIB, "slippery fingers"),
    (WOUNDED_LEGS, "wounded legs"),
    (SLEEPY, "sleepy"),
    (TELEPORT, "teleporting"),
    (POLYMORPH, "polymorphing"),
    (LEVITATION, "levitating"),
    (FAST, "very fast"),
    (CLAIRVOYANT, "clairvoyant"),
    (DETECT_MONSTERS, "monster detection"),
    (SEE_INVIS, "see invisible"),
    (INVIS, "invisible"),
    (ACID_RES, "acid resistance"),
    (STONE_RES, "stoning resistance"),
    (DISPLACED, "displaced"),
    (PASSES_WALLS, "pass thru walls"),
    (MAGICAL_BREATHING, "magical breathing"),
    (WWALKING, "water walking"),
    (FIRE_RES, "fire resistance"),
    // From here on they have no timeout in normal play.
    (COLD_RES, "cold resistance"),
    (SLEEP_RES, "sleep resistance"),
    (DISINT_RES, "disintegration resistance"),
    (SHOCK_RES, "shock resistance"),
    (POISON_RES, "poison resistance"),
    (DRAIN_RES, "drain resistance"),
    (SICK_RES, "sickness resistance"),
    (ANTIMAGIC, "magic resistance"),
    (HALLUC_RES, "hallucination resistance"),
    (BLND_RES, "light-induced blindness resistance"),
    (FUMBLING, "fumbling"),
    (HUNGER, "voracious hunger"),
    (TELEPAT, "telepathic"),
    (WARNING, "warning"),
    (WARN_OF_MON, "warn: monster type or class"),
    (WARN_UNDEAD, "warn: undead"),
    (SEARCHING, "searching"),
    (INFRAVISION, "infravision"),
    (ADORNED, "adorned (+/- Cha)"),
    (STEALTH, "stealthy"),
    (AGGRAVATE_MONSTER, "monster aggravation"),
    (CONFLICT, "conflict"),
    (JUMPING, "jumping"),
    (TELEPORT_CONTROL, "teleport control"),
    (FLYING, "flying"),
    (SWIMMING, "swimming"),
    (SLOW_DIGESTION, "slow digestion"),
    (HALF_SPDAM, "half spell damage"),
    (HALF_PHDAM, "half physical damage"),
    (REGENERATION, "HP regeneration"),
    (ENERGY_REGENERATION, "energy regeneration"),
    (PROTECTION, "extra protection"),
    (PROT_FROM_SHAPE_CHANGERS, "protection from shape changers"),
    (POLYMORPH_CONTROL, "polymorph control"),
    (UNCHANGING, "unchanging"),
    (REFLECTING, "reflecting"),
    (FREE_ACTION, "free action"),
    (FIXED_ABIL, "fixed abilities"),
    (LIFESAVED, "life will be saved"),
];

/// How many bytes C's structures take, which `#stats` reports.
mod c_size {
    pub(super) const OBJECT: i64 = 112;
    pub(super) const OBJECT_EXTENSIONS: i64 = 32;
    pub(super) const MONSTER: i64 = 192;
    pub(super) const MONSTER_EXTENSIONS: i64 = 64;
    pub(super) const GUARD: i64 = 640;
    pub(super) const PRIEST: i64 = 56;
    pub(super) const SHOPKEEPER: i64 = 4960;
    pub(super) const MINION: i64 = 8;
    pub(super) const REMNANT: i64 = 28;
    pub(super) const DEAD_HERO: i64 = 184;
    pub(super) const PET: i64 = 64;
    pub(super) const WORM_SEGMENT: i64 = 16;
    pub(super) const TRAP: i64 = 32;
    pub(super) const ENGRAVING: i64 = 64;
    pub(super) const LIGHT_SOURCE: i64 = 32;
    pub(super) const TIMER: i64 = 48;
    pub(super) const SHOP_DAMAGE: i64 = 32;
    pub(super) const REGION: i64 = 96;
    pub(super) const RECTANGLE: i64 = 8;
    pub(super) const DELAYED_KILLER: i64 = 272;
    pub(super) const SEEN_LEVEL: i64 = 384;
}

/// Counts and bytes for `#stats`.
#[derive(Clone, Copy, Default)]
struct Tally {
    count: i64,
    size: i64,
}

impl Tally {
    fn add(&mut self, size: i64) {
        self.count += 1;
        self.size += size;
    }

    /// The line for what is tallied here, called `what`.
    /// C: template[]
    fn line(self, what: &str) -> String {
        format!("{what:<27}  {:4}  {:6}", self.count, self.size)
    }
}

impl std::ops::AddAssign for Tally {
    fn add_assign(&mut self, other: Self) {
        self.count += other.count;
        self.size += other.size;
    }
}

/// What a branch of type `kind` is called.
/// C: dungeon.c:br_string()
fn branch_name(kind: BranchType) -> &'static str {
    match kind {
        BranchType::Portal => "Portal",
        BranchType::NoEnd1 => "Connection",
        BranchType::NoEnd2 => "One way stair",
        BranchType::Stair => "Stair",
    }
}

/// The levels that the player can pick from a menu, by line.
/// C: lchoices
#[derive(Default)]
struct LevelMenu {
    lines: Vec<Option<LevelAddress>>,
    choices: usize,
}

impl Game {
    /// Shows `lines` in a window of kind `kind`.
    fn show_report(&mut self, kind: WindowKind, lines: &[String], blocking: bool) {
        let window = self.window.create_window(kind);
        for line in lines {
            self.window.put_string(window, TextAttribute::NONE, line);
        }
        self.window.display_window(window, blocking);
        self.destroy_window(window);
    }

    /// The `#wizseenv` command: from which angles the hero has seen the map.
    /// C: wizcmds.c:wiz_show_seenv()
    pub(super) fn show_seen_angles_command(&mut self) -> crate::command::CommandResult {
        let hero = self.hero.position;
        let columns = COLNO as i16;
        let mut start = (hero.x - columns / 4).max(1);
        let stop = (start + columns / 2).min(columns);
        // Can't have a line exactly 80 characters long.
        if stop - start == columns / 2 {
            start += 1;
        }
        let lines: Vec<String> = (0..ROWNO as i16)
            .map(|y| {
                let row: String = (start..stop)
                    .map(|x| match self.level.seen_angles_at(Coord { x, y }) {
                        _ if self.hero.is_at(x, y) => "@@".to_owned(),
                        0 => "  ".to_owned(),
                        angles => format!("{angles:02x}"),
                    })
                    .collect();
                row.trim_end_matches(' ').to_owned()
            })
            .collect();
        self.show_report(WindowKind::Text, &lines, true);
        crate::command::CommandResult::OK
    }

    /// The `#vision` command: what the hero could see, sees, and what is lit
    /// for now.
    /// C: wizcmds.c:wiz_show_vision()
    pub(super) fn show_vision_command(&mut self) -> crate::command::CommandResult {
        let mut lines = vec![
            format!(
                "Flags: 0x{COULD_SEE:x} could see, 0x{IN_SIGHT:x} in sight, 0x{TEMP_LIT:x} temp lit"
            ),
            String::new(),
        ];
        for y in 0..ROWNO as i16 {
            let row: String = (1..COLNO as i16)
                .map(|x| match self.display.vision.could_see_bits_at(x, y) {
                    _ if self.hero.is_at(x, y) => '@',
                    0 => ' ',
                    seen => char::from(b'0' + seen),
                })
                .collect();
            lines.push(row.trim_end_matches(' ').to_owned());
        }
        self.show_report(WindowKind::Text, &lines, true);
        crate::command::CommandResult::OK
    }

    /// The `#wmode` command: how each wall is drawn.
    /// C: wizcmds.c:wiz_show_wmodes()
    pub(super) fn show_wall_modes_command(&mut self) -> crate::command::CommandResult {
        let lines: Vec<String> = (0..ROWNO as i16)
            .map(|y| {
                (1..COLNO as i16)
                    .map(|x| {
                        let cell = self
                            .level
                            .cell(Coord { x, y })
                            .expect("the loops cover only the map");
                        if self.hero.is_at(x, y) {
                            '@'
                        } else if cell.terrain.is_wall() || cell.terrain == Terrain::SecretDoor {
                            char::from(b'0' + (cell.door_flags & crate::display::WM_MASK))
                        } else if cell.terrain == Terrain::Corridor {
                            '#'
                        } else if cell.terrain >= Terrain::Room || cell.terrain == Terrain::Door {
                            '.'
                        } else {
                            'x'
                        }
                    })
                    .collect()
            })
            .collect();
        self.show_report(WindowKind::Text, &lines, true);
        crate::command::CommandResult::OK
    }

    /// The `#wizborn` command: the kinds of monsters made, dead and gone.
    /// C: insight.c:doborn()
    pub(super) fn show_births_command(&mut self) -> crate::command::CommandResult {
        let mut lines = vec!["died born".to_owned()];
        for (species, vitals) in self.catalog.monster_vitals.iter().enumerate() {
            let gone = vitals.flags & (G_GENOD | G_EXTINCT);
            if vitals.born == 0 && vitals.died == 0 && gone.is_empty() {
                continue;
            }
            let mark = match gone {
                _ if gone.is_empty() => ' ',
                G_EXTINCT => 'E',
                G_GENOD => 'G',
                _ => 'X',
            };
            let name =
                self.catalog.monster_types[species].names[NEUTRAL as usize].unwrap_or_default();
            lines.push(format!(
                "{:4} {:4} {mark} {name:<30}",
                vitals.died, vitals.born
            ));
        }
        // UB-065, bug-compatible with C: the totals are left out.
        lines.push(String::new());
        self.show_report(WindowKind::Text, &lines, false);
        crate::command::CommandResult::OK
    }

    /// The `#wizobjprobs` command: how often each kind of object is made.
    /// C: wizcmds.c:wiz_objprobs()
    pub(super) fn show_object_odds_command(&mut self) -> crate::command::CommandResult {
        let types = &self.catalog.object_types.types[FIRST_OBJECT.index()..];
        let mut sums = std::collections::HashMap::new();
        for t in types {
            *sums.entry(t.class).or_insert(0) += i32::from(t.probability);
        }
        let mut class = types[0].class;
        let mut lines = Vec::new();
        for t in types {
            let Some(name) = t.name else {
                continue; // Placeholders for extra descriptions.
            };
            if t.class != class {
                lines.push(String::new());
            }
            class = t.class;
            let (odds, sum) = (i32::from(t.probability), sums[&class]);
            let percent = odds as f32 * 100.0 / sum as f32;
            let percent = if percent.is_nan() {
                format!("{:>6}", c_nan())
            } else {
                format!("{percent:6.2}")
            };
            lines.push(format!("{odds:4} / {sum:4} ({percent}%): {name}"));
        }
        self.show_report(WindowKind::Text, &lines, false);
        crate::command::CommandResult::OK
    }

    /// The `#wizmondiff` command: monsters whose difficulty in the table is not
    /// what it would be by the formula.
    /// C: wizcmds.c:wiz_mon_diff()
    pub(super) fn show_monster_difficulties_command(&mut self) -> crate::command::CommandResult {
        let mut lines = Vec::new();
        for (species, t) in self.catalog.monster_types.iter().enumerate() {
            if t.symbol == 0 {
                break;
            }
            let (calculated, given) = (t.monster_strength(), i32::from(t.difficulty));
            if calculated == given {
                continue;
            }
            if lines.is_empty() {
                lines.push("Review of monster difficulty ratings [index:level]:".to_owned());
            }
            let level = i32::from(t.level).min(50); // For named demons.
            lines.push(format!(
                "{:<18} [{species:3}:{level:2}]: calculated: {calculated:2}, \
                 hardcoded: {given:2} ({:+})",
                t.names[NEUTRAL as usize].unwrap_or_default(),
                given - calculated
            ));
        }
        if lines.is_empty() {
            lines.push("No monster difficulty discrepancies were detected.".to_owned());
        }
        self.show_report(WindowKind::Text, &lines, false);
        crate::command::CommandResult::OK
    }

    /// The `#wizdispmacros` command, which looks for glyphs that the display
    /// takes for something they are not.
    /// C: wizcmds.c:wiz_display_macros()
    pub(super) fn check_glyphs_command(&mut self) -> crate::command::CommandResult {
        use crate::display::{
            glyph_is_map_symbol, glyph_is_monster, glyph_map_symbol, glyph_species,
        };
        let mut lines = Vec::new();
        let symbols = nethack_data::tables::DEFSYMS.len();
        for glyph in 0..MAX_GLYPH {
            if glyph_is_map_symbol(glyph) {
                let symbol = glyph_map_symbol(glyph);
                if symbol as usize >= symbols {
                    lines.push(format!(
                        "glyph_to_cmap(glyph={glyph}) returns {symbol} \
                         exceeds defsyms[{symbols}] bounds (MAX_GLYPH = {MAX_GLYPH})"
                    ));
                }
            }
            if glyph_is_monster(glyph) && glyph_species(glyph).is_none() {
                lines.push(format!(
                    "glyph_to_mon(glyph={glyph}) exceeds mons[{NUMMONS}] bounds"
                ));
            }
        }
        if lines.is_empty() {
            lines.push("No display macro issues detected.".to_owned());
        } else {
            lines.insert(0, "Display macro issues:".to_owned());
        }
        self.show_report(WindowKind::Text, &lines, false);
        crate::command::CommandResult::OK
    }

    /// The `#wizthrowranges` command: how far the hero would throw one of
    /// each kind of object, and how far they would recoil.
    /// C: wizcmds.c:wiz_throwranges()
    pub(super) fn show_throw_ranges_command(&mut self) -> crate::command::CommandResult {
        use crate::combat::hero_throwing::Toss;
        let recoils = self.topology.is_air_plane(self.hero.level) || self.hero.levitation();
        let mut lines = vec![
            "throw/hurtle range calculations:".to_owned(),
            format!(
                "{:<35} {:<4} {:<1} {:<10} {:<7} {:<6}  {:<5}",
                "name",
                "owt",
                if recoils { "^" } else { " " },
                "wielded",
                "t-units",
                "urange",
                "range"
            ),
            String::new(),
        ];
        let weapon = self.hero_extras.worn.weapon;
        for kind in 1..self.catalog.object_types.types.len() {
            let kind = nethack_data::tables::ObjectTypeId(kind as i16);
            // C fills in a zeroed object on its stack (o_id 0, on no list),
            // weighing it before it has a class.
            let object = self.objects.insert(crate::object::Object {
                kind,
                quantity: 1,
                ..crate::object::Object::default()
            });
            let weight = self.objects.weight(&self.catalog, object);
            let class = self.catalog.object_types.types[kind.index()].class;
            {
                let o = self.objects.get_mut(object);
                o.weight = weight as _;
                o.class = class;
            }
            if kind == SLIME_MOLD || class == ILLOBJ_CLASS {
                self.objects.remove(object);
                continue;
            }
            let toss = self.toss_kind(object);
            let crossbow = toss == Toss::LauncherFiredAmmo
                && self.objects.weapon_type(&self.catalog, weapon) == P_CROSSBOW;
            // Crossbow range is independent of strength.
            let mut units = if crossbow {
                18
            } else {
                i32::from(self.condensed_strength())
            } / 2;
            if toss == Toss::LauncherFiredAmmo {
                if crossbow {
                    units = BOLT_LIM;
                } else {
                    units += 1;
                }
            } else if toss == Toss::HandTossedAmmo && class != GEM_CLASS {
                // UB-110, bug-compatible with C: rounded up, where the
                // range is figured from units rounded down.
                units = (units + 1) / 2;
            }
            let throw_units = if kind == BOULDER { 20 } else { units };
            // The hero's weapon is never counted as worn here, so nothing is
            // tethered.
            let (range, recoil) = self.throwing_ranges(object, toss, None);
            let name = self.object_name(object);
            // Naming the launcher makes an object of id 0 of its own.
            self.objects.remove(object);
            let wielded = match weapon {
                Some(weapon) if toss == Toss::LauncherFiredAmmo => self.simple_object_names(weapon),
                _ => String::new(),
            };
            let short = range < throw_units - 1;
            let note = if range > throw_units && kind == BOULDER {
                " ok (boulder special case)"
            } else if short && weight >= 100 {
                " ok (heavy)"
            } else if short && weight >= 60 {
                " ok (medium-heavy)"
            } else if short && weight >= 20 {
                " ok (slightly-heavy)"
            } else if short && recoil - range > 1 {
                " <-"
            } else {
                ""
            };
            // UB-110, bug-compatible with C: no line marks recoiling.
            lines.push(format!(
                "{name:<35} {weight:4} {:<1} {wielded:<10} {throw_units:4}  {recoil:4}   {range:4} {note:<15}",
                " "
            ));
        }
        self.show_report(WindowKind::Text, &lines, true);
        crate::command::CommandResult::OK
    }

    /// The `#wizcustom` command: the glyphs with symbols of the player's own.
    /// C: wizcmds.c:wiz_custom()
    /// C: wizcmds.c:wizcustom_callback()
    /// C: glyphs.c:wizcustom_glyphnames()
    pub(super) fn show_custom_glyphs_command(&mut self) -> crate::command::CommandResult {
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        let tabs = self.options.instance_flags.menu_tab_sep;
        let heading = if tabs {
            "glyph\tglyph identifier\tsym\tclr\tcustomcolor\tunicode\tutf8"
        } else {
            "    glyph  glyph identifier                             \
             sym   clr customcolor unicode utf8"
        };
        self.add_menu_heading(win, heading);
        let colors = self.options.instance_flags.color_count;
        let set = &self.display.symbols.sets[GraphicsSet::Primary as usize];
        let mut title = format!(
            "#wizcustom: colorcount={colors} {}",
            set.name.as_deref().unwrap_or("default")
        );
        if self.display.symbols.current_graphics == GraphicsSet::Primary && set.name.is_some() {
            title.push_str(", active");
        }
        if let Some(handler) = set.handling.name() {
            title.push_str(&format!(", handler={handler}"));
        }
        for glyph in 0..MAX_GLYPH {
            let map = self.display.glyph_map[glyph as usize];
            if map.character.is_none() && map.custom_color == 0 {
                continue;
            }
            let Some(name) = crate::display::glyph_customization::glyph_name(glyph) else {
                continue;
            };
            let symbol = self.display.symbols.shown_symbols[map.symbol_index as usize];
            let mut text = if tabs {
                format!(
                    "[{glyph:04}]\t{name}\t'\\{symbol:03}'\t{:02}\t{:011x}\t",
                    map.color, map.custom_color
                )
            } else {
                format!(
                    "[{glyph:04}] {name:<45}'\\{symbol:03}' {:02} {:011x} ",
                    map.color, map.custom_color
                )
            };
            if let Some(character) = map.character {
                text.push_str(&format!("U+{:04x}", u32::from(character)));
                let mut separator = if tabs { '\t' } else { ' ' };
                for byte in character.encode_utf8(&mut [0; 4]).bytes() {
                    text.push_str(&format!("{separator}<{byte}>"));
                    separator = ' ';
                }
            }
            self.add_choice(win, 0, &text, MENU_ITEMFLAGS_NONE);
        }
        self.window.end_menu(win, Some(&title));
        self.select_menu(win, PICK_NONE);
        self.destroy_window(win);
        self.redraw_screen();
        crate::command::CommandResult::OK
    }

    /// The `#timeout` command: what will happen when.
    /// C: timeout.c:wiz_timeout_queue()
    /// C: timeout.c:print_queue()
    /// C: timeout.c:kind_name()
    pub(super) fn show_timers_command(&mut self) -> crate::command::CommandResult {
        let mut lines = vec![
            format!("Current time = {}.", self.clock.moves),
            String::new(),
            "Active timeout queue:".to_owned(),
            String::new(),
        ];
        if self.level_extras.timers.is_empty() {
            lines.push(" <empty>".to_owned());
        } else {
            lines.push("timeout  id   kind   call".to_owned());
        }
        for timer in &self.level_extras.timers {
            let kind = match timer.kind {
                TIMER_LEVEL => "level",
                TIMER_GLOBAL => "global",
                TIMER_OBJECT => "object",
                TIMER_MONSTER => "monster",
                _ => "unknown",
            };
            // C has the address of the object or monster.
            let argument = match timer.argument {
                TimerArg::Object(object) => i64::from(self.objects.get(object).id),
                TimerArg::Monster(monster) => i64::from(self.monsters.get(monster).id),
                TimerArg::Location(at) => i64::from(at.x) << 16 | i64::from(at.y),
                TimerArg::Global(argument) => argument,
            };
            let call = crate::timer::TIMER_NAMES[timer.function_index as usize];
            let (timeout, id) = (timer.timeout, timer.id);
            if let (crate::timer::ROT_CORPSE, TimerArg::Object(corpse)) =
                (timer.function_index, timer.argument)
            {
                // A rotting corpse also shows its species.
                let species = self.objects.get(corpse).corpse_species;
                let name = usize::try_from(species)
                    .ok()
                    .filter(|&s| s < NUMMONS as usize)
                    .and_then(|s| {
                        self.catalog.monster_types[s].names
                            [nethack_data::tables::monster_type::NEUTRAL as usize]
                    })
                    .unwrap_or("");
                lines.push(format!(
                    " {timeout:4}   {id:4}  {kind:<6} {call}(0x{argument:x} {name})"
                ));
            } else {
                lines.push(format!(
                    " {timeout:4}   {id:4}  {kind:<6} {call}(0x{argument:x})"
                ));
            }
        }
        lines.push(String::new());
        self.hero.list_timed_properties(&mut lines);
        if self.hero.swallow_turns != 0 {
            lines.push(String::new());
            lines.push(format!("Swallow countdown is {}.", self.hero.swallow_turns));
        }
        if self.hero.vault_turns != 0 {
            lines.push(String::new());
            lines.push(format!("Vault counter is {}.", self.hero.vault_turns));
        }
        self.level.list_visible_regions(&self.options, &mut lines);
        let left = self.level.stasis_until - self.clock.moves;
        if left >= 0 {
            lines.push(String::new());
            let turns = if left > 0 { "turns" } else { "more turn" };
            lines.push(format!("Level is no-teleport for {} {turns}.", left + 1));
        }
        self.show_report(WindowKind::Menu, &lines, false);
        crate::command::CommandResult::OK
    }

    /// The `#lightsources` command.
    /// C: light.c:wiz_light_sources()
    pub(super) fn show_lights_command(&mut self) -> crate::command::CommandResult {
        let hero = self.hero.position;
        let mut lines = vec![
            format!("Mobile light sources: hero @ ({:2},{:2})", hero.x, hero.y),
            String::new(),
        ];
        if self.level_extras.lights.is_empty() {
            lines.push("<none>".to_owned());
        } else {
            lines.push("location range flags  type    id".to_owned());
            lines.push("-------- ----- ------ ----  -------".to_owned());
        }
        for light in &self.level_extras.lights {
            let what = match (light.kind, light.id) {
                (LS_OBJECT, _) => "obj",
                (LS_MONSTER, LightId::Hero) => "you",
                (LS_MONSTER, LightId::Monster(m))
                    if self.monsters.monster_is_local(&self.off_level_lists, m) =>
                {
                    "mon"
                }
                (LS_MONSTER, _) => "<m>", // Migrating.
                _ => "???",
            };
            // C has the address of the object or monster.
            let id = match light.id {
                LightId::Object(object) => self.objects.get(object).id,
                LightId::Monster(monster) => self.monsters.get(monster).id,
                LightId::Hero => 1,
                LightId::Flash => 0,
            };
            lines.push(format!(
                "  {:2},{:2}   {:2}   0x{:04x}  {what}  0x{id:x}",
                light.position.x, light.position.y, light.range, light.flags
            ));
        }
        self.show_report(WindowKind::Menu, &lines, false);
        crate::command::CommandResult::OK
    }

    /// The `#wizwhere` command: the special levels and branches.
    /// C: wizcmds.c:wiz_where()
    /// C: dungeon.c:print_dungeon()
    pub(super) fn show_dungeon_command(&mut self) -> crate::command::CommandResult {
        let win = self.window.create_window(WindowKind::Menu);
        self.list_dungeon(win, None);
        let mut lines = Vec::new();
        let floating = |b: &&crate::dungeon::init::Branch| {
            usize::try_from(b.end1.dungeon).is_ok_and(|d| d >= self.topology.dungeons.len())
        };
        for branch in self.topology.connections.iter().filter(floating) {
            if lines.is_empty() {
                lines.push(String::new());
                lines.push("Floating branches".to_owned());
            }
            let to = &self.topology.dungeon(branch.end2).definition.name;
            lines.push(format!("   {} to {to}", branch_name(branch.kind)));
        }
        let (here, hero) = (self.hero.level, self.hero.position);
        let portal = self
            .level
            .traps
            .iter()
            .find(|t| i32::from(t.kind) == MAGIC_PORTAL);
        let named = |name| self.topology.is_named(here, name);
        let place = if self.topology.is_invocation_level(here) {
            let at = self.level.invocation_position.unwrap_or_default();
            Some(format!(
                "Invocation position @ ({},{}), hero @ ({},{})",
                at.x, at.y, hero.x, hero.y
            ))
        } else if let Some(portal) = portal {
            let at = portal.position;
            Some(format!(
                "Portal @ ({},{}), hero @ ({},{})",
                at.x, at.y, hero.x, hero.y
            ))
        } else {
            // Only say so when actually expecting a portal.
            let expected = ["earth", "water", "fire", "air", "x-strt", "knox"];
            (expected.into_iter().any(named) || self.hero.at_quest_entrance(&self.topology))
                .then(|| "No portal found.".to_owned())
        };
        if let Some(place) = place {
            lines.push(String::new());
            lines.push(place);
        }
        for line in &lines {
            self.window.put_string(win, TextAttribute::NONE, line);
        }
        self.window.display_window(win, true);
        self.destroy_window(win);
        crate::command::CommandResult::OK
    }

    /// The player picks a level from a menu of special ones and those with
    /// branches.
    /// C: dungeon.c:print_dungeon()
    pub(crate) fn pick_level_from_menu(&mut self) -> Option<LevelAddress> {
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        let mut menu = LevelMenu::default();
        self.list_dungeon(win, Some(&mut menu));
        self.window.end_menu(win, Some("Level teleport to where:"));
        let picks = self.select_menu(win, PICK_ONE);
        self.destroy_window(win);
        menu.lines[picks?.first()?.line]
    }

    /// Lists each dungeon's special levels and branches in window `win`, or as
    /// `menu` there.
    /// C: dungeon.c:print_dungeon()
    /// C: dungeon.c:unplaced_floater()
    fn list_dungeon(&mut self, win: WindowId, mut menu: Option<&mut LevelMenu>) {
        let here = self.hero.level;
        let astral = self.topology.named_levels["astral"].dungeon;
        for index in 0..self.topology.dungeons.len() as i16 {
            if menu.is_some() && self.topology.in_endgame(here) && index != astral {
                continue;
            }
            let dungeon = &self.topology.dungeons[index as usize];
            // Fort Ludios, until a vault has the way there.
            let unplaced = self.topology.connections.iter().any(|b| {
                b.end1.dungeon as usize >= self.topology.dungeons.len() && b.end2.dungeon == index
            });
            let (name, levels) = (&dungeon.definition.name, i32::from(dungeon.level_count));
            let start = dungeon.depth_start.unwrap_or(0);
            let what = if unplaced { "depth" } else { "level" };
            let mut text = if levels > 1 {
                let what = plural(what);
                format!("{name}: {what} {start} to {}", start + levels - 1)
            } else {
                format!("{name}: {what} {start}")
            };
            // Most entrances are uninteresting.
            let entry = i32::from(dungeon.entry_level);
            if entry != 1 {
                text.push_str(&if entry == levels {
                    ", entrance from below".to_owned()
                } else {
                    format!(", entrance on {}", start + entry - 1)
                });
            }
            match menu.as_deref_mut() {
                Some(menu) => {
                    self.add_menu_heading(win, &text);
                    menu.lines.push(None);
                }
                None => self.window.put_string(win, TextAttribute::NONE, &text),
            }
            let special: Vec<(LevelAddress, String)> = self
                .topology
                .special_levels
                .iter()
                .filter(|s| s.address.dungeon == index)
                .map(|s| (s.address, s.definition.name.clone()))
                .collect();
            let mut last = 0;
            for (level, name) in special {
                self.list_branches(win, index, last, level.level, menu.as_deref_mut());
                let mark = if level == here { '*' } else { ' ' };
                let mut text = format!("{mark} {name}: {}", self.topology.depth(level));
                if self.topology.is_named(level, "castle") {
                    text.push_str(&format!(" (tune {})", self.topology.castle_tune));
                }
                self.list_level(win, level, &text, unplaced, menu.as_deref_mut());
                last = level.level;
            }
            // Branches after the last special level.
            self.list_branches(win, index, last, i16::MAX, menu.as_deref_mut());
        }
    }

    /// Lists the branches from dungeon `dungeon` after level `low` through
    /// `high`.
    /// C: dungeon.c:print_branch()
    /// C: dungeon.c:chr_u_on_lvl()
    fn list_branches(
        &mut self,
        win: WindowId,
        dungeon: i16,
        low: i16,
        high: i16,
        mut menu: Option<&mut LevelMenu>,
    ) {
        let branches: Vec<_> = self
            .topology
            .connections
            .iter()
            .filter(|b| b.end1.dungeon == dungeon && low < b.end1.level && b.end1.level <= high)
            .cloned()
            .collect();
        for branch in branches {
            let level = branch.end1;
            let mark = if menu.is_some() && level == self.hero.level {
                '*'
            } else {
                ' '
            };
            let text = format!(
                "{mark} {} to {}: {}",
                branch_name(branch.kind),
                self.topology.dungeon(branch.end2).definition.name,
                self.topology.depth(level)
            );
            self.list_level(win, level, &text, false, menu.as_deref_mut());
        }
    }

    /// Lists `level` as `text`; in a menu, the player can pick it if the hero
    /// can get there.
    /// C: dungeon.c:tport_menu()
    /// C: dungeon.c:unreachable_level()
    fn list_level(
        &mut self,
        win: WindowId,
        level: LevelAddress,
        text: &str,
        unplaced: bool,
        menu: Option<&mut LevelMenu>,
    ) {
        let Some(menu) = menu else {
            self.window.put_string(win, TextAttribute::NONE, text);
            return;
        };
        let t = &self.topology;
        let unreachable = unplaced
            || (t.in_endgame(self.hero.level) && !t.in_endgame(level))
            || t.special_levels
                .iter()
                .any(|s| s.address == level && s.definition.name == "dummy");
        // This assumes there are at most 52 interesting levels.
        let letter = match menu.choices {
            n @ ..26 => b'a' + n as u8,
            n => b'A' + (n - 26) as u8,
        };
        menu.choices += 1;
        menu.lines.push((!unreachable).then_some(level));
        let text = if unreachable {
            format!("    {text}")
        } else {
            text.to_owned()
        };
        self.add_menu(
            win,
            crate::display::NO_GLYPH,
            letter,
            0,
            TextAttribute::NONE.0,
            NO_COLOR,
            &text,
            MENU_ITEMFLAGS_NONE,
            !unreachable,
        );
    }

    /// The `#wizrumorcheck` command: the first and last line of each file of
    /// random texts.
    /// C: wizcmds.c:wiz_rumor_check()
    /// C: rumors.c:rumor_check()
    pub(super) fn check_rumors_command(&mut self) -> crate::command::CommandResult {
        // C makes its window when it has something to show in it.
        let mut lines = self.rumor_file_report();
        for (what, file) in [
            ("Engravings:", "engrave"),
            ("Epitaphs:", "epitaph"),
            ("Bogus monsters:", "bogusmon"),
        ] {
            if let Some(report) = self.text_file_report(what, file) {
                lines.get_or_insert_default().extend(report);
            }
        }
        if let Some(lines) = lines {
            self.show_report(WindowKind::Text, &lines, true);
        }
        crate::command::CommandResult::OK
    }

    /// The `#stats` command: how much memory C would use for this game.
    /// C: wizcmds.c:wiz_show_stats()
    /// C: dungeon.c:overview_stats()
    pub(super) fn show_memory_command(&mut self) -> crate::command::CommandResult {
        const HEADER: &str = "                             count  bytes";
        const SEPARATOR: &str = "---------------------------  ----- -------";
        let monsters = |g: &Self, head| g.monsters.monster_chain(head);
        let mut lines = vec![
            "Current memory statistics:".to_owned(),
            HEADER.to_owned(),
            format!("  Objects, base size {}", c_size::OBJECT),
        ];
        let mut grand_total = Tally::default();
        let mut total = Tally::default();
        for (what, head, always) in [
            ("invent", self.hero_extras.inventory, true),
            ("fobj", self.level.floor_objects, true),
            ("buried", self.level.buried_objects, false),
            (
                "migrating obj",
                self.off_level_lists.migrating_objects,
                false,
            ),
            ("billobjs", self.off_level_lists.bill_objects, false),
        ] {
            let mut tally = Tally::default();
            self.tally_objects(head, &mut tally);
            if tally.count != 0 || always {
                total += tally;
                lines.push(tally.line(what));
            }
        }
        for (what, head) in [
            ("minvent", self.level.monsters),
            ("migrating minvent", self.off_level_lists.migrating_monsters),
        ] {
            let mut tally = Tally::default();
            for monster in monsters(self, head) {
                self.tally_objects(self.monsters.get(monster).inventory, &mut tally);
            }
            if tally.count != 0 {
                total += tally;
                lines.push(tally.line(what));
            }
        }
        let contained = self.tally_contents();
        if contained.count != 0 {
            total += contained;
            lines.push(contained.line("contained"));
        }
        let finish = |lines: &mut Vec<String>, what: &str, total: &mut Tally, all: &mut Tally| {
            lines.push(SEPARATOR.to_owned());
            lines.push(total.line(what));
            *all += std::mem::take(total);
        };
        finish(&mut lines, "  Obj total", &mut total, &mut grand_total);

        lines.push(String::new());
        lines.push(format!("  Monsters, base size {}", c_size::MONSTER));
        for (what, head, here) in [
            ("fmon", self.level.monsters, true),
            ("migrating", self.off_level_lists.migrating_monsters, false),
        ] {
            let mut tally = Tally::default();
            for monster in monsters(self, head) {
                tally.add(self.monsters.monster_bytes(
                    &self.level,
                    self.monsters.get(monster),
                    here.then_some(monster),
                ));
            }
            if tally.count != 0 || here {
                total += tally;
                lines.push(tally.line(what));
            }
        }
        finish(&mut lines, "  Mon total", &mut total, &mut grand_total);

        lines.push(String::new());
        lines.push("  Overview".to_owned());
        let (mut levels, mut annotations) = (Tally::default(), Tally::default());
        let mut dead_heroes = Tally::default();
        // C notes the level that the hero is on before they leave it.
        let here = self.hero.level;
        if !self.dungeon_state.seen_levels.contains_key(&here) {
            levels.add(c_size::SEEN_LEVEL);
        }
        for seen in self.dungeon_state.seen_levels.values() {
            levels.add(c_size::SEEN_LEVEL);
            for _ in &seen.dead_heroes {
                dead_heroes.add(c_size::DEAD_HERO);
            }
            if let Some(annotation) = &seen.annotation {
                annotations.add(annotation.len() as i64 + 1);
            }
        }
        let what = format!("general, size {}", c_size::SEEN_LEVEL);
        lines.push(levels.line(&what));
        if dead_heroes.count != 0 {
            lines.push(dead_heroes.line(&format!("cemetery, size {}", c_size::DEAD_HERO)));
        }
        if annotations.count != 0 {
            lines.push(annotations.line("annotations, text"));
        }
        total += levels;
        total += dead_heroes;
        total += annotations;
        finish(&mut lines, "  Over total", &mut total, &mut grand_total);

        lines.push(String::new());
        lines.push("  Miscellaneous".to_owned());
        total = self.tally_miscellany(&mut lines);
        finish(&mut lines, "  Misc total", &mut total, &mut grand_total);

        lines.push(String::new());
        lines.push(SEPARATOR.to_owned());
        lines.push(grand_total.line("  Grand total"));
        self.show_report(WindowKind::Text, &lines, false);
        crate::command::CommandResult::OK
    }

    /// The bytes C uses for object `object`, without its contents.
    /// C: wizcmds.c:size_obj()
    fn object_bytes(&self, object: ObjectId) -> i64 {
        let text = |s: &Option<String>| s.as_ref().map_or(0, |s| s.len() as i64 + 1);
        let extensions = self.objects.get(object).extensions.as_ref();
        c_size::OBJECT
            + extensions.map_or(0, |x| {
                let monster = x.monster.as_deref();
                c_size::OBJECT_EXTENSIONS
                    + text(&x.name)
                    + monster.map_or(0, |m| self.monsters.monster_bytes(&self.level, m, None))
                    + text(&x.mail_command)
            })
    }

    /// Adds the objects of the chain from `head`, without contents.
    /// C: wizcmds.c:count_obj()
    /// C: wizcmds.c:obj_chain()
    /// C: wizcmds.c:mon_invent_chain()
    fn tally_objects(&self, head: Option<ObjectId>, tally: &mut Tally) {
        for object in self.objects.object_chain(head) {
            tally.add(self.object_bytes(object));
        }
    }

    /// Everything in containers.
    /// C: wizcmds.c:contained_stats()
    /// C: wizcmds.c:count_obj()
    fn tally_contents(&self) -> Tally {
        let mut heads = vec![
            self.hero_extras.inventory,
            self.level.floor_objects,
            self.level.buried_objects,
            self.off_level_lists.migrating_objects,
        ];
        for head in [self.level.monsters, self.off_level_lists.migrating_monsters] {
            for monster in self.monsters.monster_chain(head) {
                heads.push(self.monsters.get(monster).inventory);
            }
        }
        let mut tally = Tally::default();
        while let Some(head) = heads.pop() {
            for object in self.objects.object_chain(head) {
                let contents = self.objects.get(object).contents;
                if contents.is_some() {
                    self.tally_objects(contents, &mut tally);
                    heads.push(contents);
                }
            }
        }
        tally
    }

    /// Lists traps, engravings, timers and the like.
    /// C: wizcmds.c:misc_stats()
    /// C: engrave.c:engr_stats()
    /// C: light.c:light_stats()
    /// C: timeout.c:timer_stats()
    /// C: region.c:region_stats()
    fn tally_miscellany(&self, lines: &mut Vec<String>) -> Tally {
        let mut total = Tally::default();
        let mut list = |what: String, tally: Tally, always: bool| {
            if always || tally.count != 0 || tally.size != 0 {
                total += tally;
                lines.push(tally.line(&what));
            }
        };
        let each = |count: usize, size: i64| Tally {
            count: count as i64,
            size: count as i64 * size,
        };
        let level = &self.level;
        list(
            format!("traps, size {}", c_size::TRAP),
            each(level.traps.len(), c_size::TRAP),
            true,
        );
        let mut engravings = Tally::default();
        for e in &level.engravings {
            let longest = e.actual.len().max(e.pristine.len());
            engravings.add(c_size::ENGRAVING + 3 * (longest as i64 + 1));
        }
        list(
            format!("engravings, size {}+text", c_size::ENGRAVING),
            engravings,
            true,
        );
        list(
            format!("light sources, size {}", c_size::LIGHT_SOURCE),
            each(self.level_extras.lights.len(), c_size::LIGHT_SOURCE),
            false,
        );
        list(
            format!("timers, size {}", c_size::TIMER),
            each(self.level_extras.timers.len(), c_size::TIMER),
            false,
        );
        list(
            format!("shop damage, size {}", c_size::SHOP_DAMAGE),
            each(level.damage.len(), c_size::SHOP_DAMAGE),
            false,
        );
        let room = level.region_room as i64;
        let mut regions = Tally {
            count: level.regions.len() as i64,
            size: room * c_size::REGION,
        };
        for region in &level.regions {
            regions.size += region.rects.len() as i64 * c_size::RECTANGLE;
            regions.size += region.monster_room as i64 * 4;
        }
        list(
            format!(
                "regions, size {}+{}*rect+N",
                c_size::REGION,
                c_size::RECTANGLE
            ),
            regions,
            false,
        );
        let killers = self.context.loop_state.delayed_killers.len();
        list(
            format!(
                "delayed killer{}, size {}",
                plural_suffix(killers as i64),
                c_size::DELAYED_KILLER
            ),
            each(killers, c_size::DELAYED_KILLER),
            false,
        );
        list(
            format!("bones history, size {}", c_size::DEAD_HERO),
            each(level.dead_heroes.len(), c_size::DEAD_HERO),
            false,
        );
        let mut names = Tally::default();
        for name in self.catalog.object_types.called_names.iter().flatten() {
            names.add(name.len() as i64 + 1);
        }
        list("object type names, text".to_owned(), names, false);
        total
    }
}

impl Level {
    /// C: region.c:visible_region_summary()
    /// C: region.c:any_visible_region()
    fn list_visible_regions(&self, options: &Options, lines: &mut Vec<String>) {
        let mut told = false;
        for region in &self.regions {
            if !region.visible || region.time_to_live == -2 {
                continue;
            }
            if !std::mem::replace(&mut told, true) {
                lines.push(String::new());
                lines.push("Visible regions".to_owned());
            }
            let what = if region.argument != 0 {
                format!("poison gas ({})", region.argument)
            } else {
                "vapor".to_owned()
            };
            let b = &region.bounding_box;
            let separator = if options.instance_flags.menu_tab_sep {
                "\t"
            } else {
                "  "
            };
            lines.push(format!(
                "{:5}{separator}{what:<16}{separator}@[{},{}..{},{}]",
                region.time_to_live + 1,
                b.low_x,
                b.low_y,
                b.high_x,
                b.high_y
            ));
        }
    }
}

impl MonsterStore {
    /// The bytes C uses for monster `m`, with the segments of worm `worm`.
    /// C: wizcmds.c:size_monst()
    /// C: worm.c:size_wseg()
    fn monster_bytes(
        &self,
        level: &Level,
        m: &crate::monster::Monster,
        worm: Option<MonsterId>,
    ) -> i64 {
        let worm = worm.filter(|_| m.worm_number != 0);
        let segments = worm.map_or(0, |w| self.count_worm_segments(level, w));
        let mut size = c_size::MONSTER + i64::from(segments) * c_size::WORM_SEGMENT;
        if let Some(x) = m.extensions.as_ref() {
            size += c_size::MONSTER_EXTENSIONS
                + x.given_name.as_ref().map_or(0, |s| s.len() as i64 + 1);
            for (has, bytes) in [
                (x.guard.is_some(), c_size::GUARD),
                (x.priest.is_some(), c_size::PRIEST),
                (x.shopkeeper.is_some(), c_size::SHOPKEEPER),
                (x.minion.is_some(), c_size::MINION),
                (x.pet.is_some(), c_size::PET),
                (x.remnant.is_some(), c_size::REMNANT),
            ] {
                size += if has { bytes } else { 0 };
            }
        }
        size
    }
}

/// What C prints for 0/0, a class of objects that are never made at random.
fn c_nan() -> &'static str {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "-nan"
    } else {
        "nan"
    }
}

impl Hero {
    /// C: timeout.c:wiz_timeout_queue()
    fn list_timed_properties(&self, lines: &mut Vec<String>) {
        let turns = |p: u8| self.properties[p].intrinsic & TIMEOUT;
        let timed = TIMED_PROPERTIES.iter().filter(|&&(p, _)| turns(p) != 0);
        let Some(longest) = timed.clone().map(|(_, name)| name.len()).max() else {
            lines.push("No timed properties.".to_owned());
            return;
        };
        lines.push("Timed properties:".to_owned());
        lines.push(String::new());
        let unusual = TIMED_PROPERTIES
            .iter()
            .position(|&(p, _)| p == COLD_RES)
            .expect("the table lists cold resistance");
        let mut told = false;
        for &(p, name) in timed {
            let index = TIMED_PROPERTIES.iter().position(|t| t.0 == p);
            if !told && index >= Some(unusual) {
                lines.push(" -- settable via #wizintrinsic only --".to_owned());
                told = true;
            }
            lines.push(format!(" {name:<longest$} {:4}", turns(p)));
        }
    }
}
