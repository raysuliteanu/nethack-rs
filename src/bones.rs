//! What the hero leaves on the level they died on: their things, perhaps a
//! ghost, and a grave. Writing the bones file itself is Phase 10.5, and with
//! it C's changes to the level that only the file shows.
//!
//! C: bones.c
//! C: end.c

use crate::game::{Game, MonsterId, ObjectId};
use crate::level::{Coord, ROOM_OFFSET, RoomKind, Terrain};
use crate::tables::ids::*;

/// `Hero::rises_as` when the body is gone, so that there is no corpse.
/// C: NON_PM - 2
pub const LEAVES_NO_CORPSE: i16 = NON_PM - 2;

/// `Hero::rises_as` when the body is a statue.
/// C: LEAVESTATUE
pub const LEAVES_STATUE: i16 = NON_PM - 1;

impl Game {
    /// Puts down a boulder that was rolling when the hero died.
    /// C: trap.c:launch_in_progress()
    /// C: trap.c:force_launch_placement()
    pub(crate) fn place_rolling_boulder(&mut self) {
        if let Some((boulder, at)) = self.loop_state.rolling_boulder.take() {
            self.objects.get_mut(boulder).trapped = false;
            self.place_object(boulder, at.x, at.y);
        }
    }

    /// Priests away from their temple's level leave.
    /// C: priest.c:clearpriests()
    pub(crate) fn dismiss_foreign_priests(&mut self) {
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if !m.is_dead()
                && m.is_priest
                && m.extensions
                    .as_ref()
                    .and_then(|e| e.priest.as_ref())
                    .is_some_and(|p| p.shrine_level != self.hero.level)
            {
                self.remove_monster(monster);
            }
        }
    }

    /// The hero's leashes and pets are let go.
    /// C: apply.c:unleash_all()
    pub(crate) fn unleash_all(&mut self) {
        for object in self.objects.object_chain(self.inventory) {
            let o = self.objects.get_mut(object);
            if o.kind == LEASH {
                o.corpse_species = 0; // No longer on a leash.
            }
        }
        for monster in self.monsters.monster_chain(self.level.monsters) {
            self.monsters.get_mut(monster).leashed = false;
        }
    }

    /// The shopkeeper who takes the dead hero's things gets them.
    /// C: shk.c:finish_paybill()
    pub(crate) fn finish_settling_debts(&mut self) {
        let hero = self.hero.position;
        let (shopkeeper, at) = match self.loop_state.repossessor {
            Some((shopkeeper, at)) => (Some(shopkeeper), at),
            None => (None, hero),
        };
        // Normally done by savebones(), but that's too late in this case.
        self.unleash_all();
        if let Some(shopkeeper) = shopkeeper {
            let money = self.money_count();
            if money != 0 {
                self.pay_monster(shopkeeper, money);
            }
        }
        // Transfer rest of the character's inventory to the shop floor.
        self.drop_upon_death(None, None, at.x, at.y);
    }

    /// `object` goes to a monster next to (`x`, `y`) that likes such things, or
    /// else lies there.
    /// C: bones.c:give_to_nearby_mon()
    fn give_to_nearby_monster(&mut self, object: ObjectId, x: i16, y: i16) {
        let mut selected = None;
        let mut count = 0;
        for near_x in x - 1..=x + 1 {
            for near_y in y - 1..=y + 1 {
                if !crate::teleport::is_on_map(near_x, near_y) || self.hero_at(near_x, near_y) {
                    continue;
                }
                let Some(monster) = self.monster_at_position(near_x, near_y) else {
                    continue;
                };
                // This doesn't do any checks on otmp's class or the like.
                let t = self.monster_type_of(monster);
                if t.likes_gold() || t.likes_gems() || t.likes_objects() || t.likes_magic() {
                    count += 1;
                    if self.rng.below(count) == 0 {
                        selected = Some(monster);
                    }
                }
            }
        }
        match selected {
            Some(monster) if self.monster_can_carry(monster, object) != 0 => {
                self.add_to_monster_inventory(monster, object);
            }
            _ => self.place_object(object, x, y),
        }
    }

    /// The dead hero's things go to `monster`, which the hero became, or are
    /// left at (`x`, `y`), in `container` if any; most are cursed.
    /// C: bones.c:drop_upon_death()
    fn drop_upon_death(
        &mut self,
        monster: Option<MonsterId>,
        container: Option<ObjectId>,
        x: i16,
        y: i16,
    ) {
        // Not all that silly (dual wielding).
        self.hero.two_weapon = false;
        while let Some(object) = self.inventory {
            self.extract_object(object);
            // When turning into green slime, all gear remains held; other
            // types "arise from the dead" and do aggressively "let go".
            if monster.is_none_or(|m| self.monster_type_of(m).is_undead()) {
                self.object_no_longer_held(object);
            }
            if self.artifact_light(object) && self.objects.get(object).lit {
                self.end_burn(object, true); // Smother in statue.
            }
            self.objects.get_mut(object).worn_mask = 0;
            if self.rng.below(5) != 0 {
                self.curse(object);
            }
            if let Some(monster) = monster {
                self.add_to_monster_inventory(monster, object);
            } else if let Some(container) = container {
                self.add_to_container(container, object);
            } else if self.rng.below(8) == 0 {
                self.give_to_nearby_monster(object, x, y);
            } else {
                self.place_object(object, x, y);
            }
        }
    }

    /// The dead hero's corpse, under a gravestone that tells `story`.
    /// C: end.c:really_done()
    /// C: mkobj.c:mk_named_object()
    pub(crate) fn bury_hero(&mut self, story: &str) -> Option<ObjectId> {
        let species = if self.hero_polymorphed() {
            self.hero.current_species
        } else {
            self.race.species
        };
        if self.hero.rises_as != NON_PM
            || u16::from(self.monster_vitals[self.hero.current_species as usize].flags) & G_NOCORPSE
                != 0
        {
            return None;
        }
        let Coord { x, y } = self.hero.position;
        let was_grave = self.terrain_at(x, y) == Terrain::Grave;
        let corpse = self.make_corpse_or_statue(CORPSE, Some(species), x, y, CORPSTAT_INIT);
        let name = self.player_name.clone();
        let corpse = self.name_object(corpse, &name, 0);
        self.make_grave(x, y, Some(&format!("{name}, {story}")));
        if self.terrain_at(x, y) == Terrain::Grave && !was_grave {
            // Corpse isn't buried.
            self.level
                .cell_mut(Coord { x, y })
                .expect("on the map")
                .door_flags = 1; // The grave is empty.
        }
        Some(corpse)
    }

    /// Makes Oracle `oracle` peaceful and puts her back in Delphi, if the hero
    /// died on her level; false elsewhere.
    /// C: bones.c:fixuporacle()
    fn fix_up_oracle(&mut self, oracle: MonsterId) -> bool {
        // Oracle doesn't move, but knight's joust or monk's staggering blow
        // could push her onto a hole in the floor; at present, traps don't
        // activate in such situation hence she won't fall to another level;
        // however, that could change so be prepared to cope with such things.
        if !self.topology.is_named(self.hero.level, "oracle") {
            return false;
        }
        self.monsters.get_mut(oracle).peaceful = true;
        let room_of = |g: &Game| {
            let m = g.monsters.get(oracle);
            let room = g.level.cell(Coord { x: m.x, y: m.y }).expect("on the map");
            usize::from(room.room_no).checked_sub(usize::from(ROOM_OFFSET))
        };
        let delphi = RoomKind::Delphi;
        let current = room_of(self);
        if current.is_some_and(|r| self.level.rooms.get(r).is_some_and(|r| r.kind == delphi)) {
            return true; // No fixup needed.
        }
        // The Oracle isn't in DELPHI room. Either hero entered her chamber and
        // got the one-time welcome message, converting it into an ordinary
        // room, or she got teleported out, or both. Try to put her back inside
        // her room, if necessary, and restore its type.
        let Some(home) =
            (0..self.level.rooms.len()).find(|&r| self.level.rooms[r].original_kind == delphi)
        else {
            return true;
        };
        if current != Some(home) {
            let room = &self.level.rooms[home];
            let (x, y) = (
                (room.low_x + room.high_x) / 2,
                (room.low_y + room.high_y) / 2,
            );
            let species = self.monsters.get(oracle).species;
            if let Some(c) = self.nearby_position(x, y, species) {
                self.relocate_monster_to(oracle, c.x, c.y);
            }
        }
        if room_of(self) == Some(home) {
            self.level.rooms[home].kind = delphi;
        }
        true
    }

    /// Leaves the level as the dead hero's bones, `corpse` and all.
    /// C: bones.c:savebones()
    /// C: bones.c:remove_mon_from_bones()
    /// C: mkobj.c:obj_attach_mid()
    pub(crate) fn leave_bones(&mut self, corpse: Option<ObjectId>) {
        self.clear_bypasses();
        // C goes no further if there are bones for this level; the port has no
        // bones files yet, like an empty playground.
        self.unleash_all();
        if self.worn.ball.is_some() {
            self.unpunish();
        }
        if self.hero.steed.is_some() {
            self.dismount(crate::monster_death::DismountReason::Bones);
        }
        // In case these characters are not in their home bases.
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if m.is_dead() {
                continue;
            }
            let t = self.monster_type_of(monster);
            if m.is_wizard
                || m.species == PM_MEDUSA
                || t.sound == MS_NEMESIS
                || t.sound == MS_LEADER
                || m.species == PM_VLAD_THE_IMPALER
                || m.shapeshifter_species == PM_VLAD_THE_IMPALER
                || (m.species == PM_ORACLE && !self.fix_up_oracle(monster))
            {
                self.remove_monster(monster);
            }
        }
        self.free_dead_monsters();
        let Coord { x, y } = self.hero.position;
        let name = self.player_name.clone();
        let rises_as = self.hero.rises_as;
        let monster = if (LOW_PM..NUMMONS).contains(&rises_as) {
            // Give possessions to the monster.
            self.making_level = true; // Use <u.ux,u.uy> as-is.
            let monster = self.make_monster(Some(rises_as), x, y, NO_MINVENT);
            self.making_level = false;
            let Some(monster) = monster else {
                // Arise-type might have been genocided.
                self.drop_upon_death(None, None, x, y);
                self.hero.rises_as = NON_PM; // In case caller cares.
                return;
            };
            self.give_hero_resistances(monster);
            self.name_monster(monster, &name);
            self.update_location(x, y);
            // Turning into slime isn't rising--keep hold of the inventory.
            self.drop_upon_death(Some(monster), None, x, y);
            // `monster` may now be wearing a mummy wrapping.
            if self.monster_type_of(monster).symbol == S_MUMMY
                && self.monster_carries(monster, MUMMY_WRAPPING).is_none()
            {
                self.give_monster_object(monster, MUMMY_WRAPPING);
            }
            self.monster_wear(monster, true);
            monster
        } else if rises_as == LEAVES_STATUE {
            // Embed possessions in the statue.
            let species = self.hero.current_species;
            let statue = self.make_corpse_or_statue(STATUE, Some(species), x, y, 0);
            let statue = self.name_object(statue, &name, 0);
            self.drop_upon_death(None, Some(statue), x, y);
            return;
        } else {
            // Drop everything.
            self.drop_upon_death(None, None, x, y);
            // Trick makemon() into allowing monster creation on your location.
            self.making_level = true;
            let ghost = self.make_monster(Some(PM_GHOST), x, y, MM_NONAME);
            self.making_level = false;
            let Some(ghost) = ghost else { return };
            self.name_monster(ghost, &name);
            if let Some(corpse) = corpse {
                let id = self.monsters.get(ghost).id;
                self.objects
                    .get_mut(corpse)
                    .extensions
                    .get_or_insert_default()
                    .monster_id = id;
            }
            ghost
        };
        let m = self.monsters.get_mut(monster);
        m.level = (self.hero.experience_level.max(1)) as u8;
        m.hit_points = self.hero.max_hit_points;
        m.max_hit_points = self.hero.max_hit_points;
        m.female = self.flags.female;
        m.sleeping = true;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let carried = self.monsters.get(monster).inventory;
            self.forget_objects(carried);
        }
        self.forget_objects(self.level.floor_objects);
        self.forget_objects(self.level.buried_objects);
    }

    /// Makes the things of the chain from `head` new to the next hero, and
    /// those that must be unique ordinary.
    /// C: bones.c:resetobjs(), as when saving
    fn forget_objects(&mut self, head: Option<ObjectId>) {
        for object in self.objects.object_chain(head) {
            self.forget_objects(self.objects.get(object).contents);
            if self.objects.get(object).in_use {
                self.extract_object(object);
                self.objects.remove(object);
                continue;
            }
            let uses_known = {
                let kind = self.objects.get(object).kind as usize;
                self.object_types.types[kind].uses_known
            };
            let o = self.objects.get_mut(object);
            if uses_known {
                o.known = false;
            }
            (o.description_known, o.buc_known) = (false, false);
            (o.erosion_proof_known, o.lock_known) = (false, false);
            (o.contents_known, o.trap_known) = (false, false);
            (o.inventory_letter, o.no_charge) = (0, false);
            // Strip names that the hero gave.
            let keeps_name = o.artifact != 0
                || matches!(o.kind, STATUE | SPE_NOVEL)
                || (o.kind == CORPSE && o.corpse_species >= i32::from(SPECIAL_PM));
            if !keeps_name && let Some(x) = o.extensions.as_mut() {
                x.name = None;
            }
            self.make_ordinary(object);
        }
    }

    /// C: bones.c:resetobjs(), as when saving
    fn make_ordinary(&mut self, object: ObjectId) {
        let o = self.objects.get_mut(object);
        match o.kind {
            EGG => o.special = 0, // Not "laid by you" in next game.
            TIN => {
                // Make tins of unique monster's meat be empty.
                let species = o.corpse_species;
                if usize::try_from(species)
                    .is_ok_and(|s| self.monster_types[s].unique_corpse_statue())
                {
                    self.objects.get_mut(object).corpse_species = i32::from(NON_PM);
                }
            }
            CORPSE | STATUE => {
                let species = o.corpse_species as i16;
                let remembers = o.extensions.as_ref().is_some_and(|x| x.monster.is_some());
                let other =
                    crate::revival::revives_as_other(&self.monster_types, species, false, false);
                if let Some(other) = other.filter(|_| remembers) {
                    let o = self.objects.get_mut(object);
                    let corpse = o.kind == CORPSE;
                    if let Some(x) = o.extensions.as_mut() {
                        x.monster = None;
                    }
                    if corpse && other == PM_DOPPELGANGER {
                        self.set_corpse_species(object, i32::from(other));
                    }
                }
            }
            AMULET_OF_YENDOR => {
                o.kind = FAKE_AMULET_OF_YENDOR;
                self.curse(object);
            }
            CANDELABRUM_OF_INVOCATION => {
                if o.lit {
                    self.end_burn(object, true);
                }
                let o = self.objects.get_mut(object);
                o.kind = WAX_CANDLE;
                o.age = 50; // Assume used.
                if o.special > 0 {
                    o.quantity = i64::from(o.special);
                }
                o.special = 0;
                let weight = self.weight(object);
                self.objects.get_mut(object).weight = weight as _;
                self.curse(object);
            }
            BELL_OF_OPENING => {
                o.kind = BELL;
                self.curse(object);
            }
            SPE_BOOK_OF_THE_DEAD => {
                o.kind = SPE_BLANK_PAPER;
                self.curse(object);
            }
            _ => {}
        }
    }
}
