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
//! anchors and focus that moves by direction (roadmap M16, ADR-0127).
//!
//! It depends on nadir-core and nadir-render, and knows nothing of
//! entities. Games reach it through the facade, which re-exports it as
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
//!
//! # Example
//!
//! A panel against the UI's right edge, with a column of two buttons, and
//! the focus moved down from the first:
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
//! - Sizes are in the UI units of the view the game draws in
//!   (`nadir_render::UiView`), and nothing here rounds them: the renderer
//!   snaps corners as it draws.

mod anchor;
mod focus;
mod id;
mod layout;

pub use anchor::{Anchor, Edge};
pub use focus::{Direction, Wrap};
pub use id::UiId;
pub use layout::{Alignment, Arrange, Container, Insets, Layout, Length, Scope};

// The README's examples are compiled as doc tests too.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
