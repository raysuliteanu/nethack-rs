//! Regions (`region.c`): areas of a level with effects, such as gas clouds.

use crate::game::Game;
use crate::roomgen::Rect;

/// C `NO_CALLBACK`: a region without that callback.
pub const NO_CALLBACK: i16 = -1;
/// C `INSIDE_GAS_CLOUD`: the gas cloud's every-turn callback.
pub const INSIDE_GAS_CLOUD: i16 = 0;
/// C `EXPIRE_GAS_CLOUD`: the gas cloud's expiry callback.
pub const EXPIRE_GAS_CLOUD: i16 = 1;
/// C `REG_HERO_INSIDE`, in `player_flags`.
pub const REG_HERO_INSIDE: u32 = 0x01;
/// C `REG_NOT_HEROS`, in `player_flags`: the hero did not make the region.
pub const REG_NOT_HEROS: u32 = 0x02;
/// C `cmap_to_glyph(S_cloud)` and `cmap_to_glyph(S_poisoncloud)`.
pub const GLYPH_CLOUD: i32 = 4024;
pub const GLYPH_POISONCLOUD: i32 = 4091;

/// C `NhRegion`. C saves it field by field (`save_regions()`), not as a
/// struct. Its enter and leave messages are left out: no region the port
/// makes has them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Region {
    pub bounding_box: Rect,
    pub rects: Vec<Rect>,
    pub attach_2_u: bool,
    pub attach_2_m: u32,
    /// Turns left to live; -1 is forever.
    pub ttl: i64,
    pub expire_f: i16,
    pub can_enter_f: i16,
    pub enter_f: i16,
    pub can_leave_f: i16,
    pub leave_f: i16,
    pub inside_f: i16,
    pub player_flags: u32,
    /// C `monsters`: the ids of the monsters inside.
    pub monsters: Vec<u32>,
    pub visible: bool,
    pub glyph: i32,
    /// C `arg.a_int`: for a gas cloud, its damage.
    pub arg: i32,
}

impl Region {
    /// An empty region with no callbacks that lasts forever.
    /// C: region.c:create_region()
    pub fn new() -> Self {
        Self {
            bounding_box: Rect {
                lx: crate::level::COLNO as i16,
                ly: crate::level::ROWNO as i16,
                hx: 0,
                hy: 0,
            },
            rects: Vec::new(),
            attach_2_u: false,
            attach_2_m: 0,
            ttl: -1,
            expire_f: NO_CALLBACK,
            can_enter_f: NO_CALLBACK,
            enter_f: NO_CALLBACK,
            can_leave_f: NO_CALLBACK,
            leave_f: NO_CALLBACK,
            inside_f: NO_CALLBACK,
            // C clear_hero_inside() and clear_heros_fault()
            player_flags: REG_NOT_HEROS,
            monsters: Vec::new(),
            visible: false,
            glyph: 0,
            arg: 0,
        }
    }

    /// C: region.c:add_rect_to_reg()
    pub fn add_rect(&mut self, rect: Rect) {
        self.rects.push(rect);
        let b = &mut self.bounding_box;
        b.lx = b.lx.min(rect.lx);
        b.ly = b.ly.min(rect.ly);
        b.hx = b.hx.max(rect.hx);
        b.hy = b.hy.max(rect.hy);
    }

    /// C: region.c:inside_region()
    pub fn contains(&self, x: i16, y: i16) -> bool {
        let inside = |r: &Rect| x >= r.lx && x <= r.hx && y >= r.ly && y <= r.hy;
        inside(&self.bounding_box) && self.rects.iter().any(inside)
    }
}

impl Region {
    /// The map spots inside, column by column.
    fn spots(&self) -> Vec<(i16, i16)> {
        let b = self.bounding_box;
        (b.lx..=b.hx)
            .flat_map(|x| (b.ly..=b.hy).map(move |y| (x, y)))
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
    pub fn add_region(&mut self, mut region: Region) {
        let b = region.bounding_box;
        let visible = region.visible;
        // The region is on the level before it is drawn.
        self.level.regions.push(region.clone());
        for x in b.lx..=b.hx {
            for y in b.ly..=b.hy {
                if !crate::teleport::isok(x, y) {
                    continue;
                }
                let inside = region.contains(x, y);
                if visible {
                    if inside {
                        self.block_point(x, y);
                    }
                    if self.vision.cansee(x, y) {
                        self.newsym(x, y);
                    }
                }
                if !inside {
                    continue;
                }
                if let Some(mon) = self.level.mon_at[x as usize * crate::level::ROWNO + y as usize]
                {
                    let id = self.monsts.get(mon).m_id;
                    // A long worm is listed once, however many segments
                    // are inside.
                    if !region.monsters.contains(&id) {
                        region.monsters.push(id);
                    }
                }
            }
        }
        if region.contains(self.hero.position.x, self.hero.position.y) {
            region.player_flags |= REG_HERO_INSIDE;
        } else {
            region.player_flags &= !REG_HERO_INSIDE;
        }
        *self.level.regions.last_mut().expect("just added") = region;
    }

    /// Whether the hero is in a gas cloud.
    /// C: region.c:is_hero_inside_gas_cloud()
    pub fn is_hero_inside_gas_cloud(&self) -> bool {
        self.level
            .regions
            .iter()
            .any(|r| r.player_flags & REG_HERO_INSIDE != 0 && r.inside_f == INSIDE_GAS_CLOUD)
    }

    /// Makes `cloud` a gas cloud doing `damage` and adds it to the level.
    /// Outside level creation C also blames the hero for it and says when
    /// it envelops them, which needs the rest of play.
    /// C: region.c:make_gas_cloud()
    fn make_gas_cloud(&mut self, mut cloud: Region, damage: i32, _inside_cloud: bool) {
        assert!(
            self.in_mklev,
            "gas clouds outside level creation are not ported yet"
        );
        cloud.inside_f = INSIDE_GAS_CLOUD;
        cloud.expire_f = EXPIRE_GAS_CLOUD;
        cloud.arg = damage;
        cloud.visible = true;
        cloud.glyph = if damage != 0 {
            GLYPH_POISONCLOUD
        } else {
            GLYPH_CLOUD
        };
        self.add_region(cloud);
    }

    /// A gas cloud doing `damage` over the points of `sel`; returns its
    /// index in the level's regions.
    /// C: region.c:create_gas_cloud_selection()
    pub fn create_gas_cloud_selection(
        &mut self,
        sel: &crate::lua::selection::Selection,
        damage: i32,
    ) -> usize {
        let inside_cloud = self.is_hero_inside_gas_cloud();
        let r = sel.clone().getbounds();
        let mut cloud = Region::new();
        for x in r.lx..=r.hx {
            for y in r.ly..=r.hy {
                if sel.get(x, y) {
                    cloud.add_rect(Rect {
                        lx: x,
                        ly: y,
                        hx: x,
                        hy: y,
                    });
                }
            }
        }
        self.make_gas_cloud(cloud, damage, inside_cloud);
        self.level.regions.len() - 1
    }
}

impl Game {
    /// Once a turn: regions age, expired ones go, and those with an
    /// effect affect the hero and monsters inside.
    /// C: region.c:run_regions()
    pub fn run_regions(&mut self) {
        // C gg.gas_cloud_diss_within, gg.gas_cloud_diss_seen.
        let mut diss_within = false;
        let mut diss_seen = 0;
        // End of life, done backward because the list changes.
        for i in (0..self.level.regions.len()).rev() {
            if self.level.regions[i].ttl == 0
                && (self.level.regions[i].expire_f == NO_CALLBACK
                    || self.expire_gas_cloud(i, &mut diss_within, &mut diss_seen))
            {
                self.remove_region(i);
            }
        }
        for i in 0..self.level.regions.len() {
            let region = &mut self.level.regions[i];
            if region.ttl > 0 {
                region.ttl -= 1;
            }
            if region.inside_f != NO_CALLBACK {
                assert!(
                    region.monsters.is_empty(),
                    "monsters in gas clouds are Phase 8"
                );
                if region.player_flags & REG_HERO_INSIDE != 0 {
                    self.hero_inside_gas_cloud(i);
                }
            }
        }
        if diss_within {
            self.pline_the("gas cloud around you dissipates.");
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

    /// Gas cloud `reg` runs out: a thick one thins and stays a while.
    /// True if it is gone.
    /// C: region.c:expire_gas_cloud()
    fn expire_gas_cloud(&mut self, reg: usize, within: &mut bool, seen: &mut i32) -> bool {
        let region = &mut self.level.regions[reg];
        if region.arg >= 5 {
            region.arg /= 2;
            region.ttl = 2;
            return false;
        }
        let spots = region.spots();
        // All its spots stop blocking sight before any is looked at.
        for &(x, y) in &spots {
            if self.does_block(x, y) == 0 {
                self.unblock_point(x, y);
            }
        }
        if !self.blind() && !self.hero.uswallow {
            for &(x, y) in &spots {
                if self.u_at(x, y) {
                    *within = true;
                } else if self.vision.cansee(x, y) {
                    *seen += 1;
                }
            }
        }
        true
    }

    /// Takes region `reg` off the level.
    /// C: region.c:remove_region()
    pub fn remove_region(&mut self, reg: usize) {
        let region = self.level.regions.swap_remove(reg);
        if !region.visible {
            return;
        }
        let spots = region.spots();
        let uinwater = std::mem::take(&mut self.hero.uinwater);
        for &(x, y) in &spots {
            if crate::teleport::isok(x, y) && self.does_block(x, y) == 0 {
                self.unblock_point(x, y);
            }
        }
        self.hero.uinwater = uinwater;
        if !self.blind() {
            for &(x, y) in &spots {
                if crate::teleport::isok(x, y) && self.vision.cansee(x, y) {
                    self.newsym(x, y);
                }
            }
        }
    }

    /// What being inside gas cloud `reg` does to the hero each turn.
    /// C: region.c:inside_gas_cloud(), for the hero.
    fn hero_inside_gas_cloud(&mut self, reg: usize) {
        let region = &mut self.level.regions[reg];
        // Fog clouds maintain gas clouds.
        if region.ttl < 20 && self.hero.umonnum == crate::tables::ids::PM_FOG_CLOUD {
            region.ttl += 5;
        }
        assert!(region.arg < 1, "poison gas is not ported yet");
    }

    /// The damage region `reg` does each turn.
    /// C: region.c:reg_damg()
    pub fn reg_damg(&self, reg: usize) -> i32 {
        let region = &self.level.regions[reg];
        if !region.visible || region.ttl == -2 {
            0
        } else {
            region.arg
        }
    }

    /// What visible region `reg` is a cloud of.
    pub(crate) fn cloud_kind(&self, reg: usize) -> &'static str {
        if self.reg_damg(reg) > 0 {
            "poison gas"
        } else {
            "vapor"
        }
    }

    /// Whether the level has any visible region.
    /// C: region.c:any_visible_region()
    pub fn any_visible_region(&self) -> bool {
        self.level.regions.iter().any(|r| r.visible && r.ttl != -2)
    }
}
