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

impl Default for Region {
    fn default() -> Self {
        Self::new()
    }
}

impl Game {
    /// Adds `region` to the level, with the monsters inside it.
    ///
    /// C also blocks vision through a visible region and redraws it; the
    /// port has no vision state yet, and redrawing is display only.
    /// C: region.c:add_region()
    /// C: region.c:add_mon_to_reg()
    /// C: region.c:mon_in_region()
    pub fn add_region(&mut self, mut region: Region) {
        let b = region.bounding_box;
        for x in b.lx..=b.hx {
            for y in b.ly..=b.hy {
                if !crate::teleport::isok(x, y) || !region.contains(x, y) {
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
        self.level.regions.push(region);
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
        // End of life, done backward because the list changes.
        for i in (0..self.level.regions.len()).rev() {
            if self.level.regions[i].ttl == 0 {
                assert!(
                    self.level.regions[i].expire_f == NO_CALLBACK,
                    "a gas cloud's expiry is Phase 7.2"
                );
                panic!("remove_region() is Phase 7.2");
            }
        }
        for region in &mut self.level.regions {
            if region.ttl > 0 {
                region.ttl -= 1;
            }
            assert!(
                region.inside_f == NO_CALLBACK,
                "a gas cloud's effects are Phase 7.2"
            );
        }
    }
}
