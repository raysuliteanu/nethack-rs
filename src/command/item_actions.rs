// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from iactions.c, eat.c, worn.c, pager.c and
// cmd.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2026.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2018.
// NetHack may be freely redistributed.  See license for details.

//! What to do with an item (`iactions.c`): the menu of commands for an
//! item picked from the inventory, which queues the one chosen.
//!
//! C: iactions.c

use crate::command::naming::{call_ok, name_ok};
use crate::command::{CommandResult, QueuedCommand};
use crate::dungeon::level::Terrain;
use crate::game::Catalog;
use crate::game::{Context, Game, ObjectId};
use crate::interface::window::{TextAttribute, WindowKind};
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, NO_COLOR, PICK_ONE,
};
use crate::monster::body_parts::HAND;
use crate::object::ObjectStore;
use crate::object::creation::is_container;
use crate::object::inventory::ObjectSuitability;
use crate::object::names::grammar::an;
use crate::object::names::grammar::plural;
use nethack_data::tables::EXTCMDLIST;
use nethack_data::tables::ids::*;

/// The commands a menu line queues: each a command's name, then the keys
/// that answer its prompts.
/// C: enum item_action_actions
type Keys = (Vec<&'static str>, Vec<u8>);
/// Adds an entry to the item action menu: its commands, the keys they
/// take, its letter and its text.
type AddItemAction<'a> = dyn FnMut(&mut Game, &[&'static str], &[u8], u8, &str) + 'a;

impl Game {
    /// The menu's words for naming `object` and its type.
    /// C: iactions.c:item_naming_classification()
    fn item_naming_classification(&mut self, object: ObjectId) -> (Option<String>, Option<String>) {
        let unique = self.the_unique_object(object);
        let mut name_text = None;
        if name_ok(self, Some(object)) == ObjectSuitability::Suggest {
            let verb = if self.objects.get(object).given_name().is_none() {
                "Name"
            } else {
                "Rename or un-name"
            };
            let which = if unique {
                "the"
            } else if !self.objects.is_plural(&self.catalog, object) {
                "this specific"
            } else {
                "this stack of"
            };
            name_text = Some(format!(
                "{verb} {which} {}",
                self.simple_object_names(object)
            ));
        }
        let mut called_text = None;
        if call_ok(self, Some(object)) == ObjectSuitability::Suggest {
            let mut called_name = self.simple_object_names(object);
            if unique {
                called_name = self.catalog.the(&mut self.program, &called_name);
            } else if !self.objects.is_plural(&self.catalog, object) {
                called_name = plural(&called_name);
            }
            let verb = if self.catalog.object_types.called_names
                [self.objects.get(object).kind.index()]
            .is_none()
            {
                "Call"
            } else {
                "Re-call or un-call"
            };
            called_text = Some(format!("{verb} the type for {called_name}"));
        }
        (name_text, called_text)
    }

    /// The menu's words for reading `object`.
    /// C: iactions.c:item_reading_classification()
    fn item_reading_classification(&mut self, object: ObjectId) -> Option<String> {
        let o = self.objects.get(object);
        let (object_type, class, description_known) = (o.kind, o.class, o.description_known);
        let known = self.catalog.object_types.types[object_type.index()].name_known;
        Some(match object_type {
            FORTUNE_COOKIE => "Read the message inside this cookie".to_owned(),
            T_SHIRT => "Read the slogan on the shirt".to_owned(),
            ALCHEMY_SMOCK => "Read the slogan on the apron".to_owned(),
            HAWAIIAN_SHIRT => "Look at the pattern on the shirt".to_owned(),
            _ if class == SCROLL_CLASS => {
                let magic = if description_known
                    && object_type != SCR_MAIL
                    && (object_type != SCR_BLANK_PAPER || !known)
                {
                    " to activate its magic"
                } else {
                    ""
                };
                format!("Read this scroll{magic}")
            }
            _ if class == SPBOOK_CLASS => {
                let novel = object_type == SPE_NOVEL;
                let tome = object_type == SPE_BOOK_OF_THE_DEAD && known;
                let verb = if novel || (object_type == SPE_BLANK_PAPER && known) {
                    "Read"
                } else if tome {
                    "Examine"
                } else {
                    "Study"
                };
                let what = if novel {
                    self.simple_object_names(object)
                } else if tome {
                    "tome".to_owned()
                } else {
                    "spellbook".to_owned()
                };
                format!("{verb} this {what}")
            }
            _ => return None,
        })
    }

    /// The menu's words for applying `object`, with the command that does.
    fn item_apply_text(&mut self, object: ObjectId) -> Option<(&'static str, String)> {
        let o = self.objects.get(object);
        let (object_type, class, lit, quantity) = (o.kind, o.class, o.lit, o.quantity);
        let known = self.catalog.object_types.types[object_type.index()].name_known;
        let light = if lit { "Extinguish" } else { "Light" };
        let text = match object_type {
            _ if class == COIN_CLASS => "Flip a coin",
            CREAM_PIE => "Hit yourself with this cream pie",
            BULLWHIP => "Lash out with this whip",
            GRAPPLING_HOOK => "Grapple something with this hook",
            BAG_OF_TRICKS if known => "Reach into this bag",
            _ if is_container(object_type) => "Open this container",
            CAN_OF_GREASE => "Use the can to grease an item",
            LOCK_PICK | CREDIT_CARD | SKELETON_KEY => "Use this tool to pick a lock",
            TINNING_KIT => "Use this kit to tin a corpse",
            LEASH => {
                let id = self.objects.get(object).corpse_species as u32;
                if id == 0 {
                    return Some(("apply", "Attach this leash to a pet".to_owned()));
                }
                let pet = self
                    .monsters
                    .monster_chain(self.level.monsters)
                    .into_iter()
                    .find(|&m| !self.monsters.get(m).is_dead() && self.monsters.get(m).id == id)
                    .unwrap_or_else(|| {
                        crate::end_of_game::game_panic("Can't find leash's monster")
                    });
                let name = self.monster_name_or_someone(pet);
                return Some(("apply", format!("Detach this leash from {name}")));
            }
            SADDLE => "Place this saddle on a pet",
            MAGIC_WHISTLE | TIN_WHISTLE => "Blow this whistle",
            EUCALYPTUS_LEAF => "Use this leaf as a whistle",
            STETHOSCOPE => "Listen through the stethoscope",
            MIRROR => "Show something its reflection",
            BELL | BELL_OF_OPENING => "Ring the bell",
            CANDELABRUM_OF_INVOCATION => {
                return Some(("apply", format!("{light} the candelabrum")));
            }
            WAX_CANDLE | TALLOW_CANDLE => {
                let (these, them) = if quantity == 1 {
                    ("this", "it")
                } else {
                    ("these", "them")
                };
                let room = self
                    .hero_extras
                    .carrying(&self.objects, CANDELABRUM_OF_INVOCATION)
                    .is_some_and(|c| self.objects.get(c).special < 7);
                return Some((
                    "apply",
                    if room {
                        let light = if lit { "extinguish" } else { "light" };
                        format!("Attach {these} to your candelabrum, or {light} {them}")
                    } else {
                        format!("{light} {these} {}", self.simple_object_names(object))
                    },
                ));
            }
            OIL_LAMP | MAGIC_LAMP | BRASS_LANTERN => {
                return Some(("apply", format!("{light} this light source")));
            }
            POT_OIL if known => return Some(("apply", format!("{light} this oil"))),
            _ if class == POTION_CLASS => {
                let which = if self.objects.is_plural(&self.catalog, object) {
                    "one of these"
                } else {
                    "this"
                };
                let s = if quantity == 1 { "" } else { "s" };
                return Some(("altdip", format!("Dip something into {which} potion{s}")));
            }
            EXPENSIVE_CAMERA => "Take a photograph",
            TOWEL => "Clean yourself off with this towel",
            CRYSTAL_BALL => "Peer into this crystal ball",
            MAGIC_MARKER => "Write on something with this marker",
            FIGURINE => "Make this figurine transform",
            UNICORN_HORN => "Use this unicorn horn",
            HORN_OF_PLENTY if known => "Blow into the horn of plenty",
            kind if (WOODEN_FLUTE..=DRUM_OF_EARTHQUAKE).contains(&kind) => {
                "Play this musical instrument"
            }

            LAND_MINE | BEARTRAP => "Arm this trap",
            PICK_AXE | DWARVISH_MATTOCK => "Dig with this digging tool",
            _ if class == WAND_CLASS => "Break this wand",
            _ => return None,
        };
        Some(("apply", text.to_owned()))
    }

    /// Whether the hero could eat `object`.
    /// C: eat.c:is_edible()
    pub(crate) fn is_edible(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let class = &self.catalog.object_types.types[o.kind.index()];
        if class.unique {
            return false;
        }
        let species = self.hero.current_species;
        let t = &self.catalog.monster_types[species.index()];
        if species == PM_FIRE_ELEMENTAL && self.objects.is_flammable(&self.catalog, object) {
            return true;
        }
        if t.metallivorous()
            && self.objects.is_metallic(&self.catalog, object)
            && (species != PM_RUST_MONSTER || class.material == IRON)
        {
            return true;
        }
        // Ghouls only eat non-veggy corpses or eggs.
        if species == PM_GHOUL {
            return (o.kind == CORPSE
                && !self.catalog.monster_types[o.corpse_species as usize].vegan())
                || o.kind == EGG;
        }
        if species == PM_GELATINOUS_CUBE
            && self.objects.is_organic(&self.catalog, object)
            && o.contents.is_none()
        {
            return true;
        }
        o.class == FOOD_CLASS
    }

    /// Offers to un-wield or un-ready `object` with `-`.
    /// C: iactions.c:itemactions()
    fn add_unwield_action(
        &mut self,
        add: &mut AddItemAction,
        object: ObjectId,
        is_wielded: bool,
        is_swap: bool,
        is_quiver: bool,
    ) {
        let class = self.objects.get(object).class;
        let is_weapon_tool = self.objects.is_weapon_tool(&self.catalog, object);
        let (verb, action) = if is_quiver {
            ("Quiver", "un-ready")
        } else {
            ("Wield", "un-wield")
        };
        let what = if class == WEAPON_CLASS || is_weapon_tool {
            "weapon"
        } else {
            "item"
        };
        let (which, what) = if self.objects.is_plural(&self.catalog, object) {
            ("these", plural(what))
        } else {
            ("this", what.to_owned())
        };
        let command = if is_wielded {
            "wield"
        } else if is_swap {
            "altunwield"
        } else {
            "quiver"
        };
        let text = format!("{verb} '-' to {action} {which} {what}");
        add(self, &[command], b"-", b'-', &text);
    }

    /// Offers to wipe, scribble, engrave or write on the floor with `object`.
    /// C: iactions.c:itemactions()
    /// C macro: obj.h:is_blade()
    fn add_engrave_action(
        &mut self,
        add: &mut AddItemAction,
        object: ObjectId,
        letter: u8,
        one: bool,
    ) {
        let o = self.objects.get(object);
        let (object_type, class) = (o.kind, o.class);
        let object_class = self.catalog.object_types.types[object_type.index()];
        if object_type == TOWEL {
            add(
                self,
                &["engrave"],
                &[letter],
                b'E',
                "Wipe the floor with this towel",
            );
        } else if object_type == MAGIC_MARKER {
            add(
                self,
                &["engrave"],
                &[letter],
                b'E',
                "Scribble graffiti on the floor",
            );
        } else if matches!(class, WEAPON_CLASS | WAND_CLASS | GEM_CLASS | RING_CLASS) {
            let blade =
                class == WEAPON_CLASS && (P_DAGGER.0..=P_SABER.0).contains(&object_class.subtype);
            let hard = matches!(class, GEM_CLASS | RING_CLASS) && object_class.tough;
            let verb = if blade || class == WAND_CLASS || hard {
                "Engrave"
            } else {
                "Write"
            };
            let floor = self.surface(self.hero.position.x, self.hero.position.y);
            let which = if one {
                "this item"
            } else {
                "one of these items"
            };
            let text = format!("{verb} on the {floor} with {which}");
            add(self, &["engrave"], &[letter], b'E', &text);
        }
    }

    /// Offers to put on an amulet, a ring or eyewear, or says why not.
    /// C: iactions.c:itemactions()
    fn add_put_on_action(
        &mut self,
        add: &mut AddItemAction,
        object_type: nethack_data::tables::ObjectTypeId,
        class: i8,
        letter: u8,
    ) {
        let text = if class == AMULET_CLASS {
            Some(if self.hero_extras.worn.amulet.is_none() {
                "Put this amulet on"
            } else {
                "[already wearing an amulet]"
            })
        } else if class == RING_CLASS || object_type == MEAT_RING {
            Some(
                if self.hero_extras.worn.left_ring.is_none()
                    || self.hero_extras.worn.right_ring.is_none()
                {
                    "Put this ring on"
                } else {
                    "[both ring fingers in use]"
                },
            )
        } else if matches!(object_type, BLINDFOLD | TOWEL | LENSES) {
            Some(if self.hero_extras.worn.blindfold.is_some() {
                "[already wearing eyewear]"
            } else if object_type == LENSES {
                "Put these lenses on"
            } else if object_type == TOWEL {
                "Put this on to blindfold yourself"
            } else {
                "Put this on"
            })
        } else {
            None
        };
        if let Some(text) = text {
            add(self, &["wear"], &[letter], b'P', text);
        }
    }

    /// Offers to wield `object`, as a weapon or in the hero's hands, unless it
    /// is wielded already or the hero cannot wield.
    /// C: iactions.c:itemactions()
    fn add_wield_action(
        &mut self,
        add: &mut AddItemAction,
        object: ObjectId,
        letter: u8,
        stack: &str,
        is_wielded: bool,
        already_worn: bool,
    ) {
        let o = self.objects.get(object);
        let (object_type, class) = (o.kind, o.class);
        let is_weapon_tool = self.objects.is_weapon_tool(&self.catalog, object);
        let form = &self.catalog.monster_types[self.hero.current_species.index()];
        let cannot_wield = form.cant_wield();
        if is_wielded || cannot_wield {
            // Already wielded, or never.
        } else if class == WEAPON_CLASS
            || is_weapon_tool
            || (object_type == TOWEL && o.special > 0)
            || object_type == HEAVY_IRON_BALL
        {
            let text = format!("Wield this {stack} as your weapon");
            add(self, &["wield"], &[letter], b'w', &text);
        } else if object_type == TIN_OPENER {
            let text = "Wield the tin opener to easily open tins";
            add(self, &["wield"], &[letter], b'w', text);
        } else if !already_worn {
            let hands = plural(self.hero.body_part(&self.catalog, HAND));
            let text = format!("Wield this {stack} in your {hands}");
            add(self, &["wield"], &[letter], b'w', &text);
        }
    }

    /// Offers to wear armor `object`, or says what the hero wears there already.
    /// C: iactions.c:itemactions()
    /// C: worn.c:armcat_to_wornmask()
    /// C: worn.c:wearmask_to_obj()
    fn add_wear_armor_action(&mut self, add: &mut AddItemAction, object: ObjectId, letter: u8) {
        let object_class = self.catalog.object_types.types[self.objects.get(object).kind.index()];
        let w = &self.hero_extras.worn;
        let worn = match object_class.subtype {
            ARM_SHIELD => w.shield,
            ARM_HELM => w.helmet,
            ARM_GLOVES => w.gloves,
            ARM_BOOTS => w.boots,
            ARM_CLOAK => w.cloak,
            ARM_SHIRT => w.shirt,
            _ => w.body_armor,
        };
        let text = match worn {
            None => "Wear this armor".to_owned(),
            Some(a) => format!("[already wearing {}]", an(&self.armor_simple_name(a))),
        };
        add(self, &["wear"], &[letter], b'W', &text);
    }

    /// Offers to toggle two-weapon combat for a wielded or alternate weapon.
    /// C: iactions.c:itemactions()
    fn add_two_weapon_action(&mut self, add: &mut AddItemAction, is_wielded: bool, is_swap: bool) {
        let weapon = self.hero_extras.worn.weapon;
        let two_weapon =
            self.catalog.monster_types[self.hero.current_species.index()].could_two_weapon();
        // C MAYBETWOWEAPON()
        let maybe = |g: &Game, w: Option<ObjectId>| {
            w.is_some_and(|w| {
                (if g.objects.get(w).class == WEAPON_CLASS {
                    !(g.objects.is_launcher(&g.catalog, w)
                        || g.objects.is_ammo(&g.catalog, w)
                        || g.objects.is_missile(&g.catalog, w))
                } else {
                    g.objects.is_weapon_tool(&g.catalog, w)
                }) && !g.objects.bimanual(&g.catalog, w)
            })
        };
        if (is_wielded || is_swap)
            && (self.hero.two_weapon
                || (two_weapon
                    && self.hero_extras.worn.shield.is_none()
                    && maybe(self, weapon)
                    && maybe(self, self.hero_extras.worn.swap_weapon)))
        {
            let on_or_off = if self.hero.two_weapon { "off" } else { "on" };
            let text = format!("Toggle two-weapon combat {on_or_off}");
            add(self, &["twoweapon"], &[], b'X', &text);
        }
    }

    /// Shows the item action menu for `object`, and queues the commands and
    /// keys of the action picked.
    /// C: iactions.c:itemactions()
    /// C: iactions.c:itemactions_pushkeys()
    fn finish_item_action_menu(
        &mut self,
        win: crate::interface::window::WindowId,
        object: ObjectId,
        lines: &[Keys],
    ) {
        let name = self.object_name_with_corpse(object);
        let name = self.catalog.the(&mut self.program, &name);
        self.window
            .end_menu(win, Some(&format!("Do what with {name}?")));
        let picks = self.select_menu(win, PICK_ONE);
        if let Some(pick) = picks.as_ref().and_then(|p| p.first()) {
            let (commands, keys) = &lines[pick.line];
            for command in commands {
                self.context.queue_extended_command(command);
            }
            for &key in keys {
                self.context.queue_key(key);
            }
        }
        self.destroy_window(win);
    }

    /// Shows what the hero can do with carried `object`, and queues what
    /// the player picks.
    /// C: iactions.c:itemactions()
    /// C: iactions.c:itemactions_pushkeys()
    /// C: iactions.c:ia_addmenu()
    /// C: pager.c:ia_checkfile()
    pub(crate) fn item_actions(&mut self, object: ObjectId) -> CommandResult {
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        let mut lines: Vec<Keys> = Vec::new();
        let o = self.objects.get(object).clone();
        let (object_type, class) = (o.kind, o.class);
        let letter = o.inventory_letter as u8;
        let object_class = self.catalog.object_types.types[object_type.index()];
        let one = o.quantity <= 1;
        let weapon = self.hero_extras.worn.weapon;
        let is_wielded = Some(object) == weapon;
        let is_swap = Some(object) == self.hero_extras.worn.swap_weapon;
        let is_quiver = Some(object) == self.hero_extras.worn.quiver;
        let already_worn = o.worn_mask.intersects(W_ARMOR | W_ACCESSORY);
        let stack = if one { "item" } else { "stack" };
        let mut add = |g: &mut Game, commands: &[&'static str], keys: &[u8], ch: u8, text: &str| {
            g.add_menu(
                win,
                crate::display::NO_GLYPH,
                ch,
                0,
                TextAttribute::NONE.0,
                NO_COLOR,
                text,
                MENU_ITEMFLAGS_NONE,
                true,
            );
            lines.push((commands.to_vec(), keys.to_vec()));
        };

        if is_wielded || is_swap || is_quiver {
            self.add_unwield_action(&mut add, object, is_wielded, is_swap, is_quiver);
        }
        if let Some((command, text)) = self.item_apply_text(object) {
            add(self, &[command], &[letter], b'a', &text);
        }
        let (name, call) = self.item_naming_classification(object);
        if let Some(text) = name {
            add(self, &["call"], &[b'i', letter], b'c', &text);
        }
        if let Some(text) = call {
            add(self, &["call"], &[b'o', letter], b'C', &text);
        }
        if !already_worn {
            let text = format!("Drop this {stack}");
            add(self, &["drop"], &[letter], b'd', &text);
        }
        if object_type == TIN {
            let which = if one { "this tin" } else { "one of these tins" };
            let with = if weapon.is_some_and(|w| self.objects.get(w).kind == TIN_OPENER) {
                " with your tin opener"
            } else {
                ""
            };
            let text = format!("Open {which}{with} and eat the contents");
            add(self, &["reqmenu", "eat"], &[letter], b'e', &text);
        } else if self.is_edible(object) {
            let text = if one { "Eat this" } else { "Eat one of these" };
            add(self, &["reqmenu", "eat"], &[letter], b'e', text);
        }
        self.add_engrave_action(&mut add, object, letter, one);
        let shoot = self
            .objects
            .ammo_and_launcher(&self.catalog, object, weapon);
        let shoot_verb = if shoot { "Shoot" } else { "Throw" };
        if is_quiver {
            let which = if one { "this" } else { "one of these" };
            let mut text = format!("{shoot_verb} {which}");
            if let (true, Some(w)) = (shoot, weapon) {
                text.push_str(&format!(
                    " with your wielded {}",
                    self.simple_object_names(w)
                ));
            }
            add(self, &["fire"], &[], b'f', &text);
        }
        if class != COIN_CLASS {
            let text = "Adjust inventory by assigning new letter";
            add(self, &["adjust"], &[letter], b'i', text);
            if !one {
                let text = "Adjust inventory by splitting this stack";
                add(self, &["altadjust"], &[letter], b'I', text);
            }
        }
        let altar = self
            .level
            .cell(self.hero.position)
            .is_ok_and(|c| c.terrain == Terrain::Altar);
        if altar && !self.hero.swallowed {
            let what = match object_type {
                CORPSE => Some("corpse"),
                AMULET_OF_YENDOR | FAKE_AMULET_OF_YENDOR => Some("amulet"),
                _ => None,
            };
            if let Some(what) = what {
                let text = format!("Offer this {what} as a sacrifice at this altar");
                add(self, &["offer"], &[letter], b'O', &text);
            }
        }
        if o.unpaid {
            let hero = self.hero.position;
            let room = self.level.shop_room_at(hero.x, hero.y);
            if self
                .shopkeeper_of(room)
                .is_some_and(|shopkeeper| self.in_own_shop(shopkeeper))
            {
                let what = if o.quantity > 1 { "stack" } else { "item" };
                let text = format!("Buy this unpaid {what}");
                add(self, &["pay"], &[letter], b'p', &text);
            }
        }
        if !already_worn {
            self.add_put_on_action(&mut add, object_type, class, letter);
        }
        if class == POTION_CLASS {
            let which = if one {
                "this potion"
            } else {
                "one of these potions"
            };
            let text = format!("Quaff (drink) {which}");
            add(self, &["reqmenu", "quaff"], &[letter], b'q', &text);
        }
        if (class == GEM_CLASS || class == WEAPON_CLASS) && !is_quiver {
            let how = if shoot { "shooting" } else { "throwing" };
            let text = format!("Quiver this {stack} for easy {how} with 'f'ire");
            add(self, &["quiver"], &[letter], b'Q', &text);
        }
        if let Some(text) = self.item_reading_classification(object) {
            add(self, &["read"], &[letter], b'r', &text);
        }
        if o.worn_mask.intersects(W_ACCESSORY) {
            let what = if o.worn_mask.contains(W_AMUL) {
                "amulet"
            } else if o.worn_mask.intersects(W_RING) {
                "ring"
            } else {
                "eyewear"
            };
            let text = format!("Remove this {what}");
            add(self, &["alttakeoff"], &[letter], b'R', &text);
        }
        if matches!(object_type, OIL_LAMP | MAGIC_LAMP | BRASS_LANTERN) {
            let text = format!("Rub this {}", self.simple_object_names(object));
            add(self, &["rub"], &[letter], b'R', &text);
        } else if matches!(object_type, LUCKSTONE | LOADSTONE | FLINT | TOUCHSTONE) {
            add(
                self,
                &["rub"],
                &[letter],
                b'R',
                "Rub something on this stone",
            );
        }
        if !already_worn {
            let which = if o.quantity == 1 {
                "this item"
            } else if object_type == GOLD_PIECE {
                "them"
            } else {
                "one of these"
            };
            let same = if is_quiver && (object_type != GOLD_PIECE || o.quantity == 1) {
                " (same as 'f')"
            } else {
                ""
            };
            let text = format!("{shoot_verb} {which}{same}");
            add(self, &["throw"], &[letter], b't', &text);
        }
        if o.worn_mask.intersects(W_ARMOR) {
            add(
                self,
                &["alttakeoff"],
                &[letter],
                b'T',
                "Take off this armor",
            );
        }
        if (is_container(object_type) && (o.contents.is_some() || !o.contents_known))
            || (object_type == HORN_OF_PLENTY && (o.special > 0 || !o.known))
        {
            let text = "Tip all the contents out of this container";
            add(self, &["reqmenu", "tip"], &[letter], b'T', text);
        }
        if (object_type == FAKE_AMULET_OF_YENDOR && !o.known)
            || o.artifact != 0
            || object_class.unique
            || object_type == CRYSTAL_BALL
        {
            let text = "Try to invoke a unique power of this object";
            add(self, &["invoke"], &[letter], b'V', text);
        }
        self.add_wield_action(&mut add, object, letter, stack, is_wielded, already_worn);
        if !already_worn && class == ARMOR_CLASS {
            self.add_wear_armor_action(&mut add, object, letter);
        }
        let swap = if is_wielded && self.hero_extras.worn.swap_weapon.is_some() {
            Some("Swap this with your alternate weapon")
        } else if is_wielded {
            Some("Ready this as an alternate weapon")
        } else if is_swap {
            Some("Swap this with your main weapon")
        } else {
            None
        };
        if let Some(text) = swap {
            add(self, &["swap"], &[], b'x', text);
        }
        self.add_two_weapon_action(&mut add, is_wielded, is_swap);
        if class == WAND_CLASS {
            let text = "Zap this wand to release its magic";
            add(self, &["zap"], &[letter], b'z', text);
        }
        let item_name = self.singular(object, Game::object_name);
        if self.program.check_file_has(&self.catalog, &item_name) {
            let which = if one { "this" } else { "these" };
            let text = format!("Look up information about {which}");
            add(self, &["whatis"], &[b'i', letter], b'/', &text);
        }
        self.finish_item_action_menu(win, object, &lines);
        CommandResult::OK
    }
}

impl ObjectStore {
    /// Whether `a` is ammunition for launcher `l`.
    /// C macro: obj.h:ammo_and_launcher()
    pub(crate) fn ammo_and_launcher(
        &self,
        catalog: &Catalog,
        a: ObjectId,
        l: Option<ObjectId>,
    ) -> bool {
        let skill = |o: ObjectId| catalog.object_types.types[self.get(o).kind.index()].subtype;
        self.is_ammo(catalog, a) && l.is_some_and(|l| skill(a) == -skill(l))
    }
}

impl Context {
    /// Whether the next queued command is the one called `name`.
    /// C: cmd.c:cmdq_peek()
    pub(crate) fn is_command_queued(&self, name: &str) -> bool {
        matches!(
            self.loop_state.canned_queue.front(),
            Some(&QueuedCommand::Command(command)) if EXTCMDLIST[command].name == name
        )
    }
}
