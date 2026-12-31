# nadir-cook

The offline asset pipeline of Nadir: the `nadir-cook` command, and the
library it is built on. It cooks the files artists make (PNG images,
Aseprite exports, BMFont fonts, WAV sounds, LDtk levels and JSONC data)
into the few formats of the engine: QOI atlas pages, sound files and QOA,
KBJ files and level files, and a pack that holds them all, `game.kpak`.

It is part of [Nadir](https://github.com/jabbott-iii/Nadir), a 2D engine
for top-down games on Windows, macOS and Linux, written in Rust with no
third-party crates. Games do not depend on it: it runs before the game,
and a game built on [nadir_engine](https://crates.io/crates/nadir_engine)
loads what it wrote. Install the command to cook a game's assets, or
depend on the library to cook from a tool of your own.

## Status

Version 0.5: the API will change before 1.0, and so may the formats it
writes.

The cook reads PNG images with their sidecars, Aseprite exports, BMFont
fonts, WAV sounds with theirs, LDtk 1.5.3 projects, JSONC data, and CSV or
JSONC tables with their schemas (roadmap M17.2), and keeps a cache so that the next cook does only what changed. It reads back
each font file it writes with nadir-codec's reader (roadmap M7.1), which
nadir-render's `Font` asset reads them with (M7.2). It can check which
jobs a cook would cook without writing anything, cook again whenever a
file changes, and write what it did as a report for another program
(M12.2), which Nadir's studio reads (M12.3).

## Install

```bash
cargo install nadir-cook
```

## Run

```bash
nadir-cook assets target/cooked
```

It cooks the files below the source folder, `assets`, into the output
folder, `target/cooked`, which it makes if needed. Neither folder may hold
the other.

```text
Usage: nadir-cook [--force] [--check | --watch] [--report] SOURCE OUT

Options:
  --force    Cook every job, whatever the cache in OUT says
  --check    Say which jobs a cook would cook, and write nothing
  --watch    Cook again whenever a file below SOURCE changes, until stopped
  --report   Write the cook's report, a JSON object a line, in place of
             lines for people
  --help     Show this
  --version  Show the version
```

It prints each job, cooked or up to date, to standard output:

```text
cook: atlas/sprites: 5 sprites on 2 pages, 2 clips
cook: data/prefabs/rock: cooked
cook: data/prefabs/tree: cooked
cook: ldtk/levels/field: 1 level, 16 entities
cook: 4 jobs cooked, 0 up to date, into target/cooked
cook: game.kpak: 6 files in 5304 bytes
```

A sound's line says how it was stored, how long it is and at what rate,
as `cook: audio/sfx/step: PCM16, 0.25 s at 48000 Hz`. Warnings, and the
files it did not cook with why, go to standard error.
It exits with 0 when the cook is done, 1 when it failed, with the error on
standard error, and 2 when the command line was not understood or an
argument is not valid Unicode.

- **`--check`** writes nothing, not even the output folder, and prints
  each job as `stale` or `up to date`, as a cook would decide. It reads
  every source file and makes the checks a cook makes before its jobs, so
  it fails where those fail, but a file that only its job's cooking
  refuses, such as a data file that is not JSON, leaves that job stale.
  It exits with 0 whatever it finds stale.
- **`--watch`** cooks, then looks below the source folder every 100 ms,
  and cooks again once a change has held still for one look, printing
  how long each cook took. A cook that fails is printed, and the watch
  goes on. `--force` forces the first cook alone. It runs until stopped,
  with Ctrl+C, which leaves no output half written. It does not go with
  `--check`.
- **`--report`** writes, on standard output and nothing on standard error,
  the cook's report: one JSON object a line, in a format with a version,
  which nadir-codec's `cook_report` reads and writes. A line names the
  report's version, then each run, a cook or a check, gives its start,
  each job with its state and the files it reads, the files not cooked,
  the warnings, a failure, and its end; a watch writes a run for each
  cook. A cook that fails is followed by a check, which gives the other
  jobs' states, and the job that reads the failing file is `failed`:

  ```text
  {"type":"report","version":1,"cook":"nadir-cook 0.5.0"}
  {"type":"start","run":"cook"}
  {"type":"failed","path":"data/items.jsonc","message":"`data/items.jsonc`: JSON error at line 1, column 7: …"}
  {"type":"job","name":"atlas/sprites","kind":"atlas","state":"fresh","inputs":[{"path":"sprites/rock.png","role":"image"}]}
  {"type":"job","name":"data/items","kind":"data","state":"failed","inputs":[{"path":"data/items.jsonc","role":"data"}]}
  {"type":"end","ok":false}
  ```

## What it cooks

Each folder of images is an **atlas group**: `sprites/rock.png` is in the
group `sprites`. A group's sprites are packed into its pages.

| Source | What it makes |
| :- | :- |
| `*.png` | A sprite of one frame, packed into its group's pages |
| `*.png` with a `<name>.sprite.jsonc` sidecar | A sheet of frames, with named points and shapes, or a tile set, as the sidecar says |
| `*.json`, an Aseprite export, and its sheet | A sprite of its frames, with each tag a clip, and each slice a named box and point |
| `*.fnt`, a BMFont font in the text format, and its pages | A sprite of its glyphs, and a font file |
| `audio/**/*.wav`, with a `<name>.sound.jsonc` sidecar or not | 16-bit samples, `audio/<path>.kpcm`, or QOA, `audio/<path>.qoa`, at 48 kHz |
| `data/**/*.jsonc` | The same value, in KBJ; `data/prefabs/<name>.jsonc` is read as a prefab too |
| `data/**/*.csv` or `*.jsonc`, with a `<name>.schema.jsonc` | A table, checked by its schema: a list of its records, in KBJ |
| `*.ldtk`, an LDtk 1.5.3 project, and its `.ldtkl` level files | A level file of each level: its tile layers, collision grid, tall tiles and entities |

For example:

```text
assets/                          target/cooked/
  sprites/                         .cache.kbj
    person.json                    atlas/
    person.png                       sprites.kbj
    rock.png                         sprites_0.qoi
    tiles.png                        sprites/tiles.tiles.qoi
    tiles.sprite.jsonc               fonts.kbj
  fonts/                             fonts_0.qoi
    pixel.fnt                        fonts/pixel.font.kbj
    pixel_0.png                    data/
  data/                              items.kbj
    items.jsonc                      prefabs/rock.kbj
    prefabs/rock.jsonc             levels/
  levels/                            field.klvl
    field.ldtk                     game.kpak
```

- **Pages:** `atlas/<group>_<n>.qoi`, squares of 64 to 4096 pixels. A
  tile set gets a page of its own, `atlas/<sprite>.tiles.qoi`.
- **The atlas file** `atlas/<group>.kbj` says where each sprite's frames
  went, with their pivots, an Aseprite export's clips, and the sprites'
  points and shapes. The game reads it as an atlas, and the cook reads back
  each one it writes the same way.
- **A sidecar** `<name>.sprite.jsonc` beside an image cuts it into frames
  and sets their pivot, or makes it a tile set:

  ```jsonc
  { "frames": [12, 20], "pivot": [6, 20], "trim": false }
  ```

  ```jsonc
  { "tiles": [16, 16] }
  ```

  Frames are trimmed to their pixels unless `"trim"` is `false`, and their
  pivot is their bottom center unless `"pivot"` says otherwise. Beside an
  Aseprite export, a sidecar takes no `frames` or `tiles`.
- **Points and shapes** are places and outlines on the art that the game
  finds by name, such as a hand, or what the sprite is hit by. A sidecar
  gives them in pixels from the pivot, with +Y down:

  ```jsonc
  { "frames": [12, 20],
    "points": [ { "name": "hand", "at": [4, -9] },
                { "name": "hand", "at": [6, -8], "angle": 0.5, "frame": 2 } ],
    "shapes": [ { "name": "body", "circle": { "at": [0, -8], "radius": 5 } },
                { "name": "whole", "parts": [ { "polygon": [[-5, 0], [5, 0], [0, -8]] },
                                              { "circle": { "at": [0, -14], "radius": 5 } } ] } ] }
  ```

  An entry holds on its `frame`, counted from 0, or on the first to the
  last of `[first, last]`; one with no `frame`, on every frame that no
  other entry of its name does. An `angle` is in radians, clockwise. A
  polygon has 3 to 16 points and must be convex (no corner may turn
  inward): write any other outline as up to 32 `parts`.

  Or let the cook trace the shape from the art:

  ```jsonc
  { "shapes": [ { "name": "hull", "trace": {} },
                { "name": "core", "trace": { "tolerance": 2, "alpha": 200 } } ] }
  ```

  A trace follows the outline of the pixels whose alpha is at least `alpha`
  (128 if not given), within `tolerance` pixels (1 if not given), on each
  frame, and comes out as convex parts. If it needs more than 32 of them, the
  cook stops and names the frame: raise the tolerance, or write the shape
  yourself.
- **A folder's `atlas.jsonc`** puts its images in another group:
  `{ "group": "characters" }`.
- **Aseprite exports** are written by
  `aseprite -b in.aseprite --sheet out.png --data out.json --format json-array --list-tags --list-slices`.
  Every `.json` file is read as one. A slice, a named box drawn over the
  art, becomes a shape and a point of its name: the point is its pivot if it
  has one, and else its center. A sidecar's entry of the same name takes its
  place.
- **Sounds** below `audio/` keep their paths: `audio/sfx/step.wav` cooks
  to `audio/sfx/step.kpcm`, 16-bit samples as they are, and
  `audio/music/field.wav` to `audio/music/field.qoa`, QOA, which the game
  plays music from, at 3.2 bits a sample. Each is resampled to 48 kHz, the
  rate the game's output opens at, unless its sidecar gives another, and a
  sound below `audio/music/` loops. The WAV may be 16 or 24 bits, or float
  of 32, mono or stereo (not 8 bits, which jsfxr writes unless told
  otherwise), at a 48th or more of the rate it is cooked to: 1,000 Hz or
  more for 48 kHz. A sidecar `<name>.sound.jsonc` changes any of it:

  ```jsonc
  { "format": "qoa", "rate": 22050, "loop": true }
  ```

  The cook warns of a sound clipped past full scale, of one that does not
  loop and ends loud, which clicks when it stops, and of one of 10 s or
  more left as 16-bit samples. A WAV outside `audio/` is listed as not
  cooked.

  The game loads a sound with nadir-audio's `Sound`, which holds it as
  `f32`, converted to 48 kHz if it is at another rate and ends in quiet,
  and music, QOA below `audio/music/`, with `Music`, which keeps it
  compressed. The cook refuses a sound the game could not hold, more than
  256 MiB as `f32` (about 11.6 minutes of 48 kHz stereo), as cooked or as
  converted, and suggests making it music.
- **Data** below `data/` keeps its path: `data/items.jsonc` cooks to
  `data/items.kbj`. What the value means is checked where the game loads
  it. A prefab, `data/prefabs/<name>.jsonc`, must be a prefab file of that
  name: `{ "name": "rock", "components": { … } }`.
- **Tables** are lists of records below `data/`, such as a game's weapons,
  in CSV, as a spreadsheet exports it, or in JSONC. The schema beside one
  gives each field's type (`number`, `integer`, `boolean`, `string`,
  `enum`, `list`, or `reference`, the id of a row of another table), its
  range, whether it is required, which it is unless it says otherwise, and
  its default. A CSV file must have one:

  ```jsonc
  // data/weapons.schema.jsonc
  {
    "id": "id",
    "fields": {
      "id": { "type": "string" },
      "damage": { "type": "integer", "min": 0 },
      "tags": { "type": "list", "of": { "type": "string" }, "default": [] },
      "projectile": { "type": "reference", "table": "projectiles", "required": false }
    }
  }
  ```

  ```text
  id,damage,projectile,tags
  laser,12,,
  gun,3,slug,"fast, light"
  ```

  It cooks to `data/weapons.kbj`, a list of objects. A value that is not as
  the schema says, two rows of one id, or a reference to a row that is not
  there fails the cook, with the line and the column in CSV, or the row and
  the field in JSONC. The cook checks a table again when one it refers to
  changes.
- **The pack** `game.kpak` holds every file above, as nadir-assets'
  `PackSource` reads it: each found by its path's hash and checked
  against its CRC-32 as it is read, the files of the same bytes stored
  once, each compressed where that makes it smaller. The cook reads it
  back with the game's reader before it writes it, and writes it only
  when it changes.
- **LDtk projects** cook each level to `levels/<its name in
  snake_case>.klvl`, by the conventions of the engine's ADR-0038: a tile
  set's tile is animated by custom data `{"frames": 4, "ms": 250}`, or the
  top of a tall sprite by `{"tall": [1, 2]}`; the IntGrid layer
  `Collision` is the grid; each entity spawns the prefab of its name in
  snake_case, its fields `Component__field` overriding the prefab's. A
  tile set's image must be a tile set the cook cooks, and what the
  conventions cannot hold, a layer's opacity or two tiles in one cell,
  say, is an error naming the file and the member.

Any other file is listed as not cooked and left alone. Names starting
with `.` are left out. A file the cook reads must have a path that is an
asset path and a UTF-8 name, and not be a symbolic link; neither its name
nor a folder's above it may differ only in case from another name beside
it. It must be a regular file, not a FIFO, a socket or a device, of at
most 512 MiB. Each is an error naming the file. Paths are lowercased, so
the outputs' are lowercase.

## The output and the cache

- Each atlas group is a job, and so is each sound, each data file and
  each LDtk project. A job is left as it is when its files have not changed since
  the last cook into the same output folder, by their hashes, and its
  outputs are still there as the cook wrote them. `--force` cooks every
  job.
- The cache is `.cache.kbj` in the output folder. A cook of another
  version, or built anew, cooks everything once.
- The cook owns the output's `atlas/`, `audio/`, `data/` and `levels/`: it removes
  every file there that no job wrote. It owns `game.kpak` too, which it
  writes over whatever is there.
- Each file is written to a `.tmp` beside it and then renamed, the pack
  after the files, and the cache last, so a cook stopped halfway leaves
  no file half written. A file that holds its bytes already is not
  written, so it keeps its time of change, and an atlas group's pages
  are written before the files that name them: a game that reloads what
  changed while the cook runs reloads only that, in an order it can
  read.
- The same source files cook to the same bytes on every run and every
  system.

## Usage as a library

```toml
[dependencies]
nadir-cook = "0.5"
```

`nadir_cook::cook` does what the command does, and gives a report in
place of printing one; `nadir_cook::check` does what `--check` does:

```rust,no_run
use std::path::Path;

use nadir_cook::{JobState, Options, cook};

fn main() -> Result<(), nadir_cook::CookError> {
    let options = Options {
        force: false,
        // What did the cooking: a cache another cooker wrote is not used.
        cooker: concat!("my-tool ", env!("CARGO_PKG_VERSION")).to_string(),
    };
    let report = cook(Path::new("assets"), Path::new("target/cooked"), &options)?;
    for job in &report.jobs {
        let done = match job.state {
            JobState::Cooked => "cooked",
            JobState::Fresh => "up to date",
            // Only `check`, which writes nothing, finds a job stale.
            JobState::Stale => "stale",
        };
        println!("{}: {done}", job.name);
    }
    for warning in &report.warnings {
        eprintln!("warning: {warning}");
    }
    for (path, why) in &report.skipped {
        eprintln!("not cooked: {path}: {why}");
    }
    Ok(())
}
```

## Documentation

- API reference: https://docs.rs/nadir-cook
- Design: https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/assets-and-codecs.md,
  its part "`nadir-cook` (library + CLI)", with the formats it writes
- The engine: https://github.com/jabbott-iii/Nadir

## License

Apache License 2.0: see [LICENSE](LICENSE) and [NOTICE](NOTICE).
