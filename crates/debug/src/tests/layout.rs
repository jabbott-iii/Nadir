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

//! A tool's layout and its theme: areas, splitters, chords, tabs,
//! tooltips, headings, the theme's decorations and the fonts by text style.
//!
//! With the test font, a row is 12 high and rows are 14 apart. A button
//! `Go` is its text, 12 wide, and the style's inset, 4, either side: 20
//! wide.

use nadir_core::{Color, Handle, Key, Rect, Vec2};
use nadir_render::Font;

use super::{Harness, WINDOW, handle, row, sprites};
use crate::metrics::tests::Fixed;
use crate::{Axis, Chord, LabelCase, Style, TextMetrics, TextStyle};

/// The left area of the screen, (0, 0) to (200, 300).
const LEFT: Rect = Rect::new(Vec2::new(0.0, 0.0), Vec2::new(200.0, 300.0));

/// A theme like the studio's: every token past `selection` set.
fn themed() -> Style {
    Style {
        line: Color::rgb(1, 1, 1),
        line_strong: Color::rgb(2, 2, 2),
        accent: Color::rgb(3, 3, 3),
        row_selected: Color::rgb(4, 4, 4),
        row_hover: Color::rgb(5, 5, 5),
        popup: Color::rgb(6, 6, 6),
        text_secondary: Color::rgb(7, 7, 7),
        text_muted: Color::rgb(8, 8, 8),
        text_hot: Color::rgb(9, 9, 9),
        bracket: 12.0,
        focus_ring: 1.0,
        label_case: LabelCase::Upper,
        ..Style::default()
    }
}

/// The sprites of the last frame in `color`, each its rect.
fn boxes(harness: &Harness, color: Color) -> Vec<Rect> {
    sprites(harness)
        .into_iter()
        .filter(|&(_, _, c)| c == color)
        .map(|(at, size, _)| Rect::from_min_size(at, size))
        .collect()
}

/// A rect from its corners' coordinates.
fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::new(Vec2::new(x0, y0), Vec2::new(x1, y1))
}

#[test]
fn an_area_lays_out_from_its_inset_and_takes_presses_as_a_window_does() {
    let mut harness = Harness::new();
    let draw = |harness: &mut Harness| {
        let mut clicked = false;
        harness.frame(|frame| {
            frame.area("Left", LEFT, 10.0, |ui| clicked = ui.button("Go").clicked);
        });
        clicked
    };
    // Off the area: the pointer starts at (0, 0), in it.
    harness.move_to(Vec2::new(300.0, 250.0));
    assert!(!draw(&mut harness));
    // The button at (10, 10) to (30, 22), its text the inset in, 2 down.
    assert_eq!(harness.texts(), [("Go".to_string(), Vec2::new(14.0, 12.0))]);
    assert!(!harness.ui.wants_mouse());
    harness.click(Vec2::new(12.0, 12.0));
    assert!(draw(&mut harness));
    // Over an area, the mouse is the UI's, as over a window.
    harness.move_to(Vec2::new(150.0, 250.0));
    draw(&mut harness);
    assert!(harness.ui.wants_mouse());
    harness.move_to(Vec2::new(300.0, 250.0));
    draw(&mut harness);
    assert!(!harness.ui.wants_mouse());
}

#[test]
fn a_window_takes_the_pointer_from_an_area_and_a_later_area_from_an_earlier() {
    let mut harness = Harness::new();
    // `Under`'s button at (0, 0) to (20, 12), under `Over`, (0, 0) to (50,
    // 50), once it is called; `Over`'s at (30, 30) to (50, 42), under the
    // window's title bar, (25, 25) to (200, 37), once it is called, its
    // collapse box the first 12 of it; the window's at (27, 39) to (47,
    // 51).
    // Which of the three buttons were clicked.
    let draw = |harness: &mut Harness, areas: u32| {
        let mut clicked = [false; 3];
        harness.frame(|frame| {
            frame.area("Under", rect(0.0, 0.0, 400.0, 300.0), 0.0, |ui| {
                clicked[0] = ui.button("Go").clicked;
            });
            if areas > 1 {
                frame.area("Over", rect(0.0, 0.0, 50.0, 50.0), 30.0, |ui| {
                    clicked[1] = ui.button("Go").clicked;
                });
            }
            if areas > 2 {
                frame.window("W", rect(25.0, 25.0, 200.0, 150.0), |ui| {
                    clicked[2] = ui.button("Go").clicked;
                });
            }
        });
        clicked
    };
    draw(&mut harness, 1);
    harness.click(Vec2::new(5.0, 5.0));
    assert_eq!(draw(&mut harness, 2), [true, false, false]);
    // `Over`, called after `Under`, over its button.
    harness.click(Vec2::new(5.0, 5.0));
    assert_eq!(draw(&mut harness, 2), [false; 3]);
    harness.click(Vec2::new(35.0, 35.0));
    assert_eq!(draw(&mut harness, 3), [false, true, false]);
    // The window's title bar over `Over`'s button.
    harness.click(Vec2::new(45.0, 32.0));
    assert_eq!(draw(&mut harness, 3), [false; 3]);
    harness.click(Vec2::new(40.0, 45.0));
    assert_eq!(draw(&mut harness, 3), [false, false, true]);
}

#[test]
fn an_area_taller_inside_than_out_scrolls_to_its_end_and_shows_a_thumb() {
    let mut harness = Harness::new();
    let area = rect(0.0, 0.0, 100.0, 50.0);
    let draw = |harness: &mut Harness| {
        harness.frame(|frame| {
            frame.area("List", area, 0.0, |ui| {
                for index in 0..10 {
                    ui.label(format_args!("row {index}"));
                }
            });
        });
    };
    draw(&mut harness);
    draw(&mut harness);
    // Where the text of a row is drawn, if it is: one out of view is not.
    let at = |harness: &Harness, row: &str| {
        harness
            .texts()
            .into_iter()
            .find(|(text, _)| text == row)
            .map(|(_, at)| at.y)
    };
    assert_eq!(at(&harness, "row 0"), Some(2.0));
    assert_eq!(at(&harness, "row 4"), None);
    // Ten rows, 14 apart, the last 12 high: 138, in a view of 50.
    let style = *harness.ui.style();
    let thumb = boxes(&harness, style.dim);
    assert_eq!(thumb, [rect(94.0, 0.0, 100.0, 50.0 / 138.0 * 50.0)]);
    // A line of the wheel is three rows, 36.
    harness.move_to(Vec2::new(50.0, 25.0));
    harness.input.wheel(Vec2::new(0.0, -1.0));
    draw(&mut harness);
    assert_eq!(at(&harness, "row 3"), Some(44.0 - 36.0));
    assert_eq!(at(&harness, "row 0"), None);
    // No further than its end, 88 down: the last row's bottom at its
    // bottom.
    harness.input.wheel(Vec2::new(0.0, -100.0));
    draw(&mut harness);
    assert_eq!(at(&harness, "row 9"), Some(128.0 - 88.0));
    // Off the area, the wheel moves nothing.
    harness.move_to(Vec2::new(150.0, 25.0));
    harness.input.wheel(Vec2::new(0.0, 100.0));
    draw(&mut harness);
    assert_eq!(at(&harness, "row 9"), Some(128.0 - 88.0));
}

#[test]
fn an_area_scrolled_to_its_top_shows_its_first_row_again() {
    let mut harness = Harness::new();
    let area = rect(0.0, 0.0, 100.0, 50.0);
    // Draws the list, after scrolling `top` back to its top, before the
    // areas or after them.
    let draw = |harness: &mut Harness, top: Option<&str>, before: bool| {
        harness.frame(|frame| {
            if before && let Some(key) = top {
                frame.scroll_area_to_top(key);
            }
            frame.area("List##list", area, 0.0, |ui| {
                for index in 0..10 {
                    ui.label(format_args!("row {index}"));
                }
            });
            frame.area("Other", rect(0.0, 60.0, 100.0, 110.0), 0.0, |ui| {
                for index in 0..10 {
                    ui.label(format_args!("other {index}"));
                }
            });
            if !before && let Some(key) = top {
                frame.scroll_area_to_top(key);
            }
        });
    };
    let at = |harness: &Harness, row: &str| {
        harness
            .texts()
            .into_iter()
            .find(|(text, _)| text == row)
            .map(|(_, at)| at.y)
    };
    // An area not drawn yet: nothing to scroll, and nothing kept for it.
    harness.frame(|frame| frame.scroll_area_to_top("List##list"));
    assert!(harness.ui.areas.is_empty());
    draw(&mut harness, None, true);
    let scroll_both = |harness: &mut Harness| {
        for y in [25.0, 85.0] {
            harness.move_to(Vec2::new(50.0, y));
            harness.input.wheel(Vec2::new(0.0, -1.0));
            draw(harness, None, true);
        }
    };
    scroll_both(&mut harness);
    assert_eq!(at(&harness, "row 0"), None);
    assert_eq!(at(&harness, "other 0"), None);
    // Before the area, in this frame; by its key, the title aside; and no
    // other area.
    draw(&mut harness, Some("Shown##list"), true);
    assert_eq!(at(&harness, "row 0"), Some(2.0));
    assert_eq!(at(&harness, "other 0"), None);
    // After it, from the next frame.
    scroll_both(&mut harness);
    draw(&mut harness, Some("List##list"), false);
    assert_eq!(at(&harness, "row 0"), None);
    draw(&mut harness, None, false);
    assert_eq!(at(&harness, "row 0"), Some(2.0));
    assert_eq!(at(&harness, "other 0"), None);
}

#[test]
fn an_area_shows_nothing_with_no_output() {
    let mut harness = Harness::new();
    harness.size = nadir_core::UVec2::ZERO;
    let mut called = false;
    harness.frame(|frame| frame.area("Left", LEFT, 0.0, |_| called = true));
    assert!(!called);
    assert!(harness.out.iter().next().is_none());
}

#[test]
fn a_splitter_says_how_far_it_was_dragged_along_its_axis() {
    let mut harness = Harness::new();
    harness.ui.style_mut().line = Color::rgb(1, 1, 1);
    let bar = rect(100.0, 0.0, 108.0, 300.0);
    let mut moves = Vec::new();
    let mut draw = |harness: &mut Harness| {
        let mut response = None;
        harness.frame(|frame| {
            frame.area("Left", LEFT, 0.0, |_| {});
            response = Some(frame.splitter("Split", bar, Axis::X));
        });
        let response = response.expect("drawn");
        moves.push(response.moved);
        response
    };
    // At rest, its rule one unit wide down its middle.
    draw(&mut harness);
    assert_eq!(
        boxes(&harness, Color::rgb(1, 1, 1)),
        [rect(103.0, 0.0, 104.0, 300.0)]
    );
    // Under the pointer: over the left area, it takes the pointer.
    harness.move_to(Vec2::new(104.0, 50.0));
    let hovered = draw(&mut harness);
    assert!(hovered.response.hovered);
    let style = *harness.ui.style();
    assert_eq!(
        boxes(&harness, style.row_selected),
        [rect(103.0, 0.0, 105.0, 300.0)]
    );
    harness.press(Vec2::new(104.0, 50.0));
    draw(&mut harness);
    harness.move_to(Vec2::new(120.0, 90.0));
    draw(&mut harness);
    assert_eq!(
        boxes(&harness, style.accent),
        [rect(103.0, 0.0, 105.0, 300.0)]
    );
    harness.move_to(Vec2::new(110.0, 10.0));
    draw(&mut harness);
    harness.release(Vec2::new(110.0, 10.0));
    draw(&mut harness);
    harness.move_to(Vec2::new(150.0, 10.0));
    draw(&mut harness);
    // Across only; nothing once released.
    assert_eq!(moves, [0.0, 0.0, 0.0, 16.0, -10.0, 0.0, 0.0]);

    // Down: across a row.
    let mut harness = Harness::new();
    let across = rect(0.0, 200.0, 400.0, 208.0);
    let mut moved = Vec::new();
    for step in 0..3 {
        harness.frame(|frame| moved.push(frame.splitter("Down", across, Axis::Y).moved));
        match step {
            0 => harness.press(Vec2::new(10.0, 204.0)),
            1 => harness.move_to(Vec2::new(30.0, 190.0)),
            _ => {}
        }
    }
    assert_eq!(moved, [0.0, 0.0, -14.0]);
}

#[test]
fn a_chord_is_its_key_with_exactly_its_modifiers_and_not_a_repeat() {
    let mut harness = Harness::new();
    let chords = [
        Chord::key(Key::P),
        Chord::command(Key::P),
        Chord::command_shift(Key::P),
    ];
    let pressed = |harness: &mut Harness| {
        let mut out = [false; 3];
        harness.frame(|frame| {
            for (out, chord) in out.iter_mut().zip(chords) {
                *out = frame.chord(chord);
            }
        });
        out
    };
    harness.tap(Key::P);
    assert_eq!(pressed(&mut harness), [true, false, false]);
    harness.input.key(Key::LeftControl, true, false);
    harness.tap(Key::P);
    assert_eq!(pressed(&mut harness), [false, true, false]);
    harness.input.key(Key::RightShift, true, false);
    harness.input.key(Key::P, true, false);
    assert_eq!(pressed(&mut harness), [false, false, true]);
    // Held down: the repeats run nothing.
    harness.input.key(Key::P, true, true);
    assert_eq!(pressed(&mut harness), [false, false, false]);
    harness.input.key(Key::P, false, false);
    // With Alt, it is not a command (AltGr types text).
    harness.input.key(Key::LeftAlt, true, false);
    harness.tap(Key::P);
    assert_eq!(pressed(&mut harness), [false, false, false]);
}

#[test]
fn a_tab_clicked_is_picked_and_drawn_over_the_accents_rule() {
    let mut harness = Harness::new();
    *harness.ui.style_mut() = themed();
    let mut selected = 0;
    let draw = |harness: &mut Harness, selected: &mut usize| {
        let mut response = None;
        harness.show(|ui| response = Some(ui.tabs(selected, &["One", "Two"])));
        response.expect("drawn")
    };
    draw(&mut harness, &mut selected);
    // Each tab its label, 18 wide, and 4 either side: (2, 14) to (28, 30)
    // and (28, 14) to (54, 30); the strip 16 high, its labels in capitals
    // 4 in from their sides and 4 down.
    let texts = harness.texts();
    assert!(texts.contains(&("ONE".to_string(), Vec2::new(6.0, 18.0))));
    assert!(texts.contains(&("TWO".to_string(), Vec2::new(32.0, 18.0))));
    let style = themed();
    assert_eq!(boxes(&harness, style.accent), [rect(2.0, 28.0, 28.0, 30.0)]);
    harness.click(Vec2::new(40.0, 20.0));
    let response = draw(&mut harness, &mut selected);
    assert_eq!(selected, 1);
    assert!(response.changed && response.clicked && response.hovered);
    // Clicked again, it is picked already: no change.
    harness.click(Vec2::new(40.0, 20.0));
    let response = draw(&mut harness, &mut selected);
    assert!(!response.changed && response.clicked);
    draw(&mut harness, &mut selected);
    assert_eq!(
        boxes(&harness, style.accent),
        [rect(28.0, 28.0, 54.0, 30.0)]
    );
    // The line under the strip.
    assert!(boxes(&harness, style.line).contains(&rect(2.0, 29.0, 198.0, 30.0)));
}

#[test]
fn a_tooltip_shows_only_while_the_pointer_is_over_its_widget() {
    let mut harness = Harness::new();
    let draw = |harness: &mut Harness| {
        harness.show(|ui| {
            ui.button("Go");
            ui.tooltip("Runs it");
        });
    };
    draw(&mut harness);
    assert!(harness.texts().iter().all(|(text, _)| text != "Runs it"));
    harness.move_to(row(0, 10.0));
    draw(&mut harness);
    // Under the button, (2, 14) to (22, 26), 4 below: its text the inset in
    // and 2 down, drawn last, over the window.
    assert_eq!(
        harness.texts().last(),
        Some(&("Runs it".to_string(), Vec2::new(6.0, 32.0)))
    );
    // Near the screen's bottom, above.
    let mut harness = Harness::new();
    let low = rect(0.0, 280.0, 100.0, 300.0);
    for _ in 0..2 {
        harness.frame(|frame| {
            frame.area("Low", low, 0.0, |ui| {
                ui.button("Go");
                ui.tooltip("Runs it");
            });
        });
        harness.move_to(Vec2::new(5.0, 285.0));
    }
    harness.frame(|frame| {
        frame.area("Low", low, 0.0, |ui| {
            ui.button("Go");
            ui.tooltip("Runs it");
        });
    });
    // 12 high, 4 above the button's top at 280.
    assert_eq!(
        harness.texts().last(),
        Some(&("Runs it".to_string(), Vec2::new(4.0, 266.0)))
    );
}

#[test]
fn a_heading_and_an_eyebrow_are_labels_in_the_labels_case() {
    let mut harness = Harness::new();
    *harness.ui.style_mut() = themed();
    harness.frame(|frame| {
        frame.window("Stats", WINDOW, |ui| {
            ui.heading("Scene");
            ui.eyebrow("Group");
            ui.label("Kept as written");
        });
    });
    let style = themed();
    // The collapse mark, then the window's title, a label too.
    assert_eq!(
        harness.texts()[..2],
        [
            ("-".to_string(), Vec2::new(3.0, 2.0)),
            ("STATS".to_string(), Vec2::new(12.0, 2.0)),
        ]
    );
    assert_eq!(
        harness.texts()[2..],
        [
            ("SCENE".to_string(), Vec2::new(9.0, 16.0)),
            ("GROUP".to_string(), Vec2::new(2.0, 30.0)),
            ("Kept as written".to_string(), Vec2::new(2.0, 44.0)),
        ]
    );
    // The heading's rule, 3 wide, a row high.
    assert_eq!(boxes(&harness, style.accent), [rect(2.0, 14.0, 5.0, 26.0)]);
    let color = |text: &str| {
        harness.out.iter().find_map(|(draw, _)| match draw {
            nadir_render::UiDraw::Text(draw, shown) if shown == text => Some(draw.color),
            _ => None,
        })
    };
    assert_eq!(color("GROUP"), Some(style.text_muted));
    assert_eq!(color("SCENE"), Some(style.text));
}

/// A font for tests 8 high, its capitals 8 wide and every other character
/// 6.
struct Caps;

impl TextMetrics for Caps {
    fn line_height(&self) -> f32 {
        8.0
    }

    fn caret_x(&self, text: &str, byte: usize) -> f32 {
        text.char_indices()
            .take_while(|&(at, _)| at < byte)
            .map(|(_, c)| if c.is_uppercase() { 8.0 } else { 6.0 })
            .sum()
    }
}

#[test]
fn a_label_is_measured_in_the_labels_case_as_it_is_drawn() {
    let mut harness = Harness::new();
    harness.ui.set_text_font(TextStyle::Label, handle(7), Caps);
    harness.ui.set_text_font(TextStyle::Mono, handle(8), Caps);
    *harness.ui.style_mut() = themed();
    let mut widths = Vec::new();
    harness.show(|ui| {
        widths.push(ui.text_width(TextStyle::Label, "Go on"));
        widths.push(ui.text_width(TextStyle::Mono, "Go on"));
        widths.push(ui.paint_text(Vec2::ZERO, TextStyle::Label, Color::WHITE, "Go on"));
    });
    // `GO ON`: four capitals and a space; `Go on` as written, one.
    assert_eq!(widths, [38.0, 32.0, 38.0]);
    assert!(harness.texts().contains(&("GO ON".to_string(), Vec2::ZERO)));
    // Measuring draws nothing.
    assert!(harness.texts().iter().all(|(text, _)| text != "Go on"));
}

#[test]
fn the_default_theme_draws_no_borders_brackets_or_rings() {
    let mut harness = Harness::new();
    let mut text = String::from("abc");
    harness.show(|ui| {
        ui.button("Go");
        ui.text_input("T", &mut text);
    });
    harness.click(row(1, 10.0));
    harness.show(|ui| {
        ui.button("Go");
        ui.text_input("T", &mut text);
    });
    assert!(harness.ui.wants_keyboard());
    let style = *harness.ui.style();
    // The button: its fill alone.
    let button = rect(2.0, 14.0, 22.0, 26.0);
    let inside = |r: &Rect| {
        r.min.x >= button.min.x
            && r.max.x <= button.max.x
            && r.min.y >= button.min.y
            && r.max.y <= button.max.y
    };
    let fills: Vec<Rect> = sprites(&harness)
        .into_iter()
        .map(|(at, size, _)| Rect::from_min_size(at, size))
        .filter(inside)
        .collect();
    assert_eq!(fills, [button]);
    // The field with the keyboard: no ring in the accent.
    assert!(boxes(&harness, style.accent).is_empty());
}

#[test]
fn a_themed_button_has_a_border_and_brackets_that_grow_under_the_pointer() {
    let mut harness = Harness::new();
    *harness.ui.style_mut() = themed();
    let style = themed();
    let draw = |harness: &mut Harness| {
        harness.show(|ui| {
            ui.button("Go");
        });
    };
    draw(&mut harness);
    // (2, 14) to (22, 26): its border inside it.
    assert_eq!(
        boxes(&harness, style.line_strong),
        [
            rect(2.0, 14.0, 22.0, 15.0),
            rect(2.0, 25.0, 22.0, 26.0),
            rect(2.0, 15.0, 3.0, 25.0),
            rect(21.0, 15.0, 22.0, 25.0),
        ]
    );
    // At rest, arms 6 long, half the theme's 12.
    assert_eq!(
        boxes(&harness, style.accent),
        [
            rect(2.0, 14.0, 8.0, 15.0),
            rect(2.0, 15.0, 3.0, 20.0),
            rect(16.0, 25.0, 22.0, 26.0),
            rect(21.0, 20.0, 22.0, 25.0),
        ]
    );
    assert!(
        harness
            .texts()
            .contains(&("GO".to_string(), Vec2::new(6.0, 16.0)))
    );
    // Under the pointer, 12 long: as high as the button.
    harness.move_to(row(0, 10.0));
    draw(&mut harness);
    assert_eq!(
        boxes(&harness, style.accent),
        [
            rect(2.0, 14.0, 14.0, 15.0),
            rect(2.0, 15.0, 3.0, 26.0),
            rect(10.0, 25.0, 22.0, 26.0),
            rect(21.0, 14.0, 22.0, 25.0),
        ]
    );
}

#[test]
fn an_outline_less_than_three_units_across_is_one_fill() {
    let mut harness = Harness::new();
    let color = Color::rgb(20, 20, 20);
    harness.show(|ui| {
        // Two across: sides one unit thick would meet, so one fill.
        ui.paint_outline(rect(10.0, 20.0, 12.0, 30.0), color);
        // Three across: four sides, with a gap of one between them.
        ui.paint_outline(rect(20.0, 20.0, 23.0, 30.0), color);
    });
    assert_eq!(
        boxes(&harness, color),
        [
            rect(10.0, 20.0, 12.0, 30.0),
            rect(20.0, 20.0, 23.0, 21.0),
            rect(20.0, 29.0, 23.0, 30.0),
            rect(20.0, 21.0, 21.0, 29.0),
            rect(22.0, 21.0, 23.0, 29.0),
        ]
    );
}

#[test]
fn brackets_on_a_rect_shorter_than_their_arm_stay_inside_it() {
    let mut harness = Harness::new();
    *harness.ui.style_mut() = themed();
    let style = themed();
    harness.show(|ui| {
        // 40 wide and 8 high, with arms of 12.
        ui.paint_brackets(rect(10.0, 20.0, 50.0, 28.0), 12.0);
    });
    // Each arm 8 long, as high as the rect.
    assert_eq!(
        boxes(&harness, style.accent),
        [
            rect(10.0, 20.0, 18.0, 21.0),
            rect(10.0, 21.0, 11.0, 28.0),
            rect(42.0, 27.0, 50.0, 28.0),
            rect(49.0, 20.0, 50.0, 27.0),
        ]
    );
}

#[test]
fn a_themed_field_with_the_keyboard_has_a_ring_in_the_accent() {
    let mut harness = Harness::new();
    *harness.ui.style_mut() = themed();
    let style = themed();
    let mut text = String::from("ab");
    let mut draw = |harness: &mut Harness| {
        harness.show(|ui| {
            ui.text_input("T", &mut text);
        });
    };
    let text_x = |harness: &Harness| {
        let texts = harness.texts();
        let (_, at) = texts
            .iter()
            .find(|(text, _)| text == "ab")
            .expect("the field's text");
        at.x
    };
    draw(&mut harness);
    assert!(boxes(&harness, style.accent).is_empty());
    // The text clears the ring, with the keyboard or not: 2 of padding
    // and 1 of ring in from the control's left at 2.
    assert_eq!(text_x(&harness), 5.0);
    harness.click(row(0, 10.0));
    draw(&mut harness);
    // The control, 117 wide: (2, 14) to (119, 26).
    assert_eq!(
        boxes(&harness, style.accent),
        [
            rect(2.0, 14.0, 119.0, 15.0),
            rect(2.0, 25.0, 119.0, 26.0),
            rect(2.0, 15.0, 3.0, 25.0),
            rect(118.0, 15.0, 119.0, 25.0),
        ]
    );
    assert_eq!(text_x(&harness), 5.0);
}

/// A font for tests 12 high, its characters 6 wide.
struct Tall;

impl TextMetrics for Tall {
    fn line_height(&self) -> f32 {
        12.0
    }

    fn caret_x(&self, text: &str, byte: usize) -> f32 {
        Fixed.caret_x(text, byte)
    }
}

#[test]
fn a_text_style_with_a_font_of_its_own_is_drawn_in_it_centered_on_the_row() {
    let mut harness = Harness::new();
    harness.ui.set_text_font(TextStyle::Label, handle(7), Tall);
    harness.show(|ui| {
        ui.button("Go");
        ui.label("Body");
    });
    let fonts = |harness: &Harness| -> Vec<(String, Handle<Font>, Vec2)> {
        harness
            .out
            .iter()
            .filter_map(|(draw, _)| match draw {
                nadir_render::UiDraw::Text(draw, text) => {
                    Some((text.to_string(), draw.font, draw.position))
                }
                _ => None,
            })
            .collect()
    };
    // 12 high in a row of the body's 8: 2 up. The title and the button in
    // the label's font; the collapse mark and the label in the body's.
    assert_eq!(
        fonts(&harness),
        [
            ("-".to_string(), handle(0), Vec2::new(3.0, 2.0)),
            ("W".to_string(), handle(7), Vec2::new(12.0, 0.0)),
            ("Go".to_string(), handle(7), Vec2::new(6.0, 14.0)),
            ("Body".to_string(), handle(0), Vec2::new(2.0, 30.0)),
        ]
    );
    // The body's font is `set_font`'s.
    harness.ui.set_text_font(TextStyle::Body, handle(8), Fixed);
    harness.show(|ui| ui.label("Body"));
    assert_eq!(
        fonts(&harness)[2],
        ("Body".to_string(), handle(8), Vec2::new(2.0, 16.0))
    );
}

#[test]
fn boxes_are_drawn_from_the_white_region_set() {
    let mut harness = Harness::new();
    let uv = rect(0.25, 0.5, 0.25, 0.5);
    harness.ui.set_white(handle(9), uv);
    harness.show(|ui| {
        ui.button("Go");
    });
    let mut count = 0;
    for (draw, _) in harness.out.iter() {
        if let nadir_render::UiDraw::Sprite(sprite) = draw {
            count += 1;
            assert_eq!((sprite.texture, sprite.uv), (handle(9), uv));
        }
    }
    // The window's panel, its title bar, its grip, and the button.
    assert_eq!(count, 4);
}

#[test]
fn an_image_is_drawn_from_its_texture_in_its_place_cut_to_the_area() {
    let mut harness = Harness::new();
    let white = rect(0.0, 0.0, 1.0, 1.0);
    harness.ui.set_white(handle(9), white);
    let uv = rect(0.25, 0.5, 0.75, 1.0);
    let tint = Color::rgba(200, 100, 50, 128);
    let under = Color::rgb(1, 2, 3);
    let over = Color::rgb(4, 5, 6);
    harness.frame(|frame| {
        frame.area("Left", LEFT, 0.0, |ui| {
            ui.paint_rect(rect(10.0, 10.0, 30.0, 30.0), under);
            ui.paint_image(rect(12.0, 14.0, 44.0, 30.0), handle(5), uv, tint);
            ui.paint_rect(rect(20.0, 20.0, 22.0, 22.0), over);
        });
    });
    let drawn: Vec<_> = harness
        .out
        .iter()
        .filter_map(|(draw, view)| match draw {
            nadir_render::UiDraw::Sprite(sprite) => Some((
                sprite.texture,
                sprite.uv,
                Rect::from_min_size(sprite.position, sprite.size),
                sprite.color,
                sprite.pivot,
                view.clip(),
            )),
            _ => None,
        })
        .collect();
    let clip = Some(LEFT);
    assert_eq!(
        drawn,
        [
            (
                handle(9),
                white,
                rect(10.0, 10.0, 30.0, 30.0),
                under,
                Vec2::ZERO,
                clip
            ),
            (
                handle(5),
                uv,
                rect(12.0, 14.0, 44.0, 30.0),
                tint,
                Vec2::ZERO,
                clip
            ),
            (
                handle(9),
                white,
                rect(20.0, 20.0, 22.0, 22.0),
                over,
                Vec2::ZERO,
                clip
            ),
        ]
    );
}

#[test]
fn the_content_width_is_a_whole_row_s_less_the_insets_and_the_indent() {
    let mut harness = Harness::new();
    // The widths in the area, in its open node, and in an area narrower
    // than its insets, each frame.
    let draw = |harness: &mut Harness| {
        let mut widths = Vec::new();
        harness.frame(|frame| {
            frame.area("Left", LEFT, 8.0, |ui| {
                widths.push((ui.content_width(), ui.bounds().width()));
                ui.tree_node("Node", |ui| {
                    widths.push((ui.content_width(), ui.bounds().width()));
                });
            });
            frame.area("Thin", rect(200.0, 0.0, 210.0, 300.0), 8.0, |ui| {
                widths.push((ui.content_width(), ui.bounds().width()));
            });
        });
        widths
    };
    assert_eq!(draw(&mut harness), [(184.0, 200.0), (0.0, 10.0)]);
    // The node opened by a click on its row.
    harness.click(Vec2::new(20.0, 12.0));
    let indent = harness.ui.style().indent;
    assert!(indent > 0.0);
    assert_eq!(
        draw(&mut harness),
        [(184.0, 200.0), (184.0 - indent, 200.0), (0.0, 10.0)]
    );
}

#[test]
fn a_canvas_reads_the_pointer_and_the_wheel_over_it() {
    let mut harness = Harness::new();
    // A canvas at (20, 20) to (220, 120), its right half past `LEFT`.
    let canvas = rect(20.0, 20.0, 220.0, 120.0);
    // The pointer, and the wheel over the canvas, each frame.
    let draw = |harness: &mut Harness, window: bool| {
        let mut read = (Vec2::ZERO, 0.0);
        harness.frame(|frame| {
            frame.area("Left", LEFT, 0.0, |ui| {
                read = (ui.pointer(), ui.wheel(canvas));
            });
            if window {
                frame.window("W", rect(100.0, 60.0, 300.0, 200.0), |_| {});
            }
        });
        read
    };
    // An area takes the pointer from the frame after its first.
    draw(&mut harness, false);
    harness.move_to(Vec2::new(50.0, 60.0));
    harness.input.wheel(Vec2::new(0.0, 2.0));
    assert_eq!(draw(&mut harness, false), (Vec2::new(50.0, 60.0), 2.0));
    // Away from the user is up the screen: a turn toward them is negative.
    harness.input.wheel(Vec2::new(0.0, -1.5));
    assert_eq!(draw(&mut harness, false), (Vec2::new(50.0, 60.0), -1.5));
    // Off the canvas, the pointer is still read, and the wheel is not.
    for at in [Vec2::new(10.0, 60.0), Vec2::new(50.0, 130.0)] {
        harness.move_to(at);
        harness.input.wheel(Vec2::new(0.0, 2.0));
        assert_eq!(draw(&mut harness, false), (at, 0.0));
    }
    // On the canvas but past the area's bounds.
    harness.move_to(Vec2::new(210.0, 60.0));
    harness.input.wheel(Vec2::new(0.0, 2.0));
    assert_eq!(draw(&mut harness, false), (Vec2::new(210.0, 60.0), 0.0));
    // Under a window, which takes the wheel.
    draw(&mut harness, true);
    harness.move_to(Vec2::new(150.0, 100.0));
    harness.input.wheel(Vec2::new(0.0, 2.0));
    assert_eq!(draw(&mut harness, true), (Vec2::new(150.0, 100.0), 0.0));
    // No turn this frame.
    harness.move_to(Vec2::new(50.0, 60.0));
    assert_eq!(draw(&mut harness, true), (Vec2::new(50.0, 60.0), 0.0));
    // Pressed, then moved on in the same frame: where it is now.
    harness.press(Vec2::new(30.0, 30.0));
    harness.move_to(Vec2::new(60.0, 70.0));
    assert_eq!(draw(&mut harness, false).0, Vec2::new(60.0, 70.0));

    // A canvas over a whole window: its title is past the bounds, its view.
    let mut harness = Harness::new();
    let read = |harness: &mut Harness| {
        let mut turn = f32::NAN;
        harness.show(|ui| turn = ui.wheel(WINDOW));
        turn
    };
    read(&mut harness);
    harness.move_to(Vec2::new(100.0, 5.0));
    harness.input.wheel(Vec2::new(0.0, 2.0));
    assert_eq!(read(&mut harness), 0.0);
    harness.move_to(Vec2::new(100.0, 100.0));
    harness.input.wheel(Vec2::new(0.0, 2.0));
    assert_eq!(read(&mut harness), 2.0);
}
