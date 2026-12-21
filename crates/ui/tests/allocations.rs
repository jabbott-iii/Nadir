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
//! up, and the focus moved; and a screen of every kind of widget, laid
//! out, used and drawn.

use std::num::NonZeroU32;

use nadir_core::{GenIndex, Handle, Key, Rect, Vec2};
use nadir_input::UiEvent;
use nadir_platform::thread_alloc_counts;
use nadir_render::{SpriteDraw, TextLayout, UiList};
use nadir_ui::{
    Alignment, Anchor, Container, Direction, Edge, GlyphAt, Insets, Layout, Length, NineSlice,
    Press, Scope, TextMeasure, Ui, UiId, UiInput, UiStyle, Wrap,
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

/// A measure of every character 4 units wide on lines 8 high, which
/// neither wraps nor reads markup, and allocates nothing.
struct Mono;

impl TextMeasure for Mono {
    fn line_height(&self) -> f32 {
        8.0
    }

    fn measure(&self, text: &str, layout: &TextLayout) -> Vec2 {
        let width = text.chars().count() as f32 * 4.0;
        Vec2::new(width.max(layout.max_width.unwrap_or(0) as f32), 8.0)
    }

    fn layout(&mut self, text: &str, layout: &TextLayout, out: &mut Vec<GlyphAt>) -> Vec2 {
        for (index, (byte, _)) in text.char_indices().enumerate() {
            out.push(GlyphAt {
                byte,
                x: index as f32 * 4.0,
                advance: 4.0,
                line: 0,
            });
        }
        self.measure(text, layout)
    }
}

fn handle<T>(index: u32) -> Handle<T> {
    Handle::new(GenIndex::new(index, NonZeroU32::MIN))
}

/// The state a screen of widgets changes.
struct Screen {
    on: bool,
    volume: f32,
    selected: Option<usize>,
    tab: usize,
    name: String,
}

/// One pass of a screen of every kind of widget, in a framed panel: tabs,
/// labels, rich text with icons, an image, progress bars, buttons, toggles,
/// sliders, a list of 40 rows that scrolls, and a text field being edited;
/// then drawn.
fn widgets(
    ui: &mut Ui,
    style: &UiStyle,
    input: &UiInput<'_>,
    screen: &mut Screen,
    list: &mut UiList,
) {
    let mut measure = Mono;
    let icon = SpriteDraw::new(handle(4), Vec2::ZERO, Vec2::new(6.0, 6.0));
    {
        let mut pass = ui.begin(input, style, &mut measure);
        let panel = pass.id("panel");
        pass.panel(
            panel,
            Container::column()
                .anchored(Anchor::edge(Edge::Center, Vec2::ZERO))
                .padding(Insets::all(4.0))
                .spacing(2.0)
                .scope(Scope::Own),
        );
        pass.tabs(pass.id("tabs"), ["Ship", "Cargo", "Crew"], &mut screen.tab);
        pass.label("{c:#ff0}Hull{/c} 82%");
        pass.wrapped("A long line of text that wraps at its width.", 120.0);
        pass.rich("Fuel {i:0} 40 and ammo {i:0} 12", Some(120.0), &[icon]);
        pass.image(icon);
        for share in 0..5_u8 {
            pass.progress(f32::from(share) / 4.0, Vec2::new(60.0, 4.0));
        }
        pass.open(pass.id("buttons"), Container::row().spacing(2.0));
        for label in ["Repair", "Refit", "Sell", "Leave"] {
            pass.button(label);
        }
        pass.close();
        pass.toggle("Autopilot", &mut screen.on);
        pass.slider("Volume", &mut screen.volume, 0.0, 1.0, 0.05);
        let labels = (0..40_u32).map(|row| match row % 4 {
            0 => "Ore",
            1 => "Ice",
            2 => "Alloys",
            _ => "Fuel cells",
        });
        pass.list(
            pass.id("list"),
            Vec2::new(120.0, 60.0),
            labels,
            &mut screen.selected,
        );
        pass.text_field("name", &mut screen.name, 120.0, 24);
        pass.close();
    }
    list.clear();
    ui.draw(list);
}

#[test]
fn a_warm_pass_of_widgets_allocates_nothing() {
    let frame = NineSlice {
        texture: handle(3),
        uv: Rect::new(Vec2::ZERO, Vec2::ONE),
        size: Vec2::splat(12.0),
        border: Insets::all(4.0),
    };
    let mut style = UiStyle::new(handle(1), handle(2), Rect::new(Vec2::ZERO, Vec2::ONE));
    style.panel = Some(frame);
    style.button = Some(frame);
    let mut screen = Screen {
        on: false,
        volume: 0.5,
        selected: Some(3),
        tab: 1,
        name: String::from("Pathfinder"),
    };
    let mut ui = Ui::new();
    let mut list = UiList::new();
    let size = Vec2::new(480.0, 270.0);
    let rest = UiInput {
        size,
        ..UiInput::NONE
    };
    widgets(&mut ui, &style, &rest, &mut screen, &mut list);
    // Start editing the field: the panel is its scope, and its last widget.
    let panel = UiId::ROOT.with("panel");
    ui.set_scope(panel);
    ui.set_focus(Some(panel.with("name")));
    let confirm = UiInput {
        confirm: Press::PRESSED,
        ..rest
    };
    widgets(&mut ui, &style, &confirm, &mut screen, &mut list);
    assert_eq!(ui.editing(), Some(panel.with("name")));
    // Each pass types a letter and takes it away, turns the wheel over the
    // list and drags the slider, so that what it holds stays as large.
    let typed = [
        UiEvent::Text('x'),
        UiEvent::Key {
            key: Key::Backspace,
            pressed: true,
            repeat: false,
        },
    ];
    let list_at = ui
        .layout()
        .rect(panel.with("list"))
        .expect("the list")
        .center();
    let busy = UiInput {
        pointer: Some(list_at),
        wheel: Vec2::new(0.0, -1.0),
        typed: &typed,
        ..rest
    };
    for _ in 0..2 {
        widgets(&mut ui, &style, &busy, &mut screen, &mut list);
    }
    let before = thread_alloc_counts();
    for _ in 0..20 {
        widgets(&mut ui, &style, &busy, &mut screen, &mut list);
    }
    let counted = thread_alloc_counts().since(before);
    assert_eq!(counted.allocations, 0, "{counted:?}");
    assert_eq!(counted.deallocations, 0, "{counted:?}");
    assert_eq!(ui.editing(), Some(panel.with("name")), "still editing");
    assert_eq!(screen.name, "Pathfinder");
    assert!(
        ui.scroll_offset(panel.with("list"))
            .is_some_and(|offset| offset > 0.0)
    );
    assert!(!list.is_empty());
}
