//! What the monster code calls but Phase 8 has not ported yet. Each of these
//! panics, naming the checklist item that replaces it; this file goes when
//! the last of them is ported.

use crate::game::{Game, MonsterId, ObjectId};
use crate::tables::Attack;

#[allow(unused_variables)] // the parameters the ported functions will use
impl Game {
    pub fn make_statue_of(
        &mut self,
        monster: MonsterId,
        species: i16,
        x: i16,
        y: i16,
        flags: i8,
    ) -> ObjectId {
        panic!("make_statue_of() is Phase 8.1 (mon.c)");
    }

    pub fn change_shape(
        &mut self,
        monster: MonsterId,
        species: Option<i16>,
        message: bool,
        by_magic: bool,
    ) -> bool {
        panic!("change_shape() is Phase 8.1 (mon.c)");
    }

    pub fn maybe_shift_shape(&mut self, monster: MonsterId) {
        panic!("maybe_shift_shape() is Phase 8.1 (mon.c)");
    }

    pub fn split_monster(
        &mut self,
        creature: crate::monster_traits::Creature,
        attacker: Option<crate::monster_traits::Creature>,
    ) -> Option<MonsterId> {
        panic!("split_monster() is Phase 8.1 (mon.c)");
    }

    pub fn dry_up_fountain(&mut self, x: i16, y: i16, by_hero: bool) {
        panic!("dry_up_fountain() is Phase 8.1 (mon.c)");
    }

    pub fn deal_with_overcrowding(&mut self, monster: MonsterId) {
        panic!("deal_with_overcrowding() is Phase 8.1 (mon.c)");
    }

    pub fn revive_corpse(&mut self, corpse: ObjectId) -> bool {
        panic!("revive_corpse() is Phase 8.1 (mon.c)");
    }

    pub fn relocate_monster_with(&mut self, monster: MonsterId, flags: u32) -> bool {
        panic!("relocate_monster_with() is Phase 8.1 (mon.c)");
    }

    pub fn move_monster_next_to_with(&mut self, monster: MonsterId, flags: u32) {
        panic!("move_monster_next_to_with() is Phase 8.1 (mon.c)");
    }

    pub fn fire_damage_chain(
        &mut self,
        head: Option<ObjectId>,
        force: bool,
        here: bool,
        x: i16,
        y: i16,
    ) -> i32 {
        panic!("fire_damage_chain() is Phase 8.1 (mon.c)");
    }

    pub fn monster_breaks_armor(&mut self, monster: MonsterId, by_polymorph: bool) {
        panic!("monster_breaks_armor() is Phase 8.1 (mon.c)");
    }

    pub fn flee_if_scared_after_change(&mut self, monster: MonsterId) {
        panic!("flee_if_scared_after_change() is Phase 8.1 (mon.c)");
    }

    pub fn monster_uses_up(&mut self, monster: MonsterId, object: ObjectId) {
        panic!("monster_uses_up() is Phase 8.1 (mon.c)");
    }

    pub fn monster_digs_tunnel(&mut self, monster: MonsterId) -> bool {
        panic!("monster_digs_tunnel() is Phase 8.1 (mon.c)");
    }

    pub fn worm_moves(&mut self, worm: MonsterId) {
        panic!("worm_moves() is Phase 8.1 (mon.c)");
    }

    pub fn worm_cannot_move(&mut self, worm: MonsterId) {
        panic!("worm_cannot_move() is Phase 8.1 (mon.c)");
    }

    pub fn worm_crosses(&self, from_x: i16, from_y: i16, to_x: i16, to_y: i16) -> bool {
        panic!("worm_crosses() is Phase 8.1 (mon.c)");
    }

    pub fn monster_explodes(&mut self, monster: MonsterId, attack: &Attack) {
        panic!("monster_explodes() is Phase 8.3 (combat)");
    }

    pub fn monster_gazes_at_hero(&mut self, monster: MonsterId, attack: &Attack) -> i32 {
        panic!("monster_gazes_at_hero() is Phase 8.3 (combat)");
    }

    pub fn expel_hero(&mut self, monster: MonsterId, message: bool) {
        panic!("expel_hero() is Phase 8.3 (combat)");
    }

    pub fn unstick_hero(&mut self) {
        panic!("unstick_hero() is Phase 8.3 (combat)");
    }

    pub fn worm_segments_attack(&mut self, worm: MonsterId) -> bool {
        panic!("worm_segments_attack() is Phase 8.3 (combat)");
    }

    pub fn dismount(&mut self, reason: crate::monster_death::DismountReason) {
        panic!("dismount() is Phase 8.3 (combat)");
    }

    pub fn monster_lightning(&mut self, dice: i32, x: i16, y: i16, dx: i16, dy: i16) {
        panic!("monster_lightning() is Phase 8.3 (combat)");
    }

    pub fn monster_casts_spell(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        thinks_it_saw_hero: bool,
        found_hero: bool,
    ) -> i32 {
        panic!("monster_casts_spell() is Phase 8.4 (items, spells and theft)");
    }

    pub fn thief_is_dead(&mut self) {
        panic!("thief_is_dead() is Phase 8.4 (items, spells and theft)");
    }

    pub fn pet_begs(&mut self, monster: MonsterId) {
        panic!("pet_begs() is Phase 8.5 (pets)");
    }

    pub fn monster_makes_noise(&mut self, monster: MonsterId) {
        panic!("monster_makes_noise() is Phase 8.5 (pets)");
    }

    pub fn shopkeeper_name(&self, shopkeeper: MonsterId) -> String {
        panic!("shopkeeper_name() is Phase 8.6 (special monsters)");
    }

    pub fn shopkeeper_info(&self, shopkeeper: MonsterId) -> crate::monster::ShopkeeperInfo {
        panic!("shopkeeper_info() is Phase 8.6 (special monsters)");
    }

    pub fn shopkeeper_gone(&mut self, shopkeeper: MonsterId) {
        panic!("shopkeeper_gone() is Phase 8.6 (special monsters)");
    }

    pub fn shopkeeper_pursues(&mut self, shopkeeper: MonsterId) {
        panic!("shopkeeper_pursues() is Phase 8.6 (special monsters)");
    }

    pub fn pacify_shopkeeper(&mut self, shopkeeper: MonsterId, silent: bool) {
        panic!("pacify_shopkeeper() is Phase 8.6 (special monsters)");
    }

    pub fn move_shopkeeper(&mut self, shopkeeper: MonsterId) -> crate::priest::SpecialMove {
        panic!("move_shopkeeper() is Phase 8.6 (special monsters)");
    }

    pub fn after_shopkeeper_move(&mut self, shopkeeper: MonsterId) {
        panic!("after_shopkeeper_move() is Phase 8.6 (special monsters)");
    }

    pub fn bill_dummy_object(&mut self, object: ObjectId) {
        panic!("bill_dummy_object() is Phase 8.6 (special monsters)");
    }

    pub fn move_guard(&mut self, guard: MonsterId) -> crate::priest::SpecialMove {
        panic!("move_guard() is Phase 8.6 (special monsters)");
    }

    pub fn guard_dies(&mut self, guard: MonsterId) -> bool {
        panic!("guard_dies() is Phase 8.6 (special monsters)");
    }

    pub fn demon_talks(&mut self, demon: MonsterId) -> bool {
        panic!("demon_talks() is Phase 8.6 (special monsters)");
    }

    pub fn lose_guardian_angel(&mut self, angel: Option<MonsterId>) {
        panic!("lose_guardian_angel() is Phase 8.6 (special monsters)");
    }

    pub fn covetous_tactics(&mut self, monster: MonsterId) {
        panic!("covetous_tactics() is Phase 8.6 (special monsters)");
    }

    pub fn wizard_dead_or_gone(&mut self) {
        panic!("wizard_dead_or_gone() is Phase 8.6 (special monsters)");
    }

    pub fn monster_cusses(&mut self, monster: MonsterId) {
        panic!("monster_cusses() is Phase 8.6 (special monsters)");
    }

    pub fn god_name_perhaps_hallucinated(&mut self, alignment: i8, hallucinate: bool) -> String {
        panic!("god_name_perhaps_hallucinated() is Phase 8.6 (special monsters)");
    }

    pub fn quest_nemesis_dies(&mut self, nemesis: MonsterId, x: i16, y: i16) {
        panic!("quest_nemesis_dies() is Phase 8.6 (special monsters)");
    }

    pub fn watchman_sees_digging(
        &mut self,
        watchman: MonsterId,
        x: i16,
        y: i16,
        at_fountain: bool,
    ) {
        panic!("watchman_sees_digging() is Phase 8.6 (special monsters)");
    }

    pub fn monster_throws_at_monster(&mut self, thrower: MonsterId, target: MonsterId) -> bool {
        panic!("monster_throws_at_monster() is Phase 8.3 (combat)");
    }

    pub fn monster_breathes_at_monster(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        target: MonsterId,
    ) -> bool {
        panic!("monster_breathes_at_monster() is Phase 8.3 (combat)");
    }

    pub fn monster_spits_at_monster(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        target: MonsterId,
    ) -> bool {
        panic!("monster_spits_at_monster() is Phase 8.3 (combat)");
    }

    pub fn monster_throws_at_hero(&mut self, monster: MonsterId) {
        panic!("monster_throws_at_hero() is Phase 8.3 (combat)");
    }

    pub fn monster_breathes_at_hero(&mut self, monster: MonsterId, attack: &Attack) -> i32 {
        panic!("monster_breathes_at_hero() is Phase 8.3 (combat)");
    }

    pub fn monster_spits_at_hero(&mut self, monster: MonsterId, attack: &Attack) -> i32 {
        panic!("monster_spits_at_hero() is Phase 8.3 (combat)");
    }

    pub fn monster_engulfs_hero(&mut self, monster: MonsterId, attack: &Attack) -> i32 {
        panic!("monster_engulfs_hero() is Phase 8.3 (combat)");
    }

    pub fn monster_explodes_at_hero(
        &mut self,
        monster: MonsterId,
        attack: &Attack,
        found_hero: bool,
    ) -> i32 {
        panic!("monster_explodes_at_hero() is Phase 8.3 (combat)");
    }

    pub fn monster_polymorphs_monster(
        &mut self,
        aggressor: MonsterId,
        defender: MonsterId,
        damage: i32,
    ) -> i32 {
        panic!("monster_polymorphs_monster() is Phase 8.3 (combat)");
    }

    pub fn destroy_monster_items(
        &mut self,
        monster: MonsterId,
        damage_type: i32,
        damage: i32,
    ) -> i32 {
        panic!("destroy_monster_items() is Phase 8.3 (combat)");
    }

    pub fn acid_damages(&mut self, object: ObjectId) {
        panic!("acid_damages() is Phase 8.3 (combat)");
    }

    pub fn use_offensive_item(
        &mut self,
        monster: MonsterId,
        item: (crate::monster_items::Offense, ObjectId),
    ) -> i32 {
        panic!("use_offensive_item() is Phase 8.4 (items, spells and theft)");
    }

    pub fn monster_casts_ray(&mut self, monster: MonsterId, attack: &Attack) -> i32 {
        panic!("monster_casts_ray() is Phase 8.4 (items, spells and theft)");
    }

    pub fn monster_steals_gold(&mut self, monster: MonsterId) {
        panic!("monster_steals_gold() is Phase 8.4 (items, spells and theft)");
    }

    pub fn monster_cures_slime(&mut self, monster: MonsterId, by_hero: bool) -> bool {
        panic!("monster_cures_slime() is Phase 8.4 (items, spells and theft)");
    }

    pub fn is_costly_spot(&self, x: i16, y: i16) -> bool {
        assert!(
            !self.level.has_shop,
            "costly_spot() on a level with a shop is Phase 8.6"
        );
        false
    }
}
