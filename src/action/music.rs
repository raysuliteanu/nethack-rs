// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from music.c. The Git history records each
// change and its date.
//
// Copyright (c) 1989 by Jean-Christophe Collet
// NetHack may be freely redistributed.  See license for details.

//! Playing musical instruments: what they do to monsters, earthquakes and the
//! tune that works the castle's drawbridge.
//!
//! C: music.c

use crate::command::CommandResult;
use crate::dungeon::DungeonTopology;
use crate::dungeon::level::D_NODOOR;
use crate::dungeon::level::Level;
use crate::dungeon::level::{COLNO, ROWNO, Terrain};
use crate::dungeon::trap::{HOLD_BURIED_BALL, HOLD_PIT, is_pit};
use crate::end_of_game::Killer;
use crate::game::Context;
use crate::game::Hero;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::creation::{APPEARANCE_MONSTER, APPEARANCE_NOTHING};
use crate::monster::death::XKILL_NOMSG;
use crate::monster::traits::Creature;
use crate::object::names::grammar::{an, plural_suffix};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

/// C: beats
const DRUM_RIFFS: [&str; 8] = [
    "stepper",
    "one drop",
    "slow two",
    "triple stroke roll",
    "double shuffle",
    "half-time shuffle",
    "second line",
    "train",
];

/// How the hero plays, as bits.
/// C: PLAY_STUNNED
const PLAYS_STUNNED: u8 = 1;
/// C: PLAY_CONFUSED
const PLAYS_CONFUSED: u8 = 2;
/// C: PLAY_HALLU
const PLAYS_HALLUCINATING: u8 = 4;

impl Game {
    /// Noise wakes monsters within `distance`, and scares the nearest.
    /// C: music.c:awaken_monsters()
    fn noise_wakes_monsters(&mut self, distance: i32) {
        for monster in self.monsters.living_monsters(&self.level) {
            if self.monsters.is_alive(monster) {
                let d = self.monsters.monster_distance_to_hero(&self.hero, monster);
                if d < distance {
                    self.noise_wakes_monster(monster, d < distance / 3);
                }
            }
        }
    }

    /// Music puts monsters within `distance` to sleep.
    /// C: music.c:put_monsters_to_sleep()
    fn music_puts_monsters_to_sleep(&mut self, distance: i32) {
        for monster in self.monsters.living_monsters(&self.level) {
            if !self.monsters.is_alive(monster)
                || self.monsters.monster_distance_to_hero(&self.hero, monster) >= distance
            {
                continue;
            }
            let turns = self.rng.dice(10, 10);
            if self.put_monster_to_sleep(monster, turns, Some(TOOL_CLASS)) {
                // 10d10 turns, and noise to rouse.
                self.monsters.get_mut(monster).sleeping = true;
                self.sleeper_lets_go(monster);
            }
        }
    }

    /// Music charms snakes within `distance`.
    /// C: music.c:charm_snakes()
    fn charm_snakes(&mut self, distance: i32) {
        for monster in self.monsters.living_monsters(&self.level) {
            if !self.monsters.is_alive(monster)
                || self.monsters.monster_type_of(&self.catalog, monster).symbol != S_SNAKE
                || !self.monsters.get(monster).can_move
                || self.monsters.monster_distance_to_hero(&self.hero, monster) >= distance
            {
                continue;
            }
            let was_peaceful = self.monsters.get(monster).peaceful;
            self.monsters.music_calms_monster(monster);
            let was_seen = self.can_see_monster(monster);
            let m = self.monsters.get_mut(monster);
            m.undetected = false;
            let (x, y) = (m.position.x, m.position.y);
            self.update_location(x, y);
            if !self.can_see_monster(monster) {
                continue;
            }
            if was_seen {
                let name = self.monster_name_upper(monster);
                let quieter = if was_peaceful {
                    ""
                } else {
                    ", and now seems quieter"
                };
                self.print_message(&format!(
                    "{name} freezes, then sways with the music{quieter}."
                ));
            } else {
                let name = self.a_monster_name(monster);
                self.you(&format!("notice {name}, swaying with the music."));
            }
        }
    }

    /// Music calms nymphs within `distance`.
    /// C: music.c:calm_nymphs()
    fn calm_nymphs(&mut self, distance: i32) {
        for monster in self.monsters.living_monsters(&self.level) {
            if self.monsters.is_alive(monster)
                && self.monsters.monster_type_of(&self.catalog, monster).symbol == S_NYMPH
                && self.monsters.get(monster).can_move
                && self.monsters.monster_distance_to_hero(&self.hero, monster) < distance
            {
                self.monsters.get_mut(monster).sleeping = false;
                self.monsters.music_calms_monster(monster);
                if self.can_see_monster(monster) {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!(
                        "{name} listens cheerfully to the music, then seems quieter."
                    ));
                }
            }
        }
    }

    /// Music tames monsters within `distance`.
    /// C: music.c:charm_monsters()
    fn charm_monsters(&mut self, distance: i32) {
        // Only the engulfer, at distance 0, can hear.
        let distance = if self.hero.swallowed { 0 } else { distance };
        for monster in self.monsters.living_monsters(&self.level) {
            if self.monsters.is_alive(monster)
                && self.monsters.monster_distance_to_hero(&self.hero, monster) <= distance
                && (!self.monster_resists(monster, TOOL_CLASS, 0, false)
                    || self.monsters.get(monster).is_shopkeeper)
            {
                self.tame_monster(monster, None, true);
            }
        }
    }

    /// An earthquake opens a chasm at (`x`, `y`); `hero_in_pit` if the hero was
    /// on a pit before.
    /// C: music.c:do_pit()
    fn open_chasm(&mut self, x: i16, y: i16, hero_in_pit: bool) {
        let at = Coord { x, y };
        let Some(chasm) = self.make_trap(at, PIT) else {
            return; // No pit if portal at that location.
        };
        self.level.traps[chasm].seen = true;
        let monster = self.level.monster_at_position(x, y);
        let seen = self.display.vision.can_see_location(x, y);
        if let Some(boulder) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y) {
            if seen {
                let below = if self.hero.is_at(x, y) {
                    " below you"
                } else {
                    ""
                };
                self.print_message(&format!("KADOOM!  The boulder falls into a chasm{below}!"));
            }
            if let Some(monster) = monster {
                self.monsters.get_mut(monster).trapped = false;
            }
            self.extract_object(boulder);
            self.floor_effects_with(boulder, x, y, "");
            return;
        }
        // Let liquid flow into the newly created chasm; adjust corresponding
        // code in apply.c for exploding wand of digging if you alter this
        // sequence.
        let filling = self.hole_filling(x, y, false);
        if filling != Terrain::Room {
            self.set_terrain_if_allowed(x, y, filling as i8);
            self.liquid_flows(at, filling, Some(chasm), None);
            // That deletes the trap, and might kill the monster.
            if self.level.trap_at(at).is_none() {
                return;
            }
        }
        if let Some(monster) = monster {
            self.monster_falls_into_chasm(monster, seen);
        } else if self.hero.is_at(x, y) {
            self.hero_stands_over_chasm(hero_in_pit);
        } else {
            self.update_location(x, y);
        }
    }

    /// C: music.c:do_pit(), for `monster` there, `seen` if the place is
    fn monster_falls_into_chasm(&mut self, monster: MonsterId, seen: bool) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.is_flyer() || t.is_clinger() {
            return;
        }
        let m = self.monsters.get_mut(monster);
        let was_trapped = std::mem::replace(&mut m.trapped, true);
        if !was_trapped {
            if seen {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} falls into a chasm!"));
            } else if t.humanoid() {
                self.you_hear("a scream!");
            }
        }
        // Falling is okay for falling down within a pit from jostling too.
        self.monster_self_touch(monster, Some("Falling, "), true);
        if !self.monsters.is_alive(monster) {
            return;
        }
        let damage = self.rng.roll(if was_trapped { 4 } else { 6 });
        let m = self.monsters.get_mut(monster);
        m.hit_points -= damage;
        if !m.is_dead() {
            return;
        }
        if seen {
            let name = if self.monsters.get(monster).tameness != 0 {
                use crate::monster::names::{Article, NameSuppression, SUPPRESS_SADDLE};
                let suppress = if self.monsters.monster_has_given_name(monster) {
                    SUPPRESS_SADDLE
                } else {
                    NameSuppression::empty()
                };
                self.monster_name_with(monster, Article::The, Some("poor"), suppress, false)
            } else {
                self.monster_name(monster)
            };
            self.you(&format!("destroy {name}!"));
        } else {
            self.print_message("It is destroyed!");
        }
        self.hero_kills_monster(monster, XKILL_NOMSG);
    }

    /// C: music.c:do_pit(), for the hero there
    fn hero_stands_over_chasm(&mut self, was_in_pit: bool) {
        let trapped = |g: &Self, kind| g.hero.trap_turns != 0 && g.hero.trap_type == kind;
        if trapped(self, HOLD_BURIED_BALL) {
            // Note: the chain should break if a pit gets created at the buried
            // ball's location, which is not necessarily here.
            self.your("chain breaks!");
            self.free_hero_from_trap(true);
        }
        let t = self.creature_type(Creature::Hero);
        if self.hero.levitation() || self.flying() || t.is_clinger() {
            if !was_in_pit {
                self.print_message("A chasm opens up under you!");
                self.you("don't fall in!");
            }
            return;
        }
        if !was_in_pit || !trapped(self, HOLD_PIT) {
            self.you("fall into a chasm!");
            let turns = self.rng.range(6, 2) as u32;
            self.set_hero_trapped(turns, HOLD_PIT);
            let damage = self.rng.roll(6);
            let damage = self.hero.maybe_half_physical_damage(damage);
            self.lose_hit_points(damage, Killer::Plain("fell into a chasm"));
            self.self_touch_as("Falling, you");
            return;
        }
        let sides = if self.hero_extras.role.species == PM_ARCHEOLOGIST {
            3
        } else {
            9
        };
        let luck = self.luck();
        let keeps_footing = !(self.hero.fumbling() && self.rng.below(5) != 0)
            && (self.rng.luck_adjusted(sides, luck) == 0
                || (self.current_attribute(A_DEX) > 7 && self.rng.below(5) != 0));
        self.you("are jostled around violently!");
        let turns = self.rng.range(6, 2) as u32;
        self.set_hero_trapped(turns, HOLD_PIT);
        let damage = self.rng.roll(if keeps_footing { 2 } else { 4 });
        let damage = self.hero.maybe_half_physical_damage(damage);
        self.lose_hit_points(damage, Killer::Plain("hurt in a chasm"));
        if keeps_footing {
            self.exercise(A_DEX, true);
        } else {
            let shaken = self.hero.is_polymorphed() && (t.slithy() || t.has_no_limbs());
            self.self_touch_as(if shaken {
                "Shaken, you"
            } else {
                "Falling down, you"
            });
        }
    }

    /// An earthquake of `force` around the hero.
    /// C: music.c:do_earthquake()
    fn earthquake(&mut self, force: i32) {
        let hero = self.hero.position;
        let in_pit = self
            .level
            .trap_at(hero)
            .is_some_and(|t| is_pit(i32::from(self.level.traps[t].kind)));
        let force = force.min(13); // Sanity precaution; the most is 10.
        let reach = (force * 2) as i16;
        let columns = (hero.x - reach).max(1)..=(hero.x + reach).min(COLNO as i16 - 1);
        let rows = (hero.y - reach).max(0)..=(hero.y + reach).min(ROWNO as i16 - 1);
        for x in columns {
            for y in rows.clone() {
                self.earthquake_shakes(x, y, force, in_pit);
            }
        }
    }

    /// C: music.c:do_earthquake(), at one place
    fn earthquake_shakes(&mut self, x: i16, y: i16, force: i32, hero_in_pit: bool) {
        let seen = |g: &Self| g.display.vision.can_see_location(x, y);
        if let Some(monster) = self.level.monster_at_position(x, y) {
            self.wake_up(monster, true); // Peaceful monster will become hostile.
            if self.monsters.get(monster).undetected {
                self.monsters.get_mut(monster).undetected = false;
                self.update_location(x, y);
                let t = self.monsters.monster_type_of(&self.catalog, monster);
                if t.ceiling_hider() {
                    if seen(self) {
                        let name = self.a_monster_name_upper(monster);
                        self.print_message(&format!("{name} is shaken loose from the ceiling!"));
                    } else if !t.is_flyer() {
                        self.you_hear("a thump.");
                    }
                }
            }
            if !matches!(
                self.monsters.get(monster).appearance_type,
                APPEARANCE_NOTHING | APPEARANCE_MONSTER
            ) {
                self.reveal_mimic(monster);
            }
        }
        if self.rng.below(14 - force) != 0 {
            return;
        }
        let mut terrain = self.level.terrain_at(x, y);
        let furniture = match terrain {
            Terrain::Fountain => Some("fountain falls".to_owned()),
            Terrain::Sink => Some("kitchen sink falls".to_owned()),
            Terrain::Grave => Some("headstone topples".to_owned()),
            Terrain::Throne => Some("throne falls".to_owned()),
            Terrain::Altar => {
                let mask = self.level.altar_mask_at(&self.monsters, x, y);
                // Always preserve the high altars.
                if mask & crate::display::AM_SANCTUM != 0 {
                    return;
                }
                let alignment = crate::monster::priest::altar_alignment(mask);
                let whose = crate::hero::role::alignment_text(alignment);
                Some(format!("{whose} altar falls"))
            }
            _ => None,
        };
        if let Some(what) = furniture {
            if seen(self) {
                self.print_message_the(&format!("{what} into a chasm."));
            }
            if terrain == Terrain::Altar {
                let mask = self.level.altar_mask_at(&self.monsters, x, y);
                self.desecrate_altar(false, crate::monster::priest::altar_alignment(mask));
            }
            self.open_chasm(x, y, hero_in_pit);
            return;
        }
        match terrain {
            Terrain::SecretCorridor => {
                self.level
                    .cell_mut(Coord { x, y })
                    .expect("earthquake() keeps to the map")
                    .terrain = Terrain::Corridor;
                self.display.unblock_point(x, y);
                if seen(self) {
                    self.print_message("A secret corridor is revealed.");
                }
                terrain = Terrain::Corridor;
            }
            Terrain::SecretDoor => {
                self.secret_door_to_door(Coord { x, y });
                if seen(self) {
                    self.print_message("A secret door is revealed.");
                }
                terrain = Terrain::Door;
            }
            _ => {}
        }
        match terrain {
            Terrain::Corridor | Terrain::Room => self.open_chasm(x, y, hero_in_pit),
            // If already doorless, treat like room or corridor.
            Terrain::Door if self.level.door_flags_at(x, y) == D_NODOOR => {
                self.open_chasm(x, y, hero_in_pit);
            }
            Terrain::Door => {
                // Make the door collapse: wasn't doorless, now it will be.
                self.level.set_door_flags(x, y, |_| D_NODOOR);
                self.recalculate_block_point(x, y);
                self.update_location(x, y); // Before the message.
                if seen(self) {
                    self.print_message_the("door collapses.");
                }
                if self.level.shop_room_at(x, y) != 0 {
                    self.add_damage(x, y, 0);
                }
            }
            _ => {}
        }
    }

    /// Tells how the hero starts to play `instrument`.
    /// C: music.c:do_improvisation()
    fn describe_performance(&mut self, instrument: ObjectId) {
        let mut mode = 0;
        if self.hero.stunned() {
            mode |= PLAYS_STUNNED;
        }
        if self.hero.has_property(CONFUSION) {
            mode |= PLAYS_CONFUSED;
        }
        if self.hero.hallucination() {
            mode |= PLAYS_HALLUCINATING;
        }
        if self.rng.below(2) == 0 {
            if mode == PLAYS_STUNNED | PLAYS_CONFUSED {
                mode = if self.rng.below(2) == 0 {
                    PLAYS_STUNNED
                } else {
                    PLAYS_CONFUSED
                };
            }
            if mode & PLAYS_HALLUCINATING != 0 {
                mode = PLAYS_HALLUCINATING;
            }
        }
        let deaf = self.hero.deaf();
        match mode {
            0 => {
                let name = self.your_object_name(instrument);
                self.you(&format!("start playing {name}."));
            }
            PLAYS_STUNNED if deaf => self.you_feel("a monotonous vibration."),
            PLAYS_STUNNED => self.you("radiate an obnoxious droning sound."),
            PLAYS_CONFUSED if deaf => self.you_feel("a jarring vibration."),
            PLAYS_CONFUSED => self.you("generate a raucous noise."),
            PLAYS_HALLUCINATING => {
                self.you("disseminate a kaleidoscopic display of floating butterflies.");
            }
            _ => self.print_message("What you perform is quite far from music..."),
        }
    }

    /// The hero plays whatever comes to mind on `instrument`.
    /// C: music.c:do_improvisation()
    fn improvise(&mut self, instrument: ObjectId) {
        let clear_headed = !(self.hero.stunned() || self.hero.has_property(CONFUSION));
        let o = self.objects.get(instrument);
        let mut kind = o.kind;
        let mut mundane = false;
        // If it won't yield a special effect, make sound of mundane counterpart.
        if !clear_headed || o.special <= 0 {
            while self.catalog.object_types.types[kind.index()].magic {
                kind.0 -= 1;
                mundane = true;
            }
        }
        self.describe_performance(instrument);
        let familiar = self.context.improvise_notes(&self.hero, &mut self.rng);
        let level = self.hero.experience_level;
        let deaf = self.hero.deaf();
        match kind {
            MAGIC_FLUTE => {
                // Make monsters fall asleep.
                self.consume_object_charge(instrument);
                let seem = if deaf { "seem to " } else { "" };
                let how = if self.hero.hallucination() {
                    "piped"
                } else {
                    "soft"
                };
                let known = if familiar { ", familiar" } else { "" };
                self.you(&format!("{seem}produce {how}{known} music."));
                self.music_puts_monsters_to_sleep(level * 5);
                self.exercise(A_DEX, true);
            }
            WOODEN_FLUTE => {
                // May charm snakes.
                let charms = self.plays_well() && clear_headed;
                let how = if charms { "trill" } else { "toot" };
                if deaf {
                    let name = self.your_object_name(instrument);
                    self.you_feel(&format!("{name} {how}."));
                } else {
                    let what = self.the_object_with_verb(instrument, Some(how));
                    let known = if familiar { " a familiar tune" } else { "" };
                    self.print_message(&format!("{what}{known}."));
                }
                if charms {
                    self.charm_snakes(level * 3);
                }
                self.exercise(A_DEX, true);
            }
            FIRE_HORN | FROST_HORN => self.play_magic_horn(instrument),
            TOOLED_HORN => {
                // Awaken or scare monsters.
                if deaf {
                    self.you("blow into the horn.");
                } else {
                    let known = if familiar { ", yet familiar," } else { "" };
                    self.you(&format!("produce a frightful, grave{known} sound."));
                }
                self.noise_wakes_monsters(level * 30);
                self.exercise(A_WIS, false);
            }
            BUGLE => {
                // Awaken & attract soldiers.
                if deaf {
                    self.you("blow into the bugle.");
                } else {
                    let known = if familiar { ", familiar" } else { "" };
                    let name = self.your_object_name(instrument);
                    self.you(&format!("extract a loud{known} noise from {name}."));
                }
                self.awaken_soldiers(Creature::Hero);
                self.exercise(A_WIS, false);
            }
            MAGIC_HARP => {
                // Charm monsters.
                self.consume_object_charge(instrument);
                if deaf {
                    self.you_feel("very soothing vibrations.");
                } else {
                    let what = self.the_object_with_verb(instrument, Some("produce"));
                    let known = if familiar { " and familiar" } else { "" };
                    self.print_message(&format!("{what} very attractive{known} music."));
                }
                self.charm_monsters((level - 1) / 3 + 1);
                self.exercise(A_DEX, true);
            }
            WOODEN_HARP => {
                // May calm nymphs.
                let calms = self.plays_well() && clear_headed;
                if deaf {
                    self.you_feel("soothing vibrations.");
                } else {
                    let name = self.your_object_name_capitalized(instrument);
                    let how = match (calms, familiar) {
                        (true, true) => "produces a familiar, lilting melody",
                        (true, false) => "produces a lilting melody",
                        (false, true) => "twangs a familiar tune",
                        (false, false) => "twangs",
                    };
                    self.print_message(&format!("{name} {how}."));
                }
                if calms {
                    self.calm_nymphs(level * 3);
                }
                self.exercise(A_DEX, true);
            }
            DRUM_OF_EARTHQUAKE => {
                // Create several pits; a drum can cause them even on a level
                // that can't be dug.
                self.consume_object_charge(instrument);
                self.you("produce a heavy, thunderous rolling!");
                let place = self.hero.kind_of_level(&self.topology);
                self.print_message_the(&format!("entire {place} is shaking around you!"));
                self.earthquake((level - 1) / 3 + 1);
                // Shake up monsters in a much larger radius...
                self.noise_wakes_monsters((ROWNO * COLNO) as i32);
                self.make_known(DRUM_OF_EARTHQUAKE);
            }
            _ => self.beat_drum(mundane, familiar),
        }
    }

    /// Whether the hero plays a flute or harp well enough to charm.
    /// C: music.c:do_improvisation()
    fn plays_well(&mut self) -> bool {
        let dexterity = i32::from(self.current_attribute(A_DEX));
        self.rng.below(dexterity) + self.hero.experience_level > 25
    }

    /// C: music.c:do_improvisation(), for a leather drum
    fn beat_drum(&mut self, mundane: bool, familiar: bool) {
        if mundane {
            let (verb, riff) = self.in_call_order(
                |g| {
                    if g.rng.below(2) != 0 {
                        "butcher"
                    } else if g.rng.below(2) != 0 {
                        "manage"
                    } else {
                        "pull off"
                    }
                },
                |g| DRUM_RIFFS[g.rng.below(DRUM_RIFFS.len() as i32) as usize],
            );
            self.you(&format!("{verb} {}.", an(riff)));
        } else {
            if self.hero.deaf() {
                self.you("pound on the drum.");
            } else {
                let known = if familiar { "familiar " } else { "" };
                self.you(&format!("beat a {known}deafening row!"));
                let turns = self.rng.range(20, 30);
                self.hero.increment_intrinsic_timeout(DEAF, turns.into());
            }
            self.exercise(A_WIS, false);
        }
        let loudness = if mundane { 5 } else { 40 };
        self.noise_wakes_monsters(self.hero.experience_level * loudness);
        self.display.state.update_status = true;
    }

    /// The hero plays a fire or frost horn, which works like the wand.
    /// C: music.c:do_improvisation()
    fn play_magic_horn(&mut self, horn: ObjectId) {
        let kind = self.objects.get(horn).kind;
        self.consume_object_charge(horn);
        if !self.get_direction(None) {
            let what = self.the_object_with_verb(horn, Some("vibrate"));
            self.print_message(&format!("{what}."));
            return;
        } else if (self.hero.dx, self.hero.dy, self.hero.dz) == (0, 0, 0) {
            let damage = self.zap_yourself(horn, true);
            if damage != 0 {
                let him = if self.flags.female { "her" } else { "him" };
                let how = format!("using a magical horn on {him}self");
                self.lose_hit_points(damage, Killer::By(&how));
            }
        } else {
            let ray = crate::combat::rays::ray_of_damage(if kind == FROST_HORN {
                AD_COLD
            } else {
                AD_FIRE
            });
            if !self.hero.blind() {
                let what = self.hero.flash_text(&mut self.rng, ray);
                self.print_message(&format!("A {what} blasts out of the horn!"));
            }
            self.context.loop_state.current_wand = Some(horn);
            let dice = self.rng.range(6, 6);
            self.hero_buzz(ray, dice);
            self.context.loop_state.current_wand = None;
        }
        self.make_known(kind);
    }

    /// The hero plays `instrument`.
    /// C: music.c:do_play_instrument()
    pub(super) fn play_instrument(&mut self, instrument: ObjectId) -> CommandResult {
        let kind = self.objects.get(instrument).kind;
        let drum = matches!(kind, LEATHER_DRUM | DRUM_OF_EARTHQUAKE);
        let harp = matches!(kind, WOODEN_HARP | MAGIC_HARP);
        if self.underwater() {
            self.you_cant("play music underwater!");
            return CommandResult::OK;
        }
        if !drum && !harp && !self.can_blow(Creature::Hero) {
            let name = self.the_simple_object_name(instrument);
            self.you(&format!("are incapable of playing {name}."));
            return CommandResult::OK;
        }
        let muddled =
            self.hero.stunned() || self.hero.has_property(CONFUSION) || self.hero.hallucination();
        let mut answer = b'y';
        if !drum && !muddled {
            answer = self.ask_yes_no_quit("Improvise?");
            if answer == b'q' {
                self.print_message("Never mind.");
                return CommandResult::OK;
            }
        }
        if answer != b'n' {
            self.improvise(instrument);
            return CommandResult::TIME;
        }
        let Some(tune) = self.ask_for_tune() else {
            self.print_message("Never mind.");
            return CommandResult::OK;
        };
        let name = self.object_name(instrument);
        let name = self.catalog.the(&mut self.program, &name);
        self.you(&if self.hero.deaf() {
            format!("can feel {name} emitting vibrations.")
        } else {
            format!("extract a strange sound from {name}!")
        });
        // Check if there was the Stronghold drawbridge near and if the tune
        // conforms to what we're waiting for.
        if self.topology.is_named(self.hero.level, "castle") {
            self.exercise(A_WIS, true); // Just for trying.
            self.play_for_drawbridge(&tune);
        }
        CommandResult::TIME
    }

    /// The tune that the player wants to play, unless they change their mind.
    /// C: music.c:do_play_instrument()
    fn ask_for_tune(&mut self) -> Option<Vec<u8>> {
        if self.hero.events.heard_tune == 2 {
            match self.ask_yes_no_quit("Play the passtune?") {
                b'q' => return None,
                b'y' => return Some(self.topology.castle_tune.clone().into_bytes()),
                _ => {}
            }
        }
        let typed = self.ask_line("What tune are you playing? [5 notes, A-G]");
        let typed = nethack_data::support::util::collapse_spaces(typed.as_ref());
        if typed.first() == Some(&0x1b) {
            return None;
        }
        // Convert to uppercase and change any "H" to the expected "B".
        let note = |c: &u8| match c.to_ascii_uppercase() {
            b'H' => b'B',
            c => c,
        };
        Some(typed.iter().map(note).collect())
    }

    /// `tune` may work the drawbridge next to the hero at the castle, or let
    /// them hear how near it comes.
    /// C: music.c:do_play_instrument()
    fn play_for_drawbridge(&mut self, tune: &[u8]) {
        use crate::hero::prayer::ACHIEVEMENT_TUNE;
        let hero = self.hero.position;
        let nearby = |g: &Self| {
            for y in hero.y - 1..=hero.y + 1 {
                for x in hero.x - 1..=hero.x + 1 {
                    if crate::dungeon::level::is_on_map(x, y)
                        && let Some(span) = g.level.drawbridge_span(x, y)
                    {
                        return Some(span);
                    }
                }
            }
            None
        };
        let right = self.topology.castle_tune.clone().into_bytes();
        if tune == right {
            // Search for the drawbridge.
            if let Some(Coord { x, y }) = nearby(self) {
                // Tune now fully known.
                self.hero.events.heard_tune = 2;
                self.record_achievement(ACHIEVEMENT_TUNE);
                if self.level.terrain_at(x, y) == Terrain::DrawbridgeDown {
                    self.close_drawbridge(Coord { x, y });
                } else {
                    self.open_drawbridge(Coord { x, y });
                }
            }
            return;
        }
        if self.hero.deaf() {
            return;
        }
        // Okay, it wasn't the right tune, but perhaps we can give the player
        // some hints like in the Mastermind game.
        self.hero.events.heard_tune = self.hero.events.heard_tune.max(1);
        if nearby(self).is_none() {
            return;
        }
        let (tumblers, gears) = compare_tunes(tune, &right);
        let (s, gear_s) = (plural_suffix(tumblers.into()), plural_suffix(gears.into()));
        if tumblers != 0 && gears != 0 {
            self.you_hear(&format!(
                "{tumblers} tumbler{s} click and {gears} gear{gear_s} turn."
            ));
        } else if tumblers != 0 {
            self.you_hear(&format!("{tumblers} tumbler{s} click."));
        } else if gears != 0 {
            self.you_hear(&format!("{gears} gear{gear_s} turn."));
            // Could only get `gears == 5` by playing five correct notes
            // followed by excess; otherwise, tune would have matched above.
            if gears == 5 {
                self.hero.events.heard_tune = 2;
                self.record_achievement(ACHIEVEMENT_TUNE);
            }
        }
    }
}

impl Context {
    /// The hero makes up a tune, or cannot think of another: whether it is the
    /// same as last time.
    /// C: music.c:improvised_notes()
    fn improvise_notes(&mut self, hero: &Hero, rng: &mut GameRng) -> bool {
        // You can change your tune, usually.
        if hero.has_property(UNCHANGING) && self.action.jingle[0] != 0 {
            return true;
        }
        let count = rng.roll(self.action.jingle.len() as i32 - 1) as usize;
        for note in &mut self.action.jingle[..count] {
            *note = b'A' as i8 + rng.below(7) as i8;
        }
        self.action.jingle[count] = 0;
        false
    }
}

impl MonsterStore {
    fn living_monsters(&self, level: &Level) -> Vec<MonsterId> {
        self.monster_chain(level.monsters)
    }
}

impl Hero {
    /// What kind of place the level is.
    /// C: music.c:generic_lvl_desc()
    fn kind_of_level(&self, topology: &DungeonTopology) -> &'static str {
        let here = self.level;
        if topology.is_named(here, "astral") {
            "astral plane"
        } else if topology.in_endgame(here) {
            "plane"
        } else if topology.is_named(here, "sanctum") {
            "sanctum"
        } else if topology.in_sokoban(here) {
            "puzzle"
        } else if topology.in_v_tower(here) {
            "tower"
        } else {
            "dungeon"
        }
    }
}

impl MonsterStore {
    pub(crate) fn is_alive(&self, monster: MonsterId) -> bool {
        self.contains(monster) && !self.get(monster).is_dead()
    }

    /// Music makes `monster` peaceful.
    fn music_calms_monster(&mut self, monster: MonsterId) {
        let m = self.get_mut(monster);
        m.peaceful = true;
        m.deserves_retaliation = false;
        m.strategy &= !STRAT_WAITMASK;
    }
}

/// How many notes of `tune` are in the wrong place (tumblers) and in the right
/// one (gears), compared to the `right` tune.
/// C: music.c:do_play_instrument()
fn compare_tunes(tune: &[u8], right: &[u8]) -> (i32, i32) {
    let (mut tumblers, mut gears) = (0, 0);
    let mut matched = [false; 5];
    for (x, &note) in tune.iter().take(5).enumerate() {
        if right.get(x) == Some(&note) {
            gears += 1;
            matched[x] = true;
            continue;
        }
        for (y, &other) in right.iter().enumerate() {
            if !matched[y] && note == other && tune.get(y) != Some(&other) {
                tumblers += 1;
                matched[y] = true;
                break;
            }
        }
    }
    (tumblers, gears)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawbridge_gives_mastermind_hints() {
        assert_eq!(compare_tunes(b"ABCDE", b"ABCDE"), (0, 5));
        assert_eq!(compare_tunes(b"BACDE", b"ABCDE"), (2, 3));
        assert_eq!(compare_tunes(b"AAAAA", b"ABCDE"), (0, 1));
        assert_eq!(compare_tunes(b"EG", b"ABCDE"), (1, 0));
        assert_eq!(compare_tunes(b"", b"ABCDE"), (0, 0));
    }
}
