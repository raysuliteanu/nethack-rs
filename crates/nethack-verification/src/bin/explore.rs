use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::{
    AMULET_CLASS, ARMOR_CLASS, BELL_OF_OPENING, CANDELABRUM_OF_INVOCATION, COIN_CLASS, FOOD_CLASS,
    POTION_CLASS, RIN_TELEPORT_CONTROL, RIN_TELEPORTATION, RING_CLASS, SCROLL_CLASS, SPBOOK_CLASS,
    SPE_BOOK_OF_THE_DEAD, TOOL_CLASS, W_SADDLE, WAND_CLASS, WAX_CANDLE, WEAPON_CLASS,
};
use nethack_rs::dungeon::level::{COLNO, ROWNO, Terrain};
use nethack_rs::game::Game;
use nethack_rs::interface::window::HeadlessWindowPort;
use nethack_verification::oracle_startup::{self, OracleOptions};

/// Plays the port by itself and writes the keys it used as a script for
/// `scripts/compare-replay.sh --prompts`, which then gives both engines the
/// same keys. Unlike blind random keys, it looks at the game: it walks to
/// shops, things, rooms and stairs, fights what stands next to the hero, eats
/// when hungry, and now and then does something at random. The same options
/// always give the same script.
///
/// With `--wizard`, it also uses the commands of wizard mode.
/// With `--supplies`, it also uses the things it has, as often as it walks.
///
/// With a SESSION number, the script saves the game at the end. The next session
/// in the same playground goes on with it, and plays in another way.
///
/// If the port panics at code that is not ported yet, the script ends there,
/// so that the rest of the game can still be compared.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    const USAGE: &str = "usage: explore [--seed N] [--role R] [--race R] [--gender G] \
                         [--align A] [--supplies S] [--wizard] [--playground DIR] COMMANDS \
                         SCRIPT [SESSION]";
    let mut args = std::env::args().skip(1).peekable();
    let mut options = OracleOptions::from_args(&mut args)?;
    options.prompts = true;
    let commands: usize = args.next().ok_or(USAGE)?.parse()?;
    let script = PathBuf::from(args.next().ok_or(USAGE)?);
    let session: Option<u64> = args.next().map(|s| s.parse()).transpose()?;

    let mut port = HeadlessWindowPort::new();
    port.scripted_prompts = true;
    let keys = Rc::new(RefCell::new(Keys {
        queue: port.input_queue(),
        used: port.consumed(),
        given: Vec::new(),
    }));
    let bot_seed = options.seed + 1_000_003 * session.unwrap_or(0);
    let player = Player::new(bot_seed, !options.supplies.is_empty());
    let player = Rc::new(RefCell::new(player));
    let mut game = options.game_with_window(Box::new(port), None);

    let mut left = commands;
    let mut saving = false;
    let (hook_keys, hook_script) = (keys.clone(), script.clone());
    let mut supplies = options.supplies.clone();
    game.interface.input_hook = Some(Box::new(move |game: &mut Game| {
        if game.interface.prompt_waits {
            let answer = player.borrow_mut().answer();
            hook_keys.borrow_mut().give(&answer);
            return;
        }
        if game.program.state.in_move_loop && !supplies.is_empty() {
            // Receive them now: a question that comes up meanwhile would
            // take the keys of the first command. This hook is out of the
            // game while it runs, so another one answers.
            let (keys, player) = (hook_keys.clone(), player.clone());
            game.interface.input_hook = Some(Box::new(move |_: &mut Game| {
                let answer = player.borrow_mut().answer();
                keys.borrow_mut().give(&answer);
            }));
            oracle_startup::give_supplies(game, &std::mem::take(&mut supplies));
        }
        let mut keys = hook_keys.borrow_mut();
        if !keys.queue.borrow().is_empty() {
            return; // The last command still has keys to give.
        }
        if left == 0 {
            if session.is_some() && !saving {
                saving = true;
                return keys.give(b"Sy");
            }
            finish(&keys, &hook_script);
        }
        left -= 1;
        let mut command = player.borrow_mut().command(game);
        if command.is_empty() {
            command.push(b's'); // Nothing to do after all.
        }
        keys.give(&command);
    }));
    let (end_keys, end_script) = (keys.clone(), script.clone());
    game.interface.end_hook = Some(Box::new(move |_: &mut Game| {
        finish(&end_keys.borrow(), &end_script);
    }));

    let run = std::panic::AssertUnwindSafe(|| -> Result<(), Box<dyn std::error::Error>> {
        options.start(&mut game)?;
        loop {
            game.move_loop_core();
        }
    });
    match std::panic::catch_unwind(run) {
        Ok(result) => result,
        Err(panic) => {
            // The hook may have been using the keys.
            if let Ok(keys) = keys.try_borrow() {
                keys.write(&script)?;
            }
            std::panic::resume_unwind(panic)
        }
    }
}

/// Writes the script and ends the process.
fn finish(keys: &Keys, script: &Path) -> ! {
    if let Err(error) = keys.write(script) {
        eprintln!("explore: writing the script: {error}");
        std::process::exit(1);
    }
    std::process::exit(0);
}

/// The keys given to the game.
struct Keys {
    queue: Rc<RefCell<VecDeque<u8>>>,
    used: Rc<Cell<usize>>,
    given: Vec<u8>,
}

impl Keys {
    fn give(&mut self, keys: &[u8]) {
        self.queue.borrow_mut().extend(keys);
        self.given.extend(keys);
    }

    /// Writes the keys that the game used.
    fn write(&self, script: &Path) -> std::io::Result<()> {
        std::fs::write(script, &self.given[..self.used.get()])
    }
}

/// Keys for the eight directions, in the order of `STEPS`.
const DIRECTIONS: &[u8; 8] = b"hykulnjb";
const STEPS: [(i16, i16); 8] = [
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
];

/// The keys that move the cursor from `from` to `to`.
fn move_cursor(keys: &mut Vec<u8>, from: Coord, to: Coord) {
    for (count, less, more) in [(to.x - from.x, b'h', b'l'), (to.y - from.y, b'k', b'j')] {
        let key = if count < 0 { less } else { more };
        let far = usize::from(count.unsigned_abs());
        keys.extend(std::iter::repeat_n(key.to_ascii_uppercase(), far / 8));
        keys.extend(std::iter::repeat_n(key, far % 8));
    }
}

/// What the player is walking to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Goal {
    Thing,
    Stairs,
    /// A fountain, altar or the like, to use.
    Furniture,
    Place,
}

/// Decides what to do next.
struct Player {
    random: u64,
    goal: Option<(Coord, Goal)>,
    /// How much longer to try for the goal.
    patience: u32,
    /// Where things have been looked at already.
    visited: Vec<(i16, i16, Coord)>,
    /// Whether to use the things in the inventory.
    uses_things: bool,
}

impl Player {
    fn new(seed: u64, uses_things: bool) -> Self {
        Self {
            random: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1,
            goal: None,
            patience: 0,
            visited: Vec::new(),
            uses_things,
        }
    }

    /// A number below `n`, from a generator of its own (xorshift).
    fn below(&mut self, n: usize) -> usize {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        (self.random >> 33) as usize % n
    }

    fn pick(&mut self, from: &[u8]) -> u8 {
        from[self.below(from.len())]
    }

    /// An answer to some prompt.
    fn answer(&mut self) -> Vec<u8> {
        match self.below(8) {
            0..=2 => vec![b'y'],
            3 => vec![b'n'],
            4 => vec![0x1b],
            5 => vec![b',', b'\n'],
            _ => vec![self.pick(b"abcdefghijklmnopqrstuvwxyz"), b'\n'],
        }
    }

    /// The command that uses one of the things in the inventory, and a
    /// direction for it, towards a monster if there is one.
    fn use_thing(&mut self, game: &Game) -> Vec<u8> {
        let things = game.objects.object_chain(game.hero_extras.inventory);
        if things.is_empty() {
            return vec![b's'];
        }
        let object = game.objects.get(things[self.below(things.len())]);
        let letter = object.inventory_letter as u8;
        let command = match object.class {
            WAND_CLASS => b"zzzzzE"[self.below(6)],
            SCROLL_CLASS | SPBOOK_CLASS => b'r',
            POTION_CLASS => b"qqqa"[self.below(4)],
            TOOL_CLASS => b"aaaw"[self.below(4)],
            WEAPON_CLASS => b"wwaQttt"[self.below(7)],
            ARMOR_CLASS => b"WT"[self.below(2)],
            RING_CLASS | AMULET_CLASS => b"PR"[self.below(2)],
            FOOD_CLASS => b"eea"[self.below(3)],
            _ => b"dt"[self.below(2)],
        };
        // Now and then anything gets thrown.
        let command = if self.below(16) == 0 { b't' } else { command };
        let direction = self.pick_target(game);
        vec![command, letter, direction]
    }

    /// A direction, towards a monster if there is one.
    fn pick_target(&mut self, game: &Game) -> u8 {
        let hero = game.hero.position;
        let target = STEPS.iter().position(|&(dx, dy)| {
            (1..8).any(|far| {
                game.level
                    .monster_at_position(hero.x + far * dx, hero.y + far * dy)
                    .is_some()
            })
        });
        match target {
            Some(i) if self.below(8) != 0 => DIRECTIONS[i],
            _ => b"hykulnjb<>."[self.below(11)],
        }
    }

    /// Fires what is ready, or kicks something next to the hero.
    fn use_force(&mut self, game: &Game) -> Vec<u8> {
        if self.below(2) == 0 {
            return vec![b'f', self.pick_target(game)];
        }
        let hero = game.hero.position;
        let kickable: Vec<usize> = (0..STEPS.len())
            .filter(|&i| {
                let at = Coord {
                    x: hero.x + STEPS[i].0,
                    y: hero.y + STEPS[i].1,
                };
                on_map(at)
                    && (game.level.objects_at[index(at)].is_some()
                        || game.level.monster_at_position(at.x, at.y).is_some()
                        || is_furniture(game, at)
                        || game.level.cell(at).is_ok_and(|c| {
                            matches!(
                                c.terrain,
                                Terrain::Door
                                    | Terrain::Tree
                                    | Terrain::SecretDoor
                                    | Terrain::SecretCorridor
                                    | Terrain::IronBars
                            )
                        }))
            })
            .collect();
        let direction = if kickable.is_empty() || self.below(8) == 0 {
            self.pick(DIRECTIONS)
        } else {
            DIRECTIONS[kickable[self.below(kickable.len())]]
        };
        vec![0x04, direction]
    }

    /// Disarms a trap that the hero knows, or looks for one on a door or box.
    fn disarm(&mut self, game: &Game) -> Vec<u8> {
        let hero = game.hero.position;
        let near: Vec<u8> = STEPS
            .iter()
            .zip(DIRECTIONS)
            .chain([(&(0, 0), &b'.')])
            .filter(|&(&(dx, dy), _)| {
                let at = Coord {
                    x: hero.x + dx,
                    y: hero.y + dy,
                };
                on_map(at)
                    && (game
                        .level
                        .trap_at(at)
                        .is_some_and(|t| game.level.traps[t].seen)
                        || game
                            .level
                            .cell(at)
                            .is_ok_and(|c| c.terrain == Terrain::Door)
                        || (at == hero && game.level.objects_at[index(at)].is_some()))
            })
            .map(|(_, &key)| key)
            .collect();
        let direction = if near.is_empty() || self.below(8) == 0 {
            self.pick(b"hykulnjb<>.")
        } else {
            self.pick(&near)
        };
        vec![meta(b'u'), direction]
    }

    /// Talks to someone next to the hero, or to nobody.
    fn chat(&mut self, game: &Game) -> Vec<u8> {
        vec![meta(b'c'), self.pick_target(game)]
    }

    /// The letter of one of the things in the inventory.
    fn pick_thing(&mut self, game: &Game) -> u8 {
        let things = game.objects.object_chain(game.hero_extras.inventory);
        if things.is_empty() {
            return 0x1b;
        }
        let thing = things[self.below(things.len())];
        game.objects.get(thing).inventory_letter as u8
    }

    /// Something to do at the fountain, altar or the like where the hero is.
    fn use_furniture(&mut self, game: &Game) -> Vec<u8> {
        let hero = game.hero.position;
        let terrain = game.level.cell(hero).map_or(Terrain::Stone, |c| c.terrain);
        let dip = |player: &mut Self| vec![meta(b'd'), player.pick_thing(game), b'y'];
        match terrain {
            Terrain::Fountain | Terrain::Sink => match self.below(8) {
                0..=3 => vec![b'q', b'y'],
                4 | 5 => dip(self),
                6 => vec![b'd', self.pick_thing(game)],
                _ => vec![meta(b's')],
            },
            Terrain::Altar => match self.below(6) {
                0 | 1 => vec![meta(b'p'), b'y'],
                2 | 3 => vec![meta(b'o'), b'y'],
                4 => vec![b'd', self.pick_thing(game)],
                _ => vec![meta(b's')],
            },
            _ => vec![meta(b's')],
        }
    }

    /// A command about the hero that needs nothing special.
    fn use_body(&mut self) -> Vec<u8> {
        match self.below(6) {
            0 | 1 => vec![meta(b'p'), b'y'],
            2 | 3 => vec![meta(b'R'), self.pick(DIRECTIONS)],
            4 => vec![meta(b't')],
            _ => vec![meta(b's')],
        }
    }

    /// Uses the hero's form, or an artifact or the like, or lists discoveries.
    fn use_power(&mut self, game: &Game) -> Vec<u8> {
        match self.below(8) {
            0 => vec![b'\\'],
            1 => vec![b'm', b'\\', self.pick(b"osca")],
            2 => vec![b'`', self.pick(b"abcdefg")],
            3 => vec![b'm', b'`', self.pick(b"osca"), b'a'],
            4 => vec![b'C', b'd', self.pick(b"abcdef")],
            5 if game.hero.hero_polymorphed() => {
                vec![meta(b'm'), self.pick_target(game)]
            }
            _ => {
                let artifact = game
                    .objects
                    .object_chain(game.hero_extras.inventory)
                    .into_iter()
                    .find(|&o| game.objects.get(o).artifact != 0);
                let letter = match artifact {
                    Some(o) if self.below(8) != 0 => game.objects.get(o).inventory_letter as u8,
                    _ => self.pick_thing(game),
                };
                vec![meta(b'i'), letter, self.pick_target(game)]
            }
        }
    }

    /// Lists something about the game so far.
    fn read_report(&mut self) -> Vec<u8> {
        let name = [
            "attributes",
            "chronicle",
            "chronicle",
            "chronicle",
            "conduct",
            "genocided",
            "overview",
            "vanquished",
        ][self.below(8)];
        format!("#{name}\n").into_bytes()
    }

    /// Asks for help, or for what can be done here or nearby.
    fn ask_for_help(&mut self, game: &Game) -> Vec<u8> {
        let letter = self.pick(b"aabbcdefghijkl");
        match self.below(16) {
            // Not the version (a) nor the options (g).
            0 | 1 => vec![b'?', self.pick(b"bcdefhijklmnop"), letter],
            2 => vec![meta(b'?'), b'a', b'z', 0x1b],
            3 => b"#?\n:*ill\nza\x1bsearch\n".to_vec(),
            4 => {
                let key = self.below(256) as u8;
                vec![b'&', key]
            }
            5 => vec![b'^', self.pick(b"qwertyaeg[@")],
            6 => vec![0x10, 0x12],
            7 | 8 => b"#lookaround\n".to_vec(),
            9 | 10 => [&b"#herecmdmenu\n"[..], &[letter, b'y']].concat(),
            11 => b"#retravel\n".to_vec(),
            12 if self.below(8) == 0 => [&b"#exploremode\n"[..], b"y"].concat(),
            12 | 13 => {
                // Point at a spot nearby.
                let mut keys = b"#therecmdmenu\n_".to_vec();
                let direction = self.pick(DIRECTIONS);
                keys.extend(std::iter::repeat_n(direction, 1 + self.below(4)));
                keys.extend([self.pick(b",."), letter]);
                keys
            }
            _ => {
                let direction = self.pick_target(game);
                [&b"#therecmdmenu\n"[..], &[direction, letter]].concat()
            }
        }
    }

    /// A command of wizard mode.
    fn use_wizardry(&mut self, game: &Game) -> Vec<u8> {
        const WISHES: [&str; 39] = [
            "blessed greased +3 gray dragon scale mail",
            "2 cursed scrolls of genocide",
            "3 scrolls of teleportation",
            "7 wands of wishing",
            "trapped chest",
            "wand of create monster",
            "Excalibur",
            "The Orb of Detection",
            "uncursed figurine of an Archon",
            "statue of Medusa",
            "paperback called sourcery",
            "novel named Thud",
            "saddle",
            "spellbook of finger of death",
            "magic lamp",
            "bear trap",
            "bear trap trap",
            "land mine object",
            "trapped land mine",
            "hole",
            "teleportation trap",
            "polymorph trap",
            "rolling boulder trap",
            "magic fountain",
            "looted throne",
            "sink",
            "pool",
            "moat",
            "wall of water",
            "lava",
            "melting ice",
            "chaotic altar",
            "altar",
            "disturbed grave",
            "tree",
            "bars",
            "cloud",
            "floor",
            "trapped locked door",
        ];
        const MONSTERS: [&str; 20] = [
            "*",
            "3 hostile soldier ants",
            "tame saddled pony",
            "peaceful dwarf lord",
            "sleeping invisible stalker",
            "hidden piercer",
            "D",
            "female gnome king",
            "male nurse",
            "chameleon",
            "shopkeeper",
            "Archon",
            "long worm",
            "~",
            "Medusa",
            "minotaur",
            "vampire leader",
            "watchman",
            "quantum mechanic",
            "nonsense",
        ];
        const FORMS: [&str; 10] = [
            "vampire",
            "*",
            "xorn",
            "gelatinous cube",
            "red dragon",
            "wererat",
            "nymph",
            "mind flayer",
            "gremlin",
            "human",
        ];
        const LEVELS: [&str; 16] = [
            "2",
            "5",
            "12",
            "20",
            "28",
            "35",
            "45",
            "-3",
            "oracle",
            "castle",
            "medusa",
            "valley",
            "The Quest",
            "?a",
            "?f",
            "?p",
        ];
        let pick = |player: &mut Self, from: &[&str]| {
            let choice = from[player.below(from.len())];
            choice.as_bytes().to_vec()
        };
        let command = |name: &str, keys: Vec<u8>| {
            let mut all = vec![b'#'];
            all.extend(name.bytes());
            all.push(b'\n');
            all.extend(keys);
            all
        };
        let line = |mut text: Vec<u8>| {
            text.push(b'\n');
            text
        };
        let nearest = |player: &mut Self| {
            let hero = game.hero.position;
            let monsters = game.monsters.monster_chain(game.level.monsters);
            let near = monsters
                .into_iter()
                .map(|m| game.monsters.get(m))
                .filter(|m| m.position.x != 0 && !m.is_dead())
                .min_by_key(|m| {
                    (m.position.x - hero.x)
                        .abs()
                        .max((m.position.y - hero.y).abs())
                });
            let mut keys = Vec::new();
            if let Some(m) = near
                && player.below(6) != 0
            {
                let (dx, dy) = (m.position.x - hero.x, m.position.y - hero.y);
                let mut step = |count: i16, less: u8, more: u8| {
                    let key = if count < 0 { less } else { more };
                    let far = usize::from(count.unsigned_abs());
                    keys.extend(std::iter::repeat_n(key.to_ascii_uppercase(), far / 8));
                    keys.extend(std::iter::repeat_n(key, far % 8));
                };
                step(dx, b'h', b'l');
                step(dy, b'k', b'j');
            }
            keys.push(b'.');
            keys
        };
        match self.below(34) {
            0..=5 => command("wizwish", line(pick(self, &WISHES))),
            6..=8 => command("wizgenesis", line(pick(self, &MONSTERS))),
            9 | 10 => command("wizmap", Vec::new()),
            11 => command("wizidentify", vec![0x1b]),
            12..=14 => {
                let letters = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
                let mut keys = vec![self.pick(letters), self.pick(letters)];
                keys.push(b'\n');
                command("wizintrinsic", keys)
            }
            15 => {
                let mut keys = nearest(self);
                keys.push(0x1b);
                let mut all = command("wizkill", keys);
                if self.below(3) == 0 {
                    all.insert(0, b'm');
                }
                all
            }
            16 => {
                let mut keys = nearest(self);
                keys.extend([self.pick(DIRECTIONS), 0x1b]);
                command("wiztelekinesis", keys)
            }
            17 => {
                let mut keys = nearest(self);
                keys.push(0x1b);
                command("wizsmell", keys)
            }
            18 | 19 => {
                let level = pick(self, &LEVELS);
                match level.strip_prefix(b"?") {
                    Some(letter) => command("wizlevelport", [b"?\n", letter, b"\n"].concat()),
                    None => command("wizlevelport", line(level)),
                }
            }
            20 => {
                let levels = ["1", "3", "8", "14", "30", "40", "-2", "x"];
                command("levelchange", line(pick(self, &levels)))
            }
            21 => command("wizfliplevel", vec![self.pick(b"0123")]),
            22 if self.below(3) == 0 => command("wizmakemap", Vec::new()),
            23 => command("polyself", line(pick(self, &FORMS))),
            24 => {
                let letter = self.pick(b"abcdefghijklmnopqrstuvwxyz");
                let mut keys = vec![letter, b'\n'];
                keys.push(self.pick_target(game));
                command("wizcast", keys)
            }
            25 => {
                let reports = [
                    "stats",
                    "vision",
                    "wizborn",
                    "wizcustom",
                    "wizdispmacros",
                    "wizmondiff",
                    "wizobjprobs",
                    "wizrumorcheck",
                    "wizseenv",
                    "wizwhere",
                    "wmode",
                    "migratemons",
                ];
                let name = reports[self.below(reports.len())];
                command(name, Vec::new())
            }
            // C prints addresses with these.
            26 if game.level_extras.timers.is_empty() => command("timeout", Vec::new()),
            26 if game.level_extras.lights.is_empty() => command("lightsources", Vec::new()),
            27 => command("wizbury", Vec::new()),
            28 => command("wizdetect", Vec::new()),
            29 => vec![0x14, b'.'],
            30 => vec![b'm', 0x14, self.pick(b"nstw"), b'\n', b'.'],
            31 => {
                let skills = b"abcdefgh";
                vec![meta(b'e'), b'y', self.pick(skills), b'\n', 0x1b]
            }
            32 => vec![0x0f, 0x1b],
            _ => vec![b'+', 0x1b],
        }
    }

    fn command(&mut self, game: &Game) -> Vec<u8> {
        let hero = game.hero.position;
        if game.options.wizard_mode && self.below(8) == 0 {
            return self.use_wizardry(game);
        }
        if self.uses_things
            && self.below(3) != 0
            && let Some(keys) = self.perform_ritual(game)
        {
            return keys;
        }
        if self.uses_things
            && self.below(6) == 0
            && let Some(keys) = self.mount(game)
        {
            return keys;
        }
        if self.uses_things && self.below(24) == 0 {
            return self.use_body();
        }
        if self.uses_things && self.below(16) == 0 {
            return self.look(game);
        }
        if self.uses_things && self.below(40) == 0 {
            return self.travel();
        }
        if self.uses_things && self.below(20) == 0 {
            return self.use_power(game);
        }
        if self.uses_things && self.below(40) == 0 {
            return match self.below(3) {
                0 => self.read_report(),
                _ => self.ask_for_help(game),
            };
        }
        if self.uses_things && self.below(16) == 0 {
            return self.disarm(game);
        }
        if self.uses_things && self.below(32) == 0 {
            return self.chat(game);
        }
        if self.uses_things && self.below(12) == 0 {
            return self.use_force(game);
        }
        if self.uses_things && is_furniture(game, hero) && self.below(2) == 0 {
            return self.use_furniture(game);
        }
        if self.uses_things && self.below(4) == 0 {
            return self.use_thing(game);
        }
        // Fight what is next to the hero.
        for (i, (dx, dy)) in STEPS.into_iter().enumerate() {
            let (x, y) = (hero.x + dx, hero.y + dy);
            let hostile = game
                .level
                .monster_at_position(x, y)
                .is_some_and(|m| !game.monsters.get(m).peaceful);
            if hostile
                && game.can_spot_monster(game.level.monster_at_position(x, y).expect("there"))
            {
                if self.below(12) != 0 {
                    return vec![b'F', DIRECTIONS[i]];
                }
                break;
            }
        }
        if game.hero.hunger_state as i32 >= 2 && self.below(3) == 0 {
            let food = game
                .objects
                .object_chain(game.hero_extras.inventory)
                .into_iter()
                .find(|&o| game.objects.get(o).class == FOOD_CLASS);
            if let Some(food) = food {
                return vec![b'e', game.objects.get(food).inventory_letter as u8];
            }
        }
        if self.below(14) == 0 {
            return self.whim(game);
        }
        self.walk(game)
    }

    /// Travels to a spot picked from the map or a menu.
    fn travel(&mut self) -> Vec<u8> {
        if self.below(3) == 0 {
            return b"m_".to_vec(); // answer() picks from the menu.
        }
        let mut keys = vec![b'_'];
        // Jumps to stairs, doors, things and so on.
        for _ in 0..1 + self.below(3) {
            keys.push(self.pick(b"<>_mMoOdDxXaAtTzZhjklHJKL@"));
        }
        keys.push(self.pick(b".,;:"));
        keys
    }

    /// The next step of the invocation ritual, if the hero is on the right
    /// level and has what it needs.
    fn perform_ritual(&mut self, game: &Game) -> Option<Vec<u8>> {
        let spot = game.level.invocation_position?;
        let find = |kind: ObjectTypeId| {
            game.objects
                .object_chain(game.hero_extras.inventory)
                .into_iter()
                .map(|o| game.objects.get(o))
                .find(|o| o.kind == kind)
        };
        let letter = |kind: ObjectTypeId| find(kind).map(|o| o.inventory_letter as u8);
        let candelabrum = find(CANDELABRUM_OF_INVOCATION)?;
        let (bell, book) = (find(BELL_OF_OPENING)?, letter(SPE_BOOK_OF_THE_DEAD)?);
        let hero = game.hero.position;
        if hero != spot {
            for ring in [RIN_TELEPORT_CONTROL, RIN_TELEPORTATION] {
                if let Some(ring) = find(ring).filter(|r| r.worn_mask.is_empty()) {
                    return Some(vec![b'P', ring.inventory_letter as u8, b'l']);
                }
            }
            let mut keys = vec![0x14];
            move_cursor(&mut keys, hero, spot);
            keys.push(b'.');
            return Some(keys);
        }
        Some(if candelabrum.special < 7 {
            vec![b'a', letter(WAX_CANDLE)?, b'y']
        } else if !candelabrum.lit {
            vec![b'a', candelabrum.inventory_letter as u8]
        } else if bell.age == 0 || game.clock.moves - bell.age >= 4 {
            vec![b'a', bell.inventory_letter as u8]
        } else {
            vec![b'r', book]
        })
    }

    /// Mounts a pet with a saddle next to the hero.
    fn mount(&mut self, game: &Game) -> Option<Vec<u8>> {
        if game.hero.steed.is_some() {
            return None;
        }
        let hero = game.hero.position;
        let direction = STEPS.iter().position(|&(dx, dy)| {
            game.level
                .monster_at_position(hero.x + dx, hero.y + dy)
                .is_some_and(|m| {
                    game.monsters.get(m).tameness != 0
                        && game
                            .monsters
                            .which_armor(&game.objects, m, W_SADDLE)
                            .is_some()
                })
        })?;
        Some(vec![meta(b'R'), DIRECTIONS[direction]])
    }

    /// Looks at something, up close or on the map, and perhaps looks it up.
    fn look(&mut self, game: &Game) -> Vec<u8> {
        let hero = game.hero.position;
        let shown: Vec<Coord> = (1..COLNO as i16)
            .flat_map(|x| (0..ROWNO as i16).map(move |y| Coord { x, y }))
            .filter(|&c| {
                game.level.monster_at_position(c.x, c.y).is_some()
                    || game.level.objects_at[index(c)].is_some()
                    || game.level.trap_at(c).is_some()
                    || is_furniture(game, c)
            })
            .collect();
        match self.below(12) {
            0 => vec![b'^', self.pick(DIRECTIONS)],
            1 => {
                let mut keys = vec![b'#'];
                keys.extend(b"terrain\n");
                keys.extend([self.pick(b"abc"), b'.']);
                keys
            }
            2 | 3 => vec![b'/', self.pick(b"mMoOtTeE")],
            4 => vec![b'/', b'i', self.pick_thing(game)],
            5 => {
                let names: [&[u8]; 6] = [
                    b"newt\n",
                    b"long sword\n",
                    b"elbereth\n",
                    b"^\n",
                    b"@\n",
                    b"a tame dog called Rex\n",
                ];
                let mut keys = vec![b'/', b'?'];
                keys.extend(names[self.below(names.len())]);
                keys
            }
            _ if shown.is_empty() => vec![b';', b'.'],
            choice => {
                let at = shown[self.below(shown.len())];
                let mut keys = if choice < 9 {
                    vec![b';']
                } else {
                    vec![b'/', b'/']
                };
                move_cursor(&mut keys, hero, at);
                keys.push(self.pick(b".,;:"));
                if choice >= 9 {
                    keys.extend(b"y\x1b\x1b");
                }
                keys
            }
        }
    }

    /// Something at random.
    fn whim(&mut self, game: &Game) -> Vec<u8> {
        let letters: Vec<u8> = game
            .objects
            .object_chain(game.hero_extras.inventory)
            .into_iter()
            .map(|o| game.objects.get(o).inventory_letter as u8)
            .filter(u8::is_ascii_alphabetic)
            .collect();
        let in_shop = game.hero.shops[0] != 0;
        match self.below(16) {
            0 => vec![b's'],
            1 => b"10s".to_vec(),
            2 => vec![b'i', 0x1b],
            3 => vec![b':'],
            4 | 5 if in_shop => vec![b'p'],
            6..=8 if !letters.is_empty() => vec![b'd', self.pick(&letters)],
            9 => vec![b'$'],
            10 | 11 => vec![b','],
            12 => vec![b'.'],
            _ => vec![self.pick(DIRECTIONS)],
        }
    }

    /// Whether the hero has been to `at` on this level for things.
    fn has_visited(&self, game: &Game, at: Coord) -> bool {
        let level = game.hero.level;
        self.visited.contains(&(level.dungeon, level.level, at))
    }

    /// A step towards the goal, or what is to be done there.
    fn walk(&mut self, game: &Game) -> Vec<u8> {
        let hero = game.hero.position;
        if self.patience == 0 {
            self.goal = None;
        }
        self.patience = self.patience.saturating_sub(1);
        let distances = distances(game);
        let reachable = |at: Coord| distances[index(at)] != u32::MAX;
        if self.goal.is_none_or(|(at, _)| !reachable(at)) {
            self.choose_goal(game, &distances);
        }
        let Some((goal, kind)) = self.goal else {
            return vec![self.pick(DIRECTIONS)];
        };
        if goal == hero {
            self.goal = None;
            let level = game.hero.level;
            return match kind {
                Goal::Stairs => vec![b'>'],
                Goal::Thing => {
                    self.visited.push((level.dungeon, level.level, goal));
                    vec![b',']
                }
                Goal::Furniture => self.use_furniture(game),
                Goal::Place => vec![b's'],
            };
        }
        // Back from the goal to the hero.
        let mut at = goal;
        loop {
            let step = STEPS.iter().position(|&(dx, dy)| {
                let from = Coord {
                    x: at.x - dx,
                    y: at.y - dy,
                };
                on_map(from)
                    && distances[index(from)] != u32::MAX
                    && distances[index(from)] + 1 == distances[index(at)]
                    && can_step(game, from, at)
            });
            let Some(step) = step else {
                self.goal = None;
                return vec![self.pick(DIRECTIONS)];
            };
            let (dx, dy) = STEPS[step];
            at = Coord {
                x: at.x - dx,
                y: at.y - dy,
            };
            if at == hero {
                return vec![DIRECTIONS[step]];
            }
        }
    }

    fn choose_goal(&mut self, game: &Game, distances: &[u32]) {
        let near = |cells: Vec<Coord>| {
            cells
                .into_iter()
                .filter(|&c| !matches!(distances[index(c)], 0 | u32::MAX))
                .min_by_key(|&c| distances[index(c)])
        };
        let all: Vec<Coord> = (1..COLNO as i16)
            .flat_map(|x| (0..ROWNO as i16).map(move |y| Coord { x, y }))
            .collect();
        let things = |shop: bool| -> Vec<Coord> {
            all.iter()
                .copied()
                .filter(|&c| !self.has_visited(game, c))
                .filter(|&c| {
                    let pile = game.level.objects_at[index(c)];
                    let in_shop = game.level.shop_room_at(c.x, c.y) != 0;
                    shop == in_shop
                        && pile.is_some_and(|o| {
                            shop || game.objects.get(o).class != COIN_CLASS || self.goal.is_none()
                        })
                })
                .collect()
        };
        let (wares, loot) = (near(things(true)), near(things(false)));
        let stairs: Vec<Coord> = game
            .level
            .stairs
            .iter()
            .filter(|s| !s.up)
            .map(|s| s.position)
            .collect();
        let here = stairs.contains(&game.hero.position);
        let furniture = near(
            all.iter()
                .copied()
                .filter(|&c| self.uses_things && is_furniture(game, c))
                .collect(),
        );
        let choice = self.below(10);
        self.goal = match choice {
            0..=4 if furniture.is_some() => furniture.map(|c| (c, Goal::Furniture)),
            0..=6 if wares.is_some() => wares.map(|c| (c, Goal::Thing)),
            0 | 1 if loot.is_some() => loot.map(|c| (c, Goal::Thing)),
            2..=6 if here => Some((game.hero.position, Goal::Stairs)),
            2..=6 if near(stairs.clone()).is_some() => near(stairs).map(|c| (c, Goal::Stairs)),
            _ => {
                let open: Vec<Coord> = all
                    .iter()
                    .copied()
                    .filter(|&c| !matches!(distances[index(c)], 0 | u32::MAX))
                    .collect();
                (!open.is_empty()).then(|| (open[self.below(open.len())], Goal::Place))
            }
        };
        self.patience = 80;
    }
}

/// `key` with the Meta key.
fn meta(key: u8) -> u8 {
    key | 0x80
}

/// Whether there is something at `at` to drink from, sit on or pray at.
fn is_furniture(game: &Game, at: Coord) -> bool {
    matches!(
        game.level.cell(at).map_or(Terrain::Stone, |c| c.terrain),
        Terrain::Fountain | Terrain::Sink | Terrain::Throne | Terrain::Altar | Terrain::Grave
    )
}

fn on_map(at: Coord) -> bool {
    (1..COLNO as i16).contains(&at.x) && (0..ROWNO as i16).contains(&at.y)
}

fn index(at: Coord) -> usize {
    at.x as usize * ROWNO + at.y as usize
}

/// Whether the hero can be expected to step from `from` to `to`, next to it.
fn can_step(game: &Game, from: Coord, to: Coord) -> bool {
    let terrain = |c: Coord| game.level.cell(c).map_or(Terrain::Stone, |c| c.terrain);
    let passable = |c: Coord| terrain(c) == Terrain::Door || game.level.accessible(c.x, c.y);
    let diagonal = from.x != to.x && from.y != to.y;
    let door = terrain(from) == Terrain::Door || terrain(to) == Terrain::Door;
    passable(to)
        && !(diagonal && door)
        && !game.is_pool(to.x, to.y)
        && !game.level.is_lava(to.x, to.y)
}

/// How many steps each place is from the hero.
fn distances(game: &Game) -> Vec<u32> {
    let mut distances = vec![u32::MAX; COLNO * ROWNO];
    let mut queue = VecDeque::from([game.hero.position]);
    distances[index(game.hero.position)] = 0;
    while let Some(from) = queue.pop_front() {
        for (dx, dy) in STEPS {
            let to = Coord {
                x: from.x + dx,
                y: from.y + dy,
            };
            if on_map(to) && distances[index(to)] == u32::MAX && can_step(game, from, to) {
                distances[index(to)] = distances[index(from)] + 1;
                queue.push_back(to);
            }
        }
    }
    distances
}
