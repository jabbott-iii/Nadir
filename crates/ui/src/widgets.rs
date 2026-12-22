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

//! The widgets: a [`Ui`] that keeps what outlasts a pass, and the
//! [`UiPass`] of one pass, whose calls lay each widget out, read what the
//! player did to it, and record its drawing.

use std::any::Any;
use std::hash::Hash;
use std::sync::Arc;

use nadir_core::{Color, Handle, Rect, Vec2};
use nadir_render::{
    SpriteDraw, TextDraw, TextLayout, Texture, UiList, UiView, ViewImage, ViewSlot,
};

use crate::draw::{DrawList, FrameSlot};
use crate::field;
use crate::focus::{Direction, Wrap};
use crate::id::UiId;
use crate::input::{Press, UiInput};
use crate::layout::{Alignment, Container, Insets, Layout, Length};
use crate::measure::{GlyphAt, TextMeasure};
use crate::rich::{self, IconAt};
use crate::style::UiStyle;

mod drag;
mod popup;

pub use drag::{DRAG_START, Dropped, Item};
pub use popup::TOOLTIP_DELAY;

use drag::Carry;
use popup::{Context, Modal, TipWant};

/// How many passes a direction is held before it repeats: 0.4 s at the
/// 60 Hz tick.
pub const REPEAT_DELAY: u32 = 24;

/// How many passes apart a held direction repeats, after
/// [`REPEAT_DELAY`]: 0.1 s at the 60 Hz tick.
pub const REPEAT_EVERY: u32 = 6;

/// The directions, as a pass's `fired` indexes them.
const UP: usize = 0;
const DOWN: usize = 1;
const LEFT: usize = 2;
const RIGHT: usize = 3;

/// The width of the bar at a focused widget's left.
const FOCUS_BAR: f32 = 2.0;

/// The most no-break spaces an icon takes in rich text.
const MAX_ICON_SPACES: usize = 256;

/// The no-break space, whose width an icon's room counts in.
const NO_BREAK: &str = "\u{a0}";

/// A container opened in this pass, and what closing it does.
#[derive(Clone, Copy, Debug)]
enum Opened {
    Plain(UiId),
    /// A panel, whose frame it sets.
    Panel(UiId, FrameSlot),
    Scroll(ScrollOpen),
    /// A modal window or a context menu: a panel drawn over the rest, in a
    /// view of its own, that alone takes the pointer while it holds it.
    Popup {
        id: UiId,
        slot: FrameSlot,
        /// The view round it.
        outer: UiView,
    },
}

/// A scroll area open in this pass.
#[derive(Clone, Copy, Debug)]
struct ScrollOpen {
    id: UiId,
    /// The view round it.
    outer: UiView,
    /// How far down its content is scrolled in this pass.
    offset: f32,
    /// The rect of the active scope's focused widget, if this pass placed
    /// it inside.
    focus: Option<Rect>,
}

/// A scroll area's offset, and the largest it may be, from the last pass.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scrolled {
    id: UiId,
    offset: f32,
    max: f32,
}

/// What the click drags.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// A slider, which follows the pointer across.
    Slider(UiId),
    /// A scroll area's thumb, held `grab` units below its top.
    Thumb { id: UiId, grab: f32 },
}

/// The text field being edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Edit {
    id: UiId,
    /// The caret, a byte of its text.
    caret: usize,
    /// Whether this pass placed the field.
    seen: bool,
}

/// What the player did to a widget in this pass.
#[derive(Clone, Copy, Debug, Default)]
struct Acts {
    /// Confirmed while it had the focus, or clicked: pressed and released
    /// on it.
    activated: bool,
    /// Left or right, while it had the focus.
    left: bool,
    right: bool,
    /// It has the active scope's focus.
    focused: bool,
    /// The click went down on it and is held.
    held: bool,
    /// The pointer is over it, inside the clip.
    inside: bool,
}

/// A game's UI of widgets, kept from one pass to the next: the layout,
/// what the last pass drew, the focus, what the click holds, each scroll
/// area's offset, and the text field being edited.
///
/// # How a UI runs
///
/// As the menu kit does (ADR-0076), in two systems:
///
/// 1. **A tick system** makes the tick's [`UiInput`] and calls
///    [`Ui::begin`], which moves the focus by the directions pressed and
///    gives a [`UiPass`]. On it, the game opens its containers and calls
///    its widgets, each laid out at once and saying what the player did to
///    it: [`UiPass::button`] returns `true` when it is activated,
///    [`UiPass::slider`] changes the value it is given. The pass ends when
///    it drops.
/// 2. **A frame system** draws the last pass's widgets with
///    [`Ui::draw`], into the frame's UI list.
///
/// The actions are read in ticks, so that every press is seen once and a
/// replay replays what the keys and a pad did. The pointer, the wheel and
/// typed text are not in replays.
///
/// # Focus and the keys
///
/// The keys move the focus of one scope, the active one
/// ([`Ui::set_scope`]; the root's, [`UiId::ROOT`], at first), to the
/// nearest focusable widget in the direction pressed, wrapping round
/// ([`Layout::move_focus`]); left and right step a focused slider instead.
/// Held, a direction repeats after [`REPEAT_DELAY`] passes, then every
/// [`REPEAT_EVERY`]. Confirm activates the focused widget. The pointer
/// focuses the widget it moves onto in the active scope, and a click on a
/// widget focuses it and makes its scope the active one.
///
/// # Cost
///
/// A pass that lays out and draws what the last did allocates nothing.
#[derive(Clone, Debug)]
pub struct Ui {
    layout: Layout,
    draws: DrawList,
    opened: Vec<Opened>,
    /// The view of what is drawn now.
    view: UiView,
    /// The last pass's style's white region, which boxes are drawn of.
    white: Option<(Handle<Texture>, Rect)>,
    scope: UiId,
    /// The widget the click went down on, until it comes up.
    pressed: Option<UiId>,
    drag: Option<Drag>,
    scrolls: Vec<Scrolled>,
    edit: Option<Edit>,
    /// The focused slider of the last pass, and of this one, which takes
    /// left and right from the focus.
    horizontal: Option<UiId>,
    horizontal_next: Option<UiId>,
    /// How many passes each direction has been held.
    held: [u32; 4],
    /// Where the pointer was in the last pass.
    pointer: Option<Vec2>,
    /// The widgets that take no id of their own, counted in this pass.
    auto: u32,
    glyphs: Vec<GlyphAt>,
    rich: String,
    icons: Vec<IconAt>,
    /// What the player carries, picked up from a slot.
    carry: Option<Carry>,
    /// The payload carried, or the last one, kept for the next of its
    /// type.
    payload: Option<Arc<dyn Any + Send + Sync>>,
    /// The slot the click went down on, and where, until it moves far
    /// enough to pick up the slot's item.
    grab: Option<(UiId, Vec2)>,
    /// The widget a tooltip is wanted for, and for how many passes.
    tip: Option<(UiId, u32)>,
    tip_text: String,
    /// The modal window shown.
    modal: Option<Modal>,
    /// The open context menu.
    context: Option<Context>,
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

impl Ui {
    /// A UI with no pass yet: nothing to draw, no focus, the root's scope
    /// active.
    pub fn new() -> Self {
        Self {
            layout: Layout::new(),
            draws: DrawList::default(),
            opened: Vec::new(),
            view: UiView::default(),
            white: None,
            scope: UiId::ROOT,
            pressed: None,
            drag: None,
            scrolls: Vec::new(),
            edit: None,
            horizontal: None,
            horizontal_next: None,
            held: [0; 4],
            pointer: None,
            auto: 0,
            glyphs: Vec::new(),
            rich: String::new(),
            icons: Vec::new(),
            carry: None,
            payload: None,
            grab: None,
            tip: None,
            tip_text: String::new(),
            modal: None,
            context: None,
        }
    }

    /// Starts a pass, read with `input`, drawn in `style`, its text measured
    /// by `measure`: moves the active scope's focus by the directions
    /// pressed, by the last pass's widgets, unless a text field is being
    /// edited. Call the pass's widgets on the [`UiPass`] it gives; the pass
    /// ends when it drops.
    pub fn begin<'a>(
        &'a mut self,
        input: &UiInput<'a>,
        style: &'a UiStyle,
        measure: &'a mut dyn TextMeasure,
    ) -> UiPass<'a> {
        let directions = [input.up, input.down, input.left, input.right];
        let mut fired = [false; 4];
        for (direction, press) in directions.into_iter().enumerate() {
            fired[direction] = repeats(press, &mut self.held[direction]);
        }
        let mut keyed = false;
        if self.edit.is_none() {
            let focused = self.layout.focused(self.scope);
            let horizontal = focused.is_some() && focused == self.horizontal;
            let moves = [
                (UP, Direction::Up),
                (DOWN, Direction::Down),
                (LEFT, Direction::Left),
                (RIGHT, Direction::Right),
            ];
            for (index, direction) in moves {
                let taken = horizontal && (index == LEFT || index == RIGHT);
                if fired[index]
                    && !taken
                    && self
                        .layout
                        .move_focus(self.scope, direction, Wrap::Around)
                        .is_some()
                {
                    keyed = true;
                }
            }
        }
        if input.click.just_pressed {
            self.pressed = None;
            self.drag = None;
            self.grab = None;
        }
        let mut back_taken = false;
        if let Some(context) = &mut self.context {
            context.seen = false;
            // The menu press, or back, closes an open menu: the press opens
            // no other.
            if input.menu.just_pressed || input.back.just_pressed {
                context.closing = true;
                back_taken = input.back.just_pressed;
            }
        } else if input.back.just_pressed && self.carry.is_some() {
            self.return_carry();
            back_taken = true;
        }
        let moved = input.pointer.is_some() && input.pointer != self.pointer;
        self.draws.clear();
        self.opened.clear();
        self.view = UiView::new(style.scale);
        self.draws.view(self.view);
        self.white = Some((style.white, style.white_uv));
        self.horizontal_next = None;
        self.auto = 0;
        if let Some(edit) = &mut self.edit {
            edit.seen = false;
        }
        self.layout.begin(input.size);
        UiPass {
            ui: self,
            input: *input,
            style,
            measure,
            fired,
            moved,
            keyed,
            wheel_taken: false,
            last: None,
            back_taken,
            tip: None,
            modal_seen: None,
        }
    }

    /// Draws the last pass's widgets into `out`, in front of what was
    /// pushed before, in the views the pass set; `out`'s view is put back
    /// after. Before a pass, it draws nothing.
    pub fn draw(&self, out: &mut UiList) {
        if let Some((white, uv)) = self.white {
            self.draws.replay(out, white, uv);
        }
    }

    /// The layout, as the last pass left it: [`Layout::rect`] finds where
    /// it put a widget.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The scope the keys move the focus in.
    pub fn scope(&self) -> UiId {
        self.scope
    }

    /// Makes `scope` the one the keys move the focus in: [`UiId::ROOT`], or
    /// the id of a container with a focus of its own, such as a window.
    pub fn set_scope(&mut self, scope: UiId) {
        self.scope = scope;
    }

    /// The active scope's focused widget.
    pub fn focused(&self) -> Option<UiId> {
        self.layout.focused(self.scope)
    }

    /// Gives the active scope's focus to `id`, or takes it away.
    pub fn set_focus(&mut self, id: Option<UiId>) {
        self.layout.set_focus(self.scope, id);
    }

    /// The text field being edited. While there is one, the game turns its
    /// input's text mode on (`nadir_input::Input::set_text_mode`), so that
    /// typing moves nothing in the game.
    pub fn editing(&self) -> Option<UiId> {
        self.edit.map(|edit| edit.id)
    }

    /// How far down the scroll area `id` was scrolled in the last pass.
    pub fn scroll_offset(&self, id: UiId) -> Option<f32> {
        self.scrolled(id).map(|scrolled| scrolled.offset)
    }

    /// Scrolls the scroll area `id` to `offset` from its top, held within
    /// its content in its next pass: 0 is its top.
    pub fn set_scroll_offset(&mut self, id: UiId, offset: f32) {
        let max = self
            .scrolled(id)
            .map_or(f32::INFINITY, |scrolled| scrolled.max);
        self.keep_scroll(id, offset, max);
    }

    fn scrolled(&self, id: UiId) -> Option<Scrolled> {
        self.scrolls
            .iter()
            .find(|scrolled| scrolled.id == id)
            .copied()
    }

    fn keep_scroll(&mut self, id: UiId, offset: f32, max: f32) {
        match self.scrolls.iter_mut().find(|scrolled| scrolled.id == id) {
            Some(scrolled) => {
                scrolled.offset = offset;
                scrolled.max = max;
            }
            None => self.scrolls.push(Scrolled { id, offset, max }),
        }
    }
}

/// Whether a direction held as `press` acts in this pass, with `held` the
/// passes it has been held, which this keeps: as it is pressed, then after
/// [`REPEAT_DELAY`] passes, then every [`REPEAT_EVERY`].
fn repeats(press: Press, held: &mut u32) -> bool {
    if press.just_pressed {
        *held = 0;
        return true;
    }
    if !press.held {
        *held = 0;
        return false;
    }
    *held = held.saturating_add(1);
    *held >= REPEAT_DELAY && (*held - REPEAT_DELAY).is_multiple_of(REPEAT_EVERY)
}

/// One pass of a [`Ui`]: each call lays a container or a widget out as the
/// next child of the innermost open container, reads what the player did
/// to it, and records its drawing. Made by [`Ui::begin`]; dropping it ends
/// the pass, closing what is left open.
///
/// Sizes are in UI units. A widget with a label takes its id from the label
/// under the innermost open container ([`Layout::id`]), so two widgets of
/// one label need containers of their own; a list's rows and tabs take
/// their index. Every text may hold the color markup
/// (`nadir_render::TextLayout::markup`), but a text field's, which is drawn
/// as typed.
pub struct UiPass<'a> {
    ui: &'a mut Ui,
    input: UiInput<'a>,
    style: &'a UiStyle,
    measure: &'a mut dyn TextMeasure,
    /// Whether each direction acts in this pass, repeats included.
    fired: [bool; 4],
    /// Whether the pointer moved since the last pass.
    moved: bool,
    /// Whether the keys moved the focus in this pass.
    keyed: bool,
    /// Whether a scroll area took the wheel.
    wheel_taken: bool,
    /// The widget or container placed last, for a tooltip or a context
    /// menu.
    last: Option<(UiId, Rect)>,
    /// Whether back closed a context menu or returned what was carried.
    back_taken: bool,
    /// The widget whose tooltip this pass shows, if it is wanted long
    /// enough.
    tip: Option<TipWant>,
    /// The last modal window this pass showed.
    modal_seen: Option<UiId>,
}

impl UiPass<'_> {
    /// The id of `key` under the innermost open container.
    pub fn id(&self, key: impl Hash) -> UiId {
        self.ui.layout.id(key)
    }

    /// Opens a container of `id`, as [`Layout::open`] does. Close it with
    /// [`UiPass::close`].
    pub fn open(&mut self, id: UiId, container: Container) {
        self.ui.layout.open(id, container);
        self.ui.opened.push(Opened::Plain(id));
    }

    /// Opens a panel: a container of `id`, as [`Layout::open`] does, behind
    /// whose children its frame is drawn ([`UiStyle::panel`]), as large as
    /// the container is once [`UiPass::close`] closes it.
    pub fn panel(&mut self, id: UiId, container: Container) {
        let slot = self.ui.draws.frame(
            self.style.panel,
            Rect::new(Vec2::ZERO, Vec2::ZERO),
            self.style.colors.panel,
        );
        self.ui.layout.open(id, container);
        self.ui.opened.push(Opened::Panel(id, slot));
    }

    /// Opens a scroll area of `id`, `width` wide and `height` high: a
    /// column, its children stretched across, moved up by its offset and
    /// clipped to its rect as it opens ([`Layout::current`]). Give it a
    /// fixed or filling height: one that fits its children never scrolls.
    /// Close it with [`UiPass::close`].
    ///
    /// Its offset is held between 0 and how far its children reach past
    /// its height. It moves:
    ///
    /// - by the wheel, [`UiStyle::wheel`] a line, while the pointer is over
    ///   the innermost scroll area that can scroll;
    /// - by the scroll bar, [`UiStyle::scroll_bar`] wide at its right,
    ///   drawn when it can scroll: the click drags its thumb, and pressed on
    ///   its track, puts the thumb's middle there first;
    /// - by the keys: a widget they focus is scrolled into view.
    ///
    /// What the wheel and the bar do shows in the next pass, as its
    /// children are placed by then.
    pub fn scroll(&mut self, id: UiId, width: Length, height: Length) {
        let offset = self.ui.scrolled(id).map_or(0.0, |scrolled| {
            scrolled.offset.clamp(0.0, scrolled.max.max(0.0))
        });
        let container = Container::column()
            .width(width)
            .height(height)
            .padding(Insets {
                right: self.style.scroll_bar,
                ..Insets::ZERO
            })
            .align(Alignment::Stretch)
            .scrolled(Vec2::new(0.0, offset));
        self.ui.layout.open(id, container);
        let rect = self.ui.layout.current();
        let outer = self.ui.view;
        self.set_view(outer.clipped(rect));
        self.ui.opened.push(Opened::Scroll(ScrollOpen {
            id,
            outer,
            offset,
            focus: None,
        }));
    }

    /// Closes the innermost open container, panel, scroll area, modal
    /// window or context menu: its rect, as [`Layout::close`] gives it.
    /// `None` when the pass has none open. A tooltip after it is the
    /// container's.
    pub fn close(&mut self) -> Option<Rect> {
        let (id, rect) = match self.ui.opened.pop()? {
            Opened::Plain(id) => (id, self.ui.layout.close()),
            Opened::Panel(id, slot) => {
                let rect = self.ui.layout.close();
                if let Some(rect) = rect {
                    self.ui.draws.set_frame(slot, rect);
                }
                (id, rect)
            }
            Opened::Scroll(open) => (open.id, self.close_scroll(open)),
            Opened::Popup { id, slot, outer } => {
                let rect = self.ui.layout.close();
                if let Some(rect) = rect {
                    self.ui.draws.set_frame(slot, rect);
                }
                self.ui.draws.fall();
                self.set_view(outer);
                (id, rect)
            }
        };
        if let Some(rect) = rect {
            self.last = Some((id, rect));
        }
        rect
    }

    /// Leaves `amount` units of space before the next child, as
    /// [`Layout::space`] does.
    pub fn space(&mut self, amount: f32) {
        self.ui.layout.space(amount);
    }

    /// Whether back was pressed in this pass, for the game to act on: not
    /// when it closed a context menu or returned what was carried.
    pub fn back(&self) -> bool {
        self.input.back.just_pressed && !self.back_taken
    }

    /// A line of text: its rect.
    pub fn label(&mut self, text: &str) -> Rect {
        self.text_widget(text, None, &[])
    }

    /// A text that wraps at `width` (a width that is not above 0 wraps at
    /// each word): its rect, `width` wide at least, as the font's layout
    /// says (`nadir_render::TextLayout::max_width`).
    pub fn wrapped(&mut self, text: &str, width: f32) -> Rect {
        self.text_widget(text, Some(width), &[])
    }

    /// A text with icons in it, wrapping at `width` if it is given: its
    /// rect. The tag `{i:N}` draws `icons[N]` there, at its size, as a
    /// word that does not break: its room is a run of no-break spaces of
    /// the font as wide as the icon at least, so the font needs a space,
    /// and the icon is in the middle of its room and of its line. A tag of an icon past the list draws
    /// nothing, and `{{` is a `{`, so `{{i:0}` is text. Each icon is drawn
    /// as its sprite is given, but where and as large as said.
    pub fn rich(&mut self, text: &str, width: Option<f32>, icons: &[SpriteDraw]) -> Rect {
        self.text_widget(text, width, icons)
    }

    /// An image: `sprite`'s texture and region, tint and blend, as large as
    /// it is given, laid out as a widget of its size: its rect.
    pub fn image(&mut self, sprite: SpriteDraw) -> Rect {
        let id = self.auto_id();
        let rect = self.place(id, sprite.size);
        let mut drawn = sprite;
        drawn.position = rect.min;
        drawn.size = rect.size();
        drawn.pivot = Vec2::ZERO;
        self.ui.draws.sprite(drawn);
        rect
    }

    /// The picture of the frame's world view `view`, such as a minimap,
    /// stretched to `size`, laid out as a widget of that size: its rect.
    ///
    /// The pass records only which view it shows, and where. The camera is
    /// the frame's: a system of each frame sets it in
    /// `nadir_render::RenderFrame::views`, so the picture moves smoothly
    /// between ticks. Where no view is set there, nothing is drawn.
    pub fn world_view(&mut self, view: ViewSlot, size: Vec2) -> Rect {
        let id = self.auto_id();
        let rect = self.place(id, size);
        self.ui.draws.view_image(ViewImage::new(view, rect));
        rect
    }

    /// A progress bar of `size`, filled from its left by `fraction`, held
    /// between 0 and 1 (NaN is 0): its rect.
    pub fn progress(&mut self, fraction: f32, size: Vec2) -> Rect {
        let id = self.auto_id();
        let rect = self.place(id, size);
        let fraction = if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        };
        let fill = Rect::from_min_size(rect.min, Vec2::new(rect.width() * fraction, rect.height()));
        let colors = self.style.colors;
        self.quad(rect, colors.track);
        self.quad(fill, colors.accent);
        rect
    }

    /// A button, its label in its middle, [`UiStyle::row`] high: `true` in
    /// the pass it is activated, by confirm while it has the focus, or by a
    /// click pressed and released on it.
    pub fn button(&mut self, label: &str) -> bool {
        let text = self.text_size(label);
        let size = Vec2::new(
            text.x + 2.0 * self.style.padding,
            self.style.row.max(text.y),
        );
        let id = self.ui.layout.id(label);
        let rect = self.place_focusable(id, size);
        let acts = self.interact(id, rect);
        let color = self.box_color(&acts, false);
        self.ui.draws.frame(self.style.button, rect, color);
        self.focus_bar(&acts, rect);
        self.centered(rect, label, text);
        acts.activated
    }

    /// A toggle: a box, filled while `on`, then its label. Activating it
    /// flips `on`: `true` in the pass it flipped.
    pub fn toggle(&mut self, label: &str, on: &mut bool) -> bool {
        let padding = self.style.padding;
        let row = self.style.row;
        let side = (row - 2.0 * padding).max(0.0);
        let text = self.text_size(label);
        let size = Vec2::new(3.0 * padding + side + text.x, row.max(text.y));
        let id = self.ui.layout.id(label);
        let rect = self.place_focusable(id, size);
        let acts = self.interact(id, rect);
        if acts.activated {
            *on = !*on;
        }
        let colors = self.style.colors;
        let middle = rect.center().y;
        let check = Rect::from_min_size(
            Vec2::new(rect.min.x + padding, middle - side * 0.5),
            Vec2::splat(side),
        );
        let color = self.box_color(&acts, false);
        self.quad(rect, color);
        self.focus_bar(&acts, rect);
        self.quad(check, colors.track);
        if *on {
            let inset = (side * 0.25).floor();
            let fill = Rect::new(
                check.min + Vec2::splat(inset),
                check.max - Vec2::splat(inset),
            );
            self.quad(fill, colors.accent);
        }
        self.draw_text(
            Vec2::new(check.max.x + padding, middle - text.y * 0.5),
            label,
            TextLayout::new(),
            colors.text,
        );
        acts.activated
    }

    /// A slider from `min` to `max`: its label, then a track
    /// [`UiStyle::slider`] wide, filled to `value`. Left and right while it
    /// has the focus step `value` by `step`, within the ends, and do not
    /// move the focus; a click on it, then a drag, sets it where the
    /// pointer is across the track, to the nearest step from the lower
    /// end. A step that is not above 0 is a hundredth of the range. A
    /// `value` outside the ends, or NaN, is brought inside. `true` in the
    /// pass it changed.
    pub fn slider(&mut self, label: &str, value: &mut f32, min: f32, max: f32, step: f32) -> bool {
        let finite = |end: f32| if end.is_finite() { end } else { 0.0 };
        let (min, max) = (finite(min), finite(max));
        let (low, high) = (min.min(max), min.max(max));
        let span = high - low;
        let step = if step > 0.0 && step.is_finite() {
            step
        } else {
            span / 100.0
        };
        let padding = self.style.padding;
        let text = self.text_size(label);
        let size = Vec2::new(
            3.0 * padding + text.x + self.style.slider,
            self.style.row.max(text.y),
        );
        let id = self.ui.layout.id(label);
        let rect = self.place_focusable(id, size);
        let acts = self.interact(id, rect);
        if acts.focused {
            self.ui.horizontal_next = Some(id);
        }
        let before = *value;
        let mut now = if before.is_nan() {
            low
        } else {
            before.clamp(low, high)
        };
        if acts.left {
            now = (now - step).max(low);
        }
        if acts.right {
            now = (now + step).min(high);
        }
        let middle = rect.center().y;
        let track = Rect::from_min_size(
            Vec2::new(
                rect.max.x - padding - self.style.slider,
                middle - self.style.track * 0.5,
            ),
            Vec2::new(self.style.slider, self.style.track),
        );
        let input = self.input;
        if input.click.just_pressed && acts.inside {
            self.ui.drag = Some(Drag::Slider(id));
        }
        if self.ui.drag == Some(Drag::Slider(id))
            && input.click.held
            && let Some(at) = input.pointer
        {
            let across = if track.width() > 0.0 {
                ((at.x - track.min.x) / track.width()).clamp(0.0, 1.0)
            } else {
                0.0
            };
            now = if step > 0.0 {
                (low + (across * span / step).round() * step).min(high)
            } else {
                low
            };
        }
        *value = now;
        let fraction = if span > 0.0 { (now - low) / span } else { 0.0 };
        let colors = self.style.colors;
        let color = self.box_color(&acts, false);
        self.quad(rect, color);
        self.focus_bar(&acts, rect);
        self.draw_text(
            Vec2::new(rect.min.x + padding, middle - text.y * 0.5),
            label,
            TextLayout::new(),
            colors.text,
        );
        self.quad(track, colors.track);
        let fill = Rect::from_min_size(
            track.min,
            Vec2::new(track.width() * fraction, track.height()),
        );
        self.quad(fill, colors.accent);
        now.to_bits() != before.to_bits()
    }

    /// A row of a list: its label at its left, its box in
    /// [`UiColors::selected`](crate::UiColors::selected) while `selected`.
    /// It takes its id from `key`, such as its index or its item's id:
    /// `true` in the pass it is activated.
    pub fn selectable(&mut self, key: impl Hash, label: &str, selected: bool) -> bool {
        let text = self.text_size(label);
        let padding = self.style.padding;
        let size = Vec2::new(text.x + 2.0 * padding, self.style.row.max(text.y));
        let id = self.ui.layout.id(key);
        let rect = self.place_focusable(id, size);
        let acts = self.interact(id, rect);
        let color = self.box_color(&acts, selected);
        self.quad(rect, color);
        self.focus_bar(&acts, rect);
        let colors = self.style.colors;
        self.draw_text(
            Vec2::new(rect.min.x + padding, rect.center().y - text.y * 0.5),
            label,
            TextLayout::new(),
            colors.text,
        );
        acts.activated
    }

    /// A list of `size`: a scroll area of id `id` whose rows are
    /// `labels`, each a [`UiPass::selectable`] of its index. Activating a
    /// row selects it: `true` in the pass `selected` changed.
    pub fn list<S: AsRef<str>>(
        &mut self,
        id: UiId,
        size: Vec2,
        labels: impl IntoIterator<Item = S>,
        selected: &mut Option<usize>,
    ) -> bool {
        self.scroll(id, Length::Fixed(size.x), Length::Fixed(size.y));
        let mut changed = false;
        for (index, label) in labels.into_iter().enumerate() {
            let chosen = *selected == Some(index);
            if self.selectable(index, label.as_ref(), chosen) && !chosen {
                *selected = Some(index);
                changed = true;
            }
        }
        self.close();
        changed
    }

    /// A row of tabs, a container of id `id`, [`UiStyle::gap`] apart, each
    /// a focusable widget of its index: the tab at `selected` in
    /// [`UiColors::selected`](crate::UiColors::selected). Activating a tab
    /// selects it: `true` in the pass `selected` changed.
    pub fn tabs<S: AsRef<str>>(
        &mut self,
        id: UiId,
        labels: impl IntoIterator<Item = S>,
        selected: &mut usize,
    ) -> bool {
        self.open(id, Container::row().spacing(self.style.gap));
        let mut changed = false;
        for (index, label) in labels.into_iter().enumerate() {
            let label = label.as_ref();
            let text = self.text_size(label);
            let size = Vec2::new(
                text.x + 2.0 * self.style.padding,
                self.style.row.max(text.y),
            );
            let tab = self.ui.layout.id(index);
            let rect = self.place_focusable(tab, size);
            let acts = self.interact(tab, rect);
            if acts.activated && *selected != index {
                *selected = index;
                changed = true;
            }
            let color = self.box_color(&acts, *selected == index);
            self.quad(rect, color);
            self.focus_bar(&acts, rect);
            self.centered(rect, label, text);
        }
        self.close();
        changed
    }

    /// A text field `width` wide, of id `key`, showing `text`, which holds
    /// `max_chars` characters at most. Activating it starts editing it, with
    /// the caret at the end: the keys and text typed
    /// ([`UiInput::typed`]) then edit it, and the keys move no focus,
    /// until Enter, Escape, a click elsewhere, the window losing the focus,
    /// or a pass that does not show it. [`Ui::editing`] says which field is
    /// being edited, for the game to turn its input's text mode on. Its
    /// text is drawn as typed, with no markup, clipped to its box, and
    /// moved left as far as the caret needs. `true` in the pass the text
    /// changed.
    pub fn text_field(
        &mut self,
        key: impl Hash,
        text: &mut String,
        width: f32,
        max_chars: usize,
    ) -> bool {
        let padding = self.style.padding;
        let line = self.measure.line_height();
        let size = Vec2::new(width, self.style.row.max(line));
        let id = self.ui.layout.id(key);
        let rect = self.place_focusable(id, size);
        let acts = self.interact(id, rect);
        let input = self.input;
        let mut changed = false;
        match self.ui.edit {
            Some(edit) if edit.id == id => {
                if input.click.just_pressed && !acts.inside {
                    self.ui.edit = None;
                } else {
                    let mut caret = edit.caret;
                    let edited = field::edit(text, &mut caret, max_chars, input.typed);
                    changed = edited.changed;
                    self.ui.edit = (!edited.ended).then_some(Edit {
                        id,
                        caret,
                        seen: true,
                    });
                }
            }
            _ if acts.activated => {
                self.ui.edit = Some(Edit {
                    id,
                    caret: text.len(),
                    seen: true,
                });
            }
            _ => {}
        }
        let editing = self.ui.edit.filter(|edit| edit.id == id);
        let colors = self.style.colors;
        let edge = if acts.focused || editing.is_some() {
            colors.focus
        } else {
            colors.widget
        };
        let inside = Rect::new(rect.min + Vec2::ONE, rect.max - Vec2::ONE);
        self.quad(rect, edge);
        self.quad(inside, colors.track);
        let area = Rect::from_min_size(
            Vec2::new(rect.min.x + padding, rect.center().y - line * 0.5),
            Vec2::new((rect.width() - 2.0 * padding).max(0.0), line),
        );
        let mut plain = TextLayout::new();
        plain.markup = false;
        let caret_x = editing.map(|edit| self.caret_x(text, edit.caret, &plain));
        let shift = caret_x.map_or(0.0, |x| (x + 1.0 - area.width()).max(0.0));
        let outer = self.ui.view;
        self.set_view(outer.clipped(inside));
        self.draw_text(
            Vec2::new(area.min.x - shift, area.min.y),
            text,
            plain,
            colors.text,
        );
        if let Some(x) = caret_x {
            let caret = Rect::from_min_size(
                Vec2::new(area.min.x - shift + x, area.min.y),
                Vec2::new(1.0, line),
            );
            self.quad(caret, colors.accent);
        }
        self.set_view(outer);
        changed
    }

    /// Lays out and draws a text widget: see [`UiPass::rich`].
    fn text_widget(&mut self, text: &str, width: Option<f32>, icons: &[SpriteDraw]) -> Rect {
        let mut layout = TextLayout::new();
        // A float cast to an integer saturates, and NaN is 0.
        layout.max_width = width.map(|width| width.max(0.0) as u32);
        let id = self.auto_id();
        let color = self.style.colors.text;
        if icons.is_empty() {
            let size = self.measure.measure(text, &layout);
            let rect = self.place(id, size);
            self.draw_text(rect.min, text, layout, color);
            return rect;
        }
        let room = self.measure.measure(NO_BREAK, &TextLayout::new()).x;
        let spaces = |icon: usize| {
            let width = icons.get(icon).map_or(0.0, |icon| icon.size.x);
            if room > 0.0 {
                // A float cast to an integer saturates, and NaN is 0.
                ((width / room).ceil() as usize).min(MAX_ICON_SPACES)
            } else {
                1
            }
        };
        let ui = &mut *self.ui;
        rich::expand(text, icons.len(), spaces, &mut ui.rich, &mut ui.icons);
        ui.glyphs.clear();
        let size = self.measure.layout(&ui.rich, &layout, &mut ui.glyphs);
        let rect = ui.layout.widget(id, size);
        self.last = Some((id, rect));
        let ui = &mut *self.ui;
        let mut draw = TextDraw::new(self.style.font, rect.min);
        draw.layout = layout;
        draw.color = color;
        ui.draws.text(draw, &ui.rich);
        let line = self.measure.line_height();
        for at in &ui.icons {
            let (Some(icon), Some(glyph)) = (
                icons.get(at.icon),
                ui.glyphs.iter().find(|glyph| glyph.byte == at.byte),
            ) else {
                continue;
            };
            // In the middle of its room, which is as wide as it at least,
            // and of its line.
            let wide = spaces(at.icon) as f32 * room;
            let left = glyph.x + ((wide - icon.size.x) * 0.5).max(0.0);
            let top = glyph.line as f32 * line + (line - icon.size.y) * 0.5;
            let mut sprite = *icon;
            sprite.position = rect.min + Vec2::new(left, top);
            sprite.pivot = Vec2::ZERO;
            ui.draws.sprite(sprite);
        }
        rect
    }

    /// Closes a scroll area: takes the wheel, the bar and the keys' focus,
    /// keeps its offset for the next pass, and draws its bar.
    fn close_scroll(&mut self, open: ScrollOpen) -> Option<Rect> {
        let content = self.ui.layout.extent().y;
        let rect = self.ui.layout.close()?;
        self.set_view(open.outer);
        let max = (content - rect.height()).max(0.0);
        let bar = self.style.scroll_bar;
        let track = Rect::new(Vec2::new(rect.max.x - bar, rect.min.y), rect.max);
        let length = track.height();
        let thumb_length = if content > 0.0 {
            (rect.height() / content * length).clamp((2.0 * bar).min(length), length)
        } else {
            length
        };
        let room = length - thumb_length;
        let thumb_top = |offset: f32| {
            if max > 0.0 && room > 0.0 {
                track.min.y + offset / max * room
            } else {
                track.min.y
            }
        };
        let thumb = Rect::from_min_size(
            Vec2::new(track.min.x, thumb_top(open.offset)),
            Vec2::new(bar, thumb_length),
        );
        let input = self.input;
        let blocked = self.blocked();
        let pointer = input
            .pointer
            .filter(|at| !blocked && open.outer.clip().is_none_or(|clip| clip.contains(*at)));
        let mut offset = open.offset;
        if !self.wheel_taken
            && input.wheel.y != 0.0
            && max > 0.0
            && pointer.is_some_and(|at| rect.contains(at))
        {
            offset -= input.wheel.y * self.style.wheel;
            self.wheel_taken = true;
        }
        if max > 0.0
            && input.click.just_pressed
            && let Some(at) = pointer
            && track.contains(at)
        {
            let grab = if thumb.contains(at) {
                at.y - thumb.min.y
            } else {
                thumb_length * 0.5
            };
            self.ui.drag = Some(Drag::Thumb { id: open.id, grab });
        }
        if let Some(Drag::Thumb { id, grab }) = self.ui.drag
            && id == open.id
            && input.click.held
            && let Some(at) = input.pointer
            && room > 0.0
        {
            offset = (at.y - grab - track.min.y) / room * max;
        }
        if self.keyed
            && let Some(focus) = open.focus
        {
            if focus.min.y < rect.min.y {
                offset -= rect.min.y - focus.min.y;
            } else if focus.max.y > rect.max.y {
                offset += (focus.max.y - rect.max.y).min(focus.min.y - rect.min.y);
            }
        }
        let offset = if offset.is_nan() {
            0.0
        } else {
            offset.clamp(0.0, max)
        };
        self.ui.keep_scroll(open.id, offset, max);
        if max > 0.0 {
            let colors = self.style.colors;
            self.quad(track, colors.track);
            self.quad(thumb, colors.accent);
        }
        Some(rect)
    }

    /// What the player did to the focusable widget `id` at `rect` in this
    /// pass, with the focus and what the click holds brought up to date.
    fn interact(&mut self, id: UiId, rect: Rect) -> Acts {
        let input = self.input;
        let scope = self.ui.layout.scope();
        let inside = self.pointer_on(rect);
        let editing = self.ui.edit.is_some();
        if inside && self.moved && !editing && scope == self.ui.scope {
            self.ui.layout.set_focus(scope, Some(id));
        }
        if inside && input.click.just_pressed {
            self.ui.pressed = Some(id);
            self.ui.scope = scope;
            self.ui.layout.set_focus(scope, Some(id));
        }
        if inside && input.menu.just_pressed && !editing {
            self.ui.scope = scope;
            self.ui.layout.set_focus(scope, Some(id));
        }
        let focused = scope == self.ui.scope && self.ui.layout.focused(scope) == Some(id);
        if focused
            && let Some(Opened::Scroll(open)) = self
                .ui
                .opened
                .iter_mut()
                .rev()
                .find(|opened| matches!(opened, Opened::Scroll(_)))
        {
            open.focus = Some(rect);
        }
        let keys = focused && !editing;
        let held = self.ui.pressed == Some(id);
        Acts {
            activated: (keys && input.confirm.just_pressed)
                || (held && inside && input.click.just_released),
            left: keys && self.fired[LEFT],
            right: keys && self.fired[RIGHT],
            focused,
            held: held && input.click.held,
            inside,
        }
    }

    /// Places a widget of `id` that cannot be focused, as the last.
    fn place(&mut self, id: UiId, size: Vec2) -> Rect {
        let rect = self.ui.layout.widget(id, size);
        self.last = Some((id, rect));
        rect
    }

    /// Places a focusable widget of `id`, as the last.
    fn place_focusable(&mut self, id: UiId, size: Vec2) -> Rect {
        let rect = self.ui.layout.focusable(id, size);
        self.last = Some((id, rect));
        rect
    }

    /// Whether the pointer is over `rect`, inside the clip, and not held by
    /// a modal window or a context menu the widget is outside.
    fn pointer_on(&self, rect: Rect) -> bool {
        !self.blocked()
            && self.input.pointer.is_some_and(|at| {
                rect.contains(at) && self.ui.view.clip().is_none_or(|clip| clip.contains(at))
            })
    }

    /// Whether a modal window or a context menu holds the pointer, since the
    /// last pass, and the pass is outside it now: the open context menu,
    /// else the modal window.
    fn blocked(&self) -> bool {
        let holder = self
            .ui
            .context
            .map(|context| context.id)
            .or(self.ui.modal.map(|modal| modal.id));
        holder.is_some_and(|holder| {
            !self
                .ui
                .opened
                .iter()
                .any(|opened| matches!(opened, Opened::Popup { id, .. } if *id == holder))
        })
    }

    /// A widget's box color: pressed while the click holds it over it, then
    /// selected, then focused, then at rest.
    fn box_color(&self, acts: &Acts, selected: bool) -> Color {
        let colors = &self.style.colors;
        if acts.held && acts.inside {
            colors.pressed
        } else if selected {
            colors.selected
        } else if acts.focused {
            colors.focus
        } else {
            colors.widget
        }
    }

    /// The accent's bar at a focused widget's left.
    fn focus_bar(&mut self, acts: &Acts, rect: Rect) {
        if acts.focused {
            let bar = Rect::from_min_size(
                rect.min,
                Vec2::new(FOCUS_BAR.min(rect.width()), rect.height()),
            );
            self.quad(bar, self.style.colors.accent);
        }
    }

    /// The size of a one-line text with markup.
    fn text_size(&self, text: &str) -> Vec2 {
        self.measure.measure(text, &TextLayout::new())
    }

    /// `text`, of size `size`, in the middle of `rect`.
    fn centered(&mut self, rect: Rect, text: &str, size: Vec2) {
        let at = rect.center() - size * 0.5;
        self.draw_text(at, text, TextLayout::new(), self.style.colors.text);
    }

    fn draw_text(&mut self, at: Vec2, text: &str, layout: TextLayout, color: Color) {
        let mut draw = TextDraw::new(self.style.font, at);
        draw.layout = layout;
        draw.color = color;
        self.ui.draws.text(draw, text);
    }

    fn quad(&mut self, rect: Rect, color: Color) {
        self.ui
            .draws
            .quad(self.style.white, self.style.white_uv, rect, color);
    }

    /// Where the caret before byte `caret` of the one-line `text` goes.
    fn caret_x(&mut self, text: &str, caret: usize, layout: &TextLayout) -> f32 {
        self.ui.glyphs.clear();
        self.measure.layout(text, layout, &mut self.ui.glyphs);
        let mut end = 0.0;
        for glyph in &self.ui.glyphs {
            if glyph.byte >= caret {
                return glyph.x;
            }
            end = glyph.x + glyph.advance;
        }
        end
    }

    fn set_view(&mut self, view: UiView) {
        self.ui.view = view;
        self.ui.draws.view(view);
    }

    /// The id of a widget that takes none: counted in the pass, under the
    /// innermost open container.
    fn auto_id(&mut self) -> UiId {
        self.ui.auto = self.ui.auto.wrapping_add(1);
        self.ui.layout.id(("#auto", self.ui.auto))
    }
}

impl Drop for UiPass<'_> {
    /// Ends the pass: closes what is left open, finishes the layout,
    /// returns what the pointer carried if the click came up on no slot,
    /// draws what is carried and the tooltip, closes a context menu or a
    /// modal window the pass did not show, focuses the first widget of one
    /// it showed for the first time, lets go of what the click held once it
    /// is up, and stops editing a field the pass did not show.
    fn drop(&mut self) {
        while self.close().is_some() {}
        self.ui.opened.clear();
        self.ui.draws.clear_depth();
        self.ui.layout.finish();
        let click = self.input.click;
        self.end_carry();
        self.end_tooltip();
        self.end_context();
        self.end_modal();
        if !click.held || click.just_released {
            self.ui.pressed = None;
            self.ui.drag = None;
            self.ui.grab = None;
        }
        if self.ui.edit.is_some_and(|edit| !edit.seen) {
            self.ui.edit = None;
        }
        self.ui.horizontal = self.ui.horizontal_next;
        self.ui.pointer = self.input.pointer;
    }
}

#[cfg(test)]
mod tests;
