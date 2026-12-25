// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from zap.c, mkobj.c, dothrow.c, invent.c,
// trap.c, teleport.c and worn.c. The Git history records each change and its
// date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! What a zap does to the objects and the map it passes over: probing,
//! polymorph, teleport, cancellation, stone to flesh.
//! C: zap.c
//! C: mkobj.c
//! C: dothrow.c
//! C: invent.c
//! C: trap.c
//! C: teleport.c
//! C: worn.c

use crate::game::Catalog;
use crate::game::Context;
use crate::game::{Game, ObjectId};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::creation::is_container;
use crate::object::{OBJ_FLOOR, OBJ_INVENT};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

impl Game {
    /// Wand or spell `wand` acts on the objects at (`x`, `y`): how many
    /// it affected.
    /// C: zap.c:bhitpile()
    /// C: mkobj.c:recreate_pile_at()
    pub(in crate::action) fn beam_hit_pile(
        &mut self,
        wand: ObjectId,
        x: i16,
        y: i16,
        dz: i32,
    ) -> i32 {
        let index = crate::dungeon::level::cell_index(x, y);
        if self.level.objects_at[index].is_none() {
            return 0;
        }
        // Under the top item, zapping up hits only that, and down skips it.
        let hides =
            dz != 0 && self.hero.undetected && self.creature_type(Creature::Hero).hides_under();
        let mut first = true;
        let object_type = self.objects.get(wand).kind;
        if matches!(object_type, SPE_FORCE_BOLT | WAN_STRIKING) {
            let top = self.level.objects_at[index];
            // Not left to break_statue(), which might change the next object.
            if let Some(trap) = self.level.trap_at(Coord { x, y })
                && i32::from(self.level.traps[trap].kind) == STATUE_TRAP
                && self
                    .statue_trap_goes_off(trap, Coord { x, y }, true)
                    .is_some()
            {
                self.learn_wand(wand);
            }
            if self.level.objects_at[index] != top {
                first = false; // The top item was the statue.
            }
        }
        self.context.loop_state.polymorph_zapped = None;
        let mut hit = 0;
        let mut next = self.level.objects_at[index];
        while let Some(object) = next {
            let o = self.objects.get(object);
            next = o.next_here;
            if hides {
                let is_first = std::mem::take(&mut first);
                if is_first == (dz > 0) {
                    continue;
                }
            }
            if o.location == OBJ_FLOOR && o.position == (Coord { x, y }) {
                hit += self.beam_hit_object(object, wand);
            }
        }
        if let Some(material) = self.context.loop_state.polymorph_zapped.take() {
            self.create_polymorph_monster(index, material);
        }
        // Boulders belong on top.
        let mut previous_type = BOULDER;
        let pile = self.objects.next_here_chain(self.level.objects_at[index]);
        for &o in &pile {
            let object_type = self.objects.get(o).kind;
            if object_type == BOULDER && previous_type != BOULDER {
                for &o in &pile {
                    self.extract_object(o);
                }
                for &o in pile.iter().rev() {
                    self.place_object(o, x, y);
                }
                break;
            }
            previous_type = object_type;
        }
        if hides {
            self.maybe_unhide_at(x, y); // The pile may be gone.
        }
        self.fill_pit(x, y);
        hit
    }

    /// Wand or spell `wand` acts on `object`: 1 if it has an effect.
    /// C: zap.c:bhito()
    /// C: dothrow.c:hero_breaks()
    /// C: dothrow.c:breaks()
    pub(crate) fn beam_hit_object(&mut self, object: ObjectId, wand: ObjectId) -> i32 {
        if object == wand {
            return 0;
        }
        if self.objects.get(object).bypass {
            if self.context.action.bypasses {
                return 0;
            }
            self.objects.get_mut(object).bypass = false;
        }
        if Some(object) == self.hero_extras.worn.ball {
            return 0;
        }
        if Some(object) == self.hero_extras.worn.chain {
            if !matches!(self.objects.get(wand).kind, WAN_OPENING | SPE_KNOCK) {
                return 0;
            }
            self.unpunish();
            self.learn_wand(wand);
            return 1;
        }
        let o = self.objects.get(object);
        let (object_type, x, y) = (o.kind, o.position.x, o.position.y);
        let boxy = matches!(object_type, LARGE_BOX | CHEST);
        let mut result = 1;
        let mut learn_it = false;
        match self.objects.get(wand).kind {
            WAN_POLYMORPH | SPE_POLYMORPH => {
                if self.object_unpolymorphable(object) {
                    result = 0;
                } else {
                    if self.hero.first_breach(|c| &mut c.polymorphed_objects) {
                        let text = format!("polymorphed {} first object", self.flags.hero_his());
                        self.live_log(crate::command::chronicle::LOG_CONDUCT, &text);
                    }
                    if self
                        .objects
                        .object_shudders(&self.context, &mut self.rng, object)
                    {
                        let hero = self.hero.position;
                        let top = self.level.objects_at
                            [crate::dungeon::level::cell_index(hero.x, hero.y)];
                        let you = &self.catalog.monster_types[self.hero.current_species.index()];
                        let cover =
                            top == Some(object) && self.hero.undetected && you.hides_under();
                        learn_it = self.display.vision.can_see_location(x, y);
                        self.object_shock(object);
                        if cover {
                            self.hero_hide_under(); // The hero's cover might have been blown.
                        }
                    } else {
                        let new = self.polymorph_object(object, STRANGE_OBJECT);
                        let o = self.objects.get(new.expect("polymorph_object() fails only for worn objects, which beams do not polymorph"));
                        let (x, y) = (o.position.x, o.position.y);
                        self.update_location(x, y);
                    }
                }
            }
            WAN_PROBING => {
                result = i32::from(!self.objects.get(object).description_known);
                self.observe_object(object);
                if is_container(object_type) || object_type == STATUE {
                    self.probing_shows_container(object);
                    result = 1;
                } else if object_type == TIN {
                    let o = self.objects.get_mut(object);
                    if !o.known || !o.contents_known {
                        result = 1;
                    }
                    o.known = true;
                    o.contents_known = true;
                } else if object_type == EGG {
                    let o = self.objects.get_mut(object);
                    if !o.known && o.corpse_species != i32::from(NON_PM.0) {
                        result = 1;
                    }
                    o.known = true;
                }
                learn_it = result != 0;
            }
            WAN_STRIKING | SPE_FORCE_BOLT => {
                learn_it = self.display.vision.can_see_location(x, y) || !self.hero.deaf();
                if object_type == BOULDER {
                    if self.display.vision.can_see_location(x, y) {
                        self.print_message_the("boulder falls apart.");
                    } else {
                        self.you_hear("a crumbling sound.");
                    }
                    self.fracture_rock(object);
                } else if object_type == STATUE {
                    if !self.break_statue(object) {
                        // It came to life instead.
                    } else if !self.display.vision.can_see_location(x, y) {
                        self.you_hear("a crumbling sound.");
                    } else if self.hero.hallucination() {
                        let name = self
                            .program
                            .random_monster_name(&self.catalog, &mut self.rng);
                        self.print_message_the(&format!("{name} shatters."));
                    } else {
                        self.print_message_the("statue shatters.");
                    }
                } else {
                    let by_hero = !self.context.action.monster_moving;
                    let mut broke = self
                        .objects
                        .break_test(&self.catalog, &mut self.rng, object);
                    if broke {
                        let in_view =
                            !self.hero.blind() && self.display.vision.can_see_location(x, y);
                        self.break_message(object, in_view);
                        let breaker = if by_hero {
                            crate::action::drop::Breaker::Hero
                        } else {
                            crate::action::drop::Breaker::Other
                        };
                        broke = self.break_object(object, x, y, breaker);
                    }
                    if broke {
                        self.update_location_forced(x, y);
                    } else {
                        learn_it = false;
                    }
                    result = 0;
                }
            }
            WAN_CANCELLATION | SPE_CANCELLATION => {
                self.cancel_item(object);
                self.update_location(x, y);
            }
            SPE_DRAIN_LIFE => {
                self.drain_item(object, true);
            }
            WAN_TELEPORTATION | SPE_TELEPORT_AWAY => {
                self.relocate_object(object);
            }
            WAN_MAKE_INVISIBLE => {}
            WAN_UNDEAD_TURNING | SPE_TURN_UNDEAD => match object_type {
                EGG => self.revive_egg(object),
                CORPSE => match self.zap_revives_corpse(object) {
                    None => result = 0, // No monster implies corpse was left intact.
                    Some(learn) => {
                        learn_it = learn;
                        if learn_it {
                            self.exercise(A_WIS, true);
                        }
                    }
                },
                _ => {}
            },
            WAN_OPENING | SPE_KNOCK | WAN_LOCKING | SPE_WIZARD_LOCK => {
                learn_it = boxy && self.box_lock(object, wand);
                result = i32::from(learn_it);
            }
            SPE_STONE_TO_FLESH => result = self.stone_to_flesh_object(object),
            WAN_SLOW_MONSTER | SPE_SLOW_MONSTER | WAN_SPEED_MONSTER | WAN_NOTHING | SPE_HEALING
            | SPE_EXTRA_HEALING => result = 0,
            // Only a damaged file gives a wand another type.
            wand_type => {
                self.impossible(&format!("What an interesting effect ({})", wand_type.0));
            }
        }
        if learn_it {
            self.learn_wand(wand);
        }
        result
    }

    /// Probing shows what is in `object`.
    /// C: zap.c:bhito()
    /// C: invent.c:display_cinventory()
    fn probing_shows_container(&mut self, object: ObjectId) {
        let o = self.objects.get_mut(object);
        o.contents_known = true;
        o.lock_known = true;
        let boxy = matches!(o.kind, LARGE_BOX | CHEST);
        let (trap_known, was_trapped, contained) = (o.trap_known, o.trapped, o.contents);
        if boxy && !trap_known {
            if was_trapped {
                let name = self.the_object_with_verb(object, Some("are"));
                self.print_message(&format!("{name} trapped!"));
            }
            self.objects.get_mut(object).trap_known = true;
        }
        if contained.is_none() {
            let name = self.the_object_with_verb(object, Some("are"));
            self.print_message(&format!("{name} empty."));
        } else if self.objects.is_schroedingers_box(object) {
            let name = self.object_name(object);
            let name = self.catalog.the(&mut self.program, &name);
            let cat = if self.hero.hallucination() {
                self.program
                    .random_monster_name(&self.catalog, &mut self.rng)
            } else {
                "cat".to_owned()
            };
            let cat = crate::object::names::grammar::an(&cat);
            self.you(&format!(
                "aren't sure whether {name} has {cat} or its corpse inside."
            ));
            self.objects.get_mut(object).contents_known = false;
        } else {
            let contents = self.objects.object_chain(contained);
            for &o in &contents {
                self.observe_object(o);
            }
            let name = self
                .fit_name(
                    object,
                    "Contents of :".len(),
                    Game::probed_container_name,
                    Game::a_simple_object_name,
                )
                .unwrap_or_else(|| "that".to_owned());
            let flags = crate::object::pickup::ObjectListFlags {
                in_inventory_order: true,
                ..Default::default()
            };
            let prompt = format!("Contents of {name}:");
            self.query_object_list(
                &prompt,
                &contents,
                flags,
                crate::interface::window_helpers::PICK_NONE,
            );
            self.objects.get_mut(object).contents_known = true;
        }
    }

    /// The name of `container` while its contents are shown, which says that it
    /// is trapped.
    /// C: invent.c:cinv_doname()
    /// C: invent.c:cinv_ansimpleoname()
    fn probed_container_name(&mut self, container: ObjectId) -> String {
        let name = self.full_object_name(container);
        let o = self.objects.get(container);
        // The full name of a box says it already when the trap is known.
        if !o.trapped
            || (matches!(o.kind, LARGE_BOX | CHEST) && o.trap_known && o.description_known)
        {
            return name;
        }
        // Upstream bug UB-072 (docs/upstream-bugs.md): bug-compatible with C,
        // which never adds "trapped" to the short name, used if this one is
        // too long.
        let name = if name.contains(" locked ") {
            name.replacen(" locked ", " trapped locked ", 1)
        } else {
            name.replacen(" unlocked ", " trapped unlocked ", 1)
        };
        name.replacen("an trapped ", "a trapped ", 1)
    }

    /// An egg that the hero laid turns into `new`, which becomes another.
    /// C: zap.c:poly_obj()
    fn lay_polymorphed_egg(&mut self, new: ObjectId) {
        // First, turn into a generic egg.
        if self.objects.get(new).kind == EGG {
            self.kill_egg(new);
        } else {
            self.objects.get_mut(new).kind = EGG;
            let weight = self.objects.weight(&self.catalog, new) as u32;
            self.objects.get_mut(new).weight = weight;
        }
        let o = self.objects.get_mut(new);
        o.corpse_species = NON_PM.0.into();
        o.special = 0;
        // Now change it into something laid by the hero.
        for _ in 0..100 {
            let species = self.rng.below(i32::from(NUMMONS));
            let species = self.catalog.can_be_hatched(&mut self.rng, species);
            if species != i32::from(NON_PM.0) && !self.catalog.dead_species(species, true) {
                self.objects.get_mut(new).special = 1; // Laid by hero.
                self.set_corpse_species(new, species); // Also sets hatch timer.
                break;
            }
        }
    }

    /// Boulder or statue `object` falls to rocks.
    /// C: zap.c:fracture_rock()
    /// C: trap.c:sokoban_guilt()
    pub(crate) fn fracture_rock(&mut self, object: ObjectId) {
        if !self.context.action.monster_moving
            && let Some((x, y)) = self.object_location(object)
            && self.is_costly_spot(x, y)
            && let room = self.level.shop_room_at(x, y)
            && let (true, Some(shopkeeper)) = self.can_bill(None, object, room, false)
        {
            let whose = self.shopkeeper_name(shopkeeper);
            let whose = crate::object::names::grammar::possessive(&whose);
            let name = self.object_name(object);
            self.you(&format!("fracture {whose} {name}."));
            self.charge_for_broken_object(object, x, y, crate::action::drop::Breaker::Hero);
        }
        if self.objects.get(object).kind == BOULDER
            && !self.context.action.monster_moving
            && self.topology.in_sokoban(self.hero.level)
        {
            self.hero.conduct.sokoban_cheats += 1;
            self.hero.change_luck(-1);
        }
        let quantity = self.rng.range(60, 7);
        let o = self.objects.get_mut(object);
        o.kind = ROCK;
        o.class = GEM_CLASS;
        o.quantity = i64::from(quantity);
        o.description_known = false;
        o.buc_known = false;
        o.erosion_proof_known = false;
        o.extensions = None;
        let (x, y, floor) = (o.position.x, o.position.y, o.location == OBJ_FLOOR);
        let known = !self.catalog.object_types.types[ROCK.index()].uses_known;
        let weight = self.objects.weight(&self.catalog, object) as u32;
        let o = self.objects.get_mut(object);
        o.weight = weight;
        o.known = known;
        if floor {
            self.extract_object(object);
            self.place_object(object, x, y);
            if self.does_block(x, y) == 0 {
                self.display.unblock_point(x, y);
                self.recalculate_vision(0);
            }
            if self.display.vision.can_see_location(x, y) {
                self.update_location(x, y);
            }
        }
    }

    /// Statue `object` breaks, spilling what is in it, unless it comes to
    /// life.
    /// C: zap.c:break_statue()
    pub(crate) fn break_statue(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let (x, y, special) = (o.position.x, o.position.y, o.special);
        if let Some(trap) = self.level.trap_at(Coord { x, y })
            && i32::from(self.level.traps[trap].kind) == STATUE_TRAP
            && self
                .statue_trap_goes_off(trap, Coord { x, y }, true)
                .is_some()
        {
            return false;
        }
        while let Some(item) = self.objects.get(object).contents {
            self.extract_object(item);
            self.place_object(item, x, y);
        }
        if !self.context.action.monster_moving
            && self.hero_extras.role.species == PM_ARCHEOLOGIST
            && special & CORPSTAT_HISTORIC != 0
        {
            self.you_feel("guilty about damaging such a historic statue.");
            self.adjust_alignment(-1);
        }
        self.objects.get_mut(object).special = 0;
        self.fracture_rock(object);
        true
    }

    /// Drains a point of enchantment or charge from `object`.
    /// C: zap.c:drain_item()
    pub(crate) fn drain_item(&mut self, object: ObjectId, by_hero: bool) -> bool {
        let o = self.objects.get(object);
        let object_class = self.catalog.object_types.types[o.kind.index()];
        let weapon = matches!(o.class, WEAPON_CLASS | ARMOR_CLASS)
            || self.objects.is_weapon_tool(&self.catalog, object);
        if (!object_class.charged && !weapon) || o.special <= 0 {
            return false;
        }
        if self.objects.defends(&self.catalog, AD_DRLI, object)
            || self
                .objects
                .defends_when_carried(&self.catalog, AD_DRLI, object)
            || self
                .objects
                .object_resists(&self.catalog, &mut self.rng, object, 10, 90)
        {
            return false;
        }
        if by_hero {
            self.pay_for_alteration(object, crate::shop::goods::Alteration::Drain);
        }
        // Drain the object and any implied effects.
        self.objects.get_mut(object).special -= 1;
        let o = self.objects.get(object);
        let (kind, mask) = (o.kind, o.worn_mask);
        let worn = &self.hero_extras.worn;
        let ring = worn.left_ring == Some(object) || worn.right_ring == Some(object);
        let helmet = worn.helmet == Some(object);
        let gloves = worn.gloves == Some(object);
        let mut drained = |attribute: usize| {
            self.hero.attribute_bonus.values[attribute] -= 1;
            self.display.state.update_status = true;
        };
        match kind {
            RIN_GAIN_STRENGTH if ring => drained(A_STR),
            RIN_GAIN_CONSTITUTION if ring => drained(A_CON),
            RIN_ADORNMENT if ring => drained(A_CHA),
            RIN_INCREASE_ACCURACY if ring => self.hero.to_hit_bonus -= 1,
            RIN_INCREASE_DAMAGE if ring => self.hero.damage_bonus -= 1,
            RIN_PROTECTION if ring => self.display.state.update_status = true,
            HELM_OF_BRILLIANCE if helmet && mask.contains(W_ARMH) => {
                drained(A_INT);
                drained(A_WIS);
            }
            GAUNTLETS_OF_DEXTERITY if gloves && mask.contains(W_ARMG) => drained(A_DEX),
            _ => {}
        }
        if self.display.state.update_status {
            self.update_status_lines();
        }
        if self.objects.get(object).location == OBJ_INVENT {
            self.update_inventory();
        }
        true
    }

    /// Floor object `object` goes to a random place.
    /// C: teleport.c:rloco()
    pub(crate) fn relocate_object(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let is_rider =
            o.kind == CORPSE && self.catalog.monster_types[o.corpse_species as usize].is_rider();
        if is_rider && self.revive_corpse(object) {
            return false;
        }
        let o = self.objects.get(object);
        let (object_x, object_y) = (o.position.x, o.position.y);
        self.extract_object(object);
        // What falls from above lands where the hero would.
        let area = self.level_extras.down_destination;
        let restricted = object_x == 0 && area.low_x != 0;
        let was_in_tower = self.in_wizards_tower(Coord {
            x: object_x,
            y: object_y,
        });
        let allowed = |g: &Game, x: i16, y: i16| {
            // Things stay in or out of the Wizard's Tower.
            if g.in_wizards_tower(Coord { x, y }) != was_in_tower {
                return false;
            }
            let inside = |low_x, low_y, high_x, high_y| {
                (low_x..=high_x).contains(&x) && (low_y..=high_y).contains(&y)
            };
            !restricted
                || (inside(area.low_x, area.low_y, area.high_x, area.high_y)
                    && !(area.excluded_low_x != 0
                        && inside(
                            area.excluded_low_x,
                            area.excluded_low_y,
                            area.excluded_high_x,
                            area.excluded_high_y,
                        )))
        };
        let mut try_limit = 4000;
        let (x, y) = loop {
            let x = self.rng.range(crate::dungeon::level::COLNO as i32 - 3, 2) as i16;
            let y = self.rng.below(crate::dungeon::level::ROWNO as i32) as i16;
            try_limit -= 1;
            if try_limit == 0
                || (self.good_position(x, y, None, NO_MM_FLAGS) && allowed(self, x, y))
            {
                break (x, y);
            }
        };
        let gone = self.floor_effects(object, x, y);
        if (object_x, object_y) != (0, 0) {
            if !gone {
                self.shop_goods_teleport(object, (object_x, object_y), (x, y));
            }
            self.update_location(object_x, object_y);
        }
        if !gone {
            self.place_object(object, x, y);
            self.update_location(x, y);
        }
        !gone
    }

    /// Settles with the shopkeeper when `object` teleports from `from` to
    /// `to`: theft, or a change to the bill.
    /// C: teleport.c:rloco()
    fn shop_goods_teleport(&mut self, object: ObjectId, from: (i16, i16), to: (i16, i16)) {
        let Some(shopkeeper) = self.owner_of(object, from.0, from.1) else {
            return;
        };
        let unpaid = self.objects.get(object).unpaid;
        if !self.is_costly_spot(from.0, from.1)
            && !(unpaid && self.is_costly_adjacent(shopkeeper, from.0, from.1))
        {
            return;
        }
        let hero = self.hero.position;
        let hero_shop = self.level.shop_room_at(hero.x, hero.y);
        let m = self.monsters.get(shopkeeper);
        let (keeper_x, keeper_y) = (m.position.x, m.position.y);
        let hero_in_shop = hero_shop != 0
            && self
                .level
                .in_rooms(keeper_x, keeper_y, None)
                .contains(&hero_shop);
        let old_room = self.level.in_rooms(from.0, from.1, None).first().copied();
        let same_shop = hero_in_shop
            && old_room.is_some_and(|room| self.level.in_rooms(to.0, to.1, None).contains(&room));
        if same_shop && self.is_costly_spot(to.0, to.1) {
            if unpaid {
                self.take_off_bill(object, shopkeeper);
            }
        } else if same_shop && self.is_costly_adjacent(shopkeeper, to.0, to.1) {
            if !unpaid {
                self.add_to_bill(object, false, false, false);
            }
        } else {
            self.steal_from_shop(object, from.0, from.1, false, false);
        }
    }

    /// `object` cannot be polymorphed.
    /// C: zap.c:obj_unpolyable()
    pub(in crate::action) fn object_unpolymorphable(&mut self, object: ObjectId) -> bool {
        // C macro: unpolyable()
        matches!(
            self.objects.get(object).kind,
            WAN_POLYMORPH | SPE_POLYMORPH | POT_POLYMORPH | AMULET_OF_UNCHANGING
        ) || Some(object) == self.hero_extras.worn.ball
            || self
                .objects
                .object_resists(&self.catalog, &mut self.rng, object, 5, 95)
    }

    /// Polymorphing destroys `object`, or some of it.
    /// C: zap.c:do_osshock()
    fn object_shock(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (object_type, quantity) = (o.kind, o.quantity);
        if object_type == SCR_MAIL {
            return;
        }
        self.context.loop_state.object_zapped = true;
        if self.context.loop_state.polymorph_zapped.is_none() {
            let luck = self.luck();
            for _ in 0..quantity {
                if self.rng.below(luck + 45) == 0 {
                    self.context.loop_state.polymorph_zapped =
                        Some(self.catalog.object_types.types[object_type.index()].material);
                    break;
                }
            }
        }
        let object = if quantity > 1 {
            let n = self.rng.roll(quantity as i32 - 1);
            self.split_object(object, i64::from(n))
        } else {
            object
        };
        self.charge_for_zapped_goods(object);
        self.destroy_object(object);
    }

    /// Zapping destroys `object`: if it was a shop's, the hero owes for it.
    /// C: zap.c:do_osshock()
    /// C: zap.c:polyuse()
    fn charge_for_zapped_goods(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (x, y) = (o.position.x, o.position.y);
        if !self.is_costly_spot(x, y) {
            return;
        }
        if self.hero.shops[0] != 0 {
            self.add_to_bill(object, false, false, false);
        } else {
            self.steal_from_shop(object, x, y, false, false);
        }
    }

    /// Polymorphed things of `material` at cell `index` meld into a
    /// golem, or the golem would if monsters could be made.
    /// C: zap.c:create_polymon()
    /// C: zap.c:polyuse()
    fn create_polymorph_monster(&mut self, index: usize, material: u8) {
        let pile = self.objects.next_here_chain(self.level.objects_at[index]);
        let bypasses = self.context.action.bypasses;
        let pile: Vec<ObjectId> = pile
            .into_iter()
            .skip_while(|&o| bypasses && self.objects.get(o).bypass)
            .collect();
        match pile[..] {
            [] => return,
            [only] if self.objects.get(only).quantity == 1 => return,
            _ => {}
        }
        let species = match material {
            IRON | METAL | MITHRIL => PM_IRON_GOLEM,
            COPPER | SILVER | PLATINUM | GEMSTONE | MINERAL => {
                if self.rng.below(2) != 0 {
                    PM_STONE_GOLEM
                } else {
                    PM_CLAY_GOLEM
                }
            }
            0 | FLESH => PM_FLESH_GOLEM,
            WOOD => PM_WOOD_GOLEM,
            LEATHER => PM_LEATHER_GOLEM,
            CLOTH => PM_ROPE_GOLEM,
            BONE => PM_SKELETON,
            GOLD => PM_GOLD_GOLEM,
            GLASS => PM_GLASS_GOLEM,
            PAPER => PM_PAPER_GOLEM,
            _ => PM_STRAW_GOLEM,
        };
        let o = self.objects.get(pile[0]);
        let (x, y) = (o.position.x, o.position.y);
        // A genocided golem leaves room for anything.
        let born = (!self.catalog.genocided(species)).then_some(species);
        let golem = self.make_monster(born, Coord { x, y }, MM_NOMSG);
        let mut min_weight = self.catalog.monster_types[species.index()].corpse_weight as i32;
        for object in pile {
            if min_weight <= 0 {
                break;
            }
            let o = self.objects.get(object);
            let (object_type, quantity) = (o.kind, o.quantity);
            if (bypasses && o.bypass)
                || [self.hero_extras.worn.ball, self.hero_extras.worn.chain].contains(&Some(object))
                || self
                    .objects
                    .object_resists(&self.catalog, &mut self.rng, object, 0, 0)
                || object_type == SCR_MAIL
            {
                continue;
            }
            let same = self.catalog.object_types.types[object_type.index()].material == material;
            if same == (self.rng.below(min_weight + 1) != 0) {
                self.charge_for_zapped_goods(object);
                min_weight -= quantity as i32;
                self.destroy_object(object);
            }
        }
        if let Some(golem) = golem {
            let m = self.monsters.get(golem);
            if self
                .display
                .vision
                .can_see_location(m.position.x, m.position.y)
            {
                let what = match species {
                    PM_IRON_GOLEM => "metal ",
                    PM_STONE_GOLEM | PM_CLAY_GOLEM => "lithic ",
                    PM_FLESH_GOLEM => "organic ",
                    PM_WOOD_GOLEM => "wood ",
                    PM_LEATHER_GOLEM => "leather ",
                    PM_ROPE_GOLEM => "cloth ",
                    PM_SKELETON => "bony ",
                    PM_GOLD_GOLEM => "gold ",
                    PM_GLASS_GOLEM => "glassy ",
                    PM_PAPER_GOLEM => "paper ",
                    _ => "",
                };
                let name = self.a_monster_name(golem);
                self.print_message(&format!(
                    "Some {what}objects meld, and {name} arises from the pile!"
                ));
            }
        }
    }

    /// Polymorphs `object` into something like it, or into an `id`: what it
    /// becomes, unless that is gone.
    /// C: zap.c:poly_obj()
    /// C: mkobj.c:fixup_oil()
    pub(crate) fn polymorph_object(
        &mut self,
        object: ObjectId,
        id: ObjectTypeId,
    ) -> Option<ObjectId> {
        let o = self.objects.get(object).clone();
        let any = id == STRANGE_OBJECT;
        if o.kind == BOULDER && self.topology.in_sokoban(self.hero.level) {
            self.hero.conduct.sokoban_cheats += 1;
            self.hero.change_luck(-1);
        }
        let new = if any {
            let mut magic = self.catalog.object_types.types[o.kind.index()].magic;
            // C `degraded_horn`
            if o.kind == UNICORN_HORN && o.lock_broken {
                magic = false;
            }
            let mut try_limit = 3;
            loop {
                let new = self.make_random_object(o.class, false);
                try_limit -= 1;
                let object_type = self.objects.get(new).kind;
                if try_limit == 0
                    || self.catalog.object_types.types[object_type.index()].magic == magic
                {
                    break new;
                }
                self.destroy_object(new);
            }
        } else {
            let new = self.make_object(id, false, false);
            if matches!(o.kind, CORPSE | STATUE | FIGURINE)
                && matches!(id, CORPSE | STATUE | FIGURINE)
            {
                self.set_corpse_species(new, o.corpse_species);
            }
            new
        };
        let carried = o.location == OBJ_INVENT;
        if o.kind == EGG && o.special != 0 {
            self.lay_polymorphed_egg(new);
        }
        let n = self.objects.get_mut(new);
        n.quantity = o.quantity;
        n.no_charge = o.no_charge;
        if carried {
            n.inventory_letter = o.inventory_letter;
        }
        if o.kind == SCR_MAIL {
            n.kind = SCR_MAIL;
            n.special = 1;
        }
        if matches!(n.class, WAND_CLASS | WEAPON_CLASS | ARMOR_CLASS) {
            n.special = o.special;
        }
        n.recharge_count = o.recharge_count;
        n.cursed = o.cursed;
        n.blessed = o.blessed;
        if self.objects.erosion_matters(&self.catalog, new) {
            if self.objects.is_flammable(&self.catalog, new)
                || self.objects.is_rust_prone(&self.catalog, new)
                || self.objects.is_crackable(&self.catalog, new)
            {
                self.objects.get_mut(new).erosion = o.erosion;
            }
            if self.objects.is_corrodeable(&self.catalog, new)
                || self.objects.is_rottable(&self.catalog, new)
            {
                self.objects.get_mut(new).corrosion = o.corrosion;
            }
            if self.objects.is_damageable(&self.catalog, new) {
                self.objects.get_mut(new).erosion_proof = o.erosion_proof;
            }
        }
        // C `otrapped` and `opoisoned`
        let new_type = self.objects.get(new).kind;
        if o.trapped
            && ((matches!(o.kind, LARGE_BOX | CHEST) && matches!(new_type, LARGE_BOX | CHEST))
                || self.objects.is_poisonable(&self.catalog, new))
        {
            self.objects.get_mut(new).trapped = true;
        }
        let n = self.objects.get_mut(new);
        if any && o.kind == CORPSE && o.corpse_species == i32::from(PM_CROCODILE.0) {
            n.kind = LOW_BOOTS;
            n.class = ARMOR_CLASS;
            n.special = 0;
            n.erosion = 0;
            n.erosion_proof = true;
            n.quantity = 1;
            n.cursed = false;
        }
        if o.kind == LEASH && o.corpse_species != 0 {
            if new_type == LEASH {
                self.objects.get_mut(new).corpse_species = o.corpse_species;
                // So that deleting it does not release the pet.
                self.objects.get_mut(object).corpse_species = 0;
            } else {
                self.release_leash(object);
            }
        }
        if self.objects.get(new).contents.is_some() {
            self.delete_contents(new);
        }
        let n = self.objects.get(new);
        let (new_type, new_quantity) = (n.kind, n.quantity);
        if new_quantity > 1
            && (!self.catalog.object_types.types[new_type.index()].merge
                || (any && new_quantity > i64::from(self.rng.below(1000))))
        {
            self.objects.get_mut(new).quantity = 1;
        }
        match self.objects.get(new).class {
            TOOL_CLASS => {
                let n = self.objects.get_mut(new);
                if n.kind == MAGIC_LAMP {
                    n.kind = OIL_LAMP;
                    n.age = 1500;
                } else if n.kind == MAGIC_MARKER {
                    n.recharge_count = 1;
                }
            }
            WAND_CLASS => {
                while matches!(self.objects.get(new).kind, WAN_WISHING | WAN_POLYMORPH) {
                    let object_type =
                        self.catalog
                            .random_type_in_range(&mut self.rng, WAN_LIGHT, WAN_LIGHTNING);
                    self.objects.get_mut(new).kind = object_type;
                }
                if i32::from(self.objects.get(new).recharge_count) < self.rng.below(7) {
                    self.objects.get_mut(new).recharge_count += 1;
                }
            }
            POTION_CLASS => {
                while self.objects.get(new).kind == POT_POLYMORPH {
                    let object_type = self.catalog.random_type_in_range(
                        &mut self.rng,
                        POT_GAIN_ABILITY,
                        POT_WATER,
                    );
                    self.objects.get_mut(new).kind = object_type;
                }
                const MAX_OIL_IN_FLASK: i64 = 400;
                let moves = self.clock.moves;
                let n = self.objects.get_mut(new);
                if n.kind == POT_OIL {
                    n.age = if o.kind == POT_OIL {
                        o.age
                    } else {
                        MAX_OIL_IN_FLASK
                    };
                } else if o.kind == POT_OIL {
                    if n.age == o.age {
                        n.age = moves;
                    }
                    if o.age < MAX_OIL_IN_FLASK {
                        // C `odiluted`
                        n.erosion = 1;
                    }
                }
            }
            SPBOOK_CLASS => {
                while self.objects.get(new).kind == SPE_POLYMORPH {
                    let first =
                        ObjectTypeId(self.catalog.object_types.bases[SPBOOK_CLASS as usize] as i16);
                    let object_type =
                        self.catalog
                            .random_type_in_range(&mut self.rng, first, SPE_BLANK_PAPER);
                    self.objects.get_mut(new).kind = object_type;
                }
                let n = self.objects.get_mut(new);
                if n.kind != SPE_BLANK_PAPER && n.kind != SPE_NOVEL {
                    // C `spestudied`
                    n.use_count = o.use_count + 1;
                    const MAX_SPELL_STUDY: i32 = 3;
                    if n.use_count > MAX_SPELL_STUDY {
                        n.kind = SPE_BLANK_PAPER;
                        let studied = n.use_count;
                        let studied = self.rng.below(studied);
                        self.objects.get_mut(new).use_count = studied;
                    }
                }
            }
            GEM_CLASS => {
                let quantity = self.objects.get(new).quantity;
                let mineral = |g: &Game, object_type: ObjectTypeId| {
                    g.catalog.object_types.types[object_type.index()].material == MINERAL
                };
                if quantity > i64::from(self.rng.roll(4))
                    && mineral(self, o.kind)
                    && !mineral(self, self.objects.get(new).kind)
                {
                    let n = self.objects.get_mut(new);
                    n.kind = ROCK;
                    n.quantity /= 2;
                }
            }
            _ => {}
        }
        let weight = self.objects.weight(&self.catalog, new) as u32;
        self.objects.get_mut(new).weight = weight;
        let old_worn_mask = o.worn_mask & !(W_ART | W_ARTI);
        self.replace_object(object, new);
        let mut result = Some(new);
        if carried {
            self.remove_from_inventory_core(object);
            self.note_special_item_gained(new);
            self.note_item_now_carried(new);
            if !old_worn_mask.is_empty() {
                result = self.wear_polymorphed(object, new, old_worn_mask);
            }
        } else if o.location == OBJ_FLOOR {
            let (x, y) = (o.position.x, o.position.y);
            let new_type = self.objects.get(new).kind;
            if o.kind == BOULDER && new_type != BOULDER {
                if self.does_block(x, y) == 0 {
                    self.display.unblock_point(x, y);
                }
            } else if o.kind != BOULDER && new_type == BOULDER && self.does_block(x, y) != 0 {
                self.display.block_point(x, y);
            }
        }
        self.shopkeeper_resents_change(object, result);
        self.destroy_object(object);
        result
    }

    /// A shopkeeper sees that `object`, perhaps theirs, has turned into `new`,
    /// if that is still there.
    /// C: zap.c:poly_obj()
    fn shopkeeper_resents_change(&mut self, object: ObjectId, new: Option<ObjectId>) {
        let o = self.objects.get(object);
        let (unpaid, no_charge, contents) = (o.unpaid, o.no_charge, o.contents);
        if !new.is_some_and(|new| !self.objects.carried(new)) && !unpaid {
            return;
        }
        let Some((x, y)) = new.and_then(|new| self.contained_location(new)) else {
            return;
        };
        if !self.is_costly_spot(x, y) {
            return;
        }
        let Some(shopkeeper) = self.shopkeeper_of(self.level.shop_room_at(x, y)) else {
            return;
        };
        let owned = !no_charge
            || (contents.is_some() && self.contents_price(object, shopkeeper, false, false) != 0);
        if !owned || !self.in_own_shop(shopkeeper) {
            return;
        }
        let name = self.shopkeeper_name_upper(shopkeeper);
        let m = self.monsters.get(shopkeeper);
        if !m.peaceful {
            self.message_no_repeat(&format!("{name} is furious!"));
            return;
        }
        let hero = self.hero.position;
        let rooms = |g: &Self, x: i16, y: i16| g.level.in_rooms(x, y, None).first().copied();
        if self.hero.shops[0] != 0
            && rooms(self, hero.x, hero.y) == rooms(self, m.position.x, m.position.y)
            && !self.is_costly_spot(hero.x, hero.y)
        {
            self.anger_shopkeeper(shopkeeper);
        } else {
            self.print_message(&format!("{name} gets angry!"));
            self.shopkeeper_pursues(shopkeeper);
        }
    }

    /// Worn `object` has turned into `new`, which the hero now wears if it
    /// goes in the same place: what it is, unless it is gone.
    /// C: zap.c:poly_obj()
    fn wear_polymorphed(
        &mut self,
        object: ObjectId,
        new: ObjectId,
        old_worn_mask: WornSlots,
    ) -> Option<ObjectId> {
        let was_two_handed = self.objects.bimanual(&self.catalog, object);
        let was_two_weapon = self.hero.two_weapon;
        let new_worn_mask = if old_worn_mask.intersects(W_WEP | W_SWAPWEP | W_QUIVER) {
            old_worn_mask
        } else {
            self.objects.wear_slot(&self.catalog, new) & old_worn_mask
        };
        self.remove_worn_item_or_chain(object, true);
        if new_worn_mask.contains(W_WEP) {
            if was_two_handed
                || !self.objects.bimanual(&self.catalog, new)
                || self.hero_extras.worn.shield.is_none()
            {
                self.set_weapon(Some(new));
            }
            if was_two_weapon
                && self
                    .hero_extras
                    .worn
                    .weapon
                    .is_some_and(|w| !self.objects.bimanual(&self.catalog, w))
            {
                self.set_two_weapon(true);
            }
        } else if new_worn_mask.contains(W_SWAPWEP) {
            if was_two_handed || !self.objects.bimanual(&self.catalog, new) {
                self.set_swap_weapon(Some(new));
            }
            if was_two_weapon && self.hero_extras.worn.swap_weapon.is_some() {
                self.set_two_weapon(true);
            }
        } else if new_worn_mask.contains(W_QUIVER) {
            self.set_quiver(Some(new));
        } else if !new_worn_mask.is_empty() {
            self.set_worn(Some(new), new_worn_mask);
            self.set_wear(new);
            if !self.objects.get(new).worn_mask.intersects(new_worn_mask) {
                return None;
            }
        }
        Some(new)
    }

    /// `new` takes `object`'s place.
    /// C: mkobj.c:replace_object()
    fn replace_object(&mut self, object: ObjectId, new: ObjectId) {
        let o = self.objects.get(object);
        let (where_, object_count, next_here) = (o.location, o.next, o.next_here);
        let (x, y) = (o.position.x, o.position.y);
        let n = self.objects.get_mut(new);
        n.location = where_;
        n.next = object_count;
        self.objects.get_mut(object).next = Some(new);
        if where_ == OBJ_INVENT {
            let mut head = self.hero_extras.inventory;
            self.objects.extract_from_chain(object, &mut head);
            self.hero_extras.inventory = head;
        } else if let Some(carrier) = self.objects.get(object).carrier
            && where_ == crate::object::OBJ_MINVENT
        {
            self.objects.get_mut(new).carrier = Some(carrier);
            let mut head = self.monsters.get(carrier).inventory;
            self.objects.extract_from_chain(object, &mut head);
            self.monsters.get_mut(carrier).inventory = head;
        } else {
            let n = self.objects.get_mut(new);
            n.next_here = next_here;
            n.position.x = x;
            n.position.y = y;
            self.objects.get_mut(object).next_here = Some(new);
            let mut head = self.level.floor_objects;
            self.objects.extract_from_chain(object, &mut head);
            self.level.floor_objects = head;
            let index = crate::dungeon::level::cell_index(x, y);
            let mut head = self.level.objects_at[index];
            self.objects.extract_next_here(object, &mut head);
            self.level.objects_at[index] = head;
        }
    }

    /// Statue or figurine `object` comes to life by magic, or a statue turns
    /// into a corpse: 1 if it does anything.
    /// C: zap.c:stone_to_flesh_obj()
    fn stone_comes_to_life(&mut self, object: ObjectId) -> i32 {
        let Some((x, y)) = self.object_location(object) else {
            return 0;
        };
        let o = self.objects.get(object);
        let species = Species(o.corpse_species as i16);
        let golem = self.catalog.monster_types[species.index()].is_golem();
        let turns_to_flesh = golem && species != PM_FLESH_GOLEM;
        let born = if o.kind == STATUE {
            // This forces all golems to become flesh golems.
            self.animate_statue(
                object,
                Coord { x, y },
                crate::dungeon::statue_traps::AnimationCause::Spell,
            )
            .ok()
        } else {
            let form = if turns_to_flesh {
                PM_FLESH_GOLEM
            } else {
                species
            };
            let born = self.make_monster(Some(form), Coord { x, y }, NO_MINVENT | MM_NOMSG);
            if let Some(born) = born {
                let o = self.objects.get(object);
                let (timed, carried) = (o.timer_count != 0, self.objects.carried(object));
                let owned = if carried { o.unpaid } else { !o.no_charge };
                if owned && self.is_costly_spot(x, y) {
                    let shopkeeper = self.shopkeeper_of(self.level.shop_room_at(x, y));
                    let peaceful = shopkeeper.is_some_and(|s| self.monsters.get(s).peaceful);
                    self.steal_from_shop(object, x, y, peaceful, false);
                }
                if timed {
                    self.object_stop_timers(object);
                }
                if carried {
                    self.use_up(object);
                } else {
                    self.destroy_object(object);
                }
                let m = self.monsters.get(born);
                if self
                    .display
                    .vision
                    .can_see_location(m.position.x, m.position.y)
                {
                    let how = if turns_to_flesh {
                        "turns to flesh and "
                    } else {
                        ""
                    };
                    self.print_message_the(&format!("figurine {how}animates!"));
                }
            }
            born
        };
        if born.is_some() {
            return 1;
        }
        let flags = self.catalog.monster_types[species.index()].generation_flags;
        if flags.intersects(G_NOCORPSE | G_UNIQ) {
            return 0; // Didn't revive but can't leave corpse either.
        }
        // Unlikely to get here; drop statue's contents.
        for item in self.objects.object_chain(self.objects.get(object).contents) {
            // Make stone-to-flesh miss it.
            self.objects.get_mut(item).bypass = true;
            self.context.action.bypasses = true;
            self.extract_object(item);
            self.place_object(item, x, y);
        }
        self.polymorph_object(object, CORPSE);
        1
    }

    /// Stone `object` turns to flesh: 1 if it does.
    /// C: zap.c:stone_to_flesh_obj()
    fn stone_to_flesh_object(&mut self, object: ObjectId) -> i32 {
        let o = self.objects.get(object);
        let object_type = o.kind;
        let object_class = self.catalog.object_types.types[object_type.index()];
        if !matches!(object_class.material, MINERAL | GEMSTONE)
            || self
                .objects
                .object_resists(&self.catalog, &mut self.rng, object, 2, 98)
        {
            return 0;
        }
        let position = self.object_location(object);
        let id = match object_class.class {
            ROCK_CLASS | TOOL_CLASS => match object_type {
                BOULDER => ENORMOUS_MEATBALL,
                STATUE | FIGURINE => {
                    let species = self.objects.get(object).corpse_species;
                    let monster_type = &self.catalog.monster_types[species as usize];
                    // Don't animate monsters that aren't flesh.
                    if monster_type.is_golem() || !monster_type.vegetarian() {
                        return self.stone_comes_to_life(object);
                    }
                    MEATBALL
                }
                _ => return 0,
            },
            RING_CLASS => MEAT_RING,
            WAND_CLASS => MEAT_STICK,
            GEM_CLASS => MEATBALL,
            _ => return 0,
        };
        self.polymorph_object(object, id);
        let herbivore = self.hero_extras.role.species == PM_MONK
            || self.hero.conduct.unvegetarian == 0
            || !self.creature_type(Creature::Hero).carnivorous();
        self.message_no_repeat(if herbivore {
            "You smell the odor of meat."
        } else {
            "You smell a delicious smell."
        });
        if let Some((x, y)) = position {
            self.update_location(x, y);
        }
        1
    }
}

impl ObjectStore {
    /// Whether polymorphing `object` destroys it.
    /// C: zap.c:obj_shudders()
    fn object_shudders(&self, context: &Context, rng: &mut GameRng, object: ObjectId) -> bool {
        let o = self.get(object);
        if context.action.bypasses && o.bypass {
            return false;
        }
        let mut odds = if o.class == WAND_CLASS || o.cursed {
            3
        } else if o.blessed {
            12
        } else {
            8
        };
        if o.quantity > 4 {
            odds /= 2;
        }
        rng.below(odds) == 0
    }

    /// Where `object` can be worn; C `W_*`.
    /// C: worn.c:wearslot()
    fn wear_slot(&self, catalog: &Catalog, object: ObjectId) -> WornSlots {
        let o = self.get(object);
        let object_class = &catalog.object_types.types[o.kind.index()];
        match o.class {
            AMULET_CLASS => W_AMUL,
            RING_CLASS => W_RING,
            ARMOR_CLASS => match object_class.subtype {
                ARM_SUIT => W_ARM,
                ARM_SHIELD => W_ARMS,
                ARM_HELM => W_ARMH,
                ARM_GLOVES => W_ARMG,
                ARM_BOOTS => W_ARMF,
                ARM_CLOAK => W_ARMC,
                ARM_SHIRT => W_ARMU,
                _ => WornSlots::empty(),
            },
            TOOL_CLASS if matches!(o.kind, BLINDFOLD | TOWEL | LENSES) => W_TOOL,
            FOOD_CLASS if o.kind == MEAT_RING => W_RING,
            // C also tells what can be wielded and quivered, which its
            // callers handle themselves.
            _ => WornSlots::empty(),
        }
    }
}
