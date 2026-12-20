# nadir-ui

The game UI toolkit of a 2D engine: an immediate-mode layout of rows,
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
  the nearest focusable widget in the pressed direction, or wraps round.

Not yet (Nadir's roadmap, M16):

- widgets: framed panels, labels that wrap, buttons, toggles, sliders,
  lists, scroll areas, tabs and text fields (M16.2);
- drag and drop, tooltips, modal windows and menus (M16.3);
- styles cooked from data (M16.4).

It draws nothing yet: a game draws each widget into nadir-render's
`UiList` at the rect the layout gives.

## Usage

```toml
[dependencies]
nadir-ui = "0.5"
nadir-core = "0.5"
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
  did allocates nothing.

## Documentation

- [API reference](https://docs.rs/nadir-ui) on docs.rs.
- [The UI toolkit's design](https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/ui.md)
  in Nadir's documentation.
- [Nadir's site](https://jabbott.dev/Nadir/).

## License

Apache License 2.0: see [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE).
