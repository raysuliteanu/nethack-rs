// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from weapon.c, light.c, wield.c and
// mondata.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Dean Luick, 1994
// Copyright (c) Robert Patrick Rankin, 2009.
// NetHack may be freely redistributed.  See license for details.

//! Which weapons monsters choose, and how they wield them (`weapon.c`).
//!
//! C: weapon.c

use crate::game::Catalog;
use crate::game::HeroExtras;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::body_parts::HAND;
use crate::monster::movement::{
    NEED_AXE, NEED_HTH_WEAPON, NEED_PICK_AXE, NEED_PICK_OR_AXE, NEED_RANGED_WEAPON, NEED_WEAPON,
    NO_WEAPON_WANTED,
};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use nethack_data::support::util::distance_squared;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SkillKind;
use nethack_data::tables::ids::*;

/// What monsters throw or shoot, best first.
/// C: rwep[]
const RANGED_WEAPONS: [ObjectTypeId; 24] = [
    DWARVISH_SPEAR,
    SILVER_SPEAR,
    ELVEN_SPEAR,
    SPEAR,
    ORCISH_SPEAR,
    JAVELIN,
    SHURIKEN,
    YA,
    SILVER_ARROW,
    ELVEN_ARROW,
    ARROW,
    ORCISH_ARROW,
    CROSSBOW_BOLT,
    SILVER_DAGGER,
    ELVEN_DAGGER,
    DAGGER,
    ORCISH_DAGGER,
    KNIFE,
    FLINT,
    ROCK,
    LOADSTONE,
    LUCKSTONE,
    DART,
    CREAM_PIE,
];

/// C: pwep[]
const POLEARMS: [ObjectTypeId; 13] = [
    HALBERD,
    BARDICHE,
    SPETUM,
    BILL_GUISARME,
    VOULGE,
    RANSEUR,
    GUISARME,
    GLAIVE,
    LUCERN_HAMMER,
    BEC_DE_CORBIN,
    FAUCHARD,
    PARTISAN,
    LANCE,
];

/// What monsters wield to fight hand to hand, best first.
/// C: hwep[]
const MELEE_WEAPONS: [ObjectTypeId; 45] = [
    CORPSE, // Cockatrice corpse.
    TSURUGI,
    RUNESWORD,
    DWARVISH_MATTOCK,
    TWO_HANDED_SWORD,
    BATTLE_AXE,
    KATANA,
    UNICORN_HORN,
    CRYSKNIFE,
    TRIDENT,
    LONG_SWORD,
    ELVEN_BROADSWORD,
    BROADSWORD,
    SCIMITAR,
    SILVER_SABER,
    MORNING_STAR,
    ELVEN_SHORT_SWORD,
    DWARVISH_SHORT_SWORD,
    SHORT_SWORD,
    ORCISH_SHORT_SWORD,
    SILVER_MACE,
    MACE,
    AXE,
    DWARVISH_SPEAR,
    SILVER_SPEAR,
    ELVEN_SPEAR,
    SPEAR,
    ORCISH_SPEAR,
    FLAIL,
    BULLWHIP,
    QUARTERSTAFF,
    JAVELIN,
    AKLYS,
    CLUB,
    PICK_AXE,
    RUBBER_HOSE,
    WAR_HAMMER,
    SILVER_DAGGER,
    ELVEN_DAGGER,
    DAGGER,
    ORCISH_DAGGER,
    ATHAME,
    SCALPEL,
    KNIFE,
    WORM_TOOTH,
];

/// A weapon that comes back when thrown.
/// C: struct throw_and_return_weapon
#[derive(Clone, Copy, Debug)]
pub(crate) struct ReturningWeapon {
    /// C: otyp
    pub(crate) kind: ObjectTypeId,
    /// How far it goes, squared.
    pub(crate) range: i32,
    pub(crate) tethered: bool,
}

/// C: arwep[]
const RETURNING_WEAPONS: [ReturningWeapon; 1] = [ReturningWeapon {
    kind: AKLYS,
    range: (BOLT_LIM / 2) * (BOLT_LIM / 2),
    tethered: true,
}];

/// What a monster shoots or throws with.
/// C: gp.propellor
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Propellor {
    /// It needs a launcher that it lacks.
    Missing,
    /// C: &pseudoobj[pseudo_hands]
    Hands,
    Object(ObjectId),
}

impl Game {
    /// The first object of type `kind` that monster `monster` can use.
    /// C: weapon.c:oselect()
    fn select_monster_object(
        &mut self,
        monster: MonsterId,
        kind: ObjectTypeId,
    ) -> Option<ObjectId> {
        let inventory = self.monsters.get(monster).inventory;
        for id in self.objects.object_chain(inventory) {
            let o = self.objects.get(id);
            if o.kind != kind {
                continue;
            }
            // Never select non-cockatrice corpses or eggs.
            if matches!(kind, CORPSE | EGG)
                && (o.corpse_species == i32::from(NON_PM.0)
                    || !self.catalog.monster_types[o.corpse_species as usize].touch_petrifies())
            {
                continue;
            }
            if self.can_touch_safely(monster, id) {
                return Some(id);
            }
        }
        None
    }

    /// What monster `monster` would throw or shoot, and what with.
    /// C: weapon.c:select_rwep()
    fn select_ranged_weapon_and_launcher(
        &mut self,
        monster: MonsterId,
    ) -> (Option<ObjectId>, Propellor) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        // Cockatrice egg.
        if let Some(egg) = self.select_monster_object(monster, EGG) {
            return (Some(egg), Propellor::Hands);
        }
        // Pies are the first choice for Kops.
        if t.symbol == S_KOP
            && let Some(pie) = self.select_monster_object(monster, CREAM_PIE)
        {
            return (Some(pie), Propellor::Hands);
        }
        // Boulders for giants.
        if t.throws_rocks()
            && let Some(boulder) = self.select_monster_object(monster, BOULDER)
        {
            return (Some(boulder), Propellor::Hands);
        }
        let m = self.monsters.get(monster).clone();
        let wielded = m.weapon;
        let welded = wielded.is_some_and(|w| self.objects.is_welded_to_monster(&self.catalog, w));
        let only_wielded = welded && m.weapon_check == NO_WEAPON_WANTED;
        let distance = distance_squared(m.position, m.believed_hero_position);
        let in_view = self.display.vision.could_see(m.position.x, m.position.y);
        let free_hands = !m.worn_mask.contains(W_ARMS);
        // Select polearms first; they do more damage and aren't expendable.
        // But don't pick one if monster's weapon is welded, because then
        // we'd never have a chance to throw non-wielding missiles.
        if distance <= 13 && in_view {
            if let Some(w) = wielded
                && ArtifactNumber(self.objects.get(w).artifact as i16) == ART_SNICKERSNEE
            {
                return (Some(w), Propellor::Object(w));
            }
            for kind in POLEARMS {
                // Only strong monsters can wield big (esp. long) weapons.
                // Big weapon is basically the same as bimanual. All monsters
                // can wield the remaining weapons.
                if self.monsters.can_handle_weapon_kind(
                    &self.catalog,
                    monster,
                    kind,
                    t.is_strong() && free_hands,
                ) && let Some(o) = self.select_monster_object(monster, kind)
                    && (wielded == Some(o) || !only_wielded)
                {
                    return (Some(o), Propellor::Object(o));
                }
            }
        }
        // Next, throw-and-return weapons.
        for weapon in RETURNING_WEAPONS {
            if !t.mindless()
                && !t.is_animal()
                && !only_wielded
                && distance <= weapon.range
                && in_view
                && self.monsters.can_handle_weapon_kind(
                    &self.catalog,
                    monster,
                    weapon.kind,
                    free_hands,
                )
                && let Some(o) = self.select_monster_object(monster, weapon.kind)
            {
                return (Some(o), Propellor::Object(o));
            }
        }
        // Use whatever else the monster has.
        let mut propellor = Propellor::Hands;
        for kind in RANGED_WEAPONS {
            // Shooting gems from slings; this goes just before the darts.
            // (Shooting rocks is already handled via the rwep[] ordering.)
            if kind == DART
                && !t.likes_gems()
                && let Some(sling) = self.monsters.monster_carries(&self.objects, monster, SLING)
            {
                let gem = self
                    .objects
                    .object_chain(m.inventory)
                    .into_iter()
                    .find(|&o| {
                        let o = self.objects.get(o);
                        o.class == GEM_CLASS && (o.kind != LOADSTONE || !o.cursed)
                    });
                if gem.is_some() {
                    return (gem, Propellor::Object(sling));
                }
            }
            // KMH -- belongs here so daggers (and orcish daggers) work.
            propellor = Propellor::Hands;
            let skill = i32::from(self.catalog.object_types.types[kind.index()].subtype);
            if skill < 0 {
                let launchers: &[ObjectTypeId] = match SkillKind((-skill) as i8) {
                    P_BOW => &[YUMI, ELVEN_BOW, BOW, ORCISH_BOW],
                    P_SLING => &[SLING],
                    P_CROSSBOW => &[CROSSBOW],
                    _ => &[],
                };
                if !launchers.is_empty() {
                    propellor = launchers
                        .iter()
                        .find_map(|&l| self.select_monster_object(monster, l))
                        .map_or(Propellor::Missing, Propellor::Object);
                }
                if let Some(w) = wielded
                    && welded
                    && propellor != Propellor::Object(w)
                    && m.weapon_check == NO_WEAPON_WANTED
                {
                    propellor = Propellor::Missing;
                }
            }
            // Propellor is Hands if no launcher is needed.
            if propellor == Propellor::Missing {
                continue;
            }
            if kind != LOADSTONE {
                // Don't throw a cursed weapon-in-hand or an artifact.
                if let Some(o) = self.select_monster_object(monster, kind)
                    && self.objects.get(o).artifact == 0
                    && !(wielded == Some(o) && welded)
                {
                    return (Some(o), propellor);
                }
            } else if let Some(stone) =
                self.objects
                    .object_chain(m.inventory)
                    .into_iter()
                    .find(|&o| {
                        let o = self.objects.get(o);
                        o.kind == LOADSTONE && !o.cursed
                    })
            {
                return (Some(stone), propellor);
            }
        }
        (None, propellor) // Failure.
    }

    /// What monster `monster` would throw or shoot.
    /// C: weapon.c:select_rwep()
    pub(crate) fn select_ranged_weapon(&mut self, monster: MonsterId) -> Option<ObjectId> {
        self.select_ranged_weapon_and_launcher(monster).0
    }

    /// What monster `monster` would wield to fight hand to hand.
    /// C: weapon.c:select_hwep()
    pub(super) fn select_melee_weapon(&mut self, monster: MonsterId) -> Option<ObjectId> {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        let two_hands = t.is_strong() && !m.worn_mask.contains(W_ARMS);
        let gloved = m.worn_mask.contains(W_ARMG);
        // Prefer artifacts to everything else.
        for id in self.objects.object_chain(m.inventory) {
            let o = self.objects.get(id);
            if o.class == WEAPON_CLASS
                && o.artifact != 0
                && self.monster_can_touch_artifact(monster, id)
                && (two_hands
                    || !self.catalog.object_types.types[self.objects.get(id).kind.index()].big)
            {
                return Some(id);
            }
        }
        let favourite = if t.is_giant() {
            Some(CLUB) // Giants just love to use clubs.
        } else if t.index == i32::from(PM_BALROG.0) && self.hero_extras.worn.weapon.is_some() {
            Some(BULLWHIP)
        } else {
            None
        };
        if let Some(o) = favourite.and_then(|k| self.select_monster_object(monster, k)) {
            return Some(o);
        }
        // Only strong monsters can wield big (esp. long) weapons.
        for kind in MELEE_WEAPONS {
            if kind == CORPSE && !gloved && !self.resists_stoning(Creature::Monster(monster)) {
                continue;
            }
            if self
                .monsters
                .can_handle_weapon_kind(&self.catalog, monster, kind, two_hands)
                && let Some(o) = self.select_monster_object(monster, kind)
            {
                return Some(o);
            }
        }
        None
    }

    /// Monster `monster` may have lost what it wielded, or not be able to
    /// wield any more. Call after polymorphing (`by_polymorph`) or taking a
    /// monster's things.
    /// C: weapon.c:possibly_unwield()
    pub(crate) fn monster_may_unwield(&mut self, monster: MonsterId, by_polymorph: bool) {
        let m = self.monsters.get(monster);
        let Some(wielded) = m.weapon else {
            return;
        };
        let (x, y) = (m.position.x, m.position.y);
        if !self.objects.object_chain(m.inventory).contains(&wielded) {
            // The weapon was stolen or destroyed.
            let m = self.monsters.get_mut(monster);
            m.weapon = None;
            m.weapon_check = NEED_WEAPON;
            return;
        }
        if !self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .has_attack_type(AT_WEAP)
        {
            self.set_not_wielded(monster, Some(wielded));
            self.monsters.get_mut(monster).weapon_check = NO_WEAPON_WANTED;
            if self.display.vision.can_see_location(x, y) {
                let name = self.monster_name_upper(monster);
                let what = self.distant_name(wielded, Game::full_object_name);
                self.print_monster_message(Some(monster), &format!("{name} drops {what}."));
                self.update_location(x, y);
            }
            self.extract_object(wielded);
            // Might be dropping object into water or lava.
            if !self.floor_effects_with(wielded, x, y, "drop") {
                if by_polymorph {
                    self.objects.bypass_object(&mut self.context, wielded);
                }
                self.place_object(wielded, x, y);
                self.stack_object(wielded);
            }
            return;
        }
        // The remaining case where there is a change is where a monster is
        // polymorphed into a stronger/weaker monster with a different choice
        // of weapons. This has no parallel for players. It can be handled by
        // waiting until mon_wield_item is called again.
        if !(self.objects.is_welded_to_monster(&self.catalog, wielded)
            && self.monsters.get(monster).weapon_check == NO_WEAPON_WANTED)
        {
            self.monsters.get_mut(monster).weapon_check = NEED_WEAPON;
        }
    }

    /// Monster `monster` wields the weapon it wants; true if it took its turn.
    /// C: weapon.c:mon_wield_item()
    pub(crate) fn monster_wields_item(&mut self, monster: MonsterId) -> bool {
        let shield = self
            .monsters
            .which_armor(&self.objects, monster, W_ARMS)
            .is_some();
        let check = self.monsters.get(monster).weapon_check;
        let carried = |g: &Game, kind| g.monsters.monster_carries(&g.objects, monster, kind);
        // This case actually should never happen.
        let (wanted, exclaim) = match check {
            NO_WEAPON_WANTED => return false,
            NEED_HTH_WEAPON => (self.select_melee_weapon(monster), true),
            NEED_RANGED_WEAPON => {
                let (_, propellor) = self.select_ranged_weapon_and_launcher(monster);
                let object = match propellor {
                    Propellor::Object(o) => Some(o),
                    _ => None,
                };
                (object, true)
            }
            NEED_PICK_AXE => {
                let pick = carried(self, PICK_AXE)
                    .or_else(|| carried(self, DWARVISH_MATTOCK).filter(|_| !shield));
                (pick, false)
            }
            NEED_AXE => {
                // Currently, only 2 types of axe.
                let axe = carried(self, BATTLE_AXE)
                    .filter(|_| !shield)
                    .or_else(|| carried(self, AXE));
                (axe, false)
            }
            NEED_PICK_OR_AXE => {
                // Prefer pick for fewer switches on most levels.
                let tool = carried(self, DWARVISH_MATTOCK)
                    .or_else(|| carried(self, BATTLE_AXE))
                    .filter(|_| !shield)
                    .or_else(|| carried(self, PICK_AXE))
                    .or_else(|| carried(self, AXE));
                (tool, false)
            }
            other => {
                let name = self.monster_name(monster);
                self.impossible(&format!("weapon_check {other} for {name}?"));
                return false;
            }
        };
        let Some(object) = wanted else {
            self.monsters.get_mut(monster).weapon_check = NEED_WEAPON;
            return false;
        };
        let old = self.monsters.get(monster).weapon;
        if let Some(old) = old {
            if self.objects.get(old).kind == self.objects.get(object).kind {
                // Already wielding it.
                self.monsters.get_mut(monster).weapon_check = NEED_WEAPON;
                return false;
            }
            // Actually, this isn't necessary--as soon as the monster wields
            // the weapon, the weapon welds itself, so the monster can know
            // it's cursed and needn't even bother trying.
            if self.objects.is_welded_to_monster(&self.catalog, old) {
                self.report_welded_weapon(monster, old, object);
                self.monsters.get_mut(monster).weapon_check = NO_WEAPON_WANTED;
                return true;
            }
        }
        self.monsters.get_mut(monster).weapon = Some(object); // Wield it.
        self.set_not_wielded(monster, old);
        self.monsters.get_mut(monster).weapon_check = NEED_WEAPON;
        if self.can_see_monster(monster) {
            let name = self.monster_name_upper(monster);
            let what = self.full_object_name(object);
            let mark = if exclaim { '!' } else { '.' };
            self.print_monster_message(Some(monster), &format!("{name} wields {what}{mark}"));
            if self
                .objects
                .returning_weapon(object)
                .is_some_and(|w| w.tethered)
            {
                let name = self.monster_name_upper(monster);
                let what = self.object_name(object);
                let what = self.catalog.the(&mut self.program, &what);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} secures the tether on {what}."),
                );
            }
            // 3.6.3: mwelded() predicate expects the object to have its W_WEP
            // bit set in owormmask, but the pline here and for artifact_light
            // don't want that because they'd have '(weapon in hand/claw)'
            // appended; so we set it for the mwelded test and then clear it,
            // until finally setting it for good below.
            self.objects.get_mut(object).worn_mask |= W_WEP;
            let newly_welded = self.objects.is_welded_to_monster(&self.catalog, object);
            self.objects.get_mut(object).worn_mask &= !W_WEP;
            if newly_welded {
                let hand = self.wielding_hand(monster, object);
                let what = self.the_object_with_verb(object, Some("weld"));
                let itself = if self.objects.is_plural(&self.catalog, object) {
                    "themselves"
                } else {
                    "itself"
                };
                let name = crate::object::names::grammar::possessive(&self.monster_name(monster));
                self.print_message(&format!("{what} {itself} to {name} {hand}!"));
                self.objects.get_mut(object).buc_known = true;
            }
        }
        if self.objects.artifact_light(object) && !self.objects.get(object).lit {
            self.begin_burn(object, false);
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            if self.can_see_monster(monster) {
                let what = self.the_object_with_verb(object, Some("shine"));
                let how = self
                    .objects
                    .artifact_light_description(&self.hero_extras, object);
                let name = crate::object::names::grammar::possessive(&self.monster_name(monster));
                let hand = self
                    .monsters
                    .monster_body_part(&self.catalog, monster, HAND);
                self.print_message(&format!("{what} {how} in {name} {hand}!"));
            } else if self.display.vision.can_see_location(x, y) {
                let place = if self.monsters.monster_distance_to_hero(&self.hero, monster) <= 5 * 5
                {
                    "nearby"
                } else {
                    "in the distance"
                };
                self.print_message(&format!("Light begins shining {place}."));
            }
        }
        self.objects.get_mut(object).worn_mask = W_WEP;
        true
    }

    /// The hand or hands that monster `monster` holds `object` in.
    fn wielding_hand(&self, monster: MonsterId, object: ObjectId) -> String {
        if self.objects.bimanual(&self.catalog, object) {
            self.monsters
                .monster_body_parts(&self.catalog, monster, HAND)
        } else {
            self.monsters
                .monster_body_part(&self.catalog, monster, HAND)
                .to_owned()
        }
    }

    /// Says that monster `monster` cannot wield `wanted`, for `welded` is
    /// welded to it.
    /// C: weapon.c:mon_wield_item()
    fn report_welded_weapon(&mut self, monster: MonsterId, welded: ObjectId, wanted: ObjectId) {
        if !self.can_see_monster(monster) {
            return;
        }
        let hand = self.wielding_hand(monster, welded);
        let are = self.objects.object_tense(&self.catalog, welded, "are");
        let his = self.monster_his(monster);
        let how = format!("{are} welded to {his} {hand}");
        if self.objects.get(wanted).kind == PICK_AXE {
            let name = self.monster_name(monster);
            let whose = crate::object::names::grammar::possessive(&name);
            let s = if self.objects.get(welded).quantity == 1 {
                ""
            } else {
                "s"
            };
            self.print_message(&format!("Since {whose} weapon{s} {how},"));
            let what = self.object_name(wanted);
            self.print_message(&format!("{name} cannot wield that {what}."));
        } else {
            let name = self.monster_name_upper(monster);
            let what = self.full_object_name(wanted);
            self.print_monster_message(Some(monster), &format!("{name} tries to wield {what}."));
            let what = self.your_object_name_capitalized(welded);
            self.print_message(&format!("{what} {how}!"));
        }
        self.objects.get_mut(welded).buc_known = true;
    }

    /// Monster `monster` stops wielding whatever it wields.
    /// C: weapon.c:mwepgone()
    pub(crate) fn monster_stops_wielding(&mut self, monster: MonsterId) {
        if let Some(weapon) = self.monsters.get(monster).weapon {
            self.set_not_wielded(monster, Some(weapon));
            self.monsters.get_mut(monster).weapon_check = NEED_WEAPON;
        }
    }
}

impl MonsterStore {
    /// Whether monster `monster` has the hands for weapons of type `kind`
    /// and does not mind their silver.
    fn can_handle_weapon_kind(
        &self,
        catalog: &Catalog,
        monster: MonsterId,
        kind: ObjectTypeId,
        strong: bool,
    ) -> bool {
        let t = &catalog.object_types.types[kind.index()];
        (strong || !t.big) && (t.material != SILVER || !self.monster_hates_silver_of(monster))
    }
}

impl ObjectStore {
    /// How brightly lit artifact `object` shines.
    /// C: light.c:arti_light_description()
    pub(crate) fn artifact_light_description(
        &self,
        hero_extras: &HeroExtras,
        object: ObjectId,
    ) -> &'static str {
        let radius = self.artifact_light_radius(hero_extras, object) as usize;
        ["strangely", "dimly", "brightly", "brilliantly", "radiantly"][radius]
    }

    /// How far lit artifact `object` shines.
    /// C: light.c:arti_light_radius()
    pub(crate) fn artifact_light_radius(&self, hero_extras: &HeroExtras, object: ObjectId) -> i16 {
        let o = self.get(object);
        if !o.lit || !self.artifact_light(object) {
            return 0;
        }
        let mut radius = if o.blessed {
            3
        } else if !o.cursed {
            2
        } else {
            1
        };
        if hero_extras.worn.skin == Some(object) {
            radius = 1;
        } else if o.kind == GOLD_DRAGON_SCALE_MAIL {
            radius += 1; // DSM but not scales.
        }
        radius
    }

    /// Whether `object` is welded to the monster that wields it.
    /// C: wield.c:mwelded()
    pub(crate) fn is_welded_to_monster(&self, catalog: &Catalog, object: ObjectId) -> bool {
        self.get(object).worn_mask.contains(W_WEP) && self.will_weld(catalog, object)
    }

    /// The skill that `object` uses, if it is a weapon or a tool used as one.
    fn weapon_skill_of(&self, catalog: &Catalog, object: ObjectId) -> Option<SkillKind> {
        let o = self.get(object);
        matches!(o.class, WEAPON_CLASS | TOOL_CLASS)
            .then(|| SkillKind(catalog.object_types.types[o.kind.index()].subtype))
    }

    /// C macro: obj.h:is_pick()
    pub(crate) fn is_pick(&self, catalog: &Catalog, object: ObjectId) -> bool {
        self.weapon_skill_of(catalog, object) == Some(P_PICK_AXE)
    }

    /// C macro: obj.h:is_axe()
    pub(crate) fn is_axe(&self, catalog: &Catalog, object: ObjectId) -> bool {
        self.weapon_skill_of(catalog, object) == Some(P_AXE)
    }

    /// C macro: obj.h:is_pole()
    pub(crate) fn is_polearm(&self, catalog: &Catalog, object: ObjectId) -> bool {
        match self.weapon_skill_of(catalog, object) {
            Some(P_POLEARMS | P_LANCE) => true,
            Some(_) => ArtifactNumber(self.get(object).artifact as i16) == ART_SNICKERSNEE,
            None => false,
        }
    }
}

impl MonsterStore {
    /// C: mondata.c:mon_hates_silver(), for monster `monster`
    pub(super) fn monster_hates_silver_of(&self, monster: MonsterId) -> bool {
        self.get(monster).hates_silver()
    }
}

impl ObjectStore {
    /// The returning weapon that `object` is, if it is one.
    /// C: weapon.c:autoreturn_weapon()
    pub(crate) fn returning_weapon(&self, object: ObjectId) -> Option<ReturningWeapon> {
        let kind = self.get(object).kind;
        RETURNING_WEAPONS.into_iter().find(|w| w.kind == kind)
    }

    /// Whether monsters throw things like `object`.
    /// C: weapon.c:monmightthrowwep()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn is_thrown_by_monsters(&self, object: ObjectId) -> bool {
        RANGED_WEAPONS.contains(&self.get(object).kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapon_tables_match_c() {
        assert_eq!(RANGED_WEAPONS[0], DWARVISH_SPEAR);
        assert_eq!(RANGED_WEAPONS[23], CREAM_PIE);
        assert_eq!(MELEE_WEAPONS[0], CORPSE);
        assert_eq!(MELEE_WEAPONS[44], WORM_TOOTH);
        assert_eq!(RETURNING_WEAPONS[0].range, 16);
    }

    /// C's arti_light_radius() and arti_light_description() in light.c,
    /// with artifact_light() in artifact.c: Sunsword, or gold dragon armor
    /// worn as body armor, shines 3, 2 or 1 by blessing, one more for scale
    /// mail, and 1 for scales that are the hero's skin.
    #[test]
    fn lit_artifacts_shine_by_blessing() {
        use crate::object::Object;
        use nethack_data::tables::WornSlots;
        // (kind, Sunsword, lit, blessed, cursed, worn, skin, radius, text)
        let none = WornSlots::empty();
        for (kind, sunsword, lit, blessed, cursed, worn, skin, radius, text) in [
            (
                LONG_SWORD,
                true,
                true,
                true,
                false,
                none,
                false,
                3,
                "brilliantly",
            ),
            (
                LONG_SWORD, true, true, false, false, none, false, 2, "brightly",
            ),
            (LONG_SWORD, true, true, false, true, none, false, 1, "dimly"),
            (
                LONG_SWORD,
                true,
                false,
                true,
                false,
                none,
                false,
                0,
                "strangely",
            ),
            (
                LONG_SWORD,
                false,
                true,
                true,
                false,
                none,
                false,
                0,
                "strangely",
            ),
            (
                GOLD_DRAGON_SCALE_MAIL,
                false,
                true,
                true,
                false,
                W_ARM,
                false,
                4,
                "radiantly",
            ),
            (
                GOLD_DRAGON_SCALE_MAIL,
                false,
                true,
                false,
                true,
                W_ARM,
                false,
                2,
                "brightly",
            ),
            (
                GOLD_DRAGON_SCALE_MAIL,
                false,
                true,
                true,
                false,
                none,
                false,
                0,
                "strangely",
            ),
            (
                GOLD_DRAGON_SCALES,
                false,
                true,
                false,
                false,
                W_ARM,
                false,
                2,
                "brightly",
            ),
            (
                GOLD_DRAGON_SCALES,
                false,
                true,
                true,
                false,
                W_ARM,
                true,
                1,
                "dimly",
            ),
        ] {
            let mut objects = ObjectStore::default();
            let id = objects.insert(Object {
                id: 1,
                kind,
                artifact: if sunsword { ART_SUNSWORD.0 as i8 } else { 0 },
                lit,
                blessed,
                cursed,
                worn_mask: worn,
                ..Object::default()
            });
            let mut hero_extras = HeroExtras::default();
            if skin {
                hero_extras.worn.skin = Some(id);
            }
            assert_eq!(
                objects.artifact_light_radius(&hero_extras, id),
                radius,
                "{kind:?} {sunsword} {lit} {blessed} {cursed}"
            );
            assert_eq!(objects.artifact_light_description(&hero_extras, id), text);
        }
    }
}
