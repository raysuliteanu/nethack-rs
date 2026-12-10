//! Potions (`potion.c`): what troubles the hero's senses, for how long,
//! and (Phase 7.4.2) drinking.

use crate::attrib::TIMEOUT;
use crate::game::Game;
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
            assert!(!permanent, "strange_feeling() is Phase 7.4.3");
            if g.uworn.ublindf.is_some() {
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
        if self.glib() != (xtime != 0) {
            self.disp.botl = true;
        }
        self.set_itimeout(GLIB, xtime);
        if self.uworn.uarmg.is_some() {
            self.update_inventory();
        }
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
    /// C: do_name.c:bogusmon()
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
            panic!("bogusmon() is Phase 8");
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
