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

//! Previews of a project's assets, shown in the main area when one is
//! picked in the asset list (roadmap M12.2, ADR-0110). Each is made from
//! the files the project's cook wrote, read as a game reads them:
//!
//! | Kind | Preview |
//! | :- | :- |
//! | Sprite | Its frame from its atlas page, its clips playing |
//! | Tile set | Its whole image, with its tile grid |
//! | Font | Lines of sample text, in its glyphs |
//! | Sound | Its length, channels and rate, its waveform, played through the mixer |
//! | Music | Its length, channels and rate, played through the mixer, looped |
//! | Prefab | Each component's fields through reflection, with the file's values |
//! | Data file | Its values, a line each |
//! | LDtk project | Each level's size, layers and entities, from the project's file |
//! | Not cooked | Why the cook left it |
//!
//! The textures, sounds and music are loaded by the studio's asset server
//! in its transient scope, below [`files::PROJECT`](crate::files::PROJECT);
//! the studio unloads that scope when the preview changes, when a cook's
//! run ends, and when another project opens. Prefabs, data files and LDtk
//! projects are read from their files directly, as the cook's references
//! are (`references.rs`), within nadir-codec's default limits.

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::path::{Component, Path};
use std::time::Duration;

use nadir::assets::Scope;
use nadir::prelude::{
    AssetServer, Atlas, AtlasClip, AtlasSprite, Audio, FinalizeCtx, Handle, LoadState, Music,
    PlayParams, Sound, Texture, VoiceId,
};
use nadir::render::{Font, PlacedGlyph, TextLayout};
use nadir::scene::{
    Reflect, ReflectContext, ReflectError, ReflectErrorKind, ReflectKind, TypeRegistry,
};
use nadir_codec::json::{self, Value};
use nadir_codec::ldtk::{self, LayerInstance, LayerKind};
use nadir_codec::{Limits, kbj, prefab};
use nadir_core::{Color, Rect, Vec2};
use nadir_debug::{Plot, Style, TextStyle, Ui};

use crate::catalog::{Asset, AssetKind};
use crate::files::in_project;
use crate::project::Project;
use crate::references::read_bounded;
use crate::shell::{centered, mono_line};
use crate::theme;

/// The most an image is magnified: a whole number, so its pixels stay
/// square.
const MAX_ZOOM: f32 = 16.0;
/// The least room an image is given, in UI units, when the main area is
/// shorter.
const MIN_ROOM: f32 = 64.0;
/// How far an image's box is from the image.
const FRAME_PADDING: f32 = 8.0;
/// The most characters of a value on its line.
const MAX_VALUE: usize = 160;
/// The most lines of a data file shown; the rest are counted.
pub(crate) const MAX_LINES: usize = 2_000;
/// The waveform's columns.
const PEAKS: usize = 256;
/// How long a sound or music fades out when stopped, in milliseconds.
const FADE_MS: u32 = 50;
/// The lines of a font's sample.
const SAMPLE: [&str; 4] = [
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
    "abcdefghijklmnopqrstuvwxyz",
    "0123456789 .,:;!?'\"()[]{}<>+-*/=_#%&@",
    "The quick brown fox jumps over the lazy dog.",
];

/// What a picked asset shows.
pub(crate) struct Preview {
    pub(crate) kind: AssetKind,
    /// The asset's file, below the project's `assets` folder.
    pub(crate) path: String,
    /// The cook's run whose output it shows ([`Cook::runs`](crate::cook::Cook)).
    pub(crate) run: u64,
    pub(crate) content: Content,
}

/// A preview's content, by the kind of its asset.
pub(crate) enum Content {
    /// A sprite or a tile set.
    Image(Image),
    Font(FontSample),
    Sound(Sounding),
    Music(Playing),
    Prefab(PrefabFields),
    Data(Lines),
    Levels(Vec<LevelSummary>),
    /// Why the cook did not cook it.
    NotCooked(String),
    /// Why it cannot be previewed.
    Failed(String),
}

/// An atlas's pages that a sprite's frames are on, by page: each texture,
/// and its file; `None` for a page the sprite does not use.
pub(crate) type Pages = Vec<Option<(Handle<Texture>, String)>>;

/// A sprite, or a tile set, from its atlas.
pub(crate) struct Image {
    /// The atlas file, below the cooked folder.
    pub(crate) atlas: String,
    pub(crate) sprite: AtlasSprite,
    pub(crate) pages: Pages,
    /// The clip shown, an index into the sprite's clips.
    pub(crate) clip: usize,
    /// How long the clip has played.
    pub(crate) time: Duration,
}

/// A font, its glyphs from its atlas.
pub(crate) struct FontSample {
    pub(crate) font: Font,
    pub(crate) sprite: AtlasSprite,
    pub(crate) pages: Pages,
    /// The glyphs of a line, kept so that a frame allocates none.
    placed: Vec<PlacedGlyph>,
}

/// A sound, and its voice while it plays.
pub(crate) struct Sounding {
    /// The sound file, below the cooked folder.
    pub(crate) file: String,
    pub(crate) sound: Handle<Sound>,
    pub(crate) voice: Option<VoiceId>,
    /// Its waveform, the loudest sample of each column, once it is loaded.
    pub(crate) peaks: Vec<f32>,
}

/// Music, and whether the studio plays it.
pub(crate) struct Playing {
    /// The music file, below the cooked folder.
    pub(crate) file: String,
    pub(crate) music: Handle<Music>,
    pub(crate) playing: bool,
}

/// A prefab's components, through reflection.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PrefabFields {
    /// The prefab file, below the cooked folder.
    pub(crate) file: String,
    pub(crate) extends: Option<String>,
    pub(crate) components: Vec<ComponentFields>,
}

/// One component of a prefab.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ComponentFields {
    pub(crate) name: String,
    /// Whether the studio knows its type: one of the engine's, which the
    /// facade registers. A game's own component is not known.
    pub(crate) known: bool,
    pub(crate) rows: Vec<FieldRow>,
    /// What else to say of it: its variants, or why its value does not
    /// fit its type.
    pub(crate) note: Option<String>,
}

/// A field of a component, or its whole value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FieldRow {
    pub(crate) name: String,
    /// Its type as written in its struct; empty for a game's component.
    pub(crate) type_name: String,
    pub(crate) value: String,
    pub(crate) origin: Origin,
    /// Its doc comment.
    pub(crate) doc: String,
}

/// Where a row's value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// The prefab file gives it.
    File,
    /// The file leaves it out: the type's default.
    Default,
    /// The file gives it, but the type has no such field.
    NotAField,
    /// The component's whole value: it is not a struct, or the studio does
    /// not know its type and the file gives no object.
    Whole,
}

/// A data file's values, a line each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lines {
    /// Each line's depth, and its text.
    pub(crate) lines: Vec<(u32, String)>,
    /// The lines past [`MAX_LINES`], counted but not kept.
    pub(crate) more: usize,
}

/// A level of an LDtk project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LevelSummary {
    /// Its identifier in LDtk.
    pub(crate) name: String,
    /// Its width and height in pixels.
    pub(crate) size: (u32, u32),
    /// Each layer: its identifier, its kind, and its tiles or cells.
    pub(crate) layers: Vec<String>,
    /// How many entities of each identifier, the prefab each spawns.
    pub(crate) entities: BTreeMap<String, usize>,
    /// Why its layers cannot be read, for a level in a file of its own.
    pub(crate) error: Option<String>,
}

/// What opening a preview reads with.
pub(crate) struct Opening<'a> {
    pub(crate) project: &'a Project,
    pub(crate) server: &'a mut AssetServer,
    /// The facade's registry of the engine's components.
    pub(crate) registry: Option<&'a TypeRegistry>,
}

impl Preview {
    /// The preview of `asset`, of `kind`, after the cook's run `run`.
    pub(crate) fn open(kind: AssetKind, asset: &Asset, run: u64, cx: &mut Opening<'_>) -> Self {
        let content = content(kind, asset, cx).unwrap_or_else(Content::Failed);
        Self {
            kind,
            path: asset.path.clone(),
            run,
            content,
        }
    }

    /// Stops what it plays.
    pub(crate) fn stop(&mut self, audio: &Audio) {
        match &mut self.content {
            Content::Sound(sounding) => {
                if let Some(voice) = sounding.voice.take() {
                    audio.stop(voice, FADE_MS);
                }
            }
            Content::Music(playing) if playing.playing => {
                audio.stop_music(FADE_MS);
                playing.playing = false;
            }
            _ => {}
        }
    }

    /// Draws it, `dt` after the last frame, in the main area: its kind and
    /// file, then its content. `server` has its assets, and `audio` plays
    /// them.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        style: &Style,
        server: &AssetServer,
        audio: &Audio,
        dt: Duration,
    ) {
        ui.eyebrow(self.kind.name());
        mono_line(ui, style.text_secondary, &self.path);
        ui.space(None, 0.0);
        match &mut self.content {
            Content::Image(image) => image.show(ui, style, server, dt),
            Content::Font(sample) => sample.show(ui, style, server),
            Content::Sound(sounding) => sounding.show(ui, style, server, audio),
            Content::Music(playing) => playing.show(ui, style, server, audio),
            Content::Prefab(fields) => fields.show(ui, style),
            Content::Data(lines) => lines.show(ui, style),
            Content::Levels(levels) => show_levels(ui, style, levels),
            Content::NotCooked(reason) => {
                ui.label_colored(
                    style.text_secondary,
                    format_args!("The cook leaves it out: {reason}."),
                );
            }
            Content::Failed(why) => {
                ui.label_colored(style.error, format_args!("It cannot be previewed: {why}."));
            }
        }
    }
}

/// The content of `asset`'s preview, or why it has none.
fn content(kind: AssetKind, asset: &Asset, cx: &mut Opening<'_>) -> Result<Content, String> {
    if kind == AssetKind::NotCooked {
        return Ok(Content::NotCooked(asset.reason.clone().unwrap_or_default()));
    }
    // A job's name and an asset's path are the cook's asset paths, whose
    // ASCII letters it lowercases in what it writes.
    let job = asset
        .job
        .as_deref()
        .ok_or("the cook names no job for it")?
        .to_ascii_lowercase();
    let stem = stem(&asset.path).to_ascii_lowercase();
    match kind {
        AssetKind::Sprite | AssetKind::TileSet => image(&format!("{job}.kbj"), &stem, cx),
        AssetKind::Font => font(&format!("atlas/{stem}.font.kbj"), cx),
        AssetKind::Sound => {
            let file = format!("{job}.kpcm");
            let sound = cx.server.load_in(&in_project(&file), Scope::Transient);
            Ok(Content::Sound(Sounding {
                file,
                sound,
                voice: None,
                peaks: Vec::new(),
            }))
        }
        AssetKind::Music => {
            let file = format!("{job}.qoa");
            let music = cx.server.load_in(&in_project(&file), Scope::Transient);
            Ok(Content::Music(Playing {
                file,
                music,
                playing: false,
            }))
        }
        AssetKind::Prefab => {
            let file = format!("{job}.kbj");
            let bytes = read_cooked(cx.project, &file)?;
            let prefab = prefab::parse(&bytes, Limits::default())
                .map_err(|error| format!("`{file}` cannot be read: {error}"))?;
            Ok(Content::Prefab(PrefabFields::of(
                &file,
                &prefab,
                cx.registry,
            )))
        }
        AssetKind::Data => {
            let file = format!("{job}.kbj");
            let bytes = read_cooked(cx.project, &file)?;
            let value = kbj::decode(&bytes, Limits::default())
                .map_err(|error| format!("`{file}` cannot be read: {error}"))?;
            Ok(Content::Data(Lines::of(&value)))
        }
        AssetKind::Project => Ok(Content::Levels(levels(&cx.project.assets(), &asset.path)?)),
        AssetKind::NotCooked => unreachable!("a file not cooked returned above"),
    }
}

/// `path` without its extension: `sprites/gem.png` is `sprites/gem`.
pub(crate) fn stem(path: &str) -> &str {
    let name_from = path.rfind('/').map_or(0, |slash| slash + 1);
    match path[name_from..].rfind('.') {
        Some(dot) if dot > 0 => &path[..name_from + dot],
        _ => path,
    }
}

/// The bytes of the project's cooked `file`.
fn read_cooked(project: &Project, file: &str) -> Result<Vec<u8>, String> {
    read_bounded(
        &project.cooked().join(file),
        Limits::default().max_decoded_bytes,
    )
    .map_err(|error| format!("`{file}` cannot be read: {error}"))
}

/// The preview of the sprite `name` of the atlas file `atlas`.
fn image(atlas: &str, name: &str, cx: &mut Opening<'_>) -> Result<Content, String> {
    let (sprite, pages) = sprite_of(atlas, name, cx.server, Scope::Transient)?;
    Ok(Content::Image(Image {
        atlas: atlas.to_string(),
        sprite,
        pages,
        clip: 0,
        time: Duration::ZERO,
    }))
}

/// The sprite `name` of the project's atlas file `atlas`, and the pages its
/// frames are on, loading in `scope`: the transient scope for a preview,
/// the level scope for the level editor's tile sets.
pub(crate) fn sprite_of(
    atlas: &str,
    name: &str,
    server: &mut AssetServer,
    scope: Scope,
) -> Result<(AtlasSprite, Pages), String> {
    let handle = server
        .load_now_in::<Atlas>(&in_project(atlas), scope, &mut FinalizeCtx::new())
        .map_err(|error| format!("the atlas `{atlas}` cannot be loaded: {error}"))?;
    let loaded = server
        .get(handle)
        .ok_or_else(|| format!("the atlas `{atlas}` is not loaded"))?;
    let sprite = loaded
        .sprite(name)
        .cloned()
        .ok_or_else(|| format!("the atlas `{atlas}` has no sprite `{name}`"))?;
    let mut paths: Vec<Option<String>> = vec![None; loaded.pages().len()];
    for frame in sprite.frames() {
        if let (Some(slot), Some(page)) = (paths.get_mut(frame.page()), loaded.page(frame)) {
            *slot = Some(page.path().to_string());
        }
    }
    let pages = paths
        .into_iter()
        .map(|path| {
            path.map(|path| {
                let texture = server.load_in(&in_project(&path), scope);
                (texture, path)
            })
        })
        .collect();
    Ok((sprite, pages))
}

/// The preview of the project's font file `file`.
fn font(file: &str, cx: &mut Opening<'_>) -> Result<Content, String> {
    let handle = cx
        .server
        .load_now_in::<Font>(&in_project(file), Scope::Transient, &mut FinalizeCtx::new())
        .map_err(|error| format!("the font `{file}` cannot be loaded: {error}"))?;
    let font = cx
        .server
        .get(handle)
        .cloned()
        .ok_or_else(|| format!("the font `{file}` is not loaded"))?;
    let (sprite, pages) = sprite_of(font.atlas(), font.sprite(), cx.server, Scope::Transient)?;
    Ok(Content::Font(FontSample {
        font,
        sprite,
        pages,
        placed: Vec::new(),
    }))
}

/// The frame of its sprite that `clip` shows `time` after it starts: it
/// loops, or stops on its last frame.
pub(crate) fn clip_frame(clip: &AtlasClip, time: Duration) -> usize {
    let frames = clip.frames();
    let total: u128 = frames.iter().map(|frame| frame.duration().as_nanos()).sum();
    let Some(last) = frames.last() else {
        return 0;
    };
    let mut at = time.as_nanos();
    if total == 0 {
        return frames[0].frame();
    }
    if clip.is_looping() {
        at %= total;
    } else if at >= total {
        return last.frame();
    }
    let mut end = 0;
    for frame in frames {
        end += frame.duration().as_nanos();
        if at < end {
            return frame.frame();
        }
    }
    last.frame()
}

/// The largest whole zoom, up to [`MAX_ZOOM`] and at least 1, at which
/// `size` fits in `room`.
pub(crate) fn zoom(size: Vec2, room: Vec2) -> f32 {
    if !(size.x > 0.0 && size.y > 0.0) {
        return 1.0;
    }
    let fits = (room.x / size.x).min(room.y / size.y).floor();
    if fits.is_nan() {
        1.0
    } else {
        fits.clamp(1.0, MAX_ZOOM)
    }
}

/// A box of `size` at `zoom`, in a box of the whole width at the cursor,
/// with room for at most `room_height`: the box, and the image's place in
/// its middle.
fn image_box(ui: &mut Ui<'_>, size: Vec2, room_height: f32) -> (Rect, f32) {
    let width = ui.bounds().width() - 2.0 * FRAME_PADDING;
    let room = Vec2::new(width, room_height.max(MIN_ROOM) - 2.0 * FRAME_PADDING);
    let zoom = zoom(size, room);
    let height = (size.y * zoom + 2.0 * FRAME_PADDING).ceil();
    let rect = ui.space(None, height);
    ui.paint_rect(rect, theme::RAISED);
    let at = Vec2::new(
        (rect.center().x - size.x * zoom * 0.5).floor(),
        rect.min.y + FRAME_PADDING,
    );
    (Rect::from_min_size(at, size * zoom), zoom)
}

/// The height left in the area below the cursor.
fn room_below(ui: &mut Ui<'_>, keep: f32) -> f32 {
    let top = ui.space(None, 0.0).min.y;
    ui.bounds().max.y - top - keep
}

impl Image {
    /// The frame shown: the clip's at its time, or the first.
    pub(crate) fn frame(&self) -> usize {
        self.sprite
            .clips()
            .get(self.clip)
            .map_or(0, |clip| clip_frame(clip, self.time))
    }

    fn show(&mut self, ui: &mut Ui<'_>, style: &Style, server: &AssetServer, dt: Duration) {
        self.time = self.time.saturating_add(dt);
        let frames = self.sprite.frames().len();
        let cell = self
            .sprite
            .frame(0)
            .map_or(Vec2::ZERO, |frame| frame.source_size().as_vec2());
        ui.label_colored(
            style.text_secondary,
            format_args!(
                "{} × {} px · frames {frames} · in `{}`",
                cell.x, cell.y, self.atlas
            ),
        );
        if let Some(tile) = self.sprite.tile_size() {
            ui.label_colored(
                style.text_secondary,
                format_args!(
                    "Tiles {} × {} px · {} across, {} down",
                    tile.x,
                    tile.y,
                    cell.x as u32 / tile.x.max(1),
                    cell.y as u32 / tile.y.max(1)
                ),
            );
        }
        if let Some(pivot) = self.sprite.pivot() {
            ui.label_colored(
                style.text_secondary,
                format_args!("Pivot ({}, {})", pivot.x, pivot.y),
            );
        }
        if !self.sprite.clips().is_empty() {
            let names: Vec<&str> = self.sprite.clips().iter().map(AtlasClip::name).collect();
            let before = self.clip;
            ui.tabs(&mut self.clip, &names);
            if self.clip != before {
                self.time = Duration::ZERO;
            }
        }
        pages_state(ui, style, server, &self.pages);
        let index = self.frame();
        let room = room_below(ui, ui.row_height());
        let (place, zoom) = image_box(ui, cell, room);
        if let Some(frame) = self.sprite.frame(index)
            && !frame.is_empty()
            && let Some(Some((texture, _))) = self.pages.get(frame.page())
        {
            let at = place.min + frame.offset().as_vec2() * zoom;
            let rect = Rect::from_min_size(at, frame.size().as_vec2() * zoom);
            ui.paint_image(rect, *texture, frame.uv(), Color::WHITE);
        }
        if let Some(tile) = self.sprite.tile_size() {
            tile_grid(ui, style, place, tile.as_vec2() * zoom);
        }
        if let Some(pivot) = self.sprite.pivot() {
            let at = (place.min + pivot * zoom).floor();
            ui.paint_line(
                at - Vec2::new(3.0, 0.0),
                at + Vec2::new(3.0, 0.0),
                style.accent,
            );
            ui.paint_line(
                at - Vec2::new(0.0, 3.0),
                at + Vec2::new(0.0, 3.0),
                style.accent,
            );
        }
        if let Some(clip) = self.sprite.clips().get(self.clip) {
            let length: Duration = clip.frames().iter().map(|frame| frame.duration()).sum();
            ui.label_colored(
                style.text_muted,
                format_args!(
                    "Frame {} of {frames} · {} ms, {}",
                    index + 1,
                    length.as_millis(),
                    if clip.is_looping() { "looping" } else { "once" }
                ),
            );
        }
    }
}

/// Lines across `place` between its tiles of `tile`.
fn tile_grid(ui: &mut Ui<'_>, style: &Style, place: Rect, tile: Vec2) {
    if !(tile.x >= 2.0 && tile.y >= 2.0) {
        return;
    }
    let mut x = place.min.x + tile.x;
    while x < place.max.x - 0.5 {
        ui.paint_line(
            Vec2::new(x, place.min.y),
            Vec2::new(x, place.max.y - 1.0),
            style.line,
        );
        x += tile.x;
    }
    let mut y = place.min.y + tile.y;
    while y < place.max.y - 0.5 {
        ui.paint_line(
            Vec2::new(place.min.x, y),
            Vec2::new(place.max.x - 1.0, y),
            style.line,
        );
        y += tile.y;
    }
}

/// A line for each page that is still loading or failed.
fn pages_state(
    ui: &mut Ui<'_>,
    style: &Style,
    server: &AssetServer,
    pages: &[Option<(Handle<Texture>, String)>],
) {
    for (texture, path) in pages.iter().flatten() {
        match server.state(*texture) {
            Some(LoadState::Loaded) => {}
            Some(LoadState::Failed) => {
                let why = server
                    .error(*texture)
                    .map_or_else(String::new, ToString::to_string);
                ui.label_colored(
                    style.error,
                    format_args!("The page `{path}` cannot be loaded: {why}"),
                );
            }
            _ => ui.label_colored(style.text_muted, format_args!("Loading the page `{path}`.")),
        }
    }
}

impl FontSample {
    fn show(&mut self, ui: &mut Ui<'_>, style: &Style, server: &AssetServer) {
        let line = self.font.line_height().max(1) as f32;
        ui.label_colored(
            style.text_secondary,
            format_args!(
                "{} · {} · line {} px · base {} px",
                if self.font.face().is_empty() {
                    "no face name"
                } else {
                    self.font.face()
                },
                size_text(self.font.size()),
                self.font.line_height(),
                self.font.base()
            ),
        );
        pages_state(ui, style, server, &self.pages);
        // Pixel fonts at a whole zoom, to about the body's line.
        let zoom = (ui.line_height(TextStyle::Body) / line)
            .ceil()
            .clamp(1.0, 4.0);
        let mut layout = TextLayout::default();
        layout.markup = false;
        for text in SAMPLE {
            let row = ui.space(None, (line * zoom).ceil() + 4.0);
            if !row.intersects(ui.bounds()) {
                continue;
            }
            // `layout` appends to what it is given.
            self.placed.clear();
            self.font.layout(text, &layout, &mut self.placed);
            for placed in &self.placed {
                let Some(frame) = placed
                    .glyph
                    .frame()
                    .and_then(|index| self.sprite.frame(index))
                else {
                    continue;
                };
                let Some(Some((texture, _))) = self.pages.get(frame.page()) else {
                    continue;
                };
                if frame.is_empty() {
                    continue;
                }
                let at = row.min
                    + (placed.position.as_vec2() + frame.offset().as_vec2()) * zoom
                    + Vec2::new(0.0, 2.0);
                let rect = Rect::from_min_size(at, frame.size().as_vec2() * zoom);
                ui.paint_image(rect, *texture, frame.uv(), style.text);
            }
        }
    }
}

/// A sound's length, its channels and its rate, as a line.
fn sound_line(seconds: f64, channels: u8, rate: u32) -> String {
    let channels = match channels {
        1 => "mono".to_string(),
        2 => "stereo".to_string(),
        n => format!("{n} channels"),
    };
    format!("{seconds:.2} s · {channels} · {rate} Hz")
}

/// The loudest sample of each of [`PEAKS`] columns of `samples`, of
/// `channels` interleaved.
pub(crate) fn peaks(samples: &[f32], channels: usize) -> Vec<f32> {
    let frames = samples.len() / channels.max(1);
    if frames == 0 {
        return Vec::new();
    }
    let columns = PEAKS.min(frames);
    (0..columns)
        .map(|column| {
            let from = column * frames / columns * channels.max(1);
            let to = (column + 1) * frames / columns * channels.max(1);
            samples[from..to]
                .iter()
                .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
        })
        .collect()
}

impl Sounding {
    fn show(&mut self, ui: &mut Ui<'_>, style: &Style, server: &AssetServer, audio: &Audio) {
        let Some(sound) = loaded(ui, style, server, self.sound, &self.file) else {
            return;
        };
        let data = sound.data();
        let rate = data.sample_rate();
        let seconds = data.frames() as f64 / f64::from(rate.max(1));
        ui.label_colored(
            style.text_secondary,
            sound_line(seconds, data.channels(), rate),
        );
        if self.peaks.is_empty() {
            self.peaks = peaks(data.samples(), usize::from(data.channels()));
        }
        let mut plot = Plot::new(0.0..=1.0);
        plot.height = 60.0;
        ui.plot("##waveform", self.peaks.iter().copied(), plot);
        ui.horizontal(|ui| {
            if ui.button("Play").clicked {
                if let Some(voice) = self.voice.take() {
                    audio.stop(voice, FADE_MS);
                }
                self.voice = Some(audio.play_sound(sound, PlayParams::default()));
            }
            if ui.button("Stop").clicked
                && let Some(voice) = self.voice.take()
            {
                audio.stop(voice, FADE_MS);
            }
        });
    }
}

impl Playing {
    fn show(&mut self, ui: &mut Ui<'_>, style: &Style, server: &AssetServer, audio: &Audio) {
        let Some(music) = loaded(ui, style, server, self.music, &self.file) else {
            return;
        };
        let header = music.data().header();
        let seconds = f64::from(header.samples) / f64::from(header.sample_rate.max(1));
        ui.label_colored(
            style.text_secondary,
            sound_line(seconds, header.channels, header.sample_rate),
        );
        ui.horizontal(|ui| {
            if ui.button("Play").clicked {
                audio.play_track(music, FADE_MS);
                self.playing = true;
            }
            if ui.button("Stop").clicked && self.playing {
                audio.stop_music(FADE_MS);
                self.playing = false;
            }
        });
        if self.playing {
            ui.label_colored(style.text_muted, "Playing on the music bus, looped.");
        }
    }
}

/// The asset under `handle`, once loaded; while it loads, or if it failed,
/// a line that says so.
fn loaded<'s, T: nadir::assets::Asset>(
    ui: &mut Ui<'_>,
    style: &Style,
    server: &'s AssetServer,
    handle: Handle<T>,
    file: &str,
) -> Option<&'s T> {
    match server.state(handle) {
        Some(LoadState::Loaded) => server.get(handle),
        Some(LoadState::Failed) => {
            let why = server
                .error(handle)
                .map_or_else(String::new, ToString::to_string);
            ui.label_colored(
                style.error,
                format_args!("`{file}` cannot be loaded: {why}"),
            );
            None
        }
        _ => {
            ui.label_colored(style.text_muted, format_args!("Loading `{file}`."));
            None
        }
    }
}

/// A BMFont size in words: BMFont writes it negative when the font was
/// rendered to make its glyphs, not its cells, that many pixels high.
pub(crate) fn size_text(size: i32) -> String {
    if size < 0 {
        format!("size {} px by its glyphs' height", size.unsigned_abs())
    } else {
        format!("size {size} px")
    }
}

/// `value` as compact JSON, cut to [`MAX_VALUE`] characters.
pub(crate) fn value_text(value: &Value) -> String {
    let mut text = json::to_string_compact(value);
    if let Some((cut, _)) = text.char_indices().nth(MAX_VALUE) {
        text.truncate(cut);
        text.push('…');
    }
    text
}

impl PrefabFields {
    /// The fields of `prefab`, the file `file`, through the types of
    /// `registry`.
    pub(crate) fn of(
        file: &str,
        prefab: &prefab::PrefabFile,
        registry: Option<&TypeRegistry>,
    ) -> Self {
        let components = prefab
            .components
            .iter()
            .map(
                |(name, value)| match registry.and_then(|registry| registry.get(name)) {
                    Some(registration) => {
                        let make = |value: &Value| {
                            registration.from_value(value, &mut ReflectContext::new(file))
                        };
                        known(name, value, make)
                    }
                    None => ComponentFields {
                        name: name.clone(),
                        known: false,
                        rows: raw_rows(value),
                        note: None,
                    },
                },
            )
            .collect();
        Self {
            file: file.to_string(),
            extends: prefab.extends.clone(),
            components,
        }
    }

    fn show(&self, ui: &mut Ui<'_>, style: &Style) {
        ui.label_colored(style.text_secondary, format_args!("In `{}`", self.file));
        if let Some(base) = &self.extends {
            ui.label_colored(
                style.text_secondary,
                format_args!("Extends the prefab `{base}`, whose components it changes."),
            );
        }
        if self.components.is_empty() {
            ui.label_colored(style.text_muted, "No components.");
        }
        for (index, component) in self.components.iter().enumerate() {
            let whose = if component.known {
                "the engine's"
            } else {
                "the game's"
            };
            ui.eyebrow(format_args!("{} · {whose}", component.name));
            if component.rows.is_empty() {
                ui.label_colored(style.text_muted, "No fields.");
            }
            ui.with_id(index, |ui| {
                for (row_index, row) in component.rows.iter().enumerate() {
                    field_row(ui, style, row_index, row);
                }
            });
            if let Some(note) = &component.note {
                ui.label_colored(style.text_muted, note);
            }
        }
    }
}

/// A component of a type the studio knows, which `make` makes from a
/// value: a struct's fields, each with the file's value or its default's,
/// and the file's members it lacks, the whole checked; for another kind, or a type reflected
/// by hand, whose fields reflection does not list (the engine's `Sprite`,
/// `Animator` and `Collider`, ADR-0038), the file's members or its whole
/// value, checked as far as the studio can.
fn known(
    name: &str,
    value: &Value,
    make: impl Fn(&Value) -> Result<Box<dyn Reflect>, ReflectError>,
) -> ComponentFields {
    let mut fields = ComponentFields {
        name: name.to_string(),
        known: true,
        rows: Vec::new(),
        note: None,
    };
    // A struct made from no members is its default, with no asset or
    // resource to read: its fields, their types and docs.
    match (make(&Value::Object(Vec::new())), value) {
        (Ok(default), Value::Object(members)) if default.kind() == ReflectKind::Struct => {
            let mut cx = ReflectContext::new(name);
            for (index, info) in default.fields().iter().enumerate() {
                let given = members.iter().find(|(key, _)| key == info.name);
                let (value, origin) = match given {
                    Some((_, value)) => (value_text(value), Origin::File),
                    None => (
                        default
                            .field(index)
                            .map_or_else(String::new, |field| value_text(&field.to_value(&mut cx))),
                        Origin::Default,
                    ),
                };
                fields.rows.push(FieldRow {
                    name: info.name.to_string(),
                    type_name: info.type_name.to_string(),
                    value,
                    origin,
                    doc: info.doc.trim().to_string(),
                });
            }
            for (key, value) in members {
                if default.fields().iter().all(|info| info.name != key) {
                    fields.rows.push(FieldRow {
                        name: key.clone(),
                        type_name: String::new(),
                        value: value_text(value),
                        origin: Origin::NotAField,
                        doc: String::new(),
                    });
                }
            }
            fields.note = checked(name, make(value));
        }
        (Ok(default), _) if default.kind() == ReflectKind::Struct => {
            fields.rows.push(whole(value));
            fields.note = Some(format!(
                "`{name}` is a struct, but the file gives no object."
            ));
        }
        _ => {
            fields.rows = raw_rows(value);
            fields.note = checked(name, make(value));
        }
    }
    fields
}

/// What the check of a component of the type `name` found, `made` from the
/// file's value: its variants, or how far the studio could check it, or
/// why the value does not fit the type.
fn checked(name: &str, made: Result<Box<dyn Reflect>, ReflectError>) -> Option<String> {
    match made {
        Ok(made) if !made.variants().is_empty() => {
            Some(format!("One of {}.", made.variants().join(", ")))
        }
        Ok(_) => None,
        // The game's atlases, clips and collision layers: the studio has
        // none of them (ADR-0110).
        Err(ReflectError {
            kind: ReflectErrorKind::NoContext { needs },
            path,
            ..
        }) => Some(if path.is_empty() {
            format!("Not checked: the game reads it with {needs}.")
        } else {
            format!("Checked up to `{path}`: the game reads that with {needs}.")
        }),
        Err(error) => Some(format!("It does not fit `{name}`: {error}.")),
    }
}

/// A row of a component's whole value.
fn whole(value: &Value) -> FieldRow {
    FieldRow {
        name: "value".to_string(),
        type_name: String::new(),
        value: value_text(value),
        origin: Origin::Whole,
        doc: String::new(),
    }
}

/// The rows of a component the studio does not know: an object's members,
/// or the whole value.
fn raw_rows(value: &Value) -> Vec<FieldRow> {
    match value {
        Value::Object(members) => members
            .iter()
            .map(|(key, value)| FieldRow {
                name: key.clone(),
                type_name: String::new(),
                value: value_text(value),
                origin: Origin::File,
                doc: String::new(),
            })
            .collect(),
        _ => vec![whole(value)],
    }
}

/// A field's row: its name, its type, and its value, in the color of where
/// the value comes from; its doc as the row's tooltip.
fn field_row(ui: &mut Ui<'_>, style: &Style, index: usize, row: &FieldRow) {
    let rect = ui.space(None, ui.row_height());
    if !rect.intersects(ui.bounds()) {
        return;
    }
    let y = centered(rect, ui.line_height(TextStyle::Mono));
    let name_width = (rect.width() * 0.25).clamp(80.0, 200.0);
    let type_width = (rect.width() * 0.2).clamp(60.0, 160.0);
    let x = rect.min.x;
    ui.paint_text(Vec2::new(x, y), TextStyle::Mono, style.text, &row.name);
    ui.paint_text(
        Vec2::new(x + name_width, y),
        TextStyle::Mono,
        style.text_muted,
        &row.type_name,
    );
    let (color, value): (Color, &dyn Display) = match row.origin {
        Origin::File | Origin::Whole => (style.text_secondary, &row.value),
        Origin::Default => (style.text_muted, &Defaulted(&row.value)),
        Origin::NotAField => (style.error, &NotAField(&row.value)),
    };
    ui.paint_text(
        Vec2::new(x + name_width + type_width, y),
        TextStyle::Mono,
        color,
        value,
    );
    if !row.doc.is_empty() {
        ui.hit(format_args!("##field {index}"), rect);
        ui.tooltip(&row.doc);
    }
}

/// A default's value, as a row shows it.
struct Defaulted<'a>(&'a str);

impl Display for Defaulted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (default)", self.0)
    }
}

/// A member that is not a field, as a row shows it.
struct NotAField<'a>(&'a str);

impl Display for NotAField<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (not a field)", self.0)
    }
}

impl Lines {
    /// `value`'s lines: an object's members and an array's items each on
    /// a line of their own, below the line of what holds them.
    pub(crate) fn of(value: &Value) -> Self {
        let mut lines = Self::default();
        lines.push_value(0, None, value);
        lines
    }

    fn push(&mut self, depth: u32, text: String) {
        if self.lines.len() < MAX_LINES {
            self.lines.push((depth, text));
        } else {
            self.more += 1;
        }
    }

    /// The line of `value`, named `name`, and the lines of what it holds.
    /// KBJ's reader bounds the depth, so the recursion is bounded too.
    fn push_value(&mut self, depth: u32, name: Option<String>, value: &Value) {
        let label = |text: &str| match &name {
            Some(name) => format!("{name}: {text}"),
            None => text.to_string(),
        };
        match value {
            Value::Object(members) if !members.is_empty() => {
                self.push(depth, label(&format!("{{{}}}", members.len())));
                for (key, member) in members {
                    self.push_value(depth + 1, Some(key.clone()), member);
                }
            }
            Value::Array(items) if !items.is_empty() => {
                self.push(depth, label(&format!("[{}]", items.len())));
                for (index, item) in items.iter().enumerate() {
                    self.push_value(depth + 1, Some(format!("[{index}]")), item);
                }
            }
            _ => self.push(depth, label(&value_text(value))),
        }
    }

    fn show(&self, ui: &mut Ui<'_>, style: &Style) {
        let indent = ui.text_width(TextStyle::Mono, "  ");
        for (depth, text) in &self.lines {
            let row = ui.space(None, ui.row_height());
            if !row.intersects(ui.bounds()) {
                continue;
            }
            let y = centered(row, ui.line_height(TextStyle::Mono));
            let x = row.min.x + indent * *depth as f32;
            ui.paint_text(Vec2::new(x, y), TextStyle::Mono, style.text_secondary, text);
        }
        if self.more > 0 {
            ui.label_colored(
                style.text_muted,
                format_args!("And {} more lines.", self.more),
            );
        }
    }
}

/// The levels of the LDtk project `path` below `assets`, from its file and
/// the files of the levels it keeps apart.
fn levels(assets: &Path, path: &str) -> Result<Vec<LevelSummary>, String> {
    let limits = Limits::default();
    let file = assets.join(path);
    let text = read_text(&file, limits).map_err(|why| format!("`{path}` {why}"))?;
    let project = ldtk::parse_project(&text, limits)
        .map_err(|error| format!("`{path}` cannot be read: {error}"))?;
    let folder = file.parent().unwrap_or(assets);
    Ok(project
        .levels
        .iter()
        .map(|level| {
            let mut summary = LevelSummary {
                name: level.identifier.clone(),
                size: (level.width, level.height),
                layers: Vec::new(),
                entities: BTreeMap::new(),
                error: None,
            };
            let apart;
            let layers = match (&level.layers, &level.external_path) {
                (Some(layers), _) => Some(layers),
                (None, Some(external)) => match level_file(folder, external, &project, limits) {
                    Ok(level) => {
                        apart = level;
                        apart.layers.as_ref()
                    }
                    Err(why) => {
                        summary.error = Some(why);
                        None
                    }
                },
                (None, None) => None,
            };
            for layer in layers.into_iter().flatten() {
                summary.layers.push(layer_line(layer));
                for entity in &layer.entities {
                    *summary
                        .entities
                        .entry(entity.identifier.clone())
                        .or_default() += 1;
                }
            }
            summary
        })
        .collect())
}

/// The level in the file `external`, relative to `folder`: one below it,
/// with no `..`, as LDtk writes a project's level files beside it.
fn level_file(
    folder: &Path,
    external: &str,
    project: &ldtk::Project,
    limits: Limits,
) -> Result<ldtk::Level, String> {
    let relative = Path::new(external);
    if !relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(format!(
            "its level file `{external}` is not below the project's folder"
        ));
    }
    let text =
        read_text(&folder.join(relative), limits).map_err(|why| format!("`{external}` {why}"))?;
    ldtk::parse_level(&text, project, limits)
        .map_err(|error| format!("`{external}` cannot be read: {error}"))
}

/// The text of the file at `path`, within `limits`, or why not, as words
/// that follow its name.
pub(crate) fn read_text(path: &Path, limits: Limits) -> Result<String, String> {
    let bytes = read_bounded(path, limits.max_decoded_bytes)
        .map_err(|error| format!("cannot be read: {error}"))?;
    String::from_utf8(bytes).map_err(|_| "is not UTF-8".to_string())
}

/// A layer as its summary's line: its identifier, its kind, and what it
/// holds.
fn layer_line(layer: &LayerInstance) -> String {
    let holds = match layer.kind {
        LayerKind::Entities => format!("entities, {}", layer.entities.len()),
        LayerKind::IntGrid => format!(
            "IntGrid, {} × {} cells, {} set",
            layer.columns,
            layer.rows,
            layer.int_grid.iter().filter(|&&cell| cell != 0).count()
        ),
        LayerKind::Tiles => format!("tiles, {}", layer.grid_tiles.len()),
        LayerKind::AutoLayer => format!("auto-layer, {} tiles", layer.auto_layer_tiles.len()),
        // A kind of a later LDtk reader, which this studio does not know.
        _ => format!(
            "{} tiles, {} entities",
            layer.grid_tiles.len() + layer.auto_layer_tiles.len(),
            layer.entities.len()
        ),
    };
    format!("{}: {holds}", layer.identifier)
}

/// Each level's summary.
fn show_levels(ui: &mut Ui<'_>, style: &Style, levels: &[LevelSummary]) {
    if levels.is_empty() {
        ui.label_colored(style.text_muted, "No levels.");
    }
    for level in levels {
        ui.eyebrow(&level.name);
        ui.label_colored(
            style.text_secondary,
            format_args!("{} × {} px", level.size.0, level.size.1),
        );
        if let Some(error) = &level.error {
            ui.label_colored(style.error, error);
        }
        for layer in &level.layers {
            mono_line(ui, style.text_secondary, layer);
        }
        if !level.entities.is_empty() {
            let mut entities = String::new();
            for (index, (name, count)) in level.entities.iter().enumerate() {
                if index > 0 {
                    entities.push_str(", ");
                }
                entities.push_str(&format!("{name} × {count}"));
            }
            mono_line(ui, style.text_muted, entities);
        }
    }
}

#[cfg(test)]
mod tests;
