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

//! Focus by direction: which focusable widget a press of up, down, left
//! or right leads to, by where the widgets are, so that a pad or the keys
//! move through a grid or between columns as the eye expects.

use core::cmp::Ordering;

use nadir_core::{Rect, Vec2};

use crate::id::UiId;

/// A way the focus moves, as a pad's d-pad or the arrow keys press it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Toward the top of the UI.
    Up,
    /// Toward the bottom.
    Down,
    /// Toward the left.
    Left,
    /// Toward the right.
    Right,
}

impl Direction {
    /// The unit vector it points along, +Y down.
    pub fn vector(self) -> Vec2 {
        match self {
            Self::Up => Vec2::new(0.0, -1.0),
            Self::Down => Vec2::new(0.0, 1.0),
            Self::Left => Vec2::new(-1.0, 0.0),
            Self::Right => Vec2::new(1.0, 0.0),
        }
    }
}

/// What the focus does when no widget lies the way it moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wrap {
    /// It goes round to the other end: to the widget that lines up best
    /// across and lies farthest back. Down from a column's last row is its
    /// first; right from a grid row's last cell is that row's first.
    Around,
    /// It stays where it is.
    Stop,
}

/// A focusable widget a pass placed, in its scope.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Focusable {
    pub(crate) scope: UiId,
    pub(crate) id: UiId,
    pub(crate) rect: Rect,
}

/// The widget among `candidates`, which hold `from`, that `direction`
/// leads to from `from`, as [`Layout::nearest`](crate::Layout::nearest)
/// says:
///
/// - Ahead are the widgets whose center lies past `from`'s center, the
///   way `direction` points. The nearest of them is the one with the least
///   gap along the direction plus twice the gap across it (0 where they
///   overlap that way), so that a widget in line beats one as near but off
///   to the side. A tie goes to the one whose center is nearer across,
///   then nearer along, then to the one listed first.
/// - With none ahead, [`Wrap::Around`] takes, among the widgets behind
///   (whose center lies short of `from`'s that way), the one with the
///   least gap across, then the one farthest back, then the one whose
///   center is nearer across, then the one listed first. With none behind
///   either, as right in a column, it stays on `from`; [`Wrap::Stop`]
///   always does.
///
/// A widget level with `from` that way, its center neither past nor short
/// of `from`'s, is neither ahead nor behind; nor is a widget of `from`'s
/// id.
pub(crate) fn nearest<'a>(
    candidates: impl Iterator<Item = &'a Focusable>,
    from: &Focusable,
    direction: Direction,
    wrap: Wrap,
) -> UiId {
    let along = direction.vector();
    let across = Vec2::new(along.y.abs(), along.x.abs());
    let center = from.rect.center();
    let mut ahead: Option<([f32; 3], UiId)> = None;
    let mut behind: Option<([f32; 3], UiId)> = None;
    for candidate in candidates.filter(|candidate| candidate.id != from.id) {
        let offset = candidate.rect.center() - center;
        let forward = offset.dot(along);
        let gap_across = gap(from.rect, candidate.rect, across);
        let off_center = offset.dot(across).abs();
        if forward > 0.0 {
            let gap_along = gap(from.rect, candidate.rect, along);
            let key = [gap_along + 2.0 * gap_across, off_center, forward];
            keep_least(&mut ahead, key, candidate.id);
        } else if forward < 0.0 {
            keep_least(&mut behind, [gap_across, forward, off_center], candidate.id);
        }
    }
    match (ahead, wrap) {
        (Some((_, id)), _) => id,
        (None, Wrap::Around) => behind.map_or(from.id, |(_, id)| id),
        (None, Wrap::Stop) => from.id,
    }
}

/// The empty space between `a` and `b` along `axis`, a unit vector of the
/// two axes: 0 where they overlap along it.
fn gap(a: Rect, b: Rect, axis: Vec2) -> f32 {
    let (a_min, a_max) = (a.min.dot(axis.abs()), a.max.dot(axis.abs()));
    let (b_min, b_max) = (b.min.dot(axis.abs()), b.max.dot(axis.abs()));
    (b_min - a_max).max(a_min - b_max).max(0.0)
}

/// Keeps `id` in `best` if its `key` is less than the kept one's, by each
/// part in turn: a tie keeps the one listed first.
fn keep_least(best: &mut Option<([f32; 3], UiId)>, key: [f32; 3], id: UiId) {
    let less = best.is_none_or(|(kept, _)| {
        key.iter()
            .zip(kept.iter())
            .map(|(a, b)| a.total_cmp(b))
            .find(|order| *order != Ordering::Equal)
            == Some(Ordering::Less)
    });
    if less {
        *best = Some((key, id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widget(id: u64, x: f32, y: f32, w: f32, h: f32) -> Focusable {
        Focusable {
            scope: UiId::ROOT,
            id: UiId::ROOT.with(id),
            rect: Rect::from_min_size(Vec2::new(x, y), Vec2::new(w, h)),
        }
    }

    fn go(widgets: &[Focusable], from: usize, direction: Direction, wrap: Wrap) -> usize {
        let id = nearest(widgets.iter(), &widgets[from], direction, wrap);
        widgets
            .iter()
            .position(|widget| widget.id == id)
            .expect("one of them")
    }

    /// A column of four rows, 100 by 10, 2 apart.
    fn column() -> Vec<Focusable> {
        (0..4)
            .map(|row| widget(row, 0.0, row as f32 * 12.0, 100.0, 10.0))
            .collect()
    }

    /// A grid of 3 by 2 cells of 20, 4 apart: 0 1 2 over 3 4 5.
    fn grid() -> Vec<Focusable> {
        (0..6)
            .map(|cell| {
                let (column, row) = ((cell % 3) as f32, (cell / 3) as f32);
                widget(cell, column * 24.0, row * 24.0, 20.0, 20.0)
            })
            .collect()
    }

    #[test]
    fn in_a_column_down_and_up_go_to_the_next_row_and_wrap_round() {
        let rows = column();
        assert_eq!(go(&rows, 0, Direction::Down, Wrap::Around), 1);
        assert_eq!(go(&rows, 2, Direction::Down, Wrap::Around), 3);
        assert_eq!(go(&rows, 3, Direction::Down, Wrap::Around), 0, "round");
        assert_eq!(go(&rows, 2, Direction::Up, Wrap::Around), 1);
        assert_eq!(go(&rows, 0, Direction::Up, Wrap::Around), 3, "round");
    }

    #[test]
    fn stop_stays_at_the_end() {
        let rows = column();
        assert_eq!(go(&rows, 3, Direction::Down, Wrap::Stop), 3);
        assert_eq!(go(&rows, 0, Direction::Up, Wrap::Stop), 0);
        assert_eq!(go(&rows, 1, Direction::Left, Wrap::Stop), 1);
    }

    #[test]
    fn a_gap_across_counts_twice_a_gap_along() {
        // Right from a square at the origin: one in line 30 away, and one
        // 10 away but off below. 12 below scores 10 + 2 × 12 = 34, worse
        // than 30; 9 below scores 28, better.
        let far_below = [
            widget(0, 0.0, 0.0, 10.0, 10.0),
            widget(1, 40.0, 0.0, 10.0, 10.0),
            widget(2, 20.0, 22.0, 10.0, 10.0),
        ];
        assert_eq!(go(&far_below, 0, Direction::Right, Wrap::Stop), 1);
        let near_below = [
            widget(0, 0.0, 0.0, 10.0, 10.0),
            widget(1, 40.0, 0.0, 10.0, 10.0),
            widget(2, 20.0, 19.0, 10.0, 10.0),
        ];
        assert_eq!(go(&near_below, 0, Direction::Right, Wrap::Stop), 2);
    }

    #[test]
    fn sideways_in_a_column_stays_even_wrapping() {
        // Every row is level with the others across: none lies left or
        // right, ahead or behind.
        let rows = column();
        assert_eq!(go(&rows, 2, Direction::Right, Wrap::Around), 2);
        assert_eq!(go(&rows, 2, Direction::Left, Wrap::Around), 2);
        assert_eq!(
            go(&rows[2..3], 0, Direction::Down, Wrap::Around),
            0,
            "alone"
        );
    }

    #[test]
    fn in_a_grid_each_direction_goes_to_the_cell_beside() {
        let cells = grid();
        assert_eq!(go(&cells, 1, Direction::Right, Wrap::Around), 2);
        assert_eq!(go(&cells, 1, Direction::Left, Wrap::Around), 0);
        assert_eq!(go(&cells, 1, Direction::Down, Wrap::Around), 4);
        assert_eq!(go(&cells, 4, Direction::Up, Wrap::Around), 1);
    }

    #[test]
    fn in_a_grid_wrapping_stays_in_the_row_or_the_column() {
        let cells = grid();
        assert_eq!(go(&cells, 2, Direction::Right, Wrap::Around), 0);
        assert_eq!(go(&cells, 5, Direction::Right, Wrap::Around), 3);
        assert_eq!(go(&cells, 3, Direction::Left, Wrap::Around), 5);
        assert_eq!(go(&cells, 4, Direction::Down, Wrap::Around), 1);
        assert_eq!(go(&cells, 2, Direction::Up, Wrap::Around), 5);
    }

    #[test]
    fn in_a_grid_of_no_spacing_wrapping_still_keeps_the_row() {
        // Rows that touch have no gap across: the row's own cells win on
        // their centers, in line across.
        let cells: Vec<Focusable> = (0..6)
            .map(|cell| {
                let (column, row) = ((cell % 3) as f32, (cell / 3) as f32);
                widget(cell, column * 20.0, row * 20.0, 20.0, 20.0)
            })
            .collect();
        assert_eq!(go(&cells, 2, Direction::Right, Wrap::Around), 0);
        assert_eq!(go(&cells, 1, Direction::Down, Wrap::Around), 4);
    }

    #[test]
    fn a_widget_in_line_beats_one_as_near_but_to_the_side() {
        // From a header 0..100 across, down to a button right under it
        // 20 below, or one 10 below but 30 off to its right side.
        let widgets = [
            widget(0, 0.0, 0.0, 100.0, 10.0),
            widget(1, 40.0, 30.0, 20.0, 10.0),
            widget(2, 130.0, 20.0, 20.0, 10.0),
        ];
        // Under: gap 20 along, 0 across: 20. Aside: 10 along, 30 across:
        // 70.
        assert_eq!(go(&widgets, 0, Direction::Down, Wrap::Stop), 1);
    }

    #[test]
    fn ties_go_to_the_nearer_center_across_then_the_first_listed() {
        // Two buttons under a wide header, both overlapping it across:
        // the one whose center is nearer the header's.
        let widgets = [
            widget(0, 0.0, 0.0, 100.0, 10.0),
            widget(1, 0.0, 20.0, 30.0, 10.0),
            widget(2, 40.0, 20.0, 30.0, 10.0),
            widget(3, 40.0, 20.0, 30.0, 10.0),
        ];
        assert_eq!(go(&widgets, 0, Direction::Down, Wrap::Stop), 2);
        // Back up from either, to the header; and from 2 right, nothing:
        // 3 lies on it, its center not past.
        assert_eq!(go(&widgets, 3, Direction::Up, Wrap::Stop), 0);
        assert_eq!(go(&widgets, 2, Direction::Right, Wrap::Stop), 2);
    }

    #[test]
    fn a_widget_of_the_same_id_is_never_a_candidate() {
        let mut rows = column();
        rows[2].id = rows[0].id;
        // From row 0, down: row 1; from row 1, down, past 2 (row 0's id)
        // to 3.
        assert_eq!(go(&rows, 0, Direction::Down, Wrap::Around), 1);
        assert_eq!(
            nearest(rows.iter(), &rows[1], Direction::Down, Wrap::Around),
            rows[2].id,
            "row 2, which is row 0's id, from row 1"
        );
    }
}
