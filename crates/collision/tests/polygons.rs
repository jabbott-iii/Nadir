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

//! Polygons against brute force: the overlap queries and the triggers, with
//! polygons turned through a full turn and moved since the rebuild, checked
//! by sampling points.
//!
//! The oracle works in `f64`, apart from the crate: it turns polygons by
//! the standard library's sine and cosine, and measures signed distances.
//! Sampling cannot see an overlap thinner than its step, so each check goes
//! both ways with a margin: a point well inside both shapes means that they
//! must overlap, and an overlap means that some point sampled is within a
//! step of both. Shapes that only touch are tested exactly beside the code.
//!
//! Some cases stand tens of thousands of pixels from the origin. There, as
//! for boxes and circles, a query may be off by a rounding step of the
//! coordinates, so the margin grows by 2^-23 of them, one `f32` step.

mod common;

use std::f32::consts::{FRAC_PI_8, TAU};

use common::{coord, mask, motion, shape};
use nadir_collision::{
    Collider, ColliderKind, CollisionWorld, ConvexPolygon, LayerMask, Shape, TriggerPair, Triggers,
};
use nadir_core::testing::check_sized;
use nadir_core::{Pcg32, Rect, Vec2};

/// The side of the square the colliders start in, in pixels.
const ARENA: f32 = 128.0;

/// How far inside a shape a point must be, or outside, for the oracle to
/// be sure, in pixels, near the origin: far more than rounding there.
const SURE: f64 = 1e-3;

/// The margin for shapes whose coordinates reach `largest` px from the
/// origin: [`SURE`] and an `f32` step there.
fn slack(largest: f32) -> f64 {
    SURE + f64::from(f32::EPSILON) * f64::from(largest)
}

/// A point in `f64`.
type P = (f64, f64);

fn wide(v: Vec2) -> P {
    (f64::from(v.x), f64::from(v.y))
}

fn length((x, y): P) -> f64 {
    x.hypot(y)
}

/// A shape where it is, for the oracle.
#[derive(Clone, Debug)]
enum Exact {
    Box {
        min: P,
        max: P,
    },
    Circle {
        center: P,
        radius: f64,
    },
    /// Its points, clockwise on screen.
    Polygon(Vec<P>),
}

impl Exact {
    /// `collider`'s shape for its entity at `position`, turned by
    /// `rotation` if it is a polygon.
    fn of(collider: &Collider, position: Vec2, rotation: f32) -> Self {
        let (cx, cy) = wide(collider.center(position));
        match collider.shape {
            Shape::Aabb { half } => {
                let (hx, hy) = wide(half);
                Self::Box {
                    min: (cx - hx, cy - hy),
                    max: (cx + hx, cy + hy),
                }
            }
            Shape::Circle { radius } => Self::Circle {
                center: (cx, cy),
                radius: f64::from(radius),
            },
            Shape::Polygon(polygon) => {
                let (sin, cos) = f64::from(rotation).sin_cos();
                let points = polygon.points().iter().map(|&point| {
                    let (x, y) = wide(point);
                    (cx + x * cos - y * sin, cy + x * sin + y * cos)
                });
                Self::Polygon(points.collect())
            }
        }
    }

    fn rect(rect: Rect) -> Self {
        Self::Box {
            min: wide(rect.min),
            max: wide(rect.max),
        }
    }

    /// The distance from `p` to the shape's outline: negative inside.
    fn signed(&self, p: P) -> f64 {
        match self {
            Self::Box { min, max } => {
                let mid = ((min.0 + max.0) / 2.0, (min.1 + max.1) / 2.0);
                let half = ((max.0 - min.0) / 2.0, (max.1 - min.1) / 2.0);
                let q = ((p.0 - mid.0).abs() - half.0, (p.1 - mid.1).abs() - half.1);
                length((q.0.max(0.0), q.1.max(0.0))) + q.0.max(q.1).min(0.0)
            }
            Self::Circle { center, radius } => length((p.0 - center.0, p.1 - center.1)) - radius,
            Self::Polygon(points) => {
                let mut inside = true;
                let mut nearest = f64::INFINITY;
                for (index, &a) in points.iter().enumerate() {
                    let b = points[(index + 1) % points.len()];
                    let edge = (b.0 - a.0, b.1 - a.1);
                    let to = (p.0 - a.0, p.1 - a.1);
                    // Clockwise on screen, the outside of an edge is a
                    // quarter turn counterclockwise from it.
                    if edge.1 * to.0 - edge.0 * to.1 > 0.0 {
                        inside = false;
                    }
                    let squared = edge.0 * edge.0 + edge.1 * edge.1;
                    let t = ((to.0 * edge.0 + to.1 * edge.1) / squared).clamp(0.0, 1.0);
                    nearest = nearest.min(length((to.0 - edge.0 * t, to.1 - edge.1 * t)));
                }
                if inside { -nearest } else { nearest }
            }
        }
    }

    /// The box round the shape.
    fn bounds(&self) -> (P, P) {
        match self {
            Self::Box { min, max } => (*min, *max),
            Self::Circle { center, radius } => (
                (center.0 - radius, center.1 - radius),
                (center.0 + radius, center.1 + radius),
            ),
            Self::Polygon(points) => points.iter().fold(
                (
                    (f64::INFINITY, f64::INFINITY),
                    (f64::NEG_INFINITY, f64::NEG_INFINITY),
                ),
                |(min, max), &(x, y)| ((min.0.min(x), min.1.min(y)), (max.0.max(x), max.1.max(y))),
            ),
        }
    }
}

/// What sampling says of `a` and `b`: whether they surely overlap, some
/// point sampled being inside both by more than `slack`; and whether they
/// may, some point sampled being within a step and `slack` of both. A grid
/// of at most 41 × 41 points covers the box where their boxes overlap,
/// grown by 0.01 px, so any point of both shapes is within 0.71 steps of
/// one.
fn sampled(a: &Exact, b: &Exact, slack: f64) -> (bool, bool) {
    let ((a_min, a_max), (b_min, b_max)) = (a.bounds(), b.bounds());
    let grow = 0.01;
    let lo = (a_min.0.max(b_min.0) - grow, a_min.1.max(b_min.1) - grow);
    let hi = (a_max.0.min(b_max.0) + grow, a_max.1.min(b_max.1) + grow);
    if lo.0 > hi.0 || lo.1 > hi.1 {
        return (false, false);
    }
    let step = ((hi.0 - lo.0).max(hi.1 - lo.1) / 40.0).max(1e-4);
    let steps = |span: f64| (span / step).ceil() as u32;
    let (mut sure, mut maybe) = (false, false);
    for row in 0..=steps(hi.1 - lo.1) {
        for column in 0..=steps(hi.0 - lo.0) {
            let p = (
                (lo.0 + f64::from(column) * step).min(hi.0),
                (lo.1 + f64::from(row) * step).min(hi.1),
            );
            let (in_a, in_b) = (a.signed(p), b.signed(p));
            sure |= in_a < -slack && in_b < -slack;
            maybe |= in_a < step + slack && in_b < step + slack;
        }
    }
    (sure, maybe)
}

/// A convex polygon of 3 to 16 points round an ellipse up to `most` px
/// across, its middle up to 4 px from its collider's center, given either
/// way round.
fn polygon(rng: &mut Pcg32, most: f32) -> ConvexPolygon {
    let count = rng.range(3..17u32);
    let (rx, ry) = (coord(rng, 0.5, most / 2.0), coord(rng, 0.5, most / 2.0));
    let middle = Vec2::new(coord(rng, -4.0, 4.0), coord(rng, -4.0, 4.0));
    let start = rng.range(0.0..TAU);
    let mut points: Vec<Vec2> = (0..count)
        .map(|index| {
            let angle = start + (index as f32 + rng.range(-0.4..0.4)) * TAU / count as f32;
            middle + Vec2::new(rx * angle.cos(), ry * angle.sin())
        })
        .collect();
    if rng.range(0..2u32) == 0 {
        points.reverse();
    }
    ConvexPolygon::new(&points).expect("points round an ellipse, in order, are convex")
}

/// An angle: none, a whole number of sixteenths of a turn, anywhere in two
/// turns either way, or a large one.
fn rotation(rng: &mut Pcg32) -> f32 {
    match rng.range(0..8u32) {
        0 => 0.0,
        1 | 2 => rng.range(-16..17i32) as f32 * FRAC_PI_8,
        3 => rng.range(-1000.0..1000.0),
        _ => rng.range(-2.0 * TAU..2.0 * TAU),
    }
}

/// A world and the queries to ask it.
#[derive(Debug)]
struct Case {
    hash_cell: f32,
    /// The margin of the oracle's checks: [`slack`] at the case's
    /// coordinates.
    slack: f64,
    colliders: Vec<(u64, Vec2, f32, Collider)>,
    /// Moves since the rebuild: a few within a cell, a few far.
    moves: Vec<(u32, Vec2)>,
    probes: Vec<Probe>,
}

/// One query.
#[derive(Debug)]
enum Probe {
    Point(Vec2, LayerMask),
    Aabb(Rect, LayerMask),
    Circle(Vec2, f32, LayerMask),
    Nearest(Vec2, f32, LayerMask, Option<u32>),
}

fn case(rng: &mut Pcg32, size: u32) -> Case {
    let hash_cell = [4.0, 16.0, 64.0][rng.range(0..3u32) as usize];
    // Mostly near the origin; sometimes 16,000 px out, where an f32 step
    // is 2^-10 px, or 60,000 px out, where it is 2^-8 px.
    let far = [0.0, 0.0, 16_000.0, 60_000.0][rng.range(0..4u32) as usize];
    let sign = |rng: &mut Pcg32| if rng.range(0..2u32) == 0 { -1.0 } else { 1.0 };
    let origin = Vec2::new(sign(rng) * far, sign(rng) * far);
    // The arena, the colliders' reach and how far they move, beyond that.
    let slack = slack(far + 512.0);
    let count = 1 + size / 4;
    let colliders: Vec<(u64, Vec2, f32, Collider)> = (0..count)
        .map(|id| {
            let position = origin + Vec2::new(coord(rng, 0.0, ARENA), coord(rng, 0.0, ARENA));
            let shape = if rng.range(0..3u32) == 0 {
                shape(rng, 24.0)
            } else {
                Shape::Polygon(polygon(rng, 32.0))
            };
            let collider = Collider {
                shape,
                offset: Vec2::new(coord(rng, -2.0, 2.0), coord(rng, -2.0, 2.0)),
                layer: mask(rng),
                mask: mask(rng),
                kind: if rng.range(0..3u32) == 0 {
                    ColliderKind::Trigger
                } else {
                    ColliderKind::Solid
                },
            };
            (u64::from(id) * 3, position, rotation(rng), collider)
        })
        .collect();
    let moves = (0..count / 3)
        .map(|_| {
            let reach = if rng.range(0..4u32) == 0 {
                60.0
            } else {
                hash_cell * 0.25
            };
            let by = Vec2::new(motion(rng, reach), motion(rng, reach));
            (rng.range(0..count), by)
        })
        .collect();
    let mut case = Case {
        hash_cell,
        slack,
        colliders,
        moves,
        probes: Vec::new(),
    };
    let world = case.world();
    for _ in 0..12 {
        // Mostly near a collider, where its outline is.
        let near = rng.range(0..count);
        let at = world.position(near) + Vec2::new(motion(rng, 24.0), motion(rng, 24.0));
        let probe = match rng.range(0..4u32) {
            0 => Probe::Point(at, mask(rng)),
            1 => {
                let size = Vec2::new(motion(rng, 20.0).abs(), motion(rng, 20.0).abs());
                Probe::Aabb(Rect::from_min_size(at, size), mask(rng))
            }
            2 => Probe::Circle(at, coord(rng, 0.0, 16.0), mask(rng)),
            _ => {
                let ignore = (rng.range(0..2u32) == 0).then(|| rng.range(0..count));
                Probe::Nearest(at, coord(rng, 0.0, 40.0), mask(rng), ignore)
            }
        };
        case.probes.push(probe);
    }
    case
}

impl Case {
    fn world(&self) -> CollisionWorld {
        self.world_after(&[])
    }

    /// The world, built after a rebuild with `before`: the same colliders
    /// in a hash table of another size and layout.
    fn world_after(&self, before: &[(u64, Vec2, f32, Collider)]) -> CollisionWorld {
        let mut world = CollisionWorld::with_cell_size(self.hash_cell);
        world.rebuild_turned(before.iter().copied());
        world.rebuild_turned(self.colliders.iter().copied());
        for &(index, by) in &self.moves {
            world.set_position(index, world.position(index) + by);
        }
        world
    }

    /// Collider `index` where the world has it now, for the oracle.
    fn exact(&self, world: &CollisionWorld, index: u32) -> Exact {
        let rotation = self.colliders[index as usize].2;
        Exact::of(world.collider(index), world.position(index), rotation)
    }
}

/// Many turned polygons over a wide area, to grow a hash table.
fn crowd() -> Vec<(u64, Vec2, f32, Collider)> {
    let mut rng = Pcg32::new(0x6372_6f77, 1);
    (0..2000)
        .map(|id| {
            let at = Vec2::new(rng.range(-3000.0..3000.0), rng.range(-3000.0..3000.0));
            let collider = Collider::solid(Shape::Polygon(polygon(&mut rng, 8.0)));
            (id, at, rotation(&mut rng), collider)
        })
        .collect()
}

/// Checks that `found` holds every collider on a layer of `mask` that
/// `overlap` says surely overlaps, and only colliders on such a layer that
/// it says may.
fn check_overlaps(
    world: &CollisionWorld,
    found: &[u32],
    mask: LayerMask,
    overlap: impl Fn(u32) -> (bool, bool),
) -> Result<(), String> {
    let mut sorted = found.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted.len() != found.len() {
        return Err(format!("{found:?} has repeats"));
    }
    for index in 0..world.len() as u32 {
        if !world.collider(index).layer.intersects(mask) {
            if found.contains(&index) {
                return Err(format!("{index} is on no layer of the mask"));
            }
            continue;
        }
        let (sure, maybe) = overlap(index);
        if sure && !found.contains(&index) {
            return Err(format!("missed {index}"));
        }
        if !maybe && found.contains(&index) {
            return Err(format!("found {index}, which it does not overlap"));
        }
    }
    Ok(())
}

fn check_case(case: &Case) -> Result<(), String> {
    let world = case.world();
    let again = case.world_after(&crowd());
    let (mut out, mut repeat) = (vec![99], Vec::new());
    for probe in &case.probes {
        let checked = match *probe {
            Probe::Point(point, mask) => {
                world.point(point, mask, &mut out);
                again.point(point, mask, &mut repeat);
                check_overlaps(&world, &out, mask, |index| {
                    let inside = case.exact(&world, index).signed(wide(point));
                    (inside < -case.slack, inside < case.slack)
                })
            }
            Probe::Aabb(rect, mask) => {
                world.aabb(rect, mask, &mut out);
                again.aabb(rect, mask, &mut repeat);
                if rect.is_empty() {
                    check_overlaps(&world, &out, mask, |_| (false, false))
                } else {
                    let probe = Exact::rect(rect);
                    check_overlaps(&world, &out, mask, |index| {
                        sampled(&probe, &case.exact(&world, index), case.slack)
                    })
                }
            }
            Probe::Circle(center, radius, mask) => {
                world.circle(center, radius, mask, &mut out);
                again.circle(center, radius, mask, &mut repeat);
                let radius = f64::from(radius);
                check_overlaps(&world, &out, mask, |index| {
                    let apart = case.exact(&world, index).signed(wide(center));
                    (apart < radius - case.slack, apart < radius + case.slack)
                })
            }
            Probe::Nearest(point, radius, mask, ignore) => {
                let found = world.nearest(point, radius, mask, ignore);
                if found != again.nearest(point, radius, mask, ignore) {
                    return Err(format!("{probe:?}: not the same in the world's twin"));
                }
                let radius = f64::from(radius);
                let distances: Vec<(u32, f64)> = (0..world.len() as u32)
                    .filter(|&index| {
                        Some(index) != ignore && world.collider(index).layer.intersects(mask)
                    })
                    .map(|index| {
                        let apart = case.exact(&world, index).signed(wide(point));
                        (index, apart.max(0.0))
                    })
                    .collect();
                let least = distances
                    .iter()
                    .map(|&(_, d)| d)
                    .fold(f64::INFINITY, f64::min);
                let checked = match found {
                    Some(index) => match distances.iter().find(|&&(i, _)| i == index) {
                        Some(&(_, d)) if d <= radius + case.slack && d <= least + case.slack => {
                            Ok(())
                        }
                        Some(&(_, d)) => Err(format!("{index} is {d} px away, the least {least}")),
                        None => Err(format!("{index} may not be found")),
                    },
                    None if least < radius - case.slack => {
                        Err(format!("missed one {least} px away"))
                    }
                    None => Ok(()),
                };
                checked.map_err(|error| format!("{probe:?}: {error}"))?;
                continue;
            }
        };
        checked.map_err(|error| format!("{probe:?}: {out:?}: {error}"))?;
        if out != repeat {
            return Err(format!(
                "{probe:?}: {out:?} in one world, {repeat:?} in its twin"
            ));
        }
    }
    check_triggers(case, &world, &again)
}

/// Checks the pairs the triggers find: every pair sampling says surely
/// overlaps, and only pairs it says may, the trigger's mask having the
/// other's layer; the same in the world's twin.
fn check_triggers(
    case: &Case,
    world: &CollisionWorld,
    again: &CollisionWorld,
) -> Result<(), String> {
    let mut triggers = Triggers::new();
    triggers.update(world);
    let mut twin = Triggers::new();
    twin.update(again);
    if triggers.overlapping() != twin.overlapping() {
        return Err("the triggers' pairs differ in the world's twin".to_string());
    }
    for trigger in 0..world.len() as u32 {
        let collider = world.collider(trigger);
        for other in 0..world.len() as u32 {
            let pair = TriggerPair {
                trigger: world.id(trigger),
                other: world.id(other),
            };
            let reported = triggers.overlapping().contains(&pair);
            let eligible = collider.kind == ColliderKind::Trigger
                && other != trigger
                && collider.mask.intersects(world.collider(other).layer);
            if !eligible {
                if reported {
                    return Err(format!("{pair:?} should not be a pair"));
                }
                continue;
            }
            let (sure, maybe) = sampled(
                &case.exact(world, trigger),
                &case.exact(world, other),
                case.slack,
            );
            if sure && !reported {
                return Err(format!("missed {pair:?}"));
            }
            if reported && !maybe {
                return Err(format!("{pair:?} do not overlap"));
            }
        }
    }
    Ok(())
}

#[test]
fn queries_and_triggers_meet_turned_polygons_as_sampling_says() {
    check_sized("polygons against sampling", 200, case, check_case);
}

#[test]
fn a_hull_turning_through_a_full_turn_meets_what_sampling_says() {
    // A hull 48 px long, round its center, and what stands round it: a box,
    // a circle and a polygon, each within its reach.
    let hull = [
        Vec2::new(24.0, 0.0),
        Vec2::new(16.0, 6.0),
        Vec2::new(-12.0, 8.0),
        Vec2::new(-20.0, 4.0),
        Vec2::new(-20.0, -4.0),
        Vec2::new(-12.0, -8.0),
        Vec2::new(16.0, -6.0),
    ];
    let hull = Collider::trigger(Shape::Polygon(
        ConvexPolygon::new(&hull).expect("the hull is convex"),
    ));
    let crate_box = Collider::solid(Shape::Aabb {
        half: Vec2::new(3.0, 2.0),
    });
    let buoy = Collider::solid(Shape::Circle { radius: 2.5 });
    let rock = [
        Vec2::new(-3.0, -2.0),
        Vec2::new(4.0, -1.0),
        Vec2::new(0.0, 3.0),
    ];
    let rock = Collider::solid(Shape::Polygon(
        ConvexPolygon::new(&rock).expect("a triangle"),
    ));
    let others = [
        (Vec2::new(20.0, 10.0), 0.0, crate_box),
        (Vec2::new(-6.0, -15.0), 0.0, buoy),
        (Vec2::new(-21.0, 6.0), 1.0, rock),
    ];
    // Near the origin, and 60,000 px out, where an f32 step is 2^-8 px.
    for at in [Vec2::new(64.0, 64.0), Vec2::new(-60_000.0, 60_000.0)] {
        turn_the_hull(at, hull, &others);
    }
}

/// Turns `hull` at `at` through a full turn, a degree at a time, among
/// `others`, each at its offset from `at` and its rotation.
fn turn_the_hull(at: Vec2, hull: Collider, others: &[(Vec2, f32, Collider)]) {
    let slack = slack(at.x.abs().max(at.y.abs()) + 64.0);
    let mut world = CollisionWorld::with_cell_size(16.0);
    let mut triggers = Triggers::new();
    let mut seen = [0; 3];
    for degree in 0..360u16 {
        let turn = f32::from(degree).to_radians();
        world.rebuild_turned(
            std::iter::once((0, at, turn, hull)).chain(
                others
                    .iter()
                    .zip(1..)
                    .map(|(&(offset, rotation, collider), id)| {
                        (id, at + offset, rotation, collider)
                    }),
            ),
        );
        triggers.update(&world);
        let hull_exact = Exact::of(&hull, at, turn);
        for (other, &(offset, rotation, collider)) in others.iter().enumerate() {
            let pair = TriggerPair {
                trigger: 0,
                other: other as u64 + 1,
            };
            let reported = triggers.overlapping().contains(&pair);
            let other_exact = Exact::of(&collider, at + offset, rotation);
            let (sure, maybe) = sampled(&hull_exact, &other_exact, slack);
            assert!(!sure || reported, "{at:?} {degree}°: missed {pair:?}");
            assert!(
                !reported || maybe,
                "{at:?} {degree}°: {pair:?} do not overlap"
            );
            seen[other] += usize::from(reported);
        }
    }
    // Each meets the hull at some angles and not at others.
    for count in seen {
        assert!((1..360).contains(&count), "{at:?}: {seen:?}");
    }
}
