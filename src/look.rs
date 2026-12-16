//! Looking at things on the map (`pager.c`): the `;` command, picking a
//! spot and describing what is shown there. The descriptions of map
//! symbols, objects and other monsters, and the `/` command's menu and
//! data file lookup, are the rest of farlook (Phase 9.4).
//!
//! C: pager.c

use crate::command::ECMD_OK;
use crate::display::NO_GLYPH;
use crate::game::{Game, MonsterId, ObjectId};
use crate::level::{Coord, Terrain};
use crate::monster_creation::{
    APPEARANCE_FURNITURE, APPEARANCE_MONSTER, APPEARANCE_NOTHING, APPEARANCE_OBJECT,
    APPEARANCE_SEEN_CLOSE,
};
use crate::monster_type::{FEMALE, NEUTRAL};
use crate::object_names::an;
use crate::pick_position::{LOOK_ONCE, LOOK_QUICK, LOOK_VERBOSE, glyph_is_object};
use crate::tables::ids::*;
use crate::tables::{DEF_MONSYMS, DEF_OC_SYMS, DEF_WARNSYMS, DEFSYMS};
use crate::util::{chebyshev_distance, find_substring_ignore_case};
use crate::window::TextAttribute;

/// C: what_is_a_location[]
pub const WHAT_IS_A_LOCATION: &str = "a monster, object or location";

/// Adds " or " and `new_str` to `buf` unless `buf` has it already;
/// whether it added anything.
/// C: pager.c:append_str()
fn append_text(buf: &mut String, new_str: &str) -> bool {
    const SEP: &str = " or ";
    if find_substring_ignore_case(buf.as_bytes(), new_str.as_bytes()).is_some() {
        return false;
    }
    let oldlen = buf.len();
    let bufsz = crate::message::BUFSZ;
    if oldlen >= bufsz - 1 {
        return false;
    }
    let space_left = bufsz - 1 - oldlen;
    buf.push_str(&SEP[..SEP.len().min(space_left)]);
    if space_left > SEP.len() {
        let n = new_str.len().min(space_left - SEP.len());
        buf.push_str(&new_str[..n]);
    }
    true
}

/// The object type an object, corpse or statue glyph shows.
/// C macro: display.h:glyph_to_obj()
pub(crate) fn glyph_object(glyph: i32) -> i16 {
    let n = i32::from(NUMMONS);
    let objs = i32::from(NUM_OBJECTS);
    let in_range = |off: i32, len: i32| (off..off + len).contains(&glyph);
    if in_range(GLYPH_BODY_OFF, n) || in_range(GLYPH_BODY_PILETOP_OFF, n) {
        CORPSE
    } else if glyph_is_statue(glyph) {
        STATUE
    } else if in_range(GLYPH_OBJ_PILETOP_OFF, objs) {
        (glyph - GLYPH_OBJ_PILETOP_OFF) as i16
    } else if in_range(GLYPH_OBJ_OFF, objs) {
        (glyph - GLYPH_OBJ_OFF) as i16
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
        let race = if self.hero_polymorphed() {
            String::new()
        } else {
            format!("{} ", self.race.adjective.expect("a race adjective"))
        };
        let p = self.hero.properties[INVIS];
        let senseself = self.has_property(TELEPAT) || self.has_property(DETECT_MONSTERS);
        let invis = self.has_property(INVIS) && p.blocked == 0 && (senseself || !self.blind());
        let invis = if invis { "invisible " } else { "" };
        let ugender = if self.hero_own_form_is_female() {
            FEMALE
        } else {
            0
        };
        let monster_type = self.monster_types[self.hero.current_species as usize];
        let name = monster_type.names[ugender as usize]
            .or(monster_type.names[NEUTRAL as usize])
            .expect("a monster name");
        // C also tells of the steed and the ball and chain.
        let hero = self.hero.position;
        let glyph = self.glyph_at(hero.x, hero.y);
        let pose = if self.hero_polymorphed() {
            self.hero.appearance_type
        } else {
            APPEARANCE_NOTHING
        };
        let hidden = if pose == APPEARANCE_FURNITURE {
            let what = crate::tables::DEFSYMS[self.hero.appearance as usize]
                .explanation
                .unwrap_or_default();
            format!(", mimicking {}", an(what))
        } else if pose == APPEARANCE_OBJECT {
            format!(
                ", mimicking {}",
                self.shown_object_name(hero.x, hero.y, glyph, true)
            )
        } else if pose == APPEARANCE_MONSTER || !self.hero.undetected {
            String::new()
        } else if monster_type.hides_under() {
            format!(
                ", hiding under {}",
                self.shown_object_name(hero.x, hero.y, glyph, true)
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
        let cloud = match self.visible_region_at(self.hero.position.x, self.hero.position.y) {
            Some(r) if self.level.regions[r].glyph == crate::region::GLYPH_POISONCLOUD => {
                ", in a cloud of poison gas"
            }
            Some(_) => ", in a cloud of vapor",
            None => "",
        };
        let trap = if self.hero.trap_turns != 0 {
            format!(", {}", self.trap_predicament())
        } else {
            String::new()
        };
        format!(
            "{invis}{race}{name} called {}{hidden}{cloud}{trap}",
            self.player_name
        )
    }

    /// The object that `glyph` shows at (`x`, `y`), perhaps with an `article`.
    /// C: pager.c:mhidden_description()
    /// C: pager.c:look_at_object()
    pub(crate) fn shown_object_name(
        &mut self,
        x: i16,
        y: i16,
        glyph: i32,
        article: bool,
    ) -> String {
        if !glyph_is_object(glyph) {
            return "something".to_owned();
        }
        let (object, fake) = self.object_from_map(x, y, glyph);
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

    /// The object that `glyph` shows at (`x`, `y`), and whether it was made up
    /// for the purpose (as there is none, or a mimic) and must be deleted.
    /// C: pager.c:object_from_map()
    pub(crate) fn object_from_map(&mut self, x: i16, y: i16, glyph: i32) -> (ObjectId, bool) {
        let glyphotyp = glyph_object(glyph);
        let at = |g: &Self, head: Option<crate::game::ObjectId>| {
            g.objects
                .next_here_chain(head)
                .into_iter()
                .find(|&o| g.objects.get(o).kind == glyphotyp)
        };
        let mut object = at(
            self,
            self.level.objects_at[x as usize * crate::level::ROWNO + y as usize],
        );
        if object.is_none() {
            object = self
                .objects
                .object_chain(self.level.buried_objects)
                .into_iter()
                .find(|&o| {
                    let ob = self.objects.get(o);
                    ob.x == x && ob.y == y && ob.kind == glyphotyp
                });
        }
        let mimic = self.monster_at_position(x, y).filter(|&m| {
            let m = self.monsters.get(m);
            m.appearance_kind() == APPEARANCE_OBJECT && m.appearance == glyphotyp as u32
        });
        let (object, fake) = match object.filter(|_| mimic.is_none()) {
            Some(object) => (object, false),
            None => (self.make_shown_object(x, y, glyph, mimic), true),
        };
        // An object next to the hero is seen up close.
        if crate::util::distance_squared(x, y, self.hero.position.x, self.hero.position.y) <= 2
            && !self.blind()
            && !self.hallucination()
            && self.objects.get(object).location == crate::object::OBJ_FLOOR
            && self.instance_flags.terrain_mode == 0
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
        use crate::tables::ids::{COIN_CLASS, LEASH, SLIME_MOLD};
        let kind = glyph_object(glyph);
        let t = self.object_types.types[kind as usize];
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
            self.objects.get_mut(object).special = self.action_context.current_fruit as i8;
        }
        let shown = mimic
            .and_then(|m| self.monsters.get(m).extensions.as_ref())
            .map(|x| x.corpse_species)
            .filter(|&s| s != i32::from(crate::tables::ids::NON_PM));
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
        (o.x, o.y) = (x, y);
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
    fn look_at_object(&mut self, x: i16, y: i16, glyph: i32) -> String {
        let (object, fake) = self.object_from_map(x, y, glyph);
        let mut buf = if self.objects.get(object).kind != STRANGE_OBJECT {
            let func: fn(&mut Game, crate::game::ObjectId) -> String =
                if self.objects.get(object).description_known {
                    Game::full_object_name_with_price
                } else {
                    Game::full_object_name_vague_quantity
                };
            self.distant_name(object, func)
        } else {
            "strange object".to_owned()
        };
        let terrain = self.level.cell(Coord { x, y }).expect("on the map").terrain;
        let buried = self.objects.get(object).location == crate::object::OBJ_BURIED;
        if fake {
            self.delete_shown_object(object);
        }
        if buried {
            buf.push_str(" (buried)");
        } else if terrain == Terrain::Tree {
            panic!("objects in trees are Phase 9.4");
        } else if matches!(terrain, Terrain::Stone | Terrain::SecretCorridor) {
            buf.push_str(" embedded in stone");
        } else if terrain.is_wall() || terrain == Terrain::SecretDoor {
            buf.push_str(" embedded in a wall");
        } else if self.closed_door(x, y) {
            buf.push_str(" embedded in a door");
        } else if self.is_pool(x, y) {
            buf.push_str(" in water");
        } else if self.is_lava(x, y) {
            buf.push_str(" in molten lava");
        }
        buf
    }

    /// Describes the glyph at (`x`, `y`) into a name, and a note on how a
    /// monster is seen (`monbuf`); returns the monster type for the data
    /// file. Other monsters, objects and traps (which need monster and
    /// trap names) are the rest of farlook, Phase 9.4.
    /// C: pager.c:lookat()
    #[allow(non_upper_case_globals)] // C's S_* names in the patterns
    fn look_at(&mut self, x: i16, y: i16) -> (String, String, Option<i16>) {
        assert!(
            self.instance_flags.terrain_mode == 0,
            "farlook in #terrain is not ported yet"
        );
        let glyph = self.glyph_at(x, y);
        let mut pm = None;
        let buf = if self.hero_at(x, y) && self.can_spot_self() {
            if self.role.species == PM_WIZARD && self.race.species == PM_GNOME {
                pm = Some(PM_WIZARD);
            }
            // C then notes how an invisible or hidden hero sees themself.
            self.look_at_self()
        } else if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            pm = Some(self.monsters.get(engulfer).species);
            format!("interior of {}", self.monster_name(engulfer))
        } else if (GLYPH_MON_OFF..GLYPH_INVIS_OFF).contains(&glyph)
            || (GLYPH_DETECT_OFF..GLYPH_BODY_OFF).contains(&glyph)
            || (GLYPH_RIDDEN_OFF..GLYPH_OBJ_OFF).contains(&glyph)
        {
            panic!("looking at monsters is Phase 9.4");
        } else if (GLYPH_BODY_OFF..GLYPH_RIDDEN_OFF).contains(&glyph)
            || (GLYPH_OBJ_OFF..GLYPH_CMAP_OFF).contains(&glyph)
            || (GLYPH_STATUE_OFF..GLYPH_UNEXPLORED_OFF).contains(&glyph)
        {
            self.look_at_object(x, y, glyph)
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
            assert!(!self.underwater(), "farlook under water is not ported yet");
            "unexplored area".to_owned()
        } else if crate::display::glyph_is_map_symbol(glyph) {
            let symidx = crate::display::glyph_map_symbol(glyph);
            let pos = Coord { x, y };
            let cell = *self.level.cell(pos).expect("on the map");
            if (S_arrow_trap..S_arrow_trap + TRAPNUM as u32 - 1).contains(&symidx) {
                panic!("describing traps is Phase 9.4");
            }
            match symidx {
                S_altar => panic!("describing altars is Phase 9.4"),
                S_ndoor => {
                    const D_BROKEN: u8 = 0x01;
                    const D_TRAPPED: u8 = 0x10;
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
                S_stone if self.level.seen_angles_at(pos) == 0 => "unexplored".to_owned(),
                S_stone if matches!(cell.terrain, Terrain::Stone | Terrain::SecretCorridor) => {
                    "stone".to_owned()
                }
                _ => DEFSYMS[symidx as usize]
                    .explanation
                    .unwrap_or("")
                    .to_owned(),
            }
        } else {
            "unexplored area".to_owned()
        };
        (
            buf,
            String::new(),
            if self.hallucination() { None } else { pm },
        )
    }

    /// Describes the symbol at `cc` (with `looked`) or symbol `symbol`.
    /// Returns how many things it could be and the description, which
    /// starts with the symbol; `firstmatch` is the first thing it could
    /// be, to look up in the data file.
    /// C: pager.c:do_screen_description()
    pub(crate) fn do_screen_description(
        &mut self,
        cc: Coord,
        looked: bool,
        symbol: u8,
    ) -> (i32, String, String) {
        assert!(looked, "looking up a typed symbol is Phase 9.4");
        let glyph = self.glyph_buffer.rows[cc.y as usize][cc.x as usize].glyph;
        let symbol = if looked {
            self.glyph_info(cc.x, cc.y, glyph, 0).tty_char
        } else {
            symbol
        };
        let prefix = format!("{}        ", self.encode_glyph(glyph));
        let mut out_str = String::new();
        let mut firstmatch = String::new();
        let mut found = 0;
        let mut need_to_look = false;
        let hero = self.hero.position;
        assert!(
            !self.underwater() && self.instance_flags.terrain_mode == 0,
            "farlook underwater or in #terrain is not ported yet"
        );
        // An engulfed hero sees only next to themself.
        if self.hero.swallowed && chebyshev_distance(cc.x, cc.y, hero.x, hero.y) > 1 {
            let unreconnoitered = "unreconnoitered";
            return (
                1,
                format!("{prefix}{unreconnoitered}"),
                unreconnoitered.to_owned(),
            );
        }
        let shown = &self.symbols.shown_symbols[S_sw_tl as usize..=S_sw_br as usize];
        if shown.contains(&symbol) {
            firstmatch = "the interior of a monster".to_owned();
            out_str = format!("{prefix}{firstmatch}");
            need_to_look = true; // For the specific monster type.
            found = 1;
        }

        // Monsters. With the default symbols, the symbols shown are the
        // default ones.
        for (i, m) in DEF_MONSYMS
            .iter()
            .enumerate()
            .take(MAXMCLASSES as usize)
            .skip(1)
        {
            if i == S_invisible as usize {
                continue;
            }
            if symbol == m.symbol as u8
                && let Some(explain) = m.explanation.filter(|e| !e.is_empty())
            {
                need_to_look = true;
                if found == 0 {
                    out_str = format!("{prefix}{}", an(explain));
                    firstmatch = explain.to_owned();
                    found += 1;
                } else {
                    found += i32::from(append_text(&mut out_str, &an(explain)));
                }
            }
        }
        // '@' for a hero who is not normally shown as one.
        if symbol == DEF_MONSYMS[S_HUMAN as usize].symbol as u8
            && cc == self.hero.position
            && !(self.race.species == PM_HUMAN || self.race.species == PM_ELF)
            && !self.hero_polymorphed()
        {
            found += i32::from(append_text(&mut out_str, "you"));
        }

        // Objects.
        let bouldersym =
            self.symbols.shown_symbols[crate::symbols::SYM_BOULDER + crate::symbols::SYM_OFF_X];
        let mut skipped_venom = 0;
        for i in 1..MAXOCLASSES as usize {
            let oc_sym = self.symbols.shown_symbols[crate::symbols::SYM_OFF_O + i];
            let hit = if i != ROCK_CLASS as usize {
                symbol == oc_sym
            } else {
                glyph_is_statue(glyph) || symbol == bouldersym
            };
            if !hit {
                continue;
            }
            let mut oc_ptr = DEF_OC_SYMS[i].explanation.unwrap_or("");
            if i == ROCK_CLASS as usize && oc_ptr == "boulder or statue" {
                if symbol == bouldersym {
                    oc_ptr = "boulder";
                } else if glyph_is_statue(glyph) {
                    oc_ptr = "statue";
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
                out_str = format!("{prefix}{}", an(oc_ptr));
                firstmatch = oc_ptr.to_owned();
                found += 1;
            } else {
                found += i32::from(append_text(&mut out_str, &an(oc_ptr)));
            }
        }
        // C `DEF_INVISIBLE`: a remembered, unseen monster.
        if symbol == b'I' {
            let unseen = if self.blind() {
                "unseen creature"
            } else {
                "remembered, unseen, creature"
            };
            if found == 0 {
                out_str = format!("{prefix}{}", an(unseen));
                firstmatch = unseen.to_owned();
                found += 1;
            } else {
                found += i32::from(append_text(&mut out_str, &an(unseen)));
            }
        }
        let showsym = |g: &Game, i: usize| g.symbols.shown_symbols[i];
        use crate::symbols::{SYM_NOTHING, SYM_OFF_X, SYM_UNEXPLORED};
        if glyph == GLYPH_NOTHING_OFF
            || (looked && symbol == showsym(self, SYM_NOTHING + SYM_OFF_X))
        {
            let x_str = "the dark part of a room";
            if found == 0 {
                out_str = format!("{prefix}{x_str}");
                firstmatch = x_str.to_owned();
                found += 1;
            } else {
                found += i32::from(append_text(&mut out_str, x_str));
            }
        }
        if glyph == crate::display::GLYPH_UNEXPLORED
            || (looked && symbol == showsym(self, SYM_UNEXPLORED + SYM_OFF_X))
        {
            let x_str = "unexplored";
            if found == 0 {
                out_str = format!("{prefix}{x_str}");
                firstmatch = x_str.to_owned();
                found += 1;
            } else {
                found += i32::from(append_text(&mut out_str, x_str));
            }
        }
        // Map symbols, with water first among water and lava.
        let mut hit_trap = false;
        for i in 0..MAXPCHARS {
            let alt_i = if i == S_lava {
                S_water
            } else if i == S_lavawall {
                S_lava
            } else if i == S_water {
                S_lavawall
            } else {
                i
            };
            let Some(x_str) = DEFSYMS[alt_i as usize]
                .explanation
                .filter(|e| !e.is_empty())
            else {
                continue;
            };
            if symbol != showsym(self, alt_i as usize) {
                continue;
            }
            if alt_i == S_darkroom && glyph == GLYPH_NOTHING_OFF {
                continue;
            }
            let article = if x_str.contains(" of a room") {
                2
            } else {
                i32::from(!(alt_i == S_stone || x_str == "air" || x_str == "land"))
            };
            let mut cmap_args = vec![(alt_i, false, x_str, article)];
            if alt_i == S_pool {
                // "moat" shares the pool's symbol; it is added without
                // counting toward "can be many things".
                cmap_args.push((S_pool, true, "moat", 1));
            }
            for (idx, moat, x_str, article) in cmap_args {
                let added = self.add_map_symbol_description(
                    found,
                    idx,
                    moat,
                    glyph,
                    article,
                    cc,
                    x_str,
                    &prefix,
                    &mut hit_trap,
                    &mut firstmatch,
                    &mut out_str,
                );
                if !moat {
                    found = added;
                }
            }
            if alt_i == S_pool {
                need_to_look = true;
            }
            let is_trap = (S_arrow_trap..S_arrow_trap + TRAPNUM as u32 - 1).contains(&alt_i);
            if alt_i == S_altar
                || is_trap
                || alt_i == S_engroom
                || alt_i == S_engrcorr
                || alt_i == S_grave
            {
                need_to_look = true;
            }
        }
        // Warnings.
        for (i, w) in DEF_WARNSYMS.iter().enumerate().skip(1) {
            if symbol == showsym(self, crate::symbols::SYM_OFF_W + i) {
                let x_str = w.explanation.unwrap_or("");
                if found == 0 {
                    out_str = format!("{prefix}{x_str}");
                    firstmatch = x_str.to_owned();
                    found += 1;
                } else {
                    found += i32::from(append_text(&mut out_str, x_str));
                }
                if looked && self.object_kind_at(BOULDER, cc.x, cc.y) {
                    out_str.push_str(" co-located with a boulder");
                }
                break;
            }
        }
        if skipped_venom != 0 && found < 2 {
            let x_str = DEF_OC_SYMS[VENOM_CLASS as usize].explanation.unwrap_or("");
            if found == 0 {
                out_str = format!("{prefix}{}", an(x_str));
                firstmatch = x_str.to_owned();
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
        if looked && (found > 1 || need_to_look) {
            let (look_buf, monbuf, _pm) = self.look_at(cc.x, cc.y);
            if !look_buf.is_empty() {
                firstmatch = look_buf;
            }
            if look_text_is_ice(&firstmatch) {
                firstmatch = self.ice_description(cc.x, cc.y);
            }
            assert!(
                !(firstmatch == "staircase down"
                    && self.topology.is_named(self.hero.level, "x-strt")),
                "the quest's blocked stairs are Phase 9.4"
            );
            if !firstmatch.is_empty() {
                let mut temp_buf = format!(" ({firstmatch}");
                self.add_quoted_engraving(cc.x, cc.y, &mut temp_buf);
                temp_buf.push(')');
                let room = crate::message::BUFSZ - 1 - out_str.len().min(crate::message::BUFSZ - 1);
                out_str.push_str(&temp_buf[..temp_buf.len().min(room)]);
                found = 1;
            }
            assert!(monbuf.is_empty(), "how monsters are seen is Phase 9.4");
        }
        (found, out_str, firstmatch)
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
        idx: u32,
        moat: bool,
        glyph: i32,
        mut article: i32,
        _cc: Coord,
        x_str: &str,
        prefix: &str,
        hit_trap: &mut bool,
        firstmatch: &mut String,
        out_str: &mut String,
    ) -> i32 {
        let mut x_str = x_str.to_owned();
        if glyph == NO_GLYPH {
            if x_str == "water" {
                if idx == S_pool && !moat {
                    x_str = "pool of water".to_owned();
                } else if idx == S_water {
                    x_str = if self.topology.is_named(self.hero.level, "water") {
                        "limitless water"
                    } else {
                        "wall of water"
                    }
                    .to_owned();
                }
            }
        } else if idx == S_pool
            || idx == S_water
            || idx == S_lava
            || idx == S_lavawall
            || idx == S_ice
        {
            // Named as the terrain being matched, never hallucinated.
            let terrain = if idx == S_pool {
                if moat { Terrain::Moat } else { Terrain::Pool }
            } else if idx == S_water {
                Terrain::Water
            } else if idx == S_lava {
                Terrain::LavaPool
            } else if idx == S_lavawall {
                Terrain::LavaWall
            } else {
                Terrain::Ice
            };
            let resistance = self.hero.properties[HALLUC_RES].extrinsic;
            self.hero.properties[HALLUC_RES].extrinsic = 1;
            let mut mbuf = self.water_body_name_as(terrain);
            self.hero.properties[HALLUC_RES].extrinsic = resistance;
            if mbuf == "pool of water" {
                mbuf.truncate(4);
            } else if mbuf == "molten lava" {
                mbuf = "lava".to_owned();
            }
            let p = mbuf.find(' ').map(|i| &mbuf[i..]);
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
                .any(|w| mbuf.starts_with(w))
                    || p.is_some_and(|p| {
                        crate::util::compare_ignore_case(p.as_bytes(), b" ice") == 0
                    })),
            );
            x_str = mbuf;
        }
        let is_trap = (S_arrow_trap..S_arrow_trap + TRAPNUM as u32 - 1).contains(&idx);
        let with_article = |g: &mut Game, s: &str| match article {
            2 => g.the(s),
            1 => an(s),
            _ => s.to_owned(),
        };
        let mut found = found;
        if found == 0 {
            if is_trap && idx != S_vibrating_square {
                *out_str = format!("{prefix}a trap");
                *hit_trap = true;
            } else {
                *out_str = format!("{prefix}{}", with_article(self, &x_str));
            }
            *firstmatch = x_str;
            found = 1;
        } else if !(*hit_trap && is_trap)
            && !(found >= 3 && (S_vodbridge..=S_hcdbridge).contains(&idx))
            && (idx != S_vibrating_square
                || self.topology.in_hell(self.hero.level)
                || glyph == self.map_symbol_glyph(S_vibrating_square))
        {
            let s = with_article(self, &x_str);
            found += i32::from(append_text(out_str, &s));
            if is_trap && idx != S_vibrating_square {
                *hit_trap = true;
            }
        }
        found
    }

    /// The name of the water, lava or ice at (`x`, `y`).
    /// C: pager.c:waterbody_name()
    pub fn water_body_name(&mut self, x: i16, y: i16) -> String {
        if !crate::teleport::is_on_map(x, y) {
            return "drink".to_owned();
        }
        self.water_body_name_as(self.surface_at(x, y))
    }

    /// [`Game::water_body_name`] for terrain `ltyp`.
    fn water_body_name_as(&mut self, ltyp: Terrain) -> String {
        let hallu = self.hallucination() && !self.program_state.gameover;
        let uz = self.hero.level;
        let (what, liquid) = match ltyp {
            Terrain::LavaPool => ("molten", "lava"),
            Terrain::Ice if !hallu => return "ice".to_owned(),
            Terrain::Ice => ("frozen", "water"),
            Terrain::Pool => ("pool of", "water"),
            Terrain::Moat if hallu => ("deep", "water"),
            Terrain::Moat => {
                return if self.topology.is_named(uz, "medusa") {
                    "shallow sea"
                } else if self.topology.is_named(uz, "juiblex") {
                    "swamp"
                } else if self.role.species == PM_SAMURAI && self.topology.is_named(uz, "x-strt") {
                    "pond"
                } else {
                    "moat"
                }
                .to_owned();
            }
            Terrain::Water if self.topology.is_named(uz, "water") => {
                return "limitless water".to_owned();
            }
            Terrain::Water => ("wall of", "water"),
            Terrain::LavaWall => ("wall of", "lava"),
            _ => return "water".to_owned(),
        };
        let liquid = self.hallucination_liquid(liquid);
        format!("{what} {liquid}")
    }

    /// Ice described by how soon it melts, when the hero is near enough
    /// to tell; else as [`Game::water_body_name`] names it.
    /// C: pager.c:ice_descr()
    pub fn ice_description(&mut self, x: i16, y: i16) -> String {
        let r = if self.hero.xray_range > 2 {
            self.hero.xray_range
        } else {
            2
        };
        let neardist = (r * r) * 2 - r;
        self.instance_flags.ice_rating = -1;
        if self.surface_at(x, y) != Terrain::Ice {
            return format!(
                "[ice:{}?]",
                self.level.cell(Coord { x, y }).expect("on the map").terrain as i32
            );
        }
        if self.distance_to_hero(x, y) > neardist
            || (!self.vision.can_see_location(x, y) && (!self.hero_at(x, y) || self.levitation()))
        {
            return self.water_body_name(x, y);
        }
        // How soon it melts, if it does.
        let left = self.spot_time_left(x, y, crate::timer::MELT_ICE_AWAY);
        let (rating, how) = match left {
            0 => (0, "solid"),
            1001.. => (1, "sturdy"),
            101.. => (2, "steady"),
            51.. => (3, "unsteady"),
            15.. => (4, "thin"),
            _ => (5, "slushy"),
        };
        self.instance_flags.ice_rating = rating;
        let what = self.water_body_name(x, y);
        format!("{how} {what}")
    }

    /// Adds an engraving's text to `buf` when farlook describes the
    /// engraving itself (`buf` is " (engraving" or " (grave").
    /// C: pager.c:add_quoted_engraving()
    fn add_quoted_engraving(&self, x: i16, y: i16, buf: &mut String) -> bool {
        let Some(ep) = self.engraving_at(x, y) else {
            return false;
        };
        let floorengr = buf == " (engraving";
        let headstone = buf == " (grave";
        if !floorengr && !headstone {
            return false;
        }
        let e = &self.level.engravings[ep];
        let temp = if e.read {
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
        buf.push_str(&temp);
        true
    }

    /// Farlook: picks spots on the map and describes them. `mode` 1 is
    /// `;` (quick, one spot); the `/` menu (mode 0) and mouse clicks (2)
    /// are Phase 9.4.
    /// C: pager.c:do_look()
    fn do_look(&mut self, mode: i32) -> i32 {
        let quick = mode == 1;
        assert!(quick, "the / command is Phase 9.4");
        // C first takes a key from the command queue (Phase 9.4).
        let from_screen = true;
        let mut cc = self.hero.position;

        let save_verbose = self.flags.verbose;
        self.flags.verbose = self.flags.verbose && !quick;
        loop {
            let mut ans = 0;
            if from_screen {
                if self.flags.verbose {
                    self.print_message(&format!("Please move the cursor to {WHAT_IS_A_LOCATION}."));
                } else {
                    self.print_message(&format!("Pick {WHAT_IS_A_LOCATION}."));
                }
                ans = self.get_position(&mut cc, quick, Some(WHAT_IS_A_LOCATION));
                if ans < 0 || cc.x < 0 {
                    break;
                }
                self.flags.verbose = false;
            }
            let (found, out_str, _firstmatch) = self.do_screen_description(cc, from_screen, 0);
            if found != 0 {
                let win = self.windows.message;
                self.put_mixed(win, TextAttribute::NONE, &out_str);
                // The message log gets this here, as it did not go through
                // print_message().
                let mut dmpbuf = self.decode_mixed(&out_str).into_bytes();
                if dmpbuf.first().is_some_and(|&c| !(b' '..127).contains(&c)) {
                    dmpbuf[0] = b' ';
                }
                self.dumplog_message(&String::from_utf8_lossy(&dmpbuf));
                assert!(
                    !(found == 1
                        && ans != LOOK_QUICK
                        && ans != LOOK_ONCE
                        && (ans == LOOK_VERBOSE || (self.flags.help && !quick))),
                    "the data file lookup is Phase 9.4"
                );
            } else {
                self.print_message("I've never heard of such things.");
            }
            if !(from_screen && !quick && ans != LOOK_ONCE) {
                break;
            }
        }
        self.flags.verbose = save_verbose;
        ECMD_OK
    }

    /// The `;` command.
    /// C: pager.c:doquickwhatis()
    pub fn quick_what_is_command(&mut self) -> i32 {
        self.do_look(1)
    }
}

impl Game {
    /// Whether the game's database has an entry for `inp`. Showing it
    /// (the `/` command) is Phase 9.4.
    /// C: pager.c:checkfile()
    pub fn check_file_has(&mut self, inp: &str) -> bool {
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
        let mut s = inp.to_ascii_lowercase();
        strip(&mut s, &["interior of "]);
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
        if let [b'+' | b'-', b'0'..=b'9', ..] = s.as_bytes() {
            s = skip_digits(&s[1..]);
            strip(&mut s, &[" "]);
        }
        if let Some(rest) = s.strip_prefix("moist towel") {
            s = format!("wet towel{rest}");
        }
        if s.is_empty() {
            return false;
        }
        // A given name is another thing to look up.
        let mut alt = None;
        let end = match (s.find(" named "), s.find(" called ")) {
            (Some(n), called) => {
                alt = Some(s[n + 7..].to_owned());
                Some(called.filter(|&c| c < n).unwrap_or(n))
            }
            (None, Some(c)) => {
                alt = Some(s[c + 8..].to_owned());
                Some(c)
            }
            (None, None) => s.find(", "),
        };
        if let Some(end) = end.filter(|&e| e > 0) {
            s.truncate(end);
        }
        if let Some(a) = &mut alt {
            strip(a, &["a ", "an ", "the "]);
        }
        for s in [Some(&mut s), alt.as_mut()].into_iter().flatten() {
            if let Some(i) = s.find(" (").filter(|&i| i > 0) {
                s.truncate(i);
            }
        }
        let alt = alt.unwrap_or_else(|| {
            if self.fruit_from_name(s.as_bytes(), true).is_ok() {
                return "slime mold".to_owned();
            }
            let single = crate::object_names::make_singular(s.as_bytes());
            String::from_utf8_lossy(&single).into_owned()
        });
        self.database_has(&alt) || (alt != s && self.database_has(&s))
    }

    /// Whether a key in the database matches `name`.
    fn database_has(&mut self, name: &str) -> bool {
        let file = self.data_file("data.base");
        let matches = |key: &[u8]| crate::string_util::pattern_match(key, name.as_bytes());
        let mut skipping = false;
        for line in file.split(|&c| c == b'\n') {
            match line.first() {
                Some(b'#') => {}
                // An entry's text ends its keys.
                None | Some(b'\t' | b' ') => skipping = false,
                Some(_) if skipping => {}
                Some(b'~') => skipping = matches(&line[1..]),
                Some(_) if matches(line) => return true,
                Some(_) => {}
            }
        }
        false
    }
}
