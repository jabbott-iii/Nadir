# Subsystem: `nadir-studio`

The studio is a desktop tool for making a game with Nadir: a window that
will manage a project's assets, edit its LDtk levels, run the game as a
demo with diagnostics, and file bug tickets (ADR-0070, the studio as a
development GUI). It is built from Nadir's own crates, in the look and
layout of Cargobay, the user's own integrated development environment
(IDE), with none of Cargobay's code (ADR-0097). It draws nadir-debug's
immediate-mode UI itself, in a release build, so a shipped game still has
no nadir-debug (ADR-0108). Today it is its shell (M12.1), and it opens a
project, runs the project's cook as a process of its own, reads the
cook's report (M12.8), lists the project's assets by kind, imports files
into them, and lists broken references (M12.9; ADR-0109, the asset list
comes from the cook's report). Previews of the assets come in M12.2, and
the other pages from M12.3.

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
| Open project | Command+O |
| Import a file | Command+I |
| Restart the cook | Command+R |
| Toggle side panel | Command+B |
| Toggle bottom panel | Command+J |
| Quit | Command+Q |

Command+Shift+P or F1 opens the palette, and closes it. While it is open,
the other shortcuts do nothing. Showing a page shows the side panel.

## The project

Built in M12.9. A project is a folder with an `assets` folder in it: the
game's source assets. The studio cooks them into the project's
`target/cooked/`, and the cook packs that into
`target/cooked/game.kpak`, the layout `cargo xtask cook` gives the
workspace, so `--project .` in the workspace opens the sandbox.

**The folder browser.** Linux has no file dialog without a third-party
library, so the studio browses folders itself, in the main area:
Command+O opens it to pick a project, from the folder of the one open,
and Command+I to pick a file to import.

- It lists a folder's folders, then its files when picking a file, by
  name without regard to case. It leaves out names that start with `.`,
  as the cook does, and lists at most 2,000 of a folder's first 100,000
  entries, saying how many more there are. A link to a folder is a
  folder.
- A folder with an `assets` folder is marked "project"; a click on a
  folder goes into it, and **Up** to its parent. A folder typed into the
  field, then Enter, goes there; a path that is not absolute is taken
  from the folder shown, and `.` and `..` are taken out of it.
- **Open this folder** opens a folder with an `assets` folder as the
  project. Opening one keeps it as the last project and shows the
  Assets page.

## The cook

The studio runs `nadir-cook --watch --report <project>/assets
<project>/target/cooked` as a process of its own (ADR-0070, the studio
runs the engine's tools as processes): the cook cooks the project, then
again on each change, and writes its report on its standard output
(`docs/subsystems/assets-and-codecs.md`, "The cook's report"). The
studio does not link the cook, so the cook's rules stay in one place
(ADR-0109).

- **The program.** `nadir-cook` beside the studio's program, as a
  release lays them out; or else the workspace's release build in
  `target/release/`, which `cargo xtask cook` makes; or else
  `nadir-cook` on the `PATH`. Its standard error is the studio's.
- **Reading the report.** A thread reads it a line at a time, each line
  within the format's bound of 16 MiB and its line break; a longer line
  is refused and passed over to its end. It sends each line's record, or
  why it was refused, over a channel of at most 1,024 events, so a cook
  that writes faster than the studio reads waits for it. Each frame, the
  studio takes in at most 4,096 of them.
- **What it keeps.** The run under way, and the last run that ended: its
  jobs, the files not cooked and its warnings, at most 100,000 of each,
  and its failure. A line that is not the first and cannot be read, or a
  record out of its place (a second version line, a run inside a run, a
  record outside a run, a second failure), is passed over and noted: the
  first 100 notes are kept, and the rest counted.
- **A report it cannot read.** A first line that is not the report's
  version line, or one of a newer version than the studio reads, stops
  the cook, and the Cook tab says why: for a newer version, to use a
  studio and a cook of one release.
- **When it stops.** The studio stops the cook, and joins its thread,
  when another project opens, when the cook is restarted (Command+R),
  and when the studio quits. Stopping kills the process. A cook that ends
  by itself is stopped too, and the Cook tab says how it ended.

The status bar's cook dot and its words:

| State | Dot | Words |
| :- | :- | :- |
| No project open | Muted | cook idle |
| A project with no `assets` folder | Muted | cook idle: no assets folder |
| The cook cannot be started | Red | cook not started |
| The cook has not finished its first run, or is cooking | Amber | cook running |
| The report cannot be read | Red | cook report unreadable |
| The cook stopped | Red | cook stopped |
| The last run failed | Red | cook failed |
| A job is stale | Amber | cook stale |
| Every job is up to date | Green | cook up to date |

The Cook tab shows the package's size; then the last run: how many of
its jobs were cooked, up to date, stale and failed; the file it failed
on, then the message on a line of its own; each job's name, kind and
state; its warnings; and the lines passed over. The side panel, with no
assets listed, says why in a few words: no `assets` folder, a cook that
has not run, or a cook still listing them. The studio's text does not
wrap, so a line wider than its panel is cut at the edge.

## The asset list

When a run ends, the Assets page lists the project's assets from it, by
kind: each input of each job, by its role, and the files the cook did
not cook (ADR-0109). A run that failed before it listed any jobs leaves
the list of the last run that did.

| Kind | Inputs of the role |
| :- | :- |
| Sprites | `image` (a PNG made into a sprite, or a tile set no level draws), `export` (an Aseprite export's JSON) |
| Tile sets | `tileset` (a PNG that an LDtk project's levels draw tiles from) |
| Sounds | `sound` |
| Music | `music` |
| Fonts | `font` |
| Prefabs | `prefab` |
| Data files | `data` |
| LDtk projects | `project` |
| Not cooked | The files the run skipped, each with why as its tooltip |

A file listed by two jobs is listed once, in the worst of their states:
failed in red, stale in amber, the rest in the secondary text color.
Aseprite sheets, font pages, sidecars, group files and LDtk level files
are parts of other assets, so they are not listed.

## Importing a file

Command+I, with a project open, picks a file in the folder browser, from
where the last one came from or from the project's root. A form then
asks where below `assets/` it goes, its name in the last folder imported
into by default, and shows the asset path it gives, or why it cannot be
put there:

- the place must be an asset path (`nadir_assets::AssetPath`): its ASCII
  letters are lowercased, its parts are separated by `/`, and none is
  empty, `.` or `..`;
- no part may start with `.`, which the cook leaves out;
- no file or folder there may have the same name in another case, by
  the cook's way of comparing names (each character uppercased, then
  lowercased), and none may be there under the name itself;
- each folder on the way must be a folder, not a file or a link.

The file must be a file of at most 512 MiB. It is copied to a hidden
file beside where it goes, which the cook leaves out, then renamed into
place, so the cook never reads half of it; a copy that fails leaves
nothing behind. The cook then sees the new file and cooks it, into its
folder's atlas for an image.

## Broken references

When a run ends, the studio reads the cooked files and lists, in the
Problems tab, each reference in the engine's own fields to an asset
that is not cooked (ADR-0109; a game's own components are not checked):

- a prefab's `Sprite`: its `atlas`, an atlas file, by its asset path
  lowercased, and its `sprite`, a sprite of that atlas;
- a prefab's `Animator`: its `clip`, `<sprite>/<clip>` as the engine's
  `Clips` name it, a clip of a sprite of a cooked atlas;
- a level's entity: the prefab it names, a file of `data/prefabs/`.

The prefabs are the files of `data/prefabs/`, the atlases those of
`atlas/` but fonts, and the levels those of `levels/`, each read as the
game reads it, within nadir-codec's default limits; a file that cannot
be read is listed too. A field of the wrong type is left to the game's
loading, which says what is wrong with it. A level's overrides are not
checked.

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
- At most one cook runs, on the project open, and none runs after the
  studio quits; a cook's output, however long or malformed, never stops
  the studio.
- An import never writes over a file, never leaves half a file where the
  cook reads, and never makes two names that differ only by case.

## Tests

- `shell.rs`: the layout at 800 by 480, exactly; hidden panels; each
  panel's limits and one past them; no overlap, no pane off the screen
  and every edge whole, over a sweep of window sizes (0, negative, not a
  number, and infinite among them); the shortcuts, Shift making another
  chord; the palette's shortcuts, the others idle while it is open, and a
  command run from it; a page's icon; a splitter dragged; the window's
  size in logical pixels; the file written at once for a panel and after
  a resize holds, and not tried again after a failed write; a project
  picked in the browser opened on its assets; a file imported through the
  form, the next import's defaults, and a name taken; importing with no
  project; restarting the cook; the side panel, the Cook tab and the
  Problems tab drawn from a failed run's report.
- `cook/tests.rs`: each line of the report read as its record; a line
  not UTF-8 or not a record refused; the longest line read and a longer
  one passed over to its end; an output that fails; the reader stopping
  when the studio stops listening, and waiting on a full channel; the
  status dot for each state; and the real cook, built by
  `cargo xtask cook`, on a project of its own: its first run, an imported
  PNG cooked into the atlas, a data file that fails the run with its file
  and message, the run once it is fixed, a restart, and its stop.
- `report.rs`: a whole run; the first line refused or of a newer version;
  each record out of its place noted; the notes kept and counted past
  their limit.
- `catalog.rs`: assets by kind from a run's jobs and the files not cooked;
  a file in two jobs in the worse state.
- `import.rs`: the asset path given, lowercased; each refusal: no assets,
  not a path, a hidden part, a name taken in another case (Greek letters
  among them), a file there, a file on the way, a source not a file or
  too long; no hidden file left.
- `references/tests.rs`: each kind of broken reference, over cooked files
  written by hand; files that cannot be read; fields of the wrong type
  left alone; fonts and other files of the atlas folder not read as
  atlases; and no broken reference in the sandbox's cooked files.
- `browser.rs`: a folder's entries, folders first, without hidden names,
  projects marked; a folder that cannot be read; paths tidied.
- `project.rs`: the project's folders.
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
