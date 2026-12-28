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

//! Shields: an arc round a ship's nose that stops shots and beams before
//! they reach its hull.
//!
//! A [`Shield`] is a ship's, from its row of `hulls.csv`: an arc
//! [`Shield::arc`] radians wide, centered on where the ship faces, on a
//! circle of [`Shield::radius`] round its middle, past its hull. Full, it
//! has the points its ship's stat `shield` says. A shot or a beam
//! that comes in through the arc while the shield has points stops on it
//! ([`meets`]), and takes its damage off the points instead of the hull
//! ([`take`]); one that comes from outside the arc, from the side or
//! behind, passes on to the hull. A shield whose points run out is down,
//! and lets everything through. Each hit puts its [`Recharge`] back, a
//! timer of the engine's (`Timers`, ADR-0121): [`Shield::recharge`] ticks
//! after the last hit it took, the shield is full again.
//!
//! Each shield that is up is drawn as an arc of the glow, brighter the more
//! points it has, which flashes white for a few ticks when it is hit
//! ([`draw_shields`]).

use nadir::prelude::*;
use nadir::render::{StripDraw, StripShape};

use crate::art::Art;
use crate::battle::drawn;
use crate::flight::heading;
use crate::tables::Tables;
use crate::weapons::SHIELD_LAYER;

/// How many ticks a shield flashes after a hit.
pub(crate) const FLASH_TICKS: u32 = 6;

/// How wide a shield's arc is drawn, in pixels.
const ARC_WIDTH: f32 = 4.0;

nadir::scene::reflect_struct! {
    /// A ship's shield: full, it has what its ship's stat `shield` says
    /// (`StatIds::shield`).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Shield {
        /// What it has left: it is up, and stops what comes in through its
        /// arc, while this is above 0.
        pub(crate) points: f32,
        /// How wide its arc is, in radians, centered on where its ship
        /// faces: π covers the front half of its ship.
        pub(crate) arc: f32,
        /// How far its arc is from its ship's middle, in pixels: past the
        /// farthest point of the ship's hull.
        pub(crate) radius: f32,
        /// The ticks from the last hit it took to its coming back full.
        pub(crate) recharge: u32,
        /// The ticks it flashes for still, after a hit.
        pub(crate) flash: u32,
    }
}

impl Component for Shield {}

nadir::scene::reflect_struct! {
    /// The timer of a shield that was hit: when it fires, the shield is
    /// full again. It names the shield's ship, so that a ship broken up
    /// drops its timer (`TimerKey::entity`).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Recharge {
        /// The ship.
        pub(crate) ship: Option<Entity>,
    }
}

impl TimerKey for Recharge {
    fn entity(&self) -> Option<Entity> {
        self.ship
    }
}

/// The share of the way from `from` to `to`, from 0 to 1, at which the
/// segment between them comes into the circle of `radius` round `center`:
/// `None` if it starts inside the circle or on it, heads away from it, or
/// ends before it.
///
/// It solves `|from + t (to - from) - center|² = radius²` for the smaller
/// `t`, as `c / (-b + √(b² - a c))`, which loses no precision when the
/// segment grazes the circle; with `+`, `-`, `*`, `/` and `sqrt` alone, so
/// that it gives the same bits on every system.
pub(crate) fn entry(from: Vec2, to: Vec2, center: Vec2, radius: f32) -> Option<f32> {
    let along = to - from;
    let off = from - center;
    let c = off.length_squared() - radius * radius;
    let b = off.dot(along);
    // Inside or on the circle, still, or heading away; a value that is not
    // a number fails each comparison after.
    if c <= 0.0 || b >= 0.0 {
        return None;
    }
    let disc = b * b - along.length_squared() * c;
    if disc < 0.0 {
        return None;
    }
    let t = c / (disc.sqrt() - b);
    (t <= 1.0).then_some(t)
}

/// Whether `shield`'s arc covers the way `out`, from its ship's middle,
/// with its ship turned by `rotation`: whether `out` is within half the arc
/// of where the ship faces, by the cosine of half the arc, which
/// nadir-core's own sine and cosine give (`heading`).
pub(crate) fn covers(shield: &Shield, rotation: f32, out: Vec2) -> bool {
    let half = heading(shield.arc * 0.5).x;
    out.normalize_or_zero().dot(heading(rotation)) >= half
}

/// The share of the way from `from` to `to` at which the segment between
/// them meets `shield`, of a ship at `at` turned by `rotation`: where it
/// comes into the shield's circle ([`entry`]), if the arc covers that
/// point ([`covers`]) and the shield is up. `None` if it does not meet it.
pub(crate) fn meets(shield: &Shield, at: Vec2, rotation: f32, from: Vec2, to: Vec2) -> Option<f32> {
    if !(shield.points > 0.0 && shield.radius > 0.0) {
        return None;
    }
    let t = entry(from, to, at, shield.radius)?;
    let point = from + (to - from) * t;
    covers(shield, rotation, point - at).then_some(t)
}

/// Takes `damage` off the points of `shield`, `ship`'s, down to 0, where it
/// is down; flashes it; and puts its [`Recharge`] back to
/// [`Shield::recharge`] ticks from now.
pub(crate) fn take(shield: &mut Shield, ship: Entity, damage: f32, timers: &mut Timers) {
    shield.points = (shield.points - damage).max(0.0);
    shield.flash = FLASH_TICKS;
    let key = Recharge { ship: Some(ship) };
    timers.cancel(&key);
    timers.schedule_in(u64::from(shield.recharge), key);
}

/// Each shield whose [`Recharge`] fired this tick is full again.
pub(crate) fn recharge(world: &World, _tick: &Tick) {
    let fired = world.resource::<Events<TimerFired<Recharge>>>();
    let full = world.resource::<Tables>().ids.shield;
    let stats = world.read::<Stats>();
    let mut shields = world.write::<Shield>();
    for fired in fired.tick_events() {
        let Some(ship) = fired.key.ship else {
            continue;
        };
        if let (Some(shield), Some(stats)) = (shields.get_mut(ship), stats.get(ship)) {
            shield.points = stats.value(full);
        }
    }
}

/// Each shield's flash dims by a tick.
pub(crate) fn fade_flashes(world: &World, _tick: &Tick) {
    for (_, shield) in world.write::<Shield>().iter_mut() {
        shield.flash = shield.flash.saturating_sub(1);
    }
}

/// The color of the shield of the player's ship, and of a raider's.
const PLAYER_SHIELD: Color = Color::rgb(90, 200, 255);
const RAIDER_SHIELD: Color = Color::rgb(255, 90, 140);

/// The color a shield's arc is drawn in: its side's, brighter the more
/// points it has of the `full` it can have, which is above 0; or white for
/// the ticks it flashes.
pub(crate) fn arc_color(shield: &Shield, full: f32, player: bool) -> Color {
    if shield.flash > 0 {
        return Color::rgb(235, 248, 255);
    }
    let mut color = if player { PLAYER_SHIELD } else { RAIDER_SHIELD };
    let share = (shield.points / full).clamp(0.0, 1.0);
    color.a = (70.0 + 130.0 * share).round() as u8;
    color
}

/// Draws each shield that is up as an arc of the glow, drawn added over the
/// hulls, round its ship where this frame draws it, in its color
/// ([`arc_color`]): the glow's region runs along the arc and across it, so
/// that it is brightest in its middle and fades at its ends and edges.
pub(crate) fn draw_shields(world: &World, frame: &Frame) {
    let art = world.resource::<Art>();
    let full = world.resource::<Tables>().ids.shield;
    let shields = world.read::<Shield>();
    let stats = world.read::<Stats>();
    let players = world.read::<Player>();
    let mut out = world.resource_mut::<RenderFrame>();
    let mut draw = StripDraw::new(art.glow.texture);
    draw.uv = art.glow.uv;
    draw.layer = SHIELD_LAYER;
    draw.sort = SortMode::Fixed(0);
    draw.blend = SpriteBlend::Additive;
    for (ship, shield) in shields.iter() {
        if shield.points <= 0.0 {
            continue;
        }
        let (Some(placed), Some(stats)) = (drawn(world, ship, frame.alpha), stats.get(ship)) else {
            continue;
        };
        let half = shield.arc * 0.5;
        out.strips.shape(
            draw,
            StripShape::Arc {
                center: placed.position,
                radius: shield.radius,
                start: placed.rotation - half,
                end: placed.rotation + half,
                width: ARC_WIDTH,
                color: arc_color(shield, stats.value(full), players.get(ship).is_some()),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};

    use super::*;

    /// A raider's shield, as the game's tables give it, full: a third of a
    /// turn wide.
    const WEAK: Shield = Shield {
        points: 12.0,
        arc: 2.0944,
        radius: 20.0,
        recharge: 300,
        flash: 0,
    };

    #[test]
    fn a_segment_enters_a_circle_where_it_first_crosses_it() {
        let (center, radius) = (Vec2::ZERO, 20.0);
        let enter = |from: Vec2, to: Vec2| entry(from, to, center, radius);
        // Straight in: 30 of its 50 pixels.
        assert_eq!(enter(Vec2::new(50.0, 0.0), Vec2::ZERO), Some(0.6));
        // Ending on it, and grazing it, count.
        assert_eq!(enter(Vec2::new(30.0, 0.0), Vec2::new(20.0, 0.0)), Some(1.0));
        assert_eq!(
            enter(Vec2::new(50.0, 20.0), Vec2::new(-50.0, 20.0)),
            Some(0.5)
        );
    }

    #[test]
    fn a_segment_that_starts_inside_heads_away_stops_short_or_passes_does_not_enter() {
        let enter = |from: Vec2, to: Vec2| entry(from, to, Vec2::ZERO, 20.0);
        assert_eq!(enter(Vec2::new(10.0, 0.0), Vec2::new(-50.0, 0.0)), None);
        assert_eq!(enter(Vec2::new(20.0, 0.0), Vec2::new(-50.0, 0.0)), None);
        assert_eq!(enter(Vec2::new(50.0, 0.0), Vec2::new(100.0, 0.0)), None);
        assert_eq!(enter(Vec2::new(50.0, 0.0), Vec2::new(40.0, 0.0)), None);
        assert_eq!(enter(Vec2::new(50.0, 30.0), Vec2::new(-50.0, 30.0)), None);
        assert_eq!(enter(Vec2::new(f32::NAN, 0.0), Vec2::ZERO), None);
        assert_eq!(enter(Vec2::new(50.0, 0.0), Vec2::new(50.0, 0.0)), None);
    }

    #[test]
    fn an_arc_covers_the_ways_within_half_its_width_of_its_ships_heading() {
        let at = |degrees: f32| Vec2::new(degrees.to_radians().cos(), degrees.to_radians().sin());
        // A third of a turn: 60° each side of ahead.
        assert!(covers(&WEAK, 0.0, at(0.0)));
        assert!(covers(&WEAK, 0.0, at(59.0) * 5.0));
        assert!(covers(&WEAK, 0.0, at(-59.0)));
        assert!(!covers(&WEAK, 0.0, at(61.0)));
        assert!(!covers(&WEAK, 0.0, at(-61.0)));
        assert!(!covers(&WEAK, 0.0, at(180.0)));
        assert!(!covers(&WEAK, 0.0, Vec2::ZERO));
        // Turned with its ship: half a turn.
        assert!(covers(&WEAK, PI, at(180.0)));
        assert!(!covers(&WEAK, PI, at(0.0)));
        // Half a turn wide, as the player's: 90° each side.
        let strong = Shield { arc: PI, ..WEAK };
        assert!(covers(&strong, 0.0, at(89.0)));
        assert!(!covers(&strong, 0.0, at(91.0)));
    }

    #[test]
    fn a_shield_meets_what_comes_in_through_its_arc_while_it_is_up() {
        let at = Vec2::new(100.0, 50.0);
        let ahead = (at + Vec2::new(50.0, 0.0), at);
        let side = (at + Vec2::new(0.0, 50.0), at);
        assert_eq!(meets(&WEAK, at, 0.0, ahead.0, ahead.1), Some(0.6));
        assert_eq!(meets(&WEAK, at, 0.0, side.0, side.1), None);
        // Turned a quarter, clockwise: it faces +Y, the side's way.
        let turned = FRAC_PI_2;
        assert_eq!(meets(&WEAK, at, turned, side.0, side.1), Some(0.6));
        let down = Shield {
            points: 0.0,
            ..WEAK
        };
        assert_eq!(meets(&down, at, 0.0, ahead.0, ahead.1), None);
        let flat = Shield {
            radius: 0.0,
            ..WEAK
        };
        assert_eq!(meets(&flat, at, 0.0, ahead.0, ahead.1), None);
    }

    #[test]
    fn an_arc_is_drawn_brighter_the_more_points_it_has_and_white_as_it_flashes() {
        let full = arc_color(&WEAK, 12.0, false);
        assert_eq!(full, Color::rgba(255, 90, 140, 200));
        let half = Shield {
            points: 6.0,
            ..WEAK
        };
        assert_eq!(arc_color(&half, 12.0, true), Color::rgba(90, 200, 255, 135));
        // The same points are less of a stronger shield, and more than it
        // can have are all of a weaker one.
        assert_eq!(arc_color(&half, 24.0, true).a, 103);
        assert_eq!(arc_color(&half, 5.0, true).a, 200);
        let none = Shield {
            points: 0.0,
            ..WEAK
        };
        assert_eq!(arc_color(&none, 12.0, true).a, 70);
        let flashing = Shield { flash: 1, ..WEAK };
        assert_eq!(arc_color(&flashing, 12.0, false), Color::rgb(235, 248, 255));
    }
}
