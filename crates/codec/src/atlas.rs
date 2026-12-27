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

//! The atlas file, `atlas/<group>.kbj`, version 3: where the cook packed
//! each sprite's frames, the clips an Aseprite export's tags make of them,
//! and the named points and shapes of its sidecar and its slices
//! (`docs/subsystems/assets-and-codecs.md`, "Atlas file"). The cook writes
//! it; the game's atlas asset reads it with [`parse`].
//!
//! ```text
//! { "version": 3,
//!   "pages": [ { "path": "atlas/sprites_0.qoi", "w": 128, "h": 128 } ],
//!   "sprites": [
//!     { "name": "sprites/person",
//!       "frames": [ { "page": 0, "x": 33, "y": 85, "w": 10, "h": 20,
//!                     "ox": 1, "oy": 0, "sw": 12, "sh": 20 } ],
//!       "pivot": [6.0, 20.0],
//!       "clips": [ { "name": "walk", "loop": true,
//!                    "frames": [[1, 100], [2, 100]] } ],
//!       "points": [ { "name": "hand", "from": 0, "to": 0,
//!                     "at": [4.0, -9.0], "angle": 0.0 } ],
//!       "shapes": [ { "name": "body", "from": 0, "to": 0,
//!                     "parts": [ { "circle": { "at": [0.0, -6.0], "radius": 5.0 } } ] } ] },
//!     { "name": "sprites/tiles",
//!       "frames": [ { "page": 1, "x": 0, "y": 0, "w": 128, "h": 64,
//!                     "ox": 0, "oy": 0, "sw": 128, "sh": 64 } ],
//!       "tiles": [16, 16] } ] }
//! ```
//!
//! It is KBJ, read with the KBJ decoder and its limits, then checked:
//!
//! - **Members:** each object has the members above and no others, but
//!   `clips`, `points` and `shapes`, which a sprite may leave out; and the
//!   version is 3: any other, 1 and 2 included, is not supported.
//! - **Pages:** one at least, each with a path and a size of 1 to 4096 on
//!   each side.
//! - **Sprites:** each with a name, and the names in byte order with no two
//!   the same, as the cook writes them; each with one frame at least, and
//!   either a pivot of two finite numbers or a tile size of two whole
//!   numbers of 1 or more, not both.
//! - **Frames:** whole numbers that fit 32 bits. A frame lies on a page that
//!   exists, inside it, and inside its untrimmed cell of `sw` × `sh`, which
//!   is 1 × 1 at least. An empty frame, of width and height 0, is on page 0
//!   at (0, 0) with no offset; a frame of one side 0 is not one.
//! - **Tile sets:** one frame, which is the whole of its page, untrimmed,
//!   and a whole number of tiles across and down.
//! - **Clips:** only a sprite with a pivot has them, one at least if it has
//!   `clips`; each with a name that is not empty and has no `/`, the names
//!   in byte order with no two the same; `loop` true or false; one frame at
//!   least, each a frame of the sprite and a time of 1 ms or more that fits
//!   32 bits.
//! - **Points and shapes:** only of a sprite with a pivot, and one at least
//!   where the list is there. Each has a name that is not empty, and holds on
//!   the frames `from` to `to` of the sprite. They are in order, by name in
//!   byte order, then by frame, with no frame that two of one name hold on.
//!   Their places are pixels from the pivot, finite numbers that fit an
//!   `f32`; +Y is down.
//! - **A shape's parts:** 1 to [`MAX_SHAPE_PARTS`], each one of a `box`
//!   (`at`, its center, and `half`, half its width and height, both more
//!   than 0), a `circle` (`at`, its center, and a `radius` of more than 0),
//!   and a `polygon`: 3 to [`MAX_POLYGON_POINTS`] points, the corners of a
//!   convex outline, either way round
//!   ([`convex_winding`]).
//!
//! A problem is a [`CodecError::Atlas`], which names where it is, such as
//! `sprites[2].frames[0].w`.

use std::fmt;

use nadir_core::Vec2;
use nadir_core::math::{OutlineError, convex_winding};

use crate::json::Value;
use crate::reading::{list_for, quoted};
use crate::{CodecError, Limits, kbj};

/// The version of the atlas file that [`parse`] reads: 3, which added points
/// and shapes. Files of versions 1 and 2 are not supported: cook them again.
pub const VERSION: i64 = 3;

/// The largest side of a page, in pixels.
pub const MAX_PAGE_SIDE: u32 = 4096;

/// The most parts of a shape: as many as an entity's hull holds
/// (ADR-0117).
pub const MAX_SHAPE_PARTS: usize = 32;

/// The most points of a polygon: as many as a collider's has (ADR-0115).
pub const MAX_POLYGON_POINTS: usize = 16;

/// An atlas file: its pages and its sprites.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct AtlasFile {
    /// The pages: the packed pages, then the tile sets'.
    pub pages: Vec<Page>,
    /// The sprites, in byte order of their names.
    pub sprites: Vec<SpriteEntry>,
}

/// A page of an atlas: a QOI texture of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Page {
    /// Its path among the cooked files, such as `atlas/sprites_0.qoi`.
    pub path: String,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
}

/// A sprite of an atlas: an image, or a sheet of frames.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SpriteEntry {
    /// Its name: the image's path without `.png`, such as `sprites/person`.
    pub name: String,
    /// Its frames, in the sheet's order.
    pub frames: Vec<Frame>,
    /// A sprite's pivot, or a tile set's tile size.
    pub kind: SpriteKind,
    /// Its clips, in byte order of their names: none for a tile set, or for
    /// a sprite that is not an Aseprite export with tags.
    pub clips: Vec<ClipEntry>,
    /// Its named points, in byte order of their names, then by frame: none
    /// for a tile set.
    pub points: Vec<PointEntry>,
    /// Its named shapes, in byte order of their names, then by frame: none
    /// for a tile set.
    pub shapes: Vec<ShapeEntry>,
}

/// A named point of a sprite, on some of its frames, such as where a hand
/// holds something.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PointEntry {
    /// Its name: not empty. Another point of the sprite may have it, on
    /// other frames.
    pub name: String,
    /// The first frame it is on.
    pub from: u32,
    /// The last frame it is on.
    pub to: u32,
    /// Where it is, in pixels from the sprite's pivot, +Y down.
    pub at: [f32; 2],
    /// Which way it points, in radians, clockwise on screen from +X.
    pub angle: f32,
}

/// A named shape of a sprite, on some of its frames, such as what it is hit
/// by.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ShapeEntry {
    /// Its name: not empty. Another shape of the sprite may have it, on
    /// other frames.
    pub name: String,
    /// The first frame it is on.
    pub from: u32,
    /// The last frame it is on.
    pub to: u32,
    /// The convex parts it is made of: 1 to [`MAX_SHAPE_PARTS`].
    pub parts: Vec<PartEntry>,
}

/// A convex part of a shape, in pixels from the sprite's pivot, +Y down. A
/// kind it gains is a new version of the file, which whatever reads one has
/// to take, so a `match` on it needs no `_`.
#[derive(Clone, Debug, PartialEq)]
pub enum PartEntry {
    /// A box, its sides along the axes.
    Box {
        /// Its center.
        at: [f32; 2],
        /// Half its width and height: each more than 0.
        half: [f32; 2],
    },
    /// A circle.
    Circle {
        /// Its center.
        at: [f32; 2],
        /// Its radius: more than 0.
        radius: f32,
    },
    /// A convex polygon: its corners in order, either way round, 3 to
    /// [`MAX_POLYGON_POINTS`] of them.
    Polygon(Vec<[f32; 2]>),
}

/// A clip of a sprite: its frames, one after another, looping or once.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClipEntry {
    /// Its name within its sprite, such as `walk`: not empty, with no `/`.
    pub name: String,
    /// Whether it starts again at its end, or stops on its last frame.
    pub looping: bool,
    /// What it shows, in order: one at least.
    pub frames: Vec<ClipFrameEntry>,
}

/// One step of a clip: a frame of its sprite, shown for a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClipFrameEntry {
    /// The frame, an index into the sprite's frames.
    pub frame: u32,
    /// How long it shows, in milliseconds: 1 or more.
    pub millis: u32,
}

/// What a sprite is.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum SpriteKind {
    /// A sprite, with its pivot in its untrimmed frame's pixels, from
    /// (0, 0) at the top-left corner.
    Pivot([f32; 2]),
    /// A tile set, with the width and height of a tile in pixels.
    Tiles([u32; 2]),
}

/// Where a frame is on its page, and where it was in its untrimmed cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Frame {
    /// Its page, from 0.
    pub page: u32,
    /// Its left edge on the page, in pixels.
    pub x: u32,
    /// Its top edge on the page.
    pub y: u32,
    /// Its width once trimmed: 0 for an empty frame.
    pub width: u32,
    /// Its height once trimmed: 0 for an empty frame.
    pub height: u32,
    /// How far its left edge is from its untrimmed cell's.
    pub offset_x: u32,
    /// How far its top edge is from its untrimmed cell's.
    pub offset_y: u32,
    /// The untrimmed cell's width.
    pub source_width: u32,
    /// The untrimmed cell's height.
    pub source_height: u32,
}

impl Frame {
    /// Whether it has no pixels: the cook trimmed it to nothing.
    pub fn is_empty(&self) -> bool {
        self.width == 0 && self.height == 0
    }
}

/// What is wrong with an atlas file. See [`CodecError::Atlas`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The version is not 3.
    Version {
        /// The version the file gives.
        found: i64,
    },
    /// A value is not of the type its member needs.
    WrongType {
        /// What it should be: "an object", "a whole number" and so on.
        expected: &'static str,
    },
    /// An object lacks a member.
    MissingMember {
        /// The member.
        name: &'static str,
    },
    /// An object has a member the format does not have.
    UnknownMember {
        /// The member, whole; the error's text quotes its first 64
        /// characters.
        name: String,
    },
    /// A whole number is outside its member's range.
    OutOfRange {
        /// The smallest it may be.
        min: u32,
        /// The largest it may be.
        max: u32,
    },
    /// A number is not finite, or too large for an `f32`.
    NotFinite,
    /// A list does not have the number of items it needs.
    WrongLength {
        /// How many it needs.
        expected: usize,
    },
    /// A list has too few items, or too many.
    BadCount {
        /// The fewest it may have.
        min: usize,
        /// The most it may have.
        max: usize,
    },
    /// The file has no page, a sprite no frame, or a sprite's clips, points
    /// or shapes or a clip's frames are an empty list.
    Empty,
    /// A name or path is empty.
    EmptyString,
    /// A sprite's or a clip's name does not come after the one before it in
    /// byte order.
    NotSorted,
    /// A frame's page does not exist.
    NoSuchPage {
        /// The page.
        page: u32,
    },
    /// A frame runs off its page.
    OffPage,
    /// A frame does not lie inside its untrimmed cell.
    OutsideCell,
    /// An empty frame is not on page 0 at (0, 0) with no offset, or a frame
    /// has one side of 0.
    BadEmptyFrame,
    /// A sprite has both a pivot and a tile size, or neither.
    PivotOrTiles,
    /// A tile set does not have one frame that is the whole of its page, in
    /// whole tiles.
    BadTileSet,
    /// A clip shows a frame its sprite does not have.
    NoSuchFrame {
        /// The frame.
        frame: u32,
    },
    /// A tile set has clips.
    ClipsOfTileSet,
    /// A clip's name has a `/`, which would make its full name
    /// (`sprites/person/walk`) another sprite's.
    BadClipName,
    /// A tile set has points or shapes.
    PlacesOfTileSet,
    /// A point's or a shape's `from` is after its `to`, or its `to` is not a
    /// frame of the sprite.
    BadFrameRange,
    /// A point or a shape does not come after the one before it: by name in
    /// byte order, then by frame, with no frame that both hold on.
    NotInOrder,
    /// A part of a shape is not one of a box, a circle and a polygon.
    NotOnePart,
    /// A length is 0 or less.
    NotPositive,
    /// A polygon's points are not the corners of a convex outline.
    BadOutline(OutlineError),
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Version { found } => write!(
                f,
                "version {found} is not supported: this build reads version {VERSION}"
            ),
            Self::WrongType { expected } => write!(f, "expected {expected}"),
            Self::MissingMember { name } => write!(f, "`{name}` is missing"),
            Self::UnknownMember { name } => {
                write!(f, "`{}` is not a member it has", quoted(name))
            }
            Self::OutOfRange { min, max } => write!(f, "must be from {min} to {max}"),
            Self::NotFinite => write!(f, "must be a finite number that fits 32 bits"),
            Self::WrongLength { expected } => write!(f, "must have {expected} items"),
            Self::BadCount { min, max } => write!(f, "must have from {min} to {max} items"),
            Self::Empty => write!(f, "must not be empty"),
            Self::EmptyString => write!(f, "must not be an empty string"),
            Self::NotSorted => write!(
                f,
                "must come after the one before it in byte order, with no two the same"
            ),
            Self::NoSuchPage { page } => write!(f, "page {page} does not exist"),
            Self::OffPage => write!(f, "the frame runs off its page"),
            Self::OutsideCell => write!(f, "the frame does not lie inside its untrimmed cell"),
            Self::BadEmptyFrame => write!(
                f,
                "an empty frame is 0 × 0 on page 0 at (0, 0) with no offset; no frame is 0 on one side only"
            ),
            Self::PivotOrTiles => write!(f, "a sprite has a `pivot` or `tiles`, one of them"),
            Self::BadTileSet => write!(
                f,
                "a tile set has one frame, the whole of its page, untrimmed, in whole tiles"
            ),
            Self::NoSuchFrame { frame } => write!(f, "the sprite has no frame {frame}"),
            Self::ClipsOfTileSet => write!(f, "a tile set has no clips"),
            Self::BadClipName => write!(f, "a clip's name has no `/`"),
            Self::PlacesOfTileSet => write!(f, "a tile set has no points or shapes"),
            Self::BadFrameRange => write!(
                f,
                "`from` must be at most `to`, and `to` a frame of the sprite"
            ),
            Self::NotInOrder => write!(
                f,
                "must come after the one before it, by name in byte order and then by frame, with no frame that both are on"
            ),
            Self::NotOnePart => write!(
                f,
                "a part has a `box`, a `circle` or a `polygon`, one of them"
            ),
            Self::NotPositive => write!(f, "must be more than 0"),
            Self::BadOutline(error) => write!(f, "{error}"),
        }
    }
}

/// Reads an atlas file: KBJ, decoded within `limits`, then checked as the
/// module says.
///
/// # Errors
///
/// [`CodecError::Kbj`] if the bytes are not KBJ, and
/// [`CodecError::Atlas`], naming where, if they are not an atlas file of
/// version 3.
pub fn parse(bytes: &[u8], limits: Limits) -> Result<AtlasFile, CodecError> {
    read(&kbj::decode(bytes, limits)?)
}

/// Where a value is in the file, for errors: made into text only for one.
#[derive(Clone, Copy)]
enum At<'a> {
    Root,
    Member(&'a At<'a>, &'static str),
    Item(&'a At<'a>, usize),
}

impl At<'_> {
    fn error(&self, kind: ErrorKind) -> CodecError {
        CodecError::Atlas {
            at: self.to_string(),
            kind,
        }
    }
}

impl fmt::Display for At<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Root => Ok(()),
            Self::Member(At::Root, name) => write!(f, "{name}"),
            Self::Member(parent, name) => write!(f, "{parent}.{name}"),
            Self::Item(parent, index) => write!(f, "{parent}[{index}]"),
        }
    }
}

/// An object's members, checked against those it may have.
struct Members<'v> {
    members: &'v [(String, Value)],
}

impl<'v> Members<'v> {
    fn of(value: &'v Value, at: &At<'_>, allowed: &[&'static str]) -> Result<Self, CodecError> {
        let members = value.as_object().ok_or_else(|| {
            at.error(ErrorKind::WrongType {
                expected: "an object",
            })
        })?;
        if let Some((name, _)) = members
            .iter()
            .find(|(name, _)| !allowed.contains(&name.as_str()))
        {
            return Err(at.error(ErrorKind::UnknownMember { name: name.clone() }));
        }
        Ok(Self { members })
    }

    fn get(&self, name: &str) -> Option<&'v Value> {
        self.members
            .iter()
            .find(|(member, _)| member == name)
            .map(|(_, value)| value)
    }

    fn require(&self, name: &'static str, at: &At<'_>) -> Result<&'v Value, CodecError> {
        self.get(name)
            .ok_or_else(|| at.error(ErrorKind::MissingMember { name }))
    }
}

fn array<'v>(value: &'v Value, at: &At<'_>) -> Result<&'v [Value], CodecError> {
    value
        .as_array()
        .ok_or_else(|| at.error(ErrorKind::WrongType { expected: "a list" }))
}

fn string(value: &Value, at: &At<'_>) -> Result<String, CodecError> {
    match value.as_str() {
        Some("") => Err(at.error(ErrorKind::EmptyString)),
        Some(text) => Ok(text.to_string()),
        None => Err(at.error(ErrorKind::WrongType {
            expected: "a string",
        })),
    }
}

/// A whole number from `min` to `max`.
fn whole(value: &Value, at: &At<'_>, min: u32, max: u32) -> Result<u32, CodecError> {
    let Value::Int(number) = value else {
        return Err(at.error(ErrorKind::WrongType {
            expected: "a whole number",
        }));
    };
    u32::try_from(*number)
        .ok()
        .filter(|number| (min..=max).contains(number))
        .ok_or_else(|| at.error(ErrorKind::OutOfRange { min, max }))
}

/// A list of exactly two items.
fn pair<'v>(value: &'v Value, at: &At<'_>) -> Result<[&'v Value; 2], CodecError> {
    match array(value, at)? {
        [first, second] => Ok([first, second]),
        _ => Err(at.error(ErrorKind::WrongLength { expected: 2 })),
    }
}

/// Two finite numbers that fit an `f32` each.
fn floats(value: &Value, at: &At<'_>) -> Result<[f32; 2], CodecError> {
    let [x, y] = pair(value, at)?;
    Ok([float(x, &At::Item(at, 0))?, float(y, &At::Item(at, 1))?])
}

/// A finite number of more than 0, once it is an `f32`.
fn length(value: &Value, at: &At<'_>) -> Result<f32, CodecError> {
    let number = float(value, at)?;
    if number <= 0.0 {
        return Err(at.error(ErrorKind::NotPositive));
    }
    Ok(number)
}

/// A finite number that fits an `f32`.
fn float(value: &Value, at: &At<'_>) -> Result<f32, CodecError> {
    let number = match value {
        Value::Int(number) => *number as f64,
        Value::Float(number) => *number,
        _ => {
            return Err(at.error(ErrorKind::WrongType {
                expected: "a number",
            }));
        }
    };
    Some(number as f32)
        .filter(|number| number.is_finite())
        .ok_or_else(|| at.error(ErrorKind::NotFinite))
}

fn read(value: &Value) -> Result<AtlasFile, CodecError> {
    let root = At::Root;
    // The version first: a later one may have members this one lacks, and
    // is not supported, rather than wrong.
    let at = At::Member(&root, "version");
    let version = value
        .as_object()
        .and_then(|members| members.iter().find(|(name, _)| name == "version"));
    match version.map(|(_, version)| version) {
        Some(Value::Int(VERSION)) => {}
        Some(Value::Int(found)) => return Err(at.error(ErrorKind::Version { found: *found })),
        Some(_) => {
            return Err(at.error(ErrorKind::WrongType {
                expected: "a whole number",
            }));
        }
        // Not an object, or no version: said below.
        None => {}
    }
    let top = Members::of(value, &root, &["version", "pages", "sprites"])?;
    top.require("version", &root)?;

    let at = At::Member(&root, "pages");
    let items = array(top.require("pages", &root)?, &at)?;
    if items.is_empty() {
        return Err(at.error(ErrorKind::Empty));
    }
    let mut pages = list_for(items.len());
    for (index, item) in items.iter().enumerate() {
        pages.push(page(item, &At::Item(&at, index))?);
    }

    let at = At::Member(&root, "sprites");
    let items = array(top.require("sprites", &root)?, &at)?;
    let mut sprites: Vec<SpriteEntry> = list_for(items.len());
    for (index, item) in items.iter().enumerate() {
        let at = At::Item(&at, index);
        let sprite = sprite(item, &at, &pages)?;
        if let Some(before) = sprites.last()
            && before.name.as_bytes() >= sprite.name.as_bytes()
        {
            return Err(At::Member(&at, "name").error(ErrorKind::NotSorted));
        }
        sprites.push(sprite);
    }
    Ok(AtlasFile { pages, sprites })
}

fn page(value: &Value, at: &At<'_>) -> Result<Page, CodecError> {
    let members = Members::of(value, at, &["path", "w", "h"])?;
    let field = |name| {
        members
            .require(name, at)
            .map(|value| (value, At::Member(at, name)))
    };
    let (path, path_at) = field("path")?;
    let (w, w_at) = field("w")?;
    let (h, h_at) = field("h")?;
    Ok(Page {
        path: string(path, &path_at)?,
        width: whole(w, &w_at, 1, MAX_PAGE_SIDE)?,
        height: whole(h, &h_at, 1, MAX_PAGE_SIDE)?,
    })
}

fn sprite(value: &Value, at: &At<'_>, pages: &[Page]) -> Result<SpriteEntry, CodecError> {
    let members = Members::of(
        value,
        at,
        &[
            "name", "frames", "pivot", "tiles", "clips", "points", "shapes",
        ],
    )?;
    let name = string(members.require("name", at)?, &At::Member(at, "name"))?;

    let frames_at = At::Member(at, "frames");
    let items = array(members.require("frames", at)?, &frames_at)?;
    if items.is_empty() {
        return Err(frames_at.error(ErrorKind::Empty));
    }
    let mut frames = list_for(items.len());
    for (index, item) in items.iter().enumerate() {
        frames.push(frame(item, &At::Item(&frames_at, index), pages)?);
    }

    let kind = match (members.get("pivot"), members.get("tiles")) {
        (Some(pivot), None) => SpriteKind::Pivot(floats(pivot, &At::Member(at, "pivot"))?),
        (None, Some(tiles)) => {
            let at = At::Member(at, "tiles");
            let [w, h] = pair(tiles, &at)?;
            let tile = [
                whole(w, &At::Item(&at, 0), 1, MAX_PAGE_SIDE)?,
                whole(h, &At::Item(&at, 1), 1, MAX_PAGE_SIDE)?,
            ];
            check_tile_set(&frames, pages, tile, &at)?;
            SpriteKind::Tiles(tile)
        }
        _ => return Err(at.error(ErrorKind::PivotOrTiles)),
    };

    let mut clips: Vec<ClipEntry> = Vec::new();
    if let Some(value) = members.get("clips") {
        let at = At::Member(at, "clips");
        if matches!(kind, SpriteKind::Tiles(_)) {
            return Err(at.error(ErrorKind::ClipsOfTileSet));
        }
        let items = array(value, &at)?;
        if items.is_empty() {
            return Err(at.error(ErrorKind::Empty));
        }
        clips = list_for(items.len());
        for (index, item) in items.iter().enumerate() {
            let at = At::Item(&at, index);
            let clip = clip(item, &at, frames.len())?;
            if let Some(before) = clips.last()
                && before.name.as_bytes() >= clip.name.as_bytes()
            {
                return Err(At::Member(&at, "name").error(ErrorKind::NotSorted));
            }
            clips.push(clip);
        }
    }
    let count = frames.len();
    let points = places(&members, "points", at, kind, |value, at| {
        point(value, at, count)
    })?;
    let shapes = places(&members, "shapes", at, kind, |value, at| {
        shape(value, at, count)
    })?;
    Ok(SpriteEntry {
        name,
        frames,
        kind,
        clips,
        points,
        shapes,
    })
}

/// A point or a shape: what [`places`] checks the order of.
trait Place {
    /// Its name, and its first and last frames.
    fn on(&self) -> (&str, u32, u32);
}

impl Place for PointEntry {
    fn on(&self) -> (&str, u32, u32) {
        (&self.name, self.from, self.to)
    }
}

impl Place for ShapeEntry {
    fn on(&self) -> (&str, u32, u32) {
        (&self.name, self.from, self.to)
    }
}

/// The list `name` of a sprite's `members`, its points or its shapes, each
/// read by `read`: empty if the sprite leaves it out.
fn places<T: Place>(
    members: &Members<'_>,
    name: &'static str,
    at: &At<'_>,
    kind: SpriteKind,
    read: impl Fn(&Value, &At<'_>) -> Result<T, CodecError>,
) -> Result<Vec<T>, CodecError> {
    let Some(value) = members.get(name) else {
        return Ok(Vec::new());
    };
    let at = At::Member(at, name);
    if matches!(kind, SpriteKind::Tiles(_)) {
        return Err(at.error(ErrorKind::PlacesOfTileSet));
    }
    let items = array(value, &at)?;
    if items.is_empty() {
        return Err(at.error(ErrorKind::Empty));
    }
    let mut places: Vec<T> = list_for(items.len());
    for (index, item) in items.iter().enumerate() {
        let at = At::Item(&at, index);
        let place = read(item, &at)?;
        if let Some(before) = places.last() {
            let (name_before, _, to) = before.on();
            let (name, from, _) = place.on();
            if (name_before.as_bytes(), to) >= (name.as_bytes(), from) {
                return Err(at.error(ErrorKind::NotInOrder));
            }
        }
        places.push(place);
    }
    Ok(places)
}

/// The name and the frames, `from` to `to`, of a point or a shape of a
/// sprite of `frame_count` frames.
fn named(
    members: &Members<'_>,
    at: &At<'_>,
    frame_count: usize,
) -> Result<(String, u32, u32), CodecError> {
    let name = string(members.require("name", at)?, &At::Member(at, "name"))?;
    let frame = |name| {
        whole(
            members.require(name, at)?,
            &At::Member(at, name),
            0,
            u32::MAX,
        )
    };
    let (from, to) = (frame("from")?, frame("to")?);
    if from > to || usize::try_from(to).ok().is_none_or(|to| to >= frame_count) {
        return Err(at.error(ErrorKind::BadFrameRange));
    }
    Ok((name, from, to))
}

/// A point of a sprite of `frame_count` frames.
fn point(value: &Value, at: &At<'_>, frame_count: usize) -> Result<PointEntry, CodecError> {
    let members = Members::of(value, at, &["name", "from", "to", "at", "angle"])?;
    let (name, from, to) = named(&members, at, frame_count)?;
    Ok(PointEntry {
        name,
        from,
        to,
        at: floats(members.require("at", at)?, &At::Member(at, "at"))?,
        angle: float(members.require("angle", at)?, &At::Member(at, "angle"))?,
    })
}

/// A shape of a sprite of `frame_count` frames.
fn shape(value: &Value, at: &At<'_>, frame_count: usize) -> Result<ShapeEntry, CodecError> {
    let members = Members::of(value, at, &["name", "from", "to", "parts"])?;
    let (name, from, to) = named(&members, at, frame_count)?;
    let parts_at = At::Member(at, "parts");
    let items = array(members.require("parts", at)?, &parts_at)?;
    count(items, &parts_at, 1, MAX_SHAPE_PARTS)?;
    let parts = items
        .iter()
        .enumerate()
        .map(|(index, item)| part(item, &At::Item(&parts_at, index)))
        .collect::<Result<_, _>>()?;
    Ok(ShapeEntry {
        name,
        from,
        to,
        parts,
    })
}

/// Checks that `items` has from `min` to `max` items.
fn count(items: &[Value], at: &At<'_>, min: usize, max: usize) -> Result<(), CodecError> {
    if (min..=max).contains(&items.len()) {
        return Ok(());
    }
    Err(at.error(ErrorKind::BadCount { min, max }))
}

/// A part of a shape.
fn part(value: &Value, at: &At<'_>) -> Result<PartEntry, CodecError> {
    let members = Members::of(value, at, &["box", "circle", "polygon"])?;
    match (
        members.get("box"),
        members.get("circle"),
        members.get("polygon"),
    ) {
        (Some(value), None, None) => {
            let at = At::Member(at, "box");
            let members = Members::of(value, &at, &["at", "half"])?;
            let center = floats(members.require("at", &at)?, &At::Member(&at, "at"))?;
            let half_at = At::Member(&at, "half");
            let [width, height] = pair(members.require("half", &at)?, &half_at)?;
            Ok(PartEntry::Box {
                at: center,
                half: [
                    length(width, &At::Item(&half_at, 0))?,
                    length(height, &At::Item(&half_at, 1))?,
                ],
            })
        }
        (None, Some(value), None) => {
            let at = At::Member(at, "circle");
            let members = Members::of(value, &at, &["at", "radius"])?;
            Ok(PartEntry::Circle {
                at: floats(members.require("at", &at)?, &At::Member(&at, "at"))?,
                radius: length(members.require("radius", &at)?, &At::Member(&at, "radius"))?,
            })
        }
        (None, None, Some(value)) => {
            let at = At::Member(at, "polygon");
            let items = array(value, &at)?;
            count(items, &at, 3, MAX_POLYGON_POINTS)?;
            let points = items
                .iter()
                .enumerate()
                .map(|(index, item)| floats(item, &At::Item(&at, index)))
                .collect::<Result<Vec<_>, _>>()?;
            let corners: Vec<Vec2> = points.iter().map(|&point| point.into()).collect();
            convex_winding(&corners).map_err(|error| at.error(ErrorKind::BadOutline(error)))?;
            Ok(PartEntry::Polygon(points))
        }
        _ => Err(at.error(ErrorKind::NotOnePart)),
    }
}

/// A clip of a sprite of `frame_count` frames.
fn clip(value: &Value, at: &At<'_>, frame_count: usize) -> Result<ClipEntry, CodecError> {
    let members = Members::of(value, at, &["name", "loop", "frames"])?;
    let name_at = At::Member(at, "name");
    let name = string(members.require("name", at)?, &name_at)?;
    if name.contains('/') {
        return Err(name_at.error(ErrorKind::BadClipName));
    }
    let looping = match members.require("loop", at)? {
        Value::Bool(looping) => *looping,
        _ => {
            return Err(At::Member(at, "loop").error(ErrorKind::WrongType {
                expected: "true or false",
            }));
        }
    };
    let frames_at = At::Member(at, "frames");
    let items = array(members.require("frames", at)?, &frames_at)?;
    if items.is_empty() {
        return Err(frames_at.error(ErrorKind::Empty));
    }
    let mut frames = list_for(items.len());
    for (index, item) in items.iter().enumerate() {
        let at = At::Item(&frames_at, index);
        let [frame, millis] = pair(item, &at)?;
        let frame_at = At::Item(&at, 0);
        let frame = whole(frame, &frame_at, 0, u32::MAX)?;
        if usize::try_from(frame)
            .ok()
            .is_none_or(|frame| frame >= frame_count)
        {
            return Err(frame_at.error(ErrorKind::NoSuchFrame { frame }));
        }
        let millis = whole(millis, &At::Item(&at, 1), 1, u32::MAX)?;
        frames.push(ClipFrameEntry { frame, millis });
    }
    Ok(ClipEntry {
        name,
        looping,
        frames,
    })
}

const FRAME_MEMBERS: [&str; 9] = ["page", "x", "y", "w", "h", "ox", "oy", "sw", "sh"];

fn frame(value: &Value, at: &At<'_>, pages: &[Page]) -> Result<Frame, CodecError> {
    let members = Members::of(value, at, &FRAME_MEMBERS)?;
    let mut numbers = [0u32; FRAME_MEMBERS.len()];
    for (number, name) in numbers.iter_mut().zip(FRAME_MEMBERS) {
        *number = whole(
            members.require(name, at)?,
            &At::Member(at, name),
            0,
            u32::MAX,
        )?;
    }
    let [
        page,
        x,
        y,
        width,
        height,
        offset_x,
        offset_y,
        source_width,
        source_height,
    ] = numbers;
    let frame = Frame {
        page,
        x,
        y,
        width,
        height,
        offset_x,
        offset_y,
        source_width,
        source_height,
    };
    let Some(on) = usize::try_from(page).ok().and_then(|page| pages.get(page)) else {
        return Err(At::Member(at, "page").error(ErrorKind::NoSuchPage { page }));
    };
    if source_width == 0 || source_height == 0 {
        let name = if source_width == 0 { "sw" } else { "sh" };
        return Err(At::Member(at, name).error(ErrorKind::OutOfRange {
            min: 1,
            max: u32::MAX,
        }));
    }
    if width == 0 || height == 0 {
        if frame.is_empty() && page == 0 && x == 0 && y == 0 && offset_x == 0 && offset_y == 0 {
            return Ok(frame);
        }
        return Err(at.error(ErrorKind::BadEmptyFrame));
    }
    let fits = |start: u32, length: u32, end: u32| {
        start.checked_add(length).is_some_and(|edge| edge <= end)
    };
    if !(fits(x, width, on.width) && fits(y, height, on.height)) {
        return Err(at.error(ErrorKind::OffPage));
    }
    if !(fits(offset_x, width, source_width) && fits(offset_y, height, source_height)) {
        return Err(at.error(ErrorKind::OutsideCell));
    }
    Ok(frame)
}

/// Checks that a tile set's frames are one frame, the whole of its page,
/// untrimmed, in whole tiles of `tile`.
fn check_tile_set(
    frames: &[Frame],
    pages: &[Page],
    [tile_width, tile_height]: [u32; 2],
    at: &At<'_>,
) -> Result<(), CodecError> {
    let whole_page = |frame: &Frame| {
        let page = usize::try_from(frame.page)
            .ok()
            .and_then(|page| pages.get(page));
        page.is_some_and(|page| {
            frame.x == 0
                && frame.y == 0
                && frame.offset_x == 0
                && frame.offset_y == 0
                && frame.width == page.width
                && frame.height == page.height
                && frame.source_width == page.width
                && frame.source_height == page.height
        })
    };
    match frames {
        [frame]
            if whole_page(frame)
                && frame.width.is_multiple_of(tile_width)
                && frame.height.is_multiple_of(tile_height) =>
        {
            Ok(())
        }
        _ => Err(at.error(ErrorKind::BadTileSet)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    /// The bytes of the atlas file `text` describes, in JSON.
    fn kbj(text: &str) -> Vec<u8> {
        let value = json::parse(text, Limits::default()).expect("the test's JSON");
        kbj::encode(&value, Limits::default()).expect("encodable")
    }

    fn parsed(text: &str) -> Result<AtlasFile, CodecError> {
        parse(&kbj(text), Limits::default())
    }

    /// The error `text` gives: where, and what.
    fn error(text: &str) -> (String, ErrorKind) {
        match parsed(text) {
            Err(CodecError::Atlas { at, kind }) => (at, kind),
            other => panic!("expected an atlas error, got {other:?}"),
        }
    }

    const PERSON: &str = r#"{ "name": "sprites/person",
        "frames": [ { "page": 0, "x": 33, "y": 85, "w": 10, "h": 20, "ox": 1, "oy": 0, "sw": 12, "sh": 20 },
                    { "page": 0, "x": 1, "y": 85, "w": 12, "h": 20, "ox": 0, "oy": 0, "sw": 12, "sh": 20 } ], "pivot": [6.0, 20.0] }"#;
    const TILES: &str = r#"{ "name": "sprites/tiles",
        "frames": [ { "page": 1, "x": 0, "y": 0, "w": 128, "h": 64, "ox": 0, "oy": 0, "sw": 128, "sh": 64 } ],
        "tiles": [16, 16] }"#;
    const PAGES: &str = r#"[ { "path": "atlas/sprites_0.qoi", "w": 128, "h": 128 },
                             { "path": "atlas/sprites/tiles.tiles.qoi", "w": 128, "h": 64 } ]"#;

    /// An atlas file of `sprites`, a list in JSON, on [`PAGES`].
    fn file(sprites: &str) -> String {
        format!(r#"{{ "version": 3, "pages": {PAGES}, "sprites": {sprites} }}"#)
    }

    /// [`file`] with one frame of the person changed: `from` replaced by
    /// `to` in its text.
    fn person_with(from: &str, to: &str) -> String {
        assert!(PERSON.contains(from), "{from}");
        file(&format!("[{}]", PERSON.replacen(from, to, 1)))
    }

    #[test]
    fn a_file_as_the_cook_writes_it_is_read() {
        let atlas = parsed(&file(&format!("[{PERSON}, {TILES}]"))).expect("an atlas");
        assert_eq!(
            atlas.pages[1],
            Page {
                path: "atlas/sprites/tiles.tiles.qoi".to_string(),
                width: 128,
                height: 64,
            }
        );
        let person = &atlas.sprites[0];
        assert_eq!(person.name, "sprites/person");
        assert_eq!(person.kind, SpriteKind::Pivot([6.0, 20.0]));
        assert_eq!(
            person.frames[0],
            Frame {
                page: 0,
                x: 33,
                y: 85,
                width: 10,
                height: 20,
                offset_x: 1,
                offset_y: 0,
                source_width: 12,
                source_height: 20,
            }
        );
        assert_eq!(atlas.sprites[1].kind, SpriteKind::Tiles([16, 16]));
        // A pivot may be given in whole numbers, and outside the frame.
        let whole = person_with("[6.0, 20.0]", "[-3, 40]");
        let atlas = parsed(&whole).expect("an atlas");
        assert_eq!(atlas.sprites[0].kind, SpriteKind::Pivot([-3.0, 40.0]));
        // No sprites at all is an atlas of pages alone.
        assert!(parsed(&file("[]")).expect("an atlas").sprites.is_empty());
    }

    #[test]
    fn a_later_version_is_not_supported_whatever_it_holds() {
        let later = file("[]").replace(r#""version": 3"#, r#""version": 4, "frames_by_tag": []"#);
        assert_eq!(
            error(&later),
            ("version".to_string(), ErrorKind::Version { found: 4 })
        );
    }

    #[test]
    fn a_file_of_version_1_or_2_is_not_supported() {
        // The sandbox's sprites, as the cook wrote them at M5.9, before
        // clips, and at M5.5, before points and shapes.
        let files: [(i64, &[u8]); 2] = [
            (1, include_bytes!("../tests/atlas/version_1.kbj")),
            (2, include_bytes!("../tests/atlas/version_2.kbj")),
        ];
        for (found, bytes) in files {
            let error = parse(bytes, Limits::default()).expect_err("an old version");
            assert_eq!(
                error,
                CodecError::Atlas {
                    at: "version".to_string(),
                    kind: ErrorKind::Version { found },
                }
            );
            assert_eq!(
                error.to_string(),
                format!(
                    "atlas error at `version`: version {found} is not supported: this build reads version 3"
                )
            );
        }
    }

    /// The person with `clips`, a list in JSON.
    fn person_clips(clips: &str) -> String {
        person_with(
            r#""pivot": [6.0, 20.0]"#,
            &format!(r#""pivot": [6.0, 20.0], "clips": {clips}"#),
        )
    }

    const CLIPS: &str = r#"[ { "name": "stand", "loop": true, "frames": [[1, 100]] },
                            { "name": "wave", "loop": false, "frames": [[0, 40], [1, 60], [0, 40]] } ]"#;

    #[test]
    fn a_sprite_s_clips_are_read_in_order() {
        let atlas = parsed(&person_clips(CLIPS)).expect("an atlas");
        let clips = &atlas.sprites[0].clips;
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].name, "stand");
        assert!(clips[0].looping);
        assert_eq!(
            clips[0].frames,
            [ClipFrameEntry {
                frame: 1,
                millis: 100
            }]
        );
        assert_eq!(clips[1].name, "wave");
        assert!(!clips[1].looping);
        let shown: Vec<(u32, u32)> = clips[1]
            .frames
            .iter()
            .map(|step| (step.frame, step.millis))
            .collect();
        assert_eq!(shown, [(0, 40), (1, 60), (0, 40)]);
        // A sprite may have none.
        let atlas = parsed(&file(&format!("[{PERSON}]"))).expect("an atlas");
        assert!(atlas.sprites[0].clips.is_empty());
    }

    #[test]
    fn each_rule_of_a_clip_is_checked_and_names_where() {
        let clip = |text: &str| format!("[{text}]");
        let cases: [(String, &str, ErrorKind); 11] = [
            (person_clips("[]"), "sprites[0].clips", ErrorKind::Empty),
            (
                person_clips(&clip(r#"{ "name": "a", "loop": true, "frames": [] }"#)),
                "sprites[0].clips[0].frames",
                ErrorKind::Empty,
            ),
            (
                person_clips(&clip(r#"{ "name": "a", "loop": true, "frames": [[2, 100]] }"#)),
                "sprites[0].clips[0].frames[0][0]",
                ErrorKind::NoSuchFrame { frame: 2 },
            ),
            (
                person_clips(&clip(r#"{ "name": "a", "loop": true, "frames": [[0, 0]] }"#)),
                "sprites[0].clips[0].frames[0][1]",
                ErrorKind::OutOfRange {
                    min: 1,
                    max: u32::MAX,
                },
            ),
            (
                person_clips(&clip(r#"{ "name": "a", "loop": true, "frames": [[0]] }"#)),
                "sprites[0].clips[0].frames[0]",
                ErrorKind::WrongLength { expected: 2 },
            ),
            (
                person_clips(&clip(r#"{ "name": "a", "loop": 1, "frames": [[0, 1]] }"#)),
                "sprites[0].clips[0].loop",
                ErrorKind::WrongType {
                    expected: "true or false",
                },
            ),
            (
                person_clips(&clip(r#"{ "name": "a/b", "loop": true, "frames": [[0, 1]] }"#)),
                "sprites[0].clips[0].name",
                ErrorKind::BadClipName,
            ),
            (
                person_clips(&clip(r#"{ "name": "", "loop": true, "frames": [[0, 1]] }"#)),
                "sprites[0].clips[0].name",
                ErrorKind::EmptyString,
            ),
            (
                person_clips(&clip(r#"{ "name": "a", "loop": true }"#)),
                "sprites[0].clips[0]",
                ErrorKind::MissingMember { name: "frames" },
            ),
            (
                person_clips(
                    r#"[ { "name": "wave", "loop": true, "frames": [[0, 1]] },
                         { "name": "stand", "loop": true, "frames": [[0, 1]] } ]"#,
                ),
                "sprites[0].clips[1].name",
                ErrorKind::NotSorted,
            ),
            (
                file(&format!(
                    "[{}]",
                    TILES.replacen(
                        r#""tiles": [16, 16]"#,
                        r#""tiles": [16, 16], "clips": [ { "name": "a", "loop": true, "frames": [[0, 1]] } ]"#,
                        1
                    )
                )),
                "sprites[0].clips",
                ErrorKind::ClipsOfTileSet,
            ),
        ];
        for (text, at, kind) in cases {
            assert_eq!(error(&text), (at.to_string(), kind), "{text}");
        }
        // Two clips of one name are out of order too.
        let twice = person_clips(
            r#"[ { "name": "a", "loop": true, "frames": [[0, 1]] },
                 { "name": "a", "loop": true, "frames": [[0, 1]] } ]"#,
        );
        assert_eq!(
            error(&twice),
            ("sprites[0].clips[1].name".to_string(), ErrorKind::NotSorted)
        );
    }

    /// The person with `points` and `shapes`, lists in JSON.
    fn person_places(points: &str, shapes: &str) -> String {
        person_with(
            r#""pivot": [6.0, 20.0]"#,
            &format!(r#""pivot": [6.0, 20.0], "points": {points}, "shapes": {shapes}"#),
        )
    }

    const POINTS: &str = r#"[ { "name": "hand", "from": 0, "to": 0, "at": [4.0, -9.5], "angle": 0.0 },
                              { "name": "hand", "from": 1, "to": 1, "at": [6, -8], "angle": -1.5 },
                              { "name": "hat", "from": 0, "to": 1, "at": [0.0, -20.0], "angle": 0.0 } ]"#;
    const SHAPES: &str = r#"[ { "name": "body", "from": 0, "to": 1, "parts": [
                                { "box": { "at": [0.0, -4.0], "half": [5.0, 4.0] } },
                                { "circle": { "at": [0.0, -14.0], "radius": 5.5 } },
                                { "polygon": [[-5.0, -8.0], [5.0, -8.0], [0.0, -12.0]] } ] } ]"#;

    #[test]
    fn a_sprite_s_points_and_shapes_are_read_in_order() {
        let atlas = parsed(&person_places(POINTS, SHAPES)).expect("an atlas");
        let point = |name: &str, [from, to]: [u32; 2], at: [f32; 2], angle: f32| PointEntry {
            name: name.to_string(),
            from,
            to,
            at,
            angle,
        };
        assert_eq!(
            atlas.sprites[0].points,
            [
                point("hand", [0, 0], [4.0, -9.5], 0.0),
                point("hand", [1, 1], [6.0, -8.0], -1.5),
                point("hat", [0, 1], [0.0, -20.0], 0.0),
            ]
        );
        assert_eq!(
            atlas.sprites[0].shapes,
            [ShapeEntry {
                name: "body".to_string(),
                from: 0,
                to: 1,
                parts: vec![
                    PartEntry::Box {
                        at: [0.0, -4.0],
                        half: [5.0, 4.0],
                    },
                    PartEntry::Circle {
                        at: [0.0, -14.0],
                        radius: 5.5,
                    },
                    // Counterclockwise on screen: as the file has it.
                    PartEntry::Polygon(vec![[-5.0, -8.0], [5.0, -8.0], [0.0, -12.0]]),
                ],
            }]
        );
        // A sprite may have neither.
        let atlas = parsed(&file(&format!("[{PERSON}]"))).expect("an atlas");
        assert!(atlas.sprites[0].points.is_empty() && atlas.sprites[0].shapes.is_empty());
    }

    #[test]
    fn each_rule_of_a_point_is_checked_and_names_where() {
        // One point, with `from` replaced by `to` in its text.
        let point = |from: &str, to: &str| {
            let text = r#"{ "name": "a", "from": 0, "to": 1, "at": [1, 2], "angle": 0 }"#;
            assert!(text.contains(from), "{from}");
            person_places(&format!("[{}]", text.replacen(from, to, 1)), SHAPES)
        };
        let any = ErrorKind::OutOfRange {
            min: 0,
            max: u32::MAX,
        };
        let cases = [
            (
                person_places("[]", SHAPES),
                "sprites[0].points",
                ErrorKind::Empty,
            ),
            (
                person_places("{}", SHAPES),
                "sprites[0].points",
                ErrorKind::WrongType { expected: "a list" },
            ),
            (
                point(r#""a""#, r#""""#),
                "sprites[0].points[0].name",
                ErrorKind::EmptyString,
            ),
            (
                point(r#""angle""#, r#""turn""#),
                "sprites[0].points[0]",
                ErrorKind::UnknownMember {
                    name: "turn".to_string(),
                },
            ),
            (
                point(r#", "angle": 0"#, ""),
                "sprites[0].points[0]",
                ErrorKind::MissingMember { name: "angle" },
            ),
            (
                point(r#""from": 0"#, r#""from": -1"#),
                "sprites[0].points[0].from",
                any,
            ),
            // Two frames, 0 and 1.
            (
                point(r#""to": 1"#, r#""to": 2"#),
                "sprites[0].points[0]",
                ErrorKind::BadFrameRange,
            ),
            (
                point(r#""from": 0, "to": 1"#, r#""from": 1, "to": 0"#),
                "sprites[0].points[0]",
                ErrorKind::BadFrameRange,
            ),
            (
                point("[1, 2]", "[1]"),
                "sprites[0].points[0].at",
                ErrorKind::WrongLength { expected: 2 },
            ),
            (
                point("[1, 2]", "[1, -1e300]"),
                "sprites[0].points[0].at[1]",
                ErrorKind::NotFinite,
            ),
            (
                point(r#""angle": 0"#, r#""angle": "up""#),
                "sprites[0].points[0].angle",
                ErrorKind::WrongType {
                    expected: "a number",
                },
            ),
        ];
        for (text, at, kind) in cases {
            assert_eq!(error(&text), (at.to_string(), kind), "{text}");
        }
    }

    #[test]
    fn points_and_shapes_are_in_order_with_one_of_a_name_on_a_frame() {
        let point = |name: &str, from: u32, to: u32| {
            format!(
                r#"{{ "name": "{name}", "from": {from}, "to": {to}, "at": [0, 0], "angle": 0 }}"#
            )
        };
        let shape = |name: &str, from: u32, to: u32| {
            format!(
                r#"{{ "name": "{name}", "from": {from}, "to": {to},
                     "parts": [ {{ "circle": {{ "at": [0, 0], "radius": 1 }} }} ] }}"#
            )
        };
        let list = |items: [String; 2]| format!("[{}, {}]", items[0], items[1]);
        for (first, second, ok) in [
            (("a", 0, 0), ("a", 1, 1), true),
            (("a", 1, 1), ("b", 0, 0), true),
            (("a", 0, 1), ("a", 1, 1), false),
            (("a", 0, 0), ("a", 0, 0), false),
            (("a", 1, 1), ("a", 0, 0), false),
            (("b", 0, 0), ("a", 1, 1), false),
        ] {
            let points = list([
                point(first.0, first.1, first.2),
                point(second.0, second.1, second.2),
            ]);
            let shapes = list([
                shape(first.0, first.1, first.2),
                shape(second.0, second.1, second.2),
            ]);
            for (text, at) in [
                (person_places(&points, SHAPES), "sprites[0].points[1]"),
                (person_places(POINTS, &shapes), "sprites[0].shapes[1]"),
            ] {
                if ok {
                    assert!(parsed(&text).is_ok(), "{first:?}, {second:?}");
                } else {
                    let expected = (at.to_string(), ErrorKind::NotInOrder);
                    assert_eq!(error(&text), expected, "{first:?}, {second:?}");
                }
            }
        }
    }

    /// The person with one shape on both its frames, of `parts`, a list in
    /// JSON.
    fn person_shape(parts: &str) -> String {
        let shape = format!(r#"[ {{ "name": "a", "from": 0, "to": 1, "parts": {parts} }} ]"#);
        person_places(POINTS, &shape)
    }

    #[test]
    fn each_rule_of_a_shape_is_checked_and_names_where() {
        let list = ErrorKind::WrongType { expected: "a list" };
        let polygon = |points: &str| person_shape(&format!(r#"[ {{ "polygon": {points} }} ]"#));
        let cases = [
            (
                person_places(POINTS, "[]"),
                "sprites[0].shapes",
                ErrorKind::Empty,
            ),
            (
                person_places(POINTS, r#"[ { "name": "a", "from": 0, "to": 1 } ]"#),
                "sprites[0].shapes[0]",
                ErrorKind::MissingMember { name: "parts" },
            ),
            (
                person_places(
                    POINTS,
                    r#"[ { "name": "a", "from": 0, "to": 2, "parts": [] } ]"#,
                ),
                "sprites[0].shapes[0]",
                ErrorKind::BadFrameRange,
            ),
            (person_shape("{}"), "sprites[0].shapes[0].parts", list),
            (
                person_shape("[ {} ]"),
                "sprites[0].shapes[0].parts[0]",
                ErrorKind::NotOnePart,
            ),
            (
                person_shape(
                    r#"[ { "box": { "at": [0, 0], "half": [1, 1] }, "circle": { "at": [0, 0], "radius": 1 } } ]"#,
                ),
                "sprites[0].shapes[0].parts[0]",
                ErrorKind::NotOnePart,
            ),
            (
                person_shape(r#"[ { "ring": 1 } ]"#),
                "sprites[0].shapes[0].parts[0]",
                ErrorKind::UnknownMember {
                    name: "ring".to_string(),
                },
            ),
            (
                person_shape(r#"[ { "box": { "at": [0, 0], "half": [1, 0] } } ]"#),
                "sprites[0].shapes[0].parts[0].box.half[1]",
                ErrorKind::NotPositive,
            ),
            (
                person_shape(r#"[ { "box": { "at": [0, 0], "half": [-1, 1] } } ]"#),
                "sprites[0].shapes[0].parts[0].box.half[0]",
                ErrorKind::NotPositive,
            ),
            // More than 0 in the file, and 0 once it is an `f32`.
            (
                person_shape(r#"[ { "circle": { "at": [0, 0], "radius": 1e-60 } } ]"#),
                "sprites[0].shapes[0].parts[0].circle.radius",
                ErrorKind::NotPositive,
            ),
            (
                person_shape(r#"[ { "circle": { "at": [0, 1e39], "radius": 1 } } ]"#),
                "sprites[0].shapes[0].parts[0].circle.at[1]",
                ErrorKind::NotFinite,
            ),
            (
                polygon("[[0, 0], [1, 0], [1]]"),
                "sprites[0].shapes[0].parts[0].polygon[2]",
                ErrorKind::WrongLength { expected: 2 },
            ),
            (
                polygon("[[0, 0], [1, 0], [2, 0]]"),
                "sprites[0].shapes[0].parts[0].polygon",
                ErrorKind::BadOutline(OutlineError::NoArea),
            ),
            (
                polygon("[[0, 0], [8, 0], [2, 2], [0, 8]]"),
                "sprites[0].shapes[0].parts[0].polygon",
                ErrorKind::BadOutline(OutlineError::NotConvex),
            ),
        ];
        for (text, at, kind) in cases {
            assert_eq!(error(&text), (at.to_string(), kind), "{text}");
        }
    }

    #[test]
    fn a_shape_has_1_to_32_parts_and_a_polygon_3_to_16_points() {
        let circles = |count: usize| {
            let circle = r#"{ "circle": { "at": [0, 0], "radius": 1 } }"#;
            person_shape(&format!("[{}]", vec![circle; count].join(", ")))
        };
        // Points of the parabola y = x²: convex, however many.
        let polygon = |count: usize| {
            let points: Vec<String> = (0..count).map(|x| format!("[{x}, {}]", x * x)).collect();
            person_shape(&format!(r#"[ {{ "polygon": [{}] }} ]"#, points.join(", ")))
        };
        let parts = "sprites[0].shapes[0].parts".to_string();
        let points = "sprites[0].shapes[0].parts[0].polygon".to_string();
        for (text, refused) in [
            (circles(0), Some((parts.clone(), [1, MAX_SHAPE_PARTS]))),
            (circles(1), None),
            (circles(32), None),
            (circles(33), Some((parts, [1, MAX_SHAPE_PARTS]))),
            (polygon(2), Some((points.clone(), [3, MAX_POLYGON_POINTS]))),
            (polygon(3), None),
            (polygon(16), None),
            (polygon(17), Some((points, [3, MAX_POLYGON_POINTS]))),
        ] {
            match refused {
                Some((at, [min, max])) => {
                    assert_eq!(error(&text), (at, ErrorKind::BadCount { min, max }));
                }
                None => assert!(parsed(&text).is_ok(), "{text}"),
            }
        }
        assert_eq!((MAX_SHAPE_PARTS, MAX_POLYGON_POINTS), (32, 16));
    }

    #[test]
    fn a_tile_set_has_no_points_or_shapes() {
        for (name, list) in [("points", POINTS), ("shapes", SHAPES)] {
            let text = TILES.replacen(
                r#""tiles": [16, 16]"#,
                &format!(r#""tiles": [16, 16], "{name}": {list}"#),
                1,
            );
            assert_eq!(
                error(&file(&format!("[{text}]"))),
                (format!("sprites[0].{name}"), ErrorKind::PlacesOfTileSet)
            );
        }
    }

    #[test]
    fn an_empty_frame_is_read() {
        let empty = r#"{ "page": 0, "x": 0, "y": 0, "w": 0, "h": 0, "ox": 0, "oy": 0, "sw": 12, "sh": 20 }"#;
        let text = person_with(
            r#"{ "page": 0, "x": 1, "y": 85, "w": 12, "h": 20, "ox": 0, "oy": 0, "sw": 12, "sh": 20 }"#,
            empty,
        );
        let atlas = parsed(&text).expect("an atlas");
        assert!(atlas.sprites[0].frames[1].is_empty());
        assert!(!atlas.sprites[0].frames[0].is_empty());
        for (from, to) in [
            (r#""x": 0, "y": 0, "w": 0"#, r#""x": 4, "y": 0, "w": 0"#),
            (
                r#""ox": 0, "oy": 0, "sw": 12"#,
                r#""ox": 1, "oy": 0, "sw": 12"#,
            ),
            (r#""w": 0, "h": 0"#, r#""w": 3, "h": 0"#),
        ] {
            assert!(text.contains(from), "{from}");
            assert_eq!(
                error(&text.replacen(from, to, 1)),
                ("sprites[0].frames[1]".to_string(), ErrorKind::BadEmptyFrame),
                "{to}"
            );
        }
    }

    #[test]
    fn each_rule_is_checked_and_names_where() {
        let cases: [(String, &str, ErrorKind); 16] = [
            (
                file("[]").replace(r#""version": 3"#, r#""version": 4"#),
                "version",
                ErrorKind::Version { found: 4 },
            ),
            (
                file("[]").replace(r#""version": 3"#, r#""version": "3""#),
                "version",
                ErrorKind::WrongType {
                    expected: "a whole number",
                },
            ),
            (
                file("[]").replace(r#""version": 3, "#, ""),
                "",
                ErrorKind::MissingMember { name: "version" },
            ),
            (
                file("[]").replace(r#""version": 3"#, r#""version": 3, "extra": 0"#),
                "",
                ErrorKind::UnknownMember {
                    name: "extra".to_string(),
                },
            ),
            (
                r#"{ "version": 3, "pages": [], "sprites": [] }"#.to_string(),
                "pages",
                ErrorKind::Empty,
            ),
            (
                file("[]").replacen(r#""w": 128"#, r#""w": 4097"#, 1),
                "pages[0].w",
                ErrorKind::OutOfRange {
                    min: 1,
                    max: MAX_PAGE_SIDE,
                },
            ),
            (
                file("[]").replacen(r#""atlas/sprites_0.qoi""#, r#""""#, 1),
                "pages[0].path",
                ErrorKind::EmptyString,
            ),
            (
                file(&format!("[{TILES}, {PERSON}]")),
                "sprites[1].name",
                ErrorKind::NotSorted,
            ),
            (
                file(&format!("[{PERSON}, {PERSON}]")),
                "sprites[1].name",
                ErrorKind::NotSorted,
            ),
            (
                person_with(r#""page": 0, "x": 33"#, r#""page": 2, "x": 33"#),
                "sprites[0].frames[0].page",
                ErrorKind::NoSuchPage { page: 2 },
            ),
            (
                person_with(r#""x": 33"#, r#""x": 119"#),
                "sprites[0].frames[0]",
                ErrorKind::OffPage,
            ),
            (
                person_with(r#""ox": 1"#, r#""ox": 3"#),
                "sprites[0].frames[0]",
                ErrorKind::OutsideCell,
            ),
            (
                person_with(r#""x": 33"#, r#""x": -1"#),
                "sprites[0].frames[0].x",
                ErrorKind::OutOfRange {
                    min: 0,
                    max: u32::MAX,
                },
            ),
            (
                person_with(r#""sw": 12"#, r#""sw": 0"#),
                "sprites[0].frames[0].sw",
                ErrorKind::OutOfRange {
                    min: 1,
                    max: u32::MAX,
                },
            ),
            (
                person_with(r#""pivot": [6.0, 20.0]"#, r#""pivot": [6.0]"#),
                "sprites[0].pivot",
                ErrorKind::WrongLength { expected: 2 },
            ),
            (
                person_with(r#""pivot": [6.0, 20.0]"#, r#""pivot": [6.0, 1e300]"#),
                "sprites[0].pivot[1]",
                ErrorKind::NotFinite,
            ),
        ];
        for (text, at, kind) in cases {
            assert_eq!(error(&text), (at.to_string(), kind), "{text}");
        }
    }

    /// A file of one tile set, the whole of its page of `w` × `h`, in
    /// tiles of `tiles`.
    fn tile_set(w: u32, h: u32, [tile_w, tile_h]: [u32; 2]) -> String {
        let pages = format!(
            r#"[ {{ "path": "atlas/sprites_0.qoi", "w": 128, "h": 128 }},
                 {{ "path": "atlas/sprites/tiles.tiles.qoi", "w": {w}, "h": {h} }} ]"#
        );
        let sprite = format!(
            r#"{{ "name": "sprites/tiles",
                 "frames": [ {{ "page": 1, "x": 0, "y": 0, "w": {w}, "h": {h}, "ox": 0, "oy": 0, "sw": {w}, "sh": {h} }} ],
                 "tiles": [{tile_w}, {tile_h}] }}"#
        );
        format!(r#"{{ "version": 3, "pages": {pages}, "sprites": [{sprite}] }}"#)
    }

    #[test]
    fn a_page_or_a_tile_of_4096_a_side_is_read_and_4097_refused() {
        let atlas = parsed(&tile_set(4096, 4096, [4096, 4096])).expect("an atlas");
        assert_eq!(
            atlas.pages[1],
            Page {
                path: "atlas/sprites/tiles.tiles.qoi".to_string(),
                width: MAX_PAGE_SIDE,
                height: MAX_PAGE_SIDE,
            }
        );
        assert_eq!(atlas.sprites[0].kind, SpriteKind::Tiles([4096, 4096]));
        let too_large = ErrorKind::OutOfRange {
            min: 1,
            max: MAX_PAGE_SIDE,
        };
        let cases = [
            (tile_set(4097, 4096, [16, 16]), "pages[1].w"),
            (tile_set(4096, 4097, [16, 16]), "pages[1].h"),
            (tile_set(4096, 4096, [4097, 16]), "sprites[0].tiles[0]"),
            (tile_set(4096, 4096, [16, 4097]), "sprites[0].tiles[1]"),
        ];
        for (text, at) in cases {
            assert_eq!(error(&text), (at.to_string(), too_large.clone()), "{at}");
        }
    }

    #[test]
    fn a_sprite_has_a_pivot_or_tiles_and_a_tile_set_is_a_whole_page() {
        let both = person_with(
            r#""pivot": [6.0, 20.0]"#,
            r#""pivot": [6.0, 20.0], "tiles": [4, 4]"#,
        );
        assert_eq!(
            error(&both),
            ("sprites[0]".to_string(), ErrorKind::PivotOrTiles)
        );
        let neither = person_with(r#", "pivot": [6.0, 20.0]"#, "");
        assert_eq!(
            error(&neither),
            ("sprites[0]".to_string(), ErrorKind::PivotOrTiles)
        );
        let tiles = |from: &str, to: &str| {
            assert!(TILES.contains(from), "{from}");
            error(&file(&format!("[{}]", TILES.replacen(from, to, 1))))
        };
        let bad = ("sprites[0].tiles".to_string(), ErrorKind::BadTileSet);
        // Not in whole tiles; trimmed; not the whole page; two frames.
        assert_eq!(tiles("[16, 16]", "[48, 16]"), bad);
        assert_eq!(tiles(r#""h": 64, "ox": 0"#, r#""h": 63, "ox": 0"#), bad);
        assert_eq!(
            tiles(
                r#""w": 128, "h": 64, "ox": 0, "oy": 0, "sw": 128"#,
                r#""w": 64, "h": 64, "ox": 0, "oy": 0, "sw": 64"#
            ),
            bad
        );
        let frame = r#"{ "page": 1, "x": 0, "y": 0, "w": 128, "h": 64, "ox": 0, "oy": 0, "sw": 128, "sh": 64 }"#;
        assert_eq!(tiles(frame, &format!("{frame}, {frame}")), bad);
        assert_eq!(
            tiles("[16, 16]", "[0, 16]"),
            (
                "sprites[0].tiles[0]".to_string(),
                ErrorKind::OutOfRange {
                    min: 1,
                    max: MAX_PAGE_SIDE
                }
            )
        );
    }

    #[test]
    fn a_file_that_is_not_kbj_is_a_kbj_error() {
        assert!(matches!(
            parse(b"not KBJ", Limits::default()),
            Err(CodecError::Kbj { .. })
        ));
        assert_eq!(
            error("[]"),
            (
                String::new(),
                ErrorKind::WrongType {
                    expected: "an object"
                }
            )
        );
    }

    #[test]
    fn errors_say_where_and_what() {
        let error = CodecError::Atlas {
            at: "sprites[2].frames[0].w".to_string(),
            kind: ErrorKind::OffPage,
        };
        assert_eq!(
            error.to_string(),
            "atlas error at `sprites[2].frames[0].w`: the frame runs off its page"
        );
        let error = CodecError::Atlas {
            at: String::new(),
            kind: ErrorKind::MissingMember { name: "pages" },
        };
        assert_eq!(
            error.to_string(),
            "atlas error in the file: `pages` is missing"
        );
        for (kind, said) in [
            (
                ErrorKind::BadCount { min: 3, max: 16 },
                "must have from 3 to 16 items",
            ),
            (
                ErrorKind::PlacesOfTileSet,
                "a tile set has no points or shapes",
            ),
            (
                ErrorKind::BadFrameRange,
                "`from` must be at most `to`, and `to` a frame of the sprite",
            ),
            (
                ErrorKind::NotInOrder,
                "must come after the one before it, by name in byte order and then by frame, with no frame that both are on",
            ),
            (
                ErrorKind::NotOnePart,
                "a part has a `box`, a `circle` or a `polygon`, one of them",
            ),
            (ErrorKind::NotPositive, "must be more than 0"),
            (
                ErrorKind::BadOutline(OutlineError::NoArea),
                "the points enclose no area: they are all on one line",
            ),
        ] {
            assert_eq!(kind.to_string(), said);
        }
    }

    #[test]
    fn a_long_list_reserves_room_for_1024_items_before_they_are_checked() {
        use crate::reading::{MOST_RESERVED, reservations};

        let object = ErrorKind::WrongType {
            expected: "an object",
        };
        let cases = [
            ("pages", "pages[0]", object.clone()),
            ("sprites", "sprites[0]", object.clone()),
            ("sprites.0.frames", "sprites[0].frames[0]", object.clone()),
            ("sprites.0.clips", "sprites[0].clips[0]", object.clone()),
            ("sprites.0.points", "sprites[0].points[0]", object.clone()),
            ("sprites.0.shapes", "sprites[0].shapes[0]", object),
            (
                "sprites.0.clips.1.frames",
                "sprites[0].clips[1].frames[0]",
                ErrorKind::WrongType { expected: "a list" },
            ),
        ];
        for (path, at, kind) in cases {
            let text = person_with(
                r#""pivot": [6.0, 20.0]"#,
                &format!(
                    r#""pivot": [6.0, 20.0], "clips": {CLIPS}, "points": {POINTS}, "shapes": {SHAPES}"#
                ),
            );
            let mut atlas = json::parse(&text, Limits::default()).expect("the test's JSON");
            let len = reservations::lengthen(&mut atlas, path);
            reservations::take_longest();
            let result = read(&atlas);
            assert_eq!(
                (result, reservations::take_longest()),
                (
                    Err(CodecError::Atlas {
                        at: at.to_string(),
                        kind
                    }),
                    (len, MOST_RESERVED)
                ),
                "{path}"
            );
        }
    }

    #[test]
    fn a_member_s_name_is_quoted_cut_short() {
        // A member of 100,000 characters: the error keeps it whole, and its
        // text quotes the first 64.
        let long = format!("{}{}", "a".repeat(63), "é".repeat(100_000));
        let error =
            parsed(&file(&format!(r#"[{PERSON}], "{long}": 0"#))).expect_err("an unknown member");
        assert_eq!(
            error,
            CodecError::Atlas {
                at: String::new(),
                kind: ErrorKind::UnknownMember { name: long }
            }
        );
        assert_eq!(
            error.to_string(),
            format!(
                "atlas error in the file: `{}é…` is not a member it has",
                "a".repeat(63)
            )
        );
    }
}
