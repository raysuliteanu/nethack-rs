// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from obj.h. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// NetHack may be freely redistributed.  See license for details.

//! Objects: C `struct obj` with every field at its C width, and the
//! id-keyed store that holds them
//! ([ADR 0004](../docs/adr/0004-game-state-model.md)).
//!
//! Objects refer to each other and to monsters by id. The intrusive links
//! (`next`, `next_here`, `contents`) are kept exactly as C keeps its pointers, so
//! every list is walked and changed in C's order.

pub mod artifact;
mod artifact_invocation;
pub(crate) mod artifact_powers;
pub(crate) mod container;
pub mod creation;
mod discoveries;
pub(crate) mod erosion;
pub(crate) mod inventory;
pub mod names;
pub(crate) mod pickup;
mod terrain_wishes;
pub mod types;
mod wishing;
pub mod worn;

use std::collections::HashMap;

use crate::game::Game;
use crate::game::{MonsterId, ObjectId};
use crate::monster::Monster;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;

/// C `sizeof(struct obj)` on the 64-bit lanes; the oracle tests record
/// every field's offset for the save codec.
pub const OBJ_C_SIZE: usize = 112;

/// C `obj->where`: which list the object is on.
pub(crate) const OBJ_FREE: i8 = 0;
pub const OBJ_FLOOR: i8 = 1;
pub const OBJ_CONTAINED: i8 = 2;
pub(crate) const OBJ_INVENT: i8 = 3;
pub const OBJ_MINVENT: i8 = 4;
pub(crate) const OBJ_MIGRATING: i8 = 5;
pub(crate) const OBJ_BURIED: i8 = 6;
pub(crate) const OBJ_ONBILL: i8 = 7;
const OBJ_LUAFREE: i8 = 8;
const OBJ_DELETED: i8 = 9;

/// An object's extensions; the original C type is `struct oextra`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectExtensions {
    /// The object's given name.
    /// C: oname
    pub name: Option<String>,
    /// The monster a corpse or statue was made from.
    /// C: omonst
    pub monster: Option<Box<Monster>>,
    /// The command a scroll of mail runs.
    /// C: omailcmd
    pub mail_command: Option<String>,
    /// A corpse's ghost's id, or a glob's billed weight.
    /// C: omid
    pub monster_id: u32,
}

/// One object. Each field names the C field it ports.
///
/// C keeps `next_here`, `container` and `carrier` in one union, read
/// according to `location`; the port keeps them apart, and code reads only
/// the one that `location` selects, as C does.
/// C: struct obj
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Object {
    /// C: nobj
    pub next: Option<ObjectId>,
    /// The next object at the same floor location.
    /// C: v.v_nexthere
    pub next_here: Option<ObjectId>,
    /// The container holding this object.
    /// C: v.v_ocontainer
    pub container: Option<ObjectId>,
    /// The monster carrying this object.
    /// C: v.v_ocarry
    pub carrier: Option<MonsterId>,
    /// The first object inside this container.
    /// C: cobj
    pub contents: Option<ObjectId>,
    /// C: o_id
    pub id: u32,
    /// C: ox, oy
    pub position: Coord,
    /// C: otyp
    pub kind: ObjectTypeId,
    /// C: owt
    pub weight: u32,
    /// C `long`.
    /// C: quan
    pub quantity: i64,
    /// C: spe
    pub special: i8,
    /// C: oclass
    pub class: i8,
    /// C: invlet
    pub inventory_letter: i8,
    /// The artifact number, 0 if none: not an `Option<ArtifactNumber>`, as
    /// callers order it and index with it, and it is narrower than one.
    /// C: oartifact
    pub artifact: i8,
    /// Where the object is (`OBJ_*`).
    /// C: where
    pub location: i8,
    /// C: timed
    pub timer_count: i16,
    pub cursed: bool,
    pub blessed: bool,
    pub unpaid: bool,
    pub no_charge: bool,
    /// A 3-bit field; also C `on_ice`.
    /// C: recharged
    pub recharge_count: u8,
    /// C: lamplit
    pub lit: bool,
    pub known: bool,
    /// C: dknown
    pub description_known: bool,
    /// C: bknown
    pub buc_known: bool,
    /// C: rknown
    pub erosion_proof_known: bool,
    /// C: cknown
    pub contents_known: bool,
    /// C: lknown
    pub lock_known: bool,
    /// C: tknown
    pub trap_known: bool,
    /// C: nomerge
    pub no_merge: bool,
    /// 2-bit fields; also C `orotten`, `odiluted` and `norevive`.
    /// C: oeroded
    pub erosion: u8,
    /// C: oeroded2
    pub corrosion: u8,
    /// C: oerodeproof
    pub erosion_proof: bool,
    /// C: olocked
    pub locked: bool,
    /// Also C `degraded_horn`.
    /// C: obroken
    pub lock_broken: bool,
    /// Also C `opoisoned`.
    /// C: otrapped
    pub trapped: bool,
    pub globby: bool,
    pub greased: bool,
    pub in_use: bool,
    pub bypass: bool,
    /// C: pickup_prev
    pub previously_picked_up: bool,
    pub ghostly: bool,
    /// A 3-bit field.
    pub how_lost: u8,
    pub named_how: bool,
    /// Also C `leashmon`, `fromsink`, `novelidx`, `migr_species` and
    /// `next_boulder`.
    ///
    /// An integer, not a [`nethack_data::tables::Species`]: besides a species it
    /// holds a leashed pet's id, a novel's index and 0/1 flags, so it is
    /// wrapped as a species where it is read as one.
    /// C: corpsenm
    pub corpse_species: i32,
    /// Also C `spestudied` and `wishedfor`.
    /// C: usecount
    pub use_count: i32,
    /// C: oeaten
    pub nutrition_left: u32,
    /// C `long`.
    pub age: i64,
    /// Where it is worn or wielded; a migrating object's destination instead.
    /// C: owornmask
    pub worn_mask: nethack_data::tables::WornSlots,
    /// C: lua_ref_cnt
    pub lua_reference_count: u32,
    /// C: omigr_from_dnum
    pub migrating_from_dungeon: i16,
    /// C: omigr_from_dlevel
    pub migrating_from_level: i16,
    /// C: oextra
    pub extensions: Option<Box<ObjectExtensions>>,
}

impl Object {
    /// C `ONAME(obj)`, when the object has a name (C `has_oname()`).
    pub(crate) fn given_name(&self) -> Option<&str> {
        self.extensions.as_ref().and_then(|e| e.name.as_deref())
    }

    /// C `obj->opoisoned`, which shares `trapped`.
    pub(crate) fn poisoned(&self) -> bool {
        self.trapped
    }

    /// Sets C `obj->opoisoned`.
    pub(crate) fn set_poisoned(&mut self, on: bool) {
        self.trapped = on;
    }

    /// The object's id.
    pub(crate) fn id(&self) -> ObjectId {
        ObjectId(self.id)
    }
}

/// Every object of the game, by id. Lists are kept by the objects' own
/// links and the list heads elsewhere in `Game` and `Level`; the store is
/// only looked up by id, never iterated for game logic.
#[derive(Clone, Debug, Default)]
pub struct ObjectStore {
    objects: HashMap<ObjectId, Object>,
}

impl ObjectStore {
    /// Adds `object`, which must have an id not in use.
    pub(crate) fn insert(&mut self, object: Object) -> ObjectId {
        let id = object.id();
        let previous = self.objects.insert(id, object);
        assert!(
            previous.is_none(),
            "object id {} is already in use: new ids must stay above those of all objects",
            id.0
        );
        id
    }

    /// Removes and returns the object `id` (C `dealloc_obj()` frees it).
    pub(crate) fn remove(&mut self, id: ObjectId) -> Object {
        self.objects
            .remove(&id)
            .unwrap_or_else(|| unreachable!("no object {}: callers hold ids of live objects", id.0))
    }

    /// Moves object `old` to id `new` (which must be free), as C does when
    /// it changes an object's id (C `o_id`); links to it are the caller's to fix.
    fn rekey(&mut self, old: ObjectId, new: ObjectId) {
        let mut object = self.remove(old);
        object.id = new.0;
        self.insert(object);
    }

    pub fn get(&self, id: ObjectId) -> &Object {
        self.objects
            .get(&id)
            .unwrap_or_else(|| unreachable!("no object {}: callers hold ids of live objects", id.0))
    }

    pub fn get_mut(&mut self, id: ObjectId) -> &mut Object {
        self.objects
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("no object {}: callers hold ids of live objects", id.0))
    }

    pub(crate) fn contains(&self, id: ObjectId) -> bool {
        self.objects.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.objects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// The ids of a `next` chain from `head`, in list order.
    pub fn object_chain(&self, head: Option<ObjectId>) -> Vec<ObjectId> {
        std::iter::successors(head, |&id| self.get(id).next).collect()
    }

    /// The ids of a `next_here` chain from `head`, in list order.
    pub(crate) fn next_here_chain(&self, head: Option<ObjectId>) -> Vec<ObjectId> {
        std::iter::successors(head, |&id| self.get(id).next_here).collect()
    }
}

impl Game {
    fn object(&self, id: ObjectId) -> &Object {
        self.objects.get(id)
    }
}
