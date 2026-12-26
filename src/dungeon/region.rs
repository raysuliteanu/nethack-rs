// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from region.c. The Git history records each
// change and its date.
//
// Copyright (c) 1996 by Jean-Christophe Collet
// NetHack may be freely redistributed.  See license for details.

//! Regions (`region.c`): areas of a level with effects, such as gas clouds.
//! C: region.c

use crate::dungeon::level::Level;
use crate::game::Game;
use crate::game::Hero;
use crate::interface::message::PLNMSG_ENVELOPED_IN_GAS;
use crate::level_generation::rooms::Rect;
use crate::monster::MonsterStore;
use nethack_data::tables::ids::{POISON_RES, TOWEL};

/// A region without that callback.
/// C: NO_CALLBACK
pub(crate) const NO_CALLBACK: i16 = -1;
/// The gas cloud's every-turn callback.
/// C: INSIDE_GAS_CLOUD
pub(crate) const INSIDE_GAS_CLOUD: i16 = 0;
/// The gas cloud's expiry callback.
/// C: EXPIRE_GAS_CLOUD
pub(crate) const EXPIRE_GAS_CLOUD: i16 = 1;
/// In `player_flags`.
/// C: REG_HERO_INSIDE
pub(crate) const REG_HERO_INSIDE: u32 = 0x01;
/// In `player_flags`: the hero did not make the region.
/// C: REG_NOT_HEROS
pub(crate) const REG_NOT_HEROS: u32 = 0x02;
/// C macro: display.h:cmap_to_glyph()
/// C macro: display.h:cmap_to_glyph()
const GLYPH_CLOUD: i32 = 4024;
pub(crate) const GLYPH_POISONCLOUD: i32 = 4091;

/// C saves it field by field (`save_regions()`), not as a struct. Its enter
/// and leave messages are left out: no region the port makes has them.
/// C: NhRegion
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Region {
    pub bounding_box: Rect,
    pub rects: Vec<Rect>,
    /// C: attach_2_u
    pub attached_to_hero: bool,
    /// C: attach_2_m
    pub attached_to_monster: u32,
    /// Turns left to live; -1 is forever.
    /// C: ttl
    pub time_to_live: i64,
    /// C: expire_f
    pub expire_callback: i16,
    /// C: can_enter_f
    pub can_enter_callback: i16,
    /// C: enter_f
    pub enter_callback: i16,
    /// C: can_leave_f
    pub can_leave_callback: i16,
    /// C: leave_f
    pub leave_callback: i16,
    /// C: inside_f
    pub inside_callback: i16,
    pub player_flags: u32,
    /// The ids of the monsters inside.
    /// C: monsters
    pub monsters: Vec<u32>,
    /// How many C has room for in its list, which only `#stats` tells.
    /// C: max_monst
    pub monster_room: usize,
    pub visible: bool,
    pub glyph: i32,
    /// For a gas cloud, its damage.
    /// C: arg.a_int
    pub argument: i32,
}

impl Region {
    /// An empty region with no callbacks that lasts forever.
    /// C: region.c:create_region()
    pub(crate) fn new() -> Self {
        Self {
            bounding_box: Rect {
                low_x: crate::dungeon::level::COLNO as i16,
                low_y: crate::dungeon::level::ROWNO as i16,
                high_x: 0,
                high_y: 0,
            },
            rects: Vec::new(),
            attached_to_hero: false,
            attached_to_monster: 0,
            time_to_live: -1,
            expire_callback: NO_CALLBACK,
            can_enter_callback: NO_CALLBACK,
            enter_callback: NO_CALLBACK,
            can_leave_callback: NO_CALLBACK,
            leave_callback: NO_CALLBACK,
            inside_callback: NO_CALLBACK,
            // C clear_hero_inside() and clear_heros_fault()
            player_flags: REG_NOT_HEROS,
            monsters: Vec::new(),
            monster_room: 0,
            visible: false,
            glyph: 0,
            argument: 0,
        }
    }

    /// Adds monster `id` to those inside.
    /// C: region.c:add_mon_to_reg()
    fn list_monster(&mut self, id: u32) {
        const MORE_ROOM: usize = 5;
        if self.monsters.len() >= self.monster_room {
            self.monster_room += MORE_ROOM;
        }
        self.monsters.push(id);
    }

    /// C: region.c:add_rect_to_reg()
    fn add_rect(&mut self, rect: Rect) {
        self.rects.push(rect);
        let b = &mut self.bounding_box;
        b.low_x = b.low_x.min(rect.low_x);
        b.low_y = b.low_y.min(rect.low_y);
        b.high_x = b.high_x.max(rect.high_x);
        b.high_y = b.high_y.max(rect.high_y);
    }

    /// C: region.c:inside_region()
    /// C: region.c:inside_rect()
    pub(crate) fn contains(&self, x: i16, y: i16) -> bool {
        let inside = |r: &Rect| x >= r.low_x && x <= r.high_x && y >= r.low_y && y <= r.high_y;
        inside(&self.bounding_box) && self.rects.iter().any(inside)
    }
}

impl Region {
    /// The map spots inside, column by column.
    fn spots(&self) -> Vec<(i16, i16)> {
        let b = self.bounding_box;
        (b.low_x..=b.high_x)
            .flat_map(|x| (b.low_y..=b.high_y).map(move |y| (x, y)))
            .filter(|&(x, y)| self.contains(x, y))
            .collect()
    }
}

impl Default for Region {
    fn default() -> Self {
        Self::new()
    }
}

impl Game {
    /// Adds `region` to the level, with the monsters inside it.
    ///
    /// A visible one blocks sight.
    /// C: region.c:add_region()
    /// C: region.c:add_mon_to_reg()
    /// C: region.c:mon_in_region()
    fn add_region(&mut self, mut region: Region) {
        let b = region.bounding_box;
        let visible = region.visible;
        // The region is on the level before it is drawn.
        if self.level.regions.len() >= self.level.region_room {
            self.level.region_room += 10;
        }
        self.level.regions.push(region.clone());
        for x in b.low_x..=b.high_x {
            for y in b.low_y..=b.high_y {
                if !crate::dungeon::level::is_on_map(x, y) {
                    continue;
                }
                let inside = region.contains(x, y);
                if visible {
                    if inside {
                        self.display.block_point(x, y);
                    }
                    if self.display.vision.can_see_location(x, y) {
                        self.update_location(x, y);
                    }
                }
                if !inside {
                    continue;
                }
                if let Some(monster) =
                    self.level.monster_at[x as usize * crate::dungeon::level::ROWNO + y as usize]
                {
                    let id = self.monsters.get(monster).id;
                    // A long worm is listed once, however many segments
                    // are inside.
                    if !region.monsters.contains(&id) {
                        region.list_monster(id);
                    }
                }
            }
        }
        if region.contains(self.hero.position.x, self.hero.position.y) {
            region.player_flags |= REG_HERO_INSIDE;
        } else {
            region.player_flags &= !REG_HERO_INSIDE;
        }
        *self
            .level
            .regions
            .last_mut()
            .expect("the region was pushed above") = region;
    }

    /// The hero's god saves them from poison gas.
    /// C: region.c:region_safety()
    pub(crate) fn escape_region(&mut self) {
        let clouds: Vec<usize> = (0..self.level.regions.len())
            .filter(|&i| {
                let region = &self.level.regions[i];
                region.player_flags & REG_HERO_INSIDE != 0
                    && region.inside_callback == INSIDE_GAS_CLOUD
            })
            .collect();
        match clouds[..] {
            // Cloud dissipated on its own, so nothing needs to be done.
            [] => self.print_message_the("gas cloud has dissipated."),
            [cloud] if self.level.regions[cloud].time_to_live >= 0 => {
                self.remove_region(cloud);
                self.print_message_the("gas cloud enveloping you dissipates.");
            }
            // Multiple overlapping cloud regions or non-expiring one.
            _ => {
                self.teleport_hero_safely(0);
                if self.region_danger() {
                    let turns = self.rng.dice(4, 4) + 4;
                    self.hero.set_intrinsic_timeout(
                        nethack_data::tables::ids::MAGICAL_BREATHING,
                        i64::from(turns),
                    );
                    // Not already Breathless or wouldn't be in region danger.
                    self.you_feel("able to breathe.");
                }
            }
        }
        // Maybe cure blindness too.
        if self
            .hero
            .intrinsic_timeout_of(nethack_data::tables::ids::BLINDED)
            == 1
        {
            self.make_blinded(0, true);
        }
    }

    /// Whether the hero is breathing poison gas.
    /// C: region.c:region_danger()
    pub(crate) fn region_danger(&self) -> bool {
        use nethack_data::tables::ids::MAGICAL_BREATHING;
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        self.level.is_hero_inside_gas_cloud()
            && !you.nonliving()
            && !self.hero.breathless(&self.catalog)
            && !self.hero.has_property(MAGICAL_BREATHING)
            && !self.hero.has_property(POISON_RES)
    }

    /// Makes `cloud` a gas cloud doing `damage` and adds it to the level.
    /// Outside level creation, blames the hero for it and, unless they
    /// were `inside_cloud` already, says when it envelops them.
    /// C: region.c:make_gas_cloud()
    /// C macro: region.h:set_heros_fault()
    fn make_gas_cloud(&mut self, mut cloud: Region, damage: i32, inside_cloud: bool) {
        if !self.level_generation.making_level && !self.context.action.monster_moving {
            cloud.player_flags &= !REG_NOT_HEROS;
        }
        cloud.inside_callback = INSIDE_GAS_CLOUD;
        cloud.expire_callback = EXPIRE_GAS_CLOUD;
        cloud.argument = damage;
        cloud.visible = true;
        cloud.glyph = if damage != 0 {
            GLYPH_POISONCLOUD
        } else {
            GLYPH_CLOUD
        };
        self.add_region(cloud);
        if !self.level_generation.making_level
            && !inside_cloud
            && self.level.is_hero_inside_gas_cloud()
        {
            let what = if damage != 0 { "noxious gas" } else { "steam" };
            self.you(&format!("are enveloped in a cloud of {what}!"));
            self.options.instance_flags.last_msg = PLNMSG_ENVELOPED_IN_GAS;
        }
    }

    /// A gas cloud doing `damage` that spreads from (`x`, `y`) over about
    /// `cloud_size` spots.
    /// C: region.c:create_gas_cloud()
    pub(crate) fn create_gas_cloud(&mut self, x: i16, y: i16, cloud_size: i32, damage: i32) {
        const MAX_CLOUD_SIZE: i32 = 150;
        let mut inside_cloud = self.level.is_hero_inside_gas_cloud();
        if !self.context.action.monster_moving && self.hero.is_at(x, y) && cloud_size == 1 {
            let unharmed = self.poison_gas_effect(crate::monster::traits::Creature::Hero)
                == crate::monster::positions::PoisonGasEffect::None;
            inside_cloud |= damage == 0 || unharmed;
        }
        let cloud_size = cloud_size.min(MAX_CLOUD_SIZE) as usize;
        let mut spots = vec![(x, y)];
        let mut index = 0;
        while index < spots.len() && spots.len() < cloud_size {
            let (xx, yy) = spots[index];
            index += 1;
            let mut dirs = [(0, -1), (0, 1), (-1, 0), (1, 0)];
            for i in (1..=4).rev() {
                let swap = self.rng.below(i as i32) as usize;
                dirs.swap(swap, i - 1);
            }
            let mut valid_count = 0;
            for (dx, dy) in dirs {
                let spot = (xx + dx, yy + dy);
                if self.valid_cloud_position(spot.0, spot.1) {
                    valid_count += 1;
                    let unpicked = !spots.contains(&spot);
                    // So that clouds in the open are not all diamonds.
                    if valid_count == 4 && self.rng.below(2) == 0 {
                        continue;
                    }
                    if unpicked {
                        spots.push(spot);
                    }
                }
                if spots.len() >= cloud_size {
                    break;
                }
            }
        }
        let mut cloud = Region::new();
        for &(x, y) in &spots {
            cloud.add_rect(Rect {
                low_x: x,
                low_y: y,
                high_x: x,
                high_y: y,
            });
        }
        let time_to_live = i64::from(self.rng.range(3, 4));
        cloud.time_to_live = time_to_live * cloud_size as i64 / spots.len() as i64;
        self.make_gas_cloud(cloud, damage, inside_cloud);
    }

    /// A gas cloud doing `damage` over the points of `selection_at`; returns its
    /// index in the level's regions.
    /// C: region.c:create_gas_cloud_selection()
    pub(crate) fn create_gas_cloud_selection(
        &mut self,
        cloud_selection: &crate::lua::selection::Selection,
        damage: i32,
    ) -> usize {
        let inside_cloud = self.level.is_hero_inside_gas_cloud();
        let r = cloud_selection.clone().bounds_of();
        let mut cloud = Region::new();
        for x in r.low_x..=r.high_x {
            for y in r.low_y..=r.high_y {
                if cloud_selection.get(x, y) {
                    cloud.add_rect(Rect {
                        low_x: x,
                        low_y: y,
                        high_x: x,
                        high_y: y,
                    });
                }
            }
        }
        self.make_gas_cloud(cloud, damage, inside_cloud);
        self.level.regions.len() - 1
    }
}

impl Level {
    /// Lets monster `monster` go from region to region on its way to (`x`,
    /// `y`); false if a region keeps it from doing so.
    /// C: region.c:m_in_out_region()
    /// C: region.c:remove_mon_from_reg()
    pub(crate) fn monster_crosses_regions(
        &mut self,
        monsters: &MonsterStore,
        monster: crate::game::MonsterId,
        x: i16,
        y: i16,
    ) -> bool {
        let id = monsters.get(monster).id;
        for region in &mut self.regions {
            if region.attached_to_monster == id {
                continue;
            }
            // Only force fields have these callbacks, and nothing makes one.
            assert!(
                [
                    region.can_enter_callback,
                    region.can_leave_callback,
                    region.enter_callback,
                    region.leave_callback,
                ]
                .iter()
                .all(|&c| c == NO_CALLBACK),
                "a region has no callbacks for monsters entering or leaving: only force fields would, \
                 and nothing makes one (the save codec refuses them)"
            );
            let was_inside = region.monsters.iter().position(|&m| m == id);
            match (was_inside, region.contains(x, y)) {
                (Some(i), false) => {
                    // C fills the gap with the last one.
                    region.monsters.swap_remove(i);
                }
                (None, true) => region.list_monster(id),
                _ => {}
            }
        }
        true
    }

    /// Notes which regions `monster` is in now, wherever it came from.
    /// C: region.c:update_monster_region()
    /// C: region.c:remove_mon_from_reg()
    pub(crate) fn update_monster_regions(
        &mut self,
        monsters: &MonsterStore,
        monster: crate::game::MonsterId,
    ) {
        let m = monsters.get(monster);
        let (id, x, y) = (m.id, m.position.x, m.position.y);
        for region in &mut self.regions {
            if region.contains(x, y) {
                if !region.monsters.contains(&id) {
                    region.list_monster(id);
                }
            } else if let Some(i) = region.monsters.iter().position(|&m| m == id) {
                region.monsters.swap_remove(i);
            }
        }
    }

    /// Finds which regions the hero is in, after they moved some other
    /// way than walking.
    /// C: region.c:update_player_regions()
    pub(crate) fn update_hero_regions(&mut self, hero: &Hero) {
        let nethack_data::support::coord::Coord { x, y } = hero.position;
        for region in &mut self.regions {
            if !region.attached_to_hero && region.contains(x, y) {
                region.player_flags |= REG_HERO_INSIDE;
            } else {
                region.player_flags &= !REG_HERO_INSIDE;
            }
        }
    }

    /// Whether the hero is in a gas cloud.
    /// C: region.c:is_hero_inside_gas_cloud()
    fn is_hero_inside_gas_cloud(&self) -> bool {
        self.regions
            .iter()
            .any(|r| r.player_flags & REG_HERO_INSIDE != 0 && r.inside_callback == INSIDE_GAS_CLOUD)
    }
}

impl Game {
    /// Once a turn: regions age, expired ones go, and those with an
    /// effect affect the hero and monsters inside.
    /// C: region.c:run_regions()
    pub(crate) fn run_regions(&mut self) {
        // C gg.gas_cloud_diss_within, gg.gas_cloud_diss_seen.
        let mut diss_within = false;
        let mut diss_seen = 0;
        // End of life, done backward because the list changes.
        for i in (0..self.level.regions.len()).rev() {
            if self.level.regions[i].time_to_live == 0 {
                let expired = if self.level.regions[i].expire_callback == NO_CALLBACK {
                    Some((false, 0))
                } else {
                    self.expire_gas_cloud(i)
                };
                if let Some((within, seen)) = expired {
                    diss_within |= within;
                    diss_seen += seen;
                    self.remove_region(i);
                }
            }
        }
        for i in 0..self.level.regions.len() {
            let region = &mut self.level.regions[i];
            if region.time_to_live > 0 {
                region.time_to_live -= 1;
            }
            if region.inside_callback != NO_CALLBACK {
                if region.player_flags & REG_HERO_INSIDE != 0 {
                    self.hero_inside_gas_cloud(i);
                }
                // Check if any monster is inside region.
                let mut slot = 0;
                while let Some(&id) = self.level.regions[i].monsters.get(slot) {
                    let monster = self
                        .monsters
                        .monster_chain(self.level.monsters)
                        .into_iter()
                        .find(|&m| {
                            let m = self.monsters.get(m);
                            m.id == id && !m.is_dead()
                        });
                    if monster.is_none_or(|m| self.monster_inside_gas_cloud(i, m)) {
                        // The monster died, remove it from list; the last one
                        // takes its place.
                        self.level.regions[i].monsters.swap_remove(slot);
                    } else {
                        slot += 1;
                    }
                }
            }
        }
        if diss_within {
            self.print_message_the("gas cloud around you dissipates.");
            // Normally no more dissipation shows from within.
            if self.hero.xray_range <= 1 {
                diss_seen = 0;
            }
        }
        if diss_seen != 0 {
            let (some, s) = if diss_seen == 1 {
                ("a", "")
            } else {
                ("some", "s")
            };
            self.you_see(&format!("{some} gas cloud{s} dissipate."));
        }
    }

    /// Gas cloud `cloud_region` runs out: a thick one thins and stays a while.
    /// `None` if it stays, else whether the hero was within it as it went and
    /// at how many of its spots they saw it go.
    /// C: region.c:expire_gas_cloud()
    fn expire_gas_cloud(&mut self, cloud_region: usize) -> Option<(bool, i32)> {
        let region = &mut self.level.regions[cloud_region];
        if region.argument >= 5 {
            region.argument /= 2;
            region.time_to_live = 2;
            return None;
        }
        let (mut within, mut seen) = (false, 0);
        let spots = region.spots();
        // All its spots stop blocking sight before any is looked at.
        for &(x, y) in &spots {
            if self.does_block(x, y) == 0 {
                self.display.unblock_point(x, y);
            }
        }
        if !self.hero.blind() && !self.hero.swallowed {
            for &(x, y) in &spots {
                if self.hero.is_at(x, y) {
                    within = true;
                } else if self.display.vision.can_see_location(x, y) {
                    seen += 1;
                }
            }
        }
        Some((within, seen))
    }

    /// Takes region `cloud_region` off the level.
    /// C: region.c:remove_region()
    pub(crate) fn remove_region(&mut self, cloud_region: usize) {
        let region = self.level.regions.swap_remove(cloud_region);
        if !region.visible {
            return;
        }
        let spots = region.spots();
        let underwater = std::mem::take(&mut self.hero.underwater);
        for &(x, y) in &spots {
            if crate::dungeon::level::is_on_map(x, y) && self.does_block(x, y) == 0 {
                self.display.unblock_point(x, y);
            }
        }
        self.hero.underwater = underwater;
        if !self.hero.blind() {
            for &(x, y) in &spots {
                if crate::dungeon::level::is_on_map(x, y)
                    && self.display.vision.can_see_location(x, y)
                {
                    self.update_location(x, y);
                }
            }
        }
    }

    /// What being inside gas cloud `cloud_region` does to monster `monster` each turn:
    /// true if it dies.
    /// C: region.c:inside_gas_cloud(), for a monster
    fn monster_inside_gas_cloud(
        &mut self,
        cloud_region: usize,
        monster: crate::game::MonsterId,
    ) -> bool {
        use crate::monster::positions::PoisonGasEffect;
        use crate::monster::traits::Creature;
        use nethack_data::tables::ids::{AD_DRST, PM_FOG_CLOUD};
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let m = self.monsters.get(monster);
        let (x, y, species) = (m.position.x, m.position.y, m.species);
        let region = &mut self.level.regions[cloud_region];
        // Fog clouds maintain gas clouds, even poisonous ones.
        if region.time_to_live < 20 && species == PM_FOG_CLOUD {
            region.time_to_live += 5;
        }
        let damage = region.argument;
        let heros_fault = region.player_flags & REG_NOT_HEROS == 0;
        let creature = Creature::Monster(monster);
        // If no damage then there's nothing to do here...
        if damage < 1 || self.poison_gas_effect(creature) == PoisonGasEffect::None {
            return false;
        }
        if !t.is_silent() {
            if self.display.vision.can_see_location(x, y) || self.hero.distance_to(x, y) < 8 {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} coughs!"));
            }
            self.wake_monsters_near(x, y, 2);
        }
        if heros_fault {
            self.make_monster_angry(monster, true);
        }
        let m = self.monsters.get_mut(monster);
        if t.has_eyes() && m.can_see {
            m.blinded_timeout = 1;
            m.can_see = false;
        }
        if self.resists_poison(creature) {
            return false;
        }
        let damage = self.rng.roll(damage) + 5;
        self.monsters.get_mut(monster).hit_points -= damage;
        if self.monsters.get(monster).is_dead() {
            if heros_fault {
                self.hero_killed(monster);
            } else {
                self.monster_killed(monster, Some("gas cloud"), i32::from(AD_DRST.0));
            }
        }
        self.monsters.get(monster).is_dead() // Not lifesaved.
    }

    /// What being inside gas cloud `cloud_region` does to the hero each turn.
    /// C: region.c:inside_gas_cloud(), for the hero.
    fn hero_inside_gas_cloud(&mut self, cloud_region: usize) {
        let region = &mut self.level.regions[cloud_region];
        // Fog clouds maintain gas clouds.
        if region.time_to_live < 20
            && self.hero.current_species == nethack_data::tables::ids::PM_FOG_CLOUD
        {
            region.time_to_live += 5;
        }
        let damage = region.argument;
        let creature = crate::monster::traits::Creature::Hero;
        if damage < 1
            || self.poison_gas_effect(creature) == crate::monster::positions::PoisonGasEffect::None
        {
            return;
        }
        if !self.hero.blind() {
            let eyes = crate::object::names::grammar::plural(
                self.hero
                    .body_part(&self.catalog, crate::monster::body_parts::EYE),
            );
            self.your(&format!("{eyes} sting."));
            self.make_blinded(1, false);
        }
        if self.hero.has_property(POISON_RES) {
            self.you("cough!");
            let hero = self.hero.position;
            self.wake_monsters_near(hero.x, hero.y, 2);
            self.monsters_notice_resistance(nethack_data::tables::ids::M_SEEN_POISON);
            return;
        }
        let lungs = crate::object::names::grammar::plural(
            self.hero
                .body_part(&self.catalog, crate::monster::body_parts::LUNG),
        );
        self.print_message(&format!("Something is burning your {lungs}!"));
        self.you("cough and spit blood!");
        let hero = self.hero.position;
        self.wake_monsters_near(hero.x, hero.y, 2);
        let damage = self.rng.roll(damage) + 5;
        let mut damage = self.hero.maybe_half_physical_damage(damage);
        let towel = self.hero_extras.worn.blindfold.is_some_and(|b| {
            let b = self.objects.get(b);
            b.kind == TOWEL && b.special > 0
        });
        if towel {
            damage = (damage + 1) / 2;
        }
        self.lose_hit_points(damage, "gas cloud");
        self.monsters_forget_resistance(nethack_data::tables::ids::M_SEEN_POISON);
    }
}

impl Level {
    /// The damage region `cloud_region` does each turn.
    /// C: region.c:reg_damg()
    pub(crate) fn region_damage(&self, cloud_region: usize) -> i32 {
        let region = &self.regions[cloud_region];
        if !region.visible || region.time_to_live == -2 {
            0
        } else {
            region.argument
        }
    }

    /// What visible region `cloud_region` is a cloud of.
    pub(crate) fn cloud_kind(&self, cloud_region: usize) -> &'static str {
        if self.region_damage(cloud_region) > 0 {
            "poison gas"
        } else {
            "vapor"
        }
    }

    /// Whether the level has any visible region.
    /// C: region.c:any_visible_region()
    pub(crate) fn any_visible_region(&self) -> bool {
        self.regions
            .iter()
            .any(|r| r.visible && r.time_to_live != -2)
    }

    /// The visible gas cloud at (`x`, `y`), if any.
    /// C: region.c:visible_region_at()
    pub(crate) fn visible_region_at(&self, x: i16, y: i16) -> Option<usize> {
        self.regions
            .iter()
            .position(|r| r.visible && r.time_to_live != -2 && r.contains(x, y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's add_rect_to_reg(), inside_region() and inside_rect() in
    /// region.c: a region grows its bounding box with each rectangle, edges
    /// included, and holds a spot that is in one of its rectangles; a new
    /// region holds nothing.
    #[test]
    fn a_region_holds_the_spots_of_its_rectangles() {
        let mut region = Region::new();
        assert!(!region.contains(5, 5));
        assert!(!region.contains(0, 0));
        region.add_rect(Rect {
            low_x: 10,
            low_y: 2,
            high_x: 12,
            high_y: 4,
        });
        region.add_rect(Rect {
            low_x: 20,
            low_y: 6,
            high_x: 20,
            high_y: 8,
        });
        let b = region.bounding_box;
        assert_eq!((b.low_x, b.low_y, b.high_x, b.high_y), (10, 2, 20, 8));
        let cases = [
            ((10, 2), true),
            ((12, 4), true),
            ((11, 3), true),
            ((20, 8), true),
            ((20, 5), false),
            ((15, 5), false), // in the bounding box only
            ((13, 4), false),
            ((9, 2), false),
            ((21, 7), false),
        ];
        for ((x, y), inside) in cases {
            assert_eq!(region.contains(x, y), inside, "({x}, {y})");
        }
    }
}
