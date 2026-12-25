// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from do_name.c, apply.c and do.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Naming things (`do_name.c`): the `C` command (`#call`), which names a
//! monster, an object, or a type of object.
//!
//! C: do_name.c

use crate::action::engrave::wipeout_text;
use crate::command::{CommandResult, QueuedCommand};
use crate::game::{Catalog, Game, ObjectId};
use crate::interface::window::{TextAttribute, WindowKind};
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, NO_COLOR, PICK_ONE,
};
use crate::object::artifact::PL_PSIZ;
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::grammar::{an, capitalized};
use nethack_data::support::coord::Coord;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// Whether `object` can be named.
/// C: do_name.c:name_ok()
pub(crate) fn name_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return ObjectSuitability::Exclude;
    };
    let o = game.objects.get(object);
    if o.class == COIN_CLASS {
        ObjectSuitability::Exclude
    } else if !o.description_known
        || (o.artifact != 0
            && !game
                .catalog
                .undiscovered_artifact(ArtifactNumber(o.artifact.into())))
        || o.kind == SPE_NOVEL
    {
        ObjectSuitability::Downplay
    } else {
        ObjectSuitability::Suggest
    }
}

/// Whether `object`'s type can be named.
/// C: do_name.c:call_ok()
pub(crate) fn call_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return ObjectSuitability::Exclude;
    };
    let o = game.objects.get(object);
    let named = game.catalog.object_types.called_names[o.kind.index()].is_some();
    if !game.catalog.object_type_is_callable(o.kind) {
        ObjectSuitability::Exclude
    } else if !o.description_known
        || (game.catalog.object_types.types[o.kind.index()].name_known && !named)
    {
        ObjectSuitability::Downplay
    } else {
        ObjectSuitability::Suggest
    }
}

impl Game {
    /// A name from the player for `prompt`, without extra spaces, or
    /// `None`.
    /// C: do_name.c:name_from_player()
    fn name_from_player(&mut self, prompt: &str) -> Option<String> {
        let buf = self.ask_line(prompt);
        if buf.is_empty() || buf.starts_with('\x1b') {
            return None;
        }
        let mut name = nethack_data::support::util::collapse_spaces(buf.as_bytes());
        name.truncate(PL_PSIZ - 1);
        Some(String::from_utf8_lossy(&name).into_owned())
    }

    /// Names a monster picked on the map.
    /// C: do_name.c:do_mgivenname()
    fn call_monster(&mut self) {
        if self.hero.hallucination() {
            self.you("would never recognize it anyway.");
            return;
        }
        let mut spot = self.hero.position;
        if self.get_position(&mut spot, false, Some("the monster you want to name")) < 0
            || !crate::dungeon::level::is_on_map(spot.x, spot.y)
        {
            return;
        }
        let here = self.hero.is_at(spot.x, spot.y);
        let steed = self
            .hero
            .steed
            .filter(|&m| here && self.can_spot_monster(m));
        if here && steed.is_none() {
            let line = format!(
                "This {} creature is called {} and cannot be renamed.",
                self.beautiful(),
                self.hero_extras.player_name
            );
            self.print_message(&line);
            return;
        }
        let Some(monster) = steed.or_else(|| self.nameable_monster_at(spot)) else {
            self.print_message("I see no monster there.");
            return;
        };
        let name = self.distant_monster_name(monster, crate::monster::names::Article::The);
        let Some(given) = self.name_from_player(&format!("What do you want to call {name}?"))
        else {
            return;
        };
        // Unique monsters have their own specific names or titles.
        // Shopkeepers, temple priests and other minions use alternate name
        // formatting routines which ignore any user-supplied name.
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        let is_remnant = m.extensions.as_ref().is_some_and(|x| x.remnant.is_some());
        let title = crate::object::names::grammar::capitalized(name.clone());
        if t.generation_flags.intersects(G_UNIQ) && !m.is_priest {
            if !self.is_already_named(monster, &name, &given) {
                self.print_message(&format!("{title} doesn't like being called names!"));
            }
        } else if m.is_shopkeeper && !self.hero.deaf() && !m.is_helpless() && t.sound > MS_ANIMAL {
            if !self.is_already_named(monster, &name, &given) {
                let own = self.shopkeeper_name(monster);
                self.verbalize(&format!("I'm {own}, not {given}."));
            }
        } else if m.is_priest
            || m.is_minion
            || m.is_shopkeeper
            || m.species == PM_GHOST
            || is_remnant
        {
            if !self.is_already_named(monster, &name, &given) {
                self.print_message(&format!("{title} will not accept the name {given}."));
            }
        } else {
            self.monsters.name_monster(monster, &given);
        }
    }

    /// The monster that the player can name at `at`: one the hero knows
    /// is there, or the engulfer.
    /// C: do_name.c:do_mgivenname()
    fn nameable_monster_at(&mut self, at: Coord) -> Option<crate::game::MonsterId> {
        let Coord { x, y } = at;
        let Some(monster) = self.level.monster_at_position(x, y) else {
            return self.hero.stuck_to.filter(|_| {
                self.hero.swallowed && crate::display::glyph_is_swallow(self.glyph_at(x, y))
            });
        };
        let m = self.monsters.get(monster);
        let hidden = m.undetected
            || matches!(
                m.appearance_kind(),
                crate::monster::creation::APPEARANCE_FURNITURE
                    | crate::monster::creation::APPEARANCE_OBJECT
            )
            || (m.invisible && !self.hero.see_invisible());
        let seen = self.display.vision.can_see_location(x, y) || self.see_with_infrared(monster);
        (self.senses_monster(monster) || (seen && !hidden)).then_some(monster)
    }

    /// Whether what the player calls `monster`, whose name is `name`, is that
    /// anyway, or nothing; says so.
    /// C: do_name.c:alreadynamed()
    fn is_already_named(
        &mut self,
        monster: crate::game::MonsterId,
        name: &str,
        given: &str,
    ) -> bool {
        let title = crate::object::names::grammar::capitalized(name.to_owned());
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if given.is_empty() {
            // Attempt to erase existing name.
            let what = if self.monsters.monster_given_name(monster).is_some()
                || t.type_is_proper_name()
                || self.monsters.get(monster).is_shopkeeper
            {
                "name"
            } else {
                "title"
            };
            let his = if t.is_rider() {
                "its"
            } else {
                self.monster_his(monster)
            };
            self.print_message(&format!("{title} would rather keep {his} existing {what}."));
            return true;
        }
        let same = |name: &str| {
            nethack_data::support::util::fuzzy_match(
                given.as_bytes(),
                name.as_bytes(),
                b" -_",
                true,
            )
        };
        let lower = name.to_ascii_lowercase();
        let after = |word: &str| lower.find(word).map(|at| &name[at + word.len()..]);
        if same(name)
            // "The Oracle" as "Oracle".
            || (lower.starts_with("the ") && same(&name[4..]))
            // "Invisible Orcus" as "Orcus".
            || after("invisible ").is_some_and(same)
            // "The priest of Crom" as "Crom".
            || after(" of ").is_some_and(same)
        {
            if t.is_rider() {
                // Avoid gendered pronoun for riders.
                self.print_message(&format!("{title} is already called that."));
            } else {
                let he =
                    crate::object::names::grammar::capitalized(self.monster_he(monster).to_owned());
                self.print_message(&format!("{he} is already called {name}."));
            }
            return true;
        }
        if t.index == i32::from(PM_JUIBLEX.0)
            && lower.contains("juiblex")
            && given.eq_ignore_ascii_case("Jubilex")
        {
            self.print_message(&format!("{title} doesn't like being called {given}."));
            return true;
        }
        false
    }

    /// How the hero looks.
    /// C: apply.c:beautiful()
    pub(crate) fn beautiful(&self) -> &'static str {
        let female = self.hero_form_gender() == 1;
        match self.current_attribute(A_CHA) {
            25.. => "sublime",
            19.. => "splendorous",
            16.. if female => "beautiful",
            16.. => "handsome",
            14.. if female => "winsome",
            14.. => "amiable",
            11.. => "cute",
            9.. => "plain",
            6.. => "homely",
            4.. => "ugly",
            _ => "hideous",
        }
    }

    /// Names carried `object`.
    /// C: do_name.c:do_oname()
    fn call_object(&mut self, object: ObjectId) {
        if self.objects.get(object).kind == SPE_NOVEL {
            let name = self.your_simple_name_capitalized(object);
            self.print_message(&format!("{name} already has a published name."));
            return;
        }
        let artifact = ArtifactNumber(self.objects.get(object).artifact.into());
        // A known artifact is called by its name alone.
        let which = if artifact.0 != 0 && !self.catalog.undiscovered_artifact(artifact) {
            ""
        } else if self.objects.is_plural(&self.catalog, object) {
            "these "
        } else {
            "this "
        };
        let start = format!("What do you want to name {which}");
        let name = self
            .fit_name(
                object,
                start.len() + 1,
                Game::object_name,
                Game::simple_object_names,
            )
            .unwrap_or_else(|| "item".to_owned());
        let Some(mut buf) = self.name_from_player(&format!("{start}{name}?")) else {
            return;
        };
        let o = self.objects.get(object);
        if o.artifact != 0 {
            let name = o.given_name().unwrap_or("The artifact").to_owned();
            self.print_message(&format!("{name} resists the attempt."));
            if self.catalog.undiscovered_artifact(artifact) {
                self.fully_identify_object(object);
                self.update_inventory();
            }
            return;
        }
        let object_type = o.kind;
        if let Some((artifact_name, named_type)) = crate::object::artifact::find_artifact_by_name(
            &self.catalog.artifacts.list,
            buf.as_bytes(),
            true,
        ) {
            if self
                .objects
                .restrict_name(&self.catalog, object, artifact_name.as_bytes())
                || self.catalog.exist_artifact(object_type, artifact_name)
            {
                // The hero's hand slips on an artifact's name.
                let skip = if nethack_data::support::util::compare_ignore_case_n(
                    artifact_name.as_bytes(),
                    b"the ",
                    4,
                ) == 0
                {
                    4
                } else {
                    0
                };
                let mut text = artifact_name.as_bytes().to_vec();
                while text == artifact_name.as_bytes() {
                    let mut tail = text.split_off(skip);
                    let count = self.rng.below_on_display_rng(2) + 1;
                    wipeout_text(&mut self.rng, &mut tail, count, 0);
                    text.extend(tail);
                }
                buf = String::from_utf8_lossy(&text).into_owned();
                let hand = self.hero.hands(&self.catalog, false);
                self.print_message(&format!("While engraving, your {hand} slips."));
                let win = self.interface.windows.message;
                self.window.display_window(win, false);
                self.you(&format!("engrave: \"{buf}\"."));
                self.hero.conduct.literate += 1;
            } else if object_type == named_type {
                buf = artifact_name.to_owned();
            }
        }
        self.name_object(object, &buf, ONAME_VIA_NAMING | ONAME_KNOW_ARTI);
    }

    /// The `C` command: names a monster, an object or a type of object.
    /// C: do_name.c:docallcmd()
    pub(crate) fn call_command(&mut self) -> CommandResult {
        let ch = match self.context.pop_queued_command() {
            Some(QueuedCommand::Key(key)) => key,
            Some(_) => {
                self.context.loop_state.canned_queue.clear();
                0
            }
            None => self.call_command_menu(),
        };
        match ch {
            b'm' => self.call_monster(),
            b'i' => {
                if let Some(Chosen::Object(object)) = self.get_object("name", name_ok, false, true)
                {
                    self.call_object(object);
                }
            }
            b'o' => {
                if let Some(Chosen::Object(object)) = self.get_object("call", call_ok, false, false)
                {
                    // As if examining it.
                    self.object_name(object);
                    if self.objects.get(object).description_known {
                        self.call_object_type(object);
                    } else {
                        self.you("would never recognize another one.");
                    }
                }
            }
            b'f' => self.name_floor_object(),
            b'd' => self.name_discovery(),
            b'a' => {
                self.annotate_command();
            }
            _ => {}
        }
        CommandResult::OK
    }

    /// Asks what the `C` command is to name, as a key in "miofda".
    fn call_command_menu(&mut self) -> u8 {
        let carrying = self.hero_extras.inventory.is_some();
        let items = [
            (b'm', b'C', "a monster", true),
            (b'i', b'y', "a particular object in inventory", carrying),
            (b'o', b'n', "the type of an object in inventory", carrying),
            (b'f', b',', "the type of an object upon the floor", true),
            (
                b'd',
                b'\\',
                "the type of an object on discoveries list",
                true,
            ),
            (
                b'a',
                b'l',
                "record an annotation for the current level",
                true,
            ),
        ];
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        let mut lines = Vec::new();
        for (ch, group, text, offered) in items {
            if !offered {
                continue;
            }
            let accelerator = if self.flags.lootabc { 0 } else { ch };
            self.add_menu(
                win,
                crate::display::NO_GLYPH,
                accelerator,
                group,
                TextAttribute::NONE.0,
                NO_COLOR,
                text,
                MENU_ITEMFLAGS_NONE,
                true,
            );
            lines.push(ch);
        }
        self.window.end_menu(win, Some("What do you want to name?"));
        let picks = self.select_menu(win, PICK_ONE);
        self.destroy_window(win);
        picks
            .and_then(|p| p.first().map(|p| lines[p.line]))
            .unwrap_or(b'q')
    }

    /// `object`'s type, for a prompt to name it.
    /// C: do_name.c:docall_xname()
    fn call_type_name(&mut self, object: ObjectId) -> String {
        let mut o = self.objects.get(object).clone();
        // The copy is not on any list.
        o.id = 0;
        o.extensions = None;
        o.quantity = 1;
        o.blessed = false;
        o.cursed = false;
        if o.class == WEAPON_CLASS {
            // C `opoisoned`, which shares `trapped`.
            o.trapped = false;
        } else if o.class == POTION_CLASS {
            // C `odiluted`.
            o.erosion = 0;
        } else if o.kind == TOWEL || o.kind == STATUE {
            o.special = 0;
        } else if o.kind == TIN {
            o.known = false;
        } else if o.kind == FIGURINE {
            o.corpse_species = i32::from(NON_PM.0);
        } else if o.kind == HEAVY_IRON_BALL {
            o.weight = self.catalog.object_types.types[o.kind.index()].weight;
        } else if o.class == FOOD_CLASS && o.globby {
            o.weight = 120;
        }
        let tmp = self.objects.insert(o);
        let name = self.object_name(tmp);
        self.objects.remove(tmp);
        an(&name)
    }

    /// Asks for a name for `object`'s type.
    /// C: do_name.c:docall()
    pub(crate) fn call_object_type(&mut self, object: ObjectId) {
        if !self.objects.get(object).description_known {
            return;
        }
        self.flush_screen(true);
        let object_type = self.objects.get(object).kind;
        let o = self.objects.get(object);
        let name = if o.class == POTION_CLASS && o.corpse_species != 0 {
            // C's `fromsink`: sink water.
            let look = self.catalog.object_types.description(object_type.index());
            format!("a stream of {} fluid", look.unwrap_or_default())
        } else {
            self.fit_name(
                object,
                "Call :".len(),
                Game::call_type_name,
                Game::simple_object_names,
            )
            .unwrap_or_else(|| "thing".to_owned())
        };
        let Some(buf) = self.name_from_player(&format!("Call {name}:")) else {
            return;
        };
        let had_name = self.catalog.object_types.called_names[object_type.index()]
            .take()
            .is_some();
        if buf.is_empty() {
            if had_name {
                self.undiscover_object(object_type);
            }
        } else {
            self.catalog.object_types.called_names[object_type.index()] = Some(buf);
            self.discover_object(object_type, false, true, true);
        }
        if self.objects.carried(object)
            || self
                .hero_extras
                .carrying(&self.objects, object_type)
                .is_some()
        {
            self.update_inventory();
        }
    }

    /// Asks for a name for object type `object_type`, of which the hero has none
    /// at hand.
    /// C: do_name.c:docall()
    pub(crate) fn call_object_type_by_kind(&mut self, object_type: ObjectTypeId) {
        let tmp = self.objects.insert(crate::object::Object {
            kind: object_type,
            class: self.catalog.object_types.types[object_type.index()].class,
            description_known: true,
            ..Default::default()
        });
        self.call_object_type(tmp);
        self.objects.remove(tmp);
    }

    /// Asks for a name for `object`'s type if it has none.
    /// C: do.c:trycall()
    pub(crate) fn try_call(&mut self, object: ObjectId) {
        let object_type = self.objects.get(object).kind.index();
        if !self.catalog.object_types.types[object_type].name_known
            && self.catalog.object_types.called_names[object_type].is_none()
        {
            self.call_object_type(object);
        }
    }

    /// Names the type of an object picked on the map.
    /// C: do_name.c:namefloorobj()
    fn name_floor_object(&mut self) {
        let mut spot = self.hero.position;
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        let under = if self.hero.undetected && you.hides_under() {
            "over"
        } else {
            "under"
        };
        let goal = format!("object on map (or '.' for one {under} you)");
        if self.get_position(&mut spot, false, Some(&goal)) < 0 || spot.x <= 0 {
            return;
        }
        let here = self.hero.is_at(spot.x, spot.y);
        let glyph = self.glyph_at(spot.x, spot.y);
        let mut made_up = None;
        let object = if here {
            self.level.visible_object_at(spot.x, spot.y)
        } else if crate::interface::pick_position::glyph_is_object(glyph) {
            let (object, fake) = self.object_from_map(spot, glyph);
            made_up = fake.then_some(object);
            Some(object)
        } else {
            None
        };
        let Some(object) = object else {
            let place = if here { "under you" } else { "there" };
            self.there(&format!("doesn't seem to be any object {place}."));
            return;
        };
        self.name_type_on_map(object);
        if let Some(object) = made_up {
            self.delete_shown_object(object);
        }
    }

    /// Names the type of `object`, which the map shows, if the hero can.
    /// C: do_name.c:namefloorobj()
    /// C: do_name.c:roguename()
    fn name_type_on_map(&mut self, object: ObjectId) {
        let buf = self.simple_object_names(object);
        let plural = self.objects.get(object).quantity > 1;
        if self.hero.hallucination() {
            let female = self.hero.own_form_is_female(&self.flags);
            let role = match self.hero_extras.role.name.female {
                Some(name) if female => name,
                _ => self.hero_extras.role.name.male.unwrap_or_default(),
            };
            let level = self.rng.below_on_display_rng(30) + 1;
            let rank = self.hero_extras.rank_of(level, female);
            let bogus = self.program.bogus_monster_name(&mut self.rng);
            let rogue = if self.rng.below(3) == 0 {
                "Glenn Wichman"
            } else if self.rng.below(2) != 0 {
                "Michael Toy"
            } else {
                "Kenneth Arnold"
            };
            let names = [role, rank, &bogus, &bogus, rogue, "Wibbly Wobbly"];
            let name = names[self.rng.below_on_display_rng(6) as usize];
            let buf = self.catalog.the_upper(&mut self.program, &buf);
            let s = if plural { "" } else { "s" };
            self.print_message(&format!("{buf} decide{s} to call you \"{name}.\""));
            return;
        }
        let that = if plural { "those" } else { "that" };
        if call_ok(self, Some(object)) == ObjectSuitability::Exclude {
            let that = capitalized(that.to_owned());
            self.print_message(&format!("{that} {buf} can't be assigned a type name."));
        } else if !self.objects.get(object).description_known {
            let it = if plural { "them" } else { "it" };
            self.you(&format!(
                "don't know {that} {buf} well enough to name {it}."
            ));
        } else {
            self.call_object_type(object);
        }
    }
}

impl Catalog {
    /// Whether the hero can name object type `object_type`.
    /// C: do_name.c:objtyp_is_callable()
    pub(crate) fn object_type_is_callable(&self, object_type: ObjectTypeId) -> bool {
        if self.object_types.called_names[object_type.index()].is_some() {
            return true;
        }
        // The Amulet and its copies would give themselves away.
        !matches!(object_type, AMULET_OF_YENDOR | FAKE_AMULET_OF_YENDOR)
            && matches!(
                self.object_types.types[object_type.index()].class,
                AMULET_CLASS
                    | SCROLL_CLASS
                    | POTION_CLASS
                    | WAND_CLASS
                    | RING_CLASS
                    | GEM_CLASS
                    | SPBOOK_CLASS
                    | ARMOR_CLASS
                    | TOOL_CLASS
                    | VENOM_CLASS
            )
            && self.object_types.description(object_type.index()).is_some()
    }
}
