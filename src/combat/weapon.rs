// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from weapon.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! The hero's skills (`weapon.c`).
//! C: weapon.c

use crate::command::ECMD_OK;
use crate::game::Game;
use crate::interface::window::{WindowId, WindowKind};
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, PICK_NONE, PICK_ONE,
};
use crate::object::names::grammar::plural_suffix;
use crate::tables::ids::*;

/// The skills' names, but for bare-handed combat.
/// C macro: weapon.c:P_NAME()
const SKILL_NAMES: [&str; P_NUM_SKILLS as usize] = [
    "no skill",
    "dagger",
    "knife",
    "axe",
    "pick-axe",
    "short sword",
    "broadsword",
    "long sword",
    "two-handed sword",
    "saber",
    "club",
    "mace",
    "morning star",
    "flail",
    "hammer",
    "quarterstaff",
    "polearms",
    "spear",
    "trident",
    "lance",
    "bow",
    "sling",
    "crossbow",
    "dart",
    "shuriken",
    "boomerang",
    "whip",
    "unicorn horn",
    "attack spells",
    "healing spells",
    "divination spells",
    "enchantment spells",
    "clerical spells",
    "escape spells",
    "matter spells",
    "bare handed combat",
    "two weapon combat",
    "riding",
];

impl Game {
    /// The hero's level of skill `skill`.
    /// C macro: skills.h:P_SKILL()
    pub(crate) fn skill_level(&self, skill: i8) -> i8 {
        self.hero.weapon_skills[skill as usize].skill as i8
    }

    /// C: weapon.c:skill_name()
    /// C macro: skills.h:martial_bonus()
    pub(crate) fn skill_name(&self, skill: i8) -> &'static str {
        if skill == P_BARE_HANDED_COMBAT && matches!(self.role.species, PM_SAMURAI | PM_MONK) {
            "martial arts"
        } else {
            SKILL_NAMES[skill as usize]
        }
    }

    /// The skill the hero fights with.
    /// C: weapon.c:uwep_skill_type()
    pub(crate) fn wielded_weapon_skill_type(&self) -> i8 {
        if self.hero.two_weapon {
            P_TWO_WEAPON_COMBAT
        } else {
            self.weapon_type(self.worn.weapon)
        }
    }

    /// C: weapon.c:skill_level_name()
    pub(crate) fn skill_level_name(&self, skill: i8) -> &'static str {
        match self.skill_level(skill) {
            P_UNSKILLED => "Unskilled",
            P_BASIC => "Basic",
            P_SKILLED => "Skilled",
            P_EXPERT => "Expert",
            P_MASTER => "Master",
            P_GRAND_MASTER => "Grand Master",
            _ => "Unknown",
        }
    }

    /// Whether the hero has trained `skill` enough to advance it.
    fn practiced(&self, skill: i8) -> bool {
        let s = &self.hero.weapon_skills[skill as usize];
        i32::from(s.advance) >= 20 * i32::from(s.skill) * i32::from(s.skill)
    }

    /// Whether the hero could advance `skill`, with the slots.
    /// C: weapon.c:could_advance()
    fn could_advance(&self, skill: i8) -> bool {
        let s = &self.hero.weapon_skills[skill as usize];
        s.skill != i16::from(P_ISRESTRICTED)
            && s.skill < s.max_skill
            && (self.hero.skills_advanced as usize) < self.hero.skill_record.0.len()
            && self.practiced(skill)
    }

    /// Whether `skill` is trained, but cannot advance any further.
    /// C: weapon.c:peaked_skill()
    fn peaked_skill(&self, skill: i8) -> bool {
        let s = &self.hero.weapon_skills[skill as usize];
        s.skill != i16::from(P_ISRESTRICTED) && s.skill >= s.max_skill && self.practiced(skill)
    }

    /// Advances `skill`.
    /// C: weapon.c:skill_advance()
    fn skill_advance(&mut self, skill: i8) {
        self.hero.skill_slots -= self.slots_required(skill);
        let h = &mut self.hero;
        let s = &mut h.weapon_skills[skill as usize];
        s.skill += 1;
        let how = if s.skill >= s.max_skill {
            "most"
        } else {
            "more"
        };
        h.skill_record.0[h.skills_advanced as usize] = skill as _;
        h.skills_advanced += 1;
        let name = self.skill_name(skill);
        self.you(&format!("are now {how} skilled in {name}."));
        if (P_ATTACK_SPELL..=P_MATTER_SPELL).contains(&skill) {
            self.skill_based_spellbook_id();
        }
    }

    /// Lists the skills in menu `win`, those the hero can advance to be
    /// picked if `selectable`, even `without_practice`: the skill on each line.
    /// C: weapon.c:add_skills_to_menu()
    fn add_skills_to_menu(
        &mut self,
        win: WindowId,
        selectable: bool,
        without_practice: bool,
    ) -> Vec<i8> {
        const SKILL_RANGES: [(i8, i8, &str); 3] = [
            (P_BARE_HANDED_COMBAT, P_RIDING, "Fighting Skills"),
            (P_DAGGER, P_UNICORN_HORN, "Weapon Skills"),
            (P_ATTACK_SPELL, P_MATTER_SPELL, "Spellcasting Skills"),
        ];
        let restricted = |g: &Game, s| g.skill_level(s) == P_ISRESTRICTED;
        let longest = (0..P_NUM_SKILLS)
            .filter(|&s| !restricted(self, s))
            .map(|s| self.skill_name(s).len())
            .max()
            .unwrap_or(0);
        let mut lines = Vec::new();
        for (first, last, heading) in SKILL_RANGES {
            self.add_menu_heading(win, heading);
            lines.push(P_NONE);
            for skill in first..=last {
                if restricted(self, skill) {
                    continue;
                }
                let can = selectable && self.can_advance_skill(skill, without_practice);
                let prefix = if !selectable || can {
                    ""
                } else if self.could_advance(skill) {
                    "  * "
                } else if self.peaked_skill(skill) {
                    "  # "
                } else {
                    "    "
                };
                let name = self.skill_name(skill);
                let level = self.skill_level_name(skill);
                let tabs = self.instance_flags.menu_tab_sep;
                let text = if self.wizard_mode {
                    let s = &self.hero.weapon_skills[skill as usize];
                    let needed = 20 * i32::from(s.skill) * i32::from(s.skill);
                    if tabs {
                        format!(" {prefix}{name}\t{level}\t{:5}({needed:4})", s.advance)
                    } else {
                        format!(
                            " {prefix}{name:longest$} {level:<12} {:5}({needed:4})",
                            s.advance
                        )
                    }
                } else if tabs {
                    format!(" {prefix}{name}\t[{level}]")
                } else {
                    format!(" {prefix} {name:longest$} [{level}]")
                };
                if can {
                    self.add_choice(win, 0, &text, MENU_ITEMFLAGS_NONE);
                } else {
                    self.add_menu_text(win, &text);
                }
                lines.push(skill);
            }
        }
        lines
    }

    /// Writes the hero's skills to the dumplog.
    /// C: weapon.c:show_skills()
    pub(crate) fn dump_skills(&mut self) {
        self.print_message("Skills:");
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        self.add_skills_to_menu(win, false, false);
        self.window.end_menu(win, Some(""));
        self.select_menu(win, PICK_NONE);
        self.destroy_window(win);
    }

    /// The `#enhance` command.
    /// C: weapon.c:enhance_weapon_skill()
    pub(crate) fn enhance_weapon_skill(&mut self) -> i32 {
        self.action_context.tips |= 1 << crate::interface::pick_position::TIP_ENHANCE;
        let without_practice =
            self.wizard_mode && self.y_n("Advance skills without practice?") == b'y';
        while self.enhance_one_skill(without_practice) {}
        ECMD_OK
    }

    /// Offers the hero's skills to advance one, as if practised if
    /// `without_practice`: whether to ask again.
    /// C: weapon.c:enhance_weapon_skill()
    fn enhance_one_skill(&mut self, without_practice: bool) -> bool {
        let skills = 0..P_NUM_SKILLS;
        let can = |g: &Self, s| g.can_advance_skill(s, without_practice);
        let eventually = skills
            .clone()
            .filter(|&s| !can(self, s) && self.could_advance(s))
            .count();
        let maxxed = skills
            .clone()
            .filter(|&s| !can(self, s) && !self.could_advance(s) && self.peaked_skill(s))
            .count();
        let can_advance = skills.filter(|&s| can(self, s)).count();
        let win = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        let mut legend = 0;
        if eventually > 0 {
            let when = if (self.hero.experience_level as usize) < MAXULEV {
                "when you're more experienced"
            } else {
                "if skill slots become available"
            };
            let s = plural_suffix(eventually as i64);
            self.add_menu_text(
                win,
                &format!("(Skill{s} flagged by \"*\" may be enhanced {when}.)"),
            );
            legend += 1;
        }
        if maxxed > 0 {
            let s = plural_suffix(maxxed as i64);
            self.add_menu_text(
                win,
                &format!("(Skill{s} flagged by \"#\" cannot be enhanced any further.)"),
            );
            legend += 1;
        }
        if legend > 0 {
            self.add_menu_text(win, "");
            legend += 1;
        }
        let lines =
            self.add_skills_to_menu(win, can_advance + eventually + maxxed > 0, without_practice);
        let (title, how) = if can_advance > 0 {
            ("Pick a skill to advance:", PICK_ONE)
        } else {
            ("Current skills:", PICK_NONE)
        };
        let mut title = title.to_owned();
        if self.wizard_mode && !without_practice {
            let slots = self.hero.skill_slots;
            let s = plural_suffix(i64::from(slots));
            title.push_str(&format!("  ({slots} slot{s} available)"));
        }
        self.window.end_menu(win, Some(&title));
        let picks = self.select_menu(win, how);
        self.destroy_window(win);
        let Some(pick) = picks.as_ref().and_then(|p| p.first()) else {
            return false;
        };
        self.skill_advance(lines[pick.line - legend]);
        // Check for more skills able to advance.
        let more = (0..P_NUM_SKILLS).any(|s| can(self, s));
        if more && !without_practice {
            self.you_feel("you could be more dangerous!");
        }
        more && without_practice
    }

    /// The hero's strength's bonus to damage.
    /// C: weapon.c:dbon()
    pub(crate) fn strength_damage_bonus(&self) -> i32 {
        if self.hero_polymorphed() {
            return 0;
        }
        // C STR18(x) is 18 + x.
        match i32::from(self.current_attribute(A_STR)) {
            ..6 => -1,
            6..16 => 0,
            16..18 => 1,
            18 => 2,
            19..=93 => 3,
            94..=108 => 4,
            109..118 => 5,
            _ => 6,
        }
    }
}
