# Subsystem: `nadir-studio`

The studio is a desktop tool for making a game with Nadir: a window that
will manage a project's assets, edit its LDtk levels, run the game as a
demo with diagnostics, and file bug tickets (ADR-0070, the studio as a
development GUI). It is built from Nadir's own crates, in the look and
layout of Cargobay, the user's own integrated development environment
(IDE), with none of Cargobay's code (ADR-0097). It draws nadir-debug's
immediate-mode UI itself, in a release build, so a shipped game still has
no nadir-debug (ADR-0108). Today it is its shell (M12.1); its pages fill in
from M12.9, which runs the cook as a process and reads its report
(M12.8, ADR-0109).

## Why the studio drives the debug UI itself

The facade draws nadir-debug's UI only with its `dev` feature, which a
shipped game leaves out, and `cargo xtask release-no-dev` checks that. The
studio needs the same UI in a release build. Rather than give the facade a
second feature to keep out of games, the studio depends on nadir-debug
directly and runs the UI from a frame system of its own: the facade gives
every build the frame's window events (`UiEvents`) and the window's scale
factor (`ScaleFactor`), and the studio does the rest. The cost is a little
code the studio repeats from the facade's debug UI: feeding the events and
loading the fonts.

## The crate

`tools/studio`, package `nadir-studio`, in layer 6 beside the cook. It
depends on the facade, nadir-debug, nadir-codec and nadir-core
(`docs/01-architecture.md`). It is a library and the program
`nadir-studio`, which runs it:

```rust
pub struct Options { pub project: Option<PathBuf> }   // non_exhaustive
impl Options { pub fn parse(args: Args) -> Result<Self, StudioError>; }
pub fn run(options: Options) -> Result<(), StudioError>;
pub enum StudioError { Arguments(CoreError), UnexpectedArgument(String),
                       Project { path, source }, NotAFolder(PathBuf),
                       Asset { path, source }, NoWhite, Engine(nadir::Error) }  // non_exhaustive
```

- `nadir-studio [--project PATH]` opens the project's folder, made
  absolute. Without `--project`, it opens the project it had open last,
  if that folder is still there. An error goes to standard error, and the
  program ends with a failure code.
- Its folders for settings, data and logs are Nadir's, "Nadir Studio"
  (`nadir::user_dirs`); the facade writes its log there, as a game's.
- Its assets are `assets` beside the program, as a release will lay them
  out, or else the workspace's `target/cooked-studio`, which
  `cargo xtask cook` makes from `tools/studio/assets`.

## The shell

Cargobay's layout, in UI units, at the window's scale factor (or the UI
scale in the settings file) output pixels a unit:

| Part | Place |
| :- | :- |
| Title strip | The top 40, with the studio's name, the project's, and a 1-unit accent rule over its wash |
| Activity bar | 48 wide down the left, an outline icon a page (Assets, Levels, Demo, Tickets, Settings), each with its name as a tooltip, the page shown in the accent beside a bar |
| Side panel | 22% of the width, at least 160 and leaving the main area 240, beside an 8-unit splitter; the page's title, the project's path and what the page lists |
| Main area | The rest; with nothing open, a hint of what opens the palette |
| Bottom panel | 30% of the height under the title strip, at least 80 and leaving the main area 120, under an 8-unit splitter; tabs Log, Cook and Problems |
| Status bar | The bottom 24: the cook's and the demo's state by status dots, and the project's path in mono at its right |

- A splitter dragged resizes its panel within those limits, for the run.
- A click on a page's icon shows it; on the page shown, it hides or shows
  the side panel.
- A press in a pane that no widget takes focuses it; the focused pane has
  bracket corners in the accent.
- Every edge is on a whole unit, so the 1-unit lines stay sharp.

### Commands

The command palette lists them, and each has a shortcut. Command is
Control, or Super, which macOS calls Command.

| Command | Shortcut |
| :- | :- |
| Show Assets, Levels, Demo, Tickets, Settings | Command+1 to Command+5 |
| Toggle side panel | Command+B |
| Toggle bottom panel | Command+J |
| Quit | Command+Q |

Command+Shift+P or F1 opens the palette, and closes it. While it is open,
the other shortcuts do nothing. Showing a page shows the side panel.

## The theme

Cargobay's theme, `cargobay-dark`, as nadir-debug's tokens
(`docs/subsystems/debug-tools.md`, "As built (M12.1)"): background
`#0b0c0d`, raised surfaces `#121517`, panels `#0f1113`, the popup
`#14181a`, the status bar `#191e20`, text `#eef2f3`, `#b3bdc1` and
`#7d898e`, the accent teal `#5ccbcb` (lit `#8fe5e5`), lines white at 8%
and 16%, a row picked in teal at 35%, the shade black at 40%, and the
states green `#3ddc97`, amber `#f2c200` and red `#ff8a80`. Labels are in
capitals, bracket corners are 12 units, section rules 3 and the focus ring
2.

Cargobay draws its panels translucent over jabbott.dev's backdrop; the
studio has no backdrop yet, so its panels and status bar are the solid
colors those make over the background.

### The fonts

Saira and JetBrains Mono, baked to bitmap fonts in BMFont's text format by
`tools/studio/make_fonts.py`, which a person runs with the system's
FreeType; the files it writes are committed, and no build runs it.

| Style | Font | Size | Letter spacing | Line |
| :- | :- | :- | :- | :- |
| Body | Saira Regular | 13 | 0 | 20 |
| Label | Saira SemiBold | 12 | 1 | 18 |
| Eyebrow | Saira SemiBold | 11 | 3 | 17 |
| Mono | JetBrains Mono Regular | 12 | 0 | 18 |

The TrueType files (Saira 1.101, JetBrains Mono 2.304) are in
`tools/studio/fonts/`, and the baked files in `tools/studio/assets/fonts/`,
each with its SIL Open Font License 1.1 text beside it. The cook packs the
glyphs and a white image, which the UI's boxes are drawn of, into one
atlas, and warns that it does not cook the license texts. M12.7 puts them
in the release's notices.

## What lasts across runs

`studio.json`, in the studio's settings folder: the window's size in
logical pixels, the panels shown and the last project.

```json
{
  "version": 1,
  "window": [1280, 800],
  "side_panel": true,
  "bottom_panel": true,
  "project": "/home/me/games/field"
}
```

- It is read with nadir-codec's JSON parser, which takes JSONC too. A
  value that is missing keeps its default; one of the wrong type or out
  of range (a side from 640 by 400 to 16,384) keeps its default with a
  warning. A file that is not JSON, not an object or has no version is
  the defaults, with a warning.
- A file of a newer version is read as the defaults and never written
  over.
- It is written whole, to a temporary file beside it renamed over it: at
  once when a panel is shown or hidden or the project changes, and when
  the window's size has held for half a second. A write that fails is
  logged, and the studio writes no more in that run.
- The window's position is not kept (the user's choice, ADR-0108); the
  roadmap's backlog holds it.

## Invariants

- A game built without `dev` has no nadir-debug in its tree
  (`cargo xtask release-no-dev`).
- The studio depends on no crate outside the workspace and on none of
  Cargobay's (`cargo xtask deps`, `cargo xtask layers`).
- The default theme leaves every golden image of the engine as it was.
- The shell's panes never overlap, and each keeps its least size where
  the window allows it.
- A file written reads back the same, and a file not the studio's never
  stops it.

## Tests

- `shell.rs`: the layout at 800 by 480, exactly; hidden panels; each
  panel's limits and one past them; no overlap, no pane off the screen
  and every edge whole, over a sweep of window sizes (0, negative, not a
  number, and infinite among them); the shortcuts, Shift making another
  chord; the palette's shortcuts, the others idle while it is open, and a
  command run from it; a page's icon; a splitter dragged; the window's
  size in logical pixels; the file written at once for a panel and after
  a resize holds, and not tried again after a failed write.
- `saved.rs`: a file written reads back the same; missing values keep
  their defaults; each wrong value warns, at each side's limits and one
  past them; a newer file is kept; files that are not the studio's are
  refused; a file is written whole, with no temporary file left.
- `lib.rs`: the command line, a project made absolute, refused when it
  is a file or not there; the window opens at the size kept.
- `theme.rs`: the theme's values, and a font for each text style.
- `golden.rs`: `studio_shell` and `studio_palette`, 800 by 480, drawn
  offscreen on llvmpipe and compared by `cargo xtask golden` with
  `tests/golden/`, after checking a pixel of each part.
