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

//! The widgets' tests, with a monospace measure: each character 4 units
//! wide and each line 8 high.

use std::num::NonZeroU32;

use nadir_core::{Color, GenIndex, Handle, Key, Rect, Vec2};
use nadir_input::UiEvent;
use nadir_render::{SpriteDraw, TextLayout, UiDraw, UiList, UiScale, UiView, ViewSlot};

use super::*;
use crate::layout::Scope;
use crate::style::{NineSlice, UiColors};

const ADVANCE: f32 = 4.0;
const LINE: f32 = 8.0;
const SIZE: Vec2 = Vec2::new(320.0, 180.0);

/// A measure of every character `ADVANCE` wide, on lines `LINE` high. With
/// markup, `{c:…}` and `{/c}` take no room and `{{` is one `{`. A line
/// wraps before a word that would pass the width, at the spaces before it,
/// which then take no room; spaces at a line's end take none either.
struct Mono;

impl Mono {
    fn run(text: &str, layout: &TextLayout, mut out: impl FnMut(GlyphAt)) -> Vec2 {
        let max = layout.max_width.map(|width| width as f32);
        let (mut line, mut pen, mut width, mut widest) = (0_u32, 0.0_f32, 0.0_f32, 0.0_f32);
        let mut at_word_start = true;
        let mut bytes = text.char_indices().peekable();
        while let Some((byte, character)) = bytes.next() {
            if layout.markup && character == '{' {
                if bytes.peek().map(|&(_, next)| next) == Some('{') {
                    bytes.next();
                } else if text[byte..].starts_with("{c:") || text[byte..].starts_with("{/c}") {
                    for (_, skipped) in bytes.by_ref() {
                        if skipped == '}' {
                            break;
                        }
                    }
                    continue;
                }
            }
            match character {
                '\n' => {
                    widest = widest.max(width);
                    (line, pen, width) = (line + 1, 0.0, 0.0);
                    at_word_start = true;
                }
                ' ' => {
                    out(GlyphAt {
                        byte,
                        x: pen,
                        advance: ADVANCE,
                        line,
                    });
                    pen += ADVANCE;
                    at_word_start = true;
                }
                _ => {
                    if at_word_start {
                        let word = text[byte..]
                            .chars()
                            .take_while(|c| *c != ' ' && *c != '\n')
                            .count() as f32
                            * ADVANCE;
                        if let Some(max) = max
                            && width > 0.0
                            && pen + word > max
                        {
                            widest = widest.max(width);
                            (line, pen) = (line + 1, 0.0);
                        }
                        at_word_start = false;
                    }
                    out(GlyphAt {
                        byte,
                        x: pen,
                        advance: ADVANCE,
                        line,
                    });
                    pen += ADVANCE;
                    width = pen;
                }
            }
        }
        widest = widest.max(width);
        Vec2::new(widest.max(max.unwrap_or(0.0)), (line + 1) as f32 * LINE)
    }
}

impl TextMeasure for Mono {
    fn line_height(&self) -> f32 {
        LINE
    }

    fn measure(&self, text: &str, layout: &TextLayout) -> Vec2 {
        Self::run(text, layout, |_| {})
    }

    fn layout(&mut self, text: &str, layout: &TextLayout, out: &mut Vec<GlyphAt>) -> Vec2 {
        Self::run(text, layout, |glyph| out.push(glyph))
    }
}

fn handle<T>(index: u32) -> Handle<T> {
    Handle::new(GenIndex::new(index, NonZeroU32::MIN))
}

const WHITE_UV: Rect = Rect::new(Vec2::new(0.25, 0.25), Vec2::new(0.75, 0.75));

fn style() -> UiStyle {
    UiStyle::new(handle(1), handle(2), WHITE_UV)
}

fn colors() -> UiColors {
    UiColors::default()
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(Vec2::new(x, y), Vec2::new(w, h))
}

fn input() -> UiInput<'static> {
    UiInput {
        size: SIZE,
        ..UiInput::NONE
    }
}

fn pointer(at: Vec2, click: Press) -> UiInput<'static> {
    UiInput {
        pointer: Some(at),
        click,
        ..input()
    }
}

/// Runs one pass of `body` with `input`.
fn run<R>(ui: &mut Ui, input: &UiInput<'_>, body: impl FnOnce(&mut UiPass<'_>) -> R) -> R {
    let style = style();
    let mut measure = Mono;
    let mut pass = ui.begin(input, &style, &mut measure);
    body(&mut pass)
}

/// What a UI drew, simplified: each sprite's rect, region and color, each
/// text's corner, text and color, with the view each was drawn in.
#[derive(Clone, Debug, PartialEq)]
enum Drawn {
    Sprite(Rect, Rect, Color, UiView),
    Text(Vec2, String, Color, UiView),
    View(ViewSlot, Rect, Color, UiView),
}

fn drawn(ui: &Ui) -> Vec<Drawn> {
    let mut list = UiList::new();
    ui.draw(&mut list);
    list.iter()
        .map(|(draw, view)| match draw {
            UiDraw::Sprite(sprite) => Drawn::Sprite(
                Rect::from_min_size(sprite.position, sprite.size),
                sprite.uv,
                sprite.color,
                view,
            ),
            UiDraw::Text(text, characters) => {
                Drawn::Text(text.position, characters.to_string(), text.color, view)
            }
            UiDraw::ViewImage(image) => Drawn::View(image.view, image.rect, image.color, view),
            other => panic!("not drawn by the toolkit: {other:?}"),
        })
        .collect()
}

fn boxes(ui: &Ui) -> Vec<(Rect, Color)> {
    drawn(ui)
        .into_iter()
        .filter_map(|drawn| match drawn {
            Drawn::Sprite(rect, uv, color, _) if uv == WHITE_UV => Some((rect, color)),
            _ => None,
        })
        .collect()
}

fn texts(ui: &Ui) -> Vec<(Vec2, String)> {
    drawn(ui)
        .into_iter()
        .filter_map(|drawn| match drawn {
            Drawn::Text(at, text, _, _) => Some((at, text)),
            Drawn::Sprite(..) | Drawn::View(..) => None,
        })
        .collect()
}

#[test]
fn a_ui_draws_nothing_before_a_pass_and_puts_back_the_view() {
    let ui = Ui::new();
    let mut list = UiList::new();
    let clipped = UiView::new(UiScale::Free(2.0)).clipped(rect(0.0, 0.0, 5.0, 5.0));
    list.set_view(clipped);
    ui.draw(&mut list);
    assert!(list.is_empty());
    let mut ui = Ui::new();
    run(&mut ui, &input(), |pass| pass.label("A"));
    ui.draw(&mut list);
    assert_eq!(list.len(), 1);
    assert_eq!(list.view(), clipped);
}

#[test]
fn a_label_is_its_text_s_size_and_draws_its_text() {
    let mut ui = Ui::new();
    let at = run(&mut ui, &input(), |pass| {
        pass.open(
            pass.id("column"),
            Container::column().padding(Insets::all(2.0)),
        );
        pass.label("Hi");
        pass.label("{c:#f00}Red{/c}")
    });
    assert_eq!(at, rect(2.0, 10.0, 12.0, 8.0), "markup takes no room");
    assert_eq!(
        drawn(&ui),
        [
            Drawn::Text(
                Vec2::new(2.0, 2.0),
                "Hi".into(),
                colors().text,
                UiView::default()
            ),
            Drawn::Text(
                Vec2::new(2.0, 10.0),
                "{c:#f00}Red{/c}".into(),
                colors().text,
                UiView::default()
            ),
        ]
    );
}

#[test]
fn a_wrapped_label_wraps_at_its_width() {
    let mut ui = Ui::new();
    let at = run(&mut ui, &input(), |pass| pass.wrapped("ab cd ef", 20.0));
    // "ab cd" fills 20; "ef" goes on the next line.
    assert_eq!(at, rect(0.0, 0.0, 20.0, 16.0));
    let mut list = UiList::new();
    ui.draw(&mut list);
    let (draw, view) = list.iter().next().expect("the text");
    let UiDraw::Text(text, "ab cd ef") = draw else {
        panic!("{draw:?}");
    };
    assert_eq!(text.layout.max_width, Some(20));
    assert_eq!(view, UiView::default());
    // A width below 0, or NaN, wraps at each word.
    let at = run(&mut ui, &input(), |pass| pass.wrapped("ab cd", f32::NAN));
    assert_eq!(at, rect(0.0, 0.0, 8.0, 16.0));
}

/// An icon 6 wide and 4 high.
fn icon() -> SpriteDraw {
    let mut icon = SpriteDraw::new(handle(7), Vec2::new(99.0, 99.0), Vec2::new(6.0, 4.0));
    icon.uv = rect(0.5, 0.0, 0.5, 0.5);
    icon.color = Color::rgb(1, 2, 3);
    icon
}

#[test]
fn rich_text_draws_each_icon_in_the_middle_of_its_room_and_its_line() {
    let mut ui = Ui::new();
    let at = run(&mut ui, &input(), |pass| {
        pass.rich("a {i:0} b{i:1}", None, &[icon()])
    });
    // The icon, 6 wide, takes two no-break spaces of 4, from 8 to 16; the
    // tag of icon 1 nothing.
    assert_eq!(at, rect(0.0, 0.0, 24.0, 8.0));
    assert_eq!(
        drawn(&ui),
        [
            Drawn::Text(
                Vec2::ZERO,
                "a \u{a0}\u{a0} b".into(),
                colors().text,
                UiView::default()
            ),
            Drawn::Sprite(
                rect(9.0, 2.0, 6.0, 4.0),
                icon().uv,
                icon().color,
                UiView::default()
            ),
        ]
    );
}

#[test]
fn rich_text_wraps_round_an_icon_as_round_a_word() {
    let mut ui = Ui::new();
    let at = run(&mut ui, &input(), |pass| {
        pass.rich("ab {i:0}", Some(12.0), &[icon()])
    });
    assert_eq!(at, rect(0.0, 0.0, 12.0, 16.0));
    let sprites: Vec<Rect> = drawn(&ui)
        .into_iter()
        .filter_map(|drawn| match drawn {
            Drawn::Sprite(rect, ..) => Some(rect),
            Drawn::Text(..) | Drawn::View(..) => None,
        })
        .collect();
    assert_eq!(sprites, [rect(1.0, 10.0, 6.0, 4.0)], "on the second line");
}

#[test]
fn an_image_draws_its_sprite_where_it_is_laid_out() {
    let mut ui = Ui::new();
    let at = run(&mut ui, &input(), |pass| {
        pass.open(
            pass.id("column"),
            Container::column()
                .width(Length::Fixed(30.0))
                .padding(Insets::all(2.0))
                .align(Alignment::Stretch),
        );
        pass.image(icon())
    });
    // Stretched across the column's 26 units of content.
    assert_eq!(at, rect(2.0, 2.0, 26.0, 4.0));
    assert_eq!(
        drawn(&ui),
        [Drawn::Sprite(
            at,
            icon().uv,
            icon().color,
            UiView::default()
        )]
    );
}

#[test]
fn a_world_view_draws_its_image_where_it_is_laid_out_and_in_its_clip() {
    let mut ui = Ui::new();
    let (above, inside) = run(&mut ui, &input(), |pass| {
        pass.open(pass.id("column"), Container::column().spacing(2.0));
        let above = pass.world_view(ViewSlot::C, Vec2::new(40.0, 30.0));
        pass.scroll(pass.id("area"), Length::Fixed(20.0), Length::Fixed(10.0));
        (above, pass.world_view(ViewSlot::A, Vec2::new(16.0, 60.0)))
    });
    assert_eq!(above, rect(0.0, 0.0, 40.0, 30.0));
    assert_eq!(inside, rect(0.0, 32.0, 16.0, 60.0));
    let views: Vec<Drawn> = drawn(&ui)
        .into_iter()
        .filter(|drawn| matches!(drawn, Drawn::View(..)))
        .collect();
    let free = UiView::default();
    let clip = free.clipped(rect(0.0, 32.0, 20.0, 10.0));
    assert_eq!(
        views,
        [
            Drawn::View(ViewSlot::C, above, Color::WHITE, free),
            Drawn::View(ViewSlot::A, inside, Color::WHITE, clip),
        ]
    );
}

#[test]
fn a_progress_bar_fills_its_fraction_held_between_0_and_1() {
    let mut ui = Ui::new();
    let size = Vec2::new(40.0, 4.0);
    let at = run(&mut ui, &input(), |pass| pass.progress(0.25, size));
    assert_eq!(at, rect(0.0, 0.0, 40.0, 4.0));
    assert_eq!(
        boxes(&ui),
        [
            (rect(0.0, 0.0, 40.0, 4.0), colors().track),
            (rect(0.0, 0.0, 10.0, 4.0), colors().accent),
        ]
    );
    run(&mut ui, &input(), |pass| pass.progress(2.0, size));
    assert_eq!(boxes(&ui)[1], (rect(0.0, 0.0, 40.0, 4.0), colors().accent));
    for empty in [f32::NAN, -1.0] {
        run(&mut ui, &input(), |pass| pass.progress(empty, size));
        assert_eq!(boxes(&ui), [(rect(0.0, 0.0, 40.0, 4.0), colors().track)]);
    }
}

#[test]
fn a_button_is_its_label_and_padding_and_a_row_high() {
    let mut ui = Ui::new();
    run(&mut ui, &input(), |pass| pass.button("Go"));
    let id = UiId::ROOT.with("Go");
    assert_eq!(ui.layout().rect(id), Some(rect(0.0, 0.0, 14.0, 14.0)));
    assert_eq!(boxes(&ui), [(rect(0.0, 0.0, 14.0, 14.0), colors().widget)]);
    assert_eq!(texts(&ui), [(Vec2::new(3.0, 3.0), "Go".to_string())]);
}

#[test]
fn a_click_pressed_and_released_on_a_button_activates_it() {
    let mut ui = Ui::new();
    let on = Vec2::new(5.0, 5.0);
    let off = Vec2::new(50.0, 5.0);
    assert!(!run(&mut ui, &pointer(on, Press::PRESSED), |pass| pass
        .button("Go")));
    // Held on it: pressed, with the focus.
    assert_eq!(
        boxes(&ui),
        [
            (rect(0.0, 0.0, 14.0, 14.0), colors().pressed),
            (rect(0.0, 0.0, 2.0, 14.0), colors().accent),
        ]
    );
    assert!(!run(&mut ui, &pointer(on, Press::HELD), |pass| pass.button("Go")));
    assert!(run(&mut ui, &pointer(on, Press::RELEASED), |pass| pass
        .button("Go")));
    // Pressed on it and released off it: nothing.
    run(&mut ui, &pointer(on, Press::PRESSED), |pass| {
        pass.button("Go")
    });
    assert!(!run(&mut ui, &pointer(off, Press::RELEASED), |pass| pass
        .button("Go")));
    // Pressed off it and released on it: nothing.
    run(&mut ui, &pointer(off, Press::PRESSED), |pass| {
        pass.button("Go")
    });
    assert!(!run(&mut ui, &pointer(on, Press::RELEASED), |pass| pass
        .button("Go")));
}

#[test]
fn confirm_activates_the_focused_button() {
    let mut ui = Ui::new();
    let buttons = |pass: &mut UiPass<'_>| {
        pass.open(pass.id("column"), Container::column());
        let a = pass.button("A");
        let b = pass.button("B");
        (a, b)
    };
    run(&mut ui, &input(), buttons);
    let down = UiInput {
        down: Press::PRESSED,
        ..input()
    };
    assert_eq!(run(&mut ui, &down, buttons), (false, false));
    assert_eq!(ui.focused(), Some(UiId::ROOT.with("column").with("A")));
    let confirm = UiInput {
        confirm: Press::PRESSED,
        ..input()
    };
    assert_eq!(run(&mut ui, &confirm, buttons), (true, false));
    let both = UiInput {
        down: Press::PRESSED,
        confirm: Press::PRESSED,
        ..input()
    };
    assert_eq!(run(&mut ui, &both, buttons), (false, true), "moved first");
}

#[test]
fn a_toggle_flips_when_activated_and_shows_its_value() {
    let mut ui = Ui::new();
    let mut on = false;
    let at = Vec2::new(5.0, 5.0);
    run(&mut ui, &pointer(at, Press::PRESSED), |pass| {
        pass.toggle("On", &mut on)
    });
    assert!(!on);
    let flipped = run(&mut ui, &pointer(at, Press::RELEASED), |pass| {
        pass.toggle("On", &mut on)
    });
    assert!(flipped && on);
    // 3 + 8 + 3 + 8 + 3 wide: the box of 8, its fill 2 in, then the label.
    assert_eq!(
        boxes(&ui),
        [
            (rect(0.0, 0.0, 25.0, 14.0), colors().focus),
            (rect(0.0, 0.0, 2.0, 14.0), colors().accent),
            (rect(3.0, 3.0, 8.0, 8.0), colors().track),
            (rect(5.0, 5.0, 4.0, 4.0), colors().accent),
        ]
    );
    assert_eq!(texts(&ui), [(Vec2::new(14.0, 3.0), "On".to_string())]);
    assert!(!run(&mut ui, &input(), |pass| pass.toggle("On", &mut on)));
    assert!(on);
}

/// A row of a slider of 0 to 10, by `step`, then a button.
fn slider_row(pass: &mut UiPass<'_>, value: &mut f32, step: f32) -> bool {
    pass.open(pass.id("row"), Container::row());
    let changed = pass.slider("V", value, 0.0, 10.0, step);
    pass.button("B");
    changed
}

#[test]
fn left_and_right_step_a_focused_slider_within_its_ends_and_move_no_focus() {
    let mut ui = Ui::new();
    let mut value = 5.0;
    run(&mut ui, &input(), |pass| slider_row(pass, &mut value, 1.0));
    let id = UiId::ROOT.with("row").with("V");
    assert_eq!(ui.layout().rect(id), Some(rect(0.0, 0.0, 93.0, 14.0)));
    let press = |left: bool, right: bool, down: bool| UiInput {
        left: if left { Press::PRESSED } else { Press::NONE },
        right: if right { Press::PRESSED } else { Press::NONE },
        down: if down { Press::PRESSED } else { Press::NONE },
        ..input()
    };
    run(&mut ui, &press(false, false, true), |pass| {
        slider_row(pass, &mut value, 1.0)
    });
    assert_eq!(ui.focused(), Some(id));
    assert!(run(&mut ui, &press(false, true, false), |pass| slider_row(
        pass, &mut value, 1.0
    )));
    assert_eq!((value, ui.focused()), (6.0, Some(id)));
    value = 10.0;
    assert!(!run(
        &mut ui,
        &press(false, true, false),
        |pass| slider_row(pass, &mut value, 1.0)
    ));
    assert_eq!(value, 10.0);
    value = 0.5;
    assert!(run(&mut ui, &press(true, false, false), |pass| slider_row(
        pass, &mut value, 1.0
    )));
    assert_eq!(value, 0.0);
    // After its box and focus bar, the track: 80 at the right, 4 high in
    // the middle, filled to 0; then the button's box.
    assert_eq!(
        boxes(&ui)[2..],
        [
            (rect(10.0, 5.0, 80.0, 4.0), colors().track),
            (rect(93.0, 0.0, 10.0, 14.0), colors().widget),
        ]
    );
    // A step that is not above 0 is a hundredth of the range.
    value = 5.0;
    run(&mut ui, &press(false, true, false), |pass| {
        slider_row(pass, &mut value, 0.0)
    });
    assert_eq!(value, 5.1);
}

#[test]
fn a_slider_follows_a_drag_to_the_nearest_step() {
    let mut ui = Ui::new();
    let mut value = 5.0;
    let track_at = |share: f32| Vec2::new(10.0 + 80.0 * share, 7.0);
    let changed = run(&mut ui, &pointer(track_at(0.32), Press::PRESSED), |pass| {
        slider_row(pass, &mut value, 1.0)
    });
    assert!(changed);
    assert_eq!(value, 3.0);
    // 3.6 is nearer 4 than 3.
    run(&mut ui, &pointer(track_at(0.36), Press::HELD), |pass| {
        slider_row(pass, &mut value, 1.0)
    });
    assert_eq!(value, 4.0);
    run(
        &mut ui,
        &pointer(Vec2::new(300.0, 90.0), Press::HELD),
        |pass| slider_row(pass, &mut value, 1.0),
    );
    assert_eq!(value, 10.0, "held past the track's end");
    assert_eq!(
        boxes(&ui)[2..4],
        [
            (rect(10.0, 5.0, 80.0, 4.0), colors().track),
            (rect(10.0, 5.0, 80.0, 4.0), colors().accent),
        ]
    );
    run(&mut ui, &pointer(track_at(0.0), Press::RELEASED), |pass| {
        slider_row(pass, &mut value, 1.0)
    });
    assert_eq!(value, 10.0, "let go");
}

#[test]
fn a_slider_brings_a_value_outside_its_ends_inside() {
    let mut ui = Ui::new();
    for (start, end) in [(f32::NAN, 0.0), (-3.0, 0.0), (12.0, 10.0)] {
        let mut value = start;
        assert!(run(&mut ui, &input(), |pass| slider_row(
            pass, &mut value, 1.0
        )));
        assert_eq!(value, end);
    }
    // Ends given high to low, or not finite.
    let mut value = 3.0;
    run(&mut ui, &input(), |pass| {
        pass.slider("W", &mut value, 2.0, -2.0, 1.0)
    });
    assert_eq!(value, 2.0);
    run(&mut ui, &input(), |pass| {
        pass.slider("W", &mut value, f32::NAN, 1.0, 1.0)
    });
    assert_eq!(value, 1.0);
}

#[test]
fn a_list_selects_the_row_clicked_and_clips_its_rows() {
    let mut ui = Ui::new();
    let id = UiId::ROOT.with("list");
    let mut selected = None;
    let list = |pass: &mut UiPass<'_>, selected: &mut Option<usize>| {
        pass.list(id, Vec2::new(60.0, 30.0), ["a", "b", "c", "d"], selected)
    };
    let row = Vec2::new(10.0, 20.0);
    run(&mut ui, &pointer(row, Press::PRESSED), |pass| {
        list(pass, &mut selected)
    });
    assert!(run(&mut ui, &pointer(row, Press::RELEASED), |pass| list(
        pass,
        &mut selected
    )));
    assert_eq!(selected, Some(1));
    // Rows 14 high, across the 56 units left of the bar; row 3 under the
    // clip, where a click does not reach it.
    assert_eq!(
        ui.layout().rect(id.with(3_usize)),
        Some(rect(0.0, 42.0, 56.0, 14.0))
    );
    let below = Vec2::new(10.0, 45.0);
    run(&mut ui, &pointer(below, Press::PRESSED), |pass| {
        list(pass, &mut selected)
    });
    assert!(!run(
        &mut ui,
        &pointer(below, Press::RELEASED),
        |pass| list(pass, &mut selected)
    ));
    assert_eq!(selected, Some(1));
    let clip = UiView::default().clipped(rect(0.0, 0.0, 60.0, 30.0));
    let rows: Vec<(Rect, Color)> = drawn(&ui)
        .into_iter()
        .filter_map(|drawn| match drawn {
            Drawn::Sprite(rect, _, color, view) if view == clip => Some((rect, color)),
            _ => None,
        })
        .collect();
    assert_eq!(
        rows,
        [
            (rect(0.0, 0.0, 56.0, 14.0), colors().widget),
            (rect(0.0, 14.0, 56.0, 14.0), colors().selected),
            // The click focused it too.
            (rect(0.0, 14.0, 2.0, 14.0), colors().accent),
            (rect(0.0, 28.0, 56.0, 14.0), colors().widget),
            (rect(0.0, 42.0, 56.0, 14.0), colors().widget),
        ]
    );
    // Activating the row selected changes nothing.
    run(&mut ui, &pointer(row, Press::PRESSED), |pass| {
        list(pass, &mut selected)
    });
    assert!(!run(&mut ui, &pointer(row, Press::RELEASED), |pass| list(
        pass,
        &mut selected
    )));
}

#[test]
fn tabs_select_the_one_activated_by_click_or_by_keys() {
    let mut ui = Ui::new();
    let id = UiId::ROOT.with("tabs");
    let mut selected = 0;
    let tabs =
        |pass: &mut UiPass<'_>, selected: &mut usize| pass.tabs(id, ["One", "Two"], selected);
    run(&mut ui, &input(), |pass| tabs(pass, &mut selected));
    // 18 wide each, 2 apart.
    assert_eq!(
        ui.layout().rect(id.with(1_usize)),
        Some(rect(20.0, 0.0, 18.0, 14.0))
    );
    assert_eq!(
        boxes(&ui),
        [
            (rect(0.0, 0.0, 18.0, 14.0), colors().selected),
            (rect(20.0, 0.0, 18.0, 14.0), colors().widget),
        ]
    );
    let on_two = Vec2::new(25.0, 5.0);
    run(&mut ui, &pointer(on_two, Press::PRESSED), |pass| {
        tabs(pass, &mut selected)
    });
    assert!(run(
        &mut ui,
        &pointer(on_two, Press::RELEASED),
        |pass| tabs(pass, &mut selected)
    ));
    assert_eq!(selected, 1);
    let keys = |left: bool, confirm: bool| UiInput {
        left: if left { Press::PRESSED } else { Press::NONE },
        confirm: if confirm { Press::PRESSED } else { Press::NONE },
        ..input()
    };
    run(&mut ui, &keys(true, false), |pass| {
        tabs(pass, &mut selected)
    });
    assert_eq!(ui.focused(), Some(id.with(0_usize)));
    assert!(run(&mut ui, &keys(false, true), |pass| tabs(
        pass,
        &mut selected
    )));
    assert_eq!(selected, 0);
}

fn typed(events: &[UiEvent]) -> UiInput<'_> {
    UiInput {
        typed: events,
        ..input()
    }
}

fn key(key: Key) -> UiEvent {
    UiEvent::Key {
        key,
        pressed: true,
        repeat: false,
    }
}

#[test]
fn a_text_field_edits_its_text_once_activated_until_enter() {
    let mut ui = Ui::new();
    let id = UiId::ROOT.with("name");
    let mut text = String::new();
    let field = |pass: &mut UiPass<'_>, text: &mut String| pass.text_field("name", text, 40.0, 3);
    let letters = [UiEvent::Text('a'), UiEvent::Text('b')];
    assert!(!run(&mut ui, &typed(&letters), |pass| field(
        pass, &mut text
    )));
    assert_eq!(
        (text.as_str(), ui.editing()),
        ("", None),
        "typing reaches no field at rest"
    );
    let at = Vec2::new(5.0, 5.0);
    run(&mut ui, &pointer(at, Press::PRESSED), |pass| {
        field(pass, &mut text)
    });
    run(&mut ui, &pointer(at, Press::RELEASED), |pass| {
        field(pass, &mut text)
    });
    assert_eq!(ui.editing(), Some(id));
    let more = [
        UiEvent::Text('a'),
        UiEvent::Text('b'),
        UiEvent::Text('c'),
        UiEvent::Text('d'),
    ];
    assert!(run(&mut ui, &typed(&more), |pass| field(pass, &mut text)));
    assert_eq!(text, "abc", "three at most");
    // Its box, its inside, then the caret after "abc", in its clip.
    let clip = UiView::default().clipped(rect(1.0, 1.0, 38.0, 12.0));
    let drawn = drawn(&ui);
    assert_eq!(
        drawn[..2],
        [
            Drawn::Sprite(
                rect(0.0, 0.0, 40.0, 14.0),
                WHITE_UV,
                colors().focus,
                UiView::default()
            ),
            Drawn::Sprite(
                rect(1.0, 1.0, 38.0, 12.0),
                WHITE_UV,
                colors().track,
                UiView::default()
            ),
        ]
    );
    assert_eq!(
        drawn[2..],
        [
            Drawn::Text(Vec2::new(3.0, 3.0), "abc".into(), colors().text, clip),
            Drawn::Sprite(rect(15.0, 3.0, 1.0, 8.0), WHITE_UV, colors().accent, clip),
        ]
    );
    let enter = [key(Key::Backspace), key(Key::Enter), UiEvent::Text('z')];
    assert!(run(&mut ui, &typed(&enter), |pass| field(pass, &mut text)));
    assert_eq!((text.as_str(), ui.editing()), ("ab", None));
}

#[test]
fn a_text_field_stops_editing_on_a_click_elsewhere_or_when_not_shown() {
    let mut ui = Ui::new();
    let mut text = String::from("hi");
    let id = UiId::ROOT.with("name");
    let field = |pass: &mut UiPass<'_>, text: &mut String| pass.text_field("name", text, 40.0, 8);
    let confirm = UiInput {
        down: Press::PRESSED,
        confirm: Press::PRESSED,
        ..input()
    };
    run(&mut ui, &input(), |pass| field(pass, &mut text));
    run(&mut ui, &confirm, |pass| field(pass, &mut text));
    assert_eq!(ui.editing(), Some(id), "by the keys");
    // While editing, the keys move no focus and confirm does nothing.
    run(&mut ui, &confirm, |pass| field(pass, &mut text));
    assert_eq!((ui.editing(), ui.focused()), (Some(id), Some(id)));
    run(
        &mut ui,
        &pointer(Vec2::new(100.0, 100.0), Press::PRESSED),
        |pass| field(pass, &mut text),
    );
    assert_eq!(ui.editing(), None);
    run(&mut ui, &confirm, |pass| field(pass, &mut text));
    assert_eq!(ui.editing(), Some(id));
    run(&mut ui, &input(), |_| {});
    assert_eq!(ui.editing(), None, "a pass that does not show it");
}

#[test]
fn a_text_field_moves_long_text_left_to_show_the_caret() {
    let mut ui = Ui::new();
    let mut text = String::from("abcdefghij");
    let confirm = UiInput {
        down: Press::PRESSED,
        confirm: Press::PRESSED,
        ..input()
    };
    let field = |pass: &mut UiPass<'_>, text: &mut String| pass.text_field("name", text, 40.0, 20);
    run(&mut ui, &input(), |pass| field(pass, &mut text));
    run(&mut ui, &confirm, |pass| field(pass, &mut text));
    // 40 of text in 34 of room: 7 left, so the caret at 40 is at 36.
    let clip = UiView::default().clipped(rect(1.0, 1.0, 38.0, 12.0));
    assert_eq!(
        drawn(&ui)[2..],
        [
            Drawn::Text(
                Vec2::new(-4.0, 3.0),
                "abcdefghij".into(),
                colors().text,
                clip
            ),
            Drawn::Sprite(rect(36.0, 3.0, 1.0, 8.0), WHITE_UV, colors().accent, clip),
        ]
    );
}

/// A scroll area 40 by 30, of six bars 10 high: 60 of content.
fn scroll_area(pass: &mut UiPass<'_>, bars: usize) {
    pass.scroll(
        UiId::ROOT.with("area"),
        Length::Fixed(40.0),
        Length::Fixed(30.0),
    );
    for _ in 0..bars {
        pass.progress(0.0, Vec2::new(10.0, 10.0));
    }
    pass.close();
}

fn wheel(lines: f32, at: Vec2) -> UiInput<'static> {
    UiInput {
        pointer: Some(at),
        wheel: Vec2::new(0.0, lines),
        ..input()
    }
}

#[test]
fn the_wheel_scrolls_within_the_content_and_shows_a_pass_later() {
    let mut ui = Ui::new();
    let id = UiId::ROOT.with("area");
    let inside = Vec2::new(5.0, 5.0);
    run(&mut ui, &input(), |pass| scroll_area(pass, 6));
    assert_eq!(ui.scroll_offset(id), Some(0.0));
    run(&mut ui, &wheel(-1.0, inside), |pass| scroll_area(pass, 6));
    assert_eq!(ui.scroll_offset(id), Some(14.0));
    // The bars moved up 14 in the pass after.
    run(&mut ui, &input(), |pass| scroll_area(pass, 6));
    let clip = UiView::default().clipped(rect(0.0, 0.0, 40.0, 30.0));
    assert_eq!(
        drawn(&ui)[0],
        Drawn::Sprite(rect(0.0, -14.0, 36.0, 10.0), WHITE_UV, colors().track, clip)
    );
    run(&mut ui, &wheel(-3.0, inside), |pass| scroll_area(pass, 6));
    assert_eq!(
        ui.scroll_offset(id),
        Some(30.0),
        "held at the content's end"
    );
    run(&mut ui, &wheel(10.0, inside), |pass| scroll_area(pass, 6));
    assert_eq!(ui.scroll_offset(id), Some(0.0), "held at its top");
    run(&mut ui, &wheel(-1.0, Vec2::new(50.0, 5.0)), |pass| {
        scroll_area(pass, 6)
    });
    assert_eq!(ui.scroll_offset(id), Some(0.0), "the pointer off it");
}

#[test]
fn a_scroll_area_whose_content_fits_does_not_scroll_and_shows_no_bar() {
    let mut ui = Ui::new();
    let id = UiId::ROOT.with("area");
    run(&mut ui, &input(), |pass| scroll_area(pass, 3));
    run(&mut ui, &wheel(-1.0, Vec2::new(5.0, 5.0)), |pass| {
        scroll_area(pass, 3)
    });
    assert_eq!(ui.scroll_offset(id), Some(0.0));
    assert_eq!(boxes(&ui).len(), 3, "the three bars' tracks alone");
    // An offset set past either end is held inside in the next pass.
    run(&mut ui, &input(), |pass| scroll_area(pass, 6));
    ui.set_scroll_offset(id, 500.0);
    run(&mut ui, &input(), |pass| scroll_area(pass, 6));
    assert_eq!(ui.scroll_offset(id), Some(30.0));
    ui.set_scroll_offset(id, -5.0);
    run(&mut ui, &input(), |pass| scroll_area(pass, 6));
    assert_eq!(ui.scroll_offset(id), Some(0.0));
}

#[test]
fn the_click_drags_a_scroll_area_s_thumb_and_jumps_it_on_the_track() {
    let mut ui = Ui::new();
    let id = UiId::ROOT.with("area");
    run(&mut ui, &input(), |pass| scroll_area(pass, 6));
    // The bar: 4 wide at the right; its thumb half of its 30, at the top.
    assert_eq!(
        boxes(&ui)[6..],
        [
            (rect(36.0, 0.0, 4.0, 30.0), colors().track),
            (rect(36.0, 0.0, 4.0, 15.0), colors().accent),
        ]
    );
    run(
        &mut ui,
        &pointer(Vec2::new(37.0, 5.0), Press::PRESSED),
        |pass| scroll_area(pass, 6),
    );
    assert_eq!(ui.scroll_offset(id), Some(0.0));
    run(
        &mut ui,
        &pointer(Vec2::new(37.0, 12.5), Press::HELD),
        |pass| scroll_area(pass, 6),
    );
    // Its top 7.5 down of 15 of room: half of the 30 it can scroll.
    assert_eq!(ui.scroll_offset(id), Some(15.0));
    run(
        &mut ui,
        &pointer(Vec2::new(37.0, 12.5), Press::RELEASED),
        |pass| scroll_area(pass, 6),
    );
    run(
        &mut ui,
        &pointer(Vec2::new(37.0, 2.0), Press::HELD),
        |pass| scroll_area(pass, 6),
    );
    assert_eq!(ui.scroll_offset(id), Some(15.0), "let go");
    // Pressed on the track: the thumb's middle there, held at the end.
    run(
        &mut ui,
        &pointer(Vec2::new(37.0, 29.0), Press::PRESSED),
        |pass| scroll_area(pass, 6),
    );
    assert_eq!(ui.scroll_offset(id), Some(30.0));
    run(
        &mut ui,
        &pointer(Vec2::new(37.0, 29.0), Press::RELEASED),
        |pass| scroll_area(pass, 6),
    );
    ui.set_scroll_offset(id, 0.0);
    run(&mut ui, &input(), |pass| scroll_area(pass, 6));
    // Below the thumb, from 0 to 15: its middle at 20 puts its top 12.5
    // down of 15 of room.
    run(
        &mut ui,
        &pointer(Vec2::new(37.0, 20.0), Press::PRESSED),
        |pass| scroll_area(pass, 6),
    );
    assert_eq!(ui.scroll_offset(id), Some(25.0));
}

#[test]
fn the_keys_scroll_the_widget_they_focus_into_view() {
    let mut ui = Ui::new();
    let id = UiId::ROOT.with("area");
    let buttons = |pass: &mut UiPass<'_>| {
        pass.scroll(id, Length::Fixed(40.0), Length::Fixed(30.0));
        for label in ["A", "B", "C", "D"] {
            pass.button(label);
        }
        pass.close();
    };
    let down = UiInput {
        down: Press::PRESSED,
        ..input()
    };
    let up = UiInput {
        up: Press::PRESSED,
        ..input()
    };
    run(&mut ui, &input(), buttons);
    run(&mut ui, &down, buttons);
    run(&mut ui, &down, buttons);
    assert_eq!(ui.scroll_offset(id), Some(0.0), "B is in view");
    run(&mut ui, &down, buttons);
    // C, from 28 to 42, under the view's 30: 12 down.
    assert_eq!(ui.scroll_offset(id), Some(12.0));
    run(&mut ui, &down, buttons);
    assert_eq!(ui.scroll_offset(id), Some(26.0));
    run(&mut ui, &up, buttons);
    run(&mut ui, &up, buttons);
    run(&mut ui, &up, buttons);
    assert_eq!(ui.scroll_offset(id), Some(0.0), "back to A at the top");
}

#[test]
fn the_innermost_scroll_area_under_the_pointer_takes_the_wheel() {
    let mut ui = Ui::new();
    let outer = UiId::ROOT.with("outer");
    let inner = outer.with("inner");
    let areas = |pass: &mut UiPass<'_>| {
        pass.scroll(outer, Length::Fixed(60.0), Length::Fixed(40.0));
        pass.scroll(inner, Length::Fixed(40.0), Length::Fixed(20.0));
        for _ in 0..4 {
            pass.progress(0.0, Vec2::new(10.0, 10.0));
        }
        pass.close();
        pass.progress(0.0, Vec2::new(10.0, 40.0));
        pass.close();
    };
    run(&mut ui, &input(), areas);
    run(&mut ui, &wheel(-1.0, Vec2::new(5.0, 5.0)), areas);
    assert_eq!(
        (ui.scroll_offset(inner), ui.scroll_offset(outer)),
        (Some(14.0), Some(0.0))
    );
    run(&mut ui, &wheel(-1.0, Vec2::new(5.0, 30.0)), areas);
    assert_eq!(
        (ui.scroll_offset(inner), ui.scroll_offset(outer)),
        (Some(14.0), Some(14.0))
    );
}

#[test]
fn a_panel_draws_its_frame_behind_its_children_as_large_as_it_closes() {
    let mut ui = Ui::new();
    run(&mut ui, &input(), |pass| {
        pass.panel(
            pass.id("panel"),
            Container::column().padding(Insets::all(4.0)),
        );
        pass.label("Hi");
        pass.close();
    });
    assert_eq!(
        drawn(&ui),
        [
            Drawn::Sprite(
                rect(0.0, 0.0, 16.0, 16.0),
                WHITE_UV,
                colors().panel,
                UiView::default()
            ),
            Drawn::Text(
                Vec2::new(4.0, 4.0),
                "Hi".into(),
                colors().text,
                UiView::default()
            ),
        ]
    );
    // One left open is closed by the pass's end, its frame set too.
    run(&mut ui, &input(), |pass| {
        pass.panel(
            pass.id("panel"),
            Container::column().padding(Insets::all(1.0)),
        );
        pass.label("Hi");
    });
    assert_eq!(boxes(&ui), [(rect(0.0, 0.0, 10.0, 10.0), colors().panel)]);
}

#[test]
fn a_frame_is_drawn_as_its_nine_pieces() {
    let frame = NineSlice {
        texture: handle(9),
        uv: rect(0.0, 0.0, 0.5, 0.5),
        size: Vec2::splat(12.0),
        border: Insets::all(4.0),
    };
    let mut style = style();
    style.panel = Some(frame);
    style.button = Some(frame);
    let mut ui = Ui::new();
    let mut measure = Mono;
    {
        let input = input();
        let mut pass = ui.begin(&input, &style, &mut measure);
        pass.panel(pass.id("panel"), Container::column().min(Vec2::splat(20.0)));
        pass.close();
        pass.button("Go");
    }
    let mut list = UiList::new();
    ui.draw(&mut list);
    let sprites: Vec<(Rect, Rect, Color)> = list
        .iter()
        .filter_map(|(draw, _)| match draw {
            UiDraw::Sprite(sprite) if sprite.texture == handle(9) => Some((
                Rect::from_min_size(sprite.position, sprite.size),
                sprite.uv,
                sprite.color,
            )),
            _ => None,
        })
        .collect();
    let pieces: Vec<(Rect, Rect, Color)> = frame
        .pieces(rect(0.0, 0.0, 20.0, 20.0))
        .into_iter()
        .map(|(rect, uv)| (rect, uv, colors().panel))
        .chain(
            frame
                .pieces(rect(0.0, 0.0, 14.0, 14.0))
                .into_iter()
                .map(|(rect, uv)| (rect, uv, colors().widget)),
        )
        .collect();
    assert_eq!(sprites, pieces);
}

#[test]
fn the_keys_move_the_active_scope_s_focus_and_a_click_makes_a_scope_active() {
    let mut ui = Ui::new();
    let window = UiId::ROOT.with("window");
    let screen = |pass: &mut UiPass<'_>| {
        pass.open(pass.id("bar"), Container::row());
        pass.button("Map");
        pass.button("Log");
        pass.close();
        pass.open(
            window,
            Container::column()
                .anchored(crate::Anchor::point(Vec2::new(100.0, 50.0), Vec2::ZERO))
                .scope(Scope::Own),
        );
        pass.button("Buy");
        pass.button("Sell");
        pass.close();
    };
    let right = UiInput {
        right: Press::PRESSED,
        ..input()
    };
    run(&mut ui, &input(), screen);
    run(&mut ui, &right, screen);
    run(&mut ui, &right, screen);
    assert_eq!(ui.focused(), Some(UiId::ROOT.with("bar").with("Log")));
    assert_eq!(ui.layout().focused(window), None);
    run(
        &mut ui,
        &pointer(Vec2::new(105.0, 70.0), Press::PRESSED),
        screen,
    );
    assert_eq!(
        (ui.scope(), ui.focused()),
        (window, Some(window.with("Sell")))
    );
    let up = UiInput {
        up: Press::PRESSED,
        ..input()
    };
    run(&mut ui, &up, screen);
    assert_eq!(ui.focused(), Some(window.with("Buy")));
    assert_eq!(
        ui.layout().focused(UiId::ROOT),
        Some(UiId::ROOT.with("bar").with("Log")),
        "the root's focus stays"
    );
}

#[test]
fn a_held_direction_repeats_after_a_delay() {
    let mut ui = Ui::new();
    // Seven, so that no count of moves under seven wraps round to where
    // it started.
    let column = |pass: &mut UiPass<'_>| {
        pass.open(pass.id("c"), Container::column());
        for label in ["A", "B", "C", "D", "E", "F", "G"] {
            pass.button(label);
        }
    };
    run(&mut ui, &input(), column);
    let pressed = UiInput {
        down: Press::PRESSED,
        ..input()
    };
    let held = UiInput {
        down: Press::HELD,
        ..input()
    };
    run(&mut ui, &pressed, column);
    let at = |label: &str| Some(UiId::ROOT.with("c").with(label));
    assert_eq!(ui.focused(), at("A"));
    for _ in 1..REPEAT_DELAY {
        run(&mut ui, &held, column);
    }
    assert_eq!(ui.focused(), at("A"));
    run(&mut ui, &held, column);
    assert_eq!(ui.focused(), at("B"));
    for _ in 1..REPEAT_EVERY {
        run(&mut ui, &held, column);
    }
    assert_eq!(ui.focused(), at("B"));
    run(&mut ui, &held, column);
    assert_eq!(ui.focused(), at("C"));
}

#[test]
fn the_pointer_focuses_the_widget_it_moves_onto() {
    let mut ui = Ui::new();
    let column = |pass: &mut UiPass<'_>| {
        pass.open(pass.id("c"), Container::column());
        pass.button("A");
        pass.button("B");
    };
    let on_b = UiInput {
        pointer: Some(Vec2::new(5.0, 20.0)),
        ..input()
    };
    run(&mut ui, &input(), column);
    run(&mut ui, &on_b, column);
    assert_eq!(ui.focused(), Some(UiId::ROOT.with("c").with("B")));
    let up = UiInput {
        up: Press::PRESSED,
        ..on_b
    };
    run(&mut ui, &up, column);
    assert_eq!(
        ui.focused(),
        Some(UiId::ROOT.with("c").with("A")),
        "a pointer that does not move leaves the keys' focus"
    );
}

#[test]
fn back_is_read_as_pressed() {
    let mut ui = Ui::new();
    let back = UiInput {
        back: Press::PRESSED,
        ..input()
    };
    assert!(run(&mut ui, &back, |pass| pass.back()));
    assert!(!run(&mut ui, &input(), |pass| pass.back()));
}

mod drag;
mod popups;
