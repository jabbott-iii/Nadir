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

//! A sprite's named points and shapes: the `points` and `shapes` of its
//! sidecar, laid over the slices of its Aseprite export, and written in the
//! atlas file (`docs/subsystems/assets-and-codecs.md`, "Sidecar" and "Atlas
//! file").
//!
//! An entry of a sidecar holds on the frames it names, or, if it names none,
//! on every frame that no other entry of its name does. On the frames it
//! holds on, it takes the place of a slice of its name.
//!
//! A shape is written in the sidecar, or traced from the sprite's alpha
//! (`trace.rs`), frame by frame.

use std::collections::BTreeMap;
use std::rc::Rc;

use nadir_codec::Limits;
use nadir_codec::aseprite::{Slice, SliceKey};
use nadir_codec::atlas::{MAX_POLYGON_POINTS, MAX_SHAPE_PARTS};
use nadir_codec::json::Value;
use nadir_core::Vec2;
use nadir_core::math::{OutlineError, convex_winding};

use crate::atlas::object;
use crate::table::quoted;
use crate::trace::{Fault, MAX_CORNERS, Trace};

/// The points and shapes a sidecar gives.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Places {
    points: Vec<Entry<Point>>,
    shapes: Vec<Entry<Shape>>,
}

/// An entry of a sidecar's list: a point or a shape, by name.
#[derive(Clone, Debug, PartialEq)]
struct Entry<T> {
    name: String,
    /// The first and the last frame it names, if it names any.
    frames: Option<(u32, u32)>,
    what: Rc<T>,
}

/// A point, in pixels from the pivot, and which way it points, in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    at: Vec2,
    angle: f32,
}

/// A shape: its parts, or how to trace them from each frame.
#[derive(Clone, Debug, PartialEq)]
enum Shape {
    Parts(Rc<Vec<Part>>),
    Trace {
        /// Where the sidecar asks for it, such as `shapes[1].trace`.
        at: String,
        trace: Trace,
    },
}

/// A convex part of a shape, in pixels from the pivot.
#[derive(Clone, Debug, PartialEq)]
enum Part {
    /// A box, by its center and half its size: a slice's.
    Box { at: Vec2, half: Vec2 },
    /// A circle, by its center and radius.
    Circle { at: Vec2, radius: f32 },
    /// A polygon, by its corners in order.
    Polygon(Vec<Vec2>),
}

impl Places {
    /// Reads a sidecar's `points`.
    ///
    /// ```jsonc
    /// [ { "name": "hand", "at": [4, -9] },
    ///   { "name": "hand", "at": [6, -8], "angle": 0.5, "frame": 2 } ]
    /// ```
    ///
    /// # Errors
    ///
    /// What is wrong, and where, such as `points[1].at`.
    pub(crate) fn read_points(&mut self, value: &Value) -> Result<(), String> {
        self.points = entries("points", value, |members, at| {
            only(members, at, "a point", &["name", "at", "angle", "frame"])?;
            Ok(Point {
                at: place(members, at)?,
                angle: match get(members, "angle") {
                    Some(angle) => number(angle)
                        .ok_or_else(|| format!("`{at}.angle` must be a number, in radians"))?,
                    None => 0.0,
                },
            })
        })?;
        Ok(())
    }

    /// Reads a sidecar's `shapes`.
    ///
    /// ```jsonc
    /// [ { "name": "hull", "polygon": [[-14, -8], [16, 0], [-14, 8]] },
    ///   { "name": "shield", "circle": { "at": [0, 0], "radius": 20 } },
    ///   { "name": "arch", "parts": [ { "polygon": … }, { "circle": … } ] },
    ///   { "name": "body", "trace": { "tolerance": 1, "alpha": 128 } } ]
    /// ```
    ///
    /// # Errors
    ///
    /// What is wrong, and where, such as `shapes[2].parts[0].polygon`.
    pub(crate) fn read_shapes(&mut self, value: &Value) -> Result<(), String> {
        self.shapes = entries("shapes", value, |members, at| {
            let keys = ["name", "polygon", "circle", "parts", "trace", "frame"];
            only(members, at, "a shape", &keys)?;
            let kinds = ["polygon", "circle", "parts", "trace"];
            let given = kinds.iter().filter(|kind| get(members, kind).is_some());
            let kinds = "`polygon`, `circle`, `parts` or `trace`";
            if given.count() != 1 {
                return Err(one_of(at, kinds));
            }
            if let Some(value) = get(members, "trace") {
                let at = format!("{at}.trace");
                let trace = trace(value, &at)?;
                return Ok(Shape::Trace { at, trace });
            }
            let Some(parts) = get(members, "parts") else {
                return Ok(Shape::Parts(Rc::new(vec![part(members, at, kinds)?])));
            };
            let at = format!("{at}.parts");
            let items = parts
                .as_array()
                .filter(|items| (1..=MAX_SHAPE_PARTS).contains(&items.len()))
                .ok_or_else(|| format!("`{at}` must be a list of 1 to {MAX_SHAPE_PARTS} parts"))?;
            items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let at = format!("{at}[{index}]");
                    let members = object_at(item, &at)?;
                    only(members, &at, "a part", &["polygon", "circle"])?;
                    part(members, &at, "`polygon` or `circle`")
                })
                .collect::<Result<_, _>>()
                .map(|parts| Shape::Parts(Rc::new(parts)))
        })?;
        Ok(())
    }

    /// The `points` and `shapes` of the atlas file for a sprite of
    /// `frame_count` frames, whose pivot is `pivot` in its cell's pixels:
    /// these over those of `slices`, each by name and then by frame. A list
    /// with nothing in it is `None`. `trace` gives the convex polygons of a
    /// frame's solid pixels, in the cell's pixels.
    ///
    /// # Errors
    ///
    /// Which entry names a frame that the sprite does not have, or asks for a
    /// trace that cannot be made; or that they come to more points than an
    /// atlas file may have.
    pub(crate) fn write(
        &self,
        slices: &[Slice],
        pivot: (f64, f64),
        frame_count: usize,
        trace: impl Fn(u32, Trace) -> Result<Vec<Vec<[f64; 2]>>, Fault>,
    ) -> Result<[Option<Value>; 2], String> {
        let points = resolve("points", &self.points, frame_count, |last| {
            sliced(slices, last, |key| {
                // Its pivot is from the corner of its box.
                let (x, y) = match key.pivot {
                    Some([x, y]) => (
                        f64::from(key.x) + f64::from(x),
                        f64::from(key.y) + f64::from(y),
                    ),
                    None => center(key),
                };
                Point {
                    at: Vec2::new((x - pivot.0) as f32, (y - pivot.1) as f32),
                    angle: 0.0,
                }
            })
        })?;
        let shapes = resolve("shapes", &self.shapes, frame_count, |last| {
            sliced(slices, last, |key| {
                let (x, y) = center(key);
                Shape::Parts(Rc::new(vec![Part::Box {
                    at: Vec2::new((x - pivot.0) as f32, (y - pivot.1) as f32),
                    half: Vec2::new(
                        (f64::from(key.width) / 2.0) as f32,
                        (f64::from(key.height) / 2.0) as f32,
                    ),
                }]))
            })
        })?;
        let shapes = traced(shapes, pivot, trace)?;
        Ok([
            list(
                "points",
                &points,
                |_| 1,
                |point| vec![("at", pair(point.at)), ("angle", float(point.angle))],
            )?,
            list(
                "shapes",
                &shapes,
                |parts| parts.iter().map(Part::size).sum(),
                |parts| {
                    vec![(
                        "parts",
                        Value::Array(parts.iter().map(Part::value).collect()),
                    )]
                },
            )?,
        ])
    }
}

impl Part {
    /// How many points it has: a box or a circle, its center.
    fn size(&self) -> usize {
        match self {
            Self::Box { .. } | Self::Circle { .. } => 1,
            Self::Polygon(points) => points.len(),
        }
    }

    /// It as the atlas file has it.
    fn value(&self) -> Value {
        match self {
            Self::Box { at, half } => named(
                "box",
                object(vec![("at", pair(*at)), ("half", pair(*half))]),
            ),
            Self::Circle { at, radius } => named(
                "circle",
                object(vec![("at", pair(*at)), ("radius", float(*radius))]),
            ),
            Self::Polygon(points) => named(
                "polygon",
                Value::Array(points.iter().map(|&point| pair(point)).collect()),
            ),
        }
    }
}

/// The center of a slice's box, in its canvas's pixels.
fn center(key: &SliceKey) -> (f64, f64) {
    (
        f64::from(key.x) + f64::from(key.width) / 2.0,
        f64::from(key.y) + f64::from(key.height) / 2.0,
    )
}

// Reading a sidecar.

type Members = [(String, Value)];

fn get<'v>(members: &'v Members, name: &str) -> Option<&'v Value> {
    members
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

fn object_at<'v>(value: &'v Value, at: &str) -> Result<&'v Members, String> {
    value
        .as_object()
        .ok_or_else(|| format!("`{at}` must be an object"))
}

/// Checks that each key of `members`, `what` at `at`, is one of `keys`.
fn only(members: &Members, at: &str, what: &str, keys: &[&str]) -> Result<(), String> {
    match members
        .iter()
        .find(|(key, _)| !keys.contains(&key.as_str()))
    {
        Some((key, _)) => Err(format!(
            "`{at}.{}` is not a key of {what}: `{}`",
            quoted(key),
            keys.join("`, `")
        )),
        None => Ok(()),
    }
}

fn one_of(at: &str, keys: &str) -> String {
    format!("`{at}` must have one of {keys}")
}

/// A finite number that fits an `f32`.
fn number(value: &Value) -> Option<f32> {
    value
        .as_f64()
        .map(|number| number as f32)
        .filter(|number| number.is_finite())
}

fn vec2(value: &Value) -> Option<Vec2> {
    match value.as_array() {
        Some([x, y]) => Some(Vec2::new(number(x)?, number(y)?)),
        _ => None,
    }
}

fn not_vec2(at: &str) -> String {
    format!("`{at}` must be two numbers, `[x, y]`, in pixels from the pivot")
}

/// The `at` of `members`, which it must have.
fn place(members: &Members, at: &str) -> Result<Vec2, String> {
    let at = format!("{at}.at");
    get(members, "at")
        .and_then(vec2)
        .ok_or_else(|| not_vec2(&at))
}

/// The polygon or the circle of `members`, a shape or a part at `at`, which
/// must have one of `keys`.
fn part(members: &Members, at: &str, keys: &str) -> Result<Part, String> {
    match (get(members, "polygon"), get(members, "circle")) {
        (Some(value), None) => {
            let at = format!("{at}.polygon");
            let items = value
                .as_array()
                .filter(|items| (3..=MAX_POLYGON_POINTS).contains(&items.len()))
                .ok_or_else(|| {
                    format!("`{at}` must be a list of 3 to {MAX_POLYGON_POINTS} points")
                })?;
            let points = items
                .iter()
                .enumerate()
                .map(|(index, item)| vec2(item).ok_or_else(|| not_vec2(&format!("{at}[{index}]"))))
                .collect::<Result<Vec<_>, _>>()?;
            convex_winding(&points).map_err(|error| format!("`{at}`: {error}"))?;
            Ok(Part::Polygon(points))
        }
        (None, Some(value)) => {
            let at = format!("{at}.circle");
            let members = object_at(value, &at)?;
            only(members, &at, "a circle", &["at", "radius"])?;
            Ok(Part::Circle {
                at: place(members, &at)?,
                radius: get(members, "radius")
                    .and_then(number)
                    .filter(|&radius| radius > 0.0)
                    .ok_or_else(|| format!("`{at}.radius` must be a number of more than 0"))?,
            })
        }
        _ => Err(one_of(at, keys)),
    }
}

/// How to trace a shape, from `value`, a shape's `trace` at `at`.
fn trace(value: &Value, at: &str) -> Result<Trace, String> {
    let members = object_at(value, at)?;
    only(members, at, "a trace", &["tolerance", "alpha"])?;
    let mut trace = Trace::default();
    if let Some(tolerance) = get(members, "tolerance") {
        trace.tolerance = number(tolerance)
            .filter(|&tolerance| tolerance >= 0.0)
            .ok_or_else(|| format!("`{at}.tolerance` must be a number of 0 or more, in pixels"))?;
    }
    if let Some(alpha) = get(members, "alpha") {
        trace.alpha = alpha
            .as_i64()
            .and_then(|alpha| u8::try_from(alpha).ok())
            .filter(|&alpha| alpha > 0)
            .ok_or_else(|| format!("`{at}.alpha` must be a whole number of 1 to 255"))?;
    }
    Ok(trace)
}

/// The entries of `value`, the sidecar's list `list`, each made by `read`
/// from its members and its place, such as `points[1]`.
fn entries<T>(
    list: &str,
    value: &Value,
    read: impl Fn(&Members, &str) -> Result<T, String>,
) -> Result<Vec<Entry<T>>, String> {
    let items = value
        .as_array()
        .ok_or_else(|| format!("`{list}` must be a list"))?;
    let mut entries = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let at = format!("{list}[{index}]");
        let members = object_at(item, &at)?;
        let what = read(members, &at)?;
        let name = get(members, "name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .ok_or_else(|| format!("`{at}.name` must be a string that is not empty"))?;
        let frames = match get(members, "frame") {
            Some(frame) => Some(frames(frame).ok_or_else(|| {
                format!(
                    "`{at}.frame` must be a frame, counted from 0, such as `2`, or the first and the last of several, such as `[1, 3]`"
                )
            })?),
            None => None,
        };
        entries.push(Entry {
            name: name.to_string(),
            frames,
            what: Rc::new(what),
        });
    }
    apart(list, &entries)?;
    Ok(entries)
}

/// The frame or the frames `value` names: `2`, or `[1, 3]`.
fn frames(value: &Value) -> Option<(u32, u32)> {
    let frame = |value: &Value| value.as_i64().and_then(|frame| u32::try_from(frame).ok());
    match value.as_array() {
        Some([first, last]) => {
            let (first, last) = (frame(first)?, frame(last)?);
            (first <= last).then_some((first, last))
        }
        Some(_) => None,
        None => frame(value).map(|frame| (frame, frame)),
    }
}

/// Checks that no two of `entries` give one name on one frame, and that no
/// two of one name name no frame. Found by sorting, so that the check is not
/// quadratic.
fn apart<T>(list: &str, entries: &[Entry<T>]) -> Result<(), String> {
    let mut order: Vec<usize> = (0..entries.len()).collect();
    // By name, those that name no frame first, then by frame.
    order.sort_by_key(|&index| (&entries[index].name, entries[index].frames, index));
    for pair in order.windows(2) {
        let (one, other) = (&entries[pair[0]], &entries[pair[1]]);
        if one.name != other.name {
            continue;
        }
        let (first, second) = (pair[0].min(pair[1]), pair[0].max(pair[1]));
        let name = quoted(&one.name);
        match (one.frames, other.frames) {
            (None, None) => {
                return Err(format!(
                    "`{list}[{second}]` gives `{name}` on every frame, and so does `{list}[{first}]`: give one of them a `frame`"
                ));
            }
            (Some((_, last)), Some((from, _))) if from <= last => {
                return Err(format!(
                    "`{list}[{second}]` gives `{name}` on frame {from}, and so does `{list}[{first}]`"
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

// Which holds on each frame.

/// What a name stands for on the frames `from` to `to`: shared, as other
/// spans may show the same between them.
#[derive(Clone, Debug, PartialEq)]
struct Span<T> {
    from: u32,
    to: u32,
    what: Rc<T>,
}

/// Each name's spans, in order, with none over another.
type Spans<'s, T> = BTreeMap<&'s str, Vec<Span<T>>>;

/// What each slice gives, by name: `make` of each of its keys, on the frames
/// up to `last` that the key holds on, unless it hides the slice.
fn sliced<'s, T>(slices: &'s [Slice], last: u32, make: impl Fn(&SliceKey) -> T) -> Spans<'s, T> {
    let mut spans = Spans::new();
    for slice in slices {
        for (index, key) in slice.keys.iter().enumerate() {
            // The first key holds on the frames before it too.
            let from = if index == 0 { 0 } else { key.frame };
            // The next key's frame is later, so it is 1 or more.
            let to = slice
                .keys
                .get(index + 1)
                .map_or(last, |next| last.min(next.frame.saturating_sub(1)));
            if from <= to && !key.is_hidden() {
                spans.entry(&slice.name).or_default().push(Span {
                    from,
                    to,
                    what: Rc::new(make(key)),
                });
            }
        }
    }
    spans
}

/// What each name stands for on each frame of a sprite of `frame_count`
/// frames: `entries`, over what `below` gives for the sprite's last frame.
fn resolve<'s, T>(
    list: &str,
    entries: &'s [Entry<T>],
    frame_count: usize,
    below: impl FnOnce(u32) -> Spans<'s, T>,
) -> Result<Spans<'s, T>, String> {
    let last = u32::try_from(frame_count.saturating_sub(1)).unwrap_or(u32::MAX);
    let mut spans = below(last);
    let mut named = Spans::new();
    for (index, entry) in entries.iter().enumerate() {
        match entry.frames {
            // Over the slice of its name, on every frame.
            None => {
                spans.insert(
                    &entry.name,
                    vec![Span {
                        from: 0,
                        to: last,
                        what: Rc::clone(&entry.what),
                    }],
                );
            }
            Some((from, to)) if to <= last => {
                named.entry(&entry.name).or_default().push(Span {
                    from,
                    to,
                    what: Rc::clone(&entry.what),
                });
            }
            Some((_, to)) => {
                return Err(format!(
                    "`{list}[{index}].frame` names frame {to}, and the sprite's last is {last}, counted from 0"
                ));
            }
        }
    }
    for (name, mut over) in named {
        over.sort_by_key(|span| span.from);
        let under = spans.remove(name).unwrap_or_default();
        spans.insert(name, covered(over, under));
    }
    Ok(spans)
}

/// `over`, and the parts of `under` between them: each in order, with none
/// over another, as the result is.
fn covered<T>(over: Vec<Span<T>>, under: Vec<Span<T>>) -> Vec<Span<T>> {
    let mut shown = Vec::new();
    for span in under {
        let mut show = |from: u32, to: u32| {
            shown.push(Span {
                from,
                to,
                what: Rc::clone(&span.what),
            });
        };
        // The first frame of the span that nothing over it holds on yet.
        let mut next = Some(span.from);
        let first = over.partition_point(|above| above.to < span.from);
        for above in over[first..]
            .iter()
            .take_while(|above| above.from <= span.to)
        {
            if let Some(from) = next.filter(|&from| from < above.from) {
                show(from, above.from - 1);
            }
            next = above.to.checked_add(1);
        }
        if let Some(from) = next.filter(|&from| from <= span.to) {
            show(from, span.to);
        }
    }
    shown.extend(over);
    shown.sort_by_key(|span| span.from);
    shown
}

/// The parts of each of `shapes`: those of a shape to trace, by `trace`,
/// from each frame it holds on. Frames in a row with the same parts share
/// them, and a frame with nothing to trace has no shape.
///
/// # Errors
///
/// Which trace cannot be made, on which frame, or finds nothing on any frame
/// it holds on; or that they come to more points than an atlas file may
/// have, before the ones past it are traced.
fn traced<'s>(
    shapes: Spans<'s, Shape>,
    pivot: (f64, f64),
    trace: impl Fn(u32, Trace) -> Result<Vec<Vec<[f64; 2]>>, Fault>,
) -> Result<Spans<'s, Vec<Part>>, String> {
    let most = Limits::default().max_entries;
    let mut total = 0;
    // Each trace that holds on a frame, and whether it found anything.
    let mut found: BTreeMap<String, (u8, bool)> = BTreeMap::new();
    let mut spans = Spans::new();
    for (name, shapes) in shapes {
        let mut list: Vec<Span<Vec<Part>>> = Vec::new();
        for Span { from, to, what } in shapes {
            let (at, wanted) = match &*what {
                Shape::Parts(parts) => {
                    let what = Rc::clone(parts);
                    list.push(Span { from, to, what });
                    continue;
                }
                Shape::Trace { at, trace } => (at, *trace),
            };
            let found = found.entry(at.clone()).or_insert((wanted.alpha, false));
            for frame in from..=to {
                let polygons = trace(frame, wanted).map_err(|fault| match fault {
                    Fault::TooManyParts => format!(
                        "`{at}` comes to more than {MAX_SHAPE_PARTS} convex parts on frame {frame}: raise its `tolerance`, or write the shape as `parts`"
                    ),
                    Fault::TooDetailed => format!(
                        "`{at}` finds an outline of more than {MAX_CORNERS} corners on frame {frame}: write the shape as `parts`"
                    ),
                })?;
                if polygons.is_empty() {
                    continue;
                }
                found.1 = true;
                let parts = polygons
                    .iter()
                    .map(|polygon| placed(polygon, pivot))
                    .collect::<Result<Vec<Part>, _>>()
                    .map_err(|error| {
                        format!(
                            "`{at}` cannot be placed on frame {frame} from a pivot of [{}, {}]: {error}",
                            pivot.0, pivot.1
                        )
                    })?;
                if let Some(last) = list.last_mut()
                    && last.to + 1 == frame
                    && *last.what == parts
                {
                    last.to = frame;
                    continue;
                }
                total += parts.iter().map(Part::size).sum::<usize>();
                if total > most {
                    return Err(format!(
                        "`shapes` comes to more than {most} points over the sprite's frames, at `{at}` on frame {frame}"
                    ));
                }
                list.push(Span {
                    from: frame,
                    to: frame,
                    what: Rc::new(parts),
                });
            }
        }
        if !list.is_empty() {
            spans.insert(name, list);
        }
    }
    match found.iter().find(|(_, (_, found))| !found) {
        Some((at, (alpha, _))) => Err(format!(
            "`{at}` finds no pixel of alpha {alpha} or more on any frame it holds on"
        )),
        None => Ok(spans),
    }
}

/// `polygon`, in a cell's pixels, from `pivot`.
///
/// # Errors
///
/// Why it is no convex polygon once its points are `f32`, as those of one
/// too far from the pivot may not be.
fn placed(polygon: &[[f64; 2]], pivot: (f64, f64)) -> Result<Part, OutlineError> {
    let points: Vec<Vec2> = polygon
        .iter()
        .map(|&[x, y]| Vec2::new((x - pivot.0) as f32, (y - pivot.1) as f32))
        .collect();
    convex_winding(&points)?;
    Ok(Part::Polygon(points))
}

// Writing the atlas file.

/// The atlas file's list `name` of `spans`, each with the members `write`
/// gives for what it holds: `None` if there are none.
///
/// # Errors
///
/// That what they hold comes to more than an atlas file may have, by
/// `size`, each one's count of points: a shape that many others interrupt is
/// written once for each frame between them, so a small sidecar could ask
/// for more than memory holds.
fn list<T>(
    name: &str,
    spans: &Spans<'_, T>,
    size: impl Fn(&T) -> usize,
    write: impl Fn(&T) -> Vec<(&'static str, Value)>,
) -> Result<Option<Value>, String> {
    let most = Limits::default().max_entries;
    let all = || {
        spans
            .iter()
            .flat_map(|(name, spans)| spans.iter().map(move |span| (*name, span)))
    };
    let total = all().fold(0usize, |total, (_, span)| {
        total.saturating_add(size(&span.what))
    });
    if total > most {
        return Err(format!(
            "`{name}` comes to {total} points over the sprite's frames, more than {most}"
        ));
    }
    let items: Vec<Value> = all()
        .map(|(name, span)| {
            let mut item = vec![
                ("name", Value::String(name.to_string())),
                ("from", Value::Int(i64::from(span.from))),
                ("to", Value::Int(i64::from(span.to))),
            ];
            item.extend(write(&span.what));
            object(item)
        })
        .collect();
    Ok((!items.is_empty()).then_some(Value::Array(items)))
}

fn named(name: &str, value: Value) -> Value {
    object(vec![(name, value)])
}

fn pair(at: Vec2) -> Value {
    Value::Array(vec![float(at.x), float(at.y)])
}

fn float(number: f32) -> Value {
    Value::Float(f64::from(number))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nadir_codec::{aseprite, json};

    fn value(text: &str) -> Value {
        json::parse(text, Limits::default()).expect("the test's JSON")
    }

    /// The trace of a sidecar that asks for none.
    fn untraced(_: u32, _: Trace) -> Result<Vec<Vec<[f64; 2]>>, Fault> {
        panic!("no shape asks for a trace")
    }

    /// The places of a sidecar's `points` and `shapes`, lists in JSON.
    fn places(points: &str, shapes: &str) -> Result<Places, String> {
        let mut places = Places::default();
        places.read_points(&value(points))?;
        places.read_shapes(&value(shapes))?;
        Ok(places)
    }

    /// The slices of an export of one frame, from a list in JSON.
    fn slices(text: &str) -> Vec<Slice> {
        let export = format!(
            r#"{{ "frames": [ {{ "frame": {{ "x": 0, "y": 0, "w": 1, "h": 1 }},
                   "spriteSourceSize": {{ "x": 0, "y": 0, "w": 1, "h": 1 }},
                   "sourceSize": {{ "w": 1, "h": 1 }}, "duration": 1 }} ],
                 "meta": {{ "image": "a.png", "size": {{ "w": 1, "h": 1 }}, "slices": {text} }} }}"#
        );
        aseprite::parse(&export, Limits::default())
            .expect("an export")
            .slices
    }

    /// A box's name, its first and last frame, its center and half its size.
    type NamedBox<'n> = (&'n str, [u32; 2], [f32; 2], [f32; 2]);

    /// A list of points as the atlas file has it, in JSON, from the name,
    /// the first and last frame, the place and the angle of each.
    fn points(list: &[(&str, [u32; 2], [f32; 2], f32)]) -> Option<Value> {
        let items: Vec<Value> = list
            .iter()
            .map(|(name, [from, to], [x, y], angle)| {
                value(&format!(
                    r#"{{ "name": "{name}", "from": {from}, "to": {to}, "at": [{x:?}, {y:?}], "angle": {angle:?} }}"#
                ))
            })
            .collect();
        Some(Value::Array(items))
    }

    #[test]
    fn a_sidecar_s_points_and_shapes_are_written_by_name_and_then_by_frame() {
        let places = places(
            r#"[ { "name": "muzzle", "at": [8, 0] },
                 { "name": "hand", "at": [4.5, -9], "angle": -0.5, "frame": [2, 3] },
                 { "name": "hand", "at": [1, 2], "frame": 0 } ]"#,
            r#"[ { "name": "hull", "parts": [ { "circle": { "at": [1, 0], "radius": 2.5 } },
                                              { "polygon": [[0, 0], [8, 0], [0, 8]] } ] },
                 { "name": "arc", "polygon": [[0, 0], [0, 8], [8, 0]], "frame": 1 } ]"#,
        )
        .expect("a sidecar's");
        let [written, shapes] = places
            .write(&[], (6.0, 20.0), 4, untraced)
            .expect("written");
        assert_eq!(
            written,
            points(&[
                ("hand", [0, 0], [1.0, 2.0], 0.0),
                ("hand", [2, 3], [4.5, -9.0], -0.5),
                ("muzzle", [0, 3], [8.0, 0.0], 0.0),
            ])
        );
        assert_eq!(
            shapes,
            Some(value(
                r#"[ { "name": "arc", "from": 1, "to": 1,
                       "parts": [ { "polygon": [[0.0, 0.0], [0.0, 8.0], [8.0, 0.0]] } ] },
                     { "name": "hull", "from": 0, "to": 3,
                       "parts": [ { "circle": { "at": [1.0, 0.0], "radius": 2.5 } },
                                  { "polygon": [[0.0, 0.0], [8.0, 0.0], [0.0, 8.0]] } ] } ]"#
            ))
        );
        // Nothing to write is no list at all.
        let none = Places::default().write(&[], (0.0, 0.0), 1, untraced);
        assert_eq!(none, Ok([None, None]));
    }

    #[test]
    fn an_entry_with_no_frame_holds_where_no_other_of_its_name_does() {
        let written = |list: &str, frame_count: usize| {
            let places = places(list, "[]").expect("a sidecar's");
            let [points, shapes] = places
                .write(&[], (0.0, 0.0), frame_count, untraced)
                .expect("written");
            assert_eq!(shapes, None);
            points
        };
        let some = r#"[ { "name": "a", "at": [2, 0], "frame": 2 },
                        { "name": "a", "at": [0, 0] },
                        { "name": "a", "at": [4, 0], "frame": [4, 5] },
                        { "name": "b", "at": [9, 9] } ]"#;
        let all = |to: u32| ("b", [0, to], [9.0, 9.0], 0.0);
        let at = |x: f32, frames: [u32; 2]| ("a", frames, [x, 0.0], 0.0);
        assert_eq!(
            written(some, 8),
            points(&[
                at(0.0, [0, 1]),
                at(2.0, [2, 2]),
                at(0.0, [3, 3]),
                at(4.0, [4, 5]),
                at(0.0, [6, 7]),
                all(7),
            ])
        );
        // At the end of the sheet, and at its start with the two side by
        // side.
        assert_eq!(
            written(some, 6),
            points(&[
                at(0.0, [0, 1]),
                at(2.0, [2, 2]),
                at(0.0, [3, 3]),
                at(4.0, [4, 5]),
                all(5),
            ])
        );
        let first = r#"[ { "name": "a", "at": [2, 0], "frame": [1, 2] },
                         { "name": "a", "at": [1, 0], "frame": 0 },
                         { "name": "a", "at": [0, 0] } ]"#;
        assert_eq!(
            written(first, 4),
            points(&[at(1.0, [0, 0]), at(2.0, [1, 2]), at(0.0, [3, 3])])
        );
        // Covered on every frame, it shows on none.
        assert_eq!(
            written(first, 3),
            points(&[at(1.0, [0, 0]), at(2.0, [1, 2])])
        );
    }

    #[test]
    fn a_frame_the_sprite_does_not_have_is_named() {
        let past =
            r#"[ { "name": "a", "at": [0, 0] }, { "name": "a", "at": [0, 0], "frame": [1, 3] } ]"#;
        let places = places(past, "[]").expect("a sidecar's");
        assert!(places.write(&[], (0.0, 0.0), 4, untraced).is_ok());
        assert_eq!(
            places.write(&[], (0.0, 0.0), 3, untraced),
            Err(
                "`points[1].frame` names frame 3, and the sprite's last is 2, counted from 0"
                    .to_string()
            )
        );
        let circle = r#"[ { "name": "a", "circle": { "at": [0, 0], "radius": 1 }, "frame": 1 } ]"#;
        let places = super::tests::places("[]", circle).expect("a sidecar's");
        assert_eq!(
            places.write(&[], (0.0, 0.0), 1, untraced),
            Err(
                "`shapes[0].frame` names frame 1, and the sprite's last is 0, counted from 0"
                    .to_string()
            )
        );
    }

    /// A list of boxes as the atlas file has it, from the name, the first
    /// and last frame, the center and half the size of each.
    fn boxes(list: &[NamedBox<'_>]) -> Option<Value> {
        let items: Vec<Value> = list
            .iter()
            .map(|(name, [from, to], [x, y], [w, h])| {
                value(&format!(
                    r#"{{ "name": "{name}", "from": {from}, "to": {to},
                         "parts": [ {{ "box": {{ "at": [{x:?}, {y:?}], "half": [{w:?}, {h:?}] }} }} ] }}"#
                ))
            })
            .collect();
        Some(Value::Array(items))
    }

    #[test]
    fn a_slice_is_a_box_and_a_point_from_the_sprite_s_pivot() {
        let slices = slices(
            r#"[ { "name": "hand", "keys": [ { "frame": 0, "bounds": { "x": 10, "y": 6, "w": 3, "h": 4 },
                                               "pivot": { "x": 1, "y": -2 } } ] },
                 { "name": "body", "keys": [ { "frame": 0, "bounds": { "x": -2, "y": 0, "w": 9, "h": 20 } } ] },
                 { "name": "nothing" } ]"#,
        );
        let [written, shapes] = Places::default()
            .write(&slices, (6.0, 19.5), 2, untraced)
            .expect("written");
        assert_eq!(
            written,
            points(&[
                // No pivot: the box's center.
                ("body", [0, 1], [2.5 - 6.0, 10.0 - 19.5], 0.0),
                ("hand", [0, 1], [11.0 - 6.0, 4.0 - 19.5], 0.0),
            ])
        );
        assert_eq!(
            shapes,
            boxes(&[
                ("body", [0, 1], [2.5 - 6.0, 10.0 - 19.5], [4.5, 10.0]),
                ("hand", [0, 1], [11.5 - 6.0, 8.0 - 19.5], [1.5, 2.0]),
            ])
        );
    }

    #[test]
    fn a_slice_s_key_holds_until_the_next_and_the_first_from_the_start() {
        let key = |frame: u32, x: i32, w: u32, h: u32| {
            format!(
                r#"{{ "frame": {frame}, "bounds": {{ "x": {x}, "y": 0, "w": {w}, "h": {h} }} }}"#
            )
        };
        // Moved at frame 4, hidden at 6, back at 9, and past the end at 12.
        let slices = slices(&format!(
            r#"[ {{ "name": "a", "keys": [{}, {}, {}, {}, {}] }} ]"#,
            key(2, 0, 2, 2),
            key(4, 10, 2, 2),
            key(6, 0, 0, 2),
            key(9, 20, 2, 2),
            key(12, 30, 2, 2)
        ));
        let written = |frame_count: usize| {
            let places = Places::default().write(&slices, (0.0, 0.0), frame_count, untraced);
            let [written, shapes] = places.expect("written");
            let counts = [&written, &shapes]
                .map(|list| list.as_ref().and_then(Value::as_array).map(<[Value]>::len));
            assert_eq!(counts[0], counts[1], "a point for each box");
            written
        };
        let at = |x: f32, frames: [u32; 2]| ("a", frames, [x + 1.0, 1.0], 0.0);
        assert_eq!(
            written(12),
            points(&[at(0.0, [0, 3]), at(10.0, [4, 5]), at(20.0, [9, 11])])
        );
        assert_eq!(written(9), points(&[at(0.0, [0, 3]), at(10.0, [4, 5])]));
        assert_eq!(written(1), points(&[at(0.0, [0, 0])]));
        // Hidden with no height as well as with no width.
        let flat = self::slices(&format!(
            r#"[ {{ "name": "a", "keys": [{}] }} ]"#,
            key(0, 0, 2, 0)
        ));
        let none = Places::default().write(&flat, (0.0, 0.0), 1, untraced);
        assert_eq!(none, Ok([None, None]));
    }

    #[test]
    fn a_sidecar_s_entry_takes_the_place_of_a_slice_of_its_name_on_its_frames() {
        let slices = slices(
            r#"[ { "name": "a", "keys": [ { "frame": 0, "bounds": { "x": 0, "y": 0, "w": 2, "h": 2 } },
                                          { "frame": 2, "bounds": { "x": 10, "y": 0, "w": 2, "h": 2 } } ] },
                 { "name": "b", "keys": [ { "frame": 0, "bounds": { "x": 0, "y": 0, "w": 4, "h": 4 } } ] } ]"#,
        );
        let places = places(
            r#"[ { "name": "a", "at": [5, 5], "frame": [1, 2] }, { "name": "b", "at": [6, 6] } ]"#,
            r#"[ { "name": "b", "polygon": [[0, 0], [8, 0], [0, 8]], "frame": 0 } ]"#,
        )
        .expect("a sidecar's");
        let [written, shapes] = places
            .write(&slices, (0.0, 0.0), 4, untraced)
            .expect("written");
        assert_eq!(
            written,
            points(&[
                ("a", [0, 0], [1.0, 1.0], 0.0),
                ("a", [1, 2], [5.0, 5.0], 0.0),
                ("a", [3, 3], [11.0, 1.0], 0.0),
                ("b", [0, 3], [6.0, 6.0], 0.0),
            ])
        );
        // The slices' boxes stay where the sidecar gives no shape.
        let mut expected = Vec::new();
        let kept = [
            boxes(&[
                ("a", [0, 1], [1.0, 1.0], [1.0, 1.0]),
                ("a", [2, 3], [11.0, 1.0], [1.0, 1.0]),
            ]),
            Some(value(
                r#"[ { "name": "b", "from": 0, "to": 0,
                       "parts": [ { "polygon": [[0.0, 0.0], [8.0, 0.0], [0.0, 8.0]] } ] } ]"#,
            )),
            boxes(&[("b", [1, 3], [2.0, 2.0], [2.0, 2.0])]),
        ];
        for list in kept.iter().flatten() {
            expected.extend_from_slice(list.as_array().expect("a list"));
        }
        assert_eq!(shapes, Some(Value::Array(expected)));
    }

    #[test]
    fn a_wrong_point_says_what_is_wrong_and_where() {
        for (list, error) in [
            ("{}", "`points` must be a list"),
            ("[1]", "`points[0]` must be an object"),
            (
                r#"[ { "name": "a", "at": [0, 0], "angel": 1 } ]"#,
                "`points[0].angel` is not a key of a point: `name`, `at`, `angle`, `frame`",
            ),
            (
                r#"[ { "at": [0, 0] } ]"#,
                "`points[0].name` must be a string that is not empty",
            ),
            (
                r#"[ { "name": "a", "at": [0, 0] }, { "name": "", "at": [0, 0] } ]"#,
                "`points[1].name` must be a string that is not empty",
            ),
            (
                r#"[ { "name": 1, "at": [0, 0] } ]"#,
                "`points[0].name` must be a string that is not empty",
            ),
            (
                r#"[ { "name": "a" } ]"#,
                "`points[0].at` must be two numbers, `[x, y]`, in pixels from the pivot",
            ),
            (
                r#"[ { "name": "a", "at": [0, "1"] } ]"#,
                "`points[0].at` must be two numbers, `[x, y]`, in pixels from the pivot",
            ),
            // Past what an `f32` holds.
            (
                r#"[ { "name": "a", "at": [1e39, 0] } ]"#,
                "`points[0].at` must be two numbers, `[x, y]`, in pixels from the pivot",
            ),
            (
                r#"[ { "name": "a", "at": [0, 0, 0] } ]"#,
                "`points[0].at` must be two numbers, `[x, y]`, in pixels from the pivot",
            ),
            (
                r#"[ { "name": "a", "at": [0, 0], "angle": "left" } ]"#,
                "`points[0].angle` must be a number, in radians",
            ),
            (
                r#"[ { "name": "a", "at": [0, 0] }, { "name": "b", "at": [0, 0] }, { "name": "a", "at": [1, 0] } ]"#,
                "`points[2]` gives `a` on every frame, and so does `points[0]`: give one of them a `frame`",
            ),
            (
                r#"[ { "name": "a", "at": [0, 0], "frame": [2, 5] }, { "name": "a", "at": [0, 0], "frame": [0, 2] } ]"#,
                "`points[1]` gives `a` on frame 2, and so does `points[0]`",
            ),
            (
                r#"[ { "name": "a", "at": [0, 0], "frame": 3 }, { "name": "a", "at": [0, 0], "frame": [1, 9] } ]"#,
                "`points[1]` gives `a` on frame 3, and so does `points[0]`",
            ),
        ] {
            assert_eq!(places(list, "[]"), Err(error.to_string()), "{list}");
        }
        for frame in [
            "-1",
            "1.5",
            "[1]",
            "[2, 1]",
            "[0, 1, 2]",
            "[0, -1]",
            "\"1\"",
            "4294967296",
        ] {
            let list = format!(r#"[ {{ "name": "a", "at": [0, 0], "frame": {frame} }} ]"#);
            assert_eq!(
                places(&list, "[]"),
                Err(
                    "`points[0].frame` must be a frame, counted from 0, such as `2`, or the first and the last of several, such as `[1, 3]`"
                        .to_string()
                ),
                "{frame}"
            );
        }
        // Side by side, the last of one before the first of the next.
        let beside = r#"[ { "name": "a", "at": [0, 0], "frame": [2, 3] },
                          { "name": "a", "at": [0, 0], "frame": [0, 1] },
                          { "name": "b", "at": [0, 0], "frame": [0, 3] } ]"#;
        assert!(places(beside, "[]").is_ok());
    }

    #[test]
    fn a_wrong_shape_says_what_is_wrong_and_where() {
        let circles = |count: usize| {
            let circle = r#"{ "circle": { "at": [0, 0], "radius": 1 } }"#;
            format!(
                r#"[ {{ "name": "a", "parts": [{}] }} ]"#,
                vec![circle; count].join(", ")
            )
        };
        // Points of the parabola y = x²: convex, however many.
        let polygon = |count: usize| {
            let points: Vec<String> = (0..count).map(|x| format!("[{x}, {}]", x * x)).collect();
            format!(
                r#"[ {{ "name": "a", "polygon": [{}] }} ]"#,
                points.join(", ")
            )
        };
        for list in [circles(1), circles(32), polygon(3), polygon(16)] {
            assert!(places("[]", &list).is_ok(), "{list}");
        }
        let cases = [
            ("[[]]".to_string(), "`shapes[0]` must be an object"),
            (
                r#"[ { "name": "a", "at": [0, 0] } ]"#.to_string(),
                "`shapes[0].at` is not a key of a shape: `name`, `polygon`, `circle`, `parts`, `trace`, `frame`",
            ),
            (
                r#"[ { "name": "a" } ]"#.to_string(),
                "`shapes[0]` must have one of `polygon`, `circle`, `parts` or `trace`",
            ),
            (
                r#"[ { "name": "a", "polygon": [[0, 0], [1, 0], [0, 1]], "circle": { "at": [0, 0], "radius": 1 } } ]"#
                    .to_string(),
                "`shapes[0]` must have one of `polygon`, `circle`, `parts` or `trace`",
            ),
            (
                r#"[ { "name": "a", "parts": [], "circle": { "at": [0, 0], "radius": 1 } } ]"#.to_string(),
                "`shapes[0]` must have one of `polygon`, `circle`, `parts` or `trace`",
            ),
            (
                r#"[ { "name": "a", "parts": [], "polygon": [] } ]"#.to_string(),
                "`shapes[0]` must have one of `polygon`, `circle`, `parts` or `trace`",
            ),
            (
                r#"[ { "name": "a", "trace": {}, "polygon": [[0, 0], [1, 0], [0, 1]] } ]"#.to_string(),
                "`shapes[0]` must have one of `polygon`, `circle`, `parts` or `trace`",
            ),
            (
                r#"[ { "name": "a", "trace": true } ]"#.to_string(),
                "`shapes[0].trace` must be an object",
            ),
            (
                r#"[ { "name": "a", "trace": { "tolerence": 1 } } ]"#.to_string(),
                "`shapes[0].trace.tolerence` is not a key of a trace: `tolerance`, `alpha`",
            ),
            (
                r#"[ { "name": "a", "trace": { "tolerance": -0.5 } } ]"#.to_string(),
                "`shapes[0].trace.tolerance` must be a number of 0 or more, in pixels",
            ),
            (
                r#"[ { "name": "a", "trace": { "tolerance": 1e60 } } ]"#.to_string(),
                "`shapes[0].trace.tolerance` must be a number of 0 or more, in pixels",
            ),
            (
                r#"[ { "name": "a", "trace": { "tolerance": "1" } } ]"#.to_string(),
                "`shapes[0].trace.tolerance` must be a number of 0 or more, in pixels",
            ),
            (
                r#"[ { "name": "a", "trace": { "alpha": 0 } } ]"#.to_string(),
                "`shapes[0].trace.alpha` must be a whole number of 1 to 255",
            ),
            (
                r#"[ { "name": "a", "trace": { "alpha": 256 } } ]"#.to_string(),
                "`shapes[0].trace.alpha` must be a whole number of 1 to 255",
            ),
            (
                r#"[ { "name": "a", "trace": { "alpha": 0.5 } } ]"#.to_string(),
                "`shapes[0].trace.alpha` must be a whole number of 1 to 255",
            ),
            (
                r#"[ { "name": "a", "parts": [ { "trace": {} } ] } ]"#.to_string(),
                "`shapes[0].parts[0].trace` is not a key of a part: `polygon`, `circle`",
            ),
            (
                r#"[ { "name": "a", "parts": {} } ]"#.to_string(),
                "`shapes[0].parts` must be a list of 1 to 32 parts",
            ),
            (circles(0), "`shapes[0].parts` must be a list of 1 to 32 parts"),
            (circles(33), "`shapes[0].parts` must be a list of 1 to 32 parts"),
            (
                r#"[ { "name": "a", "parts": [ { "circle": { "at": [0, 0], "radius": 1 } }, 7 ] } ]"#
                    .to_string(),
                "`shapes[0].parts[1]` must be an object",
            ),
            (
                r#"[ { "name": "a", "parts": [ { "parts": [] } ] } ]"#.to_string(),
                "`shapes[0].parts[0].parts` is not a key of a part: `polygon`, `circle`",
            ),
            (
                r#"[ { "name": "a", "parts": [ {} ] } ]"#.to_string(),
                "`shapes[0].parts[0]` must have one of `polygon` or `circle`",
            ),
            (polygon(2), "`shapes[0].polygon` must be a list of 3 to 16 points"),
            (polygon(17), "`shapes[0].polygon` must be a list of 3 to 16 points"),
            (
                r#"[ { "name": "a", "polygon": [[0, 0], [1, 0], 3] } ]"#.to_string(),
                "`shapes[0].polygon[2]` must be two numbers, `[x, y]`, in pixels from the pivot",
            ),
            (
                r#"[ { "name": "a", "parts": [ { "polygon": [[0, 0], [8, 0], [2, 2], [0, 8]] } ] } ]"#
                    .to_string(),
                "`shapes[0].parts[0].polygon`: the points are not convex: each corner must turn the same way, and the outline go round once",
            ),
            (
                r#"[ { "name": "a", "polygon": [[0, 0], [1, 1], [2, 2]] } ]"#.to_string(),
                "`shapes[0].polygon`: the points enclose no area: they are all on one line",
            ),
            (
                r#"[ { "name": "a", "circle": 4 } ]"#.to_string(),
                "`shapes[0].circle` must be an object",
            ),
            (
                r#"[ { "name": "a", "circle": { "at": [0, 0], "r": 4 } } ]"#.to_string(),
                "`shapes[0].circle.r` is not a key of a circle: `at`, `radius`",
            ),
            (
                r#"[ { "name": "a", "circle": { "radius": 4 } } ]"#.to_string(),
                "`shapes[0].circle.at` must be two numbers, `[x, y]`, in pixels from the pivot",
            ),
            (
                r#"[ { "name": "a", "circle": { "at": [0, 0] } } ]"#.to_string(),
                "`shapes[0].circle.radius` must be a number of more than 0",
            ),
            (
                r#"[ { "name": "a", "circle": { "at": [0, 0], "radius": 0 } } ]"#.to_string(),
                "`shapes[0].circle.radius` must be a number of more than 0",
            ),
            // More than 0 as written, and 0 once it is an `f32`.
            (
                r#"[ { "name": "a", "circle": { "at": [0, 0], "radius": 1e-60 } } ]"#.to_string(),
                "`shapes[0].circle.radius` must be a number of more than 0",
            ),
            (
                r#"[ { "name": "a", "circle": { "at": [0, 0], "radius": 1 } },
                     { "name": "a", "polygon": [[0, 0], [1, 0], [0, 1]] } ]"#
                    .to_string(),
                "`shapes[1]` gives `a` on every frame, and so does `shapes[0]`: give one of them a `frame`",
            ),
        ];
        for (list, error) in cases {
            assert_eq!(places("[]", &list), Err(error.to_string()), "{list}");
        }
    }

    /// A square of `side` pixels, its corner at `(x, 0)`, as a trace has it.
    fn square(x: f64, side: f64) -> Vec<Vec<[f64; 2]>> {
        let right = x + side;
        vec![vec![[x, 0.0], [right, 0.0], [right, side], [x, side]]]
    }

    #[test]
    fn a_trace_is_made_on_each_frame_it_holds_on_and_frames_alike_share_it() {
        let places = places(
            "[]",
            r#"[ { "name": "hull", "trace": {} },
                 { "name": "hull", "circle": { "at": [0, 0], "radius": 2 }, "frame": 3 },
                 { "name": "rim", "trace": { "tolerance": 0.5, "alpha": 9 }, "frame": [2, 3] } ]"#,
        )
        .expect("a sidecar");
        // Of 7 frames, 0 to 2 look alike and 5 has nothing to trace.
        let asked = std::cell::RefCell::new(Vec::new());
        let trace = |frame: u32, trace: Trace| {
            asked
                .borrow_mut()
                .push((frame, trace.tolerance, trace.alpha));
            Ok(match frame {
                0..=2 => square(1.0, 4.0),
                5 => Vec::new(),
                _ => square(2.0, 4.0),
            })
        };
        let [none, shapes] = places.write(&[], (1.0, 0.5), 7, trace).expect("written");
        assert_eq!(none, None);
        let polygon = |name: &str, [from, to]: [u32; 2], x: f32| {
            let (right, x) = (x + 4.0, x);
            format!(
                r#"{{ "name": "{name}", "from": {from}, "to": {to}, "parts": [ {{ "polygon":
                     [[{x:?}, -0.5], [{right:?}, -0.5], [{right:?}, 3.5], [{x:?}, 3.5]] }} ] }}"#
            )
        };
        let expected = [
            polygon("hull", [0, 2], 0.0),
            r#"{ "name": "hull", "from": 3, "to": 3, "parts": [ { "circle": { "at": [0.0, 0.0], "radius": 2.0 } } ] }"#
                .to_string(),
            polygon("hull", [4, 4], 1.0),
            polygon("hull", [6, 6], 1.0),
            polygon("rim", [2, 2], 0.0),
            polygon("rim", [3, 3], 1.0),
        ];
        assert_eq!(shapes, Some(value(&format!("[{}]", expected.join(", ")))));
        // Frame 3 of the hull, which the circle has, is not traced.
        let hull = [0, 1, 2, 4, 5, 6].map(|frame| (frame, 1.0, 128));
        let rim = [2, 3].map(|frame| (frame, 0.5, 9));
        assert_eq!(asked.into_inner(), [&hull[..], &rim[..]].concat());
    }

    #[test]
    fn a_trace_takes_the_place_of_a_slice_s_box_on_its_frames() {
        let slices = slices(
            r#"[ { "name": "body", "keys": [ { "frame": 0, "bounds": { "x": 0, "y": 0, "w": 2, "h": 2 } } ] } ]"#,
        );
        let places =
            places("[]", r#"[ { "name": "body", "trace": {}, "frame": 1 } ]"#).expect("a sidecar");
        let [_, shapes] = places
            .write(&slices, (0.0, 0.0), 2, |_, _| Ok(square(0.0, 3.0)))
            .expect("written");
        let mut expected = boxes(&[("body", [0, 0], [1.0, 1.0], [1.0, 1.0])]);
        if let Some(Value::Array(list)) = &mut expected {
            list.push(value(
                r#"{ "name": "body", "from": 1, "to": 1, "parts": [
                     { "polygon": [[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [0.0, 3.0]] } ] }"#,
            ));
        }
        assert_eq!(shapes, expected);
    }

    #[test]
    fn a_trace_that_cannot_be_made_says_which_and_where() {
        let places = places(
            "[]",
            r#"[ { "name": "rock", "circle": { "at": [0, 0], "radius": 2 } },
                 { "name": "hull", "trace": { "alpha": 200 } } ]"#,
        )
        .expect("a sidecar");
        let refused = |pivot, trace: &dyn Fn(u32, Trace) -> Result<Vec<Vec<[f64; 2]>>, Fault>| {
            places.write(&[], pivot, 3, trace).expect_err("refused")
        };
        let on_frame_1 = |fault| {
            move |frame, _| {
                if frame == 1 {
                    Err(fault)
                } else {
                    Ok(square(0.0, 1.0))
                }
            }
        };
        assert_eq!(
            refused((0.0, 0.0), &on_frame_1(Fault::TooManyParts)),
            "`shapes[1].trace` comes to more than 32 convex parts on frame 1: raise its `tolerance`, or write the shape as `parts`"
        );
        assert_eq!(
            refused((0.0, 0.0), &on_frame_1(Fault::TooDetailed)),
            "`shapes[1].trace` finds an outline of more than 65536 corners on frame 1: write the shape as `parts`"
        );
        assert_eq!(
            refused((0.0, 0.0), &|_, _| Ok(Vec::new())),
            "`shapes[1].trace` finds no pixel of alpha 200 or more on any frame it holds on"
        );
        // One frame with something is enough.
        let once = |frame, _: Trace| {
            Ok(if frame == 2 {
                square(0.0, 1.0)
            } else {
                Vec::new()
            })
        };
        assert!(places.write(&[], (0.0, 0.0), 3, once).is_ok());
        // So far away, an `f32` holds one place for both of its sides.
        assert_eq!(
            refused((1e9, 0.0), &|_, _| Ok(square(0.0, 1.0))),
            "`shapes[1].trace` cannot be placed on frame 0 from a pivot of [1000000000, 0]: the points enclose no area: they are all on one line"
        );
    }

    #[test]
    fn a_trace_no_frame_is_left_for_is_not_an_error() {
        let places = places(
            "[]",
            r#"[ { "name": "hull", "trace": {} },
                 { "name": "hull", "circle": { "at": [0, 0], "radius": 2 }, "frame": [0, 1] } ]"#,
        )
        .expect("a sidecar");
        assert!(places.write(&[], (0.0, 0.0), 2, untraced).is_ok());
    }

    #[test]
    fn traces_stop_once_they_pass_what_an_atlas_file_may_have() {
        let most = Limits::default().max_entries;
        let places = places("[]", r#"[ { "name": "hull", "trace": {} } ]"#).expect("a sidecar");
        // No two frames in a row alike, of 4 points each.
        let calls = std::cell::Cell::new(0);
        let trace = |frame: u32, _: Trace| {
            calls.set(calls.get() + 1);
            Ok(square(0.0, f64::from(1 + frame % 2)))
        };
        let frames = most / 4;
        assert!(places.write(&[], (0.0, 0.0), frames, trace).is_ok());
        calls.set(0);
        assert_eq!(
            places.write(&[], (0.0, 0.0), frames + 9, trace),
            Err(format!(
                "`shapes` comes to more than {most} points over the sprite's frames, at `shapes[0].trace` on frame {frames}"
            ))
        );
        assert_eq!(calls.get(), frames + 1);
    }

    #[test]
    fn a_long_name_is_quoted_cut_short() {
        let long = "k".repeat(100_000);
        let list = format!(r#"[ {{ "name": "a", "at": [0, 0], "{long}": 1 }} ]"#);
        let error = places(&list, "[]").expect_err("an unknown key");
        assert!(error.len() < 200, "{} bytes", error.len());
        let twice = format!(
            r#"[ {{ "name": "{long}", "at": [0, 0] }}, {{ "name": "{long}", "at": [0, 0] }} ]"#
        );
        let error = places(&twice, "[]").expect_err("a name twice");
        assert!(error.len() < 200, "{} bytes", error.len());
    }

    #[test]
    fn a_shape_interrupted_on_many_frames_is_refused_before_it_is_written() {
        // 32 parts of 16 points on every frame but the odd ones, which a
        // circle takes: 512 points and 1, `count` times.
        let points: Vec<String> = (0..16).map(|x| format!("[{x}, {}]", x * x)).collect();
        let part = format!(r#"{{ "polygon": [{}] }}"#, points.join(", "));
        let shapes = |count: usize| {
            let circles: Vec<String> = (0..count)
                .map(|index| {
                    format!(
                        r#"{{ "name": "a", "circle": {{ "at": [0, 0], "radius": 1 }}, "frame": {} }}"#,
                        2 * index + 1
                    )
                })
                .collect();
            let shape = format!(
                r#"{{ "name": "a", "parts": [{}] }}"#,
                vec![part.as_str(); 32].join(", ")
            );
            let places = places("[]", &format!("[{shape}, {}]", circles.join(", ")));
            places
                .expect("a sidecar's")
                .write(&[], (0.0, 0.0), 2 * count, untraced)
        };
        // 1949 × 513 is 999,837, and 1950 × 513 is 1,000,350.
        let [_, written] = shapes(1949).expect("a million points at most");
        let written = written.expect("shapes");
        assert_eq!(written.as_array().map(<[Value]>::len), Some(2 * 1949));
        assert_eq!(
            shapes(1950),
            Err(
                "`shapes` comes to 1000350 points over the sprite's frames, more than 1000000"
                    .to_string()
            )
        );
    }
}
