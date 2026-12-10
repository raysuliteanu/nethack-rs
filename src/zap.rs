//! Wands and rays (`zap.c`): so far only what engraving with a wand needs
//! (the rest is Phase 7.4.4).

use crate::game::{Game, ObjectId};
use crate::tables::ids::*;

/// C `WAND_BACKFIRE_CHANCE`: one in this many zaps of a cursed wand.
pub const WAND_BACKFIRE_CHANCE: i32 = 100;
/// C `WAND_WREST_CHANCE`: one in this many tries gets a last charge.
const WAND_WREST_CHANCE: i32 = 121;

impl Game {
    /// Whether `wand` has a charge to zap, which is used up.
    /// C: zap.c:zappable()
    pub fn zappable(&mut self, wand: ObjectId) -> bool {
        let spe = self.objs.get(wand).spe;
        if spe < 0 || (spe == 0 && self.rng.rn2(WAND_WREST_CHANCE) != 0) {
            return false;
        }
        if spe == 0 {
            self.you("wrest one last charge from the worn-out wand.");
        }
        self.objs.get_mut(wand).spe -= 1;
        true
    }

    /// Discovers wand `obj`'s type, its effect having been observed.
    /// C: zap.c:learnwand()
    pub fn learnwand(&mut self, obj: ObjectId) {
        let o = self.objs.get(obj);
        if o.oclass == SPBOOK_CLASS {
            return;
        }
        let otyp = o.otyp;
        if self.objects.classes[otyp as usize].name_known {
            self.observe_object(obj);
        } else {
            if !self.blind() {
                self.observe_object(obj);
            }
            if self.objs.get(obj).dknown {
                self.makeknown(otyp);
            }
        }
        self.update_inventory();
    }

    /// Zaps wand `obj`, which needs no direction.
    /// C: zap.c:zapnodir()
    pub fn zapnodir(&mut self, obj: ObjectId) {
        let otyp = self.objs.get(obj).otyp;
        panic!("zapping object type {otyp} is Phase 7.4.4");
    }

    /// Blows up cursed wand `obj`.
    /// C: read.c:wand_explode()
    pub fn wand_explode(&mut self, _obj: ObjectId, _chg: i32) {
        panic!("a wand exploding is Phase 7.4.4");
    }
}
