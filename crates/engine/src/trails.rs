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

//! Trails in the facade (roadmap M14.5, ADR-0125): the [`Trail`]
//! component, which keeps its entity's last places, one a tick, and the
//! engine's two systems: `nadir::trails`, which records them, and
//! `nadir::extract_trails`, which draws each trail as a strip of render's
//! that narrows and fades from its entity to its end.
//!
//! Trails are cosmetic, as particles are: a game adds them in code, and
//! they are never saved or hashed.

use nadir_core::time::{Frame, Tick};
use nadir_core::{Color, Rect, Vec2};
use nadir_ecs::{Component, World};
use nadir_render::{RenderFrame, StripDraw, StripPoint};

use crate::glue::{Culling, drawn};
use crate::{EntityGroups, Parent, PrevTransform, Transform};

/// The longest a [`Trail`] is, in ticks: a minute at 60 ticks a second. A
/// trail keeps a place for each tick of its length, and one more.
pub const MAX_TRAIL_TICKS: u32 = 3600;

/// A trail behind its entity: its places at the starts of its last ticks,
/// drawn as a strip of render's (`docs/subsystems/render.md`, "Strips and
/// vector shapes") from where the entity is drawn, between its last two
/// ticks, back through them, narrowing and fading to nothing at its end.
///
/// - **Recording.** `nadir::trails`, in each tick's `Input` stage, keeps
///   the place the last tick left its entity at: its [`Transform`]'s
///   position, which for a child is where its [`Parent`] put it. It keeps
///   the last [`Trail::ticks`] and one more, in a ring made when the trail
///   is, so recording allocates nothing. A place that is not finite is not
///   kept. While the game is paused, or the entity's group is stopped
///   ([`Groups`](crate::Groups)), no place is recorded.
/// - **Drawing.** `nadir::extract_trails`, in the frame's `Extract` stage,
///   draws each trail whose entity has a `Transform`. Its first point is
///   where the entity is drawn, as `nadir::extract_sprites` draws a
///   sprite, so the strip y-sorts there and moves onto the pixel grid by it
///   (ADR-0124); its other points are its places, each as old as the ticks
///   since it was kept, counted from the frame's place between the last two
///   ticks. The strip is [`Trail::width`] wide and of [`Trail::color`] at
///   its first point, and both fall in step with the age to nothing at
///   [`Trail::ticks`] old: its width to 0 and its color's alpha to 0. Its
///   end, at that age, is between its two oldest places, so that it shrinks
///   smoothly from frame to frame. Its texture's region runs along it: a
///   point's `u` is its age over [`Trail::ticks`], 0 at its first point
///   and 1 at its end once the trail is full. A trail whose box, grown by
///   half its width, misses the cull rect of the frame's camera
///   ([`Camera2D::cull_rect`](nadir_render::Camera2D::cull_rect)) and of
///   its world views is left out, as sprites are, and so is one of a hidden
///   group. While the game is paused, or the entity's group is stopped, a
///   trail is drawn as at the end of the frame's tick, where the sprites
///   stand.
/// - **Moves.** A trail draws a line from where its entity was to where it
///   is, a teleport too: [`Trail::clear`] forgets the places.
///
/// It is not reflected, so a prefab or a level cannot give it, and it is
/// never saved or hashed (ADR-0125): a loaded entity's trail starts empty.
///
/// ```
/// use nadir::prelude::*;
/// use nadir::Trail;
/// use nadir::render::StripDraw;
///
/// fn exhaust(world: &mut World, glow: Handle<Texture>) {
///     let mut draw = StripDraw::new(glow);
///     draw.blend = SpriteBlend::Additive;
///     // Half a second long, 4 pixels wide at the ship.
///     let trail = Trail::new(draw, 30, 4.0, Color::rgb(255, 160, 64));
///     world
///         .spawn()
///         .with(Transform::at(Vec2::new(100.0, 80.0)))
///         .with(trail);
/// }
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Trail {
    /// How it is drawn: its texture and region, which runs along it once,
    /// its layer, how it sorts, by its first point, and its blend mode.
    pub draw: StripDraw,
    /// How wide it is at its entity, in world pixels: it narrows to 0 at
    /// its end.
    pub width: f32,
    /// Its tint at its entity, sRGB: its alpha falls to 0 at its end.
    pub color: Color,
    ticks: u32,
    /// The places kept, in a ring of `ticks + 1`: the next goes at `next`.
    places: Vec<Vec2>,
    next: usize,
}

impl Trail {
    /// A trail `ticks` long, `width` wide and of `color` at its entity,
    /// drawn as `draw` says. `ticks` is held from 1 to
    /// [`MAX_TRAIL_TICKS`].
    pub fn new(draw: StripDraw, ticks: u32, width: f32, color: Color) -> Self {
        let ticks = ticks.clamp(1, MAX_TRAIL_TICKS);
        Self {
            draw,
            width,
            color,
            ticks,
            places: Vec::with_capacity(ticks as usize + 1),
            next: 0,
        }
    }

    /// How long it is, in ticks: how old its end is.
    pub fn ticks(&self) -> u32 {
        self.ticks
    }

    /// The places it keeps, the newest first: at most
    /// [`Trail::ticks`] and one more.
    pub fn places(&self) -> impl ExactSizeIterator<Item = Vec2> + '_ {
        (0..self.places.len()).map(|age| self.place(age))
    }

    /// Forgets its places, after a teleport: it grows again from where its
    /// entity is.
    pub fn clear(&mut self) {
        self.places.clear();
        self.next = 0;
    }

    /// Keeps `place` as its newest, in place of its oldest once it has
    /// [`Trail::ticks`] and one more; unless `place` is not finite.
    pub(crate) fn record(&mut self, place: Vec2) {
        if !(place.x.is_finite() && place.y.is_finite()) {
            return;
        }
        let ring = self.ticks as usize + 1;
        if self.places.len() < ring {
            self.places.push(place);
        } else {
            self.places[self.next] = place;
        }
        self.next = (self.next + 1) % ring;
    }

    /// The place kept `age` places before the newest, which must be one of
    /// those kept.
    fn place(&self, age: usize) -> Vec2 {
        let ring = self.ticks as usize + 1;
        self.places[(self.next + ring - 1 - age) % ring]
    }

    /// Fills `out` with the points of its strip: `head`, where its entity
    /// is drawn, then its places, each `alpha` of a tick older than the
    /// ticks since it was kept, and once the ring is full, its end between
    /// the two oldest, at `ticks` old.
    fn points(&self, head: Vec2, alpha: f32, out: &mut Vec<StripPoint>) {
        out.clear();
        let ticks = self.ticks as f32;
        let point = |at: Vec2, age: f32| {
            let along = (age / ticks).clamp(0.0, 1.0);
            let left = 1.0 - along;
            let color = Color {
                a: (f32::from(self.color.a) * left).round() as u8,
                ..self.color
            };
            StripPoint::new(at, self.width * left, color, along)
        };
        out.push(point(head, 0.0));
        let kept = self.places.len();
        let full = kept == self.ticks as usize + 1;
        let inner = if full { kept - 1 } else { kept };
        for age in 0..inner {
            out.push(point(self.place(age), age as f32 + alpha));
        }
        if full {
            let end = self.place(kept - 1).lerp(self.place(kept - 2), alpha);
            out.push(point(end, ticks));
        }
    }
}

impl Component for Trail {}

/// The points of the trail being drawn, which `nadir::extract_trails`
/// fills for each in turn: a resource of the engine's, so that a steady
/// frame allocates nothing.
#[derive(Debug, Default)]
pub(crate) struct TrailPoints(Vec<StripPoint>);

/// `nadir::trails`, in the tick's `Input` stage, while the game is not
/// paused: records where the last tick left each entity with a [`Trail`], but
/// those of the stopped groups.
pub(crate) fn record(world: &World, _tick: &Tick) {
    let groups = EntityGroups::new(world);
    let transforms = world.read::<Transform>();
    let mut trails = world.write::<Trail>();
    for (entity, trail) in trails.iter_mut() {
        if let Some(transform) = transforms.get(entity)
            && groups.is_running(entity)
        {
            trail.record(transform.position);
        }
    }
}

/// `nadir::extract_trails`, in the frame's `Extract` stage: draws each
/// [`Trail`] into the [`RenderFrame`]'s strips, unless its group is hidden,
/// or its box misses the cull rect of the frame's camera and of its world
/// views.
pub(crate) fn extract_trails(world: &World, frame: &Frame) {
    let groups = EntityGroups::new(world);
    let transforms = world.read::<Transform>();
    let previous = world.read::<PrevTransform>();
    let parents = world.read::<Parent>();
    let trails = world.read::<Trail>();
    let paused = !crate::states::not_paused(world);
    let virtual_size = world.resource::<Culling>().virtual_size;
    let mut points = world.resource_mut::<TrailPoints>();
    let mut out = world.resource_mut::<RenderFrame>();
    let shown = out.culling(virtual_size);
    for (entity, trail) in trails.iter() {
        if !groups.is_shown(entity) {
            continue;
        }
        // Paused, or stopped, the ticks still run, and each puts the sprites
        // where the last left them: draw the trails as at the end of the tick
        // too.
        let alpha = if paused || !groups.is_running(entity) {
            1.0
        } else {
            frame.alpha
        };
        let Some(place) = drawn(&transforms, &previous, &parents, entity, alpha) else {
            continue;
        };
        trail.points(place.position, alpha, &mut points.0);
        if points.0.len() < 2 {
            continue;
        }
        let reach = Vec2::splat((trail.width * 0.5).max(0.0));
        let mut bounds = Rect::new(place.position, place.position);
        for point in &points.0 {
            bounds = Rect::new(
                bounds.min.min(point.position),
                bounds.max.max(point.position),
            );
        }
        let bounds = Rect::new(bounds.min - reach, bounds.max + reach);
        if shown.shows(trail.draw.layer, bounds) {
            out.strips.push(trail.draw, &points.0);
        }
    }
}

#[cfg(test)]
mod tests;
