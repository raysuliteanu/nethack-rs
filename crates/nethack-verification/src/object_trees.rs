//! Copies of object chains with their contents, for comparing objects with
//! C's.

use nethack_rs::game::ObjectId;
use nethack_rs::object::{Object, ObjectStore};

/// Copies of the objects of the `next` chain from `head`, each followed
/// by its contents (as [`tree`]), for comparisons.
pub fn trees(objects: &ObjectStore, head: Option<ObjectId>) -> Vec<Object> {
    objects
        .object_chain(head)
        .into_iter()
        .flat_map(|id| tree(objects, id))
        .collect()
}

/// A copy of object `id` followed by everything inside it, depth first
/// in `contents` order.
pub fn tree(objects: &ObjectStore, id: ObjectId) -> Vec<Object> {
    let object = objects.get(id);
    let mut copies = vec![object.clone()];
    copies.extend(trees(objects, object.contents));
    copies
}
