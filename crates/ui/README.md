# nadir-ui

The game UI toolkit of a 2D engine: widgets, from buttons and sliders to
scroll areas and text fields, on an immediate-mode layout of rows,
columns, grids and overlays, done in one pass each tick or frame, with
widget ids, anchors to the screen's edges or to points in the world, and
focus that the keys or a gamepad move to the nearest widget in the pressed
direction.

It is part of [Nadir](https://github.com/jabbott-iii/Nadir), a 2D engine
for top-down games on Windows, macOS and Linux, written in Rust with no
third-party crates. Games use it through
[nadir_engine](https://crates.io/crates/nadir_engine), which re-exports it
as `nadir::ui` and lays its menu kit out with it; depend on it directly to
use it on its own.

## Status

Version 0.5: the API will change before 1.0.

Built:

- ids: the hash of a parent's id and a key, a label or a list row's index;
- containers that place their children in a row, a column, a grid of
  fixed cells, or an overlay, with padding, spacing, an alignment of their
  children, and a width and a height that each fit the children, are
  fixed, or fill the space offered, between a minimum and a maximum;
- one pass a tick or frame, which places each widget at once and keeps
  every rect by its id, so that the next pass can place a container by its
  right edge or its middle before its children are known;
- anchors that take a container out of its parent's flow, to an edge or
  the middle of the screen, to a point, or to where a world position is
  drawn;
- focus scopes, such as windows, each with its own focus, which moves to
  the nearest focusable widget in the pressed direction, or wraps round;
- widgets, each laid out, used and drawn in one call: panels framed by
  nine-slice sprites, labels that wrap, text with colors and inline
  icons, images, pictures of the world from a camera of their own (such
  as a minimap), progress bars, buttons, toggles, sliders, selectable
  rows, lists, tabs, scroll areas moved by the wheel, their bar or the
  focus, and text fields edited from the keys and text typed;
- drag and drop between slots, by the pointer or by the keys and a pad
  (confirm picks an item up, the focus moves, confirm drops it), with a
  payload of the game's own type that each slot accepts or refuses, and
  a refused payload going back to its slot;
- tooltips, modal windows that hold the focus and the pointer while they
  show, and context menus opened by a menu press;
- a style: the font, the frames, the sizes and the colors, made in code,
  or read from a file the cook checks, by nadir_engine's `UiTheme`.

The widgets record their drawing, which a game replays into
nadir-render's `UiList` in each frame. They measure text through a trait,
which `FontMeasure` implements with a loaded font.

## Usage

```toml
[dependencies]
nadir-ui = "0.5"
nadir-core = "0.5"
nadir-render = "0.5"
```

Sizes and points are nadir-core's `Vec2` and `Rect`, in UI units, with +Y
down.

A column of three buttons in the middle of the screen, 48 units down,
and the focus moved down it by a pad:

```rust
use nadir_core::{Rect, Vec2};
use nadir_ui::{Anchor, Container, Direction, Edge, Insets, Layout, Length, UiId, Wrap};

let mut layout = Layout::new();
let menu = UiId::ROOT.with("Main menu");
for _ in 0..2 {
    layout.begin(Vec2::new(480.0, 270.0));
    layout.open(
        menu,
        Container::column()
            .anchored(Anchor::edge(Edge::Top, Vec2::new(0.0, 48.0)))
            .width(Length::Fixed(212.0))
            .padding(Insets::all(6.0))
            .spacing(2.0),
    );
    for label in ["Play", "Settings", "Quit"] {
        let rect = layout.focusable(layout.id(label), Vec2::new(200.0, 14.0));
        // Draw the button at `rect` here, or check the pointer against it.
        let _ = rect;
    }
    layout.close();
    layout.finish();
}

// 212 wide in the middle of 480: from x 134, its rows from x 140.
assert_eq!(
    layout.rect(menu.with("Settings")),
    Some(Rect::new(Vec2::new(140.0, 70.0), Vec2::new(340.0, 84.0)))
);
// The root's focus: none yet, then Play, then down to Settings.
assert_eq!(layout.focused(UiId::ROOT), None);
layout.move_focus(UiId::ROOT, Direction::Down, Wrap::Around);
layout.move_focus(UiId::ROOT, Direction::Down, Wrap::Around);
assert_eq!(layout.focused(UiId::ROOT), Some(menu.with("Settings")));
```

Widgets run on a `Ui`, one pass at a time. Three passes of a button and a
slider: the first lays them out, down then focuses the button, and confirm
activates it. After each, the UI is drawn into a frame's UI list:

```rust
use std::num::NonZeroU32;

use nadir_core::{GenIndex, Handle, Rect, Vec2};
use nadir_render::{TextLayout, UiList};
use nadir_ui::{GlyphAt, Press, TextMeasure, Ui, UiInput, UiStyle};

/// Each character 6 units wide, on lines 10 high. A game measures with
/// `FontMeasure` and its loaded font instead.
struct Fixed;

impl TextMeasure for Fixed {
    fn line_height(&self) -> f32 {
        10.0
    }

    fn measure(&self, text: &str, _: &TextLayout) -> Vec2 {
        Vec2::new(text.chars().count() as f32 * 6.0, 10.0)
    }

    fn layout(&mut self, text: &str, layout: &TextLayout, out: &mut Vec<GlyphAt>) -> Vec2 {
        for (index, (byte, _)) in text.char_indices().enumerate() {
            let x = index as f32 * 6.0;
            out.push(GlyphAt { byte, x, advance: 6.0, line: 0 });
        }
        self.measure(text, layout)
    }
}

// A game's loaded font and white texel, here handles made up.
let font = Handle::new(GenIndex::new(1, NonZeroU32::MIN));
let white = Handle::new(GenIndex::new(2, NonZeroU32::MIN));
let style = UiStyle::new(font, white, Rect::new(Vec2::ZERO, Vec2::ONE));
let (mut ui, mut measure, mut list) = (Ui::new(), Fixed, UiList::new());
let (mut launched, mut volume) = (false, 0.5);

let idle = UiInput { size: Vec2::new(320.0, 180.0), ..UiInput::NONE };
let down = UiInput { down: Press::PRESSED, ..idle };
let confirm = UiInput { confirm: Press::PRESSED, ..idle };
for input in [idle, down, confirm] {
    let mut pass = ui.begin(&input, &style, &mut measure);
    if pass.button("Launch") {
        launched = true;
    }
    pass.slider("Volume", &mut volume, 0.0, 1.0, 0.1);
    drop(pass);
    list.clear();
    ui.draw(&mut list);
}
assert!(launched);
assert!(!list.is_empty());
```

What to know:

- Give every container and widget the same id in every pass. A label
  that changes, such as a count, needs an explicit key instead:
  `layout.id(index)`.
- A container placed by its right edge, bottom or middle, or one that
  fits children aligned to its middle or end, uses its size from the pass
  before; its first pass places it as if it had no size. Give it a fixed
  width or height where it must be right from the first pass.
- The focus moves by the rects of the pass before, which is the one the
  player sees.
- Nothing panics on any input, and a pass that places what the one before
  did allocates nothing, widgets included.
- Run a `Ui`'s pass in a tick, from the tick's actions, and draw it in
  each frame: a frame may run no tick or several. Through nadir_engine,
  `nadir::read_ui_input` reads the tick's input, and the
  `nadir::TickUiEvents` resource holds what was typed since the last tick.
- While `Ui::editing` names a text field, turn the input's text mode on
  (nadir-input's `Input::set_text_mode`), so typing moves nothing in the
  game.
- What the wheel and a scroll bar do shows in the next pass.

## Documentation

- [API reference](https://docs.rs/nadir-ui) on docs.rs.
- [The UI toolkit's design](https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/ui.md)
  in Nadir's documentation.
- [Nadir's site](https://jabbott.dev/Nadir/).

## License

Apache License 2.0: see [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE).
