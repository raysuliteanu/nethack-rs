// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from ball.c, read.c and dig.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) David Cohrs, 2006.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Michael Allison, 2012.
// NetHack may be freely redistributed.  See license for details.

//! The ball and chain of a punished hero: how they follow the hero, what the
//! blind hero remembers of them, and what they do when they fall.
//!
//! C: ball.c

use crate::combat::hero_attack::BlowKind;
use crate::combat::monster_attacks_hero::{LEFT_SIDE, RIGHT_SIDE};
use crate::dungeon::level::{Level, Terrain, cell_index};
use crate::dungeon::trap::{
    HOLD_BEAR_TRAP, HOLD_BURIED_BALL, HOLD_IN_FLOOR, HOLD_LAVA, HOLD_PIT, HOLD_WEB, is_hole, is_pit,
};
use crate::end_of_game::Killer;
use crate::game::{Game, HeroExtras, ObjectId};
use crate::hero::movement::SLT_ENCUMBER;
use crate::monster::body_parts::{HEAD, LEG};
use crate::object::{OBJ_FLOOR, OBJ_FREE, ObjectStore};
use nethack_data::support::coord::Coord;
use nethack_data::support::util::{chebyshev_distance, distance_squared};
use nethack_data::tables::ids::*;

/// Bits of `Hero::ball_and_chain_felt` and [`ChainDrag::moved`].
/// C: BC_BALL
pub(crate) const BC_BALL: u8 = 0x01;
/// C: BC_CHAIN
pub(crate) const BC_CHAIN: u8 = 0x02;

/// Which of the ball and chain lies on top, where they share a place.
/// C: u.bc_order
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BallOrder {
    /// They are in different places.
    /// C: BCPOS_DIFFER
    #[default]
    Apart,
    /// C: BCPOS_CHAIN
    ChainOnTop,
    /// C: BCPOS_BALL
    BallOnTop,
}

/// Where the ball and chain go when the hero moves.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChainDrag {
    /// `BC_*` bits: what moves.
    pub(crate) moved: u8,
    pub(crate) ball: Coord,
    pub(crate) chain: Coord,
    /// Dragging the ball slows the hero.
    pub(crate) delays: bool,
}

fn near(a: Coord, b: Coord) -> i32 {
    chebyshev_distance(a, b)
}

fn squared(a: Coord, b: Coord) -> i32 {
    distance_squared(a, b)
}

impl Game {
    /// The iron ball falls on the hero, or they drop it.
    /// C: ball.c:ballfall()
    pub(crate) fn ball_falls(&mut self) {
        let Some(ball) = self.hero_extras.worn.ball else {
            return;
        };
        if self.objects.carried(ball) && self.welded(ball) {
            return;
        }
        let hits = self.objects.object_position(ball) != self.hero.position
            && self.hero_extras.worn.weapon != Some(ball)
            && self.rng.below(5) != 0;
        self.release_ball(true);
        if hits {
            let mut damage = self.rng.range(7, 25);
            let head = self.hero.body_part(&self.catalog, HEAD);
            self.print_message_the(&format!("iron ball falls on your {head}."));
            if let Some(helmet) = self.hero_extras.worn.helmet {
                if self.objects.hard_helmet(&self.catalog, Some(helmet)) {
                    self.print_message("Fortunately, you are wearing a hard helmet.");
                    damage = 3;
                } else if self.flags.verbose {
                    let name = self.your_object_name_capitalized(helmet);
                    self.print_message(&format!("{name} does not protect you."));
                }
            }
            let damage = self.hero.maybe_half_physical_damage(damage);
            self.lose_hit_points(
                damage,
                Killer::Plain("crunched in the head by an iron ball"),
            );
        }
    }

    /// The hero lets go of the iron ball if they carry it.
    /// C: ball.c:ballrelease()
    pub(crate) fn release_ball(&mut self, message: bool) {
        let ball = self.hero_extras.ball_object();
        if !self.objects.carried(ball) || self.welded(ball) {
            return;
        }
        if message {
            self.print_message("Startled, you drop the iron ball.");
        }
        if self.hero_extras.worn.weapon == Some(ball) {
            self.set_weapon(None);
        }
        if self.hero_extras.worn.swap_weapon == Some(ball) {
            self.set_swap_weapon(None);
        }
        if self.hero_extras.worn.quiver == Some(ball) {
            self.set_quiver(None);
        }
        // Remove from inventory but don't place on floor.
        self.remove_from_inventory(ball);
        self.encumbrance_message();
    }

    /// Puts the ball and chain under the hero.
    /// C: ball.c:placebc()
    /// C: ball.c:Placebc()
    pub(crate) fn place_ball_and_chain(&mut self) {
        if self.context.loop_state.ball_restriction != 0 {
            return;
        }
        if self.hero_extras.worn.chain.is_some() && !self.hero_extras.chain_is_free(&self.objects) {
            self.impossible("bc already placed?");
            return;
        }
        self.put_ball_and_chain_down();
    }

    /// C: ball.c:placebc_core()
    fn put_ball_and_chain_down(&mut self) {
        let (Some(ball), Some(chain)) = (self.hero_extras.worn.ball, self.hero_extras.worn.chain)
        else {
            self.impossible("Where are your ball and chain?");
            return;
        };
        let hero = self.hero.position;
        self.floor_effects_with(chain, hero.x, hero.y, ""); // Chain might rust.
        if self.objects.carried(ball) {
            self.hero.ball_order = BallOrder::Apart;
        } else {
            // Ball might rust -- already checked when carried.
            self.floor_effects_with(ball, hero.x, hero.y, "");
            self.place_object(ball, hero.x, hero.y);
            self.hero.ball_order = BallOrder::ChainOnTop;
        }
        self.place_object(chain, hero.x, hero.y);
        let glyph = self.level.remembered_glyph(hero);
        self.hero.glyph_under_ball = glyph;
        self.hero.glyph_under_chain = glyph;
        self.update_location(hero.x, hero.y);
        self.context.loop_state.ball_restriction = 0;
    }

    /// Takes the ball and chain off the map.
    /// C: ball.c:unplacebc()
    /// C: ball.c:Unplacebc()
    /// C: ball.c:unplacebc_core()
    pub(crate) fn lift_ball_and_chain(&mut self) {
        let (ball, chain) = (
            self.hero_extras.ball_object(),
            self.hero_extras.chain_object(),
        );
        if self.hero.swallowed {
            if self.topology.is_named(self.hero.level, "water") {
                // We need to proceed with the removal from the floor so that
                // movebubbles() processing will disregard it as intended.
                if !self.objects.carried(ball) {
                    self.extract_object(ball);
                }
                self.extract_object(chain);
            }
            // Ball&chain not unplaced while swallowed.
            return;
        }
        let blind = self.hero.blind();
        let felt = self.hero.ball_and_chain_felt;
        if !self.objects.carried(ball) {
            let at = self.objects.object_position(ball);
            self.extract_object(ball);
            if blind && felt & BC_BALL != 0 {
                self.level
                    .set_remembered_glyph(at, self.hero.glyph_under_ball);
            }
            self.maybe_unhide_at(at.x, at.y);
            self.update_location(at.x, at.y);
        }
        let at = self.objects.object_position(chain);
        self.extract_object(chain);
        if blind && felt & BC_CHAIN != 0 {
            self.level
                .set_remembered_glyph(at, self.hero.glyph_under_chain);
        }
        self.maybe_unhide_at(at.x, at.y);
        self.update_location(at.x, at.y);
        self.hero.ball_and_chain_felt = 0; // Feel nothing.
    }

    /// Takes the ball and chain off the map, and lets only the holder of the
    /// number given back put them down again.
    /// C: ball.c:unplacebc_and_covet_placebc()
    /// C: ball.c:Unplacebc_and_covet_placebc()
    pub(crate) fn lift_ball_and_chain_for(&mut self) -> i32 {
        if self.context.loop_state.ball_restriction != 0 {
            self.impossible("unplacebc_and_covet_placebc denied, already restricted");
            return 0;
        }
        self.context.loop_state.ball_restriction = self.rng.roll(400);
        self.lift_ball_and_chain();
        self.context.loop_state.ball_restriction
    }

    /// Puts down the ball and chain that [`Self::lift_ball_and_chain_for`]
    /// took, for the holder of its number; `None` overrides that.
    /// C: ball.c:lift_covet_and_placebc()
    /// C: ball.c:Lift_covet_and_placebc()
    /// C: ball.c:check_restriction()
    pub(crate) fn place_ball_and_chain_for(&mut self, holder: Option<i32>) {
        let restriction = self.context.loop_state.ball_restriction;
        if restriction != 0 && holder.is_some_and(|holder| holder != restriction) {
            return;
        }
        if self.hero_extras.worn.chain.is_some() && !self.hero_extras.chain_is_free(&self.objects) {
            self.impossible("bc already placed?");
            return;
        }
        self.put_ball_and_chain_down();
    }

    /// Which of the ball and chain is on top.
    /// C: ball.c:bc_order()
    fn find_ball_order(&mut self) -> BallOrder {
        let (ball, chain) = (
            self.hero_extras.ball_object(),
            self.hero_extras.chain_object(),
        );
        let at = self.objects.object_position(ball);
        if self.objects.object_position(chain) != at
            || self.objects.carried(ball)
            || self.hero.swallowed
        {
            return BallOrder::Apart;
        }
        let pile = self.level.objects_at[cell_index(at.x, at.y)];
        for object in self.objects.next_here_chain(pile) {
            if object == chain {
                return BallOrder::ChainOnTop;
            }
            if object == ball {
                return BallOrder::BallOnTop;
            }
        }
        self.impossible("bc_order:  ball&chain not in same location!");
        BallOrder::Apart
    }

    /// The hero goes blind, or is punished while `already_blind`: works out
    /// what is under the ball and chain.
    /// C: ball.c:set_bc()
    pub(crate) fn remember_under_ball_and_chain(&mut self, already_blind: bool) {
        let (ball, chain) = (
            self.hero_extras.ball_object(),
            self.hero_extras.chain_object(),
        );
        let on_floor = !self.objects.carried(ball);
        self.hero.ball_order = self.find_ball_order();
        self.hero.ball_and_chain_felt = if on_floor {
            BC_BALL | BC_CHAIN
        } else {
            BC_CHAIN
        };
        if already_blind || self.hero.swallowed {
            let glyph = self.level.remembered_glyph(self.hero.position);
            self.hero.glyph_under_chain = glyph;
            self.hero.glyph_under_ball = glyph;
            return;
        }
        // Since we can still see, remove the ball&chain and get the glyph that
        // would be beneath them. Then put the ball&chain back.
        let (ball_at, chain_at) = (
            self.objects.object_position(ball),
            self.objects.object_position(chain),
        );
        self.remove_object(chain);
        if on_floor {
            self.remove_object(ball);
        }
        self.update_location(chain_at.x, chain_at.y);
        self.hero.glyph_under_chain = self.level.remembered_glyph(chain_at);
        if self.hero.ball_order == BallOrder::Apart {
            self.place_object(chain, chain_at.x, chain_at.y);
            self.update_location(chain_at.x, chain_at.y);
            if on_floor {
                self.update_location(ball_at.x, ball_at.y); // See under ball.
                self.hero.glyph_under_ball = self.level.remembered_glyph(ball_at);
                self.place_object(ball, ball_at.x, ball_at.y);
                self.update_location(ball_at.x, ball_at.y); // Restore ball.
            }
        } else {
            self.hero.glyph_under_ball = self.hero.glyph_under_chain;
            if self.hero.ball_order == BallOrder::ChainOnTop {
                self.place_object(ball, ball_at.x, ball_at.y);
                self.place_object(chain, chain_at.x, chain_at.y);
            } else {
                self.place_object(chain, chain_at.x, chain_at.y);
                self.place_object(ball, ball_at.x, ball_at.y);
            }
            self.update_location(ball_at.x, ball_at.y);
        }
    }

    /// Before the hero moves: picks up the ball and chain, unless the hero is
    /// blind. `moved` says which of them will move (`BC_*`).
    /// C: ball.c:move_bc(), with `before`
    pub(crate) fn pick_up_ball_and_chain(&mut self, moved: u8) {
        if self.hero.blind() {
            return; // The blind hero's are moved afterwards.
        }
        if moved == 0 {
            // Neither ball nor chain is moving, so remember which was on top
            // until they are put back. The order is only valid when blind.
            self.hero.ball_order = self.find_ball_order();
        }
        let (ball, chain) = (
            self.hero_extras.ball_object(),
            self.hero_extras.chain_object(),
        );
        let on_floor = !self.objects.carried(ball);
        for object in [Some(chain), on_floor.then_some(ball)]
            .into_iter()
            .flatten()
        {
            self.remove_object(object);
            let at = self.objects.object_position(object);
            self.maybe_unhide_at(at.x, at.y);
            self.update_location(at.x, at.y);
        }
    }

    /// Puts the ball and chain back where they were picked up.
    /// C: ball.c:move_bc()
    pub(crate) fn put_back_ball_and_chain(&mut self) {
        self.settle_ball_and_chain(ChainDrag {
            moved: 0,
            ball: self.objects.object_position(self.hero_extras.ball_object()),
            chain: self
                .objects
                .object_position(self.hero_extras.chain_object()),
            delays: false,
        });
    }

    /// After the hero moves: puts the ball and chain where `drag` says. The
    /// blind hero knows that the two have moved from where they were felt.
    /// C: ball.c:move_bc()
    pub(crate) fn settle_ball_and_chain(&mut self, drag: ChainDrag) {
        let (ball, chain) = (
            self.hero_extras.ball_object(),
            self.hero_extras.chain_object(),
        );
        let ChainDrag {
            moved,
            ball: ball_to,
            chain: chain_to,
            ..
        } = drag;
        if !self.hero.blind() {
            let on_floor = !self.objects.carried(ball);
            let chain_on_top = moved & BC_CHAIN != 0
                || (moved == 0 && self.hero.ball_order == BallOrder::ChainOnTop);
            if chain_on_top {
                if on_floor {
                    self.place_object(ball, ball_to.x, ball_to.y);
                }
                self.place_object(chain, chain_to.x, chain_to.y);
            } else {
                self.place_object(chain, chain_to.x, chain_to.y);
                if on_floor {
                    self.place_object(ball, ball_to.x, ball_to.y);
                }
            }
            self.update_location(chain_to.x, chain_to.y);
            if on_floor {
                self.update_location(ball_to.x, ball_to.y);
            }
            return;
        }
        let (ball_at, chain_at) = (
            self.objects.object_position(ball),
            self.objects.object_position(chain),
        );
        let order = self.hero.ball_order;
        let felt = self.hero.ball_and_chain_felt;
        if moved == BC_BALL | BC_CHAIN {
            // Both ball and chain moved. If felt, drop glyph.
            if felt & BC_BALL != 0 {
                self.level
                    .set_remembered_glyph(ball_at, self.hero.glyph_under_ball);
            }
            if felt & BC_CHAIN != 0 {
                self.level
                    .set_remembered_glyph(chain_at, self.hero.glyph_under_chain);
            }
            self.hero.ball_and_chain_felt = 0;
            // Pick up glyph at new location.
            self.hero.glyph_under_ball = self.level.remembered_glyph(ball_to);
            self.hero.glyph_under_chain = self.level.remembered_glyph(chain_to);
            self.move_object(ball, ball_to);
            self.move_object(chain, chain_to);
        } else if moved & BC_BALL != 0 {
            if felt & BC_BALL != 0 {
                if order == BallOrder::Apart {
                    self.level
                        .set_remembered_glyph(ball_at, self.hero.glyph_under_ball);
                } else if order == BallOrder::BallOnTop {
                    if felt & BC_CHAIN != 0 {
                        self.map_object(chain, false); // Know chain is there.
                    } else {
                        self.level
                            .set_remembered_glyph(ball_at, self.hero.glyph_under_ball);
                    }
                }
                self.hero.ball_and_chain_felt &= !BC_BALL;
            }
            self.hero.glyph_under_ball = if ball_to != chain_to {
                self.level.remembered_glyph(ball_to)
            } else {
                self.hero.glyph_under_chain
            };
            self.move_object(ball, ball_to);
        } else if moved & BC_CHAIN != 0 {
            if felt & BC_CHAIN != 0 {
                if order == BallOrder::Apart {
                    self.level
                        .set_remembered_glyph(chain_at, self.hero.glyph_under_chain);
                } else if order == BallOrder::ChainOnTop {
                    if felt & BC_BALL != 0 {
                        self.map_object(ball, false);
                    } else {
                        self.level
                            .set_remembered_glyph(chain_at, self.hero.glyph_under_chain);
                    }
                }
                self.hero.ball_and_chain_felt &= !BC_CHAIN;
            }
            self.hero.glyph_under_chain = if ball_to != chain_to {
                self.level.remembered_glyph(chain_to)
            } else {
                self.hero.glyph_under_ball
            };
            self.move_object(chain, chain_to);
        }
        self.hero.ball_order = self.find_ball_order();
    }

    /// The hero is about to move to `at`: what that does to the ball and
    /// chain, which are taken off the map if the hero can see; `None` if it
    /// stops the hero. `allow_drag` is off only when a teleporting hero must
    /// drag the chain, while a step that looks the same must drag both.
    /// C: ball.c:drag_ball()
    pub(crate) fn drag_ball(&mut self, at: Coord, allow_drag: bool) -> Option<ChainDrag> {
        let to = at;
        let (ball, chain) = (
            self.hero_extras.ball_object(),
            self.hero_extras.chain_object(),
        );
        let (ball_at, chain_at) = (
            self.objects.object_position(ball),
            self.objects.object_position(chain),
        );
        let mut drag = ChainDrag {
            moved: 0,
            ball: ball_at,
            chain: chain_at,
            delays: false,
        };
        if squared(to, chain_at) <= 2 {
            self.pick_up_ball_and_chain(drag.moved); // Nothing moved.
            return Some(drag);
        }
        // Only need to move the chain?
        if self.objects.carried(ball) || near(to, ball_at) <= 2 {
            drag.moved = BC_CHAIN;
            self.pick_up_ball_and_chain(drag.moved);
            if self.objects.carried(ball) {
                // Move chain only if necessary.
                if near(to, chain_at) > 1 {
                    drag.chain = self.hero.position;
                }
                return Some(drag);
            }
            if let Some(place) = self.chain_place_between(to, allow_drag) {
                drag.chain = place;
                return Some(drag);
            }
            // Don't ever move the chain into solid rock: undo the lifting and
            // drag the ball instead.
            self.settle_ball_and_chain(drag);
        }
        self.drag_ball_itself(to, drag)
    }

    /// Where the chain goes when the hero moves to `to` near the ball; `None`
    /// if that would be in solid rock, and the ball must be dragged instead.
    /// C: ball.c:drag_ball()
    fn chain_place_between(&mut self, to: Coord, allow_drag: bool) -> Option<Coord> {
        let hero = self.hero.position;
        let ball = self.objects.object_position(self.hero_extras.ball_object());
        let chain = self
            .objects
            .object_position(self.hero_extras.chain_object());
        let in_middle = |at: Coord| near(to, at) <= 1 && near(at, ball) <= 1;
        let already_in_rock = self.level.chain_is_blocked(hero)
            || self.level.chain_is_blocked(chain)
            || self.level.chain_is_blocked(ball);
        let midpoint = Coord {
            x: (ball.x + to.x) / 2,
            y: (ball.y + to.y) / 2,
        };
        let unless_rock =
            |g: &Self, at: Coord| (already_in_rock || !g.level.chain_is_blocked(at)).then_some(at);
        let distance = squared(to, ball);
        match distance {
            // Two spaces diagonal from ball, move chain in-between.
            8 => unless_rock(self, midpoint),
            // Player is distance 2/1 from ball; move chain to one of the two
            // spaces between, the one closest to its current position.
            5 => {
                let (first, second) = if (to.x - ball.x).abs() == 1 {
                    let y = midpoint.y;
                    (Coord { x: to.x, y }, Coord { x: ball.x, y })
                } else {
                    let x = midpoint.x;
                    (Coord { x, y: to.y }, Coord { x, y: ball.y })
                };
                let (first_rock, second_rock) = (
                    self.level.chain_is_blocked(first),
                    self.level.chain_is_blocked(second),
                );
                // Avoid pathological cases *if* not teleporting.
                let pathological = |rock: Coord| {
                    allow_drag
                        && ((squared(hero, ball) == 5 && squared(to, rock) == 1)
                            || (squared(hero, ball) == 4 && squared(to, rock) == 2))
                };
                if first_rock && !second_rock && !already_in_rock {
                    return (!pathological(first)).then_some(second);
                }
                if !first_rock && second_rock && !already_in_rock {
                    return (!pathological(second)).then_some(first);
                }
                if first_rock && second_rock && !already_in_rock {
                    return None;
                }
                let (d1, d2) = (squared(first, chain), squared(second, chain));
                if d1 < d2 || (d1 == d2 && self.rng.below(2) != 0) {
                    Some(first)
                } else {
                    Some(second)
                }
            }
            // Ball is two spaces horizontal or vertical from player; move chain
            // in-between *unless* current chain position is OK.
            4 => {
                if in_middle(chain) {
                    Some(chain)
                } else {
                    unless_rock(self, midpoint)
                }
            }
            // Ball is one space diagonal from player, and the chain is not
            // between them any more.
            2 if squared(to, chain) == 4 => {
                let place = if chain.y == to.y {
                    Coord {
                        x: ball.x,
                        y: chain.y,
                    }
                } else {
                    Coord {
                        x: chain.x,
                        y: ball.y,
                    }
                };
                unless_rock(self, place)
            }
            0..=2 => Some(if in_middle(chain) {
                chain // Do nothing if possible.
            } else if in_middle(hero) {
                hero // Otherwise try to drag chain to player's old position.
            } else {
                to // They must have teleported, for this to happen.
            }),
            _ => {
                self.impossible("bad chain movement");
                Some(chain)
            }
        }
    }

    /// The hero drags the ball on the way to `to`.
    /// C: ball.c:drag_ball(), from `drag`
    fn drag_ball_itself(&mut self, to: Coord, mut drag: ChainDrag) -> Option<ChainDrag> {
        let hero = self.hero.position;
        let (ball, chain) = (
            self.hero_extras.ball_object(),
            self.hero_extras.chain_object(),
        );
        let (ball_at, chain_at) = (
            self.objects.object_position(ball),
            self.objects.object_position(chain),
        );
        if self.near_capacity() > SLT_ENCUMBER && squared(to, hero) <= 2 {
            let all = if self.hero_extras.inventory.is_some() {
                "carry all that and also "
            } else {
                ""
            };
            self.you(&format!("cannot {all}drag the heavy iron ball."));
            self.set_multi_turn(0);
            return None;
        }
        // Water not mere continuation of previous water.
        let into_water = self.is_pool(chain_at.x, chain_at.y)
            && (self.level.terrain_at(chain_at.x, chain_at.y) == Terrain::Pool
                || !self.is_pool(ball_at.x, ball_at.y)
                || self.level.terrain_at(ball_at.x, ball_at.y) == Terrain::Pool);
        let trap = if into_water {
            None
        } else {
            self.level.trap_at(chain_at).filter(|&t| {
                let kind = i32::from(self.level.traps[t].kind);
                is_pit(kind) || is_hole(kind)
            })
        };
        if into_water || trap.is_some() {
            if self.hero.levitation() {
                self.you_feel("a tug from the iron ball.");
                if let Some(trap) = trap {
                    self.level.traps[trap].seen = true;
                }
            } else {
                self.ball_jerks_hero_back(drag);
                return None;
            }
        }
        drag.moved = BC_BALL | BC_CHAIN;
        self.pick_up_ball_and_chain(drag.moved);
        if squared(to, hero) > 2 {
            // Awful case: we're still in range of the ball, so we thought we
            // could only move the chain, but it turned out that the target
            // square for the chain was rock, so we had to drag it instead. But
            // we can't drag it either, because we teleported and are more than
            // one square from our old position. Revert to the teleport
            // behavior.
            drag.ball = to;
            drag.chain = to;
        } else {
            // Generally, chain moves to hero's previous location and ball moves
            // to chain's previous location, except that we try to keep the
            // chain directly between the hero and the ball. But, take the
            // simple approach if the hero's previous location or the potential
            // between location is inaccessible.
            drag.chain = hero;
            if squared(to, chain_at) == 4 && !self.level.chain_is_blocked(hero) {
                let between = Coord {
                    x: (to.x + chain_at.x) / 2,
                    y: (to.y + chain_at.y) / 2,
                };
                if !self.level.chain_is_blocked(between) {
                    drag.chain = between;
                }
            }
            drag.ball = chain_at;
        }
        drag.delays = true;
        Some(drag)
    }

    /// The ball has fallen into something and pulls the hero back.
    /// C: ball.c:drag_ball()
    fn ball_jerks_hero_back(&mut self, mut drag: ChainDrag) {
        let (ball, chain) = (
            self.hero_extras.ball_object(),
            self.hero_extras.chain_object(),
        );
        let chain_at = self.objects.object_position(chain);
        self.you("are jerked back by the iron ball!");
        if let Some(victim) = self.level.monster_at_position(chain_at.x, chain_at.y) {
            let die_roll = self.rng.roll(20);
            let mut to_hit = -2 + self.luck() + self.monster_armor_class(victim);
            to_hit += self.missile_adjustment(victim, ball, true);
            if to_hit >= die_roll {
                self.hero_hits_monster(victim, Some(ball), BlowKind::Dragged, die_roll);
            } else {
                let what = self.object_name(ball);
                self.report_missile(&what, victim, "miss", ".");
            }
        }
        // Now check again in case it died.
        if self
            .level
            .monster_at_position(chain_at.x, chain_at.y)
            .is_none()
            && self.level.in_out_region(chain_at.x, chain_at.y)
        {
            self.hero.position = self.objects.object_position(chain);
            self.update_location(self.hero.previous_position.x, self.hero.previous_position.y);
        }
        self.set_multi_turn(0);
        drag.moved = BC_BALL;
        self.pick_up_ball_and_chain(drag.moved);
        drag.ball = self.objects.object_position(chain);
        self.settle_ball_and_chain(drag);
        self.spot_effects(true);
    }

    /// The ball, thrown or dropped at (`x`, `y`), pulls the hero after it.
    /// C: ball.c:drop_ball()
    pub(crate) fn drop_ball(&mut self, x: i16, y: i16) {
        let blind = self.hero.blind();
        if blind {
            self.hero.ball_order = self.find_ball_order(); // Get the order.
            // Pick up glyph.
            self.hero.glyph_under_ball = if self.hero.ball_order != BallOrder::Apart {
                self.hero.glyph_under_chain
            } else {
                self.level.remembered_glyph(Coord { x, y })
            };
        }
        if self.hero.is_at(x, y) {
            return;
        }
        if self.hero.trap_turns != 0
            && !matches!(self.hero.trap_type, HOLD_IN_FLOOR | HOLD_BURIED_BALL)
        {
            self.ball_pulls_hero_out_of_trap();
        }
        self.hero.previous_position.x = self.hero.position.x;
        self.hero.previous_position.y = self.hero.position.y;
        let falls_in = !self.hero.levitation()
            && self.level.monster_at_position(x, y).is_none()
            && self.hero.trap_turns == 0
            && (self.is_pool(x, y)
                || self.level.trap_at(Coord { x, y }).is_some_and(|t| {
                    let kind = i32::from(self.level.traps[t].kind);
                    is_pit(kind) || is_hole(kind)
                }))
            && self.level.in_out_region(x, y);
        let short = Coord {
            x: x - self.hero.dx as i16,
            y: y - self.hero.dy as i16,
        };
        if falls_in {
            self.hero.position = Coord { x, y };
        } else if self.level.in_out_region(short.x, short.y) {
            self.hero.position = short;
        }
        self.display.vision.full_recalc = true; // Hero has moved, recalc vision later.
        let chain = self.hero_extras.chain_object();
        let hero = self.hero.position;
        if blind {
            // Drop glyph under the chain.
            if self.hero.ball_and_chain_felt & BC_CHAIN != 0 {
                let at = self.objects.object_position(chain);
                self.level
                    .set_remembered_glyph(at, self.hero.glyph_under_chain);
            }
            self.hero.ball_and_chain_felt = 0; // Feel nothing.
            // Pick up new glyph.
            self.hero.glyph_under_chain = if self.hero.ball_order != BallOrder::Apart {
                self.hero.glyph_under_ball
            } else {
                self.level.remembered_glyph(hero)
            };
        }
        self.move_object(chain, hero);
        if self.hero.blind() {
            self.hero.ball_order = self.find_ball_order();
        }
        let (old_x, old_y) = (self.hero.previous_position.x, self.hero.previous_position.y);
        self.update_location(old_x, old_y); // Clean up old position.
        if !self.hero.is_at(old_x, old_y) {
            self.spot_effects(true);
        }
    }

    /// C: ball.c:drop_ball()
    fn ball_pulls_hero_out_of_trap(&mut self) {
        let pull = |g: &mut Self, what: &str| {
            g.print_message(&format!("The ball pulls you out of the {what}!"));
        };
        match self.hero.trap_type {
            HOLD_PIT => pull(self, "pit"),
            HOLD_WEB => {
                pull(self, "web");
                self.print_message_the("web is destroyed!");
                if let Some(web) = self.level.trap_at(self.hero.position) {
                    self.delete_trap(web);
                }
            }
            HOLD_LAVA => {
                let lava = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "lava");
                pull(self, lava);
            }
            HOLD_BEAR_TRAP => {
                let left = self.rng.below(3) != 0;
                pull(self, "bear trap");
                let turns = self.rng.range(1000, 500);
                self.set_wounded_legs(if left { LEFT_SIDE } else { RIGHT_SIDE }, turns);
                if self.hero.steed.is_none() {
                    let side = if left { "left" } else { "right" };
                    let leg = self.hero.body_part(&self.catalog, LEG);
                    self.your(&format!("{side} {leg} is severely damaged."));
                    let damage = self.hero.maybe_half_physical_damage(2);
                    self.lose_hit_points(
                        damage,
                        Killer::By("leg damage from being pulled out of a bear trap"),
                    );
                }
            }
            _ => {}
        }
        self.free_hero_from_trap(true);
        let hero = self.hero.position;
        self.fill_pit(hero.x, hero.y);
    }

    /// Things fall from the hero's pack on the stairs.
    /// C: ball.c:litter()
    fn litter_stairs(&mut self) {
        let capacity = self.weight_cap();
        for object in self.objects.object_chain(self.hero_extras.inventory) {
            if Some(object) == self.hero_extras.worn.ball
                || self.rng.roll(capacity) > self.objects.get(object).weight as i32
                || !self.can_let_go(object, "")
            {
                continue;
            }
            let name = self.your_object_name(object);
            let it = if self.objects.get(object).quantity == 1 {
                "it"
            } else {
                "they"
            };
            let fall = self.objects.object_tense(&self.catalog, object, "fall");
            self.you(&format!(
                "drop {name} and {it} {fall} down the stairs with you."
            ));
            self.set_not_worn(Some(object));
            self.remove_from_inventory(object);
            self.hit_floor(object, false);
        }
    }

    /// The hero falls down the stairs with the ball.
    /// C: ball.c:drag_down()
    pub(crate) fn ball_drags_hero_downstairs(&mut self) {
        let ball = self.hero_extras.ball_object();
        let carried = self.objects.carried(ball);
        // Assume that the ball falls forward if: a) the character is wielding
        // it, or b) the character has both hands available to hold it, or c)
        // (perhaps) it falls forward out of his non-weapon hand.
        let forward = carried
            && (self.hero_extras.worn.weapon == Some(ball)
                || self.hero_extras.worn.weapon.is_none()
                || self.rng.below(3) == 0);
        if carried && !self.welded(ball) {
            self.you("lose your grip on the iron ball.");
        }
        // Previous level is still displayed although you went down the stairs.
        self.clear_screen();
        const DRAGGED: Killer = Killer::Plain("dragged downstairs by an iron ball");
        if forward {
            if self.rng.below(6) != 0 {
                self.print_message_the("iron ball drags you downstairs!");
                let damage = self.rng.roll(6);
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, DRAGGED);
                self.litter_stairs();
            }
            return;
        }
        let mut drag_chance = 3;
        if self.rng.below(2) != 0 {
            self.print_message_the("iron ball smacks into you!");
            let damage = self.rng.roll(20);
            let damage = self.hero.maybe_half_physical_damage(damage);
            self.lose_hit_points(damage, Killer::An("iron ball collision"));
            self.exercise(A_STR, false);
            drag_chance -= 2;
        }
        if drag_chance >= self.rng.roll(6) {
            self.print_message_the("iron ball drags you downstairs!");
            let damage = self.rng.roll(3);
            let damage = self.hero.maybe_half_physical_damage(damage);
            self.lose_hit_points(damage, DRAGGED);
            self.exercise(A_STR, false);
            self.litter_stairs();
        }
    }

    /// The hero is chained to an iron ball: `source` if that is one, or a new
    /// one, for a cursed scroll `source` or an angry god. If the hero already
    /// is, the ball gets heavier.
    /// C: read.c:punish()
    pub(crate) fn punish(&mut self, source: Option<ObjectId>) {
        const WT_IRON_BALL_INCR: u32 = 160;
        // angrygods() gives no source.
        let reused = source.filter(|&s| self.objects.get(s).kind == HEAVY_IRON_BALL);
        let cursed = source.is_some_and(|s| self.objects.get(s).cursed);
        if reused.is_none() {
            self.you("are being punished for your misbehavior!");
        }
        if let Some(ball) = self.hero_extras.worn.ball {
            self.your("iron ball gets heavier.");
            self.objects.get_mut(ball).weight += WT_IRON_BALL_INCR * (1 + u32::from(cursed));
            return;
        }
        let t = self.creature_type(crate::monster::traits::Creature::Hero);
        if t.amorphous() || t.is_whirly() || t.unsolid() {
            let ball = reused.unwrap_or_else(|| {
                self.print_message("A ball and chain appears, then falls away.");
                self.make_random_object(BALL_CLASS, true)
            });
            self.drop_free(ball, false);
            return;
        }
        let chain = self.make_random_object(CHAIN_CLASS, true);
        self.set_worn(Some(chain), W_CHAIN);
        let ball = reused.unwrap_or_else(|| self.make_random_object(BALL_CLASS, true));
        self.set_worn(Some(ball), W_BALL);
        if !self.hero.swallowed {
            self.place_ball_and_chain();
            if self.hero.blind() {
                self.remember_under_ball_and_chain(true);
            }
            // See ball&chain if can't see self.
            let hero = self.hero.position;
            self.update_location(hero.x, hero.y);
        }
    }

    /// The hero is no longer punished: the chain goes away, and the ball that
    /// was attached to it stays.
    /// C: read.c:unpunish()
    pub(crate) fn unpunish(&mut self) {
        let chain = self.hero_extras.chain_object();
        self.set_worn(None, W_CHAIN);
        self.destroy_object(chain);
        self.set_worn(None, W_BALL);
    }

    /// The buried iron ball at or near `at`, if the hero is held by one or
    /// not held.
    /// C: dig.c:buried_ball()
    pub(crate) fn buried_ball_near(&self, at: Coord) -> Option<ObjectId> {
        if self.hero.trap_turns != 0 && self.hero.trap_type != HOLD_BURIED_BALL {
            return None;
        }
        let mut nearest: Option<(i32, ObjectId)> = None;
        for object in self.objects.object_chain(self.level.buried_objects) {
            if self.objects.get(object).kind != HEAVY_IRON_BALL {
                continue;
            }
            let place = self.objects.object_position(object);
            if place == at {
                return Some(object);
            }
            let distance = squared(place, at);
            if distance <= 8 && nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, object));
            }
        }
        nearest.map(|(_, object)| object)
    }

    /// The buried ball that holds the hero comes up, and is not attached to
    /// them any more.
    /// C: dig.c:buried_ball_to_freedom()
    pub(crate) fn buried_ball_to_freedom(&mut self) {
        if let Some(ball) = self.buried_ball_near(self.hero.position) {
            let at = self.objects.object_position(ball);
            self.extract_object(ball);
            self.place_object(ball, at.x, at.y);
            self.stack_object(ball);
            self.free_hero_from_trap(true);
            self.level.delete_engraving_at(at.x, at.y);
            self.update_location(at.x, at.y);
        }
    }

    /// The buried ball that holds the hero comes up, and the hero is punished
    /// with it again.
    /// C: dig.c:buried_ball_to_punishment()
    pub(crate) fn buried_ball_to_punishment(&mut self) {
        if let Some(ball) = self.buried_ball_near(self.hero.position) {
            let at = self.objects.object_position(ball);
            self.extract_object(ball);
            self.punish(Some(ball)); // The ball marks an unearthed buried ball.
            self.free_hero_from_trap(false);
            self.level.delete_engraving_at(at.x, at.y);
            self.update_location(at.x, at.y);
        }
    }
}

impl HeroExtras {
    /// Whether the hero's chain is off the map.
    pub(crate) fn chain_is_free(&self, objects: &ObjectStore) -> bool {
        self.worn
            .chain
            .is_some_and(|chain| objects.get(chain).location == OBJ_FREE)
    }

    /// Whether the punished hero's ball lies on the floor.
    pub(crate) fn ball_is_on_floor(&self, objects: &ObjectStore) -> bool {
        self.worn
            .ball
            .is_some_and(|ball| objects.get(ball).location == OBJ_FLOOR)
    }
}

impl ObjectStore {
    fn object_position(&self, object: ObjectId) -> Coord {
        let o = self.get(object);
        o.position
    }
}

impl Level {
    /// The glyph remembered at `at`.
    fn remembered_glyph(&self, at: Coord) -> i32 {
        self.memory[cell_index(at.x, at.y)].glyph
    }

    fn set_remembered_glyph(&mut self, at: Coord, glyph: i32) {
        self.memory[cell_index(at.x, at.y)].glyph = glyph;
    }

    /// Whether the chain cannot lie at `at`.
    /// C macro: ball.c:IS_CHAIN_ROCK()
    fn chain_is_blocked(&self, at: Coord) -> bool {
        self.terrain_at(at.x, at.y).is_obstructed() || self.closed_door(at.x, at.y)
    }
}

impl HeroExtras {
    fn ball_object(&self) -> ObjectId {
        self.worn
            .ball
            .expect("callers act on a punished hero, who has a ball (restore checks it)")
    }

    fn chain_object(&self) -> ObjectId {
        self.worn
            .chain
            .expect("callers act on a punished hero, who has a chain (restore checks it)")
    }
}
