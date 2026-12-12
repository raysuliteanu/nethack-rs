//! Objects: C `struct obj` with every field at its C width, and the
//! id-keyed store that holds them
//! ([ADR 0004](../docs/adr/0004-game-state-model.md)).
//!
//! Objects refer to each other and to monsters by id. The intrusive links
//! (`nobj`, `nexthere`, `cobj`) are kept exactly as C keeps its pointers, so
//! every list is walked and changed in C's order.

use std::collections::HashMap;

use crate::Coordxy;
use crate::game::{MonsterId, ObjectId};
use crate::monster::Monster;

/// C `sizeof(struct obj)` on the 64-bit lanes; the oracle tests record
/// every field's offset for the save codecs (Phase 10).
pub const OBJ_C_SIZE: usize = 112;

/// C `obj->where`: which list the object is on.
pub const OBJ_FREE: i8 = 0;
pub const OBJ_FLOOR: i8 = 1;
pub const OBJ_CONTAINED: i8 = 2;
pub const OBJ_INVENT: i8 = 3;
pub const OBJ_MINVENT: i8 = 4;
pub const OBJ_MIGRATING: i8 = 5;
pub const OBJ_BURIED: i8 = 6;
pub const OBJ_ONBILL: i8 = 7;
pub const OBJ_LUAFREE: i8 = 8;
pub const OBJ_DELETED: i8 = 9;

/// An object's extensions; the original C type is `struct oextra`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectExtensions {
    /// C `oname`: the object's given name.
    pub oname: Option<String>,
    /// C `omonst`: the monster a corpse or statue was made from.
    pub omonst: Option<Box<Monster>>,
    /// C `omailcmd`: the command a scroll of mail runs.
    pub omailcmd: Option<String>,
    /// C `omid`: a corpse's ghost's id, or a glob's billed weight.
    pub omid: u32,
}

/// One object; the original C type is `struct obj`. Field names are C's.
///
/// C keeps `nexthere`, `ocontainer` and `ocarry` in one union, read
/// according to `where`; the port keeps them apart, and code reads only the
/// one that `where` selects, as C does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Object {
    pub nobj: Option<ObjectId>,
    /// C `v.v_nexthere`: the next object at the same floor location.
    pub nexthere: Option<ObjectId>,
    /// C `v.v_ocontainer`: the container holding this object.
    pub ocontainer: Option<ObjectId>,
    /// C `v.v_ocarry`: the monster carrying this object.
    pub ocarry: Option<MonsterId>,
    /// C `cobj`: the first object inside this container.
    pub cobj: Option<ObjectId>,
    pub o_id: u32,
    pub ox: Coordxy,
    pub oy: Coordxy,
    pub otyp: i16,
    pub owt: u32,
    /// C `long`.
    pub quan: i64,
    pub spe: i8,
    pub oclass: i8,
    pub invlet: i8,
    pub oartifact: i8,
    /// C `where` (`OBJ_*`).
    pub where_: i8,
    pub timed: i16,
    pub cursed: bool,
    pub blessed: bool,
    pub unpaid: bool,
    pub no_charge: bool,
    /// A 3-bit field; also C `on_ice`.
    pub recharged: u8,
    pub lamplit: bool,
    pub known: bool,
    pub dknown: bool,
    pub bknown: bool,
    pub rknown: bool,
    pub cknown: bool,
    pub lknown: bool,
    pub tknown: bool,
    pub nomerge: bool,
    /// 2-bit fields; also C `orotten`, `odiluted` and `norevive`.
    pub oeroded: u8,
    pub oeroded2: u8,
    pub oerodeproof: bool,
    pub olocked: bool,
    /// Also C `degraded_horn`.
    pub obroken: bool,
    /// Also C `opoisoned`.
    pub otrapped: bool,
    pub globby: bool,
    pub greased: bool,
    pub in_use: bool,
    pub bypass: bool,
    pub pickup_prev: bool,
    pub ghostly: bool,
    /// A 3-bit field.
    pub how_lost: u8,
    pub named_how: bool,
    /// Also C `leashmon`, `fromsink`, `novelidx`, `migr_species` and
    /// `next_boulder`.
    pub corpsenm: i32,
    /// Also C `spestudied` and `wishedfor`.
    pub usecount: i32,
    pub oeaten: u32,
    /// C `long`.
    pub age: i64,
    /// C `long`.
    pub owornmask: i64,
    pub lua_ref_cnt: u32,
    pub omigr_from_dnum: i16,
    pub omigr_from_dlevel: i16,
    pub oextra: Option<Box<ObjectExtensions>>,
}

impl Object {
    /// C `ONAME(obj)`, when the object has a name (C `has_oname()`).
    pub fn oname(&self) -> Option<&str> {
        self.oextra.as_ref().and_then(|e| e.oname.as_deref())
    }

    /// C `obj->opoisoned`, which shares `otrapped`.
    pub fn opoisoned(&self) -> bool {
        self.otrapped
    }

    /// Sets C `obj->opoisoned`.
    pub fn set_opoisoned(&mut self, on: bool) {
        self.otrapped = on;
    }

    /// The object's id.
    pub fn id(&self) -> ObjectId {
        ObjectId(self.o_id)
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
    /// Adds `obj`, which must have an id not in use.
    pub fn insert(&mut self, obj: Object) -> ObjectId {
        let id = obj.id();
        let previous = self.objects.insert(id, obj);
        assert!(previous.is_none(), "object id {} is already in use", id.0);
        id
    }

    /// Removes and returns the object `id` (C `dealloc_obj()` frees it).
    pub fn remove(&mut self, id: ObjectId) -> Object {
        self.objects
            .remove(&id)
            .unwrap_or_else(|| panic!("no object {}", id.0))
    }

    /// Moves object `old` to id `new` (which must be free), as C does when
    /// it changes an object's `o_id`; links to it are the caller's to fix.
    pub fn rekey(&mut self, old: ObjectId, new: ObjectId) {
        let mut obj = self.remove(old);
        obj.o_id = new.0;
        self.insert(obj);
    }

    pub fn get(&self, id: ObjectId) -> &Object {
        self.objects
            .get(&id)
            .unwrap_or_else(|| panic!("no object {}", id.0))
    }

    pub fn get_mut(&mut self, id: ObjectId) -> &mut Object {
        self.objects
            .get_mut(&id)
            .unwrap_or_else(|| panic!("no object {}", id.0))
    }

    pub fn contains(&self, id: ObjectId) -> bool {
        self.objects.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.objects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// The ids of a `nobj` chain from `head`, in list order.
    pub fn nobj_chain(&self, head: Option<ObjectId>) -> Vec<ObjectId> {
        std::iter::successors(head, |&id| self.get(id).nobj).collect()
    }

    /// Copies of the objects of the `nobj` chain from `head`, each followed
    /// by its contents (as [`ObjectStore::tree`]), for comparisons.
    pub fn nobj_trees(&self, head: Option<ObjectId>) -> Vec<Object> {
        self.nobj_chain(head)
            .into_iter()
            .flat_map(|id| self.tree(id))
            .collect()
    }

    /// A copy of object `id` followed by everything inside it, depth first
    /// in `cobj` order.
    pub fn tree(&self, id: ObjectId) -> Vec<Object> {
        let obj = self.get(id);
        let mut objects = vec![obj.clone()];
        objects.extend(self.nobj_trees(obj.cobj));
        objects
    }

    /// The ids of a `nexthere` chain from `head`, in list order.
    pub fn nexthere_chain(&self, head: Option<ObjectId>) -> Vec<ObjectId> {
        std::iter::successors(head, |&id| self.get(id).nexthere).collect()
    }
}
