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

//! Steering (roadmap M15.6, ADR-0126): agents driven tick by tick that
//! pass head on and cross without overlapping, checked between ticks too,
//! and that keep clear of colliders that do not steer and of danger zones;
//! arrive, orbit, follow_path and pursue; intercept points against an
//! `f64` oracle; neighbors against a search of every collider; and a crowd
//! whose every bit is pinned, the same on every system.

use nadir_collision::{
    Agent, Arrival, Collider, ColliderKind, CollisionWorld, ConvexPolygon, DEFAULT_HORIZON, Danger,
    LayerMask, MAX_NEIGHBORS, Neighbor, Shape, Turn, arrive, avoid, flee, follow_path,
    intercept_point, neighbors, orbit, pursue, seek,
};
use nadir_core::{Pcg32, Vec2};

/// A tick of 60 a second, in seconds.
const DT: f32 = 1.0 / 60.0;

/// How far two circles may overlap and still count as apart: the rounding
/// of positions a few hundred pixels from the origin is about 3e-5 px.
const SLACK: f32 = 1e-3;

/// The most times an agent of a pair changes direction by more than about
/// 11.5° (a cosine under 0.98): 7 when the tests were written. More means
/// it dithers between directions.
const MOST_TURNS: u32 = 10;

/// The closest two circles come within a tick, as the second moves from
/// `from` to `to` relative to the first, in a straight line.
fn closest(from: Vec2, to: Vec2) -> f32 {
    let along = to - from;
    let length = along.length_squared();
    let share = if length > 0.0 {
        (-from.dot(along) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (from + along * share).length()
}

/// Agents that steer for goals, each predicting the others by the
/// velocities they want, as the facade does, among obstacles that do not
/// steer.
struct Walkers {
    position: Vec<Vec2>,
    velocity: Vec<Vec2>,
    goal: Vec<Vec2>,
    radius: Vec<f32>,
    speed: Vec<f32>,
    horizon: f32,
    others: Vec<Neighbor>,
}

/// How a run of [`Walkers`] went.
#[derive(Debug)]
struct Run {
    /// The least room left between two circles, or between an agent and
    /// an obstacle, across every tick: below 0 is an overlap.
    room: f32,
    /// The most times one agent changed direction by more than ~11.5°.
    turns: u32,
    /// Whether every agent ended within its arrival's tolerance.
    arrived: bool,
}

impl Walkers {
    fn new(horizon: f32) -> Self {
        Self {
            position: Vec::new(),
            velocity: Vec::new(),
            goal: Vec::new(),
            radius: Vec::new(),
            speed: Vec::new(),
            horizon,
            others: Vec::new(),
        }
    }

    fn add(&mut self, from: Vec2, goal: Vec2, radius: f32, speed: f32) {
        self.position.push(from);
        self.velocity.push(Vec2::ZERO);
        self.goal.push(goal);
        self.radius.push(radius);
        self.speed.push(speed);
    }

    fn arrival(&self, index: usize) -> Arrival {
        Arrival::new(self.speed[index] * DT * 4.0, 0.5)
    }

    fn run(&mut self, ticks: usize) -> Run {
        let count = self.position.len();
        let mut turns = vec![0; count];
        let mut room = f32::INFINITY;
        for _ in 0..ticks {
            let wants: Vec<Vec2> = (0..count)
                .map(|i| {
                    arrive(
                        self.position[i],
                        self.goal[i],
                        self.speed[i],
                        self.arrival(i),
                    )
                })
                .collect();
            let mut chosen = Vec::with_capacity(count);
            for i in 0..count {
                let mut agent = Agent::new(self.position[i], self.radius[i]);
                agent.velocity = self.velocity[i];
                agent.horizon = self.horizon;
                let mut near: Vec<Neighbor> = (0..count)
                    .filter(|&j| j != i)
                    .map(|j| Neighbor {
                        position: self.position[j],
                        velocity: wants[j],
                        radius: self.radius[j],
                    })
                    .chain(self.others.iter().copied())
                    .collect();
                let gap = |n: &Neighbor| n.position.distance(agent.position) - n.radius;
                near.sort_by(|a, b| gap(a).total_cmp(&gap(b)));
                let velocity = avoid(&agent, wants[i], &near, &[]);
                let was = self.velocity[i];
                if was != Vec2::ZERO && velocity != Vec2::ZERO {
                    let cos = was.normalize_or_zero().dot(velocity.normalize_or_zero());
                    turns[i] += u32::from(cos < 0.98);
                }
                chosen.push(velocity);
            }
            let before = self.position.clone();
            let others_before: Vec<Vec2> = self.others.iter().map(|o| o.position).collect();
            self.velocity = chosen;
            for (position, velocity) in self.position.iter_mut().zip(&self.velocity) {
                *position += *velocity * DT;
            }
            for other in &mut self.others {
                other.position += other.velocity * DT;
            }
            for i in 0..count {
                for j in i + 1..count {
                    let reach = self.radius[i] + self.radius[j];
                    let apart = closest(before[j] - before[i], self.position[j] - self.position[i]);
                    room = room.min(apart - reach);
                }
                for (other, &was) in self.others.iter().zip(&others_before) {
                    let reach = self.radius[i] + other.radius;
                    let apart = closest(was - before[i], other.position - self.position[i]);
                    room = room.min(apart - reach);
                }
            }
            if self.velocity.iter().all(|&v| v == Vec2::ZERO) {
                break;
            }
        }
        let arrived = (0..count)
            .all(|i| self.position[i].distance(self.goal[i]) <= self.arrival(i).tolerance);
        Run {
            room,
            turns: turns.into_iter().max().unwrap_or(0),
            arrived,
        }
    }
}

#[test]
fn two_agents_head_on_pass_without_overlapping_and_arrive() {
    let mut rng = Pcg32::new(0x6865_6164, 0);
    for case in 0..2_000 {
        let radii = [rng.range(4.0..16.0_f32), rng.range(4.0..16.0_f32)];
        let speeds = [rng.range(40.0..200.0_f32), rng.range(40.0..200.0_f32)];
        let reach = radii[0] + radii[1];
        let gap = rng.range(reach + 1.0..400.0);
        // A little off the line, up to half their reach.
        let offset = rng.range(0.0..reach * 0.5);
        let mut walkers = Walkers::new(rng.range(0.5..2.0));
        let (a, b) = (Vec2::ZERO, Vec2::new(gap, offset));
        walkers.add(a, b + Vec2::new(200.0, 0.0), radii[0], speeds[0]);
        walkers.add(b, a - Vec2::new(200.0, 0.0), radii[1], speeds[1]);
        let run = walkers.run(4_000);
        assert!(run.room >= -SLACK, "case {case}: {run:?}");
        assert!(run.turns <= MOST_TURNS, "case {case}: {run:?}");
        assert!(run.arrived, "case {case}: {run:?}");
    }
}

#[test]
fn two_agents_crossing_pass_without_overlapping_and_arrive() {
    let mut rng = Pcg32::new(0x6372_6f73, 0);
    let meet = Vec2::new(300.0, 300.0);
    let mut crossings = 0;
    for case in 0..1_000 {
        let radii = [rng.range(4.0..16.0_f32), rng.range(4.0..16.0_f32)];
        let speeds = [rng.range(40.0..200.0_f32), rng.range(40.0..200.0_f32)];
        // Paths 29° to 149° apart, each reaching where they cross within
        // a tenth of a second of the other.
        let across = Vec2::X.rotate(rng.range(0.5..2.6));
        let time = rng.range(0.5..2.0_f32);
        let late = rng.range(-0.1..0.1_f32);
        let mut walkers = Walkers::new(rng.range(0.5..2.0));
        let first_from = meet - Vec2::X * (speeds[0] * time);
        walkers.add(first_from, meet + Vec2::X * 200.0, radii[0], speeds[0]);
        let second_from = meet - across * (speeds[1] * (time + late));
        walkers.add(second_from, meet + across * 200.0, radii[1], speeds[1]);
        // At least a pixel apart to begin with: a narrow crossing begun
        // near where the paths cross may start with the two overlapping.
        if first_from.distance(second_from) <= radii[0] + radii[1] + 1.0 {
            continue;
        }
        crossings += 1;
        let run = walkers.run(3_000);
        assert!(run.room >= -SLACK, "case {case}: {run:?}");
        assert!(run.turns <= MOST_TURNS, "case {case}: {run:?}");
        assert!(run.arrived, "case {case}: {run:?}");
    }
    assert!(crossings > 900, "{crossings}");
}

#[test]
fn an_agent_keeps_clear_of_colliders_that_do_not_steer() {
    let mut rng = Pcg32::new(0x6f62_7374, 0);
    for case in 0..500 {
        let radius = rng.range(4.0..12.0_f32);
        let speed = rng.range(40.0..200.0_f32);
        let mut walkers = Walkers::new(rng.range(0.5..2.0));
        walkers.add(Vec2::ZERO, Vec2::new(500.0, 0.0), radius, speed);
        // A rock in the way, a little off the line, and a cart crossing
        // the line further on at its own speed.
        walkers.others.push(Neighbor {
            position: Vec2::new(rng.range(80.0..200.0), rng.range(-6.0..6.0)),
            velocity: Vec2::ZERO,
            radius: rng.range(4.0..30.0),
        });
        let cart_speed = rng.range(20.0..150.0_f32);
        let crossing = rng.range(250.0..400.0_f32);
        let when = crossing / speed + rng.range(-0.2..0.2_f32);
        walkers.others.push(Neighbor {
            position: Vec2::new(crossing, -cart_speed * when),
            velocity: Vec2::new(0.0, cart_speed),
            radius: rng.range(4.0..16.0),
        });
        let run = walkers.run(4_000);
        assert!(run.room >= -SLACK, "case {case}: {run:?}");
        assert!(run.arrived, "case {case}: {run:?}");
    }
}

/// FNV-1a over 64 bits, of `values`' bits in order.
fn hash(values: impl IntoIterator<Item = f32>) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for value in values {
        for byte in value.to_bits().to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// How a crowd's run went: the hash of where each agent ends, the least
/// room left between two of them, and how many reached their goals.
#[derive(Debug, PartialEq)]
struct Crowd {
    hash: u64,
    room: f32,
    arrived: usize,
}

/// A crowd of 12 on a ring of 150 px crossing to its far side for 600
/// ticks, through a collision world rebuilt each tick, its neighbors found
/// by [`neighbors`]. Its setup turns with `Vec2::rotate`, whose sine and
/// cosine are the same bits on every system, so the run is too.
fn crowd() -> Crowd {
    let count = 12_u32;
    let mut rng = Pcg32::new(0x6372_6f77, 0);
    let mut world = CollisionWorld::new();
    let mut agents: Vec<(Agent, Vec2, f32)> = (0..count)
        .map(|index| {
            let angle = index as f32 * std::f32::consts::TAU / count as f32;
            let at = Vec2::new(150.0, 0.0).rotate(angle + rng.range(-0.05..0.05));
            let agent = Agent::new(at, rng.range(6.0..9.0));
            (agent, -at, rng.range(80.0..120.0))
        })
        .collect();
    let arrival = |speed: f32| Arrival::new(speed * DT * 4.0, 0.5);
    let (mut found, mut near, mut chosen) = (Vec::new(), Vec::new(), Vec::new());
    let mut room = f32::INFINITY;
    for _ in 0..600 {
        world.rebuild(agents.iter().zip(0_u64..).map(|((agent, ..), id)| {
            let circle = Collider::solid(Shape::Circle {
                radius: agent.radius,
            });
            (id, agent.position, circle)
        }));
        let wants: Vec<Vec2> = agents
            .iter()
            .map(|&(agent, goal, speed)| arrive(agent.position, goal, speed, arrival(speed)))
            .collect();
        chosen.clear();
        for (index, (agent, ..)) in (0_u32..).zip(&agents) {
            let desired = wants[index as usize];
            neighbors(&world, agent, desired, Some(index), &mut found);
            near.clear();
            near.extend(
                found
                    .iter()
                    .map(|&other| Neighbor::of(&world, other, wants[other as usize])),
            );
            chosen.push(avoid(agent, desired, &near, &[]));
        }
        for ((agent, ..), &velocity) in agents.iter_mut().zip(&chosen) {
            agent.velocity = velocity;
            agent.position += velocity * DT;
        }
        for (i, (a, ..)) in agents.iter().enumerate() {
            for (b, ..) in &agents[i + 1..] {
                room = room.min(a.position.distance(b.position) - a.radius - b.radius);
            }
        }
    }
    let arrived = agents
        .iter()
        .filter(|&&(agent, goal, speed)| agent.position.distance(goal) <= arrival(speed).tolerance)
        .count();
    let ends = agents
        .iter()
        .flat_map(|(agent, ..)| [agent.position.x, agent.position.y]);
    Crowd {
        hash: hash(ends),
        room,
        arrived,
    }
}

#[test]
fn a_crowd_steers_to_the_same_bits_every_run_and_on_every_system() {
    let first = crowd();
    assert_eq!(crowd(), first, "the same input, the same result");
    // Pinned: a system whose arithmetic differed would end elsewhere.
    assert_eq!(first.hash, 7_751_119_967_361_036_951, "{first:?}");
    // Every one gets through the middle.
    assert_eq!(first.arrived, 12, "{first:?}");
}

#[test]
fn arrive_stops_within_its_tolerance_without_overshooting() {
    let mut rng = Pcg32::new(0x6172_7276, 0);
    for case in 0..500 {
        let speed = rng.range(10.0..400.0_f32);
        // At least one tick's travel, as `Arrival::slowing` asks.
        let slowing = rng.range(speed * DT..(speed * DT * 2.0).max(300.0));
        let arrival = Arrival::new(slowing, rng.range(0.01..4.0));
        let target = Vec2::new(rng.range(-500.0..500.0), rng.range(-500.0..500.0));
        let start = Vec2::new(rng.range(-500.0..500.0), rng.range(-500.0..500.0));
        let way = (target - start).normalize_or_zero();
        let mut at = start;
        let mut last = at.distance(target);
        let mut stopped = false;
        for _ in 0..100_000 {
            let velocity = arrive(at, target, speed, arrival);
            if velocity == Vec2::ZERO {
                stopped = true;
                break;
            }
            assert!(velocity.length() <= speed * 1.0001, "case {case}");
            at += velocity * DT;
            let left = at.distance(target);
            // Never further, and never past the target.
            assert!(left <= last + SLACK, "case {case}: {left} after {last}");
            assert!(
                (target - at).dot(way) >= -SLACK,
                "case {case}: past at {at:?}"
            );
            last = left;
        }
        assert!(stopped, "case {case} never stopped, {last} away");
        assert!(at.distance(target) <= arrival.tolerance, "case {case}");
    }
}

/// The earliest time, not before now, when a shot from `from` at `speed`
/// meets a target at `position` moving at `velocity`, worked out in `f64`
/// by the textbook formula; and how far the case is from having no answer
/// or two equal ones, as a share of its terms.
fn oracle(from: Vec2, speed: f32, position: Vec2, velocity: Vec2) -> (Option<f64>, f64) {
    let (dx, dy) = (
        f64::from(position.x) - f64::from(from.x),
        f64::from(position.y) - f64::from(from.y),
    );
    let (vx, vy) = (f64::from(velocity.x), f64::from(velocity.y));
    let s = f64::from(speed);
    let a = vx * vx + vy * vy - s * s;
    let b = dx * vx + dy * vy;
    let c = dx * dx + dy * dy;
    if a.abs() <= 1e-3 * (vx * vx + vy * vy + s * s) {
        // Too near as fast as the target for `f32` to agree.
        return (None, 0.0);
    }
    let disc = b * b - a * c;
    let condition = disc.abs() / (b * b + (a * c).abs());
    if disc < 0.0 {
        return (None, condition);
    }
    let roots = [(-b - disc.sqrt()) / a, (-b + disc.sqrt()) / a];
    let earliest = roots
        .into_iter()
        .filter(|&t| t > 0.0)
        .min_by(f64::total_cmp);
    (earliest, condition)
}

#[test]
fn the_intercept_point_meets_a_target_moving_at_constant_velocity() {
    let mut rng = Pcg32::new(0x696e_7463, 0);
    let mut caught = 0;
    for case in 0..20_000 {
        let from = Vec2::new(rng.range(-1000.0..1000.0), rng.range(-1000.0..1000.0));
        let speed = rng.range(1.0..600.0_f32);
        let position = Vec2::new(rng.range(-1000.0..1000.0), rng.range(-1000.0..1000.0));
        let velocity = Vec2::new(rng.range(-600.0..600.0), rng.range(-600.0..600.0));
        let (expected, condition) = oracle(from, speed, position, velocity);
        // Cases within a hair of a double root, or of no root, can go
        // either way in `f32`.
        if condition < 1e-3 {
            continue;
        }
        let point = intercept_point(from, speed, position, velocity);
        let (Some(time), Some(point)) = (expected, point) else {
            assert_eq!(point.is_some(), expected.is_some(), "case {case}");
            continue;
        };
        caught += 1;
        // The target is there at `time`, and the shot takes `time` to get
        // there.
        let time = time as f32;
        let scale = 1.0 + time * (speed + velocity.length());
        let target_there = position + velocity * time;
        assert!(
            point.distance(target_there) <= 1e-4 * scale,
            "case {case}: {point:?} against {target_there:?}"
        );
        let shot = point.distance(from) / speed;
        assert!(
            (shot - time).abs() <= 1e-4 * (1.0 + time),
            "case {case}: the shot takes {shot}, the target {time}"
        );
    }
    assert!(caught > 5_000, "{caught}");
}

#[test]
fn intercepts_at_equal_speeds_and_from_the_target_s_place() {
    // As fast as the target, which comes straight on: halfway.
    let point = intercept_point(
        Vec2::ZERO,
        50.0,
        Vec2::new(100.0, 0.0),
        Vec2::new(-50.0, 0.0),
    );
    assert_eq!(point, Some(Vec2::new(50.0, 0.0)));
    // As fast, going away, or across: never.
    let away = intercept_point(
        Vec2::ZERO,
        50.0,
        Vec2::new(100.0, 0.0),
        Vec2::new(50.0, 0.0),
    );
    assert_eq!(away, None);
    let across = intercept_point(
        Vec2::ZERO,
        50.0,
        Vec2::new(100.0, 0.0),
        Vec2::new(0.0, 50.0),
    );
    assert_eq!(across, None);
    // From where the target is: now.
    let here = Vec2::new(3.0, 4.0);
    assert_eq!(intercept_point(here, 1.0, here, Vec2::X), Some(here));
    // Standing still, it is caught where it stands.
    let still = intercept_point(Vec2::ZERO, 10.0, Vec2::new(30.0, 40.0), Vec2::ZERO);
    assert_eq!(still, Some(Vec2::new(30.0, 40.0)));
    // A speed or a place that is not finite has no answer.
    let lost = intercept_point(Vec2::ZERO, f32::NAN, Vec2::new(30.0, 40.0), Vec2::X);
    assert_eq!(lost, None);
    let gone = intercept_point(Vec2::ZERO, 1.0, Vec2::new(f32::INFINITY, 0.0), Vec2::X);
    assert_eq!(gone, None);
}

#[test]
fn pursuit_meets_a_slower_target_where_and_when_the_intercept_said() {
    let mut rng = Pcg32::new(0x7075_7273, 0);
    for case in 0..300 {
        let speed = rng.range(100.0..300.0_f32);
        let heading = Vec2::X.rotate(rng.range(-3.1..3.1));
        let target_speed = rng.range(0.0..speed * 0.9);
        let target_velocity = heading * target_speed;
        let mut target = Vec2::new(rng.range(-400.0..400.0), rng.range(-400.0..400.0));
        let mut at = Vec2::ZERO;
        let point = intercept_point(at, speed, target, target_velocity).expect("slower");
        // The last tick before they meet: each is then less than a tick's
        // travel from the point, heading for it, give or take the rounding
        // of a few hundred ticks.
        let ticks = (point.distance(at) / speed / DT) as usize;
        for _ in 0..ticks {
            at += pursue(at, speed, target, target_velocity) * DT;
            target += target_velocity * DT;
        }
        let drift = 0.05;
        let (mine, theirs) = (at.distance(point), target.distance(point));
        assert!(
            mine <= speed * DT + drift,
            "case {case}: {mine} from the point"
        );
        assert!(theirs <= target_speed * DT + drift, "case {case}: {theirs}");
    }
}

#[test]
fn pursuit_of_a_faster_target_heads_for_where_it_is() {
    let target = Vec2::new(100.0, 0.0);
    let chase = pursue(Vec2::ZERO, 50.0, target, Vec2::new(80.0, 0.0));
    assert_eq!(chase, Vec2::new(50.0, 0.0));
}

#[test]
fn seek_and_flee_head_straight_for_and_from_a_point() {
    let at = Vec2::new(10.0, 10.0);
    let seeking = seek(at, Vec2::new(10.0, 70.0), 30.0);
    assert_eq!(seeking, Vec2::new(0.0, 30.0));
    assert_eq!(flee(at, Vec2::new(10.0, 70.0), 30.0), Vec2::new(0.0, -30.0));
    // At the point, there is no way: zero.
    assert_eq!(seek(at, at, 30.0), Vec2::ZERO);
    assert_eq!(flee(at, at, 30.0), Vec2::ZERO);
    // A speed that is not finite gives zero.
    assert_eq!(seek(at, Vec2::ZERO, f32::INFINITY), Vec2::ZERO);
}

#[test]
fn orbit_settles_on_its_ring_and_goes_round_the_way_it_turns() {
    for turn in [Turn::Clockwise, Turn::Counterclockwise] {
        for start in [Vec2::new(5.0, 0.0), Vec2::new(400.0, -300.0), Vec2::ZERO] {
            let center = Vec2::new(20.0, -10.0);
            let (radius, speed) = (80.0, 120.0);
            let mut at = center + start;
            for _ in 0..1_200 {
                at += orbit(at, center, radius, speed, turn) * DT;
            }
            // On the ring, give or take a tick's drift outward.
            let off = at.distance(center) - radius;
            assert!(off.abs() < 1.0, "{turn:?} from {start:?}: {off}");
            // Going round the right way: clockwise on screen is a positive
            // cross product of the offset and the velocity.
            let velocity = orbit(at, center, radius, speed, turn);
            let way = (at - center).perp_dot(velocity);
            match turn {
                Turn::Clockwise => assert!(way > 0.0, "{way}"),
                Turn::Counterclockwise => assert!(way < 0.0, "{way}"),
            }
            assert!((velocity.length() - speed).abs() < 1e-3);
        }
    }
}

#[test]
fn follow_path_passes_each_point_and_arrives_at_the_last() {
    let mut rng = Pcg32::new(0x7061_7468, 0);
    for case in 0..300 {
        let count = rng.range(2..8_u32) as usize;
        let mut path = vec![Vec2::ZERO];
        for _ in 1..count {
            let last = *path.last().expect("a point");
            let leg = Vec2::new(rng.range(20.0..200.0), 0.0).rotate(rng.range(-3.0..3.0));
            path.push(last + leg);
        }
        let speed = rng.range(40.0..200.0_f32);
        let arrival = Arrival::new(speed * DT * 4.0, rng.range(0.2..2.0));
        let mut at = Vec2::ZERO;
        let mut next = 0;
        let mut nearest = vec![f32::INFINITY; count];
        let mut stopped = false;
        for _ in 0..20_000 {
            let was = next;
            let velocity = follow_path(at, &path, &mut next, speed, arrival);
            assert!(next >= was && next < count, "case {case}");
            if velocity == Vec2::ZERO {
                stopped = true;
                break;
            }
            at += velocity * DT;
            for (nearest, point) in nearest.iter_mut().zip(&path) {
                *nearest = nearest.min(at.distance(*point));
            }
        }
        assert!(stopped, "case {case}");
        assert_eq!(next, count - 1, "case {case}");
        assert!(
            at.distance(path[count - 1]) <= arrival.tolerance,
            "case {case}"
        );
        // It went by every corner, within a tick's travel: it cuts none.
        for (index, &nearest) in nearest.iter().enumerate().skip(1) {
            assert!(
                nearest <= speed * DT + arrival.tolerance,
                "case {case}: {nearest} from point {index}"
            );
        }
    }
}

#[test]
fn follow_path_handles_empty_and_one_point_paths_and_a_stale_index() {
    let arrival = Arrival::new(10.0, 0.5);
    let mut next = 5;
    assert_eq!(
        follow_path(Vec2::ZERO, &[], &mut next, 10.0, arrival),
        Vec2::ZERO
    );
    let one = follow_path(
        Vec2::ZERO,
        &[Vec2::new(0.0, 50.0)],
        &mut next,
        10.0,
        arrival,
    );
    assert_eq!((one, next), (Vec2::new(0.0, 10.0), 0));
    // The path starts behind the agent: it goes back for its first point,
    // which it has not passed.
    let path = [Vec2::new(-50.0, 0.0), Vec2::new(-50.0, 100.0)];
    let mut next = 0;
    let velocity = follow_path(Vec2::new(0.0, -20.0), &path, &mut next, 10.0, arrival);
    assert_eq!(next, 0);
    assert!(velocity.x < 0.0, "{velocity:?}");
}

/// An agent of 8 px at 100 px/s from the origin to (400, 0), past
/// `danger`: the least room it left the danger, and how far it strayed
/// from its line.
fn through_danger(danger: Danger, mask: LayerMask) -> (f32, f32) {
    let mut agent = Agent::new(Vec2::ZERO, 8.0);
    agent.mask = mask;
    let goal = Vec2::new(400.0, 0.0);
    let mut danger = danger;
    let (mut room, mut stray) = (f32::INFINITY, 0.0_f32);
    for _ in 0..1_000 {
        let desired = arrive(agent.position, goal, 100.0, Arrival::new(8.0, 0.5));
        let chosen = avoid(&agent, desired, &[], &[danger]);
        let before = danger.center - agent.position;
        agent.velocity = chosen;
        agent.position += chosen * DT;
        danger.center += danger.velocity * DT;
        let after = danger.center - agent.position;
        room = room.min(closest(before, after) - agent.radius - danger.radius);
        stray = stray.max(agent.position.y.abs());
    }
    assert!(agent.position.distance(goal) <= 0.5, "{:?}", agent.position);
    (room, stray)
}

#[test]
fn danger_zones_turn_an_agent_aside_by_their_weight_and_layer() {
    let ahead = Danger::new(Vec2::new(200.0, 3.0), 30.0, 1.0);
    let (room, stray) = through_danger(ahead, LayerMask::ALL);
    assert!(room >= -SLACK && stray > 30.0, "{room}, {stray}");
    // Weightless, or on a layer the agent does not heed: straight through.
    for ignored in [
        Danger {
            weight: 0.0,
            ..ahead
        },
        Danger {
            weight: -2.0,
            ..ahead
        },
        Danger {
            weight: f32::NAN,
            ..ahead
        },
        Danger {
            layer: LayerMask::bit(4),
            ..ahead
        },
    ] {
        let (room, stray) = through_danger(ignored, LayerMask::bit(1));
        assert!(room < -30.0 && stray == 0.0, "{ignored:?}: {room}, {stray}");
    }
    // One that moves across the line ahead is passed.
    let crossing = Danger {
        center: Vec2::new(250.0, -150.0),
        velocity: Vec2::new(0.0, 60.0),
        ..ahead
    };
    let (room, _) = through_danger(crossing, LayerMask::ALL);
    assert!(room >= -SLACK, "{room}");
}

#[test]
fn a_heavier_danger_wins_over_a_neighbor() {
    // A neighbor straight ahead, and a danger of weight 3 on its right,
    // where keeping right would go: the agent turns left instead.
    let mut agent = Agent::new(Vec2::ZERO, 8.0);
    agent.velocity = Vec2::new(100.0, 0.0);
    let neighbor = Neighbor {
        position: Vec2::new(60.0, 0.0),
        velocity: Vec2::ZERO,
        radius: 8.0,
    };
    let right = Danger::new(Vec2::new(60.0, 30.0), 20.0, 3.0);
    let chosen = avoid(&agent, agent.velocity, &[neighbor], &[right]);
    assert!(chosen.y < 0.0, "{chosen:?}");
    let without = avoid(&agent, agent.velocity, &[neighbor], &[]);
    assert!(without.y > 0.0, "{without:?}");
}

#[test]
fn only_the_first_eight_neighbors_count() {
    let agent = Agent::new(Vec2::ZERO, 8.0);
    let behind = Neighbor {
        position: Vec2::new(-300.0, 100.0),
        velocity: Vec2::ZERO,
        radius: 1.0,
    };
    let mut near = vec![behind; MAX_NEIGHBORS];
    let desired = Vec2::new(100.0, 0.0);
    // A ninth, in the way: not heeded.
    near.push(Neighbor {
        position: Vec2::new(50.0, 0.0),
        velocity: Vec2::ZERO,
        radius: 8.0,
    });
    assert_eq!(avoid(&agent, desired, &near, &[]), desired);
    near.swap(0, MAX_NEIGHBORS);
    assert_ne!(avoid(&agent, desired, &near, &[]), desired);
}

#[test]
fn avoidance_keeps_the_desired_speed_and_gives_zero_for_none() {
    let mut rng = Pcg32::new(0x7370_6564, 0);
    for case in 0..2_000 {
        let mut agent = Agent::new(Vec2::new(rng.range(-50.0..50.0), 0.0), 6.0);
        agent.velocity = Vec2::new(rng.range(-100.0..100.0), rng.range(-100.0..100.0));
        let desired = Vec2::new(rng.range(-100.0..100.0), rng.range(-100.0..100.0));
        let near: Vec<Neighbor> = (0..rng.range(0..10_u32))
            .map(|_| Neighbor {
                position: Vec2::new(rng.range(-80.0..80.0), rng.range(-80.0..80.0)),
                velocity: Vec2::new(rng.range(-100.0..100.0), rng.range(-100.0..100.0)),
                radius: rng.range(1.0..12.0),
            })
            .collect();
        let chosen = avoid(&agent, desired, &near, &[]);
        let (want, got) = (desired.length(), chosen.length());
        assert!(
            (got - want).abs() <= 1e-4 * want.max(1.0),
            "case {case}: {got} for {want}"
        );
    }
    let agent = Agent::new(Vec2::ZERO, 6.0);
    let neighbor = Neighbor {
        position: Vec2::new(10.0, 0.0),
        velocity: Vec2::new(-50.0, 0.0),
        radius: 6.0,
    };
    assert_eq!(avoid(&agent, Vec2::ZERO, &[neighbor], &[]), Vec2::ZERO);
    let infinite = Vec2::new(f32::INFINITY, 0.0);
    assert_eq!(avoid(&agent, infinite, &[neighbor], &[]), Vec2::ZERO);
}

/// A collider of the neighbor tests: a box, a circle or a polygon, solid
/// or a trigger, on one of four layers.
fn random_collider(rng: &mut Pcg32) -> Collider {
    let shape = match rng.range(0..3_u32) {
        0 => Shape::Aabb {
            half: Vec2::new(rng.range(1.0..10.0), rng.range(1.0..10.0)),
        },
        1 => Shape::Circle {
            radius: rng.range(1.0..10.0),
        },
        _ => {
            let size = rng.range(2.0..10.0_f32);
            let points = [
                Vec2::new(-size, -size),
                Vec2::new(size, 0.0),
                Vec2::new(-size, size),
            ];
            Shape::Polygon(ConvexPolygon::new(&points).expect("a triangle"))
        }
    };
    let mut collider = if rng.range(0..5_u32) == 0 {
        Collider::trigger(shape)
    } else {
        Collider::solid(shape)
    };
    collider.layer = LayerMask::bit(rng.range(0..4_u32));
    collider.offset = Vec2::new(rng.range(-3.0..3.0), rng.range(-3.0..3.0));
    collider
}

#[test]
fn neighbors_are_the_nearest_solids_on_its_mask_but_its_own() {
    let mut rng = Pcg32::new(0x6e65_6967, 0);
    let (mut found, mut all) = (Vec::new(), Vec::new());
    for case in 0..300 {
        let count = rng.range(0..60_u32);
        // The last two share an id: an entity's body of two colliders.
        let colliders: Vec<(u64, Vec2, Collider)> = (0..count)
            .map(|index| {
                let at = Vec2::new(rng.range(-200.0..200.0), rng.range(-200.0..200.0));
                let id = u64::from(index.min(count.saturating_sub(2)));
                (id, at, random_collider(&mut rng))
            })
            .collect();
        let mut world = CollisionWorld::new();
        world.rebuild(colliders.iter().copied());
        let at = Vec2::new(rng.range(-50.0..50.0), rng.range(-50.0..50.0));
        let mut agent = Agent::new(at, 6.0);
        agent.mask = LayerMask::bit(0) | LayerMask::bit(rng.range(1..4_u32));
        agent.horizon = rng.range(0.2..1.5);
        agent.velocity = Vec2::new(rng.range(-80.0..80.0), rng.range(-80.0..80.0));
        let desired = Vec2::new(rng.range(-80.0..80.0), rng.range(-80.0..80.0));
        let own = (count > 0 && rng.range(0..2_u32) == 0).then(|| count - 1);
        neighbors(&world, &agent, desired, own, &mut found);

        // Every collider whose shape the reach overlaps, by brute force,
        // left to the solids on the mask that are not the agent's.
        let speed = desired.length().max(agent.velocity.length());
        let reach = agent.radius + 2.0 * speed * agent.horizon;
        let own_id = own.map(|index| world.id(index));
        all.clear();
        all.extend((0..count).filter(|&index| {
            let collider = world.collider(index);
            let center = collider.center(world.position(index));
            collider.kind == ColliderKind::Solid
                && collider.layer.intersects(agent.mask)
                && Some(world.id(index)) != own_id
                && overlaps(collider.shape, center, agent.position, reach)
        }));
        let gap = |index: u32| {
            let neighbor = Neighbor::of(&world, index, Vec2::ZERO);
            neighbor.position.distance(agent.position) - neighbor.radius
        };
        all.sort_by(|&a, &b| gap(a).total_cmp(&gap(b)).then(a.cmp(&b)));
        all.truncate(MAX_NEIGHBORS);
        assert_eq!(found, all, "case {case}");
    }
}

/// Whether `shape`, centered on `center`, overlaps the circle of `radius`
/// round `point`: touching is not overlapping.
fn overlaps(shape: Shape, center: Vec2, point: Vec2, radius: f32) -> bool {
    match shape {
        Shape::Aabb { half } => {
            let near = point.clamp(center - half, center + half);
            near.distance(point) < radius
        }
        Shape::Circle { radius: own } => center.distance(point) < radius + own,
        Shape::Polygon(polygon) => {
            let points = polygon.points();
            let edges = || {
                points
                    .iter()
                    .zip(points.iter().cycle().skip(1))
                    .map(|(&a, &b)| (center + a, center + b))
            };
            // Inside: on the same side of every edge.
            let sides: Vec<f32> = edges()
                .map(|(from, to)| (to - from).perp_dot(point - from))
                .collect();
            let inside =
                sides.iter().all(|&side| side > 0.0) || sides.iter().all(|&side| side < 0.0);
            inside
                || edges().any(|(from, to)| {
                    let along = to - from;
                    let share =
                        ((point - from).dot(along) / along.length_squared()).clamp(0.0, 1.0);
                    (from + along * share).distance(point) < radius
                })
        }
    }
}

#[test]
fn neighbors_as_near_come_by_index() {
    let circle = Collider::solid(Shape::Circle { radius: 4.0 });
    let mut world = CollisionWorld::new();
    // Four at the same gap round the agent, one nearer, and its own.
    world.rebuild([
        (1, Vec2::new(30.0, 0.0), circle),
        (2, Vec2::new(0.0, 30.0), circle),
        (3, Vec2::new(-30.0, 0.0), circle),
        (4, Vec2::new(0.0, -30.0), circle),
        (5, Vec2::new(20.0, 0.0), circle),
        (6, Vec2::ZERO, circle),
    ]);
    let agent = Agent::new(Vec2::ZERO, 4.0);
    assert_eq!(agent.horizon, DEFAULT_HORIZON);
    let mut found = Vec::new();
    neighbors(&world, &agent, Vec2::new(50.0, 0.0), Some(5), &mut found);
    assert_eq!(found, [4, 0, 1, 2, 3]);
    // Without its own left out, it is the nearest.
    neighbors(&world, &agent, Vec2::new(50.0, 0.0), None, &mut found);
    assert_eq!(found, [5, 4, 0, 1, 2, 3]);
    // Standing still, it looks no further than its own radius.
    neighbors(&world, &agent, Vec2::ZERO, Some(5), &mut found);
    assert!(found.is_empty(), "{found:?}");
    // A reach that is not finite finds nothing.
    let mut lost = agent;
    lost.horizon = f32::INFINITY;
    neighbors(&world, &lost, Vec2::new(50.0, 0.0), Some(5), &mut found);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn neighbors_keep_the_eight_nearest_of_many() {
    let circle = Collider::solid(Shape::Circle { radius: 2.0 });
    let mut world = CollisionWorld::new();
    // Twenty in a row going away, given in a shuffled order.
    let mut order: Vec<u64> = (0..20).collect();
    Pcg32::new(7, 0).shuffle(&mut order);
    world.rebuild(
        order
            .iter()
            .map(|&id| (id, Vec2::new(10.0 + id as f32 * 5.0, 0.0), circle)),
    );
    let agent = Agent::new(Vec2::ZERO, 4.0);
    let mut found = Vec::new();
    neighbors(&world, &agent, Vec2::new(100.0, 0.0), None, &mut found);
    let ids: Vec<u64> = found.iter().map(|&index| world.id(index)).collect();
    assert_eq!(ids, [0, 1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn neighbor_of_a_collider_is_its_center_and_bounding_circle() {
    let mut world = CollisionWorld::new();
    let crate_box = Collider {
        offset: Vec2::new(0.0, -4.0),
        ..Collider::solid(Shape::Aabb {
            half: Vec2::new(3.0, 4.0),
        })
    };
    world.rebuild([(1, Vec2::new(10.0, 10.0), crate_box)]);
    let neighbor = Neighbor::of(&world, 0, Vec2::new(1.0, 2.0));
    let expected = Neighbor {
        position: Vec2::new(10.0, 6.0),
        velocity: Vec2::new(1.0, 2.0),
        radius: 5.0,
    };
    assert_eq!(neighbor, expected);
}

/// Awkward values: zeros, tiny and huge numbers, and either sign.
fn awkward(rng: &mut Pcg32) -> f32 {
    const VALUES: [f32; 11] = [
        0.0, -0.0, 1e-30, -1e-30, 1e-6, 1.0, -1.0, 37.5, 1e6, -1e6, 3e18,
    ];
    if rng.range(0..3_u32) == 0 {
        *rng.choose(&VALUES).expect("values")
    } else {
        rng.range(-500.0..500.0)
    }
}

fn awkward_vec(rng: &mut Pcg32) -> Vec2 {
    Vec2::new(awkward(rng), awkward(rng))
}

#[test]
fn no_function_gives_nan_for_finite_input() {
    let mut rng = Pcg32::new(0x6e61_6e73, 0);
    let number = |v: Vec2| !v.x.is_nan() && !v.y.is_nan();
    for case in 0..20_000 {
        let (a, b, c) = (
            awkward_vec(&mut rng),
            awkward_vec(&mut rng),
            awkward_vec(&mut rng),
        );
        let (s, t) = (awkward(&mut rng).abs(), awkward(&mut rng).abs());
        let arrival = Arrival::new(s, t);
        assert!(
            number(seek(a, b, s)) && number(flee(a, b, s)),
            "case {case}"
        );
        assert!(number(arrive(a, b, s, arrival)), "case {case}");
        assert!(number(orbit(a, b, t, s, Turn::Clockwise)), "case {case}");
        assert!(number(pursue(a, s, b, c)), "case {case}");
        if let Some(point) = intercept_point(a, s, b, c) {
            assert!(number(point), "case {case}");
        }
        let path = [a, b, c];
        let mut next = rng.range(0..4_u32) as usize;
        assert!(
            number(follow_path(a, &path, &mut next, s, arrival)),
            "case {case}"
        );
        let mut agent = Agent::new(a, t);
        agent.velocity = c;
        agent.horizon = awkward(&mut rng).abs();
        let neighbor = Neighbor {
            position: b,
            velocity: awkward_vec(&mut rng),
            radius: awkward(&mut rng).abs(),
        };
        let danger = Danger::new(c, awkward(&mut rng).abs(), awkward(&mut rng));
        let desired = awkward_vec(&mut rng);
        assert!(
            number(avoid(&agent, desired, &[neighbor], &[danger])),
            "case {case}"
        );
    }
}
