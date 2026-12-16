//! The hero's skills (`weapon.c`).
//! C: weapon.c

use crate::command::ECMD_OK;
use crate::game::Game;
use crate::object_names::plural_suffix;
use crate::tables::ids::*;
use crate::window::{WindowId, WindowKind};
use crate::window_helpers::{MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, PICK_NONE, PICK_ONE};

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
    pub fn skill_level(&self, skill: i8) -> i8 {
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
    pub fn wielded_weapon_skill_type(&self) -> i8 {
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
    /// picked if `selectable`: the skill on each line.
    /// C: weapon.c:add_skills_to_menu()
    fn add_skills_to_menu(&mut self, win: WindowId, selectable: bool) -> Vec<i8> {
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
                let can = selectable && self.can_advance(skill);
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
                let text = format!(" {prefix} {name:longest$} [{level}]");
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

    /// The `#enhance` command. Wizard mode's is Phase 9.5.
    /// C: weapon.c:enhance_weapon_skill()
    pub fn enhance_weapon_skill(&mut self) -> i32 {
        self.action_context.tips |= 1 << crate::pick_position::TIP_ENHANCE;
        let skills = 0..P_NUM_SKILLS;
        let can = skills.clone().filter(|&s| self.can_advance(s)).count();
        let eventually = skills
            .clone()
            .filter(|&s| !self.can_advance(s) && self.could_advance(s))
            .count();
        let maxxed = skills.filter(|&s| self.peaked_skill(s)).count();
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
        let lines = self.add_skills_to_menu(win, can + eventually + maxxed > 0);
        let (title, how) = if can > 0 {
            ("Pick a skill to advance:", PICK_ONE)
        } else {
            ("Current skills:", PICK_NONE)
        };
        self.window.end_menu(win, Some(title));
        let picks = self.select_menu(win, how);
        self.window.destroy_window(win);
        if let Some(pick) = picks.as_ref().and_then(|p| p.first()) {
            self.skill_advance(lines[pick.line - legend]);
            if (0..P_NUM_SKILLS).any(|s| self.can_advance(s)) {
                self.you_feel("you could be more dangerous!");
            }
        }
        ECMD_OK
    }

    /// The hero's strength's bonus to damage.
    /// C: weapon.c:dbon()
    pub fn strength_damage_bonus(&self) -> i32 {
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
