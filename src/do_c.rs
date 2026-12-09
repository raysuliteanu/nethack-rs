//! `do.c`: going up and down stairs and changing level. The module is
//! named after the C file, whose name is a Rust keyword. Dropping
//! objects is Phase 7.3.

use crate::cmd::{ECMD_OK, ECMD_TIME};
use crate::dungeon::LevelAddress;
use crate::game::Game;
use crate::level::Terrain;

/// C `UTOTYPE_*` (`you.h`): how a scheduled level change arrives.
pub const UTOTYPE_NONE: i32 = 0x00;
pub const UTOTYPE_ATSTAIRS: i32 = 0x01;
pub const UTOTYPE_FALLING: i32 = 0x02;
pub const UTOTYPE_PORTAL: i32 = 0x04;
pub const UTOTYPE_RMPORTAL: i32 = 0x10;
pub const UTOTYPE_DEFERRED: i32 = 0x20;

/// C `ACH_MINE`, `ACH_SOKO`, `ACH_BGRM` (`you.h`).
const ACH_MINE: i8 = 15;
const ACH_SOKO: i8 = 21;
const ACH_BGRM: i8 = 22;

impl Game {
    /// The stairway at (`x`, `y`), by index in `level.stairs`.
    /// C: stairs.c:stairway_at()
    pub fn stairway_at(&self, x: i16, y: i16) -> Option<usize> {
        self.level
            .stairs
            .iter()
            .position(|s| s.position == crate::level::Coord { x, y })
    }

    /// The stairway (or ladder, with `isladder`) leading to `fromdlev`.
    /// C: stairs.c:stairway_find_from()
    fn stairway_find_from(&self, fromdlev: LevelAddress, isladder: bool) -> Option<usize> {
        self.level
            .stairs
            .iter()
            .position(|s| s.destination == fromdlev && s.is_ladder == isladder)
    }

    /// Puts the hero on the down stairs, or the special equivalent.
    /// C: stairs.c:u_on_dnstairs()
    fn u_on_dnstairs(&mut self) {
        let stairs = self
            .level
            .stairs
            .iter()
            .find(|s| !s.up)
            .expect("u_on_sstairs() is not ported yet")
            .position;
        self.u_on_newpos(stairs.x, stairs.y);
    }

    /// Whether the hero is held or engulfed and so can't take the stairs.
    /// C: do.c:u_stuck_cannot_go()
    fn u_stuck_cannot_go(&mut self, _updn: &str) -> bool {
        assert!(self.hero.ustuck.is_none(), "being held is Phase 8.3");
        false
    }

    /// The `>` command.
    /// C: do.c:dodown()
    pub fn dodown(&mut self) -> i32 {
        self.set_move_cmd(crate::cmd::DIR_DOWN, 0);
        // C: u_rooted()
        assert!(
            self.monsters[self.hero.umonnum as usize].speed != 0,
            "a rooted hero is Phase 9.3"
        );
        assert!(self.hero.usteed.is_none(), "stucksteed() is Phase 9.2");
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        let (mut stairs_down, mut ladder_down) = (false, false);
        if let Some(s) = self.stairway_at(ux, uy)
            && !self.level.stairs[s].up
        {
            stairs_down = !self.level.stairs[s].is_ladder;
            ladder_down = !stairs_down;
        }
        let lev = self.hero.uprops[crate::tables::ids::LEVITATION];
        assert!(
            lev.intrinsic == 0 && lev.extrinsic == 0,
            "levitating over the stairs is Phase 7.4"
        );
        assert!(
            !(self.upolyd() && self.hero.uundetected),
            "a hiding hero is Phase 9.3"
        );
        if self.u_stuck_cannot_go("down") {
            return ECMD_TIME;
        }
        if !stairs_down && !ladder_down {
            let trap = self.t_at(crate::level::Coord { x: ux, y: uy });
            assert!(trap.is_none(), "going down a hole or pit is Phase 9.1");
            assert!(
                !(self.flags.autodig
                    && !self.context.nopick
                    && self.uworn.uwep.is_some_and(|w| {
                        let o = self.objs.get(w).otyp;
                        o == crate::tables::ids::PICK_AXE
                            || o == crate::tables::ids::DWARVISH_MATTOCK
                    })),
                "digging down (use_pick_axe2()) is Phase 9.1"
            );
            self.you_cant("go down here.");
            return ECMD_OK;
        }
        assert!(
            !(self.topology.is_named(self.hero.level, "valley")
                && !self.hero.uevent.gehennom_entered),
            "the gate to Gehennom is Phase 9"
        );
        // C: next_to_u() checks leashed pets; none are ported.
        self.ml.at_ladder = self.terrain_at(ux, uy) == Terrain::Ladder;
        self.next_level(true);
        self.ml.at_ladder = false;
        ECMD_TIME
    }

    /// The `<` command.
    /// C: do.c:doup()
    pub fn doup(&mut self) -> i32 {
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        let stway = self.stairway_at(ux, uy);
        self.set_move_cmd(crate::cmd::DIR_UP, 0);
        assert!(
            self.monsters[self.hero.umonnum as usize].speed != 0,
            "a rooted hero is Phase 9.3"
        );
        assert!(
            !(self.hero.utrap != 0 && self.hero.utraptype == crate::trap::TT_PIT),
            "climb_pit() is Phase 9.1"
        );
        if stway.is_none_or(|s| !self.level.stairs[s].up) {
            self.you_cant("go up here.");
            return ECMD_OK;
        }
        assert!(self.hero.usteed.is_none(), "stucksteed() is Phase 9.2");
        if self.u_stuck_cannot_go("up") {
            return ECMD_TIME;
        }
        if self.near_capacity() > crate::hack::SLT_ENCUMBER {
            let what = if self.terrain_at(ux, uy) == Terrain::Stairs {
                "stairs"
            } else {
                "ladder"
            };
            self.your(&format!("load is too heavy to climb the {what}."));
            return ECMD_TIME;
        }
        if self.topology.ledger_no(self.hero.level) == 1 {
            assert!(self.iflags.debug_fuzzer == 0, "the fuzzer is not ported");
            // C: y_n()
            if self.yn_function(
                "Beware, there will be no return!  Still climb?",
                "yn",
                b'n',
                true,
            ) != b'y'
            {
                return ECMD_OK;
            }
            panic!("leaving the dungeon is Phase 10.6");
        }
        self.ml.at_ladder = self.terrain_at(ux, uy) == Terrain::Ladder;
        self.prev_level(true);
        self.ml.at_ladder = false;
        ECMD_TIME
    }

    /// Goes to the next level down, or where the stairs lead.
    /// C: dungeon.c:next_level()
    fn next_level(&mut self, at_stairs: bool) {
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        let stway = self.stairway_at(ux, uy);
        if at_stairs && let Some(s) = stway {
            self.level.stairs[s].traversed = true;
            let newlevel = self.level.stairs[s].destination;
            self.goto_level(newlevel, at_stairs, false, false);
        } else {
            let uz = self.hero.level;
            let newlevel = LevelAddress {
                dungeon: uz.dungeon,
                level: uz.level + 1,
            };
            self.goto_level(newlevel, at_stairs, !at_stairs, false);
        }
    }

    /// Goes to the previous level up, or where the stairs lead.
    /// C: dungeon.c:prev_level()
    fn prev_level(&mut self, at_stairs: bool) {
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        let stway = self.stairway_at(ux, uy);
        if at_stairs && let Some(s) = stway {
            self.level.stairs[s].traversed = true;
        }
        let uz = self.hero.level;
        if at_stairs
            && let Some(s) = stway
            && self.level.stairs[s].destination.dungeon != uz.dungeon
        {
            // An up dungeon branch.
            assert!(
                !(uz.dungeon == 0 && uz.level == 1 && !self.hero.uhave.amulet),
                "escaping the dungeon is Phase 10.6"
            );
            let newlevel = self.level.stairs[s].destination;
            self.goto_level(newlevel, at_stairs, false, false);
        } else {
            let newlevel = LevelAddress {
                dungeon: uz.dungeon,
                level: uz.level - 1,
            };
            self.goto_level(newlevel, at_stairs, false, false);
        }
    }

    /// Schedules a level change for the end of this turn.
    /// C: do.c:schedule_goto()
    pub fn schedule_goto(
        &mut self,
        tolev: LevelAddress,
        utotype_flags: i32,
        pre_msg: Option<&str>,
        post_msg: Option<&str>,
    ) {
        self.hero.utotype = utotype_flags | UTOTYPE_DEFERRED;
        self.hero.utolev = tolev;
        if let Some(m) = pre_msg {
            self.ml.dfr_pre_msg = Some(m.to_owned());
        }
        if let Some(m) = post_msg {
            self.ml.dfr_post_msg = Some(m.to_owned());
        }
    }

    /// Takes a level change that was scheduled for the end of the move.
    /// C: do.c:deferred_goto()
    pub fn deferred_goto(&mut self) {
        if self.hero.level != self.hero.utolev {
            let dest = self.hero.utolev;
            let oldlev = self.hero.level;
            // goto_level() zeroes u.utotype.
            let typmask = self.hero.utotype;
            if let Some(m) = self.ml.dfr_pre_msg.clone() {
                self.pline(&m);
            }
            self.goto_level(
                dest,
                typmask & UTOTYPE_ATSTAIRS != 0,
                typmask & UTOTYPE_FALLING != 0,
                typmask & UTOTYPE_PORTAL != 0,
            );
            assert!(
                typmask & UTOTYPE_RMPORTAL == 0,
                "removing a portal is Phase 9.2"
            );
            if let Some(m) = self.ml.dfr_post_msg.clone()
                && self.hero.level != oldlev
            {
                self.pline(&m);
            }
        }
        self.hero.utotype = UTOTYPE_NONE;
        self.ml.dfr_pre_msg = None;
        self.ml.dfr_post_msg = None;
    }

    /// Records achievement `achidx` (C `ACH_*`), once.
    /// C: insight.c:record_achievement()
    pub fn record_achievement(&mut self, achidx: i8) {
        let mut i = 0;
        while self.hero.uachieved[i] != 0 {
            if self.hero.uachieved[i].abs() == achidx.abs() {
                // Already recorded.
                return;
            }
            i += 1;
        }
        self.hero.uachieved[i] = achidx;
        // C's livelog entry is not kept by the oracle build.
    }

    /// Takes the hero to level `newlevel`: leaves and keeps the current
    /// level, makes or reloads the new one, and places the hero there, by
    /// the stairs (`at_stairs`), falling, or through a portal.
    /// C: do.c:goto_level()
    pub fn goto_level(
        &mut self,
        newlevel: LevelAddress,
        at_stairs: bool,
        falling: bool,
        portal: bool,
    ) {
        let mut newlevel = newlevel;
        let uz = self.hero.level;
        let up = self.topology.depth(newlevel) < self.topology.depth(uz);
        let newdungeon = uz.dungeon != newlevel.dungeon;
        let prev_temperature = self.level.temperature;
        let nlevels = self.topology.dungeons[newlevel.dungeon as usize].num_levels;
        if newlevel.level > nlevels {
            newlevel.level = nlevels;
        }
        assert!(
            !(newdungeon
                && (self.topology.in_endgame(newlevel)
                    || newlevel.dungeon == self.topology.special_dungeons.tutorial
                    || uz.dungeon == self.topology.special_dungeons.tutorial)),
            "the endgame and the tutorial are Phase 9"
        );
        let new_ledger = self.topology.ledger_no(newlevel);
        assert!(new_ledger > 0, "escaping is Phase 10.6");
        // C: the mysterious force, for a hero with the Amulet.
        assert!(!self.hero.uhave.amulet, "the mysterious force is Phase 9");
        assert!(
            !self.topology.is_named(uz, "x-strt") || newdungeon,
            "ok_to_quest() is Phase 9.4"
        );
        if newlevel == uz {
            return;
        }
        assert!(
            self.nhcb_counts[crate::lua::nhcore::NHCB_LVL_LEAVE] == 0,
            "the tutorial's level callbacks are not ported yet"
        );
        // C: currentlevel_rewrite() flushes output before writing.
        self.window.mark_synch();
        // Context that applies to the level being left.
        self.iflags.travelcc = crate::level::Coord { x: 0, y: 0 };
        self.context.polearm.hitmon = None;
        assert!(!falling, "impact_drop() is Phase 9.1");
        self.check_special_room(true);
        assert!(
            self.uworn.uball.is_none(),
            "the ball and chain are Phase 9.2"
        );
        // C: reset_utrap(FALSE), fill_pit(), set_ustuck(NULL),
        // set_uinwater(0)
        self.hero.utrap = 0;
        self.hero.utraptype = 0;
        assert!(
            self.t_at(self.hero.position).is_none(),
            "fill_pit() is Phase 9.1"
        );
        self.hero.ustuck = None;
        self.hero.uswallow = false;
        self.hero.uinwater = false;
        self.hero.uundetected = false;
        // C: keepdogs(FALSE); no monster can follow yet.
        assert!(self.level.monlist.is_none(), "keepdogs() is Phase 8.5");
        // C: recalc_mapseen(), whose overview the port does not keep,
        // updates the hero's spot.
        if !self.levitation() {
            let (ux, uy) = (self.hero.position.x, self.hero.position.y);
            self.update_lastseentyp(ux, uy);
        }
        // The hero sees nothing on the level any more.
        self.vision_recalc(2);
        // Keep the level being left.
        self.savelev_keep();
        assert!(
            !(self.topology.is_named(newlevel, "rogue") || self.topology.is_named(uz, "rogue")),
            "the Rogue level's symbols are not ported yet"
        );
        // C: check_gold_symbol() and recbranch_mapseen() for the overview.
        self.hero.uz0 = uz;
        self.hero.level = newlevel;
        self.hero.utolev = newlevel;
        self.hero.utotype = UTOTYPE_NONE;
        let builds_up = self.topology.builds_up(newlevel);
        let reached = &mut self.topology.dungeons[newlevel.dungeon as usize].deepest_reached;
        if !builds_up {
            if newlevel.level > *reached {
                *reached = newlevel.level;
            }
        } else if *reached == 0 || newlevel.level < *reached {
            *reached = newlevel.level;
        }
        // The special level code may override these.
        self.updest = Default::default();
        self.dndest = Default::default();

        let new = !self.saved_levels.contains_key(&new_ledger);
        if new {
            let data_dir = self.data_dir.clone();
            let strong_seed = self.strong_seed;
            self.mklev(&data_dir, strong_seed)
                .unwrap_or_else(|e| panic!("mklev: {e:?}"));
        } else {
            // Returning to a level: C reseeds from a strong seed, then
            // reloads it.
            if let Some(seed) = self.strong_seed {
                self.rng
                    .reseed_random(crate::rng::RngStream::Core, true, || seed);
                self.rng
                    .reseed_random(crate::rng::RngStream::Display, true, || seed);
            }
            self.getlev(new_ledger);
            self.oinit();
        }
        self.reglyph_darkroom();
        self.hero.uinwater = false;
        // Before the level change messages.
        self.vision_reset();
        self.vision.full_recalc = false;
        self.flush_screen_postpone();

        let at_ladder = self.ml.at_ladder;
        if portal {
            panic!("arriving through a portal is Phase 9.2");
        } else if at_stairs && !self.topology.in_endgame(self.hero.level) {
            let uz0 = self.hero.uz0;
            if let Some(s) = self.stairway_find_from(uz0, at_ladder) {
                let p = self.level.stairs[s].position;
                self.u_on_newpos(p.x, p.y);
                self.level.stairs[s].traversed = true;
            } else if newdungeon {
                panic!("u_on_sstairs() is not ported yet");
            } else if up {
                self.u_on_dnstairs();
            } else {
                self.u_on_upstairs();
            }
            if up {
                let great_effort = false;
                if self.flags.verbose || great_effort {
                    let climb = self.u_locomotion("climb");
                    self.pline(&format!(
                        "You {climb} up{} the {}.",
                        if self.flying() && at_ladder {
                            " along"
                        } else {
                            ""
                        },
                        if at_ladder { "ladder" } else { "stairs" }
                    ));
                }
            } else if self.hero.dz == 0 {
                // Stayed on the same level?
            } else if self.flying() {
                if self.flags.verbose {
                    self.you(&format!(
                        "fly down {}.",
                        if at_ladder {
                            "along the ladder"
                        } else {
                            "the stairs"
                        }
                    ));
                }
            } else if self.near_capacity() > crate::hack::UNENCUMBERED || self.fumbling() {
                panic!("falling down the stairs is Phase 7.5");
            } else if self.flags.verbose {
                self.you(if at_ladder {
                    "climb down the ladder."
                } else {
                    "descend the stairs."
                });
            }
        } else {
            panic!("u_on_rndspot() is Phase 9.2");
        }

        self.obj_delivery(false);
        self.losedogs();
        // C: kill_genocided_monsters(); no monsters yet.
        // Timers that went off while the hero was away.
        self.run_timers();
        assert!(
            self.m_at(self.hero.position.x, self.hero.position.y)
                .is_none(),
            "u_collide_m() is Phase 8"
        );
        let uz = self.hero.level;
        assert!(
            !(self.topology.is_named(uz, "water") || self.topology.is_named(uz, "air")),
            "movebubbles() is Phase 9"
        );
        assert!(!self.level.fumaroles, "fumaroles() is Phase 9");

        // Reset the screen.
        self.vision_reset();
        self.reset_glyphmap(crate::display::GlyphmapTrigger::LevelChange);
        // C: notice_mon_off()
        self.docrt();
        self.flush_screen_postpone();

        // Messages after the screen reset.
        assert!(
            self.ml.dfr_post_msg.is_none(),
            "maybe_lvltport_feedback() is Phase 9.2"
        );
        // C: questpgr.c:deliver_splev_message()
        if let Some(msg) = self.lev_message.take() {
            self.deliver_by_pline(&msg);
        }
        assert!(
            self.topology.in_hell(self.hero.uz0) || !self.topology.in_hell(uz),
            "entering Gehennom is Phase 9"
        );
        if self.topology.in_endgame(uz) || self.topology.in_quest(uz) {
            panic!("arriving in the endgame or the quest is Phase 9");
        } else if self.topology.is_named(uz, "knox") {
            panic!("Fort Ludios is Phase 9");
        } else if self.topology.in_mines(uz) {
            if newdungeon {
                self.record_achievement(ACH_MINE);
            }
        } else if self.topology.in_sokoban(uz) {
            if newdungeon {
                self.record_achievement(ACH_SOKO);
            }
        } else {
            if new && self.topology.is_named(uz, "rogue") {
                self.you("enter what seems to be an older, more primitive world.");
            } else if new && self.topology.is_named(uz, "bigrm") {
                self.record_achievement(ACH_BGRM);
            }
            // The quest leader's call from the quest's entrance level.
            assert!(
                self.topology.in_quest(self.hero.uz0) || !self.at_quest_entrance(),
                "the quest leader's call is Phase 9.4"
            );
        }
        self.temperature_change_msg(prev_temperature);
        if new {
            // C: livelog "entered ..." is not kept by the oracle build.
            if self.urole.mnum == crate::tables::ids::PM_TOURIST {
                let diff = self.level_difficulty();
                self.more_experienced(diff, 0);
                self.newexplevel();
            }
        }
        self.hero.uz0 = self.hero.level;
        self.save_currentstate();
        // C: notice_mon_on() and notice_all_mons(TRUE); no monsters yet.
        // C: print_level_annotation(); no level can be annotated yet.
        self.check_special_room(false);
        self.obj_delivery(true);
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        self.in_out_region(ux, uy);
        if !new {
            // C: shk.c:fix_shop_damage(); repairs need a shopkeeper.
            assert!(
                self.level.damagelist.is_empty(),
                "shop repairs are Phase 8.6"
            );
        }
        self.pickup(1);
    }

    /// Whether this level has the quest's entrance.
    /// C: dungeon.c:at_dgn_entrance("The Quest")
    fn at_quest_entrance(&self) -> bool {
        let quest = self.topology.special_dungeons.quest;
        self.topology
            .connections
            .iter()
            .any(|b| b.end1 == self.hero.level && b.end2.dungeon == quest)
    }

    /// Messages for a change in the level's temperature.
    /// C: do.c:temperature_change_msg()
    fn temperature_change_msg(&mut self, prev_temperature: i8) {
        if prev_temperature != self.level.temperature {
            if self.level.temperature != 0 {
                panic!("hellish_smoke_mesg() is Phase 9");
            } else if prev_temperature > 0 {
                let what = if self.topology.in_hell(self.hero.uz0) {
                    "and smoke are"
                } else {
                    "is"
                };
                self.pline_the(&format!("heat {what} gone."));
            } else if prev_temperature < 0 {
                self.you("are out of the cold.");
            }
        }
    }

    /// Delivers the objects migrating to this level, or with `near` those
    /// that fell with the hero.
    /// C: dokick.c:obj_delivery()
    fn obj_delivery(&mut self, _near: bool) {
        let uz = self.hero.level;
        for o in self.objs.nobj_chain(self.migrating_objs) {
            let obj = self.objs.get(o);
            assert!(
                !(obj.ox == uz.dungeon && obj.oy == uz.level),
                "delivering migrating objects is Phase 9.2"
            );
        }
    }

    /// Places the monsters arriving with the hero or migrating here.
    /// C: dog.c:losedogs()
    fn losedogs(&mut self) {
        assert!(self.mydogs.is_none(), "arriving pets are Phase 8.5");
        let uz = self.hero.level;
        for m in self.monsts.nmon_chain(self.migrating_mons) {
            let mon = self.monsts.get(m);
            assert!(
                !(mon.mux == uz.dungeon && mon.muy == uz.level),
                "arriving migrating monsters are Phase 8"
            );
        }
    }

    /// How the hero moves: "climb" and the like, or flying or a form's
    /// own locomotion.
    /// C: hack.c:u_locomotion()
    pub fn u_locomotion(&self, def: &'static str) -> String {
        if self.levitation() {
            "float".to_owned()
        } else if self.flying() {
            "fly".to_owned()
        } else {
            self.monsters[self.hero.umonnum as usize]
                .locomotion(def)
                .to_owned()
        }
    }
}
