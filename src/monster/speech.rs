// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from sounds.c, invent.c and mplayer.c. The
// Git history records each change and its date.
//
// Copyright (c) 1989 Janet Walz, Mike Threepoint
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2023.
// Copyright (c) Izchak Miller, 1992.
// NetHack may be freely redistributed.  See license for details.

//! What monsters say and what noises they make when spoken to or hungry.
//!
//! C: sounds.c

use crate::command::CommandResult;
use crate::dungeon::level::Terrain;
use crate::game::{Clock, Game, MonsterId};
use crate::monster::body_parts::BLOOD;
use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_OBJECT};
use crate::monster::traits::Creature;
use crate::object::names::grammar::an;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::MonsterSound;
use nethack_data::tables::ids::*;

/// C: FULL_MOON
const FULL_MOON: u32 = 4;

/// What comes of speaking.
enum Speech {
    Nothing,
    /// The monster does this.
    /// C: pline_msg
    Does(&'static str),
    /// The monster says this.
    /// C: verbl_msg
    Says(String),
}

impl Game {
    /// Pet `monster` begs for food.
    /// C: sounds.c:beg()
    pub(super) fn pet_begs(&mut self, monster: MonsterId) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if self.monsters.get(monster).is_helpless() || !(t.carnivorous() || t.herbivorous()) {
            return;
        }
        // Presumably nearness and soundok checks have already been made.
        if !t.is_silent() && t.sound <= MS_ANIMAL {
            self.monster_makes_noise(monster);
        } else if t.sound >= MS_HUMANOID {
            if !self.can_spot_monster(monster) {
                let m = self.monsters.get(monster);
                let (x, y) = (m.position.x, m.position.y);
                self.map_invisible(x, y);
            }
            self.verbalize("I'm hungry.");
        } else if self.can_spot_monster(monster) {
            // This is pretty lame but is better than leaving out the block of
            // speech types between animal and humanoid.
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} seems famished."));
        }
    }

    /// Whether monster `monster` is a gecko, or looks like one.
    /// C: sounds.c:mon_is_gecko()
    fn seems_a_gecko(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        if m.species == PM_GECKO {
            return true;
        }
        if m.species == PM_LONG_WORM {
            return false;
        }
        // Result depends upon whether map spot shows a gecko, which will be
        // due to hallucination or to mimickery since it isn't one.
        self.species_shown_at(m.position) == Some(PM_GECKO)
    }

    /// The monster at `at` if it could notice the hero there.
    /// C: sounds.c:responsive_mon_at()
    fn responsive_monster_at(&self, at: Coord) -> Option<MonsterId> {
        let Coord { x, y } = at;
        self.level.monster_at_position(x, y).filter(|&monster| {
            let m = self.monsters.get(monster);
            let t = self.monsters.monster_type_of(&self.catalog, monster);
            !m.is_helpless()
                && m.can_see
                && t.has_eyes()
                && (!self.hero.has_property(INVIS) || t.perceives())
                && m.position == (Coord { x, y }) // Not a worm's tail.
        })
    }

    /// The hero doffs their hat at somebody; false if that took no time.
    /// C: sounds.c:tiphat()
    pub(crate) fn hero_tips_hat(&mut self) -> bool {
        const BOLT_LIM: i16 = 8;
        let Some(helmet) = self.hero_extras.worn.helmet else {
            return false;
        };
        let learned = !self.objects.get(helmet).buc_known;
        if self.cursed(helmet) {
            return learned; // If learned of curse, use a move.
        }
        if !self.get_direction(Some("At whom? (in what direction)")) {
            return learned;
        }
        let name = self.armor_simple_name(helmet);
        self.you(&format!("briefly doff your {name}."));
        let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
        if dx == 0 && dy == 0 {
            match (self.hero.dz, self.hero.steed) {
                (1.., Some(steed)) => {
                    if self.monsters.get(steed).is_helpless() {
                        let name = self.monster_name_upper(steed);
                        self.print_message(&format!("{name} doesn't notice."));
                    } else {
                        self.monster_makes_noise(steed);
                    }
                }
                (0, _) => self.print_message_the("lout here doesn't acknowledge you..."),
                (dz, _) => {
                    let place = if dz < 0 { "up" } else { "down" };
                    self.print_message(&format!("There's no one {place} there."));
                }
            }
            return true;
        }
        let (mut x, mut y) = (self.hero.position.x, self.hero.position.y);
        let mut monster = None;
        let (mut visible, mut unseen, mut statue) = (false, false, false);
        for range in 1..=BOLT_LIM + 1 {
            x += dx;
            y += dy;
            if !crate::dungeon::level::is_on_map(x, y)
                || (range > 1 && !self.display.vision.could_see(x, y))
            {
                // Switch back to the place of the previous monster.
                x -= dx;
                y -= dy;
                break;
            }
            monster = self.level.monster_at_position(x, y);
            visible = monster.is_some_and(|m| self.can_see_monster(m));
            let glyph = self.glyph_at(x, y);
            unseen = crate::display::glyph_is_invisible(glyph);
            statue = crate::command::look::glyph_is_statue(glyph)
                || (!visible
                    && !unseen
                    && self
                        .level
                        .visible_object_at(x, y)
                        .is_some_and(|o| self.objects.get(o).kind == STATUE));
            if visible
                && monster.is_some_and(|m| {
                    matches!(
                        self.monsters.get(m).appearance_kind(),
                        crate::monster::creation::APPEARANCE_FURNITURE
                            | crate::monster::creation::APPEARANCE_OBJECT
                    )
                })
            {
                visible = false;
                monster = None;
            }
            let answers = range == 1
                && monster
                    .is_some_and(|m| !self.monsters.monster_type_of(&self.catalog, m).is_silent())
                && self.responsive_monster_at(Coord { x, y }).is_some();
            if visible
                || unseen
                || (statue && self.hero.hallucination())
                || answers
                || !(self.level.accessible(x, y)
                    || self.level.terrain_at(x, y) == crate::dungeon::level::Terrain::IronBars)
            {
                break;
            }
        }
        if unseen || (statue && self.hero.hallucination()) {
            let what = if unseen { "unseen " } else { "" };
            self.print_message(&format!("That {what}creature is ignoring you!"));
            return true;
        }
        let Some(monster) = monster else {
            self.print_message("Nothing happens.");
            return true;
        };
        if self.responsive_monster_at(Coord { x, y }).is_none() {
            if visible {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} seems not to notice you."));
            } else {
                self.print_message("Nothing happens.");
            }
            return true;
        }
        // If this monster is waiting for something, prod it into action.
        self.monsters.get_mut(monster).strategy &= !STRAT_WAITMASK;
        if visible
            && self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .humanoid()
        {
            self.monster_answers_hat(monster);
        } else if nethack_data::support::util::chebyshev_distance(
            self.hero.position,
            Coord { x, y },
        ) <= 1
            && !self.hero.deaf()
            && self.monster_makes_noise(monster) != CommandResult::OK
        {
            if !visible {
                self.map_invisible(x, y);
            }
        } else if visible {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} doesn't respond."));
        } else {
            self.print_message("Nothing happens.");
        }
        true
    }

    /// Humanoid `monster` sees the hero doff their hat.
    /// C: sounds.c:tiphat()
    fn monster_answers_hat(&mut self, monster: MonsterId) {
        const REACTIONS: [&str; 3] = ["curses", "gestures rudely", "gestures offensively"];
        if self.monsters.get(monster).peaceful && !self.hero.conflict() {
            let name = self.monster_name_upper(monster);
            let Some(hat) = self.monsters.which_armor(&self.objects, monster, W_ARMH) else {
                self.print_message(&format!("{name} waves."));
                return;
            };
            let his = self.monster_his(monster);
            let what = self.armor_simple_name(hat);
            if self.objects.get(hat).cursed {
                self.print_message(&format!("{name} grasps {his} {what} but can't remove it."));
                self.objects.get_mut(hat).buc_known = true;
            } else {
                self.print_message(&format!("{name} tips {his} {what} in response."));
            }
            return;
        }
        let deaf = self.hero.deaf();
        let which = if deaf {
            self.rng.range(2, 1)
        } else {
            self.rng.below(3)
        };
        let twice = if deaf || which > 0 || self.rng.below(3) != 0 {
            0
        } else {
            self.rng.range(2, 1)
        };
        let name = self.monster_name_upper(monster);
        let mut what = REACTIONS[which as usize].to_owned();
        if twice != 0 {
            what = format!("{what} and {}", REACTIONS[twice as usize]);
        }
        self.print_message(&format!("{name} {what} at you..."));
    }

    /// The `#chat` command.
    /// C: sounds.c:dotalk()
    /// C: sounds.c:dochat()
    pub(crate) fn chat_command(&mut self) -> CommandResult {
        let t = self.creature_type(Creature::Hero);
        if t.is_silent() {
            let what = an(crate::monster::names::species_name(&t, self.flags.female));
            self.print_message(&format!("As {what}, you cannot speak."));
            return CommandResult::OK;
        }
        if self.hero.properties[STRANGLED].intrinsic != 0 {
            self.you_cant("speak.  You're choking!");
            return CommandResult::OK;
        }
        if self.hero.swallowed {
            self.print_message("They won't hear you out there.");
            return CommandResult::OK;
        }
        if self.underwater() {
            self.your("speech is unintelligible underwater.");
            return CommandResult::OK;
        }
        let hero = self.hero.position;
        if !self.hero.deaf()
            && !self.hero.blind()
            && let Some(object) = self.priced_object_at(hero)
        {
            // Standing on something in a shop and chatting causes the shopkeeper
            // to describe the price(s).
            self.quote_prices(object);
            return CommandResult::TIME;
        }
        if !self.get_direction(Some("Talk to whom? (in what direction)")) {
            return CommandResult::CANCEL;
        }
        if self.hero.dz > 0
            && let Some(steed) = self.hero.steed
        {
            if !self.monsters.get(steed).is_helpless() {
                return self.monster_makes_noise(steed);
            }
            let name = self.monster_name_upper(steed);
            self.print_message(&format!("{name} seems not to notice you."));
            return CommandResult::TIME;
        }
        if self.hero.dz != 0 {
            let place = if self.hero.dz < 0 { "up" } else { "down" };
            self.print_message(&format!("They won't hear you {place} there."));
            return CommandResult::OK;
        }
        if self.hero.dx == 0 && self.hero.dy == 0 {
            self.print_message("Talking to yourself is a bad habit for a dungeoneer.");
            return CommandResult::OK;
        }
        let x = hero.x + self.hero.dx as i16;
        let y = hero.y + self.hero.dy as i16;
        if !crate::dungeon::level::is_on_map(x, y) {
            return CommandResult::OK;
        }
        let monster = self.level.monster_at_position(x, y);
        let revealed = monster.filter(|&m| !self.monsters.get(m).undetected);
        if revealed.is_none() && self.chat_with_scenery(x, y) {
            return CommandResult::OK;
        }
        let Some(monster) = revealed.filter(|&m| {
            !matches!(
                self.monsters.get(m).appearance_kind(),
                APPEARANCE_FURNITURE | APPEARANCE_OBJECT
            )
        }) else {
            return CommandResult::OK;
        };
        // Sleeping monsters won't talk, except priests (who wake up).
        let m = self.monsters.get(monster);
        if m.is_helpless() && !m.is_priest {
            // If it is unseen, the player can't tell the difference between not
            // noticing them and just not existing, so skip the message.
            if self.can_spot_monster(monster) {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} seems not to notice you."));
            }
            return CommandResult::OK;
        }
        // If this monster is waiting for something, prod it into action.
        self.monsters.get_mut(monster).strategy &= !STRAT_WAITMASK;
        let m = self.monsters.get(monster);
        if !self.hero.deaf() && m.tameness != 0 && m.eating_timeout != 0 {
            if !self.can_spot_monster(monster) {
                self.map_invisible(x, y);
            }
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} is eating noisily."));
            return CommandResult::OK;
        }
        if self.hero.deaf() {
            let response = if t.humanoid() {
                "falls on deaf ears"
            } else {
                "is inaudible"
            };
            let from = if self.can_spot_monster(monster) {
                format!(" from {}", self.monster_name(monster))
            } else {
                String::new()
            };
            self.print_message(&format!("Any response{from} {response}."));
            return CommandResult::OK;
        }
        self.monster_makes_noise(monster)
    }

    /// The hero talks to a statue or wall at (`x`, `y`): whether there is one.
    /// C: sounds.c:dochat()
    fn chat_with_scenery(&mut self, x: i16, y: i16) -> bool {
        if self
            .level
            .visible_object_at(x, y)
            .is_some_and(|o| self.objects.get(o).kind == STATUE)
        {
            if !self.hero.blind() {
                // If hallucinating, you can't tell it's a statue.
                let what = if self.hero.hallucination() {
                    self.program
                        .random_monster_name(&self.catalog, &mut self.rng)
                } else {
                    "statue".to_owned()
                };
                self.print_message_the(&format!("{what} seems not to notice you."));
            }
            return true;
        }
        let terrain = self.level.terrain_at(x, y);
        if self.hero.deaf() || !(terrain.is_wall() || terrain == Terrain::SecretDoor) {
            return false;
        }
        // Talking to a wall; secret door remains hidden by behaving like a
        // wall; IS_WALL() test excludes solid rock even when that serves as a
        // wall bordering a corridor.
        if self.hero.blind()
            && !self.level.memory[crate::dungeon::level::cell_index(x, y)]
                .last_seen_terrain
                .is_wall()
        {
            // When blind, you can only talk to a wall if it has already been
            // mapped as a wall.
        } else if self.hero.hallucination() {
            let reply = wall_talk(&mut self.rng);
            self.print_message_the(&format!("wall {reply}"));
        } else {
            self.print_message("It's like talking to a wall.");
        }
        true
    }

    /// Monster `monster` makes its noise, or speaks.
    /// C: sounds.c:domonnoise()
    pub(super) fn monster_makes_noise(&mut self, monster: MonsterId) -> CommandResult {
        // Presumably nearness and sleep checks have already been made.
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster).clone();
        if self.hero.deaf() {
            return CommandResult::OK;
        }
        // Shopkeepers can handle being unable to speak.
        if t.is_silent() && !m.is_shopkeeper {
            let name = self.monster_name_upper(monster);
            let what = if self.hero.hallucination() {
                wall_talk(&mut self.rng)
            } else {
                "makes no sound."
            };
            self.print_message(&format!("{name} {what}"));
            return CommandResult::OK;
        }
        let hero = self.creature_type(Creature::Hero);
        let race = self.catalog.monster_types[self.hero_extras.race.species.index()];
        let mut sound = t.sound;
        if m.id == self.hero_extras.quest_status.leader_id && sound > MS_ANIMAL {
            // Leader might be poly'd; if he can still speak, give leader speech.
            sound = MS_LEADER;
        } else if sound == MS_GUARDIAN && m.species != self.hero_extras.role.guard_species {
            // Make sure it's your role's quest guardian; adjust if not.
            let kind = crate::monster::monster_type::genus(m.species, true);
            sound = self.catalog.monster_types[kind.index()].sound;
        } else if m.is_shopkeeper {
            // Even polymorphed, shopkeepers retain their minds and capitalist
            // bent.
            sound = MS_SELL;
        } else if sound == MS_ORC
            && (crate::monster::monster_type::same_race(&t, &hero)
                || crate::monster::monster_type::same_race(&t, &race)
                || self.hero.hallucination())
        {
            // Some normally non-speaking types can/will speak if hero is
            // similar.
            sound = MS_HUMANOID;
        } else if sound == MS_MOO && m.tameness == 0 {
            sound = MS_BELLOW;
        } else if self.hero.hallucination() && self.seems_a_gecko(monster) {
            // Silliness; formerly had a slight chance to interfere with
            // shopping.
            sound = MS_SELL;
        }
        // Be sure to do this before talking; the monster might teleport away.
        if !self.can_spot_monster(monster) {
            self.map_invisible(m.position.x, m.position.y);
        }
        let speech = match sound {
            MS_HISS if m.peaceful => return CommandResult::OK, // No sound.
            MS_ORACLE => return self.consult_oracle(monster),
            _ if sound <= MS_ANIMAL => self.animal_noise(monster, sound),
            _ => self.monster_talk(monster, sound),
        };
        match speech {
            Speech::Nothing => {}
            Speech::Does(what) => {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} {what}"));
            }
            Speech::Says(_) if sound == MS_NURSE && self.monsters.get(monster).cancelled => {
                self.verbalize("I hate this job!");
            }
            Speech::Says(what) if m.species == PM_DEATH => {
                // Death talks in CAPITAL LETTERS and without quotation marks.
                self.print_message(&what.to_ascii_uppercase());
            }
            Speech::Says(what) => self.verbalize(&what),
        }
        CommandResult::TIME
    }

    /// The noise of `sound` that monster `monster` makes, as animals do.
    /// C: sounds.c:domonnoise()
    fn animal_noise(&mut self, monster: MonsterId, sound: MonsterSound) -> Speech {
        let m = self.monsters.get(monster).clone();
        let hungry_time = self
            .monsters
            .tame_pet_memory(monster)
            .map_or(0, |p| p.hungry_time);
        let hungry = self.clock.moves > hungry_time;
        let full = hungry_time > self.clock.moves + 1000;
        let upset = m.confused || m.fleeing || m.trapped;
        Speech::Does(match sound {
            MS_BARK if self.flags.moon_phase == FULL_MOON && self.clock.is_night() => "howls.",
            MS_BARK if !m.peaceful => "growls.",
            MS_BARK if m.tameness != 0 && (upset || hungry || m.tameness < 5) => "whines.",
            MS_BARK if m.tameness != 0 && full => "yips.",
            // Dingos do not actually bark.
            MS_BARK if m.species == PM_DINGO => return Speech::Nothing,
            MS_BARK => "barks.",
            MS_MEW if m.tameness != 0 => {
                if upset || m.tameness < 5 {
                    "yowls."
                } else if hungry {
                    "meows."
                } else if full {
                    "purrs."
                } else {
                    "mews."
                }
            }
            MS_MEW | MS_GROWL | MS_ROAR if m.peaceful => "snarls.",
            MS_MEW | MS_GROWL => "growls!",
            MS_ROAR => "roars!",
            MS_SQEEK => "squeaks.",
            MS_SQAWK if m.species == PM_RAVEN && !m.peaceful => {
                return Speech::Says("Nevermore!".to_owned());
            }
            MS_SQAWK => "squawks.",
            MS_HISS => "hisses!",
            MS_BUZZ if m.peaceful => "drones.",
            MS_BUZZ => "buzzes angrily.",
            MS_GRUNT => "grunts.",
            MS_NEIGH if m.tameness < 5 => "neighs.",
            MS_NEIGH if hungry => "whinnies.",
            MS_NEIGH => "whickers.",
            MS_MOO => "moos.",
            MS_BELLOW => "bellows!",
            MS_CHIRP => "chirps.",
            MS_WAIL => "wails mournfully.",
            MS_GROAN if self.rng.below(3) != 0 => return Speech::Nothing,
            MS_GROAN => "groans.",
            MS_GURGLE => "gurgles.",
            MS_BURBLE => "burbles.",
            MS_TRUMPET => {
                self.wake_monsters_near(m.position.x, m.position.y, 11 * 11);
                "trumpets!"
            }
            MS_SHRIEK => {
                self.aggravate();
                "shrieks."
            }
            _ => unreachable!("not an animal's voice: {sound:?}"),
        })
    }

    /// What monster `monster`, whose voice is `sound`, has to say.
    /// C: sounds.c:domonnoise()
    fn monster_talk(&mut self, monster: MonsterId, sound: MonsterSound) -> Speech {
        let m = self.monsters.get(monster).clone();
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let says = |what: &str| Speech::Says(what.to_owned());
        match sound {
            MS_SHRIEK | MS_GROAN => self.animal_noise(monster, sound),
            MS_VAMPIRE => self.vampire_talk(monster),
            MS_WERE => {
                let full_moon = self.flags.moon_phase == FULL_MOON;
                if full_moon && (self.clock.is_night() ^ (self.rng.below(13) == 0)) {
                    let name = self.monster_name_upper(monster);
                    let his = self.monster_his(monster);
                    let what = if m.species == PM_HUMAN_WERERAT {
                        "shriek"
                    } else {
                        "howl"
                    };
                    self.print_message(&format!(
                        "{name} throws back {his} head and lets out a blood curdling {what}!"
                    ));
                    self.wake_monsters_near(m.position.x, m.position.y, 11 * 11);
                    Speech::Nothing
                } else {
                    Speech::Does("whispers inaudibly.  All you can make out is \"moon\".")
                }
            }
            MS_IMITATE => Speech::Does("imitates you."),
            MS_BONES => {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} rattles noisily."));
                self.you("freeze for a moment.");
                self.set_multi_turn(-2);
                self.context.loop_state.multi_reason = Some("scared by rattling".to_owned());
                self.context.loop_state.can_move_message = None;
                Speech::Nothing
            }
            MS_LAUGH => {
                const LAUGHS: [&str; 4] = ["giggles.", "chuckles.", "snickers.", "laughs."];
                Speech::Does(LAUGHS[self.rng.below(4) as usize])
            }
            MS_MUMBLE => Speech::Does("mumbles incomprehensibly."),
            MS_ORC => Speech::Does("grunts."),
            MS_DJINNI => {
                if m.tameness != 0 {
                    says("Sorry, I'm all out of wishes.")
                } else if m.peaceful {
                    if m.species == PM_WATER_DEMON {
                        Speech::Does("gurgles.")
                    } else {
                        says("I'm free!")
                    }
                } else if m.species == PM_PRISONER {
                    // Vague because prisoner might already be out of cell.
                    says("Get me out of here.")
                } else {
                    says("This will teach you not to disturb me!")
                }
            }
            MS_BOAST if !m.peaceful => match self.rng.below(4) {
                0 => {
                    let name = self.monster_name_upper(monster);
                    let his = self.monster_his(monster);
                    self.print_message(&format!("{name} boasts about {his} gem collection."));
                    Speech::Nothing
                }
                1 => Speech::Does("complains about a diet of mutton."),
                _ => {
                    self.wake_monsters_near(m.position.x, m.position.y, 7 * 7);
                    Speech::Does("shouts \"Fee Fie Foe Foo!\" and guffaws.")
                }
            },
            MS_BOAST | MS_HUMANOID => self.humanoid_talk(monster),
            MS_SEDUCE => {
                let seduces = self.options.system.seduce;
                if seduces
                    && t.symbol != S_NYMPH
                    && self.could_seduce(Creature::Monster(monster), Creature::Hero, None) == 1
                {
                    self.monster_seduces_hero(monster);
                    return Speech::Nothing;
                }
                let own_gender = if seduces { i32::from(m.female) } else { 0 };
                let mood = if (self.hero_form_gender() != own_gender) == seduces {
                    self.rng.below(3)
                } else {
                    0
                };
                match mood {
                    2 => says("Hello, sailor."),
                    1 => Speech::Does("comes on to you."),
                    _ => Speech::Does("cajoles you."),
                }
            }
            MS_ARREST if m.peaceful => {
                let whom = if self.flags.female { "Ma'am" } else { "Sir" };
                Speech::Says(format!("Just the facts, {whom}."))
            }
            MS_ARREST => {
                const ARRESTS: [&str; 3] = [
                    "Anything you say can be used against you.",
                    "You're under arrest!",
                    "Stop in the name of the Law!",
                ];
                says(ARRESTS[self.rng.below(3) as usize])
            }
            MS_SPELL => Speech::Does("seems to mutter a cantrip."),
            MS_NURSE => {
                let worn = self.hero_extras.worn;
                let armed = worn.weapon.is_some_and(|w| {
                    self.objects.get(w).class == WEAPON_CLASS
                        || self.objects.is_weapon_tool(&self.catalog, w)
                });
                let dressed = [
                    worn.cloak,
                    worn.body_armor,
                    worn.helmet,
                    worn.shield,
                    worn.gloves,
                    worn.boots,
                ]
                .iter()
                .any(Option::is_some);
                says(if armed {
                    "Put that weapon away before you hurt someone!"
                } else if dressed && self.hero_extras.role.species == PM_HEALER {
                    "Doc, I can't help you unless you cooperate."
                } else if dressed {
                    "Please undress so I can examine you."
                } else if worn.shirt.is_some() {
                    "Take off your shirt, please."
                } else {
                    "Relax, this won't hurt a bit."
                })
            }
            MS_PRIEST => {
                self.priest_talks(monster);
                Speech::Nothing
            }
            MS_LEADER | MS_NEMESIS | MS_GUARDIAN => {
                self.chat_with_quest_monster(monster);
                Speech::Nothing
            }
            MS_GUARD if self.hero_extras.money_count(&self.objects) != 0 => {
                says("Please drop that gold and follow me.")
            }
            MS_GUARD => says("Please follow me."),
            MS_SOLDIER => {
                const FOE: [&str; 3] = ["Resistance is useless!", "You're dog meat!", "Surrender!"];
                const PEACEFUL: [&str; 3] = [
                    "What lousy pay we're getting here!",
                    "The food's not fit for Orcs!",
                    "My feet hurt, I've been on them all day!",
                ];
                let lines = if m.peaceful { PEACEFUL } else { FOE };
                says(lines[self.rng.below(3) as usize])
            }
            MS_BRIBE if m.peaceful && m.tameness == 0 => {
                self.demon_talks(monster);
                Speech::Nothing
            }
            MS_BRIBE | MS_CUSS if m.peaceful => {
                if self.monsters.is_lawful_minion(&self.catalog, monster) {
                    says("It's not too late.")
                } else {
                    says("We're all doomed.")
                }
            }
            MS_BRIBE | MS_CUSS => {
                self.monster_cusses(monster);
                Speech::Nothing
            }
            MS_SELL
                if !self.hero.hallucination()
                    || t.is_silent()
                    || (m.is_shopkeeper && self.rng.below(2) == 0) =>
            {
                self.chat_with_shopkeeper(monster);
                Speech::Nothing
            }
            MS_SELL => {
                // Approximation of GEICO's advertising slogan (it actually
                // concludes with "save you 15% or more on car insurance.").
                let zorkmids = self.hero.currency(&mut self.rng, 15);
                Speech::Says(format!("15 minutes could save you 15 {zorkmids}."))
            }
            MS_RIDER => self.rider_talk(monster),
            _ => Speech::Nothing,
        }
    }

    /// What one of the Riders says. Death comments on a novel that the hero
    /// carries, and quotes himself.
    /// C: sounds.c:domonnoise()
    /// C: invent.c:u_have_novel()
    fn rider_talk(&mut self, rider: MonsterId) -> Speech {
        let death = self.monsters.get(rider).species == PM_DEATH;
        let novel = self
            .hero_extras
            .carrying(&self.objects, SPE_NOVEL)
            .filter(|_| death && !self.context.action.tribute.death_notice);
        if let Some(book) = novel {
            let title = self.objects.title_of_novel(&mut self.rng, book);
            self.context.action.tribute.death_notice = true;
            let mut text = format!("Ah, so you have a copy of /{title}/.");
            // No Death featured in these two, so exclude them.
            if !matches!(title, "Snuff" | "The Wee Free Men") {
                text.push_str("  I may have been misquoted there.");
            }
            return Speech::Says(text);
        }
        if death {
            if self.rng.below(3) != 0
                && let Some(quote) = self.program.death_quote(&mut self.context, &mut self.rng)
            {
                return Speech::Says(quote);
            }
            if self.rng.below(10) == 0 {
                return Speech::Does("is busy reading a copy of Sandman #8.");
            }
        }
        Speech::Says("Who do you think you are, War?".to_owned())
    }

    /// Vampires' talk depends on tameness, peacefulness, and time of night.
    /// C: sounds.c:domonnoise()
    fn vampire_talk(&mut self, monster: MonsterId) -> Speech {
        let now = nethack_data::support::calendar::LocalTime::from_epoch(self.clock.now);
        let night = nethack_data::support::calendar::night(&now);
        let form = self.hero.current_species;
        let polymorphed = self.hero.is_polymorphed();
        let kindred = polymorphed && matches!(form, PM_VAMPIRE | PM_VAMPIRE_LEADER);
        let night_child =
            polymorphed && matches!(form, PM_WOLF | PM_WINTER_WOLF | PM_WINTER_WOLF_CUB);
        let m = self.monsters.get(monster);
        let says = |what: &str| Speech::Says(what.to_owned());
        if m.tameness != 0 {
            if kindred {
                return says(if night {
                    "Good evening to you Master!"
                } else {
                    "Good day to you Master.  Why do we not rest?"
                });
            }
            let child = if night_child {
                "Child of the night, "
            } else {
                ""
            };
            let plea = if nethack_data::support::calendar::midnight(&now) {
                "I can stand this craving no longer!"
            } else if night {
                "I beg you, help me satisfy this growing craving!"
            } else {
                "I find myself growing a little weary."
            };
            Speech::Says(format!("{child}{plea}"))
        } else if m.peaceful {
            if kindred && night {
                let sibling = if self.flags.female {
                    "sister"
                } else {
                    "brother"
                };
                Speech::Says(format!("Good feeding {sibling}!"))
            } else if night_child && night {
                says("How nice to hear you, child of the night!")
            } else {
                says("I only drink... potions.")
            }
        } else if kindred {
            says("This is my hunting ground that you dare to prowl!")
        } else if form == PM_SILVER_DRAGON {
            says("Fool!  Your silver sheen does not frighten me!")
        } else if form == PM_BABY_SILVER_DRAGON {
            says("Young Fool!  Your silver sheen does not frighten me!")
        } else if self.rng.below(2) == 0 {
            let blood = self.hero.body_part(&self.catalog, BLOOD);
            Speech::Says(format!("I vant to suck your {blood}!"))
        } else {
            let name = &self.hero_extras.race.individual;
            let race = name
                .female
                .filter(|_| self.flags.female)
                .or(name.male)
                .or(self.hero_extras.race.noun)
                .unwrap_or_default();
            let race = crate::object::names::grammar::an(if polymorphed {
                self.hero_form_name_by_current_sex()
            } else {
                race
            });
            Speech::Says(format!("I vill come after {race} without regret!"))
        }
    }

    /// Generic humanoid behavior.
    /// C: sounds.c:domonnoise()
    /// C: mplayer.c:mplayer_talk()
    fn humanoid_talk(&mut self, monster: MonsterId) -> Speech {
        let m = self.monsters.get(monster).clone();
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let says = |what: &str| Speech::Says(what.to_owned());
        if !m.peaceful {
            if self.topology.in_endgame(self.hero.level) && t.is_player_monster() {
                const SAME_ROLE: [&str; 3] = [
                    "I can't win, and neither will you!",
                    "You don't deserve to win!",
                    "Mine should be the honor, not yours!",
                ];
                const OTHER_ROLE: [&str; 3] = [
                    "The low-life wants to talk, eh?",
                    "Fight, scum!",
                    "Here is what I have to say!",
                ];
                let lines = if m.species == self.hero_extras.role.species {
                    SAME_ROLE
                } else {
                    OTHER_ROLE
                };
                let line = lines[self.rng.below(3) as usize];
                self.verbalize(&format!("Talk? -- {line}"));
                return Speech::Nothing;
            }
            return Speech::Does("threatens you.");
        }
        let hungry = !m.is_minion
            && self
                .monsters
                .tame_pet_memory(monster)
                .is_some_and(|p| self.clock.moves > p.hungry_time);
        if m.fleeing {
            Speech::Does("wants nothing to do with you.")
        } else if m.hit_points < m.max_hit_points / 4 {
            Speech::Does("moans.")
        } else if m.confused || m.stunned {
            says(if self.rng.below(3) == 0 {
                "Huh?"
            } else if self.rng.below(2) != 0 {
                "What?"
            } else {
                "Eh?"
            })
        } else if !m.can_see {
            says("I can't see!")
        } else if m.trapped {
            if let Some(trap) = self.level.trap_at(m.position) {
                self.level.traps[trap].seen = true;
            }
            says("I'm trapped!")
        } else if m.hit_points < m.max_hit_points / 2 {
            Speech::Does("asks for a potion of healing.")
        } else if hungry {
            says("I'm hungry.")
        } else if t.is_elf() {
            // Specific monsters' interests.
            Speech::Does("curses orcs.")
        } else if t.is_dwarf() {
            Speech::Does("talks about mining.")
        } else if t.likes_magic() {
            Speech::Does("talks about spellcraft.")
        } else if t.symbol == S_CENTAUR {
            Speech::Does("discusses hunting.")
        } else if t.is_gnome() {
            let plan = if self.hero.hallucination() {
                self.rng.below(4)
            } else {
                0
            };
            says(match plan {
                1 => "Phase one, collect underpants.",
                3 => "Phase three, profit!",
                _ => "Many enter the dungeon, and few return to the sunlit lands.",
            })
        } else {
            match m.species {
                PM_HOBBIT => {
                    let hurt = m.hit_points < m.max_hit_points
                        && (m.max_hit_points <= 10 || m.hit_points <= m.max_hit_points - 10);
                    Speech::Does(if hurt {
                        "complains about unpleasant dungeon conditions."
                    } else {
                        "asks you about the One Ring."
                    })
                }
                PM_ARCHEOLOGIST => {
                    Speech::Does("describes a recent article in \"Spelunker Today\" magazine.")
                }
                PM_TOURIST => says("Aloha."),
                _ => Speech::Does("discusses dungeon exploration."),
            }
        }
    }
}

/// What something that does not answer does, to a hallucinating hero.
/// C: sounds.c:walltalkmsg()
fn wall_talk(rng: &mut GameRng) -> &'static str {
    const REPLIES: [&str; 8] = [
        "gripes about its job.",
        "tells you a funny joke!",
        "insults your heritage!",
        "chuckles.",
        "guffaws merrily!",
        "deprecates your exploration efforts.",
        "suggests a stint of rehab...",
        "doesn't seem to be interested.",
    ];
    let reply = rng.below(10) as usize;
    REPLIES[reply.min(REPLIES.len() - 1)]
}

impl Clock {
    /// Whether it is night.
    fn is_night(&self) -> bool {
        nethack_data::support::calendar::night(
            &nethack_data::support::calendar::LocalTime::from_epoch(self.now),
        )
    }
}
