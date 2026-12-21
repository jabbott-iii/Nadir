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

//! What a pass draws, kept until the next pass, so that each frame draws
//! the last tick's widgets: views, sprites, texts, and frames whose rect a
//! panel sets when it closes, after its children are drawn over it.

use nadir_core::{Color, Handle, Rect, Vec2};
use nadir_render::{SpriteDraw, TextDraw, Texture, UiList, UiView};

use crate::style::NineSlice;

/// One thing drawn.
#[derive(Clone, Copy, Debug)]
enum Command {
    /// What follows is drawn in this view.
    View(UiView),
    Sprite(SpriteDraw),
    /// A text: its draw, and its bytes in [`DrawList::text`].
    Text(TextDraw, usize, usize),
    /// A panel's frame or box, under its children.
    Frame(Frame),
}

/// A panel's frame, or a box where it has none, tinted by `color`.
#[derive(Clone, Copy, Debug)]
struct Frame {
    slice: Option<NineSlice>,
    rect: Rect,
    color: Color,
}

/// A frame's place among the commands, to set its rect once its panel
/// closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FrameSlot(usize);

/// The commands of one pass, in order, and their texts' characters. It
/// keeps its memory when cleared, so a pass that draws what the last did
/// allocates nothing.
#[derive(Clone, Debug, Default)]
pub(crate) struct DrawList {
    commands: Vec<Command>,
    text: String,
}

impl DrawList {
    /// Forgets the commands, keeping their memory.
    pub(crate) fn clear(&mut self) {
        self.commands.clear();
        self.text.clear();
    }

    /// Draws what follows in `view`.
    pub(crate) fn view(&mut self, view: UiView) {
        self.commands.push(Command::View(view));
    }

    pub(crate) fn sprite(&mut self, sprite: SpriteDraw) {
        self.commands.push(Command::Sprite(sprite));
    }

    /// A box of `rect`, of `white`'s region `uv` tinted `color`: none for a
    /// clear color or a rect with no area.
    pub(crate) fn quad(&mut self, white: Handle<Texture>, uv: Rect, rect: Rect, color: Color) {
        if color.a == 0 || rect.is_empty() {
            return;
        }
        self.sprite(quad(white, uv, rect, color));
    }

    /// A text; none if it is empty.
    pub(crate) fn text(&mut self, draw: TextDraw, text: &str) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        self.commands
            .push(Command::Text(draw, start, self.text.len()));
    }

    /// A frame, or a box where `slice` is `None`, over `rect`, which
    /// [`DrawList::set_frame`] may set later.
    pub(crate) fn frame(
        &mut self,
        slice: Option<NineSlice>,
        rect: Rect,
        color: Color,
    ) -> FrameSlot {
        self.commands
            .push(Command::Frame(Frame { slice, rect, color }));
        FrameSlot(self.commands.len() - 1)
    }

    /// Sets the rect of the frame at `slot`.
    pub(crate) fn set_frame(&mut self, slot: FrameSlot, rect: Rect) {
        if let Some(Command::Frame(frame)) = self.commands.get_mut(slot.0) {
            frame.rect = rect;
        }
    }

    /// Pushes the commands into `out`, in order: a frame as its nine
    /// pieces, or as a box of `white`'s region `uv`; and puts back the view
    /// `out` had.
    pub(crate) fn replay(&self, out: &mut UiList, white: Handle<Texture>, uv: Rect) {
        let before = out.view();
        for command in &self.commands {
            match *command {
                Command::View(view) => out.set_view(view),
                Command::Sprite(sprite) => out.sprite(sprite),
                Command::Text(draw, start, end) => out.text(draw, &self.text[start..end]),
                Command::Frame(frame) => {
                    if frame.color.a == 0 || frame.rect.is_empty() {
                        continue;
                    }
                    match frame.slice {
                        None => out.sprite(quad(white, uv, frame.rect, frame.color)),
                        Some(slice) => {
                            for (rect, region) in slice.pieces(frame.rect) {
                                if !rect.is_empty() {
                                    out.sprite(quad(slice.texture, region, rect, frame.color));
                                }
                            }
                        }
                    }
                }
            }
        }
        out.set_view(before);
    }
}

/// A sprite of `texture`'s region `uv` over `rect`, tinted `color`.
fn quad(texture: Handle<Texture>, uv: Rect, rect: Rect, color: Color) -> SpriteDraw {
    let mut sprite = SpriteDraw::new(texture, rect.min, rect.size());
    sprite.uv = uv;
    sprite.pivot = Vec2::ZERO;
    sprite.color = color;
    sprite
}
