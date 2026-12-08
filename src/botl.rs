//! The status lines through the window port (`botl.c`): the values of each
//! status field, which of them changed since the last update, and the
//! `status_update` calls that report them. Status highlighting rules, the
//! hit point bar and the optional fields (score, time, experience points,
//! version, weapon, armor, terrain) are Phase 6.4; they stay off here, as
//! in the oracle's options.

use crate::game::Game;
use crate::tables::ids::*;

/// C `enum statusfields` (`botl.h`).
pub const BL_RESET: i32 = -2;
pub const BL_FLUSH: i32 = -1;
pub const BL_TITLE: usize = 0;
pub const BL_STR: usize = 1;
pub const BL_DX: usize = 2;
pub const BL_CO: usize = 3;
pub const BL_IN: usize = 4;
pub const BL_WI: usize = 5;
pub const BL_CH: usize = 6;
pub const BL_ALIGN: usize = 7;
pub const BL_SCORE: usize = 8;
pub const BL_CAP: usize = 9;
pub const BL_GOLD: usize = 10;
pub const BL_ENE: usize = 11;
pub const BL_ENEMAX: usize = 12;
pub const BL_XP: usize = 13;
pub const BL_AC: usize = 14;
pub const BL_HD: usize = 15;
pub const BL_TIME: usize = 16;
pub const BL_HUNGER: usize = 17;
pub const BL_HP: usize = 18;
pub const BL_HPMAX: usize = 19;
pub const BL_LEVELDESC: usize = 20;
pub const BL_EXP: usize = 21;
pub const BL_CONDITION: usize = 22;
pub const BL_WEAPON: usize = 23;
pub const BL_ARMOR: usize = 24;
pub const BL_TERRAIN: usize = 25;
pub const BL_VERS: usize = 26;
pub const MAXBLSTATS: usize = 27;

/// C `NO_COLOR` (`color.h`).
pub const NO_COLOR: i32 = 8;

/// How a status field's value compares (C `enum any_types` as
/// `initblstats[]` uses them).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AnyType {
    Int,
    Long,
    Str,
    Mask32,
}

/// C `initblstats[]`: each field and its type, in C's order (which is the
/// order fields are reported in).
const INITBLSTATS: [(usize, AnyType); MAXBLSTATS] = [
    (BL_TITLE, AnyType::Str),
    (BL_STR, AnyType::Int),
    (BL_DX, AnyType::Int),
    (BL_CO, AnyType::Int),
    (BL_IN, AnyType::Int),
    (BL_WI, AnyType::Int),
    (BL_CH, AnyType::Int),
    (BL_ALIGN, AnyType::Str),
    (BL_SCORE, AnyType::Long),
    (BL_CAP, AnyType::Int),
    (BL_GOLD, AnyType::Long),
    (BL_ENE, AnyType::Int),
    (BL_ENEMAX, AnyType::Int),
    (BL_XP, AnyType::Int),
    (BL_AC, AnyType::Int),
    (BL_HD, AnyType::Int),
    (BL_TIME, AnyType::Long),
    (BL_HUNGER, AnyType::Int),
    (BL_HP, AnyType::Int),
    (BL_HPMAX, AnyType::Int),
    (BL_LEVELDESC, AnyType::Str),
    (BL_EXP, AnyType::Long),
    (BL_CONDITION, AnyType::Mask32),
    (BL_VERS, AnyType::Str),
    (BL_WEAPON, AnyType::Str),
    (BL_ARMOR, AnyType::Str),
    (BL_TERRAIN, AnyType::Str),
];

/// C `enc_stat[]` and `hu_stat[]` (`eat.c`).
const ENC_STAT: [&str; 6] = [
    "",
    "Burdened",
    "Stressed",
    "Strained",
    "Overtaxed",
    "Overloaded",
];
const HU_STAT: [&str; 7] = [
    "Satiated", "        ", "Hungry  ", "Weak    ", "Fainting", "Fainted ", "Starved ",
];

/// C `BL_MASK_*` for the conditions shown by default.
const BL_MASK_BLIND: u64 = 0x0000_0002;
const BL_MASK_CONF: u64 = 0x0000_0008;
const BL_MASK_DEAF: u64 = 0x0000_0010;
const BL_MASK_FLY: u64 = 0x0000_0040;
const BL_MASK_HALLU: u64 = 0x0000_0400;
const BL_MASK_LEV: u64 = 0x0000_4000;
const BL_MASK_SLIME: u64 = 0x0004_0000;
const BL_MASK_STONE: u64 = 0x0010_0000;
const BL_MASK_STRNGL: u64 = 0x0020_0000;
const BL_MASK_STUN: u64 = 0x0040_0000;
const BL_MASK_TRAPPED: u64 = 0x0400_0000;

/// One status field's value; the original C type is `struct istat_s`,
/// without what highlighting needs.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Stat {
    /// C `a`: the numeric value (or mask).
    a: i64,
    /// C `rawval`: before capping, for hit points, energy and gold.
    rawval: i64,
    /// C `val`: the text.
    val: String,
}

/// The status line's state: C `gb.blstats[2][]`, `gn.now_or_before_idx`,
/// `gu.update_all`, `gb.blinit` and `eval_notify_windowport_field()`'s
/// statics.
#[derive(Clone, Debug, Default)]
pub struct Botl {
    stats: [[Stat; MAXBLSTATS]; 2],
    now_or_before_idx: usize,
    pub update_all: bool,
    pub blinit: bool,
    oldrndencode: i32,
    oldgoldsym: u8,
}

/// C `xlev_to_rank()`.
fn xlev_to_rank(xlev: i32) -> usize {
    if xlev <= 2 {
        0
    } else if xlev <= 30 {
        ((xlev + 2) / 4) as usize
    } else {
        8
    }
}

impl Game {
    /// The rank title for experience level `lev` of the hero's role.
    /// C: botl.c:rank_of()
    /// C: botl.c:xlev_to_rank()
    pub fn rank_of(&self, lev: i32, female: bool) -> &'static str {
        let role = &self.urole;
        for i in (0..=xlev_to_rank(lev)).rev() {
            if female && let Some(f) = role.rank[i].female {
                return f;
            }
            if let Some(m) = role.rank[i].male {
                return m;
            }
        }
        if female && let Some(f) = role.name.female {
            f
        } else {
            role.name.male.unwrap_or("Player")
        }
    }

    /// The strength as the status line shows it.
    /// C: botl.c:get_strength_str()
    fn get_strength_str(&self) -> String {
        let st = i32::from(self.acurr(A_STR));
        if st > 18 {
            if st > crate::attrib::str18(100) {
                format!("{:2}", st - 100)
            } else if st < crate::attrib::str18(100) {
                format!("18/{:02}", st - 18)
            } else {
                "18/**".to_owned()
            }
        } else {
            st.to_string()
        }
    }

    /// The hero's level as the status line names it, with a trailing
    /// space (`dflgs` 1).
    /// C: botl.c:describe_level()
    pub fn describe_level(&self) -> String {
        let uz = self.hero.level;
        assert!(
            !self.topology.is_named(uz, "knox")
                && !self.topology.in_quest(uz)
                && !self.topology.in_endgame(uz),
            "describe_level() for Ludios, the quest and the endgame is not ported yet"
        );
        let name = if uz.dungeon == self.topology.special_dungeons.tutorial {
            "Tutorial"
        } else {
            "Dlvl"
        };
        format!("{name}:{:<2} ", self.topology.depth(uz))
    }

    /// Sets up the status line and tells the window port.
    /// C: botl.c:status_initialize()
    /// C: botl.c:init_blstats()
    pub fn status_initialize(&mut self, reassessment: bool) {
        if !reassessment {
            assert!(!self.botl.blinit, "2nd status_initialize with full init.");
            self.botl.stats = Default::default();
            self.window.status_init();
            self.botl.blinit = true;
        } else {
            assert!(self.botl.blinit, "status 'reassess' before init");
        }
        // C then enables each field (status_enablefield()), which the
        // shim window port does not report.
        self.botl.update_all = true;
        self.disp.botlx = true;
    }

    /// Updates the status lines, if they can be shown now.
    /// C: botl.c:bot()
    pub fn bot(&mut self) {
        if self.hero.uhp != -1 && self.iflags.status_updates && !self.in_mklev {
            self.bot_via_windowport();
        }
        self.disp.botl = false;
        self.disp.botlx = false;
        self.disp.time_botl = false;
    }

    /// C: botl.c:bot_via_windowport()
    fn bot_via_windowport(&mut self) {
        assert!(self.botl.blinit, "bot before init.");
        assert!(
            !self.upolyd(),
            "a polymorphed hero's status is not ported yet"
        );
        let idx = 1 - self.botl.now_or_before_idx;
        self.botl.now_or_before_idx = idx;

        let mut stats: [Stat; MAXBLSTATS] = Default::default();
        let mut name = self.plname.clone();
        if let Some(first) = name.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        let titl = self.rank_of(self.hero.ulevel, self.flags.female);
        let mut nb = name;
        let len = nb.len() + " the ".len() + titl.len();
        if len > 30 {
            let i = 30 - (" the ".len() + titl.len()) as i32;
            nb.truncate(i.max(10) as usize); // C BOTL_NSIZ
        }
        stats[BL_TITLE].val = format!("{:<30}", format!("{nb} the {titl}"));
        stats[BL_STR].a = i64::from(self.acurr(A_STR));
        stats[BL_STR].val = self.get_strength_str();
        for (fld, attr) in [
            (BL_DX, A_DEX),
            (BL_CO, A_CON),
            (BL_IN, A_INT),
            (BL_WI, A_WIS),
            (BL_CH, A_CHA),
        ] {
            stats[fld].a = i64::from(self.acurr(attr));
        }
        stats[BL_ALIGN].val = match self.hero.ualign.type_ {
            -1 => "Chaotic",
            0 => "Neutral",
            _ => "Lawful",
        }
        .to_owned();
        let hp = self.hero.uhp.max(0);
        stats[BL_HP].rawval = i64::from(hp);
        stats[BL_HP].a = i64::from(hp.min(9999));
        stats[BL_HPMAX].rawval = i64::from(self.hero.uhpmax);
        stats[BL_HPMAX].a = i64::from(self.hero.uhpmax.min(9999));
        stats[BL_LEVELDESC].val = self.describe_level();
        let money = self.money_cnt().max(0);
        stats[BL_GOLD].rawval = money;
        stats[BL_GOLD].a = money.min(999_999);
        // C: windows.c:encglyph()
        stats[BL_GOLD].val = format!(
            "\\G{:04X}{:04X}:{}",
            self.context.rndencode,
            GOLD_PIECE as i32 + GLYPH_OBJ_OFF,
            stats[BL_GOLD].a
        );
        stats[BL_ENE].rawval = i64::from(self.hero.uen);
        stats[BL_ENE].a = i64::from(self.hero.uen.min(9999));
        stats[BL_ENEMAX].rawval = i64::from(self.hero.uenmax);
        stats[BL_ENEMAX].a = i64::from(self.hero.uenmax.min(9999));
        stats[BL_AC].a = i64::from(self.hero.uac);
        stats[BL_XP].a = i64::from(self.hero.ulevel);
        stats[BL_EXP].a = self.hero.uexp;
        stats[BL_TIME].a = self.moves;
        stats[BL_HUNGER].a = i64::from(self.hero.uhs);
        stats[BL_HUNGER].val = if self.hero.uhs != NOT_HUNGRY {
            HU_STAT[self.hero.uhs as usize].to_owned()
        } else {
            String::new()
        };
        let cap = self.near_capacity();
        stats[BL_CAP].a = i64::from(cap);
        stats[BL_CAP].val = ENC_STAT[cap as usize].to_owned();
        stats[BL_VERS].a = i64::from(self.flags.versinfo);
        stats[BL_TERRAIN].a = i64::from(crate::level::Terrain::Cloud as u8) + 1; // MAX_TYPE
        stats[BL_CONDITION].a = self.condition_mask() as i64;
        self.botl.stats[idx] = stats;
        self.evaluate_and_notify_windowport(idx);
    }

    /// The conditions the status line shows, as C's `BL_MASK_*` bits. The
    /// other conditions are opt-in and off, or cannot apply to a hero
    /// who is not yet sick, stuck, riding or underwater.
    fn condition_mask(&self) -> u64 {
        let on = |p: u8| {
            let q = self.hero.uprops[p];
            (q.intrinsic != 0 || q.extrinsic != 0) && q.blocked == 0
        };
        let either = |p: u8| {
            let q = self.hero.uprops[p];
            q.intrinsic != 0 || q.extrinsic != 0
        };
        assert!(!either(SICK), "the sickness conditions are not ported yet");
        let mut mask = 0;
        if self.hero.utrap != 0 {
            assert!(
                self.hero.utraptype != 3 && self.hero.utraptype != 4,
                "the lava and tether conditions are not ported yet"
            );
            mask |= BL_MASK_TRAPPED;
        }
        for (test, bit) in [
            (self.blind(), BL_MASK_BLIND),
            (either(CONFUSION), BL_MASK_CONF),
            (on(DEAF), BL_MASK_DEAF),
            (on(FLYING), BL_MASK_FLY),
            (self.hallucination(), BL_MASK_HALLU),
            (on(LEVITATION), BL_MASK_LEV),
            (either(SLIMED), BL_MASK_SLIME),
            (either(STONED), BL_MASK_STONE),
            (either(STRANGLED), BL_MASK_STRNGL),
            (either(STUNNED), BL_MASK_STUN),
        ] {
            if test {
                mask |= bit;
            }
        }
        mask
    }

    /// Sends the fields that changed (all of them after a full redraw)
    /// to the window port, then a reset or flush.
    /// C: botl.c:evaluate_and_notify_windowport()
    fn evaluate_and_notify_windowport(&mut self, idx: usize) {
        let mut updated = 0;
        for (fld, anytype) in INITBLSTATS {
            let f = &self.flags;
            let skip = (fld == BL_SCORE && !f.showscore)
                || (fld == BL_EXP && !f.showexp)
                || (fld == BL_TIME && !f.time)
                || fld == BL_HD
                || (fld == BL_VERS && !f.showvers)
                || (fld == BL_TERRAIN && !f.terrainstatus)
                || (fld == BL_WEAPON && !f.weaponstatus)
                || (fld == BL_ARMOR && !f.armorstatus);
            if skip {
                continue;
            }
            if self.eval_notify_windowport_field(fld, anytype, idx) {
                updated += 1;
            }
        }
        // The shim window port asks for both resets and flushes.
        if self.disp.botlx {
            self.window.status_update(BL_RESET, None, 0, 0, NO_COLOR);
        } else if updated != 0 {
            self.window.status_update(BL_FLUSH, None, 0, 0, NO_COLOR);
        }
        self.disp.botl = false;
        self.disp.botlx = false;
        self.disp.time_botl = false;
        self.botl.update_all = false;
    }

    /// Reports field `fld` if it changed or everything is being redrawn.
    /// With no highlighting rules the color is always `NO_COLOR` and the
    /// percentage 0.
    /// C: botl.c:eval_notify_windowport_field()
    /// C: botl.c:compare_blstats()
    fn eval_notify_windowport_field(&mut self, fld: usize, anytype: AnyType, idx: usize) -> bool {
        let curr = &self.botl.stats[idx][fld];
        let prev = &self.botl.stats[1 - idx][fld];
        let mut chg = if self.botl.update_all {
            0
        } else {
            let raw = matches!(fld, BL_HP | BL_HPMAX | BL_ENE | BL_ENEMAX | BL_GOLD);
            let (a1, a2) = if raw {
                (prev.rawval, curr.rawval)
            } else {
                (prev.a, curr.a)
            };
            match anytype {
                AnyType::Int | AnyType::Long => (a2 - a1).signum() as i32,
                AnyType::Str => match prev.val.cmp(&curr.val) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                },
                AnyType::Mask32 => i32::from(a1 != a2),
            }
        };
        assert!(
            !self.iflags.wc2_hitpointbar,
            "the hit point bar is not ported yet"
        );
        if fld == BL_GOLD
            && (self.context.rndencode != self.botl.oldrndencode || self.botl.oldgoldsym != b'$')
        {
            self.botl.update_all = true;
            self.botl.oldrndencode = self.context.rndencode;
            self.botl.oldgoldsym = b'$';
        }
        if self.botl.update_all {
            chg = 0;
        }
        if self.botl.update_all || chg != 0 {
            // C: botl.c:anything_to_s() for the fields whose text
            // bot_via_windowport() left unset.
            let curr = &self.botl.stats[idx][fld];
            let value = match anytype {
                AnyType::Mask32 => format!("{:x}", curr.a),
                AnyType::Int | AnyType::Long
                    if !matches!(fld, BL_STR | BL_GOLD | BL_HUNGER | BL_CAP) =>
                {
                    curr.a.to_string()
                }
                _ => curr.val.clone(),
            };
            self.window
                .status_update(fld as i32, Some(&value), chg, 0, NO_COLOR);
            return true;
        }
        false
    }
}
