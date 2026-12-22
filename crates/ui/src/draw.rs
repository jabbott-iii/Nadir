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
//! the last tick's widgets: views, sprites, texts, images of the frame's
//! world views, and frames whose rect a
//! panel sets when it closes, after its children are drawn over it. What a
//! modal window, a context menu, a tooltip or a carried item draws goes in
//! a layer over the rest, wherever the pass draws it.

use nadir_core::{Color, Handle, Rect, Vec2};
use nadir_render::{SpriteDraw, TextDraw, Texture, UiList, UiView, ViewImage};

use crate::style::NineSlice;

/// One thing drawn.
#[derive(Clone, Copy, Debug)]
enum Command {
    /// What follows is drawn in this view.
    View(UiView),
    Sprite(SpriteDraw),
    /// A text: its draw, and its bytes in [`DrawList::text`].
    Text(TextDraw, usize, usize),
    /// An image of one of the frame's world views.
    ViewImage(ViewImage),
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
/// closes: in the layer over the rest or not, and its index there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FrameSlot(bool, usize);

/// The commands of one pass, in order, in two layers, the second drawn over
/// the first, and their texts' characters. It keeps its memory when
/// cleared, so a pass that draws what the last did allocates nothing.
#[derive(Clone, Debug, Default)]
pub(crate) struct DrawList {
    commands: Vec<Command>,
    /// The layer over the rest.
    over: Vec<Command>,
    /// How many times [`DrawList::rise`] was called without a
    /// [`DrawList::fall`]: what is drawn goes over the rest while above 0.
    depth: u32,
    text: String,
}

impl DrawList {
    /// Forgets the commands, keeping their memory.
    pub(crate) fn clear(&mut self) {
        self.commands.clear();
        self.over.clear();
        self.depth = 0;
        self.text.clear();
    }

    /// Draws what follows over the rest, until [`DrawList::fall`]. Set the
    /// view after.
    pub(crate) fn rise(&mut self) {
        self.depth += 1;
    }

    /// Ends what the last [`DrawList::rise`] began.
    pub(crate) fn fall(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    /// Draws what follows under the layer over the rest again, whatever
    /// rose.
    pub(crate) fn clear_depth(&mut self) {
        self.depth = 0;
    }

    /// The layer drawn into now.
    fn layer(&mut self) -> &mut Vec<Command> {
        if self.depth > 0 {
            &mut self.over
        } else {
            &mut self.commands
        }
    }

    /// Draws what follows in `view`.
    pub(crate) fn view(&mut self, view: UiView) {
        self.layer().push(Command::View(view));
    }

    pub(crate) fn sprite(&mut self, sprite: SpriteDraw) {
        self.layer().push(Command::Sprite(sprite));
    }

    pub(crate) fn view_image(&mut self, image: ViewImage) {
        self.layer().push(Command::ViewImage(image));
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
        let end = self.text.len();
        self.layer().push(Command::Text(draw, start, end));
    }

    /// A frame, or a box where `slice` is `None`, over `rect`, which
    /// [`DrawList::set_frame`] may set later.
    pub(crate) fn frame(
        &mut self,
        slice: Option<NineSlice>,
        rect: Rect,
        color: Color,
    ) -> FrameSlot {
        let over = self.depth > 0;
        let layer = self.layer();
        layer.push(Command::Frame(Frame { slice, rect, color }));
        FrameSlot(over, layer.len() - 1)
    }

    /// Sets the rect of the frame at `slot`.
    pub(crate) fn set_frame(&mut self, slot: FrameSlot, rect: Rect) {
        let layer = if slot.0 {
            &mut self.over
        } else {
            &mut self.commands
        };
        if let Some(Command::Frame(frame)) = layer.get_mut(slot.1) {
            frame.rect = rect;
        }
    }

    /// Pushes the commands into `out`, in order, the layer over the rest
    /// last: a frame as its nine pieces, or as a box of `white`'s region
    /// `uv`; and puts back the view `out` had.
    pub(crate) fn replay(&self, out: &mut UiList, white: Handle<Texture>, uv: Rect) {
        let before = out.view();
        for command in self.commands.iter().chain(&self.over) {
            match *command {
                Command::View(view) => out.set_view(view),
                Command::Sprite(sprite) => out.sprite(sprite),
                Command::Text(draw, start, end) => out.text(draw, &self.text[start..end]),
                Command::ViewImage(image) => out.view_image(image),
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
