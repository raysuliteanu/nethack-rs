//! C objects and monsters as the port's [`Object`] and [`Monster`], with C's
//! pointers turned into ids, and the C lists they are on.

use std::ffi::{CStr, c_char};

use nethack_data::support::coord::Coord;
use nethack_data::tables::MonsterStrategy;
use nethack_data::tables::WornSlots;
use nethack_data::tables::{ObjectTypeId, Species};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::game::{MonsterId, ObjectId};
use nethack_rs::monster::{MinionInfo, Monster, MonsterExtensions};
use nethack_rs::object::{OBJ_CONTAINED, OBJ_FLOOR, OBJ_MINVENT, Object, ObjectExtensions};

use crate::tables::c_char_value;

/// The id of the object `object` points to.
fn obj_id(object: *const c::obj) -> Option<ObjectId> {
    // SAFETY: C object pointers are null or point to a live object.
    (!object.is_null()).then(|| ObjectId(unsafe { (*object).o_id }))
}

/// The id of the monster `monster` points to.
fn mon_id(monster: *const c::monst) -> Option<MonsterId> {
    // SAFETY: C monster pointers are null or point to a live monster.
    (!monster.is_null()).then(|| MonsterId(unsafe { (*monster).m_id }))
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
            name: c_text(x.oname),
            // SAFETY: as above.
            monster: (!x.omonst.is_null()).then(|| Box::new(c_monst(unsafe { &*x.omonst }))),
            mail_command: c_text(x.omailcmd),
            monster_id: x.omid,
        })
    });
    Object {
        next: obj_id(o.nobj),
        next_here: nexthere,
        container: ocontainer,
        carrier: ocarry,
        contents: obj_id(o.cobj),
        id: o.o_id,
        position: Coord { x: o.ox, y: o.oy },
        kind: ObjectTypeId(o.otyp),
        weight: o.owt,
        quantity: o.quan,
        special: o.spe,
        class: c_char_value(o.oclass),
        inventory_letter: c_char_value(o.invlet),
        artifact: c_char_value(o.oartifact),
        location: where_,
        timer_count: o.timed,
        cursed: o.cursed() != 0,
        blessed: o.blessed() != 0,
        unpaid: o.unpaid() != 0,
        no_charge: o.no_charge() != 0,
        recharge_count: o.recharged() as u8,
        lit: o.lamplit() != 0,
        known: o.known() != 0,
        description_known: o.dknown() != 0,
        buc_known: o.bknown() != 0,
        erosion_proof_known: o.rknown() != 0,
        contents_known: o.cknown() != 0,
        lock_known: o.lknown() != 0,
        trap_known: o.tknown() != 0,
        no_merge: o.nomerge() != 0,
        erosion: o.oeroded() as u8,
        corrosion: o.oeroded2() as u8,
        erosion_proof: o.oerodeproof() != 0,
        locked: o.olocked() != 0,
        lock_broken: o.obroken() != 0,
        trapped: o.otrapped() != 0,
        globby: o.globby() != 0,
        greased: o.greased() != 0,
        in_use: o.in_use() != 0,
        bypass: o.bypass() != 0,
        previously_picked_up: o.pickup_prev() != 0,
        ghostly: o.ghostly() != 0,
        how_lost: o.how_lost() as u8,
        named_how: o.named_how() != 0,
        corpse_species: o.corpsenm,
        use_count: o.usecount,
        nutrition_left: o.oeaten,
        age: o.age,
        worn_mask: WornSlots::from_bits_retain(o.owornmask),
        lua_reference_count: o.lua_ref_cnt,
        migrating_from_dungeon: o.omigr_from_dnum,
        migrating_from_level: o.omigr_from_dlevel,
        extensions: oextra,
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
            given_name: c_text(x.mgivenname),
            guard: None,   // Asserted above.
            remnant: None, // Asserted above.
            // SAFETY: as above.
            pet: (!x.edog.is_null()).then(|| {
                let e = unsafe { &*x.edog };
                nethack_rs::monster::PetMemory {
                    owner_id: e.parentmid,
                    drop_time: e.droptime,
                    drop_distance: e.dropdist,
                    training: e.apport,
                    whistle_time: e.whistletime,
                    hungry_time: e.hungrytime,
                    previous_goal: coord(e.ogoal),
                    abuse: e.abuse,
                    revivals: e.revivals,
                    max_hit_points_penalty: e.mhpmax_penalty,
                    killed_by_hero: e.killed_by_u() != 0,
                }
            }),
            // SAFETY: as above.
            minion: (!x.emin.is_null()).then(|| {
                let e = unsafe { &*x.emin };
                MinionInfo {
                    owner_id: e.parentmid,
                    alignment: e.min_align,
                    renegade: e.renegade != 0,
                }
            }),
            // SAFETY: as above.
            priest: (!x.epri.is_null()).then(|| {
                let e = unsafe { &*x.epri };
                nethack_rs::monster::PriestInfo {
                    owner_id: e.parentmid,
                    shrine_alignment: e.shralign,
                    shrine_room: e.shroom,
                    shrine_position: coord(e.shrpos),
                    shrine_level: level_address(e.shrlevel),
                    cheapskate_count: e.cheapskate_count,
                    intone_time: e.intone_time,
                    enter_time: e.enter_time,
                    hostile_time: e.hostile_time,
                    peaceful_time: e.peaceful_time,
                }
            }),
            // SAFETY: as above; bill_p points at bill or is null.
            shopkeeper: (!x.eshk.is_null()).then(|| {
                let e = unsafe { &*x.eshk };
                nethack_rs::monster::ShopkeeperInfo {
                    owner_id: e.parentmid,
                    robbed: e.robbed,
                    credit: e.credit,
                    debit: e.debit,
                    loan: e.loan,
                    shop_type: e.shoptype,
                    shop_room: e.shoproom,
                    following: e.following != 0,
                    surcharge: e.surcharge != 0,
                    dismiss_kops: e.dismiss_kops != 0,
                    usual_position: coord(e.shk),
                    door: coord(e.shd),
                    shop_level: level_address(e.shoplevel),
                    bill_count: e.billct,
                    bill: Box::new(e.bill.map(|b| nethack_rs::monster::BillEntry {
                        object_id: b.bo_id,
                        used_up: b.useup != 0,
                        price: b.price,
                        quantity: b.bquan,
                    })),
                    bill_state: if e.bill_p.is_null() {
                        nethack_rs::monster::BillState::None
                    } else if e.bill_p.addr() as isize == -1000 {
                        nethack_rs::monster::BillState::Away
                    } else {
                        nethack_rs::monster::BillState::Active
                    },
                    break_turn: e.break_seq,
                    peaceful_at_break: e.seq_peaceful != 0,
                    visit_count: e.visitct,
                    customer: c_chars(&e.customer),
                    name: c_chars(&e.shknam),
                }
            }),
            corpse_species: x.mcorpsenm,
        })
    });
    Monster {
        next: mon_id(m.nmon),
        species: Species(data),
        id: m.m_id,
        species_index: Species(m.mnum),
        shapeshifter_species: Species(m.cham),
        movement: m.movement,
        level: m.m_lev,
        alignment: m.malign,
        position: Coord { x: m.mx, y: m.my },
        believed_hero_position: Coord { x: m.mux, y: m.muy },
        track: m.mtrack.map(coord),
        hit_points: m.mhp,
        max_hit_points: m.mhpmax,
        appearance: m.mappearance,
        appearance_type: m.m_ap_type,
        tameness: m.mtame,
        intrinsics: m.mintrinsics,
        extrinsics: m.mextrinsics,
        seen_resistances: m.seen_resistance,
        special_attack_timeout: m.mspec_used,
        female: m.female() != 0,
        invisible: m.minvis() != 0,
        invisibility_blocked: m.invis_blkd() != 0,
        permanently_invisible: m.perminvis() != 0,
        cancelled: m.mcan() != 0,
        buried: m.mburied() != 0,
        undetected: m.mundetected() != 0,
        can_see: m.mcansee() != 0,
        speed: m.mspeed() as u8,
        permanent_speed: m.permspeed() as u8,
        revived: m.mrevived() != 0,
        cloned: m.mcloned() != 0,
        deserves_retaliation: m.mavenge() != 0,
        fleeing: m.mflee() != 0,
        flee_timeout: m.mfleetim() as u8,
        sleeping: m.msleeping() != 0,
        blinded_timeout: m.mblinded() as u8,
        stunned: m.mstun() != 0,
        frozen_timeout: m.mfrozen() as u8,
        can_move: m.mcanmove() != 0,
        confused: m.mconf() != 0,
        peaceful: m.mpeaceful() != 0,
        trapped: m.mtrapped() != 0,
        leashed: m.mleashed() != 0,
        is_shopkeeper: m.isshk() != 0,
        is_minion: m.isminion() != 0,
        is_guard: m.isgd() != 0,
        is_priest: m.ispriest() != 0,
        is_wizard: m.iswiz() != 0,
        worm_number: m.wormno() as u8,
        temporarily_lit: m.mtemplit() != 0,
        ever_seen: m.meverseen() != 0,
        spotted: m.mspotted() != 0,
        wand_experienced: m.mwandexp() != 0,
        made_by_level_generation: m.mgenmklev() != 0,
        timed_sleep: m.mtimed_sleep() != 0,
        strategy: MonsterStrategy::from_bits_retain(m.mstrategy),
        goal: coord(m.mgoal),
        traps_seen: m.mtrapseen,
        last_move: m.mlstmv,
        state: m.mstate,
        migration_flags: m.migflags,
        spare1: m.mspare1,
        inventory: obj_id(m.minvent),
        weapon: obj_id(m.mw),
        worn_mask: WornSlots::from_bits_retain(m.misc_worn_check),
        weapon_check: m.weapon_check,
        eating_timeout: m.meating,
        extensions: mextra,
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

/// `o` followed by everything inside it, depth first in `contents` order.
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
                id: t.tid,
                kind: t.kind,
                function_index: t.func_index,
                argument: arg,
                needs_fixup: t.needs_fixup() != 0,
            });
            next = t.next;
        }
        (timers, (*(&raw const g::svt)).timer_id)
    }
}

/// C's exclusion zones (`sve.exclusion_zones`), newest first.
pub fn c_exclusion_zones() -> Vec<nethack_rs::dungeon::level::ExclusionZone> {
    let mut zones = Vec::new();
    // SAFETY: the oracle owns the C globals; the list links live zones.
    unsafe {
        let mut ez = (*(&raw const g::sve)).exclusion_zones;
        while !ez.is_null() {
            let z = &*ez;
            zones.push(nethack_rs::dungeon::level::ExclusionZone {
                zone_type: nethack_rs::level_generation::special_level::LevelRegionKind(z.zonetype),
                low_x: z.lx,
                low_y: z.ly,
                high_x: z.hx,
                high_y: z.hy,
            });
            ez = z.next;
        }
    }
    zones
}

/// C's regions (`gr.regions`), in order.
pub fn c_regions() -> Vec<nethack_rs::dungeon::region::Region> {
    use nethack_rs::level_generation::rooms::Rect;
    let rect = |r: &c::NhRect| Rect {
        low_x: r.lx,
        low_y: r.ly,
        high_x: r.hx,
        high_y: r.hy,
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
                nethack_rs::dungeon::region::Region {
                    bounding_box: rect(&r.bounding_box),
                    rects: (0..r.nrects as usize)
                        .map(|j| rect(&*r.rects.add(j)))
                        .collect(),
                    attached_to_hero: r.attach_2_u != 0,
                    attached_to_monster: r.attach_2_m,
                    time_to_live: r.ttl,
                    expire_callback: r.expire_f,
                    can_enter_callback: r.can_enter_f,
                    enter_callback: r.enter_f,
                    can_leave_callback: r.can_leave_f,
                    leave_callback: r.leave_f,
                    inside_callback: r.inside_f,
                    player_flags: r.player_flags,
                    monsters: (0..r.n_monst as usize)
                        .map(|j| *r.monsters.add(j))
                        .collect(),
                    monster_room: r.max_monst as usize,
                    visible: r.visible != 0,
                    glyph: r.glyph,
                    argument: r.arg.a_int,
                }
            })
            .collect()
    }
}

/// C's light sources (`gl.light_base`), first first.
pub fn c_lights() -> Vec<nethack_rs::display::light::LightSource> {
    use nethack_rs::display::light::{LS_MONSTER, LS_OBJECT, LightId, LightSource};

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
                position: Coord { x: l.x, y: l.y },
                range: l.range,
                flags: l.flags,
                kind: l.type_,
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
