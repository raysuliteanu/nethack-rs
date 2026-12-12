//! Potions (`potion.c`): what troubles the hero's senses, for how long,
//! drinking and dipping.

use crate::attributes::TIMEOUT;
use crate::command::{ECMD_CANCEL, ECMD_OK, ECMD_TIME};
use crate::eat::SICK_ALL;
use crate::erosion::{EF_GREASE, ErosionOutcome, ErosionType};
use crate::game::{Game, ObjectId};
use crate::inventory::{Chosen, ObjectSuitability};
use crate::level::{RoomKind, Terrain};
use crate::object_names::an;
use crate::tables::ids::*;

impl Game {
    /// The timeout of property `p` (C `HFoo & TIMEOUT`).
    pub fn itimeout_of(&self, p: u8) -> i64 {
        self.hero.uprops[p].intrinsic & TIMEOUT
    }

    /// Confuses the hero for `xtime` turns, or 0 to stop it.
    /// C: potion.c:make_confused()
    pub fn make_confused(&mut self, xtime: i64, talk: bool) {
        let old = self.hero.uprops[CONFUSION].intrinsic;
        let talk = talk && !self.unaware();
        if xtime == 0 && old != 0 && talk {
            let how = if self.hallucination() {
                "trippy"
            } else {
                "confused"
            };
            self.you_feel(&format!("less {how} now."));
        }
        if (xtime != 0) != (old != 0) {
            self.disp.botl = true;
        }
        self.set_itimeout(CONFUSION, xtime);
    }

    /// Stuns the hero for `xtime` turns, or 0 to stop it.
    /// C: potion.c:make_stunned()
    pub fn make_stunned(&mut self, xtime: i64, talk: bool) {
        let old = self.hero.uprops[STUNNED].intrinsic;
        let talk = talk && !self.unaware();
        if xtime == 0 && old != 0 && talk {
            let how = if self.hallucination() {
                "less wobbly"
            } else {
                "a bit steadier"
            };
            self.you_feel(&format!("{how} now."));
        }
        if xtime != 0 && old == 0 && talk {
            let verb = self.monsters[self.hero.umonnum as usize].stagger("stagger");
            self.you(&format!("{verb}..."));
        }
        if (xtime != 0) != (old != 0) {
            self.disp.botl = true;
        }
        self.set_itimeout(STUNNED, xtime);
    }

    /// Blinds the hero for `xtime` turns, or 0 to stop it.
    /// C: potion.c:make_blinded()
    pub fn make_blinded(&mut self, xtime: i64, talk: bool) {
        let old = self.itimeout_of(BLINDED);
        // What it would do, for a hero whose eyewear decides.
        let u_could_see = !self.blind();
        self.set_itimeout(BLINDED, i64::from(xtime != 0));
        let can_see_now = !self.blind();
        self.set_itimeout(BLINDED, old);
        let talk = talk && !self.unaware();
        let hallu = self.hallucination();
        // How a change that changes nothing feels.
        let itch = |g: &mut Game, eyes: &str, vision: (&str, &str)| {
            let permanent =
                g.hero.uprops[BLINDED].intrinsic & FROMOUTSIDE != 0 || g.hero.uroleplay.blind;
            if permanent {
                g.strange_feeling(None, None);
            } else if g.uworn.ublindf.is_some() {
                g.your(&format!("eyes momentarily {eyes}."));
            } else {
                let (verb, odd) = vision;
                let now = if hallu { odd } else { "normal" };
                g.your(&format!(
                    "vision seems to {verb} for a moment but is {now} now."
                ));
            }
        };
        if can_see_now && !u_could_see {
            if talk {
                if hallu {
                    self.pline("Far out!  Everything is all cosmic again!");
                } else {
                    self.you("can see again.");
                }
            }
        } else if old != 0 && xtime == 0 && talk {
            itch(self, "itch", ("brighten", "sadder"));
        }
        if u_could_see && !can_see_now {
            if talk {
                self.pline(if hallu {
                    "Oh, bummer!  Everything is dark!  Help!"
                } else {
                    "A cloud of darkness falls upon you."
                });
            }
            // C: set_bc(), for a ball and chain (Phase 9.1).
        } else if old == 0 && xtime != 0 && talk {
            itch(self, "twitch", ("dim", "happier"));
        }
        self.set_itimeout(BLINDED, xtime);
        if u_could_see != can_see_now {
            self.toggle_blindness();
        }
    }

    /// What changes when the hero goes blind or can see again.
    /// C: potion.c:toggle_blindness()
    pub fn toggle_blindness(&mut self) {
        self.disp.botl = true;
        self.vision.full_recalc = true;
        self.vision_recalc(0);
        let has = |g: &Game, p: u8| {
            let p = g.hero.uprops[p];
            p.intrinsic != 0 || p.extrinsic != 0
        };
        // C: a Sting that warns (EWarn_of_mon) is Phase 9.3.
        if self.blind_telepat() || has(self, INFRAVISION) {
            self.see_monsters();
        }
        if !self.blind() {
            self.learn_unseen_invent();
        }
    }

    /// Makes the hero hallucinate for `xtime` turns, or 0 to stop it; or,
    /// with `mask`, gives or (`xtime` 0) takes resistance to it by worn
    /// things. Whether it changed anything.
    /// C: potion.c:make_hallucinated()
    pub fn make_hallucinated(&mut self, xtime: i64, talk: bool, mask: i64) -> bool {
        let old = self.hero.uprops[HALLUC].intrinsic;
        let mut changed = false;
        let talk = talk && !self.unaware();
        let verb = if self.blind() { "feels" } else { "looks" };
        if mask != 0 {
            changed = old != 0;
            let res = &mut self.hero.uprops[HALLUC_RES].extrinsic;
            if xtime == 0 {
                *res |= mask;
            } else {
                *res &= !mask;
            }
        } else {
            if self.hero.uprops[HALLUC_RES].extrinsic == 0 && (old != 0) != (xtime != 0) {
                changed = true;
            }
            self.set_itimeout(HALLUC, xtime);
            if !changed && self.hero.uprops[HALLUC].intrinsic == 0 && old != 0 && talk {
                self.your(if self.blind() {
                    "eyes momentarily itch."
                } else {
                    "vision seems to flatten for a moment but is normal now."
                });
            }
        }
        if changed {
            // C: eatmupdate(), for a mimicking hero (Phase 9.3).
            assert!(!self.hero.uswallow, "swallowed() is Phase 8.3");
            self.see_monsters();
            self.see_objects();
            self.see_traps();
            self.update_inventory();
            self.disp.botl = true;
            if talk {
                self.pline(&if xtime == 0 {
                    format!("Everything {verb} SO boring now.")
                } else {
                    format!("Oh wow!  Everything {verb} so cosmic!")
                });
            }
        }
        changed
    }

    /// Deafens the hero for `xtime` turns, or 0 to stop it.
    /// C: potion.c:make_deaf()
    pub fn make_deaf(&mut self, xtime: i64, talk: bool) {
        let old = self.hero.uprops[DEAF].intrinsic;
        let talk = talk && !self.unaware();
        self.set_itimeout(DEAF, xtime);
        if (xtime != 0) != (old != 0) {
            self.disp.botl = true;
            if talk {
                self.you(if old != 0 && !self.deaf() {
                    "can hear again."
                } else {
                    "are unable to hear anything."
                });
            }
        }
    }

    /// Makes the hero's fingers slippery for `xtime` turns, or 0 to stop
    /// it.
    /// C: potion.c:make_glib()
    pub fn make_glib(&mut self, xtime: i64) {
        // UB-027: bug-compatible with C, which asks for a new status line
        // only when the fingers stay as they were.
        if self.glib() == (xtime != 0) {
            self.disp.botl = true;
        }
        self.set_itimeout(GLIB, xtime);
        if self.uworn.uarmg.is_some() {
            self.update_inventory();
        }
    }

    /// The name of a monster there is not.
    /// C: do_name.c:bogusmon()
    pub fn bogusmon(&mut self) -> String {
        const MD_PAD_BOGONS: usize = 20;
        let name = self.get_rnd_text("bogusmon", MD_PAD_BOGONS, true);
        // A code for what kind of name it is may come first.
        let name = name
            .strip_prefix(['-', '_', '+', '|', '='])
            .unwrap_or(&name);
        if name.is_empty() { "bogon" } else { name }.to_owned()
    }

    /// Remembers that delayed death `prop` would be from `name`.
    /// C: end.c:delayed_killer()
    pub fn delayed_killer(&mut self, prop: u8, name: &str) {
        self.dealloc_killer(prop);
        self.ml.delayed_killers.push((prop, name.to_owned()));
    }

    /// Forgets the killer of delayed death `prop`.
    /// C: end.c:dealloc_killer()
    pub fn dealloc_killer(&mut self, prop: u8) {
        self.ml.delayed_killers.retain(|k| k.0 != prop);
    }

    /// Makes the hero sick from `cause` for `xtime` turns, or 0 to cure
    /// sickness of kind `kind` (C `SICK_*`).
    /// C: potion.c:make_sick()
    pub fn make_sick(&mut self, xtime: i64, cause: Option<&str>, talk: bool, kind: u32) {
        let old = self.hero.uprops[SICK].intrinsic;
        if xtime > 0 {
            if self.has_prop(SICK_RES) {
                return;
            }
            if old == 0 {
                self.you_feel("deathly sick.");
            } else if talk {
                let how = if xtime <= old / 2 { "much" } else { "even" };
                self.you_feel(&format!("{how} worse."));
            }
            self.set_itimeout(SICK, xtime);
            self.hero.usick_type |= kind;
            self.disp.botl = true;
        } else if old != 0 && kind & self.hero.usick_type != 0 {
            self.hero.usick_type &= !kind;
            if self.hero.usick_type != 0 {
                if talk {
                    self.you_feel("somewhat better.");
                }
                self.set_itimeout(SICK, old * 2);
            } else {
                if talk {
                    self.you_feel("cured.  What a relief!");
                }
                self.hero.uprops[SICK].intrinsic = 0;
            }
            self.disp.botl = true;
        }
        let known = self.ml.delayed_killers.iter().any(|k| k.0 == SICK);
        if self.hero.uprops[SICK].intrinsic != 0 {
            self.exercise(A_CON, false);
            if xtime != 0 || old == 0 || !known {
                self.delayed_killer(SICK, cause.unwrap_or_default());
            }
        } else {
            self.dealloc_killer(SICK);
        }
    }

    /// Makes the hero vomit in `xtime` turns, or 0 to stop it.
    /// C: potion.c:make_vomiting()
    pub fn make_vomiting(&mut self, xtime: i64, talk: bool) {
        let old = self.hero.uprops[VOMITING].intrinsic;
        let talk = talk && !self.unaware();
        self.set_itimeout(VOMITING, xtime);
        self.disp.botl = true;
        if xtime == 0 && old != 0 && talk {
            self.you_feel("much less nauseated now.");
        }
    }

    /// Stops the hero turning to stone (`xtime` 0), saying `msg`.
    /// Starting to is Phase 8.
    /// C: potion.c:make_stoned()
    pub fn make_stoned(&mut self, xtime: i64, msg: Option<&str>) {
        let old = self.hero.uprops[STONED].intrinsic;
        self.set_itimeout(STONED, xtime);
        if (xtime != 0) != (old != 0) {
            self.disp.botl = true;
            if let Some(msg) = msg {
                self.pline(msg);
            }
        }
        if self.hero.uprops[STONED].intrinsic == 0 {
            self.dealloc_killer(STONED);
        }
    }

    /// A random monster's name, for a hallucinating hero.
    /// C: do_name.c:rndmonnam()
    pub fn rndmonnam(&mut self) -> String {
        const BOGUSMONSIZE: i32 = 100;
        let name = loop {
            let name = self
                .rng
                .rn2_on_display_rng(i32::from(SPECIAL_PM) + BOGUSMONSIZE - i32::from(LOW_PM))
                + i32::from(LOW_PM);
            if name >= i32::from(SPECIAL_PM) {
                break name;
            }
            let pd = &self.monsters[name as usize];
            if !pd.type_is_pname() && pd.geno & G_NOGEN == 0 {
                break name;
            }
        };
        if name >= i32::from(SPECIAL_PM) {
            return self.bogusmon();
        }
        let gender = self.rng.rn2_on_display_rng(2) as usize;
        let names = &self.monsters[name as usize].names;
        names[gender].or(names[2]).expect("a name").to_owned()
    }

    /// C: potion.c:self_invis_message()
    pub fn self_invis_message(&mut self) {
        let wow = if self.hallucination() {
            "Far out, man!  You"
        } else {
            "Gee!  All of a sudden, you"
        };
        let how = if self.see_invisible() {
            "can see right through yourself"
        } else {
            "can't see yourself"
        };
        self.pline(&format!("{wow} {how}."));
    }
}

/// C `hcolors[]`.
const HCOLORS: [&str; 74] = [
    "ultraviolet",
    "infrared",
    "bluish-orange",
    "reddish-green",
    "dark white",
    "light black",
    "sky blue-pink",
    "pinkish-cyan",
    "indigo-chartreuse",
    "salty",
    "sweet",
    "sour",
    "bitter",
    "umami",
    "striped",
    "spiral",
    "swirly",
    "plaid",
    "checkered",
    "argyle",
    "paisley",
    "blotchy",
    "guernsey-spotted",
    "polka-dotted",
    "square",
    "round",
    "triangular",
    "cabernet",
    "sangria",
    "fuchsia",
    "wisteria",
    "lemon-lime",
    "strawberry-banana",
    "peppermint",
    "romantic",
    "incandescent",
    "octarine",
    "excitingly dull",
    "mauve",
    "electric",
    "neon",
    "fluorescent",
    "phosphorescent",
    "translucent",
    "opaque",
    "psychedelic",
    "iridescent",
    "rainbow-colored",
    "polychromatic",
    "colorless",
    "colorless green",
    "dancing",
    "singing",
    "loving",
    "loudy",
    "noisy",
    "clattery",
    "silent",
    "apocyan",
    "infra-pink",
    "opalescent",
    "violant",
    "tuneless",
    "viridian",
    "aureolin",
    "cinnabar",
    "purpurin",
    "gamboge",
    "madder",
    "bistre",
    "ecru",
    "fulvous",
    "tekhelet",
    "selective yellow",
];

/// C `hliquids[]`.
const HLIQUIDS: [&str; 40] = [
    "yoghurt",
    "oobleck",
    "clotted blood",
    "diluted water",
    "purified water",
    "instant coffee",
    "tea",
    "herbal infusion",
    "liquid rainbow",
    "creamy foam",
    "mulled wine",
    "bouillon",
    "nectar",
    "grog",
    "flubber",
    "ketchup",
    "slow light",
    "oil",
    "vinaigrette",
    "liquid crystal",
    "honey",
    "caramel sauce",
    "ink",
    "aqueous humour",
    "milk substitute",
    "fruit juice",
    "glowing lava",
    "gastric acid",
    "mineral water",
    "cough syrup",
    "quicksilver",
    "sweet vitriol",
    "grey goo",
    "pink slime",
    "cosmic latte",
    "bone oil",
    "custard",
    "lard",
    "vinegar",
    "creosote",
];

// Hallucinated words (do_name.c), and changes of the hero's self that
// things worn or drunk make.
impl Game {
    /// Color `pref`, or a silly one for a hallucinating hero.
    /// C: do_name.c:hcolor()
    pub fn hcolor(&mut self, pref: Option<&'static str>) -> &'static str {
        match pref {
            Some(color) if !self.hallucination() => color,
            _ => HCOLORS[self.rng.rn2_on_display_rng(HCOLORS.len() as i32) as usize],
        }
    }

    /// A random color.
    /// C: do_name.c:rndcolor()
    pub fn rndcolor(&mut self) -> &'static str {
        const CLR_MAX: i32 = 16;
        const NO_COLOR: i32 = 8;
        /// C `c_obj_colors[]`.
        const COLORS: [&str; 16] = [
            "black",
            "red",
            "green",
            "brown",
            "blue",
            "magenta",
            "cyan",
            "gray",
            "transparent",
            "orange",
            "bright green",
            "yellow",
            "bright blue",
            "bright magenta",
            "bright cyan",
            "white",
        ];
        let k = self.rng.rn2(CLR_MAX);
        if self.hallucination() {
            self.hcolor(None)
        } else if k == NO_COLOR {
            "colorless"
        } else {
            COLORS[k as usize]
        }
    }

    /// Liquid `pref`, or perhaps a silly one for a hallucinating hero.
    /// C: do_name.c:hliquid()
    pub fn hliquid(&mut self, pref: &'static str) -> &'static str {
        if !self.hallucination() || self.program_state.gameover {
            return pref;
        }
        let i = self.rng.rn2_on_display_rng(HLIQUIDS.len() as i32 + 1);
        HLIQUIDS.get(i as usize).copied().unwrap_or(pref)
    }

    /// Changes the hero's alignment to `new`: a helm of opposite
    /// alignment going on (`helm_on`) or coming off. Conversion at an
    /// altar is Phase 9.4.
    /// C: attrib.c:uchangealign()
    pub fn uchangealign(&mut self, new: i8, helm_on: bool) {
        let old = self.hero.ualign.type_;
        self.hero.ublessed = 0;
        self.disp.botl = true;
        self.hero.ualign.type_ = new;
        let hallu = self.hallucination();
        if helm_on {
            self.adjalign(-7);
            let how = if hallu { "wildly" } else { "briefly" };
            self.your(&format!("mind oscillates {how}."));
            let n = self.rng.rn2(2) + 3;
            self.make_confused(i64::from(n), false);
            assert!(
                self.rng.rn2(50) as u32 >= self.hero.ualign.abuse,
                "summon_furies() is Phase 8"
            );
        } else {
            let how = if hallu {
                "much of a muchness"
            } else {
                "back in sync with your body"
            };
            self.your(&format!("mind is {how}."));
        }
        if self.hero.ualign.type_ != old {
            self.hero.ualign.record = 0;
            // C: retouch_equipment(), for artifacts (Phase 9.3).
            let artifact = self
                .objs
                .nobj_chain(self.invent)
                .into_iter()
                .any(|o| self.objs.get(o).oartifact != 0);
            assert!(!artifact, "retouching artifacts is Phase 9.3");
        }
    }

    /// Adds `n` to the hero's alignment record.
    /// C: attrib.c:adjalign()
    pub fn adjalign(&mut self, n: i32) {
        let align = &mut self.hero.ualign;
        let new = align.record.wrapping_add(n);
        if n < 0 {
            align.record = align.record.min(new);
            align.abuse = align.abuse.max(align.abuse.wrapping_sub(n as u32));
            // C: adj_erinys(), how fierce erinyes are (Phase 8).
        } else if new > align.record {
            // C ALIGNLIM
            let limit = (10 + self.moves / 200) as i32;
            align.record = new.min(limit);
        }
    }

    /// Changes the hero's sex.
    /// C: polyself.c:change_sex()
    pub fn change_sex(&mut self) {
        assert!(!self.upolyd(), "a form's sex is Phase 9.3");
        self.flags.female = !self.flags.female;
        let name = &self.urole.name;
        let name = if self.flags.female {
            name.female.or(name.male)
        } else {
            name.male
        };
        self.pl_character = name.expect("a role name").to_owned();
        self.hero.umonnum = self.hero.umonster;
    }

    /// The hero starts to levitate.
    /// C: trap.c:float_up()
    pub fn float_up(&mut self) {
        self.disp.botl = true;
        assert!(
            self.hero.utrap == 0 && !self.hero.uinwater && !self.hero.uswallow,
            "floating up from a trap, water or an engulfer is Phase 9.1"
        );
        if self.hallucination() {
            self.pline("Up, up, and awaaaay!  You're walking on air!");
        } else if self.topology.is_named(self.hero.level, "air") {
            self.you("gain control over your movements.");
        } else {
            self.you("start to float in the air!");
        }
        if self.flying() {
            self.you("are no longer able to control your flight.");
        }
        self.float_vs_flight();
        self.encumber_msg();
    }

    /// The hero stops levitating from sources `hmask` (intrinsic) and
    /// `emask` (extrinsic): whether the hero came down.
    /// C: trap.c:float_down()
    pub fn float_down(&mut self, hmask: i64, emask: i64) -> bool {
        self.hero.uprops[LEVITATION].intrinsic &= !hmask;
        self.hero.uprops[LEVITATION].extrinsic &= !emask;
        if self.levitation() {
            return false;
        }
        if self.hero.uprops[LEVITATION].blocked != 0 {
            assert!(
                self.hero.uprops[LEVITATION].blocked != I_SPECIAL,
                "floating from a trap is Phase 9.1"
            );
            self.float_vs_flight();
            self.encumber_msg();
            return false;
        }
        self.disp.botl = true;
        self.nomul(0);
        if self.hero.uprops[FLYING].blocked != 0 {
            self.float_vs_flight();
            if self.flying() {
                self.you("have stopped levitating and are now flying.");
                self.encumber_msg();
                return true;
            }
        }
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        assert!(
            !self.hero.uswallow && self.hero.ustuck.is_none() && self.uworn.uball.is_none(),
            "floating down engulfed or chained is Phase 8"
        );
        assert!(
            !self.is_pool(x, y) && !self.is_lava(x, y),
            "floating down into water is Phase 9.1"
        );
        let uz = self.hero.level;
        if self.topology.is_named(uz, "air") {
            self.you("begin to tumble in place.");
        } else if self.topology.is_named(uz, "water") {
            self.you_feel("heavier.");
        } else if emask & W_SADDLE == 0 {
            if self.hallucination() {
                self.pline("Bummer!  You've hit the ground.");
            } else {
                let what = self.surface(x, y);
                self.you(&format!("float gently to the {what}."));
            }
        }
        self.encumber_msg();
        let trap = self.t_at(crate::level::Coord { x, y });
        assert!(
            trap.is_none_or(|t| i32::from(self.level.traps[t].ttyp) == STATUE_TRAP),
            "floating down into a trap is Phase 9.1"
        );
        self.pickup(1);
        true
    }

    /// The hero loses `n` hit points to `killer`.
    /// C: hack.c:losehp()
    pub fn losehp(&mut self, n: i32, killer: &str) {
        self.disp.botl = true;
        self.end_running(true);
        assert!(!self.upolyd(), "a form's hit points are Phase 9.3");
        self.hero.uhp -= n;
        assert!(
            !self.iflags.showdamage,
            "the showdamage option is Phase 11.2"
        );
        self.hero.uhpmax = self.hero.uhpmax.max(self.hero.uhp);
        assert!(self.hero.uhp >= 1, "being killed by {killer} is Phase 10.6");
        if n > 0 && self.hero.uhp * 10 < self.hero.uhpmax {
            self.maybe_wail();
        }
    }

    /// Warns a hero who is nearly dead.
    /// C: hack.c:maybe_wail()
    fn maybe_wail(&mut self) {
        const POWERS: [u8; 12] = [
            TELEPORT,
            SEE_INVIS,
            POISON_RES,
            COLD_RES,
            SHOCK_RES,
            FIRE_RES,
            SLEEP_RES,
            DISINT_RES,
            TELEPORT_CONTROL,
            STEALTH,
            FAST,
            INVIS,
        ];
        if self.moves <= self.ml.wailmsg + 50 {
            return;
        }
        self.ml.wailmsg = self.moves;
        let role = self.urole.mnum;
        let namesake = role == PM_WIZARD || role == PM_VALKYRIE;
        let last = self.hero.uhp == 1;
        if namesake || self.urace.mnum == PM_ELF {
            let who = if namesake {
                self.urole.name.male.unwrap_or_default()
            } else {
                "Elf"
            };
            let powers = POWERS
                .iter()
                .filter(|&&p| self.hero.uprops[p].intrinsic & INTRINSIC != 0)
                .count();
            self.pline(&if last {
                format!("{who} is about to die.")
            } else if powers >= 4 {
                format!("{who}, all your powers will be lost...")
            } else {
                format!("{who}, your life force is running out.")
            });
        } else {
            self.you_hear(if last {
                "the wailing of the Banshee..."
            } else {
                "the howling of the CwnAnnwn..."
            });
        }
    }

    /// Learns about things picked up while blind.
    /// C: invent.c:learn_unseen_invent()
    pub fn learn_unseen_invent(&mut self) {
        if self.blind() {
            return;
        }
        let cleric = self.urole.mnum == PM_CLERIC;
        let archeologist = self.urole.mnum == PM_ARCHEOLOGIST;
        let mut updated = false;
        for obj in self.objs.nobj_chain(self.invent) {
            let o = self.objs.get(obj);
            if o.dknown && (o.bknown || !cleric) && (o.oclass != SCROLL_CLASS || !archeologist) {
                continue;
            }
            updated = true;
            self.xname(obj);
            self.addinv_core2(obj);
        }
        if updated {
            self.update_inventory();
        }
    }
}

/// How a potion's effects showed; C keeps these in `gp.potion_nothing`
/// and `gp.potion_unkn`.
#[derive(Clone, Copy, Debug, Default)]
struct PotionFeedback {
    /// Nothing much happened.
    nothing: i32,
    /// The effect did not say what the potion is.
    unkn: i32,
}

/// Which potion to drink or dip into.
/// C: potion.c:drink_ok()
fn drink_ok(game: &Game, obj: Option<ObjectId>) -> ObjectSuitability {
    match obj {
        None if game.ml.getobj_else => ObjectSuitability::ExcludeNoninvent,
        Some(o) if game.objs.get(o).oclass == POTION_CLASS => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Exclude,
    }
}

/// What to dip.
/// C: potion.c:dip_ok()
fn dip_ok(game: &Game, obj: Option<ObjectId>) -> ObjectSuitability {
    match obj {
        None => ObjectSuitability::Downplay,
        Some(o) if game.objs.get(o).oclass == COIN_CLASS => ObjectSuitability::Exclude,
        Some(o) if game.inaccessible_equipment(o, false) => ObjectSuitability::ExcludeInaccess,
        Some(_) => ObjectSuitability::Suggest,
    }
}

/// What to dip where there is water to wash hands in.
/// C: potion.c:dip_hands_ok()
fn dip_hands_ok(game: &Game, obj: Option<ObjectId>) -> ObjectSuitability {
    if obj.is_none() && game.glib() && game.can_reach_floor(false) {
        return ObjectSuitability::Suggest;
    }
    dip_ok(game, obj)
}

// Drinking. A polymorphed hero's share of it is Phase 9.3.
impl Game {
    /// The timeout of property `p` with `incr` more turns.
    fn itimeout_plus(&self, p: u8, incr: i32) -> i64 {
        (self.itimeout_of(p) + i64::from(incr)).clamp(0, TIMEOUT)
    }

    /// The `q` command.
    /// C: potion.c:dodrink()
    pub fn dodrink(&mut self) -> i32 {
        if self.hero.uprops[STRANGLED].intrinsic != 0 {
            self.pline("If you can't breathe air, how can you drink liquid?");
            return ECMD_OK;
        }
        self.ml.getobj_else = false;
        if !self.iflags.menu_requested {
            let here = self.terrain_at(self.hero.position.x, self.hero.position.y);
            let what = match here {
                Terrain::Fountain => "fountain",
                Terrain::Sink => "sink",
                _ => "",
            };
            if !what.is_empty() && self.can_reach_floor(false) {
                if self.y_n(&format!("Drink from the {what}?")) == b'y' {
                    panic!("drinking from a {what} is Phase 9.1");
                }
                self.ml.getobj_else = true;
            }
            assert!(!self.underwater(), "drinking underwater is Phase 9.1");
        }
        let chosen = self.getobj("drink", drink_ok, false, false);
        self.ml.getobj_else = false;
        let Some(Chosen::Object(mut obj)) = chosen else {
            return ECMD_CANCEL;
        };
        if self.objs.get(obj).owornmask != 0 {
            if self.objs.get(obj).quan > 1 {
                obj = self.splitobj(obj, 1);
                self.objs.get_mut(obj).owornmask = 0;
            } else {
                self.remove_worn_item(obj);
            }
        }
        self.objs.get_mut(obj).in_use = true;
        let otyp = self.objs.get(obj).otyp;
        let occupant = match self.objects.description(otyp as usize) {
            Some("milky") => Some(PM_GHOST),
            Some("smoky") => Some(PM_DJINNI),
            _ => None,
        };
        if let Some(pm) = occupant {
            const G_GONE: u8 = 0x03;
            let v = &self.mvitals[pm as usize];
            let chance = 13 + 2 * i32::from(v.born);
            if v.mvflags & G_GONE == 0 && self.rng.rn2(chance) == 0 {
                // C: ghost_from_bottle(), djinni_from_bottle()
                let (x, y) = (self.hero.position.x, self.hero.position.y);
                let mon = self.makemon(Some(pm), x, y, MM_NOMSG);
                assert!(mon.is_none(), "a monster in a bottle is Phase 8");
                self.pline(if pm == PM_GHOST {
                    "This bottle turns out to be empty."
                } else {
                    "It turns out to be empty."
                });
                self.useup(obj);
                return ECMD_TIME;
            }
        }
        self.dopotion(obj)
    }

    /// The hero drinks potion `obj`.
    /// C: potion.c:dopotion()
    pub fn dopotion(&mut self, obj: ObjectId) -> i32 {
        self.objs.get_mut(obj).in_use = true;
        let mut fb = PotionFeedback::default();
        self.peffects(obj, &mut fb);
        if fb.nothing != 0 {
            fb.unkn += 1;
            let how = if self.hallucination() {
                "normal"
            } else {
                "peculiar"
            };
            self.you(&format!(
                "have a {how} feeling for a moment, then it passes."
            ));
        }
        let o = self.objs.get(obj);
        let otyp = o.otyp;
        if o.dknown && !self.objects.classes[otyp as usize].name_known {
            if fb.unkn == 0 {
                self.makeknown(otyp);
                self.more_experienced(0, 10);
            } else {
                self.trycall(obj);
            }
        }
        self.useup(obj);
        ECMD_TIME
    }

    /// What spell `obj`, which works as a potion does, does to the hero.
    pub fn spell_potion(&mut self, obj: ObjectId) {
        self.peffects(obj, &mut PotionFeedback::default());
    }

    /// What potion (or spell) `obj` does to the hero.
    /// C: potion.c:peffects()
    /// C: potion.c:peffect_enlightenment()
    /// C: potion.c:peffect_sleeping()
    /// C: potion.c:peffect_monster_detection()
    /// C: potion.c:peffect_object_detection()
    /// C: potion.c:peffect_confusion()
    /// C: potion.c:peffect_blindness()
    /// C: potion.c:peffect_healing()
    /// C: potion.c:peffect_extra_healing()
    /// C: potion.c:peffect_full_healing()
    /// C: potion.c:peffect_oil()
    /// C: potion.c:peffect_acid()
    /// C: potion.c:peffect_polymorph()
    fn peffects(&mut self, obj: ObjectId, fb: &mut PotionFeedback) {
        let o = self.objs.get(obj);
        let (cursed, blessed) = (o.cursed, o.blessed);
        let bc = self.bcsign(obj);
        match o.otyp {
            POT_RESTORE_ABILITY | SPE_RESTORE_ABILITY => self.peffect_restore_ability(obj, fb),
            POT_HALLUCINATION => self.peffect_hallucination(obj, fb),
            POT_WATER => self.peffect_water(obj, fb),
            POT_BOOZE => self.peffect_booze(obj, fb),
            POT_ENLIGHTENMENT => {
                // C: peffect_enlightenment()
                assert!(cursed, "enlightenment() is Phase 9.4");
                fb.unkn += 1;
                self.you("have an uneasy feeling...");
                self.exercise(A_WIS, false);
            }
            POT_INVISIBILITY | SPE_INVISIBILITY => self.peffect_invisibility(obj, fb),
            POT_SEE_INVISIBLE | POT_FRUIT_JUICE => self.peffect_see_invisible(obj, fb),
            POT_PARALYSIS => self.peffect_paralysis(bc),
            POT_SLEEPING => {
                // C: peffect_sleeping(), monstseesu() (Phase 8)
                if self.has_prop(SLEEP_RES) || self.hero.uprops[FREE_ACTION].extrinsic != 0 {
                    self.you("yawn.");
                } else {
                    self.you("suddenly fall asleep!");
                    let n = self.rng.rn1(10, 25 - 12 * bc);
                    self.fall_asleep(-n, true);
                }
            }
            POT_MONSTER_DETECTION | SPE_DETECT_MONSTERS => {
                panic!("detecting monsters is Phase 9.4")
            }
            POT_OBJECT_DETECTION | SPE_DETECT_TREASURE => {
                panic!("detecting objects is Phase 9.4")
            }
            POT_SICKNESS => self.peffect_sickness(obj),
            POT_CONFUSION => {
                // C: peffect_confusion()
                if self.confusion() {
                    fb.nothing += 1;
                } else if self.hallucination() {
                    self.pline("What a trippy feeling!");
                    fb.unkn += 1;
                } else {
                    self.pline("Huh, What?  Where am I?");
                }
                let n = self.rng.rn1(7, 16 - 8 * bc);
                let n = self.itimeout_plus(CONFUSION, n);
                self.make_confused(n, false);
            }
            POT_GAIN_ABILITY => self.peffect_gain_ability(cursed, blessed, fb),
            POT_SPEED | SPE_HASTE_SELF => self.peffect_speed(obj, fb),
            POT_BLINDNESS => {
                // C: peffect_blindness()
                let p = self.hero.uprops[BLINDED];
                if self.blind() || ((p.intrinsic != 0 || p.extrinsic != 0) && p.blocked != 0) {
                    fb.nothing += 1;
                }
                let n = self.rng.rn1(200, 250 - 125 * bc);
                let n = self.itimeout_plus(BLINDED, n);
                let talk = !self.blind();
                self.make_blinded(n, talk);
            }
            POT_GAIN_LEVEL => self.peffect_gain_level(cursed, blessed, fb),
            POT_HEALING => {
                // C: peffect_healing()
                self.you_feel("better.");
                let n = 8 + self.rng.d(4 + 2 * bc, 4);
                self.healup(n, i32::from(!cursed), blessed, !cursed);
                self.exercise(A_CON, true);
            }
            POT_EXTRA_HEALING => {
                // C: peffect_extra_healing()
                self.you_feel("much better.");
                let n = 16 + self.rng.d(4 + 2 * bc, 8);
                let nxtra = if blessed {
                    5
                } else if !cursed {
                    2
                } else {
                    0
                };
                self.healup(n, nxtra, !cursed, true);
                self.make_hallucinated(0, true, 0);
                self.exercise(A_CON, true);
                self.exercise(A_STR, true);
                if blessed && self.hero.usteed.is_none() {
                    self.heal_legs(0);
                }
            }
            POT_FULL_HEALING => {
                // C: peffect_full_healing()
                self.you_feel("completely healed.");
                self.healup(400, 4 + 4 * bc, !cursed, true);
                if blessed && self.hero.ulevel < self.hero.ulevelmax {
                    self.hero.ulevelmax -= 1;
                    self.pluslvl(false);
                }
                self.make_hallucinated(0, true, 0);
                self.exercise(A_STR, true);
                self.exercise(A_CON, true);
                if blessed || (!cursed && self.hero.usteed.is_none()) {
                    self.heal_legs(0);
                }
            }
            POT_LEVITATION | SPE_LEVITATION => self.peffect_levitation(cursed, blessed, fb),
            POT_GAIN_ENERGY => self.peffect_gain_energy(cursed, blessed),
            POT_OIL => {
                // C: peffect_oil()
                if self.objs.get(obj).lamplit {
                    // C: likes_fire() forms, and burn_away_slime()
                    assert!(
                        !self.upolyd() && self.hero.uprops[SLIMED].intrinsic == 0,
                        "polymorphed or slimed heroes are Phase 9.3"
                    );
                    let face = self.body_part(crate::object_names::FACE);
                    self.you(&format!("burn your {face}."));
                    let vulnerable = !self.has_prop(FIRE_RES) || self.has_prop(COLD_RES);
                    let dmg = self.rng.d(if vulnerable { 4 } else { 2 }, 4);
                    self.losehp(dmg, "quaffing a burning potion of oil");
                } else if cursed {
                    self.pline("This tastes like castor oil.");
                } else {
                    self.pline("That was smooth!");
                }
                self.exercise(A_WIS, false);
            }
            POT_ACID => {
                // C: peffect_acid()
                if self.has_prop(ACID_RES) {
                    let how = if self.hallucination() {
                        "tangy"
                    } else {
                        "sour"
                    };
                    self.pline(&format!("This tastes {how}."));
                } else {
                    let how = if blessed {
                        " a little"
                    } else if cursed {
                        " a lot"
                    } else {
                        " like acid"
                    };
                    self.pline(&format!("This burns{how}!"));
                    let (n, sides) = (1 + i32::from(cursed), if blessed { 4 } else { 8 });
                    let dmg = self.rng.d(n, sides);
                    let dmg = self.maybe_half_phys(dmg);
                    self.losehp(dmg, "potion of acid");
                    self.exercise(A_CON, false);
                }
                if self.hero.uprops[STONED].intrinsic != 0 {
                    self.fix_petrification();
                }
                fb.unkn += 1;
            }
            POT_POLYMORPH => {
                // C: peffect_polymorph()
                let how = if self.hallucination() {
                    "normal"
                } else {
                    "strange"
                };
                self.you_feel(&format!("a little {how}."));
                assert!(self.unchanging(), "polymorphing is Phase 9.3");
            }
            otyp => panic!("What a funny potion! ({otyp})"),
        }
    }

    /// C: potion.c:peffect_restore_ability()
    fn peffect_restore_ability(&mut self, obj: ObjectId, fb: &mut PotionFeedback) {
        fb.unkn += 1;
        let o = self.objs.get(obj);
        let (cursed, blessed, potion) = (o.cursed, o.blessed, o.otyp == POT_RESTORE_ABILITY);
        if cursed {
            self.pline("Ulch!  This makes you feel mediocre!");
            return;
        }
        let how = if !blessed {
            "good"
        } else if self.unfixable_trouble_count(false) != 0 {
            "better"
        } else {
            "great"
        };
        self.pline(&format!("Wow!  This makes you feel {how}!"));
        let mut i = self.rng.rn2(A_MAX as i32) as usize;
        for _ in 0..A_MAX {
            let lim = self.hero.amax.a[i];
            if self.hero.acurr.a[i] < lim {
                self.hero.acurr.a[i] = lim;
                self.hero.aexe.a[i] = self.hero.aexe.a[i].max(0);
                self.disp.botl = true;
                if !blessed {
                    break;
                }
            }
            i = (i + 1) % A_MAX;
        }
        if potion {
            while self.hero.ulevel < self.hero.ulevelmax {
                self.pluslvl(false);
                if !blessed {
                    break;
                }
            }
        }
    }

    /// How many troubles the hero has that restoring ability (or, with
    /// `is_horn`, a unicorn horn) does not help with.
    /// C: apply.c:unfixable_trouble_count()
    pub fn unfixable_trouble_count(&self, is_horn: bool) -> i32 {
        let has = |p: u8| self.has_prop(p);
        // A horn only helps with what is timed.
        let unhelped =
            |p: u8, has: bool| has && (!is_horn || self.hero.uprops[p].intrinsic & !TIMEOUT != 0);
        [
            has(STONED),
            has(SLIMED),
            has(STRANGLED),
            self.hero.atemp.a[A_DEX] < 0 && has(WOUNDED_LEGS),
            self.hero.atemp.a[A_STR] < 0 && self.hero.uhs >= WEAK,
            unhelped(SICK, has(SICK)),
            unhelped(STUNNED, self.stunned()),
            unhelped(CONFUSION, self.confusion()),
            unhelped(HALLUC, self.hallucination()),
            unhelped(VOMITING, has(VOMITING)),
            unhelped(DEAF, self.deaf()),
        ]
        .into_iter()
        .filter(|&t| t)
        .count() as i32
    }

    /// C: potion.c:peffect_hallucination()
    fn peffect_hallucination(&mut self, obj: ObjectId, fb: &mut PotionFeedback) {
        if self.hero.uprops[HALLUC_RES].extrinsic != 0 {
            fb.nothing += 1;
            return;
        }
        if self.hallucination() {
            fb.nothing += 1;
        }
        let o = self.objs.get(obj);
        let (cursed, blessed) = (o.cursed, o.blessed);
        let bc = self.bcsign(obj);
        let n = self.rng.rn1(200, 600 - 300 * bc);
        let n = self.itimeout_plus(HALLUC, n);
        self.make_hallucinated(n, true, 0);
        if (blessed && self.rng.rn2(3) == 0) || (!cursed && self.rng.rn2(6) == 0) {
            panic!("enlightenment() is Phase 9.4");
        }
    }

    /// C: potion.c:peffect_water()
    fn peffect_water(&mut self, obj: ObjectId, fb: &mut PotionFeedback) {
        let o = self.objs.get(obj);
        let (cursed, blessed) = (o.cursed, o.blessed);
        if !blessed && !cursed {
            let water = self.hliquid("water");
            self.pline(&format!("This tastes like {water}."));
            self.hero.uhunger += self.rng.rnd(10);
            self.newuhs(false);
            return;
        }
        fb.unkn += 1;
        assert!(self.hero.ulycn < 0, "lycanthropy is Phase 9.3");
        let align = self.hero.ualign.type_;
        // C also asks whether the hero is undead or a demon.
        if align < 0 {
            if blessed {
                let acid = self.hliquid("acid");
                self.pline(&format!("This burns like {acid}!"));
                self.exercise(A_CON, false);
                let dmg = self.rng.d(2, 6);
                let dmg = self.maybe_half_phys(dmg);
                self.losehp(dmg, "potion of holy water");
            } else {
                self.you_feel("quite proud of yourself.");
                let n = self.rng.d(2, 6);
                self.healup(n, 0, false, false);
                self.exercise(A_CON, true);
            }
        } else if blessed {
            self.you_feel("full of awe.");
            self.make_sick(0, None, true, SICK_ALL);
            self.exercise(A_WIS, true);
            self.exercise(A_CON, true);
        } else {
            if align > 0 {
                let acid = self.hliquid("acid");
                self.pline(&format!("This burns like {acid}!"));
                let dmg = self.rng.d(2, 6);
                let dmg = self.maybe_half_phys(dmg);
                self.losehp(dmg, "potion of unholy water");
            } else {
                self.you_feel("full of dread.");
            }
            self.exercise(A_CON, false);
        }
    }

    /// C: potion.c:peffect_booze()
    fn peffect_booze(&mut self, obj: ObjectId, fb: &mut PotionFeedback) {
        fb.unkn += 1;
        let o = self.objs.get(obj);
        // C `odiluted`
        let (diluted, cursed, blessed) = (o.oeroded != 0, o.cursed, o.blessed);
        let what = if self.hallucination() {
            "dandelion wine"
        } else {
            "liquid fire"
        };
        let watered = if diluted { "watered down " } else { "" };
        self.pline(&format!("Ooph!  This tastes like {watered}{what}!"));
        if !blessed {
            let n = self.rng.d(2 + self.hero.uhs as i32, 8);
            let n = self.itimeout_plus(CONFUSION, n);
            self.make_confused(n, false);
        }
        if !diluted {
            self.healup(1, 0, false, false);
        }
        self.hero.uhunger += 10 * (2 + self.bcsign(obj));
        self.newuhs(false);
        self.exercise(A_WIS, false);
        if cursed {
            self.you("pass out.");
            self.multi = -self.rng.rnd(15);
            self.ml.nomovemsg = Some("You awake with a headache.".to_owned());
        }
    }

    /// C: potion.c:peffect_invisibility()
    fn peffect_invisibility(&mut self, obj: ObjectId, fb: &mut PotionFeedback) {
        let o = self.objs.get(obj);
        let (cursed, blessed) = (o.cursed, o.blessed);
        let blocked = self.hero.uprops[INVIS].blocked != 0;
        if o.oclass == SPBOOK_CLASS
            && blocked
            && let Some(cloak) = self
                .uworn
                .uarmc
                .filter(|&c| self.objs.get(c).otyp == MUMMY_WRAPPING)
        {
            let name = self.yname(cloak);
            self.you_feel(&format!("rather itchy under {name}."));
            return;
        }
        if self.invis() || self.blind() || blocked {
            fb.nothing += 1;
        } else {
            self.self_invis_message();
        }
        let chance = if self.hero.uprops[INVIS].intrinsic != 0 {
            15
        } else {
            30
        };
        if blessed && self.rng.rn2(chance) == 0 {
            self.hero.uprops[INVIS].intrinsic |= FROMOUTSIDE;
        } else {
            let bc = self.bcsign(obj);
            let n = self.rng.d(6 - 3 * bc, 100) + 100;
            self.incr_itimeout(INVIS, i64::from(n));
        }
        self.newsym(self.hero.position.x, self.hero.position.y);
        if cursed {
            self.pline("For some reason, you feel your presence is known.");
            self.aggravate();
            self.hero.uprops[INVIS].intrinsic &= !FROMOUTSIDE;
        }
    }

    /// The hero rouses every monster. C's is only done for nothing to
    /// rouse: the rest is Phase 8.
    /// C: wizard.c:aggravate()
    pub fn aggravate(&mut self) {
        assert!(
            self.level.monlist.is_none(),
            "aggravating monsters is Phase 8"
        );
    }

    /// The fruit's name, or its juice's.
    /// C: objnam.c:fruitname()
    pub fn fruitname(&self, juice: bool) -> String {
        let name = self
            .ffruit
            .iter()
            .find(|f| f.fid == self.context.current_fruit)
            .map_or(&b"slime mold"[..], |f| &f.fname);
        let of = crate::util::strstri(name, b" of ");
        let name = of.map_or(name, |i| &name[i + 4..]);
        let name = crate::object_names::makesingular(name);
        let juice = if juice { " juice" } else { "" };
        format!("{}{juice}", String::from_utf8_lossy(&name))
    }

    /// Of see invisible, and of fruit juice, which tastes like it.
    /// C: potion.c:peffect_see_invisible()
    fn peffect_see_invisible(&mut self, obj: ObjectId, fb: &mut PotionFeedback) {
        // C `Invisible`: invisible even to the hero.
        let msg = self.invis() && !self.see_invisible() && !self.blind();
        let o = self.objs.get(obj);
        let (otyp, diluted, cursed, blessed) = (o.otyp, o.oeroded != 0, o.cursed, o.blessed);
        let p = &self.hero.uprops;
        let permchance = 10
            - if p[INVIS].intrinsic != 0 { 3 } else { 0 }
            - if p[SEE_INVIS].intrinsic != 0 { 6 } else { 0 };
        fb.unkn += 1;
        let hallu = self.hallucination();
        if cursed {
            let how = if hallu { "overripe" } else { "rotten" };
            self.pline(&format!("Yecch!  This tastes {how}."));
        } else {
            let re = if diluted { "reconstituted " } else { "" };
            let fruit = self.fruitname(true);
            self.pline(&if hallu {
                format!("This tastes like 10% real {re}{fruit} all-natural beverage.")
            } else {
                format!("This tastes like {re}{fruit}.")
            });
        }
        if otyp == POT_FRUIT_JUICE {
            self.hero.uhunger += if diluted { 5 } else { 10 } * (2 + self.bcsign(obj));
            self.newuhs(false);
            return;
        }
        if !cursed {
            self.make_blinded(0, true);
        }
        if blessed && self.rng.rn2(permchance) == 0 {
            self.hero.uprops[SEE_INVIS].intrinsic |= FROMOUTSIDE;
        } else {
            let n = self.rng.rn1(100, 750);
            self.incr_itimeout(SEE_INVIS, i64::from(n));
        }
        self.set_mimic_blocking();
        self.see_monsters();
        self.newsym(self.hero.position.x, self.hero.position.y);
        if msg && !self.blind() {
            self.you("can see through yourself, but you are visible!");
            fb.unkn -= 1;
        }
    }

    /// C: potion.c:peffect_paralysis()
    fn peffect_paralysis(&mut self, bc: i32) {
        if self.hero.uprops[FREE_ACTION].extrinsic != 0 {
            self.you("stiffen momentarily.");
            return;
        }
        let uz = self.hero.level;
        if self.levitation()
            || self.topology.is_named(uz, "air")
            || self.topology.is_named(uz, "water")
        {
            self.you("are motionlessly suspended.");
        } else if self.hero.usteed.is_some() {
            self.you("are frozen in place!");
        } else {
            let feet = crate::item_actions::plural(self.body_part(crate::object_names::FOOT));
            let floor = self.surface(self.hero.position.x, self.hero.position.y);
            self.your(&format!("{feet} are frozen to the {floor}!"));
        }
        let n = self.rng.rn1(10, 25 - 12 * bc);
        self.nomul(-n);
        self.ml.multi_reason = Some("frozen by a potion".to_owned());
        self.ml.nomovemsg = Some("You can move again.".to_owned());
        self.exercise(A_DEX, false);
    }

    /// C: potion.c:peffect_sickness()
    fn peffect_sickness(&mut self, obj: ObjectId) {
        let o = self.objs.get(obj);
        // C `fromsink`
        let (blessed, cursed, fromsink) = (o.blessed, o.cursed, o.corpsenm != 0);
        self.pline("Yecch!  This stuff tastes like poison.");
        let healer = self.urole.mnum == PM_HEALER;
        let resists = self.has_prop(POISON_RES);
        if blessed {
            let juice = self.fruitname(true);
            self.pline(&format!("(But in fact it was mildly stale {juice}.)"));
            if !healer {
                self.losehp(1, "mildly contaminated potion");
            }
        } else {
            if resists {
                let juice = self.fruitname(true);
                self.pline(&format!(
                    "(But in fact it was biologically contaminated {juice}.)"
                ));
            }
            if healer {
                self.pline("Fortunately, you have been immunized.");
            } else {
                let typ = self.rng.rn2(A_MAX as i32) as usize;
                let contaminant = format!(
                    "{}contaminated {}",
                    if resists { "mildly " } else { "" },
                    if fromsink { "tap water" } else { "potion" }
                );
                if self.hero.uprops[FIXED_ABIL].extrinsic == 0 {
                    self.poisontell(typ, false);
                    let loss = if resists { 1 } else { self.rng.rn1(4, 3) };
                    self.adjattrib(typ, -loss, 1);
                }
                let dmg = if resists {
                    1 + self.rng.rn2(2)
                } else {
                    self.rng.rnd(10) + 5 * i32::from(cursed)
                };
                self.losehp(dmg, &contaminant);
                self.exercise(A_CON, false);
            }
        }
        if self.hallucination() {
            self.you("are shocked back to your senses!");
            self.make_hallucinated(0, false, 0);
        }
    }

    /// C: potion.c:peffect_gain_ability()
    fn peffect_gain_ability(&mut self, cursed: bool, blessed: bool, fb: &mut PotionFeedback) {
        if cursed {
            self.pline("Ulch!  That potion tasted foul!");
            fb.unkn += 1;
        } else if self.hero.uprops[FIXED_ABIL].extrinsic != 0 {
            fb.nothing += 1;
        } else {
            // Blessed, all of them; otherwise one that can go up.
            for ii in 0..A_MAX {
                let i = if blessed {
                    ii
                } else {
                    self.rng.rn2(A_MAX as i32) as usize
                };
                let msgflg = if blessed || ii == A_MAX - 1 { 0 } else { -1 };
                if self.adjattrib(i, 1, msgflg) && !blessed {
                    break;
                }
            }
        }
    }

    /// C: potion.c:peffect_speed()
    fn peffect_speed(&mut self, obj: ObjectId, fb: &mut PotionFeedback) {
        let o = self.objs.get(obj);
        let (is_potion, cursed) = (o.otyp == POT_SPEED, o.cursed);
        if is_potion && self.has_prop(WOUNDED_LEGS) && !cursed && self.hero.usteed.is_none() {
            self.heal_legs(0);
            fb.unkn += 1;
            return;
        }
        let bc = self.bcsign(obj);
        let n = self.rng.rn1(10, 100 + 60 * bc);
        self.speed_up(i64::from(n));
        if is_potion && !cursed && self.hero.uprops[FAST].intrinsic & INTRINSIC == 0 {
            self.your("quickness feels very natural.");
            self.hero.uprops[FAST].intrinsic |= FROMOUTSIDE;
        }
    }

    /// The hero gets faster for `duration` turns.
    /// C: potion.c:speed_up()
    pub fn speed_up(&mut self, duration: i64) {
        if self.very_fast() {
            let legs = crate::item_actions::plural(self.body_part(crate::object_names::LEG));
            self.your(&format!("{legs} get new energy."));
        } else {
            let much = if self.fast() { "" } else { "much " };
            self.you(&format!("are suddenly moving {much}faster."));
        }
        self.exercise(A_DEX, true);
        self.incr_itimeout(FAST, duration);
    }

    /// C: potion.c:peffect_gain_level()
    fn peffect_gain_level(&mut self, cursed: bool, blessed: bool, fb: &mut PotionFeedback) {
        if !cursed {
            self.pluslvl(false);
            if blessed {
                self.hero.uexp = self.rndexp(true);
            }
            return;
        }
        fb.unkn += 1;
        let uz = self.hero.level;
        let on_lvl_1 = self.topology.ledger_no(uz) == 1;
        assert!(
            !(on_lvl_1 && self.hero.uhave.amulet),
            "rising to the endgame is Phase 10.5"
        );
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        if on_lvl_1 || !self.can_rise_up() {
            self.you("have an uneasy feeling.");
            return;
        }
        let newlevel = self.topology.get_level(uz, self.topology.depth(uz) - 1);
        if newlevel == uz {
            self.pline("It tasted bad.");
            return;
        }
        let ceiling = self.ceiling(x, y);
        self.you(&format!("rise up, through the {ceiling}!"));
        self.goto_level(newlevel, false, false, false);
    }

    /// Whether the hero could go up through the ceiling.
    /// C: dungeon.c:Can_rise_up()
    pub fn can_rise_up(&self) -> bool {
        let uz = self.hero.level;
        // C: the Wizard's Tower (Phase 10).
        if self.topology.in_endgame(uz) || self.topology.in_sokoban(uz) {
            return false;
        }
        // C: stairway_find_special_dir()
        let way_out = || {
            let mut stairs = self.level.stairs.iter();
            stairs.any(|s| s.destination.dungeon != uz.dungeon && s.up)
        };
        uz.level > 1
            || (self.topology.dungeon(uz).entry_level == 1
                && self.topology.ledger_no(uz) != 1
                && way_out())
    }

    /// What is above (`x`, `y`).
    /// C: dungeon.c:ceiling()
    pub fn ceiling(&self, x: i16, y: i16) -> &'static str {
        let typ = self.terrain_at(x, y);
        let uz = self.hero.level;
        if !self.level.in_rooms(x, y, Some(RoomKind::Vault)).is_empty() {
            "vault's ceiling"
        } else if !self.level.in_rooms(x, y, Some(RoomKind::Temple)).is_empty() {
            "temple's ceiling"
        } else if !self.level.in_rooms(x, y, Some(RoomKind::Shop)).is_empty() {
            "shop's ceiling"
        } else if self.topology.is_named(uz, "water") {
            "water above"
        } else if typ == Terrain::Air || typ == Terrain::Cloud {
            "sky"
        } else if self.topology.is_named(uz, "fire") {
            "flames above"
        } else if self.topology.in_quest(uz) {
            "expanse above"
        } else if self.underwater() {
            "water's surface"
        } else if (typ >= Terrain::Room && !self.topology.is_named(uz, "earth"))
            || typ.is_wall()
            || typ == Terrain::Door
            || typ == Terrain::SecretDoor
        {
            "ceiling"
        } else {
            "rock cavern"
        }
    }

    /// C: potion.c:peffect_levitation()
    fn peffect_levitation(&mut self, cursed: bool, blessed: bool, fb: &mut PotionFeedback) {
        let blocked = self.hero.uprops[LEVITATION].blocked != 0;
        if !self.levitation() && !blocked {
            self.set_itimeout(LEVITATION, 1);
            self.float_up();
        } else {
            fb.nothing += 1;
        }
        if cursed {
            let (x, y) = (self.hero.position.x, self.hero.position.y);
            self.hero.uprops[LEVITATION].intrinsic &= !I_SPECIAL;
            let upstairs = self
                .stairway_at(x, y)
                .is_some_and(|s| self.level.stairs[s].up);
            if blocked {
            } else if upstairs {
                self.doup();
                fb.nothing = 0;
            } else if !self.topology.in_endgame(self.hero.level)
                || self.topology.is_named(self.hero.level, "earth")
            {
                let sides = match self.uworn.uarmh {
                    None => 10,
                    Some(h) if !self.hard_helmet(Some(h)) => 6,
                    Some(_) => 3,
                };
                let dmg = self.rng.rnd(sides);
                let head = self.body_part(crate::object_names::HEAD);
                let ceiling = self.ceiling(x, y);
                self.you(&format!("hit your {head} on the {ceiling}."));
                let dmg = self.maybe_half_phys(dmg);
                self.losehp(dmg, "colliding with the ceiling");
                fb.nothing = 0;
            }
        } else if blessed {
            let n = self.rng.rn1(50, 250);
            self.incr_itimeout(LEVITATION, i64::from(n));
            self.hero.uprops[LEVITATION].intrinsic |= I_SPECIAL;
        } else {
            let n = self.rng.rn1(140, 10);
            self.incr_itimeout(LEVITATION, i64::from(n));
        }
        let here = self.terrain_at(self.hero.position.x, self.hero.position.y);
        if self.levitation() && here == Terrain::Sink {
            self.spoteffects(false);
        }
        self.float_vs_flight();
    }

    /// C: potion.c:peffect_gain_energy()
    fn peffect_gain_energy(&mut self, cursed: bool, blessed: bool) {
        if cursed {
            self.you_feel("lackluster.");
        } else {
            self.pline("Magical energies course through your body.");
        }
        let dice = if blessed {
            3
        } else if !cursed {
            2
        } else {
            1
        };
        let mut num = self.rng.d(dice, 6);
        if cursed {
            num = -num;
        }
        let h = &mut self.hero;
        h.uenmax = (h.uenmax + num).max(0);
        h.uenpeak = h.uenpeak.max(h.uenmax);
        h.uen = (h.uen + 3 * num).min(h.uenmax).max(0);
        self.disp.botl = true;
        self.exercise(A_WIS, true);
    }

    /// Heals the hero of `nhp` hit points, adding `nxtra` to the most
    /// they can have if that is too many.
    /// C: potion.c:healup()
    pub fn healup(&mut self, nhp: i32, nxtra: i32, curesick: bool, cureblind: bool) {
        if nhp != 0 {
            assert!(!self.upolyd(), "a form's hit points are Phase 9.3");
            let h = &mut self.hero;
            h.uhp += nhp;
            if h.uhp > h.uhpmax {
                h.uhpmax += nxtra;
                h.uhp = h.uhpmax;
                h.uhppeak = h.uhppeak.max(h.uhpmax);
            }
        }
        if cureblind {
            self.hero.ucreamed = 0;
            self.make_blinded(0, true);
            self.make_deaf(0, true);
        }
        if curesick {
            self.make_vomiting(0, true);
            self.make_sick(0, None, true, SICK_ALL);
        }
        self.disp.botl = true;
    }

    /// The hero uses up `obj` to no effect, saying `txt`.
    /// C: potion.c:strange_feeling()
    pub fn strange_feeling(&mut self, obj: Option<ObjectId>, txt: Option<&str>) {
        match txt.filter(|_| !self.flags.beginner) {
            Some(txt) => self.pline(txt),
            None => {
                let how = if self.hallucination() {
                    "normal"
                } else {
                    "strange"
                };
                self.you(&format!(
                    "have a {how} feeling for a moment, then it passes."
                ));
            }
        }
        let Some(obj) = obj else { return };
        if self.objs.get(obj).dknown {
            self.trycall(obj);
        }
        self.useup(obj);
    }

    /// The hero breathes the vapors of potion `obj`.
    /// C: potion.c:potionbreathe()
    pub fn potionbreathe(&mut self, obj: ObjectId) {
        let o = self.objs.get(obj);
        let already_in_use = o.in_use;
        let (otyp, cursed, blessed) = (o.otyp, o.cursed, o.blessed);
        self.objs.get_mut(obj).in_use = true;
        let mut known = false;
        let free_action = self.hero.uprops[FREE_ACTION].extrinsic != 0;
        // A wet towel over the face keeps them out.
        let towel = self.uworn.ublindf.is_some_and(|b| {
            let b = self.objs.get(b);
            b.otyp == TOWEL && b.spe > 0
        });
        match otyp {
            _ if towel => self.pline("Some vapor passes harmlessly around you."),
            POT_RESTORE_ABILITY | POT_GAIN_ABILITY => {
                if cursed {
                    self.pline("Ulch!  That potion smells terrible!");
                } else {
                    let mut i = self.rng.rn2(A_MAX as i32) as usize;
                    for _ in 0..A_MAX {
                        if self.hero.acurr.a[i] < self.hero.amax.a[i] {
                            self.hero.acurr.a[i] += 1;
                            self.disp.botl = true;
                            if !blessed {
                                break;
                            }
                        }
                        i = (i + 1) % A_MAX;
                    }
                }
            }
            POT_HEALING | POT_EXTRA_HEALING | POT_FULL_HEALING => {
                let n = match otyp {
                    POT_FULL_HEALING => 3,
                    POT_EXTRA_HEALING => 2,
                    _ => 1,
                };
                if self.hero.uhp < self.hero.uhpmax {
                    self.hero.uhp = (self.hero.uhp + n).min(self.hero.uhpmax);
                    self.disp.botl = true;
                }
                if blessed || otyp == POT_FULL_HEALING || (otyp == POT_EXTRA_HEALING && !cursed) {
                    let talk = self.hero.ucreamed == 0;
                    self.make_blinded(0, talk);
                    self.make_deaf(0, true);
                }
                self.exercise(A_CON, true);
            }
            POT_SICKNESS => {
                if self.urole.mnum != PM_HEALER {
                    self.hero.uhp = (self.hero.uhp - 5).max(1);
                    self.disp.botl = true;
                    self.exercise(A_CON, false);
                }
            }
            POT_HALLUCINATION => self.you("have a momentary vision."),
            POT_CONFUSION | POT_BOOZE => {
                if !self.confusion() {
                    self.you_feel("somewhat dizzy.");
                }
                let n = self.rng.rnd(5);
                let n = self.itimeout_plus(CONFUSION, n);
                self.make_confused(n, false);
            }
            POT_INVISIBILITY => {
                if !self.blind() && !self.invis() {
                    known = true;
                    let how = if self.see_invisible() {
                        "could see right through yourself"
                    } else {
                        "couldn't see yourself"
                    };
                    self.pline(&format!("For an instant you {how}!"));
                }
            }
            POT_PARALYSIS | POT_SLEEPING => {
                known = true;
                let sleep = otyp == POT_SLEEPING;
                if !free_action && !(sleep && self.has_prop(SLEEP_RES)) {
                    if sleep {
                        self.you_feel("rather tired.");
                    } else {
                        self.pline("Something seems to be holding you.");
                    }
                    let n = self.rng.rnd(5);
                    self.nomul(-n);
                    self.ml.multi_reason = Some(
                        if sleep {
                            "sleeping off a magical draught"
                        } else {
                            "frozen by a potion"
                        }
                        .to_owned(),
                    );
                    self.ml.nomovemsg = Some("You can move again.".to_owned());
                    self.exercise(A_DEX, false);
                } else {
                    self.you(if sleep {
                        "yawn."
                    } else {
                        "stiffen momentarily."
                    });
                }
            }
            POT_SPEED => {
                if !self.fast() {
                    self.your("knees seem more flexible now.");
                }
                let n = self.rng.rnd(5);
                self.incr_itimeout(FAST, i64::from(n));
                self.exercise(A_DEX, true);
            }
            POT_BLINDNESS => {
                if !self.blind() && !self.unaware() {
                    known = true;
                    self.pline("It suddenly gets dark.");
                }
                let n = self.rng.rnd(5);
                let n = self.itimeout_plus(BLINDED, n);
                self.make_blinded(n, false);
                if !self.blind() && !self.unaware() {
                    self.your("vision quickly clears.");
                }
            }
            POT_WATER => assert!(self.hero.ulycn < 0, "lycanthropy is Phase 9.3"),
            POT_ACID | POT_POLYMORPH => self.exercise(A_CON, false),
            _ => {}
        }
        if !already_in_use {
            self.objs.get_mut(obj).in_use = false;
        }
        if self.objs.get(obj).dknown {
            if known {
                self.makeknown(otyp);
            } else {
                self.trycall(obj);
            }
        }
    }
}

// Dipping. Into fountains, sinks and pools is Phase 9.1.
impl Game {
    /// The `#dip` command.
    /// C: potion.c:dodip()
    pub fn dodip(&mut self) -> i32 {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let here = self.terrain_at(x, y);
        let at_pool = self.is_pool(x, y);
        let into = match here {
            Terrain::Fountain => "fountain",
            Terrain::Sink => "sink",
            _ if at_pool => "pool",
            _ => "",
        };
        let at_here = !self.iflags.menu_requested && !into.is_empty();
        let what_ok = if at_here { dip_hands_ok } else { dip_ok };
        let Some(chosen) = self.getobj("dip", what_ok, false, true) else {
            return ECMD_CANCEL;
        };
        if let Chosen::Object(obj) = chosen
            && self.refuse_inaccessible(obj, "dip")
        {
            return ECMD_OK;
        }
        self.ml.getobj_else = false;
        let (name, short) = match chosen {
            Chosen::Hands => {
                let hands = crate::item_actions::plural(self.body_part(crate::object_names::HAND));
                (format!("your {hands}"), "them")
            }
            Chosen::Object(obj) => {
                // What fits in the longest prompt there could be.
                const LIMIT: usize = 50;
                let name = self.short_oname(obj, Game::doname, Some(Game::thesimpleoname), LIMIT);
                let many = self.is_plural(obj) || self.pair_of(obj);
                (name, if many { "them" } else { "it" })
            }
        };
        let name = if self.flags.verbose {
            name
        } else {
            short.to_owned()
        };
        if at_here && self.can_reach_floor(false) {
            let into = if into == "pool" {
                self.waterbody_name(x, y)
            } else {
                into.to_owned()
            };
            if self.y_n(&format!("Dip {name} into the {into}?")) == b'y' {
                panic!("dipping into a {into} is Phase 9.1");
            }
            self.ml.getobj_else = true;
        }
        let potion = self.getobj(&format!("dip {name} into"), drink_ok, false, false);
        self.ml.getobj_else = false;
        match potion {
            Some(Chosen::Object(potion)) => self.potion_dip(chosen, potion),
            _ => ECMD_CANCEL,
        }
    }

    /// Dips something into a potion picked from the inventory menu.
    /// C: potion.c:dip_into()
    pub fn dip_into(&mut self) -> i32 {
        self.ml.getobj_else = false;
        let Some(Chosen::Object(potion)) = self.getobj("dip", drink_ok, false, false) else {
            return ECMD_CANCEL;
        };
        let one_of = if self.is_plural(potion) {
            "one of "
        } else {
            ""
        };
        let name = self.thesimpleoname(potion);
        let word = format!("dip into {one_of}{name}");
        let Some(chosen) = self.getobj(&word, dip_ok, false, true) else {
            return ECMD_CANCEL;
        };
        if let Chosen::Object(obj) = chosen
            && self.refuse_inaccessible(obj, "dip")
        {
            return ECMD_OK;
        }
        self.potion_dip(chosen, potion)
    }

    /// Whether worn `obj` is covered by something else worn, saying that
    /// keeps the hero from doing `verb` to it.
    /// C: do_wear.c:inaccessible_equipment()
    pub fn refuse_inaccessible(&mut self, obj: ObjectId, verb: &str) -> bool {
        if !self.inaccessible_equipment(obj, false) {
            return false;
        }
        let w = &self.uworn;
        let (uarm, uarmc, uarmg) = (w.uarm, w.uarmc, w.uarmg);
        let cover = if w.uarm == Some(obj) {
            self.yname(uarmc.expect("a cloak"))
        } else if w.uarmu == Some(obj) {
            match (uarmc, uarm) {
                (Some(cloak), Some(suit)) => {
                    let cloak = self.yname(cloak);
                    format!("{cloak} and {}", self.xname(suit))
                }
                (cloak, suit) => self.yname(cloak.or(suit).expect("a cover")),
            }
        } else {
            self.yname(uarmg.expect("gloves"))
        };
        let name = self.yname(obj);
        self.you(&format!("need to take off {cover} to {verb} {name}."));
        true
    }

    /// The hero names the potion if it is not known, and uses it up.
    /// C: potion.c:poof()
    fn poof(&mut self, potion: ObjectId) {
        if self.objs.get(potion).dknown {
            self.trycall(potion);
        }
        self.useup(potion);
    }

    /// Dips `dipped` into potion `potion`.
    /// C: potion.c:potion_dip()
    fn potion_dip(&mut self, dipped: Chosen, potion: ObjectId) -> i32 {
        if dipped == Chosen::Object(potion) && self.objs.get(potion).quan == 1 {
            self.pline("That is a potion bottle, not a Klein bottle!");
            return ECMD_OK;
        }
        let Chosen::Object(obj) = dipped else {
            let hand = self.body_part(crate::object_names::HAND);
            self.you(&format!(
                "can't fit your {hand} into the mouth of the bottle!"
            ));
            return ECMD_OK;
        };
        self.objs.get_mut(obj).pickup_prev = false;
        self.objs.get_mut(potion).in_use = true;
        let p = self.objs.get(potion);
        let (ptyp, pquan, pdknown, pcursed) = (p.otyp, p.quan, p.dknown, p.cursed);
        let pdiluted = p.oeroded != 0;
        let o = self.objs.get(obj);
        let (otyp, oclass) = (o.otyp, o.oclass);
        if ptyp == POT_WATER {
            let glows = self.yobjnam2(obj, Some("glow"));
            if self.h2opotion_dip(potion, obj, &glows) {
                self.poof(potion);
                return ECMD_TIME;
            }
        } else if otyp == POT_POLYMORPH || ptyp == POT_POLYMORPH {
            return self.dip_polymorph(obj, potion);
        } else if oclass == POTION_CLASS && otyp != ptyp {
            self.mix_potions(obj, potion);
            return ECMD_TIME;
        }
        if ptyp == POT_ACID && otyp == CORPSE && self.objs.get(obj).corpsenm == i32::from(PM_LICHEN)
        {
            let name = self.cxname(obj);
            let name = self.the_upper(&name);
            let turn = self.otense(obj, "turn");
            let color = if self.blind() {
                "wrinkled"
            } else {
                self.hcolor(Some(if pdiluted { "orange" } else { "red" }))
            };
            self.pline(&format!("{name} {turn} {color} around the edges."));
            self.objs.get_mut(potion).in_use = false;
            if pdknown {
                self.trycall(potion);
            }
            return ECMD_TIME;
        }
        if ptyp == POT_WATER && otyp == TOWEL {
            self.pline_the("towel soaks it up!");
            self.poof(potion);
            return ECMD_TIME;
        }
        if self.is_poisonable(obj) {
            // C `opoisoned`
            let poisoned = self.objs.get(obj).otrapped;
            if ptyp == POT_SICKNESS && !poisoned {
                let name = self.xname(potion);
                let buf = if pquan > 1 {
                    format!("One of {}", self.the(&name))
                } else {
                    self.the_upper(&name)
                };
                let name = self.xname(obj);
                let name = self.the(&name);
                self.pline(&format!("{buf} forms a coating on {name}."));
                self.objs.get_mut(obj).otrapped = true;
                self.poof(potion);
                return ECMD_TIME;
            }
            // C: permapoisoned(), an artifact (Phase 9.3).
            if poisoned && matches!(ptyp, POT_HEALING | POT_EXTRA_HEALING | POT_FULL_HEALING) {
                let name = self.xname(obj);
                let name = self.the(&name);
                self.pline(&format!("A coating wears off {name}."));
                self.objs.get_mut(obj).otrapped = false;
                self.poof(potion);
                return ECMD_TIME;
            }
        }
        if ptyp == POT_ACID
            && self.erode_obj(obj, None, ErosionType::Corrode, EF_GREASE) != ErosionOutcome::Nothing
        {
            self.poof(potion);
            return ECMD_TIME;
        }
        let weapon = oclass == WEAPON_CLASS || self.is_weptool(obj);
        if ptyp == POT_OIL && (weapon || pcursed || self.objs.get(potion).lamplit) {
            let mut wisx = false;
            let o = self.objs.get(obj);
            let (rust, corrosion) = (o.oeroded, o.oeroded2);
            if self.objs.get(potion).lamplit {
                panic!("dipping into burning oil (explode()) is Phase 9.2");
            } else if pcursed {
                let what = self.fingers_or_gloves(true);
                self.pline_the(&format!("potion spills and covers your {what} with oil."));
                let n = self.itimeout_of(GLIB) + i64::from(self.rng.d(2, 10));
                self.make_glib(n);
            } else if (!self.is_rustprone(obj) && !self.is_corrodeable(obj))
                || self.is_ammo(obj)
                || (rust == 0 && corrosion == 0)
            {
                let name = self.yname2(obj);
                self.pline(&if self.blind() {
                    format!("{name} {} oily.", self.otense(obj, "feel"))
                } else {
                    format!("{name} {} with an oily sheen.", self.otense(obj, "gleam"))
                });
            } else {
                let name = self.yname2(obj);
                let are = self.otense(obj, if self.blind() { "feel" } else { "are" });
                let what = match (rust, corrosion) {
                    (1.., 1..) => "corroded and rusty",
                    (1.., _) => "rusty",
                    _ => "corroded",
                };
                self.pline(&format!("{name} {are} less {what}."));
                let o = self.objs.get_mut(obj);
                o.oeroded = rust.saturating_sub(1);
                o.oeroded2 = corrosion.saturating_sub(1);
                wisx = true;
            }
            self.exercise(A_WIS, wisx);
            if pdknown {
                self.makeknown(ptyp);
            }
            self.useup(potion);
            return ECMD_TIME;
        }
        if (otyp == OIL_LAMP || otyp == MAGIC_LAMP) && ptyp == POT_OIL {
            self.fill_lamp(obj, potion);
            return ECMD_TIME;
        }
        self.objs.get_mut(potion).in_use = false;
        if (otyp == UNICORN_HORN || otyp == AMETHYST)
            && let mixture = self.mixtype(obj, potion)
            && mixture != STRANGE_OBJECT
        {
            self.neutralize_potion(obj, potion, mixture);
            return ECMD_TIME;
        }
        self.pline("Interesting...");
        ECMD_TIME
    }

    /// Dips `obj` in potion `potion`, one of which is of polymorph.
    /// C: potion.c:potion_dip()
    fn dip_polymorph(&mut self, obj: ObjectId, potion: ObjectId) -> i32 {
        let otyp = self.objs.get(obj).otyp;
        let other = if otyp == POT_POLYMORPH { potion } else { obj };
        if self.obj_unpolyable(other) {
            self.pline("Nothing happens.");
            self.objs.get_mut(potion).in_use = false;
            return ECMD_TIME;
        }
        self.hero.uconduct.polypiles += 1;
        match self.poly_obj(obj, STRANGE_OBJECT) {
            None => self.makeknown(POT_POLYMORPH),
            Some(new) if self.objs.get(new).otyp != otyp => {
                self.makeknown(POT_POLYMORPH);
                self.useup(potion);
                self.prinv("", new, 0);
            }
            Some(_) => {
                self.pline("Nothing seems to happen.");
                self.poof(potion);
            }
        }
        ECMD_TIME
    }

    /// Fills lamp `obj` from potion of oil `potion`.
    /// C: potion.c:potion_dip()
    fn fill_lamp(&mut self, obj: ObjectId, potion: ObjectId) {
        let p = self.objs.get(potion);
        let (page, pdiluted, pdknown) = (p.age, p.oeroded != 0, p.dknown);
        let plit = p.lamplit;
        let o = self.objs.get_mut(obj);
        assert!(!o.lamplit && !plit, "explode() is Phase 8.3");
        if o.otyp == MAGIC_LAMP && o.spe == 0 {
            o.otyp = OIL_LAMP;
            o.age = 0;
        }
        if o.age > 1000 {
            let name = self.yname2(obj);
            let are = self.otense(obj, "are");
            self.pline(&format!("{name} {are} full."));
            self.objs.get_mut(potion).in_use = false;
        } else {
            let name = self.yname(obj);
            self.you(&format!("fill {name} with oil."));
            let o = self.objs.get_mut(obj);
            o.age = (o.age + if pdiluted { 3 } else { 4 } * page / 2).min(1500);
            self.useup(potion);
            self.exercise(A_WIS, true);
        }
        if pdknown {
            self.makeknown(POT_OIL);
        }
        self.objs.get_mut(obj).spe = 1;
        self.update_inventory();
    }

    /// Neutralizes a potion of `potion` into a `mixture` with `obj`, a
    /// unicorn horn or an amethyst.
    /// C: potion.c:potion_dip()
    fn neutralize_potion(&mut self, obj: ObjectId, potion: ObjectId, mixture: i16) {
        let p = self.objs.get(potion);
        let (old_otyp, old_dknown, many) = (p.otyp, p.dknown, p.quan > 1);
        let mut oldbuf = String::new();
        if old_dknown {
            let descr = self.objects.description(old_otyp as usize);
            oldbuf = format!("{} ", self.hcolor(descr));
        }
        let single = if many {
            self.splitobj(potion, 1)
        } else {
            potion
        };
        let cursed = self.objs.get(obj).cursed;
        let s = self.objs.get_mut(single);
        s.otyp = mixture;
        s.blessed = false;
        if mixture == POT_WATER {
            s.cursed = false;
            s.oeroded = 0;
        } else {
            s.cursed = cursed;
        }
        s.bknown = false;
        s.dknown = false;
        if !self.blind() {
            if !self.hallucination() {
                self.observe_object(single);
            }
            let how = if mixture == POT_WATER && self.objs.get(single).dknown {
                "clears".to_owned()
            } else {
                let descr = self.objects.description(mixture as usize);
                format!("turns {}", self.hcolor(descr))
            };
            let dipped = if many { " that you dipped into" } else { "" };
            self.pline_the(&format!("{oldbuf}potion{dipped} {how}."));
            if old_dknown
                && !self.objects.classes[old_otyp as usize].name_known
                && self.objects.uname[old_otyp as usize].is_none()
            {
                self.docall_type(old_otyp);
            }
        }
        let name = self.doname(single);
        self.hold_potion(single, &format!("You juggle and drop {name}!"));
    }

    /// Dips potions `obj` into potion `potion`.
    /// C: potion.c:potion_dip()
    fn mix_potions(&mut self, obj: ObjectId, potion: ObjectId) {
        let mut obj = obj;
        let o = self.objs.get(obj);
        let (quan, diluted, otyp) = (o.quan, o.oeroded != 0, o.otyp);
        let mut amt = quan as i32;
        let mixture = self.mixtype(obj, potion);
        let is_magic = |g: &Game, t: i16| g.objects.classes[t as usize].magic;
        let magic = if mixture != STRANGE_OBJECT {
            is_magic(self, mixture)
        } else {
            is_magic(self, otyp) || is_magic(self, self.objs.get(potion).otyp)
        };
        let mut what = "The".to_owned();
        let most = if diluted {
            2
        } else if magic {
            3
        } else {
            7
        };
        if amt > most {
            amt = if diluted {
                2
            } else if magic {
                self.rng.rnd(amt.min(8) - 2) + 2
            } else {
                self.rng.rnd(amt - 6) + 6
            };
            if i64::from(amt) < quan {
                obj = self.splitobj(obj, i64::from(amt));
                what = format!("{} of the", self.objs.get(obj).quan);
            }
        }
        // C evaluates these arguments before it prints any of them.
        let names = self.simpleonames(obj);
        let mix = self.otense(obj, "mix");
        let one_of = if self.objs.get(potion).quan > 1 {
            "one of "
        } else {
            ""
        };
        let into = self.thesimpleoname(potion);
        self.pline(&format!("{what} {names} {mix} with {one_of}{into}..."));
        self.useup(potion);
        let dmg = amt + self.rng.rnd(9);
        if self.dip_potion_explosion(obj, dmg) {
            return;
        }
        let unseen = self.blind() || self.hallucination();
        let o = self.objs.get_mut(obj);
        o.blessed = false;
        o.cursed = false;
        o.bknown = false;
        if unseen {
            o.dknown = false;
        }
        if mixture != STRANGE_OBJECT {
            o.otyp = mixture;
        } else {
            match if diluted { 1 } else { self.rng.rnd(8) } {
                1 => self.objs.get_mut(obj).otyp = POT_WATER,
                2 | 3 => self.objs.get_mut(obj).otyp = POT_SICKNESS,
                4 => {
                    let other = self.mkobj(POTION_CLASS, false);
                    let newtyp = self.objs.get(other).otyp;
                    self.objs.get_mut(obj).otyp = newtyp;
                    // C: fixup_oil()
                    if newtyp == POT_OIL {
                        let age = self.objs.get(other).age;
                        self.objs.get_mut(obj).age = age;
                    }
                    self.obfree(other, None);
                }
                _ => {
                    self.useupall(obj);
                    let glows = if self.blind() {
                        ""
                    } else {
                        "glows brightly and "
                    };
                    self.pline_the(&format!("mixture {glows}evaporates."));
                    return;
                }
            }
        }
        let otyp = self.objs.get(obj).otyp;
        self.objs.get_mut(obj).oeroded = u8::from(otyp != POT_WATER);
        if otyp == POT_WATER && !self.hallucination() {
            let clears = if self.blind() { "" } else { ", then clears" };
            self.pline_the(&format!("mixture bubbles{clears}."));
        } else if !self.blind() {
            let descr = self.objects.description(otyp as usize);
            let color = self.hcolor(descr);
            self.pline_the(&format!("mixture looks {color}."));
        }
        self.freeinv(obj);
        let name = self.doname(obj);
        self.hold_potion(obj, &format!("You drop {name}!"));
    }

    /// Whether mixing potions `obj` makes them explode.
    /// C: potion.c:dip_potion_explosion()
    fn dip_potion_explosion(&mut self, obj: ObjectId, dmg: i32) -> bool {
        let o = self.objs.get(obj);
        let smock = self
            .uworn
            .uarmc
            .is_some_and(|c| self.objs.get(c).otyp == ALCHEMY_SMOCK);
        if !(o.cursed
            || o.otyp == POT_ACID
            || (o.otyp == POT_OIL && o.lamplit)
            || self.rng.rn2(if smock { 30 } else { 10 }) == 0)
        {
            return false;
        }
        self.objs.get_mut(obj).in_use = true;
        let boom = if self.deaf() { "" } else { "BOOM!  " };
        self.pline(&format!("{boom}They explode!"));
        // C: wake_nearto()
        self.wake_nearby();
        self.exercise(A_STR, false);
        self.potionbreathe(obj);
        self.useupall(obj);
        self.losehp(dmg, "alchemic blast");
        true
    }

    /// Puts potion `obj` in the inventory, saying `drop_msg` if it will
    /// not go.
    /// C: potion.c:hold_potion()
    fn hold_potion(&mut self, obj: ObjectId, drop_msg: &str) {
        let cap = self.near_capacity();
        let save = self.flags.pickup_burden;
        self.flags.pickup_burden = save.max(cap);
        // C's obj_extract_self(), which unlike freeinv() does nothing
        // else about what is carried.
        self.obj_extract_self(obj);
        self.hold_another_object(obj, Some(drop_msg), None);
        self.flags.pickup_burden = save;
        self.update_inventory();
    }

    /// Dips `obj` into potion of water `potion`: whether it did anything.
    /// C: potion.c:H2Opotion_dip()
    fn h2opotion_dip(&mut self, potion: ObjectId, obj: ObjectId, objphrase: &str) -> bool {
        let p = self.objs.get(potion);
        let (blessed, cursed, known) = (p.blessed, p.cursed, p.bknown && p.dknown);
        let o = self.objs.get(obj);
        let blindf = self.hero.uprops[BLINDED];
        let useeit = !self.blind()
            || (self.uworn.ublindf == Some(obj)
                && blindf.extrinsic != 0
                && (blindf.intrinsic == 0 || blindf.blocked != 0));
        let (func, color, aura): (fn(&mut Game, ObjectId), &'static str, bool) =
            match (blessed, cursed) {
                (true, _) if o.cursed => (Game::uncurse, "amber", false),
                (true, _) if !o.blessed => (Game::bless, "light blue", true),
                (_, true) if o.blessed => (Game::unbless, "brown", false),
                (_, true) if !o.cursed => (Game::curse, "black", true),
                (false, false) => {
                    self.ml.mentioned_water = false;
                    let damaged = self.carried(obj)
                        && self.water_damage(obj, true) != ErosionOutcome::Nothing;
                    if self.ml.mentioned_water {
                        self.makeknown(POT_WATER);
                    }
                    return damaged;
                }
                _ => return false,
            };
        if useeit {
            let color = self.hcolor(Some(color));
            self.pline(&if aura {
                format!("{objphrase} with {} aura.", an(color))
            } else {
                format!("{objphrase} {color}.")
            });
            self.objs.get_mut(obj).bknown = !self.hallucination();
        } else if !known {
            self.objs.get_mut(obj).bknown = false;
        }
        func(self, obj);
        true
    }

    /// What dipping `o1` into potion `o2` makes, or `STRANGE_OBJECT`.
    /// C: potion.c:mixtype()
    fn mixtype(&mut self, o1: ObjectId, o2: ObjectId) -> i16 {
        let (a, b) = (self.objs.get(o1), self.objs.get(o2));
        let (mut o1typ, mut o2typ) = (a.otyp, b.otyp);
        if a.oclass == POTION_CLASS
            && matches!(
                o2typ,
                POT_GAIN_LEVEL
                    | POT_GAIN_ENERGY
                    | POT_HEALING
                    | POT_EXTRA_HEALING
                    | POT_FULL_HEALING
                    | POT_ENLIGHTENMENT
                    | POT_FRUIT_JUICE
            )
        {
            std::mem::swap(&mut o1typ, &mut o2typ);
        }
        match (o1typ, o2typ) {
            (POT_HEALING, POT_SPEED | POT_GAIN_LEVEL | POT_GAIN_ENERGY) => POT_EXTRA_HEALING,
            (POT_EXTRA_HEALING, POT_GAIN_LEVEL | POT_GAIN_ENERGY) => POT_FULL_HEALING,
            (POT_FULL_HEALING, POT_GAIN_LEVEL | POT_GAIN_ENERGY) => POT_GAIN_ABILITY,
            (POT_HEALING | POT_EXTRA_HEALING | POT_FULL_HEALING | UNICORN_HORN, POT_SICKNESS) => {
                POT_FRUIT_JUICE
            }
            (
                POT_HEALING | POT_EXTRA_HEALING | POT_FULL_HEALING | UNICORN_HORN,
                POT_HALLUCINATION | POT_BLINDNESS | POT_CONFUSION,
            ) => POT_WATER,
            (AMETHYST, POT_BOOZE) => POT_FRUIT_JUICE,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_CONFUSION) => {
                if self.rng.rn2(3) != 0 {
                    POT_BOOZE
                } else {
                    POT_ENLIGHTENMENT
                }
            }
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_HEALING) => POT_EXTRA_HEALING,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_EXTRA_HEALING) => POT_FULL_HEALING,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_FULL_HEALING) => POT_GAIN_ABILITY,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_FRUIT_JUICE) => POT_SEE_INVISIBLE,
            (POT_GAIN_LEVEL | POT_GAIN_ENERGY, POT_BOOZE) => POT_HALLUCINATION,
            (POT_FRUIT_JUICE, POT_SICKNESS) => POT_SICKNESS,
            (POT_FRUIT_JUICE, POT_ENLIGHTENMENT | POT_SPEED) => POT_BOOZE,
            (POT_FRUIT_JUICE, POT_GAIN_LEVEL | POT_GAIN_ENERGY) => POT_SEE_INVISIBLE,
            (POT_ENLIGHTENMENT, POT_LEVITATION) if self.rng.rn2(3) != 0 => POT_GAIN_LEVEL,
            (POT_ENLIGHTENMENT, POT_FRUIT_JUICE) => POT_BOOZE,
            (POT_ENLIGHTENMENT, POT_BOOZE) => POT_CONFUSION,
            _ => STRANGE_OBJECT,
        }
    }
}
