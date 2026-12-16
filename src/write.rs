//! Writing with a magic marker (`write.c`).
//! C: write.c

use crate::command::{ECMD_CANCEL, ECMD_OK, ECMD_TIME};
use crate::game::{Game, ObjectId};
use crate::inventory::{Chosen, ObjectSuitability};
use crate::new_hero::KEEN;
use crate::tables::ids::*;

/// C: write.c:write_ok()
fn write_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(o) = object.map(|o| game.objects.get(o)) else {
        return ObjectSuitability::Exclude;
    };
    if o.class != SCROLL_CLASS && o.class != SPBOOK_CLASS {
        ObjectSuitability::Exclude
    } else if o.kind == SCR_BLANK_PAPER || o.kind == SPE_BLANK_PAPER {
        ObjectSuitability::Suggest
    } else {
        ObjectSuitability::Downplay
    }
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn strip_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> &'a str {
    match s.get(..prefix.len()) {
        Some(p) if same(p, prefix) => &s[prefix.len()..],
        _ => s,
    }
}

impl Game {
    /// The ink writing scroll or book type `object_type` takes.
    /// C: write.c:cost()
    fn writing_cost(&self, object_type: i16) -> i32 {
        let ocl = &self.object_types.types[object_type as usize];
        if ocl.class == SPBOOK_CLASS {
            return 10 * i32::from(ocl.spell_level());
        }
        match object_type {
            SCR_MAIL => 2,
            SCR_LIGHT | SCR_GOLD_DETECTION | SCR_FOOD_DETECTION | SCR_MAGIC_MAPPING
            | SCR_AMNESIA | SCR_FIRE | SCR_EARTH => 8,
            SCR_DESTROY_ARMOR | SCR_CREATE_MONSTER | SCR_PUNISHMENT => 10,
            SCR_CONFUSE_MONSTER => 12,
            SCR_IDENTIFY => 14,
            SCR_ENCHANT_ARMOR | SCR_REMOVE_CURSE | SCR_ENCHANT_WEAPON | SCR_CHARGING => 16,
            SCR_SCARE_MONSTER | SCR_STINKING_CLOUD | SCR_TAMING | SCR_TELEPORTATION => 20,
            SCR_GENOCIDE => 30,
            _ => panic!("You can't write such a weird scroll!"),
        }
    }

    /// The type of `class` the player means by `name`, and whether that
    /// is by its description or the name the player gave it.
    /// C: write.c:dowrite()
    fn type_to_write(&mut self, class: i8, name: &str) -> Option<(i16, bool)> {
        let first = self.object_types.bases[class as usize] as usize;
        let last = self.object_types.bases[class as usize + 1] as usize;
        let mut deferred = None;
        let mut by_descr = false;
        for i in first..last {
            let ocl = self.object_types.types[i];
            let Some(real_name) = ocl.name else { continue };
            if same(real_name, name) {
                if ocl.name_known || class == SPBOOK_CLASS {
                    return Some((i as i16, false));
                }
                // There may be something the player calls that.
                deferred = Some(i);
                break;
            }
            let descr = self.object_types.description(i);
            if descr.is_some_and(|d| same(d, name)) {
                return Some((i as i16, true));
            }
        }
        let real = deferred.is_some();
        let mut chance = 0;
        for i in first..last {
            let called = self.object_types.called_names[i]
                .as_deref()
                .is_some_and(|u| same(u, name));
            if called && !(real && self.object_types.types[i].name_known) {
                chance += 1;
                if self.rng.below(chance) == 0 {
                    deferred = Some(i);
                    by_descr = true;
                }
            }
        }
        deferred.map(|i| (i as i16, by_descr))
    }

    /// Writes with magic marker `pen`.
    /// C: write.c:dowrite()
    /// C: spell.c:known_spell()
    /// C: write.c:new_book_description()
    pub fn write_command(&mut self, pen: ObjectId) -> i32 {
        if self.monster_types[self.hero.current_species as usize].has_no_hands() {
            self.you("need hands to be able to write!");
            return ECMD_OK;
        }
        if self.glib() {
            let name = self.the_object_with_verb(pen, Some("slip"));
            let fingers = self.fingers_or_gloves(false);
            self.print_message(&format!("{name} from your {fingers}."));
            self.drop_carried(pen);
            return ECMD_TIME;
        }
        let Some(Chosen::Object(paper)) = self.get_object("write on", write_ok, false, false)
        else {
            return ECMD_CANCEL;
        };
        let p = self.objects.get(paper);
        let (ptyp, dknown) = (p.kind, p.description_known);
        let book = p.class == SPBOOK_CLASS;
        let typeword = if ptyp == SPE_NOVEL {
            "book"
        } else if book {
            "spellbook"
        } else {
            "scroll"
        };
        if self.blind() {
            if !dknown {
                self.you(&format!(
                    "don't know whether that {typeword} is blank or not."
                ));
                return ECMD_OK;
            } else if book {
                let name = self.simple_object_names(pen);
                self.print_message(&format!("Your {name} can't create braille text."));
                return ECMD_OK;
            }
        }
        self.observe_object(paper);
        if ptyp != SCR_BLANK_PAPER && ptyp != SPE_BLANK_PAPER {
            self.print_message(&format!("That {typeword} is not blank!"));
            self.exercise(A_WIS, false);
            return ECMD_TIME;
        }
        self.make_known(SCR_BLANK_PAPER);
        let query = format!("What type of {typeword} do you want to write?");
        let answer = self.ask_line(&query);
        let name = crate::util::collapse_spaces(answer.as_bytes());
        let name = String::from_utf8_lossy(&name).into_owned();
        if name.is_empty() || name.starts_with('\x1b') {
            return ECMD_TIME;
        }
        let mut nm = strip_prefix_ignore_case(&name, "scroll ");
        if nm.len() == name.len() {
            nm = strip_prefix_ignore_case(nm, "spellbook ");
        }
        let nm = strip_prefix_ignore_case(nm, "of ");
        let mut nm = nm.to_owned();
        if let Some(i) = crate::util::find_substring_ignore_case(nm.as_bytes(), b" armour") {
            nm.replace_range(i..i + 7, " armor");
        }
        let class = if book { SPBOOK_CLASS } else { SCROLL_CLASS };
        let Some((object_type, by_descr)) = self.type_to_write(class, &nm) else {
            self.there(&format!("is no such {typeword}!"));
            return ECMD_TIME;
        };
        match object_type {
            SCR_BLANK_PAPER | SPE_BLANK_PAPER => {
                self.you_cant("write that!");
                self.print_message("It's obscene!");
                return ECMD_TIME;
            }
            SPE_NOVEL => {
                let fanfic = self.rng.below(3) == 0;
                let tearup = self.rng.below(3) == 0;
                let hallu = self.hallucination();
                if fanfic {
                    let start = if tearup { "" } else { "start to " };
                    let what = if hallu { "awesome" } else { "lame" };
                    self.you(&format!("{start}produce really {what} fan-fiction."));
                } else {
                    let verb = if tearup { "try" } else { "prepare" };
                    let have = if hallu { "have too much" } else { "lack" };
                    self.you(&format!(
                        "{verb} to write the Great Yendorian Novel, but {have} inspiration."
                    ));
                }
                if tearup {
                    self.you("tear it up.");
                    self.use_up(paper);
                } else {
                    self.you("give up on the idea.");
                }
                return ECMD_TIME;
            }
            SPE_BOOK_OF_THE_DEAD => {
                self.print_message("No mere dungeon adventurer could write that.");
                return ECMD_TIME;
            }
            _ if by_descr && book && !self.object_types.types[object_type as usize].name_known => {
                self.print_message("Unfortunately you don't have enough information to go on.");
                return ECMD_TIME;
            }
            _ => {}
        }
        self.hero.conduct.literate += 1;
        let new_obj = self.make_object(object_type, false, false);
        let bknown = self.objects.get(paper).buc_known && self.objects.get(pen).buc_known;
        self.objects.get_mut(new_obj).buc_known = bknown;
        // The shopkeeper imposes a flat rate per use, not based on actual
        // charges used.
        self.charge_for_use(pen, false);
        let basecost = self.writing_cost(object_type);
        let ink = i32::from(self.objects.get(pen).special);
        if ink < basecost / 2 {
            self.your("marker is too dry to write that!");
            self.delete_object(new_obj, None);
            return ECMD_TIME;
        }
        let actualcost = self.rng.range(basecost / 2, basecost / 2);
        let curseval = self.blessing_sign(pen) + self.blessing_sign(paper);
        self.exercise(A_WIS, true);
        if ink < actualcost {
            self.objects.get_mut(pen).special = 0;
            self.your("marker dries out!");
            if book {
                self.print_message_the("spellbook is left unfinished and your writing fades.");
                self.update_inventory();
            } else {
                self.print_message_the("scroll is now useless and disappears!");
                self.use_up(paper);
            }
            self.delete_object(new_obj, None);
            return ECMD_TIME;
        }
        self.objects.get_mut(pen).special -= actualcost as i8;
        let ocl = self.object_types.types[object_type as usize];
        let know = self
            .spell_index(object_type)
            .filter(|_| book)
            .map_or(0, |i| self.spellbook[i].retention);
        let fresh = know > KEEN / 10;
        if !ocl.name_known
            && !(by_descr && self.object_types.encountered[object_type as usize])
            && !fresh
        {
            let easy = (self.role.species == PM_WIZARD && !book) || know > 0;
            let luck = self.luck();
            if self.rng.luck_adjusted(if easy { 5 } else { 15 }, luck) != 0 {
                let how = if by_descr { "fail" } else { "don't know how" };
                self.you(&format!("{how} to write that."));
                if book {
                    self.you(
                        "write in your best handwriting:  \"My Diary\", but it quickly fades.",
                    );
                    self.update_inventory();
                } else {
                    let text = if by_descr {
                        let descr = self.object_types.description(object_type as usize);
                        let mut text = descr.unwrap_or_default().as_bytes().to_vec();
                        let count = (6 + MAXULEV as i32 - self.hero.experience_level) / 6;
                        self.wipeout_text(&mut text, count, 0);
                        String::from_utf8_lossy(&text).into_owned()
                    } else {
                        format!("{} was here!", self.player_name)
                    };
                    self.you(&format!("write \"{text}\" and the scroll disappears."));
                    self.use_up(paper);
                }
                self.delete_object(new_obj, None);
                return ECMD_TIME;
            }
        }
        let luck = self.luck();
        if self.blind() && self.rng.luck_adjusted(3, luck) != 0 {
            self.you("fail to write the scroll correctly and it disappears.");
            self.use_up(paper);
            self.delete_object(new_obj, None);
            return ECMD_TIME;
        }
        self.use_up(paper);
        if book {
            let descr = self
                .object_types
                .description(object_type as usize)
                .unwrap_or_default();
            let into = if matches!(descr, "parchment" | "vellum" | "cloth") {
                "into "
            } else {
                ""
            };
            self.print_message_the(&format!(
                "spellbook warps strangely, then turns {into}{descr}."
            ));
        }
        let o = self.objects.get_mut(new_obj);
        o.blessed = curseval > 0;
        o.cursed = curseval < 0;
        if object_type == SCR_MAIL {
            o.special = 2;
        }
        o.description_known = false;
        if self.object_types.types[object_type as usize].name_known || by_descr {
            self.observe_object(new_obj);
        }
        let name = self.the_object_with_verb(new_obj, Some("slip"));
        self.hold_another_object(
            new_obj,
            Some(&format!("Oops!  {name} out of your grasp!")),
            None,
        );
        ECMD_TIME
    }
}
