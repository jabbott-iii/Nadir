# [![Nadir, a 2D top-down game engine written in Rust from the ground up](docs/images/banner.svg)](https://jabbott.dev/Nadir/)

Nadir is a 2D game engine for top-down games, written in Rust for Windows,
macOS and Linux. It is made for games with tilemaps, y-sorted sprites,
kinematic movement and many entities.

It is written from the ground up, with no third-party crates. Its OS
bindings, OpenGL backend, math, ECS, codecs, asset pipeline and tools are all
in this repository. Beyond Rust's standard library, it calls only the
system's own libraries, such as Xlib, EGL and OpenGL.

[Nadir's site](https://jabbott.dev/Nadir/) lists its
[features](https://jabbott.dev/Nadir/features/), shows
[recordings of what it draws today and its roadmap](https://jabbott.dev/Nadir/demos-and-plans/),
with a Linux download of the sandbox game, has a
[guide to making a game with it](https://jabbott.dev/Nadir/instructions/),
and draws [every diagram of its architecture](https://jabbott.dev/Nadir/architecture/).

## Status

Nadir is early (version 0.5), and its APIs will change. It is built one task
of the [roadmap](https://github.com/jabbott-iii/Nadir/blob/main/docs/roadmap.md)
at a time, alongside the game in `games/sandbox`, which pulls each feature in,
and a second game in `games/fleet`, which pulls in those of a space fleet
game: a ship flown by hand against waves of raiders, and refitted from its
hold (`cargo run -p fleet`).

- **On Linux (X11),** these work:
  - a window, with keyboard and mouse input, and gamepads, bound to a
    game's actions as keys are, with deadzones for their sticks and
    triggers, and button prompts for each family of pad (A on an Xbox pad,
    ✕ on a PlayStation one);
  - a fixed 60 Hz simulation, which rendering interpolates between ticks,
    at a speed the game sets: slower, stopped, or faster, up to 32 times
    real time at 60 frames a second, with its menus and frames in real
    time; a time of its own for any one entity, so that a ship can be
    slowed and not the battle; and a fast-forward, which runs many ticks as
    fast as the machine can behind a loading screen;
  - an OpenGL 3.3 renderer, with:
    - y-sorted, instanced sprite batches;
    - blend modes for sprites, texts and the UI: alpha, additive and
      multiply;
    - tilemaps;
    - animation;
    - a pixel-perfect camera, and culling of the sprites and texts out of
      its view;
    - bitmap text, in the world and in a UI drawn on the window;
    - particles, from emitter files on entities or in one-off bursts,
      only for show, so replays still match;
    - strips and vector shapes, in the world and in the UI: lines,
      polylines, circles, arcs, rectangle outlines, convex polygons,
      rings and sectors, mitered where they turn and textured along
      their length; and trails behind entities, which narrow and fade;
  - an entity component system (ECS), collision with move-and-slide,
    A* paths and flow fields for enemies, steering that keeps moving
    agents clear of each other and of danger zones, and replays checked
    for determinism;
  - game states: a loading screen while a level loads, a main menu, play,
    and a pause, with menus that work with keys, a mouse, or a gamepad,
    and settings for the display, the volumes, and the controls;
  - modes of a game's own, such as a campaign map and a battle, each with
    systems that run in it alone; a game saved in one loads back into it;
  - groups of entities: the map's can sleep while a battle is fought, neither
    simulated nor drawn, and the battle's arena loads beside it as a level of
    its own;
  - a toolkit for game screens (`nadir::ui`), which lays the menus out:
    rows, columns, grids and overlays placed in one pass, held to the
    screen's edges or to a point in the world, and a focus that the keys
    or a pad move to the nearest widget that way; and widgets on it:
    nine-slice panels, text with colors and icons, images, buttons,
    toggles, sliders, progress bars, lists, tabs, scroll areas and text
    fields; drag and drop by mouse or pad, tooltips, modal windows and
    context menus, whose changes to the game replay; views of the world
    from other cameras, such as a minimap, inside a panel; its look and the
    menus' come from one file of fonts, frames, sizes and colors, which
    development builds reload while the game runs;
  - saves: slots in the game's data folder, which the engine takes between
    ticks and a thread writes while the game goes on, atomically with a
    backup; it reads them back strictly, through the save's level, finding
    the level's entities again by the ids the cook gives them;
  - timers that schedule a game's work by tick, once or repeating: they
    pause with the game, fire as events, and are saved with it;
  - stats with modifiers (`nadir::stats`): flat, percent and multiplying
    ones, applied in one fixed order, with stacking groups, conditions,
    caps and expiry, and a list of where each value comes from;
  - crash reports: each of a run's first 8 panics writes a report into
    the game's data folder, and the next launch tells the player; on Linux,
    `cargo xtask symbolicate` names a report's frames from the symbols
    that `cargo xtask dist` keeps beside the release's stripped programs;
  - assets loaded on worker threads;
  - worker threads, if a game asks for them: they share a tick's heaviest
    loops, run slow work in the background, and, under the parallel
    schedule, run systems at the same time when the data they declare
    doesn't overlap. The world comes out the same as with one thread, and
    both of the engine's games can run that way (`--schedule parallel`);
  - an offline cook that packs PNG images, Aseprite exports and bitmap fonts
    into atlases; turns LDtk levels into level files, which the game loads
    whole, with their prefabs; checks a game's tables, in CSV or JSONC, by
    the schema beside each, for the game to read as its own structs
    (`nadir::scene::DataFile`); and puts all it cooks in one pack file,
    `game.kpak`, which release builds read. It can also say which
    jobs are stale without writing anything (`--check`), cook each change
    as the assets are edited (`--watch`), and write what it does as lines
    of JSON for another program to read (`--report`);
  - debug tools in development builds (the `dev` feature): a debug UI of
    the game's own windows, and the engine's stats overlay (F1),
    inspector (F2), profiler with a Chrome trace (F3), debug drawing (F4),
    with overlays the game draws in itself (`DebugDraw`), console (the
    backtick) and time controls (F5 to F7);
  - demo builds (the `diagnostics` feature), for the studio to run: the
    engine's checks of the world, each second's metrics, and the log,
    sent as lines of JSON on the game's standard output, with the
    studio's settings read from its standard input (roadmap task M12.8);
  - the studio (`cargo run -p nadir-studio`), a desktop tool for making a
    game, drawn with the debug UI in a theme of its own: a title strip, a
    bar of its pages, side and bottom panels beside splitters, a status
    bar and a command palette, which keep the window's size, the panels
    shown and the last project across runs. It opens a game's project,
    runs the project's cook as a process of its own and shows each job's
    state, lists the assets by kind, imports files into them, lists
    broken references to sprites, clips, atlases and prefabs, and
    previews each asset: an image and its clips playing, a font's glyphs,
    a sound or music played, a prefab's fields, a data file's values and
    an LDtk project's levels. It builds and launches the project's demo
    build, shows its log, findings and metrics live, sends it which
    checks to run, and saves each run as a session to reopen; this is not
    yet run by hand on Windows and macOS (M12.9).
- **On Windows and macOS,** everything builds and passes the tests. Windows
  draws, through OpenGL 3.3, plays sound, through WASAPI, and reads Xbox
  pads and pads that act as one, through XInput (roadmap task M8.2); on
  macOS the window stays empty until its OpenGL context lands (M2.7).
  Windows's crash dumps, of crashes that no panic reports, and reading
  Windows's reports and dumps with `cargo xtask symbolicate`, are written
  but not yet run on Windows (M11.4).
- **Audio:** on Linux the game plays its sound through ALSA: a mixer of
  voices on four buses, with QOA music streamed as it plays; sounds that
  play at entities, panned and faded by where they are from the listener;
  and music that crossfades as the listener goes from one area to another.
  While the game is paused, its effects and ambience wait where they are,
  and the music and the interface's sounds play on.
  The cook turns WAVs into the game's sound files and QOA, resampled to
  48 kHz, which the asset server loads. On Windows the same sound plays
  through WASAPI (roadmap M6.4); macOS has no audio output yet (M6.5), so
  there the game is silent.
- **Settings:** `settings.jsonc` in the game's settings folder keeps the
  display, the buses' volumes, the UI scale and language, the pads'
  deadzones, the bindings, and the log's levels from one run to the next.
  Each setting the file gets wrong falls back to its default alone, and
  what the file holds that the engine does not know is kept (roadmap task
  M9.3).
- **Not built yet:** gamepads on macOS (roadmap task M8.3), the Metal
  backend (M10), and the rest of the studio: levels and tickets (M12.6
  and M12.11).

## Build and run

You need [rustup](https://rustup.rs). `rust-toolchain.toml` pins the
toolchain, and rustup installs it the first time you run `cargo` here. Each
system also needs:

| System | You need |
| :- | :- |
| Linux | An X11 session (or Wayland with XWayland) and OpenGL 3.3. The engine loads `libX11`, `libEGL` and OpenGL at run time, and ALSA's `libasound` for sound (without it the game runs silent), so no development packages are needed. |
| Windows | The MSVC build tools and the Windows SDK. |
| macOS | The Xcode command-line tools. |

```bash
git clone https://github.com/jabbott-iii/Nadir.git
cd Nadir
cargo xtask cook
cargo run -p sandbox
```

`cargo xtask cook` cooks `assets/` into `target/cooked/`, which the sandbox
draws from. Run it again after you change the assets.

In the sandbox, WASD, the arrow keys, or a gamepad's left stick walk (a
pad works on Linux and Windows, for now). On Linux you hear your steps,
a pond, and the music change as you walk from the north of the field into
its south. Close the window to quit.

Other ways to run it:

| Command | What it runs |
| :- | :- |
| `cargo run -p sandbox -- --scene stress-sprites` | 10,000 people walking about in view |
| `cargo run -p sandbox -- --scene stress-entities` | 5,000 people jostling in a maze of walls |
| `cargo dev` | A development build: placeholders for missing assets, allocation counts in the log, and hot reload of what `cargo xtask cook --watch` cooks |

## Use it in a game

Add the `nadir_engine` crate (see [Releases](#releases)); code names it `nadir`. A
game needs only this crate:

```rust
use nadir::prelude::*;

fn main() -> Result<(), nadir::Error> {
    App::new(Config::default())
        .add_fixed_system(FixedStage::Gameplay, "hello", |_, tick| {
            if tick.index == 0 {
                nadir::log::info!("the first tick");
            }
        })
        .run()
}
```

For a fuller example, see the sandbox's
[`main.rs`](https://github.com/jabbott-iii/Nadir/blob/main/games/sandbox/src/main.rs).
It has:

- a tile map;
- a walking character that collides;
- a camera that follows them;
- sprites cooked from an Aseprite export;
- footsteps, a pond, and music that crossfades between two areas, from
  sounds that `games/sandbox/make_sounds.py` makes;
- three guards who walk their rounds and chase the character when they see
  them, and a pack that hunts them down a flow field.

## Repository layout

| Path | Contents |
| :- | :- |
| `crates/` | The engine, one crate per subsystem. `crates/engine` is the facade a game uses. |
| `tools/cook` | `nadir-cook`, the offline asset pipeline |
| `games/sandbox` | The game that drives the engine's requirements |
| `games/fleet` | The second game, of ships in space, and its source assets in `games/fleet/assets/` |
| `assets/` | The sandbox's source assets, which the cook reads |
| `xtask/` | `cargo xtask`: the CI checks, golden images, fuzzing, cooking, packaging and the site |
| `bench/` | The benchmark harness, and the audio soak |
| `fuzz/` | The fuzzer's seed corpora |
| `tests/golden/` | The renderer's golden reference images |
| `site/` | The site's templates, styles and script: its home page, Features, Demos and Plans, Instructions and Architecture |
| `docs/` | The design |
| `diagrams/` | Diagrams of the architecture, the game loop and the main types |

## Documentation

| Document | Contents |
| :- | :- |
| [`docs/00-overview.md`](https://github.com/jabbott-iii/Nadir/blob/main/docs/00-overview.md) | Goals, non-goals and performance budgets |
| [`docs/01-architecture.md`](https://github.com/jabbott-iii/Nadir/blob/main/docs/01-architecture.md) | The crates and their dependency matrix, the main loop, threading |
| [`docs/subsystems/`](https://github.com/jabbott-iii/Nadir/tree/main/docs/subsystems) | One spec per subsystem |
| [`docs/roadmap.md`](https://github.com/jabbott-iii/Nadir/blob/main/docs/roadmap.md) | Milestones, with each task's acceptance criteria |
| [`docs/decisions.md`](https://github.com/jabbott-iii/Nadir/blob/main/docs/decisions.md) | Architecture decision records: why things are the way they are |
| [`docs/05-release.md`](https://github.com/jabbott-iii/Nadir/blob/main/docs/05-release.md) | Build profiles, releases and packaging |
| [`diagrams/`](https://github.com/jabbott-iii/Nadir/tree/main/diagrams) | C4 views of the system, its programs and its crates, the game loop's sequence, and class diagrams of the main types |

## Contributing

Open an issue before you open a pull request.
[`CONTRIBUTING.md`](https://github.com/jabbott-iii/Nadir/blob/main/CONTRIBUTING.md)
covers the setup, the rules and the checks. `cargo xtask ci` runs the same
checks as the pull request gate in CI.

Coding agents follow
[`AGENTS.md`](https://github.com/jabbott-iii/Nadir/blob/main/AGENTS.md).

Report vulnerabilities privately, as
[`SECURITY.md`](https://github.com/jabbott-iii/Nadir/blob/main/SECURITY.md)
describes.

## License

Apache License 2.0: see
[`LICENSE`](https://github.com/jabbott-iii/Nadir/blob/main/LICENSE) and
[`NOTICE`](https://github.com/jabbott-iii/Nadir/blob/main/NOTICE).

## Releases

A tag `v<version>` publishes a release (`docs/05-release.md`, "Engine
releases"; ADR-0036). Each one has:

- **Programs** on the
  [GitHub release](https://github.com/jabbott-iii/Nadir/releases/latest),
  for Linux, Windows and macOS on x86_64 and arm64: `nadir-cook`, the asset
  pipeline, and the sandbox game, which draws and plays sound on Linux and
  Windows so far (an empty, silent window on macOS until roadmap tasks
  M2.7 and M6.5).
  They are not signed yet.
- **apt** packages `nadir-cook` and `nadir-sandbox`, for amd64 and arm64:

  ```bash
  curl -fsSL https://github.com/jabbott-iii/Nadir/releases/latest/download/nadir-archive-keyring.gpg \
    | sudo tee /usr/share/keyrings/nadir-archive-keyring.gpg > /dev/null
  echo "deb [signed-by=/usr/share/keyrings/nadir-archive-keyring.gpg] https://github.com/jabbott-iii/Nadir/releases/latest/download ./" \
    | sudo tee /etc/apt/sources.list.d/nadir.list
  sudo apt update && sudo apt install nadir-cook nadir-sandbox
  ```

- **A container image** of the cook, `ghcr.io/jabbott-iii/nadir-cook`, for
  `linux/amd64` and `linux/arm64`:

  ```bash
  docker run --rm --user "$(id -u):$(id -g)" --volume "$PWD:/work" \
    ghcr.io/jabbott-iii/nadir-cook assets cooked
  ```

- **Crates** on crates.io. The engine is `nadir_engine`, since `nadir` was
  taken, and code names it `nadir`:

  ```toml
  [dependencies]
  nadir_engine = "0.5"
  ```

  ```rust
  use nadir::prelude::*;
  ```

  The cook installs with `cargo install nadir-cook`.
