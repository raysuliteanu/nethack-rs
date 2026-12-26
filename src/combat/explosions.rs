// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from explode.c, timeout.c and dothrow.c. The
// Git history records each change and its date.
//
// Copyright (C) 1990 by Ken Arromdee
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Explosions, and things flying apart from one.
//!
//! C: explode.c

use crate::dungeon::level::Level;
use crate::dungeon::level::Terrain;
use crate::dungeon::level::is_on_map;
use crate::end_of_game::{Death, Killer};
use crate::game::Catalog;
use crate::game::Hero;
use crate::game::{Game, MonsterId, ObjectId};
use crate::interface::message::{PLNMSG_CAUGHT_IN_EXPLOSION, PLNMSG_TOWER_OF_FLAME};
use crate::monster::creation::APPEARANCE_NOTHING;
use crate::monster::death::{XKILL_GIVEMSG, XKILL_NOCONDUCT, XKILL_NOCORPSE, XKILL_NOMSG};
use crate::monster::names::species_name;
use crate::monster::traits::Creature;
use crate::object::names::grammar::{an, possessive};
use crate::program::Program;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Attack;
use nethack_data::tables::DamageType;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// What explodes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BlastSource<'a> {
    /// A spell, breath or anything else C gives no class.
    Magic,
    /// A wand of this type that breaks.
    /// C: WAND_CLASS
    Wand(ObjectTypeId),
    /// C: BURNING_OIL
    BurningOil,
    /// C: SCROLL_CLASS
    Scroll,
    /// C: TRAP_EXPLODE
    Trap,
    /// The hero, in a form that explodes.
    Hero,
    /// A monster, whose explosion has this name.
    /// C: MON_EXPLODE
    Monster(&'a str),
}

impl BlastSource<'_> {
    /// The object class that C's `resist()` takes for it.
    fn resisted_class(self) -> i8 {
        match self {
            BlastSource::Magic => 0,
            BlastSource::Wand(_) => WAND_CLASS,
            BlastSource::Scroll => SCROLL_CLASS,
            BlastSource::BurningOil => BURNING_OIL,
            BlastSource::Hero | BlastSource::Monster(_) => MON_EXPLODE,
            BlastSource::Trap => TRAP_EXPLODE,
        }
    }
}

/// What an explosion looks like.
/// C: enum explosion_types
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BlastLook {
    Noxious,
    Magical,
    Fiery,
    Frosty,
}

impl BlastLook {
    /// C macro: display.h:explosion_to_glyph()
    fn glyph(self, symbol: u32) -> i32 {
        let first = match self {
            BlastLook::Noxious => GLYPH_EXPLODE_NOXIOUS_OFF,
            BlastLook::Magical => GLYPH_EXPLODE_MAGICAL_OFF,
            BlastLook::Fiery => GLYPH_EXPLODE_FIERY_OFF,
            BlastLook::Frosty => GLYPH_EXPLODE_FROSTY_OFF,
        };
        first + (symbol - S_expl_tl) as i32
    }

    /// How an explosion that does `damage_type` looks.
    /// C: explode.c:adtyp_to_expltype()
    pub(super) fn of_damage(damage_type: DamageType) -> Self {
        match damage_type {
            AD_ELEC | AD_SPEL | AD_DREN | AD_ENCH => BlastLook::Magical,
            AD_COLD => BlastLook::Frosty,
            AD_DRST | AD_DRDX | AD_DRCO | AD_DISE | AD_PEST | AD_PHYS => BlastLook::Noxious,
            _ => BlastLook::Fiery,
        }
    }
}

/// The kind of an explosion that is only force.
/// C: PHYS_EXPL_TYPE
pub(crate) const FORCE_BLAST: i32 = -1;
/// What C passes for a monster's or nobody's fireball.
pub(crate) const MONSTER_FIREBALL: i32 = -11;

/// The direction type of wands that send a ray.
/// C: RAY
const RAY: u8 = 3;

/// One square of an explosion: its column and row in the picture, and who
/// there is immune.
#[derive(Clone, Copy, Debug)]
struct BlastSquare {
    /// The hero's own blast, inside what engulfs them.
    inside_engulfer: bool,
    at: Coord,
    symbol: u32,
    monster_immune: bool,
    hero_immune: bool,
}

/// C: explosion[][]
const PICTURE: [[u32; 3]; 3] = [
    [S_expl_tl, S_expl_ml, S_expl_bl],
    [S_expl_tc, S_expl_mc, S_expl_bc],
    [S_expl_tr, S_expl_mr, S_expl_br],
];

/// A thing that [`Game::scatter_objects`] sends flying.
/// C: struct scatter_chain
struct Fragment {
    object: Option<ObjectId>,
    at: Coord,
    dx: i16,
    dy: i16,
    range: i32,
    stopped: bool,
}

impl Game {
    /// Whether `creature` is immune to the damage of an explosion.
    /// C: explode.c:explosionmask()
    fn immune_to_blast(
        &self,
        creature: Creature,
        damage_type: DamageType,
        source: BlastSource,
    ) -> bool {
        match damage_type {
            AD_MAGM => self.resists_magic(creature),
            AD_FIRE => self.resists_fire(creature),
            AD_COLD => self.resists_cold(creature),
            AD_DISN if matches!(source, BlastSource::Wand(_)) => {
                let t = self.creature_type(creature);
                t.nonliving()
                    || t.is_demon()
                    || matches!(creature, Creature::Monster(m)
                        if self.monsters.get(m).is_vampire_shapeshifter())
            }
            AD_DISN => self.resists_disintegration(creature),
            AD_ELEC => self.resists_shock(creature),
            AD_DRST => self.resists_poison(creature),
            AD_ACID => self.resists_acid(creature),
            _ => false,
        }
    }

    /// An explosion at (`x`, `y`), of `damage`. `kind` is C's beam type:
    /// negative if not the hero's doing, or [`FORCE_BLAST`]. Whoever is at
    /// the middle dies by the hero's hand if `hero_aimed`.
    /// C: explode.c:explode()
    #[allow(clippy::too_many_arguments)] // C's parameters
    pub(crate) fn explode(
        &mut self,
        x: i16,
        y: i16,
        kind: i32,
        damage: i32,
        source: BlastSource,
        look: BlastLook,
        hero_aimed: bool,
    ) {
        let mut kind = kind;
        let mut hero_damage = damage;
        let mut exploding: Option<ObjectTypeId> = None;
        match source {
            BlastSource::Wand(wand) => {
                if kind < 0 {
                    exploding = Some(wand);
                    let ray = self.catalog.object_types.types[wand.index()].direction == RAY;
                    // Most attack wands produce specific explosions; other
                    // types produce a generic magical explosion.
                    kind = if ray && wand != WAN_DIGGING && wand != WAN_SLEEP {
                        i32::from(wand.0 - WAN_MAGIC_MISSILE.0)
                    } else {
                        0
                    };
                }
                match self.hero_extras.role.species {
                    PM_CLERIC | PM_MONK | PM_WIZARD => hero_damage /= 5,
                    PM_HEALER | PM_KNIGHT => hero_damage /= 2,
                    _ => {}
                }
            }
            BlastSource::BurningOil => exploding = Some(POT_OIL),
            BlastSource::Scroll => exploding = Some(SCR_FIRE),
            BlastSource::Trap => kind = 0, // Hardcoded to generic magic explosion.
            BlastSource::Magic | BlastSource::Hero | BlastSource::Monster(_) => {}
        }
        let aimed_at = self.level.monster_at_position(x, y).filter(|_| hero_aimed);
        // If hero is engulfed and caused the explosion, only hero and engulfer
        // will be affected.
        let inside_engulfer = self.hero.swallowed && kind >= 0;
        // Held but not engulfed implies holder is reaching into second spot so
        // might get hit by double damage.
        let held = self.hero.stuck_to.filter(|_| !self.hero.swallowed);
        let grabbing = self.hero.is_polymorphed() && self.creature_type(Creature::Hero).sticks();
        let grabbed = held.is_some() && !grabbing;
        // Where what the hero holds is.
        let grabbed_at = held.filter(|_| grabbing).map(|m| {
            let m = self.monsters.get(m);
            (m.position.x, m.position.y)
        });
        let hallucinated = matches!(source, BlastSource::Monster(_)) && self.hero.hallucination();
        let (mut name, damage_type) = if kind == FORCE_BLAST {
            (String::new(), AD_PHYS)
        } else {
            let (name, damage_type) = match kind.abs() % 10 {
                0 => ("magical blast", AD_MAGM),
                1 => (
                    match source {
                        BlastSource::BurningOil => "burning oil",
                        BlastSource::Scroll => "tower of flame",
                        _ => "fireball",
                    },
                    AD_FIRE,
                ),
                2 => ("ball of cold", AD_COLD),
                4 if matches!(source, BlastSource::Wand(_)) => ("death field", AD_DISN),
                4 => ("disintegration field", AD_DISN),
                5 => ("ball of lightning", AD_ELEC),
                6 => ("poison gas cloud", AD_DRST),
                7 => ("splash of acid", AD_ACID),
                _ => {
                    self.impossible(&format!("explosion base type {kind}?"));
                    return;
                }
            };
            (name.to_owned(), damage_type)
        };
        // For a shapeshifter that exploded in another form, the messages name
        // the explosion of that form.
        let mut unmorphed = None;
        if let BlastSource::Monster(explosion) = source {
            name = explosion.to_owned();
            unmorphed = ["morphed into an ", "morphed into a "]
                .iter()
                .find_map(|marker| {
                    explosion
                        .find(marker)
                        .map(|at| &explosion[at + marker.len()..])
                })
                .map(|form| format!("{} explosion", possessive(form)));
        }

        // Who is there, and what is seen.
        let (mut any_shield, mut visible) = (false, false);
        let mut squares = Vec::new();
        for (i, column) in PICTURE.iter().enumerate() {
            for (j, &symbol) in column.iter().enumerate() {
                let at = Coord {
                    x: x + i as i16 - 1,
                    y: y + j as i16 - 1,
                };
                if !is_on_map(at.x, at.y) {
                    continue;
                }
                let here = self.hero.is_at(at.x, at.y);
                let hero_immune = here && self.immune_to_blast(Creature::Hero, damage_type, source);
                let monster = self
                    .level
                    .monster_in_blast(&self.hero, at)
                    .filter(|&m| !self.monsters.get(m).is_dead());
                let monster_immune = monster.is_some_and(|m| {
                    self.immune_to_blast(Creature::Monster(m), damage_type, source)
                });
                let seen = self.display.vision.can_see_location(at.x, at.y);
                match monster {
                    Some(m) if seen && !self.can_spot_monster(m) => {
                        self.map_invisible(at.x, at.y);
                    }
                    None => {
                        self.unmap_invisible(at.x, at.y);
                    }
                    _ => {}
                }
                visible |= seen;
                any_shield |= hero_immune || monster_immune;
                squares.push(BlastSquare {
                    inside_engulfer,
                    at,
                    symbol,
                    monster_immune,
                    hero_immune,
                });
            }
        }
        let mut told = false;
        if visible {
            self.show_explosion(&squares, look, any_shield);
        } else {
            if matches!(source, BlastSource::Monster(_) | BlastSource::Trap) {
                name = "explosion".to_owned();
            }
            if !self.hero.deaf() && source != BlastSource::Scroll {
                self.you_hear("a blast.");
                told = true;
            }
        }
        if !self.hero.deaf() && !told {
            self.print_message("Boom!");
        }

        let mut shop_damage = false;
        // Whether the hero is hurt, or only their things.
        let mut caught: Option<bool> = None;
        if damage != 0 {
            for square in &squares {
                let at = square.at;
                if self.hero.is_at(at.x, at.y) {
                    caught = Some(!square.hero_immune);
                    // If the player is attacking via polyself into something
                    // with an explosion attack, leave them (and their gear)
                    // unharmed, to avoid punishing them from using such
                    // polyforms creatively.
                    if !self.context.action.monster_moving && source == BlastSource::Hero {
                        caught = None;
                    }
                } else if inside_engulfer {
                    // For inside_engulfer, only the hero's square is affected.
                    continue;
                }
                // Affect the floor unless the player caused the explosion from
                // inside their engulfer.
                if !self.hero.swallowed || self.context.action.monster_moving {
                    shop_damage |= self.zap_over_floor(at.x, at.y, kind, false, exploding).1;
                }
                let Some(monster) = self.level.monster_in_blast(&self.hero, at) else {
                    continue;
                };
                if hallucinated {
                    name = self
                        .program
                        .hallucinated_explosion(&self.catalog, &mut self.rng, 20);
                }
                self.blast_hits_monster(
                    monster,
                    square,
                    (x, y),
                    damage,
                    damage_type,
                    source,
                    grabbed,
                    aimed_at == Some(monster),
                    unmorphed.as_deref().unwrap_or(&name),
                );
            }
        }
        if let Some(hurt) = caught {
            if self.flags.verbose && (kind < 0 || source != BlastSource::Scroll) {
                if hallucinated {
                    name =
                        self.program
                            .hallucinated_explosion(&self.catalog, &mut self.rng, i32::MAX);
                }
                let shown = unmorphed.as_deref().unwrap_or(&name);
                self.you(&format!("are caught in the {shown}!"));
                self.options.instance_flags.last_msg = PLNMSG_CAUGHT_IN_EXPLOSION;
            }
            if damage_type == AD_FIRE {
                self.burn_away_slime();
            }
            if self.hero.properties[INVULNERABLE].intrinsic != 0 {
                hero_damage = 0;
                self.you("are unharmed!");
            } else if matches!(damage_type, AD_PHYS | AD_ACID) {
                hero_damage = self.hero.maybe_half_physical_damage(hero_damage);
            }
            if damage_type == AD_FIRE {
                self.burn_armor(Creature::Hero);
                let head = self.hero_extras.inventory;
                self.ignite_items(head);
            }
            self.destroy_items(damage_type, damage);
            self.golem_hero_absorbs(damage_type, hero_damage);
            if hurt {
                // If polymorphed hero is grabbing another victim, hero takes
                // double damage.
                if grabbed_at.is_some_and(|(cell_x, cell_y)| {
                    nethack_data::support::util::distance_squared(
                        Coord {
                            x: cell_x,
                            y: cell_y,
                        },
                        Coord { x, y },
                    ) <= 2
                }) {
                    hero_damage *= 2;
                }
                if self.hero.is_polymorphed() {
                    self.hero.polymorph_hit_points -= hero_damage;
                } else {
                    self.hero.hit_points -= hero_damage;
                }
                self.display.state.update_status = true;
            }
            // They saw whether the hero resists it.
            let seen = match damage_type {
                AD_MAGM => M_SEEN_MAGR,
                AD_FIRE => M_SEEN_FIRE,
                AD_COLD => M_SEEN_COLD,
                AD_DISN => M_SEEN_DISINT,
                AD_ELEC => M_SEEN_ELEC,
                AD_DRST => M_SEEN_POISON,
                AD_ACID => M_SEEN_ACID,
                _ => M_SEEN_NOTHING,
            };
            if hurt {
                self.monsters_forget_resistance(seen);
            } else {
                self.monsters_notice_resistance(seen);
            }
            if self.hero.is_polymorphed() {
                if self.hero.polymorph_hit_points <= 0 || self.hero.hit_points <= 0 {
                    self.return_to_own_form();
                }
            } else if self.hero.hit_points <= 0 {
                self.explosion_kills_hero(kind, damage_type, source, &name);
            }
            self.exercise(A_STR, false);
        }
        if shop_damage {
            let how = match damage_type {
                AD_FIRE => "burn away",
                AD_COLD => "shatter",
                AD_DISN => "disintegrate",
                _ => "destroy",
            };
            self.pay_for_damage(how, false);
        }
        // Explosions are noisy.
        let mut noise = (damage * damage).max(50); // In case random damage is very small.
        if inside_engulfer {
            noise = (noise + 3) / 4;
        }
        self.wake_monsters_near(x, y, noise);
    }

    /// Draws an explosion of `squares`.
    /// C: explode.c:explode()
    fn show_explosion(&mut self, squares: &[BlastSquare], look: BlastLook, any_shield: bool) {
        const SHIELD_STATIC: [u32; 7] = [S_ss1, S_ss2, S_ss3, S_ss2, S_ss1, S_ss2, S_ss4];
        for (i, square) in squares.iter().enumerate() {
            let control = if i == 0 {
                crate::display::DISP_BEAM
            } else {
                crate::display::DISP_CHANGE
            };
            self.temporary_glyph_at(control, look.glyph(square.symbol) as i16);
            self.temporary_glyph_at(square.at.x, square.at.y);
        }
        self.cursor_on_hero(); // Will flush screen and output.
        if any_shield && self.flags.sparkle {
            let shielded: Vec<BlastSquare> = squares
                .iter()
                .copied()
                .filter(|s| s.monster_immune || s.hero_immune)
                .collect();
            // C's array holds the sequence three times.
            for &symbol in SHIELD_STATIC.repeat(3).iter() {
                let glyph = self.topology.map_symbol_glyph(&self.hero, symbol);
                for square in &shielded {
                    // Bypass tmp_at() and send shield glyphs directly to the
                    // buffered screen.
                    self.show_glyph(square.at.x, square.at.y, glyph);
                }
                self.cursor_on_hero();
                self.window.delay_output();
            }
            // Cover last shield glyph with blast symbol.
            for square in &shielded {
                self.show_glyph(square.at.x, square.at.y, look.glyph(square.symbol));
            }
        } else {
            // Delay a little bit.
            self.window.delay_output();
            self.window.delay_output();
        }
        self.temporary_glyph_at(crate::display::DISP_END, 0); // Clear the explosion.
    }

    /// An explosion of `damage_type` goes off inside monster `monster`, which
    /// has engulfed the hero.
    /// C: explode.c:engulfer_explosion_msg()
    fn report_explosion_inside(
        &mut self,
        monster: MonsterId,
        damage_type: DamageType,
        source: BlastSource,
    ) {
        let name = self.monster_name_upper(monster);
        let wand = source.resisted_class() == WAND_CLASS;
        let digests = self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .digests();
        let how = match damage_type {
            AD_FIRE if digests => "heartburn",
            AD_FIRE => "toasted",
            AD_COLD => "chilly",
            AD_DISN if !wand => "perforated",
            AD_DISN if digests => "irradiated by pure energy",
            AD_DISN => "overwhelmed by pure energy",
            AD_ELEC => "shocked",
            AD_DRST if digests => "poisoned",
            AD_DRST => "intoxicated",
            AD_ACID if digests => "an upset stomach",
            AD_ACID => "burned",
            _ => "fried",
        };
        let slightly = if digests { "" } else { "slightly " };
        self.print_message(&format!("{name} gets {slightly}{how}!"));
    }

    /// An explosion at `middle`, called `name`, reaches `monster` in
    /// `square`.
    /// C: explode.c:explode()
    #[allow(clippy::too_many_arguments)] // what the loop in C knows
    fn blast_hits_monster(
        &mut self,
        monster: MonsterId,
        square: &BlastSquare,
        middle: (i16, i16),
        damage: i32,
        damage_type: DamageType,
        source: BlastSource,
        grabbed: bool,
        aimed_at: bool,
        name: &str,
    ) {
        let Coord { x, y } = square.at;
        let creature = Creature::Monster(monster);
        let seen = self.display.vision.can_see_location(x, y);
        if self.hero.is_engulfed_by(monster) {
            self.report_explosion_inside(monster, damage_type, source);
        } else if seen {
            if self.monsters.get(monster).appearance_kind() != APPEARANCE_NOTHING {
                self.reveal_mimic(monster);
            }
            let who = self.monster_name_upper(monster);
            self.print_message(&format!("{who} is caught in the {name}!"));
        }
        let item_damage = self.destroy_monster_items(monster, damage_type, damage);
        if damage_type == AD_FIRE {
            self.burn_armor(creature);
            let goods = self.monsters.get(monster).inventory;
            self.ignite_items(goods);
        }
        if square.monster_immune {
            // Damage from items gets applied even if the monster resists.
            self.golem_absorbs(monster, damage_type, damage);
            self.monsters.get_mut(monster).hit_points -= item_damage;
        } else {
            // Call resist() and do damage.
            let mut loss = damage;
            if self.monster_resists(monster, source.resisted_class(), 0, false) {
                if seen || square.inside_engulfer {
                    let who = self.monster_name_upper(monster);
                    self.print_message(&format!("{who} resists the {name}!"));
                }
                loss = (damage + 1) / 2;
            }
            // If grabber is reaching into hero's spot and hero's spot is
            // within explosion radius, grabber gets hit by double damage.
            let hero = self.hero.position;
            let near = (hero.x - middle.0).abs() <= 1 && (hero.y - middle.1).abs() <= 1;
            if grabbed && self.hero.stuck_to == Some(monster) && near {
                loss *= 2;
            }
            // Being resistant to opposite type of damage makes target more
            // vulnerable to current type of damage.
            if (damage_type == AD_FIRE && self.resists_cold(creature))
                || (damage_type == AD_COLD && self.resists_fire(creature))
            {
                loss *= 2;
            }
            self.monsters.get_mut(monster).hit_points -= loss + item_damage;
        }
        let hero_did_it = !self.context.action.monster_moving;
        if !self.monsters.get(monster).is_dead() {
            if hero_did_it {
                self.make_monster_angry(monster, true);
            }
            return;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let burnt_up = damage_type == AD_FIRE && t.completely_burns();
        let no_corpse = if burnt_up { XKILL_NOCORPSE } else { 0 };
        if hero_did_it {
            self.hero_kills_monster(monster, XKILL_GIVEMSG | no_corpse);
        } else if aimed_at {
            // 'mdef' killed self trying to cure being turned into slime due to
            // some action by the player.
            if seen || self.can_spot_monster(monster) {
                let who = self.monster_name_upper(monster);
                let how = if burnt_up {
                    "burned completely"
                } else if t.nonliving() {
                    "destroyed"
                } else {
                    "killed"
                };
                self.print_message(&format!("{who} is {how}!"));
            }
            self.hero_kills_monster(monster, XKILL_NOMSG | XKILL_NOCONDUCT | no_corpse);
        } else {
            // AD_RBRE leaves no corpse.
            let how = if burnt_up { AD_RBRE } else { damage_type };
            self.monster_killed(monster, Some(""), i32::from(how.0));
        }
    }

    /// C: explode.c:explode()
    fn explosion_kills_hero(
        &mut self,
        kind: i32,
        damage_type: DamageType,
        source: BlastSource,
        name: &str,
    ) {
        let (him, his) = if self.flags.female {
            ("her", "her")
        } else {
            ("him", "his")
        };
        let story;
        let killer = match source {
            // An unseen explosion is just an "explosion", unless the hero
            // hallucinated another name for it.
            BlastSource::Monster(_) if name == "explosion" => Killer::An(name),
            BlastSource::Monster(explosion) => Killer::An(explosion),
            BlastSource::Hero => Killer::An(name),
            BlastSource::Trap => {
                story = format!("caught {him}self in a {name}");
                Killer::Plain(&story)
            }
            _ if kind >= 0 && source != BlastSource::Scroll => {
                story = format!("caught {him}self in {his} own {name}");
                Killer::Plain(&story)
            }
            _ if matches!(name, "tower of flame" | "fireball") => Killer::An(name),
            _ => Killer::By(name),
        };
        if matches!(
            self.options.instance_flags.last_msg,
            PLNMSG_CAUGHT_IN_EXPLOSION | PLNMSG_TOWER_OF_FLAME
        ) {
            self.print_message("It is fatal.");
        } else {
            self.print_message_the(&format!("{name} is fatal."));
        }
        let how = if damage_type == AD_FIRE {
            Death::Burned
        } else {
            Death::Died
        };
        self.hero_dies(how, killer);
    }

    /// Fire burns off what is turning the hero into slime.
    /// C: timeout.c:burn_away_slime()
    pub(crate) fn burn_away_slime(&mut self) {
        if self.hero.properties[SLIMED].intrinsic != 0 {
            self.make_slimed(0, Some("The slime that covers you is burned away!"));
        }
    }

    /// Monster `monster` explodes with `attack`.
    /// C: explode.c:mon_explodes()
    pub(crate) fn monster_explodes(&mut self, monster: MonsterId, attack: &Attack) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let (dice, sides) = (i32::from(attack.dice_count), i32::from(attack.dice_sides));
        let damage = if dice != 0 {
            self.rng.dice(dice, sides)
        } else if sides != 0 {
            self.rng.dice(i32::from(t.level) + 1, sides)
        } else {
            0
        };
        let damage_type = attack.damage_type;
        let kind = match damage_type {
            AD_PHYS => FORCE_BLAST,
            // The closest analogue is a monster's breath.
            _ if (AD_MAGM..=AD_SPC2).contains(&damage_type) => {
                -((i32::from(damage_type.0) - 1) + 20)
            }
            _ => {
                self.impossible(&format!("unknown type for mon_explode {}", damage_type.0));
                return;
            }
        };
        // A shapeshifter's form, which its death takes back.
        let shapeshifter = self.monsters.get(monster).shapeshifter_species;
        let recent_form = (shapeshifter != NON_PM
            && self.catalog.monster_types[shapeshifter.index()].is_shapeshifter())
        .then(|| self.monsters.get(monster).species);
        // Kill it now so it won't appear to be caught in its own explosion.
        if !self.monsters.get(monster).is_dead() {
            self.kill_monster(monster);
        }
        // This might end up killing you, too; you never know...
        let m = self.monsters.get(monster);
        let (x, y, female) = (m.position.x, m.position.y, m.female);
        // Death gives a shapechanger back its own shape.
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let name = match recent_form {
            Some(form) if t.is_shapeshifter() => {
                let form = &self.catalog.monster_types[form.index()];
                format!(
                    "explosion of {} morphed into {}",
                    an(species_name(&t, female)),
                    an(species_name(form, female))
                )
            }
            _ => format!("{} explosion", possessive(species_name(&t, female))),
        };
        self.explode(
            x,
            y,
            kind,
            damage,
            BlastSource::Monster(&name),
            BlastLook::of_damage(damage_type),
            false,
        );
    }

    /// Lit potion of oil `object` blows up at (`x`, `y`).
    /// C: explode.c:explode_oil()
    /// C: explode.c:splatter_burning_oil()
    pub(crate) fn explode_oil(&mut self, object: ObjectId, x: i16, y: i16) {
        const SPELL_OF_FIRE: i32 = 11;
        let o = self.objects.get(object);
        let (lit, diluted) = (o.lit, o.corrosion != 0);
        if !lit {
            self.impossible("exploding unlit oil");
        }
        self.end_burn(object, true);
        self.objects.get_mut(object).how_lost = LOST_EXPLODING;
        let damage = self.rng.dice(if diluted { 3 } else { 4 }, 4);
        self.explode(
            x,
            y,
            SPELL_OF_FIRE,
            damage,
            BlastSource::BurningOil,
            BlastLook::Fiery,
            false,
        );
    }

    /// Everything at (`from_x`, `from_y`) flies apart with `force`: it may
    /// break, and hit whoever is in its way.
    /// C: explode.c:scatter(), of a whole pile, with all its flags
    pub(crate) fn scatter_objects(&mut self, from_x: i16, from_y: i16, force: i32) {
        self.scatter(from_x, from_y, force, None, true);
    }

    /// Scatters the pile at (`from_x`, `from_y`), or `only` that object, whose
    /// place this is; alone, it isn't fractured. Fragile things break if
    /// `destroys`. How many went to another place.
    /// C: explode.c:scatter()
    pub(crate) fn scatter(
        &mut self,
        from_x: i16,
        from_y: i16,
        force: i32,
        only: Option<ObjectId>,
        destroys: bool,
    ) -> i64 {
        const DIRECTIONS: [(i16, i16); 8] = [
            (-1, 0),
            (-1, -1),
            (0, -1),
            (1, -1),
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
        ];
        let index = crate::dungeon::level::cell_index(from_x, from_y);
        let shopkeeper = self
            .shopkeeper_of(self.level.shop_room_at(from_x, from_y))
            .filter(|_| self.is_costly_spot(from_x, from_y));
        let before = shopkeeper.map(|s| self.monsters.credit_snapshot(s));
        let mut fragments: Vec<Fragment> = Vec::new();
        let mut farthest = 0;
        let mut remaining = only;
        while let Some(object) = if only.is_some() {
            remaining
        } else {
            self.level.objects_at[index]
        } {
            if Some(object) == self.hero_extras.worn.ball
                || Some(object) == self.hero_extras.worn.chain
            {
                let was_chain = Some(object) == self.hero_extras.worn.chain;
                self.print_message_the("chain shatters!");
                self.unpunish();
                if was_chain {
                    continue;
                }
            }
            let quantity = self.objects.get(object).quantity;
            let object = if quantity > 1 {
                let some = (quantity - 1).min(i64::from(i32::MAX)) as i32;
                let some = self.rng.roll(some);
                self.split_object(object, i64::from(some))
            } else {
                remaining = None; // All used.
                object
            };
            self.extract_object(object);
            if destroys && self.breaks_apart(object, from_x, from_y, only.is_none()) {
                continue;
            }
            let (dx, dy) = DIRECTIONS[self.rng.below(8) as usize];
            let weight = self.objects.get(object).weight as i32;
            let range = self.rng.roll((force - weight / 40).max(1));
            farthest = farthest.max(range);
            fragments.push(Fragment {
                object: Some(object),
                at: Coord {
                    x: from_x,
                    y: from_y,
                },
                dx,
                dy,
                range,
                stopped: false,
            });
        }
        for _ in 0..farthest {
            for fragment in &mut fragments {
                fragment.range -= 1;
                if fragment.range >= 0 && !fragment.stopped {
                    self.fragment_flies(fragment);
                }
            }
        }
        let mut lost_goods = false;
        let mut total = 0;
        for fragment in fragments {
            let Coord { x, y } = fragment.at;
            if let Some(object) = fragment.object {
                if (x, y) != (from_x, from_y) {
                    total += self.objects.get(object).quantity;
                }
                let left_shop = (x, y) != (from_x, from_y)
                    && shopkeeper.is_some()
                    && !self.is_costly_spot(x, y);
                if !self.floor_effects_with(object, x, y, "land") {
                    let hero = self.hero.position;
                    let room = self.level.shop_room_at(hero.x, hero.y);
                    if left_shop
                        && room != 0
                        && self.hero.rooms.contains(&room)
                        && self.objects.get(object).kind == GOLD_PIECE
                    {
                        // At the moment this only takes gold into account.
                        self.add_to_bill(object, false, false, true);
                        lost_goods = true;
                    }
                    self.place_object(object, x, y);
                    self.stack_object(object);
                }
            }
            self.update_location(x, y);
        }
        self.update_location(from_x, from_y);
        if self.hero.is_at(from_x, from_y) && self.hero.undetected {
            self.hero_hide_under();
        }
        if let Some(monster) = self.level.monster_at_position(from_x, from_y) {
            self.monsters.get_mut(monster).trapped = false;
        }
        self.maybe_unhide_at(from_x, from_y);
        if let (Some(shopkeeper), Some(before), true) = (shopkeeper, before, lost_goods) {
            self.report_credit_change(shopkeeper, before);
        }
        total
    }

    /// Whether `object`, at the middle of an explosion, breaks: rocks come from
    /// boulders and statues, and go back on the pile.
    /// C: explode.c:scatter()
    /// C: dothrow.c:breaks()
    fn breaks_apart(&mut self, object: ObjectId, x: i16, y: i16, fractures: bool) -> bool {
        let kind = self.objects.get(object).kind;
        let seen = self.display.vision.can_see_location(x, y);
        // 9 in 10 chance of fracturing boulders or statues.
        if fractures && matches!(kind, BOULDER | STATUE) && self.rng.below(10) != 0 {
            let boulder = kind == BOULDER;
            if boulder {
                if seen {
                    let what = self.the_object_with_verb(object, Some("break"));
                    self.print_message(&format!("{what} apart."));
                } else {
                    self.you_hear("stone breaking.");
                }
                self.fracture_rock(object);
                self.place_object(object, x, y);
                if let Some(other) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y) {
                    // Another boulder here, restack it to the top.
                    self.extract_object(other);
                    self.place_object(other, x, y);
                }
            } else {
                if let Some(trap) = self.level.trap_at(Coord { x, y })
                    && i32::from(self.level.traps[trap].kind) == STATUE_TRAP
                {
                    self.delete_trap(trap);
                }
                if seen {
                    let what = self.the_object_with_verb(object, Some("crumble"));
                    self.print_message(&format!("{what}."));
                } else {
                    self.you_hear("stone crumbling.");
                }
                self.break_statue(object);
                self.place_object(object, x, y); // Put fragments on floor.
            }
            self.update_location(x, y); // In case it's beyond radius of 'farthest'.
            return true;
        }
        // 1 in 10 chance of destruction of obj; glass, egg destruction.
        let fragile = self.rng.below(10) == 0
            || self.objects.material(&self.catalog, object) == GLASS
            || self.objects.get(object).kind == EGG;
        if !fragile
            || !self
                .objects
                .break_test(&self.catalog, &mut self.rng, object)
        {
            return false;
        }
        let in_view = !self.hero.blind() && seen;
        self.break_message(object, in_view);
        self.break_object(object, x, y, crate::action::drop::Breaker::Other)
    }

    /// `fragment` goes on by a square.
    /// C: explode.c:scatter()
    fn fragment_flies(&mut self, fragment: &mut Fragment) {
        let Some(object) = fragment.object else {
            return;
        };
        self.context.loop_state.thrown_object = Some(object); // Mainly in case it kills hero.
        let to = Coord {
            x: fragment.at.x + fragment.dx,
            y: fragment.at.y + fragment.dy,
        };
        self.context.projectile_position = to;
        let blocked = !is_on_map(to.x, to.y)
            || !crate::action::zap::zap_position(self.level.terrain_at(to.x, to.y))
            || self.level.closed_door(to.x, to.y);
        if blocked {
            self.context.projectile_position = fragment.at;
            fragment.stopped = true;
        } else if let Some(monster) = self.level.monster_at_position(to.x, to.y) {
            fragment.range -= 1;
            if self.missile_reaches_monster(monster, object, 1, false) {
                fragment.object = None;
                fragment.stopped = true;
            }
        } else if self.hero.is_at(to.x, to.y) {
            if self.context.multi_turn != 0 {
                self.set_multi_turn(0);
            }
            let damage = self.weapon_damage(object, Creature::Hero);
            let mut chance = 8 + i32::from(self.objects.get(object).special);
            if self.creature_type(Creature::Hero).size >= MZ_LARGE {
                chance += 1;
            }
            let damage = self.hero.maybe_half_physical_damage(damage);
            let hit = self.missile_hits_hero(chance, damage, Some(object), None);
            if !self.objects.contains(object) {
                fragment.object = None;
                fragment.stopped = true;
            }
            if hit {
                fragment.range -= 3;
                self.stop_occupation();
            }
        }
        fragment.at = self.context.projectile_position;
        if self.level.terrain_at(fragment.at.x, fragment.at.y) == Terrain::Sink {
            fragment.stopped = true;
        }
        self.context.loop_state.thrown_object = None;
    }
}

impl Program {
    /// Whose explosion a hallucinating hero takes it for, preferably without
    /// a capital letter.
    fn hallucinated_explosion(
        &mut self,
        catalog: &Catalog,
        rng: &mut GameRng,
        tries: i32,
    ) -> String {
        let mut tried = 0;
        loop {
            let who = self.random_monster_name(catalog, rng);
            tried += 1;
            if !who.starts_with(|c: char| c.is_ascii_uppercase()) || tried >= tries {
                return format!("{} explosion", possessive(&who));
            }
        }
    }
}

impl Level {
    /// The monster at `at`, or the hero's steed if the hero is there. It can be
    /// both the hero and a monster if the hero is swallowed or riding.
    fn monster_in_blast(&self, hero: &Hero, at: Coord) -> Option<MonsterId> {
        self.monster_at_position(at.x, at.y)
            .or(hero.steed.filter(|_| hero.is_at(at.x, at.y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's adtyp_to_expltype() in explode.c: electricity and magic look
    /// magical, cold frosty, poison, disease and plain force noxious, and
    /// fire (with anything else) fiery.
    #[test]
    fn an_explosion_looks_like_its_damage() {
        for (damage_type, look) in [
            (AD_ELEC, BlastLook::Magical),
            (AD_SPEL, BlastLook::Magical),
            (AD_DREN, BlastLook::Magical),
            (AD_ENCH, BlastLook::Magical),
            (AD_FIRE, BlastLook::Fiery),
            (AD_COLD, BlastLook::Frosty),
            (AD_DRST, BlastLook::Noxious),
            (AD_DRDX, BlastLook::Noxious),
            (AD_DRCO, BlastLook::Noxious),
            (AD_DISE, BlastLook::Noxious),
            (AD_PEST, BlastLook::Noxious),
            (AD_PHYS, BlastLook::Noxious),
        ] {
            assert_eq!(BlastLook::of_damage(damage_type), look, "{damage_type:?}");
        }
    }
}
