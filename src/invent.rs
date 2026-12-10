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
/// (`Loot`).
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

    /// The name `obj` sorts by: without its prefixes or given name.
    /// C: invent.c:loot_xname()
    fn loot_xname(&mut self, obj: ObjectId) -> String {
        let saved = self.objs.get(obj).clone();
        let o = self.objs.get_mut(obj);
        if o.oclass == POTION_CLASS {
            // C `odiluted`.
            o.oeroded = 0;
            if o.otyp == POT_WATER {
                o.blessed = false;
                o.cursed = false;
            }
        }
        if o.otyp == TOWEL {
            o.spe = 0;
        }
        if o.globby {
            // The weight of a fresh glob.
            o.owt = 20;
        }
        if o.oartifact == 0
            && let Some(x) = o.oextra.as_mut()
        {
            x.oname = None;
        }
        let save_debug = std::mem::take(&mut self.wizard);
        let mut res = self.cxname_singular(obj);
        self.wizard = save_debug;
        let o = self.objs.get_mut(obj);
        o.oeroded = saved.oeroded;
        o.blessed = saved.blessed;
        o.cursed = saved.cursed;
        o.spe = saved.spe;
        o.owt = saved.owt;
        o.oextra = saved.oextra;
        // Wet towels first, and small globs.
        if o.otyp == TOWEL {
            res.push(match o.spe {
                3.. => 'x',
                1..=2 => 'y',
                _ => 'z',
            });
        }
        if o.globby {
            res.push(match o.owt {
                0..=100 => 'a',
                101..=300 => 'b',
                301..=500 => 'c',
                _ => 'd',
            });
        }
        res
    }

    /// Orders two objects of the same name for a loot menu, most
    /// interesting first.
    /// C: invent.c:sortloot_cmp()
    fn loot_quality_cmp(&self, obj1: ObjectId, obj2: ObjectId) -> i32 {
        let (o1, o2) = (self.objs.get(obj1), self.objs.get(obj2));
        let bucx = |o: &crate::obj::Obj| match (o.bknown, o.blessed, o.cursed) {
            (false, ..) => 0,
            (_, true, _) => 3,
            (_, _, false) => 2,
            _ => 1,
        };
        let erosion = |o: &crate::obj::Obj| i32::from(o.oeroded.max(o.oeroded2));
        let proof = |o: &crate::obj::Obj| i32::from(o.rknown && o.oerodeproof);
        let diffs = [
            bucx(o2) - bucx(o1),
            i32::from(o2.greased) - i32::from(o1.greased),
            erosion(o1) - erosion(o2),
            proof(o2) - proof(o1),
        ];
        if let Some(&d) = diffs.iter().find(|&&d| d != 0) {
            return d;
        }
        if self.objects.classes[o1.otyp as usize].uses_known && o1.oclass != FOOD_CLASS {
            let spe = |o: &crate::obj::Obj| if o.known { i32::from(o.spe) } else { -1000 };
            return spe(o2) - spe(o1);
        }
        0
    }

    /// Objects `objs`, in sorted order.
    /// C: invent.c:sortloot()
    /// C: invent.c:sortloot_cmp()
    fn sortloot(&mut self, objs: &[ObjectId], mode: u32) -> Vec<ObjectId> {
        let mut items: Vec<Loot> = objs
            .iter()
            .enumerate()
            .map(|(i, &obj)| Loot {
                obj,
                indx: i as i32,
                orderclass: 0,
                subclass: 0,
                disco: 0,
            })
            .collect();
        if mode != 0 && items.len() > 1 {
            // Names, like classes, are made when first compared.
            let names = std::cell::RefCell::new(vec![None::<String>; items.len()]);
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
                if mode & SORTLOOT_LOOT != 0 {
                    let mut names = names.borrow_mut();
                    let mut g = game.borrow_mut();
                    for item in [a, b] {
                        names[item.indx as usize].get_or_insert_with(|| g.loot_xname(item.obj));
                    }
                    let name = |item: &Loot| {
                        names[item.indx as usize]
                            .as_ref()
                            .expect("just made")
                            .as_bytes()
                    };
                    let d = crate::hacklib::strcmpi(name(a), name(b));
                    if d != 0 {
                        return d;
                    }
                    let d = g.loot_quality_cmp(a.obj, b.obj);
                    if d != 0 {
                        return d;
                    }
                }
                a.indx - b.indx
            });
        }
        items.into_iter().map(|l| l.obj).collect()
    }

    /// Objects `objs` in the order `query_objlist()` lists them.
    pub(crate) fn sortloot_for_menu(
        &mut self,
        objs: &[ObjectId],
        use_invlet: bool,
    ) -> Vec<ObjectId> {
        let mut mode = match self.flags.sortloot as u8 {
            b'f' => SORTLOOT_LOOT,
            b'l' if !use_invlet => SORTLOOT_LOOT,
            _ if use_invlet => SORTLOOT_INVLET,
            _ => 0,
        };
        if self.flags.sortpack {
            mode |= SORTLOOT_PACK;
        }
        self.sortloot(objs, mode)
    }

    /// Shows `obj` as an inventory line after `prefix`; `quan`, if not 0,
    /// is how many of the stack to name.
    /// C: invent.c:prinv()
    pub fn prinv(&mut self, prefix: &str, obj: ObjectId, quan: i64) {
        let total = self.objs.get(obj).quan;
        let total_of = quan != 0 && quan < total;
        let space = if prefix.is_empty() { "" } else { " " };
        let line = self.xprname(obj, !total_of, quan);
        let totalbuf = if total_of && self.flags.verbose {
            format!(" ({total} in total).")
        } else {
            String::new()
        };
        self.pline(&format!("{prefix}{space}{line}{totalbuf}"));
    }

    /// An inventory line for `obj`, with a full stop if `dot`; `quan`, if
    /// not 0, is how many of the stack to name. C's other text, letters
    /// and costs are for shop bills (Phase 8.6).
    /// C: invent.c:xprname()
    /// C: invent.c:obj_to_let()
    pub fn xprname(&mut self, obj: ObjectId, dot: bool, quan: i64) -> String {
        assert!(
            self.flags.invlet_constant,
            "reassigning inventory letters is Phase 11.2"
        );
        let savequan = self.objs.get(obj).quan;
        if quan != 0 {
            self.objs.get_mut(obj).quan = quan;
        }
        let txt = self.doname(obj);
        self.objs.get_mut(obj).quan = savequan;
        let let_ = char::from(self.objs.get(obj).invlet as u8);
        format!("{let_} - {txt}{}", if dot { "." } else { "" })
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
    pub(crate) fn let_to_name(&self, let_: i8, unpaid: bool, showsym: bool) -> String {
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

    /// Shows the inventory, or only `lets` of it (and `xtra_choice`, for
    /// bare hands, if `allowxtra`), as a menu to pick from. Returns the
    /// letter picked, 0 for none or ESC when dismissed, and the count
    /// typed or -1. Wizard mode identification, the in-use inventory and
    /// the permanent inventory window are Phase 11.2.
    /// C: invent.c:display_pickinv()
    fn display_pickinv(
        &mut self,
        lets: &[u8],
        xtra_choice: Option<&str>,
        query: Option<&str>,
        allowxtra: bool,
        want_reply: bool,
    ) -> (u8, i64) {
        let xtra_choice = xtra_choice.filter(|_| allowxtra);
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

        let mut n = if lets.is_empty() {
            self.objs.nobj_chain(self.invent).len().min(2)
        } else {
            lets.len()
        };
        if xtra_choice.is_some() || (n == 1 && lets.is_empty()) {
            n += 1;
        }
        if n == 0 {
            self.pline("Not carrying anything.");
            return (0, -1);
        }
        assert!(
            self.flags.invlet_constant,
            "reassigning inventory letters is not ported yet"
        );

        if n == 1 && !self.iflags.force_invmenu && !self.iflags.menu_requested {
            // A single choice is a message, which the port may let the
            // player pick.
            let ret = if let Some(xtra) = xtra_choice {
                let mesg = format!("- - {xtra}.");
                self.window.message_menu(b'-', PICK_ONE, &mesg)
            } else {
                let found = self
                    .objs
                    .nobj_chain(self.invent)
                    .into_iter()
                    .find(|&o| self.objs.get(o).invlet as u8 == lets[0]);
                match found {
                    Some(o) => {
                        let mesg = self.xprname(o, true, 0);
                        let how = if want_reply { PICK_ONE } else { PICK_NONE };
                        self.window.message_menu(lets[0], how, &mesg)
                    }
                    None => 0,
                }
            };
            return (ret, -1);
        }

        let mut sortflags = if self.flags.sortloot == b'f' as i8 {
            SORTLOOT_LOOT
        } else {
            SORTLOOT_INVLET
        };
        if self.flags.sortpack {
            sortflags |= SORTLOOT_PACK;
        }
        let invent = self.objs.nobj_chain(self.invent);
        let sorted = self.sortloot(&invent, sortflags);

        self.window.start_menu(win, MENU_BEHAVE_STANDARD);
        // The letter each menu line picks.
        let mut lines: Vec<u8> = Vec::new();
        if let Some(xtra) = xtra_choice {
            if self.flags.sortpack {
                self.add_menu_heading(win, "Miscellaneous");
                lines.push(0);
            }
            self.add_menu(
                win,
                crate::display::NO_GLYPH,
                b'-',
                0,
                TextAttribute::NONE.0,
                NO_COLOR,
                xtra,
                MENU_ITEMFLAGS_NONE,
                true,
            );
            lines.push(b'-');
        }
        // With sortpack, one pass per class in inv_order, then venom; else
        // one pass over everything.
        for class in self.class_passes(self.flags.sortpack, true) {
            let mut classcount = 0;
            for &otmp in &sorted {
                let (oclass, ilet) = {
                    let o = self.objs.get(otmp);
                    (o.oclass, o.invlet as u8)
                };
                if class.is_some_and(|c| oclass != c) || (!lets.is_empty() && !lets.contains(&ilet))
                {
                    continue;
                }
                if self.flags.sortpack && classcount == 0 {
                    let header = self.let_to_name(class.expect("sortpack"), false, false);
                    self.add_menu_heading(win, &header);
                    lines.push(0);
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
                lines.push(ilet);
            }
        }
        assert!(
            !(self.iflags.force_invmenu && want_reply),
            "the force_invmenu choices are not ported yet"
        );
        self.window.end_menu(win, query);
        let n = self.select_menu(win, if want_reply { PICK_ONE } else { PICK_NONE });
        match n {
            None => (0x1b, -1),
            Some(picks) => picks.first().map_or((0, -1), |p| (lines[p.line], p.count)),
        }
    }

    /// C: invent.c:display_inventory()
    fn display_inventory(&mut self, want_reply: bool) -> u8 {
        if let Some(entry) = self.cmdq_pop() {
            // C ignores anything but a key.
            if let crate::cmd::CmdqEntry::Key(key) = entry {
                return key;
            }
            self.ml.canned_queue.clear();
            return 0;
        }
        self.display_pickinv(&[], None, None, false, want_reply).0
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
            const AM_SANCTUM: u8 = 0x10;
            // C altarmask; align.h:Amask2align(), as in a_gname_at().
            let align: i8 = match lev.doormask & 7 {
                0 => -128,
                4 => 1,
                m => m as i8 - 2,
            };
            dfeature = Some(format!(
                "{}altar to {} ({})",
                if lev.doormask & AM_SANCTUM != 0 {
                    "high "
                } else {
                    ""
                },
                self.align_gname(align),
                crate::questpgr::align_str(align)
            ));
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
            let mut out = format!("{stairs} {updown}");
            if sway.traversed {
                let special = tolev.dungeon == self.topology.special_dungeons.quest;
                let to_dlev = if special {
                    i32::from(tolev.level)
                } else {
                    self.topology.depth(tolev)
                };
                out.push_str(&format!(" to level {to_dlev}"));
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

/// How suitable `getobj()`'s callback finds an object; the original C
/// type is `enum getobj_callback_returns`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd)]
pub enum GetobjOk {
    Exclude,
    ExcludeNoninvent,
    ExcludeInaccess,
    ExcludeSelectable,
    Downplay,
    Suggest,
}

/// What the player chose at a `getobj()` prompt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Chosen {
    Object(ObjectId),
    /// C `&hands_obj`: no object (`-`).
    Hands,
}

impl Game {
    /// Asks which inventory object to `word` ("drop", "wear"...). The
    /// callback says what suits (`None` asks about bare hands); C's
    /// `GETOBJ_ALLOWCNT` and `GETOBJ_PROMPT` are `allowcnt` and `prompt`.
    /// C: invent.c:getobj()
    pub fn getobj(
        &mut self,
        word: &str,
        obj_ok: fn(&Game, Option<ObjectId>) -> GetobjOk,
        allowcnt: bool,
        prompt: bool,
    ) -> Option<Chosen> {
        use crate::cmd::CmdqEntry;
        let usable = |g: &Game, o| matches!(obj_ok(g, o), GetobjOk::Suggest | GetobjOk::Downplay);
        // A queued answer, perhaps after a queued count.
        let mut queued = self.cmdq_pop();
        let mut queued_count = None;
        if let Some(CmdqEntry::Int(n)) = queued {
            if !allowcnt {
                self.ml.canned_queue.clear();
                return None;
            }
            queued_count = Some(i64::from(n));
            queued = self.cmdq_pop();
            match queued {
                None => return None,
                // A second count.
                Some(CmdqEntry::Int(_)) => {
                    self.ml.canned_queue.clear();
                    return None;
                }
                _ => {}
            }
        }
        match queued {
            None | Some(CmdqEntry::UserInput) => {}
            Some(CmdqEntry::Key(key)) => {
                let found = if key == b'-' {
                    usable(self, None).then_some(Chosen::Hands)
                } else {
                    self.objs
                        .nobj_chain(self.invent)
                        .into_iter()
                        .find(|&o| self.objs.get(o).invlet as u8 == key && usable(self, Some(o)))
                        .map(Chosen::Object)
                };
                if found.is_none() {
                    self.ml.canned_queue.clear();
                }
                // A count the stack does not have takes all of it.
                if let (Some(Chosen::Object(o)), Some(n)) = (found, queued_count)
                    && n >= 1
                    && self.objs.get(o).quan > n
                {
                    return Some(Chosen::Object(self.split_chosen(o, n)));
                }
                return found;
            }
            Some(_) => {
                self.ml.canned_queue.clear();
                return None;
            }
        }
        let mut forceprompt = prompt;
        let mut allownone = false;
        let mut inaccess = false;
        let mut buf = Vec::new();
        match obj_ok(self, None) {
            GetobjOk::Suggest => {
                allownone = true;
                buf.extend(b"- ");
            }
            GetobjOk::Downplay | GetobjOk::ExcludeInaccess | GetobjOk::ExcludeSelectable => {
                allownone = true;
            }
            GetobjOk::ExcludeNoninvent => {
                forceprompt = false;
                inaccess = true;
            }
            GetobjOk::Exclude => {}
        }
        let mut lets = Vec::new();
        // Choices only offered when nothing better is.
        let mut altlets = Vec::new();
        if allownone && buf.is_empty() {
            altlets.push(b'-');
        }
        let invent = self.objs.nobj_chain(self.invent);
        for o in self.sortloot(&invent, SORTLOOT_INVLET) {
            match obj_ok(self, Some(o)) {
                GetobjOk::Suggest => lets.push(self.objs.get(o).invlet as u8),
                GetobjOk::Downplay => {
                    forceprompt = true;
                    altlets.push(self.objs.get(o).invlet as u8);
                }
                GetobjOk::ExcludeInaccess => inaccess = true,
                _ => {}
            }
        }
        if lets.is_empty() && buf.last() == Some(&b' ') {
            buf.pop();
        }
        if lets.is_empty() && !forceprompt && !allownone {
            let else_ = if inaccess { "else " } else { "" };
            self.you(&format!("don't have anything {else_}to {word}."));
            return None;
        }
        buf.extend(if lets.len() > 5 {
            compactify(&lets)
        } else {
            lets.clone()
        });
        let shown = String::from_utf8_lossy(&buf).into_owned();
        let (chosen, cnt) = loop {
            let mut cnt = None;
            let ask = if shown.is_empty() {
                format!("What do you want to {word}? [*]")
            } else {
                format!("What do you want to {word}? [{shown} or ?*]")
            };
            assert!(
                !self.iflags.force_invmenu,
                "the force_invmenu option is Phase 11.2"
            );
            let mut ilet = if self.ml.in_doagain {
                self.readchar()
            } else {
                self.yn_function(&ask, "", 0, false)
            };
            if ilet.is_ascii_digit() {
                if !allowcnt {
                    self.pline("No count allowed with this command.");
                    continue;
                }
                let (key, n) =
                    self.get_count(None, ilet, crate::cmd::LARGEST_INT, crate::cmd::GC_SAVEHIST);
                ilet = key;
                if n != 0 {
                    cnt = Some(i64::from(n));
                }
            }
            // C quitchars[]
            if matches!(ilet, b' ' | b'\r' | b'\n' | 0x1b | 0) {
                if self.flags.verbose {
                    self.pline("Never mind.");
                }
                return None;
            }
            if ilet == b'-' {
                if !allownone {
                    self.mime_action(word);
                }
                return allownone.then_some(Chosen::Hands);
            }
            if ilet == b'?' || ilet == b'*' {
                let allowed: &[u8] = match ilet {
                    b'?' if lets.is_empty() => &altlets,
                    b'?' => &lets,
                    _ => &[],
                };
                let hands = (matches!(allowed.first(), None | Some(b'-'))
                    || buf.first() == Some(&b'-'))
                .then(|| self.getobj_hands_txt(word));
                let allowed = allowed.to_vec();
                let (picked, n) =
                    self.display_pickinv(&allowed, hands.as_deref(), None, allownone, true);
                ilet = picked;
                match ilet {
                    0 => continue,
                    b'-' => return Some(Chosen::Hands),
                    0x1b => {
                        if self.flags.verbose {
                            self.pline("Never mind.");
                        }
                        return None;
                    }
                    _ => {}
                }
                if allowcnt && n >= 0 {
                    cnt = Some(n);
                }
            }
            let otmp = self
                .objs
                .nobj_chain(self.invent)
                .into_iter()
                .find(|&o| self.objs.get(o).invlet as u8 == ilet);
            let gold = otmp.is_some_and(|o| self.objs.get(o).oclass == COIN_CLASS);
            if (ilet == b'$' || gold)
                && otmp.is_some_and(|o| obj_ok(self, Some(o)) == GetobjOk::Exclude)
            {
                self.you(&format!("cannot {word} gold."));
                return None;
            }
            if (ilet == b'$' || gold) && cnt.is_some_and(|n| n <= 0) {
                return None;
            }
            assert!(
                cnt.is_none() || word != "throw",
                "throwing a count is Phase 8"
            );
            // The amount of money may have changed.
            self.disp.botl = true;
            if otmp.is_some() && !self.ml.in_doagain {
                if let Some(n) = cnt
                    && n > 0
                {
                    self.ml.repeat_queue.push_back(CmdqEntry::Int(n as i32));
                }
                self.ml.repeat_queue.push_back(CmdqEntry::Key(ilet));
            }
            match otmp {
                Some(o) if cnt.is_some_and(|n| n > self.objs.get(o).quan) => {
                    let quan = self.objs.get(o).quan;
                    self.you(&format!("don't have that many!  You have only {quan}."));
                    if self.ml.in_doagain {
                        return None;
                    }
                }
                Some(o) => break (o, cnt),
                None => {
                    self.you("don't have that object.");
                    if self.ml.in_doagain {
                        return None;
                    }
                }
            }
        };
        if obj_ok(self, Some(chosen)) == GetobjOk::Exclude {
            // C: silly_thing()
            self.pline(&format!("That is a silly thing to {word}."));
            return None;
        }
        match cnt {
            Some(0) => None,
            Some(n) => Some(Chosen::Object(self.split_chosen(chosen, n))),
            None => Some(Chosen::Object(chosen)),
        }
    }

    /// `cnt` of carried stack `obj`, split off if it can be.
    /// C: invent.c:getobj()
    fn split_chosen(&mut self, obj: ObjectId, cnt: i64) -> ObjectId {
        if cnt == self.objs.get(obj).quan {
            obj
        } else if self.splittable(obj) {
            self.splitobj(obj, cnt)
        } else {
            let o = self.objs.get_mut(obj);
            if o.otyp == LOADSTONE && o.cursed {
                // For canletgo()'s message.
                o.corpsenm = cnt as i32;
            }
            obj
        }
    }

    /// C: invent.c:splittable()
    fn splittable(&mut self, obj: ObjectId) -> bool {
        let o = self.objs.get(obj);
        !((o.otyp == LOADSTONE && o.cursed) || self.welded(obj))
    }

    /// The hero's hands, as a choice for doing `action`.
    /// C: invent.c:getobj_hands_txt()
    fn getobj_hands_txt(&mut self, action: &str) -> String {
        let hands = || crate::objnam::makeplural(b"hand");
        assert!(!self.upolyd(), "a form's hands are Phase 9.3");
        let hands = String::from_utf8_lossy(&hands()).into_owned();
        match action {
            "grease" => format!(
                "your {}",
                if self.uworn.uarmg.is_some() {
                    "gloves"
                } else {
                    "fingers"
                }
            ),
            "write with" => "your fingertip".to_owned(),
            "wield" => format!(
                "your {} {hands}{}",
                if self.uworn.uarmg.is_some() {
                    "gloved"
                } else {
                    "bare"
                },
                if self.uworn.uwep.is_none() {
                    " (wielded)"
                } else {
                    ""
                }
            ),
            "ready" => format!(
                "empty quiver{}",
                if self.uworn.uquiver.is_none() {
                    " (nothing readied)"
                } else {
                    ""
                }
            ),
            _ => format!("your {hands}"),
        }
    }

    /// Doing `word` with nothing.
    /// C: invent.c:mime_action()
    fn mime_action(&mut self, word: &str) {
        assert!(
            !word.contains(" on the ")
                && !word.starts_with("rub the ")
                && !word.starts_with("dip "),
            "miming with two objects is Phase 7.4"
        );
        let verb = match word.split_once(" or ") {
            Some((first, second)) => {
                if self.rng.rn2(2) != 0 {
                    first
                } else {
                    second
                }
            }
            None => word,
        };
        let ing = crate::hacklib::ing_suffix(verb.as_bytes());
        self.you(&format!(
            "mime {} something.",
            String::from_utf8_lossy(&ing)
        ));
    }

    /// Uses up inventory object `obj`, the whole stack.
    /// C: invent.c:useupall()
    pub fn useupall(&mut self, obj: ObjectId) {
        self.setnotworn(Some(obj));
        self.freeinv(obj);
        self.obfree(obj, None);
    }

    /// Takes `obj` out of the inventory.
    /// C: invent.c:freeinv()
    /// C: invent.c:freeinv_core()
    pub fn freeinv(&mut self, obj: ObjectId) {
        use crate::tables::ids::*;
        let mut invent = self.invent;
        self.extract_nobj(obj, &mut invent);
        self.invent = invent;
        let o = self.objs.get_mut(obj);
        o.pickup_prev = false;
        assert!(
            !matches!(
                o.otyp,
                AMULET_OF_YENDOR
                    | CANDELABRUM_OF_INVOCATION
                    | BELL_OF_OPENING
                    | SPE_BOOK_OF_THE_DEAD
            ) && o.oartifact == 0,
            "losing an invocation item or artifact is Phase 9"
        );
        let (otyp, timed) = (o.otyp, o.timed);
        if o.oclass == COIN_CLASS {
            self.disp.botl = true;
        } else if otyp == LOADSTONE {
            self.curse(obj);
        } else if self.confers_luck(obj) {
            self.set_moreluck();
            self.disp.botl = true;
        } else if otyp == FIGURINE && timed != 0 {
            self.stop_timer(
                crate::timeout::FIG_TRANSFORM,
                crate::timeout::TimerArg::Object(obj),
            );
        }
        if self.context.tin.tin == Some(obj) {
            self.context.tin.tin = None;
            self.context.tin.o_id = 0;
        }
        self.update_inventory();
    }
}

/// Shortens a list of inventory letters by dashing runs of them.
/// C: invent.c:compactify()
fn compactify(lets: &[u8]) -> Vec<u8> {
    let mut buf = lets.to_vec();
    // C's string is NUL-terminated.
    buf.push(0);
    let (mut i1, mut i2) = (1, 1);
    let (mut ilet2, mut ilet1) = (buf[0], buf[1]);
    i2 += 1;
    i1 += 1;
    buf[i2] = buf[i1];
    let mut ilet = buf[i1];
    while ilet != 0 {
        if ilet == ilet1 + 1 {
            if ilet1 == ilet2 + 1 {
                buf[i2 - 1] = b'-';
                ilet1 = b'-';
            } else if ilet2 == b'-' {
                ilet1 += 1;
                buf[i2 - 1] = ilet1;
                i1 += 1;
                buf[i2] = buf[i1];
                ilet = buf[i1];
                continue;
            }
        }
        // C also compacts runs of '#', the overflow slot.
        assert!(ilet != b'#', "an overflowing inventory is Phase 7.3");
        ilet2 = ilet1;
        ilet1 = ilet;
        i2 += 1;
        i1 += 1;
        buf[i2] = buf[i1];
        ilet = buf[i1];
    }
    buf.truncate(i2);
    buf
}

#[cfg(test)]
mod getobj_tests {
    use super::compactify;

    #[test]
    fn runs_of_letters_are_dashed() {
        let c = |s: &str| String::from_utf8(compactify(s.as_bytes())).expect("ASCII");
        assert_eq!(c("abcdef"), "a-f");
        assert_eq!(c("abdefgk"), "abd-gk");
        assert_eq!(c("acegik"), "acegik");
    }
}
