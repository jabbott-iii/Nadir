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
//! by sampling points; and the casts and `move_and_slide` among them,
//! checked against first contacts found edge by edge.
//!
//! The oracle works in `f64`, apart from the crate: it turns polygons by
//! the standard library's sine and cosine, and measures signed distances.
//! Sampling cannot see an overlap thinner than its step, so each check goes
//! both ways with a margin: a point well inside both shapes means that they
//! must overlap, and an overlap means that some point sampled is within a
//! step of both. Shapes that only touch are tested exactly beside the code.
//!
//! For casts it finds when the moving shape first touches each solid
//! without clipping lines as the crate does: the times a corner of one
//! crosses an edge of the other, or a center crosses an edge moved out or
//! a round corner. A cast that only grazes a solid, by [`EPSILON`] or
//! less, may pass it, so the oracle insists on a hit only where the shape
//! would go in deeper than that.
//!
//! Some cases stand tens of thousands of pixels from the origin. There, as
//! for boxes and circles, a query may be off by a rounding step of the
//! coordinates, so the margin grows by 2^-23 of them, one `f32` step.

mod common;

use std::f32::consts::{FRAC_PI_8, TAU};

use common::{coord, finite, mask, motion, shape};
use nadir_collision::{
    Collider, ColliderKind, CollisionWorld, Contact, ConvexPolygon, EPSILON, LayerMask, Obstacle,
    Shape, SweepHit, TriggerPair, Triggers, move_and_slide,
};
use nadir_core::testing::check_sized;
use nadir_core::{IVec2, Pcg32, Rect, Vec2};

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

fn add(a: P, b: P) -> P {
    (a.0 + b.0, a.1 + b.1)
}

fn sub(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}

fn scale(a: P, by: f64) -> P {
    (a.0 * by, a.1 * by)
}

fn dot(a: P, b: P) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

fn cross(a: P, b: P) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

/// `a` scaled to length 1; `None` if it has no length.
fn unit(a: P) -> Option<P> {
    let length = length(a);
    (length > 0.0).then(|| scale(a, 1.0 / length))
}

/// The outward unit normal of the edge from `from` to `to` of a polygon
/// clockwise on screen: a quarter turn counterclockwise from the edge.
fn outward(from: P, to: P) -> Option<P> {
    unit((to.1 - from.1, from.0 - to.0))
}

/// The distance from `p` to the segment from `a` to `b`.
fn to_segment(p: P, a: P, b: P) -> f64 {
    let (edge, to) = (sub(b, a), sub(p, a));
    let squared = dot(edge, edge);
    let t = if squared > 0.0 {
        (dot(to, edge) / squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    length(sub(to, scale(edge, t)))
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

    /// The points of a box or a polygon, clockwise on screen: a box's from
    /// its top-left; a circle's center alone.
    fn corners(&self) -> Vec<P> {
        match self {
            Self::Box { min, max } => vec![*min, (max.0, min.1), *max, (min.0, max.1)],
            Self::Circle { center, .. } => vec![*center],
            Self::Polygon(points) => points.clone(),
        }
    }

    /// How far the shape reaches along the unit vector `n`: the greatest
    /// dot product of its points with it.
    fn support(&self, n: P) -> f64 {
        match self {
            Self::Circle { center, radius } => dot(*center, n) + radius,
            _ => self
                .corners()
                .iter()
                .map(|&point| dot(point, n))
                .fold(f64::NEG_INFINITY, f64::max),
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
    casts: Vec<Cast>,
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
        casts: Vec::new(),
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

/// What a cast or a move moves, for the oracle: a point, a box of this
/// half size, or a circle of this radius.
#[derive(Clone, Copy, Debug)]
enum Moving {
    Point,
    Box(P),
    Circle(f64),
}

impl Moving {
    fn of(shape: Shape) -> Self {
        match shape {
            Shape::Aabb { half } if half == Vec2::ZERO => Self::Point,
            Shape::Aabb { half } => Self::Box(wide(half)),
            Shape::Circle { radius } => Self::Circle(f64::from(radius)),
            Shape::Polygon(_) => unreachable!("the casts and moves here move boxes and circles"),
        }
    }

    /// The shape with its center at `at`.
    fn at(self, at: P) -> Exact {
        match self {
            Self::Point => Exact::Circle {
                center: at,
                radius: 0.0,
            },
            Self::Box(half) => Exact::Box {
                min: sub(at, half),
                max: add(at, half),
            },
            Self::Circle(radius) => Exact::Circle { center: at, radius },
        }
    }
}

/// How far `moving`, its center at `at`, overlaps `target`: the least
/// distance that would part them. 0 or less if they do not overlap.
fn depth(moving: Moving, at: P, target: &Exact) -> f64 {
    match (moving, target) {
        (Moving::Point, _) => -target.signed(at),
        (Moving::Circle(radius), _) => radius - target.signed(at),
        (Moving::Box(_), Exact::Circle { center, radius }) => {
            radius - moving.at(at).signed(*center)
        }
        (Moving::Box(_), _) => separating(&moving.at(at), target),
    }
}

/// How far two boxes or convex polygons overlap, by the separating axis
/// theorem: the least overlap of their shadows on the normals of their
/// edges. 0 or less if they do not overlap.
fn separating(a: &Exact, b: &Exact) -> f64 {
    let mut least = f64::INFINITY;
    for shape in [a, b] {
        let corners = shape.corners();
        for (index, &from) in corners.iter().enumerate() {
            let Some(n) = outward(from, corners[(index + 1) % corners.len()]) else {
                continue;
            };
            let back = scale(n, -1.0);
            let overlap = (a.support(n) + b.support(back)).min(b.support(n) + a.support(back));
            least = least.min(overlap);
        }
    }
    least
}

/// When a point going from `start` by `delta` crosses the segment from
/// `a` to `b`, as a fraction of `delta`: `None` if it runs along it or
/// misses it. The segment counts `reach` px longer at each end, so that a
/// line through a corner crosses both edges there.
fn ray_segment(start: P, delta: P, a: P, b: P, reach: f64) -> Option<f64> {
    let edge = sub(b, a);
    let across = cross(delta, edge);
    if across == 0.0 {
        return None;
    }
    let to = sub(a, start);
    let along = cross(to, delta) / across;
    let past = reach / length(edge);
    (-past..=1.0 + past)
        .contains(&along)
        .then(|| cross(to, edge) / across)
}

/// When a point going from `start` by `delta` is `radius` from `center`,
/// first and last; `None` if it never comes that near.
fn ray_circle(start: P, delta: P, center: P, radius: f64) -> Option<(f64, f64)> {
    let from = sub(start, center);
    let a = dot(delta, delta);
    let b = dot(from, delta);
    let c = dot(from, from) - radius * radius;
    let square = b * b - a * c;
    if a == 0.0 || square < 0.0 {
        return None;
    }
    let root = square.sqrt();
    Some(((-b - root) / a, (-b + root) / a))
}

/// The times, as fractions of `delta`, at which the center of `moving`,
/// going from `start`, crosses the outline of `target` grown by it, each
/// with the outward unit normal there. The least is when they first
/// touch, and the greatest when they last do.
fn crossings(moving: Moving, start: P, delta: P, target: &Exact, reach: f64) -> Vec<(f64, P)> {
    let mut found = Vec::new();
    match (moving, target) {
        (Moving::Box(half), Exact::Circle { center, radius }) => {
            let core = Exact::Box {
                min: sub(*center, half),
                max: add(*center, half),
            };
            rounded(start, delta, &core.corners(), *radius, reach, &mut found);
        }
        (Moving::Box(_), _) => {
            let (own, theirs) = (moving.at(start).corners(), target.corners());
            // A corner of the box crossing an edge of the target, and a
            // point of the target crossing an edge of the box, the target
            // going back along `delta` as the box sees it.
            for (points, edges, way, sign) in [
                (&own, &theirs, delta, 1.0),
                (&theirs, &own, scale(delta, -1.0), -1.0),
            ] {
                for &point in points {
                    for (index, &from) in edges.iter().enumerate() {
                        let to = edges[(index + 1) % edges.len()];
                        let Some(normal) = outward(from, to) else {
                            continue;
                        };
                        if let Some(t) = ray_segment(point, way, from, to, reach) {
                            found.push((t, scale(normal, sign)));
                        }
                    }
                }
            }
        }
        (Moving::Point, _) => rounded(
            start,
            delta,
            &target.corners(),
            target_radius(target),
            reach,
            &mut found,
        ),
        (Moving::Circle(radius), _) => rounded(
            start,
            delta,
            &target.corners(),
            target_radius(target) + radius,
            reach,
            &mut found,
        ),
    }
    found
}

/// A circle's radius; 0 for a box or a polygon.
fn target_radius(target: &Exact) -> f64 {
    match target {
        Exact::Circle { radius, .. } => *radius,
        Exact::Box { .. } | Exact::Polygon(_) => 0.0,
    }
}

/// Where a point going from `start` by `delta` crosses the outline of the
/// polygon `corners`, clockwise on screen, grown by `radius`: its edges
/// moved out by it, and a round corner of it at each point, on the
/// outline only between the normals of the edges either side. One point
/// alone grows into a circle.
fn rounded(start: P, delta: P, corners: &[P], radius: f64, reach: f64, found: &mut Vec<(f64, P)>) {
    let count = corners.len();
    for (index, &from) in corners.iter().enumerate() {
        let to = corners[(index + 1) % count];
        let Some(normal) = outward(from, to) else {
            continue;
        };
        let lift = scale(normal, radius);
        if let Some(t) = ray_segment(start, delta, add(from, lift), add(to, lift), reach) {
            found.push((t, normal));
        }
    }
    if radius == 0.0 {
        return;
    }
    for (index, &point) in corners.iter().enumerate() {
        let (before, after) = (
            corners[(index + count - 1) % count],
            corners[(index + 1) % count],
        );
        let Some((first, last)) = ray_circle(start, delta, point, radius) else {
            continue;
        };
        for t in [first, last] {
            let out = sub(add(start, scale(delta, t)), point);
            if dot(out, sub(point, before)) >= 0.0 && dot(out, sub(after, point)) <= 0.0 {
                found.push((t, scale(out, 1.0 / radius)));
            }
        }
    }
}

/// One cast: the shape, from where and how far, and what it may meet.
#[derive(Clone, Copy, Debug)]
struct Cast {
    start: Vec2,
    shape: Shape,
    delta: Vec2,
    mask: LayerMask,
    ignore: Option<u32>,
}

impl Cast {
    fn run(&self, world: &CollisionWorld) -> Option<SweepHit> {
        match self.shape {
            Shape::Aabb { half } if half == Vec2::ZERO => {
                world.segment(self.start, self.start + self.delta, self.mask, self.ignore)
            }
            Shape::Aabb { half } => {
                world.sweep_aabb(self.start, half, self.delta, self.mask, self.ignore)
            }
            Shape::Circle { radius } => {
                world.sweep_circle(self.start, radius, self.delta, self.mask, self.ignore)
            }
            Shape::Polygon(_) => unreachable!("the casts here move boxes and circles"),
        }
    }
}

/// A polygon 4 to 48 px long and 0.02 to 0.5 px across, of three or four
/// points.
fn sliver(rng: &mut Pcg32) -> ConvexPolygon {
    let long = rng.range(2.0..24.0);
    let thin = rng.range(0.01..0.25);
    let points = if rng.range(0..2u32) == 0 {
        vec![
            Vec2::new(-long, -thin),
            Vec2::new(long, -thin),
            Vec2::new(long, thin),
            Vec2::new(-long, thin),
        ]
    } else {
        vec![
            Vec2::new(-long, -thin),
            Vec2::new(long, 0.0),
            Vec2::new(-long, thin),
        ]
    };
    ConvexPolygon::new(&points).expect("a sliver is convex")
}

/// Solids for casts and moves: mostly polygons, some of them slivers, and
/// boxes and circles; turned, on random layers, a few of them triggers.
fn solid_colliders(rng: &mut Pcg32, origin: Vec2, count: u32) -> Vec<(u64, Vec2, f32, Collider)> {
    (0..count)
        .map(|id| {
            let position = origin + Vec2::new(coord(rng, 0.0, ARENA), coord(rng, 0.0, ARENA));
            let shape = match rng.range(0..8u32) {
                0 | 1 => shape(rng, 24.0),
                2 | 3 => Shape::Polygon(sliver(rng)),
                _ => Shape::Polygon(polygon(rng, 32.0)),
            };
            let collider = Collider {
                shape,
                offset: Vec2::new(coord(rng, -2.0, 2.0), coord(rng, -2.0, 2.0)),
                layer: mask(rng),
                mask: mask(rng),
                kind: if rng.range(0..5u32) == 0 {
                    ColliderKind::Trigger
                } else {
                    ColliderKind::Solid
                },
            };
            (u64::from(id) * 5, position, rotation(rng), collider)
        })
        .collect()
}

/// How far, in pixels, a cast's hit may be from the oracle's: twice
/// [`EPSILON`], within which the crate counts a touch or a graze, and the
/// case's rounding.
fn tolerance(slack: f64) -> f64 {
    2.0 * f64::from(EPSILON) + slack
}

fn cast_case(rng: &mut Pcg32, size: u32) -> Case {
    let hash_cell = [4.0, 16.0, 64.0][rng.range(0..3u32) as usize];
    // As for the queries, mostly near the origin.
    let far = [0.0, 0.0, 0.0, 16_000.0, 60_000.0][rng.range(0..5u32) as usize];
    let sign = |rng: &mut Pcg32| if rng.range(0..2u32) == 0 { -1.0 } else { 1.0 };
    let origin = Vec2::new(sign(rng) * far, sign(rng) * far);
    // The arena, and casts up to 3,000 px long, beyond that.
    let slack = slack(far + 4096.0);
    let count = 1 + size / 4;
    let colliders = solid_colliders(rng, origin, count);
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
        casts: Vec::new(),
    };
    let world = case.world();
    let tolerance = tolerance(slack);
    for _ in 0..12 {
        let shape = match rng.range(0..3u32) {
            0 => Shape::Aabb { half: Vec2::ZERO },
            _ => shape(rng, 12.0),
        };
        let mask = mask(rng);
        let ignore = (rng.range(0..2u32) == 0).then(|| rng.range(0..count));
        let moving = Moving::of(shape);
        let solids: Vec<Exact> = meets(&world, mask, ignore)
            .map(|index| case.exact(&world, index))
            .collect();
        // Clear of every solid it can meet, by more than the tolerance.
        let start = (0..20)
            .map(|_| {
                origin
                    + Vec2::new(
                        coord(rng, -20.0, ARENA + 20.0),
                        coord(rng, -20.0, ARENA + 20.0),
                    )
            })
            .find(|&start| {
                solids
                    .iter()
                    .all(|solid| depth(moving, wide(start), solid) < -tolerance)
            });
        let Some(start) = start else { continue };
        // Mostly aimed at a collider, near its center.
        let aim =
            world.position(rng.range(0..count)) + Vec2::new(motion(rng, 12.0), motion(rng, 12.0));
        let delta = match rng.range(0..8u32) {
            0 | 1 => Vec2::new(motion(rng, 300.0), motion(rng, 300.0)),
            2 => (aim - start).normalize_or_zero() * 3000.0,
            3 => {
                let along = (aim - start) * rng.range(0.5..2.5);
                if rng.range(0..2u32) == 0 {
                    Vec2::new(along.x, 0.0)
                } else {
                    Vec2::new(0.0, along.y)
                }
            }
            _ => (aim - start) * rng.range(0.5..2.5),
        };
        // As the crate will take it, from `start` to its end.
        let delta = (start + delta) - start;
        case.casts.push(Cast {
            start,
            shape,
            delta,
            mask,
            ignore,
        });
    }
    case
}

/// The colliders a cast meets: solids on a layer of `mask`, but `ignore`.
fn meets(
    world: &CollisionWorld,
    mask: LayerMask,
    ignore: Option<u32>,
) -> impl Iterator<Item = u32> {
    (0..world.len() as u32).filter(move |&index| {
        let collider = world.collider(index);
        collider.kind == ColliderKind::Solid
            && mask.intersects(collider.layer)
            && Some(index) != ignore
    })
}

/// A solid a cast may meet, as the oracle sees it.
struct Met {
    index: u32,
    exact: Exact,
    crossings: Vec<(f64, P)>,
    /// When the cast's shape first touches it, as a fraction of the cast.
    first: f64,
    /// Whether it goes into it by more than the tolerance within the cast.
    sure: bool,
}

/// Checks a cast against the oracle: no solid it would surely go into is
/// met after the hit, and the hit is at the time the oracle gives, with a
/// normal that parts the two, the normal the oracle gives where that is
/// one alone, a point on both outlines, and the polygon's edge there.
fn check_cast(case: &Case, world: &CollisionWorld, cast: &Cast) -> Result<(), String> {
    let hit = cast.run(world);
    let moving = Moving::of(cast.shape);
    let (start, delta) = (wide(cast.start), wide(cast.delta));
    let tolerance = tolerance(case.slack);
    let in_time = tolerance / length(delta);
    let met: Vec<Met> = meets(world, cast.mask, cast.ignore)
        .map(|index| {
            let exact = case.exact(world, index);
            let crossings = crossings(moving, start, delta, &exact, case.slack);
            let first = crossings.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
            let last = crossings
                .iter()
                .map(|c| c.0)
                .fold(f64::NEG_INFINITY, f64::max);
            // The depth along the path through it is greatest somewhere
            // between, and grows and shrinks once: 33 samples find most of
            // it.
            let (from, to) = (first.max(0.0), last.min(1.0));
            let sure = from <= to
                && (0..=32).any(|sample| {
                    let t = from + (to - from) * f64::from(sample) / 32.0;
                    depth(moving, add(start, scale(delta, t)), &exact) > tolerance
                });
            Met {
                index,
                exact,
                crossings,
                first,
                sure,
            }
        })
        .collect();
    let first_sure = met
        .iter()
        .filter(|met| met.sure)
        .min_by(|a, b| a.first.total_cmp(&b.first));
    let Some(hit) = hit else {
        return match first_sure {
            Some(met) => Err(format!("missed {}, met at t = {}", met.index, met.first)),
            None => Ok(()),
        };
    };
    let t = f64::from(hit.t);
    if !(0.0..=1.0).contains(&t) || !finite(hit.position) || !finite(hit.point) {
        return Err(format!("{hit:?} is outside the cast"));
    }
    let Obstacle::Collider(index) = hit.obstacle else {
        return Err(format!("{hit:?}: there are no tiles"));
    };
    let Some(target) = met.iter().find(|met| met.index == index) else {
        return Err(format!("{hit:?} hit something it does not meet"));
    };
    if let Some(sure) = first_sure
        && sure.first < t - in_time
    {
        return Err(format!(
            "{hit:?} passed {}, met at t = {}",
            sure.index, sure.first
        ));
    }
    let off = (target.first - t).abs();
    if off.is_nan() || off > in_time {
        return Err(format!(
            "{hit:?}, but they first touch at t = {}",
            target.first
        ));
    }
    let normal = wide(hit.normal);
    if (length(normal) - 1.0).abs() > 1e-4 || dot(normal, delta) > 0.0 {
        return Err(format!("{hit:?} has a bad normal"));
    }
    // The normal parts the two, which touch along it.
    let mover = moving.at(wide(hit.position));
    let apart = -mover.support(scale(normal, -1.0)) - target.exact.support(normal);
    if apart.abs() > tolerance {
        return Err(format!(
            "{hit:?}: along the normal, they are {apart} px apart"
        ));
    }
    // Where the outline it first crosses has one normal, that one.
    let near: Vec<P> = target
        .crossings
        .iter()
        .filter(|crossing| (crossing.0 - target.first).abs() <= in_time)
        .map(|crossing| crossing.1)
        .collect();
    if near
        .iter()
        .all(|&other| length(sub(other, near[0])) <= 1e-3)
        && length(sub(normal, near[0])) > 1e-3
    {
        return Err(format!("{hit:?}, not the normal {:?}", near[0]));
    }
    let point = wide(hit.point);
    let (on_target, on_mover) = (target.exact.signed(point), mover.signed(point));
    if on_target.abs() > tolerance || on_mover.abs() > tolerance {
        return Err(format!(
            "{hit:?}: the point is {on_target} px from what it hit, {on_mover} px from the shape"
        ));
    }
    match (&target.exact, hit.edge) {
        (Exact::Polygon(points), Some(edge)) if edge < points.len() => {
            let count = points.len();
            let off = |index: usize| to_segment(point, points[index], points[(index + 1) % count]);
            let facing = |index: usize| {
                outward(points[index], points[(index + 1) % count])
                    .map_or(f64::NEG_INFINITY, |out| dot(out, normal))
            };
            if off(edge) > tolerance {
                return Err(format!(
                    "{hit:?}: the point is {} px from the edge",
                    off(edge)
                ));
            }
            if let Some(other) = (0..count).find(|&other| {
                other != edge && off(other) <= tolerance && facing(other) > facing(edge) + 1e-3
            }) {
                return Err(format!(
                    "{hit:?}: edge {other} faces the normal more nearly"
                ));
            }
        }
        (Exact::Polygon(_), edge) => return Err(format!("{hit:?}: {edge:?} is no edge")),
        (_, None) => {}
        (_, Some(_)) => return Err(format!("{hit:?}: a box or a circle has no edges")),
    }
    Ok(())
}

fn check_casts(case: &Case) -> Result<(), String> {
    let world = case.world();
    let again = case.world_after(&crowd());
    for cast in &case.casts {
        check_cast(case, &world, cast).map_err(|error| format!("{cast:?}: {error}"))?;
        if cast.run(&world) != cast.run(&again) {
            return Err(format!("{cast:?}: not the same in the world's twin"));
        }
    }
    Ok(())
}

#[test]
fn casts_meet_turned_polygons_where_brute_force_says() {
    check_sized("casts against polygons", 300, cast_case, check_casts);
}

/// A world of polygons, boxes and circles, a box or a circle in it, and
/// its move.
#[derive(Debug)]
struct MoveCase {
    hash_cell: f32,
    slack: f64,
    colliders: Vec<(u64, Vec2, f32, Collider)>,
    mover: u32,
    start: Vec2,
    delta: Vec2,
}

impl MoveCase {
    fn world(&self) -> CollisionWorld {
        let mut world = CollisionWorld::with_cell_size(self.hash_cell);
        world.rebuild_turned(self.colliders.iter().copied());
        world
    }

    fn collider(&self) -> Collider {
        self.colliders[self.mover as usize].3
    }

    /// The solids that stop the mover, as the oracle sees them: unless it
    /// is a trigger, the solid colliders on a layer of its mask.
    fn blockers(&self, world: &CollisionWorld) -> Vec<(u32, Exact)> {
        let mover = self.collider();
        if mover.kind == ColliderKind::Trigger {
            return Vec::new();
        }
        meets(world, mover.mask, Some(self.mover))
            .map(|index| {
                let (_, _, rotation, collider) = self.colliders[index as usize];
                (index, Exact::of(&collider, world.position(index), rotation))
            })
            .collect()
    }
}

/// A move whose mover starts clear of every solid that stops it, or
/// touching one: a quarter of the time where a cast toward a polygon
/// stopped.
fn move_case(rng: &mut Pcg32, size: u32) -> MoveCase {
    loop {
        let far = [0.0, 0.0, 0.0, 16_000.0][rng.range(0..4u32) as usize];
        let origin = Vec2::splat(far);
        let mut colliders = solid_colliders(rng, origin, 1 + size / 4);
        let mover = Collider {
            shape: shape(rng, 16.0),
            offset: Vec2::new(coord(rng, -3.0, 3.0), coord(rng, -3.0, 3.0)),
            layer: mask(rng),
            mask: mask(rng),
            kind: if rng.range(0..6u32) == 0 {
                ColliderKind::Trigger
            } else {
                ColliderKind::Solid
            },
        };
        let index = rng.range(0..colliders.len() as u32 + 1);
        colliders.insert(index as usize, (999, origin, 0.0, mover));
        let aim = colliders[rng.range(0..colliders.len() as u32) as usize].1;
        let mut case = MoveCase {
            hash_cell: [8.0, 16.0, 64.0][rng.range(0..3u32) as usize],
            slack: slack(far + 512.0),
            colliders,
            mover: index,
            start: origin,
            delta: Vec2::ZERO,
        };
        let moving = Moving::of(mover.shape);
        for _ in 0..20 {
            let mut start = origin
                + Vec2::new(
                    coord(rng, -20.0, ARENA + 20.0),
                    coord(rng, -20.0, ARENA + 20.0),
                );
            if rng.range(0..4u32) == 0 {
                // Where a cast toward the aim stops: touching what it hit.
                let world = case.world();
                let center = mover.center(start);
                let toward = aim - center;
                let hit = match mover.shape {
                    Shape::Aabb { half } => {
                        world.sweep_aabb(center, half, toward, mover.mask, Some(index))
                    }
                    Shape::Circle { radius } => {
                        world.sweep_circle(center, radius, toward, mover.mask, Some(index))
                    }
                    Shape::Polygon(_) => unreachable!("the mover is a box or a circle"),
                };
                if let Some(hit) = hit {
                    start = hit.position - mover.offset;
                }
            }
            case.colliders[index as usize].1 = start;
            let world = case.world();
            let center = wide(mover.center(start));
            let clear = case
                .blockers(&world)
                .iter()
                .all(|(_, exact)| depth(moving, center, exact) <= SURE);
            if clear {
                case.start = start;
                case.delta = match rng.range(0..4u32) {
                    0 => (aim - start) * rng.range(0.5..2.0),
                    1 => Vec2::new(motion(rng, 200.0), motion(rng, 200.0)),
                    _ => Vec2::new(motion(rng, 40.0), motion(rng, 40.0)),
                };
                return case;
            }
        }
    }
}

/// Whether `value` is between `a` and `b`, either way round.
fn between(value: f32, a: f32, b: f32) -> bool {
    value >= a.min(b) && value <= a.max(b)
}

/// Checks a move among polygons as `slide.rs` checks one among boxes and
/// circles: it ends inside nothing, within its move; all the way if
/// nothing is in the way; and touching what stopped it.
fn check_move(case: &MoveCase) -> Result<(), String> {
    let world = case.world();
    let mover = case.collider();
    let moving = Moving::of(mover.shape);
    let blockers = case.blockers(&world);
    let deepest = |center: Vec2| {
        blockers
            .iter()
            .map(|(index, exact)| (depth(moving, wide(center), exact), *index))
            .max_by(|a, b| a.0.total_cmp(&b.0))
    };
    let mut contacts = vec![Contact {
        obstacle: Obstacle::Tile(IVec2::ZERO),
        normal: Vec2::ZERO,
    }];
    let target = case.start + case.delta;
    let end = move_and_slide(&world, case.mover, case.start, case.delta, &mut contacts);

    if !finite(end) {
        return Err(format!("ended at {end:?}"));
    }
    if case.delta == Vec2::ZERO && (end != case.start || !contacts.is_empty()) {
        return Err(format!("no motion, but ended at {end:?} with {contacts:?}"));
    }
    if let Some((depth, index)) = deepest(mover.center(end))
        && depth > f64::from(EPSILON) + case.slack
    {
        return Err(format!("ended {depth} px into {index}, at {end:?}"));
    }
    if !between(end.x, case.start.x, target.x) || !between(end.y, case.start.y, target.y) {
        return Err(format!("ended at {end:?}, outside the move to {target:?}"));
    }

    // Nothing under the swept box, grown by EPSILON: it gets all the way,
    // exactly.
    let swept = mover.bounds(case.start).union(mover.bounds(target));
    let hull = Moving::Box(wide(swept.size() * 0.5 + Vec2::splat(EPSILON)));
    let open = blockers
        .iter()
        .all(|(_, exact)| depth(hull, wide(swept.center()), exact) <= 0.0);
    if open && end != target {
        return Err(format!(
            "nothing in the way, but ended at {end:?}, not {target:?}"
        ));
    }

    for contact in &contacts {
        if !blockers
            .iter()
            .any(|(index, _)| contact.obstacle == Obstacle::Collider(*index))
        {
            return Err(format!("{contact:?} is not a solid that stops the mover"));
        }
    }
    let touching = |contact: &Contact| {
        let further = mover.center(end) - contact.normal * (2.0 * EPSILON);
        blockers.iter().any(|(index, exact)| {
            contact.obstacle == Obstacle::Collider(*index)
                && depth(moving, wide(further), exact) > 0.0
        })
    };
    let axes = [
        (end.x != target.x, Vec2::new(-case.delta.x.signum(), 0.0)),
        (end.y != target.y, Vec2::new(0.0, -case.delta.y.signum())),
    ];
    for (short, normal) in axes {
        if !short {
            continue;
        }
        let stoppers: Vec<_> = contacts.iter().filter(|c| c.normal == normal).collect();
        if stoppers.is_empty() {
            return Err(format!(
                "stopped short at {end:?} with no contact facing {normal:?}"
            ));
        }
        // It stops touching what stopped it, unless it moved across after
        // being stopped: the last motion is along Y, or along X alone.
        if (normal.y != 0.0 || case.delta.y == 0.0) && !stoppers.iter().any(|c| touching(c)) {
            return Err(format!("stopped short at {end:?}, apart from {stoppers:?}"));
        }
    }
    // In a move of one substep, every contact stopped it: it touches each
    // at the end, unless it moved across after being stopped.
    let half = mover.shape.half_extents();
    let step = half.x.min(half.y);
    if step > 0.0 && case.delta.length() <= step {
        for contact in &contacts {
            if contact.normal.x != 0.0 && case.delta.y != 0.0 {
                continue;
            }
            if !touching(contact) {
                return Err(format!(
                    "{contact:?} did not stop the move, which ended at {end:?}"
                ));
            }
        }
    }
    Ok(())
}

#[test]
fn moves_among_turned_polygons_never_end_inside_one() {
    check_sized("move_and_slide among polygons", 1500, move_case, check_move);
}

/// The triangle of the crate's own tests: pointing up, 8 px wide and
/// tall, round its center; its edges 0 the right side, 1 the bottom and 2
/// the left side.
fn triangle() -> Collider {
    let points = [
        Vec2::new(0.0, -4.0),
        Vec2::new(4.0, 4.0),
        Vec2::new(-4.0, 4.0),
    ];
    Collider::solid(Shape::Polygon(
        ConvexPolygon::new(&points).expect("a triangle"),
    ))
}

#[test]
fn a_fast_cast_or_move_cannot_pass_through_a_thin_polygon() {
    // A sliver 64 px long and 0.05 px across, turned through a full turn.
    let points = [
        Vec2::new(-32.0, -0.025),
        Vec2::new(32.0, -0.025),
        Vec2::new(32.0, 0.025),
        Vec2::new(-32.0, 0.025),
    ];
    let sliver = Collider::solid(Shape::Polygon(
        ConvexPolygon::new(&points).expect("a sliver"),
    ));
    let at = Vec2::new(300.0, 200.0);
    let shapes = [
        Shape::Aabb { half: Vec2::ZERO },
        Shape::Aabb {
            half: Vec2::new(2.0, 1.0),
        },
        Shape::Circle { radius: 1.5 },
    ];
    let mut world = CollisionWorld::new();
    for step in 0..48 {
        let turn = step as f32 * TAU / 48.0 + 0.01;
        world.rebuild_turned([(1, at, turn, sliver)]);
        let exact = Exact::of(&sliver, at, turn);
        let along = Vec2::new(turn.cos(), turn.sin());
        // Across it from 4,000 px away, 8,000 px in all, at 10° to 170°
        // from its length, at points along it from end to end.
        for cross_at in 0..8 {
            let angle = turn + (10.0 + 160.0 * cross_at as f32 / 7.0).to_radians();
            let direction = Vec2::new(angle.cos(), angle.sin());
            let through = at + along * (-28.0 + 8.0 * cross_at as f32);
            for shape in shapes {
                let cast = Cast {
                    start: through - direction * 4000.0,
                    shape,
                    delta: direction * 8000.0,
                    mask: LayerMask::ALL,
                    ignore: None,
                };
                let hit = cast.run(&world);
                let first = crossings(
                    Moving::of(shape),
                    wide(cast.start),
                    wide(cast.delta),
                    &exact,
                    0.0,
                )
                .iter()
                .map(|c| c.0)
                .fold(f64::INFINITY, f64::min);
                let hit = hit.unwrap_or_else(|| panic!("{cast:?} passed through"));
                assert_eq!(hit.obstacle, Obstacle::Collider(0), "{cast:?}");
                assert!(
                    (f64::from(hit.t) - first).abs() * 8000.0 < 0.01,
                    "{cast:?}: {hit:?}, not at t = {first}"
                );
            }
        }
        // A move along an axis across it, 4,000 px, unless it lies within
        // 10° of that axis: it stops against it.
        for axis in [Vec2::X, Vec2::Y] {
            if along.dot(axis).abs() > 10f32.to_radians().cos() {
                continue;
            }
            for shape in &shapes[1..] {
                let mover = Collider::solid(*shape);
                let start = at - axis * 2000.0;
                world.rebuild_turned([(0, start, 0.0, mover), (1, at, turn, sliver)]);
                let mut contacts = Vec::new();
                let end = move_and_slide(&world, 0, start, axis * 4000.0, &mut contacts);
                let moving = Moving::of(*shape);
                let normal = Vec2::new(-along.y, along.x);
                let side = |point: Vec2| (point - at).dot(normal).signum();
                assert_eq!(side(end), side(start), "{turn} {shape:?}: ended at {end:?}");
                let depth = depth(moving, wide(end), &exact);
                assert!(
                    depth <= f64::from(EPSILON) && depth > -f64::from(EPSILON),
                    "{turn} {shape:?}: {depth} px in, at {end:?}"
                );
                assert_eq!(
                    contacts,
                    [Contact {
                        obstacle: Obstacle::Collider(1),
                        normal: -axis
                    }],
                    "{turn} {shape:?}"
                );
            }
        }
    }
}

#[test]
fn each_edge_and_corner_of_a_polygon_gives_its_own_normal() {
    // An octagon of radius 10, turned a little, so that no edge lies along
    // an axis.
    let points: Vec<Vec2> = (0..8)
        .map(|index| Vec2::new(10.0, 0.0).rotate(index as f32 * TAU / 8.0))
        .collect();
    let octagon = Collider::solid(Shape::Polygon(
        ConvexPolygon::new(&points).expect("a regular octagon"),
    ));
    let at = Vec2::new(100.0, 60.0);
    let turn = 0.1;
    let mut world = CollisionWorld::new();
    world.rebuild_turned([(1, at, turn, octagon)]);
    let Exact::Polygon(corners) = Exact::of(&octagon, at, turn) else {
        unreachable!("an octagon")
    };
    let narrow = |p: P| Vec2::new(p.0 as f32, p.1 as f32);
    let normals: Vec<P> = (0..8)
        .map(|index| outward(corners[index], corners[(index + 1) % 8]).expect("an edge"))
        .collect();
    let cast = |start: Vec2, shape: Shape, delta: Vec2| {
        Cast {
            start,
            shape,
            delta,
            mask: LayerMask::ALL,
            ignore: None,
        }
        .run(&world)
        .expect("it meets the octagon")
    };

    // Straight at each edge, at three points along it: that edge's normal.
    for (edge, &normal) in normals.iter().enumerate() {
        let (from, to) = (corners[edge], corners[(edge + 1) % 8]);
        for along in [0.2, 0.5, 0.8] {
            let on = add(from, scale(sub(to, from), along));
            for shape in [
                Shape::Aabb { half: Vec2::ZERO },
                Shape::Circle { radius: 1.5 },
            ] {
                let start = narrow(add(on, scale(normal, 30.0)));
                let hit = cast(start, shape, narrow(scale(normal, -40.0)));
                assert!(
                    hit.normal.approx_eq(narrow(normal), 1e-5),
                    "{edge} {along}: {hit:?}"
                );
                assert!(
                    hit.point.approx_eq(narrow(on), 1e-4),
                    "{edge} {along}: {hit:?}"
                );
                assert_eq!(hit.edge, Some(edge), "{edge} {along}");
            }
        }
    }

    // A circle at each corner, a little to either side of straight out:
    // the corner's own normal, from the corner to the circle's center, and
    // of the two edges there, the one whose normal is nearer it.
    let mut edges = Vec::new();
    for (corner, &point) in corners.iter().enumerate() {
        let out = unit(sub(point, wide(at))).expect("a corner away from the center");
        for skew in [-0.05f64, 0.05] {
            let (sin, cos) = skew.sin_cos();
            let way = (out.0 * cos - out.1 * sin, out.0 * sin + out.1 * cos);
            let start = narrow(add(point, scale(way, 30.0)));
            let hit = cast(
                start,
                Shape::Circle { radius: 1.5 },
                narrow(scale(way, -40.0)),
            );
            assert!(
                hit.normal.approx_eq(narrow(way), 1e-4),
                "{corner} {skew}: {hit:?}"
            );
            assert!(
                hit.point.approx_eq(narrow(point), 1e-4),
                "{corner} {skew}: {hit:?}"
            );
            let before = (corner + 7) % 8;
            let expected = if dot(normals[before], way) > dot(normals[corner], way) {
                before
            } else {
                corner
            };
            assert_eq!(hit.edge, Some(expected), "{corner} {skew}");
            edges.push(expected == corner);
        }
    }
    // Each side of each corner gave the edge on that side.
    assert_eq!(edges.iter().filter(|&&starts| starts).count(), 8);

    // A box straight at the points farthest each way along the axes: its
    // side meets the point, and gives the side's normal.
    for side in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
        let farthest = (0..8)
            .max_by(|&a, &b| dot(corners[a], wide(side)).total_cmp(&dot(corners[b], wide(side))))
            .expect("eight corners");
        let point = narrow(corners[farthest]);
        let half = Vec2::splat(1.0);
        let hit = cast(point + side * 30.0, Shape::Aabb { half }, -side * 40.0);
        assert_eq!(hit.normal, side, "{side:?}");
        assert!(hit.point.approx_eq(point, 1e-4), "{side:?}: {hit:?}");
        assert!(
            hit.position.approx_eq(point + side * 1.0, 1e-4),
            "{side:?}: {hit:?}"
        );
        let before = (farthest + 7) % 8;
        let expected = if dot(normals[before], wide(side)) > dot(normals[farthest], wide(side)) {
            before
        } else {
            farthest
        };
        assert_eq!(hit.edge, Some(expected), "{side:?}");
    }
}

#[test]
fn a_cast_or_move_that_starts_inside_a_polygon_leaves_toward_the_nearer_side() {
    let mut world = CollisionWorld::new();
    world.rebuild([(1, Vec2::new(20.0, 0.0), triangle())]);
    // At (19, 3), 1 px left of its middle: along y = 3 the triangle runs
    // from x = 16.5 to 23.5, and up x = 19, from y = -2 to 4.
    let start = Vec2::new(19.0, 3.0);
    let shapes = [
        Shape::Aabb { half: Vec2::ZERO },
        Shape::Aabb {
            half: Vec2::splat(0.5),
        },
        Shape::Circle { radius: 0.5 },
    ];
    for shape in shapes {
        let run = |delta: Vec2| {
            Cast {
                start,
                shape,
                delta,
                mask: LayerMask::ALL,
                ignore: None,
            }
            .run(&world)
        };
        // Toward the farther side, it stops at once; toward the nearer,
        // it leaves.
        for (deeper, leaving) in [
            (Vec2::new(11.0, 0.0), Vec2::new(-11.0, 0.0)),
            (Vec2::new(0.0, -20.0), Vec2::new(0.0, 20.0)),
        ] {
            let hit = run(deeper).expect("going deeper");
            assert_eq!(hit.obstacle, Obstacle::Collider(0));
            assert_eq!(hit.t, 0.0);
            assert_eq!(hit.position, start);
            assert_eq!(hit.normal, -deeper.normalize_or_zero());
            assert_eq!(hit.point, start);
            assert_eq!(hit.edge, None);
            assert_eq!(run(leaving), None, "{shape:?} {leaving:?}");
        }
    }
    // A box moved from there: it stays toward the farther side, and leaves
    // toward the nearer.
    let mover = Collider::solid(Shape::Aabb {
        half: Vec2::splat(0.5),
    });
    world.rebuild([(1, start, mover), (2, Vec2::new(20.0, 0.0), triangle())]);
    let mut contacts = Vec::new();
    let end = move_and_slide(&world, 0, start, Vec2::new(11.0, 0.0), &mut contacts);
    assert_eq!(end, start);
    assert_eq!(
        contacts,
        [Contact {
            obstacle: Obstacle::Collider(1),
            normal: Vec2::new(-1.0, 0.0)
        }]
    );
    let end = move_and_slide(&world, 0, start, Vec2::new(-11.0, 0.0), &mut contacts);
    assert_eq!(end, Vec2::new(8.0, 3.0));
    assert_eq!(contacts, []);
}

#[test]
fn a_cast_that_only_grazes_a_polygon_passes() {
    let mut world = CollisionWorld::new();
    world.rebuild([(1, Vec2::new(20.0, 0.0), triangle())]);
    let across = |start: Vec2, shape: Shape| {
        Cast {
            start,
            shape,
            delta: Vec2::new(40.0, 0.0),
            mask: LayerMask::ALL,
            ignore: None,
        }
        .run(&world)
    };
    let point = Shape::Aabb { half: Vec2::ZERO };
    // Along the bottom, at y = 4, or within EPSILON inside it.
    for y in [4.0, 3.995] {
        assert_eq!(across(Vec2::new(0.0, y), point), None, "{y}");
    }
    assert!(across(Vec2::new(0.0, 3.98), point).is_some());
    // Over the apex, at y = -4, by its box's top: within EPSILON below it.
    assert_eq!(across(Vec2::new(0.0, -3.995), point), None);
    assert!(across(Vec2::new(0.0, -3.98), point).is_some());
    let half = Shape::Aabb { half: Vec2::ONE };
    assert_eq!(across(Vec2::new(0.0, -4.995), half), None);
    assert!(across(Vec2::new(0.0, -4.98), half).is_some());
    // A circle over the apex: within EPSILON inside its round corner.
    let circle = Shape::Circle { radius: 1.0 };
    assert_eq!(across(Vec2::new(0.0, -4.995), circle), None);
    let hit = across(Vec2::new(0.0, -4.98), circle).expect("in by 0.02 px");
    assert_eq!(hit.edge, Some(2));
    assert!(hit.point.approx_eq(Vec2::new(20.0, -4.0), 1e-4), "{hit:?}");
}
