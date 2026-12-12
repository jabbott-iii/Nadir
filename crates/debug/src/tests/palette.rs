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

//! The command palette, driven by typed text, keys and clicks.
//!
//! On the screen of 400 by 300, the palette is 376 wide, 12 from the top
//! and from each side. Its field is at y 22 to 34, and its rows from y 44,
//! 12 apart, from x 22.

use nadir_core::{Color, Key, Rect, Vec2};

use super::Harness;
use crate::Palette;

const ITEMS: [&str; 4] = [
    "Toggle side panel",
    "Toggle bottom panel",
    "Open project",
    "Quit",
];

/// The middle of the palette's row `row`.
fn item(row: u32) -> Vec2 {
    Vec2::new(100.0, 50.0 + 12.0 * row as f32)
}

/// A frame of the palette, and of a button `Under` at (0, 280) to (38,
/// 292) under it; what the palette ran, and whether the button was
/// clicked.
fn show(harness: &mut Harness, palette: &mut Palette) -> (Option<usize>, bool) {
    let mut ran = None;
    let mut clicked = false;
    let under = Rect::new(Vec2::new(0.0, 280.0), Vec2::new(400.0, 300.0));
    harness.frame(|frame| {
        frame.area("Under", under, 0.0, |ui| {
            clicked = ui.button("Under").clicked
        });
        ran = frame.palette(palette, &ITEMS);
    });
    (ran, clicked)
}

/// The texts of the last frame drawn in `color`.
fn texts_in(harness: &Harness, color: Color) -> Vec<String> {
    harness
        .out
        .iter()
        .filter_map(|(draw, _)| match draw {
            nadir_render::UiDraw::Text(draw, text) if draw.color == color => Some(text.to_string()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_closed_palette_draws_nothing_and_runs_nothing() {
    let mut harness = Harness::new();
    let mut palette = Palette::new();
    assert!(!palette.is_open());
    assert_eq!(show(&mut harness, &mut palette), (None, false));
    assert!(harness.texts().iter().all(|(text, _)| text != "Quit"));
}

#[test]
fn opened_it_takes_the_keyboard_and_lists_every_item_in_order() {
    let mut harness = Harness::new();
    harness.ui.style_mut().text_hot = Color::rgb(9, 9, 9);
    let mut palette = Palette::new();
    palette.open();
    // The key that opened it is not typed into it.
    harness.input.text("p");
    assert_eq!(show(&mut harness, &mut palette), (None, false));
    assert_eq!(palette.query(), "");
    assert!(harness.ui.wants_keyboard());
    let style = *harness.ui.style();
    let listed: Vec<(String, Vec2)> = harness
        .texts()
        .into_iter()
        .filter(|(text, _)| ITEMS.contains(&text.as_str()))
        .collect();
    // An empty query matches no letter, so each item is one run of text.
    assert_eq!(
        listed,
        [
            ("Toggle side panel".to_string(), Vec2::new(24.0, 46.0)),
            ("Toggle bottom panel".to_string(), Vec2::new(24.0, 58.0)),
            ("Open project".to_string(), Vec2::new(24.0, 70.0)),
            ("Quit".to_string(), Vec2::new(24.0, 82.0)),
        ]
    );
    assert!(texts_in(&harness, Color::rgb(9, 9, 9)).is_empty());
    assert_eq!(texts_in(&harness, style.text).len(), 6);
}

#[test]
fn typing_ranks_the_matches_and_enter_runs_the_best() {
    let mut harness = Harness::new();
    let mut palette = Palette::new();
    palette.open();
    show(&mut harness, &mut palette);
    harness.input.text("op");
    assert_eq!(show(&mut harness, &mut palette), (None, false));
    // `Open project` first, its `O` at a word's start and its `p` right
    // after; then the two whose `p` starts `panel`; `Quit` has no `o`.
    let listed: Vec<String> = harness
        .texts()
        .into_iter()
        .map(|(text, _)| text)
        .filter(|text| !matches!(text.as_str(), "op" | "Under"))
        .collect();
    assert_eq!(
        listed,
        [
            "Op",
            "en project",
            "T",
            "o",
            "ggle side ",
            "p",
            "anel",
            "T",
            "o",
            "ggle bottom ",
            "p",
            "anel"
        ]
    );
    harness.tap(Key::Enter);
    assert_eq!(show(&mut harness, &mut palette), (Some(2), false));
    assert!(!palette.is_open());
    show(&mut harness, &mut palette);
    assert!(!harness.ui.wants_keyboard());
}

#[test]
fn the_letters_matched_are_drawn_in_text_hot() {
    let mut harness = Harness::new();
    harness.ui.style_mut().text_hot = Color::rgb(9, 9, 9);
    let mut palette = Palette::new();
    palette.open();
    show(&mut harness, &mut palette);
    harness.input.text("qt");
    show(&mut harness, &mut palette);
    assert_eq!(texts_in(&harness, Color::rgb(9, 9, 9)), ["Q", "t"]);
}

#[test]
fn up_and_down_pick_an_item_around_the_list() {
    let mut harness = Harness::new();
    let mut palette = Palette::new();
    palette.open();
    show(&mut harness, &mut palette);
    // Up from the first, the last; Down from the last, the first, then the
    // second.
    for key in [Key::Up, Key::Down, Key::Down] {
        harness.tap(key);
        show(&mut harness, &mut palette);
    }
    let style = *harness.ui.style();
    let picked: Vec<Vec2> = super::sprites(&harness)
        .into_iter()
        .filter(|&(_, _, color)| color == style.row_selected)
        .map(|(at, _, _)| at)
        .collect();
    assert_eq!(picked, [Vec2::new(22.0, 56.0)]);
    harness.tap(Key::Enter);
    assert_eq!(show(&mut harness, &mut palette), (Some(1), false));
}

#[test]
fn a_click_on_an_item_runs_it() {
    let mut harness = Harness::new();
    let mut palette = Palette::new();
    palette.open();
    show(&mut harness, &mut palette);
    harness.click(item(3));
    assert_eq!(show(&mut harness, &mut palette), (Some(3), false));
    assert!(!palette.is_open());
}

#[test]
fn a_press_on_an_item_keeps_the_palette_open_and_its_field_the_keyboard() {
    let mut harness = Harness::new();
    let mut palette = Palette::new();
    palette.open();
    show(&mut harness, &mut palette);
    harness.press(item(1));
    show(&mut harness, &mut palette);
    // Pressed, then let go off it: nothing runs.
    harness.release(Vec2::new(30.0, 30.0));
    assert_eq!(show(&mut harness, &mut palette), (None, false));
    assert!(palette.is_open());
    // The field took the keyboard back.
    show(&mut harness, &mut palette);
    harness.input.text("q");
    show(&mut harness, &mut palette);
    assert_eq!(palette.query(), "q");
}

#[test]
fn escape_or_a_press_outside_closes_it_and_the_press_reaches_nothing_under() {
    let mut harness = Harness::new();
    let mut palette = Palette::new();
    palette.open();
    show(&mut harness, &mut palette);
    harness.tap(Key::Escape);
    assert_eq!(show(&mut harness, &mut palette), (None, false));
    assert!(!palette.is_open());

    palette.open();
    show(&mut harness, &mut palette);
    // Over the button under the palette's shade.
    harness.click(Vec2::new(5.0, 285.0));
    assert_eq!(show(&mut harness, &mut palette), (None, false));
    assert!(!palette.is_open());
    // Closed, the button takes the next.
    harness.click(Vec2::new(5.0, 285.0));
    assert_eq!(show(&mut harness, &mut palette), (None, true));
}

#[test]
fn with_no_match_it_says_so_and_enter_runs_nothing() {
    let mut harness = Harness::new();
    harness.ui.style_mut().text_secondary = Color::rgb(7, 7, 7);
    let mut palette = Palette::new();
    palette.open();
    show(&mut harness, &mut palette);
    harness.input.text("zz");
    show(&mut harness, &mut palette);
    assert_eq!(
        texts_in(&harness, Color::rgb(7, 7, 7)),
        ["No commands match."]
    );
    harness.tap(Key::Enter);
    assert_eq!(show(&mut harness, &mut palette), (None, false));
    assert!(palette.is_open());
}

#[test]
fn it_shows_ten_items_at_most() {
    let mut harness = Harness::new();
    let mut palette = Palette::new();
    let names: Vec<String> = (0..12).map(|index| format!("item {index}")).collect();
    let items: Vec<&str> = names.iter().map(String::as_str).collect();
    palette.open();
    harness.frame(|frame| {
        frame.palette(&mut palette, &items);
    });
    let shown = harness
        .texts()
        .into_iter()
        .filter(|(text, _)| text.starts_with("item"))
        .count();
    assert_eq!(shown, 10);
}
