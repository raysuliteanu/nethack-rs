//! Searching (`detect.c`): the `s` command and automatic searching, which
//! find hidden doors, passages and traps next to the hero. The detection
//! spells and objects are Phase 9.4.

use crate::command::{ECMD_OK, ECMD_TIME};
use crate::game::Game;
use crate::level::{Coord, Terrain};
use crate::tables::DEFSYMS;
use crate::tables::ids::*;
use crate::teleport::is_on_map;

/// C `halu_trapnames[]`.
const HALU_TRAPNAMES: [&str; 62] = [
    "bottomless pit",
    "polymorphism trap",
    "devil teleporter",
    "falling boulder trap",
    "anti-anti-magic field",
    "weeping gas trap",
    "queasy board",
    "electrified web",
    "owlbear trap",
    "sand mine",
    "vacillating triangle",
    "death trap",
    "disintegration trap",
    "ice trap",
    "monochrome trap",
    "axeblade trap",
    "pool of boiling oil",
    "pool of quicksand",
    "field of caltrops",
    "buzzsaw trap",
    "spiked floor",
    "revolving wall",
    "uneven floor",
    "finger trap",
    "jack-in-a-box",
    "yellow snow",
    "booby trap",
    "rat trap",
    "poisoned nail",
    "snare",
    "whirlpool",
    "trip wire",
    "roach motel (tm)",
    "negative space",
    "tensor field",
    "singularity",
    "imperial fleet",
    "black hole",
    "thermal detonator",
    "event horizon",
    "entoptic phenomenon",
    "sweet-smelling gas vent",
    "phone booth",
    "exploding runes",
    "never-ending elevator",
    "slime pit",
    "warp zone",
    "illusory floor",
    "pile of poo",
    "honey trap",
    "tourist trap",
    "banana peel",
    "garden rake",
    "whoopie cushion",
    "box and stick trap",
    "fly trap",
    "legal trap",
    "pit of snakes",
    "pollywog trap",
    "slippery slope",
    "thirst trap",
    "suntrap",
];

impl Game {
    /// C `Luck`: luck with a luckstone's bonus.
    pub fn luck(&self) -> i32 {
        i32::from(self.hero.luck) + i32::from(self.hero.luck_bonus)
    }

    /// Searches the spots next to the hero; `aflag` is true for the
    /// automatic search of a hero with the searching intrinsic.
    /// C: detect.c:dosearch0()
    pub fn search(&mut self, aflag: bool) -> i32 {
        if self.hero.swallowed {
            if !aflag {
                self.message_no_repeat("What are you looking for?  The exit?");
            }
            return 1;
        }
        assert!(
            !self
                .worn
                .weapon
                .is_some_and(|w| self.objects.get(w).artifact != 0),
            "an artifact's search bonus (spec_ability()) is Phase 9.3"
        );
        let mut fund = 0;
        if self
            .worn
            .blindfold
            .is_some_and(|b| self.objects.get(b).kind == LENSES)
            && !self.blind()
        {
            // Lenses help searching.
            fund += 2;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        for x in hero_x - 1..hero_x + 2 {
            for y in hero_y - 1..hero_y + 2 {
                if !is_on_map(x, y) || self.hero_at(x, y) {
                    continue;
                }
                if !aflag && (self.blind() || self.visible_region_at(x, y).is_some()) {
                    self.feel_location(x, y);
                }
                let at = Coord { x, y };
                let terrain = self.level.cell(at).expect("on the map").terrain;
                if terrain == Terrain::SecretDoor {
                    let luck = self.luck();
                    if self.rng.luck_adjusted(7 - fund, luck) != 0 {
                        continue;
                    }
                    self.secret_door_to_door(at);
                    self.recalculate_block_point(x, y);
                    self.exercise(A_WIS, true);
                    self.set_multi_turn(0);
                    // Make sure it shows up.
                    self.feel_location(x, y);
                    self.set_message_location(x, y);
                    self.you("find a hidden door.");
                } else if terrain == Terrain::SecretCorridor {
                    let luck = self.luck();
                    if self.rng.luck_adjusted(7 - fund, luck) != 0 {
                        continue;
                    }
                    self.level.cell_mut(at).expect("on the map").terrain = Terrain::Corridor;
                    self.unblock_point(x, y);
                    self.exercise(A_WIS, true);
                    self.set_multi_turn(0);
                    self.feel_or_update_location(x, y);
                    self.set_message_location(x, y);
                    self.you("find a hidden passage.");
                } else {
                    // Be careful not to find anything in a secret door or
                    // corridor.
                    let monster = self.monster_at_position(x, y);
                    assert!(
                        monster.is_none() || aflag,
                        "finding a hidden monster (mfind0()) is Phase 8"
                    );
                    // Whether an invisible monster has moved; blind,
                    // feel_location() did it.
                    if !aflag && monster.is_none() && !self.blind() {
                        self.unmap_invisible(x, y);
                    }
                    if let Some(trap) = self.t_at(at)
                        && !self.level.traps[trap].seen
                    {
                        let luck = self.luck();
                        if self.rng.luck_adjusted(8, luck) == 0 {
                            self.set_multi_turn(0);
                            assert!(
                                i32::from(self.level.traps[trap].kind) != STATUE_TRAP,
                                "activate_statue_trap() is Phase 9.1"
                            );
                            self.find_trap(trap);
                        }
                    }
                }
            }
        }
        1
    }

    /// The `s` command.
    /// C: detect.c:dosearch()
    pub fn search_command(&mut self) -> i32 {
        let mut flag = self.loop_state.already_found_count;
        let prevented = self.command_safety_prevention(
            "Searching",
            "another search",
            "You already found a monster.",
            &mut flag,
        );
        self.loop_state.already_found_count = flag;
        if prevented {
            return ECMD_OK;
        }
        if self.search(false) != 0 {
            ECMD_TIME
        } else {
            ECMD_OK
        }
    }

    /// Reveals a hidden monster next to the hero that warning senses.
    /// C: detect.c:warnreveal()
    pub fn reveal_warned_monsters(&mut self) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        for x in hero_x - 1..=hero_x + 1 {
            for y in hero_y - 1..=hero_y + 1 {
                if !is_on_map(x, y) || self.hero_at(x, y) {
                    continue;
                }
                assert!(
                    self.monster_at_position(x, y).is_none(),
                    "revealing a warned-of monster (mfind0()) is Phase 8"
                );
            }
        }
    }

    /// The hero finds trap `trap`.
    /// C: detect.c:find_trap()
    pub fn find_trap(&mut self, trap: usize) {
        self.level.traps[trap].seen = true;
        self.exercise(A_WIS, true);
        let Coord { x, y } = self.level.traps[trap].position;
        self.feel_or_update_location(x, y);
        let ttyp = self.level.traps[trap].kind;
        let trap_glyph = self.map_symbol_glyph(S_arrow_trap + u32::from(ttyp) - 1);
        let mut cleared = false;
        if self.hallucination()
            || self.level.memory[crate::level::cell_index(x, y)].glyph != trap_glyph
        {
            // Too much clutter to see the find otherwise.
            self.clear_screen();
            self.map_trap(trap, true);
            self.display_self();
            cleared = true;
        }
        self.set_message_location(x, y);
        let name = self.trap_name(ttyp, false);
        self.you(&format!("find {}.", crate::object_names::an(&name)));
        if cleared {
            let map = self.windows.map;
            self.window.display_window(map, true);
            self.redraw_screen();
        }
    }

    /// The name of trap type `kind`; `override_` ignores hallucination.
    /// C: trap.c:trapname()
    pub fn trap_name(&mut self, ttyp: u8, override_: bool) -> String {
        let mut ttyp = ttyp;
        if self.hallucination() && !override_ {
            let real = TRAPNUM as usize;
            let total = real + HALU_TRAPNAMES.len();
            let i = self.rng.below_on_display_rng(total as i32 + 1) as usize;
            if i == total {
                // Like "tourist trap".
                let role = if self.rng.below(3) != 0 {
                    let name = &self.role.name;
                    name.female
                        .filter(|_| self.flags.female)
                        .or(name.male)
                        .expect("a role name")
                } else {
                    self.rank_of(self.hero.experience_level, self.flags.female)
                };
                return format!("{role} trap").to_lowercase();
            }
            if i >= real {
                return HALU_TRAPNAMES[i - real].to_owned();
            }
            if i != 0 {
                ttyp = i as u8;
            }
        }
        // C: trap_to_defsym()
        let symbol = S_arrow_trap + u32::from(ttyp) - 1;
        DEFSYMS[symbol as usize]
            .explanation
            .unwrap_or_default()
            .to_owned()
    }

    /// Whether to refuse a command that only passes time next to a
    /// monster or in danger, with the `safe_wait` option; `flagcounter`
    /// counts the refusals.
    /// C: do.c:cmd_safety_prevention()
    pub fn command_safety_prevention(
        &mut self,
        ucverb: &str,
        cmddesc: &str,
        act: &str,
        flagcounter: &mut i32,
    ) -> bool {
        if self.flags.safe_wait && !self.instance_flags.menu_requested && self.multi_turn == 0 {
            let mut buf = String::new();
            let first = *flagcounter == 0;
            *flagcounter += 1;
            if self.instance_flags.cmdassist || first {
                let key = self
                    .key_bindings
                    .command_by_function(crate::command::command_function("reqmenu"));
                buf = format!(
                    "  Use '{}' prefix to force {cmddesc}.",
                    crate::command::visible_control(key)
                );
            }
            if self.monster_nearby() {
                self.message_no_repeat(&format!("{act}{buf}"));
                return true;
            } else if self.dangerous_properties() {
                self.message_no_repeat(&format!(
                    "{ucverb} doesn't feel like a good idea right now."
                ));
                return true;
            }
        }
        *flagcounter = 0;
        false
    }

    /// C: do.c:danger_uprops()
    fn dangerous_properties(&self) -> bool {
        let p = &self.hero.properties;
        p[STONED].intrinsic != 0
            || p[SLIMED].intrinsic != 0
            || p[STRANGLED].intrinsic != 0
            || p[SICK].intrinsic != 0
    }

    /// The `.` command: rest a move.
    /// C: do.c:donull()
    pub fn wait_command(&mut self) -> i32 {
        let mut flag = self.loop_state.did_nothing_count;
        let prevented = self.command_safety_prevention(
            "Waiting",
            "a no-op (to rest)",
            "Are you waiting to get hit?",
            &mut flag,
        );
        self.loop_state.did_nothing_count = flag;
        if prevented {
            return ECMD_OK;
        }
        ECMD_TIME
    }
}
