// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from artifact.c, questpgr.c and do_name.c.
// The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright 1991, M. Stephenson
// Copyright (c) Pasi Kallinen, 2018.
// NetHack may be freely redistributed.  See license for details.

//! Artifacts as one game sees them: C `artilist[]` after `customize_artifacts()`,
//! which artifacts exist, have been found and have been discovered, artifact
//! names, and creating an artifact from an ordinary object.
//! C: artifact.c
//! C: questpgr.c

use crate::command::chronicle::{LOG_ARTIFACT, LOG_CONDUCT};
use crate::game::Context;
use crate::game::Hero;
use crate::game::HeroExtras;
use crate::game::{A_NONE, Catalog, Game, ObjectId};
use crate::monster::MonsterStore;
use crate::object::ObjectStore;
use nethack_data::rng::GameRng;
use nethack_data::tables::DamageType;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::AFTER_LAST_ARTIFACT;
use nethack_data::tables::ids::ART_GRIMTOOTH;
use nethack_data::tables::ids::{
    NROFARTIFACTS, NUM_OBJECTS, ONAME_BONES, ONAME_GIFT, ONAME_KNOW_ARTI, ONAME_LEVEL_DEF,
    ONAME_RANDOM, ONAME_SKIP_INVUPD, ONAME_VIA_DIP, ONAME_VIA_NAMING, ONAME_WISH, PM_KNIGHT,
    SPFX_LUCK, SPFX_NOGEN, SPFX_RESTR,
};
use nethack_data::tables::{ALIGNS, ARTIFACTS, Artifact, ArtifactEffects, ArtifactNumber};

/// The longest object or monster name, with its NUL.
/// C: PL_PSIZ
pub(crate) const PL_PSIZ: usize = 63;
const ART_EXCALIBUR: usize = nethack_data::tables::ids::ART_EXCALIBUR.0 as usize;

/// What the game knows of one artifact.
/// C: struct arti_info
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ArtifactState {
    pub exists: bool,
    pub found: bool,
    pub gift: bool,
    pub wish: bool,
    pub named: bool,
    /// C: viadip
    pub via_dip: bool,
    /// C: lvldef
    pub level_defined: bool,
    pub bones: bool,
    /// C: rndm
    pub random: bool,
}

/// The artifact state of a game: C `artilist[]` (which `customize_artifacts()`
/// changes for the hero's role), `artiexist[]` and `artidisco[]`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Artifacts {
    /// Entry 0 and the terminator included.
    /// C: artilist[]
    pub list: Vec<Artifact>,
    /// Indexed by artifact number (entry 0 unused).
    /// C: exist
    pub states: Vec<ArtifactState>,
    /// The artifacts discovered, in discovery order; the empty slots
    /// (C's 0) are `None`.
    /// C: artidisco[]
    pub discovered: Vec<Option<ArtifactNumber>>,
}

impl Default for Artifacts {
    /// The tables before `init_artifacts()`.
    fn default() -> Self {
        Self {
            list: ARTIFACTS.to_vec(),
            states: vec![ArtifactState::default(); NROFARTIFACTS as usize + 1],
            discovered: vec![None; NROFARTIFACTS as usize],
        }
    }
}

/// How an object takes the hero's touch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ArtifactTouch {
    Accepted,
    /// It hurts the hero, but can be held.
    /// C: touch_blasted
    Blasted,
    /// The hero can't hold it.
    Evaded,
}

impl Game {
    /// Adjusts the artifacts for the hero's role: gift artifacts and the
    /// quest artifact take the hero's alignment, and Excalibur is for
    /// anyone lawful unless the hero is a Knight.
    /// C: artifact.c:hack_artifacts()
    pub(crate) fn customize_artifacts(&mut self) {
        let alignment = ALIGNS[self.flags.initial_alignment as usize].value;
        let role = self.hero_extras.role.species;
        let list = &mut self.catalog.artifacts.list;
        for art in list[1..]
            .iter_mut()
            .take_while(|art| art.object_type != ObjectTypeId(0))
        {
            if art.role == role.known() && art.alignment != A_NONE {
                art.alignment = alignment;
            }
        }
        if role != PM_KNIGHT {
            list[ART_EXCALIBUR].role = None;
        }
        let quest_artifact = self.hero_extras.role.quest_artifact.0 as usize;
        if quest_artifact != 0 {
            list[quest_artifact].alignment = alignment;
            list[quest_artifact].role = role.known();
        }
    }

    /// Forgets every artifact, then adjusts them for the hero's role.
    /// C: artifact.c:init_artifacts()
    pub fn init_artifacts(&mut self) {
        self.catalog.artifacts.states.fill(ArtifactState::default());
        self.catalog.artifacts.discovered.fill(None);
        self.customize_artifacts();
    }

    /// The first thing the hero has that gives them property `p`.
    /// C: artifact.c:what_gives()
    /// C: artifact.c:abil_to_adtyp()
    /// C: artifact.c:abil_to_spfx()
    pub(crate) fn object_giving_property(&self, p: u8) -> Option<ObjectId> {
        use nethack_data::tables::ids::*;
        let damage_type = match p {
            FIRE_RES => AD_FIRE,
            COLD_RES => AD_COLD,
            SHOCK_RES => AD_ELEC,
            ANTIMAGIC => AD_MAGM,
            DISINT_RES => AD_DISN,
            POISON_RES => AD_DRST,
            DRAIN_RES => AD_DRLI,
            _ => DamageType(0),
        };
        let effect = match p {
            SEARCHING => SPFX_SEARCH,
            HALLUC_RES => SPFX_HALRES,
            TELEPAT => SPFX_ESP,
            STEALTH => SPFX_STLTH,
            REGENERATION => SPFX_REGEN,
            TELEPORT_CONTROL => SPFX_TCTRL,
            WARN_OF_MON | WARNING => SPFX_WARN,
            ENERGY_REGENERATION => SPFX_EREGEN,
            HALF_SPDAM => SPFX_HSPDAM,
            HALF_PHDAM => SPFX_HPHDAM,
            REFLECTING => SPFX_REFLECT,
            _ => SPFX_NONE,
        };
        let mut worn = W_ARMOR | W_AMUL | W_RING | W_TOOL | W_ART | W_ARTI;
        if self.hero.two_weapon {
            worn |= W_SWAPWEP;
        }
        let extrinsic = self.hero.properties[p].extrinsic;
        let bits = worn & extrinsic;
        let warned = p != WARN_OF_MON || !self.context.action.warning_type.object.is_empty();
        self.objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .find(|&object| {
                let o = self.objects.get(object);
                if o.artifact == 0 || !warned {
                    return !bits.is_empty() && bits == worn & o.worn_mask;
                }
                let a = &self.catalog.artifacts.list[o.artifact as usize];
                // Conferred when carried, or when worn.
                (damage_type != DamageType(0)
                    && (a.carried_defense.damage_type == damage_type
                        || (a.defense.damage_type == damage_type
                            && o.worn_mask.intersects(!(W_ART | W_ARTI)))))
                    || (!effect.is_empty()
                        && (a.carried_special_effects.contains(effect)
                            || (a.special_effects.contains(effect) && !o.worn_mask.is_empty())))
                    // Sunsword.
                    || (Some(object) == self.hero_extras.worn.weapon
                        && p == BLND_RES
                        && extrinsic.contains(W_WEP))
            })
    }

    /// Makes an artifact worth at most `max_gift_value` for the god of
    /// `alignment` to give to the hero, if there is a suitable one.
    /// C: artifact.c:mk_artifact()
    pub(crate) fn make_gift_artifact(
        &mut self,
        alignment: i8,
        max_gift_value: u8,
    ) -> Option<ObjectId> {
        use nethack_data::tables::ids::{P_BASIC, P_SKILLED, WEAPON_CLASS};
        let role = self.hero_extras.role.species;
        let mut eligible = Vec::new();
        // Resorted to if there is nothing better.
        let mut fallback = Vec::new();
        for m in 1..self.catalog.artifacts.list.len() {
            let a = self.catalog.artifacts.list[m];
            if a.object_type == ObjectTypeId(0) {
                break;
            }
            if self.catalog.artifacts.states[m].exists
                || a.special_effects.contains(SPFX_NOGEN)
                || (a.gift_value > max_gift_value && a.role != role.known())
                || (a.alignment != alignment && a.alignment != A_NONE)
                // Avoid enemies' equipment.
                || a.race.is_some_and(|race| {
                    self.catalog.monster_types[race.index()]
                        .race_hostile(self.hero_extras.race.hate_mask)
                })
            {
                continue;
            }
            // When a role-specific first choice is available, use it.
            if a.role == role.known() {
                eligible = vec![m];
                break;
            }
            // Check if this is skill-compatible.
            let t = &self.catalog.object_types.types[a.object_type.index()];
            let skill = if t.class == WEAPON_CLASS {
                self.hero.weapon_skills[t.subtype.unsigned_abs() as usize].max_skill
            } else {
                P_SKILLED.into()
            };
            // Found something to consider for random selection.
            let considered = a.alignment != A_NONE || self.hero.gifts > 0 || self.rng.below(3) == 0;
            if considered
                && (self.rng.below(4) == 0
                    || skill >= P_SKILLED.into()
                    || (skill >= P_BASIC.into() && self.rng.below(2) != 0))
            {
                eligible.push(m);
            } else if eligible.is_empty() {
                fallback.push(m);
            }
        }
        // Resort to fallback list if main list was empty.
        if eligible.is_empty() {
            eligible = fallback;
        }
        if eligible.is_empty() {
            return None;
        }
        let m = eligible[self.rng.below(eligible.len() as i32) as usize];
        let kind = self.catalog.artifacts.list[m].object_type;
        let object = self.make_object(kind, true, false);
        Some(self.christen_artifact(object, m, true))
    }

    /// Makes object `object` a random artifact of its type that does not exist
    /// yet, if there is one, raising its enchantment with `adjust_special`; a
    /// unique type never becomes one this way.
    /// C: artifact.c:mk_artifact()
    pub fn make_artifact(
        &mut self,
        object: ObjectId,
        max_gift_value: u8,
        adjust_special: bool,
    ) -> ObjectId {
        let object_type = self.objects.get(object).kind;
        let unique = self.catalog.object_types.types[object_type.index()].unique;
        let role = self.hero_extras.role.species;
        let eligible: Vec<usize> = self
            .catalog
            .artifacts
            .list
            .iter()
            .enumerate()
            .skip(1)
            .take_while(|(_, a)| a.object_type != ObjectTypeId(0))
            .filter(|&(m, a)| {
                !self.catalog.artifacts.states[m].exists
                    && !a.special_effects.contains(SPFX_NOGEN)
                    && !unique
                    && !(a.gift_value > max_gift_value && a.role != role.known())
                    && a.object_type == object_type
            })
            .map(|(m, _)| m)
            .collect();
        if !eligible.is_empty() {
            let m = eligible[self.rng.below(eligible.len() as i32) as usize];
            return self.christen_artifact(object, m, adjust_special);
        }
        if self.objects.is_permanently_poisoned(object) {
            self.objects.get_mut(object).trapped = true;
        }
        object
    }

    /// Makes object `object` the artifact numbered `m`.
    /// C: artifact.c:mk_artifact()
    fn christen_artifact(&mut self, object: ObjectId, m: usize, adjust_special: bool) -> ObjectId {
        let art = self.catalog.artifacts.list[m];
        // Prevent erosion from generating.
        let o = self.objects.get_mut(object);
        o.erosion = 0;
        o.corrosion = 0;
        let object = self.name_object(
            object,
            art.name.unwrap_or_default(),
            nethack_data::tables::ids::ONAME_NO_FLAGS,
        );
        self.objects.get_mut(object).artifact = m as i8;
        self.catalog
            .artifact_origin(&self.objects, object, ONAME_RANDOM);
        let o = self.objects.get_mut(object);
        let new_special = i32::from(o.special) + i32::from(art.generation_bonus);
        if adjust_special && (-10..10).contains(&new_special) {
            o.special = new_special as i8;
        }
        if self.objects.is_permanently_poisoned(object) {
            self.objects.get_mut(object).trapped = true;
        }
        object
    }

    /// Gives object `object` the name `name` (cut to `PL_PSIZ - 1` bytes), and
    /// makes it the artifact of that name if there is one that does not
    /// exist yet. An artifact keeps its name.
    ///
    /// C: do_name.c:oname()
    pub(crate) fn name_object(
        &mut self,
        object: ObjectId,
        name: &str,
        origin_flags: u32,
    ) -> ObjectId {
        let name = if name.len() + 1 > PL_PSIZ {
            &name[..PL_PSIZ - 1]
        } else {
            name
        };
        let o = self.objects.get(object);
        if o.artifact != 0 || (!name.is_empty() && self.catalog.exist_artifact(o.kind, name)) {
            return object;
        }
        let o = self.objects.get_mut(object);
        let extensions = o.extensions.get_or_insert_with(Default::default);
        extensions.name = (!name.is_empty()).then(|| name.to_owned());
        if !name.is_empty() {
            self.objects
                .artifact_exists(&mut self.catalog, object, name, true, origin_flags);
        }
        if self.objects.get(object).artifact != 0 {
            // Can't dual-wield with artifact as secondary weapon.
            if Some(object) == self.hero_extras.worn.swap_weapon {
                self.stop_two_weapon();
            }
            // Activate warning if you've just named your weapon "Sting".
            if Some(object) == self.hero_extras.worn.weapon {
                self.set_artifact_powers(object, true, nethack_data::tables::ids::W_WEP);
            }
            // If obj is owned by a shop, increase your bill.
            if self.objects.get(object).unpaid {
                self.alter_price(object, None);
            }
            if origin_flags & ONAME_VIA_NAMING != 0 {
                let text = if self.hero.first_breach(|c| &mut c.literate) {
                    let artifact = self.bare_artifact_name(object);
                    (
                        LOG_CONDUCT | LOG_ARTIFACT,
                        format!("became literate by naming {artifact}"),
                    )
                } else {
                    let (what, artifact) = self.in_call_order(
                        |g| g.a_simple_object_name(object),
                        |g| g.bare_artifact_name(object),
                    );
                    (
                        LOG_ARTIFACT,
                        format!("chose {what} to be named \"{artifact}\""),
                    )
                };
                self.live_log(text.0, &text.1);
            }
        }
        if self.objects.carried(object) && origin_flags & ONAME_SKIP_INVUPD == 0 {
            self.update_inventory();
        }
        object
    }
}

impl ObjectStore {
    /// Records that object `object` named `name` became (`made`) or stopped
    /// being an artifact, with the origin in `flags` (C `ONAME_*`).
    /// C: artifact.c:artifact_exists()
    pub(crate) fn artifact_exists(
        &mut self,
        catalog: &mut Catalog,
        object: ObjectId,
        name: &str,
        made: bool,
        flags: u32,
    ) {
        if name.is_empty() {
            return;
        }
        let object_type = self.get(object).kind;
        let Some(m) = catalog
            .artifacts
            .list
            .iter()
            .enumerate()
            .skip(1)
            .take_while(|(_, a)| a.object_type != ObjectTypeId(0))
            .find(|(_, a)| a.object_type == object_type && a.name == Some(name))
            .map(|(m, _)| m)
        else {
            return;
        };
        let o = self.get_mut(object);
        o.artifact = if made { m as i8 } else { 0 };
        o.age = 0;
        if o.kind == nethack_data::tables::ids::RIN_INCREASE_DAMAGE {
            o.special = 0;
        }
        if made {
            let mut flags = flags;
            if flags
                & (ONAME_VIA_NAMING
                    | ONAME_WISH
                    | ONAME_GIFT
                    | ONAME_VIA_DIP
                    | ONAME_LEVEL_DEF
                    | ONAME_BONES
                    | ONAME_RANDOM)
                == 0
            {
                flags |= ONAME_RANDOM;
            }
            catalog.artifact_origin(self, object, flags);
        } else {
            catalog.artifacts.states[m] = ArtifactState::default();
        }
    }
}

impl Catalog {
    /// Marks the artifact that object `object` is as existing, with the
    /// origin in `origin_flags` (C `ONAME_*`).
    ///
    /// C reports an origin other than exactly one with impossible().
    /// C: artifact.c:artifact_origin()
    pub(crate) fn artifact_origin(
        &mut self,
        objects: &ObjectStore,
        object: ObjectId,
        origin_flags: u32,
    ) {
        let a = objects.get(object).artifact;
        if a == 0 {
            return;
        }
        let has = |flag: u32| origin_flags & flag != 0;
        self.artifacts.states[a as usize] = ArtifactState {
            exists: true,
            found: has(ONAME_KNOW_ARTI),
            wish: has(ONAME_WISH),
            gift: has(ONAME_GIFT),
            via_dip: has(ONAME_VIA_DIP),
            named: has(ONAME_VIA_NAMING),
            level_defined: has(ONAME_LEVEL_DEF),
            bones: has(ONAME_BONES),
            random: has(ONAME_RANDOM),
        };
    }

    /// How many artifacts exist.
    /// C: artifact.c:nartifact_exist()
    pub(crate) fn artifact_count(&self) -> i32 {
        self.artifacts.states[1..]
            .iter()
            .filter(|info| info.exists)
            .count() as i32
    }

    /// Whether the artifact of type `object_type` named `name` exists.
    /// C: artifact.c:exist_artifact()
    pub(crate) fn exist_artifact(&self, object_type: ObjectTypeId, name: &str) -> bool {
        if object_type == ObjectTypeId(0) || name.is_empty() {
            return false;
        }
        self.artifacts
            .list
            .iter()
            .enumerate()
            .skip(1)
            .take_while(|(_, a)| a.object_type != ObjectTypeId(0))
            .find(|(_, a)| a.object_type == object_type && a.name == Some(name))
            .is_some_and(|(m, _)| self.artifacts.states[m].exists)
    }
}

/// The name of artifact `artifact_number`, or "" for none.
/// C: artifact.c:artiname()
pub fn artifact_name(list: &[Artifact], artifact_number: i32) -> &'static str {
    if artifact_number <= 0 || artifact_number > i32::from(NROFARTIFACTS) {
        return "";
    }
    list[artifact_number as usize].name.unwrap_or_default()
}

/// Strips a leading "the " (in any case), as C's artifact name matching
/// does.
fn skip_the(name: &[u8]) -> &[u8] {
    if nethack_data::support::util::compare_ignore_case_n(name, b"the ", 4) == 0 {
        &name[4..]
    } else {
        name
    }
}

/// The full name and type of the artifact that `name` names, if any;
/// `fuzzy` also allows extra or missing spaces and dashes.
/// C: artifact.c:artifact_name()
pub fn find_artifact_by_name(
    list: &[Artifact],
    name: &[u8],
    fuzzy: bool,
) -> Option<(&'static str, ObjectTypeId)> {
    let name = skip_the(name);
    list[1..]
        .iter()
        .take_while(|a| a.object_type != ObjectTypeId(0))
        .find(|a| {
            let artifact_name = skip_the(a.name.unwrap_or_default().as_bytes());
            if fuzzy {
                nethack_data::support::util::fuzzy_match(name, artifact_name, b" -", true)
            } else {
                nethack_data::support::util::compare_ignore_case(name, artifact_name) == 0
            }
        })
        .map(|a| (a.name.unwrap_or_default(), a.object_type))
}

/// Whether dragon armor of type `kind` protects from `damage_type`.
/// C: artifact.c:defends()
/// C macro: obj.h:Is_dragon_mail()
/// C macro: obj.h:Is_dragon_scales()
pub(crate) fn dragon_armor_defends(damage_type: DamageType, kind: ObjectTypeId) -> bool {
    use nethack_data::tables::ids::*;
    let mut object_type = kind;
    let mail = (GRAY_DRAGON_SCALE_MAIL..=YELLOW_DRAGON_SCALE_MAIL).contains(&object_type);
    if !mail && !(GRAY_DRAGON_SCALES..=YELLOW_DRAGON_SCALES).contains(&object_type) {
        return false;
    }
    // Mail as scales, to simplify the tests.
    if mail {
        object_type.0 += GRAY_DRAGON_SCALES.0 - GRAY_DRAGON_SCALE_MAIL.0;
    }
    match damage_type {
        AD_MAGM => object_type == GRAY_DRAGON_SCALES,
        AD_HALU => object_type == GOLD_DRAGON_SCALES,
        AD_FIRE => object_type == RED_DRAGON_SCALES,
        AD_COLD => object_type == WHITE_DRAGON_SCALES,
        AD_DRST | AD_DISE => object_type == GREEN_DRAGON_SCALES,
        AD_SLEE | AD_PLYS => object_type == ORANGE_DRAGON_SCALES,
        AD_DISN | AD_DRLI => object_type == BLACK_DRAGON_SCALES,
        AD_ELEC | AD_SLOW => object_type == BLUE_DRAGON_SCALES,
        AD_ACID | AD_STON => object_type == YELLOW_DRAGON_SCALES,
        // Silver dragon scales resist no particular attack.
        _ => false,
    }
}

impl Game {
    /// Adds artifact `m` to the discoveries, if it is not there yet.
    /// C: artifact.c:discover_artifact()
    pub(crate) fn discover_artifact(&mut self, m: ArtifactNumber) {
        if !self.catalog.discover_artifact(m) {
            self.impossible(&format!("couldn't discover artifact ({})", m.0));
        }
    }

    /// Marks artifact `object` as found if it was not yet, and logs it.
    /// C: artifact.c:find_artifact()
    pub fn find_artifact(&mut self, object: ObjectId) {
        let a = i32::from(self.objects.get(object).artifact);
        if a != 0 && !self.catalog.artifacts.states[a as usize].found {
            if let Err(text) = self.catalog.found_artifact(a) {
                self.impossible(&text);
            }
            let o = self.objects.get(object);
            let place = match o.location {
                crate::object::OBJ_FLOOR if self.level.shop_room_inside(o.position) != 0 => {
                    " in a shop"
                }
                crate::object::OBJ_FLOOR => " on the floor",
                // Could be inside one if it comes from a bones level.
                crate::object::OBJ_CONTAINED => " in a container",
                // Perhaps probing, or seeing the monster wield it.
                crate::object::OBJ_MINVENT => " carried by a monster",
                _ => "",
            };
            let name = self.bare_artifact_name(object);
            self.live_log(LOG_ARTIFACT, &format!("found {name}{place}"));
        }
    }

    /// The hero tries to hold `object`, which may hurt them if it is an
    /// artifact.
    /// C: artifact.c:touch_artifact()
    /// C: artifact.c:bane_applies()
    /// C: artifact.c:spec_applies()
    pub(crate) fn hero_touches_artifact(&mut self, object: ObjectId) -> ArtifactTouch {
        use nethack_data::tables::ids::*;
        let number = self.objects.get(object).artifact as i16;
        if number <= 0 || number >= AFTER_LAST_ARTIFACT {
            return ArtifactTouch::Accepted;
        }
        let artifact = *self.objects.artifact_entry(&self.catalog, object);
        let effects = artifact.special_effects;
        // All quest artifacts are self-willed.
        let self_willed = effects.contains(SPFX_INTEL);
        let bad_class = self_willed
            && (artifact
                .role
                .is_some_and(|role| role != self.hero_extras.role.species)
                || artifact
                    .race
                    .is_some_and(|race| race != self.hero_extras.race.species));
        let alignment = self.hero.alignment;
        let mut bad_alignment = effects.contains(SPFX_RESTR)
            && artifact.alignment != A_NONE
            && (artifact.alignment != alignment.kind || alignment.record < 0);
        // Weapons which attack specific categories of monsters are bad for
        // them even if their alignments happen to match.
        bad_alignment |= self.bane_applies_to_hero(&artifact);
        let mut touch = ArtifactTouch::Accepted;
        if ((bad_class || bad_alignment) && self_willed)
            || (bad_alignment && self.rng.below(4) == 0)
        {
            let name = self.object_name(object);
            let name = crate::object::names::grammar::possessive(
                &self.catalog.the(&mut self.program, &name),
            );
            self.you(&format!("are blasted by {name} power!"));
            touch = ArtifactTouch::Blasted;
            let dice = if self.hero.has_property(ANTIMAGIC) {
                2
            } else {
                4
            };
            let mut damage = self.rng.dice(dice, if self_willed { 10 } else { 4 });
            // Add half (maybe quarter) of the usual silver damage bonus.
            let kind = self.objects.get(object).kind;
            if self.catalog.object_types.types[kind.index()].material == SILVER
                && self.creature_hates_silver(crate::monster::traits::Creature::Hero)
            {
                let extra = self.rng.roll(10);
                damage += if self.hero.has_property(HALF_PHDAM) {
                    (extra + 1) / 2
                } else {
                    extra
                };
            }
            let cause = format!(
                "touching {}",
                artifact
                    .name
                    .expect("every artifact checked for above has a name")
            );
            // Magic damage, not physical.
            self.lose_hit_points(damage, crate::end_of_game::Killer::By(&cause));
            self.exercise(A_WIS, false);
        }
        // Can pick it up unless you're totally non-synch'd with the artifact.
        if bad_class && bad_alignment && self_willed {
            let line = if self.objects.carried(object) {
                let what = self.the_object_with_verb(object, Some("are"));
                format!("{what} beyond your control!")
            } else {
                let what = self.the_object_with_verb(object, Some("evade"));
                format!("{what} your grasp!")
            };
            self.print_message(&line);
            return ArtifactTouch::Evaded;
        }
        touch
    }

    /// Whether artifact `artifact` is made to harm those like the hero.
    /// C: artifact.c:bane_applies()
    /// C: artifact.c:spec_applies()
    pub(super) fn bane_applies_to_hero(&self, artifact: &Artifact) -> bool {
        use nethack_data::tables::ids::*;
        let effects = artifact.special_effects;
        let t = self.creature_type(crate::monster::traits::Creature::Hero);
        if effects.contains(SPFX_DMONS) {
            t.index as u64 == artifact.target
        } else if effects.contains(SPFX_DCLAS) {
            t.symbol as u64 == artifact.target
        } else if effects.contains(SPFX_DFLAG1) {
            t.flags1.bits() & artifact.target != 0
        } else if effects.contains(SPFX_DFLAG2) {
            t.flags2.bits() & artifact.target != 0
                || (!self.hero.is_polymorphed()
                    && nethack_data::tables::monster_type::race_mask(
                        self.hero_extras.race.self_mask,
                    ) & artifact.target
                        != 0)
                || (artifact.target & M2_WERE.bits() != 0 && self.hero.lycanthropy >= LOW_PM)
        } else if effects.contains(SPFX_DALIGN) {
            self.hero.alignment.kind != artifact.alignment
        } else {
            false
        }
    }

    /// Whether monster `monster` can hold `object`: always, unless it is an
    /// artifact that rejects the monster.
    /// C: artifact.c:touch_artifact(), for a monster
    pub(crate) fn monster_can_touch_artifact(
        &self,
        monster: crate::game::MonsterId,
        object: ObjectId,
    ) -> bool {
        use nethack_data::tables::ids::{SPFX_INTEL, SPFX_RESTR};
        let number = self.objects.get(object).artifact as i16;
        if number <= 0 || number >= nethack_data::tables::ids::AFTER_LAST_ARTIFACT {
            return true;
        }
        let artifact = self.objects.artifact_entry(&self.catalog, object);
        // All quest artifacts are self-willed.
        let self_willed = artifact.special_effects.contains(SPFX_INTEL);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        // Special monsters trying to take the Amulet, invocation tools or
        // quest item can touch anything except `spec_applies' artifacts.
        let (mut bad_class, mut bad_alignment) = (false, false);
        if !t.is_covetous() && !t.is_player_monster() {
            bad_class = self_willed && artifact.role.is_some() && number as usize != ART_EXCALIBUR;
            bad_alignment = artifact.special_effects.contains(SPFX_RESTR)
                && artifact.alignment != A_NONE
                && artifact.alignment != self.catalog.alignment_type_of(self.monsters.get(monster));
        }
        // Weapons which attack specific categories of monsters are bad for
        // them even if their alignments happen to match.
        bad_alignment |= self
            .monsters
            .bane_applies_to_monster(&self.catalog, artifact, monster);
        !(bad_alignment || (bad_class && self_willed))
    }
}

impl MonsterStore {
    /// Whether artifact `artifact` is made to harm monsters like `monster`.
    /// C: artifact.c:bane_applies()
    /// C: artifact.c:spec_applies()
    fn bane_applies_to_monster(
        &self,
        catalog: &Catalog,
        artifact: &Artifact,
        monster: crate::game::MonsterId,
    ) -> bool {
        use nethack_data::tables::ids::*;
        let effects = artifact.special_effects;
        let t = self.monster_type_of(catalog, monster);
        if effects.contains(SPFX_DMONS) {
            t.index as u64 == artifact.target
        } else if effects.contains(SPFX_DCLAS) {
            t.symbol as u64 == artifact.target
        } else if effects.contains(SPFX_DFLAG1) {
            t.flags1.bits() & artifact.target != 0
        } else if effects.contains(SPFX_DFLAG2) {
            t.flags2.bits() & artifact.target != 0
        } else if effects.contains(SPFX_DALIGN) {
            t.alignment == A_NONE || t.alignment.signum() != artifact.alignment
        } else {
            false
        }
    }
}

impl ObjectStore {
    /// Whether `name` is an artifact's name that object `object` may not be
    /// given: a restricted or never-generated artifact of a type the hero
    /// cannot tell from `object`'s, or any artifact for a stack.
    /// C: artifact.c:restrict_name()
    pub fn restrict_name(&self, catalog: &Catalog, object: ObjectId, name: &[u8]) -> bool {
        if name.is_empty() {
            return false;
        }
        let name = skip_the(name);
        let o = self.get(object);
        let object_type = o.kind.index();
        let object_class = catalog.object_types.types[object_type].class;
        let mut same_type = vec![false; NUM_OBJECTS as usize];
        same_type[object_type] = true;
        if !catalog.object_types.types[object_type].name_known
            && let Some(description) = catalog.object_types.description(object_type)
        {
            let (low, high) = catalog.object_types.shuffle_range(object_type);
            for i in
                catalog.object_types.bases[object_class as usize] as usize..NUM_OBJECTS as usize
            {
                if catalog.object_types.types[i].class != object_class {
                    break;
                }
                if !catalog.object_types.types[i].name_known
                    && let Some(other) = catalog.object_types.description(i)
                    && (description == other || (low..=high).contains(&i))
                {
                    same_type[i] = true;
                }
            }
        }
        for a in catalog.artifacts.list[1..]
            .iter()
            .take_while(|a| a.object_type != ObjectTypeId(0))
        {
            if !same_type[a.object_type.index()] {
                continue;
            }
            let artifact_name = skip_the(a.name.unwrap_or_default().as_bytes());
            if artifact_name == name {
                return a.special_effects.intersects(SPFX_NOGEN | SPFX_RESTR) || o.quantity > 1;
            }
        }
        false
    }

    /// Whether artifact `object` has special ability `ability` (`SPFX_*`).
    /// C: artifact.c:spec_ability()
    pub fn has_special_ability(
        &self,
        catalog: &Catalog,
        object: ObjectId,
        ability: ArtifactEffects,
    ) -> bool {
        let artifact_index = self.get(object).artifact as i16;
        let is_artifact =
            artifact_index > 0 && artifact_index < nethack_data::tables::ids::AFTER_LAST_ARTIFACT;
        is_artifact
            && self
                .artifact_entry(catalog, object)
                .special_effects
                .intersects(ability)
    }

    /// Whether carrying `object` changes luck.
    /// C: artifact.c:confers_luck()
    pub fn confers_luck(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        if o.kind == nethack_data::tables::ids::LUCKSTONE {
            return true;
        }
        o.artifact != 0 && self.has_special_ability(catalog, object, SPFX_LUCK)
    }

    /// C: artifact.c:get_artifact()
    pub(crate) fn artifact_entry<'a>(
        &self,
        catalog: &'a Catalog,
        object: ObjectId,
    ) -> &'a Artifact {
        let artifact_index = self.get(object).artifact as i16;
        let index = if artifact_index > 0
            && artifact_index < nethack_data::tables::ids::AFTER_LAST_ARTIFACT
        {
            artifact_index as usize
        } else {
            0
        };
        &catalog.artifacts.list[index]
    }

    /// Whether object `object`, wielded or worn, protects from damage type
    /// `damage_type`: an artifact's defense, or dragon armor's.
    /// C: artifact.c:defends()
    pub(crate) fn defends(
        &self,
        catalog: &Catalog,
        damage_type: DamageType,
        object: ObjectId,
    ) -> bool {
        use nethack_data::tables::ids::*;
        if self.get(object).artifact as i16 > 0
            && (self.get(object).artifact as i16) < AFTER_LAST_ARTIFACT
        {
            return self.artifact_entry(catalog, object).defense.damage_type == damage_type;
        }
        dragon_armor_defends(damage_type, self.get(object).kind)
    }

    /// Whether artifact `object` protects its carrier from damage type
    /// `damage_type`.
    /// C: artifact.c:defends_when_carried()
    pub(crate) fn defends_when_carried(
        &self,
        catalog: &Catalog,
        damage_type: DamageType,
        object: ObjectId,
    ) -> bool {
        let artifact_index = self.get(object).artifact as i16;
        artifact_index > 0
            && artifact_index < nethack_data::tables::ids::AFTER_LAST_ARTIFACT
            && self
                .artifact_entry(catalog, object)
                .carried_defense
                .damage_type
                == damage_type
    }
}

impl Catalog {
    /// Marks artifact `a` as found, or says why it cannot: only a damaged
    /// file holds an artifact that does not exist.
    /// C: artifact.c:found_artifact()
    fn found_artifact(&mut self, a: i32) -> Result<(), String> {
        if a < 1 || a > i32::from(NROFARTIFACTS) {
            Err(format!("found_artifact: invalid artifact index! ({a})"))
        } else if !self.artifacts.states[a as usize].exists {
            Err(format!("found_artifact: artifact doesn't exist yet? ({a})"))
        } else {
            self.artifacts.states[a as usize].found = true;
            Ok(())
        }
    }

    /// Adds artifact `m` to the discoveries, if it is not there yet:
    /// whether there was room, which only a damaged file leaves none of.
    /// C: artifact.c:discover_artifact()
    pub fn discover_artifact(&mut self, m: ArtifactNumber) -> bool {
        // Artifact 0 is stored as the empty slot it is in C.
        let entry = (m.0 != 0).then_some(m);
        match self
            .artifacts
            .discovered
            .iter_mut()
            .find(|d| d.is_none() || **d == entry)
        {
            Some(slot) => {
                *slot = entry;
                true
            }
            None => false,
        }
    }

    /// Whether artifact `m` is not yet among the discoveries.
    /// C: artifact.c:undiscovered_artifact()
    pub fn undiscovered_artifact(&self, m: ArtifactNumber) -> bool {
        // Artifact 0 matches the first empty slot, as in C.
        let entry = (m.0 != 0).then_some(m);
        for &d in &self.artifacts.discovered {
            if d == entry {
                return false;
            } else if d.is_none() {
                break;
            }
        }
        true
    }
}

/// How a blade that warns of `count` creatures glows, or what one feels of it
/// for 0.
/// C: artifact.c:glow_verb()
fn glow_verb(count: i32) -> &'static str {
    ["quiver", "flicker", "glimmer", "gleam"][glow_strength(count)]
}

/// C: artifact.c:glow_strength()
fn glow_strength(count: i32) -> usize {
    match count {
        ..=0 => 0,
        1..=4 => 1,
        5..=12 => 2,
        _ => 3,
    }
}

impl Game {
    /// Sting, Orcrist or Grimtooth warns of `count` creatures now, or -1 when
    /// the hero has just become blind or can see again.
    /// C: artifact.c:Sting_effects()
    /// C: artifact.c:glow_color()
    pub(crate) fn warning_blade_glows(&mut self, count: i32) {
        use nethack_data::tables::ids::{ART_GRIMTOOTH, ART_ORCRIST, ART_STING};
        let Some(blade) = self.hero_extras.worn.weapon else {
            return;
        };
        let artifact = ArtifactNumber(self.objects.get(blade).artifact as i16);
        if !matches!(artifact, ART_STING | ART_ORCRIST | ART_GRIMTOOTH) {
            return;
        }
        let name = self.bare_artifact_name(blade);
        let warned = self.context.warned_monster_count;
        let (old, new) = (glow_strength(warned), glow_strength(count));
        let blind = self.hero.blind();
        let was = glow_verb(if blind { 0 } else { warned });
        if count == -1 && warned > 0 {
            self.print_message(&format!("{name} is {was}ing."));
        } else if new > 0 && new != old {
            // Say first that the hero has arrived, if that is pending.
            self.report_materializing();
            if !blind {
                let glows = self
                    .objects
                    .object_tense(&self.catalog, blade, glow_verb(count));
                let color = self.hero.glow_color(&mut self.rng, artifact);
                let end = if new > old { '!' } else { '.' };
                self.print_message(&format!("{name} {glows} {color}{end}"));
            } else if old == 0 {
                let quivers = self
                    .objects
                    .object_tense(&self.catalog, blade, glow_verb(0));
                self.print_message(&format!("{name} {quivers} slightly."));
            }
        } else if count == 0 && warned > 0 {
            self.print_message(&format!("{name} stops {was}ing."));
        }
    }
}

impl Hero {
    /// How Sting, Orcrist or Grimtooth, artifact `number`, glows now.
    /// C: artifact.c:glow_verb()
    /// C: artifact.c:glow_color()
    pub(super) fn warning_glow(
        &self,
        context: &Context,
        rng: &mut GameRng,
        number: ArtifactNumber,
    ) -> String {
        let verb = glow_verb(context.warned_monster_count);
        format!("{verb}ing {}", self.glow_color(rng, number))
    }
}

impl HeroExtras {
    /// C macro: obj.h:u_wield_art()
    /// C: artifact.c:is_art()
    pub(crate) fn wields_artifact(&self, objects: &ObjectStore, artifact: ArtifactNumber) -> bool {
        self.worn
            .weapon
            .is_some_and(|w| ArtifactNumber(objects.get(w).artifact as i16) == artifact)
    }
}

impl ObjectStore {
    /// Whether `object` is any role's quest artifact.
    /// C: questpgr.c:is_quest_artifact()
    pub(crate) fn is_quest_artifact(&self, hero_extras: &HeroExtras, object: ObjectId) -> bool {
        let artifact = ArtifactNumber(self.get(object).artifact as i16);
        artifact != nethack_data::tables::ids::ART_NONARTIFACT
            && artifact == hero_extras.role.quest_artifact
    }

    /// The artifact that `object` is, if it is one.
    /// C: artifact.c:get_artifact()
    pub(crate) fn artifact_of(&self, catalog: &Catalog, object: ObjectId) -> Option<Artifact> {
        let number = self.get(object).artifact as i16;
        (number > 0 && number < AFTER_LAST_ARTIFACT)
            .then(|| catalog.artifacts.list[number as usize])
    }
}

impl Hero {
    /// C: artifact.c:glow_color()
    fn glow_color(&self, rng: &mut GameRng, number: ArtifactNumber) -> String {
        let color = if number == nethack_data::tables::ids::ART_GRIMTOOTH {
            "red"
        } else {
            "light blue"
        };
        self.hallucination_color(rng, Some(color)).to_string()
    }
}

impl ObjectStore {
    /// Whether `object` is Grimtooth, which is always poisoned.
    /// C: artifact.c:permapoisoned()
    pub(crate) fn is_permanently_poisoned(&self, object: ObjectId) -> bool {
        ArtifactNumber(i16::from(self.get(object).artifact)) == ART_GRIMTOOTH
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Object;
    use nethack_data::tables::OBJECTS;
    use nethack_data::tables::ids::ART_EXCALIBUR;
    use nethack_data::tables::ids::*;

    /// A catalog whose object descriptions are set up, as at the start of a game.
    fn started_catalog() -> Catalog {
        let mut catalog = Catalog::default();
        catalog.object_types.init_objects(&mut GameRng::new(1, 1));
        catalog
    }

    fn put(objects: &mut ObjectStore, kind: ObjectTypeId, artifact: ArtifactNumber) -> ObjectId {
        objects.insert(Object {
            id: objects.len() as u32 + 1,
            kind,
            class: OBJECTS[kind.index()].class,
            quantity: 1,
            artifact: artifact.0 as i8,
            ..Object::default()
        })
    }

    /// C's artiname() in artifact.c: numbers outside 1 to NROFARTIFACTS have
    /// no name.
    #[test]
    fn an_artifact_number_out_of_range_has_an_empty_name() {
        let list = &Catalog::default().artifacts.list;
        for (number, name) in [
            (-1, ""),
            (0, ""),
            (1, "Excalibur"),
            (7, "Sting"),
            (33, "The Eye of the Aethiopica"),
            (34, ""),
        ] {
            assert_eq!(artifact_name(list, number), name, "artifact {number}");
        }
    }

    /// C's artifact_name() in artifact.c: a leading "the " is skipped on both
    /// sides, the exact match ignores case, and the fuzzy one also ignores
    /// spaces and dashes.
    #[test]
    fn artifact_names_match_without_the_and_case() {
        let list = &Catalog::default().artifacts.list;
        let found = |name: &str, fuzzy| find_artifact_by_name(list, name.as_bytes(), fuzzy);
        assert_eq!(found("Excalibur", false), Some(("Excalibur", LONG_SWORD)));
        assert_eq!(found("eXcAlIbUr", false), Some(("Excalibur", LONG_SWORD)));
        assert_eq!(found("Excalibu", false), None);
        assert_eq!(
            found("orb of detection", false),
            Some(("The Orb of Detection", CRYSTAL_BALL))
        );
        assert_eq!(
            found("THE orb of fate", false),
            Some(("The Orb of Fate", CRYSTAL_BALL))
        );
        assert_eq!(found("frost-brand", false), None);
        assert_eq!(
            found("frost-brand", true),
            Some(("Frost Brand", LONG_SWORD))
        );
        assert_eq!(
            found("the orbof detection", true),
            Some(("The Orb of Detection", CRYSTAL_BALL))
        );
        assert_eq!(found("", false), None);
    }

    /// C's defends() in artifact.c for dragon armor: mail counts as its
    /// scales, each color resists its own damage types, silver none.
    #[test]
    fn dragon_armor_resists_its_color_s_damage() {
        let mail = |scales: ObjectTypeId| {
            ObjectTypeId(scales.0 - GRAY_DRAGON_SCALES.0 + GRAY_DRAGON_SCALE_MAIL.0)
        };
        let cases = [
            (AD_MAGM, GRAY_DRAGON_SCALES),
            (AD_HALU, GOLD_DRAGON_SCALES),
            (AD_FIRE, RED_DRAGON_SCALES),
            (AD_COLD, WHITE_DRAGON_SCALES),
            (AD_DRST, GREEN_DRAGON_SCALES),
            (AD_DISE, GREEN_DRAGON_SCALES),
            (AD_SLEE, ORANGE_DRAGON_SCALES),
            (AD_PLYS, ORANGE_DRAGON_SCALES),
            (AD_DISN, BLACK_DRAGON_SCALES),
            (AD_DRLI, BLACK_DRAGON_SCALES),
            (AD_ELEC, BLUE_DRAGON_SCALES),
            (AD_SLOW, BLUE_DRAGON_SCALES),
            (AD_ACID, YELLOW_DRAGON_SCALES),
            (AD_STON, YELLOW_DRAGON_SCALES),
        ];
        for (damage, scales) in cases {
            for kind in GRAY_DRAGON_SCALES.0..=YELLOW_DRAGON_SCALES.0 {
                let kind = ObjectTypeId(kind);
                let expected = kind == scales;
                assert_eq!(
                    dragon_armor_defends(damage, kind),
                    expected,
                    "{kind:?} {damage:?}"
                );
                assert_eq!(
                    dragon_armor_defends(damage, mail(kind)),
                    expected,
                    "mail of {kind:?} {damage:?}"
                );
            }
        }
        for damage in [AD_PHYS, AD_BLND, AD_WERE] {
            for kind in GRAY_DRAGON_SCALE_MAIL.0..=YELLOW_DRAGON_SCALES.0 {
                assert!(!dragon_armor_defends(damage, ObjectTypeId(kind)));
            }
        }
        assert!(!dragon_armor_defends(AD_FIRE, PLATE_MAIL));
        assert!(!dragon_armor_defends(AD_MAGM, CLOAK_OF_MAGIC_RESISTANCE));
    }

    /// C's defends() and defends_when_carried() in artifact.c: an artifact's
    /// own defense decides, even an empty one (damage type 0, AD_PHYS);
    /// other objects fall to the dragon armor rule, and only artifacts
    /// defend when carried.
    #[test]
    fn an_artifact_defends_by_its_own_entry() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        let excalibur = put(&mut objects, LONG_SWORD, ART_EXCALIBUR);
        let magicbane = put(&mut objects, ATHAME, ART_MAGICBANE);
        let sting = put(&mut objects, ELVEN_DAGGER, ART_STING);
        let mitre = put(&mut objects, HELM_OF_BRILLIANCE, ART_MITRE_OF_HOLINESS);
        let scales = put(&mut objects, RED_DRAGON_SCALES, ArtifactNumber(0));
        let defends = |damage, object| objects.defends(&catalog, damage, object);
        assert!(defends(AD_DRLI, excalibur));
        assert!(!defends(AD_MAGM, excalibur));
        assert!(defends(AD_MAGM, magicbane));
        assert!(defends(AD_PHYS, sting));
        assert!(!defends(AD_FIRE, mitre));
        assert!(defends(AD_FIRE, scales));
        assert!(!defends(AD_PHYS, scales));
        let carried = |damage, object| objects.defends_when_carried(&catalog, damage, object);
        assert!(carried(AD_FIRE, mitre));
        assert!(!carried(AD_MAGM, magicbane));
        assert!(!carried(AD_FIRE, scales));
        assert!(!carried(AD_PHYS, scales));
    }

    /// C's restrict_name() in artifact.c: a name is refused when it is a
    /// restricted or never-generated artifact's of a type the hero cannot
    /// tell from the object's, or any artifact's for a stack; the name is
    /// compared with case, after a leading "the ".
    #[test]
    fn only_restricted_artifact_names_or_stacks_are_refused() {
        let catalog = started_catalog();
        let mut objects = ObjectStore::default();
        let none = ArtifactNumber(0);
        let elven_dagger = put(&mut objects, ELVEN_DAGGER, none);
        let daggers = put(&mut objects, ELVEN_DAGGER, none);
        objects.get_mut(daggers).quantity = 2;
        let dagger = put(&mut objects, DAGGER, none);
        let long_sword = put(&mut objects, LONG_SWORD, none);
        let crystal_ball = put(&mut objects, CRYSTAL_BALL, none);
        let refused = |object, name: &str| objects.restrict_name(&catalog, object, name.as_bytes());
        assert!(!refused(elven_dagger, "Sting"));
        assert!(refused(daggers, "Sting"));
        assert!(!refused(dagger, "Sting"));
        assert!(refused(long_sword, "Excalibur"));
        assert!(!refused(long_sword, "excalibur"));
        assert!(!refused(long_sword, ""));
        assert!(refused(long_sword, "Frost Brand"));
        assert!(refused(crystal_ball, "the Orb of Detection"));
        assert!(refused(crystal_ball, "Orb of Fate"));
        assert!(!refused(crystal_ball, "orb of fate"));
    }

    /// C's discover_artifact() and undiscovered_artifact() in artifact.c:
    /// each artifact takes the first empty slot once; the search for one
    /// stops at the first empty slot, which artifact 0 matches.
    #[test]
    fn discovered_artifacts_fill_slots_in_order() {
        let mut catalog = Catalog::default();
        assert!(!catalog.undiscovered_artifact(ArtifactNumber(0)));
        assert!(catalog.undiscovered_artifact(ART_STING));
        assert!(catalog.discover_artifact(ART_STING));
        assert!(catalog.discover_artifact(ART_GRIMTOOTH));
        assert!(catalog.discover_artifact(ART_STING));
        assert_eq!(
            catalog.artifacts.discovered[..3],
            [Some(ART_STING), Some(ART_GRIMTOOTH), None]
        );
        assert!(!catalog.undiscovered_artifact(ART_STING));
        assert!(!catalog.undiscovered_artifact(ART_GRIMTOOTH));
        assert!(catalog.undiscovered_artifact(ART_ORCRIST));
        for number in 1..=NROFARTIFACTS {
            assert!(catalog.discover_artifact(ArtifactNumber(number)));
        }
        assert!(!catalog.undiscovered_artifact(ART_EYE_OF_THE_AETHIOPICA));
        // Every slot is full: C reports this with impossible().
        assert!(!catalog.discover_artifact(ArtifactNumber(0)));
    }

    /// C's glow_strength() and glow_verb() in artifact.c: none, 1 to 4,
    /// 5 to 12 and more creatures glow more and more.
    #[test]
    fn a_warning_blade_glows_by_how_many_it_warns_of() {
        for (count, strength, verb) in [
            (-1, 0, "quiver"),
            (0, 0, "quiver"),
            (1, 1, "flicker"),
            (4, 1, "flicker"),
            (5, 2, "glimmer"),
            (12, 2, "glimmer"),
            (13, 3, "gleam"),
            (i32::MAX, 3, "gleam"),
        ] {
            assert_eq!(glow_strength(count), strength, "count {count}");
            assert_eq!(glow_verb(count), verb, "count {count}");
        }
    }

    /// C's exist_artifact() in artifact.c: the type and the exact name must
    /// both match an artifact that exists; type 0 or an empty name never do.
    #[test]
    fn an_artifact_exists_only_by_its_type_and_exact_name() {
        let mut catalog = Catalog::default();
        assert!(!catalog.exist_artifact(ELVEN_DAGGER, "Sting"));
        catalog.artifacts.states[ART_STING.0 as usize].exists = true;
        assert!(catalog.exist_artifact(ELVEN_DAGGER, "Sting"));
        assert!(!catalog.exist_artifact(ELVEN_DAGGER, "sting"));
        assert!(!catalog.exist_artifact(DAGGER, "Sting"));
        assert!(!catalog.exist_artifact(ObjectTypeId(0), "Sting"));
        assert!(!catalog.exist_artifact(ELVEN_DAGGER, ""));
        assert_eq!(catalog.artifact_count(), 1);
    }

    /// C's confers_luck() and permapoisoned() in artifact.c: any luckstone and
    /// the artifacts with SPFX_LUCK change luck; only Grimtooth is always
    /// poisoned.
    #[test]
    fn luck_and_permanent_poison_come_from_the_entry() {
        let catalog = Catalog::default();
        let mut objects = ObjectStore::default();
        let luckstone = put(&mut objects, LUCKSTONE, ArtifactNumber(0));
        let heart = put(&mut objects, LUCKSTONE, ART_HEART_OF_AHRIMAN);
        let tsurugi = put(&mut objects, TSURUGI, ART_TSURUGI_OF_MURAMASA);
        let orb = put(&mut objects, CRYSTAL_BALL, ART_ORB_OF_FATE);
        let excalibur = put(&mut objects, LONG_SWORD, ART_EXCALIBUR);
        let grimtooth = put(&mut objects, ORCISH_DAGGER, ART_GRIMTOOTH);
        let dagger = put(&mut objects, ORCISH_DAGGER, ArtifactNumber(0));
        for (object, luck) in [
            (luckstone, true),
            (heart, true),
            (tsurugi, true),
            (orb, true),
            (excalibur, false),
            (grimtooth, false),
        ] {
            assert_eq!(objects.confers_luck(&catalog, object), luck, "{object:?}");
        }
        assert!(objects.is_permanently_poisoned(grimtooth));
        assert!(!objects.is_permanently_poisoned(dagger));
        assert!(!objects.is_permanently_poisoned(excalibur));
    }
}
