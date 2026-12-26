// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from pager.c, do_name.c, hacklib.c and
// mkobj.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Looking at things on the map: the `;` and `/` commands, picking a spot and
//! describing what is shown there, and looking it up in the game's
//! encyclopedia. Lists of what the map shows are in `look_lists.rs`.
//!
//! C: pager.c

use crate::command::CommandResult;
use crate::display::NO_GLYPH;
use crate::dungeon::level::{Level, Terrain};
use crate::game::{Catalog, Game, MonsterId, ObjectId};
use crate::interface::pick_position::{LOOK_ONCE, LOOK_QUICK, LOOK_VERBOSE, glyph_is_object};
use crate::interface::window::TextAttribute;
use crate::monster::creation::{
    APPEARANCE_FURNITURE, APPEARANCE_MONSTER, APPEARANCE_NOTHING, APPEARANCE_OBJECT,
    APPEARANCE_SEEN_CLOSE,
};
use crate::object::names::grammar::an;
use nethack_data::support::coord::Coord;
use nethack_data::support::util::{chebyshev_distance, find_substring_ignore_case};
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;
use nethack_data::tables::monster_type::{FEMALE, NEUTRAL};
use nethack_data::tables::{DEF_MONSYMS, DEF_OC_SYMS, DEF_WARNSYMS, DEFSYMS};

/// What coyotes are called.
/// C: coynames[]
const COYOTE_NAMES: [&str; 22] = [
    "Carnivorous Vulgaris",
    "Road-Runnerus Digestus",
    "Eatibus Anythingus",
    "Famishus-Famishus",
    "Eatibus Almost Anythingus",
    "Eatius Birdius",
    "Famishius Fantasticus",
    "Eternalii Famishiis",
    "Famishus Vulgarus",
    "Famishius Vulgaris Ingeniusi",
    "Eatius-Slobbius",
    "Hardheadipus Oedipus",
    "Carnivorous Slobbius",
    "Hard-Headipus Ravenus",
    "Evereadii Eatibus",
    "Apetitius Giganticus",
    "Hungrii Flea-Bagius",
    "Overconfidentii Vulgaris",
    "Caninus Nervous Rex",
    "Grotesques Appetitus",
    "Nemesis Ridiculii",
    "Canis latrans",
];

/// C: what_is_a_location[]
pub(crate) const WHAT_IS_A_LOCATION: &str = "a monster, object or location";

/// Adds " or " and `new_str` to `buf` unless `buf` has it already;
/// whether it added anything.
/// C: pager.c:append_str()
fn append_text(buf: &mut String, new_str: &str) -> bool {
    const SEP: &str = " or ";
    if find_substring_ignore_case(buf.as_bytes(), new_str.as_bytes()).is_some() {
        return false;
    }
    let old_length = buf.len();
    let buffer_size = crate::interface::message::BUFSZ;
    if old_length >= buffer_size - 1 {
        return false;
    }
    let space_left = buffer_size - 1 - old_length;
    buf.push_str(&SEP[..SEP.len().min(space_left)]);
    if space_left > SEP.len() {
        let n = new_str.len().min(space_left - SEP.len());
        buf.push_str(&new_str[..n]);
    }
    true
}

/// The object type an object, corpse or statue glyph shows.
/// C macro: display.h:glyph_to_obj()
pub(crate) fn glyph_object(glyph: i32) -> ObjectTypeId {
    let n = i32::from(NUMMONS);
    let objects = i32::from(NUM_OBJECTS);
    let in_range = |off: i32, len: i32| (off..off + len).contains(&glyph);
    if in_range(GLYPH_BODY_OFF, n) || in_range(GLYPH_BODY_PILETOP_OFF, n) {
        CORPSE
    } else if glyph_is_statue(glyph) {
        STATUE
    } else if in_range(GLYPH_OBJ_PILETOP_OFF, objects) {
        ObjectTypeId((glyph - GLYPH_OBJ_PILETOP_OFF) as i16)
    } else if in_range(GLYPH_OBJ_OFF, objects) {
        ObjectTypeId((glyph - GLYPH_OBJ_OFF) as i16)
    } else {
        STRANGE_OBJECT
    }
}

/// The monster type whose corpse or statue `glyph` shows.
/// C macro: display.h:glyph_to_body_corpsenm()
/// C macro: display.h:glyph_to_statue_corpsenm()
fn glyph_corpse_species(glyph: i32) -> Option<i32> {
    let n = i32::from(NUMMONS);
    [
        GLYPH_BODY_OFF,
        GLYPH_BODY_PILETOP_OFF,
        GLYPH_STATUE_MALE_OFF,
        GLYPH_STATUE_FEM_OFF,
        GLYPH_STATUE_MALE_PILETOP_OFF,
        GLYPH_STATUE_FEM_PILETOP_OFF,
    ]
    .iter()
    .find(|&&off| (off..off + n).contains(&glyph))
    .map(|off| glyph - off)
}

/// Whether lookat() called the spot plain "ice".
fn look_text_is_ice(s: &str) -> bool {
    s == "ice"
}

/// A statue glyph, of either gender, on a pile or not.
/// C macro: display.h:glyph_is_statue()
pub(crate) fn glyph_is_statue(glyph: i32) -> bool {
    let n = i32::from(NUMMONS);
    [
        GLYPH_STATUE_MALE_OFF,
        GLYPH_STATUE_FEM_OFF,
        GLYPH_STATUE_MALE_PILETOP_OFF,
        GLYPH_STATUE_FEM_PILETOP_OFF,
    ]
    .iter()
    .any(|&off| (off..off + n).contains(&glyph))
}

impl Game {
    /// What the hero looks like to themself.
    /// C: pager.c:self_lookat()
    /// C: pager.c:mhidden_description()
    pub(crate) fn look_at_self(&mut self) -> String {
        // Include race with role unless polymorphed.
        let race = if self.hero.is_polymorphed() {
            String::new()
        } else {
            format!(
                "{} ",
                self.hero_extras
                    .race
                    .adjective
                    .expect("every race has an adjective")
            )
        };
        let p = self.hero.properties[INVIS];
        let sense_self = self.hero.senses_self();
        let invisible = self.hero.has_property(INVIS)
            && p.blocked.is_empty()
            && (sense_self || !self.hero.blind());
        let invisible = if invisible { "invisible " } else { "" };
        let hero_gender = if self.hero.own_form_is_female(&self.flags) {
            FEMALE
        } else {
            0
        };
        let monster_type = self.catalog.monster_types[self.hero.current_species.index()];
        let name = monster_type.names[hero_gender as usize]
            .or(monster_type.names[NEUTRAL as usize])
            .expect("every monster type has a neuter name");
        let steed = match self.hero.steed {
            Some(steed) => format!(", mounted on {}", self.monster_name_your(steed)),
            None => String::new(),
        };
        let hero = self.hero.position;
        let glyph = self.glyph_at(hero.x, hero.y);
        let pose = if self.hero.is_polymorphed() {
            self.hero.appearance_type
        } else {
            APPEARANCE_NOTHING
        };
        let hidden = if pose == APPEARANCE_FURNITURE {
            let what = nethack_data::tables::DEFSYMS[self.hero.appearance as usize]
                .explanation
                .unwrap_or_default();
            format!(", mimicking {}", an(what))
        } else if pose == APPEARANCE_OBJECT {
            format!(", mimicking {}", self.shown_object_name(hero, glyph, true))
        } else if pose == APPEARANCE_MONSTER || !self.hero.undetected {
            String::new()
        } else if monster_type.hides_under() {
            format!(
                ", hiding under {}",
                self.shown_object_name(hero, glyph, true)
            )
        } else if monster_type.is_hider() {
            let place = if monster_type.ceiling_hider() {
                "ceiling"
            } else {
                self.surface(hero.x, hero.y) // Trapper.
            };
            format!(", hiding on the {place}")
        } else if monster_type.symbol == S_EEL && self.is_pool(hero.x, hero.y) {
            ", hiding in murky water".to_owned()
        } else {
            ", hiding".to_owned()
        };
        let cloud = match self
            .level
            .visible_region_at(self.hero.position.x, self.hero.position.y)
        {
            Some(r) if self.level.regions[r].glyph == crate::dungeon::region::GLYPH_POISONCLOUD => {
                ", in a cloud of poison gas"
            }
            Some(_) => ", in a cloud of vapor",
            None => "",
        };
        let chain = match self.hero_extras.worn.ball {
            Some(ball) => format!(", chained to {}", self.a_simple_object_name(ball)),
            None => String::new(),
        };
        let trap = if self.hero.trap_turns != 0 {
            format!(", {}", self.trap_predicament(false))
        } else {
            String::new()
        };
        format!(
            "{invisible}{race}{name} called {}{steed}{hidden}{cloud}{chain}{trap}",
            self.hero_extras.player_name
        )
    }

    /// The object that `glyph` shows at `at`, perhaps with an `article`.
    /// C: pager.c:mhidden_description()
    /// C: pager.c:look_at_object()
    pub(crate) fn shown_object_name(&mut self, at: Coord, glyph: i32, article: bool) -> String {
        if !glyph_is_object(glyph) {
            return "something".to_owned();
        }
        let (object, fake) = self.object_from_map(at, glyph);
        let name = if self.objects.get(object).kind == STRANGE_OBJECT {
            "strange object".to_owned()
        } else {
            self.simple_object_names(object)
        };
        let one = self.objects.get(object).quantity == 1;
        if fake {
            self.delete_shown_object(object);
        }
        if one && article { an(&name) } else { name }
    }

    /// The object that `glyph` shows at `at`, and whether it was made up
    /// for the purpose (as there is none, or a mimic) and must be deleted.
    /// C: pager.c:object_from_map()
    pub(crate) fn object_from_map(&mut self, at: Coord, glyph: i32) -> (ObjectId, bool) {
        let Coord { x, y } = at;
        let glyph_object_type = glyph_object(glyph);
        let at = |g: &Self, head: Option<crate::game::ObjectId>| {
            g.objects
                .next_here_chain(head)
                .into_iter()
                .find(|&o| g.objects.get(o).kind == glyph_object_type)
        };
        let mut object = at(
            self,
            self.level.objects_at[x as usize * crate::dungeon::level::ROWNO + y as usize],
        );
        if object.is_none() {
            object = self
                .objects
                .object_chain(self.level.buried_objects)
                .into_iter()
                .find(|&o| {
                    let item = self.objects.get(o);
                    item.position.x == x && item.position.y == y && item.kind == glyph_object_type
                });
        }
        let mimic = self.level.monster_at_position(x, y).filter(|&m| {
            let m = self.monsters.get(m);
            m.appearance_kind() == APPEARANCE_OBJECT && m.appearance == glyph_object_type.0 as u32
        });
        let (object, fake) = match object.filter(|_| mimic.is_none()) {
            Some(object) => (object, false),
            None => (self.make_shown_object(x, y, glyph, mimic), true),
        };
        // An object next to the hero is seen up close.
        if nethack_data::support::util::distance_squared(Coord { x, y }, self.hero.position) <= 2
            && !self.hero.blind()
            && !self.hero.hallucination()
            && self.objects.get(object).location == crate::object::OBJ_FLOOR
            && self.options.instance_flags.terrain_mode == 0
        {
            self.observe_object(object);
        }
        if let Some(mimic) = mimic
            && (self.objects.get(object).description_known
                || self.monsters.get(mimic).appearance_type & APPEARANCE_SEEN_CLOSE != 0)
        {
            self.monsters.get_mut(mimic).appearance_type |= APPEARANCE_SEEN_CLOSE;
            self.observe_object(object);
        }
        (object, fake)
    }

    /// Makes an object like the one that `glyph` shows at (`x`, `y`), where
    /// there is none, or `mimic`.
    /// C: pager.c:object_from_map()
    fn make_shown_object(
        &mut self,
        x: i16,
        y: i16,
        glyph: i32,
        mimic: Option<MonsterId>,
    ) -> ObjectId {
        use nethack_data::tables::ids::{COIN_CLASS, LEASH, SLIME_MOLD};
        let kind = glyph_object(glyph);
        let t = self.catalog.object_types.types[kind.index()];
        let object = if t.name.is_some() {
            self.make_object(kind, false, false)
        } else {
            // The map shows an extra object type (due to hallucination);
            // pick another item that is a regular one in same object class.
            self.make_random_object(t.class, false)
        };
        // Timers get started even for an uninitialized object.
        if self.objects.get(object).timer_count != 0 {
            self.object_stop_timers(object);
        }
        let (class, kind) = {
            let o = self.objects.get(object);
            (o.class, o.kind)
        };
        if class == COIN_CLASS {
            self.objects.get_mut(object).quantity = 2; // To force pluralization.
        } else if kind == SLIME_MOLD {
            self.objects.get_mut(object).special = self.context.action.current_fruit as i8;
        }
        let shown = mimic
            .and_then(|m| self.monsters.get(m).extensions.as_ref())
            .map(|x| x.corpse_species)
            .filter(|&s| s != i32::from(nethack_data::tables::ids::NON_PM.0));
        if let Some(shown) = shown {
            // A mimic as a corpse or statue.
            if kind == SLIME_MOLD {
                self.objects.get_mut(object).special = shown as i8;
            } else {
                self.objects.get_mut(object).corpse_species = shown;
            }
        } else if let Some(species) = glyph_corpse_species(glyph)
            && matches!(kind, CORPSE | STATUE)
        {
            self.objects.get_mut(object).corpse_species = species;
        }
        let no_charge = kind == STRANGE_OBJECT && self.is_costly_spot(x, y);
        let o = self.objects.get_mut(object);
        if kind == LEASH {
            o.corpse_species = 0; // Not on a leash.
        }
        // Fields needed for the shop price.
        o.location = crate::object::OBJ_FLOOR;
        o.position = Coord { x, y };
        o.no_charge = no_charge;
        object
    }

    /// Deletes an object that `object_from_map()` made up.
    pub(crate) fn delete_shown_object(&mut self, object: ObjectId) {
        self.objects.get_mut(object).location = crate::object::OBJ_FREE;
        self.delete_object(object, None);
    }

    /// Describes the object that `glyph` shows at (`x`, `y`).
    /// C: pager.c:look_at_object()
    pub(super) fn look_at_object(&mut self, x: i16, y: i16, glyph: i32) -> String {
        let (object, fake) = self.object_from_map(Coord { x, y }, glyph);
        let mut buf = if self.objects.get(object).kind != STRANGE_OBJECT {
            let function: fn(&mut Game, crate::game::ObjectId) -> String =
                if self.objects.get(object).description_known {
                    Game::full_object_name_with_price
                } else {
                    Game::full_object_name_vague_quantity
                };
            self.distant_name(object, function)
        } else {
            "strange object".to_owned()
        };
        let terrain = self
            .level
            .cell(Coord { x, y })
            .expect("callers look at a place on the map")
            .terrain;
        let buried = !fake && self.objects.get(object).location == crate::object::OBJ_BURIED;
        let fruit = !fake && is_tree_fruit(self.objects.get(object).kind);
        if fake {
            self.delete_shown_object(object);
        }
        if buried {
            buf.push_str(" (buried)");
        } else if self.level.is_tree(terrain) {
            // "dangling": "hanging" could imply that it's growing on this tree.
            let how = if fruit { "dangling" } else { "stuck" };
            buf.push_str(&format!(" {how} in a tree"));
        } else if matches!(terrain, Terrain::Stone | Terrain::SecretCorridor) {
            buf.push_str(" embedded in stone");
        } else if terrain.is_wall() || terrain == Terrain::SecretDoor {
            buf.push_str(" embedded in a wall");
        } else if self.level.closed_door(x, y) {
            buf.push_str(" embedded in a door");
        } else if self.is_pool(x, y) {
            buf.push_str(" in water");
        } else if self.level.is_lava(x, y) {
            buf.push_str(" in molten lava");
        }
        buf
    }

    /// Describes monster `monster`, shown at `at`.
    /// C: pager.c:look_at_monster()
    /// C: pager.c:monhealthdescr()
    /// C: do_name.c:coyotename()
    pub(super) fn look_at_monster(&mut self, monster: MonsterId, at: Coord) -> String {
        let Coord { x, y } = at;
        let accurate = !self.hero.hallucination();
        let name = if accurate && self.monsters.get(monster).species == PM_COYOTE {
            let name = self.monster_name_with(
                monster,
                crate::monster::names::Article::None,
                None,
                crate::monster::names::NameSuppression::empty(),
                true,
            );
            let m = self.monsters.get(monster);
            let latin = if m.cancelled {
                COYOTE_NAMES[COYOTE_NAMES.len() - 1]
            } else {
                COYOTE_NAMES[m.id as usize % (COYOTE_NAMES.len() - 1)]
            };
            format!("{name} - {latin}")
        } else {
            self.distant_monster_name(monster, crate::monster::names::Article::None)
        };
        let m = self.monsters.get(monster).clone();
        let tail = match (m.position == (Coord { x, y }), m.is_shopkeeper && accurate) {
            (true, _) => "",
            (false, true) => "tail of ",
            (false, false) => "tail of a ",
        };
        let mood = if m.tameness != 0 && accurate {
            "tame "
        } else if m.peaceful && accurate {
            "peaceful "
        } else {
            ""
        };
        let mut text = format!("{tail}{mood}{name}");
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if self.hero.stuck_to == Some(monster) {
            text += if self.hero.swallowed || self.options.instance_flags.saved_swallowed {
                if t.digests() {
                    ", swallowing you"
                } else {
                    ", engulfing you"
                }
            } else if self.hero.is_polymorphed()
                && self
                    .creature_type(crate::monster::traits::Creature::Hero)
                    .sticks()
            {
                ", being held"
            } else {
                ", holding you"
            };
        }
        if m.frozen_timeout != 0 {
            text += ", can't move (paralyzed or sleeping or busy)";
        } else if m.sleeping {
            // Sleeping for an indeterminate duration.
            text += ", asleep";
        } else if m.strategy.intersects(STRAT_WAITMASK) {
            // Arbitrary reason why it isn't moving.
            text += ", meditating";
        }
        if m.leashed {
            text += ", leashed to you";
        }
        // Describe trap if it's not visible.
        if m.trapped
            && self
                .display
                .vision
                .can_see_location(m.position.x, m.position.y)
            && let Some(trap) = self.level.trap_at(m.position)
        {
            let kind = self.level.traps[trap].kind;
            if matches!(i32::from(kind), BEAR_TRAP | WEB | PIT | SPIKED_PIT) {
                text += &format!(", trapped in {}", an(&self.trap_name(kind, false)));
                self.level.traps[trap].seen = true;
            }
        }
        if m.undetected || m.appearance_kind() != 0 || self.level.visible_region_at(x, y).is_some()
        {
            let how = crate::action::zap::monster_effects::HiddenDescription {
                prefix: true,
                article: true,
                region: true,
                ..Default::default()
            };
            text += &self.describe_hidden_monster(monster, how);
        }
        text
    }

    /// How the hero perceives `monster`, unless it is plainly seen.
    /// C: pager.c:look_at_monster()
    fn how_monster_shows(&mut self, monster: MonsterId) -> String {
        use crate::display::vision::{
            MONSEEN_DETECT, MONSEEN_INFRAVIS, MONSEEN_NORMAL, MONSEEN_SEEINVIS, MONSEEN_TELEPAT,
            MONSEEN_WARNMON, MONSEEN_XRAYVIS,
        };
        let how = self.how_monster_seen(monster);
        if how == MONSEEN_NORMAL {
            return String::new();
        }
        let mut ways: Vec<String> = [
            (MONSEEN_NORMAL, "normal vision"),
            (MONSEEN_SEEINVIS, "see invisible"),
            (MONSEEN_INFRAVIS, "infravision"),
            (MONSEEN_TELEPAT, "telepathy"),
            // Eyes of the Overworld.
            (MONSEEN_XRAYVIS, "astral vision"),
            (MONSEEN_DETECT, "monster detection"),
        ]
        .into_iter()
        .filter(|&(bit, _)| how & bit != 0)
        .map(|(_, way)| way.to_owned())
        .collect();
        if how & MONSEEN_WARNMON != 0 {
            ways.push(if self.hero.hallucination() {
                "paranoid delusion".to_owned()
            } else {
                let warned = &self.context.action.warning_type;
                let t = self.monsters.monster_type_of(&self.catalog, monster);
                let kinds = (warned.object | warned.polymorphed) & t.flags2;
                let whom = if kinds.intersects(M2_HUMAN) {
                    "human"
                } else if kinds.intersects(M2_ELF) {
                    "elf"
                } else if kinds.intersects(M2_ORC) {
                    "orc"
                } else if kinds.intersects(M2_DEMON) {
                    "demon"
                } else {
                    let female = self.monsters.get(monster).female;
                    crate::monster::names::species_name(&t, female)
                };
                format!("warned of {}", crate::object::names::grammar::plural(whom))
            });
        }
        ways.join(", ")
    }

    /// Describes a trap of `kind` that the map shows at `at`.
    /// C: pager.c:trap_description()
    pub(super) fn trap_description(&mut self, kind: i32, at: Coord) -> String {
        let Coord { x, y } = at;
        if self.trapped_chest_at(kind, x, y) {
            "trapped chest".to_owned() // Might actually be a large box.
        } else if self.trapped_door_at(kind, Coord { x, y }) {
            "trapped door".to_owned() // Not "trap door"...
        } else {
            self.trap_name(kind as u8, false)
        }
    }

    /// Whether the hero is under water, but not on the Plane of Water.
    fn is_submerged(&self) -> bool {
        self.underwater() && !self.topology.is_water_plane(self.hero.level)
    }

    /// Describes the glyph at `at` into a name, and a note on how a
    /// monster is seen; returns the monster type too.
    /// C: pager.c:lookat()
    #[allow(non_upper_case_globals)] // C's S_* names in the patterns
    fn look_at(&mut self, at: Coord) -> (String, String, Option<Species>) {
        let Coord { x, y } = at;
        use crate::action::detection::TER_MON;
        let glyph = self.glyph_at(x, y);
        let mut species = None;
        let mut seen_how = String::new();
        let mode = self.options.instance_flags.terrain_mode;
        let shows_self = self.hero.is_at(x, y)
            && self.hero.can_spot_self()
            && !(self.options.instance_flags.saved_swallowed
                && self
                    .hero
                    .stuck_to
                    .is_some_and(|engulfer| glyph == self.true_monster_glyph(engulfer)))
            && (mode == 0 || mode & TER_MON != 0);
        let next_to_hero = self.hero.distance_to(x, y) <= 2;
        let buf = if shows_self {
            if self.hero_extras.role.species == PM_WIZARD
                && self.hero_extras.race.species == PM_GNOME
                && !self.hero.is_polymorphed()
            {
                species = Some(PM_WIZARD);
            }
            let mut text = self.look_at_self();
            // When you see yourself normally, no explanation is appended (even
            // if you could also see yourself via other means).
            let unseen = self.hero.invisible() && !self.hero.see_invisible();
            if (unseen || self.hero.undetected)
                && !self.hero.blind()
                && !self.hero.swallowed
                && !self.options.instance_flags.saved_swallowed
            {
                let ways: Vec<&str> = [
                    (self.hero.has_property(INFRAVISION), "infravision"),
                    (self.hero.unblind_telepathy(), "telepathy"),
                    (self.hero.detect_monsters(), "monster detection"),
                ]
                .into_iter()
                .filter(|&(has, _)| has)
                .map(|(_, way)| way)
                .collect();
                if !ways.is_empty() {
                    text += &format!(" [seen: {}]", ways.join(", "));
                }
            }
            text
        } else if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            // All locations when swallowed other than the hero are the monster.
            species = Some(self.monsters.get(engulfer).species);
            format!("interior of {}", self.monster_name(engulfer))
        } else if crate::display::glyph_is_monster(glyph) {
            if let Some(monster) = self.level.monster_at_position(x, y) {
                species = Some(self.monsters.get(monster).species);
                let text = self.look_at_monster(monster, Coord { x, y });
                seen_how = self.how_monster_shows(monster);
                text
            } else if self.hero.hallucination() {
                // 'monster' must actually be a statue.
                self.random_monster_name()
            } else {
                String::new()
            }
        } else if glyph_is_object(glyph) {
            self.look_at_object(x, y, glyph)
        } else if crate::display::glyph_is_trap(glyph) {
            let kind = crate::display::glyph_map_symbol(glyph) - S_arrow_trap + 1;
            self.trap_description(kind as i32, Coord { x, y })
        } else if (GLYPH_WARNING_OFF..GLYPH_STATUE_OFF).contains(&glyph) {
            DEF_WARNSYMS[(glyph - GLYPH_WARNING_OFF) as usize]
                .explanation
                .unwrap_or("")
                .to_owned()
        } else if glyph == GLYPH_INVIS_OFF {
            "remembered, unseen, creature".to_owned()
        } else if glyph == GLYPH_NOTHING_OFF {
            "dark part of a room".to_owned()
        } else if glyph == crate::display::GLYPH_UNEXPLORED {
            match (self.is_submerged(), next_to_hero) {
                // "unknown" == previously mapped but not visible when submerged;
                // better terminology appreciated...
                (true, true) => "land",
                (true, false) => "unknown",
                _ => "unexplored area",
            }
            .to_owned()
        } else if crate::display::glyph_is_map_symbol(glyph) {
            let symbol_index = crate::display::glyph_map_symbol(glyph);
            let position = Coord { x, y };
            let cell = *self
                .level
                .cell(position)
                .expect("callers look at a place on the map");
            match symbol_index {
                S_altar => {
                    use crate::display::AM_SANCTUM;
                    let mask = self.level.altar_mask_at(&self.monsters, x, y);
                    let high = mask & AM_SANCTUM != 0;
                    let astral = self.topology.is_named(self.hero.level, "astral");
                    // Like endgame high priests, endgame high altars are only
                    // recognizable when immediately adjacent.
                    let whose = if astral && !next_to_hero && high {
                        "aligned"
                    } else {
                        crate::hero::role::alignment_text(crate::monster::priest::altar_alignment(
                            mask,
                        ))
                    };
                    format!("{whose} {}altar", if high { "high " } else { "" })
                }
                S_ndoor if self.level.is_drawbridge_wall(x, y) => {
                    "open drawbridge portcullis".to_owned()
                }
                S_ndoor => {
                    use crate::dungeon::level::{D_BROKEN, D_TRAPPED};
                    if cell.door_flags & !D_TRAPPED == D_BROKEN {
                        "broken door".to_owned()
                    } else {
                        "doorway".to_owned()
                    }
                }
                S_cloud => if self.topology.is_named(self.hero.level, "air") {
                    "cloudy area"
                } else {
                    "fog/vapor cloud"
                }
                .to_owned(),
                S_pool | S_water | S_lava | S_lavawall | S_ice => self.water_body_name(x, y),
                S_engroom | S_engrcorr => "engraving".to_owned(),
                S_stone if self.level.seen_angles_at(position) == 0 => "unexplored".to_owned(),
                S_stone if self.is_submerged() => {
                    if next_to_hero { "land" } else { "unknown" }.to_owned()
                }
                S_stone if matches!(cell.terrain, Terrain::Stone | Terrain::SecretCorridor) => {
                    "stone".to_owned()
                }
                _ => DEFSYMS[symbol_index as usize]
                    .explanation
                    .unwrap_or("")
                    .to_owned(),
            }
        } else {
            "unexplored area".to_owned()
        };
        (
            buf,
            seen_how,
            if self.hero.hallucination() {
                None
            } else {
                species
            },
        )
    }

    /// Describes the symbol at `at` (with `looked`) or symbol `symbol`.
    /// Returns how many things it could be and the description, which
    /// starts with the symbol; the first thing it could be, to look up in the
    /// data file; and the monster type that is there.
    /// C: pager.c:do_screen_description()
    /// C: pager.c:is_swallow_sym()
    pub(crate) fn do_screen_description(
        &mut self,
        at: Coord,
        looked: bool,
        symbol: u8,
    ) -> (i32, String, String, Option<Species>) {
        use crate::action::detection::{TER_DETECT, TER_MAP};
        let (glyph, symbol, prefix) = if looked {
            let glyph = self.display.glyph_buffer.borrow().rows[at.y as usize][at.x as usize].glyph;
            (
                glyph,
                self.glyph_info(at.x, at.y, glyph, 0).tty_char,
                format!("{}        ", self.context.encode_glyph(glyph)),
            )
        } else {
            (NO_GLYPH, symbol, format!("{}        ", char::from(symbol)))
        };
        let mode = self.options.instance_flags.terrain_mode;
        let submerged = self.is_submerged();
        let hallucinating = self.hero.hallucination() && !self.program.state.game_over;
        let mut out_str = String::new();
        let mut first_match = String::new();
        let mut found = 0;
        let mut need_to_look = false;
        let hero = self.hero.position;
        // An engulfed or submerged hero sees only next to themself; detection
        // shows some category, so it is mostly background.
        if looked
            && (((self.hero.swallowed || submerged) && chebyshev_distance(at, hero) > 1)
                || (mode & (TER_DETECT | TER_MAP) == TER_DETECT
                    && glyph == self.topology.map_symbol_glyph(&self.hero, S_stone)))
        {
            let unreconnoitered = "unreconnoitered";
            return (
                1,
                format!("{prefix}{unreconnoitered}"),
                unreconnoitered.to_owned(),
                None,
            );
        }
        let shown = &self.display.symbols.shown_symbols[S_sw_tl as usize..=S_sw_br as usize];
        if looked && shown.contains(&symbol) {
            first_match = "the interior of a monster".to_owned();
            out_str = format!("{prefix}{first_match}");
            need_to_look = true; // For the specific monster type.
            found = 1;
        }
        let lookup = SymbolLookup {
            at,
            looked,
            symbol,
            glyph,
            mode,
            submerged,
            hallucinating,
            prefix,
        };
        let mut matches = SymbolMatches {
            out_str,
            first_match,
            found,
            need_to_look,
        };
        matches = self.describe_monster_symbols(&lookup, matches);
        let skipped_venom;
        (matches, skipped_venom) = self.describe_object_symbols(&lookup, matches);
        matches = self.describe_unseen_and_dark(&lookup, matches);
        matches = self.describe_map_symbols(&lookup, matches);
        matches = self.describe_warning_symbols(&lookup, matches);
        let SymbolMatches {
            mut out_str,
            mut first_match,
            mut found,
            need_to_look,
        } = matches;
        let prefix = lookup.prefix;
        if skipped_venom != 0 && found < 2 {
            let x_str = DEF_OC_SYMS[VENOM_CLASS as usize].explanation.unwrap_or("");
            if found == 0 {
                out_str = format!("{prefix}{}", an(x_str));
                first_match = x_str.to_owned();
                found += 1;
            } else {
                found += i32::from(append_text(&mut out_str, &an(x_str)));
            }
        }
        // C's symbol overrides (pet and hero) come only from the
        // accessibility options.
        let _ = NO_GLYPH;

        if found > 4 {
            out_str = format!("{prefix}can be many things");
        }
        let mut there = None;
        if looked && (found > 1 || need_to_look) {
            let (mut look_buf, monster_text, species) = self.look_at(at);
            there = species;
            if look_text_is_ice(&look_buf) {
                look_buf = self.ice_description(at);
            }
            if look_buf == "staircase down"
                && self.topology.is_named(self.hero.level, "x-strt")
                && !self.hero.may_go_on_quest(&self.hero_extras)
            {
                look_buf = "blocked staircase down".to_owned();
            }
            if !look_buf.is_empty() {
                first_match = look_buf;
            }
            if !first_match.is_empty() {
                let mut extra_text = format!(" ({first_match}");
                self.level.add_quoted_engraving(at, &mut extra_text, false);
                // A long engraving is cut short, leaving room for ')'.
                let room = (crate::interface::message::BUFSZ as isize - 2 - out_str.len() as isize)
                    .max(0) as usize;
                extra_text.truncate(room);
                extra_text.push(')');
                let room = crate::interface::message::BUFSZ
                    - 1
                    - out_str.len().min(crate::interface::message::BUFSZ - 1);
                out_str.push_str(&extra_text[..extra_text.len().min(room)]);
                found = 1;
            }
            if !monster_text.is_empty() {
                let note = format!(" [seen: {monster_text}]");
                let room = crate::interface::message::BUFSZ
                    - 1
                    - out_str.len().min(crate::interface::message::BUFSZ - 1);
                out_str.push_str(&note[..note.len().min(room)]);
            }
        }
        (found, out_str, first_match, there)
    }

    /// Adds the monster classes shown with the symbol, and the hero shown as '@'.
    /// C: pager.c:do_screen_description()
    fn describe_monster_symbols(
        &self,
        lookup: &SymbolLookup,
        matches: SymbolMatches,
    ) -> SymbolMatches {
        use crate::action::detection::TER_MON;
        let SymbolLookup {
            at,
            looked,
            symbol,
            mode,
            ref prefix,
            ..
        } = *lookup;
        let SymbolMatches {
            mut out_str,
            mut first_match,
            mut found,
            mut need_to_look,
        } = matches;
        if mode == 0 || mode & TER_MON != 0 {
            for (i, m) in DEF_MONSYMS
                .iter()
                .enumerate()
                .take(MAXMCLASSES as usize)
                .skip(1)
            {
                if i == S_invisible as usize {
                    continue; // Avoid matching on this.
                }
                if symbol
                    == lookup.symbol_of(self, crate::display::symbols::SYM_OFF_M, i, m.symbol as u8)
                    && let Some(explain) = m.explanation.filter(|e| !e.is_empty())
                {
                    need_to_look = true;
                    if found == 0 {
                        out_str = format!("{prefix}{}", an(explain));
                        first_match = explain.to_owned();
                        found += 1;
                    } else {
                        found += i32::from(append_text(&mut out_str, &an(explain)));
                    }
                }
            }
            // '@' as a special case: as a hero who is not normally shown as one.
            let human = S_HUMAN as usize;
            let default = DEF_MONSYMS[human].symbol;
            if symbol
                == lookup.symbol_of(
                    self,
                    crate::display::symbols::SYM_OFF_M,
                    human,
                    default as u8,
                )
                && (if looked {
                    at == self.hero.position
                } else {
                    !self.flags.showrace
                })
                && !(self.hero_extras.race.species == PM_HUMAN
                    || self.hero_extras.race.species == PM_ELF)
                && !self.hero.is_polymorphed()
            {
                found += i32::from(append_text(&mut out_str, "you"));
            }
        }
        SymbolMatches {
            out_str,
            first_match,
            found,
            need_to_look,
        }
    }

    /// Adds the object classes shown with the symbol, and counts the venom it skips.
    /// C: pager.c:do_screen_description()
    fn describe_object_symbols(
        &self,
        lookup: &SymbolLookup,
        matches: SymbolMatches,
    ) -> (SymbolMatches, i32) {
        use crate::action::detection::TER_OBJ;
        let SymbolLookup {
            looked,
            symbol,
            glyph,
            mode,
            ref prefix,
            ..
        } = *lookup;
        let SymbolMatches {
            mut out_str,
            mut first_match,
            mut found,
            mut need_to_look,
        } = matches;
        let boulder_symbol = self.display.symbols.shown_symbols
            [crate::display::symbols::SYM_BOULDER + crate::display::symbols::SYM_OFF_X];
        let mut skipped_venom = 0;
        for (i, class) in DEF_OC_SYMS
            .iter()
            .enumerate()
            .take(MAXOCLASSES as usize)
            .skip(1)
        {
            if mode != 0 && mode & TER_OBJ == 0 {
                break;
            }
            let class_symbol = lookup.symbol_of(
                self,
                crate::display::symbols::SYM_OFF_O,
                i,
                class.symbol as u8,
            );
            let hit = if i != ROCK_CLASS as usize {
                symbol == class_symbol
            } else {
                glyph_is_statue(glyph) || symbol == boulder_symbol
            };
            if !hit {
                continue;
            }
            let mut class_explanation = class.explanation.unwrap_or("");
            if i == ROCK_CLASS as usize && class_explanation == "boulder or statue" {
                if symbol == boulder_symbol {
                    class_explanation = "boulder";
                } else if glyph_is_statue(glyph) {
                    class_explanation = "statue";
                } else if looked {
                    continue;
                }
            }
            need_to_look = true;
            if looked && i == VENOM_CLASS as usize {
                skipped_venom += 1;
                continue;
            }
            if found == 0 {
                out_str = format!("{prefix}{}", an(class_explanation));
                first_match = class_explanation.to_owned();
                found += 1;
            } else {
                found += i32::from(append_text(&mut out_str, &an(class_explanation)));
            }
        }
        (
            SymbolMatches {
                out_str,
                first_match,
                found,
                need_to_look,
            },
            skipped_venom,
        )
    }

    /// Adds a remembered unseen monster, the dark part of a room and unexplored places.
    /// C: pager.c:do_screen_description()
    fn describe_unseen_and_dark(
        &self,
        lookup: &SymbolLookup,
        matches: SymbolMatches,
    ) -> SymbolMatches {
        let SymbolLookup {
            looked,
            symbol,
            glyph,
            submerged,
            ref prefix,
            ..
        } = *lookup;
        let SymbolMatches {
            mut out_str,
            mut first_match,
            mut found,
            need_to_look,
        } = matches;
        // C `DEF_INVISIBLE`: a remembered, unseen monster.
        if symbol == b'I' {
            // For active clairvoyance, use alternate "unseen creature".
            let clairvoyant = self.hero.properties[DETECT_MONSTERS]
                .extrinsic
                .contains(WornSlots::SPECIAL);
            let unseen = if clairvoyant || self.hero.blind() {
                "unseen creature"
            } else {
                "remembered, unseen, creature"
            };
            if found == 0 {
                out_str = format!("{prefix}{}", an(unseen));
                first_match = unseen.to_owned();
                found += 1;
            } else {
                found += i32::from(append_text(&mut out_str, &an(unseen)));
            }
        }
        let show_symbol = |g: &Game, i: usize| g.display.symbols.shown_symbols[i];
        use crate::display::symbols::{SYM_NOTHING, SYM_OFF_X, SYM_UNEXPLORED};
        if glyph == GLYPH_NOTHING_OFF
            || (looked && symbol == show_symbol(self, SYM_NOTHING + SYM_OFF_X))
        {
            let x_str = "the dark part of a room";
            if found == 0 {
                out_str = format!("{prefix}{x_str}");
                first_match = x_str.to_owned();
                found += 1;
            } else {
                found += i32::from(append_text(&mut out_str, x_str));
            }
        }
        if glyph == crate::display::GLYPH_UNEXPLORED
            || (looked && symbol == show_symbol(self, SYM_UNEXPLORED + SYM_OFF_X))
        {
            let x_str = if submerged { "land" } else { "unexplored" };
            if found == 0 {
                out_str = format!("{prefix}{x_str}");
                first_match = x_str.to_owned();
                found += 1;
            } else {
                found += i32::from(append_text(&mut out_str, x_str));
            }
        }
        SymbolMatches {
            out_str,
            first_match,
            found,
            need_to_look,
        }
    }

    /// Adds the map features shown with the symbol, with water first among water and lava.
    /// C: pager.c:do_screen_description()
    fn describe_map_symbols(
        &mut self,
        lookup: &SymbolLookup,
        matches: SymbolMatches,
    ) -> SymbolMatches {
        let SymbolLookup {
            at,
            symbol,
            glyph,
            hallucinating,
            ref prefix,
            ..
        } = *lookup;
        let SymbolMatches {
            mut out_str,
            mut first_match,
            mut found,
            mut need_to_look,
        } = matches;
        let mut hit_trap = false;
        for i in 0..MAXPCHARS {
            let alternative_symbol = if i == S_lava {
                S_water
            } else if i == S_lavawall {
                S_lava
            } else if i == S_water {
                S_lavawall
            } else {
                i
            };
            let Some(x_str) = DEFSYMS[alternative_symbol as usize]
                .explanation
                .filter(|e| !e.is_empty())
            else {
                continue;
            };
            let i = alternative_symbol as usize;
            if symbol != lookup.symbol_of(self, 0, i, DEFSYMS[i].symbol) {
                continue;
            }
            if alternative_symbol == S_darkroom && glyph == GLYPH_NOTHING_OFF {
                continue;
            }
            let article = if x_str.contains(" of a room") {
                2
            } else {
                i32::from(!(alternative_symbol == S_stone || x_str == "air" || x_str == "land"))
            };
            let mut symbol_choices = vec![(alternative_symbol, false, x_str, article)];
            if alternative_symbol == S_pool {
                // "moat" shares the pool's symbol; it is added without
                // counting toward "can be many things".
                symbol_choices.push((S_pool, true, "moat", 1));
            }
            for (index, moat, x_str, article) in symbol_choices {
                let added = self.add_map_symbol_description(
                    found,
                    index,
                    moat,
                    glyph,
                    article,
                    at,
                    x_str,
                    prefix,
                    &mut hit_trap,
                    &mut first_match,
                    &mut out_str,
                );
                if !moat {
                    found = added;
                }
            }
            if alternative_symbol == S_pool {
                need_to_look = true;
            }
            let is_trap =
                (S_arrow_trap..S_arrow_trap + TRAPNUM as u32 - 1).contains(&alternative_symbol);
            if alternative_symbol == S_altar
                || is_trap
                || alternative_symbol == S_engroom
                || alternative_symbol == S_engrcorr
                || alternative_symbol == S_grave
                || (hallucinating
                    && [S_water, S_lava, S_lavawall, S_ice].contains(&alternative_symbol))
            {
                need_to_look = true;
            }
        }
        SymbolMatches {
            out_str,
            first_match,
            found,
            need_to_look,
        }
    }

    /// Adds the warning level shown with the symbol.
    /// C: pager.c:do_screen_description()
    fn describe_warning_symbols(
        &self,
        lookup: &SymbolLookup,
        matches: SymbolMatches,
    ) -> SymbolMatches {
        let SymbolLookup {
            at,
            looked,
            symbol,
            ref prefix,
            ..
        } = *lookup;
        let SymbolMatches {
            mut out_str,
            mut first_match,
            mut found,
            need_to_look,
        } = matches;
        for (i, w) in DEF_WARNSYMS.iter().enumerate().skip(1) {
            if symbol == lookup.symbol_of(self, crate::display::symbols::SYM_OFF_W, i, w.symbol) {
                let x_str = w.explanation.unwrap_or("");
                if found == 0 {
                    out_str = format!("{prefix}{x_str}");
                    first_match = x_str.to_owned();
                    found += 1;
                } else {
                    found += i32::from(append_text(&mut out_str, x_str));
                }
                if looked
                    && self
                        .level
                        .object_kind_at(&self.objects, BOULDER, at.x, at.y)
                {
                    out_str.push_str(" co-located with a boulder");
                }
                break;
            }
        }
        SymbolMatches {
            out_str,
            first_match,
            found,
            need_to_look,
        }
    }

    /// Adds map symbol `idx`'s description `x_str` (with article
    /// `article`: 0 none, 1 a/an, 2 the) to `out_str` after the `found`
    /// descriptions there; water, lava and ice are named for (`cc`) as if
    /// it were that terrain (`moat` for the moat that shares the pool's
    /// symbol). Returns the new count.
    /// C: pager.c:add_cmap_descr()
    #[allow(clippy::too_many_arguments)]
    fn add_map_symbol_description(
        &mut self,
        found: i32,
        index: u32,
        moat: bool,
        glyph: i32,
        mut article: i32,
        _at: Coord,
        x_str: &str,
        prefix: &str,
        hit_trap: &mut bool,
        first_match: &mut String,
        out_str: &mut String,
    ) -> i32 {
        let mut x_str = x_str.to_owned();
        if glyph == NO_GLYPH {
            if x_str == "water" {
                if index == S_pool && !moat {
                    x_str = "pool of water".to_owned();
                } else if index == S_water {
                    x_str = if self.topology.is_named(self.hero.level, "water") {
                        "limitless water"
                    } else {
                        "wall of water"
                    }
                    .to_owned();
                }
            }
        } else if index == S_pool
            || index == S_water
            || index == S_lava
            || index == S_lavawall
            || index == S_ice
        {
            // Named as the terrain being matched, never hallucinated.
            let terrain = if index == S_pool {
                if moat { Terrain::Moat } else { Terrain::Pool }
            } else if index == S_water {
                Terrain::Water
            } else if index == S_lava {
                Terrain::LavaPool
            } else if index == S_lavawall {
                Terrain::LavaWall
            } else {
                Terrain::Ice
            };
            let resistance = self.hero.properties[HALLUC_RES].extrinsic;
            self.hero.properties[HALLUC_RES].extrinsic = WornSlots::from_bits_retain(1);
            let mut name = self.water_body_name_as(terrain);
            self.hero.properties[HALLUC_RES].extrinsic = resistance;
            if name == "pool of water" {
                name.truncate(4);
            } else if name == "molten lava" {
                name = "lava".to_owned();
            }
            let p = name.find(' ').map(|i| &name[i..]);
            article = i32::from(
                !([
                    "water",
                    "ice",
                    "pool",
                    "moat",
                    "lava",
                    "swamp",
                    "molten",
                    "shallow",
                    "limitless",
                    "wall of lava",
                    "wall of water",
                    "frozen",
                ]
                .iter()
                .any(|w| name.starts_with(w))
                    || p.is_some_and(|p| {
                        nethack_data::support::util::compare_ignore_case(p.as_bytes(), b" ice") == 0
                    })),
            );
            x_str = name;
        }
        let is_trap = (S_arrow_trap..S_arrow_trap + TRAPNUM as u32 - 1).contains(&index);
        let with_article = |g: &mut Game, s: &str| match article {
            2 => g.catalog.the(&mut g.program, s),
            1 => an(s),
            _ => s.to_owned(),
        };
        let mut found = found;
        if found == 0 {
            if is_trap && index != S_vibrating_square {
                *out_str = format!("{prefix}a trap");
                *hit_trap = true;
            } else {
                *out_str = format!("{prefix}{}", with_article(self, &x_str));
            }
            *first_match = x_str;
            found = 1;
        } else if !(*hit_trap && is_trap)
            && !(found >= 3 && (S_vodbridge..=S_hcdbridge).contains(&index))
            && (index != S_vibrating_square
                || self.topology.in_hell(self.hero.level)
                || glyph
                    == self
                        .topology
                        .map_symbol_glyph(&self.hero, S_vibrating_square))
        {
            let s = with_article(self, &x_str);
            found += i32::from(append_text(out_str, &s));
            if is_trap && index != S_vibrating_square {
                *hit_trap = true;
            }
        }
        found
    }

    /// The name of the water, lava or ice at (`x`, `y`).
    /// C: pager.c:waterbody_name()
    pub(crate) fn water_body_name(&mut self, x: i16, y: i16) -> String {
        if !crate::dungeon::level::is_on_map(x, y) {
            return "drink".to_owned();
        }
        self.water_body_name_as(self.level.surface_at(x, y))
    }

    /// [`Game::water_body_name`] for terrain `terrain`.
    fn water_body_name_as(&mut self, terrain: Terrain) -> String {
        let hallucinating = self.hero.hallucination() && !self.program.state.game_over;
        let hero_level = self.hero.level;
        let (what, liquid) = match terrain {
            Terrain::LavaPool => ("molten", "lava"),
            Terrain::Ice if !hallucinating => return "ice".to_owned(),
            Terrain::Ice => ("frozen", "water"),
            Terrain::Pool => ("pool of", "water"),
            Terrain::Moat if hallucinating => ("deep", "water"),
            Terrain::Moat => {
                return if self.topology.is_named(hero_level, "medusa") {
                    "shallow sea"
                } else if self.topology.is_named(hero_level, "juiblex") {
                    "swamp"
                } else if self.hero_extras.role.species == PM_SAMURAI
                    && self.topology.is_named(hero_level, "x-strt")
                {
                    "pond"
                } else {
                    "moat"
                }
                .to_owned();
            }
            Terrain::Water if self.topology.is_named(hero_level, "water") => {
                return "limitless water".to_owned();
            }
            Terrain::Water => ("wall of", "water"),
            Terrain::LavaWall => ("wall of", "lava"),
            _ => return "water".to_owned(),
        };
        let liquid = self
            .hero
            .hallucination_liquid(&self.program, &mut self.rng, liquid);
        format!("{what} {liquid}")
    }

    /// Ice described by how soon it melts, when the hero is near enough
    /// to tell; else as [`Game::water_body_name`] names it.
    /// C: pager.c:ice_descr()
    pub(crate) fn ice_description(&mut self, at: Coord) -> String {
        let Coord { x, y } = at;
        let r = if self.hero.xray_range > 2 {
            self.hero.xray_range
        } else {
            2
        };
        let near_distance = (r * r) * 2 - r;
        self.options.instance_flags.ice_rating = -1;
        if self.level.surface_at(x, y) != Terrain::Ice {
            return format!(
                "[ice:{}?]",
                self.level
                    .cell(Coord { x, y })
                    .expect("callers describe a place on the map")
                    .terrain as i32
            );
        }
        let far = self.hero.distance_to(x, y) > near_distance
            || (!self.display.vision.can_see_location(x, y)
                && (!self.hero.is_at(x, y) || self.hero.levitation()));
        if far && !self.context.loop_state.decor_levitate_override {
            return self.water_body_name(x, y);
        }
        // How soon it melts, if it does.
        let left = self.level_extras.spot_time_left(
            &self.clock,
            Coord { x, y },
            crate::timer::MELT_ICE_AWAY,
        );
        let (rating, how) = match left {
            0 => (0, "solid"),
            1001.. => (1, "sturdy"),
            101.. => (2, "steady"),
            51.. => (3, "unsteady"),
            15.. => (4, "thin"),
            _ => (5, "slushy"),
        };
        self.options.instance_flags.ice_rating = rating;
        let what = self.water_body_name(x, y);
        format!("{how} {what}")
    }

    /// Asks what to look at with the `/` command: one of the menu's letters.
    /// C: pager.c:do_look()
    fn ask_what_to_look_at(&mut self) -> Option<u8> {
        use crate::interface::window_helpers::{
            MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, NO_COLOR, PICK_ONE,
        };
        let mut choices = vec![
            (b'/', b'y', "something on the map"),
            (b'i', 0, "something you're carrying"),
            (b'?', b'n', "something else (by symbol or name)"),
        ];
        if !self.hero.swallowed && !self.hero.hallucination() {
            choices.extend([
                (0, 0, ""),
                (b'm', 0, "nearby monsters"),
                (b'M', 0, "all monsters shown on map"),
                (b'o', 0, "nearby objects"),
                (b'O', 0, "all objects shown on map"),
                (b't', b'^', "nearby traps"),
                (b'T', b'"', "all seen or remembered traps"),
                (b'e', b'`', "nearby engravings"),
                (b'E', b'|', "all seen or remembered engravings"),
            ]);
        }
        let window = self
            .window
            .create_window(crate::interface::window::WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        for &(key, group, text) in &choices {
            if key == 0 {
                self.add_menu_text(window, text);
                continue;
            }
            self.add_menu(
                window,
                NO_GLYPH,
                key,
                group,
                TextAttribute::NONE.0,
                NO_COLOR,
                text,
                MENU_ITEMFLAGS_NONE,
                true,
            );
        }
        self.window
            .end_menu(window, Some("What do you want to look at:"));
        let picks = self.select_menu(window, PICK_ONE);
        self.destroy_window(window);
        Some(choices[picks?.first()?.line].0)
    }

    /// Looks at something that is not on the map, as chosen with `choice`, or
    /// lists what is. Returns the symbol to describe, or `None` if done; 0 if
    /// the player is to pick a place on the map.
    /// C: pager.c:do_look()
    fn look_elsewhere(&mut self, choice: u8) -> Option<u8> {
        match choice {
            b'y' | b'/' => return Some(0),
            b'i' => {
                let letter = self.display_inventory(b"", true);
                if letter == 0 || letter == 0x1b {
                    return None;
                }
                let object = self
                    .objects
                    .object_chain(self.hero_extras.inventory)
                    .into_iter()
                    .find(|&o| self.objects.get(o).inventory_letter as u8 == letter)?;
                let name = self.singular(object, Game::object_name);
                if !name.is_empty() {
                    self.look_up(&name, true, true, &mut None);
                }
            }
            b'?' => {
                let mut text = self.ask_line("Specify what? (type the word)");
                if text != " " {
                    // Keep single space as-is.
                    let spaced = nethack_data::support::util::collapse_spaces(text.as_bytes());
                    text = String::from_utf8_lossy(&spaced).into_owned();
                }
                match text.as_bytes() {
                    [] | [0x1b, ..] => {}
                    &[symbol] => return Some(symbol),
                    // User typed in a complete string.
                    _ => {
                        self.look_up(&text, true, true, &mut None);
                    }
                }
            }
            b'm' | b'M' => self.list_shown_things(choice == b'm', true),
            b'o' | b'O' => self.list_shown_things(choice == b'o', false),
            b't' | b'T' => self.list_shown_traps(choice == b't'),
            b'e' | b'E' => self.list_shown_engravings(choice == b'e'),
            _ => {}
        }
        None
    }

    /// Farlook: picks spots on the map and describes them; with `quick`, as
    /// `;` does, one spot and no more. Mouse clicks are not ported.
    /// C: pager.c:do_look()
    fn do_look(&mut self, quick: bool) -> CommandResult {
        let queued = self.context.pop_queued_command();
        let choice = match queued {
            Some(crate::command::QueuedCommand::Key(key)) => Some(key),
            Some(_) => {
                self.context.loop_state.canned_queue.clear();
                None
            }
            None if quick => Some(b'y'),
            None => self.ask_what_to_look_at(),
        };
        let Some(symbol) = choice.and_then(|choice| self.look_elsewhere(choice)) else {
            return CommandResult::OK;
        };
        let from_screen = symbol == 0;
        let mut at = self.hero.position;

        let save_verbose = self.flags.verbose;
        self.flags.verbose = self.flags.verbose && !quick;
        loop {
            let mut answer = 0;
            if from_screen {
                if self.flags.verbose {
                    self.print_message(&format!("Please move the cursor to {WHAT_IS_A_LOCATION}."));
                } else {
                    self.print_message(&format!("Pick {WHAT_IS_A_LOCATION}."));
                }
                answer = self.get_position(&mut at, quick, Some(WHAT_IS_A_LOCATION));
                if answer < 0 || at.x < 0 {
                    break;
                }
                self.flags.verbose = false;
            }
            let (found, out_str, first_match, species) =
                self.do_screen_description(at, from_screen, symbol);
            if found != 0 {
                let win = self.interface.windows.message;
                self.put_mixed(win, TextAttribute::NONE, &out_str);
                // The message log gets this here, as it did not go through
                // print_message().
                let mut dump_text = self.decode_mixed(&out_str).into_bytes();
                if dump_text
                    .first()
                    .is_some_and(|&c| !(b' '..127).contains(&c))
                {
                    dump_text[0] = b' ';
                }
                self.interface
                    .dumplog_message(&String::from_utf8_lossy(&dump_text));
                // Check the data file for information about this thing.
                let verbose = answer == LOOK_VERBOSE;
                if found == 1
                    && answer != LOOK_QUICK
                    && answer != LOOK_ONCE
                    && (verbose || (self.flags.help && !quick))
                {
                    let mut called = Some(String::new());
                    self.look_up(&first_match, false, verbose, &mut called);
                    if let Some(species) = species {
                        let called = called.unwrap_or_default();
                        self.tell_of_marauder(&called, species, verbose);
                    }
                }
            } else {
                self.print_message("I've never heard of such things.");
            }
            if !(from_screen && !quick && answer != LOOK_ONCE) {
                break;
            }
        }
        self.flags.verbose = save_verbose;
        CommandResult::OK
    }

    /// The `;` command.
    /// C: pager.c:doquickwhatis()
    pub(super) fn quick_what_is_command(&mut self) -> CommandResult {
        self.do_look(true)
    }

    /// The `/` command.
    /// C: pager.c:dowhatis()
    pub(super) fn what_is_command(&mut self) -> CommandResult {
        self.do_look(false)
    }

    /// Tells more of an orc of the horde that raided a town, whom `name` names,
    /// after asking unless `without_asking`.
    /// C: pager.c:do_supplemental_info()
    fn tell_of_marauder(&mut self, name: &str, species: Species, without_asking: bool) {
        // Provide some info on some specific things meant to support in-game
        // mythology, and not available from data.base or other sources.
        const HORDE: [&str; 8] = [
            "%s is a member of a marauding horde of orcs",
            "rumored to have brutally attacked and plundered",
            "the ordinarily sheltered town that is located ",
            "deep within The Gnomish Mines.",
            "",
            "The members of that vicious horde proudly and ",
            "defiantly acclaim their allegiance to their",
            "leader %s in their names.",
        ];
        const FENCE: [&str; 6] = [
            "\"%s\" is the common dungeon name of",
            "a nefarious orc who is known to acquire property",
            "from thieves and sell it off for profit.",
            "",
            "The perpetrator was last seen hanging around the",
            "stairs leading to the Gnomish Mines.",
        ];
        if !self.catalog.monster_types[species.index()].is_orc() {
            return;
        }
        let gang = find_substring_ignore_case(name.as_bytes(), b" of ");
        let fence = find_substring_ignore_case(name.as_bytes(), b" the Fence");
        if gang.is_none() && fence.is_none() {
            return;
        }
        // C never tells `without_asking` (UB-057, bug-compatible with C).
        if without_asking || !self.ask_for_more_info(name) {
            return;
        }
        let (text, leader) = match gang {
            Some(at) => (&HORDE[..], &name[at + " of ".len()..]),
            None => (&FENCE[..], ""),
        };
        let window = self
            .window
            .create_window(crate::interface::window::WindowKind::Menu);
        let mut named = false;
        for line in text {
            let line = if line.contains("%s") {
                let who = if named { leader } else { name };
                named = true;
                line.replacen("%s", who, 1)
            } else {
                (*line).to_owned()
            };
            self.window.put_string(window, TextAttribute::NONE, &line);
        }
        self.window.display_window(window, false);
        self.destroy_window(window);
    }

    fn ask_for_more_info(&mut self, what: &str) -> bool {
        const START: &str = "More info about \"";
        let room = crate::interface::window_helpers::QBUFSZ - 1 - (START.len() + 2);
        let what: String = what.chars().take(room).collect();
        self.ask_yes_or_no(&format!("{START}{what}\"?")) == b'y'
    }
}

impl Level {
    /// Adds an engraving's text to `buf` when farlook describes the
    /// engraving itself (`buf` is " (engraving" or " (grave").
    /// Adds it to any `buf` if `always`, for the lists of engravings.
    /// C: pager.c:add_quoted_engraving()
    pub(super) fn add_quoted_engraving(&self, at: Coord, buf: &mut String, always: bool) -> bool {
        let Coord { x, y } = at;
        let Some(engraving) = self.engraving_at(x, y) else {
            return false;
        };
        let is_engraving = buf == " (engraving";
        let headstone = buf == " (grave";
        if !is_engraving && !headstone && !always {
            return false;
        }
        let e = &self.engravings[engraving];
        let temporary = if e.read {
            format!(
                " with {}: \"{}\"",
                if headstone {
                    "headstone reading"
                } else {
                    "remembered text"
                },
                e.remembered
            )
        } else {
            format!(
                " {} you haven't read",
                if headstone { "whose headstone" } else { "that" }
            )
        };
        buf.push_str(&temporary);
        true
    }
}

/// What do_screen_description() looks for, and what it knows already.
/// C: pager.c:do_screen_description()
struct SymbolLookup {
    at: Coord,
    /// Whether the symbol was picked on the map, rather than typed.
    looked: bool,
    symbol: u8,
    glyph: i32,
    /// The terrain mode's filter: 0 for everything.
    mode: u32,
    submerged: bool,
    hallucinating: bool,
    /// The symbol and spaces, which every description starts with.
    prefix: String,
}

impl SymbolLookup {
    /// The symbol that is looked for: as shown, or the default one.
    /// C: pager.c:do_screen_description()
    fn symbol_of(&self, g: &Game, offset: usize, i: usize, default: u8) -> u8 {
        if self.looked {
            g.display.symbols.shown_symbols[offset + i]
        } else {
            default
        }
    }
}

/// The descriptions do_screen_description() has found so far.
/// C: pager.c:do_screen_description()
struct SymbolMatches {
    out_str: String,
    first_match: String,
    found: i32,
    need_to_look: bool,
}

/// What the encyclopedia may have `name` under, without a count, curses,
/// parentheses and the like: its name, another, and what it is called.
/// C: pager.c:checkfile()
struct LookedUp {
    name: String,
    /// How much was cut off before it.
    cut: usize,
    other: Option<String>,
    called: Option<String>,
}

/// C: pager.c:checkfile()
fn names_to_look_up(name: &str) -> Option<LookedUp> {
    let strip = |s: &mut String, prefixes: &[&str]| match prefixes
        .iter()
        .find_map(|p| s.strip_prefix(p).map(str::to_owned))
    {
        Some(rest) => {
            *s = rest;
            true
        }
        None => false,
    };
    let skip_digits = |s: &str| {
        s.trim_start_matches(|c: char| c.is_ascii_digit())
            .to_owned()
    };
    let mut s = name.to_ascii_lowercase();
    strip(&mut s, &["interior of "]);
    // Remove leading article, or count prefix ("2 ya") which can come from
    // looking at map.
    if !strip(&mut s, &["a ", "an ", "the ", "some "])
        && s.starts_with(|c: char| c.is_ascii_digit())
    {
        s = skip_digits(&s);
        strip(&mut s, &[" "]);
    }
    strip(&mut s, &["pair of "]);
    strip(&mut s, &["tame ", "peaceful "]);
    strip(&mut s, &["invisible "]);
    strip(&mut s, &["saddled "]);
    strip(&mut s, &["blessed ", "uncursed ", "cursed "]);
    strip(&mut s, &["empty "]);
    strip(&mut s, &["partly used ", "partly eaten "]);
    if s.starts_with("statue of ") {
        s.truncate(6);
    } else if s.starts_with("figurine of ") {
        s.truncate(8);
    }
    // Remove enchantment ("+0 aklys").
    if let [b'+' | b'-', b'0'..=b'9', ..] = s.as_bytes() {
        s = skip_digits(&s[1..]);
        strip(&mut s, &[" "]);
    }
    let mut cut = name.len() - s.len();
    if let Some(rest) = s.strip_prefix("moist towel") {
        // C skips "mo" and writes "wet" over "ist".
        s = format!("wet towel{rest}");
        cut += 2;
    }
    if s.is_empty() {
        return None;
    }
    // Adjust the input to remove "named " and "called ".
    let mut other = None;
    let mut called = None;
    let end = match (s.find(" named "), s.find(" called ")) {
        (Some(n), called) => {
            other = Some(s[n + 7..].to_owned());
            // "named" is the other but truncate at "called".
            Some(called.filter(|&c| c < n).unwrap_or(n))
        }
        (None, Some(c)) => {
            other = Some(s[c + 8..].to_owned());
            called = find_substring_ignore_case(name.as_bytes(), b" called ")
                .map(|at| name[at + 8..].to_owned());
            Some(c)
        }
        (None, None) => s.find(", "),
    };
    if let Some(end) = end.filter(|&e| e > 0) {
        s.truncate(end);
    }
    // Strip article from alternate name ("called a wand of something").
    if let Some(other) = &mut other {
        strip(other, &["a ", "an ", "the "]);
    }
    // Remove charges or "(lit)" or wizmode "(N aum)".
    for s in [Some(&mut s), other.as_mut()].into_iter().flatten() {
        if let Some(i) = s.find(" (").filter(|&i| i > 0) {
            s.truncate(i);
        }
    }
    Some(LookedUp {
        name: s,
        cut,
        other,
        called,
    })
}

impl Game {
    /// Looks up `name` in the encyclopedia and shows what it has, after asking
    /// unless the player `typed` it or `without_asking`. Sets `called` (if
    /// wanted) to what the thing is called.
    /// C: pager.c:checkfile()
    fn look_up(
        &mut self,
        name: &str,
        typed: bool,
        without_asking: bool,
        called: &mut Option<String>,
    ) {
        self.consult_encyclopedia(name, typed, without_asking, false, called);
    }

    /// Whether the game's encyclopedia has an entry for `name`.
    /// C: pager.c:ia_checkfile()
    pub(super) fn check_file_has(&mut self, name: &str) -> bool {
        self.consult_encyclopedia(name, false, true, true, &mut None)
    }

    /// Looks up `name` in the encyclopedia, as [`Game::look_up`]; whether an
    /// entry was found that the player wanted to see. With `ia_checking`,
    /// only whether there is one.
    /// C: pager.c:checkfile()
    fn consult_encyclopedia(
        &mut self,
        name: &str,
        typed: bool,
        without_asking: bool,
        ia_checking: bool,
        called: &mut Option<String>,
    ) -> bool {
        let Some(file) = self.program.data_file("data") else {
            self.print_message("Cannot open 'data' file!");
            return false;
        };
        let Some((names, other)) = self.catalog.look_up_names(name) else {
            return false;
        };
        if let (Some(called), Some(name)) = (called.as_mut(), &names.called) {
            called.clone_from(name);
        }
        let mut found = false;
        let mut first_place = None;
        let passes = if other == names.name { 0..1 } else { 0..2 };
        for pass in passes.rev() {
            let wanted = if pass == 1 { &other } else { &names.name };
            let entry = match encyclopedia_entry(&file, wanted) {
                Ok(entry) => entry,
                Err(problem) => {
                    self.impossible(problem.text());
                    return found;
                }
            };
            let Some((place, count)) = entry else {
                if typed && pass == 0 && first_place.is_none() {
                    self.print_message("You don't have any information on those things.");
                }
                continue;
            };
            if pass == 1 {
                first_place = Some(place);
            } else if first_place == Some(place) {
                return found; // The same entry again.
            }
            if !typed && !without_asking && !self.ask_for_more_info(wanted) {
                continue;
            }
            found = true;
            if ia_checking {
                return found;
            }
            // The library's seek keeps within the file.
            let mut position = place.clamp(0, file.len() as i64) as usize;
            let window = self
                .window
                .create_window(crate::interface::window::WindowKind::Menu);
            for _ in 0..count {
                let Some(text) = encyclopedia_text_line(&file, &mut position) else {
                    self.impossible(EncyclopediaError::Damaged.text());
                    self.destroy_window(window);
                    return found;
                };
                let text = String::from_utf8_lossy(&text).into_owned();
                self.window.put_string(window, TextAttribute::NONE, &text);
            }
            self.window.display_window(window, false);
            self.destroy_window(window);
        }
        found
    }
}

/// What is wrong with the encyclopedia, as C finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EncyclopediaError {
    /// It has no second line.
    Unreadable,
    /// It is not as `makedefs` writes it.
    Damaged,
}

impl EncyclopediaError {
    /// What C's impossible() says of it.
    fn text(self) -> &'static str {
        match self {
            Self::Unreadable => "can't read 'data' file",
            Self::Damaged => "'data' file in wrong format or corrupted",
        }
    }
}

/// `line` without its newline and a carriage return before it, if it has a
/// newline.
/// C: hacklib.c:strip_newline()
fn without_newline(line: &[u8]) -> Option<&[u8]> {
    let newline = line.iter().position(|&c| c == b'\n')?;
    let line = &line[..newline];
    Some(line.strip_suffix(b"\r").unwrap_or(line))
}

/// Where in the encyclopedia file `file` (C's `data`) the text of the first
/// entry with a key that matches `name` is, and how many lines it has;
/// `None` if no key matches. A key that starts with `~` keeps the entry
/// from matching.
/// C: pager.c:checkfile()
fn encyclopedia_entry(file: &[u8], name: &str) -> Result<Option<(i64, i32)>, EncyclopediaError> {
    use crate::rumors::{BUFSZ, read_line, scan_integer};
    let mut position = 0;
    // Skip the first record; read the second, the start of the texts.
    read_line(file, &mut position, BUFSZ).ok_or(EncyclopediaError::Unreadable)?;
    let header = read_line(file, &mut position, BUFSZ).ok_or(EncyclopediaError::Unreadable)?;
    let text_start = scan_integer(&header, &mut 0, 16, 8)
        .filter(|&start| start != 0)
        .ok_or(EncyclopediaError::Damaged)?;
    let mut skipping = false;
    let mut found = false;
    while let Some(line) = read_line(file, &mut position, BUFSZ) {
        match line[0] {
            b'.' => break, // Past the last entry.
            // A number ends the keys of an entry.
            b'0'..=b'9' => skipping = false,
            _ if skipping => {}
            _ => {
                let key = without_newline(&line).ok_or(EncyclopediaError::Damaged)?;
                let (skip, key) = match key.strip_prefix(b"~") {
                    Some(key) => (true, key),
                    None => (false, key),
                };
                if nethack_data::support::string_util::pattern_match(key, name.as_bytes()) {
                    if skip {
                        skipping = true;
                        continue;
                    }
                    found = true;
                    break;
                }
            }
        }
    }
    if !found {
        return Ok(None);
    }
    // Skip over other possible matches for the info.
    let place = loop {
        let line = read_line(file, &mut position, BUFSZ).ok_or(EncyclopediaError::Damaged)?;
        if line[0].is_ascii_digit() {
            break line;
        }
    };
    // sscanf(buf, "%ld,%d\n", &entry_offset, &entry_count) == 2
    let mut at = 0;
    let offset = scan_integer(&place, &mut at, 10, usize::MAX).ok_or(EncyclopediaError::Damaged)?;
    if place.get(at) != Some(&b',') {
        return Err(EncyclopediaError::Damaged);
    }
    at += 1;
    let count = scan_integer(&place, &mut at, 10, usize::MAX).ok_or(EncyclopediaError::Damaged)?;
    Ok(Some((
        (text_start as u64 as i64).wrapping_add(offset),
        count as i32,
    )))
}

/// The next line of an entry's text in the encyclopedia file, without the
/// tab or up to 8 spaces it is indented with, and its tabs expanded; `None`
/// if it is not as `makedefs` writes it.
/// C: pager.c:checkfile()
fn encyclopedia_text_line(file: &[u8], position: &mut usize) -> Option<Vec<u8>> {
    let line = crate::rumors::read_line(file, position, crate::rumors::BUFSZ)?;
    let line = without_newline(&line)?;
    let text = match line {
        [b'\t', rest @ ..] => rest,
        [b' ', ..] => &line[line.iter().take(8).take_while(|&&c| c == b' ').count()..],
        [] => line, // Empty lines are ok.
        _ => return None,
    };
    Some(nethack_data::support::util::expand_tabs(text))
}

impl Catalog {
    /// What the encyclopedia may have `name` under, the less usual name first.
    /// C: pager.c:checkfile()
    fn look_up_names(&self, name: &str) -> Option<(LookedUp, String)> {
        let mut names = names_to_look_up(name)?;
        // If the object is named, then the name is the alternate description;
        // otherwise, the result of makesingular() applied to the name is.
        let other = match &names.other {
            Some(other) => other.clone(),
            None if self.fruit_from_name(names.name.as_bytes(), true).is_ok() => {
                // What C renames the type of object to. It overwrites the start
                // of the text that the name is in (UB-059, bug-compatible with
                // C).
                let fruit = "fruit";
                if names.cut <= fruit.len() {
                    names.name = fruit[names.cut..].to_owned();
                }
                fruit.to_owned()
            }
            None => {
                let single = crate::object::names::grammar::make_singular(names.name.as_bytes());
                String::from_utf8_lossy(&single).into_owned()
            }
        };
        Some((names, other))
    }
}

/// Whether an object of type `kind` grows on trees.
/// C: mkobj.c:is_treefruit()
fn is_tree_fruit(kind: ObjectTypeId) -> bool {
    matches!(kind, APPLE | ORANGE | BANANA | PEAR | EUCALYPTUS_LEAF)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's append_str() in pager.c: " or " and the text, unless the buffer
    /// has it already (ignoring case); cut to fit BUFSZ - 1 characters.
    #[test]
    fn descriptions_are_joined_by_or_once_each() {
        let appended = |start: &str, new: &str| {
            let mut buf = start.to_owned();
            let added = append_text(&mut buf, new);
            (added, buf)
        };
        assert_eq!(appended("", "dog"), (true, " or dog".to_owned()));
        assert_eq!(appended(" or dog", "DOG"), (false, " or dog".to_owned()));
        assert_eq!(
            appended("a doghouse", "dog"),
            (false, "a doghouse".to_owned())
        );
        // strstri() finds an empty text in any buffer.
        assert_eq!(appended("cat", ""), (false, "cat".to_owned()));
        let full = |length: usize| "x".repeat(length);
        assert_eq!(appended(&full(250), "abcdef"), (true, full(250) + " or a"));
        assert_eq!(appended(&full(253), "abcdef"), (true, full(253) + " o"));
        assert_eq!(appended(&full(255), "abcdef"), (false, full(255)));
    }

    fn looked_up(name: &str) -> Option<(String, Option<String>, Option<String>)> {
        names_to_look_up(name).map(|names| (names.name, names.other, names.called))
    }

    /// C's checkfile() in pager.c: the name is lowercased and loses its
    /// article or count, then "pair of", tameness, invisibility, saddle,
    /// curse state, "empty", "partly used" or "eaten" and an enchantment,
    /// in that order; a statue or figurine keeps only that word.
    #[test]
    fn looked_up_names_lose_their_prefixes() {
        for (name, simple) in [
            ("a +2 long sword", "long sword"),
            ("2 uncursed +0 daggers", "daggers"),
            ("The Amulet", "amulet"),
            ("interior of a shop", "shop"),
            ("some tame saddled pony", "pony"),
            ("a pair of blessed speed boots", "speed boots"),
            ("a peaceful invisible watchman", "watchman"),
            // Tameness comes before invisibility, so it stays here.
            ("an invisible peaceful watchman", "peaceful watchman"),
            ("an empty partly used candle", "candle"),
            ("a partly eaten food ration", "food ration"),
            ("statue of a newt", "statue"),
            ("a figurine of a lichen", "figurine"),
            ("-1 ring mail", "ring mail"),
            ("+x", "+x"),
            ("the", "the"),
            ("moist towel", "wet towel"),
            ("lamp (lit)", "lamp"),
            ("dog, the pet", "dog"),
        ] {
            assert_eq!(
                looked_up(name),
                Some((simple.to_owned(), None, None)),
                "{name:?}"
            );
        }
        assert_eq!(looked_up("a "), None);
        assert_eq!(looked_up("3"), None);
    }

    /// C's checkfile() in pager.c: "moist towel" becomes "wet towel" by
    /// moving the start of the name two bytes on (past "mo") and writing
    /// "wet" there, so a fruit's renaming (UB-059) shows what is left of
    /// "fruit" two bytes further on.
    #[test]
    fn a_moist_towel_is_looked_up_two_bytes_further_on() {
        let mut catalog = Catalog::default();
        catalog.fruits.push(crate::object::names::Fruit {
            name: b"wet towel".to_vec(),
            id: 1,
        });
        for (name, cut, looked_up) in [
            ("moist towel", 2, "uit"),
            ("a moist towel", 4, "t"),
            ("wet towel", 0, "fruit"),
            ("a wet towel", 2, "uit"),
        ] {
            assert_eq!(
                names_to_look_up(name).map(|names| names.cut),
                Some(cut),
                "{name:?}"
            );
            let (names, other) = catalog.look_up_names(name).expect("a name");
            assert_eq!((&*names.name, &*other), (looked_up, "fruit"), "{name:?}");
        }
    }

    /// C's checkfile() in pager.c: what follows " named " (or else
    /// " called ") is the other name, without its article and parentheses;
    /// for " called ", the text as given is what the thing is called.
    #[test]
    fn named_and_called_things_have_another_name() {
        let some = |s: &str| Some(s.to_owned());
        for (name, simple, other, called) in [
            (
                "a pair of lenses named The Eyes of the Overworld",
                "lenses",
                some("eyes of the overworld"),
                None,
            ),
            ("tame little dog named Rex", "little dog", some("rex"), None),
            (
                "an uncursed wand called Zap (0:5)",
                "wand",
                some("zap"),
                some("Zap (0:5)"),
            ),
            (
                "a potion called blue named fizz",
                "potion",
                some("fizz"),
                None,
            ),
            (
                "scroll called an omen",
                "scroll",
                some("omen"),
                some("an omen"),
            ),
        ] {
            assert_eq!(
                looked_up(name),
                Some((simple.to_owned(), other, called)),
                "{name:?}"
            );
        }
    }

    /// An encyclopedia as makedefs builds it: "ant" (and "bee", which a "~"
    /// key keeps from matching "bee*"), then "cat" with two lines.
    fn small_encyclopedia() -> Vec<u8> {
        let index = "ant\n~bee\nbee*\n0,2\ncat\n8,2\n.\n17,0\n";
        let head = "#\tThis data file is generated by 'makedefs'.  Do not edit. \n";
        let start = head.len() + "00000000\n".len() + index.len();
        format!("{head}{start:08x}\n{index}\tA.\n\tB.\n\tC.\n  \tD\n").into_bytes()
    }

    /// C's checkfile() in pager.c: the keys before a line number name an
    /// entry; a key that starts with "~" keeps a name from matching.
    #[test]
    fn encyclopedia_entries_are_found_by_their_keys() {
        let file = small_encyclopedia();
        let start = file.len() as i64 - 17;
        assert_eq!(encyclopedia_entry(&file, "ant"), Ok(Some((start, 2))));
        assert_eq!(encyclopedia_entry(&file, "cat"), Ok(Some((start + 8, 2))));
        assert_eq!(encyclopedia_entry(&file, "bee"), Ok(None));
        assert_eq!(encyclopedia_entry(&file, "beetle"), Ok(Some((start, 2))));
        assert_eq!(encyclopedia_entry(&file, "dog"), Ok(None));
        let mut position = (start + 8) as usize;
        assert_eq!(
            encyclopedia_text_line(&file, &mut position),
            Some(b"C.".to_vec())
        );
        // Up to 8 spaces are taken for a tab, and later tabs are expanded.
        assert_eq!(
            encyclopedia_text_line(&file, &mut position),
            Some(b"        D".to_vec())
        );
    }

    /// C's checkfile() in pager.c: a file without a second line cannot be
    /// read; one whose start of the texts, line numbers or texts are not
    /// makedefs' is in the wrong format.
    #[test]
    fn a_damaged_encyclopedia_is_found_out_as_c_finds_it() {
        use EncyclopediaError::{Damaged, Unreadable};
        let file = small_encyclopedia();
        let text = String::from_utf8(file.clone()).expect("ASCII");
        assert_eq!(encyclopedia_entry(b"# one line\n", "ant"), Err(Unreadable));
        assert_eq!(
            encyclopedia_entry(b"#\n00000000\nant\n", "ant"),
            Err(Damaged)
        );
        assert_eq!(encyclopedia_entry(b"#\nnone\nant\n", "ant"), Err(Damaged));
        let damaged = |from: &str, to: &str| text.replacen(from, to, 1).into_bytes();
        // Only the line numbers of a matching entry are read.
        assert_eq!(
            encyclopedia_entry(&damaged("8,2", "x"), "ant"),
            Ok(Some((file.len() as i64 - 17, 2)))
        );
        assert_eq!(
            encyclopedia_entry(&damaged("8,2", "8;2"), "cat"),
            Err(Damaged)
        );
        assert_eq!(
            encyclopedia_entry(&damaged("8,2\n.\n17,0\n", ""), "cat"),
            Err(Damaged)
        );
        // A key line is read only up to its end.
        assert_eq!(encyclopedia_entry(b"#\n0000000a\nant", "ant"), Err(Damaged));
        let mut position = 0;
        assert_eq!(encyclopedia_text_line(b"no indent\n", &mut position), None);
        position = 0;
        assert_eq!(encyclopedia_text_line(b"\tno newline", &mut position), None);
    }

    /// C's do_data() in makedefs.c, compared with the `data` file built by
    /// C from the same `data.base`.
    #[cfg(not(miri))]
    #[test]
    fn the_encyclopedia_is_built_as_makedefs_builds_it() {
        let source =
            std::fs::read(std::path::Path::new(crate::REFERENCE_DAT_DIR).join("data.base"))
                .expect("the reference data.base");
        let built = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/data/archive/data"))
            .expect("the installed data");
        assert!(crate::rumors::encyclopedia_file(&source) == built);
    }

    /// C's checkfile() in pager.c: without the 'data' file it says so,
    /// before anything else; with one in the wrong format, impossible()
    /// says so and the window is taken away. A whole game is needed for
    /// the messages and the data directory.
    #[cfg(not(miri))]
    #[test]
    fn a_missing_or_damaged_encyclopedia_is_reported() {
        use crate::interface::window::{HeadlessWindowPort, WindowEvent};
        let directory = std::env::temp_dir().join(format!("nethack-data-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("a directory");
        let mut game = Game::new(1, 1);
        let port = HeadlessWindowPort::new();
        let log = port.event_log();
        game.window = Box::new(port);
        game.init_windows();
        game.program.data_dir = directory.clone();
        let texts = || {
            let events = std::mem::take(&mut *log.borrow_mut());
            let texts = events.iter().filter_map(|event| match event {
                WindowEvent::PutString { text, .. } => Some(text.clone()),
                _ => None,
            });
            texts.collect::<Vec<_>>()
        };
        texts();
        game.look_up("dog", true, true, &mut None);
        assert_eq!(texts(), ["Cannot open 'data' file!"]);
        assert!(!game.check_file_has("dog"));
        assert_eq!(texts(), ["Cannot open 'data' file!"]);

        let damaged = String::from_utf8(small_encyclopedia())
            .expect("ASCII")
            .replace("\tB.", "B.");
        std::fs::write(directory.join("data"), damaged).expect("a data file");
        game.look_up("ant", true, true, &mut None);
        assert_eq!(
            texts(),
            [
                "A.",
                "'data' file in wrong format or corrupted",
                "Program in disorder!",
                "Please report these messages to devteam@nethack.org.",
            ]
        );
        std::fs::remove_dir_all(&directory).expect("it can be removed");
    }
}
