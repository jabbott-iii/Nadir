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
//! up, and the focus moved; a screen of every kind of widget, laid out,
//! used and drawn; and a modal window of slots, each with a tooltip, while
//! an item is dragged, a tooltip shows, or a context menu is open.

use std::num::NonZeroU32;

use nadir_core::{GenIndex, Handle, Key, Rect, Vec2};
use nadir_input::UiEvent;
use nadir_platform::thread_alloc_counts;
use nadir_render::{SpriteDraw, TextLayout, UiDraw, UiList, ViewSlot};
use nadir_ui::{
    Alignment, Anchor, Container, Direction, Dropped, Edge, GlyphAt, Insets, Item, Layout, Length,
    NineSlice, Press, Scope, TOOLTIP_DELAY, TextMeasure, Ui, UiId, UiInput, UiStyle, Wrap,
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
/// labels, rich text with icons, an image, a world view, progress bars, buttons, toggles,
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
        pass.world_view(ViewSlot::A, Vec2::new(40.0, 20.0));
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

/// One pass of a trade screen: a button, and over it a modal window of a
/// grid of 12 slots, the first six holding an item, each slot with a
/// tooltip, and a button with a context menu of three rows; then drawn.
/// Returns what was dropped.
fn trade(
    ui: &mut Ui,
    style: &UiStyle,
    input: &UiInput<'_>,
    held: &[Option<u8>; 12],
    list: &mut UiList,
) -> Option<Dropped<u8>> {
    let mut measure = Mono;
    let sprite = SpriteDraw::new(handle(5), Vec2::ZERO, Vec2::splat(8.0));
    let mut dropped = None;
    {
        let mut pass = ui.begin(input, style, &mut measure);
        pass.button("Leave");
        pass.modal(
            pass.id("trade"),
            Container::column().padding(Insets::all(4.0)).spacing(2.0),
        );
        pass.open(pass.id("grid"), Container::grid(4, Vec2::splat(16.0)));
        for (slot, item) in held.iter().enumerate() {
            let item = item.map(|payload| Item { payload, sprite });
            if let Some(drop) = pass.slot(slot, Vec2::splat(16.0), item, |payload| *payload < 200) {
                dropped = Some(drop);
            }
            pass.tooltip("A crate of {c:#ff0}ore{/c}");
        }
        pass.close();
        pass.button("Hull");
        pass.context_menu(["Repair", "Refit", "Scrap"]);
        pass.close();
    }
    list.clear();
    ui.draw(list);
    dropped
}

fn trade_style() -> UiStyle {
    let mut style = UiStyle::new(handle(1), handle(2), Rect::new(Vec2::ZERO, Vec2::ONE));
    style.panel = Some(NineSlice {
        texture: handle(3),
        uv: Rect::new(Vec2::ZERO, Vec2::ONE),
        size: Vec2::splat(12.0),
        border: Insets::all(4.0),
    });
    style
}

const HELD: [Option<u8>; 12] = [
    Some(1),
    Some(2),
    Some(3),
    Some(4),
    Some(5),
    Some(6),
    None,
    None,
    None,
    None,
    None,
    None,
];

/// Runs `passes` passes of `trade` with `input`.
fn trade_passes(ui: &mut Ui, input: &UiInput<'_>, passes: usize, list: &mut UiList) {
    let style = trade_style();
    for _ in 0..passes {
        trade(ui, &style, input, &HELD, list);
    }
}

/// Runs two passes of `trade` with each of `inputs` in turn to warm, then
/// counts what 20 more allocate and free, which must be nothing.
fn count_trade(ui: &mut Ui, inputs: &[UiInput<'_>], list: &mut UiList) {
    let style = trade_style();
    let mut inputs = inputs.iter().cycle();
    for _ in 0..4 {
        let input = inputs.next().expect("inputs cycle");
        trade(ui, &style, input, &HELD, list);
    }
    let before = thread_alloc_counts();
    for _ in 0..20 {
        let input = inputs.next().expect("inputs cycle");
        trade(ui, &style, input, &HELD, list);
    }
    let counted = thread_alloc_counts().since(before);
    assert_eq!(counted.allocations, 0, "{counted:?}");
    assert_eq!(counted.deallocations, 0, "{counted:?}");
}

fn trade_rect(ui: &Ui, id: UiId) -> Rect {
    ui.layout().rect(id).expect("laid out")
}

#[test]
fn a_warm_pass_of_drags_tooltips_and_popups_allocates_nothing() {
    let size = Vec2::new(480.0, 270.0);
    let rest = UiInput {
        size,
        ..UiInput::NONE
    };
    let window = UiId::ROOT.with("trade");
    let slot = |index: usize| window.with("grid").with(index);
    let mut list = UiList::new();

    // An item carried by the pointer between two slots.
    let mut ui = Ui::new();
    trade_passes(&mut ui, &rest, 2, &mut list);
    let from = trade_rect(&ui, slot(0)).center();
    let press = UiInput {
        pointer: Some(from),
        click: Press::PRESSED,
        ..rest
    };
    trade_passes(&mut ui, &press, 1, &mut list);
    let held_at = |index: usize| UiInput {
        pointer: Some(trade_rect(&ui, slot(index)).center()),
        click: Press::HELD,
        ..rest
    };
    let carrying = [held_at(7), held_at(8)];
    count_trade(&mut ui, &carrying, &mut list);
    assert_eq!(ui.carried::<u8>(), Some(1));

    // A tooltip shown on a slot the pointer rests on.
    let mut ui = Ui::new();
    trade_passes(&mut ui, &rest, 2, &mut list);
    let resting = UiInput {
        pointer: Some(trade_rect(&ui, slot(3)).center()),
        ..rest
    };
    trade_passes(&mut ui, &resting, TOOLTIP_DELAY as usize, &mut list);
    count_trade(&mut ui, &[resting], &mut list);
    assert!(
        list.iter()
            .any(|(draw, _)| matches!(draw, UiDraw::Text(_, "A crate of {c:#ff0}ore{/c}")))
    );

    // A context menu open, its focus moved down a row each pass.
    let mut ui = Ui::new();
    trade_passes(&mut ui, &rest, 2, &mut list);
    let open = UiInput {
        pointer: Some(trade_rect(&ui, window.with("Hull")).center()),
        menu: Press::PRESSED,
        ..rest
    };
    trade_passes(&mut ui, &open, 1, &mut list);
    let down = UiInput {
        down: Press::PRESSED,
        ..rest
    };
    count_trade(&mut ui, &[down], &mut list);
    assert_eq!(ui.scope(), window.with("Hull").with("#menu"));
}
