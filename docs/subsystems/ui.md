# Subsystem: `nadir-ui`

The game UI toolkit: the screens a player uses, such as menus, a refit
screen, a cargo grid or a label over a ship. M16.1 built its layout, as
described here: ids from a hash of the label path, rows, columns, grids
and overlays placed in one pass a tick or a frame, anchors to the
screen's edges or to points in the world, and a focus that the keys or a
pad move to the nearest widget in the pressed direction. The menu kit
(`nadir::menu`, ADR-0076: menus read from the game's actions in ticks)
lays its column out with it. It is the crate `nadir-ui`, at layer 4
over nadir-core and nadir-render, and the facade re-exports it as
`nadir::ui` (ADR-0127: the toolkit is a crate of its own, and the debug
UI keeps its own code). Its widgets, drag and drop, and styles come in
M16.2 to M16.4.

## Why this design

- **Immediate mode.** No tree of widgets is kept. Each pass, the game's
  code calls the layout for each container and widget it shows, and gets
  each rect back at once, to draw it or test the pointer against it. A
  screen's items sit in the code beside what they do, as in the menu kit
  (ADR-0076), and a widget that is not called is gone. The cost is that
  a container's size is known only once its children are placed, after
  its own position was needed.
- **One pass, with the sizes of the pass before.** Laying out twice a
  pass, once to measure and once to place, would call every widget's
  code twice. Instead, the layout keeps each rect by its id, and a pass
  that needs a size it does not know yet takes the one from the pass
  before. A layout whose sizes change shows one pass in the old place
  before it settles. A container of fixed size never waits, which is
  how the menu kit draws its first frame in the right place.
- **A crate of its own,** so the toolkit needs no ECS, builds and tests
  alone, and the facade keeps only its glue (the user's choice,
  2026-12-19). nadir-debug's UI, which runs on the live pointer in each
  frame and is never replayed, keeps its own code (ADR-0127).
- **Focus by position, not by order.** The menu kit moved its focus by
  the items' order, which cannot move across a grid or between two
  columns. Focus now goes to the nearest focusable widget in the pressed
  direction, scoped per window.

## Ids

```rust
pub struct UiId(u64);                       // Copy, Eq, Ord, Hash
impl UiId {
    pub const ROOT: UiId;
    pub fn with(self, key: impl Hash) -> UiId;
}
impl Layout {
    pub fn id(&self, key: impl Hash) -> UiId;   // under the innermost open container
}
```

- An id is the hash, by nadir-core's `FxLikeHasher`, of its parent's id
  and a key: `UiId::ROOT.with("Cargo").with("Sell")`.
- A key is a label, or an explicit key where the label changes while the
  widget stays the same: a list row's index or its item's id, or a count.
- Ids are the same in every run and on every system, but may change with
  the engine's version, as the hasher may: keep them out of saves.
- Two widgets of one id in a pass are allowed; `Layout::rect` finds the
  first.

## Containers

```rust
pub enum Arrange { Row, Column, Grid { columns: u32, cell: Vec2 }, Overlay }
pub enum Length { Fit, Fixed(f32), Fill }
pub enum Alignment { Start, Center, End, Stretch }
pub enum Scope { Inherit, Own }
pub struct Insets { pub left: f32, pub top: f32, pub right: f32, pub bottom: f32 }

pub struct Container {
    pub arrange: Arrange,
    pub anchor: Option<Anchor>,
    pub width: Length,
    pub height: Length,
    pub min: Vec2,              // ZERO by default
    pub max: Vec2,              // infinite by default
    pub padding: Insets,
    pub spacing: f32,
    pub align: Alignment,
    pub scope: Scope,
}
// Container::row(), column(), grid(columns, cell), overlay(), then
// .anchored(a), .width(l), .height(l), .min(v), .max(v), .padding(i),
// .spacing(s), .align(a), .scope(s).
```

- **Arrangements.** A row places its children left to right and a
  column top to bottom, each `spacing` apart. A grid places them in cells
  of `cell`, `columns` a row (0 counts as 1), left to right then top to
  bottom, `spacing` apart both ways; a grid's size counts whole cells,
  however small its widgets. An overlay places each child at its content
  origin, one over another: a frame with a label over it.
- **Padding** is the space inside the container's edges, round its
  children. A container's content starts at its top-left corner plus
  the left and top padding.
- **Lengths.** `Fit` is as large as the children and the padding.
  `Fixed` is that many units. `Fill` takes the space the parent offers on
  that axis: in a row, the rest of the row's width and all its height; in
  a column, the reverse; in a grid, the cell; in an overlay, its content;
  and for an anchored container, or with nothing open, the UI. Where that
  space is not known yet, a fill fits. Along a row or a column that fits
  its children on that axis, a fill always fits: the rest of the row's
  size from the pass before would hold the room of the children after
  the fill, and grow by it each pass. Across one, it takes the row's size
  from the pass before, which settles on the largest of its other
  children.
- **Minimum and maximum.** A container's size is held between `min` and
  `max`, the minimum winning where they cross.
- **Alignment** places each child across the flow: across a row, down a
  column, and both ways in a grid's cell or in an overlay. `Stretch`
  makes a widget as large as the space across; a container placed by
  `Stretch` goes at the start, and fills by `Length::Fill` instead.
  Where the space across is unknown, every alignment is `Start`.
- **What a container fits** is its children's extent from its content
  origin: space before the first child counts, and space after the last
  does not (`Layout::space`). Across the flow, and in an overlay, the
  extent counts each child's own size, not where it was aligned or how
  far it was stretched, so a container that fits shrinks at once when
  its children do.

## Anchors

```rust
pub enum Edge { TopLeft, Top, TopRight, Left, Center, Right, BottomLeft, Bottom, BottomRight }
pub enum Anchor {
    Screen { at: Vec2, offset: Vec2 },  // a fraction of the UI and of the container
    Point { at: Vec2, pivot: Vec2 },    // a UI point, and the fraction of the container on it
}
impl Anchor {
    pub fn edge(edge: Edge, offset: Vec2) -> Anchor;
    pub fn point(at: Vec2, pivot: Vec2) -> Anchor;
    pub fn world(world: Vec2, to_screen: &WorldToScreen, space: &UiSpace, pivot: Vec2) -> Anchor;
}
```

- An anchored container leaves its parent's flow: its parent's next child
  goes where it would have gone without it.
- `Screen` puts the point at the fraction `at` of the container on the
  point at the same fraction of the UI, then moves it by `offset`:
  `TopRight` with an offset of (−4, 4) puts the container's top-right
  corner 4 units in from the UI's.
- `Point` puts the fraction `pivot` of the container on a UI point: a
  pivot of (0.5, 1) puts the middle of its bottom edge there, as for a
  label over a ship.
- `Anchor::world` finds that point from a world position: nadir-render's
  `WorldToScreen` gives the window pixel where the world position is
  drawn, and `UiSpace::to_ui` turns it into UI units.
- The anchor's point is fixed by the `Anchor` value, which the game makes
  each pass; an anchor to a moving ship moves with the ship.

## The pass

```rust
impl Layout {
    pub fn new() -> Layout;
    pub fn begin(&mut self, size: Vec2);
    pub fn open(&mut self, id: UiId, container: Container);
    pub fn widget(&mut self, id: UiId, size: Vec2) -> Rect;
    pub fn focusable(&mut self, id: UiId, size: Vec2) -> Rect;
    pub fn space(&mut self, amount: f32);
    pub fn close(&mut self) -> Option<Rect>;
    pub fn finish(&mut self);
    pub fn size(&self) -> Vec2;
    pub fn rect(&self, id: UiId) -> Option<Rect>;   // from the last finished pass
}
```

- `begin` takes the UI's size in UI units (`nadir_render::UiView`'s
  units) and opens the pass's root, an overlay of the whole UI.
- `open` places a container as its parent's next child, or by its
  anchor, and opens it. Its size as it opens is the one a fixed length or
  a fill sets; otherwise its rect's size in the pass before; otherwise
  its minimum. It is placed by that size, which matters for an anchor by
  the right, bottom or middle, and for alignment to the middle or end of
  its parent. Its children are aligned within that size, and fill it.
- `widget` places a widget of a size the code gives, measured by the
  code (a label's text, a button's frame), as the next child of the
  innermost open container, and returns its rect at once.
- `close` ends the innermost container, and returns its rect: from where
  it was placed, as large as its fixed or filled lengths, or its
  children's extent and its padding, held between its minimum and
  maximum. In its parent's flow, it then counts as the parent's child.
  `close` with nothing but the root open returns `None`.
- `finish` closes what is left open and keeps the pass's rects, sorted by
  id, for the next pass. `begin` on an open pass finishes it first, and
  a call outside a pass starts one over the UI size of the last.
- Nothing here panics, and nothing rounds: the renderer snaps rects to
  pixels as it draws.

## Focus

```rust
pub enum Direction { Up, Down, Left, Right }
pub enum Wrap { Around, Stop }
impl Layout {
    pub fn focused(&self, scope: UiId) -> Option<UiId>;
    pub fn set_focus(&mut self, scope: UiId, id: Option<UiId>);
    pub fn nearest(&self, scope: UiId, from: UiId, direction: Direction, wrap: Wrap) -> Option<UiId>;
    pub fn move_focus(&mut self, scope: UiId, direction: Direction, wrap: Wrap) -> Option<UiId>;
}
```

- **Scopes.** A focusable widget belongs to the innermost open container
  made with `Scope::Own`, named by that container's id, or else to the
  root's, `UiId::ROOT`. Each scope keeps its own focused widget, so a
  window keeps its focus while another one's moves.
- **The nearest widget** is chosen among the scope's focusable widgets
  in the last finished pass, the one the player sees:
  - Ahead are those whose center lies past the focused one's center in
    the pressed direction. The nearest has the least gap along the
    direction plus twice the gap across it, each gap 0 where the two
    overlap on that axis, so a widget in line beats one as near but off
    to the side. Ties go to the center nearer across, then nearer along,
    then to the widget placed first.
  - With none ahead, `Wrap::Around` takes, among those whose center lies
    behind, the one with the least gap across, then the farthest back,
    then the center nearer across, then the one placed first: down from
    a column's last row is its first row, and right from a grid row's
    last cell is that row's first. With none behind either, as right in
    a column, the focus stays. `Wrap::Stop` always stays.
  - A widget whose center is level with the focused one's in the pressed
    direction is neither ahead nor behind.
- `nearest` from a widget the last pass did not place in the scope gives
  the scope's first focusable widget, and `None` when there is none.
  `move_focus` moves the scope's focus that way, from nothing to the
  first, and returns the widget focused now.
- The layout reads no input. The game, or the facade's glue, reads its
  actions in a tick and calls `move_focus`.

## The menu kit on the layout

The menu kit stays in the facade, as `nadir::menu`, with its API
unchanged (`crates/engine/src/menu.rs`):

- Each `Menu` keeps a `Layout`. `Menu::begin` starts a pass and opens its
  column: anchored to the UI's top edge, at its left, middle or right
  (`MenuStyle::align`), with its panel's top at `MenuStyle::top` less
  the padding; `Length::Fixed` the rows' width and the padding on both
  sides; `MenuStyle::gap` between the rows and `MenuStyle::padding`
  round them.
- Each item is a widget of `MenuStyle::width` by `MenuStyle::row`, whose
  id is its index under the column, explicit, so a row keeps its id while
  its label or value changes. Buttons, sliders, toggles and bindings are
  focusable; titles and text are not. `MenuPage::space` is
  `Layout::space` of a row and a gap.
- When the page ends, the column's rect is the panel drawn behind the
  rows.
- Up and down move the focus with `Layout::nearest`, in the root's
  scope, with `Wrap::Around`. In one column that matches the old order,
  wrapping round at the ends.
- Four golden scenes of the sandbox's menus (`menu_main`,
  `menu_display`, `menu_audio`, `menu_controls`), drawn by the code
  before the change, match it pixel for pixel.
- A page that starts with `MenuPage::space` now has its panel include
  that space; no page of the sandbox's does (ADR-0127).

## Planned (M16.2 to M16.4)

Not built yet:

- M16.2: widgets on this layout: panels framed by nine-slice sprites,
  labels that wrap, rich text, images, buttons, toggles, sliders,
  progress bars, lists, scroll areas clipped by `UiView::clipped`, tabs,
  and text fields on nadir-input's text input mode.
- M16.3: drag and drop by pointer and by pad, tooltips, modal windows,
  and context menus, a click that changes the game reaching it as an
  action or an event that a replay records.
- M16.4: a `UiStyle` cooked from data, with the menu kit's look as the
  default style.

## Invariants

- A pass's rects depend only on its calls and the rects of the pass
  before, never on the time or on the order of a hash map.
- A container of fixed size has that size from its first pass, and an
  anchored one of fixed size is placed the same in its first pass as in
  every pass after.
- A container that fits counts its children's own sizes, not where they
  were aligned or stretched to, and a fill along a fitting row or column
  fits; so a layout whose calls do not change stops moving once each
  size from the pass before is its own, and then places every rect the
  same in each pass. The tests check this by the second pass, or the
  third for a fill across a container that fits.
- An anchored container never moves its parent's next child.
- Of two rects of one id in a pass, `Layout::rect` finds the first.
- The focus moves only among one scope's focusable widgets, and only to
  one the last pass placed, or stays.
- A pass that places what the one before did allocates nothing.
- Ids are the same in every run.

## Tests

- Unit tests in `crates/ui/src/layout/tests.rs` check exact rects: each
  arrangement with padding and spacing, alignment in fixed and fitting
  containers, `Stretch`, fills of known and unknown space, minimum and
  maximum, a fill along a fitting column that does not grow (the
  regression test of a bug found in M16.1's review) and one across it
  that settles, space before and after the children, nesting, anchors by edge,
  point and pass before, a container of unknown size placed by its
  minimum, ids under open containers, the rects of the pass before and
  of two widgets of one id, `close` and `finish` with nothing open, and
  focus by scope.
- `crates/ui/src/focus.rs` tests the nearest widget in columns and grids,
  in line against aside, ties, both wraps, and staying when nothing lies
  either way.
- `crates/ui/src/anchor.rs` tests the nine edges, offsets, pivots, and a
  world point through a camera, at a pixel scale and a free one.
- `crates/ui/src/id.rs` tests ids as paths of keys, explicit keys, and
  two ids pinned to values worked out apart from the crate.
- `crates/ui/tests/allocations.rs` runs a screen of about 200 widgets,
  a grid, a list, a bar and labels over 50 points, in two scopes, and
  checks with nadir-platform's `dev` allocation counter that 20 warm
  passes allocate nothing.
- The menu kit's tests (`crates/engine/src/menu/tests.rs`), the sandbox's
  menu tests and their `dev` allocation test, and the four golden scenes
  of its menus (`games/sandbox/src/golden.rs`, `cargo xtask golden`)
  check the menu kit on the layout.
