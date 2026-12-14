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

//! A window's content: its layout and its widgets.

use std::fmt;
use std::hash::Hash;
use std::ops::RangeInclusive;

use nadir_core::hash::fnv1a64;
use nadir_core::{Color, Handle, Key, Rect, Vec2};
use nadir_render::Texture;

use crate::TextStyle;
use crate::edit::{Caret, apply};
use crate::id::{Id, split};
use crate::input::Edit;
use crate::ui::{DebugUi, Focus, Interaction, Layer, Popup};

/// Marks a `with_id` key apart from a widget's label.
const SCOPE: u64 = 0x7363_6f70_655f_6964;

/// A plot's height unless it says another.
const DEFAULT_PLOT_HEIGHT: f32 = 30.0;

/// How far a tooltip is from what it is about.
const TOOLTIP_GAP: f32 = 4.0;

/// How thick the rule under the tab picked is.
const TAB_RULE: f32 = 2.0;

/// What a widget did this frame.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Response {
    /// The pointer is over it, and no other widget is held.
    pub hovered: bool,
    /// It is held: the button went down on it and is not up yet, or went
    /// up this frame.
    pub active: bool,
    /// The button went down on it and up over it, the press and the
    /// release each where they happened.
    pub clicked: bool,
    /// Its value changed.
    pub changed: bool,
    /// A text field: Enter was pressed while it had the keyboard, which it
    /// keeps.
    pub submitted: bool,
    /// A text field: it lost the keyboard, to Escape or to a press
    /// elsewhere.
    pub lost_focus: bool,
}

impl From<Interaction> for Response {
    fn from(interaction: Interaction) -> Self {
        Self {
            hovered: interaction.hovered,
            active: interaction.held,
            clicked: interaction.clicked,
            ..Self::default()
        }
    }
}

/// How [`Ui::plot`] draws its values.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct Plot {
    /// The values at its bottom and top: a value outside is drawn at the
    /// edge; a reversed range is swapped, and one with no width, or a NaN
    /// bound, draws every value in the middle.
    pub range: RangeInclusive<f32>,
    /// Its height, in UI units: one that is not finite or not above 0 is
    /// the default, 30.
    pub height: f32,
    /// The value marked with a line across it, if any.
    pub selected: Option<usize>,
}

impl Plot {
    /// A plot of the values in `range`, 30 units high, nothing marked.
    pub fn new(range: RangeInclusive<f32>) -> Self {
        Self {
            range,
            height: DEFAULT_PLOT_HEIGHT,
            selected: None,
        }
    }
}

/// What a plot did this frame.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlotResponse {
    /// As any widget's.
    pub response: Response,
    /// The value under the pointer.
    pub hovered: Option<usize>,
    /// The value clicked.
    pub clicked: Option<usize>,
}

/// A row of widgets side by side, being laid out.
#[derive(Clone, Copy, Debug)]
struct Row {
    x: f32,
    top: f32,
    height: f32,
}

/// A window's content, being filled: each widget takes a row, from the
/// top, or a place in a row of [`Ui::horizontal`].
///
/// A widget's text is formatted with `Display`, into a buffer the frames
/// reuse. Its identity is the hash of its scope's (its window's, a tree
/// node's, a [`Ui::with_id`]'s) and its text, or its explicit ID:
/// `"Pause (3)##pause"` shows `Pause (3)` and is the widget `pause`, which
/// stays the one held, or the field with the keyboard, as its count
/// changes. Two widgets of one text in one scope are one widget: give them
/// IDs, or scopes.
pub struct Ui<'a> {
    core: &'a mut DebugUi,
    layer: Layer,
    scope: Id,
    clip: Rect,
    left: f32,
    width: f32,
    indent: f32,
    y: f32,
    row: Option<Row>,
    /// The last widget's rect, and whether the pointer was over it: what a
    /// tooltip is about.
    last: Option<(Rect, bool)>,
}

impl<'a> Ui<'a> {
    pub(crate) fn new(
        core: &'a mut DebugUi,
        layer: Layer,
        scope: Id,
        clip: Rect,
        left: f32,
        width: f32,
        y: f32,
    ) -> Self {
        Self {
            core,
            layer,
            scope,
            clip,
            left,
            width,
            indent: 0.0,
            y,
            row: None,
            last: None,
        }
    }

    /// Where the next row goes.
    pub(crate) fn y(&self) -> f32 {
        self.y
    }

    /// The number of the frame being filled: one more each frame.
    pub(crate) fn frame_number(&self) -> u64 {
        self.core.frames
    }

    /// The UI's look.
    pub(crate) fn style(&self) -> crate::Style {
        self.core.style
    }

    /// How far down a row moves the next: a row and the space under it.
    pub(crate) fn row_step(&self) -> f32 {
        self.core.row_height() + self.core.style.spacing
    }

    /// How much of the window is left below the next row's top, inside
    /// its padding: rows that fit in it do not make the window scroll.
    pub(crate) fn room(&self) -> f32 {
        self.clip.max.y - self.core.style.padding - self.y
    }

    /// Leaves `rows` rows empty, in a column.
    pub(crate) fn skip_rows(&mut self, rows: usize) {
        if self.row.is_none() {
            self.y += self.row_step() * rows as f32;
        }
    }

    /// The wheel's lines this frame, up positive, if the pointer is over
    /// the next `height` of the window and the window is under it.
    pub(crate) fn wheel_over(&self, height: f32) -> f32 {
        let rect = Rect::from_min_size(
            Vec2::new(self.left + self.indent, self.y),
            Vec2::new(self.width - self.indent, height),
        );
        self.core.wheel_over(self.layer, self.clip, rect)
    }

    /// Fills `add` with the widgets of `key`'s scope: for the same texts
    /// in a loop, say, `ui.with_id(index, |ui| ...)`.
    pub fn with_id(&mut self, key: impl Hash, add: impl FnOnce(&mut Ui<'_>)) {
        let scope = self.scope;
        self.scope = scope.with((SCOPE, key));
        add(self);
        self.scope = scope;
    }

    /// Lays the widgets of `add` side by side in one row, as high as the
    /// highest. A control with a label takes the style's `control_width`
    /// there, its label after it; a button, a checkbox or a label, its
    /// text's width.
    pub fn horizontal(&mut self, add: impl FnOnce(&mut Ui<'_>)) {
        if self.row.is_some() {
            add(self);
            return;
        }
        self.row = Some(Row {
            x: self.left + self.indent,
            top: self.y,
            height: 0.0,
        });
        add(self);
        if let Some(row) = self.row.take()
            && row.height > 0.0
        {
            self.y += row.height + self.core.style.spacing;
        }
    }

    /// Whether `key` was pressed this frame, or repeated: for keys a text
    /// field does not use, Up, Down, Tab, PageUp and PageDown, while it has
    /// the keyboard, as a console's history and completion want.
    pub fn key_pressed(&self, key: Key) -> bool {
        self.core
            .input
            .edits
            .iter()
            .any(|edit| matches!(*edit, Edit::Key { key: pressed, .. } if pressed == key))
    }

    /// Gives the keyboard to the next text field called, its caret at its
    /// end: a console's command line when it opens, say. The field takes
    /// none of this frame's edits, which were typed before it had the
    /// keyboard: the key that opened the console is not typed into it.
    pub fn focus_next(&mut self) {
        self.core.focus_next = true;
    }

    /// The rect its widgets are cut to: a window's view, an area's rect.
    pub fn bounds(&self) -> Rect {
        self.clip
    }

    /// The width a widget of a whole row takes: the window's or the area's
    /// less its insets, and less the indent of the tree nodes it is in. Text
    /// the caller breaks into lines itself fits in it, where the bounds are
    /// wider by the insets.
    pub fn content_width(&self) -> f32 {
        (self.width - self.indent).max(0.0)
    }

    /// Where the pointer is, in UI units, wherever it is on the screen: for
    /// a widget the caller draws itself, such as a canvas painted where it
    /// is dragged, which [`Ui::hit`] says is held.
    pub fn pointer(&self) -> Vec2 {
        self.core.pointer
    }

    /// The wheel's turn this frame, in lines, away from the user positive,
    /// if the pointer is over `rect` inside [`Ui::bounds`], and no window
    /// or later area is over it there; or else 0: for a widget that zooms
    /// with the wheel. An area taller inside than out scrolls by the same
    /// turn, so a widget that takes the wheel keeps its area's content
    /// within the area.
    pub fn wheel(&self, rect: Rect) -> f32 {
        self.core.wheel_over(self.layer, self.clip, rect)
    }

    /// Takes a row `height` high across the width left, or a place
    /// `width` wide in a row of [`Ui::horizontal`], and gives its rect: for
    /// what a caller draws there itself.
    pub fn space(&mut self, width: Option<f32>, height: f32) -> Rect {
        self.allocate(width, height.max(0.0))
    }

    /// The height of a line of `style`'s font.
    pub fn line_height(&self, style: TextStyle) -> f32 {
        self.core.metrics_of(style).line_height()
    }

    /// The height of a row: a line of the body's font, and the style's
    /// padding above and below it.
    pub fn row_height(&self) -> f32 {
        self.core.row_height()
    }

    /// How wide `text` is in `style`'s font, as [`Ui::paint_text`] draws
    /// it: a label's or an eyebrow's in the labels' case.
    pub fn text_width(&mut self, style: TextStyle, text: impl fmt::Display) -> f32 {
        let range = self.core.format(text);
        if matches!(style, TextStyle::Label | TextStyle::Eyebrow) {
            self.core.label_case(range);
        }
        let width = self.core.width_in(style, self.core.text(range));
        // Measured, not drawn: the frame's text need not keep it.
        self.core.text.truncate(range.0 as usize);
        width
    }

    /// Draws a box at `rect`, cut to [`Ui::bounds`].
    pub fn paint_rect(&mut self, rect: Rect, color: Color) {
        self.fill(rect, color);
    }

    /// Draws the region `uv` of `texture`, in texture coordinates (0 to 1
    /// across and down), stretched over `rect` and tinted by `color`
    /// ([`Color::WHITE`] leaves it as it is), cut to [`Ui::bounds`]: an
    /// image, such as a sprite's frame from its atlas page. It is drawn in
    /// its place among the other shapes, over what was painted before it.
    /// A texture still loading, or not there, draws nothing.
    pub fn paint_image(&mut self, rect: Rect, texture: Handle<Texture>, uv: Rect, color: Color) {
        self.core
            .image(self.layer, self.clip, rect, (texture, uv), color);
    }

    /// Draws the edges of `rect`, one unit thick, inside it, unless `color`
    /// is transparent.
    pub fn paint_outline(&mut self, rect: Rect, color: Color) {
        self.core.outline(self.layer, self.clip, rect, color);
    }

    /// Draws bracket corners on `rect` in the accent, at its top-left and
    /// bottom-right, each arm `arm` long.
    pub fn paint_brackets(&mut self, rect: Rect, arm: f32) {
        let color = self.core.style.accent;
        self.core.brackets(self.layer, self.clip, rect, arm, color);
    }

    /// Draws a line one unit thick from `from` to `to`: a box one unit wide
    /// when it is across or down, which keeps it on the pixels.
    pub fn paint_line(&mut self, from: Vec2, to: Vec2, color: Color) {
        if from.x == to.x || from.y == to.y {
            let rect = Rect::new(from.min(to), from.max(to) + Vec2::ONE);
            self.fill(rect, color);
        } else {
            self.core.line(self.layer, self.clip, from, to, color);
        }
    }

    /// Draws `text` with its top-left corner at `at`, in `style`'s font, a
    /// label's or an eyebrow's in the labels' case, cut to
    /// [`Ui::bounds`]; and gives its width.
    pub fn paint_text(
        &mut self,
        at: Vec2,
        style: TextStyle,
        color: Color,
        text: impl fmt::Display,
    ) -> f32 {
        let range = self.core.format(text);
        if matches!(style, TextStyle::Label | TextStyle::Eyebrow) {
            self.core.label_case(range);
        }
        let width = self.core.width_in(style, self.core.text(range));
        self.core
            .text_styled(self.layer, self.clip, at, range, color, style);
        width
    }

    /// A region at `rect` that takes the pointer as a widget does, with
    /// the identity of `key` in this scope: for a widget the caller draws
    /// itself. It draws nothing.
    pub fn hit(&mut self, key: impl fmt::Display, rect: Rect) -> Response {
        let (id, _) = self.labeled(key);
        self.interact(id, rect).into()
    }

    /// A tooltip of `text` for the last widget, or [`Ui::hit`], while the
    /// pointer is over it: a box of the style's `popup`, with a `line`
    /// border, under it or, near the screen's bottom, above it, over
    /// everything but an open combo's list.
    pub fn tooltip(&mut self, text: impl fmt::Display) {
        let Some((anchor, true)) = self.last else {
            return;
        };
        let style = self.core.style;
        let range = self.core.format(text);
        let size = Vec2::new(
            self.core.width(self.core.text(range)) + 2.0 * style.inset,
            self.core.metrics.line_height() + 2.0 * style.padding,
        );
        let screen = self.core.space.size;
        let below = anchor.max.y + TOOLTIP_GAP;
        let y = if below + size.y > screen.y {
            anchor.min.y - TOOLTIP_GAP - size.y
        } else {
            below
        };
        let x = anchor.min.x.min(screen.x - size.x).max(0.0);
        let rect = Rect::from_min_size(Vec2::new(x, y.max(0.0)), size);
        let whole = Rect::new(Vec2::ZERO, screen);
        self.core.rect(Layer::Tip, whole, rect, style.popup);
        self.core.outline(Layer::Tip, whole, rect, style.line);
        let at = rect.min + Vec2::new(style.inset, style.padding);
        self.core.text_at(Layer::Tip, whole, at, range, style.text);
    }

    /// A strip of tabs across the row, `labels` from the left, the one
    /// `selected` picked: a click picks another (`changed`). The response
    /// is the strip's, hovered while any tab is.
    ///
    /// Each tab is a label ([`TextStyle::Label`], in the labels' case), the
    /// style's `inset` from its sides; the one picked is in `text`, over a
    /// rule in the accent, and the others in `text_secondary`; one under
    /// the pointer has the `row_hover` wash and its text in `text_hot`. A
    /// `line` runs under the strip. Each tab's identity is its label's.
    pub fn tabs(&mut self, selected: &mut usize, labels: &[&str]) -> Response {
        let style = self.core.style;
        let height = self.core.row_height() + 2.0 * style.padding;
        let strip = self.allocate(None, height);
        let mut response = Response::default();
        let mut x = strip.min.x;
        for (index, label) in labels.iter().enumerate() {
            let (id, shown) = self.labeled_as(label, TextStyle::Label);
            let width =
                self.core.width_in(TextStyle::Label, self.core.text(shown)) + 2.0 * style.inset;
            let tab = Rect::from_min_size(Vec2::new(x, strip.min.y), Vec2::new(width, height));
            x += width;
            let interaction = self.interact(id, tab);
            response.hovered |= interaction.hovered;
            response.active |= interaction.held;
            if interaction.clicked && *selected != index {
                *selected = index;
                response.changed = true;
            }
            response.clicked |= interaction.clicked;
            let picked = *selected == index;
            if interaction.hovered || interaction.held {
                self.fill(tab, style.row_hover);
            }
            let color = if interaction.hovered {
                style.text_hot
            } else if picked {
                style.text
            } else {
                style.text_secondary
            };
            let top = (strip.min.y
                + (height - self.core.metrics_of(TextStyle::Label).line_height()) * 0.5)
                .floor();
            self.write_styled(
                Vec2::new(tab.min.x + style.inset, top),
                shown,
                color,
                tab,
                TextStyle::Label,
            );
            if picked {
                let rule = Rect::new(Vec2::new(tab.min.x, tab.max.y - TAB_RULE), tab.max);
                self.fill(rule, style.accent);
            }
        }
        if style.line.a > 0 {
            let under = Rect::new(Vec2::new(strip.min.x, strip.max.y - 1.0), strip.max);
            self.fill(under, style.line);
        }
        self.last = Some((strip, response.hovered));
        response
    }

    /// A section title: a label ([`TextStyle::Label`], in the labels'
    /// case) in `text`, after a rule in the accent the style's `rule` wide.
    pub fn heading(&mut self, text: impl fmt::Display) {
        let style = self.core.style;
        let height = self.core.row_height();
        let rect = self.allocate(None, height);
        let rule = Rect::from_min_size(rect.min, Vec2::new(style.rule.max(0.0), height));
        if style.rule > 0.0 {
            self.fill(rule, style.accent);
        }
        let range = self.core.format(text);
        self.core.label_case(range);
        let at = Vec2::new(
            rule.max.x + style.inset,
            rect.min.y + style.padding + self.core.shift(TextStyle::Label),
        );
        self.write_styled(at, range, style.text, rect, TextStyle::Label);
    }

    /// An eyebrow, the small label over a group: [`TextStyle::Eyebrow`], in
    /// the labels' case, in `text_muted`.
    pub fn eyebrow(&mut self, text: impl fmt::Display) {
        let style = self.core.style;
        let height = self.core.row_height();
        let rect = self.allocate(None, height);
        let range = self.core.format(text);
        self.core.label_case(range);
        let at = Vec2::new(
            rect.min.x,
            rect.min.y + style.padding + self.core.shift(TextStyle::Eyebrow),
        );
        self.write_styled(at, range, style.text_muted, rect, TextStyle::Eyebrow);
    }

    /// A line of text.
    pub fn label(&mut self, text: impl fmt::Display) {
        let color = self.core.style.text;
        self.label_colored(color, text);
    }

    /// A line of text in `color`. One out of the window's view is not
    /// formatted, in a column of rows, which keeps a long log cheap.
    pub fn label_colored(&mut self, color: Color, text: impl fmt::Display) {
        let height = self.core.row_height();
        if self.row.is_none() {
            let probe = Rect::from_min_size(
                Vec2::new(self.left + self.indent, self.y),
                Vec2::new(self.width - self.indent, height),
            );
            if !probe.intersects(self.clip) {
                self.allocate(None, height);
                return;
            }
        }
        let shown = self.core.format(text);
        let width = self.core.width(self.core.text(shown));
        let rect = self.allocate(Some(width), height);
        let at = rect.min + Vec2::new(0.0, self.core.style.padding);
        self.core.text_at(self.layer, self.clip, at, shown, color);
    }

    /// A button, as wide as its text. Clicked when the button goes down on
    /// it and up over it.
    ///
    /// Its text is a label ([`TextStyle::Label`], in the labels' case),
    /// the style's `inset` from its sides. In a theme with a
    /// `line_strong`, it has that border, and with a `bracket`, bracket
    /// corners in the accent, half as long until the pointer is over it.
    pub fn button(&mut self, text: impl fmt::Display) -> Response {
        let (id, shown) = self.labeled_as(text, TextStyle::Label);
        let style = self.core.style;
        let width = self.core.width_in(TextStyle::Label, self.core.text(shown)) + 2.0 * style.inset;
        let height = self.core.row_height();
        let rect = self.allocate(Some(width), height);
        let interaction = self.interact(id, rect);
        let color = self.state_color(interaction);
        self.fill(rect, color);
        self.core
            .outline(self.layer, self.clip, rect, style.line_strong);
        let lit = interaction.hovered || interaction.held;
        let arm = if lit {
            style.bracket
        } else {
            (style.bracket * 0.5).floor()
        };
        self.core
            .brackets(self.layer, self.clip, rect, arm, style.accent);
        let at = rect.min
            + Vec2::new(
                style.inset,
                style.padding + self.core.shift(TextStyle::Label),
            );
        self.write_styled(at, shown, style.text, rect, TextStyle::Label);
        interaction.into()
    }

    /// A box ticked when `value` is true, and its text: a click on either
    /// flips it.
    pub fn checkbox(&mut self, text: impl fmt::Display, value: &mut bool) -> Response {
        let (id, shown) = self.labeled(text);
        let style = self.core.style;
        let height = self.core.row_height();
        let width = height + style.spacing + self.core.width(self.core.text(shown));
        let rect = self.allocate(Some(width), height);
        let interaction = self.interact(id, rect);
        let mut response = Response::from(interaction);
        if interaction.clicked {
            *value = !*value;
            response.changed = true;
        }
        let side = height - 2.0 * style.padding;
        let mark = Rect::from_min_size(rect.min + Vec2::splat(style.padding), Vec2::splat(side));
        let color = self.state_color(interaction);
        self.fill(mark, color);
        if *value {
            let inner = Rect::new(mark.min + Vec2::splat(2.0), mark.max - Vec2::splat(2.0));
            self.fill(inner, style.accent);
        }
        let at = Vec2::new(
            rect.min.x + height + style.spacing,
            rect.min.y + style.padding,
        );
        self.write(at, shown, style.text, rect);
        response
    }

    /// A slider of `value` in `range`: pressing or dragging on it sets the
    /// value under the pointer, held in the range. A value outside the range
    /// is left as it is until the slider is moved; a reversed range is
    /// swapped; with a NaN bound, it changes nothing.
    pub fn slider_f32(
        &mut self,
        text: impl fmt::Display,
        value: &mut f32,
        range: RangeInclusive<f32>,
    ) -> Response {
        let (id, shown) = self.labeled(text);
        let (control, label) = self.control_row(shown);
        let interaction = self.interact(id, control);
        let mut response = Response::from(interaction);
        let (low, high) = ordered(*range.start(), *range.end());
        let usable = low.is_finite() && high.is_finite();
        if interaction.held && usable {
            let t = fraction(self.core.pointer.x, control);
            // Exact at the ends, and no overflow over a wide range.
            let next = low * (1.0 - t) + high * t;
            if next != *value {
                *value = next;
                response.changed = true;
            }
        }
        let t = if usable && high > low {
            unit((*value - low) / (high - low))
        } else {
            0.0
        };
        let shown_value = self.core.format(format_args!("{:.3}", *value));
        self.draw_slider(interaction, control, t, shown_value);
        self.write_label(label, shown);
        response
    }

    /// A slider of whole numbers, as [`Ui::slider_f32`]: the value under the
    /// pointer is rounded to the nearest, over any range of `i32`.
    pub fn slider_i32(
        &mut self,
        text: impl fmt::Display,
        value: &mut i32,
        range: RangeInclusive<i32>,
    ) -> Response {
        let (id, shown) = self.labeled(text);
        let (control, label) = self.control_row(shown);
        let interaction = self.interact(id, control);
        let mut response = Response::from(interaction);
        let (low, high) = {
            let (a, b) = (i64::from(*range.start()), i64::from(*range.end()));
            (a.min(b), a.max(b))
        };
        let span = (high - low) as f64;
        if interaction.held {
            let t = f64::from(fraction(self.core.pointer.x, control));
            let next = (low + (span * t).round() as i64).clamp(low, high);
            // Inside two i32 bounds.
            let next = next as i32;
            if next != *value {
                *value = next;
                response.changed = true;
            }
        }
        let t = if span > 0.0 {
            ((i64::from(*value) - low) as f64 / span).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let shown_value = self.core.format(*value);
        self.draw_slider(interaction, control, t, shown_value);
        self.write_label(label, shown);
        response
    }

    /// A number changed by dragging across it: `per_unit` for each UI unit
    /// the pointer moves right, less moving left. A step or a result that
    /// is not finite changes nothing.
    pub fn drag_f32(
        &mut self,
        text: impl fmt::Display,
        value: &mut f32,
        per_unit: f32,
    ) -> Response {
        let (id, shown) = self.labeled(text);
        let (control, label) = self.control_row(shown);
        let interaction = self.interact(id, control);
        let mut response = Response::from(interaction);
        let pointer = self.core.pointer;
        if let Some(active) = self.core.active_mut(id) {
            let moved = pointer.x - active.last.x;
            active.last = pointer;
            let next = *value + moved * per_unit;
            if next.is_finite() && next != *value {
                *value = next;
                response.changed = true;
            }
        }
        let color = self.state_color(interaction);
        self.fill(control, color);
        let shown_value = self.core.format(format_args!("{:.3}", *value));
        self.write_centered(control, shown_value);
        self.write_label(label, shown);
        response
    }

    /// A one-line text field editing `value`.
    ///
    /// A press on it gives it the keyboard, the caret where it was pressed;
    /// a press elsewhere, Escape, or another field taking the keyboard,
    /// takes it back (`lost_focus`, when the field is next called). With the
    /// keyboard, typed text goes in at the caret, replacing a selection;
    /// Backspace and Delete remove; Left, Right, Home and End move the
    /// caret, selecting with Shift; Control or Super with A selects all;
    /// Enter is `submitted`, and the field keeps the keyboard. Other keys
    /// are the caller's ([`Ui::key_pressed`]). A `value` the caller changed
    /// puts the caret at its end. Copy and paste are not built.
    pub fn text_input(&mut self, text: impl fmt::Display, value: &mut String) -> Response {
        self.text_field(text, value, false).0
    }

    /// A text field across the whole row, its text not shown: a console's
    /// command line. As [`Ui::text_input`]; and whether it has the keyboard
    /// once this frame's edits are in.
    pub(crate) fn text_line(
        &mut self,
        text: impl fmt::Display,
        value: &mut String,
    ) -> (Response, bool) {
        self.text_field(text, value, true)
    }

    /// A text field, its label after it, or across the row with no label
    /// if `whole`; and whether it has the keyboard.
    fn text_field(
        &mut self,
        text: impl fmt::Display,
        value: &mut String,
        whole: bool,
    ) -> (Response, bool) {
        let (id, shown) = self.labeled(text);
        let (control, label) = if whole {
            let height = self.core.row_height();
            let rect = self.allocate(None, height);
            (rect, None)
        } else {
            let (control, label) = self.control_row(shown);
            (control, Some(label))
        };
        let interaction = self.interact(id, control);
        let mut response = Response::from(interaction);
        let style = self.core.style;
        // The text clears the focus ring, focused or not, so that it does
        // not move as the field takes the keyboard.
        let side = style.padding + style.focus_ring.max(0.0);
        let inner = Rect::new(
            control.min + Vec2::new(side, 0.0),
            control.max - Vec2::new(side, 0.0),
        );
        let core = &mut *self.core;
        // The keyboard taken by another field since this one last ran.
        if core.lost == Some(id) {
            core.lost = None;
            response.lost_focus = true;
        }
        let mut focused = core.focus.is_some_and(|focus| focus.id == id);
        // Given the keyboard by `focus_next`, the field takes none of this
        // frame's edits, typed before it had it: the key that opened a
        // console, say.
        let mut fresh = false;
        if interaction.pressed {
            if !focused {
                take_focus(core, id, value);
                focused = true;
            }
            if let (Some(focus), Some(at)) = (core.focus.as_mut(), core.press) {
                let x = at.x - inner.min.x + focus.scroll;
                focus.caret = Caret::at(nearest_caret(&*core.metrics, value, x));
            }
        } else if focused && core.press.is_some() {
            core.focus = None;
            focused = false;
            response.lost_focus = true;
        }
        if core.focus_next {
            core.focus_next = false;
            if !focused {
                take_focus(core, id, value);
                focused = true;
                fresh = true;
            }
        }
        if focused && let Some(focus) = core.focus.as_mut() {
            focus.seen = true;
            if value.len() != focus.len || fnv1a64(value.as_bytes()) != focus.hash {
                focus.caret = Caret::at(value.len());
                focus.scroll = 0.0;
            }
            focus.caret.fit(value);
            let mut escaped = false;
            for &edit in core.input.edits.iter().filter(|_| !fresh) {
                let edited = apply(value, &mut focus.caret, edit);
                response.changed |= edited.changed;
                response.submitted |= edited.submitted;
                if edited.escaped {
                    escaped = true;
                    break;
                }
            }
            focus.len = value.len();
            focus.hash = fnv1a64(value.as_bytes());
            // Scrolled to keep the caret in view, and no further than the
            // text's end needs.
            let caret_x = core.metrics.caret_x(value, focus.caret.caret);
            let end_x = core.metrics.caret_x(value, value.len());
            let room = (inner.width() - 1.0).max(0.0);
            if caret_x - focus.scroll > room {
                focus.scroll = caret_x - room;
            }
            if caret_x < focus.scroll {
                focus.scroll = caret_x;
            }
            focus.scroll = focus.scroll.min(end_x - room).max(0.0);
            if escaped {
                core.focus = None;
                focused = false;
                response.lost_focus = true;
            }
        }

        let color = if focused {
            style.active
        } else {
            self.state_color(interaction)
        };
        self.fill(control, color);
        if focused {
            for ring in 0..style.focus_ring.max(0.0) as u32 {
                let ring = ring as f32;
                let edge = Rect::new(
                    control.min + Vec2::splat(ring),
                    control.max - Vec2::splat(ring),
                );
                self.core.outline(self.layer, self.clip, edge, style.accent);
            }
        }
        let field = self.clip.intersection(inner);
        let focus = self.core.focus.filter(|_| focused);
        let scroll = focus.map_or(0.0, |focus| focus.scroll);
        let start = inner.min.x - scroll;
        if let (Some(focus), Some(field)) = (focus, field) {
            let (from, to) = focus.caret.selection();
            if from != to {
                let x0 = start + self.core.metrics.caret_x(value, from);
                let x1 = start + self.core.metrics.caret_x(value, to);
                let selection = Rect::new(
                    Vec2::new(x0, control.min.y + style.padding),
                    Vec2::new(x1, control.max.y - style.padding),
                );
                self.core
                    .rect(self.layer, field, selection, style.selection);
            }
        }
        if let Some(field) = field {
            let range = self.core.format(&*value);
            let at = Vec2::new(start, control.min.y + style.padding);
            self.core.text_at(self.layer, field, at, range, style.text);
        }
        if let (Some(focus), Some(field)) = (focus, field) {
            let x = start + self.core.metrics.caret_x(value, focus.caret.caret);
            let caret = Rect::from_min_size(
                Vec2::new(x, control.min.y + style.padding),
                Vec2::new(1.0, self.core.metrics.line_height()),
            );
            self.core.rect(self.layer, field, caret, style.text);
        }
        if let Some(label) = label {
            self.write_label(label, shown);
        }
        (response, focused)
    }

    /// A choice of `items`, `selected` the one shown: a click opens their
    /// list over everything, and a click on one picks it; a press elsewhere
    /// closes the list. With no items, or `selected` past them, it shows
    /// nothing and changes nothing until one is picked.
    pub fn combo(
        &mut self,
        text: impl fmt::Display,
        selected: &mut usize,
        items: &[&str],
    ) -> Response {
        let (id, shown) = self.labeled(text);
        let (control, label) = self.control_row(shown);
        let interaction = self.interact(id, control);
        let mut response = Response::from(interaction);
        let style = self.core.style;
        let row = self.core.row_height();
        let open = self.core.popup.is_some_and(|popup| popup.id == id);
        if interaction.clicked {
            self.core.popup = (!open).then_some(Popup {
                id,
                seen: true,
                anchor: control,
                rect: control,
            });
        }
        let color = self.state_color(interaction);
        self.fill(control, color);
        if let Some(item) = items.get(*selected) {
            let range = self.core.format(item);
            let at = control.min + Vec2::splat(style.padding);
            self.write(at, range, style.text, control);
        }
        self.write_label(label, shown);

        if self.core.popup.is_some_and(|popup| popup.id == id) {
            let screen = self.core.space.size;
            let height = row * items.len() as f32;
            let mut top = control.max.y;
            if top + height > screen.y && control.min.y - height >= 0.0 {
                top = control.min.y - height;
            }
            let rect = Rect::from_min_size(
                Vec2::new(control.min.x, top),
                Vec2::new(control.width(), height),
            );
            if let Some(popup) = self.core.popup.as_mut() {
                popup.seen = true;
                popup.anchor = control;
                popup.rect = rect;
            }
            let (layer, clip) = (self.layer, self.clip);
            self.layer = Layer::Popup;
            self.clip = rect;
            self.fill(rect, style.panel);
            for (index, item) in items.iter().enumerate() {
                let at = Rect::from_min_size(
                    Vec2::new(rect.min.x, rect.min.y + row * index as f32),
                    Vec2::new(rect.width(), row),
                );
                let picked = self.interact(id.with(index), at);
                if picked.hovered || picked.held {
                    self.fill(at, style.hot);
                }
                let range = self.core.format(item);
                self.write(at.min + Vec2::splat(style.padding), range, style.text, at);
                if picked.clicked {
                    *selected = index;
                    response.changed = true;
                    self.core.popup = None;
                }
            }
            self.layer = layer;
            self.clip = clip;
        }
        response
    }

    /// A node of a tree, open or closed by a click, `add` filling its
    /// children, moved in, while it is open. It keeps its state by its
    /// identity, and is the scope of its children's.
    pub fn tree_node(
        &mut self,
        text: impl fmt::Display,
        add: impl FnOnce(&mut Ui<'_>),
    ) -> Response {
        let (id, shown) = self.labeled(text);
        let style = self.core.style;
        let height = self.core.row_height();
        let rect = self.allocate(None, height);
        let interaction = self.interact(id, rect);
        let mut response = Response::from(interaction);
        let mut open = self.core.open.contains(&id);
        if interaction.clicked {
            open = !open;
            if open {
                self.core.open.insert(id);
            } else {
                self.core.open.remove(&id);
            }
            response.changed = true;
        }
        if interaction.hovered || interaction.held {
            self.fill(rect, style.hot);
        }
        let mark = self.core.format(if open { "-" } else { "+" });
        let at = rect.min + Vec2::splat(style.padding);
        self.write(at, mark, style.text, rect);
        let at = Vec2::new(rect.min.x + height, rect.min.y + style.padding);
        self.write(at, shown, style.text, rect);
        if open {
            let (scope, indent) = (self.scope, self.indent);
            self.scope = id;
            self.indent += style.indent;
            add(self);
            self.scope = scope;
            self.indent = indent;
        }
        response
    }

    /// A line across the window.
    pub fn separator(&mut self) {
        let style = self.core.style;
        let rect = self.allocate(None, style.spacing + 1.0);
        let line = Rect::from_min_size(
            Vec2::new(rect.min.x, rect.min.y + (style.spacing * 0.5).floor()),
            Vec2::new(rect.width(), 1.0),
        );
        self.fill(line, style.dim);
    }

    /// A line graph of `values`, from the left edge to the right, each
    /// value `i` of `n` at `i / (n − 1)` of the width, as `plot` says;
    /// values that are not finite break the line, and a value with no
    /// finite one beside it is a dot. It says which value is under the
    /// pointer, and which was clicked.
    pub fn plot(
        &mut self,
        text: impl fmt::Display,
        values: impl IntoIterator<Item = f32>,
        plot: Plot,
    ) -> PlotResponse {
        let (id, shown) = self.labeled(text);
        let style = self.core.style;
        let text_width = self.core.width(self.core.text(shown));
        let height = if plot.height.is_finite() && plot.height > 0.0 {
            plot.height.max(1.0)
        } else {
            DEFAULT_PLOT_HEIGHT
        };
        let (graph, label) = self.control_rects(text_width, height);
        let interaction = self.interact(id, graph);
        self.core.values.clear();
        self.core.values.extend(values);
        let count = self.core.values.len();
        let x_of = |index: usize| {
            if count > 1 {
                graph.min.x + graph.width() * index as f32 / (count - 1) as f32
            } else {
                graph.center().x
            }
        };
        let index_at = |x: f32| {
            if count == 0 {
                return None;
            }
            let share = fraction(x, graph);
            Some(((share * (count - 1) as f32).round() as usize).min(count - 1))
        };
        let (low, high) = ordered(*plot.range.start(), *plot.range.end());
        let usable = low.is_finite() && high.is_finite() && high > low;
        let y_of = |value: f32| {
            let share = if usable {
                unit((value - low) / (high - low))
            } else {
                0.5
            };
            graph.max.y - 0.5 - share * (graph.height() - 1.0)
        };
        self.fill(graph, style.widget);
        let clip = self.clip.intersection(graph);
        if let Some(clip) = clip {
            if let Some(selected) = plot.selected.filter(|&index| index < count) {
                // Inside the graph, the last value's mark too.
                let x = x_of(selected).min(graph.max.x - 1.0);
                let line =
                    Rect::from_min_size(Vec2::new(x, graph.min.y), Vec2::new(1.0, graph.height()));
                self.core.rect(self.layer, clip, line, style.hot);
            }
            let mut previous: Option<Vec2> = None;
            for index in 0..count {
                let value = self.core.values[index];
                let point = value
                    .is_finite()
                    .then(|| Vec2::new(x_of(index), y_of(value)));
                match (previous, point) {
                    (Some(from), Some(to)) => {
                        self.core.line(self.layer, clip, from, to, style.accent);
                    }
                    // A value alone, between gaps or at an end: a dot.
                    (None, Some(at))
                        if !self
                            .core
                            .values
                            .get(index + 1)
                            .is_some_and(|next| next.is_finite()) =>
                    {
                        let dot = Rect::from_min_size(at - Vec2::splat(0.5), Vec2::ONE);
                        self.core.rect(self.layer, clip, dot, style.accent);
                    }
                    _ => {}
                }
                previous = point;
            }
        }
        self.write_label(label, shown);
        let pointer = self.core.pointer;
        let release = self.core.release.map(|(at, _)| at);
        PlotResponse {
            response: interaction.into(),
            hovered: if interaction.hovered {
                index_at(pointer.x)
            } else {
                None
            },
            clicked: if interaction.clicked {
                release.and_then(|at| index_at(at.x))
            } else {
                None
            },
        }
    }

    /// A color: a swatch and its text, then a slider of 0 to 255 for each
    /// of red, green, blue and alpha, in its own scope.
    pub fn color_edit(&mut self, text: impl fmt::Display, color: &mut Color) -> Response {
        let (id, shown) = self.labeled(text);
        let style = self.core.style;
        let height = self.core.row_height();
        let width = height + style.spacing + self.core.width(self.core.text(shown));
        let rect = self.allocate(Some(width), height);
        let swatch = Rect::from_min_size(
            rect.min + Vec2::splat(style.padding),
            Vec2::splat(height - 2.0 * style.padding),
        );
        self.fill(swatch, *color);
        let at = Vec2::new(
            rect.min.x + height + style.spacing,
            rect.min.y + style.padding,
        );
        self.write(at, shown, style.text, rect);
        let mut response = Response::default();
        let scope = self.scope;
        self.scope = id;
        let mut channels = [color.r, color.g, color.b, color.a].map(i32::from);
        for (name, channel) in ["R", "G", "B", "A"].into_iter().zip(&mut channels) {
            let moved = self.slider_i32(name, channel, 0..=255);
            response.changed |= moved.changed;
            response.active |= moved.active;
            response.hovered |= moved.hovered;
        }
        self.scope = scope;
        if response.changed {
            // Held in 0..=255 by the sliders.
            let [r, g, b, a] = channels.map(|channel| channel.clamp(0, 255) as u8);
            *color = Color::rgba(r, g, b, a);
        }
        response
    }

    /// Formats a widget's text: its identity, and what it shows.
    fn labeled(&mut self, text: impl fmt::Display) -> (Id, (u32, u32)) {
        let (start, end) = self.core.format(text);
        let (shown, key) = split(self.core.text((start, end)));
        let id = self.scope.with(key);
        (id, (start, start + shown.len() as u32))
    }

    /// Formats a widget's text, as [`Ui::labeled`], what it shows in the
    /// labels' case if `style` is a label's or an eyebrow's.
    fn labeled_as(&mut self, text: impl fmt::Display, style: TextStyle) -> (Id, (u32, u32)) {
        let (id, shown) = self.labeled(text);
        if matches!(style, TextStyle::Label | TextStyle::Eyebrow) {
            self.core.label_case(shown);
        }
        (id, shown)
    }

    /// The rect of the next widget, `width` wide or the row's width, and
    /// `height` high, and moves the layout past it.
    fn allocate(&mut self, width: Option<f32>, height: f32) -> Rect {
        let spacing = self.core.style.spacing;
        if let Some(row) = self.row.as_mut() {
            let width = width.unwrap_or(self.core.style.control_width);
            let rect = Rect::from_min_size(Vec2::new(row.x, row.top), Vec2::new(width, height));
            row.x += width + spacing;
            row.height = row.height.max(height);
            return rect;
        }
        let x = self.left + self.indent;
        let width = width.unwrap_or(self.width - self.indent);
        let rect = Rect::from_min_size(Vec2::new(x, self.y), Vec2::new(width, height));
        self.y += height + spacing;
        rect
    }

    /// A control with a label after it, a row high: the control's rect and
    /// where the label goes.
    fn control_row(&mut self, shown: (u32, u32)) -> (Rect, Vec2) {
        let width = self.core.width(self.core.text(shown));
        let height = self.core.row_height();
        self.control_rects(width, height)
    }

    /// A control `height` high with a label `text_width` wide after it.
    fn control_rects(&mut self, text_width: f32, height: f32) -> (Rect, Vec2) {
        let style = self.core.style;
        let (rect, control) = if self.row.is_some() {
            let control = style.control_width;
            (
                self.allocate(Some(control + style.spacing + text_width), height),
                control,
            )
        } else {
            let rect = self.allocate(None, height);
            (rect, (rect.width() * style.control_share).floor().max(0.0))
        };
        let control = Rect::from_min_size(rect.min, Vec2::new(control, height));
        let label = Vec2::new(control.max.x + style.spacing, rect.min.y + style.padding);
        (control, label)
    }

    fn interact(&mut self, id: Id, rect: Rect) -> Interaction {
        let interaction = self.core.interact(self.layer, self.clip, id, rect);
        self.last = Some((rect, interaction.hovered));
        interaction
    }

    /// The color of a control in `interaction`'s state.
    fn state_color(&self, interaction: Interaction) -> Color {
        let style = &self.core.style;
        if interaction.held {
            style.active
        } else if interaction.hovered {
            style.hot
        } else {
            style.widget
        }
    }

    fn fill(&mut self, rect: Rect, color: Color) {
        self.core.rect(self.layer, self.clip, rect, color);
    }

    /// Writes the text `range` at `at`, cut to `within` and the clip.
    fn write(&mut self, at: Vec2, range: (u32, u32), color: Color, within: Rect) {
        self.write_styled(at, range, color, within, TextStyle::Body);
    }

    /// Writes the text `range` at `at` in `style`'s font, cut to `within`
    /// and the clip.
    fn write_styled(
        &mut self,
        at: Vec2,
        range: (u32, u32),
        color: Color,
        within: Rect,
        style: TextStyle,
    ) {
        if let Some(clip) = self.clip.intersection(within) {
            self.core
                .text_styled(self.layer, clip, at, range, color, style);
        }
    }

    /// Writes the text `range` in the middle of `control`.
    fn write_centered(&mut self, control: Rect, range: (u32, u32)) {
        let width = self.core.width(self.core.text(range));
        let at = Vec2::new(
            (control.center().x - width * 0.5).floor(),
            control.min.y + self.core.style.padding,
        );
        let color = self.core.style.text;
        self.write(at, range, color, control);
    }

    /// Writes a control's label at `at`.
    fn write_label(&mut self, at: Vec2, range: (u32, u32)) {
        let color = self.core.style.text;
        self.core.text_at(self.layer, self.clip, at, range, color);
    }

    fn draw_slider(&mut self, interaction: Interaction, control: Rect, t: f32, value: (u32, u32)) {
        let style = self.core.style;
        let color = self.state_color(interaction);
        self.fill(control, color);
        let handle_width = (control.height() * 0.5).floor().max(1.0);
        let x = control.min.x + t * (control.width() - handle_width).max(0.0);
        let handle = Rect::from_min_size(
            Vec2::new(x, control.min.y),
            Vec2::new(handle_width, control.height()),
        );
        self.fill(handle, style.accent);
        self.write_centered(control, value);
    }
}

/// `a` and `b`, the smaller first; a NaN stays where it is.
fn ordered(a: f32, b: f32) -> (f32, f32) {
    if b < a { (b, a) } else { (a, b) }
}

/// How far across `rect` `x` is, held in 0 to 1; 0 for a rect with no
/// width.
fn fraction(x: f32, rect: Rect) -> f32 {
    unit((x - rect.min.x) / rect.width())
}

/// `share` held in 0 to 1, a NaN at 0.
fn unit(share: f32) -> f32 {
    if share.is_nan() {
        0.0
    } else {
        share.clamp(0.0, 1.0)
    }
}

/// Gives the keyboard to the field `id`, editing `value`, its caret at the
/// end; a field that had it says so when it is next called.
fn take_focus(core: &mut DebugUi, id: Id, value: &str) {
    if let Some(old) = core.focus.filter(|old| old.id != id) {
        core.lost = Some(old.id);
    }
    if core.lost == Some(id) {
        core.lost = None;
    }
    core.focus = Some(Focus {
        id,
        seen: true,
        caret: Caret::at(value.len()),
        scroll: 0.0,
        len: value.len(),
        hash: fnv1a64(value.as_bytes()),
    });
}

/// The character boundary of `text` nearest `x`, the pen's distance from
/// its start.
fn nearest_caret(metrics: &dyn crate::TextMetrics, text: &str, x: f32) -> usize {
    let mut best = (f32::INFINITY, 0);
    for byte in text
        .char_indices()
        .map(|(byte, _)| byte)
        .chain([text.len()])
    {
        let distance = (metrics.caret_x(text, byte) - x).abs();
        if distance < best.0 {
            best = (distance, byte);
        }
    }
    best.1
}
