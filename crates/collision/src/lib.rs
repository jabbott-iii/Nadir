// Copyright 2026 Joseph Anthony Abbott III
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Kinematic collision, spatial queries, pathfinding and steering for
//! top-down 2D games: shapes, solid tiles, a spatial hash, move-and-slide,
//! casts, overlap queries, triggers, A*, flow fields, steering behaviors
//! and local avoidance.
//!
//! It is the collision of [Nadir](https://github.com/jabbott-iii/Nadir),
//! a plain library over `nadir-core`, with no rigid-body physics
//! (ADR-0011). Games reach it through the `nadir_engine` facade, as
//! `nadir::collision`: each tick the facade copies the entities' colliders
//! into a [`CollisionWorld`], moves the entities that have both a velocity
//! and a collider with [`move_and_slide`] (one with a velocity and no
//! collider moves freely), sends the [`Triggers`]' pairs as events, and gives
//! systems the world, in its `Collisions` resource, for casts and queries.
//! Use this crate directly to drive a world of your own, as below.
//!
//! The design is in
//! [`docs/subsystems/collision.md`](https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/collision.md),
//! and the choices made where it was open in ADR-0021 and ADR-0026.
//!
//! # What is here
//!
//! - **Colliders:** a [`Shape`], a box, a circle or a convex polygon; a
//!   [`Collider`], that shape with its offset from the entity's position,
//!   its layer and mask ([`LayerMask`]), and its [`ColliderKind`], solid or
//!   trigger. [`Collider::solid`] and [`Collider::trigger`] make one on
//!   every layer.
//! - **Polygons:** [`ConvexPolygon::new`] makes one of 3 to 16 points, or
//!   says with a [`ShapeError`] what is wrong with them.
//!   [`CollisionWorld::rebuild_turned`] turns each polygon by its
//!   collider's rotation.
//! - **Tiles:** a [`TileGrid`], a solid bit per square cell, with a cell
//!   size, an origin and a layer. The world holds one
//!   ([`CollisionWorld::set_grid`], [`CollisionWorld::grid_mut`]); there
//!   are no colliders per tile.
//! - **The world:** [`CollisionWorld::rebuild`] replaces the colliders and
//!   rebuilds the spatial hash, once a tick, or
//!   [`CollisionWorld::rebuild_turned`], with each collider's rotation. Each collider comes with an id
//!   of the caller's, which lasts as long as the caller wants, and gets an
//!   index, its place in the list, which lasts until the next rebuild.
//!   Colliders given one id are one body, such as the parts of one hull:
//!   a move, a cast that ignores one of them, or a trigger never meets
//!   another of them. [`CollisionWorld::set_position`] moves one between
//!   rebuilds, so that the movers after it see where it went.
//! - **Movement:** [`move_and_slide`] moves a collider and gives where it
//!   ends, with the [`Contact`]s that stopped it. [`EPSILON`] is its
//!   tolerance.
//! - **Casts:** [`CollisionWorld::segment`] (a line of sight),
//!   [`CollisionWorld::sweep_aabb`] and [`CollisionWorld::sweep_circle`]
//!   (a moving shape, such as a projectile) give the first [`SweepHit`]:
//!   the [`Obstacle`], when, where, its normal, the point where they touch
//!   and, on a polygon, the edge.
//! - **Overlap queries:** [`CollisionWorld::point`],
//!   [`CollisionWorld::aabb`] and [`CollisionWorld::circle`] fill a list of
//!   colliders' indices; [`CollisionWorld::nearest`] gives the nearest one.
//! - **Triggers:** [`Triggers::update`], once a tick, or
//!   [`Triggers::update_with`], which shares a crowd of triggers between a
//!   job pool's workers, then [`Triggers::entered`] and
//!   [`Triggers::exited`]: the [`TriggerPair`]s, by id, that began and
//!   stopped overlapping.
//! - **Paths:** [`Pathfinder`], A* on the tile grid, 8-connected with no
//!   corner cut, whose [`find`](Pathfinder::find) smooths the path for an
//!   agent's size with [`line_of_sight`]; [`PathQueue`], requests by key
//!   searched a budget of expansions a tick; [`FlowField`], the way to one
//!   goal from every cell, for a crowd.
//! - **Steering:** pure functions that each give a desired velocity:
//!   [`seek`], [`flee`], [`arrive`] (with an [`Arrival`]), [`orbit`] (in a
//!   [`Turn`]), [`follow_path`], and [`pursue`], which leads a moving
//!   target with [`intercept_point`]. [`avoid`] turns a desired velocity
//!   aside from an [`Agent`]'s [`Neighbor`]s, which [`neighbors`] finds,
//!   and from [`Danger`] zones, by trying [`DIRECTIONS`] directions round
//!   it (ADR-0126).
//!
//! # Example
//!
//! A tick by hand: a room with a wall of tiles, a player and a barrel. The
//! player walks down onto the barrel, then looks right through the wall.
//!
//! ```
//! use nadir_collision::{
//!     Collider, CollisionWorld, LayerMask, Obstacle, Shape, TileGrid, move_and_slide,
//! };
//! use nadir_core::{IVec2, Vec2};
//!
//! // 10 × 10 cells of 16 px, with a wall down column 6, from x = 96 to 112.
//! let mut grid = TileGrid::new(10, 10, 16.0, Vec2::ZERO);
//! for y in 0..10 {
//!     grid.set_solid(IVec2::new(6, y), true);
//! }
//! let mut world = CollisionWorld::new();
//! world.set_grid(grid);
//!
//! // The colliders of this tick: each an id of yours (an entity's, say),
//! // its entity's position and the collider. Collider `i` is the `i`th.
//! let player = Collider {
//!     // From the entity's position, its feet, to the box's center.
//!     offset: Vec2::new(0.0, -4.0),
//!     ..Collider::solid(Shape::Aabb { half: Vec2::splat(4.0) })
//! };
//! let barrel = Collider::solid(Shape::Circle { radius: 6.0 });
//! world.rebuild([
//!     (1, Vec2::new(40.0, 60.0), player),
//!     (2, Vec2::new(40.0, 100.0), barrel),
//! ]);
//! assert_eq!(world.id(1), 2);
//!
//! // The player walks 40 px down, and stops with its feet on the barrel's
//! // top, at y = 94.
//! let mut contacts = Vec::new();
//! let end = move_and_slide(&world, 0, Vec2::new(40.0, 60.0), Vec2::new(0.0, 40.0), &mut contacts);
//! assert_eq!(end, Vec2::new(40.0, 94.0));
//! assert_eq!(contacts[0].obstacle, Obstacle::Collider(1));
//! assert_eq!(contacts[0].normal, Vec2::new(0.0, -1.0));
//! // Tell the world, so that later moves and queries see it there.
//! world.set_position(0, end);
//!
//! // A line of sight to the right, ignoring the player's own collider,
//! // meets the wall.
//! let eye = Vec2::new(40.0, 90.0);
//! let hit = world
//!     .segment(eye, Vec2::new(150.0, 90.0), LayerMask::ALL, Some(0))
//!     .expect("the wall is in the way");
//! assert_eq!(hit.obstacle, Obstacle::Tile(IVec2::new(6, 5)));
//!
//! // What is within 12 px of the barrel's center: both, by index. Reuse
//! // the list from tick to tick.
//! let mut found = Vec::new();
//! world.circle(Vec2::new(40.0, 100.0), 12.0, LayerMask::ALL, &mut found);
//! assert_eq!(found, [0, 1]);
//! assert_eq!(
//!     world.nearest(Vec2::new(40.0, 120.0), 32.0, LayerMask::ALL, None),
//!     Some(1)
//! );
//! # fn shared<T: Send + Sync>() {}
//! # shared::<CollisionWorld>();
//! ```
//!
//! # Who meets whom
//!
//! A collider's `layer` is what it is and its `mask` what it collides with
//! or detects, as sets of 32 layers. Name them once, with
//! [`LayerMask::bit`]:
//!
//! - A solid collider stops a mover whose mask has its layer.
//! - The tiles stop a mover whose mask has the grid's
//!   [`layer`](TileGrid::layer), every layer unless it is set.
//! - A trigger stops nothing, and a trigger that moves is stopped by tiles
//!   only. It detects any other collider, solid or trigger, whose layer is
//!   in its mask.
//! - Overlap queries match every collider whose layer is in the query's
//!   mask; casts stop at solids only.
//!
//! ```
//! use nadir_collision::{Collider, CollisionWorld, LayerMask, Shape, TileGrid, move_and_slide};
//! use nadir_core::{IVec2, Vec2};
//!
//! const WALLS: LayerMask = LayerMask::bit(0);
//! const PLAYER: LayerMask = LayerMask::bit(1);
//! const GHOSTS: LayerMask = LayerMask::bit(2);
//!
//! let mut grid = TileGrid::new(8, 8, 16.0, Vec2::ZERO);
//! grid.set_solid(IVec2::new(4, 3), true);
//! grid.layer = WALLS;
//! let mut world = CollisionWorld::new();
//! world.set_grid(grid);
//!
//! // A ghost collides with the player, not with walls.
//! let ghost = Collider {
//!     layer: GHOSTS,
//!     mask: PLAYER,
//!     ..Collider::solid(Shape::Circle { radius: 4.0 })
//! };
//! let start = Vec2::new(40.0, 56.0);
//! world.rebuild([(1, start, ghost)]);
//! let mut contacts = Vec::new();
//! let end = move_and_slide(&world, 0, start, Vec2::new(60.0, 0.0), &mut contacts);
//! assert_eq!(end, Vec2::new(100.0, 56.0));
//! assert!(contacts.is_empty());
//! ```
//!
//! # Triggers
//!
//! [`Triggers`] compares each update's overlapping pairs with the last
//! one's. Pairs are by id, so a pair that goes on overlapping is not
//! reported again when the colliders' order changes, and a collider that
//! leaves the world ends its pairs. A trigger never detects a collider with
//! its own id, and two colliders of one id in it are one pair.
//!
//! ```
//! use nadir_collision::{Collider, CollisionWorld, Shape, TriggerPair, Triggers};
//! use nadir_core::Vec2;
//!
//! let door = Collider::trigger(Shape::Circle { radius: 8.0 });
//! let player = Collider::solid(Shape::Aabb { half: Vec2::splat(4.0) });
//! let mut world = CollisionWorld::new();
//! let mut triggers = Triggers::new();
//!
//! world.rebuild([(10, Vec2::ZERO, door), (20, Vec2::new(50.0, 0.0), player)]);
//! triggers.update(&world);
//! assert!(triggers.entered().is_empty());
//!
//! // The player walks up to the door.
//! world.rebuild([(10, Vec2::ZERO, door), (20, Vec2::new(6.0, 0.0), player)]);
//! triggers.update(&world);
//! let pair = TriggerPair { trigger: 10, other: 20 };
//! assert_eq!(triggers.entered(), [pair]);
//!
//! // And leaves the world.
//! world.rebuild([(10, Vec2::ZERO, door)]);
//! triggers.update(&world);
//! assert_eq!(triggers.exited(), [pair]);
//! ```
//!
//! # Polygons
//!
//! A [`ConvexPolygon`] is 3 to 16 points round a convex shape, relative
//! to its collider's center. [`CollisionWorld::rebuild_turned`] turns it
//! about that center by the collider's rotation, in radians, clockwise on
//! screen. The overlap queries, the triggers, the casts and
//! [`move_and_slide`] meet its turned outline exactly, and a cast's
//! [`SweepHit`] says which edge it met, and where. A polygon that
//! [`move_and_slide`] moves, though, moves as the square that holds it at
//! every rotation: move a ship as a box or a circle, and keep its polygon
//! for hits.
//!
//! ```
//! use nadir_collision::{Collider, CollisionWorld, ConvexPolygon, LayerMask, Shape, ShapeError};
//! use nadir_core::Vec2;
//!
//! // A blade 40 px long, pointing right from its hilt, which is its
//! // center.
//! let blade = [Vec2::new(0.0, -1.0), Vec2::new(40.0, 0.0), Vec2::new(0.0, 1.0)];
//! let blade = Collider::solid(Shape::Polygon(ConvexPolygon::new(&blade)?));
//! // Turned a quarter turn clockwise on screen, it points down.
//! let mut world = CollisionWorld::new();
//! world.rebuild_turned([(1, Vec2::ZERO, std::f32::consts::FRAC_PI_2, blade)]);
//! let mut found = Vec::new();
//! world.point(Vec2::new(0.0, 30.0), LayerMask::ALL, &mut found);
//! assert_eq!(found, [0]);
//! world.point(Vec2::new(30.0, 0.0), LayerMask::ALL, &mut found);
//! assert!(found.is_empty());
//!
//! // A shot from the left, across the blade's middle, meets its left side
//! // as turned: the edge from its tip, point 1, to point 2.
//! let hit = world
//!     .segment(Vec2::new(-20.0, 20.0), Vec2::new(20.0, 20.0), LayerMask::ALL, None)
//!     .expect("the blade is in the way");
//! assert_eq!(hit.edge, Some(1));
//! assert!(hit.point.approx_eq(Vec2::new(-0.5, 20.0), 1e-3));
//!
//! // Points with a dent are refused.
//! let dented = [(0.0, 0.0), (8.0, 0.0), (8.0, 8.0), (4.0, 2.0), (0.0, 8.0)];
//! let dented = dented.map(|(x, y)| Vec2::new(x, y));
//! assert_eq!(ConvexPolygon::new(&dented), Err(ShapeError::NotConvex));
//! # Ok::<(), ShapeError>(())
//! ```
//!
//! # Paths
//!
//! An agent asks a [`PathQueue`] for a path, and the queue searches a
//! budget of expansions an update, so that many agents asking at once
//! expand no more cells in a tick than the budget. The path comes as the
//! points to walk through, smoothed for the agent's box.
//!
//! ```
//! use nadir_collision::{FlowField, PathQueue, PathRequest, PathResult, TileGrid};
//! use nadir_core::{IVec2, Vec2};
//!
//! // A room of 8 × 6 cells of 16 px, with a wall down column 4 but for
//! // a gap in row 4.
//! let mut grid = TileGrid::new(8, 6, 16.0, Vec2::ZERO);
//! for y in [0, 1, 2, 3, 5] {
//!     grid.set_solid(IVec2::new(4, y), true);
//! }
//! let mut paths = PathQueue::new();
//! let from = Vec2::new(24.0, 24.0);
//! let to = Vec2::new(104.0, 24.0);
//! // Agent 7, a box of 10 × 6 px, from the west side to the east.
//! paths.request(7, PathRequest::new(from, to).with_clearance(Vec2::new(5.0, 3.0)));
//! assert!(paths.is_pending(&7));
//! paths.update(&grid);
//! let Some(PathResult::Found(points)) = paths.result(&7) else {
//!     panic!("there is a way through the gap");
//! };
//! // Where it was, round the wall's end through the gap, to the goal.
//! assert_eq!(points.first(), Some(&from));
//! assert_eq!(points.last(), Some(&to));
//! assert!(points.iter().any(|point| point.y > 64.0));
//!
//! // A pack's way to the same place, from every cell.
//! let mut field = FlowField::new();
//! assert!(field.compute(&grid, to));
//! // From the start's cell, down toward the gap.
//! assert_eq!(field.direction_at(from), Vec2::new(0.0, 1.0));
//! ```
//!
//! # Using it well
//!
//! - **Units:** pixels, +X right and +Y down. A collider's position is its
//!   entity's, its feet, and its `offset` goes from there to the shape's
//!   center.
//! - **Touching is not overlapping:** shapes that only touch do not
//!   overlap, and a point on an edge is outside. A mover against a wall
//!   stays put when pushed into it, and leaves it freely.
//! - **Tiles:** cells outside the grid are not solid, so a level needs
//!   walls round its edge. Neighboring cells share their edges exactly
//!   ([`TileGrid::cell_rect`]), so a mover slides along a wall of tiles
//!   without snagging on the seams.
//! - **Speed:** a move is split into up to 16 substeps, and each axis is
//!   swept, so nothing tunnels through a thin wall however far it goes;
//!   nor does a cast. Hash in cells ([`CollisionWorld::with_cell_size`],
//!   64 px by [default](CollisionWorld::DEFAULT_CELL_SIZE)) at least twice
//!   the size of a typical collider. A collider over 1,024 cells, or one
//!   moved more than a quarter of a cell since the rebuild, is checked by
//!   every query until the next rebuild.
//! - **Determinism:** results come in the same order on every run: no
//!   result depends on a hash map's order. Queries give colliders kept
//!   aside first, then those moved far, then cell by cell, row by row, by
//!   index ([`CollisionWorld`] has the details). Ties go to the lower
//!   index, or to a tile before a collider.
//! - **Allocation:** [`CollisionWorld::rebuild`],
//!   [`CollisionWorld::rebuild_turned`], [`Triggers::update`] and
//!   [`Triggers::update_with`] keep their buffers, and queries and moves
//!   fill a `Vec` you pass in, so a steady tick that reuses them allocates
//!   nothing.
//! - **Errors:** only [`ConvexPolygon::new`] returns one, a [`ShapeError`]
//!   that says what is wrong with the points. Sizes must be finite and not
//!   negative: others give meaningless results, but nothing panics or
//!   returns NaN for them. A move or cast with no motion, or with a
//!   position or motion that is not finite, does nothing. What panics is
//!   misuse, as each function's `# Panics` says: an index that is not a
//!   collider's, a cell outside the grid, a cell size not above 0, a layer
//!   past 31.
//! - **Threads:** [`CollisionWorld`] is `Send` and `Sync`, and queries,
//!   casts and [`move_and_slide`] take it by shared reference, so many
//!   threads may ask it at once. This crate starts none:
//!   [`Triggers::update_with`] uses the workers of a pool you give it.
//! - **Paths and size:** A* walks cells, so an agent wider than a cell does
//!   not fit every path it finds; smoothing keeps its box clear of the
//!   tiles. Paths and flow fields see a grid's tiles only, not colliders:
//!   an agent walking one slides along a collider it meets at an angle,
//!   and stops at one it meets head-on, such as a tree's trunk across its
//!   path. Give them a grid with the cells of such props solid.
//! - **Polygons in moves:** a polygon stops what moves where its outline
//!   does, but moves stay axis by axis: a box or circle pushed straight
//!   into a slanted edge stops rather than sliding along it, and a
//!   diagonal push along one goes in steps of the move's substeps.
//! - **Not yet:** tiles other than full cells, such as half cells and
//!   diagonal walls (backlog).

// The README's examples are compiled as doc tests too.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

mod flow;
mod geometry;
mod grid;
mod hash;
mod path;
mod polygon;
mod shape;
mod slide;
mod steering;
mod sweep;
#[cfg(test)]
mod tests;
mod trigger;
mod world;

pub use flow::FlowField;
pub use grid::TileGrid;
pub use path::{
    DIAGONAL_COST, PathQueue, PathRequest, PathResult, Pathfinder, STRAIGHT_COST, line_of_sight,
};
pub use polygon::{ConvexPolygon, ShapeError};
pub use shape::{Collider, ColliderKind, LayerMask, Shape};
pub use slide::{Contact, move_and_slide};
pub use steering::{
    Agent, Arrival, DEFAULT_HORIZON, DIRECTIONS, Danger, MAX_NEIGHBORS, Neighbor, Turn, arrive,
    avoid, flee, follow_path, intercept_point, neighbors, orbit, pursue, seek,
};
pub use sweep::{Obstacle, SweepHit};
pub use trigger::{TriggerPair, Triggers};
pub use world::CollisionWorld;

/// How far, in pixels, a collider may overlap a solid after
/// [`move_and_slide`]: rounding leaves less, and a mover overlapping a
/// solid across its motion by no more than this slides along it.
pub const EPSILON: f32 = 0.01;
