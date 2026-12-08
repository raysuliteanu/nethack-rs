//! The hero's position and load (`hack.c`), and what arriving at a spot
//! does (`pickup.c`'s autopickup), as far as a new game reaches them.
//! Moving, running and travel are Phase 7.1.

use crate::game::Game;
use crate::level::{ROOM_OFFSET, RoomKind};

/// C `UNENCUMBERED`, `OVERLOADED`: the hero's load, from none to too much
/// to move.
pub const UNENCUMBERED: i32 = 0;
pub const OVERLOADED: i32 = 5;

/// A C room-number string (`u.urooms` and the like): up to four room
/// numbers, then NULs.
pub type RoomString = [u8; 5];

/// The room numbers in `s`, up to its first NUL.
fn room_chars(s: &RoomString) -> &[u8] {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    &s[..end]
}

/// `chars` as a C room-number string.
fn to_room_string(chars: &[u8]) -> RoomString {
    let mut s = [0; 5];
    s[..chars.len()].copy_from_slice(chars);
    s
}

impl Game {
    /// Records which rooms and shops the hero is in, has just entered and
    /// has just left; `newlev` clears them for a new level.
    /// C: hack.c:move_update()
    pub fn move_update(&mut self, newlev: bool) {
        let h = &mut self.hero;
        h.urooms0 = h.urooms;
        h.ushops0 = h.ushops;
        if newlev {
            h.urooms = [0; 5];
            h.uentered = [0; 5];
            h.ushops = [0; 5];
            h.ushops_entered = [0; 5];
            h.ushops_left = h.ushops0;
            return;
        }
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        let urooms = self.level.in_rooms(ux, uy, None);
        let urooms0 = self.hero.urooms0;
        let ushops0 = self.hero.ushops0;
        let (mut entered, mut shops, mut shops_entered) = (Vec::new(), Vec::new(), Vec::new());
        for &c in &urooms {
            if !room_chars(&urooms0).contains(&c) {
                entered.push(c);
            }
            let is_shop = self
                .level
                .room_by_c_index(usize::from(c - ROOM_OFFSET))
                .is_some_and(|room| room.kind >= RoomKind::Shop);
            if is_shop {
                shops.push(c);
                if !room_chars(&ushops0).contains(&c) {
                    shops_entered.push(c);
                }
            }
        }
        let left: Vec<u8> = room_chars(&ushops0)
            .iter()
            .copied()
            .filter(|c| !shops.contains(c))
            .collect();
        let h = &mut self.hero;
        h.urooms = to_room_string(&urooms);
        h.uentered = to_room_string(&entered);
        h.ushops = to_room_string(&shops);
        h.ushops_entered = to_room_string(&shops_entered);
        h.ushops_left = to_room_string(&left);
    }

    /// Updates the rooms the hero is in and reacts to entering one: shops,
    /// special rooms and Minetown. Entering an ordinary or themed room
    /// does nothing; the rest says something, which needs messages
    /// (Phase 5.5.6), and panics until then.
    /// C: hack.c:check_special_room()
    pub fn check_special_room(&mut self, newlev: bool) {
        self.move_update(newlev);
        assert!(
            room_chars(&self.hero.ushops0).is_empty(),
            "u_left_shop() is not ported yet"
        );
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        assert!(
            !(self.level.has_town
                && !self.context.achieveo.minetn_reached
                && self.topology.in_mines(self.hero.level)
                && self.level.in_town(crate::level::Coord { x: ux, y: uy })),
            "record_achievement() is not ported yet"
        );
        let entered = self.hero.uentered;
        if room_chars(&entered).is_empty() && room_chars(&self.hero.ushops_entered).is_empty() {
            return;
        }
        assert!(
            room_chars(&self.hero.ushops_entered).is_empty(),
            "u_entered_shop() is not ported yet"
        );
        for &c in room_chars(&entered) {
            let kind = self
                .level
                .room_by_c_index(usize::from(c - ROOM_OFFSET))
                .map(|room| room.kind);
            assert!(
                matches!(kind, Some(RoomKind::Ordinary | RoomKind::Themed)),
                "entering a special room is not ported yet"
            );
        }
    }

    /// The hero's load level, from `UNENCUMBERED` to `OVERLOADED`, with
    /// `xtra_wt` more carried.
    /// C: hack.c:calc_capacity()
    pub fn calc_capacity(&mut self, xtra_wt: i32) -> i32 {
        let wt = self.inv_weight() + xtra_wt;
        if wt <= 0 {
            return UNENCUMBERED;
        }
        if self.wc <= 1 {
            return OVERLOADED;
        }
        let cap = (wt * 2 / self.wc) + 1;
        cap.min(OVERLOADED)
    }

    /// C: hack.c:near_capacity()
    pub fn near_capacity(&mut self) -> i32 {
        self.calc_capacity(0)
    }

    /// Notes a change in the hero's load. The message it gives needs
    /// messages (Phase 5.5.6) and panics until then.
    /// C: pickup.c:encumber_msg()
    pub fn encumber_msg(&mut self) {
        let newcap = self.near_capacity();
        assert!(
            newcap == self.oldcap,
            "encumbrance messages are not ported yet"
        );
        self.oldcap = newcap;
    }

    /// Picks up what is at the hero's spot when the hero arrives
    /// (`what` > 0). With nothing there, C describes the spot (with the
    /// `mention_decor` option) and reads any engraving; autopickup itself
    /// and engravings need messages and panic until they are ported.
    /// C: pickup.c:pickup()
    pub fn pickup(&mut self, what: i32) -> i32 {
        assert!(what > 0, "picking up by command is not ported yet");
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        let obj_here = self.level.obj_at[ux as usize * crate::level::ROWNO + uy as usize].is_some();
        if self.context.nopick || !obj_here || self.is_pool(ux, uy) || self.is_lava(ux, uy) {
            assert!(
                !self.flags.mention_decor,
                "describe_decor() is not ported yet"
            );
            assert!(
                self.engr_at(ux, uy).is_none(),
                "read_engr_at() is not ported yet"
            );
            return 0;
        }
        panic!("autopickup is not ported yet");
    }
}
