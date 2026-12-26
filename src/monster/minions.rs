// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from minion.c, priest.c and mondata.c. The
// Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2008.
// Copyright (c) Izchak Miller, Steve Linhart, 1989.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! Demons and angels: whom they summon, demons that can be bribed, and the
//! guardian angel of the Astral Plane.
//!
//! C: minion.c
//! C: priest.c

use crate::dungeon::teleport::RLOC_MSG;
use crate::end_of_game::game_panic;
use crate::game::A_NONE;
use crate::game::{Catalog, Game, MonsterId};
use crate::monster::names::{Article, EXACT_NAME};
use crate::monster::traits::Creature;
use crate::monster::{Monster, MonsterStore};
use crate::object::names::grammar::plural_suffix;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::GenerationFlags;
use nethack_data::tables::MonsterType;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// The four basic elementals.
/// C: elementals
const ELEMENTALS: [Species; 4] = [
    PM_AIR_ELEMENTAL,
    PM_FIRE_ELEMENTAL,
    PM_EARTH_ELEMENTAL,
    PM_WATER_ELEMENTAL,
];

/// What a creature like `t` is summoned in, as "cloud of smoke".
/// C: mondata.c:msummon_environ()
fn summoned_in(t: &MonsterType) -> &'static str {
    if t.symbol == S_ANGEL || t.symbol == S_LIGHT {
        return "flash of light";
    }
    match Species(t.index as i16) {
        PM_WATER_DEMON | PM_AIR_ELEMENTAL | PM_WATER_ELEMENTAL | PM_FOG_CLOUD | PM_ICE_VORTEX
        | PM_FREEZING_SPHERE => "cloud of vapor",
        PM_STEAM_VORTEX => "cloud of steam",
        PM_ENERGY_VORTEX | PM_SHOCKING_SPHERE => "shower of sparks",
        PM_EARTH_ELEMENTAL | PM_DUST_VORTEX => "cloud of dust",
        PM_FIRE_ELEMENTAL | PM_FIRE_VORTEX | PM_FLAMING_SPHERE => "ball of flame",
        _ => "cloud of smoke",
    }
}

/// The sign of an alignment, with `A_NONE` kept.
fn alignment_side(alignment: i8) -> i8 {
    if alignment == A_NONE {
        A_NONE
    } else {
        alignment.signum()
    }
}

impl Game {
    /// `summoner`, or the Wizard of Yendor if `None`, summons a monster or two:
    /// how many there are more.
    /// C: minion.c:msummon()
    pub(crate) fn summon_kin(&mut self, summoner: Option<MonsterId>) -> i32 {
        let (t, alignment, lawful_minion) = match summoner {
            Some(monster) => {
                let t = self.monsters.monster_type_of(&self.catalog, monster);
                if self
                    .hero_extras
                    .wields_artifact(&self.objects, ART_DEMONBANE)
                    && t.is_demon()
                {
                    if self.can_see_monster(monster) {
                        let name = self.monster_name_upper(monster);
                        self.print_message(&format!("{name} looks puzzled for a moment."));
                    }
                    return 0;
                }
                let m = self.monsters.get(monster);
                let extensions = m.extensions.as_ref();
                let alignment = if m.is_priest {
                    extensions
                        .and_then(|x| x.priest.as_ref())
                        .map_or(0, |p| p.shrine_alignment)
                } else if m.is_minion {
                    extensions
                        .and_then(|x| x.minion.as_ref())
                        .map_or(0, |e| e.alignment)
                } else {
                    alignment_side(t.alignment)
                };
                (
                    t,
                    alignment,
                    self.monsters.is_lawful_minion(&self.catalog, monster),
                )
            }
            None => {
                let t = self.catalog.monster_types[PM_WIZARD_OF_YENDOR.index()];
                (t, alignment_side(t.alignment), false)
            }
        };
        let own = Species(t.index as i16);
        let mut count = 0;
        // The number to summon: often two if `pairs`.
        let species = if t.is_demon_prince() || own == PM_WIZARD_OF_YENDOR {
            let species = if self.rng.below(20) == 0 {
                self.random_demon_prince(alignment)
            } else if self.rng.below(4) == 0 {
                self.random_demon_lord(alignment)
            } else {
                self.random_ordinary_demon(alignment)
            };
            count =
                self.catalog
                    .summoned_count(&mut self.rng, species, MonsterType::is_ordinary_demon);
            species
        } else if t.is_demon_lord() {
            let species = if self.rng.below(50) == 0 {
                self.random_demon_prince(alignment)
            } else if self.rng.below(20) == 0 {
                self.random_demon_lord(alignment)
            } else {
                self.random_ordinary_demon(alignment)
            };
            count =
                self.catalog
                    .summoned_count(&mut self.rng, species, MonsterType::is_ordinary_demon);
            species
        } else if own == PM_BONE_DEVIL {
            count = 1;
            Some(PM_SKELETON)
        } else if t.is_ordinary_demon() {
            count = 1;
            if self.rng.below(20) == 0 {
                self.random_demon_lord(alignment)
            } else if self.rng.below(6) == 0 {
                self.random_ordinary_demon(alignment)
            } else {
                Some(own)
            }
        } else if lawful_minion {
            let species = if t.is_lord() && self.rng.below(20) == 0 {
                self.lawful_lord()
            } else if t.is_lord() || self.rng.below(6) == 0 {
                self.random_lawful_minion()
            } else {
                Some(own)
            };
            count = self
                .catalog
                .summoned_count(&mut self.rng, species, |t| !t.is_lord());
            species
        } else if own == PM_ANGEL {
            // Non-lawful angels can also summon.
            let species = if self.rng.below(6) != 0 {
                Some(PM_ANGEL)
            } else {
                match alignment {
                    0 => Some(random_elemental(&mut self.rng)),
                    -1 | A_NONE => self.random_ordinary_demon(alignment),
                    _ => None,
                }
            };
            count = self
                .catalog
                .summoned_count(&mut self.rng, species, |t| !t.is_lord());
            species
        } else {
            None
        };
        let Some(mut species) = species else {
            return 0;
        };
        // Sanity checks.
        if self.catalog.monster_types[species.index()]
            .generation_flags
            .intersects(G_UNIQ)
        {
            count = count.min(1);
        }
        // If this demon is unique and being re-summoned, try another.
        if self.catalog.species_is_gone(species) {
            let Some(other) = self.random_ordinary_demon(alignment) else {
                return 0;
            };
            species = other;
        }
        // Some candidates can generate a group of monsters.
        let census = self.monster_census(false);
        let mut flashed = false;
        let mut came = false;
        let hero = self.hero.position;
        while count > 0 {
            if let Some(made) = self.make_monster(Some(species), hero, MM_EMIN | MM_NOMSG) {
                came = true;
                // An angel's alignment should match the summoner.
                if species == PM_ANGEL {
                    // Renegade if same alignment but not peaceful or peaceful
                    // but different alignment.
                    let peaceful = self.monsters.get(made).peaceful;
                    let renegade = (alignment != self.hero.alignment.kind) != !peaceful;
                    self.monsters.make_minion(made, alignment, renegade);
                }
                let t = self.monsters.monster_type_of(&self.catalog, made);
                let m = self.monsters.get(made);
                let (x, y) = (m.position.x, m.position.y);
                if t.symbol == S_ANGEL && !self.hero.blind() {
                    self.show_transient_light(Coord { x, y });
                    flashed = true;
                }
                if count == 1 && self.can_see_monster(made) {
                    let name = self.a_monster_name_upper(made);
                    let environment = summoned_in(&t);
                    self.print_message(&format!("{name} appears in a {environment}!"));
                }
            }
            count -= 1;
        }
        if flashed {
            self.transient_light_cleanup();
        }
        // How many monsters exist now compared to before?
        if came {
            self.monster_census(false) - census
        } else {
            0
        }
    }

    /// The god of `alignment` sends a minion against the hero, with a speech
    /// if `talks`.
    /// C: minion.c:summon_minion()
    pub(crate) fn god_summons_minion(&mut self, alignment: i8, talks: bool) {
        let species = match alignment {
            1 => self.random_lawful_minion(),
            0 => Some(random_elemental(&mut self.rng)),
            _ => self.random_ordinary_demon(alignment),
        };
        let Some(species) = species else { return };
        let hero = self.hero.position;
        let plain = matches!(
            species,
            PM_SHOPKEEPER | PM_GUARD | PM_ALIGNED_CLERIC | PM_HIGH_CLERIC
        );
        let flags = if plain { MM_NOMSG } else { MM_EMIN | MM_NOMSG };
        let Some(minion) = self.make_monster(Some(species), hero, flags) else {
            return;
        };
        if !plain {
            self.monsters.make_minion(minion, alignment, false);
        }
        if talks {
            let god = self.hero_extras.alignment_god_name(alignment);
            if self.hero.deaf() {
                let gods = crate::object::names::grammar::possessive(god);
                self.you_feel(&format!("{gods} booming voice:"));
            } else {
                self.print_message_the(&format!("voice of {god} booms:"));
            }
            self.verbalize("Thou shalt pay for thine indiscretion!");
            if self.can_spot_monster(minion) {
                let name = self.a_monster_name_upper(minion);
                self.print_message(&format!("{name} appears before you."));
            }
            self.monsters.get_mut(minion).strategy &= !STRAT_APPEARMSG;
        }
        // The alignment it is worth stays: the player was naughty.
        self.monsters.get_mut(minion).peaceful = false;
    }

    /// Peaceful `demon` speaks to the hero, and may want a bribe; true if it
    /// won't attack.
    /// C: minion.c:demon_talk()
    pub(super) fn demon_talks(&mut self, demon: MonsterId) -> bool {
        if self
            .hero_extras
            .wields_artifact(&self.objects, ART_EXCALIBUR)
            || self
                .hero_extras
                .wields_artifact(&self.objects, ART_DEMONBANE)
        {
            if self.can_spot_monster(demon) {
                let name = self.a_monster_name_upper(demon);
                self.print_message(&format!("{name} looks very angry."));
            } else {
                self.you_feel("tension building.");
            }
            let m = self.monsters.get_mut(demon);
            m.peaceful = false;
            m.tameness = 0;
            let (x, y) = (m.position.x, m.position.y);
            self.set_malign(demon);
            self.update_location(x, y);
            return false;
        }
        if self.hero.hunger_state == FAINTED {
            self.revive_if_fainted();
        } else {
            self.stop_occupation();
            if self.context.multi_turn > 0 {
                self.set_multi_turn(0);
                self.end_multi_turn(None);
            }
        }
        let t = self.monsters.monster_type_of(&self.catalog, demon);
        // Slight advantage given.
        if t.is_demon_prince() && self.monsters.get(demon).invisible {
            let unseen = !self.can_spot_monster(demon);
            let m = self.monsters.get_mut(demon);
            m.invisible = false;
            m.permanently_invisible = false;
            let (x, y) = (m.position.x, m.position.y);
            if unseen && self.can_spot_monster(demon) {
                let name = self.a_monster_name_upper(demon);
                self.print_message(&format!("{name} appears before you."));
                self.monsters.get_mut(demon).strategy &= !STRAT_APPEARMSG;
            }
            self.update_location(x, y);
        }
        if self.creature_type(Creature::Hero).symbol == S_DEMON {
            // Won't blackmail their own.
            if !self.hero.deaf() {
                let name = self.a_monster_name_upper(demon);
                let sibling = if self.flags.female {
                    "Sister"
                } else {
                    "Brother"
                };
                self.print_message(&format!("{name} says, \"Good hunting, {sibling}.\""));
            } else if self.can_see_monster(demon) {
                let name = self.a_monster_name_upper(demon);
                let says = self.hero.speaking_verb();
                self.print_message(&format!("{name} {says} something."));
            }
            if !self.teleport_restricted(demon) {
                self.relocate_monster_with(demon, RLOC_MSG);
            }
            return true;
        }
        let cash = self.hero_extras.money_count(&self.objects);
        let at_home = self.topology.in_hell(self.hero.level)
            && self.monsters.get(demon).shapeshifter_species == NON_PM;
        let share = i64::from(self.rng.roll(80)) + if at_home { 20 } else { 0 };
        let same_side = self.hero.alignment.kind.signum() == t.alignment.signum();
        let mut demand = cash * share / (100 * (1 + i64::from(same_side)));
        if demand == 0 || self.context.multi_turn < 0 {
            // The hero has no gold or can't move.
            self.monsters.get_mut(demon).peaceful = false;
            self.set_malign(demon);
            return false;
        }
        let deaf = self.hero.deaf();
        // The demand is unmeetable if the monster has the Amulet, or if the
        // hero cannot hear it.
        if self.monsters.monster_has_amulet(&self.objects, demon) || deaf {
            demand = cash + i64::from(self.rng.range(1000, 125));
        }
        if !deaf {
            let name = self.a_monster_name_upper(demon);
            let currency = self.hero.currency(&mut self.rng, demand);
            self.print_message(&format!(
                "{name} demands {demand} {currency} for safe passage."
            ));
        } else if self.can_see_monster(demon) {
            let name = self.a_monster_name_upper(demon);
            self.print_message(&format!("{name} seems to be demanding something."));
        }
        let offer = if deaf {
            0
        } else {
            self.bribe_monster(demon, "How much will you offer?")
        };
        let how = if !deaf && offer >= demand {
            "vanishes, laughing about cowardly mortals."
        } else if offer > 0
            && i64::from(self.rng.roll(5 * i32::from(self.current_attribute(A_CHA))))
                > demand - offer
        {
            "scowls at you menacingly, then vanishes."
        } else {
            let name = self.a_monster_name_upper(demon);
            self.print_message(&format!("{name} gets angry..."));
            self.monsters.get_mut(demon).peaceful = false;
            self.set_malign(demon);
            return false;
        };
        let name = self.a_monster_name_upper(demon);
        self.print_message(&format!("{name} {how}"));
        // The log reveals what a hallucinating hero can't tell.
        let name = self.monster_name_with(demon, Article::A, None, EXACT_NAME, false);
        let s = plural_suffix(offer);
        let text = format!("bribed {name} with {offer} zorkmid{s} for safe passage");
        self.live_log(crate::command::chronicle::LOG_UNIQUE_MONSTER, &text);
        self.remove_monster(demon);
        true
    }

    /// The hero offers `monster` gold: how much they give.
    /// C: minion.c:bribe()
    pub(super) fn bribe_monster(&mut self, monster: MonsterId, prompt: &str) -> i64 {
        let money = self.hero_extras.money_count(&self.objects);
        let answer = self.ask_line(prompt);
        let mut offer = leading_number(&answer);
        if offer < 0 {
            let name = self.monster_name(monster);
            self.you(&format!("try to shortchange {name}, but fumble."));
            return 0;
        } else if offer == 0 {
            self.you("refuse.");
            return 0;
        } else if offer >= money {
            let name = self.monster_name(monster);
            self.you(&format!("give {name} all your gold."));
            offer = money;
        } else {
            let name = self.monster_name(monster);
            let currency = self.hero.currency(&mut self.rng, offer);
            self.you(&format!("give {name} {offer} {currency}."));
        }
        self.pay_monster(monster, offer);
        self.display.state.update_status = true;
        offer
    }

    /// One of the demons `first` to `last`, of `alignment` unless that is
    /// `A_NONE`.
    fn random_named_demon(
        &mut self,
        first: Species,
        last: Species,
        alignment: i8,
    ) -> Option<Species> {
        if self.topology.in_endgame(self.hero.level) {
            return None;
        }
        for _ in 0..20 {
            let species = Species(
                self.rng
                    .range(i32::from(last.0 + 1 - first.0), i32::from(first.0))
                    as i16,
            );
            let side = self.catalog.monster_types[species.index()]
                .alignment
                .signum();
            if !self.catalog.species_is_gone(species)
                && (alignment == A_NONE || side == alignment.signum())
            {
                return Some(species);
            }
        }
        None
    }

    /// C: minion.c:dprince()
    fn random_demon_prince(&mut self, alignment: i8) -> Option<Species> {
        self.random_named_demon(PM_ORCUS, PM_DEMOGORGON, alignment)
            .or_else(|| self.random_demon_lord(alignment))
    }

    /// C: minion.c:dlord()
    pub(crate) fn random_demon_lord(&mut self, alignment: i8) -> Option<Species> {
        self.random_named_demon(PM_JUIBLEX, PM_YEENOGHU, alignment)
            .or_else(|| self.random_ordinary_demon(alignment))
    }

    /// C: minion.c:llord()
    fn lawful_lord(&mut self) -> Option<Species> {
        if self.catalog.species_is_gone(PM_ARCHON) {
            self.random_lawful_minion()
        } else {
            Some(PM_ARCHON)
        }
    }

    /// C: minion.c:lminion()
    fn random_lawful_minion(&mut self) -> Option<Species> {
        for _ in 0..20 {
            if let Some(species) = self.random_species_of_class(S_ANGEL, GenerationFlags::empty())
                && !self.catalog.monster_types[species.index()].is_lord()
            {
                return Some(species);
            }
        }
        None
    }

    /// A demon that is no lord or prince, of `alignment`; `A_NONE` is for any.
    /// C: minion.c:ndemon()
    pub(crate) fn random_ordinary_demon(&mut self, alignment: i8) -> Option<Species> {
        self.random_aligned_species_of_class(S_DEMON, GenerationFlags::empty(), alignment)
            .filter(|&species| self.catalog.monster_types[species.index()].is_ordinary_demon())
    }

    /// The hero's guardian `angel` has been affected by conflict, so abandons
    /// them; `None` if it hasn't been created yet.
    /// C: minion.c:lose_guardian_angel()
    pub(super) fn lose_guardian_angel(&mut self, angel: Option<MonsterId>) {
        if let Some(angel) = angel {
            if self.can_spot_monster(angel) {
                let name = self.monster_name_upper(angel);
                if self.hero.deaf() {
                    self.print_message(&format!("{name} vanishes!"));
                } else {
                    self.print_message(&format!("{name} rebukes you, saying:"));
                    self.verbalize("Since you desire conflict, have some more!");
                }
            }
            self.remove_monster(angel);
        }
        // Create 2 to 4 hostile angels to replace the lost guardian.
        let hero = self.hero.position;
        for _ in 0..self.rng.range(3, 2) {
            if let Some(at) = self.nearby_position(hero, PM_ANGEL) {
                let alignment = self.hero.alignment.kind;
                self.make_roamer(Some(PM_ANGEL), alignment, at, false);
            }
        }
    }

    /// The hero has just entered the Astral Plane, and gets a tame guardian
    /// angel if worthy.
    /// C: minion.c:gain_guardian_angel()
    pub(crate) fn gain_guardian_angel(&mut self) {
        self.hear_again(); // Attempt to cure any deafness now.
        let deaf = self.hero.deaf();
        if self.hero.conflict() {
            if deaf {
                self.you_feel("a booming voice:");
            } else {
                self.print_message("A voice booms:");
            }
            self.verbalize("Thy desire for conflict shall be fulfilled!");
            // Send in some hostile angels instead.
            self.lose_guardian_angel(None);
            return;
        }
        if self.hero.alignment.record <= 8 {
            return; // Not fervent.
        }
        if deaf {
            self.you_feel("a soft voice:");
        } else {
            self.print_message("A voice whispers:");
        }
        self.verbalize("Thou hast been worthy of me!");
        let hero = self.hero.position;
        let alignment = self.hero.alignment.kind;
        let Some(angel) = self
            .nearby_position(hero, PM_ANGEL)
            .and_then(|at| self.make_roamer(Some(PM_ANGEL), alignment, at, true))
        else {
            return;
        };
        let m = self.monsters.get_mut(angel);
        m.strategy &= !STRAT_APPEARMSG;
        let (x, y) = (m.position.x, m.position.y);
        // The one case where a tame monster has no pet memory. It is not tamed
        // for a hero who never had a pet, whose conduct it would break.
        if self.hero.conduct.pets != 0 {
            self.monsters.get_mut(angel).tameness = 10;
            self.hero.conduct.pets += 1;
        }
        self.update_location(x, y);
        if self.hero.blind() {
            self.you_feel("the presence of a friendly angel near you.");
        } else {
            self.print_message("An angel appears near you.");
        }
        // Make it strong enough against endgame foes.
        let level = self.rng.range(8, 15);
        let hit_points = self.rng.dice(level, 10) + 30 + self.rng.roll(30);
        let m = self.monsters.get_mut(angel);
        m.level = level as u8;
        m.max_hit_points = hit_points;
        m.hit_points = hit_points;
        let weapon = self.select_melee_weapon(angel).unwrap_or_else(|| {
            let saber = self.make_object(SILVER_SABER, false, false);
            if self.monster_pick_up(angel, saber) {
                game_panic("merged weapon?");
            }
            saber
        });
        self.bless(weapon);
        if self.objects.get(weapon).special < 4 {
            let extra = self.rng.roll(4);
            self.objects.get_mut(weapon).special += extra as i8;
        }
        let reflects = self
            .monsters
            .which_armor(&self.objects, angel, W_ARMS)
            .is_some_and(|shield| self.objects.get(shield).kind == SHIELD_OF_REFLECTION);
        if !reflects {
            self.give_monster_object(angel, AMULET_OF_REFLECTION);
            self.monster_wear(angel, true);
        }
    }
}

impl MonsterStore {
    /// Whether monster `monster` is a minion of a lawful god.
    /// C macro: monst.h:is_lminion()
    pub(crate) fn is_lawful_minion(&self, catalog: &Catalog, monster: MonsterId) -> bool {
        catalog.minion_is_lawful(self.get(monster))
    }
}

fn random_elemental(rng: &mut GameRng) -> Species {
    ELEMENTALS[rng.below(ELEMENTALS.len() as i32) as usize]
}

impl MonsterStore {
    /// Makes `monster` a minion of the god of `alignment`.
    fn make_minion(&mut self, monster: MonsterId, alignment: i8, renegade: bool) {
        let m = self.get_mut(monster);
        m.is_minion = true;
        let info = m
            .extensions
            .as_mut()
            .and_then(|x| x.minion.as_mut())
            .expect("callers made the monster with MM_EMIN, which gives it its record");
        info.alignment = alignment;
        info.renegade = renegade;
    }
}

impl Catalog {
    /// Whether no more monsters of type `species` can appear.
    pub(crate) fn species_is_gone(&self, species: Species) -> bool {
        self.monster_vitals[species.index()]
            .flags
            .intersects(G_GONE)
    }

    /// C macro: monst.h:is_lminion()
    /// C: priest.c:mon_aligntyp()
    pub(crate) fn minion_is_lawful(&self, monster: &Monster) -> bool {
        let alignment = if monster.is_priest {
            monster
                .extensions
                .as_ref()
                .and_then(|x| x.priest.as_ref())
                .map_or(0, |e| e.shrine_alignment)
        } else if monster.is_minion {
            monster
                .extensions
                .as_ref()
                .and_then(|x| x.minion.as_ref())
                .map_or(0, |e| e.alignment)
        } else {
            self.monster_types[monster.species.index()].alignment
        };
        self.monster_types[monster.species.index()].is_minion()
            && alignment != crate::game::A_NONE
            && alignment > 0
    }

    /// Two of `species` are summoned one time in four if `may_pair` allows it,
    /// else one.
    fn summoned_count(
        &self,
        rng: &mut GameRng,
        species: Option<Species>,
        may_pair: fn(&MonsterType) -> bool,
    ) -> i32 {
        let Some(species) = species else { return 1 };
        let pairs = rng.below(4) == 0 && may_pair(&self.monster_types[species.index()]);
        if pairs { 2 } else { 1 }
    }
}

/// The number that `text` starts with, as C's `sscanf("%ld")` reads it; 0 if
/// it has none.
fn leading_number(text: &str) -> i64 {
    let text = text.trim_start();
    let digits = text.trim_start_matches(['+', '-']);
    let signs = text.len() - digits.len();
    let length = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    if signs > 1 || length == 0 {
        return 0;
    }
    text[..signs + length].parse().unwrap_or_else(|_| {
        // Too long for it, which C's library clamps.
        if text.starts_with('-') {
            i64::MIN
        } else {
            i64::MAX
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nethack_data::tables::MONSTERS;

    /// C's msummon_environ() in mondata.c, as msummon() prints it: every
    /// 'A' and 'y' comes in a flash of light, a few types in their own
    /// element, the rest in smoke.
    #[test]
    fn summoned_monsters_arrive_in_their_element() {
        for (species, expected) in [
            (PM_ANGEL, "flash of light"),
            (PM_ALEAX, "flash of light"),
            (PM_BLACK_LIGHT, "flash of light"),
            (PM_WATER_DEMON, "cloud of vapor"),
            (PM_FOG_CLOUD, "cloud of vapor"),
            (PM_FREEZING_SPHERE, "cloud of vapor"),
            (PM_STEAM_VORTEX, "cloud of steam"),
            (PM_SHOCKING_SPHERE, "shower of sparks"),
            (PM_DUST_VORTEX, "cloud of dust"),
            (PM_FLAMING_SPHERE, "ball of flame"),
            (PM_SALAMANDER, "cloud of smoke"),
            (PM_BALROG, "cloud of smoke"),
        ] {
            assert_eq!(
                summoned_in(&MONSTERS[species.index()]),
                expected,
                "{species:?}"
            );
        }
    }

    #[test]
    fn offers_are_read_as_scanf_reads_them() {
        assert_eq!(leading_number(" 120 zm"), 120);
        assert_eq!(leading_number("-5"), -5);
        assert_eq!(leading_number("+7"), 7);
        assert_eq!(leading_number("--7"), 0);
        assert_eq!(leading_number("\u{1b}"), 0);
        assert_eq!(leading_number("99999999999999999999"), i64::MAX);
    }
}
