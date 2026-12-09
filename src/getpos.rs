//! Picking a map position with the cursor (`getpos.c`). Only picking the
//! position the cursor starts on is ported: moving the cursor, which
//! describes each spot it passes (`autodescribe`), and the other getpos
//! keys come with the rest of farlook (Phase 9.4).

use crate::game::Game;
use crate::level::Coord;

/// C `enum getpos_retval`: how a position was picked.
pub const LOOK_TRADITIONAL: i32 = 0;
pub const LOOK_QUICK: i32 = 1;
pub const LOOK_ONCE: i32 = 2;
pub const LOOK_VERBOSE: i32 = 3;

/// C `TIP_GETPOS` (`hack.h`).
const TIP_GETPOS: u32 = 3;

/// The default keys for C's `NHKF_GETPOS_PICK`, `_PICK_Q`, `_PICK_O` and
/// `_PICK_V`, and what each returns; the key binding options are not
/// ported.
const PICK_CHARS: [(u8, i32); 4] = [
    (b'.', LOOK_TRADITIONAL),
    (b',', LOOK_QUICK),
    (b';', LOOK_ONCE),
    (b':', LOOK_VERBOSE),
];

impl Game {
    /// Shows tip `tip` the first time it applies, if tips are on.
    /// C: hack.c:handle_tip()
    pub fn handle_tip(&mut self, tip: u32) -> bool {
        const NUM_TIPS: u32 = 4;
        if !self.flags.tips {
            return false;
        }
        if tip < NUM_TIPS && self.context.tips & (1 << tip) == 0 {
            self.context.tips |= 1 << tip;
            match tip {
                TIP_GETPOS => {
                    self.l_nhcore_call(crate::lua::nhcore::NHCORE_GETPOS_TIP);
                }
                _ => panic!("tip {tip} is not ported yet"),
            }
            return true;
        }
        false
    }

    /// Lets the player move the cursor from `ccp` and pick a position,
    /// which goes back in `ccp`; `goal` says what to pick. Returns how it
    /// was picked (C `LOOK_*`), or -1 if the player escaped.
    /// C: getpos.c:getpos()
    // The loop keeps C's shape; it loops once the cursor keys are ported.
    #[allow(clippy::never_loop)]
    pub fn getpos(&mut self, ccp: &mut Coord, _force: bool, goal: Option<&str>) -> i32 {
        const ESC: u8 = 0x1b;
        // C first takes a direction from the command queue (Phase 7.1).
        let mut msg_given = true;
        // The tip overwrites the prompt in the message window.
        let show_goal_msg = self.handle_tip(TIP_GETPOS);
        let goal = goal.unwrap_or("desired location");
        assert!(
            !self.flags.verbose,
            "getpos()'s instructions are not ported yet"
        );
        let (mut cx, mut cy) = (ccp.x, ccp.y);
        // C: CLIPPING
        self.window.cliparound(cx, cy);
        let win_map = self.windows.map;
        self.window.curs(win_map, cx, cy);
        self.flush_screen(false);
        let result = loop {
            if show_goal_msg {
                self.pline(&format!("Move cursor to {goal}:"));
                self.window.curs(win_map, cx, cy);
                self.flush_screen(false);
            } else {
                assert!(
                    !(self.iflags.autodescribe && !msg_given),
                    "autodescribe is not ported yet"
                );
            }
            let c = self.readchar();
            if self.iflags.autodescribe {
                msg_given = false;
            }
            if c == ESC {
                cx = -10;
                cy = -10;
                msg_given = true;
                break -1;
            }
            if let Some(&(_, ret)) = PICK_CHARS.iter().find(|(k, _)| *k == c) {
                break ret;
            }
            // C clears show_goal_msg after showing it; every other key
            // would loop back here.
            panic!("moving the getpos cursor is not ported yet");
        };
        if msg_given {
            let win = self.windows.message;
            self.window.clear_window(win);
        }
        ccp.x = cx;
        ccp.y = cy;
        result
    }
}
