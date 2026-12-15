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

//! [`ConvexPolygon`], the shape of a polygon collider, and the
//! [`ShapeError`]s that refuse one; and the overlap tests against a polygon
//! as the world turned it, by the separating axis test.
//!
//! Two convex shapes do not overlap exactly when some line separates them,
//! and for two polygons, or a polygon and a box, such a line runs along one
//! of their edges: so they overlap when neither lies wholly outside an edge
//! of the other. As for boxes and circles, shapes that only touch do not
//! overlap, and a point on an edge is outside.
//!
//! Casts and moves meet a polygon through [`Turned::chord`]: the part of a
//! line inside the polygon grown by the box or circle that moves along it
//! (their Minkowski sum: every place the moving shape's center can be while
//! the two overlap).

use std::cmp::Ordering;
use std::fmt;

use nadir_core::Vec2;

use crate::geometry::{Axis, unit};

/// Why [`ConvexPolygon::new`] refused its points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ShapeError {
    /// Fewer than 3 points.
    TooFewPoints {
        /// How many there were.
        count: usize,
    },
    /// More than [`ConvexPolygon::MAX_POINTS`] points.
    TooManyPoints {
        /// How many there were.
        count: usize,
    },
    /// A point whose coordinates are not both finite.
    NotFinite {
        /// Its place in the list, from 0.
        index: usize,
    },
    /// The points are all on one line, so they enclose no area.
    NoArea,
    /// The points are not convex: a corner turns the other way from the
    /// rest, as where the outline is dented or crosses itself, or does not
    /// turn at all, as at a repeated point or one in the middle of a
    /// straight edge; or the outline goes round more than once.
    NotConvex,
}

impl fmt::Display for ShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooFewPoints { count } => {
                write!(f, "a convex polygon needs at least 3 points, not {count}")
            }
            Self::TooManyPoints { count } => write!(
                f,
                "a convex polygon has at most {} points, not {count}",
                ConvexPolygon::MAX_POINTS
            ),
            Self::NotFinite { index } => write!(f, "point {index} of the polygon is not finite"),
            Self::NoArea => write!(f, "the polygon's points are all on one line"),
            Self::NotConvex => write!(
                f,
                "the polygon's points are not convex: each corner must turn the same way, \
                 and the outline go round once"
            ),
        }
    }
}

impl std::error::Error for ShapeError {}

/// A convex polygon of 3 to [`MAX_POINTS`](Self::MAX_POINTS) points, in
/// pixels from the center of its collider: the shape of
/// [`Shape::Polygon`](crate::Shape::Polygon).
///
/// Convex means that every corner turns the same way, so that a straight
/// line between two points inside it stays inside. A concave outline, such
/// as a ship's hull, is several convex parts, each a collider of its own.
///
/// It holds its points in itself, not on the heap, so it is `Copy` and a
/// collider stays a plain value. The world turns it by its collider's
/// rotation ([`CollisionWorld::rebuild_turned`]) about its center.
///
/// [`CollisionWorld::rebuild_turned`]: crate::CollisionWorld::rebuild_turned
#[derive(Clone, Copy, PartialEq)]
pub struct ConvexPolygon {
    len: u8,
    /// The points, and zeros after them.
    points: [Vec2; Self::MAX_POINTS],
}

impl ConvexPolygon {
    /// The most points a polygon may have: 16 (ADR-0115).
    pub const MAX_POINTS: usize = 16;

    /// The polygon through `points`, in order round it, either way round.
    ///
    /// # Errors
    ///
    /// It checks in this order, and refuses:
    ///
    /// - fewer than 3 points, [`ShapeError::TooFewPoints`];
    /// - more than [`MAX_POINTS`](Self::MAX_POINTS),
    ///   [`ShapeError::TooManyPoints`];
    /// - a point that is not finite, [`ShapeError::NotFinite`];
    /// - points all on one line, [`ShapeError::NoArea`];
    /// - points that are not convex, [`ShapeError::NotConvex`]: a corner
    ///   that turns the other way from the rest, as a dent or a crossing
    ///   makes, or that does not turn at all, as a repeated point or one in
    ///   the middle of an edge makes; or an outline that goes round more
    ///   than once, as a star's does.
    ///
    /// # Examples
    ///
    /// ```
    /// use nadir_collision::{ConvexPolygon, ShapeError};
    /// use nadir_core::Vec2;
    ///
    /// // A wedge 24 px long, its point to the right, counterclockwise on
    /// // screen: kept clockwise.
    /// let wedge = [Vec2::new(-8.0, -6.0), Vec2::new(-8.0, 6.0), Vec2::new(16.0, 0.0)];
    /// let polygon = ConvexPolygon::new(&wedge)?;
    /// assert_eq!(polygon.points(), [wedge[2], wedge[1], wedge[0]]);
    ///
    /// let dented = [
    ///     Vec2::new(0.0, 0.0),
    ///     Vec2::new(8.0, 0.0),
    ///     Vec2::new(4.0, 2.0),
    ///     Vec2::new(8.0, 8.0),
    ///     Vec2::new(0.0, 8.0),
    /// ];
    /// assert_eq!(ConvexPolygon::new(&dented), Err(ShapeError::NotConvex));
    /// # Ok::<(), ShapeError>(())
    /// ```
    pub fn new(points: &[Vec2]) -> Result<Self, ShapeError> {
        let count = points.len();
        if count < 3 {
            return Err(ShapeError::TooFewPoints { count });
        }
        if count > Self::MAX_POINTS {
            return Err(ShapeError::TooManyPoints { count });
        }
        if let Some(index) = points
            .iter()
            .position(|point| !(point.x.is_finite() && point.y.is_finite()))
        {
            return Err(ShapeError::NotFinite { index });
        }
        // In f64, where the products of f32s are exact and nothing
        // overflows, from the first point, so that a polygon far from its
        // center keeps its precision.
        let from_first = |index: usize| {
            let (point, first) = (points[index % count], points[0]);
            (
                f64::from(point.x) - f64::from(first.x),
                f64::from(point.y) - f64::from(first.y),
            )
        };
        let cross = |a: (f64, f64), b: (f64, f64)| a.0 * b.1 - a.1 * b.0;
        // Twice the area, positive when the points run clockwise on screen
        // (+Y down).
        let area: f64 = (1..count - 1)
            .map(|index| cross(from_first(index), from_first(index + 1)))
            .sum();
        let edge = |index: usize| {
            let (from, to) = (from_first(index), from_first(index + 1));
            (to.0 - from.0, to.1 - from.1)
        };
        // How each corner turns: clockwise on screen when positive.
        let turn = |index: usize| cross(edge(index + count - 1), edge(index));
        if area == 0.0 {
            // On one line, no corner turns. A bow tie's two halves cancel
            // too, but its corners turn.
            let flat = (0..count).all(|index| turn(index) == 0.0);
            return Err(if flat {
                ShapeError::NoArea
            } else {
                ShapeError::NotConvex
            });
        }
        // Every corner turns the way the area says, by more than nothing.
        let turns_alike = (0..count).all(|index| turn(index) * area.signum() > 0.0);
        // And the outline goes round once: as the edges' direction turns
        // one way, by less than half a turn at each corner, the sign of
        // their x changes twice a round. Edges straight up or down have no
        // sign of x, and are passed over; the last sign is compared with
        // the first, round the corner.
        let mut flips = 0;
        let (mut first, mut last) = (None, None);
        for index in 0..count {
            let x = edge(index).0;
            if x == 0.0 {
                continue;
            }
            let positive = x > 0.0;
            match last {
                Some(before) if before != positive => flips += 1,
                Some(_) => {}
                None => first = Some(positive),
            }
            last = Some(positive);
        }
        if first != last {
            flips += 1;
        }
        if !turns_alike || flips != 2 {
            return Err(ShapeError::NotConvex);
        }
        let mut polygon = Self {
            len: u8::try_from(count).expect("MAX_POINTS fits in a u8"),
            points: [Vec2::ZERO; Self::MAX_POINTS],
        };
        polygon.points[..count].copy_from_slice(points);
        if area < 0.0 {
            polygon.points[..count].reverse();
        }
        Ok(polygon)
    }

    /// The points, clockwise on screen (+Y down): in the order given, or
    /// the reverse if they were given the other way round.
    pub fn points(&self) -> &[Vec2] {
        &self.points[..usize::from(self.len)]
    }

    /// The distance from the center to the farthest point, grown by 2^-20
    /// of itself, so that the polygon, turned and rounded, stays within it.
    pub(crate) fn radius(&self) -> f32 {
        let farthest = self
            .points()
            .iter()
            .map(|point| point.length_squared())
            .fold(0.0, f32::max)
            .sqrt();
        farthest + farthest / 1_048_576.0
    }
}

impl fmt::Debug for ConvexPolygon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConvexPolygon")
            .field("points", &self.points())
            .finish()
    }
}

/// A polygon as the world turned it at the rebuild: its points relative to
/// its center, clockwise on screen, and the box round them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Turned<'a> {
    pub(crate) points: &'a [Vec2],
    /// The box round the points, relative to the center.
    pub(crate) min: Vec2,
    pub(crate) max: Vec2,
}

impl<'a> Turned<'a> {
    /// `points`, already turned, and the box round them.
    pub(crate) fn new(points: &'a [Vec2]) -> Self {
        let first = points.first().copied().unwrap_or(Vec2::ZERO);
        let (min, max) = points.iter().fold((first, first), |(min, max), &point| {
            (min.min(point), max.max(point))
        });
        Self { points, min, max }
    }

    /// Each edge's start, and its outward normal (not of unit length).
    fn edges(self) -> impl Iterator<Item = (Vec2, Vec2)> + 'a {
        let points = self.points;
        points.iter().enumerate().map(move |(index, &from)| {
            let to = points[(index + 1) % points.len()];
            let along = to - from;
            // Clockwise on screen, the outside is a quarter turn
            // counterclockwise from the edge.
            (from, Vec2::new(along.y, -along.x))
        })
    }

    /// Whether the polygon overlaps the box from `min` to `max`, both
    /// relative to its center: neither the box's axes nor an edge of the
    /// polygon separates them. Either corner may be infinite.
    pub(crate) fn overlaps_rect(self, min: Vec2, max: Vec2) -> bool {
        let (lo, hi) = (self.min, self.max);
        if !(lo.x < max.x && hi.x > min.x && lo.y < max.y && hi.y > min.y) {
            return false;
        }
        // The box's nearest reach toward the inside of each edge, from the
        // edge's start: the box is wholly outside the edge when it is not
        // below 0. A zero component of the normal adds nothing, so that an
        // infinite corner never makes 0 × ∞.
        let nearest = |normal: f32, low: f32, high: f32, from: f32| {
            if normal > 0.0 {
                normal * (low - from)
            } else if normal < 0.0 {
                normal * (high - from)
            } else {
                0.0
            }
        };
        self.edges().all(|(from, normal)| {
            nearest(normal.x, min.x, max.x, from.x) + nearest(normal.y, min.y, max.y, from.y) < 0.0
        })
    }

    /// Whether the polygon overlaps `other`, whose center is `apart` from
    /// its own: neither the boxes round them nor an edge of either
    /// separates them.
    pub(crate) fn overlaps_polygon(self, other: Turned<'_>, apart: Vec2) -> bool {
        let boxes_apart = !(self.min.x < other.max.x + apart.x
            && self.max.x > other.min.x + apart.x
            && self.min.y < other.max.y + apart.y
            && self.max.y > other.min.y + apart.y);
        !boxes_apart
            && !outside_an_edge(self, other, apart)
            && !outside_an_edge(other, self, -apart)
    }

    /// Whether the polygon overlaps the circle of `radius` round `center`,
    /// relative to its own center: the circle's center is inside it, or
    /// nearer its outline than the radius.
    pub(crate) fn overlaps_circle(self, center: Vec2, radius: f32) -> bool {
        let inside = self
            .edges()
            .all(|(from, normal)| normal.dot(center - from) < 0.0);
        inside || self.outline_distance_squared(center) < radius * radius
    }

    /// The distance from `point`, relative to the center, to the polygon: 0
    /// inside it or on its outline.
    pub(crate) fn distance_to(self, point: Vec2) -> f32 {
        let inside = self
            .edges()
            .all(|(from, normal)| normal.dot(point - from) <= 0.0);
        if inside {
            0.0
        } else {
            self.outline_distance_squared(point).sqrt()
        }
    }

    /// The squared distance from `point` to the nearest point of the
    /// outline.
    fn outline_distance_squared(self, point: Vec2) -> f32 {
        self.edges()
            .map(|(from, normal)| {
                // The edge runs from `from` along a quarter turn clockwise of
                // its outward normal.
                let along = Vec2::new(-normal.y, normal.x);
                let length = along.length_squared();
                let t = if length > 0.0 {
                    ((point - from).dot(along) / length).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (point - (from + along * t)).length_squared()
            })
            .fold(f32::INFINITY, f32::min)
    }
}

/// What a polygon is grown by, for a cast or a move: the shape moving
/// along the line, whose center stays outside the grown polygon while the
/// two do not overlap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Grow {
    /// A box of this half size, as a segment (of no size) or a moving box
    /// is: each edge moves out by the box's reach along its normal, and
    /// the box's sides add four more edges, along the axes, at the
    /// polygon's farthest points.
    Box(Vec2),
    /// A circle of this radius: each edge moves out by the radius, with a
    /// round corner of the radius at each point.
    Circle(f32),
}

/// Where a line enters a grown polygon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Entry {
    /// Through the edge from point `i` to the next, moved out.
    Edge(usize),
    /// Through the round corner at point `i`.
    Corner(usize),
    /// Through a side of a box, facing this unit normal along an axis:
    /// the box's side meets the polygon's point farthest that way.
    Side(Vec2),
}

/// The part of a line inside a grown polygon, from `enter` to `exit`, as
/// distances along the line from its origin, and where it enters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Chord {
    pub(crate) enter: f32,
    pub(crate) exit: f32,
    pub(crate) entry: Entry,
}

impl Turned<'_> {
    /// The part of the line through `origin`, relative to the center,
    /// along the unit vector `direction`, inside the polygon grown by
    /// `grow`; `None` if the line misses it, or only touches it.
    ///
    /// It clips the line against each edge moved out (the Cyrus–Beck
    /// algorithm), and a box's sides. For a circle, an end of the line
    /// past the end of its edge is on the round corner there, if the line
    /// meets that corner at all: the grown polygon is convex, so a line
    /// that crosses an edge's line beyond the edge, in the wedge between
    /// two edges moved out, enters it only through the corner's arc.
    ///
    /// `graze` is the tolerance of casts, [`EPSILON`](crate::EPSILON), or 0
    /// for moves, which check it across their motion themselves:
    ///
    /// - a line exactly along an edge, or a box's side, misses it unless it
    ///   is more than `graze` inside it;
    /// - a line that passes through one round corner alone misses it
    ///   unless it passes more than `graze` inside the corner's circle.
    pub(crate) fn chord(
        self,
        origin: Vec2,
        direction: Vec2,
        grow: Grow,
        graze: f32,
    ) -> Option<Chord> {
        let mut enter = f32::NEG_INFINITY;
        let mut exit = f32::INFINITY;
        let mut entry = Entry::Edge(0);
        let mut leave = 0;
        for (index, (from, normal)) in self.edges().enumerate() {
            // An edge that turning rounded to nothing faces no way.
            if normal == Vec2::ZERO {
                continue;
            }
            let lift = match grow {
                Grow::Box(half) => normal.x.abs() * half.x + normal.y.abs() * half.y,
                Grow::Circle(radius) => radius * normal.length(),
            };
            // How far outside the edge moved out the origin is, times the
            // normal's length; and how fast the line leaves it.
            let outside = normal.dot(origin - from) - lift;
            let toward = normal.dot(direction);
            if toward == 0.0 {
                if outside >= -graze * normal.length() {
                    return None;
                }
                continue;
            }
            let at = -outside / toward;
            if toward < 0.0 {
                if at > enter {
                    enter = at;
                    entry = Entry::Edge(index);
                }
            } else if at < exit {
                exit = at;
                leave = index;
            }
        }
        if let Grow::Box(half) = grow {
            for axis in [Axis::X, Axis::Y] {
                let low = axis.of(self.min) - axis.of(half);
                let high = axis.of(self.max) + axis.of(half);
                let (from, step) = (axis.of(origin), axis.of(direction));
                if step == 0.0 {
                    if !(from > low + graze && from < high - graze) {
                        return None;
                    }
                    continue;
                }
                let (near, far) = if step > 0.0 {
                    ((low - from) / step, (high - from) / step)
                } else {
                    ((high - from) / step, (low - from) / step)
                };
                if near > enter {
                    enter = near;
                    entry = Entry::Side(axis.unit(-step.signum()));
                }
                exit = exit.min(far);
            }
        }
        // Written so that a polygon or a line that is not a number misses.
        if !(enter > f32::NEG_INFINITY && enter < exit) {
            return None;
        }
        if let Grow::Circle(radius) = grow
            && radius > 0.0
            && let Entry::Edge(first) = entry
        {
            let (enter, near) = self.rounded(origin, direction, enter, first, radius, true)?;
            let (exit, far) = self.rounded(origin, direction, exit, leave, radius, false)?;
            if let (Some((corner, nearest)), Some((other, _))) = (near, far)
                && corner == other
                && radius - nearest <= graze
            {
                return None;
            }
            // Compared so that ends that are not numbers miss too.
            if enter.partial_cmp(&exit) != Some(Ordering::Less) {
                return None;
            }
            let entry = near.map_or(entry, |(corner, _)| Entry::Corner(corner));
            return Some(Chord { enter, exit, entry });
        }
        Some(Chord { enter, exit, entry })
    }

    /// Where the line through `origin` along `direction` crosses the
    /// polygon grown by `radius` at the end that crosses the edge `edge`
    /// moved out, `at` along the line: there, if that is beside the edge;
    /// else on the round corner at the end of the edge it is past, where
    /// the line enters the corner's circle if `entering`, or leaves it.
    /// With the distance, that corner and how near the line passes its
    /// point; `None` if the line misses the corner.
    fn rounded(
        self,
        origin: Vec2,
        direction: Vec2,
        at: f32,
        edge: usize,
        radius: f32,
        entering: bool,
    ) -> Option<(f32, Option<(usize, f32)>)> {
        let count = self.points.len();
        let from = self.points[edge];
        let along = self.points[(edge + 1) % count] - from;
        let past = (origin + direction * at - from).dot(along);
        let corner = if past < 0.0 {
            edge
        } else if past > along.length_squared() {
            (edge + 1) % count
        } else {
            return Some((at, None));
        };
        // From the point of the line nearest the corner, as for a circle's
        // cast, so that a long line keeps its precision.
        let start = origin - self.points[corner];
        let middle = -start.dot(direction);
        let nearest = (start + direction * middle).length();
        if nearest.partial_cmp(&radius) != Some(Ordering::Less) {
            return None;
        }
        let half = ((radius - nearest) * (radius + nearest)).sqrt();
        let at = if entering {
            middle - half
        } else {
            middle + half
        };
        Some((at, Some((corner, nearest))))
    }

    /// Edge `index`'s outward normal, of the edge's length.
    fn normal(self, index: usize) -> Vec2 {
        let count = self.points.len();
        let along = self.points[(index + 1) % count] - self.points[index];
        Vec2::new(along.y, -along.x)
    }

    /// The unit normal of the grown polygon where a line enters it at
    /// `entry`, facing out, the line's point there being `at`, relative to
    /// the center.
    pub(crate) fn entry_normal(self, entry: Entry, at: Vec2) -> Vec2 {
        match entry {
            Entry::Edge(index) => unit(self.normal(index)),
            Entry::Corner(index) => unit(at - self.points[index]),
            Entry::Side(normal) => normal,
        }
    }

    /// The index of the point farthest along `direction`: of two as far,
    /// the first.
    pub(crate) fn farthest(self, direction: Vec2) -> usize {
        let mut best = 0;
        for (index, point) in self.points.iter().enumerate() {
            if point.dot(direction) > self.points[best].dot(direction) {
                best = index;
            }
        }
        best
    }

    /// The edge that a line entering at `entry`, whose unit normal there
    /// is `normal`, meets: the edge itself, or at a point (a round corner,
    /// or the point a box's side meets) the one of the two edges there
    /// whose normal is nearer `normal`, the one from the point if they are
    /// as near.
    pub(crate) fn edge_at(self, entry: Entry, normal: Vec2) -> usize {
        let corner = match entry {
            Entry::Edge(index) => return index,
            Entry::Corner(index) => index,
            Entry::Side(side) => self.farthest(side),
        };
        let count = self.points.len();
        let before = (corner + count - 1) % count;
        let facing = |edge: usize| {
            let edge_normal = self.normal(edge);
            edge_normal.dot(normal) / edge_normal.length()
        };
        if facing(before) > facing(corner) {
            before
        } else {
            corner
        }
    }

    /// Where a box of half size `half` touches the polygon, which it meets
    /// with the unit `normal`, facing the box, the polygon's center being
    /// `apart` from the box's; relative to the box's center.
    ///
    /// The polygon's points farthest along `normal` meet the box's corners
    /// farthest the other way, any within [`EPSILON`](crate::EPSILON) of
    /// the farthest counting as farthest too. Where either side has one,
    /// it is that point or corner, exactly. Where both have two, an edge
    /// meets a side along it, and it is the middle of where the two meet,
    /// on the line of the polygon's farthest point: so too for an edge
    /// that the turn's rounding left nearly, not quite, level with the
    /// side.
    pub(crate) fn touch(self, apart: Vec2, half: Vec2, normal: Vec2) -> Vec2 {
        let (mut farthest, mut reach) = (Vec2::ZERO, f32::NEG_INFINITY);
        for &point in self.points {
            let point = point + apart;
            if point.dot(normal) > reach {
                (farthest, reach) = (point, point.dot(normal));
            }
        }
        let corners = [
            Vec2::new(-half.x, -half.y),
            Vec2::new(half.x, -half.y),
            Vec2::new(half.x, half.y),
            Vec2::new(-half.x, half.y),
        ];
        let (mut nearest, mut near) = (Vec2::ZERO, f32::INFINITY);
        for corner in corners {
            if corner.dot(normal) < near {
                (nearest, near) = (corner, corner.dot(normal));
            }
        }
        // Where each runs across the normal.
        let across = normal.perp();
        let (low, high) = span(
            self.points
                .iter()
                .map(|&point| point + apart)
                .filter(|point| point.dot(normal) >= reach - crate::EPSILON),
            across,
        );
        if low == high {
            return farthest;
        }
        let (from, to) = span(
            corners
                .into_iter()
                .filter(|corner| corner.dot(normal) <= near + crate::EPSILON),
            across,
        );
        if from == to {
            return nearest;
        }
        // Halved before they are added, as rounding may leave the two
        // apart: then the middle of the gap between them.
        let middle = low.max(from) * 0.5 + high.min(to) * 0.5;
        across * middle + normal * reach
    }
}

/// The least and greatest dot products of `points` with `across`.
fn span(points: impl Iterator<Item = Vec2>, across: Vec2) -> (f32, f32) {
    points.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), point| {
        let at = point.dot(across);
        (low.min(at), high.max(at))
    })
}

/// Whether `other`, its center `apart` from `polygon`'s, lies wholly
/// outside one of `polygon`'s edges, touching it at most.
fn outside_an_edge(polygon: Turned<'_>, other: Turned<'_>, apart: Vec2) -> bool {
    polygon.edges().any(|(from, normal)| {
        let start = apart - from;
        other
            .points
            .iter()
            .all(|&point| normal.dot(point + start) >= 0.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    /// A square of half size `half`, clockwise on screen from its top-left.
    fn square(half: f32) -> [Vec2; 4] {
        [
            v(-half, -half),
            v(half, -half),
            v(half, half),
            v(-half, half),
        ]
    }

    #[test]
    fn a_polygon_keeps_its_points_clockwise() {
        let clockwise = square(2.0);
        let polygon = ConvexPolygon::new(&clockwise).expect("a square is convex");
        assert_eq!(polygon.points(), clockwise);
        // Given counterclockwise, from the bottom-left: kept in the reverse
        // order, from the top-left.
        let mut counter = clockwise;
        counter.reverse();
        let polygon = ConvexPolygon::new(&counter).expect("either way round");
        assert_eq!(polygon.points(), clockwise);
        assert_eq!(
            format!("{polygon:?}"),
            "ConvexPolygon { points: [Vec2 { x: -2.0, y: -2.0 }, Vec2 { x: 2.0, y: -2.0 }, \
             Vec2 { x: 2.0, y: 2.0 }, Vec2 { x: -2.0, y: 2.0 }] }"
        );
    }

    /// `count` points round a circle of radius 10, clockwise on screen.
    fn round(count: usize) -> Vec<Vec2> {
        (0..count)
            .map(|index| {
                let angle = index as f32 / count as f32 * std::f32::consts::TAU;
                v(10.0, 0.0).rotate(angle)
            })
            .collect()
    }

    #[test]
    fn three_to_sixteen_points_make_a_polygon() {
        for count in 3..=ConvexPolygon::MAX_POINTS {
            let points = round(count);
            let polygon = ConvexPolygon::new(&points).expect("a regular polygon is convex");
            assert_eq!(polygon.points(), points, "{count}");
        }
        assert_eq!(ConvexPolygon::MAX_POINTS, 16);
    }

    #[test]
    fn fewer_than_three_points_are_refused() {
        assert_eq!(
            ConvexPolygon::new(&[]),
            Err(ShapeError::TooFewPoints { count: 0 })
        );
        assert_eq!(
            ConvexPolygon::new(&[v(0.0, 0.0), v(4.0, 0.0)]),
            Err(ShapeError::TooFewPoints { count: 2 })
        );
    }

    #[test]
    fn more_than_sixteen_points_are_refused() {
        assert_eq!(
            ConvexPolygon::new(&round(17)),
            Err(ShapeError::TooManyPoints { count: 17 })
        );
        // Before their values are looked at.
        assert_eq!(
            ConvexPolygon::new(&[v(f32::NAN, 0.0); 40]),
            Err(ShapeError::TooManyPoints { count: 40 })
        );
    }

    #[test]
    fn a_point_that_is_not_finite_is_refused() {
        let mut points = square(2.0);
        points[2] = v(2.0, f32::INFINITY);
        assert_eq!(
            ConvexPolygon::new(&points),
            Err(ShapeError::NotFinite { index: 2 })
        );
        points[1] = v(f32::NAN, -2.0);
        assert_eq!(
            ConvexPolygon::new(&points),
            Err(ShapeError::NotFinite { index: 1 })
        );
        points = square(2.0);
        points[0].x = f32::NEG_INFINITY;
        assert_eq!(
            ConvexPolygon::new(&points),
            Err(ShapeError::NotFinite { index: 0 })
        );
    }

    #[test]
    fn points_on_one_line_are_refused() {
        let line = [v(0.0, 0.0), v(1.0, 1.0), v(3.0, 3.0), v(-2.0, -2.0)];
        assert_eq!(ConvexPolygon::new(&line), Err(ShapeError::NoArea));
        assert_eq!(
            ConvexPolygon::new(&[v(5.0, 5.0); 3]),
            Err(ShapeError::NoArea)
        );
        // Far from the center, where f32 sums would lose the area's sign.
        let far = [v(1e7, 1e7), v(1e7 + 1.0, 1e7), v(1e7 + 2.0, 1e7)];
        assert_eq!(ConvexPolygon::new(&far), Err(ShapeError::NoArea));
    }

    #[test]
    fn points_that_are_not_convex_are_refused() {
        // A dent in the right side.
        let dented = [
            v(0.0, 0.0),
            v(8.0, 0.0),
            v(4.0, 4.0),
            v(8.0, 8.0),
            v(0.0, 8.0),
        ];
        assert_eq!(ConvexPolygon::new(&dented), Err(ShapeError::NotConvex));
        // A corner that does not turn: a repeated point, and a point in the
        // middle of an edge.
        let repeated = [v(0.0, 0.0), v(8.0, 0.0), v(8.0, 0.0), v(8.0, 8.0)];
        assert_eq!(ConvexPolygon::new(&repeated), Err(ShapeError::NotConvex));
        let straight = [v(0.0, 0.0), v(4.0, 0.0), v(8.0, 0.0), v(8.0, 8.0)];
        assert_eq!(ConvexPolygon::new(&straight), Err(ShapeError::NotConvex));
        // A star: every corner turns the same way, but it goes round twice.
        let star: Vec<Vec2> = (0..5)
            .map(|index| v(10.0, 0.0).rotate(index as f32 * 2.0 * std::f32::consts::TAU / 5.0))
            .collect();
        assert_eq!(ConvexPolygon::new(&star), Err(ShapeError::NotConvex));
        // A bow tie crosses itself: its halves' areas cancel, or not.
        let bow = [v(0.0, 0.0), v(8.0, 8.0), v(8.0, 0.0), v(0.0, 8.0)];
        assert_eq!(ConvexPolygon::new(&bow), Err(ShapeError::NotConvex));
        let lopsided = [v(0.0, 0.0), v(8.0, 8.0), v(8.0, 0.0), v(0.0, 6.0)];
        assert_eq!(ConvexPolygon::new(&lopsided), Err(ShapeError::NotConvex));
    }

    #[test]
    fn the_first_edge_straight_down_still_counts_one_round() {
        // Its first edge has no x to compare: the last edge's sign is
        // compared with the second's.
        let wedge = [v(-8.0, -6.0), v(-8.0, 6.0), v(16.0, 0.0)];
        let polygon = ConvexPolygon::new(&wedge).expect("a triangle is convex");
        assert_eq!(polygon.points(), [wedge[2], wedge[1], wedge[0]]);
    }

    #[test]
    fn errors_say_what_is_wrong() {
        let messages = [
            (
                ShapeError::TooFewPoints { count: 2 },
                "a convex polygon needs at least 3 points, not 2",
            ),
            (
                ShapeError::TooManyPoints { count: 17 },
                "a convex polygon has at most 16 points, not 17",
            ),
            (
                ShapeError::NotFinite { index: 4 },
                "point 4 of the polygon is not finite",
            ),
            (
                ShapeError::NoArea,
                "the polygon's points are all on one line",
            ),
            (
                ShapeError::NotConvex,
                "the polygon's points are not convex: each corner must turn the same way, \
                 and the outline go round once",
            ),
        ];
        for (error, message) in messages {
            assert_eq!(error.to_string(), message);
        }
    }

    #[test]
    fn the_radius_holds_the_farthest_point() {
        let polygon =
            ConvexPolygon::new(&[v(3.0, 4.0), v(-1.0, 0.0), v(0.0, -2.0)]).expect("a triangle");
        assert_eq!(polygon.radius(), 5.0 + 5.0 / 1_048_576.0);
    }

    /// The square of half size `half` as the world keeps it.
    fn turned(points: &[Vec2]) -> Turned<'_> {
        Turned::new(points)
    }

    #[test]
    fn touching_is_not_overlapping() {
        let a = square(1.0);
        let a = turned(&a);
        // A square beside it, edge to edge, and one sunk a little.
        assert!(!a.overlaps_polygon(a, v(2.0, 0.0)));
        assert!(a.overlaps_polygon(a, v(1.99, 0.0)));
        // Corner to corner.
        assert!(!a.overlaps_polygon(a, v(2.0, 2.0)));
        // A diamond whose point touches the square's right edge.
        let diamond = [v(0.0, -1.0), v(1.0, 0.0), v(0.0, 1.0), v(-1.0, 0.0)];
        let diamond = turned(&diamond);
        assert!(!a.overlaps_polygon(diamond, v(2.0, 0.0)));
        assert!(!diamond.overlaps_polygon(a, v(-2.0, 0.0)));
        assert!(a.overlaps_polygon(diamond, v(1.999, 0.0)));
        // Two diamonds edge to edge, where the boxes overlap but an edge
        // separates them.
        assert!(!diamond.overlaps_polygon(diamond, v(1.0, 1.0)));
        assert!(diamond.overlaps_polygon(diamond, v(0.999, 0.999)));
    }

    #[test]
    fn a_box_is_found_by_the_polygon_s_edges_and_the_box_s_axes() {
        let diamond = [v(0.0, -4.0), v(4.0, 0.0), v(0.0, 4.0), v(-4.0, 0.0)];
        let diamond = turned(&diamond);
        // In the diamond's box, past its edge: only the edge separates.
        assert!(!diamond.overlaps_rect(v(3.0, 2.0), v(4.0, 4.0)));
        assert!(!diamond.overlaps_rect(v(2.0, 2.0), v(3.0, 3.0)));
        assert!(diamond.overlaps_rect(v(1.9, 1.9), v(3.0, 3.0)));
        // Beside the box, a point touching each side: only the box's axes
        // separate, as no edge of the diamond does.
        assert!(!diamond.overlaps_rect(v(4.0, -1.0), v(5.0, 1.0)));
        assert!(diamond.overlaps_rect(v(3.9, -1.0), v(5.0, 1.0)));
        assert!(!diamond.overlaps_rect(v(-5.0, -1.0), v(-4.0, 1.0)));
        assert!(diamond.overlaps_rect(v(-5.0, -1.0), v(-3.9, 1.0)));
        assert!(!diamond.overlaps_rect(v(-1.0, 4.0), v(1.0, 5.0)));
        assert!(diamond.overlaps_rect(v(-1.0, 3.9), v(1.0, 5.0)));
        assert!(!diamond.overlaps_rect(v(-1.0, -5.0), v(1.0, -4.0)));
        assert!(diamond.overlaps_rect(v(-1.0, -5.0), v(1.0, -3.9)));
        // A point is a box of no size: outside on an edge or a corner.
        assert!(diamond.overlaps_rect(v(1.0, 1.0), v(1.0, 1.0)));
        assert!(!diamond.overlaps_rect(v(2.0, 2.0), v(2.0, 2.0)));
        assert!(!diamond.overlaps_rect(v(4.0, 0.0), v(4.0, 0.0)));
        // A box reaching to infinity keeps to its edges.
        let inf = f32::INFINITY;
        assert!(diamond.overlaps_rect(v(-inf, -inf), v(inf, inf)));
        assert!(diamond.overlaps_rect(v(3.0, -inf), v(inf, inf)));
        assert!(!diamond.overlaps_rect(v(4.0, -inf), v(inf, inf)));
        assert!(!diamond.overlaps_rect(v(2.0, 2.0), v(inf, inf)));
    }

    #[test]
    fn a_circle_overlaps_by_its_distance_to_the_outline() {
        let a = square(2.0);
        let a = turned(&a);
        // Beside an edge, and off a corner, just touching and just in.
        assert!(!a.overlaps_circle(v(5.0, 0.0), 3.0));
        assert!(a.overlaps_circle(v(5.0, 0.0), 3.01));
        assert!(!a.overlaps_circle(v(5.0, 6.0), 5.0));
        assert!(a.overlaps_circle(v(5.0, 6.0), 5.01));
        // A point, a circle of no size, inside, and on the edge.
        assert!(a.overlaps_circle(v(1.0, 1.0), 0.0));
        assert!(!a.overlaps_circle(v(2.0, 1.0), 0.0));
        assert!(a.overlaps_circle(v(2.0, 1.0), 0.001));
    }

    #[test]
    fn the_distance_is_to_the_outline_and_zero_inside() {
        let a = square(2.0);
        let a = turned(&a);
        assert_eq!(a.distance_to(v(0.0, 0.0)), 0.0);
        assert_eq!(a.distance_to(v(2.0, 1.0)), 0.0);
        assert_eq!(a.distance_to(v(7.0, 1.0)), 5.0);
        assert_eq!(a.distance_to(v(5.0, 6.0)), 5.0);
        assert_eq!(a.distance_to(v(-2.0, -7.0)), 5.0);
    }

    #[test]
    fn the_turned_box_holds_the_points() {
        let points = [v(-3.0, 1.0), v(5.0, -2.0), v(4.0, 6.0)];
        let polygon = turned(&points);
        assert_eq!((polygon.min, polygon.max), (v(-3.0, -2.0), v(5.0, 6.0)));
        assert_eq!(turned(&[]).min, Vec2::ZERO);
    }
}
