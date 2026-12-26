// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from write.c and spell.c. The Git history
// records each change and its date.
//
// Copyright (c) Michael Allison 2024.
// Copyright (c) M. Stephenson 1988
// NetHack may be freely redistributed.  See license for details.

//! Writing with a magic marker (`write.c`).
//! C: write.c

use crate::action::engrave::wipeout_text;
use crate::command::CommandResult;
use crate::game::{Catalog, Game, ObjectId};
use crate::hero::new_hero::KEEN;
use crate::object::inventory::{Chosen, ObjectSuitability};
use nethack_data::rng::GameRng;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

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
    /// Writes with magic marker `pen`.
    /// C: write.c:dowrite()
    /// C: spell.c:known_spell()
    /// C: write.c:new_book_description()
    pub(super) fn write_command(&mut self, pen: ObjectId) -> CommandResult {
        if self.catalog.monster_types[self.hero.current_species.index()].has_no_hands() {
            self.you("need hands to be able to write!");
            return CommandResult::OK;
        }
        if self.hero.glib() {
            let name = self.the_object_with_verb(pen, Some("slip"));
            let fingers = self.fingers_or_gloves(false);
            self.print_message(&format!("{name} from your {fingers}."));
            self.drop_carried(pen);
            return CommandResult::TIME;
        }
        let Some(Chosen::Object(paper)) = self.get_object("write on", write_ok, false, false)
        else {
            return CommandResult::CANCEL;
        };
        let p = self.objects.get(paper);
        let (pen_type, description_known) = (p.kind, p.description_known);
        let book = p.class == SPBOOK_CLASS;
        let type_word = if pen_type == SPE_NOVEL {
            "book"
        } else if book {
            "spellbook"
        } else {
            "scroll"
        };
        if self.hero.blind() {
            if !description_known {
                self.you(&format!(
                    "don't know whether that {type_word} is blank or not."
                ));
                return CommandResult::OK;
            } else if book {
                let name = self.simple_object_names(pen);
                self.print_message(&format!("Your {name} can't create braille text."));
                return CommandResult::OK;
            }
        }
        self.observe_object(paper);
        if pen_type != SCR_BLANK_PAPER && pen_type != SPE_BLANK_PAPER {
            self.print_message(&format!("That {type_word} is not blank!"));
            self.exercise(A_WIS, false);
            return CommandResult::TIME;
        }
        self.make_known(SCR_BLANK_PAPER);
        let query = format!("What type of {type_word} do you want to write?");
        let answer = self.ask_line(&query);
        let name = nethack_data::support::util::collapse_spaces(answer.as_bytes());
        let name = String::from_utf8_lossy(&name).into_owned();
        if name.is_empty() || name.starts_with('\x1b') {
            return CommandResult::TIME;
        }
        let mut scroll_name = strip_prefix_ignore_case(&name, "scroll ");
        if scroll_name.len() == name.len() {
            scroll_name = strip_prefix_ignore_case(scroll_name, "spellbook ");
        }
        let scroll_name = strip_prefix_ignore_case(scroll_name, "of ");
        let mut scroll_name = scroll_name.to_owned();
        if let Some(i) = nethack_data::support::util::find_substring_ignore_case(
            scroll_name.as_bytes(),
            b" armour",
        ) {
            scroll_name.replace_range(i..i + 7, " armor");
        }
        let class = if book { SPBOOK_CLASS } else { SCROLL_CLASS };
        let Some((object_type, by_description)) =
            self.catalog
                .type_to_write(&mut self.rng, class, &scroll_name)
        else {
            self.there(&format!("is no such {type_word}!"));
            return CommandResult::TIME;
        };
        match object_type {
            SCR_BLANK_PAPER | SPE_BLANK_PAPER => {
                self.you_cant("write that!");
                self.print_message("It's obscene!");
                return CommandResult::TIME;
            }
            SPE_NOVEL => {
                let fan_fiction = self.rng.below(3) == 0;
                let tear_up = self.rng.below(3) == 0;
                let hallucinating = self.hero.hallucination();
                if fan_fiction {
                    let start = if tear_up { "" } else { "start to " };
                    let what = if hallucinating { "awesome" } else { "lame" };
                    self.you(&format!("{start}produce really {what} fan-fiction."));
                } else {
                    let verb = if tear_up { "try" } else { "prepare" };
                    let have = if hallucinating {
                        "have too much"
                    } else {
                        "lack"
                    };
                    self.you(&format!(
                        "{verb} to write the Great Yendorian Novel, but {have} inspiration."
                    ));
                }
                if tear_up {
                    self.you("tear it up.");
                    self.use_up(paper);
                } else {
                    self.you("give up on the idea.");
                }
                return CommandResult::TIME;
            }
            SPE_BOOK_OF_THE_DEAD => {
                self.print_message("No mere dungeon adventurer could write that.");
                return CommandResult::TIME;
            }
            _ if by_description
                && book
                && !self.catalog.object_types.types[object_type.index()].name_known =>
            {
                self.print_message("Unfortunately you don't have enough information to go on.");
                return CommandResult::TIME;
            }
            _ => {}
        }
        let what = crate::object::names::grammar::an(type_word);
        self.becomes_literate(&format!("writing {what}"));
        let new_object = self.make_object(object_type, false, false);
        let buc_known = self.objects.get(paper).buc_known && self.objects.get(pen).buc_known;
        self.objects.get_mut(new_object).buc_known = buc_known;
        // The shopkeeper imposes a flat rate per use, not based on actual
        // charges used.
        self.charge_for_use(pen, false);
        let base_cost = self.catalog.writing_cost(object_type).unwrap_or_else(|| {
            self.impossible("You can't write such a weird scroll!");
            1000
        });
        let ink = i32::from(self.objects.get(pen).special);
        if ink < base_cost / 2 {
            self.your("marker is too dry to write that!");
            self.delete_object(new_object, None);
            return CommandResult::TIME;
        }
        let actual_cost = self.rng.range(base_cost / 2, base_cost / 2);
        let curse_value = self.objects.blessing_sign(pen) + self.objects.blessing_sign(paper);
        self.exercise(A_WIS, true);
        if ink < actual_cost {
            self.objects.get_mut(pen).special = 0;
            self.your("marker dries out!");
            if book {
                self.print_message_the("spellbook is left unfinished and your writing fades.");
                self.update_inventory();
            } else {
                self.print_message_the("scroll is now useless and disappears!");
                self.use_up(paper);
            }
            self.delete_object(new_object, None);
            return CommandResult::TIME;
        }
        self.objects.get_mut(pen).special -= actual_cost as i8;
        let object_class = self.catalog.object_types.types[object_type.index()];
        let know = self
            .hero_extras
            .spell_index(object_type)
            .filter(|_| book)
            .map_or(0, |i| self.hero_extras.spellbook[i].retention);
        let fresh = know > KEEN / 10;
        if !object_class.name_known
            && !(by_description && self.catalog.object_types.encountered[object_type.index()])
            && !fresh
        {
            let easy = (self.hero_extras.role.species == PM_WIZARD && !book) || know > 0;
            let luck = self.luck();
            if self.rng.luck_adjusted(if easy { 5 } else { 15 }, luck) != 0 {
                let how = if by_description {
                    "fail"
                } else {
                    "don't know how"
                };
                self.you(&format!("{how} to write that."));
                if book {
                    self.you(
                        "write in your best handwriting:  \"My Diary\", but it quickly fades.",
                    );
                    self.update_inventory();
                } else {
                    let text = if by_description {
                        let description =
                            self.catalog.object_types.description(object_type.index());
                        let mut text = description.unwrap_or_default().as_bytes().to_vec();
                        let count = (6 + MAXULEV as i32 - self.hero.experience_level) / 6;
                        wipeout_text(&mut self.rng, &mut text, count, 0);
                        String::from_utf8_lossy(&text).into_owned()
                    } else {
                        format!("{} was here!", self.hero_extras.player_name)
                    };
                    self.you(&format!("write \"{text}\" and the scroll disappears."));
                    self.use_up(paper);
                }
                self.delete_object(new_object, None);
                return CommandResult::TIME;
            }
        }
        let luck = self.luck();
        if self.hero.blind() && self.rng.luck_adjusted(3, luck) != 0 {
            self.you("fail to write the scroll correctly and it disappears.");
            self.use_up(paper);
            self.delete_object(new_object, None);
            return CommandResult::TIME;
        }
        self.use_up(paper);
        if book {
            let description = self
                .catalog
                .object_types
                .description(object_type.index())
                .unwrap_or_default();
            let into = if matches!(description, "parchment" | "vellum" | "cloth") {
                "into "
            } else {
                ""
            };
            self.print_message_the(&format!(
                "spellbook warps strangely, then turns {into}{description}."
            ));
        }
        let o = self.objects.get_mut(new_object);
        o.blessed = curse_value > 0;
        o.cursed = curse_value < 0;
        if object_type == SCR_MAIL {
            o.special = 2;
        }
        o.description_known = false;
        if self.catalog.object_types.types[object_type.index()].name_known || by_description {
            self.observe_object(new_object);
        }
        let name = self.the_object_with_verb(new_object, Some("slip"));
        self.hold_another_object(
            new_object,
            Some(&format!("Oops!  {name} out of your grasp!")),
            None,
        );
        CommandResult::TIME
    }
}

impl Catalog {
    /// The ink writing scroll or book type `object_type` takes, if it has a
    /// cost: only a damaged file lets the hero call a scroll without a
    /// name something, and write that.
    /// C: write.c:cost()
    fn writing_cost(&self, object_type: ObjectTypeId) -> Option<i32> {
        let object_class = &self.object_types.types[object_type.index()];
        if object_class.class == SPBOOK_CLASS {
            return Some(10 * i32::from(object_class.spell_level()));
        }
        let cost = match object_type {
            SCR_MAIL => 2,
            SCR_LIGHT | SCR_GOLD_DETECTION | SCR_FOOD_DETECTION | SCR_MAGIC_MAPPING
            | SCR_AMNESIA | SCR_FIRE | SCR_EARTH => 8,
            SCR_DESTROY_ARMOR | SCR_CREATE_MONSTER | SCR_PUNISHMENT => 10,
            SCR_CONFUSE_MONSTER => 12,
            SCR_IDENTIFY => 14,
            SCR_ENCHANT_ARMOR | SCR_REMOVE_CURSE | SCR_ENCHANT_WEAPON | SCR_CHARGING => 16,
            SCR_SCARE_MONSTER | SCR_STINKING_CLOUD | SCR_TAMING | SCR_TELEPORTATION => 20,
            SCR_GENOCIDE => 30,
            _ => return None,
        };
        Some(cost)
    }

    /// The type of `class` the player means by `name`, and whether that
    /// is by its description or the name the player gave it.
    /// C: write.c:dowrite()
    fn type_to_write(
        &self,
        rng: &mut GameRng,
        class: i8,
        name: &str,
    ) -> Option<(ObjectTypeId, bool)> {
        let first = self.object_types.bases[class as usize] as usize;
        let last = self.object_types.bases[class as usize + 1] as usize;
        let mut deferred = None;
        let mut by_description = false;
        for i in first..last {
            let object_class = self.object_types.types[i];
            let Some(real_name) = object_class.name else {
                continue;
            };
            if same(real_name, name) {
                if object_class.name_known || class == SPBOOK_CLASS {
                    return Some((ObjectTypeId(i as i16), false));
                }
                // There may be something the player calls that.
                deferred = Some(i);
                break;
            }
            let description = self.object_types.description(i);
            if description.is_some_and(|d| same(d, name)) {
                return Some((ObjectTypeId(i as i16), true));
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
                if rng.below(chance) == 0 {
                    deferred = Some(i);
                    by_description = true;
                }
            }
        }
        deferred.map(|i| (ObjectTypeId(i as i16), by_description))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's cost() in write.c: ten charges a level for a spellbook, and a
    /// fixed number for each scroll; blank paper, for which C complains
    /// and charges 1000, has none.
    #[test]
    fn writing_costs_ink_by_type() {
        let catalog = Catalog::default();
        for (kind, cost) in [
            (SPE_FORCE_BOLT, Some(10)),
            (SPE_FINGER_OF_DEATH, Some(70)),
            (SPE_BLANK_PAPER, Some(0)),
            (SPE_BOOK_OF_THE_DEAD, Some(70)),
            (SCR_MAIL, Some(2)),
            (SCR_LIGHT, Some(8)),
            (SCR_EARTH, Some(8)),
            (SCR_AMNESIA, Some(8)),
            (SCR_DESTROY_ARMOR, Some(10)),
            (SCR_PUNISHMENT, Some(10)),
            (SCR_CONFUSE_MONSTER, Some(12)),
            (SCR_IDENTIFY, Some(14)),
            (SCR_ENCHANT_WEAPON, Some(16)),
            (SCR_CHARGING, Some(16)),
            (SCR_TELEPORTATION, Some(20)),
            (SCR_TAMING, Some(20)),
            (SCR_GENOCIDE, Some(30)),
            (SCR_BLANK_PAPER, None),
        ] {
            assert_eq!(catalog.writing_cost(kind), cost, "{kind:?}");
        }
    }
}
