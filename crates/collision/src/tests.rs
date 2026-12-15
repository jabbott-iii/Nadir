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

//! Tests across the crate's parts: a steady tick keeps its buffers, and
//! `move_and_slide`'s shortcuts change no move.

use nadir_core::{IVec2, Pcg32, Rect, Vec2};

use crate::slide::{FALLBACKS, Shortcuts, move_with};
use crate::{
    Collider, ColliderKind, CollisionWorld, Contact, ConvexPolygon, LayerMask, Obstacle, Shape,
    TileGrid, Triggers, move_and_slide,
};

/// The capacity of every buffer a tick uses: the world's, the triggers',
/// and those of the caller's `others`.
fn capacities(world: &CollisionWorld, triggers: &Triggers, others: [usize; 3]) -> Vec<usize> {
    let mut capacities = world.capacities();
    capacities.extend(triggers.capacities());
    capacities.extend(others);
    capacities
}

#[test]
fn a_steady_tick_keeps_every_buffer() {
    let mut rng = Pcg32::new(0x636f_6c6c, 0);
    let mut grid = TileGrid::new(64, 64, 16.0, Vec2::ZERO);
    for _ in 0..600 {
        grid.set_solid(IVec2::new(rng.range(0..64), rng.range(0..64)), true);
    }
    let mut world = CollisionWorld::new();
    world.set_grid(grid);
    let mut colliders: Vec<(u64, Vec2, Collider)> = (0..2_000u64)
        .map(|id| {
            let shape = if id % 2 == 0 {
                Shape::Circle { radius: 4.0 }
            } else {
                Shape::Aabb {
                    half: Vec2::new(3.0, 5.0),
                }
            };
            let collider = if id % 10 == 0 {
                Collider::trigger(Shape::Circle { radius: 12.0 })
            } else {
                Collider::solid(shape)
            };
            let position = Vec2::new(rng.range(0.0..1024.0), rng.range(0.0..1024.0));
            (id, position, collider)
        })
        .collect();
    // A huge collider, always kept aside.
    colliders.push((
        9_999,
        Vec2::splat(512.0),
        Collider::trigger(Shape::Aabb {
            half: Vec2::splat(4000.0),
        }),
    ));
    let velocities: Vec<Vec2> = (0..colliders.len())
        .map(|_| Vec2::new(rng.range(-3.0..3.0), rng.range(-3.0..3.0)))
        .collect();

    let mut triggers = Triggers::new();
    let mut out = [Vec::new(), Vec::new()];
    let mut contacts = Vec::new();
    let mut warm = Vec::new();
    for tick in 0..60 {
        // The same work each tick, back and forth.
        let sign = if tick % 2 == 0 { 1.0 } else { -1.0 };
        world.rebuild(colliders.iter().copied());
        for (index, &velocity) in velocities.iter().enumerate() {
            let index = index as u32;
            let start = world.position(index);
            let end = move_and_slide(&world, index, start, velocity * sign, &mut contacts);
            world.set_position(index, end);
        }
        // A fast mover, moved far.
        world.set_position(3, world.position(3) + Vec2::new(300.0 * sign, 0.0));
        triggers.update(&world);
        for index in 0..100 {
            let at = world.position(index);
            world.aabb(
                Rect::from_center_size(at, Vec2::splat(40.0)),
                LayerMask::ALL,
                &mut out[0],
            );
            world.circle(at, 30.0, LayerMask::ALL, &mut out[1]);
            let _ = world.segment(at, at + Vec2::new(200.0, 50.0), LayerMask::ALL, Some(index));
        }
        if tick == 10 {
            warm = capacities(
                &world,
                &triggers,
                [out[0].capacity(), out[1].capacity(), contacts.capacity()],
            );
        }
    }
    assert!(!triggers.overlapping().is_empty());
    let others = [out[0].capacity(), out[1].capacity(), contacts.capacity()];
    assert_eq!(capacities(&world, &triggers, others), warm);
}

#[test]
fn a_lighter_tick_keeps_a_heavier_ticks_buffers() {
    let mut world = CollisionWorld::with_cell_size(16.0);
    let mut triggers = Triggers::new();
    let zone = Collider::trigger(Shape::Circle { radius: 10.0 });
    let body = Collider::solid(Shape::Aabb {
        half: Vec2::splat(3.0),
    });
    let crowd = |count: u32| {
        (0..count).map(move |i| {
            let at = Vec2::new((i % 40) as f32 * 8.0, (i / 40) as f32 * 8.0);
            (u64::from(i), at, if i % 4 == 0 { zone } else { body })
        })
    };
    // The caller's buffers, made big enough beforehand.
    let mut out = Vec::with_capacity(512);
    let mut contacts = Vec::with_capacity(64);

    world.rebuild(crowd(1600));
    for index in 0..40 {
        world.set_position(index, world.position(index) + Vec2::new(40.0, 0.0));
    }
    triggers.update(&world);
    let heavy = capacities(&world, &triggers, [0; 3]);

    world.rebuild(crowd(100));
    world.set_position(1, Vec2::new(500.0, 500.0));
    triggers.update(&world);
    triggers.update(&world);
    let light = capacities(&world, &triggers, [0; 3]);
    for (index, (light, heavy)) in light.iter().zip(&heavy).enumerate() {
        assert!(
            light >= heavy,
            "buffer {index} shrank from {heavy} to {light}"
        );
    }

    world.aabb(
        Rect::new(Vec2::ZERO, Vec2::splat(100.0)),
        LayerMask::ALL,
        &mut out,
    );
    world.circle(Vec2::splat(20.0), 30.0, LayerMask::ALL, &mut out);
    world.point(Vec2::splat(20.0), LayerMask::ALL, &mut out);
    let start = world.position(2);
    move_and_slide(&world, 2, start, Vec2::new(3.0, 0.0), &mut contacts);
    assert!(!contacts.is_empty());
    assert_eq!((out.capacity(), contacts.capacity()), (512, 64));
}

/// Both of `move_and_slide`'s shortcuts, as the game takes them.
const BOTH: Shortcuts = Shortcuts {
    gather: true,
    first_pass: true,
};

/// The gather, with each stopped sweep's contacts from a second pass.
const GATHER_ONLY: Shortcuts = Shortcuts {
    gather: true,
    first_pass: false,
};

/// Neither: each sweep asks the spatial hash, and finds its contacts in a
/// second pass, as `move_and_slide` did before ADR-0026.
const NEITHER: Shortcuts = Shortcuts {
    gather: false,
    first_pass: false,
};

/// Whether two coordinates are the same bits, a zero of either sign being
/// one zero, as the world hash has it (ADR-0025): the order the solids
/// come in can choose the sign of a zero stop.
fn same(a: f32, b: f32) -> bool {
    a.to_bits() == b.to_bits() || (a == 0.0 && b == 0.0)
}

/// A size for the shortcut test: often ordinary, sometimes 0 of either
/// sign, a hair, or negative, which is meaningless but must not change.
fn size(rng: &mut Pcg32, most: f32) -> f32 {
    match rng.range(0..12u32) {
        0 => 0.0,
        1 => -0.0,
        2 => rng.range(0.0..0.02),
        3 => -rng.range(0.0..3.0),
        _ => rng.range(0.5..most),
    }
}

/// A box, a circle or a polygon of [`size`]s: a polygon of 3 to 8 points
/// round an ellipse, whose radii are at least 0.05 px, as it must have an
/// area.
fn shape(rng: &mut Pcg32, most: f32) -> Shape {
    match rng.range(0..3u32) {
        0 => Shape::Circle {
            radius: size(rng, most),
        },
        1 => Shape::Aabb {
            half: Vec2::new(size(rng, most), size(rng, most)),
        },
        _ => {
            let count = rng.range(3..9u32);
            let radii = Vec2::new(size(rng, most), size(rng, most))
                .abs()
                .max(Vec2::splat(0.05));
            let points: Vec<Vec2> = (0..count)
                .map(|index| {
                    let angle = index as f32 / count as f32 * std::f32::consts::TAU;
                    Vec2::new(radii.x * angle.cos(), radii.y * angle.sin())
                })
                .collect();
            Shape::Polygon(ConvexPolygon::new(&points).expect("points round an ellipse are convex"))
        }
    }
}

/// One world of the shortcut test: tiles, colliders of every kind, turned
/// polygons among them, some of them moved since the rebuild, and
/// colliders too big for the hash.
/// Colliders in the hash, and movers other than the giants kept aside, stay
/// within ±131,072 px, where an f32 step is under `EPSILON`, and are at
/// most 15,000 px wide. Past that, a sweep's own query can miss
/// a solid by a step, which the gather finds (ADR-0026, and the backlog).
fn shortcut_world(rng: &mut Pcg32) -> (CollisionWorld, Vec<u32>) {
    let origin = Vec2::new(rng.range(-1.0..1.0), rng.range(-1.0..1.0))
        * [0.0, 100.0, 30_000.0, 100_000.0][rng.range(0..4u32) as usize];
    let tile = [1.0, 8.0, 13.7, 16.0, 32.0][rng.range(0..5u32) as usize];
    let (width, height) = (rng.range(4..30u32), rng.range(4..30u32));
    let mut grid = TileGrid::new(width, height, tile, origin);
    let solid = rng.range(0.0..0.4);
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            if rng.next_f32() < solid {
                grid.set_solid(IVec2::new(x, y), true);
            }
        }
    }
    if rng.range(0..4u32) == 0 {
        grid.layer = LayerMask::bit(rng.range(0..3u32));
    }
    let span = Vec2::new(width as f32, height as f32) * tile;
    let cell = [64.0, 16.0, 8.0, 200.0][rng.range(0..4u32) as usize];
    let mut world = CollisionWorld::with_cell_size(cell);
    world.set_grid(grid);

    // A crowd, sometimes packed into a few pixels, so that some moves have
    // more than 32 solids near and some sweeps more than 16 stopping them.
    let packed = rng.range(0..3u32) == 0;
    let most = [2.0, 8.0, 30.0][rng.range(0..3u32) as usize];
    let count = [1, 5, 40, 150][rng.range(0..4u32) as usize];
    let mut colliders: Vec<(u64, Vec2, Collider)> = (0..count)
        .map(|id| {
            let at = if packed {
                origin + span * 0.5 + Vec2::new(rng.range(-12.0..12.0), rng.range(-12.0..12.0))
            } else {
                origin + Vec2::new(rng.range(-0.1..1.1), rng.range(-0.1..1.1)) * span
            };
            let mut collider = Collider::solid(shape(rng, most));
            if rng.range(0..3u32) == 0 {
                collider.offset = Vec2::new(rng.range(-6.0..6.0), rng.range(-6.0..6.0));
            }
            if rng.range(0..5u32) == 0 {
                collider.kind = ColliderKind::Trigger;
            }
            if rng.range(0..4u32) == 0 {
                collider.layer = LayerMask::bit(rng.range(0..3u32));
            }
            if rng.range(0..4u32) == 0 {
                collider.mask =
                    LayerMask::bit(rng.range(0..3u32)) | LayerMask::bit(rng.range(0..3u32));
            }
            (id, at, collider)
        })
        .collect();
    // Zero-width walls on -0.0, where the order of the solids can choose
    // the sign of a zero stop.
    if rng.range(0..6u32) == 0 {
        for (id, y) in (1_000..).zip([-6.0, 0.0, 7.0]) {
            let wall = Collider {
                offset: Vec2::new(-0.0, 0.0),
                ..Collider::solid(Shape::Aabb {
                    half: Vec2::new(0.0, rng.range(1.0..8.0)),
                })
            };
            colliders.push((id, Vec2::new(-0.0, y), wall));
        }
        let wall = Collider::solid(Shape::Aabb {
            half: Vec2::new(0.0, rng.range(1.0..8.0)),
        });
        colliders.push((1_003, Vec2::new(0.0, -14.0), wall));
    }
    // Solids kept aside: over 1,024 cells, or giants whose edges round by
    // pixels, which the gather must keep whatever its region.
    let mut big = Vec::new();
    for id in 2_000..2_000 + rng.range(0..3u32) {
        let near = origin + span * rng.range(0.0..1.0);
        let (at, shape) = match rng.range(0..3u32) {
            0 => (
                near,
                Shape::Aabb {
                    half: Vec2::splat(rng.range(150.0..300.0)) * cell / 8.0,
                },
            ),
            1 => (
                Vec2::new(near.x, near.y + 1.0e9 + rng.range(0.0..64.0)),
                Shape::Aabb {
                    half: Vec2::splat(1.0e9),
                },
            ),
            _ => (
                Vec2::new(near.x + 2.0e20, near.y),
                Shape::Circle { radius: 2.0e20 },
            ),
        };
        big.push(colliders.len() as u32);
        colliders.push((u64::from(id), at, Collider::solid(shape)));
    }
    // Polygons turned anywhere in two turns either way.
    let turned: Vec<(u64, Vec2, f32, Collider)> = colliders
        .into_iter()
        .map(|(id, at, collider)| (id, at, rng.range(-12.6..12.6), collider))
        .collect();
    world.rebuild_turned(turned);

    // Moved since the rebuild: a few pixels, far, or to no number at all.
    let len = world.len() as u32;
    for _ in 0..rng.range(0..len / 2 + 1) {
        let index = rng.range(0..len);
        let at = world.position(index);
        let to = match rng.range(0..40u32) {
            0 => Vec2::new(f32::NAN, at.y),
            1 => Vec2::new(f32::INFINITY, at.y),
            2..=6 => at + Vec2::new(rng.range(-80.0..80.0), rng.range(-80.0..80.0)),
            _ => at + Vec2::new(rng.range(-15.0..15.0), rng.range(-15.0..15.0)) * rng.next_f32(),
        };
        world.set_position(index, to);
    }
    (world, big)
}

#[test]
fn the_shortcuts_change_no_move() {
    let mut rng = Pcg32::new(0x5eed, 48);
    let (mut a, mut b, mut c) = (Vec::new(), Vec::new(), Vec::new());
    let (mut met_big, mut stopped) = (0, 0);
    FALLBACKS.with(|taken| taken.set((0, 0)));
    for round in 0..600 {
        let (world, big) = shortcut_world(&mut rng);
        let len = world.len() as u32;
        for _ in 0..25 {
            let index = rng.range(0..len);
            let mut start = world.position(index);
            if rng.range(0..4u32) == 0 {
                start += Vec2::new(rng.range(-3.0..3.0), rng.range(-3.0..3.0));
            }
            let length = [0.0, 0.005, 0.5, 3.0, 20.0, 300.0][rng.range(0..6u32) as usize];
            let mut delta = Vec2::new(rng.range(-1.0..1.0), rng.range(-1.0..1.0)) * length;
            match rng.range(0..4u32) {
                0 => delta.x = 0.0,
                1 => delta.y = 0.0,
                _ => {}
            }
            let end = move_with(&world, index, start, delta, &mut a, BOTH);
            let second = move_with(&world, index, start, delta, &mut b, GATHER_ONLY);
            let swept = move_with(&world, index, start, delta, &mut c, NEITHER);
            let case = format!("round {round}: {index} from {start:?} by {delta:?}");
            // The first pass finds the contacts the second would, in order.
            assert!(
                end.x.to_bits() == second.x.to_bits() && end.y.to_bits() == second.y.to_bits(),
                "{case}: {end:?}, {second:?}"
            );
            assert_eq!(a, b, "{case}");
            // The gather meets what the sweeps' own queries would.
            assert!(
                same(end.x, swept.x) && same(end.y, swept.y),
                "{case}: {end:?}, {swept:?}"
            );
            assert!(
                a.len() == c.len() && a.iter().all(|contact| c.contains(contact)),
                "{case}: {a:?}, {c:?}"
            );

            stopped += usize::from(!a.is_empty());
            met_big += usize::from(a.iter().any(|contact| {
                matches!(contact.obstacle, Obstacle::Collider(other) if big.contains(&other))
            }));
        }
    }
    // Each path was taken: moves with more solids near than they gather,
    // left to the sweeps; sweeps that more solids would stop than they
    // remember, which take a second pass; and solids kept aside that
    // stopped moves.
    let (crowded, second) = FALLBACKS.with(|taken| taken.get());
    assert!(
        crowded > 0 && second > 0 && met_big > 0 && stopped > 1_000,
        "{crowded}, {second}, {met_big}, {stopped}"
    );
}

#[test]
fn giants_stop_moves_as_the_sweeps_have_them() {
    // Rounding at a giant's size, not the mover's, decides where these
    // moves stop:
    // - a floor 2e9 px across, whose top edge rounds to 512, and a mover
    //   falling onto it: kept aside in cells of 64 px, hashed in 441 cells
    //   of 1e8 px;
    // - a circle of radius 1e20, whose reach overflows, beside a mover going
    //   toward it, kept aside;
    // - in cells of 1e-6 px, a box 8e8 px across whose corners both saturate
    //   to the last cell there is, so that it is hashed in one cell.
    let mover = Collider::solid(Shape::Aabb {
        half: Vec2::splat(40.0),
    });
    let floor = Collider::solid(Shape::Aabb {
        half: Vec2::splat(1.0e9),
    });
    let small = Collider::solid(Shape::Aabb {
        half: Vec2::splat(5.0),
    });
    let moon = Collider::solid(Shape::Circle { radius: 1.0e20 });
    let block = Collider::solid(Shape::Aabb {
        half: Vec2::splat(20.0),
    });
    let wall = Collider::solid(Shape::Aabb {
        half: Vec2::splat(402_653_184.0),
    });
    let cases = [
        (
            CollisionWorld::DEFAULT_CELL_SIZE,
            mover,
            Vec2::new(0.0, 400.0),
            floor,
            Vec2::new(0.0, 1.0e9 + 500.0),
            Vec2::new(0.0, 60.0),
        ),
        (
            1.0e8,
            mover,
            Vec2::new(0.0, 400.0),
            floor,
            Vec2::new(0.0, 1.0e9 + 500.0),
            Vec2::new(0.0, 60.0),
        ),
        (
            CollisionWorld::DEFAULT_CELL_SIZE,
            small,
            Vec2::ZERO,
            moon,
            Vec2::new(2.0e20, 0.0),
            Vec2::new(10.0, 0.0),
        ),
        (
            1.0e-6,
            block,
            Vec2::new(2_900.0, 5_000.0),
            wall,
            Vec2::splat(402_656_224.0),
            Vec2::new(115.0, 0.0),
        ),
    ];
    for (cell, mover, start, giant, at, delta) in cases {
        let mut world = CollisionWorld::with_cell_size(cell);
        world.rebuild([(0, start, mover), (1, at, giant)]);
        let (mut gathered, mut swept) = (Vec::new(), Vec::new());
        let end = move_and_slide(&world, 0, start, delta, &mut gathered);
        assert_eq!(end, move_with(&world, 0, start, delta, &mut swept, NEITHER));
        assert_eq!(gathered, swept);
        assert!(
            end != start + delta && gathered.len() == 1,
            "{end:?}, {gathered:?}"
        );
    }
}

#[test]
fn a_solid_whose_edge_rounds_onto_the_gathers_still_stops_a_move() {
    // At 100,000 px an f32 step is 2^-7. The mover's box ends, rounded to
    // even, exactly where the solid's begins, but the sweep's own arithmetic
    // stops it at 100,000: the gather's margin keeps the solid.
    let mover = Collider::solid(Shape::Aabb {
        half: Vec2::new(0.511_718_75, 4.0),
    });
    let solid = Collider::solid(Shape::Aabb {
        half: Vec2::new(0.5, 4.0),
    });
    // 99,999.757 812 5 and 100,001.015 625: exact in f32, as sums of exact
    // parts.
    let start = Vec2::new(100_000.0 - 0.242_187_5, 0.0);
    let mut world = CollisionWorld::new();
    world.rebuild([
        (0, start, mover),
        (1, Vec2::new(100_001.0 + 0.015_625, 0.0), solid),
    ]);
    for shortcuts in [BOTH, NEITHER] {
        let mut contacts = Vec::new();
        let end = move_with(
            &world,
            0,
            start,
            Vec2::new(0.25, 0.0),
            &mut contacts,
            shortcuts,
        );
        assert_eq!(end, Vec2::new(100_000.0, 0.0));
        let normal = Vec2::new(-1.0, 0.0);
        assert_eq!(
            contacts,
            [Contact {
                obstacle: Obstacle::Collider(1),
                normal
            }]
        );
    }
}

/// A triangle pointing up, 8 px wide and tall, round its center: its box
/// runs from -4 to 4 each way, but its left side crosses y = 0 at x = -2.
/// Its edges, from the point each starts at: 0 the right side, 1 the
/// bottom, 2 the left side.
fn triangle() -> Shape {
    let points = [
        Vec2::new(0.0, -4.0),
        Vec2::new(4.0, 4.0),
        Vec2::new(-4.0, 4.0),
    ];
    Shape::Polygon(ConvexPolygon::new(&points).expect("a triangle"))
}

#[test]
fn casts_meet_a_polygon_by_its_outline() {
    let mut world = CollisionWorld::new();
    world.rebuild([(1, Vec2::new(20.0, 0.0), Collider::solid(triangle()))]);
    let (left, right) = (
        Vec2::new(-2.0, -1.0) / 5f32.sqrt(),
        Vec2::new(2.0, -1.0) / 5f32.sqrt(),
    );
    // At its own left side, x = 18, not its box's at x = 16.
    let hit = world
        .segment(Vec2::ZERO, Vec2::new(40.0, 0.0), LayerMask::ALL, None)
        .expect("the triangle is in the way");
    assert_eq!(hit.obstacle, Obstacle::Collider(0));
    assert_eq!(hit.t, 18.0 / 40.0);
    assert_eq!(hit.position, Vec2::new(18.0, 0.0));
    assert!(hit.normal.approx_eq(left, 1e-6), "{hit:?}");
    assert_eq!(hit.point, Vec2::new(18.0, 0.0));
    assert_eq!(hit.edge, Some(2));
    // A box meets the left side with its bottom-right corner, which
    // reaches the side, at y = 1, at x = 17.5.
    let hit = world
        .sweep_aabb(
            Vec2::ZERO,
            Vec2::ONE,
            Vec2::new(40.0, 0.0),
            LayerMask::ALL,
            None,
        )
        .expect("a box");
    assert_eq!(hit.t, 16.5 / 40.0);
    assert_eq!(hit.position, Vec2::new(16.5, 0.0));
    assert!(hit.normal.approx_eq(left, 1e-6), "{hit:?}");
    assert_eq!(hit.point, Vec2::new(17.5, 1.0));
    assert_eq!(hit.edge, Some(2));
    // Falling onto the apex, a box's bottom side meets the point there:
    // the normal is the side's. Of the two edges at the apex, as near
    // that normal, the one that starts there.
    let hit = world
        .sweep_aabb(
            Vec2::new(20.0, -20.0),
            Vec2::ONE,
            Vec2::new(0.0, 40.0),
            LayerMask::ALL,
            None,
        )
        .expect("a box from above");
    assert_eq!(hit.t, 15.0 / 40.0);
    assert_eq!(hit.position, Vec2::new(20.0, -5.0));
    assert_eq!(hit.normal, Vec2::new(0.0, -1.0));
    assert_eq!(hit.point, Vec2::new(20.0, -4.0));
    assert_eq!(hit.edge, Some(0));
    // A circle falling onto the apex meets its round corner there.
    let hit = world
        .sweep_circle(
            Vec2::new(20.0, -20.0),
            1.0,
            Vec2::new(0.0, 40.0),
            LayerMask::ALL,
            None,
        )
        .expect("a circle from above");
    assert_eq!(hit.t, 15.0 / 40.0);
    assert_eq!(hit.position, Vec2::new(20.0, -5.0));
    assert_eq!(hit.normal, Vec2::new(0.0, -1.0));
    assert_eq!(hit.point, Vec2::new(20.0, -4.0));
    assert_eq!(hit.edge, Some(0));
    // A pixel to the right, it meets the right side beside the apex, its
    // center 1 px from the side: 18 - sqrt(5) px down.
    let hit = world
        .sweep_circle(
            Vec2::new(21.0, -20.0),
            1.0,
            Vec2::new(0.0, 40.0),
            LayerMask::ALL,
            None,
        )
        .expect("a circle beside the apex");
    let fall = 18.0 - 5f32.sqrt();
    assert!((hit.t - fall / 40.0).abs() < 1e-6, "{hit:?}");
    assert!(hit.normal.approx_eq(right, 1e-6), "{hit:?}");
    let center = Vec2::new(21.0, -20.0 + fall);
    assert!(hit.point.approx_eq(center - right, 1e-5), "{hit:?}");
    assert_eq!(hit.edge, Some(0));

    // Turned half a turn, its left side is edge 0, from the point at the
    // bottom to the one at the top left; the cast meets it where it did.
    world.rebuild_turned([(
        1,
        Vec2::new(20.0, 0.0),
        std::f32::consts::PI,
        Collider::solid(triangle()),
    )]);
    let hit = world
        .segment(Vec2::ZERO, Vec2::new(40.0, 0.0), LayerMask::ALL, None)
        .expect("turned");
    assert!((hit.t - 0.45).abs() < 1e-6, "{hit:?}");
    let down_left = Vec2::new(-2.0, 1.0) / 5f32.sqrt();
    assert!(hit.normal.approx_eq(down_left, 1e-6), "{hit:?}");
    assert_eq!(hit.edge, Some(0));

    // A wedge to one side of its center, its left side upright from x = 2
    // to x = 2 of it: a box's side meets that side along the stretch both
    // span, and the point is its middle.
    let points = [
        Vec2::new(2.0, -4.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(2.0, 4.0),
    ];
    let wedge = Collider::solid(Shape::Polygon(
        ConvexPolygon::new(&points).expect("a triangle"),
    ));
    world.rebuild([(1, Vec2::new(20.0, 0.0), wedge)]);
    let hit = world
        .segment(Vec2::ZERO, Vec2::new(40.0, 0.0), LayerMask::ALL, None)
        .expect("the wedge");
    assert_eq!(hit.t, 22.0 / 40.0);
    assert_eq!(hit.normal, Vec2::new(-1.0, 0.0));
    assert_eq!(hit.point, Vec2::new(22.0, 0.0));
    assert_eq!(hit.edge, Some(2));
    let hit = world
        .sweep_aabb(
            Vec2::new(0.0, 3.5),
            Vec2::ONE,
            Vec2::new(40.0, 0.0),
            LayerMask::ALL,
            None,
        )
        .expect("a box beside the wedge's bottom");
    assert_eq!(hit.t, 21.0 / 40.0);
    assert_eq!(hit.normal, Vec2::new(-1.0, 0.0));
    assert_eq!(hit.point, Vec2::new(22.0, 3.25));
    assert_eq!(hit.edge, Some(2));
    // Turned half a turn, it runs from x = -10 to -2 of it, its point to
    // the left; 1 px below its middle, a cast meets its lower-left side,
    // edge 0, at x = -8 of it.
    world.rebuild_turned([(1, Vec2::new(20.0, 0.0), std::f32::consts::PI, wedge)]);
    let hit = world
        .segment(
            Vec2::new(0.0, 1.0),
            Vec2::new(40.0, 1.0),
            LayerMask::ALL,
            None,
        )
        .expect("the turned wedge");
    assert!((hit.t - 0.3).abs() < 1e-6, "{hit:?}");
    let down_left = Vec2::new(-1.0, 2.0) / 5f32.sqrt();
    assert!(hit.normal.approx_eq(down_left, 1e-6), "{hit:?}");
    assert!(hit.point.approx_eq(Vec2::new(12.0, 1.0), 1e-4), "{hit:?}");
    assert_eq!(hit.edge, Some(0));
}

#[test]
fn moves_stop_at_a_polygon_s_outline_and_move_one_as_its_square() {
    let mut world = CollisionWorld::new();
    let mover = Collider::solid(Shape::Aabb { half: Vec2::ONE });
    world.rebuild([
        (1, Vec2::ZERO, mover),
        (2, Vec2::new(20.0, 0.0), Collider::solid(triangle())),
    ]);
    let left = Contact {
        obstacle: Obstacle::Collider(1),
        normal: Vec2::new(-1.0, 0.0),
    };
    for shortcuts in [BOTH, NEITHER] {
        let mut contacts = Vec::new();
        let end = move_with(
            &world,
            0,
            Vec2::ZERO,
            Vec2::new(30.0, 0.0),
            &mut contacts,
            shortcuts,
        );
        // Its bottom-right corner against the triangle's left side, which
        // crosses y = 1 at x = 17.5: a push straight into a slanted side
        // stops.
        assert_eq!(end, Vec2::new(16.5, 0.0));
        assert_eq!(contacts, [left]);
    }

    // A smaller box higher up, its bottom-right corner at y = -2.5, where
    // the side is at x = 19.25.
    let small = Collider::solid(Shape::Aabb {
        half: Vec2::splat(0.5),
    });
    world.rebuild([
        (1, Vec2::new(0.0, -3.0), small),
        (2, Vec2::new(20.0, 0.0), Collider::solid(triangle())),
    ]);
    for shortcuts in [BOTH, NEITHER] {
        let mut contacts = Vec::new();
        let end = move_with(
            &world,
            0,
            Vec2::new(0.0, -3.0),
            Vec2::new(30.0, 0.0),
            &mut contacts,
            shortcuts,
        );
        assert_eq!(end, Vec2::new(18.75, -3.0));
        assert_eq!(contacts, [left]);
        // Pushed on up and to the right, along the side, in moves of two
        // substeps each: the first substep's push along X stops, and then,
        // as each push up moves it clear of the side, the next along X goes
        // as far as the side has moved, up and over the apex, never sinking
        // in.
        let mut at = end;
        let mut met = Vec::new();
        for _ in 0..8 {
            contacts.clear();
            let next = move_with(
                &world,
                0,
                at,
                Vec2::new(0.25, -0.5),
                &mut contacts,
                shortcuts,
            );
            assert!(next.x >= at.x && next.y == at.y - 0.5, "{at:?} to {next:?}");
            let mut overlapping = vec![99];
            world.aabb(
                Rect::from_center_size(next, Vec2::splat(1.0 - 2.0 * crate::EPSILON)),
                LayerMask::ALL,
                &mut overlapping,
            );
            assert_eq!(overlapping, [], "{next:?}");
            met.extend_from_slice(&contacts);
            at = next;
        }
        assert!(at.approx_eq(Vec2::new(20.625, -7.0), 1e-4), "{at:?}");
        assert!(!met.is_empty() && met.iter().all(|contact| *contact == left));
    }

    // A circle falling onto the apex stops on its round corner.
    let ball = Collider::solid(Shape::Circle { radius: 1.0 });
    world.rebuild([
        (1, Vec2::new(20.0, -20.0), ball),
        (2, Vec2::new(20.0, 0.0), Collider::solid(triangle())),
    ]);
    for shortcuts in [BOTH, NEITHER] {
        let mut contacts = Vec::new();
        let end = move_with(
            &world,
            0,
            Vec2::new(20.0, -20.0),
            Vec2::new(0.0, 40.0),
            &mut contacts,
            shortcuts,
        );
        assert_eq!(end, Vec2::new(20.0, -5.0));
        assert_eq!(
            contacts,
            [Contact {
                obstacle: Obstacle::Collider(1),
                normal: Vec2::new(0.0, -1.0)
            }]
        );
    }

    // The triangle moving: the square that holds it however it turns,
    // about 5.66 px from its center to each side, meets a post.
    let post = Collider::solid(Shape::Aabb {
        half: Vec2::splat(2.0),
    });
    world.rebuild([
        (1, Vec2::ZERO, Collider::solid(triangle())),
        (2, Vec2::new(30.0, 0.0), post),
    ]);
    let half = triangle().half_extents();
    assert_eq!(half, Vec2::splat(32f32.sqrt() + 32f32.sqrt() / 1_048_576.0));
    for shortcuts in [BOTH, NEITHER] {
        let mut contacts = Vec::new();
        let end = move_with(
            &world,
            0,
            Vec2::ZERO,
            Vec2::new(40.0, 0.0),
            &mut contacts,
            shortcuts,
        );
        assert_eq!(end, Vec2::new(30.0 - (half.x + 2.0), 0.0));
        assert_eq!(contacts.len(), 1);
    }
}

#[test]
fn a_steady_tick_of_turning_polygons_keeps_every_buffer() {
    let mut rng = Pcg32::new(0x706f_6c79, 0);
    let mut world = CollisionWorld::new();
    // Polygons of 3 to 16 points round circles of 4 to 10 px, half of them
    // triggers, among boxes.
    let colliders: Vec<(u64, Vec2, Collider)> = (0..1_000u64)
        .map(|id| {
            let position = Vec2::new(rng.range(0.0..1024.0), rng.range(0.0..1024.0));
            let collider = if id % 4 == 3 {
                Collider::solid(Shape::Aabb {
                    half: Vec2::splat(3.0),
                })
            } else {
                let count = 3 + (id % 14) as usize;
                let radius = rng.range(4.0..10.0);
                let points: Vec<Vec2> = (0..count)
                    .map(|index| {
                        let angle = index as f32 / count as f32 * std::f32::consts::TAU;
                        Vec2::new(radius, 0.0).rotate(angle)
                    })
                    .collect();
                let shape = Shape::Polygon(ConvexPolygon::new(&points).expect("convex"));
                if id % 2 == 0 {
                    Collider::trigger(shape)
                } else {
                    Collider::solid(shape)
                }
            };
            (id, position, collider)
        })
        .collect();
    let mut triggers = Triggers::new();
    let mut out = [Vec::new(), Vec::new(), Vec::new()];
    let mut contacts = Vec::new();
    let mut warm = Vec::new();
    for tick in 0..60 {
        // The same work each tick, turned back and forth.
        let angle = if tick % 2 == 0 { 0.3 } else { 1.2 };
        world.rebuild_turned(
            colliders
                .iter()
                .map(|&(id, at, collider)| (id, at, angle + id as f32, collider)),
        );
        for index in 0..100 {
            let at = world.position(index);
            let end = move_and_slide(&world, index, at, Vec2::new(2.0, -1.0), &mut contacts);
            world.set_position(index, end);
            world.aabb(
                Rect::from_center_size(at, Vec2::splat(40.0)),
                LayerMask::ALL,
                &mut out[0],
            );
            world.circle(at, 30.0, LayerMask::ALL, &mut out[1]);
            world.point(at, LayerMask::ALL, &mut out[2]);
            let _ = world.nearest(at, 50.0, LayerMask::ALL, Some(index));
        }
        triggers.update(&world);
        if tick == 10 {
            warm = capacities(
                &world,
                &triggers,
                [out[0].capacity(), out[1].capacity(), contacts.capacity()],
            );
        }
    }
    assert!(!triggers.overlapping().is_empty());
    let others = [out[0].capacity(), out[1].capacity(), contacts.capacity()];
    assert_eq!(capacities(&world, &triggers, others), warm);
}

/// A hull of two triangles with id 5, which a box with id 5 moves through
/// and past, and a wall with id 6 beyond them: colliders with one id are
/// one body (ADR-0117).
fn hull_and_wall() -> CollisionWorld {
    let mut world = CollisionWorld::new();
    let mover = Collider::solid(Shape::Aabb { half: Vec2::ONE });
    world.rebuild([
        (5, Vec2::ZERO, mover),
        (5, Vec2::new(10.0, 0.0), Collider::solid(triangle())),
        (5, Vec2::new(20.0, 0.0), Collider::solid(triangle())),
        (
            6,
            Vec2::new(40.0, 0.0),
            Collider::solid(Shape::Aabb { half: Vec2::ONE }),
        ),
    ]);
    world
}

#[test]
fn a_move_passes_through_colliders_with_its_own_id_and_stops_at_others() {
    let world = hull_and_wall();
    let wall = Contact {
        obstacle: Obstacle::Collider(3),
        normal: Vec2::new(-1.0, 0.0),
    };
    // The gather, and the query on each sweep that more than 32 solids
    // near a move fall back to.
    for shortcuts in [BOTH, NEITHER] {
        let mut contacts = Vec::new();
        let end = move_with(
            &world,
            0,
            Vec2::ZERO,
            Vec2::new(60.0, 0.0),
            &mut contacts,
            shortcuts,
        );
        assert_eq!(end, Vec2::new(38.0, 0.0), "{shortcuts:?}");
        assert_eq!(contacts, [wall], "{shortcuts:?}");
    }
    // The same parts with another id stop it at the first triangle's left
    // side, which crosses y = 1 at x = 7.5.
    let mut world = CollisionWorld::new();
    let mover = Collider::solid(Shape::Aabb { half: Vec2::ONE });
    world.rebuild([
        (5, Vec2::ZERO, mover),
        (7, Vec2::new(10.0, 0.0), Collider::solid(triangle())),
    ]);
    let mut contacts = Vec::new();
    let end = move_and_slide(&world, 0, Vec2::ZERO, Vec2::new(60.0, 0.0), &mut contacts);
    assert_eq!(end, Vec2::new(6.5, 0.0));
}

#[test]
fn a_cast_that_ignores_a_collider_skips_every_collider_with_its_id() {
    let world = hull_and_wall();
    let first_hit = |ignore: Option<u32>| {
        let segment = world.segment(
            Vec2::new(-10.0, 0.0),
            Vec2::new(60.0, 0.0),
            LayerMask::ALL,
            ignore,
        );
        let circle = world.sweep_circle(
            Vec2::new(-10.0, 0.0),
            0.5,
            Vec2::new(70.0, 0.0),
            LayerMask::ALL,
            ignore,
        );
        let boxed = world.sweep_aabb(
            Vec2::new(-10.0, 0.0),
            Vec2::splat(0.5),
            Vec2::new(70.0, 0.0),
            LayerMask::ALL,
            ignore,
        );
        [segment, circle, boxed].map(|hit| hit.map(|hit| hit.obstacle))
    };
    // Any of the body's colliders, ignored, skips all three.
    for ignore in 0..3 {
        assert_eq!(first_hit(Some(ignore)), [Some(Obstacle::Collider(3)); 3]);
    }
    // The wall ignored, or none, or an index the world has not got: the
    // mover is first in the way.
    for ignore in [Some(3), None, Some(4), Some(u32::MAX)] {
        assert_eq!(
            first_hit(ignore),
            [Some(Obstacle::Collider(0)); 3],
            "{ignore:?}"
        );
    }
}

#[test]
fn nearest_skips_every_collider_with_the_ignored_one_s_id() {
    let world = hull_and_wall();
    let at = Vec2::new(-10.0, 0.0);
    for ignore in 0..3 {
        assert_eq!(
            world.nearest(at, 100.0, LayerMask::ALL, Some(ignore)),
            Some(3)
        );
    }
    for ignore in [Some(3), None, Some(4)] {
        assert_eq!(world.nearest(at, 100.0, LayerMask::ALL, ignore), Some(0));
    }
}

#[test]
fn overlap_queries_give_each_collider_of_a_body() {
    let world = hull_and_wall();
    let mut out = Vec::new();
    world.aabb(
        Rect::new(Vec2::new(-5.0, -5.0), Vec2::new(25.0, 5.0)),
        LayerMask::ALL,
        &mut out,
    );
    out.sort_unstable();
    assert_eq!(out, [0, 1, 2]);
    world.circle(Vec2::new(15.0, 0.0), 6.0, LayerMask::ALL, &mut out);
    out.sort_unstable();
    assert_eq!(out, [1, 2]);
    world.point(Vec2::new(20.0, 2.0), LayerMask::ALL, &mut out);
    assert_eq!(out, [2]);
}
