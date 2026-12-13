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

//! A tool's layout: areas, which stay where they are put, the splitters
//! between them, and the key chords that run its commands. A game's debug
//! windows float; a tool such as the studio fills its window with areas.

use std::fmt::{self, Write};

use nadir_core::{Key, Rect, Vec2};

use crate::Ui;
use crate::id::{Id, split};
use crate::ui::{AreaState, Frame, Layer};
use crate::widgets::Response;

/// Marks an area's identity apart from a window's of the same name.
const AREA: u64 = 0x6172_6561_5f69_6400;

/// Wheel lines are this many rows, as in a window.
const ROWS_A_LINE: f32 = 3.0;

/// How wide a splitter's bar is while the pointer is over it or holds it.
const SPLITTER_BAR: f32 = 2.0;

/// The axis a splitter moves along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    /// Across: a splitter between a left pane and a right one.
    X,
    /// Down: a splitter between a pane above and one below.
    Y,
}

/// What a splitter did this frame.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SplitterResponse {
    /// As any widget's.
    pub response: Response,
    /// How far the pointer moved along the splitter's axis since the frame
    /// before, while the splitter was held: what to move the split by.
    pub moved: f32,
}

/// A key with the modifiers it must go down with: a shortcut.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    /// The key.
    pub key: Key,
    /// Whether Shift is down.
    pub shift: bool,
    /// Whether Control or Super is down, with no Alt (AltGr arrives on
    /// Windows as Control and Alt, and types text).
    pub command: bool,
}

impl Chord {
    /// `key` alone.
    pub const fn key(key: Key) -> Self {
        Self {
            key,
            shift: false,
            command: false,
        }
    }

    /// `key` with Control or Super.
    pub const fn command(key: Key) -> Self {
        Self {
            key,
            shift: false,
            command: true,
        }
    }

    /// `key` with Shift, and Control or Super.
    pub const fn command_shift(key: Key) -> Self {
        Self {
            key,
            shift: true,
            command: true,
        }
    }
}

impl Frame<'_> {
    /// An area: a region of the screen at `rect` that stays where it is
    /// put, a panel of a tool's layout, filled by `add` each frame it is
    /// called. Its widgets are laid out from its top-left corner, `inset`
    /// in from each edge, and cut to it.
    ///
    /// - Areas are drawn under every window, each over the areas called
    ///   before it in the frame, and take the presses over them as a window
    ///   does: the mouse is the UI's over one
    ///   ([`DebugUi::wants_mouse`](crate::DebugUi::wants_mouse)).
    /// - When its content is taller than it, the wheel over it scrolls it,
    ///   and a thumb on its right edge, in the style's `dim`, shows where.
    /// - `"Title##key"` is the area `key`; its scroll is kept by its
    ///   identity, apart from any window's.
    /// - With no output to draw on (a size of 0), nothing is shown.
    pub fn area(
        &mut self,
        key: impl fmt::Display,
        rect: Rect,
        inset: f32,
        add: impl FnOnce(&mut Ui<'_>),
    ) {
        let core = &mut *self.ui;
        let screen = core.space.size;
        if !(screen.x > 0.0 && screen.y > 0.0) {
            return;
        }
        let id = area_id(&mut core.scratch, key);
        let order = core.area_count;
        core.area_count += 1;
        let index = area_index(&mut core.areas, id);
        let style = core.style;
        let row = core.row_height();
        let layer = Layer::Area(id);
        let rect = if rect.width() >= 0.0 && rect.height() >= 0.0 {
            rect
        } else {
            Rect::from_min_size(rect.min, Vec2::ZERO)
        };
        let AreaState {
            mut scroll,
            content,
            ..
        } = core.areas[index];
        let content = if content.is_finite() { content } else { 0.0 };
        let range = (content - rect.height()).max(0.0);
        scroll -= core.wheel_over(layer, rect, rect) * ROWS_A_LINE * row;
        // Held in 0..=range, a NaN at 0.
        scroll = if scroll.is_nan() {
            0.0
        } else {
            scroll.min(range).max(0.0)
        };
        let top = rect.min.y + inset - scroll;
        let width = (rect.width() - 2.0 * inset).max(0.0);
        let mut ui = Ui::new(core, layer, id, rect, rect.min.x + inset, width, top);
        add(&mut ui);
        // From its top edge to the last row's bottom, an inset at each end.
        let end = ui.y();
        let measured = (end - style.spacing - top).max(0.0) + 2.0 * inset;
        if content > rect.height() && rect.height() > 0.0 {
            let size = style.scrollbar;
            let height = (rect.height() / content * rect.height()).max(size);
            let room = (rect.height() - height).max(0.0);
            let at = if range > 0.0 { scroll / range } else { 0.0 };
            let thumb = Rect::from_min_size(
                Vec2::new(rect.max.x - size, rect.min.y + at * room),
                Vec2::new(size, height),
            );
            core.rect(layer, rect, thumb, style.dim);
        }
        let area = &mut core.areas[index];
        area.hit = rect;
        area.scroll = scroll;
        area.content = measured;
        area.shown = Some(order);
    }

    /// Scrolls the area `key` back to its top: in this frame if the area
    /// comes after this call, or else from the next. An area not drawn yet
    /// starts at its top anyway. For a pane whose content was replaced,
    /// which would otherwise open where the old content was scrolled to.
    pub fn scroll_area_to_top(&mut self, key: impl fmt::Display) {
        let core = &mut *self.ui;
        let id = area_id(&mut core.scratch, key);
        if let Some(area) = core.areas.iter_mut().find(|area| area.id == id) {
            area.scroll = 0.0;
        }
    }

    /// A splitter: the divider at `rect` between two panes, dragged along
    /// `axis`. It says how far the pointer moved along the axis since the
    /// frame before while it was held, which its caller moves the split
    /// by, and holds as it likes.
    ///
    /// It is an area of its own, so it takes the presses over `rect` from
    /// the areas called before it: call it after the panes it divides. It
    /// draws a rule one unit wide down its middle in the style's `line`;
    /// under the pointer, a bar two units wide in `row_selected`, and held,
    /// in `accent`.
    pub fn splitter(&mut self, key: impl fmt::Display, rect: Rect, axis: Axis) -> SplitterResponse {
        let core = &mut *self.ui;
        let id = area_id(&mut core.scratch, key);
        let order = core.area_count;
        core.area_count += 1;
        let index = area_index(&mut core.areas, id);
        let layer = Layer::Area(id);
        let style = core.style;
        let interaction = core.interact(layer, rect, id, rect);
        let pointer = core.pointer;
        let mut moved = 0.0;
        if let Some(active) = core.active_mut(id) {
            moved = match axis {
                Axis::X => pointer.x - active.last.x,
                Axis::Y => pointer.y - active.last.y,
            };
            active.last = pointer;
        }
        let center = rect.center();
        let bar = |width: f32| match axis {
            Axis::X => Rect::new(
                Vec2::new((center.x - width * 0.5).floor(), rect.min.y),
                Vec2::new((center.x - width * 0.5).floor() + width, rect.max.y),
            ),
            Axis::Y => Rect::new(
                Vec2::new(rect.min.x, (center.y - width * 0.5).floor()),
                Vec2::new(rect.max.x, (center.y - width * 0.5).floor() + width),
            ),
        };
        if style.line.a > 0 {
            core.rect(layer, rect, bar(1.0), style.line);
        }
        if interaction.held {
            core.rect(layer, rect, bar(SPLITTER_BAR), style.accent);
        } else if interaction.hovered {
            core.rect(layer, rect, bar(SPLITTER_BAR), style.row_selected);
        }
        let area = &mut core.areas[index];
        area.hit = rect;
        area.shown = Some(order);
        SplitterResponse {
            response: interaction.into(),
            moved: if moved.is_finite() { moved } else { 0.0 },
        }
    }

    /// Whether `chord` was pressed this frame: its key went down, not as a
    /// key held down repeats, with exactly its modifiers. Whether a text
    /// field has the keyboard is the caller's to weigh
    /// ([`DebugUi::wants_keyboard`](crate::DebugUi::wants_keyboard)).
    pub fn chord(&self, chord: Chord) -> bool {
        self.ui.chord_pressed(chord)
    }

    /// Where the pointer is, in UI units.
    pub fn pointer(&self) -> Vec2 {
        self.ui.pointer
    }

    /// The size of the screen, in UI units.
    pub fn screen(&self) -> Vec2 {
        self.ui.space.size
    }
}

/// The identity of the area `key`, formatted in `scratch`.
fn area_id(scratch: &mut String, key: impl fmt::Display) -> Id {
    scratch.clear();
    let _ = write!(scratch, "{key}");
    Id::ROOT.with((AREA, split(scratch).1))
}

/// The index of the area `id`, added if it is not known.
fn area_index(areas: &mut Vec<AreaState>, id: Id) -> usize {
    if let Some(index) = areas.iter().position(|area| area.id == id) {
        return index;
    }
    areas.push(AreaState {
        id,
        hit: Rect::default(),
        scroll: 0.0,
        content: 0.0,
        drawn: None,
        shown: None,
    });
    areas.len() - 1
}
