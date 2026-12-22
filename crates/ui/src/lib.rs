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

//! The game UI toolkit of the Nadir engine: an immediate-mode layout of
//! containers and widgets, done in one pass each tick or frame, with ids,
//! anchors and focus that moves by direction (roadmap M16, ADR-0127), and
//! the widgets laid out on it, from buttons to scroll areas and text
//! fields (ADR-0129), with drag and drop, tooltips, modal windows and
//! context menus (ADR-0130).
//!
//! It depends on nadir-core, nadir-input, for the keys and text typed, and
//! nadir-render, which it draws with, and knows nothing of entities. Games reach it through the facade, which re-exports it as
//! `nadir::ui`, and whose menu kit (`nadir::menu`) lays its column out
//! with it. Its design is `docs/subsystems/ui.md` in the
//! [repository](https://github.com/jabbott-iii/Nadir). The developers'
//! debug UI, in nadir-debug, keeps its own code.
//!
//! "Immediate mode" means no tree of widgets is kept: each pass, the
//! game's code calls the layout for each container and widget it shows,
//! and gets each one's rect back at once, to draw it or to check the
//! pointer against it. The layout keeps only what must outlast a pass:
//! each rect by its id, and each scope's focus.
//!
//! # The parts
//!
//! - **Ids:** [`UiId`], the hash of a parent's id and a key: a label, or a
//!   list row's index.
//! - **Layout:** [`Layout`], which places [`Container`]s, each arranged as
//!   an [`Arrange`] (a row, a column, a grid or an overlay), sized by
//!   [`Length`]s between a minimum and a maximum, with [`Insets`] of
//!   padding, spacing, and an [`Alignment`] of its children.
//! - **Anchors:** [`Anchor`], which takes a container out of its parent's
//!   flow to an [`Edge`] of the UI, a UI point, or a world point.
//! - **Focus:** [`Layout::nearest`] and [`Layout::move_focus`], which move
//!   a [`Scope`]'s focus to the nearest focusable widget in a
//!   [`Direction`], or [`Wrap`] round.
//! - **Widgets:** [`Ui`], kept from pass to pass, and the [`UiPass`] that
//!   [`Ui::begin`] gives, whose methods are the widgets: panels, labels,
//!   rich text, images, pictures of the world from a camera of their own
//!   ([`UiPass::world_view`]), progress bars, buttons, toggles, sliders,
//!   rows, lists, tabs, scroll areas and text fields. A pass reads a
//!   [`UiInput`] of [`Press`]es, and a held direction repeats after
//!   [`REPEAT_DELAY`] passes, then every [`REPEAT_EVERY`].
//! - **Drag and drop:** [`UiPass::slot`], a slot that holds an [`Item`] of
//!   a payload of the game's type, which the pointer drags, past
//!   [`DRAG_START`] units, or confirm carries, to another slot that
//!   accepts it and returns it as [`Dropped`], or refuses it, and the
//!   payload goes back.
//! - **Over the rest:** [`UiPass::tooltip`], shown after
//!   [`TOOLTIP_DELAY`] passes; [`UiPass::modal`], a window that holds the
//!   focus and the pointer while it shows; and [`UiPass::context_menu`],
//!   opened by the menu press.
//! - **Text:** [`TextMeasure`], which measures text for the widgets, as
//!   [`FontMeasure`] does with a loaded font, each glyph a [`GlyphAt`].
//! - **Styles:** [`UiStyle`], its [`UiColors`], and the [`NineSlice`]
//!   frames of panels and buttons.
//!
//! # Examples
//!
//! A panel against the UI's right edge, with a column of two buttons, and
//! the focus moved down from the first, by the layout alone:
//!
//! ```
//! use nadir_core::{Rect, Vec2};
//! use nadir_ui::{Anchor, Container, Direction, Edge, Insets, Layout, Length, Scope, UiId, Wrap};
//!
//! let mut layout = Layout::new();
//! let panel = UiId::ROOT.with("Panel");
//! let button = Vec2::new(60.0, 12.0);
//!
//! layout.begin(Vec2::new(320.0, 180.0));
//! layout.open(
//!     panel,
//!     Container::column()
//!         .anchored(Anchor::edge(Edge::TopRight, Vec2::new(-4.0, 4.0)))
//!         .width(Length::Fixed(68.0))
//!         .padding(Insets::all(4.0))
//!         .spacing(2.0)
//!         .scope(Scope::Own),
//! );
//! let repair = layout.focusable(layout.id("Repair"), button);
//! let refit = layout.focusable(layout.id("Refit"), button);
//! layout.close();
//! layout.finish();
//!
//! // 68 wide against the right edge, 4 in: from x 248 to 316.
//! assert_eq!(repair, Rect::new(Vec2::new(252.0, 8.0), Vec2::new(312.0, 20.0)));
//! assert_eq!(refit, Rect::new(Vec2::new(252.0, 22.0), Vec2::new(312.0, 34.0)));
//!
//! // The panel keeps its own focus: the first button, then down.
//! let first = layout.move_focus(panel, Direction::Down, Wrap::Around);
//! assert_eq!(first, Some(panel.with("Repair")));
//! let next = layout.move_focus(panel, Direction::Down, Wrap::Around);
//! assert_eq!(next, Some(panel.with("Refit")));
//! ```
//!
//! A button and a slider, in three passes, as in three ticks: the first
//! lays them out, down then focuses the button, and confirm activates it.
//! After each, the UI is drawn into a frame's UI list:
//!
//! ```
//! use std::num::NonZeroU32;
//!
//! use nadir_core::{GenIndex, Handle, Rect, Vec2};
//! use nadir_render::{TextLayout, UiList};
//! use nadir_ui::{GlyphAt, Press, TextMeasure, Ui, UiId, UiInput, UiStyle};
//!
//! /// Each character 6 units wide, on lines 10 high: a game measures with
//! /// `FontMeasure` and its loaded font.
//! struct Fixed;
//!
//! impl TextMeasure for Fixed {
//!     fn line_height(&self) -> f32 {
//!         10.0
//!     }
//!
//!     fn measure(&self, text: &str, _: &TextLayout) -> Vec2 {
//!         Vec2::new(text.chars().count() as f32 * 6.0, 10.0)
//!     }
//!
//!     fn layout(&mut self, text: &str, layout: &TextLayout, out: &mut Vec<GlyphAt>) -> Vec2 {
//!         for (index, (byte, _)) in text.char_indices().enumerate() {
//!             let x = index as f32 * 6.0;
//!             out.push(GlyphAt { byte, x, advance: 6.0, line: 0 });
//!         }
//!         self.measure(text, layout)
//!     }
//! }
//!
//! // A game's loaded font and white texel, here handles made up.
//! let font = Handle::new(GenIndex::new(1, NonZeroU32::MIN));
//! let white = Handle::new(GenIndex::new(2, NonZeroU32::MIN));
//! let style = UiStyle::new(font, white, Rect::new(Vec2::ZERO, Vec2::ONE));
//! let (mut ui, mut measure, mut list) = (Ui::new(), Fixed, UiList::new());
//! let (mut launched, mut volume) = (false, 0.5);
//!
//! let idle = UiInput { size: Vec2::new(320.0, 180.0), ..UiInput::NONE };
//! let down = UiInput { down: Press::PRESSED, ..idle };
//! let confirm = UiInput { confirm: Press::PRESSED, ..idle };
//! for input in [idle, down, confirm] {
//!     let mut pass = ui.begin(&input, &style, &mut measure);
//!     if pass.button("Launch") {
//!         launched = true;
//!     }
//!     pass.slider("Volume", &mut volume, 0.0, 1.0, 0.1);
//!     drop(pass);
//!     list.clear();
//!     ui.draw(&mut list);
//! }
//! assert!(launched);
//! assert_eq!(ui.focused(), Some(UiId::ROOT.with("Launch")));
//! assert!(!list.is_empty());
//! ```
//!
//! # Using it well
//!
//! - Give a container and a widget the same id in every pass: from a
//!   label that does not change, or an explicit key. A container's size
//!   from the pass before is found by its id.
//! - A container anchored by its right, bottom or middle, or one that
//!   fits children aligned to its middle or end, is placed with its size
//!   from the pass before, and settles a pass after its size changes. Give
//!   it a fixed size where it must not move for a pass.
//! - Nothing here panics or allocates once a pass has placed as much
//!   before: a [`Layout::close`] with nothing open gives `None`.
//! - Run a [`Ui`]'s pass in a tick, from the tick's actions, and draw it
//!   in each frame with [`Ui::draw`]: a frame may run no tick or several.
//! - While [`Ui::editing`] names a text field, turn the input's text mode
//!   on (`nadir_input::Input::set_text_mode`), so typing moves nothing in
//!   the game.
//! - What the wheel and a scroll bar do shows in the next pass.
//! - Sizes are in the UI units of the view the game draws in
//!   (`nadir_render::UiView`), and nothing here rounds them: the renderer
//!   snaps corners as it draws.

mod anchor;
mod draw;
mod field;
mod focus;
mod id;
mod input;
mod layout;
mod measure;
mod rich;
mod style;
mod widgets;

pub use anchor::{Anchor, Edge};
pub use focus::{Direction, Wrap};
pub use id::UiId;
pub use input::{Press, UiInput};
pub use layout::{Alignment, Arrange, Container, Insets, Layout, Length, Scope};
pub use measure::{FontMeasure, GlyphAt, TextMeasure};
pub use style::{NineSlice, UiColors, UiStyle};
pub use widgets::{
    DRAG_START, Dropped, Item, REPEAT_DELAY, REPEAT_EVERY, TOOLTIP_DELAY, Ui, UiPass,
};

// The README's examples are compiled as doc tests too.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
