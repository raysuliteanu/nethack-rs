// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from read.c and mon.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Wiping out species of monsters.
//!
//! C: read.c (genocide), mon.c

use crate::command::chronicle::{LOG_CONDUCT, LOG_GENOCIDE};
use crate::end_of_game::{Death, Killer};
use crate::game::STATUS_NO_CORPSE;
use crate::game::{Catalog, Game, HeroExtras, MonsterId, ObjectId};
use crate::hero::polymorph::PolymorphOptions;
use crate::monster::traits::Creature;
use crate::object::names::grammar::plural;
use crate::object::names::grammar::{an, capitalized};
use nethack_data::support::util::sign_of;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// How a single species is wiped out.
/// C: REALLY, PLAYER, ONTHRONE
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Genocide {
    /// A cursed scroll makes some of them instead.
    Reversed,
    Chosen,
    /// The hero's own kind goes, since they are confused; with a cursed scroll
    /// that only makes some.
    Own {
        reversed: bool,
    },
    /// From a throne.
    OnThrone,
}

const REVERT: PolymorphOptions = PolymorphOptions {
    controlled: false,
    monster: false,
    revert: true,
    low_control: false,
};

/// Whether the player would rather not.
fn declines(answer: &str) -> bool {
    answer.starts_with('\x1b')
        || ["none", "'none'", "nothing"]
            .iter()
            .any(|no| answer.eq_ignore_ascii_case(no))
}

impl Game {
    /// The player's `attempt`th answer, from 0, to what to wipe out: the
    /// `question`, whose later versions ask for `what`.
    fn ask_what_to_genocide(&mut self, question: &str, what: &str, attempt: i32) -> String {
        let hint = if attempt == 0 {
            String::new()
        } else if self.options.instance_flags.cmdassist {
            format!(" [enter {what}, or '?']")
        } else {
            " [enter '?' to see previous genocides]".to_owned()
        };
        let line = self.ask_line(&format!("{question}{hint}"));
        String::from_utf8_lossy(&nethack_data::support::util::collapse_spaces(
            line.as_bytes(),
        ))
        .into_owned()
    }

    /// Wipes out a class of monsters that the player names.
    /// C: read.c:do_class_genocide()
    fn genocide_class(&mut self) {
        let mut attempt = 0;
        loop {
            if attempt >= 5 {
                self.print_message("That's enough tries!");
                return;
            }
            let answer = self.ask_what_to_genocide(
                "What class of monsters do you want to genocide?",
                "the symbol or name representing a class",
                attempt,
            );
            attempt += 1;
            if answer.is_empty() {
                self.print_message(if attempt < 5 {
                    "Type letter (or punctuation) or name used for a class of monsters or 'none'."
                } else {
                    "No class of monsters specified."
                });
                continue;
            }
            if declines(&answer) {
                self.live_log(LOG_GENOCIDE, "declined to perform class genocide");
                return;
            }
            if matches!(answer.as_str(), "?" | "'?'") {
                self.list_wiped_out(b'g', false);
                attempt -= 1; // Don't count this as one of the tries.
                continue;
            }
            let class = self.catalog.name_to_monster_class(&answer).0.or_else(|| {
                let species = crate::monster::monster_type::name_to_monster(&answer, None);
                (species != NON_PM).then(|| self.catalog.monster_types[species.index()].symbol)
            });
            let members: Vec<Species> = (LOW_PM.0..NUMMONS)
                .map(Species)
                .filter(|&s| Some(self.catalog.monster_types[s.index()].symbol) == class)
                .collect();
            let allowed = |g: &Self, s: Species| {
                g.catalog.monster_types[s.index()]
                    .generation_flags
                    .intersects(G_GENO) // May be wiped out.
            };
            let any = members
                .iter()
                .any(|&s| allowed(self, s) && !self.catalog.genocided(s));
            let own = [self.hero_extras.role.species, self.hero_extras.race.species]
                .iter()
                .any(|&s| Some(self.catalog.monster_types[s.index()].symbol) == class);
            if !any && !own {
                if members.iter().any(|&s| allowed(self, s)) {
                    self.print_message("All such monsters are already nonexistent.");
                } else if !members.is_empty() || class == Some(S_invisible) {
                    self.you("aren't permitted to genocide such monsters.");
                } else if self.options.wizard_mode && answer.starts_with('*') {
                    let monsters: Vec<_> = self
                        .monsters
                        .monster_chain(self.level.monsters)
                        .into_iter()
                        .filter(|&m| !self.monsters.get(m).is_dead())
                        .collect();
                    let count = monsters.len();
                    for monster in monsters {
                        self.remove_monster(monster);
                    }
                    let s = crate::object::names::grammar::plural_suffix(count as i64);
                    self.print_message(&format!("Eliminated {count} monster{s}."));
                    return;
                } else {
                    let what = if answer.len() == 1 {
                        "symbol"
                    } else {
                        "response"
                    };
                    self.print_message(&format!("That {what} does not represent any monster."));
                }
                continue;
            }
            self.wipe_out_class(&members);
            return;
        }
    }

    /// Wipes out those `members` of a class that can be.
    /// C: read.c:do_class_genocide()
    fn wipe_out_class(&mut self, members: &[Species]) {
        let (mut game_over, mut told_of_death, mut logged) = (false, false, false);
        for &species in members {
            let t = self.catalog.monster_types[species.index()];
            let name = t.names[2].unwrap_or_default();
            let names = plural(name);
            if self.hero_extras.is_own_kind(species)
                || (t.generation_flags.intersects(G_GENO) && !self.catalog.genocided(species))
            {
                // This check must be first since player monsters might have
                // been genocided or not be allowed to be.
                if !std::mem::replace(&mut logged, true) {
                    let class = t.symbol;
                    let symbol =
                        nethack_data::tables::DEF_MONSYMS[class as usize].symbol as u8 as char;
                    self.log_genocide(&format!("class {symbol}"), &format!("(class {symbol})"));
                }
                self.catalog.mark_genocided(species);
                self.kill_genocided_monsters();
                self.update_inventory(); // Eggs & tins.
                self.print_message(&format!("Wiped out all {names}."));
                if self.hero.is_polymorphed()
                    && self.hero.is_shifted_vampire(&self.catalog)
                    // Current shifted form or base vampire form.
                    && (species == self.hero.current_species
                        || species == self.hero.shapeshifter_species)
                {
                    self.polymorph_hero(REVERT); // Shifted vampire to vampire.
                }
                if self.hero.is_polymorphed() && species == self.hero.current_species {
                    self.hero.polymorph_hit_points = -1;
                    if self.hero.unchanging() {
                        if !std::mem::replace(&mut told_of_death, true) {
                            self.urgent_message("You die.");
                        }
                        // Finish genociding this class of monsters before
                        // ultimately dying.
                        game_over = true;
                    } else {
                        self.return_to_own_form();
                    }
                }
                // Self-genocide if it matches either your race or role.
                if self.hero_extras.is_own_kind(species) {
                    self.hero.hit_points = -1;
                    let first = !std::mem::replace(&mut told_of_death, true);
                    if self.hero.is_polymorphed() {
                        if first {
                            let how = self.dead_inside();
                            self.you_feel(&format!("{how} inside."));
                        }
                    } else {
                        if first {
                            self.urgent_message("You die.");
                        }
                        game_over = true;
                    }
                }
            } else if game_over {
                // No more feedback.
            } else if self.catalog.genocided(species) {
                let names = capitalized(names);
                self.print_message(&format!("{names} are already nonexistent."));
            } else {
                // Suppress feedback about quest beings except for those
                // applicable to our own role.
                let foreign = matches!(t.sound, MS_LEADER | MS_NEMESIS | MS_GUARDIAN)
                    && Species(self.hero_extras.quest_info(t.sound)) != species;
                // Non-leader/nemesis/guardian role-specific monster.
                let nuisance = species == PM_NINJA && self.hero_extras.role.species != PM_SAMURAI;
                if !foreign && !nuisance {
                    let named = t.type_is_proper_name();
                    let unique = t.generation_flags.intersects(G_UNIQ) && species != PM_HIGH_CLERIC;
                    let the = if unique && !named { "the " } else { "" };
                    let whom = if unique || named { name } else { &names };
                    self.you(&format!("aren't permitted to genocide {the}{whom}."));
                }
            }
        }
        if game_over {
            self.hero_dies(Death::Genocided, Killer::An("scroll of genocide"));
        }
    }

    /// Logs that the hero wipes out `whom`, or `first` if nothing was before.
    fn log_genocide(&mut self, whom: &str, first: &str) {
        if self.catalog.count_wiped_out(G_GENOD) == 0 {
            let text = format!("performed {} first genocide {first}", self.flags.hero_his());
            self.live_log(LOG_CONDUCT | LOG_GENOCIDE, &text);
        } else {
            self.live_log(LOG_GENOCIDE, &format!("genocided {whom}"));
        }
    }

    /// Which species goes, and whether the hero is of it; `None` if nothing
    /// happens after all.
    /// C: read.c:do_genocide()
    fn choose_genocide(&mut self, how: Genocide) -> Option<(Species, bool)> {
        let mut attempt = 0;
        // With a cursed effect there is no free pass (unless no monster can be
        // found).
        let reversed = how == Genocide::Reversed;
        loop {
            if attempt >= 5 {
                if reversed && let Some(species) = self.random_species() {
                    return Some((species, false));
                }
                self.print_message("That's enough tries!");
                return None;
            }
            let answer = self.ask_what_to_genocide(
                "What type of monster do you want to genocide?",
                "the name of a type of monster",
                attempt,
            );
            attempt += 1;
            if answer.is_empty() {
                self.print_message(if attempt < 5 {
                    "Type the name of a type of monster or 'none'."
                } else {
                    "No type of monster specified."
                });
                continue;
            }
            if declines(&answer) {
                let species = if reversed {
                    self.random_species()
                } else {
                    None
                };
                if species.is_none() {
                    self.live_log(LOG_GENOCIDE, "declined to perform genocide");
                }
                return species.map(|s| (s, false));
            }
            if matches!(answer.as_str(), "?" | "'?'") {
                self.list_wiped_out(b'g', false);
                attempt -= 1; // Don't count this as one of the tries.
                continue;
            }
            let species = crate::monster::monster_type::name_to_monster(&answer, None);
            if species == NON_PM || self.catalog.genocided(species) {
                let how = if species == NON_PM {
                    "do not"
                } else {
                    "no longer"
                };
                self.print_message(&format!("Such creatures {how} exist in this world."));
                continue;
            }
            // First revert if current shifted form or base vampire form.
            if self.hero.is_polymorphed()
                && self.hero.is_shifted_vampire(&self.catalog)
                && (species == self.hero.current_species
                    || species == self.hero.shapeshifter_species)
            {
                self.polymorph_hero(REVERT);
            }
            // Although "genus" is Latin for race, the hero benefits from both
            // race and role; thus genocide affects either.
            if self.hero_extras.is_own_kind(species) {
                return Some((species, true));
            }
            let t = self.catalog.monster_types[species.index()];
            let side = sign_of(i32::from(self.hero.alignment.kind));
            if t.is_human() {
                self.adjust_alignment(-side);
            }
            if t.is_demon() {
                self.adjust_alignment(side);
            }
            if !t.generation_flags.intersects(G_GENO) {
                if !self.hero.deaf() {
                    if self.flags.verbose {
                        self.print_message("A thunderous voice booms through the caverns:");
                    }
                    self.verbalize("No, mortal!  That will not be done.");
                }
                continue;
            }
            // Unchanging prevents rehumanization.
            let kills_hero = self.hero.unchanging() && species == self.hero.current_species;
            return Some((species, kills_hero));
        }
    }

    /// Wipes out a species that the player names, or the hero's own, or makes
    /// some of it.
    /// C: read.c:do_genocide()
    pub(crate) fn genocide_species(&mut self, how: Genocide) {
        let own = matches!(how, Genocide::Own { .. });
        let (species, kills_hero) = if own {
            (self.hero.original_species, true)
        } else {
            match self.choose_genocide(how) {
                Some(chosen) => chosen,
                None => return,
            }
        };
        let t = self.catalog.monster_types[species.index()];
        let name = t.names[2].unwrap_or_default();
        let mut which = "all ";
        let shown = if !self.hero.hallucination() {
            if t.generation_flags.intersects(G_UNIQ) && species != PM_HIGH_CLERIC {
                which = if t.type_is_proper_name() { "" } else { "the " };
            }
            name.to_owned()
        } else if self.hero.is_polymorphed() {
            // Hallucinate hero's type.
            let t = self.creature_type(Creature::Hero);
            crate::monster::names::species_name(&t, self.flags.female).to_owned()
        } else {
            let names = self.hero_extras.role.name;
            let role = names
                .female
                .filter(|_| self.flags.female)
                .or(names.male)
                .expect("every role has a male name");
            role[..1].to_ascii_lowercase() + &role[1..]
        };
        if matches!(how, Genocide::Reversed | Genocide::Own { reversed: true }) {
            self.send_in_monsters(species, &shown);
            return;
        }
        let real = plural(name);
        self.log_genocide(&real, &format!("({real})"));
        self.catalog.mark_genocided(species);
        let what = if which == "all " {
            plural(&shown)
        } else {
            shown
        };
        self.print_message(&format!("Wiped out {which}{what}."));
        if kills_hero {
            self.hero.hit_points = -1;
            let killer = match how {
                Genocide::Own { .. } => Killer::By("genocidal confusion"),
                // Player selected while on a throne.
                Genocide::OnThrone => Killer::An("imperious order"),
                // Selected player deliberately, not confused.
                _ => Killer::An("scroll of genocide"),
            };
            // Polymorphed characters will die as soon as they're rehumanized.
            // Unchanging prevents rehumanization.
            if self.hero.is_polymorphed() && species != self.hero.current_species {
                self.context.delayed_killer(POLYMORPH, killer);
                let how = self.dead_inside();
                self.you_feel(&format!("{how} inside."));
            } else {
                self.hero_dies(Death::Genocided, killer);
            }
        } else if species == self.hero.current_species {
            self.return_to_own_form();
        }
        self.kill_genocided_monsters();
        self.update_inventory(); // In case identified eggs were affected.
    }

    /// Makes some `species`, called `name`, around the hero.
    /// C: read.c:do_genocide()
    fn send_in_monsters(&mut self, species: Species, name: &str) {
        let before = self.monster_census(false);
        let flags = |g: &Self| g.catalog.monster_vitals[species.index()].flags;
        let unique = self.catalog.monster_types[species.index()]
            .generation_flags
            .intersects(G_UNIQ);
        let mut any = false;
        if !unique && !flags(self).intersects(G_GENOD | G_EXTINCT) {
            let at = self.hero.position;
            for _ in 0..self.rng.range(3, 4) {
                let made = self.make_monster(Some(species), at, NO_MINVENT | MM_NOMSG);
                if made.is_none() {
                    break;
                }
                any = true;
                if flags(self).intersects(G_EXTINCT) {
                    break; // Just made last one.
                }
            }
        }
        if !any {
            self.print_message("Nothing happens.");
            return;
        }
        // Counting them doesn't take groups into account; assume bringing in
        // new monsters didn't remove any old ones.
        let what = if self.monster_census(false) - before > 1 {
            format!("some {}", plural(name))
        } else {
            an(name)
        };
        self.print_message(&format!("Sent in {what}."));
    }

    /// Monsters of wiped out species die, and shapechangers that look like one
    /// take another form.
    /// C: mon.c:kill_genocided_monsters()
    pub(crate) fn kill_genocided_monsters(&mut self) {
        for monster in self.monsters.monster_chain(self.level.monsters) {
            if !self.monsters.contains(monster) || self.monsters.get(monster).is_dead() {
                continue;
            }
            let m = self.monsters.get(monster);
            let (species, changer) = (m.species, m.shapeshifter_species);
            let is_changer = changer >= LOW_PM;
            let changer_gone = is_changer && self.catalog.genocided(changer);
            if self.catalog.genocided(species) || changer_gone {
                if is_changer && !changer_gone {
                    self.change_shape(monster, None, true, false);
                } else {
                    self.kill_monster(monster);
                }
            }
            if self.monsters.contains(monster) {
                self.kill_eggs(self.monsters.get(monster).inventory);
            }
        }
        self.kill_eggs(self.hero_extras.inventory);
        self.kill_eggs(self.level.floor_objects);
        self.kill_eggs(self.off_level_lists.migrating_objects);
        self.kill_eggs(self.level.buried_objects);
    }

    /// Eggs of wiped out species among `first` and those after it won't hatch.
    /// C: mon.c:kill_eggs()
    fn kill_eggs(&mut self, first: Option<ObjectId>) {
        for object in self.objects.object_chain(first) {
            let o = self.objects.get(object);
            if o.kind == EGG {
                if self.catalog.dead_species(o.corpse_species, true) {
                    self.kill_egg(object);
                }
            } else if let Some(contents) = o.contents {
                self.kill_eggs(Some(contents));
            }
        }
    }

    /// Scroll or spell `object` scares the monsters in view.
    /// C: read.c:seffect_scare_monster()
    pub(crate) fn scroll_scares_monsters(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (kind, class) = (o.kind, o.class);
        let backfires = self.hero.confusion() || o.cursed;
        let mut near = false;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if m.is_dead()
                || !self
                    .display
                    .vision
                    .can_see_location(m.position.x, m.position.y)
            {
                continue;
            }
            if backfires {
                let m = self.monsters.get_mut(monster);
                m.fleeing = false;
                m.frozen_timeout = 0;
                m.sleeping = false;
                m.can_move = true;
            } else if !self.monster_resists(monster, class, 0, false) {
                self.monster_flees(monster, 0, false, false);
            }
            // Pets don't laugh at you.
            near |= self.monsters.get(monster).tameness == 0;
        }
        if kind == SCR_SCARE_MONSTER || !near {
            let sound = if backfires {
                "sad wailing"
            } else {
                "maniacal laughter"
            };
            let place = if near { "close by" } else { "in the distance" };
            self.you_hear(&format!("{sound} {place}."));
        }
    }

    /// 1 if `object` made `monster` friendlier, -1 if less so.
    /// C: read.c:maybe_tame()
    fn maybe_tame(&mut self, monster: MonsterId, object: ObjectId) -> i32 {
        let m = self.monsters.get(monster);
        let (tameness, peaceful) = (m.tameness, m.peaceful);
        let o = self.objects.get(object);
        let class = o.class;
        if o.cursed {
            self.make_monster_angry(monster, false);
            return -i32::from(peaceful && !self.monsters.get(monster).peaceful);
        }
        // For a shopkeeper, taming makes it happy but does not tame it, so do
        // it even if resisted.
        if !self.monster_resists(monster, class, 0, false)
            || self.monsters.get(monster).is_shopkeeper
        {
            self.tame_monster(monster, Some(object), false);
        }
        let m = self.monsters.get(monster);
        i32::from((!peaceful && m.peaceful) || tameness != m.tameness)
    }

    /// Scroll or spell `object` tames the monsters around the hero.
    /// C: read.c:seffect_taming()
    pub(crate) fn scroll_tames_monsters(&mut self, object: ObjectId) {
        let (mut candidates, mut results, mut seen_results) = (0, 0, 0);
        if self.hero.swallowed {
            candidates = 1;
            let engulfer = self
                .hero
                .stuck_to
                .expect("a swallowed hero is stuck to the engulfer");
            results = self.maybe_tame(engulfer, object);
            seen_results = results;
        } else {
            let reach = if self.hero.confusion() { 5 } else { 1 };
            for dx in -reach..=reach {
                for dy in -reach..=reach {
                    let (x, y) = (self.hero.position.x + dx, self.hero.position.y + dy);
                    if !crate::dungeon::level::is_on_map(x, y) {
                        continue;
                    }
                    let steed = self.hero.steed.filter(|_| dx == 0 && dy == 0);
                    let Some(monster) = self.level.monster_at_position(x, y).or(steed) else {
                        continue;
                    };
                    candidates += 1;
                    let result = self.maybe_tame(monster, object);
                    results += result;
                    if self.can_spot_monster(monster) {
                        seen_results += result;
                    }
                }
            }
        }
        if results == 0 {
            let happens = if candidates == 0 {
                "happens"
            } else {
                "seems to happen"
            };
            self.print_message(&format!("Nothing interesting {happens}."));
            return;
        }
        let is = if seen_results != 0 { "is" } else { "seems" };
        let un = if results < 0 { "un" } else { "" };
        self.print_message_the(&format!("neighborhood {is} {un}friendlier."));
        if seen_results > 0 {
            self.context.loop_state.effect_known = true;
        }
    }

    /// C: read.c:seffect_genocide()
    pub(crate) fn scroll_effect_genocide(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (blessed, cursed) = (o.blessed, o.cursed);
        // A spell's always is.
        let known =
            o.class == SPBOOK_CLASS || self.catalog.object_types.types[o.kind.index()].name_known;
        if !known {
            self.you("have found a scroll of genocide!");
        }
        self.context.loop_state.effect_known = true;
        if blessed {
            self.genocide_class();
        } else {
            self.genocide_species(match (self.hero.confusion(), cursed) {
                (true, reversed) => Genocide::Own { reversed },
                (false, true) => Genocide::Reversed,
                (false, false) => Genocide::Chosen,
            });
        }
    }
}

impl Catalog {
    /// Setting no-corpse affects wishing and random tin generation.
    fn mark_genocided(&mut self, species: Species) {
        self.monster_vitals[species.index()].flags |= G_GENOD | STATUS_NO_CORPSE;
    }
}

impl HeroExtras {
    fn is_own_kind(&self, species: Species) -> bool {
        species == self.role.species || species == self.race.species
    }
}
