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

//! Whether points are the corners of a convex outline: the one rule for the
//! polygons that nadir-collision collides with, that an atlas file holds,
//! and that the cook reads from a sprite's sidecar (ADR-0135).

use std::fmt;

use super::Vec2;

/// Which way the points of an outline run round it on screen, where +Y is
/// down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Winding {
    /// As a clock's hands go.
    Clockwise,
    /// The other way.
    Counterclockwise,
}

/// Why points are not a convex outline. See [`convex_winding`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutlineError {
    /// The points are all on one line, or there are fewer than three, so
    /// they enclose no area.
    NoArea,
    /// A corner turns the other way from the rest, as where the outline is
    /// dented or crosses itself, or does not turn at all, as at a repeated
    /// point or one in the middle of a straight edge; or the outline goes
    /// round more than once, as a star's does; or a point is not finite.
    NotConvex,
}

impl fmt::Display for OutlineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoArea => write!(f, "the points enclose no area: they are all on one line"),
            Self::NotConvex => write!(
                f,
                "the points are not convex: each corner must turn the same way, \
                 and the outline go round once"
            ),
        }
    }
}

impl std::error::Error for OutlineError {}

/// Which way `points` run round the convex outline whose corners they are,
/// in order, either way round.
///
/// Convex means that every corner turns the same way, so that a straight
/// line between two points inside the outline stays inside. It is worked
/// out in `f64`, from the first point, where the products of `f32`s are
/// exact and nothing overflows, so an outline far from (0, 0) is judged as
/// one near it is.
///
/// # Errors
///
/// [`OutlineError::NoArea`] if there are fewer than three points or they
/// are all on one line, and [`OutlineError::NotConvex`] if they are not the
/// corners of a convex outline, or one of them is not finite.
///
/// # Examples
///
/// ```
/// use nadir_core::Vec2;
/// use nadir_core::math::{OutlineError, Winding, convex_winding};
///
/// let square = [Vec2::ZERO, Vec2::new(8.0, 0.0), Vec2::new(8.0, 8.0), Vec2::new(0.0, 8.0)];
/// assert_eq!(convex_winding(&square), Ok(Winding::Clockwise));
/// // The second corner pushed in, past the line between its neighbors.
/// let dented = [square[0], Vec2::new(3.0, 4.0), square[2], square[3]];
/// assert_eq!(convex_winding(&dented), Err(OutlineError::NotConvex));
/// assert_eq!(convex_winding(&square[..2]), Err(OutlineError::NoArea));
/// ```
pub fn convex_winding(points: &[Vec2]) -> Result<Winding, OutlineError> {
    let count = points.len();
    if count < 3 {
        return Err(OutlineError::NoArea);
    }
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
        // On one line, no corner turns. A bow tie's two halves cancel too,
        // but its corners turn.
        let flat = (0..count).all(|index| turn(index) == 0.0);
        return Err(if flat {
            OutlineError::NoArea
        } else {
            OutlineError::NotConvex
        });
    }
    // Every corner turns the way the area says, by more than nothing.
    let turns_alike = (0..count).all(|index| turn(index) * area.signum() > 0.0);
    // And the outline goes round once: as the edges' direction turns one
    // way, by less than half a turn at each corner, the sign of their x
    // changes twice a round. Edges straight up or down have no sign of x,
    // and are passed over; the last sign is compared with the first, round
    // the corner.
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
        return Err(OutlineError::NotConvex);
    }
    Ok(if area < 0.0 {
        Winding::Counterclockwise
    } else {
        Winding::Clockwise
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(points: &[[f32; 2]]) -> Vec<Vec2> {
        points.iter().map(|&[x, y]| Vec2::new(x, y)).collect()
    }

    /// The winding of `points`, and of the same points the other way round.
    fn both_ways(points: &[[f32; 2]]) -> [Result<Winding, OutlineError>; 2] {
        let mut points = outline(points);
        let given = convex_winding(&points);
        points.reverse();
        [given, convex_winding(&points)]
    }

    /// `count` points of a circle of `radius`, `step` apart round it.
    fn round(count: usize, step: usize, radius: f32) -> Vec<[f32; 2]> {
        (0..count)
            .map(|index| {
                let angle = std::f32::consts::TAU * (index * step) as f32 / count as f32;
                let (sin, cos) = super::super::sin_cos(angle);
                [cos * radius, sin * radius]
            })
            .collect()
    }

    #[test]
    fn a_convex_outline_gives_the_way_its_points_run() {
        let ways = [Ok(Winding::Clockwise), Ok(Winding::Counterclockwise)];
        let triangle = [[0.0, 0.0], [8.0, 0.0], [0.0, 8.0]];
        assert_eq!(both_ways(&triangle), ways);
        // Edges straight up and down, whose x has no sign.
        let square = [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]];
        assert_eq!(both_ways(&square), ways);
        // Far from (0, 0), as near it.
        let far = square.map(|[x, y]| [x + 1_000_000.0, y - 1_000_000.0]);
        assert_eq!(both_ways(&far), ways);
        // Many corners, and the largest numbers there are.
        assert_eq!(both_ways(&round(64, 1, 100.0)), ways);
        let huge = [
            [f32::MIN, f32::MIN],
            [f32::MAX, f32::MIN],
            [f32::MAX, f32::MAX],
        ];
        assert_eq!(both_ways(&huge), ways);
    }

    #[test]
    fn points_on_one_line_or_too_few_enclose_no_area() {
        let flat = [Err(OutlineError::NoArea); 2];
        assert_eq!(both_ways(&[]), flat);
        assert_eq!(both_ways(&[[1.0, 2.0]]), flat);
        assert_eq!(both_ways(&[[0.0, 0.0], [8.0, 0.0]]), flat);
        assert_eq!(both_ways(&[[0.0, 0.0], [8.0, 4.0], [4.0, 2.0]]), flat);
        assert_eq!(both_ways(&[[3.0, 3.0]; 4]), flat);
    }

    #[test]
    fn an_outline_that_is_not_convex_is_refused() {
        let refused = [Err(OutlineError::NotConvex); 2];
        // A dent.
        let dented = [[0.0, 0.0], [8.0, 0.0], [4.0, 2.0], [8.0, 8.0], [0.0, 8.0]];
        assert_eq!(both_ways(&dented), refused);
        // A bow tie, whose two halves' areas cancel, and one whose do not.
        let bow_tie = [[0.0, 0.0], [8.0, 8.0], [8.0, 0.0], [0.0, 8.0]];
        assert_eq!(both_ways(&bow_tie), refused);
        let uneven = [[0.0, 0.0], [8.0, 8.0], [8.0, 0.0], [0.0, 4.0]];
        assert_eq!(both_ways(&uneven), refused);
        // A repeated point, and one in the middle of an edge.
        let repeated = [[0.0, 0.0], [8.0, 0.0], [8.0, 0.0], [0.0, 8.0]];
        assert_eq!(both_ways(&repeated), refused);
        let middle = [[0.0, 0.0], [4.0, 0.0], [8.0, 0.0], [0.0, 8.0]];
        assert_eq!(both_ways(&middle), refused);
        // A star: each corner turns the same way, but it goes round twice.
        assert_eq!(both_ways(&round(5, 2, 8.0)), refused);
    }

    #[test]
    fn a_point_that_is_not_finite_is_refused() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for corner in 0..3 {
                let mut points = [[0.0, 0.0], [8.0, 0.0], [0.0, 8.0]];
                points[corner][1] = bad;
                assert_eq!(
                    both_ways(&points),
                    [Err(OutlineError::NotConvex); 2],
                    "{bad} at corner {corner}"
                );
            }
        }
    }

    #[test]
    fn an_error_says_what_is_wrong() {
        assert_eq!(
            OutlineError::NoArea.to_string(),
            "the points enclose no area: they are all on one line"
        );
        assert_eq!(
            OutlineError::NotConvex.to_string(),
            "the points are not convex: each corner must turn the same way, \
             and the outline go round once"
        );
    }
}
