//! Hunger (`eat.c`): the hero getting hungrier each turn and the hunger
//! states. Eating itself is Phase 7.4.2.

use crate::game::Game;
use crate::tables::ids::*;

impl Game {
    /// The hero's nutrition drops: each turn, more with regeneration,
    /// hunger, conflict, a heavy load, rings and amulets.
    /// C: eat.c:gethungry()
    pub fn gethungry(&mut self) {
        if self.hero.uinvulnerable || self.iflags.debug_hunger {
            return;
        }
        let ptr = &self.monsters[self.hero.umonnum as usize];
        let eats = ptr.carnivorous() || ptr.herbivorous() || ptr.metallivorous();
        // A slow metabolic rate while asleep.
        if (!self.unaware() || self.rng.rn2(10) == 0) && eats && !self.slow_digestion() {
            self.hero.uhunger -= 1;
        }
        // 5.0: a random trigger instead of (moves % 20).
        let accessorytime = self.rng.rn2(20);
        let otyp = |g: &Self, o: Option<crate::game::ObjectId>| o.map(|o| g.objs.get(o).otyp);
        if accessorytime % 2 != 0 {
            // Regeneration uses up food, unless due to an artifact.
            let regen = self.hero.uprops[REGENERATION];
            if regen.intrinsic & !FROMFORM != 0 || regen.extrinsic & !(W_ARTI | W_WEP) != 0 {
                self.hero.uhunger -= 1;
            }
            if self.near_capacity() > crate::hack::SLT_ENCUMBER {
                self.hero.uhunger -= 1;
            }
        } else {
            if self.hunger() {
                self.hero.uhunger -= 1;
            }
            let conflict = self.hero.uprops[CONFLICT];
            if conflict.intrinsic != 0 || conflict.extrinsic & !W_ARTI != 0 {
                self.hero.uhunger -= 1;
            }
            let (uleft, uright) = (self.uworn.uleft, self.uworn.uright);
            match accessorytime {
                0 => {
                    if self.slow_digestion()
                        && otyp(self, uright) != Some(RIN_SLOW_DIGESTION)
                        && otyp(self, uleft) != Some(RIN_SLOW_DIGESTION)
                    {
                        self.hero.uhunger -= 1;
                    }
                }
                4 => {
                    if let Some(l) = uleft {
                        let ring = self.objs.get(l);
                        let eprot = self.hero.uprops[PROTECTION].extrinsic;
                        if ring.otyp != MEAT_RING
                            && (ring.spe != 0
                                || !self.objects.classes[ring.otyp as usize].charged
                                || (ring.otyp == RIN_PROTECTION
                                    && (eprot & !W_RINGL == 0
                                        || (eprot & !W_RINGL == W_RINGR
                                            && uright.is_some_and(|r| {
                                                let r = self.objs.get(r);
                                                r.otyp == RIN_PROTECTION && r.spe == 0
                                            })))))
                        {
                            self.hero.uhunger -= 1;
                        }
                    }
                }
                8 => {
                    if self
                        .uworn
                        .uamul
                        .is_some_and(|a| self.objs.get(a).otyp != FAKE_AMULET_OF_YENDOR)
                    {
                        self.hero.uhunger -= 1;
                    }
                }
                12 => {
                    if let Some(r) = uright {
                        let ring = self.objs.get(r);
                        let eprot = self.hero.uprops[PROTECTION].extrinsic;
                        if ring.otyp != MEAT_RING
                            && (ring.spe != 0
                                || !self.objects.classes[ring.otyp as usize].charged
                                || (ring.otyp == RIN_PROTECTION && eprot & !W_RINGR == 0))
                        {
                            self.hero.uhunger -= 1;
                        }
                    }
                }
                16 if self.hero.uhave.amulet => self.hero.uhunger -= 1,
                _ => {}
            }
        }
        self.newuhs(true);
    }

    /// Updates the hunger state from the nutrition, with its messages;
    /// `incr` is true when getting hungrier.
    /// C: eat.c:newuhs()
    pub fn newuhs(&mut self, incr: bool) {
        let h = self.hero.uhunger;
        let newhs = if h > 1000 {
            SATIATED
        } else if h > 150 {
            NOT_HUNGRY
        } else if h > 50 {
            HUNGRY
        } else if h > 0 {
            WEAK
        } else {
            FAINTING
        };
        // Eating (Phase 7.4.2) saves the first state of a meal here.
        assert!(!self.ml.force_save_hs, "eating is Phase 7.4.2");
        if let Some(save_hs) = self.ml.save_hs.take() {
            self.hero.uhs = save_hs;
        }
        assert!(newhs != FAINTING, "fainting from hunger is Phase 7.4.2");
        if newhs != self.hero.uhs {
            if newhs >= WEAK && self.hero.uhs < WEAK {
                // Overrides Fixed_abil; the status line waits for the
                // message.
                self.hero.atemp.a[A_STR] = -1;
            } else if newhs < WEAK && self.hero.uhs >= WEAK {
                self.hero.atemp.a[A_STR] = 0;
            }
            let occupied = self.ml.occupation.is_some();
            match newhs {
                HUNGRY => {
                    if self.hallucination() {
                        self.you(if !incr {
                            "now have a lesser case of the munchies."
                        } else {
                            "are getting the munchies."
                        });
                    } else {
                        let what = if !incr {
                            "only feel hungry now"
                        } else if self.hero.uhunger < 145 {
                            "feel hungry"
                        } else {
                            "are beginning to feel hungry"
                        };
                        self.you(&format!("{what}."));
                    }
                    // Eating and opening tins are Phase 7.4.2.
                    if incr && occupied {
                        self.stop_occupation();
                    }
                    self.end_running(true);
                }
                WEAK => {
                    let role = self.urole.mnum;
                    if self.hallucination() {
                        self.pline(if !incr {
                            "You still have the munchies."
                        } else {
                            "The munchies are interfering with your motor capabilities."
                        });
                    } else if incr
                        && (role == PM_WIZARD || self.urace.mnum == PM_ELF || role == PM_VALKYRIE)
                    {
                        let who = if role == PM_WIZARD || role == PM_VALKYRIE {
                            self.urole.name.male.unwrap_or_default()
                        } else {
                            "Elf"
                        };
                        self.pline(&format!("{who} needs food, badly!"));
                    } else {
                        let what = if !incr {
                            "are still"
                        } else if self.hero.uhunger < 45 {
                            "feel"
                        } else {
                            "are beginning to feel"
                        };
                        self.you(&format!("{what} weak."));
                    }
                    if incr && occupied {
                        self.stop_occupation();
                    }
                    self.end_running(true);
                }
                _ => {}
            }
            self.hero.uhs = newhs;
            self.disp.botl = true;
            self.bot();
            let hp = if self.upolyd() {
                self.hero.mh
            } else {
                self.hero.uhp
            };
            assert!(hp >= 1, "dying of hunger is Phase 10.6");
        }
    }

    /// Marks an interrupted meal to be reset.
    /// C: eat.c:reset_eat()
    pub fn reset_eat(&mut self) {
        let v = &mut self.context.victual;
        if v.eating && !v.doreset {
            v.doreset = true;
        }
    }

    /// Finishes a meal that was all but eaten when it is interrupted;
    /// true if it did. Eating is Phase 7.4.2, so no meal is under way.
    /// C: eat.c:maybe_finished_meal()
    pub fn maybe_finished_meal(&mut self, _stopping: bool) -> bool {
        false
    }
}
