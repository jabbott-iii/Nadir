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

//! The level editor's inspector, beside its canvas: the level's files and
//! whether its edits are saved; its layers, each shown or hidden, and the
//! tools of the one picked; the tiles of its tile set, its IntGrid's
//! values, or the project's entities; the entity picked and its fields,
//! each beside what it overrides in the entity's prefab; the level's size;
//! and the view.

use nadir_codec::json::Value;
use nadir_codec::ldtk::LayerKind;
use nadir_core::{Color, Rect, Vec2};
use nadir_debug::{Style, TextStyle, Ui};

use super::canvas::value_color;
use super::edit::{self, FieldKind, PrefabValue};
use super::{Editable, Editor};
use crate::preview::value_text;
use crate::shell::{centered, mono_line};
use crate::theme;

/// What the user asked of the inspector that the shell carries out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Close the level.
    Close,
    /// Save the edits, then do what was asked.
    SaveAndGo,
    /// Lose the edits, and do what was asked.
    Discard,
    /// Do nothing of what was asked.
    Stay,
}

/// The most a tile set's image is magnified in the inspector.
const MAX_ZOOM: f32 = 4.0;

/// Draws the inspector of `editor` in `ui`, asking `question`, if the
/// shell asks one, before the level is left; what the user asked of the
/// shell.
pub(crate) fn show(
    editor: &mut Editor,
    ui: &mut Ui<'_>,
    style: &Style,
    question: Option<&str>,
) -> Option<Action> {
    ui.paint_rect(ui.bounds(), theme::PANEL);
    let mut action = files(editor, ui, style);
    if let Some(question) = question {
        wrapped(ui, style.busy, question);
        ui.horizontal(|ui| {
            if ui.button("Save and go on").clicked {
                action = Some(Action::SaveAndGo);
            }
            if ui.button("Discard edits").clicked {
                action = Some(Action::Discard);
            }
            if ui.button("Stay").clicked {
                action = Some(Action::Stay);
            }
        });
    }
    layers(editor, ui, style);
    tools(editor, ui);
    let layer = editor.layers().get(editor.layer).map(Editable::of);
    match layer {
        Some(Editable::Tiles) => tiles(editor, ui, style),
        Some(Editable::Cells) => values(editor, ui, style),
        Some(Editable::Entities) => {
            definitions(editor, ui, style);
            entity(editor, ui, style);
        }
        Some(Editable::No(_)) | None => {}
    }
    size(editor, ui);
    view(editor, ui, style);
    action
}

/// The level's name and files, whether they hold its edits, the buttons
/// that save, undo, redo, reload and close, and what happened last.
fn files(editor: &mut Editor, ui: &mut Ui<'_>, style: &Style) -> Option<Action> {
    let mut action = None;
    ui.heading(&editor.level.identifier);
    mono_line(ui, style.text_secondary, &editor.path);
    if let Some(path) = &editor.level_path {
        mono_line(ui, style.text_secondary, path);
    }
    let (undo, redo) = editor.history();
    if editor.is_dirty() {
        ui.label_colored(
            style.busy,
            format_args!("Edits not saved · {undo} to undo, {redo} to redo"),
        );
    } else {
        ui.label_colored(
            style.text_muted,
            format_args!("Saved · {undo} to undo, {redo} to redo"),
        );
    }
    ui.horizontal(|ui| {
        if ui.button("Save").clicked {
            // The editor says why, if it was not saved.
            let _ = editor.save();
        }
        if ui.button("Undo").clicked {
            editor.undo();
        }
        if ui.button("Redo").clicked {
            editor.redo();
        }
    });
    ui.horizontal(|ui| {
        if editor.stale && ui.button("Reload").clicked {
            // The editor says why, if it cannot be.
            let _ = editor.reload();
        }
        if ui.button("Close").clicked {
            action = Some(Action::Close);
        }
    });
    if let Some(message) = &editor.message {
        let color = if message.error { style.error } else { style.ok };
        wrapped(ui, color, &message.text);
    }
    action
}

/// The level's layers, the top-most first: a box that shows or hides each
/// on the canvas, and a row that picks it.
fn layers(editor: &mut Editor, ui: &mut Ui<'_>, style: &Style) {
    ui.eyebrow("Layers");
    for index in 0..editor.layers().len() {
        let row = ui.space(None, ui.row_height());
        let side = row.height();
        let mark = Rect::from_min_size(row.min, Vec2::splat(side));
        let rest = Rect::new(Vec2::new(mark.max.x, row.min.y), row.max);
        let shown = ui.hit(format_args!("##shown {index}"), mark);
        if shown.clicked
            && let Some(hidden) = editor.hidden.get_mut(index)
        {
            *hidden = !*hidden;
        }
        let picked = ui.hit(format_args!("##layer {index}"), rest);
        if picked.clicked {
            editor.pick_layer(index);
        }
        if index == editor.layer {
            ui.paint_rect(row, style.row_selected);
        } else if picked.hovered || shown.hovered {
            ui.paint_rect(row, style.row_hover);
        }
        let inner = Rect::new(mark.min + Vec2::splat(5.0), mark.max - Vec2::splat(5.0));
        ui.paint_outline(inner, style.line_strong);
        if !editor.hidden.get(index).copied().unwrap_or(false) {
            let dot = Rect::new(inner.min + Vec2::splat(2.0), inner.max - Vec2::splat(2.0));
            ui.paint_rect(dot, style.accent);
        }
        let layer = &editor.layers()[index];
        let y = centered(row, ui.line_height(TextStyle::Body));
        let mut x = rest.min.x + 4.0;
        x += ui.paint_text(
            Vec2::new(x, y),
            TextStyle::Body,
            style.text,
            &layer.identifier,
        );
        let kind = kind_name(layer.kind);
        x += ui.paint_text(
            Vec2::new(x, y),
            TextStyle::Body,
            style.text_muted,
            format_args!(" · {kind}"),
        );
        if let Editable::No(reason) = Editable::of(layer) {
            ui.paint_text(
                Vec2::new(x, y),
                TextStyle::Body,
                style.text_muted,
                format_args!(" · {reason}"),
            );
        }
    }
}

/// A layer's kind, as LDtk names it.
fn kind_name(kind: LayerKind) -> &'static str {
    match kind {
        LayerKind::IntGrid => "IntGrid",
        LayerKind::Tiles => "Tiles",
        LayerKind::Entities => "Entities",
        LayerKind::AutoLayer => "AutoLayer",
        // A kind of a later LDtk reader, which this studio does not know.
        _ => "another kind",
    }
}

/// The tools of the layer picked, as tabs.
fn tools(editor: &mut Editor, ui: &mut Ui<'_>) {
    let Some(layer) = editor.layers().get(editor.layer) else {
        return;
    };
    let tools = Editable::of(layer).tools();
    let mut names = [""; 5];
    for (name, tool) in names.iter_mut().zip(tools) {
        *name = tool.name();
    }
    let count = tools.len().min(names.len());
    let mut picked = tools
        .iter()
        .position(|&tool| tool == editor.tool)
        .unwrap_or(0);
    ui.eyebrow("Tools");
    ui.tabs(&mut picked, &names[..count]);
    if let Some(&tool) = tools.get(picked) {
        editor.tool = tool;
    }
}

/// The tile set of the layer picked, its tiles to pick from: the one
/// picked outlined.
fn tiles(editor: &mut Editor, ui: &mut Ui<'_>, style: &Style) {
    ui.eyebrow("Tiles");
    let Some(tileset) = editor.tileset_of(editor.layer) else {
        ui.label_colored(style.text_muted, "The layer has no tile set.");
        return;
    };
    let image = match editor.images.get(&tileset.uid) {
        Some(Ok(image)) => image,
        Some(Err(why)) => {
            wrapped(
                ui,
                style.error,
                &format!("Its image cannot be shown: {why}."),
            );
            return;
        }
        None => {
            ui.label_colored(style.text_muted, "Its image is loading.");
            return;
        }
    };
    let Some(frame) = image.sprite.frame(0) else {
        return;
    };
    mono_line(
        ui,
        style.text_muted,
        format_args!("{} in `{}`", tileset.identifier, image.atlas),
    );
    let source = frame.source_size().as_vec2();
    let room = ui.content_width();
    let fits = room / source.x.max(1.0);
    let zoom = if fits >= 1.0 {
        fits.floor().min(MAX_ZOOM)
    } else {
        fits
    };
    let place = ui.space(None, (source.y * zoom).ceil());
    let place = Rect::from_min_size(place.min, source * zoom);
    ui.paint_rect(place, theme::RAISED);
    if let Some(Some((texture, _))) = image.pages.get(frame.page())
        && !frame.is_empty()
    {
        let at = place.min + frame.offset().as_vec2() * zoom;
        let rect = Rect::from_min_size(at, frame.size().as_vec2() * zoom);
        ui.paint_image(rect, *texture, frame.uv(), Color::WHITE);
    }
    let hit = ui.hit("##tiles", place);
    let tile_at = |at: Vec2| {
        let pixel = (at - place.min) / zoom;
        let step = (tileset.tile_size + tileset.spacing) as f32;
        let axis = |pixel: f32, count: u32| {
            let local = pixel - tileset.padding as f32;
            let index = (local / step).floor();
            let inside = local >= 0.0
                && index < count as f32
                && local - index * step < tileset.tile_size as f32;
            inside.then_some(index as u32)
        };
        let column = axis(pixel.x, tileset.columns)?;
        let row = axis(pixel.y, tileset.rows)?;
        Some(row * tileset.columns + column)
    };
    let hovered = hit.hovered.then(|| tile_at(ui.pointer())).flatten();
    let outline = |tile: u32| {
        tileset.tile_source(tile).map(|[x, y]| {
            Rect::from_min_size(
                place.min + Vec2::new(x as f32, y as f32) * zoom,
                Vec2::splat(tileset.tile_size as f32 * zoom),
            )
        })
    };
    if let Some(rect) = hovered.and_then(outline) {
        ui.paint_outline(rect, style.text_secondary);
    }
    if let Some(rect) = editor.tile.and_then(outline) {
        ui.paint_outline(rect, style.accent);
        ui.paint_outline(
            Rect::new(rect.min + Vec2::ONE, rect.max - Vec2::ONE),
            style.accent,
        );
    }
    let picked = if hit.clicked { hovered } else { None };
    match editor.tile {
        Some(tile) => ui.label_colored(style.text_muted, format_args!("Tile {tile}")),
        None => ui.label_colored(style.text_muted, "Pick a tile to paint with."),
    }
    if let Some(tile) = picked {
        editor.tile = Some(tile);
    }
}

/// The IntGrid's values of the layer picked, a row each, to pick from.
fn values(editor: &mut Editor, ui: &mut Ui<'_>, style: &Style) {
    ui.eyebrow("Values");
    let Some(layer) = editor.layers().get(editor.layer) else {
        return;
    };
    let Some(def) = editor.project().layer(layer.layer_def) else {
        return;
    };
    let mut picked = None;
    for (index, value) in def.int_grid_values.iter().enumerate() {
        let (row, hit) = swatch_row(
            ui,
            style,
            format_args!("##value {index}"),
            value_color(value.value),
            editor.value == value.value,
        );
        if hit {
            picked = Some(value.value);
        }
        let name = value.identifier.as_deref().unwrap_or("");
        let y = centered(row, ui.line_height(TextStyle::Body));
        ui.paint_text(
            Vec2::new(row.min.x + row.height() + 4.0, y),
            TextStyle::Body,
            style.text,
            format_args!("{} {name}", value.value),
        );
    }
    if let Some(value) = picked {
        editor.value = value;
    }
}

/// A row with a swatch of `color` at its left, marked if `picked`; the
/// row, and whether it was clicked.
fn swatch_row(
    ui: &mut Ui<'_>,
    style: &Style,
    key: impl std::fmt::Display,
    color: Color,
    picked: bool,
) -> (Rect, bool) {
    let row = ui.space(None, ui.row_height());
    let hit = ui.hit(key, row);
    if picked {
        ui.paint_rect(row, style.row_selected);
    } else if hit.hovered {
        ui.paint_rect(row, style.row_hover);
    }
    let side = row.height();
    let swatch = Rect::new(
        row.min + Vec2::splat(5.0),
        row.min + Vec2::splat(side - 5.0),
    );
    ui.paint_rect(swatch, color);
    (row, hit.clicked)
}

/// The project's entities, a row each, to pick the one to place; and
/// whether one placed or moved snaps to the grid.
fn definitions(editor: &mut Editor, ui: &mut Ui<'_>, style: &Style) {
    ui.eyebrow("Entities");
    let mut picked = None;
    let count = editor.project().entities.len();
    for index in 0..count {
        let def = &editor.project().entities[index];
        let color = theme::VALUES[index % theme::VALUES.len()];
        let (row, hit) = swatch_row(
            ui,
            style,
            format_args!("##definition {index}"),
            color,
            editor.definition == Some(def.uid),
        );
        if hit {
            picked = Some(def.uid);
        }
        let def = &editor.project().entities[index];
        let y = centered(row, ui.line_height(TextStyle::Body));
        ui.paint_text(
            Vec2::new(row.min.x + row.height() + 4.0, y),
            TextStyle::Body,
            style.text,
            &def.identifier,
        );
    }
    if count == 0 {
        ui.label_colored(style.text_muted, "The project defines no entities.");
    }
    if picked.is_some() {
        editor.definition = picked;
    }
    ui.checkbox("Snap to the grid", &mut editor.snap);
}

/// The entity picked: its name, place and fields, each beside what it
/// overrides in the entity's prefab, and the button that deletes it.
fn entity(editor: &mut Editor, ui: &mut Ui<'_>, style: &Style) {
    editor.follow_fields();
    let Some((layer, index)) = editor.selected_entity() else {
        ui.label_colored(style.text_muted, "Pick an entity to edit its fields.");
        return;
    };
    let mut set = None;
    let mut apply = false;
    {
        let Editor {
            level,
            fields,
            prefabs,
            prefab_errors,
            ..
        } = &mut *editor;
        let Some(entity) = level
            .layers
            .as_ref()
            .and_then(|layers| layers.get(layer))
            .and_then(|layer| layer.entities.get(index))
        else {
            return;
        };
        ui.eyebrow("Entity");
        ui.label(&entity.identifier);
        mono_line(ui, style.text_muted, &entity.iid);
        mono_line(
            ui,
            style.text_secondary,
            format_args!(
                "px {}, {} · cell {}, {}",
                entity.px[0], entity.px[1], entity.cell[0], entity.cell[1]
            ),
        );
        let prefab = edit::snake_case(&entity.identifier);
        mono_line(ui, style.text_secondary, format_args!("prefab {prefab}"));
        if let Some(why) = prefab_errors.get(&prefab) {
            wrapped(ui, style.error, why);
        }
        if entity.fields.is_empty() {
            wrapped(
                ui,
                style.text_muted,
                "Its definition declares no fields: it spawns as its prefab is.",
            );
        }
        for (field, (instance, text)) in entity.fields.iter().zip(fields.iter_mut()).enumerate() {
            ui.with_id(field, |ui| {
                let kind = edit::field_kind(&instance.kind);
                match kind {
                    FieldKind::Bool => {
                        let mut value = matches!(instance.value, Value::Bool(true));
                        if ui.checkbox(&instance.identifier, &mut value).changed {
                            set = Some((field, Value::Bool(value)));
                        }
                    }
                    FieldKind::Other => {
                        mono_line(
                            ui,
                            style.text_secondary,
                            format_args!(
                                "{}: {}",
                                instance.identifier,
                                value_text(&instance.value)
                            ),
                        );
                        ui.label_colored(
                            style.text_muted,
                            "Edited in LDtk: a kind the studio does not edit.",
                        );
                    }
                    FieldKind::Int
                    | FieldKind::Float
                    | FieldKind::Text
                    | FieldKind::FilePath
                    | FieldKind::Enum => {
                        let response =
                            ui.text_input(format_args!("{}##field", instance.identifier), text);
                        if response.submitted || response.lost_focus {
                            apply = true;
                        }
                        if let Err(error) = edit::parse_field(kind, text) {
                            ui.label_colored(style.error, error.message());
                        }
                    }
                }
                let line = match edit::prefab_value(prefabs, &prefab, &instance.identifier) {
                    PrefabValue::Value(value) => (style.text_muted, format!("Prefab: {value}")),
                    PrefabValue::Default => {
                        (style.text_muted, "Prefab: the type's default".to_string())
                    }
                    PrefabValue::NotAnOverride => (
                        style.error,
                        "Not a `Component__field` name, which the cook refuses".to_string(),
                    ),
                    PrefabValue::Missing(why) => (style.text_muted, why),
                };
                wrapped(ui, line.0, &line.1);
            });
        }
    }
    if let Some((field, value)) = set {
        editor.set_field(field, value);
    }
    if apply {
        editor.apply_fields();
    }
    if ui.button("Delete the entity").clicked {
        editor.delete_selected();
    }
}

/// The level's size, as typed, and the button that resizes it.
fn size(editor: &mut Editor, ui: &mut Ui<'_>) {
    editor.follow_size();
    ui.eyebrow("Level size");
    let width = ui.text_input("Width##level width", &mut editor.size[0]);
    let height = ui.text_input("Height##level height", &mut editor.size[1]);
    if ui.button("Resize").clicked || width.submitted || height.submitted {
        editor.resize();
    }
}

/// The view's zoom, the buttons that change it, and where the pointer is.
fn view(editor: &mut Editor, ui: &mut Ui<'_>, style: &Style) {
    ui.eyebrow("View");
    let camera = &mut editor.camera;
    let middle = camera.room * 0.5;
    ui.horizontal(|ui| {
        if ui.button("Out").clicked {
            camera.zoom_by(-1, middle);
        }
        if ui.button("In").clicked {
            camera.zoom_by(1, middle);
        }
        if ui.button("Fit").clicked {
            camera.fitted = false;
        }
        ui.label_colored(
            style.text_secondary,
            format_args!("{}%", (camera.zoom * 100.0).round()),
        );
    });
    if let Some(at) = editor.hover {
        let px = at.floor();
        let cell = editor
            .layers()
            .get(editor.layer)
            .and_then(|layer| edit::cell_at(layer, at));
        match cell {
            Some([column, row]) => mono_line(
                ui,
                style.text_secondary,
                format_args!("px {}, {} · cell {column}, {row}", px.x, px.y),
            ),
            None => mono_line(
                ui,
                style.text_secondary,
                format_args!("px {}, {}", px.x, px.y),
            ),
        }
    }
}

/// `text` in `color`, its words in as many lines as the width takes.
pub(crate) fn wrapped(ui: &mut Ui<'_>, color: Color, text: &str) {
    let room = ui.content_width();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let mut end = rest.len();
        if ui.text_width(TextStyle::Body, rest) > room {
            // The most words that fit, or the first alone.
            end = rest.find(' ').unwrap_or(rest.len());
            for (at, _) in rest.match_indices(' ') {
                if ui.text_width(TextStyle::Body, &rest[..at]) > room {
                    break;
                }
                end = at;
            }
        }
        ui.label_colored(color, &rest[..end]);
        rest = rest[end..].trim_start();
    }
}
