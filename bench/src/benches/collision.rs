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

//! Collision benchmarks: the spatial hash's rebuild and queries, for boxes
//! and circles and for turned polygons, a tick of movement for 5,000
//! entities, and A* across a large grid.

use std::hint::black_box;

use nadir_collision::{
    Collider, CollisionWorld, Contact, ConvexPolygon, LayerMask, PathRequest, Pathfinder, Shape,
    TileGrid, move_and_slide,
};
use nadir_core::{IVec2, Pcg32, Rect, Vec2};

use crate::harness::Bencher;

/// How many colliders each benchmark has.
pub(super) const COLLIDERS: usize = 5_000;

/// The side of the square they stand in, in pixels.
const MAP: f32 = 2_048.0;

/// The side of a tile: 128 × 128 of them.
const TILE: f32 = 16.0;

/// One collider of the benchmarks: its id, position, collider and
/// velocity.
pub(super) type Body = (u64, Vec2, Collider, Vec2);

/// A map of [`TILE`] px tiles, one in five solid, and [`COLLIDERS`] boxes
/// and circles from 10 to 14 px across, each near the middle of a tile
/// that is not, with a velocity of 2 to 4 px a tick: a crowd among walls,
/// where a move often meets a neighbor or a wall. The same every time.
pub(super) fn scene() -> (TileGrid, Vec<Body>) {
    let mut rng = Pcg32::new(0x636f_6c6c, 0);
    let tiles = (MAP / TILE) as i32;
    let mut grid = TileGrid::new(tiles as u32, tiles as u32, TILE, Vec2::ZERO);
    let mut open = Vec::new();
    for y in 0..tiles {
        for x in 0..tiles {
            if rng.range(0..5u32) == 0 {
                grid.set_solid(IVec2::new(x, y), true);
            } else {
                open.push(IVec2::new(x, y));
            }
        }
    }
    rng.shuffle(&mut open);
    let bodies = open[..COLLIDERS]
        .iter()
        .zip(0u64..)
        .map(|(&cell, id)| {
            let half = Vec2::new(rng.range(5.0..7.0), rng.range(5.0..7.0));
            let shape = if id % 2 == 0 {
                Shape::Circle { radius: half.x }
            } else {
                Shape::Aabb { half }
            };
            let middle = grid.cell_rect(cell).center();
            let position = middle + Vec2::new(rng.range(-1.0..1.0), rng.range(-1.0..1.0));
            let angle = rng.range(0.0..std::f32::consts::TAU);
            let velocity = Vec2::from_angle(angle) * rng.range(2.0..4.0);
            (id, position, Collider::solid(shape), velocity)
        })
        .collect();
    (grid, bodies)
}

/// `collision_hash_5k`: what the facade does with the spatial hash each
/// tick, and more: rebuild it from [`COLLIDERS`] colliders, then ask which
/// colliders overlap each one's bounds grown by 16 px.
pub(crate) fn hash(bencher: &mut Bencher) {
    let (_, bodies) = scene();
    let mut world = CollisionWorld::new();
    let mut found = Vec::new();
    bencher.iter(|| {
        world.rebuild(
            black_box(&bodies)
                .iter()
                .map(|&(id, at, collider, _)| (id, at, collider)),
        );
        let mut total = 0;
        for &(_, at, collider, _) in &bodies {
            let bounds = collider.bounds(at);
            let grown = Rect::new(
                bounds.min - Vec2::splat(16.0),
                bounds.max + Vec2::splat(16.0),
            );
            world.aabb(grown, LayerMask::ALL, &mut found);
            total += found.len();
        }
        total
    });
}

/// One polygon of the polygon benchmark: its id, position, rotation and
/// collider.
type Turning = (u64, Vec2, f32, Collider);

/// The [`scene`]'s [`COLLIDERS`] places, each holding a convex polygon of
/// 3 to 8 points on an ellipse 10 to 14 px across each way, turned by a
/// rotation anywhere in a full turn. The same every time.
fn polygons() -> Vec<Turning> {
    let (_, bodies) = scene();
    let mut rng = Pcg32::new(0x706f_6c79, 0);
    let mut points = [Vec2::ZERO; 8];
    bodies
        .iter()
        .map(|&(id, at, _, _)| {
            let count = 3 + (id % 6) as usize;
            let step = std::f32::consts::TAU / count as f32;
            let half = Vec2::new(rng.range(5.0..7.0), rng.range(5.0..7.0));
            for (index, point) in points[..count].iter_mut().enumerate() {
                let angle = step * (index as f32 + rng.range(-0.3..0.3));
                *point = Vec2::from_angle(angle) * half;
            }
            let polygon = ConvexPolygon::new(&points[..count])
                .expect("points on an ellipse, in order round it, are convex");
            let rotation = rng.range(0.0..std::f32::consts::TAU);
            (id, at, rotation, Collider::solid(Shape::Polygon(polygon)))
        })
        .collect()
}

/// `collision_polygons_5k`: [`hash`]'s work for polygons. Rebuild the
/// spatial hash from [`polygons`]' [`COLLIDERS`] turned polygons with
/// `rebuild_turned`, which turns each one, then ask which overlap each
/// one's bounds grown by 16 px: each candidate is checked against its
/// turned outline by the separating axis test.
pub(crate) fn polygon_hash(bencher: &mut Bencher) {
    let bodies = polygons();
    let mut world = CollisionWorld::new();
    let mut found = Vec::new();
    bencher.iter(|| {
        world.rebuild_turned(black_box(&bodies).iter().copied());
        let mut total = 0;
        for &(_, at, _, collider) in &bodies {
            let bounds = collider.bounds(at);
            let grown = Rect::new(
                bounds.min - Vec2::splat(16.0),
                bounds.max + Vec2::splat(16.0),
            );
            world.aabb(grown, LayerMask::ALL, &mut found);
            total += found.len();
        }
        total
    });
}

/// The world of the movement benchmarks: the [`scene`]'s crowd and walls.
pub(super) fn slide_world() -> (CollisionWorld, Vec<Body>) {
    let (grid, bodies) = scene();
    let mut world = CollisionWorld::new();
    world.set_grid(grid);
    world.rebuild(
        bodies
            .iter()
            .map(|&(id, at, collider, _)| (id, at, collider)),
    );
    (world, bodies)
}

/// Moves every body by its velocity, and returns how many were stopped.
fn slide_all(world: &CollisionWorld, bodies: &[Body], contacts: &mut Vec<Contact>) -> usize {
    let mut stopped = 0;
    for (index, &(_, at, _, velocity)) in bodies.iter().enumerate() {
        let end = move_and_slide(world, index as u32, at, black_box(velocity), contacts);
        stopped += usize::from(end != at + velocity);
    }
    stopped
}

/// `collision_slide_5k`: a tick of movement. Each of the [`scene`]'s
/// [`COLLIDERS`] colliders moves 2 to 4 px with `move_and_slide`, among
/// the others and the walls; about one move in four is stopped, mostly by
/// a wall, sometimes by a neighbor. Positions are not written
/// back, so every iteration does the same work. The M4 exit budget is
/// 4 ms a tick for 5,000 entities on the min-spec machine, everything
/// included.
pub(crate) fn slide(bencher: &mut Bencher) {
    let (world, bodies) = slide_world();
    let mut contacts = Vec::new();
    bencher.iter(|| slide_all(&world, &bodies, &mut contacts));
}

/// The side of the A* benchmark's grid, in cells.
const MAZE: i32 = 256;

/// The A* benchmark's grid: [`MAZE`] × [`MAZE`] cells of [`TILE`] px,
/// three in ten solid, but for the 5 × 5 cells round each end; and the
/// request, from near the top-left corner to near the bottom-right, for a
/// box of 10 × 6 px. The same every time.
pub(super) fn maze() -> (TileGrid, PathRequest) {
    let mut rng = Pcg32::new(0x6173_7461, 0);
    let mut grid = TileGrid::new(MAZE as u32, MAZE as u32, TILE, Vec2::ZERO);
    let (start, goal) = (IVec2::splat(4), IVec2::splat(MAZE - 5));
    for y in 0..MAZE {
        for x in 0..MAZE {
            let cell = IVec2::new(x, y);
            let near = |end: IVec2| (x - end.x).abs() <= 2 && (y - end.y).abs() <= 2;
            if !near(start) && !near(goal) && rng.range(0..10u32) < 3 {
                grid.set_solid(cell, true);
            }
        }
    }
    let center = |cell: IVec2| grid.cell_rect(cell).center();
    let request = PathRequest::new(center(start), center(goal)).with_clearance(Vec2::new(5.0, 3.0));
    (grid, request)
}

/// `astar_256`: A* across [`maze`]'s grid, 256 × 256 cells, three in ten
/// solid, from corner to corner, and the path smoothed for a box: a search
/// across the whole of a level that size (one for a goal it cannot reach
/// takes more). The pathfinder's memory is kept between iterations, as a
/// game keeps it.
pub(crate) fn astar(bencher: &mut Bencher) {
    let (grid, request) = maze();
    let mut finder = Pathfinder::new();
    let mut points = Vec::new();
    bencher.iter(|| finder.find(&grid, black_box(request), u32::MAX, &mut points));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::Config;

    #[test]
    fn the_a_star_benchmark_crosses_the_grid() {
        let (grid, request) = maze();
        let mut finder = Pathfinder::new();
        let mut points = Vec::new();
        let length = finder
            .find(&grid, request, u32::MAX, &mut points)
            .expect("a way across");
        // The ends are 247 cells apart each way: at least the diagonal's
        // 247 corners.
        assert!(length >= 247 * 1_414, "{length}");
        // A search of thousands of cells, smoothed to far fewer points:
        // 22,264 expansions and 156 points, of a path 432.368 cells long,
        // when it was written.
        let expansions = finder.expansions();
        assert!((2_000..60_000).contains(&expansions), "{expansions}");
        assert!(points.len() > 10 && points.len() < 400, "{}", points.len());
    }

    #[test]
    fn the_movement_benchmark_stops_a_share_of_its_moves() {
        let (world, bodies) = slide_world();
        let mut contacts = Vec::new();
        let stopped = slide_all(&world, &bodies, &mut contacts);
        // 1,186 when it was written.
        assert!(
            (900..=1_500).contains(&stopped),
            "{stopped} of {COLLIDERS} stopped"
        );
        // By walls, and by neighbors: 1,026 and 242 contacts.
        let (mut walls, mut neighbors) = (0, 0);
        for (index, &(_, at, _, velocity)) in bodies.iter().enumerate() {
            move_and_slide(&world, index as u32, at, velocity, &mut contacts);
            for contact in &contacts {
                match contact.obstacle {
                    nadir_collision::Obstacle::Tile(_) => walls += 1,
                    nadir_collision::Obstacle::Collider(_) => neighbors += 1,
                }
            }
        }
        assert!(
            walls > 600 && neighbors > 120,
            "{walls} wall and {neighbors} neighbor contacts"
        );
    }

    #[test]
    fn the_polygon_benchmark_turns_varied_polygons_that_its_queries_meet() {
        let bodies = polygons();
        assert_eq!(bodies.len(), COLLIDERS);
        let counts: Vec<usize> = (3..=8)
            .map(|count| {
                bodies
                    .iter()
                    .filter(|(_, _, _, collider)| match collider.shape {
                        Shape::Polygon(polygon) => polygon.points().len() == count,
                        _ => false,
                    })
                    .count()
            })
            .collect();
        assert_eq!(counts.iter().sum::<usize>(), COLLIDERS);
        assert!(counts.iter().all(|&count| count >= 800), "{counts:?}");
        let mut world = CollisionWorld::new();
        world.rebuild_turned(bodies.iter().copied());
        // Each grown box finds its own polygon, and many find neighbors.
        let mut found = Vec::new();
        let mut total = 0;
        for (index, &(_, at, _, collider)) in bodies.iter().enumerate() {
            let bounds = collider.bounds(at);
            let grown = Rect::new(
                bounds.min - Vec2::splat(16.0),
                bounds.max + Vec2::splat(16.0),
            );
            world.aabb(grown, LayerMask::ALL, &mut found);
            assert!(found.contains(&(index as u32)), "{index}");
            total += found.len();
        }
        assert!(total > 2 * COLLIDERS, "{total}");
    }

    #[test]
    fn the_benchmarks_time_their_work() {
        for run in [hash, polygon_hash, slide, astar] {
            let mut bencher = Bencher::new(Config::fast());
            run(&mut bencher);
            let measurement = bencher.finish().unwrap();
            assert!(measurement.median_ns() > 0.0);
        }
    }
}
