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

//! The layout: containers that place their children in a row, a column, a
//! grid or an overlay, in one pass, with the sizes of the pass before
//! where this one does not know them yet; and the focus of each scope.

use std::hash::Hash;

use nadir_core::{Rect, Vec2};

use crate::anchor::Anchor;
use crate::focus::{self, Direction, Focusable, Wrap};
use crate::id::UiId;

/// How a container places its children.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arrange {
    /// Left to right, [`Container::spacing`] apart.
    Row,
    /// Top to bottom, [`Container::spacing`] apart.
    Column,
    /// In cells of `cell` units, `columns` of them a row (0 is 1), left to
    /// right then top to bottom, [`Container::spacing`] apart both ways.
    /// Each child is aligned in its cell by [`Container::align`].
    Grid {
        /// How many cells a row holds.
        columns: u32,
        /// Each cell's size.
        cell: Vec2,
    },
    /// Each child at the container's content origin, one over the other,
    /// aligned both ways by [`Container::align`]: a frame with a label over
    /// it, or a badge in a corner.
    Overlay,
}

/// A container's width or height.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    /// As much as its children need, and its padding.
    #[default]
    Fit,
    /// This many UI units.
    Fixed(f32),
    /// All the space its parent offers along that axis: in a row, the
    /// rest of the row's width and all its height; in a column, the
    /// reverse; a cell, in a grid; the parent's content, in an overlay;
    /// and the UI, for a container with an anchor or with nothing open
    /// around it. Where that space is not known yet, as in a parent that
    /// fits its children in its first pass, it fits as [`Length::Fit`].
    /// Along a row or a column that fits its children that way, it always
    /// fits: the rest of the row's size from the pass before would grow
    /// each pass by the children after it.
    Fill,
}

/// Where a container puts a child across its flow: across a row, down a
/// column; and both ways in a grid's cell or an overlay.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Alignment {
    /// At the top, or the left.
    #[default]
    Start,
    /// In the middle.
    Center,
    /// At the bottom, or the right.
    End,
    /// A widget as large as the space, across: as high as a row's content,
    /// as wide as a column's, as large as a cell or an overlay's content. A
    /// container is placed at the start, and fills with [`Length::Fill`].
    Stretch,
}

/// Whether a container keeps a focus of its own ([`Layout::focused`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Its focusable widgets are its parent's scope's.
    #[default]
    Inherit,
    /// It is a focus scope, named by its id: a window. The focus moves
    /// among its focusable widgets alone, and stays when another scope's
    /// moves.
    Own,
}

/// The space inside a container's edges, round its children, in UI units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    /// At the left.
    pub left: f32,
    /// At the top.
    pub top: f32,
    /// At the right.
    pub right: f32,
    /// At the bottom.
    pub bottom: f32,
}

impl Insets {
    /// None.
    pub const ZERO: Self = Self::all(0.0);

    /// `inset` on every side.
    pub const fn all(inset: f32) -> Self {
        Self {
            left: inset,
            top: inset,
            right: inset,
            bottom: inset,
        }
    }

    /// `x` at the left and the right, and `y` at the top and the bottom.
    pub const fn symmetric(x: f32, y: f32) -> Self {
        Self {
            left: x,
            top: y,
            right: x,
            bottom: y,
        }
    }

    /// The left and top insets: where the content starts.
    fn start(self) -> Vec2 {
        Vec2::new(self.left, self.top)
    }

    /// Both insets of each axis together.
    fn size(self) -> Vec2 {
        Vec2::new(self.left + self.right, self.top + self.bottom)
    }
}

/// How a container is placed, sized and arranged: made by
/// [`Container::row`], [`Container::column`], [`Container::grid`] or
/// [`Container::overlay`], then changed by its other methods.
///
/// ```
/// use nadir_core::Vec2;
/// use nadir_ui::{Alignment, Anchor, Container, Edge, Insets, Length};
///
/// // A column 120 units wide, against the UI's right edge and 8 units
/// // down, its widgets 4 apart and as wide as it, inside 6 of padding.
/// let panel = Container::column()
///     .anchored(Anchor::edge(Edge::TopRight, Vec2::new(0.0, 8.0)))
///     .width(Length::Fixed(120.0))
///     .padding(Insets::all(6.0))
///     .spacing(4.0)
///     .align(Alignment::Stretch);
/// # let _ = panel;
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Container {
    /// How it places its children.
    pub arrange: Arrange,
    /// Where it goes when it leaves its parent's flow, or `None` to be its
    /// parent's next child.
    pub anchor: Option<Anchor>,
    /// Its width.
    pub width: Length,
    /// Its height.
    pub height: Length,
    /// The smallest size it takes: [`Vec2::ZERO`] by default.
    pub min: Vec2,
    /// The largest size it takes, unless [`Container::min`] is larger:
    /// infinite by default.
    pub max: Vec2,
    /// The space inside its edges.
    pub padding: Insets,
    /// The space between two children of a row or a column, and between
    /// two cells of a grid.
    pub spacing: f32,
    /// Where it puts its children across its flow.
    pub align: Alignment,
    /// Whether it keeps a focus of its own.
    pub scope: Scope,
    /// How far its children are moved up and left from where they would
    /// go: a scroll area's offset ([`Container::scrolled`]). It moves
    /// neither the container nor what it fits: its children's extent is
    /// counted from where they would go unmoved.
    pub scroll: Vec2,
}

impl Container {
    /// A container that arranges its children as `arrange` says, in its
    /// parent's flow, fitting them, with no padding or spacing, its
    /// children at the start, and its parent's focus scope.
    pub fn new(arrange: Arrange) -> Self {
        Self {
            arrange,
            anchor: None,
            width: Length::Fit,
            height: Length::Fit,
            min: Vec2::ZERO,
            max: Vec2::splat(f32::INFINITY),
            padding: Insets::ZERO,
            spacing: 0.0,
            align: Alignment::Start,
            scope: Scope::Inherit,
            scroll: Vec2::ZERO,
        }
    }

    /// Its children left to right ([`Arrange::Row`]).
    pub fn row() -> Self {
        Self::new(Arrange::Row)
    }

    /// Its children top to bottom ([`Arrange::Column`]).
    pub fn column() -> Self {
        Self::new(Arrange::Column)
    }

    /// Its children in cells of `cell`, `columns` a row ([`Arrange::Grid`]).
    pub fn grid(columns: u32, cell: Vec2) -> Self {
        Self::new(Arrange::Grid { columns, cell })
    }

    /// Its children one over the other ([`Arrange::Overlay`]).
    pub fn overlay() -> Self {
        Self::new(Arrange::Overlay)
    }

    /// This container out of its parent's flow, at `anchor`.
    #[must_use]
    pub fn anchored(self, anchor: Anchor) -> Self {
        Self {
            anchor: Some(anchor),
            ..self
        }
    }

    /// This container `width` wide.
    #[must_use]
    pub fn width(self, width: Length) -> Self {
        Self { width, ..self }
    }

    /// This container `height` high.
    #[must_use]
    pub fn height(self, height: Length) -> Self {
        Self { height, ..self }
    }

    /// This container at least `min` large.
    #[must_use]
    pub fn min(self, min: Vec2) -> Self {
        Self { min, ..self }
    }

    /// This container at most `max` large, unless its minimum is larger.
    #[must_use]
    pub fn max(self, max: Vec2) -> Self {
        Self { max, ..self }
    }

    /// This container with `padding` inside its edges.
    #[must_use]
    pub fn padding(self, padding: Insets) -> Self {
        Self { padding, ..self }
    }

    /// This container with `spacing` between its children.
    #[must_use]
    pub fn spacing(self, spacing: f32) -> Self {
        Self { spacing, ..self }
    }

    /// This container with its children placed across by `align`.
    #[must_use]
    pub fn align(self, align: Alignment) -> Self {
        Self { align, ..self }
    }

    /// This container with a focus of its own, or its parent's.
    #[must_use]
    pub fn scope(self, scope: Scope) -> Self {
        Self { scope, ..self }
    }

    /// This container with its children moved up and left by `offset`:
    /// a scroll area scrolled that far down and right.
    #[must_use]
    pub fn scrolled(self, offset: Vec2) -> Self {
        Self {
            scroll: offset,
            ..self
        }
    }

    /// `size` held between its minimum and its maximum, the minimum
    /// winning.
    fn clamp(&self, size: Vec2) -> Vec2 {
        size.min(self.max).max(self.min)
    }
}

/// An open container: where it is, what it knows of its size, and how
/// far its children reach.
#[derive(Clone, Copy, Debug)]
struct Frame {
    id: UiId,
    container: Container,
    /// Its top-left corner.
    origin: Vec2,
    /// Its size as it opened: set, from the pass before, or its minimum.
    opened: Vec2,
    /// Its size where a fixed length or a fill set it as it opened, per
    /// axis.
    set: [Option<f32>; 2],
    /// Its content's size where known: from `set`, or from its size in the
    /// pass before, less its padding.
    inner: [Option<f32>; 2],
    /// The next child's offset along a row's or a column's flow, from the
    /// content's origin.
    cursor: f32,
    /// How far its children reach from the content's origin.
    extent: Vec2,
    /// How many children it has placed in its flow: a grid's next cell.
    children: u32,
    /// Whether closing it is its parent's next child: it has no anchor.
    flows: bool,
    /// Its focusable widgets' scope.
    scope: UiId,
}

impl Frame {
    /// The root of a pass: an overlay of the whole UI, its children at its
    /// top-left corner.
    fn root(size: Vec2) -> Self {
        Self {
            id: UiId::ROOT,
            container: Container::overlay(),
            origin: Vec2::ZERO,
            opened: size,
            set: [Some(size.x), Some(size.y)],
            inner: [Some(size.x), Some(size.y)],
            cursor: 0.0,
            extent: Vec2::ZERO,
            children: 0,
            flows: false,
            scope: UiId::ROOT,
        }
    }

    /// Where its content starts, moved by its scroll offset.
    fn content(&self) -> Vec2 {
        self.origin + self.container.padding.start() - self.container.scroll
    }

    /// A grid's cell size and its columns, at least one; `None` for
    /// another arrangement.
    fn grid(&self) -> Option<(Vec2, u32)> {
        match self.container.arrange {
            Arrange::Grid { columns, cell } => Some((cell.max(Vec2::ZERO), columns.max(1))),
            _ => None,
        }
    }

    /// The space it offers its next child along each axis, for a fill:
    /// `None` where it does not know it. Along a row's or a column's flow,
    /// the rest only of a size set as it opened: the rest of a size from
    /// the pass before would hold the room of the children after the fill,
    /// and grow by it each pass.
    fn offered(&self) -> [Option<f32>; 2] {
        let rest = |axis: usize| {
            self.set[axis]
                .and(self.inner[axis])
                .map(|inner| (inner - self.cursor).max(0.0))
        };
        match self.container.arrange {
            Arrange::Row => [rest(0), self.inner[1]],
            Arrange::Column => [self.inner[0], rest(1)],
            Arrange::Grid { .. } => {
                let (cell, _) = self.grid().unwrap_or((Vec2::ZERO, 1));
                [Some(cell.x), Some(cell.y)]
            }
            Arrange::Overlay => self.inner,
        }
    }

    /// Where its next child of `size` goes, and the size it takes there:
    /// stretched across by [`Alignment::Stretch`] if `stretch`, as a widget
    /// is, or at the start, as a container is.
    fn place(&self, size: Vec2, stretch: bool) -> Rect {
        let content = self.content();
        let align = self.container.align;
        // One axis: the child's offset and length in `space`, if known.
        let across = |space: Option<f32>, length: f32| -> (f32, f32) {
            match (align, space) {
                (Alignment::Center, Some(space)) => ((space - length) * 0.5, length),
                (Alignment::End, Some(space)) => (space - length, length),
                (Alignment::Stretch, Some(space)) if stretch => (0.0, space),
                _ => (0.0, length),
            }
        };
        match self.container.arrange {
            Arrange::Row => {
                let (y, height) = across(self.inner[1], size.y);
                Rect::from_min_size(
                    content + Vec2::new(self.cursor, y),
                    Vec2::new(size.x, height),
                )
            }
            Arrange::Column => {
                let (x, width) = across(self.inner[0], size.x);
                Rect::from_min_size(
                    content + Vec2::new(x, self.cursor),
                    Vec2::new(width, size.y),
                )
            }
            Arrange::Grid { .. } => {
                let (cell, columns) = self.grid().unwrap_or((Vec2::ZERO, 1));
                let (column, row) = (self.children % columns, self.children / columns);
                let step = cell + Vec2::splat(self.container.spacing);
                let corner = content + Vec2::new(column as f32 * step.x, row as f32 * step.y);
                let (x, width) = across(Some(cell.x), size.x);
                let (y, height) = across(Some(cell.y), size.y);
                Rect::from_min_size(corner + Vec2::new(x, y), Vec2::new(width, height))
            }
            Arrange::Overlay => {
                let (x, width) = across(self.inner[0], size.x);
                let (y, height) = across(self.inner[1], size.y);
                Rect::from_min_size(content + Vec2::new(x, y), Vec2::new(width, height))
            }
        }
    }

    /// Counts a child placed at `rect`, whose own size is `natural`
    /// (before a stretch): moves the flow on, and grows the extent. Across
    /// a row or a column, and in an overlay, the extent counts the child's
    /// own size, not where it was aligned, so that a container that fits
    /// its children settles at once when they shrink.
    fn advance(&mut self, rect: Rect, natural: Vec2) {
        let from = rect.min - self.content();
        let spacing = self.container.spacing;
        match self.container.arrange {
            Arrange::Row => {
                let end = from.x + rect.width();
                self.extent = Vec2::new(self.extent.x.max(end), self.extent.y.max(natural.y));
                self.cursor = end + spacing;
            }
            Arrange::Column => {
                let end = from.y + rect.height();
                self.extent = Vec2::new(self.extent.x.max(natural.x), self.extent.y.max(end));
                self.cursor = end + spacing;
            }
            Arrange::Grid { .. } => {
                let (cell, columns) = self.grid().unwrap_or((Vec2::ZERO, 1));
                let (column, row) = (self.children % columns, self.children / columns);
                let far = Vec2::new(
                    (column + 1) as f32 * cell.x + column as f32 * spacing,
                    (row + 1) as f32 * cell.y + row as f32 * spacing,
                );
                self.extent = self.extent.max(far);
            }
            Arrange::Overlay => self.extent = self.extent.max(natural),
        }
        self.children = self.children.saturating_add(1);
    }
}

/// A rect placed in a pass, with its place in the pass's order, which keeps
/// the first of two that share an id first.
#[derive(Clone, Copy, Debug)]
struct Placed {
    id: UiId,
    order: u32,
    rect: Rect,
}

/// The layout of a UI, which a game runs once a tick or a frame: it places
/// containers and widgets in one pass, and keeps their rects, and each
/// focus scope's focus, for the next.
///
/// A pass starts with [`Layout::begin`], which takes the UI's size, and
/// ends with [`Layout::finish`]. Between them the code opens a container
/// with [`Layout::open`], places its widgets with [`Layout::widget`] or
/// [`Layout::focusable`], each of a size the code gives, and closes it with
/// [`Layout::close`], which gives its rect. A container may hold others.
/// Each call places its child at once, so the code can draw it or check the
/// pointer against it right there.
///
/// **The pass before.** A container whose size is not known as it opens
/// (one that fits its children) is placed with the size its id had in the
/// pass before: so are one anchored by its right, bottom or middle, the
/// children aligned to the middle or the end of one, and the fill of one.
/// In its first pass it has no such size, and is placed as if it had its
/// minimum size, 0 unless it sets one; a layout whose sizes change takes
/// one more pass to settle. A container of fixed size, or one that fills a
/// known space, needs nothing of the pass before.
///
/// **Ids.** [`Layout::id`] names a key under the innermost open container.
/// Two containers or widgets of one id in a pass are allowed, but only the
/// first is found by [`Layout::rect`] in the next.
///
/// **Calls outside a pass** start one over the UI size of the last.
///
/// **Cost.** A pass places what the one before did with no allocation:
/// its lists keep their room, and the rects of the pass before are sorted
/// in place.
///
/// ```
/// use nadir_core::{Rect, Vec2};
/// use nadir_ui::{Container, Insets, Layout};
///
/// let mut layout = Layout::new();
/// layout.begin(Vec2::new(320.0, 180.0));
/// let menu = layout.id("menu");
/// layout.open(menu, Container::column().padding(Insets::all(4.0)).spacing(2.0));
/// let play = layout.widget(layout.id("Play"), Vec2::new(80.0, 12.0));
/// let quit = layout.widget(layout.id("Quit"), Vec2::new(80.0, 12.0));
/// let panel = layout.close();
/// layout.finish();
///
/// assert_eq!(play, Rect::new(Vec2::new(4.0, 4.0), Vec2::new(84.0, 16.0)));
/// assert_eq!(quit, Rect::new(Vec2::new(4.0, 18.0), Vec2::new(84.0, 30.0)));
/// assert_eq!(panel, Some(Rect::new(Vec2::ZERO, Vec2::new(88.0, 34.0))));
/// assert_eq!(layout.rect(menu), panel, "kept for the next pass");
/// ```
#[derive(Clone, Debug, Default)]
pub struct Layout {
    /// The UI's size in the pass, or in the last.
    size: Vec2,
    /// The open containers, the pass's root first.
    stack: Vec<Frame>,
    /// This pass's rects, in the order placed (a container's as it
    /// closes).
    placed: Vec<Placed>,
    /// The last finished pass's, sorted by id, then order.
    last: Vec<Placed>,
    /// This pass's focusable widgets, and the last finished pass's, in the
    /// order placed.
    focusables: Vec<Focusable>,
    last_focusables: Vec<Focusable>,
    /// Each scope's focused widget.
    focus: Vec<(UiId, UiId)>,
}

impl Layout {
    /// A layout with no pass yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a pass over a UI of `size` units, finishing one left open.
    pub fn begin(&mut self, size: Vec2) {
        if !self.stack.is_empty() {
            self.finish();
        }
        self.size = size;
        self.placed.clear();
        self.focusables.clear();
        self.stack.push(Frame::root(size));
    }

    /// Ends the pass: closes the containers left open, and keeps the
    /// pass's rects and focusable widgets for [`Layout::rect`],
    /// [`Layout::nearest`] and the next pass. Outside a pass, it does
    /// nothing.
    pub fn finish(&mut self) {
        if self.stack.is_empty() {
            return;
        }
        while self.close().is_some() {}
        self.stack.clear();
        std::mem::swap(&mut self.placed, &mut self.last);
        self.placed.clear();
        self.last
            .sort_unstable_by_key(|placed| (placed.id, placed.order));
        std::mem::swap(&mut self.focusables, &mut self.last_focusables);
        self.focusables.clear();
    }

    /// The UI's size, in this pass or in the last.
    pub fn size(&self) -> Vec2 {
        self.size
    }

    /// The id of `key` under the innermost open container, or under
    /// [`UiId::ROOT`] with none open: a label, or a list row's index.
    pub fn id(&self, key: impl Hash) -> UiId {
        self.stack
            .last()
            .map_or(UiId::ROOT, |frame| frame.id)
            .with(key)
    }

    /// Opens a container of `id`, placed and arranged as `container` says:
    /// the next child of the innermost open container, or where its anchor
    /// says. What is placed until [`Layout::close`] goes in it.
    pub fn open(&mut self, id: UiId, container: Container) {
        let parent = *self.top();
        let before = self.last_rect(id).map(Rect::size);
        let offered = if container.anchor.is_some() {
            [Some(self.size.x), Some(self.size.y)]
        } else {
            parent.offered()
        };
        let set_axis = |length: Length, offered: Option<f32>| match length {
            Length::Fixed(length) => Some(length),
            Length::Fill => offered,
            Length::Fit => None,
        };
        let set = [
            set_axis(container.width, offered[0]),
            set_axis(container.height, offered[1]),
        ];
        // Its size where known, from this pass or the one before.
        let known = [
            set[0].or(before.map(|size| size.x)),
            set[1].or(before.map(|size| size.y)),
        ];
        // Held between its minimum and maximum; where it is unknown, it is
        // placed as if it had its minimum size.
        let held = container.clamp(Vec2::new(known[0].unwrap_or(0.0), known[1].unwrap_or(0.0)));
        let known = [known[0].map(|_| held.x), known[1].map(|_| held.y)];
        let origin = match container.anchor {
            Some(anchor) => anchor.place(self.size, held),
            None => parent.place(held, false).min,
        };
        let padding = container.padding.size();
        let inner = [
            known[0].map(|x| (x - padding.x).max(0.0)),
            known[1].map(|y| (y - padding.y).max(0.0)),
        ];
        let scope = match container.scope {
            Scope::Own => id,
            Scope::Inherit => parent.scope,
        };
        self.stack.push(Frame {
            id,
            container,
            origin,
            opened: held,
            set,
            inner,
            cursor: 0.0,
            extent: Vec2::ZERO,
            children: 0,
            flows: container.anchor.is_none(),
            scope,
        });
    }

    /// Closes the innermost open container: its rect, from where it was
    /// placed, as large as its children's extent and its padding where a
    /// length did not set its size, between its minimum and its maximum. A
    /// container in its parent's flow then counts as the parent's child.
    /// `None` when no container is open.
    pub fn close(&mut self) -> Option<Rect> {
        if self.stack.len() < 2 {
            return None;
        }
        let frame = self.stack.pop()?;
        let fit = frame.extent + frame.container.padding.size();
        let size = frame.container.clamp(Vec2::new(
            frame.set[0].unwrap_or(fit.x),
            frame.set[1].unwrap_or(fit.y),
        ));
        let rect = Rect::from_min_size(frame.origin, size);
        self.push(frame.id, rect);
        if frame.flows {
            self.top().advance(rect, size);
        }
        Some(rect)
    }

    /// Places a widget of `id` and `size` as the next child of the
    /// innermost open container: its rect. [`Alignment::Stretch`] stretches
    /// it across the container's flow, where the container knows its size.
    pub fn widget(&mut self, id: UiId, size: Vec2) -> Rect {
        let frame = self.top();
        let rect = frame.place(size, true);
        frame.advance(rect, size);
        self.push(id, rect);
        rect
    }

    /// Places a widget as [`Layout::widget`] does, which the focus can move
    /// to: one of its scope's, the innermost open container that keeps a
    /// focus of its own ([`Scope::Own`]), or the root's.
    pub fn focusable(&mut self, id: UiId, size: Vec2) -> Rect {
        let rect = self.widget(id, size);
        let scope = self.top().scope;
        self.focusables.push(Focusable { scope, id, rect });
        rect
    }

    /// Leaves `amount` units of space before the next child of the
    /// innermost open row or column. In a grid, an overlay, or with no
    /// container open, it does nothing. Space before a container's first
    /// child counts in its size; space after its last does not.
    pub fn space(&mut self, amount: f32) {
        let frame = self.top();
        if matches!(frame.container.arrange, Arrange::Row | Arrange::Column) {
            frame.cursor += amount;
        }
    }

    /// Where the last finished pass placed the container or widget of
    /// `id`: the first, if it placed two.
    pub fn rect(&self, id: UiId) -> Option<Rect> {
        self.last_rect(id)
    }

    /// The innermost open container's rect as it opened: where it was
    /// placed, and its size as known then, which a fixed length or a fill
    /// set, or its size in the pass before, or its minimum, as
    /// [`Layout::open`] says. A scroll area clips its children to it. With
    /// no container open, the UI.
    pub fn current(&self) -> Rect {
        self.stack.last().map_or_else(
            || Rect::from_min_size(Vec2::ZERO, self.size),
            |frame| Rect::from_min_size(frame.origin, frame.opened),
        )
    }

    /// How far the innermost open container's children reach so far in
    /// this pass, from where its content starts unscrolled: what it fits,
    /// less its padding. A scroll area's content is this large. Zero with
    /// no container open.
    pub fn extent(&self) -> Vec2 {
        self.stack.last().map_or(Vec2::ZERO, |frame| frame.extent)
    }

    /// The focus scope of a widget placed now: the innermost open
    /// container that keeps a focus of its own, or [`UiId::ROOT`].
    pub fn scope(&self) -> UiId {
        self.stack.last().map_or(UiId::ROOT, |frame| frame.scope)
    }

    /// The focused widget of `scope`: [`UiId::ROOT`] for the root's, or a
    /// container's id for one that keeps a focus of its own. It may name a
    /// widget the last pass did not place.
    pub fn focused(&self, scope: UiId) -> Option<UiId> {
        self.focus
            .iter()
            .find(|(of, _)| *of == scope)
            .map(|(_, id)| *id)
    }

    /// Gives `scope`'s focus to `id`, or takes it away with `None`.
    pub fn set_focus(&mut self, scope: UiId, id: Option<UiId>) {
        let at = self.focus.iter().position(|(of, _)| *of == scope);
        match (at, id) {
            (Some(at), Some(id)) => self.focus[at].1 = id,
            (Some(at), None) => {
                self.focus.swap_remove(at);
            }
            (None, Some(id)) => self.focus.push((scope, id)),
            (None, None) => {}
        }
    }

    /// The focusable widget of `scope` that `direction` leads to from
    /// `from`, by the rects of the last finished pass: the nearest one that
    /// way, as [`Direction`] says, or, with nothing that way, the one
    /// [`Wrap`] says. From a widget the last pass did not place in
    /// `scope`, its first focusable widget. `None` when it placed none
    /// there.
    pub fn nearest(
        &self,
        scope: UiId,
        from: UiId,
        direction: Direction,
        wrap: Wrap,
    ) -> Option<UiId> {
        let in_scope = || {
            self.last_focusables
                .iter()
                .filter(move |focusable| focusable.scope == scope)
        };
        let first = in_scope().next()?;
        let Some(start) = in_scope().find(|focusable| focusable.id == from) else {
            return Some(first.id);
        };
        Some(focus::nearest(in_scope(), start, direction, wrap))
    }

    /// Moves `scope`'s focus by `direction`, as [`Layout::nearest`] does
    /// from the focused widget, or to the scope's first focusable widget if
    /// none is focused: the widget focused now, or `None` if the last pass
    /// placed none in the scope, and then the focus is left as it was.
    pub fn move_focus(&mut self, scope: UiId, direction: Direction, wrap: Wrap) -> Option<UiId> {
        let next = match self.focused(scope) {
            Some(from) => self.nearest(scope, from, direction, wrap),
            None => self
                .last_focusables
                .iter()
                .find(|focusable| focusable.scope == scope)
                .map(|focusable| focusable.id),
        }?;
        self.set_focus(scope, Some(next));
        Some(next)
    }

    /// The innermost open container, or the root of a pass that this call
    /// starts.
    fn top(&mut self) -> &mut Frame {
        if self.stack.is_empty() {
            self.begin(self.size);
        }
        self.stack
            .last_mut()
            .expect("a pass has its root open until it finishes")
    }

    /// Adds a rect to this pass's.
    fn push(&mut self, id: UiId, rect: Rect) {
        let order = u32::try_from(self.placed.len()).unwrap_or(u32::MAX);
        self.placed.push(Placed { id, order, rect });
    }

    /// The last finished pass's first rect of `id`.
    fn last_rect(&self, id: UiId) -> Option<Rect> {
        let at = self.last.partition_point(|placed| placed.id < id);
        self.last
            .get(at)
            .filter(|placed| placed.id == id)
            .map(|placed| placed.rect)
    }
}

#[cfg(test)]
mod tests;
