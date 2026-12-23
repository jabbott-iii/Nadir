# Subsystem: `nadir-ui`

The game UI toolkit: the screens a player uses, such as menus, a refit
screen, a cargo grid or a label over a ship. M16.1 built its layout, as
described here: ids from a hash of the label path, rows, columns, grids
and overlays placed in one pass a tick or a frame, anchors to the
screen's edges or to points in the world, and a focus that the keys or a
pad move to the nearest widget in the pressed direction. The menu kit
(`nadir::menu`, ADR-0076: menus read from the game's actions in ticks)
lays its column out with it. M16.2 built its widgets on that layout:
nine-slice panels, text that wraps or holds colors and icons, images,
buttons, toggles, sliders, progress bars, lists, scroll areas, tabs and
text fields, run in a pass that records its draws (ADR-0129). It is the
crate `nadir-ui`, at layer 4 over nadir-core, nadir-input and
nadir-render, and the facade re-exports it as `nadir::ui` (ADR-0127:
the toolkit is a crate of its own, and the debug UI keeps its own code).
M16.3 added drag and drop, tooltips, modal windows and context menus,
and player commands, through which what a click or a drop changes in the
game reaches replays (ADR-0130). M16.4 added styles read from data, which
the menu kit's look comes from too (ADR-0131). M16.5 added the widget that
shows a world view, such as a minimap (ADR-0132).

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
    pub scroll: Vec2,           // ZERO by default (M16.2)
}
// Container::row(), column(), grid(columns, cell), overlay(), then
// .anchored(a), .width(l), .height(l), .min(v), .max(v), .padding(i),
// .spacing(s), .align(a), .scope(s), .scrolled(v).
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
- **Scrolled.** A container's `scroll` moves its children up and left
  by that much, and not the container itself or what it fits: its
  content origin is its top-left corner, plus its padding, less the
  offset. A scroll area (below) sets it.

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
    // Added in M16.2, for the widgets:
    pub fn current(&self) -> Rect;    // the open container's rect, at its size as it opened
    pub fn extent(&self) -> Vec2;     // its children's extent so far, unscrolled
    pub fn scope(&self) -> UiId;      // the scope its focusable widgets join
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

## Widgets

Built in M16.2 as described here (ADR-0129). A game keeps a `Ui`, and
runs one pass of it a tick: `Ui::begin` gives a `UiPass`, whose methods
are the widgets. Each widget measures itself, is placed at once by
`Layout::widget` or `Layout::focusable`, reads what the player did to it,
and records how it is drawn. A frame system then replays the last pass's
recording into the frame's UI list.

### Why a pass that records its draws

- **Read in ticks, drawn in frames,** as the menu kit is (ADR-0076): the
  game's actions are latched a tick at a time, so each press is seen
  once and a replay replays what the keys and a pad did. A frame runs no
  tick or several, so the tick's pass cannot draw into the frame's list
  itself: a frame with no tick would draw nothing. It records into the
  `Ui`, and `Ui::draw` replays the last recording in each frame.
- **Text measured through a trait,** `TextMeasure`, because a widget
  needs its text's size as it is placed. `FontMeasure` measures with a
  loaded `nadir_render::Font`. nadir-ui's tests cannot make a `Font`,
  which is decoded through nadir-assets and nadir-codec, so they use a
  fake of fixed widths, as nadir-debug's do (M7.9).
- **Nothing allocates once warm.** The recording, the glyphs and the
  rich text keep their buffers from pass to pass.

### The UI and its pass

```rust
impl Ui {
    pub fn new() -> Ui;
    pub fn begin<'a>(&'a mut self, input: &UiInput<'a>, style: &'a UiStyle,
                     measure: &'a mut dyn TextMeasure) -> UiPass<'a>;
    pub fn draw(&self, out: &mut UiList);          // the last pass's widgets
    pub fn layout(&self) -> &Layout;
    pub fn scope(&self) -> UiId;
    pub fn set_scope(&mut self, scope: UiId);
    pub fn focused(&self) -> Option<UiId>;
    pub fn set_focus(&mut self, id: Option<UiId>);
    pub fn editing(&self) -> Option<UiId>;         // the text field being edited
    pub fn scroll_offset(&self, id: UiId) -> Option<f32>;
    pub fn set_scroll_offset(&mut self, id: UiId, offset: f32);
    pub fn carried<T: Copy + 'static>(&self) -> Option<T>; // M16.3
    pub fn carried_from(&self) -> Option<UiId>;
    pub fn let_go(&mut self);
}

pub struct UiInput<'a> {
    pub up: Press, pub down: Press, pub left: Press, pub right: Press,
    pub confirm: Press, pub back: Press, pub click: Press,
    pub menu: Press,             // opens a context menu (M16.3)
    pub pointer: Option<Vec2>,   // in UI units
    pub wheel: Vec2,             // lines turned, +Y away from the player
    pub size: Vec2,              // the UI's size, in UI units
    pub typed: &'a [UiEvent],    // keys and text typed, for text fields
}
pub struct Press { pub held: bool, pub just_pressed: bool, pub just_released: bool }
```

- `Ui::begin` moves the active scope's focus to the nearest widget in
  each direction pressed, wrapping round, by the last pass's widgets.
  A direction held repeats after `REPEAT_DELAY` passes (24, 0.4 s at
  60 Hz), then every `REPEAT_EVERY` (6). Left and right step a focused
  slider instead, and while a text field is being edited no direction
  moves the focus. The pass ends when the `UiPass` drops, which closes
  what is left open.
- Confirm activates the focused widget, and a click activates the widget
  it was pressed and released on. The pointer focuses the widget it
  moves onto in the active scope; a click on a widget focuses it and
  makes its scope the active one. Inside a scroll area, the pointer
  counts only within the area's clip.
- `UiPass::back` says whether back was pressed, for the game to act on,
  unless back closed a context menu or returned a carried item.
- Ids: a button, toggle or slider takes its id from its label under the
  open container; a selectable row and a text field from a key the game
  gives; a tab from its index under its row; a widget that cannot be
  focused, from a count in the pass.

### The widgets

| Widget | What it is | Returns |
| :- | :- | :- |
| `panel(id, container)` | A container with a frame behind its children, nine-sliced from `UiStyle::panel` or a box | (closed by `close`) |
| `label(text)`, `wrapped(text, width)` | Text, with the font's color markup, on one line or wrapped at `width` | its rect |
| `rich(text, width, icons)` | Text with `{i:N}` drawing `icons[N]` inline | its rect |
| `image(sprite)` | A sprite, at its size | its rect |
| `world_view(slot, size)` | The picture of one of the frame's world views, stretched to `size` (M16.5) | its rect |
| `progress(fraction, size)` | A bar filled from its left | its rect |
| `button(label)` | A box, nine-sliced from `UiStyle::button` or plain, its label in the middle | activated |
| `toggle(label, &mut bool)` | A box filled while on, then its label | flipped |
| `slider(label, &mut f32, min, max, step)` | Its label, then a track filled to the value | changed |
| `selectable(key, label, selected)` | A row, in the selected color while selected | activated |
| `list(id, size, labels, &mut Option<usize>)` | A scroll area of selectable rows | selection changed |
| `tabs(id, labels, &mut usize)` | A row of selectable tabs | selection changed |
| `scroll(id, width, height)` | A scroll area (below) | (closed by `close`) |
| `text_field(key, &mut String, width, max_chars)` | A box of editable text (below) | text changed |

- A focused widget's box is drawn in `UiColors::focus` with an accent
  bar at its left; a pressed one in `UiColors::pressed`.
- **World views** (`world_view`; `render.md`, "Views inside the UI"): the
  pass records which slot's picture goes where, and nothing of the camera,
  which a system of the frame's `Camera` stage sets in
  `RenderFrame::views`. So a pass that runs in a tick shows a picture that
  moves in every frame. Where the frame sets no view in the slot, the
  widget keeps its room and draws nothing. For a tint, or another layer,
  push a `ViewImage` into the `UiList` instead.
- **Nine-slice frames** (`NineSlice`: a texture region, its size and its
  border in texels): the four corners are drawn at their size, the edges
  stretched along, and the middle both ways. Corners wider or taller
  than the rect shrink by one shared ratio, and a negative border counts
  as 0.
- **Sliders** step by `step` with left and right, within `min` and
  `max`; a click on one, then a drag, sets the value where the pointer
  is along the track, to the nearest step from `min`. A step that is
  not above 0 is a hundredth of the range, and a value outside the ends,
  or NaN, is brought inside.

### Rich text and icons

nadir-render lays out one text at a time, breaking lines only at a
space. So an icon becomes text: `{i:N}` turns into the fewest no-break
spaces (U+00A0, which the font draws as its space and never breaks at)
as wide as `icons[N]`, at most 256. The font lays out the icon's room
with the words round it, and wraps round it as round a word. The icon
is drawn in the middle of its room and of its line, at its size. A tag
of an icon past the list draws nothing, `{{` is a `{`, and a malformed
tag is text. The font needs a space glyph.

### Scroll areas

- A scroll area is a column of a fixed or filling size, its children
  stretched across it, scrolled by its offset (`Container::scroll`) and
  clipped to its rect as it opened (`Layout::current`,
  `UiView::clipped`). Its right side keeps `UiStyle::scroll_bar` units
  for its bar.
- The offset is held between 0 and how far the content reaches past
  the area, and moves:
  - by the wheel, `UiStyle::wheel` units a line, in the innermost area
    under the pointer that can scroll; an area that cannot leaves the
    wheel to the one round it;
  - by the scroll bar, drawn while the area can scroll: the click drags
    its thumb, and pressed on its track puts the thumb's middle there
    first;
  - by the keys and a pad: a widget they focus is scrolled into view.
- What the wheel and the bar do shows in the next pass, since an area's
  content is measured only as it closes.
- Dragging the content itself, as on a touch screen, is not built
  (ADR-0129).

### Text fields

- Activating a field starts editing it, with the caret at the end.
  `Ui::editing` then names it, and the game turns its input's text mode
  on (`Input::set_text_mode`), so that typing moves nothing in the game.
- `UiInput::typed` edits it: text inserts its characters, up to
  `max_chars`, but no control characters; Backspace and Delete remove
  one; Left, Right, Home and End move the caret. Repeats count.
- Enter, Escape, a click elsewhere, the window losing the focus, or a
  pass that does not show the field ends editing.
- Its text is drawn as typed, with no markup, clipped to its box, and
  moved left as far as the caret needs.

### Drag and drop, tooltips and popups

Built in M16.3 as described here (ADR-0130).

#### Why

- **The payload is the game's own type,** such as an item's id and the
  slot it is in, so a slot can say whether it takes it, and the game
  gets it back as it gave it. The `Ui` carries one at a time, as an
  `Arc<dyn Any + Send + Sync>`, so that `Ui` needs no type parameter and
  stays `Clone` and `Send`. A carry of the type carried before writes
  into the same `Arc`, so a warm drag allocates nothing.
- **A drop changes nothing itself.** The slot returns what was dropped,
  and the game moves the item. A game that moves it from a tick system
  sends the move as a player command (below), so that a replay moves it
  again, as the pointer is not in replays.
- **Over the rest by a second layer.** The recording has a layer drawn
  after the first, which a carried item, a tooltip, a modal window and
  a context menu draw into, in an unclipped view. So each is drawn over
  every widget of the pass, wherever in the pass it was called.

#### Slots

```rust
pub const DRAG_START: f32 = 3.0;            // UI units moved, the click held
pub struct Item<T> { pub payload: T, pub sprite: SpriteDraw }
pub struct Dropped<T> { pub payload: T, pub from: UiId }

impl UiPass<'_> {
    pub fn slot<T: Copy + Send + Sync + 'static>(&mut self, key: impl Hash,
        size: Vec2, item: Option<Item<T>>, accepts: impl FnOnce(&T) -> bool)
        -> Option<Dropped<T>>;
}
```

- **Picking up.** A slot is a focusable box, its item's sprite drawn in
  its middle at the sprite's size. Activating a slot that holds an item,
  by confirm while it has the focus or by a click on it, picks the item
  up. So does the click pressed on it and moved `DRAG_START` units while
  held.
- **Carrying.** The item is drawn over everything: at the pointer while
  the click carries it, or else on the focused widget, which the keys
  and a pad move as ever. Its slot draws it at half its alpha. A slot
  the pointer carries over, or one focused while the keys carry, is
  drawn in `UiColors::accepts` or `UiColors::refuses`, as its `accepts`
  says. While the source slot shows, it gives the payload; a source that
  holds no item any more ends the carry.
- **Dropping.** Activating a slot, or the carrying click coming up on
  one, drops there. A slot that accepts the payload returns it as
  `Dropped`. One that refuses it, the source slot, a click coming up on
  no slot, back, or `Ui::let_go` returns the payload to its slot, which
  takes the focus back if the keys carried it. A payload of another type
  than the slot's is refused, without asking `accepts`.

#### Tooltips

`UiPass::tooltip(text)` gives the widget or container placed last a
tooltip. It shows once the pointer has rested on it, or the active
scope's focus has been on it, for `TOOLTIP_DELAY` passes in a row (30,
0.5 s at 60 Hz), and while it stays there; the pointer's widget wins
over the focused one. It is a box of `UiColors::panel` with the text, in
the style's padding, below the widget, or above it where the UI has no
room below, held inside the UI. None shows while the click is held or an
item is carried.

#### Modal windows

`UiPass::modal(id, container)` opens a panel in the middle of the UI
unless it is anchored, with a focus of its own, over a shade
(`UiColors::shade`) of the whole UI; `close` closes it. From the pass
after it first shows, it holds the focus: its first focusable widget has
the focus at first, the keys and a pad move it among its widgets alone,
and the pointer and the wheel reach only widgets inside it. It lets go at
the end of the first pass that does not show it, in which the pointer
still reaches no widget, and the scope active before it is active again.
Back stays the game's, to close it. Both ends lag a pass because the
window is usually called after the widgets behind it, so a pass knows
only whether the last pass showed it.

#### Context menus

`UiPass::context_menu(items)` gives the widget placed last a menu of
rows, and returns the index of the row chosen, in the pass it is
chosen. The menu press (`UiInput::menu`) opens it while that widget has
the active scope's focus; a menu press on a widget focuses it first. It
opens at the pointer if the pointer is over the widget, else below the
widget, and is moved to stay inside the UI. While it is open it holds
the focus as a modal window does, from its first row. Choosing a row, or
a pass that does not call it for its widget, closes it as the pass ends;
back, the menu press, or a click outside it closes it at once, and it is
not drawn in that pass. One menu is open at a time.

#### Player commands

The pointer, the wheel and typed text are not actions, so a replay does
not hold them (ADR-0025). A game therefore makes each change that a
click, a drop or a text field asks for a command of its own type, and
replays record the commands (the user's choice, 2026-12-21):

```rust
pub trait PlayerCommand: Sized + Send + Sync + 'static {
    fn encode(&self, out: &mut Vec<u8>);
    fn decode(bytes: &[u8]) -> Option<Self>;
}
impl App { pub fn add_player_commands<C: PlayerCommand>(self) -> Self; }
impl<C: PlayerCommand> PlayerCommands<C> {     // a resource
    pub fn send(&mut self, command: C);        // dropped while a replay plays
    pub fn iter(&self) -> std::slice::Iter<'_, C>;
    pub fn encode(&self, out: &mut Vec<u8>);   // for InputRecorder::record_with
    pub fn replaying(&self) -> bool;
}
```

- A tick system, such as the UI's, sends each command, and a later one
  makes the change. The tick's commands are cleared after it; those a
  frame system sends wait for the next tick.
- To record, a system in `FixedStage::Cleanup` writes the tick's
  commands with the actions, into a recorder made by
  `InputRecorder::with_commands` (format version 2, ADR-0130).
- While `App::play_replay` plays a replay of version 2, each tick's
  commands are the replay's, and those sent are dropped. A tick whose
  commands the game's type cannot read fails the replay, as a damaged
  tick does. A replay of version 1 plays with no commands.
- An app has one type of commands, usually an enum of every change.

### Styles

`UiStyle` holds the font, a white region of a texture that boxes are
drawn with, the UI's scale, the panels' and buttons' frames (none by
default), the sizes (padding 3, gap 2, row 14, slider 80, track 4,
scroll bar 4, wheel 14) and `UiColors`. `UiStyle::new` makes one in code,
in the menu kit's look: `UiColors` holds all of that kit's colors, its
`title` and `dim` among them, which no widget here draws.

A game can keep its style in a file instead (M16.4, ADR-0131),
`data/ui/<name>.jsonc`, which the cook checks (`assets-and-codecs.md`, "UI
styles"):

```rust
impl nadir::UiTheme {                  // an asset, loaded as any other
    /// Loads the file, its font, its atlas and the atlas's pages, and
    /// checks that the style can be drawn with them.
    pub fn load_now_in(
        server: &mut AssetServer, path: &str, scope: Scope, ctx: &mut FinalizeCtx<'_>,
    ) -> Result<Handle<UiTheme>, AssetError>;
    /// The style, drawn with what is loaded now, or `None`.
    pub fn style(&self, server: &AssetServer) -> Option<UiStyle>;
}
impl nadir::menu::MenuStyle {
    /// The menu kit's style of the toolkit's.
    pub fn of(style: &UiStyle) -> MenuStyle;
}
```

- **One file for both.** `MenuStyle::of` takes the font, the white region,
  the scale, `row`, `gap` and the colors: `widget` is the menu's row and
  `shade` its backdrop. The column's place and width, and its padding of
  6, stay the menu kit's. Of `UiStyle::new`'s style it is exactly
  `MenuStyle::new`'s, which a test holds, so a file that sets no size and
  no color changes nothing.
- **Asked for each frame.** `style` looks the font, the atlas and the page
  up by their paths each time, and allocates nothing. So a game that asks
  each frame, as the sandbox's menus do, follows a reload of the file, the
  font or the atlas with no more code. It gives `None` while the style
  cannot be drawn: the game keeps its last one.
- **Frames** are nine-sliced from the first frame of a sprite. A sprite
  whose clear edges the cook trimmed is refused, since its border would
  count from the wrong texels: crop the image, or give it a sidecar with
  `"trim": false`. So is a border wider than its sprite.
- **The scale** is not in the file: it goes with the window and the
  player's choice, so the game sets `UiStyle::scale`.
- A `FontMeasure` holds a copy of its font, so a game makes it again when
  `UiStyle::font` changes, or the font's file does.

### The facade's glue

- `nadir::TickUiEvents`, a resource of every `App`: the window's keys,
  text and mouse events since the last tick. `App::update` adds each
  frame's events and empties it after each tick, so a tick sees each
  character once, however frames and ticks fall. While no tick runs,
  the events wait, and past 4,096 the oldest half is dropped, as
  `UiEvents` drops them.
- `nadir::read_ui_input(world, actions, scale, typed)` reads a tick's
  `UiInput`: the menu's actions, the pointer and the size as
  `MenuInput::read` reads them, and the wheel from `Input::wheel`. It
  leaves `menu` unpressed, as the menu kit has no such action:
  `nadir::ui_press(world, action)` reads it from one of the game's.
- `nadir::PlayerCommands` and `App::add_player_commands` (above).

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
- A pass that places what the one before did allocates nothing, widgets
  and their recording included.
- Ids are the same in every run.
- A scroll area's offset stays between 0 and how far its content reaches
  past it.
- While a text field is being edited, no direction moves the focus, and
  a text never holds more than its field's `max_chars` characters.
- A panel's frame is drawn behind its children, and a scroll area's
  children only inside it.
- One item at most is carried, and a pass drops it on one slot at most.
  A drop that no slot accepts returns the payload to its slot, and no
  slot returns it.
- From the pass after a modal window or a context menu first shows, to
  the end of the first pass that does not show it, the keys move the
  focus among its widgets alone, and the pointer reaches no widget
  outside it. The open context
  menu holds them over a modal window.
- A carried item, a tooltip, a modal window and a context menu are drawn
  after every other widget of the pass.
- While a replay of version 2 plays, each tick's player commands are the
  ones its recorded tick had, in order, and none sent live.
- The menu kit's look and the toolkit's are one: `MenuStyle::of` of
  `UiStyle::new`'s style is `MenuStyle::new`'s.
- `UiTheme::style` gives a whole style or none, never one with some of its
  parts missing, and allocates nothing.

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
- `crates/ui/src/widgets/tests.rs` tests each widget with a fake
  measure of fixed widths, by the boxes, texts and sprites it records:
  sizes, colors, focus, clicks and confirm, the slider's steps, drag and
  ends, lists and tabs, rich text's icons on one line and wrapped, a
  panel's frame in nine pieces behind its children, scopes, repeats,
  the pointer's focus, and scroll areas (the wheel's limits, content
  that fits, the thumb's drag, the keys scrolling into view, the wheel
  in nested areas). `crates/ui/src/style.rs` tests the nine pieces,
  `rich.rs` the icons' tags, and `field.rs` the edits.
- `crates/ui/tests/allocations.rs` also runs a screen of every kind of
  widget, typing into a field, turning the wheel over a list and drawing
  each pass, and checks that 20 warm passes allocate nothing. A third
  test does the same for a modal window of 12 slots with tooltips and a
  context menu: while an item is dragged between slots, while a tooltip
  shows, and while the menu is open, its focus moving.
- `crates/ui/src/widgets/tests/drag.rs` tests drag and drop: by the
  pointer past `DRAG_START` and not before, by confirm and the focus, and
  by two clicks; the accepts and refuses colors, the dimmed source, and
  the item drawn last at the pointer or the focus; drops refused, on no
  slot or on the source, of another type, by back and by `let_go`; and a
  source emptied while carried. `widgets/tests/popups.rs` tests tooltips
  (the delay, the pointer winning over the focus, above where there is
  no room below), modal windows (the focus and pointer held, keys
  wrapping inside, letting go, the shade and the draw order, back), and
  context menus (opened at the pointer or below the focused widget, held
  inside the UI, rows chosen by keys and by click, closed by back, the
  menu press, a click outside or a pass without them, and the pointer
  held).
- The facade's `ui_input` tests check that a tick sees the events of
  every frame since the last tick once, that `read_ui_input` reads
  the actions, the pointer and the wheel, and that `ui_press` reads the
  menu press from the game's action.
- The facade's `player_commands` and `app` tests check the commands'
  framing and errors, that a tick reads the commands its systems sent
  and they end with it, that those a frame sends wait for the next tick,
  that a replay plays its commands in place of the live ones, and that a tick
  whose commands cannot be read fails the replay at their offset.
- `crates/engine/tests/drags.rs` records a session of drags in a hold of
  slots, by the pointer and the keys, one refused, with its commands,
  and replays it over live input that drags other items: each tick
  holds what the session's did (M16.3's acceptance).
- The golden scene `ui_widgets` (`crates/engine/src/debug_ui/golden.rs`,
  `cargo xtask golden`) draws a reference screen of every widget in the
  engine's font, its frames nine-sliced from textures of 12 texels, and
  checks the frame's corners, edges and middle by their pixels.
- `a_world_view_draws_its_image_where_it_is_laid_out_and_in_its_clip`
  checks the `world_view` widget, in a column and in a scroll area, and
  the facade's golden scene `world_views` draws two in a panel.
- `ui_500` (`bench/src/benches/ui.rs`, `cargo xtask bench ui`) times a
  pass and replay of 500 widgets in a scroll area, for the budget of
  0.5 ms on min-spec (ADR-0131).
- The facade's `ui_theme` tests check what a style file sets and leaves
  out, the frames, each refusal and its reason, that `style` is `None`
  until the font, the atlas and its page are asked for, and allocates
  nothing, and `MenuStyle::of`; and under `dev`, a changed file, a
  malformed one, another font loaded once nothing is pending, a sprite
  the atlas lacks and then gains, and an atlas packed anew. The sandbox's
  menu tests check that its style file is the engine's own look, and that
  its menus follow the file and keep the last look without it.
- The menu kit's tests (`crates/engine/src/menu/tests.rs`), the sandbox's
  menu tests and their `dev` allocation test, and the four golden scenes
  of its menus (`games/sandbox/src/golden.rs`, `cargo xtask golden`)
  check the menu kit on the layout.
