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

//! A pass that places what the one before did allocates nothing, counted
//! by the platform's `dev` allocation counter (a dev-dependency installs
//! it): containers of every arrangement, nested and anchored, a few
//! hundred widgets, many of them focusable in two scopes, the rects looked
//! up, and the focus moved.

use nadir_core::Vec2;
use nadir_platform::thread_alloc_counts;
use nadir_ui::{
    Alignment, Anchor, Container, Direction, Edge, Insets, Layout, Length, Scope, UiId, Wrap,
};

/// One pass of a screen: a window with a grid of 60 cells and a list of
/// 40 rows of buttons, a bar along the bottom, and 50 labels over points.
fn pass(layout: &mut Layout) {
    layout.begin(Vec2::new(480.0, 270.0));
    let window = UiId::ROOT.with("Cargo");
    layout.open(
        window,
        Container::row()
            .anchored(Anchor::edge(Edge::Center, Vec2::ZERO))
            .padding(Insets::all(4.0))
            .spacing(4.0)
            .align(Alignment::Center)
            .scope(Scope::Own),
    );
    layout.open(
        layout.id("grid"),
        Container::grid(6, Vec2::splat(16.0)).spacing(2.0),
    );
    for cell in 0..60_usize {
        layout.focusable(layout.id(cell), Vec2::splat(16.0));
    }
    layout.close();
    layout.open(
        layout.id("list"),
        Container::column().spacing(1.0).align(Alignment::Stretch),
    );
    for row in 0..40_usize {
        layout.open(layout.id(row), Container::row().spacing(2.0));
        layout.widget(layout.id("name"), Vec2::new(60.0, 8.0));
        layout.focusable(layout.id("Sell"), Vec2::new(20.0, 8.0));
        layout.close();
    }
    layout.close();
    layout.close();
    layout.open(
        UiId::ROOT.with("bar"),
        Container::row()
            .anchored(Anchor::edge(Edge::Bottom, Vec2::ZERO))
            .width(Length::Fill)
            .padding(Insets::symmetric(4.0, 2.0)),
    );
    for button in ["Map", "Fleet", "Cargo", "Log"] {
        layout.focusable(layout.id(button), Vec2::new(30.0, 10.0));
        layout.space(6.0);
    }
    layout.close();
    for label in 0..50_u32 {
        let at = Vec2::new(label as f32 * 9.0, 100.0);
        layout.open(
            UiId::ROOT.with(("label", label)),
            Container::overlay().anchored(Anchor::point(at, Vec2::new(0.5, 1.0))),
        );
        layout.widget(layout.id("text"), Vec2::new(24.0, 6.0));
        layout.close();
    }
    layout.finish();
    let window_focus = layout.move_focus(window, Direction::Right, Wrap::Around);
    let root_focus = layout.move_focus(UiId::ROOT, Direction::Left, Wrap::Stop);
    assert!(window_focus.is_some() && root_focus.is_some());
    assert!(layout.rect(window).is_some());
}

#[test]
fn a_warm_pass_allocates_nothing() {
    let mut layout = Layout::new();
    // Two passes to warm: the first grows the lists, the second the
    // focus's entry for each scope.
    pass(&mut layout);
    pass(&mut layout);
    let before = thread_alloc_counts();
    for _ in 0..20 {
        pass(&mut layout);
    }
    let counted = thread_alloc_counts().since(before);
    assert_eq!(counted.allocations, 0, "{counted:?}");
    assert_eq!(counted.deallocations, 0, "{counted:?}");
}
