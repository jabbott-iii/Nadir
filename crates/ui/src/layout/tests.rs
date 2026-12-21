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

//! The layout's tests: each arrangement's exact rects, padding, spacing,
//! alignment, lengths, anchors, the sizes of the pass before, and focus
//! by scope.

use nadir_core::{Rect, Vec2};

use super::*;
use crate::anchor::Edge;

const UI: Vec2 = Vec2::new(480.0, 270.0);

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(Vec2::new(x, y), Vec2::new(w, h))
}

fn id(key: &str) -> UiId {
    UiId::ROOT.with(key)
}

#[test]
fn a_column_stacks_its_widgets_inside_its_padding() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(
        id("column"),
        Container::column()
            .padding(Insets {
                left: 1.0,
                top: 2.0,
                right: 3.0,
                bottom: 4.0,
            })
            .spacing(5.0),
    );
    let a = layout.widget(id("a"), Vec2::new(30.0, 10.0));
    let b = layout.widget(id("b"), Vec2::new(50.0, 20.0));
    let c = layout.widget(id("c"), Vec2::new(40.0, 0.0));
    let column = layout.close();
    layout.finish();
    assert_eq!(a, rect(1.0, 2.0, 30.0, 10.0));
    assert_eq!(b, rect(1.0, 17.0, 50.0, 20.0));
    assert_eq!(c, rect(1.0, 42.0, 40.0, 0.0));
    // 50 wide and 40 high of children, and the padding.
    assert_eq!(column, Some(rect(0.0, 0.0, 54.0, 46.0)));
}

#[test]
fn a_row_places_its_widgets_left_to_right() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(
        id("row"),
        Container::row()
            .padding(Insets::symmetric(4.0, 2.0))
            .spacing(3.0),
    );
    let a = layout.widget(id("a"), Vec2::new(10.0, 8.0));
    let b = layout.widget(id("b"), Vec2::new(20.0, 12.0));
    let row = layout.close();
    assert_eq!(a, rect(4.0, 2.0, 10.0, 8.0));
    assert_eq!(b, rect(17.0, 2.0, 20.0, 12.0));
    assert_eq!(row, Some(rect(0.0, 0.0, 41.0, 16.0)));
}

#[test]
fn a_grid_fills_its_cells_a_row_at_a_time() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(
        id("grid"),
        Container::grid(3, Vec2::new(20.0, 10.0))
            .padding(Insets::all(2.0))
            .spacing(4.0),
    );
    let cells: Vec<Rect> = (0..4)
        .map(|cell| layout.widget(layout.id(cell), Vec2::new(20.0, 10.0)))
        .collect();
    let grid = layout.close();
    assert_eq!(
        cells,
        [
            rect(2.0, 2.0, 20.0, 10.0),
            rect(26.0, 2.0, 20.0, 10.0),
            rect(50.0, 2.0, 20.0, 10.0),
            rect(2.0, 16.0, 20.0, 10.0),
        ]
    );
    // Three cells across and two down, however small the widgets.
    assert_eq!(grid, Some(rect(0.0, 0.0, 72.0, 28.0)));
}

#[test]
fn a_grid_aligns_each_widget_in_its_cell_and_a_grid_of_no_columns_has_one() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(
        id("grid"),
        Container::grid(0, Vec2::new(20.0, 10.0)).align(Alignment::Center),
    );
    let a = layout.widget(id("a"), Vec2::new(8.0, 4.0));
    let b = layout.widget(id("b"), Vec2::new(8.0, 4.0));
    let grid = layout.close();
    assert_eq!(a, rect(6.0, 3.0, 8.0, 4.0));
    assert_eq!(b, rect(6.0, 13.0, 8.0, 4.0), "one column: the next row");
    assert_eq!(grid, Some(rect(0.0, 0.0, 20.0, 20.0)));
    layout.begin(UI);
    layout.open(
        id("stretched"),
        Container::grid(2, Vec2::new(20.0, 10.0)).align(Alignment::Stretch),
    );
    assert_eq!(
        layout.widget(id("c"), Vec2::new(8.0, 4.0)),
        rect(0.0, 0.0, 20.0, 10.0)
    );
}

#[test]
fn an_overlay_puts_each_child_at_its_origin() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(
        id("overlay"),
        Container::overlay().padding(Insets::all(3.0)),
    );
    let frame = layout.widget(id("frame"), Vec2::new(40.0, 20.0));
    let badge = layout.widget(id("badge"), Vec2::new(8.0, 30.0));
    let overlay = layout.close();
    assert_eq!(frame, rect(3.0, 3.0, 40.0, 20.0));
    assert_eq!(badge, rect(3.0, 3.0, 8.0, 30.0));
    assert_eq!(overlay, Some(rect(0.0, 0.0, 46.0, 36.0)));
}

#[test]
fn an_overlay_of_known_size_aligns_both_ways() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(
        id("overlay"),
        Container::overlay()
            .width(Length::Fixed(40.0))
            .height(Length::Fixed(20.0))
            .align(Alignment::End),
    );
    assert_eq!(
        layout.widget(id("badge"), Vec2::new(8.0, 6.0)),
        rect(32.0, 14.0, 8.0, 6.0)
    );
}

#[test]
fn alignment_across_a_column_of_fixed_width() {
    let mut layout = Layout::new();
    for (align, x, width) in [
        (Alignment::Start, 0.0, 20.0),
        (Alignment::Center, 40.0, 20.0),
        (Alignment::End, 80.0, 20.0),
        (Alignment::Stretch, 0.0, 100.0),
    ] {
        layout.begin(UI);
        layout.open(
            id("column"),
            Container::column().width(Length::Fixed(100.0)).align(align),
        );
        let widget = layout.widget(id("a"), Vec2::new(20.0, 10.0));
        let column = layout.close();
        assert_eq!(widget, rect(x, 0.0, width, 10.0), "{align:?}");
        assert_eq!(column, Some(rect(0.0, 0.0, 100.0, 10.0)), "{align:?}");
        layout.finish();
    }
}

#[test]
fn alignment_down_a_row_of_fixed_height() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(
        id("row"),
        Container::row()
            .height(Length::Fixed(30.0))
            .align(Alignment::Center),
    );
    assert_eq!(
        layout.widget(id("a"), Vec2::new(20.0, 10.0)),
        rect(0.0, 10.0, 20.0, 10.0)
    );
}

#[test]
fn a_column_that_fits_its_children_centers_them_by_its_width_of_the_pass_before() {
    let mut layout = Layout::new();
    let pass = |layout: &mut Layout| {
        layout.begin(UI);
        layout.open(id("column"), Container::column().align(Alignment::Center));
        let narrow = layout.widget(id("narrow"), Vec2::new(20.0, 10.0));
        let wide = layout.widget(id("wide"), Vec2::new(60.0, 10.0));
        let column = layout.close();
        layout.finish();
        (narrow, wide, column)
    };
    // The first pass knows no width: each child at the start.
    let (narrow, wide, column) = pass(&mut layout);
    assert_eq!(narrow, rect(0.0, 0.0, 20.0, 10.0));
    assert_eq!(wide, rect(0.0, 10.0, 60.0, 10.0));
    assert_eq!(column, Some(rect(0.0, 0.0, 60.0, 20.0)));
    // The second centers them in the 60 it found.
    let (narrow, wide, column) = pass(&mut layout);
    assert_eq!(narrow, rect(20.0, 0.0, 20.0, 10.0));
    assert_eq!(wide, rect(0.0, 10.0, 60.0, 10.0));
    assert_eq!(column, Some(rect(0.0, 0.0, 60.0, 20.0)), "settled");
}

#[test]
fn a_fitting_container_whose_children_shrink_settles_in_one_pass() {
    let mut layout = Layout::new();
    let mut pass = |width: f32| {
        layout.begin(UI);
        layout.open(id("column"), Container::column().align(Alignment::Center));
        layout.widget(id("a"), Vec2::new(width, 10.0));
        let column = layout.close();
        layout.finish();
        column
    };
    assert_eq!(pass(100.0), Some(rect(0.0, 0.0, 100.0, 10.0)));
    // The child, centered in the 100 of the pass before, is 80: the
    // column's width counts its own width, not where it was centered.
    assert_eq!(pass(80.0), Some(rect(0.0, 0.0, 80.0, 10.0)));
    assert_eq!(pass(80.0), Some(rect(0.0, 0.0, 80.0, 10.0)));
}

#[test]
fn stretched_widgets_do_not_hold_a_fitting_column_open() {
    let mut layout = Layout::new();
    let mut pass = |width: f32| {
        layout.begin(UI);
        layout.open(id("column"), Container::column().align(Alignment::Stretch));
        let a = layout.widget(id("a"), Vec2::new(width, 10.0));
        let b = layout.widget(id("b"), Vec2::new(30.0, 10.0));
        let column = layout.close();
        layout.finish();
        (a, b, column)
    };
    let (_, b, column) = pass(100.0);
    assert_eq!(b, rect(0.0, 10.0, 30.0, 10.0), "no width known: its own");
    assert_eq!(column, Some(rect(0.0, 0.0, 100.0, 20.0)));
    let (a, b, column) = pass(50.0);
    assert_eq!(a, rect(0.0, 0.0, 100.0, 10.0), "as wide as the last pass");
    assert_eq!(b, rect(0.0, 10.0, 100.0, 10.0));
    assert_eq!(
        column,
        Some(rect(0.0, 0.0, 50.0, 20.0)),
        "by the asked sizes"
    );
}

#[test]
fn space_before_the_first_child_counts_and_after_the_last_does_not() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(id("column"), Container::column().spacing(2.0));
    layout.space(6.0);
    let a = layout.widget(id("a"), Vec2::new(10.0, 10.0));
    layout.space(4.0);
    let b = layout.widget(id("b"), Vec2::new(10.0, 10.0));
    layout.space(30.0);
    let column = layout.close();
    assert_eq!(a, rect(0.0, 6.0, 10.0, 10.0));
    assert_eq!(b, rect(0.0, 22.0, 10.0, 10.0), "6 + 10 + 2 + 4");
    assert_eq!(column, Some(rect(0.0, 0.0, 10.0, 32.0)));
}

#[test]
fn space_does_nothing_in_a_grid_or_an_overlay() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.space(50.0);
    assert_eq!(
        layout.widget(id("root"), Vec2::new(4.0, 4.0)),
        rect(0.0, 0.0, 4.0, 4.0)
    );
    layout.open(id("grid"), Container::grid(2, Vec2::splat(10.0)));
    layout.space(50.0);
    assert_eq!(
        layout.widget(id("a"), Vec2::splat(10.0)),
        rect(0.0, 0.0, 10.0, 10.0)
    );
}

#[test]
fn containers_nest_and_each_counts_as_its_parent_s_child() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(id("column"), Container::column().spacing(4.0));
    layout.open(id("row"), Container::row().spacing(2.0));
    let a = layout.widget(id("a"), Vec2::new(10.0, 10.0));
    let b = layout.widget(id("b"), Vec2::new(10.0, 6.0));
    let row = layout.close();
    let c = layout.widget(id("c"), Vec2::new(5.0, 5.0));
    let column = layout.close();
    assert_eq!(a, rect(0.0, 0.0, 10.0, 10.0));
    assert_eq!(b, rect(12.0, 0.0, 10.0, 6.0));
    assert_eq!(row, Some(rect(0.0, 0.0, 22.0, 10.0)));
    assert_eq!(c, rect(0.0, 14.0, 5.0, 5.0));
    assert_eq!(column, Some(rect(0.0, 0.0, 22.0, 19.0)));
}

#[test]
fn fill_takes_the_space_its_parent_offers() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(
        id("row"),
        Container::row()
            .width(Length::Fixed(100.0))
            .height(Length::Fixed(20.0))
            .padding(Insets::all(2.0))
            .spacing(4.0),
    );
    layout.widget(id("icon"), Vec2::new(16.0, 16.0));
    layout.open(
        id("rest"),
        Container::column().width(Length::Fill).height(Length::Fill),
    );
    let rest = layout.close();
    // 96 of content less 16 and 4 across; all 16 of its height.
    assert_eq!(rest, Some(rect(22.0, 2.0, 76.0, 16.0)));
}

#[test]
fn fill_with_nothing_open_or_anchored_is_the_ui() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(
        id("screen"),
        Container::overlay()
            .width(Length::Fill)
            .height(Length::Fill),
    );
    layout.open(
        id("bar"),
        Container::row()
            .anchored(Anchor::edge(Edge::Bottom, Vec2::ZERO))
            .width(Length::Fill)
            .height(Length::Fixed(10.0)),
    );
    assert_eq!(layout.close(), Some(rect(0.0, 260.0, 480.0, 10.0)));
    assert_eq!(layout.close(), Some(rect(0.0, 0.0, 480.0, 270.0)));
}

#[test]
fn fill_whose_space_is_unknown_fits_until_it_is_known() {
    let mut layout = Layout::new();
    let mut pass = || {
        layout.begin(UI);
        layout.open(id("column"), Container::column());
        layout.widget(id("title"), Vec2::new(80.0, 10.0));
        layout.open(id("bar"), Container::row().width(Length::Fill));
        layout.widget(id("a"), Vec2::new(10.0, 4.0));
        let bar = layout.close();
        layout.close();
        layout.finish();
        bar
    };
    assert_eq!(pass(), Some(rect(0.0, 10.0, 10.0, 4.0)), "fits");
    assert_eq!(pass(), Some(rect(0.0, 10.0, 80.0, 4.0)), "the column's 80");
}

#[test]
fn fill_along_a_fitting_container_s_flow_fits_and_does_not_grow() {
    let mut layout = Layout::new();
    let mut pass = || {
        layout.begin(UI);
        layout.open(id("column"), Container::column());
        layout.open(id("body"), Container::row().height(Length::Fill));
        layout.widget(id("a"), Vec2::new(10.0, 10.0));
        let body = layout.close();
        layout.widget(id("footer"), Vec2::new(10.0, 6.0));
        let column = layout.close();
        layout.finish();
        (body, column)
    };
    // The rest of a column that fits would hold the footer's room from the
    // pass before, and grow by it each pass: the fill fits instead.
    for _ in 0..4 {
        assert_eq!(
            pass(),
            (
                Some(rect(0.0, 0.0, 10.0, 10.0)),
                Some(rect(0.0, 0.0, 10.0, 16.0))
            )
        );
    }
}

#[test]
fn fill_across_a_fitting_container_settles_on_its_widest_child() {
    let mut layout = Layout::new();
    let mut pass = || {
        layout.begin(UI);
        layout.open(id("column"), Container::column().align(Alignment::Center));
        layout.widget(id("title"), Vec2::new(60.0, 10.0));
        layout.open(id("bar"), Container::row().width(Length::Fill));
        let icon = layout.widget(id("icon"), Vec2::new(8.0, 8.0));
        let bar = layout.close();
        let column = layout.close();
        layout.finish();
        (icon, bar, column)
    };
    let column = Some(rect(0.0, 0.0, 60.0, 18.0));
    assert_eq!(
        pass(),
        (
            rect(0.0, 10.0, 8.0, 8.0),
            Some(rect(0.0, 10.0, 8.0, 8.0)),
            column
        )
    );
    let settled = (
        rect(0.0, 10.0, 8.0, 8.0),
        Some(rect(0.0, 10.0, 60.0, 8.0)),
        column,
    );
    for _ in 0..3 {
        assert_eq!(pass(), settled);
    }
}

#[test]
fn min_and_max_hold_a_size_the_minimum_winning() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(id("small"), Container::row().min(Vec2::new(30.0, 12.0)));
    layout.widget(id("a"), Vec2::new(10.0, 10.0));
    assert_eq!(layout.close(), Some(rect(0.0, 0.0, 30.0, 12.0)));
    layout.open(id("large"), Container::row().max(Vec2::new(15.0, 5.0)));
    layout.widget(id("b"), Vec2::new(40.0, 10.0));
    assert_eq!(layout.close(), Some(rect(0.0, 0.0, 15.0, 5.0)));
    layout.open(
        id("fixed"),
        Container::row()
            .width(Length::Fixed(100.0))
            .max(Vec2::new(50.0, 50.0))
            .min(Vec2::new(60.0, 0.0)),
    );
    assert_eq!(layout.close(), Some(rect(0.0, 0.0, 60.0, 0.0)));
}

#[test]
fn an_anchored_container_leaves_its_parent_s_flow() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(id("column"), Container::column());
    layout.widget(id("a"), Vec2::new(10.0, 10.0));
    layout.open(
        id("corner"),
        Container::row()
            .anchored(Anchor::edge(Edge::BottomRight, Vec2::new(-2.0, -2.0)))
            .width(Length::Fixed(20.0))
            .height(Length::Fixed(8.0)),
    );
    assert_eq!(layout.close(), Some(rect(458.0, 260.0, 20.0, 8.0)));
    let b = layout.widget(id("b"), Vec2::new(10.0, 10.0));
    assert_eq!(b, rect(0.0, 10.0, 10.0, 10.0), "the column goes on");
    assert_eq!(layout.close(), Some(rect(0.0, 0.0, 10.0, 20.0)));
}

#[test]
fn an_anchored_container_that_fits_is_placed_by_its_size_of_the_pass_before() {
    let mut layout = Layout::new();
    let mut pass = || {
        layout.begin(UI);
        layout.open(
            id("toast"),
            Container::column().anchored(Anchor::edge(Edge::BottomRight, Vec2::ZERO)),
        );
        layout.widget(id("text"), Vec2::new(40.0, 10.0));
        let toast = layout.close();
        layout.finish();
        toast
    };
    // No size known: its top-left corner on the UI's bottom-right one.
    assert_eq!(pass(), Some(rect(480.0, 270.0, 40.0, 10.0)));
    assert_eq!(pass(), Some(rect(440.0, 260.0, 40.0, 10.0)), "settled");
}

#[test]
fn a_container_of_unknown_size_is_placed_by_its_minimum() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(
        id("toast"),
        Container::column()
            .anchored(Anchor::edge(Edge::BottomRight, Vec2::ZERO))
            .min(Vec2::new(30.0, 8.0)),
    );
    layout.widget(id("text"), Vec2::new(40.0, 10.0));
    // Placed as 30 by 8 against the corner, then as large as its child.
    assert_eq!(layout.close(), Some(rect(450.0, 262.0, 40.0, 10.0)));
}

#[test]
fn a_world_anchor_holds_a_label_over_a_ship() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(
        id("label"),
        Container::row()
            .anchored(Anchor::point(Vec2::new(200.0, 100.0), Vec2::new(0.5, 1.0)))
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(6.0)),
    );
    assert_eq!(layout.close(), Some(rect(185.0, 94.0, 30.0, 6.0)));
}

#[test]
fn ids_name_keys_under_the_innermost_open_container() {
    let mut layout = Layout::new();
    assert_eq!(layout.id("a"), UiId::ROOT.with("a"));
    layout.begin(UI);
    assert_eq!(layout.id("a"), UiId::ROOT.with("a"), "the root");
    layout.open(id("list"), Container::column());
    assert_eq!(layout.id(3_usize), id("list").with(3_usize));
    layout.open(id("list").with(3_usize), Container::row());
    assert_eq!(layout.id("Sell"), id("list").with(3_usize).with("Sell"));
}

#[test]
fn the_rects_of_a_pass_are_found_by_id_in_the_next() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(id("column"), Container::column());
    layout.widget(id("a"), Vec2::new(10.0, 10.0));
    layout.widget(id("b"), Vec2::new(20.0, 10.0));
    assert_eq!(layout.rect(id("a")), None, "not before the pass ends");
    layout.finish();
    assert_eq!(layout.rect(id("a")), Some(rect(0.0, 0.0, 10.0, 10.0)));
    assert_eq!(layout.rect(id("b")), Some(rect(0.0, 10.0, 20.0, 10.0)));
    assert_eq!(layout.rect(id("column")), Some(rect(0.0, 0.0, 20.0, 20.0)));
    assert_eq!(layout.rect(id("c")), None);
    // A pass that places nothing forgets them.
    layout.begin(UI);
    layout.finish();
    assert_eq!(layout.rect(id("a")), None);
}

#[test]
fn of_two_of_one_id_the_first_is_found() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(id("column"), Container::column());
    // A hundred of one id among two hundred others, each at its own
    // place, so that a sort that does not keep their order moves them.
    for key in 0..300_u32 {
        let id = if key % 3 == 0 {
            id("same")
        } else {
            id("column").with(key)
        };
        layout.widget(id, Vec2::new(10.0, 1.0));
    }
    layout.finish();
    assert_eq!(layout.rect(id("same")), Some(rect(0.0, 0.0, 10.0, 1.0)));
}

#[test]
fn finish_closes_what_is_open_and_close_with_nothing_open_is_none() {
    let mut layout = Layout::new();
    assert_eq!(layout.close(), None, "no pass");
    layout.begin(UI);
    assert_eq!(layout.close(), None, "only the root");
    layout.open(id("column"), Container::column());
    layout.open(id("row"), Container::row());
    layout.widget(id("a"), Vec2::new(10.0, 10.0));
    layout.finish();
    assert_eq!(layout.rect(id("row")), Some(rect(0.0, 0.0, 10.0, 10.0)));
    assert_eq!(layout.rect(id("column")), Some(rect(0.0, 0.0, 10.0, 10.0)));
    layout.finish();
    assert_eq!(
        layout.rect(id("a")),
        Some(rect(0.0, 0.0, 10.0, 10.0)),
        "twice is once"
    );
}

#[test]
fn begin_finishes_a_pass_left_open_and_calls_outside_a_pass_start_one() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.widget(id("a"), Vec2::new(10.0, 10.0));
    layout.begin(Vec2::new(100.0, 50.0));
    assert_eq!(layout.rect(id("a")), Some(rect(0.0, 0.0, 10.0, 10.0)));
    layout.finish();
    assert_eq!(layout.size(), Vec2::new(100.0, 50.0));
    // Outside a pass: a pass over the last size starts.
    layout.open(
        id("right"),
        Container::row()
            .anchored(Anchor::edge(Edge::Right, Vec2::ZERO))
            .width(Length::Fixed(10.0))
            .height(Length::Fixed(10.0)),
    );
    assert_eq!(layout.close(), Some(rect(90.0, 20.0, 10.0, 10.0)));
}

#[test]
fn a_widget_with_nothing_open_goes_at_the_top_left() {
    let mut layout = Layout::new();
    layout.begin(UI);
    assert_eq!(
        layout.widget(id("a"), Vec2::new(10.0, 10.0)),
        rect(0.0, 0.0, 10.0, 10.0)
    );
    assert_eq!(
        layout.widget(id("b"), Vec2::new(10.0, 10.0)),
        rect(0.0, 0.0, 10.0, 10.0)
    );
}

#[test]
fn a_scrolled_container_moves_its_children_but_not_itself_or_what_it_fits() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(
        id("view"),
        Container::column()
            .height(Length::Fixed(20.0))
            .padding(Insets::all(2.0))
            .spacing(1.0)
            .scrolled(Vec2::new(3.0, 15.0)),
    );
    let a = layout.widget(id("a"), Vec2::new(30.0, 10.0));
    let b = layout.widget(id("b"), Vec2::new(30.0, 10.0));
    let extent = layout.extent();
    let view = layout.close();
    layout.finish();
    // Each child 15 up and 3 left of where it would go.
    assert_eq!(a, rect(-1.0, -13.0, 30.0, 10.0));
    assert_eq!(b, rect(-1.0, -2.0, 30.0, 10.0));
    // The extent is counted unscrolled: 30 by 10, 1 and 10.
    assert_eq!(extent, Vec2::new(30.0, 21.0));
    // The container is where it goes, as wide as it fits, its height fixed.
    assert_eq!(view, Some(rect(0.0, 0.0, 34.0, 20.0)));
}

#[test]
fn current_is_the_open_container_s_rect_as_it_opened() {
    let mut layout = Layout::new();
    let pass = |layout: &mut Layout| {
        layout.begin(UI);
        let ui = layout.current();
        layout.open(
            id("fixed"),
            Container::column()
                .anchored(Anchor::point(Vec2::new(10.0, 20.0), Vec2::ZERO))
                .width(Length::Fixed(40.0))
                .height(Length::Fixed(30.0)),
        );
        let fixed = layout.current();
        layout.close();
        layout.open(id("fits"), Container::column().min(Vec2::new(5.0, 6.0)));
        let fits = layout.current();
        layout.widget(id("a"), Vec2::new(50.0, 8.0));
        let after = layout.current();
        layout.close();
        layout.finish();
        (ui, fixed, fits, after)
    };
    let (ui, fixed, fits, after) = pass(&mut layout);
    assert_eq!(ui, rect(0.0, 0.0, 480.0, 270.0));
    assert_eq!(fixed, rect(10.0, 20.0, 40.0, 30.0));
    // Unknown in its first pass: its minimum, which a child does not move.
    assert_eq!(fits, rect(0.0, 0.0, 5.0, 6.0));
    assert_eq!(after, fits);
    // Its size from the pass before, in the next.
    let (_, _, fits, _) = pass(&mut layout);
    assert_eq!(fits, rect(0.0, 0.0, 50.0, 8.0));
    // Outside a pass, the UI of the last.
    assert_eq!(layout.current(), rect(0.0, 0.0, 480.0, 270.0));
}

#[test]
fn extent_grows_with_each_child_and_is_zero_with_none() {
    let mut layout = Layout::new();
    assert_eq!(layout.extent(), Vec2::ZERO);
    layout.begin(UI);
    layout.open(id("row"), Container::row().spacing(2.0));
    assert_eq!(layout.extent(), Vec2::ZERO);
    layout.widget(id("a"), Vec2::new(10.0, 4.0));
    assert_eq!(layout.extent(), Vec2::new(10.0, 4.0));
    layout.space(3.0);
    layout.widget(id("b"), Vec2::new(5.0, 7.0));
    assert_eq!(layout.extent(), Vec2::new(20.0, 7.0));
}

#[test]
fn scope_is_the_innermost_container_with_a_focus_of_its_own() {
    let mut layout = Layout::new();
    assert_eq!(layout.scope(), UiId::ROOT);
    layout.begin(UI);
    assert_eq!(layout.scope(), UiId::ROOT);
    layout.open(id("window"), Container::column().scope(Scope::Own));
    layout.open(layout.id("inner"), Container::row());
    assert_eq!(layout.scope(), id("window"));
    layout.close();
    layout.close();
    assert_eq!(layout.scope(), UiId::ROOT);
}

/// A column of three focusable rows in `scope`'s container.
fn rows(layout: &mut Layout, column: &str, scope: Scope, x: f32) {
    layout.open(
        id(column),
        Container::column()
            .anchored(Anchor::point(Vec2::new(x, 0.0), Vec2::ZERO))
            .scope(scope),
    );
    for row in 0..3_usize {
        layout.focusable(layout.id(row), Vec2::new(50.0, 10.0));
    }
    layout.close();
}

#[test]
fn focus_moves_among_a_scope_s_widgets_alone() {
    let mut layout = Layout::new();
    layout.begin(UI);
    rows(&mut layout, "left", Scope::Own, 0.0);
    rows(&mut layout, "right", Scope::Own, 100.0);
    layout.finish();
    let (left, right) = (id("left"), id("right"));
    assert_eq!(
        layout.move_focus(left, Direction::Down, Wrap::Around),
        Some(left.with(0_usize)),
        "none focused: the first"
    );
    assert_eq!(
        layout.move_focus(left, Direction::Down, Wrap::Around),
        Some(left.with(1_usize))
    );
    // Right from the left column finds nothing in its own scope, though
    // the right column lies that way.
    assert_eq!(
        layout.move_focus(left, Direction::Right, Wrap::Around),
        Some(left.with(1_usize))
    );
    assert_eq!(
        layout.move_focus(right, Direction::Up, Wrap::Around),
        Some(right.with(0_usize))
    );
    assert_eq!(layout.focused(left), Some(left.with(1_usize)), "kept");
    assert_eq!(layout.focused(UiId::ROOT), None);
}

#[test]
fn a_container_that_inherits_its_scope_puts_its_widgets_in_its_parent_s() {
    let mut layout = Layout::new();
    layout.begin(UI);
    layout.open(id("window"), Container::row().scope(Scope::Own));
    rows(&mut layout, "a", Scope::Inherit, 0.0);
    rows(&mut layout, "b", Scope::Inherit, 100.0);
    layout.close();
    layout.finish();
    let window = id("window");
    layout.set_focus(window, Some(id("a").with(1_usize)));
    assert_eq!(
        layout.move_focus(window, Direction::Right, Wrap::Stop),
        Some(id("b").with(1_usize)),
        "across, to the row in line"
    );
    assert_eq!(
        layout.move_focus(UiId::ROOT, Direction::Down, Wrap::Around),
        None,
        "the root has none"
    );
}

#[test]
fn nearest_from_a_widget_not_placed_is_the_scope_s_first_and_an_empty_scope_has_none() {
    let mut layout = Layout::new();
    assert_eq!(
        layout.nearest(UiId::ROOT, id("x"), Direction::Down, Wrap::Around),
        None
    );
    layout.begin(UI);
    rows(&mut layout, "column", Scope::Inherit, 0.0);
    layout.finish();
    let column = id("column");
    assert_eq!(
        layout.nearest(UiId::ROOT, id("gone"), Direction::Down, Wrap::Around),
        Some(column.with(0_usize))
    );
    assert_eq!(
        layout.nearest(
            UiId::ROOT,
            column.with(2_usize),
            Direction::Down,
            Wrap::Around
        ),
        Some(column.with(0_usize))
    );
    assert_eq!(
        layout.nearest(
            id("elsewhere"),
            column.with(0_usize),
            Direction::Down,
            Wrap::Around
        ),
        None
    );
}

#[test]
fn set_focus_gives_takes_and_moves_a_scope_s_focus() {
    let mut layout = Layout::new();
    let scope = id("window");
    layout.set_focus(scope, None);
    assert_eq!(layout.focused(scope), None);
    layout.set_focus(scope, Some(id("a")));
    layout.set_focus(UiId::ROOT, Some(id("b")));
    layout.set_focus(scope, Some(id("c")));
    assert_eq!(layout.focused(scope), Some(id("c")));
    assert_eq!(layout.focused(UiId::ROOT), Some(id("b")));
    layout.set_focus(scope, None);
    assert_eq!(layout.focused(scope), None);
    assert_eq!(layout.focused(UiId::ROOT), Some(id("b")));
}

#[test]
fn focus_moves_by_the_rects_of_the_pass_before() {
    let mut layout = Layout::new();
    layout.begin(UI);
    rows(&mut layout, "column", Scope::Inherit, 0.0);
    layout.finish();
    // A pass under way, with other widgets: the move uses the last one's.
    layout.begin(UI);
    layout.focusable(id("other"), Vec2::new(10.0, 10.0));
    let column = id("column");
    assert_eq!(
        layout.nearest(
            UiId::ROOT,
            column.with(0_usize),
            Direction::Down,
            Wrap::Stop
        ),
        Some(column.with(1_usize))
    );
}
