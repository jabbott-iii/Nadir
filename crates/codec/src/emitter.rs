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

//! The particle emitter file, `data/particles/<name>.kbj`, which the cook
//! writes from `assets/data/particles/<name>.jsonc`
//! (`docs/subsystems/assets-and-codecs.md`, "Emitter file reader"; ADR-0122):
//! how an emitter makes its particles, how they move, how they look over
//! their lives, and where they are drawn. The game reads it with [`parse`];
//! the cook checks its source with [`read`]. nadir-render's particle pools
//! run on the [`EmitterDef`] it gives.
//!
//! ```text
//! { "capacity": 400,                                  // particles alive at once, 1 to 20,000
//!   "rate": 60,                                       // optional, 0: particles a second
//!   "bursts": [{ "at": 0, "count": 30 }],             // optional: particles at once, seconds in
//!   "lifetime": [0.4, 0.8],                           // seconds, from the first to the second
//!   "speed": [40, 120],                               // world units a second
//!   "spread": [-0.5, 0.5],                            // optional, [0, 0]: radians from its direction
//!   "drag": 2,                                        // optional, 0: speed lost, a second
//!   "acceleration": [0, 30],                          // optional, [0, 0]: world units a second²
//!   "scale": [[0, 1], [1, 0]],                        // [time of life, times the frame's size]
//!   "color": [[0, "#ffd040"], [1, "#ff400000"]],      // [time of life, sRGB color]
//!   "clip": "effects/spark",                          // the atlas clip it shows
//!   "blend": "additive",                              // optional, "alpha"; or "multiply"
//!   "layer": 5 }                                      // optional, 0: 0 to 255
//! ```
//!
//! It is KBJ, read with the KBJ decoder and its limits, then checked:
//!
//! - **Members:** those above and no others; `capacity`, `lifetime`,
//!   `speed`, `scale`, `color` and `clip` are needed.
//! - **Numbers:** finite, and each fits an `f32`. `capacity` is a whole
//!   number from 1 to [`MAX_PARTICLES`]; `rate`, `drag`, the speeds and the
//!   scales are 0 or more; the lifetimes are above 0; a burst's `at` is 0
//!   or more; `layer` is a whole number from 0 to 255.
//! - **Ranges:** `lifetime`, `speed` and `spread` are two numbers, the
//!   first not above the second. Each particle takes a number between them.
//! - **Bursts:** at most [`MAX_BURSTS`], in the order of their `at`, each
//!   of a whole `count` from 1 to the capacity. `at` is kept to the
//!   millisecond, at most a day (86,400 s). An emitter has a rate above 0,
//!   a burst, or both: one with neither makes nothing.
//! - **Curves:** `scale` and `color` have 1 to [`MAX_KEYS`] keys, each a
//!   time of life from 0 to 1 and a value, each time above the one before
//!   it. A color is `#rrggbb` or `#rrggbbaa`, sRGB, as a `Color` is
//!   written in a prefab.
//! - **The clip:** a name, not empty. That an atlas has it is checked
//!   where the game loads it.
//!
//! A problem is a [`CodecError::Emitter`], which names where it is, such as
//! `bursts[1].count`.

use std::fmt;

use nadir_core::{Color, Vec2};

use crate::json::Value;
use crate::reading::quoted;
use crate::{CodecError, Limits, kbj};

/// The most particles alive at once, in every emitter's pool together
/// (ADR-0122): no emitter's `capacity` is larger.
pub const MAX_PARTICLES: u32 = 20_000;

/// The most keys a curve has.
pub const MAX_KEYS: usize = 8;

/// The most bursts an emitter has.
pub const MAX_BURSTS: usize = 32;

/// The members an emitter file has, in the order the module shows them.
const MEMBERS: [&str; 13] = [
    "capacity",
    "rate",
    "bursts",
    "lifetime",
    "speed",
    "spread",
    "drag",
    "acceleration",
    "scale",
    "color",
    "clip",
    "blend",
    "layer",
];

/// An emitter file: how an emitter makes its particles, how they move,
/// and how they look over their lives.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct EmitterDef {
    /// The most of its particles alive at once: 1 to [`MAX_PARTICLES`].
    pub capacity: u32,
    /// The particles it makes a second while it emits: 0 or more. It is
    /// kept as an `f64`, as the file gives it, so that the count it makes
    /// in a time is exact: an `f32` would hold 0.7 as 0.69999999.
    pub rate: f64,
    /// The particles it makes at once, at times after it starts, in the
    /// order of their times.
    pub bursts: Vec<Burst>,
    /// Each particle's life, in seconds: both above 0.
    pub lifetime: Span,
    /// Each particle's first speed, in world units a second: both 0 or
    /// more.
    pub speed: Span,
    /// The angle each particle flies at from the emitter's direction, in
    /// radians, clockwise on screen.
    pub spread: Span,
    /// How fast the particles slow, a second: each keeps `e^(-drag × t)` of
    /// its speed after `t` seconds, ignoring the acceleration. 0 or more.
    pub drag: f32,
    /// What every particle's velocity gains a second, in world units a
    /// second, `+y` down as the world's is.
    pub acceleration: Vec2,
    /// Each particle's size over its life, as times its frame's size: 1 to
    /// [`MAX_KEYS`] keys, each value 0 or more.
    pub scale: Vec<Key<f32>>,
    /// Each particle's color over its life, sRGB: 1 to [`MAX_KEYS`] keys.
    pub color: Vec<Key<Color>>,
    /// The atlas clip its particles show, by name: not empty.
    pub clip: String,
    /// How its particles meet what is drawn under them.
    pub blend: Blend,
    /// The layer its particles are drawn in: higher layers in front.
    pub layer: u8,
}

/// A range that each particle takes a number from: `min` up to `max`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Span {
    /// The least, not above `max`.
    pub min: f32,
    /// The most.
    pub max: f32,
}

/// Particles an emitter makes at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Burst {
    /// When, in milliseconds after the emitter starts. The file gives
    /// seconds; they are kept to the millisecond, so that a burst falls on
    /// the same frame on every machine.
    pub at_ms: u32,
    /// How many: 1 to the emitter's capacity.
    pub count: u32,
}

/// A key of a curve: a value at a time of a particle's life.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Key<T> {
    /// The time of life: 0 at its birth, 1 at its end.
    pub time: f32,
    /// The value then.
    pub value: T,
}

/// How an emitter's particles meet what is drawn under them, as
/// nadir-render's sprites do (`SpriteBlend`, ADR-0118).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    /// `"alpha"`: painted over.
    #[default]
    Alpha,
    /// `"additive"`: light added.
    Additive,
    /// `"multiply"`: darkening.
    Multiply,
}

/// What is wrong with an emitter file. See [`CodecError::Emitter`].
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
    /// A number is not finite, or too large for an `f32`.
    NotFinite,
    /// A number is out of its member's range.
    OutOfRange {
        /// The range, such as "1 to 20,000".
        expected: &'static str,
    },
    /// A range's first number is above its second.
    Reversed,
    /// A curve has no keys, or more than [`MAX_KEYS`].
    KeyCount,
    /// A key's time is not above the time of the key before it.
    KeyOrder,
    /// An emitter has more than [`MAX_BURSTS`] bursts.
    TooManyBursts,
    /// A burst comes before the burst before it.
    BurstOrder,
    /// A color is not `#rrggbb` or `#rrggbbaa`.
    BadColor,
    /// A blend mode is not `alpha`, `additive` or `multiply`.
    BadBlend,
    /// The clip's name is empty.
    EmptyClip,
    /// An emitter has a rate of 0 and no bursts, so makes nothing.
    NoParticles,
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
            Self::NotFinite => write!(f, "a number is finite, and fits an `f32`"),
            Self::OutOfRange { expected } => write!(f, "expected {expected}"),
            Self::Reversed => write!(f, "a range's first number is not above its second"),
            Self::KeyCount => write!(f, "a curve has 1 to {MAX_KEYS} keys"),
            Self::KeyOrder => write!(f, "each key's time is above the time of the key before it"),
            Self::TooManyBursts => write!(f, "an emitter has at most {MAX_BURSTS} bursts"),
            Self::BurstOrder => write!(f, "each burst's `at` is not before the burst's before it"),
            Self::BadColor => write!(f, "a color is `#rrggbb` or `#rrggbbaa`"),
            Self::BadBlend => write!(f, "a blend mode is `alpha`, `additive` or `multiply`"),
            Self::EmptyClip => write!(f, "the clip's name is not empty"),
            Self::NoParticles => write!(
                f,
                "the emitter makes no particles: give it a `rate` above 0 or a burst"
            ),
        }
    }
}

/// Reads an emitter file: KBJ, decoded within `limits`, then checked as the
/// module says.
///
/// # Errors
///
/// [`CodecError::Kbj`] if the bytes are not KBJ, and
/// [`CodecError::Emitter`], naming where, if they are not an emitter file.
pub fn parse(bytes: &[u8], limits: Limits) -> Result<EmitterDef, CodecError> {
    read(&kbj::decode(bytes, limits)?)
}

/// Reads an emitter file from its value, such as its source's JSON, and
/// checks it as the module says.
///
/// # Errors
///
/// [`CodecError::Emitter`], naming where, if the value is not an emitter
/// file.
pub fn read(value: &Value) -> Result<EmitterDef, CodecError> {
    let members = value.as_object().ok_or_else(|| {
        error(
            "",
            ErrorKind::WrongType {
                expected: "an object",
            },
        )
    })?;
    if let Some((name, _)) = members
        .iter()
        .find(|(name, _)| !MEMBERS.contains(&name.as_str()))
    {
        return Err(error("", ErrorKind::UnknownMember { name: name.clone() }));
    }
    let get = |name: &str| {
        members
            .iter()
            .find(|(member, _)| member == name)
            .map(|(_, value)| value)
    };
    let needed =
        |name: &'static str| get(name).ok_or_else(|| error("", ErrorKind::MissingMember { name }));

    let capacity = whole(
        needed("capacity")?,
        "capacity",
        1,
        MAX_PARTICLES,
        "1 to 20,000",
    )?;
    let rate = match get("rate") {
        Some(value) => rate(value)?,
        None => 0.0,
    };
    let bursts = match get("bursts") {
        Some(value) => bursts(value, capacity)?,
        None => Vec::new(),
    };
    if rate == 0.0 && bursts.is_empty() {
        return Err(error("", ErrorKind::NoParticles));
    }
    let lifetime = span(needed("lifetime")?, "lifetime", Bound::AboveZero)?;
    let speed = span(needed("speed")?, "speed", Bound::AtLeastZero)?;
    let spread = match get("spread") {
        Some(value) => span(value, "spread", Bound::Any)?,
        None => Span { min: 0.0, max: 0.0 },
    };
    let drag = match get("drag") {
        Some(value) => at_least_zero(value, "drag")?,
        None => 0.0,
    };
    let acceleration = match get("acceleration") {
        Some(value) => {
            let [x, y] = pair(value, "acceleration")?;
            Vec2::new(number(x, "acceleration[0]")?, number(y, "acceleration[1]")?)
        }
        None => Vec2::ZERO,
    };
    let scale = curve(needed("scale")?, "scale", at_least_zero)?;
    let color = curve(needed("color")?, "color", color)?;
    let clip = match needed("clip")?.as_str() {
        Some("") => return Err(error("clip", ErrorKind::EmptyClip)),
        Some(clip) => clip.to_string(),
        None => {
            return Err(error(
                "clip",
                ErrorKind::WrongType {
                    expected: "a string",
                },
            ));
        }
    };
    let blend = match get("blend") {
        Some(value) => blend(value)?,
        None => Blend::Alpha,
    };
    let layer = match get("layer") {
        // `whole` keeps it to 255, which a `u8` holds.
        Some(value) => u8::try_from(whole(value, "layer", 0, 255, "0 to 255")?).map_err(|_| {
            error(
                "layer",
                ErrorKind::OutOfRange {
                    expected: "0 to 255",
                },
            )
        })?,
        None => 0,
    };
    Ok(EmitterDef {
        capacity,
        rate,
        bursts,
        lifetime,
        speed,
        spread,
        drag,
        acceleration,
        scale,
        color,
        clip,
        blend,
        layer,
    })
}

/// The error `kind` at `at`.
fn error(at: &str, kind: ErrorKind) -> CodecError {
    CodecError::Emitter {
        at: at.to_string(),
        kind,
    }
}

/// A number, as an `f64`, finite.
fn wide(value: &Value, at: &str) -> Result<f64, CodecError> {
    let number = match *value {
        Value::Int(number) => number as f64,
        Value::Float(number) => number,
        _ => {
            return Err(error(
                at,
                ErrorKind::WrongType {
                    expected: "a number",
                },
            ));
        }
    };
    if number.is_finite() {
        Ok(number)
    } else {
        Err(error(at, ErrorKind::NotFinite))
    }
}

/// A finite number that fits an `f32`.
fn number(value: &Value, at: &str) -> Result<f32, CodecError> {
    // Past `f32::MAX`, `as` gives an infinity, which is refused.
    Some(wide(value, at)? as f32)
        .filter(|number| number.is_finite())
        .ok_or_else(|| error(at, ErrorKind::NotFinite))
}

/// The rate: a finite number of 0 or more that fits an `f32`, kept as the
/// `f64` the file gives.
fn rate(value: &Value) -> Result<f64, CodecError> {
    let rate = wide(value, "rate")?;
    number(value, "rate")?;
    if rate >= 0.0 {
        Ok(rate)
    } else {
        Err(error(
            "rate",
            ErrorKind::OutOfRange {
                expected: "0 or more",
            },
        ))
    }
}

/// A time in seconds, 0 or more, as whole milliseconds: at most a day,
/// as a burst that waits longer is a mistake. It is read as an `f64`, so
/// that a time just past a day is not rounded down to one first.
fn milliseconds(value: &Value, at: &str) -> Result<u32, CodecError> {
    let seconds = wide(value, at)?;
    if seconds < 0.0 {
        return Err(error(
            at,
            ErrorKind::OutOfRange {
                expected: "0 or more",
            },
        ));
    }
    // Below 86,400,000.5, so the cast neither saturates nor truncates.
    Some((seconds * 1000.0).round())
        .filter(|ms| *ms <= 86_400_000.0)
        .map(|ms| ms as u32)
        .ok_or_else(|| {
            error(
                at,
                ErrorKind::OutOfRange {
                    expected: "0 to 86,400 seconds",
                },
            )
        })
}

/// A finite number of 0 or more.
fn at_least_zero(value: &Value, at: &str) -> Result<f32, CodecError> {
    let number = number(value, at)?;
    if number >= 0.0 {
        Ok(number)
    } else {
        Err(error(
            at,
            ErrorKind::OutOfRange {
                expected: "0 or more",
            },
        ))
    }
}

/// A whole number from `least` to `most`, which `expected` says.
fn whole(
    value: &Value,
    at: &str,
    least: u32,
    most: u32,
    expected: &'static str,
) -> Result<u32, CodecError> {
    let number = value.as_i64().ok_or_else(|| {
        error(
            at,
            ErrorKind::WrongType {
                expected: "a whole number",
            },
        )
    })?;
    u32::try_from(number)
        .ok()
        .filter(|number| (least..=most).contains(number))
        .ok_or_else(|| error(at, ErrorKind::OutOfRange { expected }))
}

/// An array of two values.
fn pair<'v>(value: &'v Value, at: &str) -> Result<[&'v Value; 2], CodecError> {
    match value.as_array() {
        Some([first, second]) => Ok([first, second]),
        Some(_) => Err(error(at, ErrorKind::WrongLength { expected: 2 })),
        None => Err(error(
            at,
            ErrorKind::WrongType {
                expected: "an array",
            },
        )),
    }
}

/// What a range's numbers may be.
#[derive(Clone, Copy)]
enum Bound {
    /// Any finite number.
    Any,
    /// 0 or more.
    AtLeastZero,
    /// Above 0.
    AboveZero,
}

/// A range: two numbers, each within `bound`, the first not above the
/// second.
fn span(value: &Value, at: &str, bound: Bound) -> Result<Span, CodecError> {
    let [min, max] = pair(value, at)?;
    let mut ends = [0.0; 2];
    for (index, (end, value)) in ends.iter_mut().zip([min, max]).enumerate() {
        let at = format!("{at}[{index}]");
        let number = number(value, &at)?;
        let expected = match bound {
            Bound::Any => None,
            Bound::AtLeastZero => (number < 0.0).then_some("0 or more"),
            Bound::AboveZero => (number <= 0.0).then_some("a number above 0"),
        };
        if let Some(expected) = expected {
            return Err(error(&at, ErrorKind::OutOfRange { expected }));
        }
        *end = number;
    }
    let [min, max] = ends;
    if min > max {
        return Err(error(at, ErrorKind::Reversed));
    }
    Ok(Span { min, max })
}

/// The bursts of an emitter of `capacity`.
fn bursts(value: &Value, capacity: u32) -> Result<Vec<Burst>, CodecError> {
    let items = value.as_array().ok_or_else(|| {
        error(
            "bursts",
            ErrorKind::WrongType {
                expected: "an array",
            },
        )
    })?;
    if items.len() > MAX_BURSTS {
        return Err(error("bursts", ErrorKind::TooManyBursts));
    }
    let mut bursts: Vec<Burst> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let at = format!("bursts[{index}]");
        let members = item.as_object().ok_or_else(|| {
            error(
                &at,
                ErrorKind::WrongType {
                    expected: "an object",
                },
            )
        })?;
        if let Some((name, _)) = members
            .iter()
            .find(|(name, _)| name != "at" && name != "count")
        {
            return Err(error(&at, ErrorKind::UnknownMember { name: name.clone() }));
        }
        let member = |name: &'static str| {
            members
                .iter()
                .find(|(member, _)| member == name)
                .map(|(_, value)| value)
                .ok_or_else(|| error(&at, ErrorKind::MissingMember { name }))
        };
        let at_ms = milliseconds(member("at")?, &format!("{at}.at"))?;
        let count = whole(
            member("count")?,
            &format!("{at}.count"),
            1,
            capacity,
            "1 to the capacity",
        )?;
        if bursts.last().is_some_and(|last| last.at_ms > at_ms) {
            return Err(error(&format!("{at}.at"), ErrorKind::BurstOrder));
        }
        bursts.push(Burst { at_ms, count });
    }
    Ok(bursts)
}

/// A curve: 1 to [`MAX_KEYS`] keys, each `[time, value]`, its time from 0
/// to 1 and above the one before it, its value read by `read`.
fn curve<T>(
    value: &Value,
    at: &str,
    read: impl Fn(&Value, &str) -> Result<T, CodecError>,
) -> Result<Vec<Key<T>>, CodecError> {
    let items = value.as_array().ok_or_else(|| {
        error(
            at,
            ErrorKind::WrongType {
                expected: "an array",
            },
        )
    })?;
    if items.is_empty() || items.len() > MAX_KEYS {
        return Err(error(at, ErrorKind::KeyCount));
    }
    let mut keys: Vec<Key<T>> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let at = format!("{at}[{index}]");
        let [time, value] = pair(item, &at)?;
        let time_at = format!("{at}[0]");
        let time = number(time, &time_at)?;
        if !(0.0..=1.0).contains(&time) {
            return Err(error(
                &time_at,
                ErrorKind::OutOfRange {
                    expected: "a time of life from 0 to 1",
                },
            ));
        }
        if keys.last().is_some_and(|last| last.time >= time) {
            return Err(error(&time_at, ErrorKind::KeyOrder));
        }
        let value = read(value, &format!("{at}[1]"))?;
        keys.push(Key { time, value });
    }
    Ok(keys)
}

/// A color, `#rrggbb` or `#rrggbbaa`.
fn color(value: &Value, at: &str) -> Result<Color, CodecError> {
    let text = value.as_str().ok_or_else(|| {
        error(
            at,
            ErrorKind::WrongType {
                expected: "a string",
            },
        )
    })?;
    // One `#`, then the digits: `from_hex` would take a second one.
    text.strip_prefix('#')
        .filter(|digits| !digits.starts_with('#'))
        .and_then(|digits| Color::from_hex(digits).ok())
        .ok_or_else(|| error(at, ErrorKind::BadColor))
}

/// A blend mode's name.
fn blend(value: &Value) -> Result<Blend, CodecError> {
    match value.as_str() {
        Some("alpha") => Ok(Blend::Alpha),
        Some("additive") => Ok(Blend::Additive),
        Some("multiply") => Ok(Blend::Multiply),
        Some(_) => Err(error("blend", ErrorKind::BadBlend)),
        None => Err(error(
            "blend",
            ErrorKind::WrongType {
                expected: "a string",
            },
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    fn value(text: &str) -> Value {
        json::parse(text, Limits::default()).expect("the test's JSON")
    }

    /// The module's example.
    const SPARK: &str = r##"{ "capacity": 400, "rate": 60,
        "bursts": [{ "at": 0, "count": 30 }, { "at": 0.25, "count": 10 }],
        "lifetime": [0.4, 0.8], "speed": [40, 120], "spread": [-0.5, 0.5],
        "drag": 2, "acceleration": [0, 30],
        "scale": [[0, 1], [1, 0]],
        "color": [[0, "#ffd040"], [0.5, "#FF8020c0"], [1, "#ff400000"]],
        "clip": "effects/spark", "blend": "additive", "layer": 5 }"##;

    /// The least an emitter file can be: what it needs, and a rate.
    const LEAST: &str = r##"{ "capacity": 1, "rate": 0.5, "lifetime": [1, 1],
        "speed": [0, 0], "scale": [[0, 1]], "color": [[0, "#ffffff"]], "clip": "a" }"##;

    /// `LEAST` with each member `name` set to its JSON, or taken out for
    /// `None`.
    fn least_edited(changes: &[(&str, Option<&str>)]) -> Value {
        let Value::Object(mut members) = value(LEAST) else {
            panic!("an object");
        };
        for &(name, member) in changes {
            members.retain(|(key, _)| key != name);
            if let Some(member) = member {
                members.push((name.to_string(), value(member)));
            }
        }
        Value::Object(members)
    }

    /// `LEAST` with its member `name` set to the JSON `member`, or taken
    /// out for `None`.
    fn least_with(name: &str, member: Option<&str>) -> Value {
        least_edited(&[(name, member)])
    }

    /// The error of `file`, read from KBJ: where, and what.
    fn error_of(file: &Value) -> (String, ErrorKind) {
        let bytes = kbj::encode(file, Limits::default()).expect("encodable");
        match parse(&bytes, Limits::default()) {
            Err(CodecError::Emitter { at, kind }) => (at, kind),
            other => panic!("expected an emitter error, got {other:?}"),
        }
    }

    /// The error of `LEAST` with `name` set to `member`.
    fn error(name: &str, member: Option<&str>) -> (String, ErrorKind) {
        error_of(&least_with(name, member))
    }

    fn out_of_range(at: &str, expected: &'static str) -> (String, ErrorKind) {
        (at.to_string(), ErrorKind::OutOfRange { expected })
    }

    #[test]
    fn a_file_is_read_from_kbj_and_from_its_source() {
        let bytes = kbj::encode(&value(SPARK), Limits::default()).expect("encodable");
        let def = parse(&bytes, Limits::default()).expect("an emitter");
        assert_eq!(
            def,
            EmitterDef {
                capacity: 400,
                rate: 60.0,
                bursts: vec![
                    Burst {
                        at_ms: 0,
                        count: 30
                    },
                    Burst {
                        at_ms: 250,
                        count: 10
                    },
                ],
                lifetime: Span { min: 0.4, max: 0.8 },
                speed: Span {
                    min: 40.0,
                    max: 120.0
                },
                spread: Span {
                    min: -0.5,
                    max: 0.5
                },
                drag: 2.0,
                acceleration: Vec2::new(0.0, 30.0),
                scale: vec![
                    Key {
                        time: 0.0,
                        value: 1.0
                    },
                    Key {
                        time: 1.0,
                        value: 0.0
                    },
                ],
                color: vec![
                    Key {
                        time: 0.0,
                        value: Color::rgb(0xff, 0xd0, 0x40)
                    },
                    Key {
                        time: 0.5,
                        value: Color::rgba(0xff, 0x80, 0x20, 0xc0)
                    },
                    Key {
                        time: 1.0,
                        value: Color::rgba(0xff, 0x40, 0x00, 0x00)
                    },
                ],
                clip: "effects/spark".to_string(),
                blend: Blend::Additive,
                layer: 5,
            }
        );
        assert_eq!(read(&value(SPARK)).expect("an emitter"), def);
    }

    #[test]
    fn what_a_file_leaves_out_takes_its_default() {
        let def = read(&value(LEAST)).expect("an emitter");
        assert_eq!((def.capacity, def.rate), (1, 0.5));
        // The rate as the file gives it, not rounded to an `f32`.
        let def = read(&least_with("rate", Some("0.7"))).expect("an emitter");
        assert_eq!(def.rate, 0.7);
        assert_eq!(def.bursts, []);
        assert_eq!(def.spread, Span { min: 0.0, max: 0.0 });
        assert_eq!((def.drag, def.acceleration), (0.0, Vec2::ZERO));
        assert_eq!((def.blend, def.layer), (Blend::Alpha, 0));
        // A burst with no rate makes particles too.
        let def = read(&least_edited(&[
            ("rate", None),
            ("bursts", Some(r#"[{ "at": 1.5, "count": 1 }]"#)),
        ]))
        .expect("an emitter");
        assert_eq!(
            (def.rate, def.bursts),
            (
                0.0,
                vec![Burst {
                    at_ms: 1500,
                    count: 1
                }]
            )
        );
        // No bursts beside a rate is fine.
        assert!(read(&least_with("bursts", Some("[]"))).is_ok());
        // Each blend mode by its name.
        for (name, blend) in [
            ("alpha", Blend::Alpha),
            ("additive", Blend::Additive),
            ("multiply", Blend::Multiply),
        ] {
            let def = read(&least_with("blend", Some(&format!("\"{name}\"")))).expect(name);
            assert_eq!(def.blend, blend);
        }
    }

    #[test]
    fn the_members_and_their_types_are_checked() {
        assert_eq!(
            error_of(&value("[]")),
            (
                String::new(),
                ErrorKind::WrongType {
                    expected: "an object"
                }
            )
        );
        for name in ["capacity", "lifetime", "speed", "scale", "color", "clip"] {
            let Some(&name) = MEMBERS.iter().find(|member| **member == name) else {
                panic!("{name} is a member");
            };
            assert_eq!(
                error(name, None),
                (String::new(), ErrorKind::MissingMember { name })
            );
        }
        assert_eq!(
            error("trail", Some("1")),
            (
                String::new(),
                ErrorKind::UnknownMember {
                    name: "trail".to_string()
                }
            )
        );
        let wrong = |expected| ErrorKind::WrongType { expected };
        let cases = [
            ("capacity", "1.0", "capacity", wrong("a whole number")),
            ("rate", "\"6\"", "rate", wrong("a number")),
            ("lifetime", "1", "lifetime", wrong("an array")),
            (
                "speed",
                "[1, 2, 3]",
                "speed",
                ErrorKind::WrongLength { expected: 2 },
            ),
            ("spread", "[0, null]", "spread[1]", wrong("a number")),
            (
                "acceleration",
                "[0]",
                "acceleration",
                ErrorKind::WrongLength { expected: 2 },
            ),
            (
                "acceleration",
                "[0, true]",
                "acceleration[1]",
                wrong("a number"),
            ),
            ("bursts", "{}", "bursts", wrong("an array")),
            ("bursts", "[1]", "bursts[0]", wrong("an object")),
            (
                "bursts",
                r#"[{ "count": 1 }]"#,
                "bursts[0]",
                ErrorKind::MissingMember { name: "at" },
            ),
            (
                "bursts",
                r#"[{ "at": 0 }]"#,
                "bursts[0]",
                ErrorKind::MissingMember { name: "count" },
            ),
            (
                "bursts",
                r#"[{ "at": 0, "count": 1, "every": 2 }]"#,
                "bursts[0]",
                ErrorKind::UnknownMember {
                    name: "every".to_string(),
                },
            ),
            ("scale", "{}", "scale", wrong("an array")),
            (
                "scale",
                "[[0]]",
                "scale[0]",
                ErrorKind::WrongLength { expected: 2 },
            ),
            ("scale", "[0, 1]", "scale[0]", wrong("an array")),
            ("color", r#"[[0, 255]]"#, "color[0][1]", wrong("a string")),
            ("clip", "[]", "clip", wrong("a string")),
            ("blend", "1", "blend", wrong("a string")),
            ("layer", "\"top\"", "layer", wrong("a whole number")),
        ];
        for (name, member, at, kind) in cases {
            assert_eq!(
                error(name, Some(member)),
                (at.to_string(), kind),
                "{name}: {member}"
            );
        }
    }

    #[test]
    fn numbers_are_kept_to_their_ranges() {
        let cases = [
            ("capacity", "0", out_of_range("capacity", "1 to 20,000")),
            ("capacity", "20001", out_of_range("capacity", "1 to 20,000")),
            ("capacity", "-1", out_of_range("capacity", "1 to 20,000")),
            ("rate", "-0.1", out_of_range("rate", "0 or more")),
            ("drag", "-1", out_of_range("drag", "0 or more")),
            (
                "lifetime",
                "[0, 1]",
                out_of_range("lifetime[0]", "a number above 0"),
            ),
            (
                "lifetime",
                "[1, -2]",
                out_of_range("lifetime[1]", "a number above 0"),
            ),
            ("speed", "[-1, 2]", out_of_range("speed[0]", "0 or more")),
            (
                "scale",
                "[[0, 1], [1, -0.5]]",
                out_of_range("scale[1][1]", "0 or more"),
            ),
            (
                "scale",
                "[[1.5, 1]]",
                out_of_range("scale[0][0]", "a time of life from 0 to 1"),
            ),
            (
                "color",
                r##"[[-0.1, "#ffffff"]]"##,
                out_of_range("color[0][0]", "a time of life from 0 to 1"),
            ),
            ("layer", "256", out_of_range("layer", "0 to 255")),
            ("layer", "-1", out_of_range("layer", "0 to 255")),
            (
                "bursts",
                r#"[{ "at": -1, "count": 1 }]"#,
                out_of_range("bursts[0].at", "0 or more"),
            ),
            (
                "bursts",
                r#"[{ "at": 86400.001, "count": 1 }]"#,
                out_of_range("bursts[0].at", "0 to 86,400 seconds"),
            ),
            (
                "bursts",
                r#"[{ "at": 0, "count": 0 }]"#,
                out_of_range("bursts[0].count", "1 to the capacity"),
            ),
            (
                "bursts",
                r#"[{ "at": 0, "count": 2 }]"#,
                out_of_range("bursts[0].count", "1 to the capacity"),
            ),
        ];
        for (name, member, expected) in cases {
            assert_eq!(error(name, Some(member)), expected, "{name}: {member}");
        }
        // The edges themselves are in range.
        assert!(
            read(&least_edited(&[
                ("rate", Some("0")),
                ("bursts", Some(r#"[{ "at": 0, "count": 1 }]"#)),
            ]))
            .is_ok(),
            "a rate of 0 beside a burst"
        );
        for (name, member) in [
            ("capacity", "20000"),
            ("drag", "0"),
            ("speed", "[0, 0]"),
            ("layer", "255"),
            ("layer", "0"),
            ("scale", "[[0, 0], [1, 0]]"),
            ("bursts", r#"[{ "at": 86400, "count": 1 }]"#),
            ("spread", "[-1e30, 1e30]"),
            ("acceleration", "[-1e30, 1e30]"),
        ] {
            assert!(
                read(&least_with(name, Some(member))).is_ok(),
                "{name}: {member}"
            );
        }
        let def = read(&least_with("capacity", Some("20000"))).expect("the most");
        assert_eq!(def.capacity, MAX_PARTICLES);
    }

    #[test]
    fn numbers_are_finite_and_fit_an_f32() {
        // JSON has no infinity or NaN, but KBJ can hold them.
        for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e39, -1e39] {
            let Value::Object(mut members) = least_with("rate", None) else {
                panic!("an object");
            };
            members.push(("rate".to_string(), Value::Float(number)));
            assert_eq!(
                error_of(&Value::Object(members)),
                ("rate".to_string(), ErrorKind::NotFinite),
                "{number}"
            );
        }
        assert_eq!(
            error("lifetime", Some("[1, 1e39]")),
            ("lifetime[1]".to_string(), ErrorKind::NotFinite)
        );
    }

    #[test]
    fn ranges_curves_and_bursts_are_in_order() {
        assert_eq!(
            error("lifetime", Some("[2, 1]")),
            ("lifetime".to_string(), ErrorKind::Reversed)
        );
        assert_eq!(
            error("spread", Some("[0.1, -0.1]")),
            ("spread".to_string(), ErrorKind::Reversed)
        );
        assert_eq!(
            error("scale", Some("[[0, 1], [0, 2]]")),
            ("scale[1][0]".to_string(), ErrorKind::KeyOrder)
        );
        assert_eq!(
            error("color", Some(r##"[[0.5, "#000000"], [0.25, "#ffffff"]]"##)),
            ("color[1][0]".to_string(), ErrorKind::KeyOrder)
        );
        assert_eq!(
            error(
                "bursts",
                Some(r#"[{ "at": 1, "count": 1 }, { "at": 0.5, "count": 1 }]"#)
            ),
            ("bursts[1].at".to_string(), ErrorKind::BurstOrder)
        );
        // Two bursts at one time are in order.
        let def = read(&least_with(
            "bursts",
            Some(r#"[{ "at": 1, "count": 1 }, { "at": 1, "count": 1 }]"#),
        ))
        .expect("an emitter");
        assert_eq!(def.bursts.len(), 2);
    }

    #[test]
    fn curves_and_bursts_have_at_most_their_counts() {
        let keys = |count: usize| {
            let keys: Vec<String> = (0..count)
                .map(|index| format!("[{}, 1]", index as f32 / 8.0))
                .collect();
            format!("[{}]", keys.join(", "))
        };
        assert!(read(&least_with("scale", Some(&keys(MAX_KEYS)))).is_ok());
        assert_eq!(
            error("scale", Some(&keys(MAX_KEYS + 1))),
            ("scale".to_string(), ErrorKind::KeyCount)
        );
        assert_eq!(
            error("color", Some("[]")),
            ("color".to_string(), ErrorKind::KeyCount)
        );
        let bursts = |count: usize| {
            let bursts = vec![r#"{ "at": 0, "count": 1 }"#; count];
            format!("[{}]", bursts.join(", "))
        };
        assert!(read(&least_with("bursts", Some(&bursts(MAX_BURSTS)))).is_ok());
        assert_eq!(
            error("bursts", Some(&bursts(MAX_BURSTS + 1))),
            ("bursts".to_string(), ErrorKind::TooManyBursts)
        );
    }

    #[test]
    fn bursts_are_kept_to_the_millisecond() {
        let at = |seconds: &str| {
            read(&least_with(
                "bursts",
                Some(&format!(r#"[{{ "at": {seconds}, "count": 1 }}]"#)),
            ))
            .expect("an emitter")
            .bursts[0]
                .at_ms
        };
        assert_eq!(at("0"), 0);
        assert_eq!(at("0.0004"), 0);
        assert_eq!(at("0.0016"), 2);
        assert_eq!(at("1.25"), 1250);
        assert_eq!(at("86400"), 86_400_000);
    }

    #[test]
    fn colors_blends_clips_and_particles_are_checked() {
        for color in ["ffffff", "#fff", "##ffffff", "#gggggg", "#ffffff0", ""] {
            assert_eq!(
                error("color", Some(&format!(r#"[[0, "{color}"]]"#))),
                ("color[0][1]".to_string(), ErrorKind::BadColor),
                "{color}"
            );
        }
        assert_eq!(
            error("blend", Some("\"Additive\"")),
            ("blend".to_string(), ErrorKind::BadBlend)
        );
        assert_eq!(
            error("clip", Some("\"\"")),
            ("clip".to_string(), ErrorKind::EmptyClip)
        );
        assert_eq!(
            error("rate", Some("0")),
            (String::new(), ErrorKind::NoParticles)
        );
        assert_eq!(error("rate", None), (String::new(), ErrorKind::NoParticles));
        assert_eq!(
            error_of(&least_edited(&[("rate", None), ("bursts", Some("[]"))])),
            (String::new(), ErrorKind::NoParticles)
        );
    }

    #[test]
    fn any_value_in_any_member_is_read_or_refused() {
        // Each member of the module's example given each of these in turn:
        // the reader takes it or names it, and never panics.
        let values = [
            "null",
            "true",
            "-1",
            "0",
            "1e39",
            "\"\"",
            "\"#ffffff\"",
            "[]",
            "[0]",
            "[1, 0]",
            "[[0, 1]]",
            "[[2, 1]]",
            "[{}]",
            r#"[{ "at": 1e300, "count": 1 }]"#,
            "{}",
        ];
        for name in MEMBERS {
            for member in values {
                let Value::Object(mut members) = value(SPARK) else {
                    panic!("an object");
                };
                members.retain(|(key, _)| key != name);
                members.push((name.to_string(), value(member)));
                match read(&Value::Object(members)) {
                    Ok(_) | Err(CodecError::Emitter { .. }) => {}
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
        let error = CodecError::Emitter {
            at: "bursts[1].count".to_string(),
            kind: ErrorKind::OutOfRange {
                expected: "1 to the capacity",
            },
        };
        assert_eq!(
            error.to_string(),
            "emitter error at `bursts[1].count`: expected 1 to the capacity"
        );
        let error = CodecError::Emitter {
            at: String::new(),
            kind: ErrorKind::NoParticles,
        };
        assert_eq!(
            error.to_string(),
            "emitter error in the file: the emitter makes no particles: give it a `rate` above 0 or a burst"
        );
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
