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

//! Steering (roadmap M15.6, ADR-0126): behaviors that each give the
//! velocity an agent wants, and avoidance, which turns that velocity to
//! keep the agent clear of its neighbors and of danger zones.
//!
//! - The behaviors, [`seek`], [`flee`], [`arrive`], [`orbit`],
//!   [`follow_path`] and [`pursue`], are pure functions of positions and
//!   velocities. [`intercept_point`] leads a moving target, as autofire
//!   leads its shots.
//! - [`avoid`] tries [`DIRECTIONS`] directions round the desired one, at
//!   the desired speed, and scores each by how far it turns from the
//!   desired velocity and from the agent's velocity now, by which way it
//!   turns, and by how soon it would meet a [`Neighbor`] or a [`Danger`];
//!   then it narrows a turn away from a meeting to the smallest that still
//!   meets nothing. [`neighbors`] finds the neighbors, at most
//!   [`MAX_NEIGHBORS`], with a `circle` query.
//!
//! Each function uses `+`, `-`, `*`, `/`, `sqrt` and comparisons alone,
//! and turns by constants, so it gives the same bits on every system, as a
//! replay needs (ADR-0025, ADR-0106).

use nadir_core::Vec2;

use crate::{ColliderKind, CollisionWorld, LayerMask, Shape};

/// How many directions [`avoid`] tries: a sixteenth of a turn apart.
pub const DIRECTIONS: usize = 16;

/// The most neighbors [`avoid`] heeds, and [`neighbors`] gives, which
/// bounds an agent's cost.
pub const MAX_NEIGHBORS: usize = 8;

/// How far ahead an [`Agent`] looks by default: 1, a second when its
/// velocities are in pixels a second, as the facade's are.
pub const DEFAULT_HORIZON: f32 = 1.0;

/// How much turning away from the agent's velocity now counts, beside
/// turning away from the desired velocity: enough to keep an agent on the
/// side it chose, too little to keep it from turning back once the way is
/// clear.
const CHANGE: f32 = 0.5;

/// How much a meeting now counts beside turning: more than turning right
/// round, which costs 2 in all, so that an agent turns away from a meeting
/// now, but turns only a little from one near its horizon.
const AVOIDANCE: f32 = 4.0;

/// What a turn counterclockwise costs beside one clockwise: a convention
/// to keep right, so that two agents that see each other alike turn to
/// opposite sides of the world and pass, rather than both one way, which
/// could leave them running side by side, each in the other's way.
const KEEP_RIGHT: f32 = 0.15;

/// How many times [`avoid`] halves a turn away from a meeting, to find the
/// smallest that meets nothing: to within 22.5° / 64, about 0.35°.
const NARROW: u32 = 6;

/// `cos(π/8)` and `sin(π/8)`, as `f32`s.
const C: f32 = 0.923_879_5;
const S: f32 = 0.382_683_43;
/// `cos(π/4)`, which is `sin(π/4)`.
const H: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// The cosine and sine of each turn [`avoid`] tries, in the order it tries
/// them: 0, then 1, -1, 2, -2, … 7, -7 and 8 sixteenths of a turn, positive
/// clockwise on screen. Of two candidates that score alike, the first
/// tried wins: the smaller turn, and of two as small the clockwise.
const TURNS: [(f32, f32); DIRECTIONS] = [
    (1.0, 0.0),
    (C, S),
    (C, -S),
    (H, H),
    (H, -H),
    (S, C),
    (S, -C),
    (0.0, 1.0),
    (0.0, -1.0),
    (-S, C),
    (-S, -C),
    (-H, H),
    (-H, -H),
    (-C, S),
    (-C, -S),
    (-1.0, 0.0),
];

/// How many sixteenths of a turn each of [`TURNS`] is, for the tests.
#[cfg(test)]
const STEPS: [i32; DIRECTIONS] = [0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6, -6, 7, -7, 8];

/// `vector` turned by the angle whose cosine and sine are `cos` and `sin`,
/// as [`Vec2::rotate`] turns it.
fn turn(vector: Vec2, (cos, sin): (f32, f32)) -> Vec2 {
    Vec2::new(
        vector.x * cos - vector.y * sin,
        vector.x * sin + vector.y * cos,
    )
}

/// `offset`'s direction at `speed`, or zero if it has none or `speed` is
/// not finite.
fn toward(offset: Vec2, speed: f32) -> Vec2 {
    if speed.is_finite() {
        offset.normalize_or_zero() * speed
    } else {
        Vec2::ZERO
    }
}

/// The velocity that heads from `position` straight for `target` at
/// `speed`; zero at the target.
///
/// ```
/// use nadir_collision::seek;
/// use nadir_core::Vec2;
///
/// let velocity = seek(Vec2::ZERO, Vec2::new(30.0, 40.0), 100.0);
/// assert!(velocity.approx_eq(Vec2::new(60.0, 80.0), 1e-4));
/// ```
pub fn seek(position: Vec2, target: Vec2, speed: f32) -> Vec2 {
    toward(target - position, speed)
}

/// The velocity that heads from `position` straight away from `threat` at
/// `speed`; zero at the threat, which gives no way away.
pub fn flee(position: Vec2, threat: Vec2, speed: f32) -> Vec2 {
    toward(position - threat, speed)
}

/// How [`arrive`] comes to a stop: where it starts to slow, and how near
/// is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrival {
    /// Within this distance of the target, in pixels, it slows in step
    /// with the distance left. Make it at least as long as one tick's
    /// travel at the speed, so that it never passes the target.
    pub slowing: f32,
    /// Within this distance of the target, in pixels, it has arrived and
    /// stands still.
    pub tolerance: f32,
}

impl Arrival {
    /// Slowing within `slowing` pixels of the target, and standing still
    /// within `tolerance`.
    pub const fn new(slowing: f32, tolerance: f32) -> Self {
        Self { slowing, tolerance }
    }
}

/// The velocity that heads from `position` for `target` at `speed`, and
/// slows to a stop there: within [`Arrival::slowing`] of it, at a speed in
/// step with the distance left, and within [`Arrival::tolerance`], zero.
///
/// Inside the slowing radius, each tick goes `speed × dt / slowing` of the
/// way left, where `dt` is the tick's length, so the agent never passes
/// the target while the slowing radius is at least one tick's travel at
/// `speed`, and comes within the tolerance in a number of ticks that grows
/// with the logarithm of the distance.
///
/// ```
/// use nadir_collision::{Arrival, arrive};
/// use nadir_core::Vec2;
///
/// let arrival = Arrival::new(50.0, 0.5);
/// let target = Vec2::new(100.0, 0.0);
/// // Far off, at full speed; half way into the slowing radius, at half.
/// assert_eq!(arrive(Vec2::ZERO, target, 120.0, arrival), Vec2::new(120.0, 0.0));
/// assert_eq!(arrive(Vec2::new(75.0, 0.0), target, 120.0, arrival), Vec2::new(60.0, 0.0));
/// // There.
/// assert_eq!(arrive(Vec2::new(99.75, 0.0), target, 120.0, arrival), Vec2::ZERO);
/// ```
pub fn arrive(position: Vec2, target: Vec2, speed: f32, arrival: Arrival) -> Vec2 {
    let offset = target - position;
    let distance = offset.length();
    // A distance or a tolerance that is not a number fails the comparison,
    // and stands still.
    let far = distance > arrival.tolerance;
    if !far || !distance.is_finite() || !speed.is_finite() {
        return Vec2::ZERO;
    }
    let direction = offset / distance;
    if distance < arrival.slowing {
        direction * (speed * (distance / arrival.slowing))
    } else {
        direction * speed
    }
}

/// Which way round [`orbit`] goes, as seen on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Turn {
    /// Clockwise on screen.
    #[default]
    Clockwise,
    /// Counterclockwise on screen.
    Counterclockwise,
}

/// The velocity that circles `center` at `radius` pixels, at `speed`, the
/// way `turn` says. On the ring it goes along it; off it, it also heads
/// for it, in step with how far off it is as a share of `radius`, at most
/// as much as it goes along: from far outside, it spirals in at 45°. At
/// the center, it heads out along +X.
///
/// ```
/// use nadir_collision::{Turn, orbit};
/// use nadir_core::Vec2;
///
/// // On the ring, right of the center: clockwise on screen is down.
/// let velocity = orbit(Vec2::new(50.0, 0.0), Vec2::ZERO, 50.0, 10.0, Turn::Clockwise);
/// assert_eq!(velocity, Vec2::new(0.0, 10.0));
/// ```
pub fn orbit(position: Vec2, center: Vec2, radius: f32, speed: f32, turn: Turn) -> Vec2 {
    let offset = position - center;
    let distance = offset.length();
    let outward = if distance > 0.0 && distance.is_finite() {
        offset / distance
    } else {
        Vec2::X
    };
    let along = match turn {
        Turn::Clockwise => outward.perp(),
        Turn::Counterclockwise => -outward.perp(),
    };
    let off = if radius > 0.0 {
        ((radius - distance) / radius).clamp(-1.0, 1.0)
    } else {
        -1.0
    };
    toward(along + outward * off, speed)
}

/// The velocity that follows `path` from `position` at `speed`, heading
/// for its points in turn and arriving at its last as [`arrive`] does with
/// `arrival`. `next` is the index of the point it heads for: start it at
/// 0 with a new path, such as one from [`PathQueue`](crate::PathQueue),
/// and keep it between calls.
///
/// A point before the last is passed, and `next` moves on, once `position`
/// is within the arrival's tolerance of it, or has crossed the line
/// through it square to the leg that leads there (for the first point, to
/// the leg that leaves it), so an agent pushed aside never turns back for
/// a point. An empty path gives zero.
///
/// ```
/// use nadir_collision::{Arrival, follow_path};
/// use nadir_core::Vec2;
///
/// let path = [Vec2::ZERO, Vec2::new(100.0, 0.0), Vec2::new(100.0, 100.0)];
/// let arrival = Arrival::new(20.0, 0.5);
/// let mut next = 0;
/// // Past the corner's line, so on to the last point, straight down.
/// let velocity = follow_path(Vec2::new(100.5, 3.0), &path, &mut next, 50.0, arrival);
/// assert_eq!(next, 2);
/// assert!(velocity.approx_eq(Vec2::new(-0.258, 49.999), 1e-3));
/// ```
pub fn follow_path(
    position: Vec2,
    path: &[Vec2],
    next: &mut usize,
    speed: f32,
    arrival: Arrival,
) -> Vec2 {
    let Some(last) = path.len().checked_sub(1) else {
        return Vec2::ZERO;
    };
    *next = (*next).min(last);
    while *next < last {
        let point = path[*next];
        let leg = match next.checked_sub(1) {
            Some(before) => point - path[before],
            None => path[1] - point,
        };
        let crossed = (position - point).dot(leg) >= 0.0;
        let near = position.distance(point) <= arrival.tolerance;
        if !crossed && !near {
            break;
        }
        *next += 1;
    }
    if *next == last {
        arrive(position, path[last], speed, arrival)
    } else {
        seek(position, path[*next], speed)
    }
}

/// Where a shot or a ship from `from` at `speed` meets a target at
/// `target_position` that keeps moving at `target_velocity`: the target's
/// place at the earliest time `t`, not before now, when it is `speed × t`
/// from `from`. `None` if it can never be caught: it is as fast or faster
/// and not closing, or the numbers are not finite.
///
/// ```
/// use nadir_collision::intercept_point;
/// use nadir_core::Vec2;
///
/// // A target 300 px right going down at 40 px/s, and a shot at 50 px/s:
/// // they meet after 10 s.
/// let point = intercept_point(
///     Vec2::ZERO,
///     50.0,
///     Vec2::new(300.0, 0.0),
///     Vec2::new(0.0, 40.0),
/// );
/// assert_eq!(point, Some(Vec2::new(300.0, 400.0)));
/// // A target going away faster is never caught.
/// let away = intercept_point(Vec2::ZERO, 50.0, Vec2::new(300.0, 0.0), Vec2::new(60.0, 0.0));
/// assert_eq!(away, None);
/// ```
pub fn intercept_point(
    from: Vec2,
    speed: f32,
    target_position: Vec2,
    target_velocity: Vec2,
) -> Option<Vec2> {
    let offset = target_position - from;
    // |offset + velocity × t| = speed × t, squared:
    // a t² + 2 b t + c = 0.
    let a = target_velocity.length_squared() - speed * speed;
    let b = offset.dot(target_velocity);
    let c = offset.length_squared();
    if c == 0.0 {
        return Some(target_position);
    }
    let t = if a == 0.0 {
        // As fast as the target: caught only if it is closing.
        if b < 0.0 {
            -c / (2.0 * b)
        } else {
            return None;
        }
    } else {
        let disc = b * b - a * c;
        if disc.is_nan() || disc < 0.0 {
            return None;
        }
        // The two times are q / a and c / q: the form that loses no
        // precision when one is much smaller than the other. `q` is not 0,
        // as `c` is not.
        let root = disc.sqrt();
        let q = if b >= 0.0 { -(b + root) } else { root - b };
        let (first, second) = (q / a, c / q);
        match (first > 0.0, second > 0.0) {
            (true, true) => first.min(second),
            (true, false) => first,
            (false, true) => second,
            (false, false) => return None,
        }
    };
    let point = target_position + target_velocity * t;
    (t.is_finite() && point.x.is_finite() && point.y.is_finite()).then_some(point)
}

/// The velocity that chases a target at `target_position` moving at
/// `target_velocity`, from `position` at `speed`: it heads for the
/// [`intercept_point`], or for where the target is if it can never catch
/// it.
pub fn pursue(position: Vec2, speed: f32, target_position: Vec2, target_velocity: Vec2) -> Vec2 {
    let aim = intercept_point(position, speed, target_position, target_velocity)
        .unwrap_or(target_position);
    seek(position, aim, speed)
}

/// The one that steers, for [`avoid`] and [`neighbors`]: a circle that
/// moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Agent {
    /// Its center, in pixels.
    pub position: Vec2,
    /// Its velocity now, the last tick's: [`avoid`] would rather not turn
    /// far from it, which keeps the agent on the side it chose.
    pub velocity: Vec2,
    /// How far from its center it keeps others off, in pixels: its size,
    /// and any room it wants to spare.
    pub radius: f32,
    /// How far ahead it looks, in the unit of time of its velocities: a
    /// meeting later than this does not count.
    pub horizon: f32,
    /// The layers of the colliders that [`neighbors`] finds for it, and of
    /// the dangers it heeds.
    pub mask: LayerMask,
}

impl Agent {
    /// An agent at `position` that keeps others `radius` pixels from it,
    /// standing still, looking [`DEFAULT_HORIZON`] ahead, and heeding every
    /// layer.
    pub fn new(position: Vec2, radius: f32) -> Self {
        Self {
            position,
            velocity: Vec2::ZERO,
            radius,
            horizon: DEFAULT_HORIZON,
            mask: LayerMask::ALL,
        }
    }
}

/// Something near an [`Agent`] that it keeps clear of: a circle that
/// moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neighbor {
    /// Its center, in pixels.
    pub position: Vec2,
    /// The velocity it is expected to keep: for a neighbor that steers
    /// too, the velocity it wants this tick (its desired one), not the one
    /// it last chose, so that neither of two agents reacts to the other's
    /// dodges (ADR-0126); for anything else, its velocity now.
    pub velocity: Vec2,
    /// Its size, in pixels.
    pub radius: f32,
}

impl Neighbor {
    /// Collider `index` of `world` as a neighbor moving at `velocity`: its
    /// shape's center, and the radius of the circle round it that holds it
    /// (a box's half diagonal).
    ///
    /// # Panics
    ///
    /// If there is no collider `index`.
    pub fn of(world: &CollisionWorld, index: u32, velocity: Vec2) -> Self {
        let collider = world.collider(index);
        Self {
            position: collider.center(world.position(index)),
            velocity,
            radius: bounding_radius(collider.shape),
        }
    }
}

/// A place an agent keeps out of, which a game marks: a circle that moves,
/// such as the blast of a mine or the path of a slow shot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Danger {
    /// Its center, in pixels.
    pub center: Vec2,
    /// Its size, in pixels.
    pub radius: f32,
    /// How fast it moves, in the agents' units.
    pub velocity: Vec2,
    /// How much it counts: 1 counts as much as meeting a neighbor, 2 twice
    /// as much. One of 0 or less, or that is not a number, does not count.
    pub weight: f32,
    /// What it is: an agent heeds it if this has a layer of the agent's
    /// mask.
    pub layer: LayerMask,
}

impl Danger {
    /// A danger zone at rest, of `radius` pixels round `center`, of
    /// `weight`, on every layer.
    pub fn new(center: Vec2, radius: f32, weight: f32) -> Self {
        Self {
            center,
            radius,
            velocity: Vec2::ZERO,
            weight,
            layer: LayerMask::ALL,
        }
    }
}

/// The radius of the circle round a shape's center that holds it.
fn bounding_radius(shape: Shape) -> f32 {
    match shape {
        Shape::Aabb { half } => half.length(),
        Shape::Circle { radius } => radius,
        Shape::Polygon(polygon) => polygon.radius(),
    }
}

/// Fills `out` with the neighbors `agent` could meet: the indices of at
/// most [`MAX_NEIGHBORS`] solid colliders on a layer of its mask, other
/// than `ignore` and the colliders with its id (the agent's own), that a
/// [`circle`](CollisionWorld::circle) query finds within its radius plus
/// twice as far as it goes in its horizon at the faster of `desired` and
/// its velocity. They come nearest first, by the gap from its position to
/// the circle round each, as [`Neighbor::of`] gives it; of two as near,
/// the lower index first. Triggers are not neighbors.
///
/// The reach covers a neighbor coming head on as fast as the agent goes;
/// a faster one is found later. If the reach is not finite, it finds
/// none. `out`'s memory is kept: once it has grown to hold a query's
/// colliders, it allocates nothing.
pub fn neighbors(
    world: &CollisionWorld,
    agent: &Agent,
    desired: Vec2,
    ignore: Option<u32>,
    out: &mut Vec<u32>,
) {
    let speed = desired.length().max(agent.velocity.length());
    let reach = agent.radius + 2.0 * speed * agent.horizon;
    if !reach.is_finite() {
        out.clear();
        return;
    }
    world.circle(agent.position, reach, agent.mask, out);
    let own = world.ignored(ignore);
    // The nearest, kept in order as each is met: each gap is worked out
    // once.
    let mut nearest = [(0.0_f32, 0_u32); MAX_NEIGHBORS];
    let mut kept = 0;
    for &index in out.iter() {
        if world.collider(index).kind != ColliderKind::Solid || Some(world.id(index)) == own {
            continue;
        }
        let neighbor = Neighbor::of(world, index, Vec2::ZERO);
        let gap = neighbor.position.distance(agent.position) - neighbor.radius;
        let nearer = |&(other, at): &(f32, u32)| gap.total_cmp(&other).then(index.cmp(&at)).is_lt();
        let Some(place) = nearest[..kept]
            .iter()
            .position(nearer)
            .or((kept < MAX_NEIGHBORS).then_some(kept))
        else {
            continue;
        };
        kept = (kept + 1).min(MAX_NEIGHBORS);
        nearest.copy_within(place..kept - 1, place + 1);
        nearest[place] = (gap, index);
    }
    out.clear();
    out.extend(nearest[..kept].iter().map(|&(_, index)| index));
}

/// How long until two circles whose centers are `apart` and whose radii
/// add up to `reach` first touch, as the first closes on the second at
/// `closing`: 0 if they overlap and close, and infinity if they never
/// meet, or overlap and part.
fn meeting(apart: Vec2, closing: Vec2, reach: f32) -> f32 {
    let c = apart.length_squared() - reach * reach;
    let b = apart.dot(closing);
    if c <= 0.0 {
        return if b > 0.0 { 0.0 } else { f32::INFINITY };
    }
    if b.is_nan() || b <= 0.0 {
        return f32::INFINITY;
    }
    let disc = b * b - closing.length_squared() * c;
    if disc.is_nan() || disc < 0.0 {
        return f32::INFINITY;
    }
    // The earlier root, `(b - √disc) / a`, in the form that loses no
    // precision when `b` and `√disc` are close: `b + √disc` is above 0.
    c / (b + disc.sqrt())
}

/// How urgent a meeting `time` away is for an agent that looks `horizon`
/// ahead: 1 now, falling to 0 at the horizon, and 0 after it.
fn urgency(time: f32, horizon: f32) -> f32 {
    if time < horizon {
        1.0 - time / horizon
    } else {
        0.0
    }
}

/// The velocity, of the speed of `desired`, that best keeps `agent` clear
/// of `neighbors` and `dangers`: `desired` itself if nothing is in its way
/// within its horizon.
///
/// It tries [`DIRECTIONS`] velocities: `desired`, then turned by 1, -1, 2,
/// -2, … 7, -7 and 8 sixteenths of a turn, positive clockwise on screen.
/// Each scores `|v - desired| / speed + 0.5 × |v - velocity| / speed`, plus
/// 0.15 if it turns counterclockwise, plus `4 × (urgency + Σ weight ×
/// urgency of each danger)`; the lowest wins, the first tried of equal
/// scores:
///
/// - A meeting `t` from now, within the agent's horizon, has an urgency of
///   `1 - t / horizon`. A meeting is when the agent's circle and the
///   neighbor's or the danger's first touch, each moving on at its
///   velocity; one that already overlaps meets now if they close, and
///   never if they part.
/// - Against the first [`MAX_NEIGHBORS`] of `neighbors`, the urgency is
///   the earliest meeting's. The dangers count each by its weight, those on
///   a layer of the agent's mask whose weight is above 0.
/// - The second term keeps an agent on the side it chose while it passes;
///   the third, a convention to keep right, makes two agents that see
///   each other alike turn to opposite sides of the world (ADR-0126).
///
/// If the winner turns away from a meeting (it meets nothing, and the
/// direction a sixteenth of a turn nearer the desired one meets
/// something), the turn is halved toward the desired direction 6 times,
/// keeping the smallest that still meets nothing: the agent skirts what is
/// in its way rather than swinging a sixteenth of a turn wide of it and
/// back.
///
/// Free of meetings, `desired` always wins. It gives zero for a `desired`
/// of zero or that is not finite, and `desired` when no score is a number.
/// It tries only directions at the desired speed: it never slows to let
/// another by, and in a crowd where every direction meets someone, the
/// least urgent wins.
///
/// ```
/// use nadir_collision::{Agent, Neighbor, avoid};
/// use nadir_core::Vec2;
///
/// // Two ships of 8 px head on, 60 px apart, at 100 px/s.
/// let mut left = Agent::new(Vec2::ZERO, 8.0);
/// left.velocity = Vec2::new(100.0, 0.0);
/// let right = Neighbor {
///     position: Vec2::new(60.0, 0.0),
///     velocity: Vec2::new(-100.0, 0.0),
///     radius: 8.0,
/// };
/// let chosen = avoid(&left, left.velocity, &[right], &[]);
/// // It keeps right: clockwise, down the screen, at its speed.
/// assert!(chosen.y > 10.0);
/// assert!((chosen.length() - 100.0).abs() < 1e-3);
/// // With the way clear, it goes as it wants.
/// assert_eq!(avoid(&left, left.velocity, &[], &[]), left.velocity);
/// ```
pub fn avoid(agent: &Agent, desired: Vec2, neighbors: &[Neighbor], dangers: &[Danger]) -> Vec2 {
    let speed = desired.length();
    if !(speed > 0.0 && speed.is_finite()) {
        return Vec2::ZERO;
    }
    let neighbors = &neighbors[..neighbors.len().min(MAX_NEIGHBORS)];
    let threat = |v: Vec2| threat(agent, v, speed, neighbors, dangers);
    let score = |v: Vec2, threat: f32| {
        let turned = (v - desired).length() + CHANGE * (v - agent.velocity).length();
        let side = if desired.perp_dot(v) < 0.0 {
            KEEP_RIGHT
        } else {
            0.0
        };
        turned / speed + side + AVOIDANCE * threat
    };
    // Free of meetings, `desired` scores lowest of all, as turning to `v`
    // costs `|v - desired|`, more than the change from the velocity now
    // can save (`|desired - velocity| ≤ |v - desired| + |v - velocity|`),
    // and wins ties as the first tried: the others need no trying.
    if threat(desired) == 0.0 {
        return desired;
    }

    let mut best = (0, desired, f32::INFINITY);
    let mut threats = [0.0_f32; DIRECTIONS];
    for (index, &cos_sin) in TURNS.iter().enumerate() {
        let v = turn(desired, cos_sin);
        threats[index] = threat(v);
        let score = score(v, threats[index]);
        if score < best.2 {
            best = (index, v, score);
        }
    }
    let (index, chosen, lowest) = best;
    // The direction a sixteenth of a turn nearer the desired one: `TURNS`
    // holds the turns of each size side by side.
    let inner = index.saturating_sub(2);
    if index == 0 || threats[index] != 0.0 || threats[inner] == 0.0 {
        return chosen;
    }
    let (mut meets, mut clear) = (turn(desired, TURNS[inner]), chosen);
    for _ in 0..NARROW {
        let middle = toward(meets + clear, speed);
        if threat(middle) == 0.0 {
            clear = middle;
        } else {
            meets = middle;
        }
    }
    if score(clear, 0.0) <= lowest {
        clear
    } else {
        chosen
    }
}

/// How much velocity `v` of `agent`, whose desired speed is `speed`, is
/// threatened: the urgency of its earliest meeting with one of
/// `neighbors`, and each danger's urgency by its weight.
fn threat(agent: &Agent, v: Vec2, speed: f32, neighbors: &[Neighbor], dangers: &[Danger]) -> f32 {
    let horizon = agent.horizon;
    let mut threat = 0.0_f32;
    for neighbor in neighbors {
        let apart = neighbor.position - agent.position;
        let time = meeting(apart, v - neighbor.velocity, agent.radius + neighbor.radius);
        threat = threat.max(urgency(time, horizon));
    }
    for danger in dangers {
        let weighs = danger.weight > 0.0;
        if !danger.layer.intersects(agent.mask) || !weighs {
            continue;
        }
        let apart = danger.center - agent.position;
        let reach = agent.radius + danger.radius;
        // Too far to meet within the horizon: the two close at most at the
        // agent's speed plus the danger's.
        if apart.length() - reach > (speed + danger.velocity.length()) * horizon {
            continue;
        }
        let time = meeting(apart, v - danger.velocity, reach);
        threat += danger.weight * urgency(time, horizon);
    }
    threat
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_turns_are_sixteenths_of_a_turn_as_rotate_turns() {
        for (&step, &cos_sin) in STEPS.iter().zip(&TURNS) {
            // Within an f32 step (6e-8 near 1) of the exact values.
            let exact = f64::from(step) * std::f64::consts::PI / 8.0;
            let (sin, cos) = exact.sin_cos();
            assert!((cos - f64::from(cos_sin.0)).abs() <= 6e-8, "{step}: {cos}");
            assert!((sin - f64::from(cos_sin.1)).abs() <= 6e-8, "{step}: {sin}");
            let angle = step as f32 * std::f32::consts::TAU / 16.0;
            let turned = turn(Vec2::new(3.0, -2.0), cos_sin);
            assert!(turned.approx_eq(Vec2::new(3.0, -2.0).rotate(angle), 1e-5));
        }
        // Each sixteenth once, the smaller turns first, clockwise first.
        let mut seen = STEPS.map(|step| step.rem_euclid(16));
        seen.sort_unstable();
        assert_eq!(seen, std::array::from_fn(|index| index as i32));
        for pair in STEPS.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            assert!(a.abs() < b.abs() || (a.abs() == b.abs() && a > 0 && b < 0));
        }
    }

    #[test]
    fn the_first_turn_leaves_a_vector_as_it_is() {
        let vector = Vec2::new(-12.5, 0.3);
        assert_eq!(turn(vector, TURNS[0]), vector);
    }

    #[test]
    fn meetings_come_when_the_circles_first_touch() {
        // 10 apart, radii adding to 4, closing at 2: they touch after 3.
        assert_eq!(meeting(Vec2::new(10.0, 0.0), Vec2::new(2.0, 0.0), 4.0), 3.0);
        // Parting, or passing wide: never.
        let never = f32::INFINITY;
        assert_eq!(
            meeting(Vec2::new(10.0, 0.0), Vec2::new(-2.0, 0.0), 4.0),
            never
        );
        assert_eq!(
            meeting(Vec2::new(10.0, 0.0), Vec2::new(2.0, 2.0), 4.0),
            never
        );
        assert_eq!(meeting(Vec2::new(10.0, 0.0), Vec2::ZERO, 4.0), never);
        // Overlapping: now if closing, never if parting or still.
        assert_eq!(meeting(Vec2::new(3.0, 0.0), Vec2::new(1.0, 0.0), 4.0), 0.0);
        assert_eq!(
            meeting(Vec2::new(3.0, 0.0), Vec2::new(-1.0, 0.0), 4.0),
            never
        );
        assert_eq!(meeting(Vec2::new(3.0, 0.0), Vec2::ZERO, 4.0), never);
        // Touching and closing: now.
        assert_eq!(meeting(Vec2::new(4.0, 0.0), Vec2::new(1.0, 0.0), 4.0), 0.0);
        // Grazing: when the closest approach is the reach.
        let graze = meeting(Vec2::new(10.0, 4.0), Vec2::new(1.0, 0.0), 4.0);
        assert!((graze - 10.0).abs() < 1e-3, "{graze}");
        // Numbers that are not finite never meet, and give no NaN.
        assert_eq!(meeting(Vec2::new(f32::NAN, 0.0), Vec2::X, 4.0), never);
        assert_eq!(
            meeting(Vec2::new(10.0, 0.0), Vec2::new(f32::INFINITY, 0.0), 4.0),
            never
        );
    }

    #[test]
    fn urgency_falls_from_one_now_to_nothing_at_the_horizon() {
        assert_eq!(urgency(0.0, 2.0), 1.0);
        assert_eq!(urgency(0.5, 2.0), 0.75);
        assert_eq!(urgency(2.0, 2.0), 0.0);
        assert_eq!(urgency(f32::INFINITY, 2.0), 0.0);
        assert_eq!(urgency(0.0, 0.0), 0.0);
    }

    #[test]
    fn a_box_s_bounding_radius_is_its_half_diagonal() {
        let half = Vec2::new(3.0, 4.0);
        assert_eq!(bounding_radius(Shape::Aabb { half }), 5.0);
        assert_eq!(bounding_radius(Shape::Circle { radius: 7.0 }), 7.0);
        let points = [
            Vec2::new(-2.0, -2.0),
            Vec2::new(6.0, 0.0),
            Vec2::new(-2.0, 2.0),
        ];
        let polygon = crate::ConvexPolygon::new(&points).expect("a triangle");
        let radius = bounding_radius(Shape::Polygon(polygon));
        assert!((6.0..6.1).contains(&radius), "{radius}");
    }
}
