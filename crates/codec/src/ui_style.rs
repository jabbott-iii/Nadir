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

//! The UI style file, `data/ui/<name>.kbj`, which the cook writes from
//! `assets/data/ui/<name>.jsonc` (`docs/subsystems/assets-and-codecs.md`,
//! "UI style file reader"; ADR-0131): the font, the frames, the sizes and
//! the colors that a game's UI is drawn in. The game reads it with
//! [`parse`]; the cook checks its source with [`read`]. The engine's
//! `UiTheme` asset makes the game UI toolkit's `UiStyle` of the
//! [`UiStyleDef`] it gives, and the menu kit's `MenuStyle` of that.
//!
//! ```text
//! { "font": "atlas/fonts/menu.font.kbj",              // the cooked font of every text
//!   "atlas": "atlas/fonts.kbj",                       // the cooked atlas of the sprites below
//!   "white": "fonts/white",                           // the white sprite every box is drawn of
//!   "panel": { "sprite": "fonts/panel",               // optional: a panel's frame, and the
//!              "border": [4, 4, 4, 4] },              //   texels its left, top, right, bottom keep
//!   "button": { "sprite": "fonts/button",             // optional: a button's
//!               "border": [3, 3, 3, 3] },
//!   "padding": 3, "gap": 2, "row": 14, "slider": 80,  // optional sizes, in UI units
//!   "track": 4, "scroll_bar": 4, "wheel": 14,
//!   "colors": { "panel": "#0e121ee8", … } }           // optional, and so is each color
//! ```
//!
//! It is KBJ, read with the KBJ decoder and its limits, then checked:
//!
//! - **Members:** those above and no others; `font`, `atlas` and `white`
//!   are needed. The colors are those of [`Colors`], by their names.
//! - **Left out:** a size or a color a file leaves out is `None` in the
//!   [`UiStyleDef`], and the toolkit's default is used for it. With no
//!   `panel` or `button`, they are plain boxes.
//! - **Paths:** `font` is a cooked font's, which ends in `.font.kbj`, and
//!   `atlas` a cooked atlas's, which ends in `.kbj` and not in
//!   `.font.kbj`. A sprite's name is not empty. That the files are there,
//!   and the atlas has the sprites, is checked where the game loads them.
//! - **Sizes:** finite, from 0 to [`MAX_SIZE`] UI units, and `row` and
//!   `slider` above 0. A border is four of them, in texels.
//! - **Colors:** `#rrggbb` or `#rrggbbaa`, sRGB, as a `Color` is written
//!   in a prefab.
//!
//! A problem is a [`CodecError::UiStyle`], which names where it is, such
//! as `panel.border[2]`.

use std::fmt;

use nadir_core::Color;

use crate::json::Value;
use crate::reading::quoted;
use crate::{CodecError, Limits, kbj};

/// The largest size or border a style gives, in UI units or texels: about
/// the width of a 4K screen at one pixel a unit.
pub const MAX_SIZE: f32 = 4096.0;

/// The end of a cooked font's path.
const FONT_END: &str = ".font.kbj";

/// A UI style file: what a game's UI is drawn in. A size or a color that
/// is `None` was left out of the file, for the UI's own default.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct UiStyleDef {
    /// The path of the cooked font of every text, such as
    /// `atlas/fonts/menu.font.kbj`.
    pub font: String,
    /// The path of the cooked atlas that has [`UiStyleDef::white`] and the
    /// frames' sprites, such as `atlas/fonts.kbj`.
    pub atlas: String,
    /// The name of the white sprite that every box is drawn of, tinted: not
    /// empty.
    pub white: String,
    /// A panel's frame, or `None` for a box.
    pub panel: Option<FrameDef>,
    /// A button's frame, or `None` for a box.
    pub button: Option<FrameDef>,
    /// The sizes.
    pub sizes: Sizes,
    /// The colors.
    pub colors: Colors,
}

/// A frame drawn from a sprite in nine pieces: its corners as they are, and
/// its edges and middle stretched.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct FrameDef {
    /// The name of the sprite, whose first frame is the image: not empty.
    pub sprite: String,
    /// How many texels of the image its left, top, right and bottom edges
    /// keep, in that order: each 0 to [`MAX_SIZE`].
    pub border: [f32; 4],
}

/// A style's sizes, in UI units: each 0 to [`MAX_SIZE`], or `None` where
/// the file leaves it out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Sizes {
    /// The space round a widget's text, inside its box.
    pub padding: Option<f32>,
    /// The space between two tabs, or two rows of a menu.
    pub gap: Option<f32>,
    /// The height of a row: above 0.
    pub row: Option<f32>,
    /// A slider's track's width: above 0.
    pub slider: Option<f32>,
    /// A slider's track's height.
    pub track: Option<f32>,
    /// A scroll bar's width.
    pub scroll_bar: Option<f32>,
    /// How far a line of the wheel scrolls.
    pub wheel: Option<f32>,
}

/// A style's colors, sRGB, by what they are for, or `None` where the file
/// leaves one out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Colors {
    /// A panel's box, or the tint of its frame.
    pub panel: Option<Color>,
    /// A widget's box.
    pub widget: Option<Color>,
    /// The box of the widget that has the focus.
    pub focus: Option<Color>,
    /// The box of a widget the click holds down.
    pub pressed: Option<Color>,
    /// The box of a selected row or tab.
    pub selected: Option<Color>,
    /// What is on, filled or marked.
    pub accent: Option<Color>,
    /// Text.
    pub text: Option<Color>,
    /// A title.
    pub title: Option<Color>,
    /// Text that matters less.
    pub dim: Option<Color>,
    /// What a slider or a bar fills.
    pub track: Option<Color>,
    /// The shade over what is behind a modal window or a menu.
    pub shade: Option<Color>,
    /// The box of a slot that would take what is carried.
    pub accepts: Option<Color>,
    /// The box of a slot that would refuse what is carried.
    pub refuses: Option<Color>,
}

/// What is wrong with a UI style file. See [`CodecError::UiStyle`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// A value is not of the type its member needs.
    WrongType {
        /// What it should be: "an object", "a number" and so on.
        expected: &'static str,
    },
    /// An array is not of the length its member needs.
    WrongLength {
        /// The length it should be.
        expected: usize,
    },
    /// An object lacks a member.
    MissingMember {
        /// The member.
        name: &'static str,
    },
    /// An object has a member the format does not have.
    UnknownMember {
        /// The member.
        name: String,
    },
    /// A number is not finite.
    NotFinite,
    /// A number is out of its member's range.
    OutOfRange {
        /// The range, such as "0 to 4,096".
        expected: &'static str,
    },
    /// A color is not `#rrggbb` or `#rrggbbaa`.
    BadColor,
    /// A sprite's name is empty.
    EmptyName,
    /// A path is not one of the cooked file its member needs.
    BadPath {
        /// What it should be the path of.
        expected: &'static str,
    },
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongType { expected } => write!(f, "expected {expected}"),
            Self::WrongLength { expected } => write!(f, "expected {expected} items"),
            Self::MissingMember { name } => write!(f, "`{name}` is missing"),
            Self::UnknownMember { name } => {
                write!(f, "`{}` is not a member it has", quoted(name))
            }
            Self::NotFinite => write!(f, "a number is finite"),
            Self::OutOfRange { expected } => write!(f, "expected {expected}"),
            Self::BadColor => write!(f, "a color is `#rrggbb` or `#rrggbbaa`"),
            Self::EmptyName => write!(f, "a sprite's name is not empty"),
            Self::BadPath { expected } => write!(f, "expected the path of {expected}"),
        }
    }
}

/// Reads a UI style file: KBJ, decoded within `limits`, then checked as the
/// module says.
///
/// # Errors
///
/// [`CodecError::Kbj`] if the bytes are not KBJ, and
/// [`CodecError::UiStyle`], naming where, if they are not a UI style file.
pub fn parse(bytes: &[u8], limits: Limits) -> Result<UiStyleDef, CodecError> {
    read(&kbj::decode(bytes, limits)?)
}

/// Reads a UI style file from its value, such as its source's JSON, and
/// checks it as the module says.
///
/// # Errors
///
/// [`CodecError::UiStyle`], naming where, if the value is not a UI style
/// file.
pub fn read(value: &Value) -> Result<UiStyleDef, CodecError> {
    let (mut font, mut atlas, mut white) = (None, None, None);
    let (mut panel, mut button) = (None, None);
    let mut sizes = Sizes::default();
    let mut colors = Colors::default();
    for (name, value) in object(value, "")? {
        match name.as_str() {
            "font" => font = Some(font_path(value)?),
            "atlas" => atlas = Some(atlas_path(value)?),
            "white" => white = Some(sprite_name(value, "white")?),
            "panel" => panel = Some(frame(value, "panel")?),
            "button" => button = Some(frame(value, "button")?),
            "padding" => sizes.padding = Some(size(value, "padding")?),
            "gap" => sizes.gap = Some(size(value, "gap")?),
            "row" => sizes.row = Some(size_above_zero(value, "row")?),
            "slider" => sizes.slider = Some(size_above_zero(value, "slider")?),
            "track" => sizes.track = Some(size(value, "track")?),
            "scroll_bar" => sizes.scroll_bar = Some(size(value, "scroll_bar")?),
            "wheel" => sizes.wheel = Some(size(value, "wheel")?),
            "colors" => colors = read_colors(value)?,
            _ => return Err(unknown("", name)),
        }
    }
    let missing = |name| move || error("", ErrorKind::MissingMember { name });
    Ok(UiStyleDef {
        font: font.ok_or_else(missing("font"))?,
        atlas: atlas.ok_or_else(missing("atlas"))?,
        white: white.ok_or_else(missing("white"))?,
        panel,
        button,
        sizes,
        colors,
    })
}

/// The error `kind` at `at`.
fn error(at: &str, kind: ErrorKind) -> CodecError {
    CodecError::UiStyle {
        at: at.to_string(),
        kind,
    }
}

/// The error of a member `name` that the object at `at` does not have.
fn unknown(at: &str, name: &str) -> CodecError {
    error(
        at,
        ErrorKind::UnknownMember {
            name: name.to_string(),
        },
    )
}

/// The error of a value at `at` that is not `expected`.
fn wrong_type(at: &str, expected: &'static str) -> CodecError {
    error(at, ErrorKind::WrongType { expected })
}

/// An object's members.
fn object<'v>(value: &'v Value, at: &str) -> Result<&'v [(String, Value)], CodecError> {
    value.as_object().ok_or_else(|| wrong_type(at, "an object"))
}

/// A string.
fn string<'v>(value: &'v Value, at: &str) -> Result<&'v str, CodecError> {
    value.as_str().ok_or_else(|| wrong_type(at, "a string"))
}

/// The path of a cooked font.
fn font_path(value: &Value) -> Result<String, CodecError> {
    let path = string(value, "font")?;
    if path.ends_with(FONT_END) {
        Ok(path.to_string())
    } else {
        Err(error(
            "font",
            ErrorKind::BadPath {
                expected: "a cooked font, which ends in `.font.kbj`",
            },
        ))
    }
}

/// The path of a cooked atlas, not of a font.
fn atlas_path(value: &Value) -> Result<String, CodecError> {
    let path = string(value, "atlas")?;
    if path.ends_with(".kbj") && !path.ends_with(FONT_END) {
        Ok(path.to_string())
    } else {
        Err(error(
            "atlas",
            ErrorKind::BadPath {
                expected: "a cooked atlas, which ends in `.kbj`, not in `.font.kbj`",
            },
        ))
    }
}

/// A sprite's name.
fn sprite_name(value: &Value, at: &str) -> Result<String, CodecError> {
    match string(value, at)? {
        "" => Err(error(at, ErrorKind::EmptyName)),
        name => Ok(name.to_string()),
    }
}

/// A finite number from 0 to [`MAX_SIZE`], as an `f32`.
fn size(value: &Value, at: &str) -> Result<f32, CodecError> {
    let number = number(value, at)?;
    if (0.0..=MAX_SIZE).contains(&number) {
        Ok(number)
    } else {
        Err(error(
            at,
            ErrorKind::OutOfRange {
                expected: "0 to 4,096",
            },
        ))
    }
}

/// A finite number above 0, up to [`MAX_SIZE`], as an `f32`.
fn size_above_zero(value: &Value, at: &str) -> Result<f32, CodecError> {
    let number = number(value, at)?;
    if number > 0.0 && number <= MAX_SIZE {
        Ok(number)
    } else {
        Err(error(
            at,
            ErrorKind::OutOfRange {
                expected: "a number above 0, up to 4,096",
            },
        ))
    }
}

/// A finite number. One past `f32::MAX` becomes an infinity, which its
/// range refuses.
fn number(value: &Value, at: &str) -> Result<f32, CodecError> {
    let number = match *value {
        Value::Int(number) => number as f64,
        Value::Float(number) => number,
        _ => return Err(wrong_type(at, "a number")),
    };
    if number.is_finite() {
        Ok(number as f32)
    } else {
        Err(error(at, ErrorKind::NotFinite))
    }
}

/// A frame: its sprite and its border.
fn frame(value: &Value, at: &str) -> Result<FrameDef, CodecError> {
    let (mut sprite, mut border) = (None, None);
    for (name, value) in object(value, at)? {
        match name.as_str() {
            "sprite" => sprite = Some(sprite_name(value, &format!("{at}.sprite"))?),
            "border" => border = Some(read_border(value, &format!("{at}.border"))?),
            _ => return Err(unknown(at, name)),
        }
    }
    let missing = |name| move || error(at, ErrorKind::MissingMember { name });
    Ok(FrameDef {
        sprite: sprite.ok_or_else(missing("sprite"))?,
        border: border.ok_or_else(missing("border"))?,
    })
}

/// A border: `[left, top, right, bottom]`.
fn read_border(value: &Value, at: &str) -> Result<[f32; 4], CodecError> {
    let items = value.as_array().ok_or_else(|| wrong_type(at, "an array"))?;
    let items: &[Value; 4] = items
        .try_into()
        .map_err(|_| error(at, ErrorKind::WrongLength { expected: 4 }))?;
    let mut border = [0.0; 4];
    for (index, (edge, value)) in border.iter_mut().zip(items).enumerate() {
        *edge = size(value, &format!("{at}[{index}]"))?;
    }
    Ok(border)
}

/// The colors, by their names.
fn read_colors(value: &Value) -> Result<Colors, CodecError> {
    let mut colors = Colors::default();
    for (name, value) in object(value, "colors")? {
        let slot = match name.as_str() {
            "panel" => &mut colors.panel,
            "widget" => &mut colors.widget,
            "focus" => &mut colors.focus,
            "pressed" => &mut colors.pressed,
            "selected" => &mut colors.selected,
            "accent" => &mut colors.accent,
            "text" => &mut colors.text,
            "title" => &mut colors.title,
            "dim" => &mut colors.dim,
            "track" => &mut colors.track,
            "shade" => &mut colors.shade,
            "accepts" => &mut colors.accepts,
            "refuses" => &mut colors.refuses,
            _ => return Err(unknown("colors", name)),
        };
        *slot = Some(color(value, &format!("colors.{name}"))?);
    }
    Ok(colors)
}

/// A color, `#rrggbb` or `#rrggbbaa`.
fn color(value: &Value, at: &str) -> Result<Color, CodecError> {
    // One `#`, then the digits: `from_hex` would take a second one.
    string(value, at)?
        .strip_prefix('#')
        .filter(|digits| !digits.starts_with('#'))
        .and_then(|digits| Color::from_hex(digits).ok())
        .ok_or_else(|| error(at, ErrorKind::BadColor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    fn value(text: &str) -> Value {
        json::parse(text, Limits::default()).expect("the test's JSON")
    }

    /// Every member a file may have.
    const WHOLE: &str = r##"{ "font": "atlas/fonts/menu.font.kbj", "atlas": "atlas/fonts.kbj",
        "white": "fonts/white",
        "panel": { "sprite": "fonts/panel", "border": [4, 5, 6, 7.5] },
        "button": { "sprite": "fonts/button", "border": [0, 3, 3, 4096] },
        "padding": 3.5, "gap": 0, "row": 15, "slider": 81, "track": 5, "scroll_bar": 6, "wheel": 28,
        "colors": { "panel": "#01020304", "widget": "#111111", "focus": "#222222",
                    "pressed": "#333333", "selected": "#444444", "accent": "#555555",
                    "text": "#666666", "title": "#777777", "dim": "#888888", "track": "#999999",
                    "shade": "#AAaaAA80", "accepts": "#bbbbbb", "refuses": "#cccccc" } }"##;

    /// The least a file can be: what it needs.
    const LEAST: &str = r#"{ "font": "a.font.kbj", "atlas": "a.kbj", "white": "w" }"#;

    /// `file` with its member `name` set to the JSON `member`, or taken out
    /// for `None`.
    fn with(file: &str, name: &str, member: Option<&str>) -> Value {
        let Value::Object(mut members) = value(file) else {
            panic!("an object");
        };
        members.retain(|(key, _)| key != name);
        if let Some(member) = member {
            members.push((name.to_string(), value(member)));
        }
        Value::Object(members)
    }

    /// The error of `file`, read from KBJ: where, and what.
    fn error_of(file: &Value) -> (String, ErrorKind) {
        let bytes = kbj::encode(file, Limits::default()).expect("encodable");
        match parse(&bytes, Limits::default()) {
            Err(CodecError::UiStyle { at, kind }) => (at, kind),
            other => panic!("expected a UI style error, got {other:?}"),
        }
    }

    /// The error of `LEAST` with `name` set to `member`.
    fn error(name: &str, member: Option<&str>) -> (String, ErrorKind) {
        error_of(&with(LEAST, name, member))
    }

    /// Checks the error of each `(name, member, at, kind)`.
    fn check(cases: &[(&str, &str, &str, ErrorKind)]) {
        for (name, member, at, kind) in cases {
            assert_eq!(
                error(name, Some(member)),
                (at.to_string(), kind.clone()),
                "{name}: {member}"
            );
        }
    }

    #[test]
    fn a_file_is_read_from_kbj_and_from_its_source() {
        let bytes = kbj::encode(&value(WHOLE), Limits::default()).expect("encodable");
        let def = parse(&bytes, Limits::default()).expect("a UI style");
        let gray = |level| Some(Color::rgb(level, level, level));
        assert_eq!(
            def,
            UiStyleDef {
                font: "atlas/fonts/menu.font.kbj".to_string(),
                atlas: "atlas/fonts.kbj".to_string(),
                white: "fonts/white".to_string(),
                panel: Some(FrameDef {
                    sprite: "fonts/panel".to_string(),
                    border: [4.0, 5.0, 6.0, 7.5],
                }),
                button: Some(FrameDef {
                    sprite: "fonts/button".to_string(),
                    border: [0.0, 3.0, 3.0, MAX_SIZE],
                }),
                sizes: Sizes {
                    padding: Some(3.5),
                    gap: Some(0.0),
                    row: Some(15.0),
                    slider: Some(81.0),
                    track: Some(5.0),
                    scroll_bar: Some(6.0),
                    wheel: Some(28.0),
                },
                colors: Colors {
                    panel: Some(Color::rgba(1, 2, 3, 4)),
                    widget: gray(0x11),
                    focus: gray(0x22),
                    pressed: gray(0x33),
                    selected: gray(0x44),
                    accent: gray(0x55),
                    text: gray(0x66),
                    title: gray(0x77),
                    dim: gray(0x88),
                    track: gray(0x99),
                    shade: Some(Color::rgba(0xaa, 0xaa, 0xaa, 0x80)),
                    accepts: gray(0xbb),
                    refuses: gray(0xcc),
                },
            }
        );
        assert_eq!(read(&value(WHOLE)).expect("a UI style"), def);
    }

    #[test]
    fn what_a_file_leaves_out_is_none() {
        let least = UiStyleDef {
            font: "a.font.kbj".to_string(),
            atlas: "a.kbj".to_string(),
            white: "w".to_string(),
            panel: None,
            button: None,
            sizes: Sizes::default(),
            colors: Colors::default(),
        };
        assert_eq!(read(&value(LEAST)).expect("a UI style"), least);
        // No colors given are none left out.
        assert_eq!(
            read(&with(LEAST, "colors", Some("{}"))).expect("a UI style"),
            least
        );
        // One size and one color: the rest are left out.
        let mut one = least.clone();
        one.sizes.row = Some(20.0);
        assert_eq!(read(&with(LEAST, "row", Some("20"))).expect("a row"), one);
        let mut one = least;
        one.colors.dim = Some(Color::rgb(1, 2, 3));
        assert_eq!(
            read(&with(LEAST, "colors", Some(r##"{ "dim": "#010203" }"##))).expect("a color"),
            one
        );
    }

    #[test]
    fn the_members_and_their_types_are_checked() {
        let wrong = |expected| ErrorKind::WrongType { expected };
        let unknown = |name: &str| ErrorKind::UnknownMember {
            name: name.to_string(),
        };
        assert_eq!(error_of(&value("[]")), (String::new(), wrong("an object")));
        for name in ["font", "atlas", "white"] {
            assert_eq!(
                error(name, None),
                (String::new(), ErrorKind::MissingMember { name })
            );
        }
        check(&[
            ("scale", "2", "", unknown("scale")),
            ("font", "1", "font", wrong("a string")),
            ("atlas", "null", "atlas", wrong("a string")),
            ("white", "[]", "white", wrong("a string")),
            ("panel", "4", "panel", wrong("an object")),
            ("button", "null", "button", wrong("an object")),
            ("padding", "\"3\"", "padding", wrong("a number")),
            ("gap", "null", "gap", wrong("a number")),
            ("row", "[14]", "row", wrong("a number")),
            ("slider", "true", "slider", wrong("a number")),
            ("track", "{}", "track", wrong("a number")),
            ("scroll_bar", "\"\"", "scroll_bar", wrong("a number")),
            ("wheel", "false", "wheel", wrong("a number")),
            ("colors", "[]", "colors", wrong("an object")),
            (
                "colors",
                r##"{ "border": "#ffffff" }"##,
                "colors",
                unknown("border"),
            ),
            (
                "colors",
                r#"{ "text": 255 }"#,
                "colors.text",
                wrong("a string"),
            ),
        ]);
    }

    #[test]
    fn a_frame_has_a_sprite_and_four_borders() {
        let frame = |border: &str| format!(r#"{{ "sprite": "p", "border": {border} }}"#);
        let missing = |name| ErrorKind::MissingMember { name };
        let wrong = |expected| ErrorKind::WrongType { expected };
        let four = ErrorKind::WrongLength { expected: 4 };
        let range = ErrorKind::OutOfRange {
            expected: "0 to 4,096",
        };
        check(&[
            (
                "panel",
                r#"{ "border": [1, 1, 1, 1] }"#,
                "panel",
                missing("sprite"),
            ),
            (
                "button",
                r#"{ "sprite": "b" }"#,
                "button",
                missing("border"),
            ),
            (
                "panel",
                r#"{ "sprite": "p", "tint": 1 }"#,
                "panel",
                ErrorKind::UnknownMember {
                    name: "tint".to_string(),
                },
            ),
            (
                "button",
                r#"{ "sprite": "", "border": [1, 1, 1, 1] }"#,
                "button.sprite",
                ErrorKind::EmptyName,
            ),
            (
                "panel",
                r#"{ "sprite": 1, "border": [1, 1, 1, 1] }"#,
                "panel.sprite",
                wrong("a string"),
            ),
            ("panel", &frame("4"), "panel.border", wrong("an array")),
            ("panel", &frame("[1, 1, 1]"), "panel.border", four.clone()),
            ("panel", &frame("[1, 1, 1, 1, 1]"), "panel.border", four),
            (
                "button",
                &frame("[1, 1, \"1\", 1]"),
                "button.border[2]",
                wrong("a number"),
            ),
            (
                "panel",
                &frame("[1, 1, 1, -1]"),
                "panel.border[3]",
                range.clone(),
            ),
            ("panel", &frame("[4097, 1, 1, 1]"), "panel.border[0]", range),
        ]);
    }

    #[test]
    fn sizes_are_kept_to_their_ranges() {
        let from_zero = |at| {
            let kind = ErrorKind::OutOfRange {
                expected: "0 to 4,096",
            };
            (at, kind)
        };
        let above_zero = |at| {
            let kind = ErrorKind::OutOfRange {
                expected: "a number above 0, up to 4,096",
            };
            (at, kind)
        };
        for (name, (at, kind), least) in [
            ("padding", from_zero("padding"), "0"),
            ("gap", from_zero("gap"), "0"),
            ("row", above_zero("row"), "0.5"),
            ("slider", above_zero("slider"), "0.5"),
            ("track", from_zero("track"), "0"),
            ("scroll_bar", from_zero("scroll_bar"), "0"),
            ("wheel", from_zero("wheel"), "0"),
        ] {
            for past in ["-0.5", "4096.5", "1e39"] {
                assert_eq!(
                    error(name, Some(past)),
                    (at.to_string(), kind.clone()),
                    "{name}: {past}"
                );
            }
            // The ends themselves are in range.
            for end in [least, "4096"] {
                assert!(read(&with(LEAST, name, Some(end))).is_ok(), "{name}: {end}");
            }
        }
        for name in ["row", "slider"] {
            // A number that rounds to 0 is 0.
            for zero in ["0", "1e-60"] {
                let (at, kind) = above_zero(name);
                assert_eq!(error(name, Some(zero)), (at.to_string(), kind), "{name}");
            }
        }
    }

    #[test]
    fn numbers_are_finite() {
        // JSON has no infinity or NaN, but KBJ can hold them.
        for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for name in ["row", "gap"] {
                let Value::Object(mut members) = value(LEAST) else {
                    panic!("an object");
                };
                members.push((name.to_string(), Value::Float(number)));
                assert_eq!(
                    error_of(&Value::Object(members)),
                    (name.to_string(), ErrorKind::NotFinite),
                    "{number}"
                );
            }
        }
    }

    #[test]
    fn paths_names_and_colors_are_checked() {
        for path in [
            "",
            "fonts/menu.fnt",
            "atlas/fonts.kbj",
            "atlas/menu.font.kbj2",
        ] {
            assert_eq!(
                error("font", Some(&format!("\"{path}\""))),
                (
                    "font".to_string(),
                    ErrorKind::BadPath {
                        expected: "a cooked font, which ends in `.font.kbj`"
                    }
                ),
                "{path}"
            );
        }
        for path in [
            "",
            "sprites",
            "atlas/fonts/menu.font.kbj",
            "atlas/fonts_0.qoi",
        ] {
            assert_eq!(
                error("atlas", Some(&format!("\"{path}\""))),
                (
                    "atlas".to_string(),
                    ErrorKind::BadPath {
                        expected: "a cooked atlas, which ends in `.kbj`, not in `.font.kbj`"
                    }
                ),
                "{path}"
            );
        }
        assert_eq!(
            error("white", Some("\"\"")),
            ("white".to_string(), ErrorKind::EmptyName)
        );
        for color in ["ffffff", "#fff", "##ffffff", "#gggggg", "#ffffff0", ""] {
            assert_eq!(
                error("colors", Some(&format!(r#"{{ "shade": "{color}" }}"#))),
                ("colors.shade".to_string(), ErrorKind::BadColor),
                "{color}"
            );
        }
    }

    #[test]
    fn any_value_in_any_member_is_read_or_refused() {
        // Each member of a whole file given each of these in turn: the
        // reader takes it or names it, and never panics.
        let values = [
            "null",
            "true",
            "-1",
            "0",
            "1e39",
            "\"\"",
            "\"#ffffff\"",
            "\".font.kbj\"",
            "[]",
            "[0, 0, 0, 0]",
            "[{}]",
            "{}",
            r#"{ "sprite": "s", "border": [] }"#,
            r#"{ "text": null }"#,
        ];
        let Value::Object(members) = value(WHOLE) else {
            panic!("an object");
        };
        assert_eq!(members.len(), 13);
        for (name, _) in members {
            for member in values {
                match read(&with(WHOLE, &name, Some(member))) {
                    Ok(_) | Err(CodecError::UiStyle { .. }) => {}
                    Err(other) => panic!("{name}: {member}: {other:?}"),
                }
            }
        }
    }

    #[test]
    fn bytes_that_are_not_kbj_are_a_kbj_error() {
        assert!(matches!(
            parse(b"not KBJ", Limits::default()),
            Err(CodecError::Kbj { .. })
        ));
    }

    #[test]
    fn errors_say_where_and_what() {
        let shown = |at: &str, kind| super::error(at, kind).to_string();
        assert_eq!(
            shown(
                "panel.border[2]",
                ErrorKind::OutOfRange {
                    expected: "0 to 4,096"
                }
            ),
            "UI style error at `panel.border[2]`: expected 0 to 4,096"
        );
        assert_eq!(
            shown("", ErrorKind::MissingMember { name: "font" }),
            "UI style error in the file: `font` is missing"
        );
        for (kind, says) in [
            (
                ErrorKind::WrongType {
                    expected: "a number",
                },
                "expected a number",
            ),
            (ErrorKind::WrongLength { expected: 4 }, "expected 4 items"),
            (ErrorKind::NotFinite, "a number is finite"),
            (ErrorKind::BadColor, "a color is `#rrggbb` or `#rrggbbaa`"),
            (ErrorKind::EmptyName, "a sprite's name is not empty"),
            (
                ErrorKind::BadPath {
                    expected: "a cooked font",
                },
                "expected the path of a cooked font",
            ),
        ] {
            assert_eq!(kind.to_string(), says);
        }
    }

    #[test]
    fn names_from_the_file_are_quoted_cut_short() {
        let long = "x".repeat(100_000);
        let short = format!("{}…", "x".repeat(64));
        let (at, kind) = error(&long, Some("1"));
        assert_eq!(
            (at.as_str(), &kind),
            ("", &ErrorKind::UnknownMember { name: long.clone() })
        );
        assert_eq!(
            kind.to_string(),
            format!("`{short}` is not a member it has")
        );
    }
}
