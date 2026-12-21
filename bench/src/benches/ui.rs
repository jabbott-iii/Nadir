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

//! The game UI toolkit's benchmark (M16.2): a screen of 500 widgets laid
//! out and drawn.

use std::num::NonZeroU32;

use nadir::assets::{Asset, DecodeCtx};
use nadir::render::{Font, SpriteDraw, Texture, UiList};
use nadir::ui::{Container, FontMeasure, Length, Ui, UiInput, UiStyle};
use nadir_codec::json::Value;
use nadir_codec::{Limits, kbj};
use nadir_core::{GenIndex, Handle, Rect, Vec2};

use crate::harness::Bencher;

/// How many rows of widgets the screen has, each of ten widgets.
const ROWS: usize = 50;

/// The UI's size: a 1920 × 1080 window at two pixels a unit.
const SIZE: Vec2 = Vec2::new(960.0, 540.0);

/// A font of printable ASCII and a fallback (`?`), each glyph 6 wide, on lines
/// 10 high, as the engine's debug font is: decoded from its file as the
/// asset server decodes it, but with no atlas, which the measures do not
/// read.
fn font() -> Font {
    let number = |value: u32| Value::Int(i64::from(value));
    let glyphs = (32_u32..127)
        .map(|id| {
            let mut glyph = vec![
                ("id".to_string(), number(id)),
                ("x".to_string(), number(0)),
                ("y".to_string(), number(1)),
                ("advance".to_string(), number(6)),
            ];
            if id != 32 {
                glyph.push(("frame".to_string(), number(id - 33)));
            }
            Value::Object(glyph)
        })
        .collect();
    let file = Value::Object(vec![
        ("version".to_string(), number(1)),
        ("face".to_string(), Value::String("Bench".to_string())),
        ("size".to_string(), Value::Int(-9)),
        ("line_height".to_string(), number(10)),
        ("base".to_string(), number(8)),
        ("atlas".to_string(), Value::String("bench.kbj".to_string())),
        (
            "sprite".to_string(),
            Value::String("fonts/bench".to_string()),
        ),
        ("glyphs".to_string(), Value::Array(glyphs)),
        ("kerning".to_string(), Value::Array(Vec::new())),
        (
            "fallback".to_string(),
            Value::Object(vec![
                ("frame".to_string(), number(30)),
                ("x".to_string(), number(0)),
                ("y".to_string(), number(1)),
                ("advance".to_string(), number(6)),
            ]),
        ),
    ]);
    let bytes = kbj::encode(&file, Limits::default()).expect("a font within the limits");
    Font::decode(&bytes, &DecodeCtx::new("bench.font.kbj", Limits::default()))
        .expect("a valid font")
}

fn handle<T>(index: u32) -> Handle<T> {
    Handle::new(GenIndex::new(index, NonZeroU32::MIN))
}

/// What the screen's widgets show.
struct Screen {
    on: [bool; ROWS],
    values: [f32; ROWS],
    names: Vec<String>,
    /// Each row's labels, made once.
    labels: Vec<[String; 4]>,
}

impl Screen {
    fn new() -> Self {
        let labels = (0..ROWS)
            .map(|row| ["Item", "Use", "Auto", "Level"].map(|word| format!("{word} {row}")))
            .collect();
        Self {
            on: [false; ROWS],
            values: [0.5; ROWS],
            names: (0..ROWS).map(|row| format!("Slot {row}")).collect(),
            labels,
        }
    }
}

/// One pass of the screen and its draw into `list`: a scroll area the
/// height of the UI, of [`ROWS`] rows of ten widgets each, a
/// label, a button, a toggle, a slider, a progress bar, an image, text
/// with an icon, text that wraps, a selectable row and a text field. The
/// pointer rests over the first row. It returns how many draws the list
/// holds.
fn pass(
    ui: &mut Ui,
    style: &UiStyle,
    measure: &mut FontMeasure,
    screen: &mut Screen,
    list: &mut UiList,
) -> usize {
    let input = UiInput {
        pointer: Some(Vec2::new(40.0, 6.0)),
        size: SIZE,
        ..UiInput::NONE
    };
    let icon = SpriteDraw::new(style.white, Vec2::ZERO, Vec2::splat(8.0));
    {
        let mut pass = ui.begin(&input, style, measure);
        pass.scroll(pass.id("screen"), Length::Fill, Length::Fill);
        for row in 0..ROWS {
            pass.open(pass.id(row), Container::row().spacing(4.0));
            let [item, use_it, auto, level] = &screen.labels[row];
            pass.label(item);
            pass.button(use_it);
            pass.toggle(auto, &mut screen.on[row]);
            pass.slider(level, &mut screen.values[row], 0.0, 1.0, 0.1);
            pass.progress(screen.values[row], Vec2::new(40.0, 4.0));
            pass.image(icon);
            pass.rich("Ore {i:0} 12", None, &[icon]);
            pass.wrapped("Cargo hold", 40.0);
            pass.selectable("pick", "Pick", row == 3);
            pass.text_field("name", &mut screen.names[row], 80.0, 16);
            pass.close();
        }
        pass.close();
    }
    list.clear();
    ui.draw(list);
    list.len()
}

/// The style: the font, and a white texel of a texture of its own.
fn style() -> UiStyle {
    let white: Handle<Texture> = handle(1);
    UiStyle::new(handle(2), white, Rect::new(Vec2::ZERO, Vec2::ONE))
}

/// `ui_500`: a pass of a screen of 500 widgets ([`pass`]), every one of
/// them laid out, hit-tested against the pointer and recorded, and its
/// draws replayed into the frame's UI list, in the font's measures. It
/// leaves out what the renderer does with the list: placing each text's
/// glyphs, and the sprites' batches and upload. The screen is laid out
/// once first, so every iteration places what the one before did.
pub(crate) fn screen(bencher: &mut Bencher) {
    let style = style();
    let mut measure = FontMeasure::new(font());
    let mut screen = Screen::new();
    let mut ui = Ui::new();
    let mut list = UiList::new();
    pass(&mut ui, &style, &mut measure, &mut screen, &mut list);
    bencher.iter(|| pass(&mut ui, &style, &mut measure, &mut screen, &mut list));
}

#[cfg(test)]
mod tests {
    use nadir::ui::UiId;

    use super::*;
    use crate::harness::Config;

    /// How many widgets a row of the screen has.
    const PER_ROW: usize = 10;

    #[test]
    fn the_screen_places_its_500_widgets_and_scrolls() {
        let style = style();
        let mut measure = FontMeasure::new(font());
        let mut screen = Screen::new();
        let mut ui = Ui::new();
        let mut list = UiList::new();
        let drawn = pass(&mut ui, &style, &mut measure, &mut screen, &mut list);
        assert!(drawn > ROWS * PER_ROW, "{drawn} draws");
        let area = UiId::ROOT.with("screen");
        let placed = (0..ROWS)
            .filter(|&row| ui.layout().rect(area.with(row)).is_some())
            .count();
        assert_eq!(placed, ROWS);
        let last = ui.layout().rect(area.with(ROWS - 1)).expect("the last row");
        assert!(last.max.y > SIZE.y, "the rows reach past the UI: {last:?}");
        // A second pass draws as much: it places what the first did.
        assert_eq!(
            pass(&mut ui, &style, &mut measure, &mut screen, &mut list),
            drawn
        );
        assert_eq!(ui.scroll_offset(area), Some(0.0));
    }

    #[test]
    fn the_benchmark_times_its_work() {
        let mut bencher = Bencher::new(Config::fast());
        screen(&mut bencher);
        let measurement = bencher.finish().unwrap();
        assert!(measurement.median_ns() > 0.0);
    }
}
