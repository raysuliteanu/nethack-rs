//! C objects and monsters as the port's [`Object`] and [`Monster`], with C's
//! pointers turned into ids, and the C lists they are on.

use std::ffi::{CStr, c_char};

use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::game::{MonsterId, ObjectId};
use nethack_rs::level::Coord;
use nethack_rs::monster::{MinionInfo, Monster, MonsterExtensions};
use nethack_rs::object::{OBJ_CONTAINED, OBJ_FLOOR, OBJ_MINVENT, Object, ObjectExtensions};

use crate::tables::c_char_value;

/// The id of the object `obj` points to.
fn obj_id(obj: *const c::obj) -> Option<ObjectId> {
    // SAFETY: C object pointers are null or point to a live object.
    (!obj.is_null()).then(|| ObjectId(unsafe { (*obj).o_id }))
}

/// The id of the monster `mon` points to.
fn mon_id(mon: *const c::monst) -> Option<MonsterId> {
    // SAFETY: C monster pointers are null or point to a live monster.
    (!mon.is_null()).then(|| MonsterId(unsafe { (*mon).m_id }))
}

fn c_text(text: *const c_char) -> Option<String> {
    // SAFETY: C names are null or NUL-terminated.
    (!text.is_null()).then(|| {
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    })
}

fn coord(c: c::coord) -> Coord {
    Coord { x: c.x, y: c.y }
}

/// C object `o` as an [`Object`].
pub fn c_obj(o: &c::obj) -> Object {
    let where_ = o.where_;
    // SAFETY: the union member that `where` names is the one C set.
    let (nexthere, ocontainer, ocarry) = unsafe {
        match where_ {
            OBJ_FLOOR => (obj_id(o.v.v_nexthere), None, None),
            OBJ_CONTAINED => (None, obj_id(o.v.v_ocontainer), None),
            OBJ_MINVENT => (None, None, mon_id(o.v.v_ocarry)),
            _ => (None, None, None),
        }
    };
    let oextra = (!o.oextra.is_null()).then(|| {
        // SAFETY: a non-null oextra points to C's extension record.
        let x = unsafe { &*o.oextra };
        Box::new(ObjectExtensions {
            oname: c_text(x.oname),
            // SAFETY: as above.
            omonst: (!x.omonst.is_null()).then(|| Box::new(c_monst(unsafe { &*x.omonst }))),
            omailcmd: c_text(x.omailcmd),
            omid: x.omid,
        })
    });
    Object {
        nobj: obj_id(o.nobj),
        nexthere,
        ocontainer,
        ocarry,
        cobj: obj_id(o.cobj),
        o_id: o.o_id,
        ox: o.ox,
        oy: o.oy,
        otyp: o.otyp,
        owt: o.owt,
        quan: o.quan,
        spe: o.spe,
        oclass: c_char_value(o.oclass),
        invlet: c_char_value(o.invlet),
        oartifact: c_char_value(o.oartifact),
        where_,
        timed: o.timed,
        cursed: o.cursed() != 0,
        blessed: o.blessed() != 0,
        unpaid: o.unpaid() != 0,
        no_charge: o.no_charge() != 0,
        recharged: o.recharged() as u8,
        lamplit: o.lamplit() != 0,
        known: o.known() != 0,
        dknown: o.dknown() != 0,
        bknown: o.bknown() != 0,
        rknown: o.rknown() != 0,
        cknown: o.cknown() != 0,
        lknown: o.lknown() != 0,
        tknown: o.tknown() != 0,
        nomerge: o.nomerge() != 0,
        oeroded: o.oeroded() as u8,
        oeroded2: o.oeroded2() as u8,
        oerodeproof: o.oerodeproof() != 0,
        olocked: o.olocked() != 0,
        obroken: o.obroken() != 0,
        otrapped: o.otrapped() != 0,
        globby: o.globby() != 0,
        greased: o.greased() != 0,
        in_use: o.in_use() != 0,
        bypass: o.bypass() != 0,
        pickup_prev: o.pickup_prev() != 0,
        ghostly: o.ghostly() != 0,
        how_lost: o.how_lost() as u8,
        named_how: o.named_how() != 0,
        corpsenm: o.corpsenm,
        usecount: o.usecount,
        oeaten: o.oeaten,
        age: o.age,
        owornmask: o.owornmask,
        lua_ref_cnt: o.lua_ref_cnt,
        omigr_from_dnum: o.omigr_from_dnum,
        omigr_from_dlevel: o.omigr_from_dlevel,
        oextra,
    }
}

/// C monster `m` as a [`Monster`].
pub fn c_monst(m: &c::monst) -> Monster {
    let data = if m.data.is_null() {
        -1
    } else {
        // SAFETY: `data` points into `mons[]`.
        unsafe {
            m.data
                .offset_from((&raw const g::mons).cast::<c::permonst>()) as i16
        }
    };
    let mextra = (!m.mextra.is_null()).then(|| {
        // SAFETY: a non-null mextra points to C's extension record.
        let x = unsafe { &*m.mextra };
        assert!(
            x.egd.is_null() && x.ebones.is_null(),
            "monster {} has an extension the port does not model yet",
            m.m_id
        );
        Box::new(MonsterExtensions {
            mgivenname: c_text(x.mgivenname),
            // SAFETY: as above.
            edog: (!x.edog.is_null()).then(|| {
                let e = unsafe { &*x.edog };
                nethack_rs::monster::PetMemory {
                    parentmid: e.parentmid,
                    droptime: e.droptime,
                    dropdist: e.dropdist,
                    apport: e.apport,
                    whistletime: e.whistletime,
                    hungrytime: e.hungrytime,
                    ogoal: coord(e.ogoal),
                    abuse: e.abuse,
                    revivals: e.revivals,
                    mhpmax_penalty: e.mhpmax_penalty,
                    killed_by_u: e.killed_by_u() != 0,
                }
            }),
            // SAFETY: as above.
            emin: (!x.emin.is_null()).then(|| {
                let e = unsafe { &*x.emin };
                MinionInfo {
                    parentmid: e.parentmid,
                    min_align: e.min_align,
                    renegade: e.renegade != 0,
                }
            }),
            // SAFETY: as above.
            epri: (!x.epri.is_null()).then(|| {
                let e = unsafe { &*x.epri };
                nethack_rs::monster::PriestInfo {
                    parentmid: e.parentmid,
                    shralign: e.shralign,
                    shroom: e.shroom,
                    shrpos: coord(e.shrpos),
                    shrlevel: level_address(e.shrlevel),
                    cheapskate_count: e.cheapskate_count,
                    intone_time: e.intone_time,
                    enter_time: e.enter_time,
                    hostile_time: e.hostile_time,
                    peaceful_time: e.peaceful_time,
                }
            }),
            // SAFETY: as above; bill_p points at bill or is null.
            eshk: (!x.eshk.is_null()).then(|| {
                let e = unsafe { &*x.eshk };
                nethack_rs::monster::ShopkeeperInfo {
                    parentmid: e.parentmid,
                    robbed: e.robbed,
                    credit: e.credit,
                    debit: e.debit,
                    loan: e.loan,
                    shoptype: e.shoptype,
                    shoproom: e.shoproom,
                    following: e.following != 0,
                    surcharge: e.surcharge != 0,
                    dismiss_kops: e.dismiss_kops != 0,
                    shk: coord(e.shk),
                    shd: coord(e.shd),
                    shoplevel: level_address(e.shoplevel),
                    billct: e.billct,
                    bill: Box::new(e.bill.map(|b| nethack_rs::monster::BillEntry {
                        bo_id: b.bo_id,
                        useup: b.useup != 0,
                        price: b.price,
                        bquan: b.bquan,
                    })),
                    bill_active: !e.bill_p.is_null(),
                    break_seq: e.break_seq,
                    seq_peaceful: e.seq_peaceful != 0,
                    visitct: e.visitct,
                    customer: c_chars(&e.customer),
                    shknam: c_chars(&e.shknam),
                }
            }),
            mcorpsenm: x.mcorpsenm,
        })
    });
    Monster {
        nmon: mon_id(m.nmon),
        data,
        m_id: m.m_id,
        mnum: m.mnum,
        cham: m.cham,
        movement: m.movement,
        m_lev: m.m_lev,
        malign: m.malign,
        mx: m.mx,
        my: m.my,
        mux: m.mux,
        muy: m.muy,
        mtrack: m.mtrack.map(coord),
        mhp: m.mhp,
        mhpmax: m.mhpmax,
        mappearance: m.mappearance,
        m_ap_type: m.m_ap_type,
        mtame: m.mtame,
        mintrinsics: m.mintrinsics,
        mextrinsics: m.mextrinsics,
        seen_resistance: m.seen_resistance,
        mspec_used: m.mspec_used,
        female: m.female() != 0,
        minvis: m.minvis() != 0,
        invis_blkd: m.invis_blkd() != 0,
        perminvis: m.perminvis() != 0,
        mcan: m.mcan() != 0,
        mburied: m.mburied() != 0,
        mundetected: m.mundetected() != 0,
        mcansee: m.mcansee() != 0,
        mspeed: m.mspeed() as u8,
        permspeed: m.permspeed() as u8,
        mrevived: m.mrevived() != 0,
        mcloned: m.mcloned() != 0,
        mavenge: m.mavenge() != 0,
        mflee: m.mflee() != 0,
        mfleetim: m.mfleetim() as u8,
        msleeping: m.msleeping() != 0,
        mblinded: m.mblinded() as u8,
        mstun: m.mstun() != 0,
        mfrozen: m.mfrozen() as u8,
        mcanmove: m.mcanmove() != 0,
        mconf: m.mconf() != 0,
        mpeaceful: m.mpeaceful() != 0,
        mtrapped: m.mtrapped() != 0,
        mleashed: m.mleashed() != 0,
        isshk: m.isshk() != 0,
        isminion: m.isminion() != 0,
        isgd: m.isgd() != 0,
        ispriest: m.ispriest() != 0,
        iswiz: m.iswiz() != 0,
        wormno: m.wormno() as u8,
        mtemplit: m.mtemplit() != 0,
        meverseen: m.meverseen() != 0,
        mspotted: m.mspotted() != 0,
        mwandexp: m.mwandexp() != 0,
        mgenmklev: m.mgenmklev() != 0,
        mstrategy: m.mstrategy,
        mgoal: coord(m.mgoal),
        mtrapseen: m.mtrapseen,
        mlstmv: m.mlstmv,
        mstate: m.mstate,
        migflags: m.migflags,
        mspare1: m.mspare1,
        minvent: obj_id(m.minvent),
        mw: obj_id(m.mw),
        misc_worn_check: m.misc_worn_check,
        weapon_check: m.weapon_check,
        meating: m.meating,
        mextra,
    }
}

/// The objects of the C `nobj` chain from `head`, in list order, with the
/// contents of containers following each container (as [`c_obj_tree`]).
///
/// # Safety
///
/// `head` is null or the first object of a C list of live objects.
pub unsafe fn c_nobj_chain(head: *const c::obj) -> Vec<Object> {
    let mut objects = Vec::new();
    let mut next = head;
    while !next.is_null() {
        // SAFETY: the chain links live objects.
        let o = unsafe { &*next };
        objects.extend(c_obj_tree(o));
        next = o.nobj;
    }
    objects
}

/// `o` followed by everything inside it, depth first in `cobj` order.
pub fn c_obj_tree(o: &c::obj) -> Vec<Object> {
    let mut objects = vec![c_obj(o)];
    // SAFETY: a container's contents are a list of live objects.
    objects.extend(unsafe { c_nobj_chain(o.cobj) });
    objects
}

/// The monsters of the C `nmon` chain from `head`, in list order.
///
/// # Safety
///
/// `head` is null or the first monster of a C list of live monsters.
pub unsafe fn c_nmon_chain(head: *const c::monst) -> Vec<Monster> {
    let mut monsters = Vec::new();
    let mut next = head;
    while !next.is_null() {
        // SAFETY: the chain links live monsters.
        let m = unsafe { &*next };
        monsters.push(c_monst(m));
        next = m.nmon;
    }
    monsters
}

/// C's timer queue (`gt.timer_base`) and next timer id (`svt.timer_id`).
pub fn c_timers() -> (Vec<nethack_rs::timer::Timer>, u64) {
    use nethack_rs::timer::{
        TIMER_GLOBAL, TIMER_LEVEL, TIMER_MONSTER, TIMER_OBJECT, Timer, TimerArg,
    };

    let mut timers = Vec::new();
    // SAFETY: the oracle owns the C globals; the queue links live timers,
    // whose argument the timer kind names.
    unsafe {
        let mut next = (*(&raw const g::gt)).timer_base;
        while !next.is_null() {
            let t = &*next;
            let arg = match t.kind {
                TIMER_OBJECT => TimerArg::Object(obj_id(t.arg.a_obj).expect("object timer")),
                TIMER_MONSTER => TimerArg::Monster(mon_id(t.arg.a_monst).expect("monster timer")),
                TIMER_LEVEL => TimerArg::Location(Coord {
                    x: (t.arg.a_long >> 16) as i16,
                    y: t.arg.a_long as i16,
                }),
                TIMER_GLOBAL => TimerArg::Global(t.arg.a_long),
                kind => panic!("timer kind {kind}"),
            };
            timers.push(Timer {
                timeout: t.timeout,
                tid: t.tid,
                kind: t.kind,
                func_index: t.func_index,
                arg,
                needs_fixup: t.needs_fixup() != 0,
            });
            next = t.next;
        }
        (timers, (*(&raw const g::svt)).timer_id)
    }
}

/// C's exclusion zones (`sve.exclusion_zones`), newest first.
pub fn c_exclusion_zones() -> Vec<nethack_rs::level::ExclusionZone> {
    let mut zones = Vec::new();
    // SAFETY: the oracle owns the C globals; the list links live zones.
    unsafe {
        let mut ez = (*(&raw const g::sve)).exclusion_zones;
        while !ez.is_null() {
            let z = &*ez;
            zones.push(nethack_rs::level::ExclusionZone {
                zonetype: z.zonetype,
                lx: z.lx,
                ly: z.ly,
                hx: z.hx,
                hy: z.hy,
            });
            ez = z.next;
        }
    }
    zones
}

/// C's regions (`gr.regions`), in order.
pub fn c_regions() -> Vec<nethack_rs::region::Region> {
    use nethack_rs::room_generation::Rect;
    let rect = |r: &c::NhRect| Rect {
        lx: r.lx,
        ly: r.ly,
        hx: r.hx,
        hy: r.hy,
    };
    // SAFETY: the oracle owns the C globals; the first n_regions entries
    // point to live regions, with nrects rectangles and n_monst monsters.
    unsafe {
        let n = (*(&raw const g::svn)).n_regions as usize;
        let regions = (*(&raw const g::gr)).regions;
        (0..n)
            .map(|i| {
                let r = &**regions.add(i);
                assert!(
                    r.enter_msg.is_null() && r.leave_msg.is_null(),
                    "regions with messages are not ported"
                );
                nethack_rs::region::Region {
                    bounding_box: rect(&r.bounding_box),
                    rects: (0..r.nrects as usize)
                        .map(|j| rect(&*r.rects.add(j)))
                        .collect(),
                    attach_2_u: r.attach_2_u != 0,
                    attach_2_m: r.attach_2_m,
                    ttl: r.ttl,
                    expire_f: r.expire_f,
                    can_enter_f: r.can_enter_f,
                    enter_f: r.enter_f,
                    can_leave_f: r.can_leave_f,
                    leave_f: r.leave_f,
                    inside_f: r.inside_f,
                    player_flags: r.player_flags,
                    monsters: (0..r.n_monst as usize)
                        .map(|j| *r.monsters.add(j))
                        .collect(),
                    visible: r.visible != 0,
                    glyph: r.glyph,
                    arg: r.arg.a_int,
                }
            })
            .collect()
    }
}

/// C's light sources (`gl.light_base`), first first.
pub fn c_lights() -> Vec<nethack_rs::light::LightSource> {
    use nethack_rs::light::{LS_MONSTER, LS_OBJECT, LightId, LightSource};

    let mut lights = Vec::new();
    // SAFETY: the oracle owns the C globals; the list links live sources,
    // whose id the source type names.
    unsafe {
        let mut next = (*(&raw const g::gl)).light_base;
        while !next.is_null() {
            let l = &*next;
            let id = match l.type_ {
                LS_OBJECT => LightId::Object(obj_id(l.id.a_obj).expect("object light")),
                LS_MONSTER => LightId::Monster(mon_id(l.id.a_monst).expect("monster light")),
                kind => panic!("light source type {kind}"),
            };
            lights.push(LightSource {
                x: l.x,
                y: l.y,
                range: l.range,
                flags: l.flags,
                type_: l.type_,
                id,
            });
            next = l.next;
        }
    }
    lights
}

fn level_address(l: c::d_level) -> nethack_rs::dungeon::LevelAddress {
    nethack_rs::dungeon::LevelAddress {
        dungeon: l.dnum,
        level: l.dlevel,
    }
}

/// A NUL-terminated C `char` array as a string. `char` is signed on macOS
/// arm64 and unsigned on Linux arm64, so the cast is a no-op on one lane.
#[allow(clippy::unnecessary_cast)]
fn c_chars(chars: &[std::ffi::c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .map(|&c| c as u8)
        .take_while(|&c| c != 0)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}
