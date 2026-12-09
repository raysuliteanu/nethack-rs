//! The start of play (`allmain.c`): the end of a new game, the move loop's
//! preamble and the first pass of the move loop up to the hero's first
//! command. The display calls C makes along the way (`docrt()`,
//! `flush_screen()`, `bot()`) and its messages are Phase 5.5.4 to 5.5.6;
//! the rest of the move loop is Phase 7.1.

use std::path::Path;

use crate::calendar::{LocalTime, friday_13th, phase_of_the_moon};
use crate::game::{Game, NewGameError};
use crate::lua::nhcore::NHCORE_START_NEW_GAME;

/// C `FULL_MOON`, `NEW_MOON` (`hack.h`).
const NEW_MOON: i32 = 0;
const FULL_MOON: i32 = 4;

/// C `NORMAL_SPEED` (`permonst.h`): movement points per turn at speed 12.
pub const NORMAL_SPEED: i32 = 12;

impl Game {
    /// Creates the game's windows and shows the empty message and map
    /// windows. C first starts the sound library and maybe a splash
    /// screen, which the oracle has neither of.
    /// C: allmain.c:init_sound_disp_gamewindows()
    pub fn init_sound_disp_gamewindows(&mut self) {
        use crate::window::WindowKind;
        self.windows.message = self.window.create_window(WindowKind::Message);
        self.status_initialize(false);
        self.windows.map = self.window.create_window(WindowKind::Map);
        self.windows.inven = self.window.create_window(WindowKind::Menu);
        // C: windows.c:adjust_menu_promptstyle()
        self.window.ctrl_window(self.windows.inven);
        self.window.start_menu(self.windows.inven, 0);
        self.window.end_menu(self.windows.inven, None);
        self.window.display_window(self.windows.message, false);
        self.clear_glyph_buffer();
        self.window.display_window(self.windows.map, false);
    }

    /// The rest of C `newgame()` after the starting pet: the starting
    /// inventory, attributes, skills and discoveries, the legacy text,
    /// and `welcome()`.
    ///
    /// C redraws the screen and the status line after the inventory
    /// (`docrt()`, `flush_screen()`, `bot()`), shows the legacy text, and
    /// `welcome()` greets the hero; those come with Phase 5.5.4 to 5.5.6.
    /// C has no `reroll` or wizard-mode kit here unless the options ask.
    /// C: allmain.c:newgame()
    pub(crate) fn newgame_after_pet(&mut self, data_dir: &Path) -> Result<(), NewGameError> {
        self.u_init_inventory_attrs();
        self.docrt();
        self.flush_screen(true);
        self.bot();
        assert!(
            !self.hero.uroleplay.reroll,
            "reroll_menu() is not ported yet"
        );
        self.u_init_skills_discoveries();
        assert!(!self.wizard, "read_wizkit() is not ported yet");
        if self.flags.legacy {
            let msgid = if self.hero.uroleplay.pauper {
                "pauper_legacy"
            } else {
                "legacy"
            };
            self.com_pager(data_dir, msgid)?;
        }
        self.save_currentstate();
        self.program_state.something_worth_saving = true;
        self.welcome(true);
        Ok(())
    }

    /// The crash-recovery checkpoint (C's `INSURANCE`): C writes the level
    /// and the game state to the lock file. Writing them is Phase 10; what
    /// it asks of the window port on the way is here.
    /// C: do.c:save_currentstate()
    /// C: do.c:currentlevel_rewrite()
    /// C: save.c:savestateinlock()
    /// C: save.c:save_msghistory()
    fn save_currentstate(&mut self) {
        if self.flags.ins_chkpt {
            // C: currentlevel_rewrite() flushes output before writing.
            self.window.mark_synch();
        }
        if self.flags.ins_chkpt {
            // savegamestate()'s save_msghistory() asks for each saved
            // message.
            let mut init = true;
            while self.window.getmsghistory(init).is_some() {
                init = false;
            }
        }
    }

    /// Greets the hero, after the core Lua state's `start_new_game` hook.
    /// C: role.c:Hello()
    /// C: allmain.c:welcome()
    pub fn welcome(&mut self, new_game: bool) {
        assert!(new_game, "restoring a game is Phase 10");
        self.l_nhcore_call(NHCORE_START_NEW_GAME);
        if self.hallucination() {
            self.pline("NetHack is filmed in front of an undead studio audience.");
        }
        let female = self.flags.female;
        let mut buf = format!(" {}", crate::questpgr::align_str(self.hero.ualignbase[0]));
        const ROLE_MALE: i16 = 0x1000;
        const ROLE_FEMALE: i16 = 0x2000;
        if self.urole.name.female.is_none()
            && self.urole.allow & crate::role::ROLE_GENDMASK == (ROLE_MALE | ROLE_FEMALE)
        {
            let adj = crate::tables::GENDERS[usize::from(female)].adj;
            buf.push_str(&format!(" {}", adj.unwrap_or_default()));
        }
        let rolename = match (female, self.urole.name.female) {
            (true, Some(f)) => f,
            _ => self.urole.name.male.unwrap_or_default(),
        };
        buf.push_str(&format!(
            " {} {}",
            self.urace.adj.unwrap_or_default(),
            rolename
        ));
        let hello = match self.urole.mnum {
            crate::tables::ids::PM_KNIGHT => "Salutations",
            crate::tables::ids::PM_SAMURAI => "Konnichi wa",
            crate::tables::ids::PM_TOURIST => "Aloha",
            crate::tables::ids::PM_VALKYRIE => "Velkommen",
            _ => "Hello",
        };
        let msg = format!(
            "{hello} {}, welcome to NetHack!  You are a{buf}.",
            self.plname
        );
        self.pline(&msg);
        // C's livelog entry is not kept by the oracle build.
    }

    /// Starts the move loop for a new game: the moon and Friday the 13th,
    /// the game's random encoding, the starting gear's effects, autopickup
    /// where the hero stands, and the hero's first movement points.
    /// C: allmain.c:moveloop_preamble()
    pub fn moveloop_preamble(&mut self, resuming: bool) {
        assert!(!resuming, "restoring a game is Phase 10");
        let now = LocalTime::from_epoch(self.now);
        self.flags.moonphase = phase_of_the_moon(&now) as u32;
        assert!(
            self.flags.moonphase as i32 != FULL_MOON && self.flags.moonphase as i32 != NEW_MOON,
            "the moon's messages are not ported yet"
        );
        self.flags.friday13 = friday_13th(&now);
        assert!(
            !self.flags.friday13,
            "the Friday the 13th message is not ported yet"
        );

        self.program_state.beyond_savefile_load = true;
        self.context.rndencode = self.rng.rnd(9000);
        self.set_wear_all();
        // C: pickup.c:reset_justpicked() clears pickup_prev on the
        // inventory.
        let mut otmp = self.invent;
        while let Some(o) = otmp {
            self.objs.get_mut(o).pickup_prev = false;
            otmp = self.objs.get(o).nobj;
        }
        self.pickup(1);
        self.context.seer_turn = i64::from(self.rng.rnd(30));
        self.hero.umovement = NORMAL_SPEED as i16;
        self.initrack();
        self.disp.botlx = true;
        self.encumber_msg();
        assert!(!self.defer_see_monsters, "see_monsters() is not ported yet");
        self.hero.uz0.level = self.hero.level.level;
        self.context.move_ = false;
        self.program_state.in_moveloop = true;
    }

    /// One pass of the move loop: refreshes what the hero sees, then reads
    /// and runs a command. Only passes where no time passed are ported:
    /// the first, and those after a command that took no time. The turn
    /// itself (`context.move` set) is Phase 7.1.
    /// C: allmain.c:moveloop_core()
    pub fn moveloop_core(&mut self) {
        self.window.get_nh_event();
        assert!(
            !self.iflags.pending_customizations,
            "symbol customizations are not ported yet"
        );
        // C's dobjsfree() frees objects whose deletion was deferred, and
        // clear_bypasses() clears bypass bits; nothing sets either yet.
        assert!(!self.context.move_, "time passing is Phase 7.1");

        // C: clear_splitobjs()
        self.context.objsplit.parent_oid = 0;
        self.context.objsplit.child_oid = 0;
        assert!(
            !self.hero.uhave.amulet,
            "the Amulet's wish is not ported yet"
        );
        self.find_ac();
        // C also redraws monsters here for a hallucinating, telepathic or
        // warned hero (see_monsters()).
        if !self.context.mv || self.blind() {
            assert!(
                !self.hallucination(),
                "hallucination's redraw is not ported yet"
            );
            if self.vision.full_recalc {
                self.vision_recalc(0);
            }
        }
        if self.disp.botl || self.disp.botlx {
            self.bot();
            // C: curs_on_u()
            self.flush_screen(true);
        } else {
            assert!(!self.disp.time_botl, "timebot() is not ported yet");
        }
        // m_everyturn_effect() matters only for a hero who is a fog cloud.
        assert!(
            self.hero.umonnum != crate::tables::ids::PM_FOG_CLOUD,
            "a fog cloud's vapor is not ported yet"
        );
        self.context.move_ = true;
        assert!(self.multi <= 0, "repeated commands are Phase 7.1");
        self.hero.umoved = false;
        if self.multi == 0 {
            self.rhack(0);
        }
        // C then takes a pending level change (deferred_goto()), which
        // nothing ported schedules.
        if self.vision.full_recalc {
            self.vision_recalc(0);
        }
        // C: CLIPPING
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        self.window.cliparound(x, y);
        assert!(
            self.nhcb_counts[crate::lua::nhcore::NHCB_END_TURN] == 0,
            "the tutorial's end-of-turn callbacks are not ported yet"
        );
    }

    /// Forgets the hero's trail.
    /// C: track.c:initrack()
    pub fn initrack(&mut self) {
        self.utcnt = 0;
        self.utpnt = 0;
        self.utrack = [crate::level::Coord { x: 0, y: 0 }; UTSZ];
    }
}

/// C `UTSZ` (`track.c`): how many of the hero's past positions are kept.
pub const UTSZ: usize = 100;
