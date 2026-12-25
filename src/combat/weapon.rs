// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from weapon.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! The hero's skills (`weapon.c`).
//! C: weapon.c

use crate::command::CommandResult;
use crate::game::Catalog;
use crate::game::ObjectId;
use crate::game::{Game, Hero, HeroExtras};
use crate::interface::window::{WindowId, WindowKind};
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, PICK_NONE, PICK_ONE,
};
use crate::object::ObjectStore;
use crate::object::names::grammar::plural_suffix;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::SkillKind;
use nethack_data::tables::ids::*;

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
    /// The skill the hero fights with.
    /// C: weapon.c:uwep_skill_type()
    pub(crate) fn wielded_weapon_skill_type(&self) -> SkillKind {
        if self.hero.two_weapon {
            P_TWO_WEAPON_COMBAT
        } else {
            self.objects
                .weapon_type(&self.catalog, self.hero_extras.worn.weapon)
        }
    }

    /// Advances `skill`.
    /// C: weapon.c:skill_advance()
    fn skill_advance(&mut self, skill: SkillKind) {
        self.hero.skill_slots -= self.hero.slots_required(skill);
        let h = &mut self.hero;
        let s = &mut h.weapon_skills[skill.index()];
        s.skill += 1;
        let how = if s.skill >= s.max_skill {
            "most"
        } else {
            "more"
        };
        h.skill_record.0[h.skills_advanced as usize] = skill.0 as _;
        h.skills_advanced += 1;
        let name = self.hero_extras.skill_name(skill);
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
    ) -> Vec<SkillKind> {
        const SKILL_RANGES: [(SkillKind, SkillKind, &str); 3] = [
            (P_BARE_HANDED_COMBAT, P_RIDING, "Fighting Skills"),
            (P_DAGGER, P_UNICORN_HORN, "Weapon Skills"),
            (P_ATTACK_SPELL, P_MATTER_SPELL, "Spellcasting Skills"),
        ];
        let restricted = |g: &Game, s| g.hero.skill_level(s) == P_ISRESTRICTED;
        let longest = (0..P_NUM_SKILLS)
            .map(SkillKind)
            .filter(|&s| !restricted(self, s))
            .map(|s| self.hero_extras.skill_name(s).len())
            .max()
            .unwrap_or(0);
        let mut lines = Vec::new();
        for (first, last, heading) in SKILL_RANGES {
            self.add_menu_heading(win, heading);
            lines.push(P_NONE);
            for skill in (first.0..=last.0).map(SkillKind) {
                if restricted(self, skill) {
                    continue;
                }
                let can = selectable
                    && self
                        .hero
                        .can_advance_skill(&self.options, skill, without_practice);
                let prefix = if !selectable || can {
                    ""
                } else if self.hero.could_advance(skill) {
                    "  * "
                } else if self.hero.peaked_skill(skill) {
                    "  # "
                } else {
                    "    "
                };
                let name = self.hero_extras.skill_name(skill);
                let level = self.hero.skill_level_name(skill);
                let tabs = self.options.instance_flags.menu_tab_sep;
                let text = if self.options.wizard_mode {
                    let s = &self.hero.weapon_skills[skill.index()];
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
    pub(crate) fn enhance_weapon_skill(&mut self) -> CommandResult {
        self.context.action.tips |= 1 << crate::interface::pick_position::TIP_ENHANCE;
        let without_practice = self.options.wizard_mode
            && self.ask_yes_or_no("Advance skills without practice?") == b'y';
        while self.enhance_one_skill(without_practice) {}
        CommandResult::OK
    }

    /// Offers the hero's skills to advance one, as if practised if
    /// `without_practice`: whether to ask again.
    /// C: weapon.c:enhance_weapon_skill()
    fn enhance_one_skill(&mut self, without_practice: bool) -> bool {
        let skills = (0..P_NUM_SKILLS).map(SkillKind);
        let can = |g: &Self, s| g.hero.can_advance_skill(&g.options, s, without_practice);
        let eventually = skills
            .clone()
            .filter(|&s| !can(self, s) && self.hero.could_advance(s))
            .count();
        let maxxed = skills
            .clone()
            .filter(|&s| !can(self, s) && !self.hero.could_advance(s) && self.hero.peaked_skill(s))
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
        if self.options.wizard_mode && !without_practice {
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
        let more = (0..P_NUM_SKILLS).map(SkillKind).any(|s| can(self, s));
        if more && !without_practice {
            self.you_feel("you could be more dangerous!");
        }
        more && without_practice
    }

    /// The hero's strength's bonus to damage.
    /// C: weapon.c:dbon()
    pub(crate) fn strength_damage_bonus(&self) -> i32 {
        if self.hero.is_polymorphed() {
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

impl ObjectStore {
    /// The kind of weapon `object` is, or else the kind of thing.
    /// C: weapon.c:weapon_descr()
    pub(crate) fn weapon_description(&self, catalog: &Catalog, object: ObjectId) -> String {
        // C `skill_names_indices[]`, as far as weapons go, and
        // `odd_skill_names[]` (the Errs).
        const SKILL_NAMES: [Result<ObjectTypeId, &str>; 28] = [
            Err("no skill"),
            Ok(DAGGER),
            Ok(KNIFE),
            Ok(AXE),
            Ok(PICK_AXE),
            Ok(SHORT_SWORD),
            Ok(BROADSWORD),
            Ok(LONG_SWORD),
            Ok(TWO_HANDED_SWORD),
            Err("saber"),
            Ok(CLUB),
            Ok(MACE),
            Ok(MORNING_STAR),
            Ok(FLAIL),
            Err("hammer"),
            Ok(QUARTERSTAFF),
            Err("polearms"),
            Ok(SPEAR),
            Ok(TRIDENT),
            Ok(LANCE),
            Ok(BOW),
            Ok(SLING),
            Ok(CROSSBOW),
            Ok(DART),
            Ok(SHURIKEN),
            Ok(BOOMERANG),
            Err("whip"),
            Ok(UNICORN_HORN),
        ];
        let o = self.get(object);
        let object_name = |object_type: ObjectTypeId| {
            catalog.object_types.types[object_type.index()]
                .name
                .unwrap_or_default()
        };
        let class_name = nethack_data::tables::DEF_OC_SYMS[o.class as usize]
            .name
            .unwrap_or_default();
        let skill = self.weapon_type(catalog, Some(object));
        let ammo = self.is_ammo(catalog, object);
        let description = match skill {
            P_NONE
                if matches!(
                    o.kind,
                    CORPSE | TIN | EGG | STATUE | BOULDER | TOWEL | TIN_OPENER
                ) =>
            {
                object_name(o.kind)
            }
            P_NONE if o.globby => "glob",
            P_NONE => class_name,
            P_SLING if ammo => {
                if matches!(o.kind, ROCK | LUCKSTONE | LOADSTONE | FLINT | TOUCHSTONE) {
                    "stone"
                } else if o.class == GEM_CLASS {
                    "gem"
                } else {
                    class_name
                }
            }
            P_BOW if ammo => "arrow",
            P_CROSSBOW if ammo => "bolt",
            P_FLAIL if o.kind == GRAPPLING_HOOK => "hook",
            P_PICK_AXE if o.kind == DWARVISH_MATTOCK => "mattock",
            _ => SKILL_NAMES[skill.index()].map_or_else(|odd| odd, object_name),
        };
        String::from_utf8_lossy(&crate::object::names::grammar::make_singular(
            description.as_bytes(),
        ))
        .into_owned()
    }

    /// C macro: obj.h:bimanual()
    pub(crate) fn bimanual(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        (o.class == WEAPON_CLASS || o.class == TOOL_CLASS)
            && catalog.object_types.types[o.kind.index()].big
    }

    /// C macro: obj.h:is_ammo()
    pub(crate) fn is_ammo(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let c = self.get(object).class;
        (c == WEAPON_CLASS || c == GEM_CLASS)
            && (-P_CROSSBOW.0..=-P_BOW.0).contains(&self.object_skill(catalog, object))
    }

    /// C macro: obj.h:is_launcher()
    pub(crate) fn is_launcher(&self, catalog: &Catalog, object: ObjectId) -> bool {
        self.get(object).class == WEAPON_CLASS
            && (P_BOW.0..=P_CROSSBOW.0).contains(&self.object_skill(catalog, object))
    }

    /// C macro: obj.h:is_missile()
    pub(crate) fn is_missile(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let c = self.get(object).class;
        (c == WEAPON_CLASS || c == TOOL_CLASS)
            && (-P_BOOMERANG.0..=-P_DART.0).contains(&self.object_skill(catalog, object))
    }

    /// C macro: obj.h:is_weptool()
    pub(crate) fn is_weapon_tool(&self, catalog: &Catalog, object: ObjectId) -> bool {
        self.get(object).class == TOOL_CLASS && self.object_skill(catalog, object) != P_NONE.0
    }

    pub(crate) fn object_skill(&self, catalog: &Catalog, object: ObjectId) -> i8 {
        catalog.object_types.types[self.get(object).kind.index()].subtype
    }

    /// The skill object `object` is used with.
    /// C: weapon.c:weapon_type()
    pub(crate) fn weapon_type(&self, catalog: &Catalog, object: Option<ObjectId>) -> SkillKind {
        let Some(object) = object else {
            return P_BARE_HANDED_COMBAT;
        };
        let c = self.get(object).class;
        if c != WEAPON_CLASS && c != TOOL_CLASS && c != GEM_CLASS {
            return P_NONE;
        }
        SkillKind(self.object_skill(catalog, object).abs())
    }
}

impl Hero {
    /// C: weapon.c:skill_level_name()
    pub(crate) fn skill_level_name(&self, skill: SkillKind) -> &'static str {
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

    /// C: weapon.c:unrestrict_weapon_skill()
    pub(crate) fn unrestrict_weapon_skill(&mut self, skill: SkillKind) {
        if skill.0 < P_NUM_SKILLS {
            let s = &mut self.weapon_skills[skill.index()];
            if s.skill == i16::from(P_ISRESTRICTED) {
                s.skill = P_UNSKILLED.into();
                s.max_skill = P_BASIC.into();
                s.advance = 0;
            }
        }
    }
}

impl HeroExtras {
    /// C: weapon.c:skill_name()
    /// C macro: skills.h:martial_bonus()
    pub(crate) fn skill_name(&self, skill: SkillKind) -> &'static str {
        if skill == P_BARE_HANDED_COMBAT && matches!(self.role.species, PM_SAMURAI | PM_MONK) {
            "martial arts"
        } else {
            SKILL_NAMES[skill.index()]
        }
    }
}

impl Hero {
    /// Whether the hero could advance `skill`, with the slots.
    /// C: weapon.c:could_advance()
    fn could_advance(&self, skill: SkillKind) -> bool {
        let s = &self.weapon_skills[skill.index()];
        s.skill != i16::from(P_ISRESTRICTED)
            && s.skill < s.max_skill
            && (self.skills_advanced as usize) < self.skill_record.0.len()
            && self.practiced(skill)
    }

    /// Whether `skill` is trained, but cannot advance any further.
    /// C: weapon.c:peaked_skill()
    fn peaked_skill(&self, skill: SkillKind) -> bool {
        let s = &self.weapon_skills[skill.index()];
        s.skill != i16::from(P_ISRESTRICTED) && s.skill >= s.max_skill && self.practiced(skill)
    }

    /// Whether the hero has trained `skill` enough to advance it.
    fn practiced(&self, skill: SkillKind) -> bool {
        let s = &self.weapon_skills[skill.index()];
        i32::from(s.advance) >= 20 * i32::from(s.skill) * i32::from(s.skill)
    }

    /// The hero's level of skill `skill`.
    /// C macro: skills.h:P_SKILL()
    pub(crate) fn skill_level(&self, skill: SkillKind) -> i8 {
        self.weapon_skills[skill.index()].skill as i8
    }
}
