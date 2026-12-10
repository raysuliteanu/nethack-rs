//! The hero's inventory and what is here (`invent.c`): showing the
//! inventory (`i`) and looking at the hero's spot (`:`). Picking items,
//! `getobj()` and the rest of the file are Phase 7.3.

use crate::cmd::ECMD_OK;
use crate::game::{Game, ObjectId};
use crate::level::{Coord, Terrain};
use crate::objnam::{an, vtense};
use crate::tables::DEFSYMS;
use crate::tables::ids::*;
use crate::window::{TextAttribute, WindowId};
use crate::windows::{MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, NO_COLOR, PICK_NONE, PICK_ONE};

/// C `names[]`: the inventory headings for each object class.
const CLASS_NAMES: [&str; 18] = [
    "",
    "Illegal objects",
    "Weapons",
    "Armor",
    "Rings",
    "Amulets",
    "Tools",
    "Comestibles",
    "Potions",
    "Scrolls",
    "Spellbooks",
    "Wands",
    "Coins",
    "Gems/Stones",
    "Boulders/Statues",
    "Iron balls",
    "Chains",
    "Venoms",
];

/// C `SORTLOOT_*` (`hack.h`).
const SORTLOOT_PACK: u32 = 0x01;
const SORTLOOT_INVLET: u32 = 0x02;
const SORTLOOT_LOOT: u32 = 0x04;

/// C `sizeof (struct sortloot_item)` on the 64-bit lanes: two pointers,
/// an `int` and four `xint16`s.
const SORTLOOT_ITEM_C_SIZE: usize = 32;

/// One object being sorted; the original C type is `struct sortloot_item`
/// (`Loot`). The object name C keeps for alphabetizing is only used with
/// `SORTLOOT_LOOT`, which is not ported.
#[derive(Clone, Copy, Debug)]
struct Loot {
    obj: ObjectId,
    indx: i32,
    orderclass: i16,
    subclass: i16,
    disco: i16,
}

/// C `invletter_value()`: '$' first, then 'a'-'z', 'A'-'Z' and '#'.
fn invletter_value(c: u8) -> i32 {
    const INVLET_BASIC: i32 = 52;
    match c {
        b'a'..=b'z' => i32::from(c - b'a') + 2,
        b'A'..=b'Z' => i32::from(c - b'A') + 2 + 26,
        b'$' => 1,
        b'#' => 1 + INVLET_BASIC + 1,
        _ => 1 + INVLET_BASIC + 1 + 1,
    }
}

impl Game {
    /// Sets how `obj` sorts: by class, subclass and discovery state.
    /// C: invent.c:loot_classify()
    fn loot_classify(&mut self, item: &mut Loot) {
        // C `def_srt_order[]`, used without the sortpack option.
        const DEF_SRT_ORDER: [i8; 15] = [
            COIN_CLASS,
            AMULET_CLASS,
            RING_CLASS,
            WAND_CLASS,
            POTION_CLASS,
            SCROLL_CLASS,
            SPBOOK_CLASS,
            GEM_CLASS,
            FOOD_CLASS,
            TOOL_CLASS,
            WEAPON_CLASS,
            ARMOR_CLASS,
            ROCK_CLASS,
            BALL_CLASS,
            CHAIN_CLASS,
        ];
        let obj = item.obj;
        if !self.blind() {
            // xname() does this; sorting wants it sooner.
            self.observe_object(obj);
        }
        let o = self.objs.get(obj);
        let (otyp, oclass) = (o.otyp, o.oclass);
        let ocl = &self.objects.classes[otyp as usize];
        let discovered = ocl.name_known;
        let seen = o.dknown;

        let inv_order: Vec<i8> = self
            .flags
            .inv_order
            .iter()
            .take_while(|&&c| c != 0)
            .copied()
            .collect();
        let classorder: &[i8] = if self.flags.sortpack {
            &inv_order
        } else {
            &DEF_SRT_ORDER
        };
        item.orderclass = match classorder.iter().position(|&c| c == oclass) {
            Some(p) => 1 + p as i16,
            None => 1 + classorder.len() as i16 + i16::from(oclass != VENOM_CLASS),
        };

        item.subclass = match oclass {
            ARMOR_CLASS => {
                // A different order from the ARM_* values.
                const ARMCAT: [i16; 8] = [7, 4, 1, 2, 3, 5, 6, 8];
                let k = ocl.subtyp;
                ARMCAT[if (0..7).contains(&k) { k as usize } else { 7 }]
            }
            WEAPON_CLASS => {
                let k = ocl.subtyp;
                if k < 0 {
                    if (-P_CROSSBOW..=-P_BOW).contains(&k) {
                        1
                    } else {
                        3
                    }
                } else if (P_BOW..=P_CROSSBOW).contains(&k) {
                    2
                } else if k == P_SPEAR || k == P_DAGGER || k == P_KNIFE {
                    4
                } else if !(P_POLEARMS..=P_LANCE).contains(&k) {
                    5
                } else {
                    6
                }
            }
            TOOL_CLASS => {
                if seen && discovered && (otyp == BAG_OF_TRICKS || otyp == HORN_OF_PLENTY) {
                    2
                } else if Self::is_container(otyp) {
                    1
                } else if matches!(
                    otyp,
                    WOODEN_FLUTE
                        | MAGIC_FLUTE
                        | TOOLED_HORN
                        | FROST_HORN
                        | FIRE_HORN
                        | WOODEN_HARP
                        | MAGIC_HARP
                        | BUGLE
                        | LEATHER_DRUM
                        | DRUM_OF_EARTHQUAKE
                        | HORN_OF_PLENTY
                ) {
                    3
                } else {
                    4
                }
            }
            FOOD_CLASS => match otyp {
                SLIME_MOLD => 1,
                TIN => 3,
                EGG => 4,
                CORPSE => 5,
                _ => {
                    if o.globby {
                        6
                    } else {
                        2
                    }
                }
            },
            GEM_CLASS => match ocl.material {
                GEMSTONE => {
                    if !seen {
                        1
                    } else if !discovered {
                        2
                    } else {
                        3
                    }
                }
                GLASS => {
                    if !seen {
                        1
                    } else if !discovered {
                        2
                    } else {
                        4
                    }
                }
                _ => {
                    if !seen {
                        5
                    } else if otyp != ROCK {
                        if !discovered { 6 } else { 7 }
                    } else {
                        8
                    }
                }
            },
            _ => 1,
        };
        // The type's #call name (C `oc_uname`, which would give 3) is not
        // ported.
        item.disco = if !seen {
            1
        } else if discovered || self.objects.description(otyp as usize).is_none() {
            4
        } else {
            2
        };
    }

    /// The objects of the list starting at `first`, in sorted order.
    /// C: invent.c:sortloot()
    /// C: invent.c:sortloot_cmp()
    fn sortloot(&mut self, first: Option<ObjectId>, mode: u32) -> Vec<ObjectId> {
        let mut items = Vec::new();
        let mut o = first;
        while let Some(obj) = o {
            items.push(Loot {
                obj,
                indx: items.len() as i32,
                orderclass: 0,
                subclass: 0,
                disco: 0,
            });
            o = self.objs.get(obj).nobj;
        }
        if mode != 0 && items.len() > 1 {
            assert!(
                mode & SORTLOOT_LOOT == 0,
                "sorting by name is not ported yet"
            );
            // The comparison classifies each object the first time it
            // compares it, which observes it then; C's qsort() decides
            // that order.
            let classes = std::cell::RefCell::new(vec![None::<Loot>; items.len()]);
            let game = std::cell::RefCell::new(&mut *self);
            let classify = |item: &Loot| -> Loot {
                let mut classes = classes.borrow_mut();
                *classes[item.indx as usize].get_or_insert_with(|| {
                    let mut it = *item;
                    game.borrow_mut().loot_classify(&mut it);
                    it
                })
            };
            crate::c_qsort::c_qsort(&mut items, SORTLOOT_ITEM_C_SIZE, |a, b| {
                if mode & (SORTLOOT_PACK | SORTLOOT_INVLET) != SORTLOOT_INVLET {
                    let (a, b) = (classify(a), classify(b));
                    if a.orderclass != b.orderclass {
                        return i32::from(a.orderclass - b.orderclass);
                    }
                    if mode & SORTLOOT_INVLET == 0 {
                        if a.subclass != b.subclass {
                            return i32::from(a.subclass - b.subclass);
                        }
                        if a.disco != b.disco {
                            return i32::from(a.disco - b.disco);
                        }
                    }
                }
                if mode & SORTLOOT_INVLET != 0 {
                    let g = game.borrow();
                    let va = invletter_value(g.objs.get(a.obj).invlet as u8);
                    let vb = invletter_value(g.objs.get(b.obj).invlet as u8);
                    if va != vb {
                        return va - vb;
                    }
                }
                a.indx - b.indx
            });
        }
        items.into_iter().map(|l| l.obj).collect()
    }

    /// How many objects (stacks, or with `quantity` items) container
    /// `container` holds: all of them with `everything`, else the unpaid
    /// ones (shops are Phase 8.6); with `nested`, inside its containers
    /// too.
    /// C: invent.c:count_contents()
    pub fn count_contents(
        &self,
        container: ObjectId,
        nested: bool,
        quantity: bool,
        everything: bool,
        newdrop: bool,
    ) -> i64 {
        assert!(
            everything || newdrop,
            "counting unpaid contents in shops is Phase 8.6"
        );
        let mut count = 0;
        let mut o = self.objs.get(container).cobj;
        while let Some(otmp) = o {
            let ob = self.objs.get(otmp);
            if nested && ob.cobj.is_some() {
                count += self.count_contents(otmp, nested, quantity, everything, newdrop);
            }
            if everything || ob.unpaid {
                count += if quantity { ob.quan } else { 1 };
            }
            o = ob.nobj;
        }
        count
    }

    /// The inventory heading for object class `let_`.
    /// C: invent.c:let_to_name()
    fn let_to_name(&self, let_: i8, unpaid: bool, showsym: bool) -> String {
        assert!(
            (1..MAXOCLASSES).contains(&let_),
            "the contained-items heading is not ported yet"
        );
        assert!(!showsym, "class symbols in headings are not ported yet");
        let class_name = CLASS_NAMES[let_ as usize];
        if unpaid {
            format!("Unpaid {class_name}")
        } else {
            class_name.to_owned()
        }
    }

    /// Shows the inventory as a menu to pick from, and returns the
    /// letter picked, 0 for none or ESC when dismissed. Only the full
    /// inventory is ported; a subset (`lets`), an extra choice, wizard
    /// mode identification and the permanent inventory window are Phase
    /// 7.3.
    /// C: invent.c:display_pickinv()
    fn display_pickinv(&mut self, want_reply: bool) -> u8 {
        assert!(
            !(self.wizard && self.iflags.override_id != 0),
            "wizard mode identification is not ported yet"
        );
        assert!(
            want_reply,
            "the permanent inventory window is not ported yet"
        );
        if self.cached_pickinv_win == WindowId::ERROR {
            self.cached_pickinv_win = self.window.create_window(crate::window::WindowKind::Menu);
        }
        let win = self.cached_pickinv_win;
        assert!(
            self.flags.sortloot != b'i' as i8,
            "the in-use inventory is not ported yet"
        );

        let mut n = match self.invent {
            None => 0,
            Some(o) if self.objs.get(o).nobj.is_none() => 1,
            Some(_) => 2,
        };
        if n == 1 {
            n += 1;
        }
        if n == 0 {
            self.pline("Not carrying anything.");
            return 0;
        }
        assert!(
            self.flags.invlet_constant,
            "reassigning inventory letters is not ported yet"
        );

        let mut sortflags = if self.flags.sortloot == b'f' as i8 {
            SORTLOOT_LOOT
        } else {
            SORTLOOT_INVLET
        };
        if self.flags.sortpack {
            sortflags |= SORTLOOT_PACK;
        }
        let sorted = self.sortloot(self.invent, sortflags);

        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        let inv_order: Vec<i8> = self
            .flags
            .inv_order
            .iter()
            .take_while(|&&c| c != 0)
            .copied()
            .collect();
        // With sortpack, one pass per class in inv_order, then venom; else
        // one pass over everything.
        let passes: Vec<Option<i8>> = if self.flags.sortpack {
            inv_order
                .iter()
                .map(|&c| Some(c))
                .chain(std::iter::once(Some(VENOM_CLASS)))
                .collect()
        } else {
            vec![None]
        };
        for class in passes {
            let mut classcount = 0;
            for &otmp in &sorted {
                let (oclass, ilet) = {
                    let o = self.objs.get(otmp);
                    (o.oclass, o.invlet as u8)
                };
                if class.is_some_and(|c| oclass != c) {
                    continue;
                }
                if self.flags.sortpack && classcount == 0 {
                    let header = self.let_to_name(class.expect("sortpack"), false, false);
                    self.add_menu_heading(win, &header);
                    classcount += 1;
                }
                let tmpglyph = self.obj_to_glyph(otmp);
                let formattedobj = self.doname(otmp);
                self.add_menu(
                    win,
                    tmpglyph,
                    ilet,
                    0,
                    TextAttribute::NONE.0,
                    NO_COLOR,
                    &formattedobj,
                    MENU_ITEMFLAGS_NONE,
                    true,
                );
            }
        }
        assert!(
            !(self.iflags.force_invmenu && want_reply),
            "the force_invmenu choices are not ported yet"
        );
        self.window.end_menu(win, None);
        let n = self.select_menu(win, if want_reply { PICK_ONE } else { PICK_NONE });
        match n {
            None => 0x1b,
            Some(picks) => {
                assert!(picks.is_empty(), "picking from the inventory is Phase 7.3");
                0
            }
        }
    }

    /// C: invent.c:display_inventory()
    fn display_inventory(&mut self, want_reply: bool) -> u8 {
        // C first takes a queued key (the command queue is Phase 7.1).
        self.display_pickinv(want_reply)
    }

    /// Shows the inventory and acts on the item picked.
    /// C: invent.c:dispinv_with_action()
    fn dispinv_with_action(&mut self) -> i32 {
        let menumode = true;
        let save_force_invmenu = self.iflags.force_invmenu;
        self.iflags.force_invmenu = false;
        let c = self.display_inventory(menumode);
        self.iflags.force_invmenu = save_force_invmenu;
        assert!(c == 0 || c == 0x1b, "item actions are Phase 7.3");
        ECMD_OK
    }

    /// The `i` command.
    /// C: invent.c:ddoinv()
    pub fn ddoinv(&mut self) -> i32 {
        self.dispinv_with_action()
    }

    /// The name of the dungeon feature at (`x`, `y`), if any.
    /// C: invent.c:dfeature_at()
    pub fn dfeature_at(&self, x: i16, y: i16) -> Option<String> {
        const D_NODOOR: u8 = 0;
        const D_ISOPEN: u8 = 2;
        const D_BROKEN: u8 = 1;
        let lev = *self.level.cell(Coord { x, y }).expect("a map position");
        let ltyp = lev.terrain;
        let mut cmap: Option<u32> = None;
        let mut dfeature: Option<String> = None;
        let stway = self
            .level
            .stairs
            .iter()
            .find(|s| s.position == Coord { x, y });

        if ltyp == Terrain::Door {
            match lev.doormask {
                D_NODOOR => cmap = Some(S_ndoor),
                D_ISOPEN => cmap = Some(S_vodoor),
                D_BROKEN => dfeature = Some("broken door".to_owned()),
                _ => cmap = Some(S_vcdoor),
            }
            // C: dbridge.c:is_drawbridge_wall(), for a door.
            let near_bridge = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|(dx, dy)| {
                self.level
                    .cell(Coord {
                        x: x + dx,
                        y: y + dy,
                    })
                    .is_ok_and(|c| {
                        matches!(c.terrain, Terrain::DrawbridgeUp | Terrain::DrawbridgeDown)
                    })
            });
            assert!(!near_bridge, "drawbridge portcullises are not ported yet");
        } else if ltyp == Terrain::Fountain {
            cmap = Some(S_fountain);
        } else if ltyp == Terrain::Throne {
            cmap = Some(S_throne);
        } else if self.is_lava(x, y) {
            cmap = Some(S_lava);
        } else if self.is_ice(x, y) {
            panic!("describing ice is not ported yet");
        } else if self.is_pool(x, y) {
            dfeature = Some("pool of water".to_owned());
        } else if ltyp == Terrain::Sink {
            cmap = Some(S_sink);
        } else if ltyp == Terrain::Altar {
            panic!("describing altars is not ported yet");
        } else if let Some(stway) = stway {
            dfeature = Some(self.stairs_description(stway, true));
        } else if ltyp == Terrain::DrawbridgeDown {
            cmap = Some(S_vodbridge);
        } else if ltyp == Terrain::DrawbridgeWall {
            cmap = Some(S_vcdbridge);
        } else if ltyp == Terrain::Grave {
            cmap = Some(S_grave);
        } else if ltyp == Terrain::Tree {
            cmap = Some(S_tree);
        } else if ltyp == Terrain::IronBars {
            dfeature = Some("set of iron bars".to_owned());
        }
        if let Some(cmap) = cmap {
            dfeature = DEFSYMS[cmap as usize].explanation.map(str::to_owned);
        }
        dfeature
    }

    /// What the hero calls stairway `sway`: "staircase" (with `stcase`)
    /// or "stairs", or "ladder", up or down, and where to.
    /// C: stairs.c:stairs_description()
    pub fn stairs_description(&self, sway: &crate::level::Stairway, stcase: bool) -> String {
        let tolev = sway.destination;
        let stairs = if sway.is_ladder {
            "ladder"
        } else if stcase {
            "staircase"
        } else {
            "stairs"
        };
        let updown = if sway.up { "up" } else { "down" };
        // C: stairs.c:known_branch_stairs()
        let known_branch = tolev.dungeon != self.hero.level.dungeon && sway.traversed;
        if !known_branch {
            let out = format!("{stairs} {updown}");
            if sway.traversed {
                panic!("the destination of traversed stairs is not ported yet");
            }
            out
        } else if self.hero.level.dungeon == 0 && self.hero.level.level == 1 && sway.up {
            assert!(
                !self.hero.uhave.amulet,
                "the Amulet's way up is not ported yet"
            );
            format!("{stairs} {updown} out of the dungeon")
        } else {
            let dname = &self.topology.dungeons[tolev.dungeon as usize]
                .definition
                .name;
            format!("branch {stairs} {updown} to {dname}").replace("The ", "the ")
        }
    }

    /// Looks at what is at the hero's spot. `obj_cnt` above 0 means
    /// autopickup is running; `lookhere_flags` are C's `LOOKHERE_*`.
    /// C: invent.c:look_here()
    pub fn look_here(&mut self, obj_cnt: i32, lookhere_flags: u32) -> i32 {
        const LOOKHERE_PICKED_SOME: u32 = 1;
        const LOOKHERE_SKIP_DFEATURE: u32 = 2;
        let blind = self.blind();
        let verb = if blind { "feel" } else { "see" };
        let picked_some = lookhere_flags & LOOKHERE_PICKED_SOME != 0;
        let skip_dfeature = lookhere_flags & LOOKHERE_SKIP_DFEATURE != 0;
        let skip_objects = self.flags.pile_limit > 0 && obj_cnt >= self.flags.pile_limit;
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        // C first handles a hero inside an engulfer, which nothing ported
        // makes.
        if !skip_objects {
            let reg = self.visible_region_at(ux, uy);
            let trap = self
                .t_at(Coord { x: ux, y: uy })
                .filter(|&t| self.level.traps[t].seen);
            let mut here = Vec::new();
            if let Some(r) = reg {
                here.push(format!("a {} cloud", self.cloud_kind(r)));
            }
            if let Some(t) = trap {
                let ttyp = self.level.traps[t].ttyp;
                here.push(an(&self.trapname(ttyp, false)));
            }
            if !here.is_empty() {
                self.there(&format!("is {} here.", here.join(" and ")));
            }
        }

        let otmp = self.level.obj_at[ux as usize * crate::level::ROWNO + uy as usize];
        let dfeature = self.dfeature_at(ux, uy);
        assert!(!blind, "feeling around blind is not ported yet");

        let mut fbuf = String::new();
        if let Some(df) = dfeature.as_deref()
            && !skip_dfeature
        {
            let p = df.find(' ').map(|i| &df[i..]);
            let article = !(df == "molten lava"
                || df == "iron bars"
                || df == "ice"
                || df.starts_with("frozen ")
                || p.is_some_and(|p| crate::hacklib::strcmpi(p.as_bytes(), b" ice") == 0));
            let df = if article { an(df) } else { df.to_owned() };
            fbuf = format!("There {} {df} here.", vtense(Some(&df), "are"));
        }

        if otmp.is_none() || self.is_lava(ux, uy) || self.is_pool(ux, uy) {
            if dfeature.is_some() && !skip_dfeature {
                self.pline(&fbuf);
            }
            self.read_engr_at(ux, uy);
            if !skip_objects && (blind || dfeature.is_none()) {
                self.you(&format!("{verb} no objects here."));
            }
            return ECMD_OK;
        }
        let otmp = otmp.expect("objects here");
        // Not blind (asserted above), the hero feels no cockatrice
        // corpse (will_feel_cockatrice()).
        if skip_objects {
            if dfeature.is_some() && !skip_dfeature {
                self.pline(&fbuf);
            }
            self.read_engr_at(ux, uy);
            if obj_cnt == 1 && self.objs.get(otmp).quan == 1 {
                self.there(&format!(
                    "is {} object here.",
                    if picked_some { "another" } else { "an" }
                ));
            } else {
                let how_many = if obj_cnt == 2 {
                    "two"
                } else if obj_cnt < 5 {
                    "a few"
                } else if obj_cnt < 10 {
                    "several"
                } else {
                    "many"
                };
                self.there(&format!(
                    "are {how_many}{} objects here.",
                    if picked_some { " more" } else { "" }
                ));
            }
        } else if self.objs.get(otmp).nexthere.is_none() {
            if dfeature.is_some() && !skip_dfeature {
                self.pline(&fbuf);
            }
            self.read_engr_at(ux, uy);
            let name = self.doname_with_price(otmp);
            self.you(&format!("{verb} here {name}."));
            self.iflags.last_msg = PLNMSG_ONE_ITEM_HERE;
            assert!(
                self.objs.get(otmp).otyp != CORPSE,
                "feeling cockatrice corpses is not ported yet"
            );
        } else {
            let msgwin = self.windows.message;
            self.window.display_window(msgwin, false);
            let tmpwin = self.window.create_window(crate::window::WindowKind::Menu);
            if dfeature.is_some() && !skip_dfeature {
                self.window
                    .put_string(tmpwin, crate::window::TextAttribute::NONE, &fbuf);
                self.window
                    .put_string(tmpwin, crate::window::TextAttribute::NONE, "");
            }
            let buf = format!(
                "{} that {} here:",
                if picked_some {
                    "Other things"
                } else {
                    "Things"
                },
                if blind { "you feel" } else { "are" }
            );
            self.window
                .put_string(tmpwin, crate::window::TextAttribute::NONE, &buf);
            let mut o = Some(otmp);
            while let Some(obj) = o {
                let name = self.doname_with_price(obj);
                self.window
                    .put_string(tmpwin, crate::window::TextAttribute::NONE, &name);
                o = self.objs.get(obj).nexthere;
            }
            self.window.display_window(tmpwin, true);
            self.window.destroy_window(tmpwin);
            self.read_engr_at(ux, uy);
        }
        ECMD_OK
    }

    /// The `:` command.
    /// C: invent.c:dolook()
    pub fn dolook(&mut self) -> i32 {
        // C hides MSGTYPE=norep and noshow around this; no patterns can be
        // set yet.
        self.look_here(0, 0)
    }
}

/// C `PLNMSG_ONE_ITEM_HERE`.
const PLNMSG_ONE_ITEM_HERE: i32 = 1;
