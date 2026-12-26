// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from sounds.c. The Git history records each
// change and its date.
//
// Copyright (c) 1989 Janet Walz, Mike Threepoint
// NetHack may be freely redistributed.  See license for details.

//! The noises monsters make when they are hurt, angry or hungry
//! (`sounds.c`).
//!
//! C: sounds.c

use crate::game::Catalog;
use crate::game::{Game, MonsterId};
use crate::interface::message::PLNMSG_GROWL;
use crate::monster::MonsterStore;
use crate::object::names::grammar::verb_tense;
use nethack_data::rng::GameRng;
use nethack_data::tables::ids::*;

/// What a hallucinating hero hears.
/// C: h_sounds[]
const HALLUCINATED_SOUNDS: [&str; 35] = [
    "beep", "boing", "sing", "belche", "creak", "cough", "rattle", "ululate", "pop", "jingle",
    "sniffle", "tinkle", "eep", "clatter", "hum", "sizzle", "twitter", "wheeze", "rustle", "honk",
    "lisp", "yodel", "coo", "burp", "moo", "boom", "murmur", "oink", "quack", "rumble", "twang",
    "toot", "gargle", "hoot", "warble",
];

impl Game {
    /// Monster `monster` makes a noise that wakes others, up to `reach` times
    /// its type's level away.
    fn monster_makes_sound(&mut self, monster: MonsterId, verb: &str, mark: char, reach: i32) {
        let name = self.monster_name_upper(monster);
        let verb = verb_tense(None, verb);
        self.print_message(&format!("{name} {verb}{mark}"));
        self.wake_others_with_noise(monster, reach);
    }

    fn wake_others_with_noise(&mut self, monster: MonsterId, reach: i32) {
        if self.context.action.run_mode != 0 {
            self.set_multi_turn(0);
        }
        self.wake_monsters_around(monster, reach);
    }

    fn wake_monsters_around(&mut self, monster: MonsterId, reach: i32) {
        let level = i32::from(self.monsters.monster_type_of(&self.catalog, monster).level);
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        self.wake_monsters_near(x, y, level * reach);
    }

    /// Monster `monster` growls, or whatever it does when angry.
    /// C: sounds.c:growl()
    pub(crate) fn monster_growls(&mut self, monster: MonsterId) {
        if self.monsters.get(monster).is_helpless()
            || self.monsters.monster_type_of(&self.catalog, monster).sound == MS_SILENT
        {
            return;
        }
        // Presumably nearness and soundok checks have already been made.
        let verb = if self.hero.hallucination() {
            hallucinated_sound(&mut self.rng)
        } else {
            self.monsters.growl_verb(&self.catalog, monster)
        };
        if self.can_see_monster(monster) || !self.hero.deaf() {
            let name = self.monster_name_upper(monster);
            let verb = verb_tense(None, verb);
            self.print_message(&format!("{name} {verb}!"));
            self.options.instance_flags.last_msg = PLNMSG_GROWL;
            if self.context.action.run_mode != 0 {
                self.set_multi_turn(0);
            }
        }
        self.wake_monsters_around(monster, 18);
    }

    /// Pet `monster` cries out, having been hurt.
    /// C: sounds.c:yelp()
    pub(crate) fn pet_yelps(&mut self, monster: MonsterId) {
        let sound = self.monsters.monster_type_of(&self.catalog, monster).sound;
        if self.monsters.get(monster).is_helpless() || sound == MS_SILENT {
            return;
        }
        let verb = if self.hero.hallucination() {
            hallucinated_sound(&mut self.rng)
        } else {
            let (heard, seen) = match sound {
                MS_MEW => ("yowl", "arch"),
                MS_BARK | MS_GROWL => ("yelp", "recoil"),
                MS_ROAR => ("snarl", "bluff"),
                MS_SQEEK => ("squeal", "quiver"),
                MS_SQAWK => ("screak", "thrash"),
                MS_WAIL => ("wail", "cringe"),
                _ => return,
            };
            if self.hero.deaf() { seen } else { heard }
        };
        self.monster_makes_sound(monster, verb, '!', 12);
    }

    /// Pet `monster` whimpers, in distress.
    /// C: sounds.c:whimper()
    pub(crate) fn pet_whimpers(&mut self, monster: MonsterId) {
        let sound = self.monsters.monster_type_of(&self.catalog, monster).sound;
        if self.monsters.get(monster).is_helpless() || sound == MS_SILENT {
            return;
        }
        let verb = if self.hero.hallucination() {
            hallucinated_sound(&mut self.rng)
        } else {
            match sound {
                MS_MEW | MS_GROWL => "whimper",
                MS_BARK => "whine",
                MS_SQEEK => "squeal",
                _ => return,
            }
        };
        self.monster_makes_sound(monster, verb, '.', 6);
    }

    /// What monster `monster` says in surprise at an attack, if it can speak.
    /// C: sounds.c:maybe_gasp()
    pub(super) fn maybe_gasp(&mut self, monster: MonsterId) -> Option<&'static str> {
        const EXCLAMATIONS: [&str; 5] = ["Gasp!", "Uh-oh.", "Oh my!", "What?", "Why?"];
        let m = self.monsters.get(monster);
        let t = self.catalog.monster_types[m.species.index()];
        let mut sound = t.sound;
        // Other roles' guardians and cross-aligned priests don't gasp.
        if (sound == MS_GUARDIAN && m.species != self.hero_extras.role.guard_species)
            || (sound == MS_PRIEST && !self.is_coaligned(monster))
        {
            sound = MS_SILENT;
        } else if sound == MS_CUSS
            && let Some(minion) = m.extensions.as_ref().and_then(|x| x.minion.as_ref())
            && self.is_coaligned(monster) != minion.renegade
        {
            // Co-aligned angels do.
            sound = MS_HUMANOID;
        }
        let hero_symbol = self.catalog.monster_types[self.hero.current_species.index()].symbol;
        let gasps = match sound {
            // These make noise at the hero.
            MS_HUMANOID | MS_ARREST | MS_SOLDIER | MS_GUARD | MS_NURSE | MS_SEDUCE | MS_LEADER
            | MS_GUARDIAN | MS_SELL | MS_ORACLE | MS_PRIEST | MS_BOAST | MS_IMITATE => true,
            // These only if the hero is of their kind.
            MS_ORC | MS_GRUNT | MS_LAUGH | MS_ROAR | MS_BELLOW | MS_DJINNI | MS_VAMPIRE
            | MS_WERE | MS_SPELL => t.symbol == hero_symbol,
            _ => false,
        };
        gasps.then(|| EXCLAMATIONS[self.rng.below(EXCLAMATIONS.len() as i32) as usize])
    }
}

impl MonsterStore {
    /// The verb for monster `monster`'s angry noise.
    /// C: sounds.c:growl_sound()
    pub(crate) fn growl_verb(&self, catalog: &Catalog, monster: MonsterId) -> &'static str {
        match self.monster_type_of(catalog, monster).sound {
            MS_MEW | MS_HISS => "hiss",
            MS_BARK | MS_GROWL => "growl",
            MS_ROAR => "roar",
            MS_BELLOW => "bellow",
            MS_BUZZ => "buzz",
            MS_SQEEK => "squeal",
            MS_SQAWK => "screech",
            MS_NEIGH => "neigh",
            MS_WAIL => "wail",
            MS_GROAN => "groan",
            MS_MOO => "low",
            MS_SILENT => "commotion",
            _ => "scream",
        }
    }
}

fn hallucinated_sound(rng: &mut GameRng) -> &'static str {
    HALLUCINATED_SOUNDS[rng.below(HALLUCINATED_SOUNDS.len() as i32) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monster::Monster;

    /// C's growl_sound() in sounds.c: the verb for each kind of sound, and
    /// "scream" for the rest.
    #[test]
    fn angry_noises_follow_the_sound_kind() {
        let catalog = Catalog::default();
        for (species, expected) in [
            (PM_KITTEN, "hiss"),
            (PM_CHICKATRICE, "hiss"),
            (PM_JACKAL, "growl"),
            (PM_JAGUAR, "growl"),
            (PM_BABY_RED_DRAGON, "roar"),
            (PM_TITANOTHERE, "bellow"),
            (PM_KILLER_BEE, "buzz"),
            (PM_VAMPIRE_BAT, "squeal"),
            (PM_TENGU, "screech"),
            (PM_PONY, "neigh"),
            (PM_SHADE, "wail"),
            (PM_ETTIN_ZOMBIE, "groan"),
            (PM_ROTHE, "low"),
            (PM_NEWT, "commotion"),
            (PM_GREMLIN, "scream"),
        ] {
            let mut monsters = MonsterStore::default();
            let id = monsters.insert(Monster {
                id: 1,
                species,
                ..Monster::default()
            });
            assert_eq!(monsters.growl_verb(&catalog, id), expected, "{species:?}");
        }
    }
}
