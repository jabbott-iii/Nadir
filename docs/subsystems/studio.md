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
cook's report (M12.2), lists the project's assets by kind, imports files
into them, and lists broken references (M12.3; ADR-0109, the asset list
comes from the cook's report). It previews each asset (M12.4; ADR-0110,
the studio reads a project's cooked files through an asset server of its
own), and edits an LDtk project's levels on its Levels page (M12.6;
ADR-0111, the studio edits only what LDtk's definitions declare). Its
Demo page builds and launches the project's demo, shows its records live
in the Log tab, sends it settings, and keeps each run as a session
(M12.9; ADR-0114, the studio builds the package marked as the demo and
points it at the project's cooked files). The Tickets page comes from
M12.11.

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
  `cargo xtask cook` makes from `tools/studio/assets`. It reads them
  through an asset server of its own, which reads the open project's
  cooked files too ("Previews").

## The shell

Cargobay's layout, in UI units, at the window's scale factor (or the UI
scale in the settings file) output pixels a unit:

| Part | Place |
| :- | :- |
| Title strip | The top 40, with the studio's name, the project's, and a 1-unit accent rule over its wash |
| Activity bar | 48 wide down the left, an outline icon a page (Assets, Levels, Demo, Tickets, Settings), each with its name as a tooltip, the page shown in the accent beside a bar |
| Side panel | 22% of the width, at least 160 and leaving the main area 240, beside an 8-unit splitter; the page's title, the project's path and what the page lists |
| Main area | The rest; with nothing open, a hint of what opens the palette |
| Bottom panel | 30% of the height under the title strip, at least 80 and leaving the main area 120, under an 8-unit splitter; tabs Log (the demo's session), Cook and Problems |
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
| Launch the demo | F5 |
| Stop the demo | Command+F5 |
| Save the level | Command+S |
| Undo the edit | Command+Z |
| Redo the edit | Command+Shift+Z |
| Delete the entity | Delete |
| Toggle side panel | Command+B |
| Toggle bottom panel | Command+J |
| Quit | Command+Q |

Command+Shift+P or F1 opens the palette, and closes it. While it is open,
the other shortcuts do nothing. Showing a page shows the side panel. The
level's four act only on the Levels page with a level open, and undo,
redo and Delete not while a text field has the keyboard, which takes
them itself.

## The project

Built in M12.3. A project is a folder with an `assets` folder in it: the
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

## Previews

Built in M12.4 (ADR-0110). A click on an asset in the list shows its
preview in the main area, and marks its row in the teal of a row picked.
The preview stays until another view takes the main area (the folder
browser, the import form or a notice), another asset is clicked, or
another project opens. Each view, and each asset's preview, opens at the
top of the main area.

| Kind | Preview |
| :- | :- |
| Sprites | Its size, frames, atlas file and pivot; its frame at the largest whole zoom that fits, up to 16, with a cross at its pivot; its clips as tabs, the one picked playing, looped or once, with the frame shown and the clip's length |
| Tile sets | The same, the whole image under a grid of its tiles, with its tile size and how many tiles across and down |
| Fonts | Its face, size (in BMFont's sense: a negative size is the glyphs' height, said in words), line height and base; four lines of sample text in its glyphs, in the text color, at a whole zoom of up to 4 that brings its line to about the body text's |
| Sounds | Its length, channels and rate; its waveform, the loudest sample of each of 256 columns; **Play** and **Stop** on the effects bus |
| Music | Its length, channels and rate; **Play** and **Stop** on the music bus, looped |
| Prefabs | The prefab it extends, if any; each component, the engine's or the game's, with its fields (below) |
| Data files | A line for each value, below the object or array that holds it, at most 2,000 lines, then how many more |
| LDtk projects | Each level's size; each layer's identifier, kind and tiles, cells or entities; how many entities of each identifier |
| Not cooked | Why the cook left it out |

**Where the files come from.** The previews read what the cook wrote, as
a game reads it. Both the studio and a project have files such as
`atlas/fonts.kbj`, so the studio replaces the app's asset server with one
whose source reads its own files (its pack, or else its loose files) and
the open project's cooked folder below a hidden first folder, `.project/`:
`.project/atlas/sprites.kbj` is the project's `atlas/sprites.kbj`. No
project's file can be named that way by the cook, which leaves out names
that start with `.`. An asset that is not there loads as nothing, not as
the placeholder, and the preview says why. The facade is unchanged.

- Textures, sounds and music load in the server's transient scope, which
  the studio unloads when the preview changes, when another project
  opens, and when the studio quits. A sprite loads its atlas at once,
  and only the pages its frames are on; a font, its atlas sprite's
  pages.
- Prefabs and data files are read from their cooked files directly, and
  an LDtk project from its source file, within nadir-codec's default
  limits. A level kept in a file of its own is read from beside the
  project's file, only from below its folder: a path with `..`, a root or
  a drive is refused, and named as the level's error.
- The file a preview reads is named by the job the asset list keeps for
  it: the atlas job that packs a sprite, tile set or font (its
  `.kbj`), or the job that reads the asset in its own role (a sound's
  `.kpcm`, music's `.qoa`, a prefab's or data file's `.kbj`). A font's
  file is `atlas/<path without extension>.font.kbj`.
- When a run of the cook ends, the preview opens again on its output,
  from the run's list, scrolled where it was; an asset the list no
  longer has closes it.
- A sound or music playing stops, with a fade of 50 ms, when the preview
  changes or the studio quits.

**A prefab's fields.** For each component of a type the facade registers
(the engine's, which the studio knows; a game's own types are not
registered in the studio), the studio makes the type's default from no
fields through reflection:

- a struct lists each field with its type and its value: the file's, or
  the default's, marked "(default)" in the muted color; a member the file
  gives that the type lacks is marked "(not a field)" in red; a field's
  doc comment is its row's tooltip;
- another kind, or a type reflected by hand as a whole value (the
  engine's `Sprite`, `Animator` and `Collider`, ADR-0038), lists the
  file's members, or its whole value; an enum lists its variants;
- either is then made from the file's value, as a check: a value of the
  wrong shape says why, and a value that needs what only a running game
  has (the atlas it loads, the clips, the collision layers' names, a
  save's entity ids) says how far it was checked and what the game reads
  the rest with;
- a game's own component lists the file's members as they are.

A value is shown as compact JSON, cut to 160 characters. The Problems
tab still lists a prefab's broken references ("Broken references").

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

## Editing levels

Built in M12.6 (ADR-0111). The Levels page's side panel lists each LDtk
project of the last run's asset list, by its path, with its levels below
it; a project that cannot be read says why. A click on a level opens it
in the level editor, which takes the main area: a canvas that draws the
level, and an inspector 330 units wide at its right, which leaves the
canvas at least 120. Another view in the main area (the folder browser,
the import form) hides the editor, which stays open behind it, edits and
all.

**What it reads.** The editor reads the LDtk project's file, and a level
kept in a file of its own, from the project's `assets` folder, as the
previews do: within nadir-codec's default limits, and a level file only
from below the project's folder. It keeps the text of each file as it
read it, and the level as nadir-codec's LDtk reader reads it. Through the
studio's asset server, in its level scope, it loads each tile set's image
from the atlas the cook packed it into, and it reads the cooked prefab
that each entity definition spawns (`data/prefabs/<identifier in
snake_case>.kbj`) and the prefabs it extends. It loads them again when a
run of the cook ends, and lets them go when the level closes.

**Layers.** The inspector lists the level's layers, each with a box that
shows or hides it on the canvas (a layer LDtk hides starts hidden), its
kind, and, for one the studio does not edit, why. A click picks the layer
the tools act on.

| Layer | What the studio edits | Tools |
| :- | :- | :- |
| Tiles | Its tiles, placed by hand | Paint, Erase, Fill, Pick, Pan |
| IntGrid | Its cells' values | Paint, Erase, Fill, Pick, Pan |
| Entities | Its entities and their fields | Select, Place, Pan |
| A layer of tiles that LDtk's rules made, an auto-layer | Nothing: LDtk edits it | Pan |

An IntGrid whose definition has rules, or that an auto-layer reads, but
whose rules made no tiles yet, shows as editable, and the writer refuses
its edits, saying so.

**The canvas.** The level opens at the largest of the zooms 25%, 50%,
100%, 200%, 300%, 400%, 600% and 800% that fits the canvas, centered on a
whole pixel. The wheel steps through them, keeping the place under the
pointer where it is; **In**, **Out** and **Fit** in the inspector do the
same about the middle. Pan drags the view. It draws the level's
background, its layers from the bottom up (tiles from their atlas, cut
to each tile, flipped as LDtk flips them, at the layer's opacity; an
IntGrid's cells washed in a color a value; entities as boxes about their
pivots, washed and outlined in a color a definition), the level's
outline, the grid of the layer picked once a cell is 8 units or more (if
the studio edits its tiles or cells), the cell under the pointer, and
the entity picked in the accent's brackets. The inspector says where the pointer is, in pixels and cells.

**Tiles and cells.** Paint sets each cell the pointer crosses, with no
gap however fast it moves, to the tile or value picked; Erase clears it.
Fill sets the cells joined to the one pressed that hold what it holds.
Pick takes the tile or value of the cell pressed and goes back to Paint.
The inspector shows the tile set's image, at the largest whole zoom up
to 4 that fits its width (or smaller, if even 1 does not), to pick a
tile from, or a swatch for each of the IntGrid's values.
A tile painted takes the place of every tile in its cell, unflipped and
opaque.

**Entities.** Place puts an entity of the definition picked in the
inspector where the pointer presses: snapped to the grid, its pivot where
LDtk snaps it, unless **Snap to the grid** is off. It gets a new iid, a
version 4 UUID, and is picked. Select picks the entity under the pointer
and drags it, by whole cells when snapped, by whole pixels when not;
Delete, or **Delete the entity**, deletes the entity picked. The
inspector shows the entity picked: its identifier, iid, place and cell,
the prefab it spawns, then each field its definition declares (ADR-0111):

- a whole number, a number, text, a file path or an enum value is edited
  as text, applied when Enter is pressed or the field loses the keyboard;
  text that does not read as the field's type says why and is not
  applied;
- a yes-or-no value is a checkbox;
- any other kind (arrays, colors, points, entity references, tiles) shows
  its value, edited in LDtk;
- under each, the value the prefab gives it: the cook reads a field named
  `Component__member` (or `Component__member__member`) as an override of
  the prefab's component (`docs/subsystems/assets-and-codecs.md`, "LDtk
  levels"), so the studio shows that member's value, the last of the
  prefab's chain to give it, or the type's default; a name not of that
  shape is marked, as the cook refuses it.

An entity whose definition declares no fields says that it spawns as its
prefab is.

**A level's size.** Width and height in pixels, then **Resize** or Enter.
The writer refuses to resize a level with an auto-layer, which LDtk
would have to run its rules on again.

**Undo and redo.** Each edit keeps the level as it was before it, for
undo, up to the last 100 edits; redo steps back through what was undone,
until the next edit. A stroke, from a press to its release, is one edit,
and so is a field applied or a resize. Each edit is written once, as a
save would write it but not to disk, before it is kept: an edit the
writer refuses (a quote in a text value, a layer of rules) is taken back,
and the inspector says why. On the sandbox's field (267 KB), on an Intel
Core i7-11800H on Linux, that write takes 0.17 ms in a release build and
0.63 ms in a debug build.

**Saving.** Command+S, or **Save**, writes the level through nadir-codec's
LDtk writer (M12.5), which replaces only the text of what was edited, so
LDtk still opens the files: first the level's own file, if it has one,
then the project's. Each is written to a hidden file beside it,
`.<name>.studio-save`, which the cook leaves out, then renamed over it,
so the cook never reads half of one; a write that fails leaves no hidden
file. Undo and redo stay. The cook the studio runs sees the change and
cooks the level again, and a game run with `dev` (`cargo dev`) reloads
it (M5.17); reloading it into the demo the studio launches is M12.10's
(ADR-0114).

- A save is refused when a file changed on disk since the editor read
  it, as when LDtk saved it meanwhile: **Reload** then reads the files
  again, which loses the edits, undo and redo.
- When a run of the cook ends, an editor with no edits whose files
  changed on disk reads them again; one with edits keeps them, and its
  save is refused until it reloads.

**Leaving a level.** Closing it, opening another level or another
project, or quitting, with edits not saved, first asks, in the
inspector: **Save and go on**, **Discard edits** or **Stay**. A save
that is refused stays. The studio cannot ask when the window is closed
from outside it (its close button or the system), and the edits are
lost then.

## The demo

Built in M12.9, and checked on Linux; launching, the pipes and a crash
still need a check by hand on Windows and macOS. The demo is the
project's game as a release build with the facade's `diagnostics`
feature (ADR-0113), which writes its log, its checks' findings and its
metrics as lines of `nadir_codec::diagnostics` on its standard output,
and takes settings on its standard input. The studio runs it as a
process of its own, as it runs the cook (ADR-0070), so a game that
crashes or hangs never takes the studio with it. ADR-0114 settles how
the studio finds and builds it, and points it at the project's files.

**Finding and building it.**

- A project with a `Cargo.toml` builds the package its manifest marks
  as the demo, as the sandbox's does:

  ```toml
  [package.metadata.nadir]
  demo = true
  ```

  The studio runs `cargo metadata --format-version 1 --no-deps` in the
  project's folder and reads its JSON with nadir-codec. It refuses no
  package marked, several, one with no `diagnostics` feature, and one
  with no program, saying what to change; of a package's several
  programs, it runs the one of the package's name.
- Then it runs `cargo build -p <package> --bin <program> --release
  --features diagnostics --message-format json-render-diagnostics` in
  the project's folder, so the build goes to the project's own `target/`,
  and takes the program's path from Cargo's JSON messages. The Cargo is
  the one that ran the studio (`CARGO`), or else `cargo` on the `PATH`.
  Cargo's standard error shows on the page while it builds, and says why
  a build failed.
- A project with no `Cargo.toml` runs `nadir-demo` beside the studio's
  program, the sandbox's demo build that M12.12 lays out.

**Running it.** The demo runs in the project's folder, with
`NADIR_ASSETS` set to the project's `target/cooked/`, the folder a demo
build's `App::new` reads in place of `Config::assets` (ADR-0114). Three
threads serve its pipes, each over a bounded channel, so a demo that
writes faster than the studio reads waits for it, and the studio never
waits on the demo; each frame takes at most 4,096 of each channel's
items.

- Its standard output holds its records, read a line at a time within
  the format's 64 KiB; a longer line, one not UTF-8 and one that is not a
  record are passed over and noted. So is each line the game itself
  prints, which goes out between two records; a record that follows half
  a line of the game's is lost with it. Its first line must be the
  channel's first line, of a version the studio reads; if not, the studio
  stops the demo and says why, as a newer version means a studio and a
  demo of two releases. `App::run` writes that line, so a game that prints
  before it is stopped too.
- Its standard input takes the settings: the studio's first line, then
  each setting that is not the game's default, then each change as it is
  made. A setting the demo has no room for, after 64 waiting, is counted
  as not sent rather than waited on, and the page says so.
- Of its standard error, where its log goes too, the studio keeps the
  last 200 lines. When the engine writes the line of a panic, `the game
  panicked; its crash report is <path>` (M9.6), the studio reads that
  report, at most 1 MiB, and shows it.
- **Launch**, or F5, stops the demo that runs and launches it again;
  **Stop**, or Command+F5, kills it. Opening another project, and
  quitting, stop it too. A save that the demo has not finished writing is
  lost then, and its slot keeps the one before (ADR-0141: a thread writes the
  saves while the game goes on).

Its status dot says where it is:

| Text | Dot | When |
| :- | :- | :- |
| `demo stopped` | Muted | Not launched yet, or stopped by the studio |
| `demo building` | Busy | Cargo lists the packages or builds the demo |
| `demo running` | Ok | It runs |
| `demo ended` | Muted | It ended by itself, with the code 0 |
| `demo failed` | Error | It could not be found, built or started, or read on, or it ended with another code |
| `demo crashed` | Error | It ended after naming a crash report |
| `demo killed` | Error | The system ended it, as a signal does, with no code |

**The page.** The main area holds **Launch** (**Restart** while it runs)
and **Stop**, where the demo is and why it failed, the crash report, the
settings, what the session holds, graphs of its last 120 seconds of
metrics, and the last lines of standard error. The settings are each
category's checks on or off and the least severe finding sent; the log's
level, the game's own until one is picked; and each check a finding
named, on or off. They are kept from one launch to the next while the
studio runs. The graphs are the frame's and the tick's time, mean and
most, the entities, draw calls, sprites, voices and allocations, each
with its last value. The side panel lists the sessions: this run, then
the project's saved ones, newest first, at most 1,000, leaving out this
run's own file; the one clicked shows in place of this run.

**The Log tab** shows the session's log records and findings, newest
first, through four filters, each named before its control: the least severe level shown; the kind
(every entry, the log's, or one category's findings); an entity, as
`12` (its index), `12v3` (its index and generation) or `#7` (its id in
saves); and text the message, the log's target or the finding's check
holds, in any case of its ASCII letters. It draws only the rows in view.
A session keeps its last 100,000 entries and counts the rest, its last
hour of metrics, and the first 100 lines it passed over.

**Sessions.** Each launch's records are saved as they are read, in
`target/sessions/` of the project, as `YYYY-MM-DD_HH-MM-SS.jsonl`, the
launch's time in UTC, with `-2` and on after it when that second's name
is taken. A session's file is the channel's lines, as the demo wrote
them, up to 64 MiB; past that the page says the rest is not saved.
`target/` is never committed. A saved session reopens through the same
reader, and only a name in that folder with `.jsonl` opens.

A saved level reloading into the running demo is M12.10's (ADR-0114).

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
atlas, and warns that it does not cook the license texts. M12.12 puts them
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
- A preview reads only the studio's own files, the open project's cooked
  folder, and its LDtk projects and their level files below the
  project's folder.
- No sound or music of a preview plays after its view changes or the
  studio quits, and what a preview loaded is let go when it changes.
- The level editor writes only the open level's project file and its
  level file, each whole, through a hidden file renamed over it, and
  never over a file that changed on disk since it read it.
- An edit the LDtk writer refuses is never kept, so a level that was
  edited can always be saved; undoing every edit and saving gives the
  file's bytes back.
- Undo holds at most 100 edits, and no edit not saved is lost without
  being asked about, but by a window closed from outside the studio.
- At most one demo, or one Cargo making it, runs, on the project open,
  and none runs after the studio quits; a demo's output, however long,
  fast or malformed, never stops the studio or makes a frame wait.
- A session's file holds the demo's lines that read as records, in the
  order read, and never more than 64 MiB; a saved session is read only
  from the project's sessions folder.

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
  Problems tab drawn from a failed run's report; an asset clicked in the
  list previewed and its row marked, until another view; a preview
  opened again when a run ends, closed when its asset leaves the list and
  when another project opens; the Levels page's list, a level opened,
  painted with the canvas's pointer, saved with Command+S, and undone
  and redone by their shortcuts, which do nothing on another page;
  closing with edits asking, then staying or discarding; quitting with
  edits, saved and quitting; each wrapped line inside the inspector's
  padding; Delete idle while the level's width field has the keyboard;
  another level or project asking first, a level that cannot be opened
  saying why, and a save refused for a file changed on disk; and, for
  M12.6's acceptance, the sandbox's field, in a copy of its `assets`
  folder cooked by the real cook, opened with its tile set's image and
  prefabs, a tree's prefab and its want of fields shown, a cell of its
  collision grid made solid and saved, and the real cook's next run
  cooking it solid; and, for M12.4's acceptance, every asset of
  a copy of the sandbox's `assets` folder, cooked by the real cook,
  listed by kind and previewed with no error, each preview's pages let go
  when the next opens; then a long preview scrolled down, another shown
  from its top, and the same one opened again by a run left where it
  was scrolled; and a sound played, through the test app's own mixer,
  stopped when another preview takes its place; F5 launching the
  stand-in demo, its log record and finding in the Log tab, newest
  first, the filters' names and the kind filter, the Demo page,
  Command+F5 stopping it, its file listed once, as this run, and, after a
  second launch, the first run's session clicked in the list and shown;
  and **Launch** with no project saying why.
- `demo/tests.rs`, on a stand-in demo of no dependencies, which the
  tests build as the studio builds a project's demo, through
  `cargo metadata` and `cargo build`: its records live, on the project's
  cooked files (`NADIR_ASSETS`), the studio's first line received, the
  runtime category switched off and its findings stopping, a stop, its
  saved session reopened with the records read live, its file not listed
  while it is this run, and listed after the next launch; a demo ending
  with 0 and with 3, read to its end and its file's lines counted; a
  crash's report read; a demo ended by the system; a first line not the
  channel's and one of a newer version, stopped; no project, no program
  and no demo to find, each saying why; another project stopping the
  demo; a real Cargo project built and run, and a build that fails; the
  settings sent at launch; the sessions' names, a second's names taken,
  the list newest first, and names outside the folder refused; a crash
  report at and one past its limit; and the last errors kept.
- `demo/session/tests.rs`: the first line, a newer one and one not the
  channel's; lines passed over, and their notes past the most; the end
  and a file not saved; entries and metrics past the most, the list
  shown kept as the oldest are forgotten; each filter, alone and
  together, and a filter changed while records came; entities typed;
  text in any case.
- `demo/pipes.rs`: a line read without its break, one past the most and
  one passed over to its end; records and refused lines, and the records
  alone saved; a full session's file; the reader stopping when the
  studio stops listening; standard error's lines cut at a character.
- `demo/program.rs`: the package marked, its program, and each refusal;
  Cargo's messages of the program built and the build's end; a project
  built or run from the shipped demo; the shipped demo's place.
- `preview/tests.rs`: a path's stem; a font's size in words; a clip's frame at each edge of its
  frames, looped and once; the zoom that fits, at its limits, for an
  empty image and for sizes that are not numbers; the waveform's columns;
  a value cut by characters; a data file's lines, and those past the
  most counted; the sandbox's person prefab through the engine's types,
  a struct's fields from the file or the default with their docs, values
  that do not fit, and a game's components; the sandbox's level, levels
  in files of their own, a level file missing, outside the project's
  folder (by `..` or a root), and projects that cannot be read; and each
  kind's preview of the sandbox's cooked files: a sprite's page and its
  clips playing, a tile set's grid, a font's glyphs, a sound's waveform,
  music, a prefab, a data file, levels, a file not cooked, each preview
  that cannot be made, cooked files that are not KBJ, and the sound and
  music stopped. The textures are read and decoded; a test has no GPU to
  make them on.
- `levels/tests.rs`: a level opened, from its project's file or a file
  of its own, and each that cannot be (no such level, a file missing or
  not LDtk's, a level file outside the folder); layers of rules not
  editable; a stroke one edit, undone and redone; tiles painted, erased,
  filled and picked; an edit the writer refuses taken back; undo's 100;
  typed fields; entities placed, moved (snapped and not) and deleted,
  and placing refused; a resize, and one refused; a save changing only
  the line of the edit, with no hidden file left, and undone and saved
  giving the bytes back; a level of its own file saved; a file changed on
  disk refusing the save, then reloaded; a write that fails; paths
  relative to a file; prefabs loaded and refused; the camera's fit and
  zoom; the pan; and a layer's offset.
- `levels/edit/tests.rs`: the cell under a place, past a layer's
  offset; a line of cells with no gaps; tiles painted over, erased and
  filled; IntGrid cells; the entity under a place, about its pivot; an
  entity's place snapped as LDtk snaps it; a drag by the nearest whole
  cells or pixels; an entity's cell after a move, its pivot at its far
  edges; fields edited and read by type; a field's prefab value along
  the chain; identifiers in snake_case, as the cook's; and new iids.
- `files.rs`: the project's files below `.project/`, the studio's
  elsewhere, none with no project open; the studio's own files from its
  pack when it has one, and a pack that cannot be read refused.
- `cook/tests.rs`: each line of the report read as its record; a line
  not UTF-8 or not a record refused; the longest line read and a longer
  one passed over to its end; an output that fails; the reader stopping
  when the studio stops listening, and waiting on a full channel; the
  status dot for each state; a project followed, and whether it changed;
  and the real cook, built by
  `cargo xtask cook`, on a project of its own: its first run, an imported
  PNG cooked into the atlas, the runs counted, a data file that fails the run with its file
  and message, the run once it is fixed, a restart, and its stop.
- `report.rs`: a whole run; the first line refused or of a newer version;
  each record out of its place noted; the notes kept and counted past
  their limit.
- `catalog.rs`: assets by kind from a run's jobs and the files not cooked;
  a file in two jobs in the worse state; the job each asset's preview
  reads.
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
