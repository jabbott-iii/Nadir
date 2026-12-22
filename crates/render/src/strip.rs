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

//! Strips: runs of points, each with a width, drawn as a band of triangles
//! two vertices a point, and the shapes built on them: lines, circles,
//! arcs, rectangle outlines, convex polygons, rings and sectors
//! (`docs/subsystems/render.md`, "Strips and vector shapes", ADR-0124).
//!
//! A list turns each strip into its vertices as it is pushed, so the
//! renderer only moves them onto the pixel grid and packs them, and a
//! frame that pushes what the last did allocates nothing.

use std::f32::consts::TAU;

use nadir_assets::Handle;
use nadir_core::math::sin_cos;
use nadir_core::{Color, Rect, Vec2};

use crate::sort::sortable_bits;
use crate::view::snap;
use crate::views::Shown;
use crate::{SortMode, SpriteBlend, Texture};

/// The sharpest join a strip miters: the ratio of the miter's length,
/// from the inside of the turn to its tip, to the strip's width, as SVG's
/// `stroke-miterlimit` is. A turn whose miter would be longer, sharper
/// than about 29°, is beveled instead.
pub const STRIP_MITER_LIMIT: f32 = 4.0;

/// How far the segments of a curve may stray from it, in the units of
/// its list: world units, or UI units.
const CURVE_TOLERANCE: f32 = 0.25;

/// The fewest segments of a whole turn of a curve.
const MIN_TURN_SEGMENTS: f32 = 8.0;

/// The most segments of a whole turn of a curve.
const MAX_TURN_SEGMENTS: f32 = 256.0;

/// The `f32`s of one vertex of a strip, in the order of the `strip`
/// shader's attributes (locations 0 to 4):
///
/// | Floats | Location | What |
/// | :- | :- | :- |
/// | 0, 1 | 0 | position, in the pass's units |
/// | 2, 3 | 1 | `u` along the strip, and `v` across it |
/// | 4 to 7 | 2 | the region of the texture: u0, v0, u1, v1 |
/// | 8 to 11 | 3 | color, linear |
/// | 12 | 4 | 1 when the region repeats along `u`, 0 when it stretches |
pub(crate) const STRIP_VERTEX_FLOATS: usize = 13;

/// One point of a strip: [`StripList::push`] takes a run of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripPoint {
    /// Where it is: in the world, or in UI units in a
    /// [`UiList`](crate::UiList).
    pub position: Vec2,
    /// How wide the strip is at it, across its path. Below 0 is 0.
    pub width: f32,
    /// A tint, sRGB, multiplied with the texture in linear light, and
    /// mixed between the points in linear light.
    pub color: Color,
    /// Where it is along the texture's region: from 0 at its start to 1 at
    /// its end for [`StripFill::Stretch`], and one copy each 1 for
    /// [`StripFill::Repeat`].
    pub u: f32,
}

impl StripPoint {
    /// A point at `position`, `width` wide, of `color`, at `u` along the
    /// texture.
    pub fn new(position: Vec2, width: f32, color: Color, u: f32) -> Self {
        Self {
            position,
            width,
            color,
            u,
        }
    }
}

/// How a strip's region of its texture is laid along it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StripFill {
    /// Once, from `u` 0 to 1; a `u` outside them shows the region's edge.
    #[default]
    Stretch,
    /// Again each 1 of `u`, such as a beam's texture that scrolls along it
    /// when its `u`s move.
    Repeat,
}

/// How a strip is drawn: what [`StripList::push`] and
/// [`StripList::shape`] take with its points or its shape.
///
/// The region's top edge, `v` 0, runs along the left of the strip as it
/// goes from its first point to its last, and its bottom edge along the
/// right; `u` runs along it.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripDraw {
    /// The texture, usually an atlas page, or one white texel for a plain
    /// color.
    pub texture: Handle<Texture>,
    /// The region of the texture, normalized: (0, 0) to (1, 1) is all of
    /// it. It is sampled no nearer its edges than the middle of their
    /// texels, so that its neighbors in an atlas never show. A texture
    /// that failed to load shows all of its placeholder instead.
    pub uv: Rect,
    /// Whether the region stretches along the strip once, or repeats.
    pub fill: StripFill,
    /// Higher layers are drawn in front of lower ones.
    pub layer: u8,
    /// How it is ordered within its layer: [`SortMode::YSort`] by the y
    /// of its first point, as a sprite by its feet.
    pub sort: SortMode,
    /// How its color meets what is under it.
    pub blend: SpriteBlend,
}

impl StripDraw {
    /// A strip of all of `texture`, stretched along it, y-sorted in layer
    /// 0, painted over with [`SpriteBlend::Alpha`].
    pub fn new(texture: Handle<Texture>) -> Self {
        Self {
            texture,
            uv: Rect::new(Vec2::ZERO, Vec2::ONE),
            fill: StripFill::Stretch,
            layer: 0,
            sort: SortMode::YSort,
            blend: SpriteBlend::Alpha,
        }
    }
}

/// A vertex of a strip as the renderer draws it, before the strip moves
/// onto the pixel grid: what [`StripList::iter`] gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripVertex {
    /// Where it is: in the world, or in UI units.
    pub position: Vec2,
    /// Where it is along the texture's region.
    pub u: f32,
    /// Where it is across the region: 0 on the strip's left, 1 on its
    /// right.
    pub v: f32,
    /// Its tint, sRGB.
    pub color: Color,
}

/// A shape drawn as a strip: what [`StripList::shape`] and
/// [`UiList::shape`](crate::UiList::shape) take.
///
/// Angles are radians, clockwise on screen from +x. Curves are cut into
/// straight segments that stray at most a quarter of a unit from them (a
/// world unit, or a UI unit), between 8 and 256 a whole turn. A shape
/// whose numbers are not finite, or that has no area (a radius or a width
/// of 0 or less, an arc of no angle), draws nothing.
///
/// Each shape is a line along a path or a fill, which decides how it
/// snaps (ADR-0124), and has a first point, at which it snaps and by
/// whose y it y-sorts.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StripShape<'a> {
    /// A line from `from` to `to`, its ends cut square there: `u` 0 at
    /// `from`, 1 at `to`. A line; its first point is `from`.
    Line {
        /// Its start.
        from: Vec2,
        /// Its end.
        to: Vec2,
        /// Its width.
        width: f32,
        /// Its tint, sRGB.
        color: Color,
    },
    /// Lines through `points`, joined as [`StripList::push`] joins them,
    /// of one width and color: `u` from 0 at the first point to 1 at the
    /// last, by the distance along them. A line; its first point is the
    /// first of `points`.
    Polyline {
        /// The points it goes through, in order.
        points: &'a [Vec2],
        /// Its width.
        width: f32,
        /// Its tint, sRGB.
        color: Color,
    },
    /// A circle's outline, `width` wide, centered on its radius: `u` from 0
    /// to 1 once round it, clockwise from angle 0, and `v` 0 outside. A
    /// width past twice the radius fills the circle. A line; its first
    /// point is the one at angle 0, `center` plus `radius` along x.
    Circle {
        /// Its center.
        center: Vec2,
        /// Its radius, to the middle of the outline.
        radius: f32,
        /// The outline's width.
        width: f32,
        /// Its tint, sRGB.
        color: Color,
    },
    /// An arc of a circle's outline, from the angle `start` to `end`,
    /// clockwise when `end` is greater, its ends cut square: `u` from 0 at
    /// `start` to 1 at `end`. At most a whole turn is drawn. A line; its
    /// first point is the one at `start`.
    Arc {
        /// The circle's center.
        center: Vec2,
        /// Its radius, to the middle of the arc.
        radius: f32,
        /// Where it starts, in radians.
        start: f32,
        /// Where it ends, in radians.
        end: f32,
        /// Its width.
        width: f32,
        /// Its tint, sRGB.
        color: Color,
    },
    /// A rectangle's outline, drawn inside its edges, `width` wide, its
    /// corners mitered: `u` from 0 to 1 once round it, clockwise from the
    /// top-left corner, and `v` 0 at its edges. A width past half the
    /// rectangle fills it. A fill; its first point is its top-left
    /// corner.
    Rect {
        /// The rectangle, its edges the outline's outer edges.
        rect: Rect,
        /// The outline's width.
        width: f32,
        /// Its tint, sRGB.
        color: Color,
    },
    /// A convex polygon, filled: its region spread over the box round it,
    /// as a sprite's over its quad. Its points go round it in either
    /// direction; one that is not convex fills wrongly. A fill; its first
    /// point is the first of `points`.
    Convex {
        /// Its corners, in order round it: three or more.
        points: &'a [Vec2],
        /// Its tint, sRGB.
        color: Color,
    },
    /// A ring, filled from radius `inner` to `outer`: `u` from 0 to 1 once
    /// round it, and `v` 0 outside. An `inner` below 0 is 0, which fills a
    /// circle. A fill; its first point is its center.
    Ring {
        /// Its center.
        center: Vec2,
        /// The radius of its inner edge.
        inner: f32,
        /// The radius of its outer edge.
        outer: f32,
        /// Its tint, sRGB.
        color: Color,
    },
    /// A sector of a circle, filled from its center to its edge between
    /// the angles `start` and `end`, as a shield's bubble: `u` from 0 at
    /// `start` to 1 at `end`, and `v` 0 at its edge. At most a whole turn
    /// is drawn. A fill; its first point is its center.
    Sector {
        /// The circle's center.
        center: Vec2,
        /// Its radius.
        radius: f32,
        /// Where it starts, in radians.
        start: f32,
        /// Where it ends, in radians.
        end: f32,
        /// Its tint, sRGB.
        color: Color,
    },
}

/// How a strip moves onto the pixel grid (ADR-0124).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Snap {
    /// A line: its first point to the center of a pixel.
    Center,
    /// A fill: its first point to the nearest whole pixel, halves up.
    Corner,
}

impl Snap {
    /// The offset that moves `point`, in units of pixels on their grid,
    /// where this snap puts it.
    pub(crate) fn offset(self, point: Vec2) -> Vec2 {
        let target = match self {
            Self::Center => point.floor() + Vec2::splat(0.5),
            Self::Corner => snap(point),
        };
        target - point
    }
}

/// One strip of a list: its draw, its vertices in the list's, and its
/// first point and snap.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Strip {
    draw: StripDraw,
    start: u32,
    end: u32,
    first: Vec2,
    snap: Snap,
}

/// A strip of a list, for the renderer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placed<'a> {
    pub(crate) draw: &'a StripDraw,
    pub(crate) vertices: &'a [StripVertex],
    /// The point it snaps at and y-sorts by.
    pub(crate) first: Vec2,
    pub(crate) snap: Snap,
}

impl Placed<'_> {
    /// Its depth in its layer.
    pub(crate) fn depth(&self) -> u32 {
        match self.draw.sort {
            SortMode::YSort => sortable_bits(self.first.y),
            SortMode::Fixed(depth) => depth,
        }
    }

    /// The box round its vertices, before it moves onto the pixel grid by
    /// less than a pixel's half: a list's strips have two vertices at least.
    pub(crate) fn bounds(&self) -> Rect {
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = Vec2::splat(f32::NEG_INFINITY);
        for vertex in self.vertices {
            min = min.min(vertex.position);
            max = max.max(vertex.position);
        }
        Rect::new(min, max)
    }
}

/// The strips of a frame: [`RenderFrame::strips`](crate::RenderFrame::strips)
/// in the world. Each strip is made into its vertices as it is pushed, into
/// one buffer, so that a frame that pushes what the last did allocates
/// nothing.
///
/// **Order.** The renderer draws each strip by its layer and depth, after
/// the tile layers, sprites, texts and particles of its layer and depth,
/// and strips at one layer and depth in the order they were pushed. Runs
/// of strips of one texture and blend mode with nothing between them are
/// one draw.
///
/// **On the pixel grid** (ADR-0124). Each strip moves as a whole, by the
/// one offset that puts its first point on the center of a virtual pixel,
/// for a line, or on a whole virtual pixel, for a fill ([`StripShape`]), so
/// that it keeps its shape as it moves. A line of an odd whole width
/// through whole coordinates then covers whole pixels.
///
/// **What draws nothing.** A strip whose positions, widths or `u`s are
/// not all finite, whose widths are all 0 or less, or with fewer than two
/// points in different places, draws nothing; nor does a [`StripShape`] with no
/// area.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StripList {
    vertices: Vec<StripVertex>,
    strips: Vec<Strip>,
}

impl StripList {
    /// An empty list.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a strip through `points`, in order, drawn as `draw` says.
    ///
    /// Each point makes two vertices, half its width to either side of the
    /// path. Where the path turns, the two sides meet in a miter, the
    /// point's vertices on the line that halves the turn; a turn whose
    /// miter would be longer than [`STRIP_MITER_LIMIT`] times the width is
    /// beveled, with two pairs of vertices at its point. The ends are cut
    /// square across their points. A point in the same place as the one
    /// before it is left out. Widths, colors and `u`s are mixed between
    /// points, so a strip can narrow to a point and fade.
    pub fn push(&mut self, draw: StripDraw, points: &[StripPoint]) {
        self.add_points(draw, points);
    }

    /// Adds `shape`, drawn as `draw` says.
    pub fn shape(&mut self, draw: StripDraw, shape: StripShape<'_>) {
        self.add_shape(draw, shape);
    }

    /// How many strips there are.
    pub fn len(&self) -> usize {
        self.strips.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.strips.is_empty()
    }

    /// Empties the list, keeping its capacity.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.strips.clear();
    }

    /// The strips, in the order they were added, each with its vertices as
    /// a triangle strip, before it moves onto the pixel grid.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&StripDraw, &[StripVertex])> + '_ {
        (0..self.strips.len()).map(|index| {
            let placed = self.get(index);
            (placed.draw, placed.vertices)
        })
    }

    /// The `index`th strip, which must be one of the list's.
    pub(crate) fn get(&self, index: usize) -> Placed<'_> {
        let strip = &self.strips[index];
        Placed {
            draw: &strip.draw,
            vertices: &self.vertices[strip.start as usize..strip.end as usize],
            first: strip.first,
            snap: strip.snap,
        }
    }

    /// Adds a strip through `points`; its index, or `None` when it draws
    /// nothing.
    pub(crate) fn add_points(&mut self, draw: StripDraw, points: &[StripPoint]) -> Option<u32> {
        self.add(draw, |out| {
            through(out, points.iter().copied()).map(|first| (first, Snap::Center))
        })
    }

    /// Adds `shape`; its index, or `None` when it draws nothing.
    pub(crate) fn add_shape(&mut self, draw: StripDraw, shape: StripShape<'_>) -> Option<u32> {
        self.add(draw, |out| build_shape(out, shape))
    }

    /// Adds the strip `build` makes, which returns its first point and its
    /// snap, or `None` when it makes nothing. A strip whose vertices are
    /// not all finite, or too few for a triangle, is taken back.
    fn add(
        &mut self,
        draw: StripDraw,
        build: impl FnOnce(&mut Vec<StripVertex>) -> Option<(Vec2, Snap)>,
    ) -> Option<u32> {
        let index = u32::try_from(self.strips.len())
            .ok()
            .filter(|&index| index < u32::MAX)?;
        let start = self.vertices.len();
        let built = build(&mut self.vertices).filter(|_| {
            let made = &self.vertices[start..];
            // Each strip is drawn with two more vertices, which join it to
            // the next in one draw; half of u32 leaves room for them.
            made.len() >= 3
                && self.vertices.len() <= (u32::MAX / 2) as usize
                && made.iter().all(|vertex| {
                    vertex.position.x.is_finite()
                        && vertex.position.y.is_finite()
                        && vertex.u.is_finite()
                })
        });
        let Some((first, snap)) = built else {
            self.vertices.truncate(start);
            return None;
        };
        // Both fit, as checked above.
        self.strips.push(Strip {
            draw,
            start: start as u32,
            end: self.vertices.len() as u32,
            first,
            snap,
        });
        Some(index)
    }
}

/// The left of a direction on screen, +y down: a quarter turn
/// counterclockwise.
fn left(direction: Vec2) -> Vec2 {
    Vec2::new(direction.y, -direction.x)
}

/// The direction from `from` to `to`, of length 1, or `None` when they are
/// too close to tell, or too far apart to measure.
fn direction(from: Vec2, to: Vec2) -> Option<Vec2> {
    let offset = to - from;
    let length = offset.length();
    (length > 0.0 && length.is_finite()).then(|| offset / length)
}

/// Adds two vertices, `v` 0 at `left` and 1 at `right`.
fn rung(out: &mut Vec<StripVertex>, left: Vec2, right: Vec2, u: f32, color: Color) {
    out.push(StripVertex {
        position: left,
        u,
        v: 0.0,
        color,
    });
    out.push(StripVertex {
        position: right,
        u,
        v: 1.0,
        color,
    });
}

/// Adds the vertices of a strip through `points`: its first point, or
/// `None` when it draws nothing.
fn through(
    out: &mut Vec<StripVertex>,
    points: impl Iterator<Item = StripPoint> + Clone,
) -> Option<Vec2> {
    let finite = |point: &StripPoint| {
        point.position.x.is_finite()
            && point.position.y.is_finite()
            && point.width.is_finite()
            && point.u.is_finite()
    };
    if !points.clone().all(|point| finite(&point)) || points.clone().all(|point| point.width <= 0.0)
    {
        return None;
    }
    // A point too close to the one kept before it is left out.
    let mut last = None;
    let mut distinct = points.filter(move |point| {
        let keep = last.is_none_or(|last| direction(last, point.position).is_some());
        if keep {
            last = Some(point.position);
        }
        keep
    });
    let first = distinct.next()?;
    let mut next = Some(distinct.next()?);
    let mut before = None;
    let mut at = first;
    loop {
        join(out, before, at, next);
        let Some(after) = next else { break };
        before = Some(at);
        at = after;
        next = distinct.next();
    }
    Some(first.position)
}

/// Adds the vertices of the point `at`, between the points `before` and
/// `after`, at least one of them there and each in another place.
fn join(
    out: &mut Vec<StripVertex>,
    before: Option<StripPoint>,
    at: StripPoint,
    after: Option<StripPoint>,
) {
    let half = at.width.max(0.0) * 0.5;
    let coming = before.and_then(|before| direction(before.position, at.position));
    let going = after.and_then(|after| direction(at.position, after.position));
    let side = |normal: Vec2| normal * half;
    match (coming, going) {
        (Some(coming), Some(going)) => {
            let (from, to) = (left(coming), left(going));
            let sum = from + to;
            // The cosine of half the turn: 1 straight on, 0 turned back.
            let cosine = sum.length() * 0.5;
            if cosine * STRIP_MITER_LIMIT >= 1.0 {
                // On the line that halves the turn, far enough out that the
                // sides of both segments meet there.
                let miter = sum * (half / (2.0 * cosine * cosine));
                rung(
                    out,
                    at.position + miter,
                    at.position - miter,
                    at.u,
                    at.color,
                );
            } else {
                let (a, b) = (side(from), side(to));
                rung(out, at.position + a, at.position - a, at.u, at.color);
                rung(out, at.position + b, at.position - b, at.u, at.color);
            }
        }
        (Some(only), None) | (None, Some(only)) => {
            let normal = side(left(only));
            rung(
                out,
                at.position + normal,
                at.position - normal,
                at.u,
                at.color,
            );
        }
        (None, None) => {}
    }
}

/// How many segments a curve of `radius` through `sweep` radians is cut
/// into: enough that each strays at most [`CURVE_TOLERANCE`] from it, by
/// the sagitta's approximation `angle = sqrt(8 × tolerance / radius)`, which
/// gives the same count on every system.
fn segments(radius: f32, sweep: f32) -> u32 {
    let turns = sweep.abs() / TAU;
    let wanted = (sweep.abs() * (radius / (8.0 * CURVE_TOLERANCE)).sqrt()).ceil();
    let fewest = (MIN_TURN_SEGMENTS * turns).ceil();
    let most = (MAX_TURN_SEGMENTS * turns).ceil();
    // At most 256, as a whole turn is the most drawn.
    wanted.clamp(fewest, most).max(1.0) as u32
}

/// The direction at the `k`th of `n` steps from `start` through `sweep`;
/// the last is the first's again on a whole turn, so it closes exactly.
fn step_direction(start: f32, sweep: f32, k: u32, n: u32) -> Vec2 {
    let k = if k == n && sweep.abs() == TAU { 0 } else { k };
    let (sin, cos) = sin_cos(start + sweep * (k as f32 / n as f32));
    Vec2::new(cos, sin)
}

/// The fraction `k / n`, as `u` along a curve.
fn fraction(k: u32, n: u32) -> f32 {
    k as f32 / n as f32
}

/// Whether every number is finite.
fn all_finite(numbers: &[f32]) -> bool {
    numbers.iter().all(|number| number.is_finite())
}

/// Adds the vertices of `shape`: its first point and its snap, or `None`
/// when it draws nothing.
fn build_shape(out: &mut Vec<StripVertex>, shape: StripShape<'_>) -> Option<(Vec2, Snap)> {
    match shape {
        StripShape::Line {
            from,
            to,
            width,
            color,
        } => {
            let points = [
                StripPoint::new(from, width, color, 0.0),
                StripPoint::new(to, width, color, 1.0),
            ];
            through(out, points.into_iter()).map(|first| (first, Snap::Center))
        }
        StripShape::Polyline {
            points,
            width,
            color,
        } => {
            let total: f32 = points
                .windows(2)
                .map(|pair| pair[0].distance(pair[1]))
                .sum();
            if !(total > 0.0 && total.is_finite()) {
                return None;
            }
            let mut along = 0.0;
            let mut last = points.first().copied();
            let points = points.iter().map(move |&position| {
                along += last.map_or(0.0, |last| last.distance(position));
                last = Some(position);
                StripPoint::new(position, width, color, along / total)
            });
            through(out, points).map(|first| (first, Snap::Center))
        }
        StripShape::Circle {
            center,
            radius,
            width,
            color,
        } => {
            let sweep = TAU;
            arc(out, center, radius, 0.0, sweep, width, color)
                .map(|()| (center + Vec2::new(radius, 0.0), Snap::Center))
        }
        StripShape::Arc {
            center,
            radius,
            start,
            end,
            width,
            color,
        } => {
            if !all_finite(&[start, end]) {
                return None;
            }
            let sweep = (end - start).clamp(-TAU, TAU);
            // Where its first vertices are, on its middle.
            let first = center + step_direction(start, sweep, 0, 1) * radius;
            arc(out, center, radius, start, sweep, width, color).map(|()| (first, Snap::Center))
        }
        StripShape::Rect { rect, width, color } => outline(out, rect, width, color),
        StripShape::Convex { points, color } => convex(out, points, color),
        StripShape::Ring {
            center,
            inner,
            outer,
            color,
        } => {
            // Checked before `max`, which takes a NaN for 0.
            if !all_finite(&[center.x, center.y, inner, outer]) {
                return None;
            }
            let inner = inner.max(0.0);
            if outer <= inner {
                return None;
            }
            let n = segments(outer, TAU);
            for k in 0..=n {
                let direction = step_direction(0.0, TAU, k, n);
                let (far, near) = (center + direction * outer, center + direction * inner);
                rung(out, far, near, fraction(k, n), color);
            }
            Some((center, Snap::Corner))
        }
        StripShape::Sector {
            center,
            radius,
            start,
            end,
            color,
        } => {
            if !all_finite(&[center.x, center.y, radius, start, end]) || radius <= 0.0 {
                return None;
            }
            let sweep = (end - start).clamp(-TAU, TAU);
            if sweep == 0.0 {
                return None;
            }
            let n = segments(radius, sweep);
            for k in 0..=n {
                let edge = center + step_direction(start, sweep, k, n) * radius;
                // The left of a clockwise turn is outside.
                let (a, b) = if sweep > 0.0 {
                    (edge, center)
                } else {
                    (center, edge)
                };
                rung(out, a, b, fraction(k, n), color);
            }
            Some((center, Snap::Corner))
        }
    }
}

/// Adds the vertices of an arc of a circle's outline, through `sweep`
/// radians from `start`: `Some` when it draws.
fn arc(
    out: &mut Vec<StripVertex>,
    center: Vec2,
    radius: f32,
    start: f32,
    sweep: f32,
    width: f32,
    color: Color,
) -> Option<()> {
    if !all_finite(&[center.x, center.y, radius, start, sweep, width])
        || radius <= 0.0
        || width <= 0.0
        || sweep == 0.0
    {
        return None;
    }
    let (outer, inner) = (radius + width * 0.5, (radius - width * 0.5).max(0.0));
    let n = segments(outer, sweep);
    for k in 0..=n {
        let direction = step_direction(start, sweep, k, n);
        let (far, near) = (center + direction * outer, center + direction * inner);
        // The left of a clockwise turn is outside.
        let (a, b) = if sweep > 0.0 {
            (far, near)
        } else {
            (near, far)
        };
        rung(out, a, b, fraction(k, n), color);
    }
    Some(())
}

/// Adds the vertices of a rectangle's outline, inside its edges.
fn outline(
    out: &mut Vec<StripVertex>,
    rect: Rect,
    width: f32,
    color: Color,
) -> Option<(Vec2, Snap)> {
    let (min, max) = (rect.min.min(rect.max), rect.min.max(rect.max));
    let size = max - min;
    if !all_finite(&[min.x, min.y, max.x, max.y, width])
        || width <= 0.0
        || size.x <= 0.0
        || size.y <= 0.0
    {
        return None;
    }
    let inset = Vec2::new(width.min(size.x * 0.5), width.min(size.y * 0.5));
    let (inner_min, inner_max) = (min + inset, max - inset);
    let perimeter = 2.0 * (size.x + size.y);
    let corners = [
        (min, inner_min, 0.0),
        (
            Vec2::new(max.x, min.y),
            Vec2::new(inner_max.x, inner_min.y),
            size.x,
        ),
        (max, inner_max, size.x + size.y),
        (
            Vec2::new(min.x, max.y),
            Vec2::new(inner_min.x, inner_max.y),
            2.0 * size.x + size.y,
        ),
        (min, inner_min, perimeter),
    ];
    for (outer, inner, along) in corners {
        rung(out, outer, inner, along / perimeter, color);
    }
    Some((min, Snap::Corner))
}

/// Adds the vertices of a convex polygon, filled: its corners zigzagged
/// from either end, so that each three in a row are a triangle of it.
fn convex(out: &mut Vec<StripVertex>, points: &[Vec2], color: Color) -> Option<(Vec2, Snap)> {
    let (&first, _) = points.split_first()?;
    let n = points.len();
    if n < 3 || !points.iter().all(|p| all_finite(&[p.x, p.y])) {
        return None;
    }
    let (min, max) = points
        .iter()
        .fold((first, first), |(min, max), &p| (min.min(p), max.max(p)));
    let size = max - min;
    let spread = |at: f32, from: f32, across: f32| {
        if across > 0.0 {
            (at - from) / across
        } else {
            0.0
        }
    };
    for i in 0..n {
        // 0, 1, n − 1, 2, n − 2, 3, …
        let index = if i == 0 {
            0
        } else if i % 2 == 1 {
            i.div_ceil(2)
        } else {
            n - i / 2
        };
        let p = points[index];
        out.push(StripVertex {
            position: p,
            u: spread(p.x, min.x, size.x),
            v: spread(p.y, min.y, size.y),
            color,
        });
    }
    Some((first, Snap::Corner))
}

/// Packs the vertices of `strip`, each at the place `place` gives it, into
/// `out`, with its first and last vertices twice: so that strips packed
/// one after another draw as one triangle strip, the triangles between
/// them having no area. Returns the vertices packed.
pub(crate) fn pack(
    out: &mut Vec<f32>,
    strip: &Placed<'_>,
    placeholder: bool,
    place: impl Fn(Vec2) -> Vec2,
) -> u32 {
    let uv = if placeholder {
        [0.0, 0.0, 1.0, 1.0]
    } else {
        let uv = strip.draw.uv;
        [uv.min.x, uv.min.y, uv.max.x, uv.max.y]
    };
    let fill = match strip.draw.fill {
        StripFill::Stretch => 0.0,
        StripFill::Repeat => 1.0,
    };
    let (Some(first), Some(last)) = (strip.vertices.first(), strip.vertices.last()) else {
        return 0;
    };
    let vertices = std::iter::once(first)
        .chain(strip.vertices)
        .chain(std::iter::once(last));
    for vertex in vertices {
        let at = place(vertex.position);
        let color = vertex.color.to_linear();
        out.extend_from_slice(&[
            at.x, at.y, vertex.u, vertex.v, uv[0], uv[1], uv[2], uv[3], color.r, color.g, color.b,
            color.a, fill,
        ]);
    }
    // A list holds fewer than u32::MAX / 2 vertices.
    strip.vertices.len() as u32 + 2
}

/// A strip of the world whose texture is ready, packed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReadyStrip<K> {
    pub(crate) layer: u8,
    pub(crate) depth: u32,
    pub(crate) texture: K,
    pub(crate) blend: SpriteBlend,
    /// Its vertices in the packed ones.
    pub(crate) start: u32,
    pub(crate) count: u32,
}

/// The world's strips, planned and packed: in draw order, each moved onto
/// the pixel grid. Its lists are reused from frame to frame. `K` is a
/// texture: the renderer's GPU texture, or a test's number.
#[derive(Debug)]
pub(crate) struct StripPass<K> {
    /// (layer, depth, index, texture, placeholder) of each strip whose
    /// texture is ready.
    keys: Vec<(u8, u32, u32, K, bool)>,
    /// The strips drawn, in draw order.
    pub(crate) ready: Vec<ReadyStrip<K>>,
    /// Their vertices, in world units.
    pub(crate) packed: Vec<f32>,
    /// The strips not drawn because their texture is not ready.
    pub(crate) skipped: u32,
}

impl<K: Copy> StripPass<K> {
    pub(crate) fn new() -> Self {
        Self {
            keys: Vec::new(),
            ready: Vec::new(),
            packed: Vec::new(),
            skipped: 0,
        }
    }

    /// Plans and packs `list` at `zoom` virtual pixels a world unit, a whole
    /// number: every strip, or those `shown` shows, if it is given. `texture` finds a strip's texture: `None` while it is not
    /// ready, else the texture and whether it shows that texture's
    /// placeholder.
    pub(crate) fn build(
        &mut self,
        list: &StripList,
        zoom: f32,
        shown: Option<Shown>,
        mut texture: impl FnMut(Handle<Texture>) -> Option<(K, bool)>,
    ) {
        self.keys.clear();
        self.ready.clear();
        self.packed.clear();
        self.skipped = 0;
        // The list holds fewer than u32::MAX strips.
        for (index, strip) in (0u32..).zip(&list.strips) {
            let placed = list.get(index as usize);
            if shown.is_some_and(|shown| !shown.shows(strip.draw.layer, placed.bounds())) {
                continue;
            }
            let Some((texture, placeholder)) = texture(strip.draw.texture) else {
                self.skipped += 1;
                continue;
            };
            let depth = placed.depth();
            self.keys
                .push((strip.draw.layer, depth, index, texture, placeholder));
        }
        self.keys
            .sort_unstable_by_key(|&(layer, depth, index, ..)| (layer, depth, index));
        for &(layer, depth, index, texture, placeholder) in &self.keys {
            let strip = list.get(index as usize);
            // In virtual pixels, the camera's origin is a whole number, so
            // a whole number there is a pixel's edge.
            let offset = strip.snap.offset(strip.first * zoom) * (1.0 / zoom);
            // Fewer than u32::MAX vertices, as the list holds.
            let start = (self.packed.len() / STRIP_VERTEX_FLOATS) as u32;
            let count = pack(&mut self.packed, &strip, placeholder, |at| at + offset);
            self.ready.push(ReadyStrip {
                layer,
                depth,
                texture,
                blend: strip.draw.blend,
                start,
                count,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};
    use std::num::NonZeroU32;

    use nadir_core::GenIndex;

    use super::*;
    use crate::ViewLayers;

    fn handle<T>(index: u32) -> Handle<T> {
        Handle::new(GenIndex::new(index, NonZeroU32::MIN))
    }

    fn draw() -> StripDraw {
        StripDraw::new(handle(1))
    }

    fn point(x: f32, y: f32, width: f32, u: f32) -> StripPoint {
        StripPoint::new(Vec2::new(x, y), width, Color::WHITE, u)
    }

    fn vertex(x: f32, y: f32, u: f32, v: f32) -> StripVertex {
        StripVertex {
            position: Vec2::new(x, y),
            u,
            v,
            color: Color::WHITE,
        }
    }

    /// The vertices of the list's `index`th strip.
    fn vertices(list: &StripList, index: usize) -> Vec<StripVertex> {
        list.get(index).vertices.to_vec()
    }

    fn positions(list: &StripList, index: usize) -> Vec<Vec2> {
        list.get(index)
            .vertices
            .iter()
            .map(|vertex| vertex.position)
            .collect()
    }

    /// Whether `a` is `b` to within a thousandth of a unit.
    #[track_caller]
    fn assert_near(a: Vec2, b: Vec2) {
        assert!(a.distance(b) < 1e-3, "{a:?} is not {b:?}");
    }

    /// The list with only `shape`, which must draw.
    fn shape(shape: StripShape<'_>) -> StripList {
        let mut list = StripList::new();
        list.shape(draw(), shape);
        assert_eq!(list.len(), 1, "{shape:?} draws");
        list
    }

    #[test]
    fn a_straight_strip_has_a_rung_at_each_point_its_width_wide() {
        let mut list = StripList::new();
        list.push(
            draw(),
            &[
                point(0.0, 0.0, 2.0, 0.0),
                point(10.0, 0.0, 2.0, 0.5),
                point(20.0, 0.0, 2.0, 1.0),
            ],
        );
        // Going +x, its left is -y, `v` 0.
        assert_eq!(
            vertices(&list, 0),
            [
                vertex(0.0, -1.0, 0.0, 0.0),
                vertex(0.0, 1.0, 0.0, 1.0),
                vertex(10.0, -1.0, 0.5, 0.0),
                vertex(10.0, 1.0, 0.5, 1.0),
                vertex(20.0, -1.0, 1.0, 0.0),
                vertex(20.0, 1.0, 1.0, 1.0),
            ]
        );
        assert_eq!(list.get(0).first, Vec2::ZERO);
        assert_eq!(list.get(0).snap, Snap::Center);
    }

    #[test]
    fn a_right_angle_is_mitered_at_its_corner() {
        // Right along x, then down: a clockwise turn, its outside on the
        // strip's left.
        let mut list = StripList::new();
        list.push(
            draw(),
            &[
                point(0.0, 0.0, 2.0, 0.0),
                point(10.0, 0.0, 2.0, 0.5),
                point(10.0, 10.0, 2.0, 1.0),
            ],
        );
        let at = positions(&list, 0);
        assert_eq!(at.len(), 6);
        assert_near(at[2], Vec2::new(11.0, -1.0));
        assert_near(at[3], Vec2::new(9.0, 1.0));
        assert_eq!(at[4..], [Vec2::new(11.0, 10.0), Vec2::new(9.0, 10.0)]);
    }

    /// A strip 2 wide along +x to (10, 0), then turned by `degrees`.
    fn turned(degrees: f32) -> Vec<Vec2> {
        let (sin, cos) = sin_cos(degrees.to_radians());
        let mut list = StripList::new();
        list.push(
            draw(),
            &[
                point(0.0, 0.0, 2.0, 0.0),
                point(10.0, 0.0, 2.0, 0.5),
                point(10.0 + 10.0 * cos, 10.0 * sin, 2.0, 1.0),
            ],
        );
        positions(&list, 0)
    }

    #[test]
    fn a_turn_within_the_miter_limit_is_mitered_and_a_sharper_one_beveled() {
        // The miter is 1 / cos(half the turn) widths long, from the inside
        // of the turn to its tip: 3.86 at 150°, within the limit of 4.
        let mitered = turned(150.0);
        assert_eq!(mitered.len(), 6);
        let tip = mitered[2].distance(Vec2::new(10.0, 0.0));
        assert!((tip - 1.0 / 75f32.to_radians().cos()).abs() < 1e-3, "{tip}");
        // 4.13 at 152°, past it: two rungs at the corner, across each
        // segment's end.
        let beveled = turned(152.0);
        assert_eq!(beveled.len(), 8);
        assert_eq!(beveled[2..4], [Vec2::new(10.0, -1.0), Vec2::new(10.0, 1.0)]);
        let (sin, cos) = sin_cos(152f32.to_radians());
        let across = Vec2::new(sin, -cos);
        assert_near(beveled[4], Vec2::new(10.0, 0.0) + across);
        assert_near(beveled[5], Vec2::new(10.0, 0.0) - across);
        // Turned back on itself: beveled, and nothing breaks.
        assert_eq!(turned(180.0).len(), 8);
    }

    #[test]
    fn a_point_in_the_place_of_the_one_before_it_is_left_out() {
        let mut list = StripList::new();
        list.push(
            draw(),
            &[
                point(0.0, 0.0, 2.0, 0.0),
                point(0.0, 0.0, 4.0, 0.1),
                point(10.0, 0.0, 2.0, 0.5),
                point(10.0, 0.0, 2.0, 0.6),
                point(10.0, 0.0, 2.0, 1.0),
            ],
        );
        list.push(
            draw(),
            &[point(0.0, 0.0, 2.0, 0.0), point(10.0, 0.0, 2.0, 0.5)],
        );
        assert_eq!(vertices(&list, 0), vertices(&list, 1));
    }

    #[test]
    fn a_strip_narrows_and_fades_between_its_points() {
        let red = Color::rgb(255, 0, 0);
        let clear = Color::rgba(0, 0, 255, 0);
        let mut list = StripList::new();
        list.push(
            draw(),
            &[
                StripPoint::new(Vec2::ZERO, 4.0, red, 0.0),
                StripPoint::new(Vec2::new(10.0, 0.0), 0.0, clear, 1.0),
            ],
        );
        let made = vertices(&list, 0);
        assert_eq!(
            made.iter()
                .map(|v| (v.position, v.color))
                .collect::<Vec<_>>(),
            [
                (Vec2::new(0.0, -2.0), red),
                (Vec2::new(0.0, 2.0), red),
                (Vec2::new(10.0, 0.0), clear),
                (Vec2::new(10.0, 0.0), clear),
            ]
        );
    }

    #[test]
    fn strips_of_no_width_too_few_points_or_numbers_not_finite_draw_nothing() {
        let nan = f32::NAN;
        let inf = f32::INFINITY;
        let cases: [&[StripPoint]; 12] = [
            &[],
            &[point(1.0, 1.0, 2.0, 0.0)],
            &[point(1.0, 1.0, 2.0, 0.0), point(1.0, 1.0, 2.0, 1.0)],
            &[point(0.0, 0.0, 0.0, 0.0), point(5.0, 0.0, 0.0, 1.0)],
            &[point(0.0, 0.0, -1.0, 0.0), point(5.0, 0.0, -3.0, 1.0)],
            &[point(nan, 0.0, 2.0, 0.0), point(5.0, 0.0, 2.0, 1.0)],
            &[point(0.0, 0.0, 2.0, 0.0), point(5.0, inf, 2.0, 1.0)],
            &[point(0.0, 0.0, nan, 0.0), point(5.0, 0.0, 2.0, 1.0)],
            &[point(0.0, 0.0, 2.0, 0.0), point(5.0, 0.0, inf, 1.0)],
            &[point(0.0, 0.0, 2.0, nan), point(5.0, 0.0, 2.0, 1.0)],
            &[point(0.0, 0.0, 2.0, 0.0), point(5.0, 0.0, 2.0, -inf)],
            // Finite points whose vertices are not: past f32's range.
            &[
                point(f32::MAX, 0.0, f32::MAX, 0.0),
                point(0.0, 0.0, f32::MAX, 1.0),
            ],
        ];
        for points in cases {
            let mut list = StripList::new();
            list.push(draw(), points);
            assert!(list.is_empty(), "{points:?} drew");
            assert!(list.vertices.is_empty(), "{points:?} left vertices");
        }
    }

    #[test]
    fn a_strip_that_draws_nothing_leaves_the_others_as_they_were() {
        let mut list = StripList::new();
        let good = [point(0.0, 0.0, 2.0, 0.0), point(10.0, 0.0, 2.0, 1.0)];
        list.push(draw(), &good);
        list.push(draw(), &[good[0], point(f32::NAN, 0.0, 2.0, 1.0)]);
        list.shape(
            draw(),
            StripShape::Circle {
                center: Vec2::ZERO,
                radius: 0.0,
                width: 1.0,
                color: Color::WHITE,
            },
        );
        list.push(draw(), &good);
        assert_eq!(list.len(), 2);
        assert_eq!(list.vertices.len(), 8);
        assert_eq!(vertices(&list, 0), vertices(&list, 1));
    }

    #[test]
    fn shapes_with_no_area_or_numbers_not_finite_draw_nothing() {
        let (c, nan, w) = (Color::WHITE, f32::NAN, Vec2::new(5.0, 5.0));
        let line = [Vec2::ZERO, Vec2::new(nan, 1.0)];
        let same = [w, w, w];
        let two = [Vec2::ZERO, w];
        let flat_nan = [Vec2::ZERO, w, Vec2::new(0.0, nan)];
        let empty = Rect::new(w, Vec2::new(5.0, 9.0));
        let shapes = [
            StripShape::Line {
                from: w,
                to: w,
                width: 1.0,
                color: c,
            },
            StripShape::Line {
                from: Vec2::ZERO,
                to: w,
                width: 0.0,
                color: c,
            },
            StripShape::Line {
                from: Vec2::ZERO,
                to: Vec2::splat(nan),
                width: 1.0,
                color: c,
            },
            StripShape::Polyline {
                points: &[],
                width: 1.0,
                color: c,
            },
            StripShape::Polyline {
                points: &[w],
                width: 1.0,
                color: c,
            },
            StripShape::Polyline {
                points: &same,
                width: 1.0,
                color: c,
            },
            StripShape::Polyline {
                points: &line,
                width: 1.0,
                color: c,
            },
            StripShape::Polyline {
                points: &two,
                width: -1.0,
                color: c,
            },
            StripShape::Circle {
                center: w,
                radius: 0.0,
                width: 1.0,
                color: c,
            },
            StripShape::Circle {
                center: w,
                radius: 3.0,
                width: 0.0,
                color: c,
            },
            StripShape::Circle {
                center: w,
                radius: f32::INFINITY,
                width: 1.0,
                color: c,
            },
            StripShape::Circle {
                center: Vec2::splat(nan),
                radius: 3.0,
                width: 1.0,
                color: c,
            },
            StripShape::Arc {
                center: w,
                radius: 3.0,
                start: 1.0,
                end: 1.0,
                width: 1.0,
                color: c,
            },
            StripShape::Arc {
                center: w,
                radius: 3.0,
                start: nan,
                end: 1.0,
                width: 1.0,
                color: c,
            },
            StripShape::Arc {
                center: w,
                radius: 3.0,
                start: 0.0,
                end: nan,
                width: 1.0,
                color: c,
            },
            StripShape::Rect {
                rect: empty,
                width: 1.0,
                color: c,
            },
            StripShape::Rect {
                rect: Rect::new(Vec2::ZERO, w),
                width: 0.0,
                color: c,
            },
            StripShape::Rect {
                rect: Rect::new(Vec2::ZERO, w),
                width: nan,
                color: c,
            },
            StripShape::Rect {
                rect: Rect {
                    min: Vec2::new(nan, 0.0),
                    max: w,
                },
                width: 1.0,
                color: c,
            },
            StripShape::Convex {
                points: &two,
                color: c,
            },
            StripShape::Convex {
                points: &flat_nan,
                color: c,
            },
            StripShape::Ring {
                center: w,
                inner: 3.0,
                outer: 3.0,
                color: c,
            },
            StripShape::Ring {
                center: w,
                inner: nan,
                outer: 3.0,
                color: c,
            },
            StripShape::Ring {
                center: w,
                inner: 0.0,
                outer: nan,
                color: c,
            },
            StripShape::Sector {
                center: w,
                radius: 3.0,
                start: 2.0,
                end: 2.0,
                color: c,
            },
            StripShape::Sector {
                center: w,
                radius: 0.0,
                start: 0.0,
                end: 2.0,
                color: c,
            },
            StripShape::Sector {
                center: w,
                radius: 3.0,
                start: 0.0,
                end: nan,
                color: c,
            },
        ];
        for shape in shapes {
            let mut list = StripList::new();
            list.shape(draw(), shape);
            assert!(list.is_empty(), "{shape:?} drew");
            assert!(list.vertices.is_empty(), "{shape:?} left vertices");
        }
    }

    #[test]
    fn a_line_is_a_strip_of_two_points_from_u_0_to_1() {
        let (from, to) = (Vec2::new(1.0, 2.0), Vec2::new(7.0, 10.0));
        let line = shape(StripShape::Line {
            from,
            to,
            width: 3.0,
            color: Color::WHITE,
        });
        let mut list = StripList::new();
        list.push(
            draw(),
            &[
                StripPoint::new(from, 3.0, Color::WHITE, 0.0),
                StripPoint::new(to, 3.0, Color::WHITE, 1.0),
            ],
        );
        assert_eq!(line, list);
        assert_eq!((line.get(0).first, line.get(0).snap), (from, Snap::Center));
    }

    #[test]
    fn a_polyline_runs_u_by_the_distance_along_it() {
        let points = [
            Vec2::ZERO,
            Vec2::new(3.0, 0.0),
            Vec2::new(3.0, 0.0),
            Vec2::new(3.0, 1.0),
        ];
        let list = shape(StripShape::Polyline {
            points: &points,
            width: 1.0,
            color: Color::WHITE,
        });
        let u: Vec<f32> = list.get(0).vertices.iter().map(|v| v.u).collect();
        assert_eq!(u, [0.0, 0.0, 0.75, 0.75, 1.0, 1.0]);
        assert_eq!(
            (list.get(0).first, list.get(0).snap),
            (Vec2::ZERO, Snap::Center)
        );
    }

    #[test]
    fn a_circle_closes_exactly_with_its_outside_on_the_left() {
        let center = Vec2::new(50.0, 40.0);
        let list = shape(StripShape::Circle {
            center,
            radius: 10.0,
            width: 2.0,
            color: Color::WHITE,
        });
        let made = vertices(&list, 0);
        // 15 segments: 2π × √(11 / 2), rounded up, keeps each within a
        // quarter of a unit of the outer edge, of radius 11.
        assert_eq!(made.len(), 2 * 16);
        assert_eq!(made[0], vertex(61.0, 40.0, 0.0, 0.0));
        assert_eq!(made[1], vertex(59.0, 40.0, 0.0, 1.0));
        assert_eq!(made[30].position, made[0].position);
        assert_eq!(made[31].position, made[1].position);
        assert_eq!((made[30].u, made[31].u), (1.0, 1.0));
        for (k, pair) in made.chunks(2).enumerate() {
            assert_eq!(pair[0].u, k as f32 / 15.0);
            assert!((pair[0].position.distance(center) - 11.0).abs() < 1e-4);
            assert!((pair[1].position.distance(center) - 9.0).abs() < 1e-4);
        }
        // A quarter turn on, clockwise on screen: below the center.
        assert!(made[2].position.y > center.y);
        assert_eq!(
            (list.get(0).first, list.get(0).snap),
            (Vec2::new(60.0, 40.0), Snap::Center)
        );
    }

    #[test]
    fn a_curve_has_8_to_256_segments_a_turn() {
        let rungs = |radius: f32| {
            let list = shape(StripShape::Circle {
                center: Vec2::ZERO,
                radius,
                width: 1.0,
                color: Color::WHITE,
            });
            list.get(0).vertices.len() / 2
        };
        assert_eq!(rungs(1.0), 9, "the fewest");
        assert_eq!(rungs(100_000.0), 257, "the most");
        // A width past twice the radius fills it to the center.
        let filled = shape(StripShape::Circle {
            center: Vec2::ONE,
            radius: 2.0,
            width: 10.0,
            color: Color::WHITE,
        });
        assert!(
            filled
                .get(0)
                .vertices
                .chunks(2)
                .all(|pair| pair[1].position == Vec2::ONE)
        );
    }

    #[test]
    fn an_arc_goes_clockwise_from_start_to_end_and_back_when_end_is_less() {
        let arc = |start: f32, end: f32| {
            shape(StripShape::Arc {
                center: Vec2::ZERO,
                radius: 10.0,
                start,
                end,
                width: 2.0,
                color: Color::WHITE,
            })
        };
        let clockwise = arc(0.0, FRAC_PI_2);
        let made = vertices(&clockwise, 0);
        // 2π × √(11 / 2) a turn, a quarter of it rounded up.
        assert_eq!(made.len(), 2 * 5);
        assert_eq!(made[0], vertex(11.0, 0.0, 0.0, 0.0));
        assert_eq!(made[1], vertex(9.0, 0.0, 0.0, 1.0));
        assert_near(made[8].position, Vec2::new(0.0, 11.0));
        assert_near(made[9].position, Vec2::new(0.0, 9.0));
        assert_eq!((made[8].u, made[8].v), (1.0, 0.0));
        assert_eq!(clockwise.get(0).first, Vec2::new(10.0, 0.0));

        // Counterclockwise, its left is inside.
        let back = arc(FRAC_PI_2, 0.0);
        let made = vertices(&back, 0);
        assert_near(made[0].position, Vec2::new(0.0, 9.0));
        assert_near(made[1].position, Vec2::new(0.0, 11.0));
        assert_eq!(made[8].position, Vec2::new(9.0, 0.0));
        assert_eq!(made[9].position, Vec2::new(11.0, 0.0));
        assert_near(back.get(0).first, Vec2::new(0.0, 10.0));

        // Past a whole turn, either way: a whole turn, closed exactly.
        for (start, end) in [(0.0, 10.0), (1.0, -9.0)] {
            let made = vertices(&arc(start, end), 0);
            assert_eq!(made.len(), 2 * 16);
            assert_eq!(made[0].position, made[30].position);
            assert_eq!(made[1].position, made[31].position);
        }
    }

    #[test]
    fn a_rect_outline_is_inside_its_edges_with_mitered_corners() {
        let rect = Rect::new(Vec2::ZERO, Vec2::new(10.0, 6.0));
        let list = shape(StripShape::Rect {
            rect,
            width: 2.0,
            color: Color::WHITE,
        });
        // Round from the top-left, clockwise: 32 round, so `u` 10 / 32 at
        // the top-right.
        assert_eq!(
            vertices(&list, 0),
            [
                vertex(0.0, 0.0, 0.0, 0.0),
                vertex(2.0, 2.0, 0.0, 1.0),
                vertex(10.0, 0.0, 0.3125, 0.0),
                vertex(8.0, 2.0, 0.3125, 1.0),
                vertex(10.0, 6.0, 0.5, 0.0),
                vertex(8.0, 4.0, 0.5, 1.0),
                vertex(0.0, 6.0, 0.8125, 0.0),
                vertex(2.0, 4.0, 0.8125, 1.0),
                vertex(0.0, 0.0, 1.0, 0.0),
                vertex(2.0, 2.0, 1.0, 1.0),
            ]
        );
        assert_eq!(
            (list.get(0).first, list.get(0).snap),
            (Vec2::ZERO, Snap::Corner)
        );
        // Its corners the other way round: the same outline.
        let swapped = shape(StripShape::Rect {
            rect: Rect {
                min: rect.max,
                max: rect.min,
            },
            width: 2.0,
            color: Color::WHITE,
        });
        assert_eq!(swapped, list);
        // Wider than half of it: filled, the inside all at its middle.
        let filled = shape(StripShape::Rect {
            rect,
            width: 5.0,
            color: Color::WHITE,
        });
        let inner: Vec<Vec2> = filled
            .get(0)
            .vertices
            .iter()
            .skip(1)
            .step_by(2)
            .map(|v| v.position)
            .collect();
        assert_eq!(inner, [Vec2::new(5.0, 3.0); 5]);
    }

    #[test]
    fn a_convex_polygon_zigzags_from_either_end_over_its_box() {
        let square = [
            Vec2::ZERO,
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, 4.0),
            Vec2::new(0.0, 4.0),
        ];
        let list = shape(StripShape::Convex {
            points: &square,
            color: Color::WHITE,
        });
        assert_eq!(
            vertices(&list, 0),
            [
                vertex(0.0, 0.0, 0.0, 0.0),
                vertex(4.0, 0.0, 1.0, 0.0),
                vertex(0.0, 4.0, 0.0, 1.0),
                vertex(4.0, 4.0, 1.0, 1.0),
            ]
        );
        assert_eq!(
            (list.get(0).first, list.get(0).snap),
            (Vec2::ZERO, Snap::Corner)
        );
        // Labeled by x: the order taken.
        let order = |n: usize| {
            let points: Vec<Vec2> = (0..n)
                .map(|i| Vec2::new(i as f32, (i % 2) as f32))
                .collect();
            let list = shape(StripShape::Convex {
                points: &points,
                color: Color::WHITE,
            });
            list.get(0)
                .vertices
                .iter()
                .map(|v| v.position.x as usize)
                .collect::<Vec<_>>()
        };
        assert_eq!(order(3), [0, 1, 2]);
        assert_eq!(order(5), [0, 1, 4, 2, 3]);
        assert_eq!(order(6), [0, 1, 5, 2, 4, 3]);
        // A box of no height: `v` 0.
        let flat = [Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::new(2.0, 0.0)];
        let list = shape(StripShape::Convex {
            points: &flat,
            color: Color::WHITE,
        });
        assert!(list.get(0).vertices.iter().all(|v| v.v == 0.0));
    }

    #[test]
    fn a_ring_fills_between_its_radii_and_closes_exactly() {
        let center = Vec2::new(3.0, 4.0);
        let list = shape(StripShape::Ring {
            center,
            inner: 4.0,
            outer: 6.0,
            color: Color::WHITE,
        });
        let made = vertices(&list, 0);
        // 2π × √(6 / 2), rounded up.
        assert_eq!(made.len(), 2 * 12);
        assert_eq!(made[0], vertex(9.0, 4.0, 0.0, 0.0));
        assert_eq!(made[1], vertex(7.0, 4.0, 0.0, 1.0));
        assert_eq!(made[22].position, made[0].position);
        assert_eq!(made[23].position, made[1].position);
        assert_eq!(
            (list.get(0).first, list.get(0).snap),
            (center, Snap::Corner)
        );
        // An inner radius below 0 is 0: a disc.
        let disc = shape(StripShape::Ring {
            center,
            inner: -3.0,
            outer: 6.0,
            color: Color::WHITE,
        });
        assert!(
            disc.get(0)
                .vertices
                .chunks(2)
                .all(|pair| pair[1].position == center)
        );
    }

    #[test]
    fn a_sector_fills_from_its_center_with_its_edge_on_the_left() {
        let sector = |start: f32, end: f32| {
            shape(StripShape::Sector {
                center: Vec2::ZERO,
                radius: 10.0,
                start,
                end,
                color: Color::WHITE,
            })
        };
        let half = sector(0.0, PI);
        let made = vertices(&half, 0);
        // π × √(10 / 2), rounded up.
        assert_eq!(made.len(), 2 * 9);
        assert_eq!(made[0], vertex(10.0, 0.0, 0.0, 0.0));
        assert_eq!(made[1], vertex(0.0, 0.0, 0.0, 1.0));
        assert_near(made[16].position, Vec2::new(-10.0, 0.0));
        assert_eq!(
            (half.get(0).first, half.get(0).snap),
            (Vec2::ZERO, Snap::Corner)
        );
        // Counterclockwise: the center on the left.
        let back = vertices(&sector(PI, 0.0), 0);
        assert_eq!(back[0].position, Vec2::ZERO);
        assert_near(back[1].position, Vec2::new(-10.0, 0.0));
    }

    #[test]
    fn a_line_snaps_to_a_pixel_center_and_a_fill_to_a_whole_pixel() {
        let point = Vec2::new(3.25, -0.75);
        assert_eq!(Snap::Center.offset(point), Vec2::new(0.25, 0.25));
        assert_eq!(Snap::Corner.offset(point), Vec2::new(-0.25, -0.25));
        // Halves go up.
        let tie = Vec2::new(2.5, -0.5);
        assert_eq!(Snap::Center.offset(tie), Vec2::ZERO);
        assert_eq!(Snap::Corner.offset(tie), Vec2::new(0.5, 0.5));
        // Each step of one moves the target by one, across zero too.
        let targets = [-1.75f32, -0.75, 0.25, 1.25].map(|x| {
            let at = Vec2::new(x, 0.0);
            (at + Snap::Center.offset(at)).x
        });
        assert_eq!(targets, [-1.5, -0.5, 0.5, 1.5]);
    }

    #[test]
    fn a_strip_y_sorts_by_its_first_point_or_takes_its_fixed_depth() {
        let mut list = StripList::new();
        list.push(
            draw(),
            &[point(0.0, 30.0, 1.0, 0.0), point(0.0, 10.0, 1.0, 1.0)],
        );
        let mut fixed = draw();
        fixed.sort = SortMode::Fixed(7);
        list.push(
            fixed,
            &[point(0.0, 30.0, 1.0, 0.0), point(0.0, 10.0, 1.0, 1.0)],
        );
        assert_eq!(list.get(0).depth(), sortable_bits(30.0));
        assert_eq!(list.get(1).depth(), 7);
    }

    #[test]
    fn iter_gives_each_strip_with_its_draw_in_the_order_pushed() {
        let mut list = StripList::new();
        let mut second = draw();
        second.layer = 3;
        list.push(
            draw(),
            &[point(0.0, 0.0, 1.0, 0.0), point(1.0, 0.0, 1.0, 1.0)],
        );
        list.shape(
            second,
            StripShape::Convex {
                points: &[Vec2::ZERO, Vec2::ONE, Vec2::new(0.0, 1.0)],
                color: Color::WHITE,
            },
        );
        let all: Vec<(u8, usize)> = list.iter().map(|(draw, v)| (draw.layer, v.len())).collect();
        assert_eq!(all, [(0, 4), (3, 3)]);
        assert_eq!(list.iter().len(), 2);
        list.clear();
        assert!(list.is_empty());
        assert_eq!(list.iter().len(), 0);
    }

    /// A frame's strips: a polyline, a circle and a ring.
    fn fill(list: &mut StripList) {
        list.push(
            draw(),
            &[
                point(0.0, 0.0, 2.0, 0.0),
                point(10.0, 0.0, 2.0, 0.5),
                point(10.0, 10.0, 2.0, 1.0),
            ],
        );
        list.shape(
            draw(),
            StripShape::Circle {
                center: Vec2::splat(40.0),
                radius: 30.0,
                width: 2.0,
                color: Color::WHITE,
            },
        );
        list.shape(
            draw(),
            StripShape::Ring {
                center: Vec2::ZERO,
                inner: 4.0,
                outer: 8.0,
                color: Color::WHITE,
            },
        );
    }

    #[test]
    fn a_list_that_holds_what_it_held_before_allocates_nothing() {
        let mut list = StripList::new();
        fill(&mut list);
        let held = (
            list.vertices.as_ptr(),
            list.vertices.capacity(),
            list.strips.as_ptr(),
            list.strips.capacity(),
        );
        for _ in 0..3 {
            list.clear();
            fill(&mut list);
            let now = (
                list.vertices.as_ptr(),
                list.vertices.capacity(),
                list.strips.as_ptr(),
                list.strips.capacity(),
            );
            assert_eq!(now, held);
        }
    }

    /// Plans `list` at `zoom`, each strip's texture its handle's index,
    /// ready.
    fn pass(list: &StripList, zoom: f32) -> StripPass<u32> {
        let mut pass = StripPass::new();
        pass.build(list, zoom, None, |texture| {
            Some((texture.id().index(), false))
        });
        pass
    }

    /// The packed positions of the strip of `ready`.
    fn packed(pass: &StripPass<u32>, ready: usize) -> Vec<Vec2> {
        let strip = pass.ready[ready];
        let start = strip.start as usize * STRIP_VERTEX_FLOATS;
        let end = start + strip.count as usize * STRIP_VERTEX_FLOATS;
        pass.packed[start..end]
            .chunks(STRIP_VERTEX_FLOATS)
            .map(|f| Vec2::new(f[0], f[1]))
            .collect()
    }

    #[test]
    fn the_pass_orders_strips_by_layer_then_depth_then_as_pushed() {
        let mut list = StripList::new();
        let line = |y: f32| [point(0.0, y, 1.0, 0.0), point(5.0, y, 1.0, 1.0)];
        let layer = |layer: u8, sort: SortMode, texture: u32| {
            let mut draw = StripDraw::new(handle(texture));
            draw.layer = layer;
            draw.sort = sort;
            draw
        };
        list.push(layer(1, SortMode::YSort, 10), &line(50.0));
        list.push(layer(0, SortMode::YSort, 11), &line(80.0));
        list.push(layer(1, SortMode::YSort, 12), &line(20.0));
        list.push(layer(1, SortMode::Fixed(0), 13), &line(90.0));
        list.push(layer(1, SortMode::YSort, 14), &line(20.0));
        let pass = pass(&list, 1.0);
        let order: Vec<u32> = pass.ready.iter().map(|strip| strip.texture).collect();
        assert_eq!(order, [11, 13, 12, 14, 10]);
        // Packed in that order, each 4 vertices and its two joins.
        let starts: Vec<(u32, u32)> = pass.ready.iter().map(|s| (s.start, s.count)).collect();
        assert_eq!(starts, [(0, 6), (6, 6), (12, 6), (18, 6), (24, 6)]);
        assert_eq!(pass.ready[2].depth, sortable_bits(20.0));
        assert_eq!(pass.packed.len(), 30 * STRIP_VERTEX_FLOATS);
    }

    #[test]
    fn the_pass_moves_each_strip_whole_by_its_first_point() {
        let mut list = StripList::new();
        list.push(
            draw(),
            &[point(3.25, 7.75, 1.0, 0.0), point(13.25, 7.75, 1.0, 1.0)],
        );
        list.shape(
            draw(),
            StripShape::Rect {
                rect: Rect::new(Vec2::splat(0.5), Vec2::new(4.5, 2.5)),
                width: 1.0,
                color: Color::WHITE,
            },
        );
        // At zoom 1: the line's middle onto a pixel's center, so it covers
        // the row of pixels from 7 to 8, its first and last vertex twice.
        // It y-sorts after the outline, whose first point is higher.
        let one = pass(&list, 1.0);
        assert_eq!(
            packed(&one, 1),
            [
                Vec2::new(3.5, 7.0),
                Vec2::new(3.5, 7.0),
                Vec2::new(3.5, 8.0),
                Vec2::new(13.5, 7.0),
                Vec2::new(13.5, 8.0),
                Vec2::new(13.5, 8.0),
            ]
        );
        // The outline's corner onto a whole pixel, halves up.
        assert_eq!(packed(&one, 0)[0], Vec2::ONE);
        assert_eq!(packed(&one, 0)[2], Vec2::new(2.0, 2.0));
        // At zoom 2 a world unit is two pixels: the line is already on a
        // center, at (6.5, 15.5), and the corner on a whole pixel.
        let two = pass(&list, 2.0);
        assert_eq!(packed(&two, 1)[0], Vec2::new(3.25, 7.25));
        assert_eq!(packed(&two, 0)[0], Vec2::splat(0.5));
    }

    #[test]
    fn the_pass_packs_the_region_the_fill_and_linear_colors() {
        let mut list = StripList::new();
        let mut repeat = draw();
        repeat.uv = Rect::new(Vec2::new(0.25, 0.5), Vec2::new(0.5, 1.0));
        repeat.fill = StripFill::Repeat;
        list.push(
            repeat,
            &[
                StripPoint::new(Vec2::ZERO, 1.0, Color::rgba(255, 0, 0, 0), 0.0),
                StripPoint::new(Vec2::new(4.0, 0.0), 1.0, Color::WHITE, 3.0),
            ],
        );
        list.push(
            draw(),
            &[point(0.0, 0.0, 1.0, 0.0), point(4.0, 0.0, 1.0, 1.0)],
        );
        let pass = pass(&list, 1.0);
        let f = &pass.packed;
        let floats = STRIP_VERTEX_FLOATS;
        assert_eq!(
            f[2..floats],
            [0.0, 0.0, 0.25, 0.5, 0.5, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0]
        );
        // The last vertex: `u` 3, the right, white.
        let last = &f[5 * floats..6 * floats];
        assert_eq!(
            last[2..],
            [3.0, 1.0, 0.25, 0.5, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0]
        );
        // Stretched, all of the texture.
        let next = &f[6 * floats..7 * floats];
        assert_eq!(next[4..8], [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(next[12], 0.0);
    }

    #[test]
    fn the_pass_leaves_out_a_strip_not_shown_and_does_not_count_it() {
        let shown = Shown {
            rect: Rect::new(Vec2::ZERO, Vec2::splat(10.0)),
            layers: ViewLayers::only(4),
        };
        let mut list = StripList::new();
        let mut add = |texture: u32, layer: u8, x: f32| {
            let mut draw = StripDraw::new(handle(texture));
            draw.layer = layer;
            list.push(
                draw,
                &[point(x, 5.0, 2.0, 0.0), point(x + 3.0, 5.0, 2.0, 1.0)],
            );
        };
        add(0, 4, 9.5);
        // It only touches the edge.
        add(1, 4, 10.0);
        add(2, 5, 1.0);
        // One that is not ready, out of view, is not skipped but unseen;
        // in view, it is skipped.
        add(7, 4, 50.0);
        add(7, 4, 1.0);
        let ready = |texture: Handle<Texture>| {
            Some((texture.id().index(), false)).filter(|&(texture, _)| texture != 7)
        };
        let mut pass = StripPass::new();
        pass.build(&list, 1.0, Some(shown), ready);
        let drawn: Vec<u32> = pass.ready.iter().map(|strip| strip.texture).collect();
        assert_eq!((drawn, pass.skipped), (vec![0], 1));
        pass.build(&list, 1.0, None, ready);
        assert_eq!((pass.ready.len(), pass.skipped), (3, 2));
    }

    #[test]
    fn the_pass_skips_a_strip_not_ready_and_shows_a_failed_ones_placeholder() {
        let mut list = StripList::new();
        let mut region = StripDraw::new(handle(2));
        region.uv = Rect::new(Vec2::splat(0.5), Vec2::ONE);
        list.push(
            StripDraw::new(handle(7)),
            &[point(0.0, 0.0, 1.0, 0.0), point(1.0, 0.0, 1.0, 1.0)],
        );
        list.push(
            region,
            &[point(0.0, 0.0, 1.0, 0.0), point(1.0, 0.0, 1.0, 1.0)],
        );
        let mut pass = StripPass::new();
        pass.build(&list, 1.0, None, |texture| match texture.id().index() {
            7 => None,
            texture => Some((texture, true)),
        });
        assert_eq!((pass.ready.len(), pass.skipped), (1, 1));
        assert_eq!(pass.ready[0].texture, 2);
        assert_eq!(pass.packed[4..8], [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn a_pass_that_packs_what_it_packed_before_allocates_nothing() {
        let mut list = StripList::new();
        fill(&mut list);
        let mut pass = StripPass::new();
        let ready = |texture: Handle<Texture>| Some((texture.id().index(), false));
        pass.build(&list, 2.0, None, ready);
        let held = |pass: &StripPass<u32>| {
            (
                (pass.keys.as_ptr(), pass.keys.capacity()),
                (pass.ready.as_ptr(), pass.ready.capacity()),
                (pass.packed.as_ptr(), pass.packed.capacity()),
            )
        };
        let before = held(&pass);
        for _ in 0..3 {
            pass.build(&list, 2.0, None, ready);
            assert_eq!(held(&pass), before);
        }
    }
}
