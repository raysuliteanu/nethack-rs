//! Looking at things on the map (`pager.c`): the `;` command, picking a
//! spot and describing what is shown there. The descriptions of map
//! symbols, objects and other monsters, and the `/` command's menu and
//! data file lookup, are the rest of farlook (Phase 9.4).

use crate::cmd::ECMD_OK;
use crate::display::NO_GLYPH;
use crate::game::Game;
use crate::getpos::{LOOK_ONCE, LOOK_QUICK, LOOK_VERBOSE};
use crate::hacklib::strstri;
use crate::level::Coord;
use crate::mondata::{FEMALE, NEUTRAL};
use crate::objnam::an;
use crate::tables::ids::*;
use crate::tables::{DEF_MONSYMS, DEF_OC_SYMS, DEF_WARNSYMS, DEFSYMS};
use crate::window::TextAttribute;

/// C `what_is_a_location[]`.
const WHAT_IS_A_LOCATION: &str = "a monster, object or location";

/// Adds " or " and `new_str` to `buf` unless `buf` has it already;
/// whether it added anything.
/// C: pager.c:append_str()
fn append_str(buf: &mut String, new_str: &str) -> bool {
    const SEP: &str = " or ";
    if strstri(buf.as_bytes(), new_str.as_bytes()).is_some() {
        return false;
    }
    let oldlen = buf.len();
    let bufsz = crate::pline::BUFSZ;
    if oldlen >= bufsz - 1 {
        return false;
    }
    let space_left = bufsz - 1 - oldlen;
    buf.push_str(&SEP[..SEP.len().min(space_left)]);
    if space_left > SEP.len() {
        let n = new_str.len().min(space_left - SEP.len());
        buf.push_str(&new_str[..n]);
    }
    true
}

/// C `glyph_is_statue()`: a statue glyph, of either gender, on a pile
/// or not.
fn glyph_is_statue(glyph: i32) -> bool {
    let n = i32::from(NUMMONS);
    [
        GLYPH_STATUE_MALE_OFF,
        GLYPH_STATUE_FEM_OFF,
        GLYPH_STATUE_MALE_PILETOP_OFF,
        GLYPH_STATUE_FEM_PILETOP_OFF,
    ]
    .iter()
    .any(|&off| (off..off + n).contains(&glyph))
}

impl Game {
    /// What the hero looks like to themself.
    /// C: pager.c:self_lookat()
    fn self_lookat(&self) -> String {
        assert!(!self.upolyd(), "looking at a polymorphed self is Phase 9.3");
        let race = format!("{} ", self.urace.adj.expect("a race adjective"));
        let p = self.hero.uprops[INVIS];
        let invis = (p.intrinsic != 0 || p.extrinsic != 0) && p.blocked == 0;
        assert!(!invis, "looking at an invisible self is not ported yet");
        let ugender = if self.flags.female { FEMALE } else { 0 };
        let ptr = &self.monsters[self.hero.umonnum as usize];
        let name = ptr.names[ugender as usize]
            .or(ptr.names[NEUTRAL as usize])
            .expect("a monster name");
        // C then adds the steed, hiding, a gas cloud, the ball and chain
        // and a trap the hero is in; a new hero has none of them.
        assert!(
            self.visible_region_at(self.hero.position.x, self.hero.position.y)
                .is_none()
                && self.hero.utrap == 0,
            "a hero in a cloud or a trap is not ported yet"
        );
        format!("{race}{name} called {}", self.plname)
    }

    /// Describes the glyph at (`x`, `y`) into a name, and a note on how a
    /// monster is seen (`monbuf`, not filled yet); returns the monster type
    /// for the data file. Only the hero's own spot is ported.
    /// C: pager.c:lookat()
    fn lookat(&self, x: i16, y: i16) -> (String, String, Option<i16>) {
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        assert!(
            x == ux && y == uy && self.canspotself(),
            "farlook away from the hero is Phase 9.4"
        );
        assert!(
            self.iflags.terrainmode == 0,
            "the #terrain command is not ported yet"
        );
        let buf = self.self_lookat();
        let mut pm = None;
        if self.urole.mnum == PM_WIZARD && self.urace.mnum == PM_GNOME {
            pm = Some(PM_WIZARD);
        }
        // C then notes how an invisible or hidden hero sees themself.
        (
            buf,
            String::new(),
            if self.hallucination() { None } else { pm },
        )
    }

    /// Describes the symbol at `cc` (with `looked`) or symbol `sym`.
    /// Returns how many things it could be and the description, which
    /// starts with the symbol; `firstmatch` is the first thing it could
    /// be, to look up in the data file.
    /// C: pager.c:do_screen_description()
    fn do_screen_description(&mut self, cc: Coord, looked: bool, sym: u8) -> (i32, String, String) {
        assert!(looked, "looking up a typed symbol is Phase 9.4");
        let glyph = self.gbuf.rows[cc.y as usize][cc.x as usize].glyph;
        let sym = if looked {
            self.map_glyphinfo(cc.x, cc.y, glyph, 0).ttychar
        } else {
            sym
        };
        let prefix = format!("{}        ", self.encglyph(glyph));
        let mut out_str = String::new();
        let mut firstmatch = String::new();
        let mut found = 0;
        let mut need_to_look = false;
        assert!(
            !self.underwater() && self.iflags.terrainmode == 0,
            "farlook underwater or in #terrain is not ported yet"
        );
        // C handles an engulfed hero here (Phase 8).

        // Monsters. With the default symbols, the symbols shown are the
        // default ones.
        for (i, m) in DEF_MONSYMS
            .iter()
            .enumerate()
            .take(MAXMCLASSES as usize)
            .skip(1)
        {
            if i == S_invisible as usize {
                continue;
            }
            if sym == m.sym as u8
                && let Some(explain) = m.explain.filter(|e| !e.is_empty())
            {
                need_to_look = true;
                if found == 0 {
                    out_str = format!("{prefix}{}", an(explain));
                    firstmatch = explain.to_owned();
                    found += 1;
                } else {
                    found += i32::from(append_str(&mut out_str, &an(explain)));
                }
            }
        }
        // '@' for a hero who is not normally shown as one.
        if sym == DEF_MONSYMS[S_HUMAN as usize].sym as u8
            && cc == self.hero.position
            && !(self.urace.mnum == PM_HUMAN || self.urace.mnum == PM_ELF)
            && !self.upolyd()
        {
            found += i32::from(append_str(&mut out_str, "you"));
        }

        // Objects, map symbols and warnings.
        let object_match = (1..MAXOCLASSES as usize).any(|i| {
            if i == ROCK_CLASS as usize {
                sym == DEF_OC_SYMS[i].sym as u8 || glyph_is_statue(glyph)
            } else {
                sym == DEF_OC_SYMS[i].sym as u8
            }
        });
        let cmap_match = DEFSYMS
            .iter()
            .any(|d| d.explanation.is_some_and(|e| !e.is_empty()) && d.sym == sym);
        let warn_match = DEF_WARNSYMS.iter().skip(1).any(|w| w.sym == sym);
        assert!(
            !object_match && !cmap_match && !warn_match && sym != b' ',
            "describing objects and map symbols is Phase 9.4"
        );
        assert!(glyph != NO_GLYPH, "describing nothing is Phase 9.4");

        if found > 4 {
            out_str = format!("{prefix}can be many things");
        }
        if looked && (found > 1 || need_to_look) {
            let (look_buf, monbuf, _pm) = self.lookat(cc.x, cc.y);
            if !look_buf.is_empty() {
                firstmatch = look_buf;
            }
            if !firstmatch.is_empty() {
                // C: add_quoted_engraving() adds nothing for a monster.
                let temp_buf = format!(" ({firstmatch})");
                let room = crate::pline::BUFSZ - 1 - out_str.len().min(crate::pline::BUFSZ - 1);
                out_str.push_str(&temp_buf[..temp_buf.len().min(room)]);
                found = 1;
            }
            assert!(monbuf.is_empty(), "how monsters are seen is Phase 9.4");
        }
        (found, out_str, firstmatch)
    }

    /// Farlook: picks spots on the map and describes them. `mode` 1 is
    /// `;` (quick, one spot); the `/` menu (mode 0) and mouse clicks (2)
    /// are Phase 9.4.
    /// C: pager.c:do_look()
    fn do_look(&mut self, mode: i32) -> i32 {
        let quick = mode == 1;
        assert!(quick, "the / command is Phase 9.4");
        // C first takes a key from the command queue (Phase 7.1).
        let from_screen = true;
        let mut cc = self.hero.position;

        let save_verbose = self.flags.verbose;
        self.flags.verbose = self.flags.verbose && !quick;
        loop {
            let mut ans = 0;
            if from_screen {
                if self.flags.verbose {
                    self.pline(&format!("Please move the cursor to {WHAT_IS_A_LOCATION}."));
                } else {
                    self.pline(&format!("Pick {WHAT_IS_A_LOCATION}."));
                }
                ans = self.getpos(&mut cc, quick, Some(WHAT_IS_A_LOCATION));
                if ans < 0 || cc.x < 0 {
                    break;
                }
                self.flags.verbose = false;
            }
            let (found, out_str, _firstmatch) = self.do_screen_description(cc, from_screen, 0);
            if found != 0 {
                let win = self.windows.message;
                self.putmixed(win, TextAttribute::NONE, &out_str);
                // C: DUMPLOG_CORE; putmixed() bypasses pline().
                let mut dmpbuf = self.decode_mixed(&out_str).into_bytes();
                if dmpbuf.first().is_some_and(|&c| !(b' '..127).contains(&c)) {
                    dmpbuf[0] = b' ';
                }
                self.dumplogmsg(&String::from_utf8_lossy(&dmpbuf));
                assert!(
                    !(found == 1
                        && ans != LOOK_QUICK
                        && ans != LOOK_ONCE
                        && (ans == LOOK_VERBOSE || (self.flags.help && !quick))),
                    "the data file lookup is Phase 9.4"
                );
            } else {
                self.pline("I've never heard of such things.");
            }
            if !(from_screen && !quick && ans != LOOK_ONCE) {
                break;
            }
        }
        self.flags.verbose = save_verbose;
        ECMD_OK
    }

    /// The `;` command.
    /// C: pager.c:doquickwhatis()
    pub fn doquickwhatis(&mut self) -> i32 {
        self.do_look(1)
    }
}
