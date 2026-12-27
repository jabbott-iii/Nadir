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

//! A sprite's outline traced from its alpha, and split into convex parts
//! (`docs/subsystems/assets-and-codecs.md`, "Sidecar").
//!
//! 1. **Marching squares** walks the edges between solid pixels and empty
//!    ones. At each corner it looks at the pixels around it and turns left,
//!    goes straight on, or turns right, until it is back where it started.
//!    That gives one loop for each island of solid pixels, clockwise on
//!    screen, and one for each hole, the other way: the solid is always on
//!    the right.
//! 2. **Douglas–Peucker simplification** replaces a run of corners by one
//!    edge when none of them is farther from it than the tolerance, and
//!    otherwise keeps the farthest and tries again on each side of it.
//!    Edges that would touch, or would pass over another outline, are split
//!    again until they do not, so the outlines never cross.
//! 3. **The split** adds cuts between corners, shortest first, until only
//!    triangles are left, then takes out each cut that both its corners can
//!    do without, longest first (Hertel and Mehlhorn, "Fast triangulation of
//!    simple polygons", 1983). A part left with more corners than a part may
//!    have is cut into slices.
//!
//! Every corner is a whole number of quarter pixels, so which way one turns,
//! and whether edges touch, is exact. Only a distance is rounded, to an
//! `f64`, to compare it with the tolerance, and it is rounded the same way
//! everywhere, so a trace is the same on every machine.

use std::collections::BTreeSet;

use nadir_codec::atlas::{MAX_POLYGON_POINTS, MAX_SHAPE_PARTS};

/// How a sidecar asks for a trace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Trace {
    /// How far the shape may stray from the outline, in pixels.
    pub(crate) tolerance: f32,
    /// The least alpha of a solid pixel.
    pub(crate) alpha: u8,
}

impl Default for Trace {
    fn default() -> Self {
        Self {
            tolerance: 1.0,
            alpha: 128,
        }
    }
}

/// Which pixels of a frame are solid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mask {
    width: usize,
    height: usize,
    /// By rows, from the top.
    solid: Vec<bool>,
}

impl Mask {
    /// A mask `width` across, of `solid`, whole rows from the top.
    pub(crate) fn new(width: usize, solid: Vec<bool>) -> Self {
        let height = solid.len().checked_div(width).unwrap_or(0);
        Self {
            width,
            height,
            solid,
        }
    }

    /// Whether the pixel at `(x, y)` is solid: one off the mask is not.
    fn solid(&self, (x, y): Corner) -> bool {
        let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
            return false;
        };
        x < self.width && y < self.height && self.solid[y * self.width + x]
    }
}

/// Why a frame has no trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    /// Its outline has more than [`MAX_CORNERS`] corners.
    TooDetailed,
    /// It takes more than [`MAX_SHAPE_PARTS`] convex parts.
    TooManyParts,
}

/// The most corners an outline may have before it is simplified, which
/// bounds the time a trace takes.
pub(crate) const MAX_CORNERS: usize = 65_536;

/// The most corners the parts of a shape can have between them. Each corner
/// where the simplified outline turns is a corner of a part too, so one with
/// more needs more parts than a shape may have.
const MAX_KEPT: usize = MAX_SHAPE_PARTS * MAX_POLYGON_POINTS;

/// How many units a corner has to a pixel.
const UNITS: i64 = 4;

/// A corner of an outline, or a step between two: in units, +Y down, from
/// the frame's top-left corner.
type Corner = (i64, i64);

/// The convex polygons that `mask`'s solid pixels make, in pixels from its
/// top-left corner, with +Y down: each clockwise on screen from its topmost
/// corner, the leftmost of several, and in the order of those corners. None
/// if no pixel is solid.
///
/// Their outline is within `tolerance` pixels of the pixels' own, and no two
/// of them overlap. A hole that `tolerance` flattens is filled, with whatever
/// is in it. No other island is dropped, however small.
pub(crate) fn trace(mask: &Mask, tolerance: f32) -> Result<Vec<Vec<[f64; 2]>>, Fault> {
    let outlines = simplified(outlines(mask)?, tolerance)?;
    let in_pixels = |(x, y): Corner| [x as f64 / UNITS as f64, y as f64 / UNITS as f64];
    Ok(convex_parts(&outlines)?
        .into_iter()
        .map(|part| part.into_iter().map(in_pixels).collect())
        .collect())
}

fn step(from: Corner, to: Corner) -> Corner {
    (to.0 - from.0, to.1 - from.1)
}

/// How `b` turns from `a`: more than 0 clockwise on screen, 0 along the same
/// line. An image decodes to at most `max_decoded_bytes`, 256 MiB, so a
/// corner is less than 2^28 units from another, and even the square of this
/// fits an `i128`.
fn cross(a: Corner, b: Corner) -> i128 {
    i128::from(a.0) * i128::from(b.1) - i128::from(a.1) * i128::from(b.0)
}

fn dot(a: Corner, b: Corner) -> i128 {
    i128::from(a.0) * i128::from(b.0) + i128::from(a.1) * i128::from(b.1)
}

/// How the corner `at` turns, between the ones before and after it.
fn turn(before: Corner, at: Corner, after: Corner) -> i128 {
    cross(step(before, at), step(at, after))
}

/// Twice the area of a loop, more than 0 if it runs clockwise on screen.
fn doubled_area(outline: &[Corner]) -> i128 {
    let Some(&first) = outline.first() else {
        return 0;
    };
    outline
        .windows(2)
        .map(|pair| cross(step(first, pair[0]), step(first, pair[1])))
        .sum()
}

// 1. Marching squares.

/// The loops round `mask`'s solid pixels: every corner of each, with the
/// solid on the right. No two corners are at one place.
///
/// Where two solid pixels meet only at a corner, the walk goes from one to
/// the other, so they are one island. The two passes of that corner would
/// touch, so each is moved a quarter of a pixel each way into the empty
/// pixel it goes round, which leaves a thin neck.
fn outlines(mask: &Mask) -> Result<Vec<Vec<Corner>>, Fault> {
    let mut found = Vec::new();
    let (mut corners, mut islands) = (0, 0);
    // The solid pixels whose top edge a loop has been along. Every loop has
    // one: a hole's is the top of a pixel below it.
    let mut walked = vec![false; mask.solid.len()];
    for start in 0..mask.solid.len() {
        let (x, y) = ((start % mask.width) as i64, (start / mask.width) as i64);
        if walked[start] || !mask.solid((x, y)) || mask.solid((x, y - 1)) {
            continue;
        }
        let mut outline = Vec::new();
        let (mut at, mut along) = ((x, y), (1, 0));
        loop {
            if along == (1, 0) {
                walked[at.1 as usize * mask.width + at.0 as usize] = true;
            }
            at = (at.0 + along.0, at.1 + along.1);
            let left = (along.1, -along.0);
            // The pixels ahead, on the left and on the right.
            let ahead = |side: Corner| {
                // A pixel's own corner is its top-left one.
                let twice = (along.0 + side.0, along.1 + side.1);
                (at.0 + (twice.0 - 1) / 2, at.1 + (twice.1 - 1) / 2)
            };
            let right = (-left.0, -left.1);
            let on_left = mask.solid(ahead(left));
            let on_right = mask.solid(ahead(right));
            let mut corner = (at.0 * UNITS, at.1 * UNITS);
            let next = if on_left {
                if !on_right {
                    corner.0 += left.0 - along.0;
                    corner.1 += left.1 - along.1;
                }
                left
            } else if on_right {
                along
            } else {
                right
            };
            if next != along {
                outline.push(corner);
                corners += 1;
                if corners > MAX_CORNERS {
                    return Err(Fault::TooDetailed);
                }
            }
            along = next;
            if at == (x, y) && along == (1, 0) {
                break;
            }
        }
        if doubled_area(&outline) > 0 {
            islands += 1;
            // Each takes a part of its own.
            if islands > MAX_SHAPE_PARTS {
                return Err(Fault::TooManyParts);
            }
        }
        found.push(outline);
    }
    Ok(found)
}

// 2. Simplification.

/// A loop, and which of its corners are kept.
struct Outline {
    corners: Vec<Corner>,
    /// Indices into `corners`, in order.
    kept: BTreeSet<usize>,
}

/// An edge of a simplified outline: a run of an outline's corners, of which
/// it keeps the first and the last.
#[derive(Clone, Copy)]
struct Edge {
    outline: usize,
    /// The run's first corner, and its last, which is the outline's length
    /// for its first corner again.
    run: (usize, usize),
    /// Where they are.
    ends: (Corner, Corner),
}

impl Outline {
    /// `corners` from the topmost of them, the leftmost of several, with
    /// that one kept and the one farthest from it: both are corners of the
    /// smallest convex polygon round them all.
    fn new(mut corners: Vec<Corner>) -> Self {
        let first = (0..corners.len()).min_by_key(|&index| (corners[index].1, corners[index].0));
        corners.rotate_left(first.unwrap_or(0));
        let mut kept = BTreeSet::from([0]);
        kept.extend(farthest(&corners, (0, corners.len())).map(|(index, ..)| index));
        Self { corners, kept }
    }

    /// Keeps corners of `runs`, each the farthest from the edge along its
    /// run, until none left out is farther than the square root of `limit`
    /// from the edge along its own.
    fn keep_within(&mut self, limit: f64, mut runs: Vec<(usize, usize)>) -> Result<(), Fault> {
        while let Some(run) = runs.pop() {
            if let Some((index, above, below)) = farthest(&self.corners, run)
                && above as f64 > limit * below as f64
            {
                self.kept.insert(index);
                // Going on would cost a look at every corner for each one
                // kept.
                if self.kept.len() > MAX_KEPT {
                    return Err(Fault::TooManyParts);
                }
                runs.extend([(run.0, index), (index, run.1)]);
            }
        }
        Ok(())
    }

    /// Its edges, as those of outline `outline`.
    fn edges(&self, outline: usize) -> impl Iterator<Item = Edge> + '_ {
        let ends = self.kept.iter().skip(1).copied();
        self.kept
            .iter()
            .copied()
            .zip(ends.chain([self.corners.len()]))
            .map(move |run| Edge {
                outline,
                run,
                ends: (
                    self.corners[run.0],
                    self.corners[run.1 % self.corners.len()],
                ),
            })
    }

    /// Whether the edge along `run` passes over `corner`: whether it is
    /// between the edge and the corners the edge took the place of.
    fn passes_over(&self, run: (usize, usize), corner: Corner) -> bool {
        // By how many sides of that polygon a line from it to the right
        // crosses.
        let mut inside = false;
        let mut before = self.corners[run.1 % self.corners.len()];
        for index in run.0..=run.1 {
            let after = self.corners[index % self.corners.len()];
            if (before.1 > corner.1) != (after.1 > corner.1) {
                let side = cross(step(before, after), step(before, corner));
                inside ^= (side > 0) == (after.1 > before.1);
            }
            before = after;
        }
        inside
    }
}

/// The corner between the ends of `run` that is farthest from the edge
/// between them, the first of several, and the square of its distance, as a
/// fraction. `None` if there is none between them.
fn farthest(corners: &[Corner], run: (usize, usize)) -> Option<(usize, i128, i128)> {
    let (from, to) = (corners[run.0], corners[run.1 % corners.len()]);
    let edge = step(from, to);
    let length = dot(edge, edge);
    // Over the edge's length squared, or over 1 for a run back to where it
    // started.
    let below = length.max(1);
    let distance = |corner: Corner| {
        let out = step(from, corner);
        let along = dot(out, edge);
        if along <= 0 {
            dot(out, out) * below
        } else if along >= length {
            let out = step(to, corner);
            dot(out, out) * below
        } else {
            cross(edge, out) * cross(edge, out)
        }
    };
    (run.0 + 1..run.1)
        .map(|index| (index, distance(corners[index])))
        .reduce(|far, next| if next.1 > far.1 { next } else { far })
        .map(|(index, above)| (index, above, below))
}

/// `loops` with the corners `tolerance` pixels let go left out. They do not
/// touch.
fn simplified(loops: Vec<Vec<Corner>>, tolerance: f32) -> Result<Vec<Vec<Corner>>, Fault> {
    // Not by `powi`, whose rounding may differ from one machine to another.
    let units = f64::from(tolerance) * UNITS as f64;
    let limit = units * units;
    let mut outlines: Vec<Outline> = loops.into_iter().map(Outline::new).collect();
    for outline in &mut outlines {
        let runs = outline.edges(0).map(|edge| edge.run).collect();
        outline.keep_within(limit, runs)?;
    }
    // A hole with two corners left is filled, with all there is in it.
    let filled: Vec<Outline> = outlines
        .extract_if(.., |outline| {
            outline.kept.len() < 3 && doubled_area(&outline.corners) < 0
        })
        .collect();
    outlines.retain(|outline| {
        !filled
            .iter()
            .any(|hole| hole.passes_over((0, hole.corners.len()), outline.corners[0]))
    });
    while split_conflicts(&mut outlines, limit)? {}
    Ok(outlines
        .iter()
        .map(|outline| outline.kept.iter().map(|&at| outline.corners[at]).collect())
        .collect())
}

/// Splits each edge that touches another, or passes over a corner that is
/// kept, at the farthest corner it took the place of, and keeps the two
/// halves within `limit`: a corner near the whole edge can be farther from
/// them. Says whether there was one: the loops as they were found have none,
/// so it ends.
fn split_conflicts(outlines: &mut [Outline], limit: f64) -> Result<bool, Fault> {
    if outlines
        .iter()
        .map(|outline| outline.kept.len())
        .sum::<usize>()
        > MAX_KEPT
    {
        return Err(Fault::TooManyParts);
    }
    let edges: Vec<Edge> = outlines
        .iter()
        .enumerate()
        .flat_map(|(index, outline)| outline.edges(index))
        .collect();
    let mut wrong = vec![false; edges.len()];
    for (index, edge) in edges.iter().enumerate() {
        for (other, second) in edges.iter().enumerate().skip(index + 1) {
            if touch(edge.ends, second.ends) {
                wrong[index] = true;
                wrong[other] = true;
            }
        }
        // Each kept corner starts one edge.
        wrong[index] |= edge.run.1 - edge.run.0 > 1
            && edges.iter().any(|other| {
                let corner = other.ends.0;
                corner != edge.ends.0
                    && corner != edge.ends.1
                    && outlines[edge.outline].passes_over(edge.run, corner)
            });
    }
    let mut split = false;
    for (edge, _) in edges.iter().zip(wrong).filter(|&(_, wrong)| wrong) {
        let outline = &mut outlines[edge.outline];
        if let Some((index, ..)) = farthest(&outline.corners, edge.run) {
            split |= outline.kept.insert(index);
            outline.keep_within(limit, vec![(edge.run.0, index), (index, edge.run.1)])?;
        }
    }
    Ok(split)
}

/// Whether two edges have a point in common, other than an end of both. Two
/// that leave a shared end the same way do.
fn touch(one: (Corner, Corner), two: (Corner, Corner)) -> bool {
    let shared = [one.0, one.1]
        .into_iter()
        .find(|&end| end == two.0 || end == two.1);
    if let Some(end) = shared {
        let away = |edge: (Corner, Corner)| step(end, if edge.0 == end { edge.1 } else { edge.0 });
        let (one, two) = (away(one), away(two));
        return cross(one, two) == 0 && dot(one, two) > 0;
    }
    let side = |edge: (Corner, Corner), corner: Corner| {
        cross(step(edge.0, edge.1), step(edge.0, corner)).signum()
    };
    let (a, b) = (side(one, two.0), side(one, two.1));
    let (c, d) = (side(two, one.0), side(two, one.1));
    // Each has its ends on the two sides of the other; or an end of one is
    // on the other.
    let on = |edge: (Corner, Corner), corner: Corner, side: i128| {
        side == 0 && dot(step(corner, edge.0), step(corner, edge.1)) <= 0
    };
    (a * b < 0 && c * d < 0)
        || on(one, two.0, a)
        || on(one, two.1, b)
        || on(two, one.0, c)
        || on(two, one.1, d)
}

/// `outline` without the corners that do not turn.
fn straightened(outline: &[Corner]) -> Vec<Corner> {
    let count = outline.len();
    (0..count)
        .filter(|&index| {
            let (before, after) = ((index + count - 1) % count, (index + 1) % count);
            turn(outline[before], outline[index], outline[after]) != 0
        })
        .map(|index| outline[index])
        .collect()
}

// 3. The split.

/// The corners of every outline, with the ones before and after each.
struct Corners {
    at: Vec<Corner>,
    before: Vec<usize>,
    after: Vec<usize>,
}

impl Corners {
    fn new(outlines: &[Vec<Corner>]) -> Self {
        let mut corners = Self {
            at: Vec::new(),
            before: Vec::new(),
            after: Vec::new(),
        };
        for outline in outlines {
            let (first, count) = (corners.at.len(), outline.len());
            corners.at.extend(outline);
            corners
                .before
                .extend((0..count).map(|index| first + (index + count - 1) % count));
            corners
                .after
                .extend((0..count).map(|index| first + (index + 1) % count));
        }
        corners
    }

    fn step(&self, from: usize, to: usize) -> Corner {
        step(self.at[from], self.at[to])
    }

    /// Whether the solid is on the inside of a corner of more than half a
    /// turn.
    fn is_inward(&self, corner: usize) -> bool {
        turn(
            self.at[self.before[corner]],
            self.at[corner],
            self.at[self.after[corner]],
        ) < 0
    }

    /// Whether the way from the corner `from` to `to` starts in the solid.
    fn starts_inside(&self, from: usize, to: usize) -> bool {
        let way = self.step(from, to);
        let right_of_last = cross(self.step(self.before[from], from), way) > 0;
        let right_of_next = cross(self.step(from, self.after[from]), way) > 0;
        if self.is_inward(from) {
            right_of_last || right_of_next
        } else {
            right_of_last && right_of_next
        }
    }

    /// The cuts that leave only triangles: each a pair of corners, the
    /// shortest that crosses none before it first. One that starts in the
    /// solid and touches no edge ends in it too.
    fn cuts(&self) -> Vec<(usize, usize)> {
        let count = self.at.len();
        let mut ways: Vec<(i128, usize, usize)> = (0..count)
            .flat_map(|from| (from + 1..count).map(move |to| (from, to)))
            .filter(|&(from, to)| self.after[from] != to && self.before[from] != to)
            .filter(|&(from, to)| self.starts_inside(from, to))
            .map(|(from, to)| {
                let way = self.step(from, to);
                (dot(way, way), from, to)
            })
            .collect();
        ways.sort_unstable();
        let mut edges: Vec<(usize, usize)> = (0..count).map(|at| (at, self.after[at])).collect();
        let place = |(from, to): (usize, usize)| (self.at[from], self.at[to]);
        for (_, from, to) in ways {
            if !edges
                .iter()
                .any(|&edge| touch(place(edge), place((from, to))))
            {
                edges.push((from, to));
            }
        }
        edges.split_off(count)
    }

    /// The triangles between the outlines and `cuts`, each clockwise.
    fn triangles(&self, cuts: &[(usize, usize)]) -> Vec<Vec<usize>> {
        // Each edge with the solid on its right: an outline's once, a cut
        // both ways.
        let mut edges: BTreeSet<(usize, usize)> = (0..self.at.len())
            .map(|at| (at, self.after[at]))
            .chain(cuts.iter().flat_map(|&(from, to)| [(from, to), (to, from)]))
            .collect();
        let all = edges.clone();
        let mut triangles = Vec::new();
        while let Some(first) = edges.pop_first() {
            let mut triangle = vec![first.0];
            let mut edge = first;
            while edge.1 != first.0 {
                triangle.push(edge.1);
                // Each edge goes round one triangle, so each is taken once.
                match self.next_round(&all, edge) {
                    Some(next) if edges.remove(&next) => edge = next,
                    _ => break,
                }
            }
            triangles.push(triangle);
        }
        triangles
    }

    /// The edge of `edges` that goes on from `edge` round the same triangle:
    /// the first against the clock from the way back.
    fn next_round(
        &self,
        edges: &BTreeSet<(usize, usize)>,
        edge: (usize, usize),
    ) -> Option<(usize, usize)> {
        let back = self.step(edge.1, edge.0);
        // Those within half a turn come first.
        let far = |way: Corner| cross(back, way) >= 0;
        edges
            .range((edge.1, 0)..=(edge.1, usize::MAX))
            .filter(|next| next.1 != edge.0)
            .copied()
            .min_by(|&a, &b| {
                let (a, b) = (self.step(a.0, a.1), self.step(b.0, b.1));
                far(a).cmp(&far(b)).then_with(|| cross(a, b).cmp(&0))
            })
    }

    /// `one` and `two`, two convex polygons on the sides of a cut, as one,
    /// if it is convex.
    fn merged(&self, one: &[usize], two: &[usize], cut: (usize, usize)) -> Option<Vec<usize>> {
        // `one` from the cut's end round to its start, then `two` on from
        // there: `one` goes along the cut from its start.
        let from = |polygon: &[usize], first: usize| {
            let mut polygon = polygon.to_vec();
            let at = polygon.iter().position(|&corner| corner == first)?;
            polygon.rotate_left(at);
            Some(polygon)
        };
        let mut whole = from(one, cut.1)?;
        whole.extend(from(two, cut.0)?.into_iter().skip(1));
        whole.pop();
        let count = whole.len();
        let is_convex = (0..count).all(|index| {
            let (before, after) = ((index + count - 1) % count, (index + 1) % count);
            let at = |index: usize| self.at[whole[index]];
            turn(at(before), at(index), at(after)) >= 0
        });
        is_convex.then_some(whole)
    }
}

/// The convex polygons that `outlines` hold between them, as [`trace`] has
/// them.
fn convex_parts(outlines: &[Vec<Corner>]) -> Result<Vec<Vec<Corner>>, Fault> {
    let corners = Corners::new(outlines);
    let cuts = corners.cuts();
    let mut parts = corners.triangles(&cuts);
    for &cut in cuts.iter().rev() {
        let side = |parts: &[Vec<usize>], (from, to): (usize, usize)| {
            parts.iter().position(|part| {
                let next = part.iter().skip(1).chain(part.first());
                part.iter().zip(next).any(|edge| edge == (&from, &to))
            })
        };
        let (Some(one), Some(two)) = (side(&parts, cut), side(&parts, (cut.1, cut.0))) else {
            continue;
        };
        if let Some(whole) = corners.merged(&parts[one], &parts[two], cut) {
            parts[one] = whole;
            parts.swap_remove(two);
        }
    }
    let mut parts: Vec<Vec<Corner>> = parts
        .iter()
        .flat_map(|part| {
            let part: Vec<Corner> = part.iter().map(|&corner| corners.at[corner]).collect();
            slices(&from_the_top(straightened(&part)))
        })
        .collect();
    if parts.len() > MAX_SHAPE_PARTS {
        return Err(Fault::TooManyParts);
    }
    parts.sort_by_key(|part| part.first().map(|&(x, y)| (y, x)));
    Ok(parts)
}

/// `part` from its topmost corner, the leftmost of several.
fn from_the_top(mut part: Vec<Corner>) -> Vec<Corner> {
    let first = (0..part.len()).min_by_key(|&index| (part[index].1, part[index].0));
    part.rotate_left(first.unwrap_or(0));
    part
}

/// `part`, a convex polygon, in the fewest slices of at most
/// [`MAX_POLYGON_POINTS`] corners, all from its first corner, with as many
/// triangles in each as in the next, or one fewer.
fn slices(part: &[Corner]) -> Vec<Vec<Corner>> {
    let triangles = part.len().saturating_sub(2);
    let count = triangles.div_ceil(MAX_POLYGON_POINTS - 2);
    (0..count)
        .map(|slice| {
            let bound = |slice: usize| 1 + slice * triangles / count;
            let mut corners = vec![part[0]];
            corners.extend(&part[bound(slice)..=bound(slice + 1)]);
            corners
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use nadir_core::math::{Winding, convex_winding};
    use nadir_core::{Pcg32, Vec2};

    use super::*;

    /// A mask from rows of letters: `#` solid, any other empty.
    fn mask(rows: &[&str]) -> Mask {
        let solid = rows.iter().flat_map(|row| row.bytes());
        Mask::new(rows[0].len(), solid.map(|letter| letter == b'#').collect())
    }

    /// The trace of `rows` within `tolerance`.
    fn traced(rows: &[&str], tolerance: f32) -> Vec<Vec<[f64; 2]>> {
        trace(&mask(rows), tolerance).expect("a trace")
    }

    #[test]
    fn a_square_is_one_part_with_its_own_four_corners() {
        let rows = ["......", ".####.", ".####.", ".####.", ".####.", "......"];
        let square = vec![vec![[1.0, 1.0], [5.0, 1.0], [5.0, 5.0], [1.0, 5.0]]];
        for tolerance in [0.0, 1.0, 2.5] {
            assert_eq!(traced(&rows, tolerance), square, "{tolerance}");
        }
    }

    #[test]
    fn an_l_is_two_parts_cut_at_its_inward_corner() {
        let rows = [
            "###......",
            "###......",
            "###......",
            "#########",
            "#########",
            "#########",
        ];
        let parts = vec![
            vec![[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [0.0, 6.0]],
            vec![[3.0, 3.0], [9.0, 3.0], [9.0, 6.0], [0.0, 6.0]],
        ];
        assert_eq!(traced(&rows, 0.0), parts);
        assert_eq!(traced(&rows, 1.0), parts);
    }

    #[test]
    fn a_ring_is_four_parts_round_its_hole() {
        let (solid, open) = ("#########", "###...###");
        let rows = [solid, solid, solid, open, open, open, solid, solid, solid];
        let parts = vec![
            vec![[0.0, 0.0], [3.0, 3.0], [3.0, 6.0], [0.0, 9.0]],
            vec![[0.0, 0.0], [9.0, 0.0], [6.0, 3.0], [3.0, 3.0]],
            vec![[9.0, 0.0], [9.0, 9.0], [6.0, 6.0], [6.0, 3.0]],
            vec![[3.0, 6.0], [6.0, 6.0], [9.0, 9.0], [0.0, 9.0]],
        ];
        assert_eq!(traced(&rows, 0.0), parts);
        assert_eq!(traced(&rows, 1.0), parts);
    }

    #[test]
    fn nothing_solid_has_no_parts() {
        assert_eq!(traced(&["...", "..."], 1.0), Vec::<Vec<[f64; 2]>>::new());
        assert_eq!(trace(&Mask::new(0, Vec::new()), 1.0), Ok(Vec::new()));
    }

    #[test]
    fn an_island_the_tolerance_would_flatten_keeps_its_area() {
        let pixel = vec![[1.0, 1.0], [2.0, 1.0], [2.0, 2.0], [1.0, 2.0]];
        assert_eq!(traced(&["...", ".#.", "..."], 50.0), [pixel]);
        let beam = vec![[0.0, 0.0], [12.0, 0.0], [12.0, 1.0], [0.0, 1.0]];
        assert_eq!(traced(&["############"], 1.0), [beam]);
    }

    #[test]
    fn solid_pixels_that_meet_at_a_corner_are_one_part_of_the_outline() {
        // A line of pixels, corner to corner: one long part, not five.
        let line = ["#....", ".#...", "..#..", "...#.", "....#"];
        assert_eq!(
            traced(&line, 1.0),
            [vec![[0.0, 0.0], [1.0, 0.0], [5.0, 5.0], [4.0, 5.0]]]
        );
        // As it is, the two pixels are joined by a neck, a quarter of a
        // pixel into each empty one.
        assert_eq!(
            traced(&["#.", ".#"], 0.0),
            [
                vec![
                    [0.0, 0.0],
                    [1.0, 0.0],
                    [1.25, 0.75],
                    [0.75, 1.25],
                    [0.0, 1.0]
                ],
                vec![
                    [1.25, 0.75],
                    [2.0, 1.0],
                    [2.0, 2.0],
                    [1.0, 2.0],
                    [0.75, 1.25]
                ],
            ]
        );
    }

    #[test]
    fn a_corner_is_dropped_at_the_tolerance_and_kept_just_past_it() {
        // The dent's two corners are 1 px from the side they are on.
        let rows = [
            "############",
            "############",
            "############",
            "####....####",
        ];
        let whole = vec![vec![[0.0, 0.0], [12.0, 0.0], [12.0, 4.0], [0.0, 4.0]]];
        assert_eq!(traced(&rows, 1.0), whole);
        // Then the first is kept, and the other is less than 1 px from the
        // edge that goes on from it.
        assert_eq!(
            traced(&rows, 0.99),
            [
                vec![[0.0, 0.0], [12.0, 0.0], [8.0, 3.0], [0.0, 4.0]],
                vec![[12.0, 0.0], [12.0, 4.0], [8.0, 3.0]],
            ]
        );
    }

    #[test]
    fn a_hole_the_tolerance_flattens_is_filled_with_what_is_in_it() {
        let slot = ["######", "#....#", "######"];
        let whole = vec![vec![[0.0, 0.0], [6.0, 0.0], [6.0, 3.0], [0.0, 3.0]]];
        assert_eq!(traced(&slot, 1.0), whole);
        assert!(traced(&slot, 0.5).len() > 1);
        // However many there are: 40 holes of one pixel.
        let sieve = ["#".repeat(81), "#.".repeat(40) + "#", "#".repeat(81)];
        let whole = vec![vec![[0.0, 0.0], [81.0, 0.0], [81.0, 3.0], [0.0, 3.0]]];
        assert_eq!(traced(&sieve.each_ref().map(String::as_str), 1.0), whole);
        // An island in a hole goes with it, and stays while the hole does.
        let island = ["#####", "#...#", "#.#.#", "#...#", "#####"];
        let whole = vec![vec![[0.0, 0.0], [5.0, 0.0], [5.0, 5.0], [0.0, 5.0]]];
        assert_eq!(traced(&island, 2.2), whole);
        let parts = traced(&island, 1.0);
        assert_eq!(parts.len(), 5);
        assert!(parts.contains(&vec![[2.0, 2.0], [3.0, 2.0], [3.0, 3.0], [2.0, 3.0]]));
    }

    #[test]
    fn outlines_that_simplifying_would_cross_are_kept_apart() {
        let slots = [
            "############",
            "############",
            "#####..#####",
            "#####..#####",
            "############",
            "############",
            "............",
            "#.#.#.#.#.#.",
        ];
        // The dent is 3 px deep, and the pixel in it is wholly above the
        // edge that would close the dent.
        let dent = [
            "###########",
            "###########",
            "####...####",
            "####.#.####",
            "####...####",
        ];
        for tolerance in [1.0, 2.0, 3.0, 8.0] {
            assert!(check(&mask(&slots), tolerance));
            assert!(check(&mask(&dent), tolerance));
        }
        let pixel = vec![[5.0, 3.0], [6.0, 3.0], [6.0, 4.0], [5.0, 4.0]];
        assert!(traced(&dent, 3.0).contains(&pixel));
        // Without the pixel, the dent goes.
        let empty = [dent[0], dent[1], dent[2], dent[2], dent[2]];
        assert_eq!(traced(&empty, 3.0).len(), 1);
    }

    #[test]
    fn edges_touch_unless_they_are_apart_or_only_share_an_end() {
        let edge = ((0, 0), (8, 0));
        let cases = [
            (((4, -4), (4, 4)), true),   // across it
            (((4, 0), (4, 4)), true),    // from its middle
            (((4, 4), (6, 0)), true),    // to its middle
            (((-4, 0), (2, 0)), true),   // along part of it
            (((2, 0), (6, 0)), true),    // inside it
            (((0, 0), (4, 0)), true),    // on from its start, the same way
            (((12, 0), (8, 0)), false),  // to its end, from past it
            (((0, 0), (0, 4)), false),   // from its start, another way
            (((8, 0), (0, 4)), false),   // back from its end, beside it
            (((9, 0), (12, 0)), false),  // past it, in line
            (((9, -4), (9, 4)), false),  // past it, across its line
            (((4, 1), (4, 4)), false),   // short of it
            (((-4, 4), (12, 1)), false), // beside it
        ];
        for (other, touches) in cases {
            let turned = (other.1, other.0);
            for (one, two) in [(edge, other), (other, edge), (edge, turned), (turned, edge)] {
                assert_eq!(touch(one, two), touches, "{one:?} and {two:?}");
            }
        }
    }

    #[test]
    fn a_round_outline_is_cut_into_even_slices_of_at_most_16_points() {
        // A convex polygon of `count` corners, on a parabola and its chord.
        let round = |count: i64| -> Vec<Corner> { (0..count).map(|x| (-x * x, x)).collect() };
        for (count, sizes) in [
            (3, vec![3]),
            (16, vec![16]),
            (17, vec![9, 10]),
            (30, vec![16, 16]),
            (31, vec![11, 12, 12]),
        ] {
            let slices = slices(&round(count));
            assert_eq!(slices.iter().map(Vec::len).collect::<Vec<_>>(), sizes);
            // They fill it between them.
            let area: i128 = slices.iter().map(|slice| doubled_area(slice)).sum();
            assert_eq!(area, doubled_area(&round(count)));
        }
        // A disk 401 px across, whose outline has more than 16 corners.
        let disk = (0..401 * 401i64).map(|at| (at % 401 - 200).pow(2) + (at / 401 - 200).pow(2));
        let disk = Mask::new(
            401,
            disk.map(|from_middle| from_middle <= 200 * 200).collect(),
        );
        let parts = trace(&disk, 2.0).expect("a trace");
        assert!(parts.iter().map(Vec::len).sum::<usize>() > 16);
        assert!(parts.len() <= 3, "{parts:?}");
    }

    /// A bar with `teeth` teeth of one pixel on it, one pixel apart: 4
    /// corners a tooth, as the first and the last share the bar's sides.
    fn comb(teeth: usize) -> Mask {
        let width = teeth * 2 - 1;
        let tips = (0..width).map(|x| x % 2 == 0);
        Mask::new(width, tips.chain((0..width).map(|_| true)).collect())
    }

    #[test]
    fn a_shape_has_32_parts_and_not_one_more() {
        let count = |mask: &Mask| trace(mask, 0.0).map(|parts| parts.len());
        let islands = |count: usize| Mask::new(count * 2, [true, false].repeat(count));
        assert_eq!(count(&islands(32)), Ok(32));
        assert_eq!(count(&islands(33)), Err(Fault::TooManyParts));
        // A comb is one island, of a part for each tooth and one for the bar.
        assert_eq!(count(&comb(31)), Ok(32));
        assert_eq!(count(&comb(32)), Err(Fault::TooManyParts));
        // Of more corners than 32 parts have.
        assert_eq!(count(&comb(200)), Err(Fault::TooManyParts));
    }

    #[test]
    fn an_outline_of_65_536_corners_is_simplified_and_not_one_of_more() {
        let corners = outlines(&comb(16_384)).map(|loops| loops.iter().map(Vec::len).sum());
        assert_eq!(corners, Ok(MAX_CORNERS));
        // Its teeth are 1 px high, so at 1 px they go.
        assert_eq!(trace(&comb(16_384), 1.0).map(|parts| parts.len()), Ok(1));
        assert_eq!(trace(&comb(16_385), 1.0), Err(Fault::TooDetailed));
    }

    /// How far `point` is from the pixel at `(x, y)`, squared.
    fn from_pixel(point: [f64; 2], (x, y): (usize, usize)) -> f64 {
        let past = |at: f64, low: f64| (low - at).max(at - low - 1.0).max(0.0);
        past(point[0], x as f64).powi(2) + past(point[1], y as f64).powi(2)
    }

    /// Whether `point` is in `part`, which runs clockwise on screen, or on
    /// its edge.
    fn is_in(part: &[[f64; 2]], point: [f64; 2]) -> bool {
        (0..part.len()).all(|index| {
            let (a, b) = (part[index], part[(index + 1) % part.len()]);
            (b[0] - a[0]) * (point[1] - a[1]) - (b[1] - a[1]) * (point[0] - a[0]) >= 0.0
        })
    }

    /// Twice the area of `part`.
    fn area(part: &[[f64; 2]]) -> f64 {
        (0..part.len())
            .map(|index| {
                let (a, b) = (part[index], part[(index + 1) % part.len()]);
                a[0] * b[1] - a[1] * b[0]
            })
            .sum()
    }

    /// Whether some side of `one` has all of `two` on its outer side.
    fn is_apart(one: &[[f64; 2]], two: &[[f64; 2]]) -> bool {
        (0..one.len()).any(|index| {
            let (a, b) = (one[index], one[(index + 1) % one.len()]);
            two.iter()
                .all(|p| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) <= 0.0)
        })
    }

    /// How far `corner` is from `edge`.
    fn from_edge(corner: Corner, edge: (Corner, Corner)) -> f64 {
        let (way, out) = (step(edge.0, edge.1), step(edge.0, corner));
        let (way, out) = ((way.0 as f64, way.1 as f64), (out.0 as f64, out.1 as f64));
        let length = way.0 * way.0 + way.1 * way.1;
        let along = ((way.0 * out.0 + way.1 * out.1) / length).clamp(0.0, 1.0);
        (out.0 - way.0 * along).hypot(out.1 - way.1 * along)
    }

    /// Traces `mask` and checks what a trace promises, against the pixels
    /// themselves: whether it has a trace.
    fn check(mask: &Mask, tolerance: f32) -> bool {
        let parts = match trace(mask, tolerance) {
            Ok(parts) => parts,
            Err(fault) => {
                assert_eq!(fault, Fault::TooManyParts);
                return false;
            }
        };
        let show = || {
            let rows = mask.solid.chunks(mask.width);
            let rows: Vec<String> = rows
                .map(|row| row.iter().map(|&on| if on { '#' } else { '.' }).collect())
                .collect();
            format!("{tolerance}\n{}\n{parts:?}", rows.join("\n"))
        };
        assert!(parts.len() <= MAX_SHAPE_PARTS, "{}", show());
        for part in &parts {
            assert!(part.len() <= MAX_POLYGON_POINTS, "{}", show());
            let points: Vec<Vec2> = part
                .iter()
                .map(|&[x, y]| Vec2::new(x as f32, y as f32))
                .collect();
            assert_eq!(
                convex_winding(&points),
                Ok(Winding::Clockwise),
                "{}",
                show()
            );
        }
        // No two overlap.
        for (index, one) in parts.iter().enumerate() {
            for two in &parts[index + 1..] {
                assert!(is_apart(one, two) || is_apart(two, one), "{}", show());
            }
        }
        // Between them they fill what is inside the simplified outlines.
        let loops = outlines(mask).expect("outlines");
        let outlines = simplified(loops.clone(), tolerance).expect("few corners");
        let whole: i128 = outlines.iter().map(|outline| doubled_area(outline)).sum();
        let filled: f64 = parts.iter().map(|part| area(part)).sum();
        assert_eq!(filled * (UNITS * UNITS) as f64, whole as f64, "{}", show());
        // Every corner of a loop that is kept, which its topmost corner says,
        // is within the tolerance of what it became.
        for corners in loops {
            let top = corners.iter().copied().min_by_key(|&(x, y)| (y, x));
            let Some(kept) = outlines.iter().find(|kept| kept.first() == top.as_ref()) else {
                continue;
            };
            for corner in corners {
                let edges = (0..kept.len()).map(|at| (kept[at], kept[(at + 1) % kept.len()]));
                let away = edges
                    .map(|edge| from_edge(corner, edge))
                    .fold(f64::MAX, f64::min);
                let limit = f64::from(tolerance) * UNITS as f64 + 1e-9;
                assert!(away <= limit, "{corner:?} is {away} away: {}", show());
            }
        }
        // The middle of a pixel farther than the tolerance from every pixel
        // of the other kind is in a part if it is solid, and else in none.
        // Where pixels meet at a corner the outline is moved by up to 0.36.
        let reach = f64::from(tolerance) + 0.36;
        let solid = |x: usize, y: usize| mask.solid[y * mask.width + x];
        let pixels = |across: Range<usize>, down: Range<usize>| {
            down.flat_map(move |y| across.clone().map(move |x| (x, y)))
        };
        let far = reach.ceil() as usize + 1;
        let round = |at: usize, end: usize| at.saturating_sub(far)..(at + far + 1).min(end);
        for (x, y) in pixels(0..mask.width, 0..mask.height) {
            let middle = [x as f64 + 0.5, y as f64 + 0.5];
            let on = solid(x, y);
            // Past the mask is empty.
            let edge = middle[0]
                .min(middle[1])
                .min(mask.width as f64 - middle[0])
                .min(mask.height as f64 - middle[1]);
            let near = pixels(round(x, mask.width), round(y, mask.height))
                .any(|at| solid(at.0, at.1) != on && from_pixel(middle, at) <= reach * reach);
            if near || (on && edge <= reach) {
                continue;
            }
            let held = parts.iter().any(|part| is_in(part, middle));
            assert_eq!(held, on, "at ({x}, {y}): {}", show());
        }
        true
    }

    #[test]
    fn random_strokes_stay_within_the_tolerance_where_their_sides_would_cross() {
        let mut random = Pcg32::new(0x5704e, 3);
        let mut pick = |low: usize, end: usize| random.range(low as u32..end as u32) as usize;
        let mut traces = 0;
        for round in 0..3_000 {
            let (width, height) = (pick(8, 41), pick(6, 17));
            let mut solid = vec![false; width * height];
            // Lines that wander up and down as they go across, 1 or 2 px
            // thick.
            for _ in 0..pick(1, 4) {
                let (mut y, thick) = (pick(0, height), pick(1, 3));
                for x in pick(0, 4)..width - pick(0, 4) {
                    for y in y..(y + thick).min(height) {
                        solid[y * width + x] = true;
                    }
                    y = (y + pick(0, 3)).saturating_sub(1).min(height - 1);
                }
            }
            let tolerance = [1.0, 1.5, 2.0, 2.5, 3.0, 4.0][round % 6];
            traces += usize::from(check(&Mask::new(width, solid), tolerance));
        }
        assert!(traces > 2_500, "only {traces} of them had few enough parts");
    }

    #[test]
    fn random_art_is_covered_by_convex_parts_that_do_not_overlap() {
        let mut random = Pcg32::new(0x7ace, 17);
        // A whole number from `low` up to `end`, which it leaves out.
        let mut pick = |low: usize, end: usize| random.range(low as u32..end as u32) as usize;
        let mut traces = 0;
        for round in 0..3_000 {
            let width = pick(1, 21);
            let height = pick(1, 21);
            // Blobs: a few boxes on and off, over each other, and some
            // stray pixels.
            let mut solid = vec![false; width * height];
            for _ in 0..pick(1, 7) {
                let (x, y) = (pick(0, width), pick(0, height));
                let (w, h) = (pick(1, 11), pick(1, 11));
                let on = pick(0, 3) > 0;
                for y in y..(y + h).min(height) {
                    solid[y * width + x..y * width + (x + w).min(width)].fill(on);
                }
            }
            for _ in 0..pick(0, 5) {
                let at = pick(0, solid.len());
                solid[at] = !solid[at];
            }
            let tolerance = [0.0, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 6.0][round % 8];
            traces += usize::from(check(&Mask::new(width, solid), tolerance));
        }
        assert!(traces > 2_500, "only {traces} of them had few enough parts");
    }
}
