# C4 component and architecture diagrams

These diagrams show Nadir in the C4 model's views: the system and the
people and systems around it, its containers (the programs and the files
between them), and the components inside the game and the cook, which are
the workspace's crates. They reflect the code of version 0.4, after
roadmap task M9.6 (crash reports). What the roadmap plans but the code
does not have yet is drawn dashed and labeled "planned".

## Legend

| Style | Means |
| :- | :- |
| Dark blue, rounded | A person |
| Blue box | Part of Nadir: a system, a container or a component |
| Gray box | A system outside Nadir |
| Cylinder | Files on disk |
| White box with a dashed border | Planned: not built yet |
| Solid arrow | Uses, reads, writes or depends on, as labeled |
| Dotted arrow | Planned: not built yet |

## 1. System context

The game built on Nadir and Nadir's own tools, with the people, editors,
OS interfaces, and services they deal with. The macOS window is written
but still waits to be checked by hand on macOS (roadmap task M1.6).
Windows draws through WGL, its own OpenGL interface;
on macOS the game runs without drawing until its OpenGL context is built
(M2.7). Windows plays sound through WASAPI (M6.4); macOS runs without
sound until its audio output is (M6.5). A game reads gamepads through
evdev on Linux and XInput on Windows, and binds them to its actions
(M8.1, M8.2 and M8.4); macOS has no pads yet (M8.3).

```mermaid
flowchart TB
    developer(["Game developer<br/>writes the game, draws its sprites, lays out its levels"])
    player(["Player<br/>plays the game"])

    subgraph scope["Nadir"]
        game["Game built on Nadir<br/>the sandbox, linked with the nadir_engine facade"]
        tools["Nadir's tools<br/>nadir-cook, the asset cook; nadir-studio, the studio, its shell so far; and xtask, the build automation"]
    end

    aseprite["Aseprite<br/>sprite sheets: PNG and JSON exports"]
    ldtk["LDtk<br/>level projects: .ldtk and .ldtkl files"]
    editors["Image editors and font generators<br/>PNG images, BMFont .fnt fonts"]
    fs[("Filesystem<br/>assets/ sources, target/cooked/ files and game.kpak, the game's logs and crash reports")]
    os["OS window and input APIs<br/>X11 on Linux, Win32 on Windows, AppKit on macOS"]
    gpu["GPU driver<br/>OpenGL 3.3 core through EGL on Linux and WGL on Windows"]
    gpu_planned["GPU on macOS<br/>an NSOpenGL context, then Metal: planned"]
    audio["OS audio API<br/>ALSA, through libasound, on Linux; WASAPI on Windows"]
    audio_planned["Audio on macOS<br/>CoreAudio: planned"]
    pad_api["Gamepad APIs<br/>evdev, on Linux; XInput, on Windows"]
    pad_planned["Gamepads on macOS<br/>GameController: planned"]
    gha["GitHub Actions<br/>workflows CI, CodeQL, Pages and Release"]
    pages["GitHub Pages<br/>the site: features, demos and plans, instructions, and architecture, at jabbott.dev/Nadir"]
    channels["Release channels<br/>GitHub release and apt repository, the cook's image on ghcr.io, the crates on crates.io"]

    developer -->|"draws sprites"| aseprite
    developer -->|"lays out levels"| ldtk
    developer -->|"draws images, makes fonts"| editors
    aseprite -->|"exports into assets/"| fs
    ldtk -->|"saves projects into assets/"| fs
    editors -->|"saves into assets/"| fs
    developer -->|"writes and runs"| game
    developer -->|"runs cargo xtask"| tools
    tools -->|"reads assets/, writes target/cooked/ and game.kpak"| fs
    game -->|"reads the cooked files or game.kpak, writes nadir.log and crash reports"| fs
    player -->|"plays with keyboard, mouse, or gamepad"| game
    game -->|"opens a window, reads its events"| os
    game -->|"draws through OpenGL 3.3 core"| gpu
    game -.->|"planned M2.7, M10"| gpu_planned
    game -->|"plays sound through ALSA or WASAPI"| audio
    game -.->|"planned M6.5"| audio_planned
    game -->|"reads gamepads through evdev or XInput"| pad_api
    game -.->|"planned M8.3"| pad_planned
    gha -->|"runs cargo xtask"| tools
    gha -->|"deploys the site"| pages
    gha -->|"publishes a tagged release"| channels
    player -->|"watches the demo, downloads the Linux build"| pages
    player -->|"downloads a release"| channels

    classDef person fill:#08427b,stroke:#052e56,color:#ffffff
    classDef system fill:#1168bd,stroke:#0b4884,color:#ffffff
    classDef external fill:#8a8a8a,stroke:#6b6b6b,color:#ffffff
    classDef planned fill:#ffffff,stroke:#888888,stroke-dasharray: 5 5,color:#555555
    class developer,player person
    class game,tools system
    class aseprite,ldtk,editors,fs,os,gpu,audio,pad_api,gha,pages,channels external
    class gpu_planned,audio_planned,pad_planned planned
```

## 2. Containers

The programs of the workspace and the files that pass between them. The
cook turns `assets/` into loose files and one pack, `game.kpak`; a game
built with the `dev` feature reads the loose files, and one built without
it reads the pack, or the loose files where there is no pack. The cook
also turns the studio's fonts, `tools/studio/assets/`, into
`target/cooked-studio/`, which the studio reads (M12.1). The studio runs
the cook on a project as a process of its own, reads the report it writes
on its standard output, lists the project's assets from it, and checks
the cooked files for broken references (M12.3). It previews each asset
from the project's cooked files, and an LDtk project from its source
file (M12.4).

```mermaid
flowchart LR
    developer(["Game developer"])
    gha["GitHub Actions<br/>workflows CI, Pages and Release"]
    os["OS and GPU driver<br/>window, events, OpenGL, sound"]
    logs[("The user's folders<br/>nadir.log and the three runs' logs before, crash reports, with dev, the debug UI's files, and the studio's studio.json")]

    subgraph ws["Nadir workspace"]
        xtask["xtask<br/>Rust binary, run as cargo xtask: the checks, cook, golden, fuzz-smoke, bench, soak, site, dist"]
        cook["nadir-cook<br/>Rust library and CLI: nadir-cook [--force] [--check] [--watch] [--report] SOURCE OUT"]
        game["Game executable: sandbox<br/>Rust binary on nadir_engine. cargo run -p sandbox, or cargo dev for the dev feature"]
        bench["nadir-bench<br/>Rust binaries: the benchmark harness and the audio soak"]
        studio["Studio: nadir-studio<br/>Rust binary on nadir_engine and nadir-debug: its shell, and a project's cook, assets, imports, broken references and previews so far. cargo run -p nadir-studio"]
        studio_src[("tools/studio/assets/<br/>the studio's fonts: BMFont files, their pages and licenses")]
        studio_cooked[("target/cooked-studio/<br/>the studio's font files, their atlas, and game.kpak")]
        src[("assets/<br/>PNG images and sprite.jsonc sidecars, WAVs and sound.jsonc sidecars, Aseprite JSON, LDtk projects, data JSONC and prefabs, CSV and JSONC tables with schema.jsonc files")]
        loose[("target/cooked/ loose files<br/>atlas QOI pages, KBJ and font files, sounds, data KBJ, levels .klvl, the cache .cache.kbj")]
        pack[("target/cooked/game.kpak<br/>the pack: every cooked file, KLZ where that is smaller")]
        dist[("target/dist/<br/>nadir-VERSION-TARGET: sandbox, nadir-cook, assets/game.kpak, as .zip or .tar.gz, and .debs on Linux")]
        site[("target/site/<br/>the site's pages, diagrams and sitemap, videos, posters, and the Linux download")]
    end

    developer -->|"runs"| xtask
    developer -->|"runs"| game
    developer -->|"runs"| studio
    gha -->|"runs cargo xtask ci, golden, fuzz-smoke, site and dist"| xtask
    xtask -->|"cook: cargo run --release --package nadir-cook. With --watch: builds it once, runs it on each change"| cook
    cook -->|"reads"| src
    cook -->|"writes, skipping jobs and files that did not change"| loose
    cook -->|"packs every output into"| pack
    cook -->|"reads the studio's fonts"| studio_src
    cook -->|"writes them, and their pack"| studio_cooked
    studio -->|"reads the pack"| studio_cooked
    studio -->|"runs nadir-cook --watch --report on the project, as a process, and reads its report"| cook
    studio -->|"imports files into, and reads LDtk projects for their previews"| src
    studio -->|"reads the prefabs, atlases and levels for broken references, and the cooked files its previews show"| loose
    studio -->|"writes studio.json and its log"| logs
    studio -->|"window, events, OpenGL, sound"| os
    game -->|"with dev: reads the loose files"| loose
    game -->|"with dev: reloads those that change"| loose
    game -->|"without dev: reads the pack when it is there, else the loose files"| pack
    game -->|"writes"| logs
    game -->|"window, events, OpenGL, sound"| os
    xtask -->|"bench: cargo run --release --package nadir-bench; soak: the same, --bin soak"| bench
    xtask -->|"site and dist: build it in release and run it"| game
    xtask -->|"dist: lays out, checks and packs"| dist
    xtask -->|"site: captures, encodes with GStreamer, packs the download, draws the diagrams"| site

    classDef person fill:#08427b,stroke:#052e56,color:#ffffff
    classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
    classDef external fill:#8a8a8a,stroke:#6b6b6b,color:#ffffff
    class developer person
    class xtask,cook,game,bench,studio,src,loose,pack,dist,site,studio_src,studio_cooked container
    class gha,os,logs external
```

- The sandbox reads the folder `assets` beside its executable when there
  is one, as in the release files and the demo page's download, and
  `target/cooked/` otherwise.
- A pack that is there but does not open is logged, and every load then
  fails with its error: the game does not fall back to loose files that
  may not be its cook's.
- The game's asset server reads and decodes on worker threads, two fewer
  than the cores, from 1 to 4, and makes the assets on the main thread.

## 3. Components of the game executable

The crates of the game executable by layer, with an arrow for each entry
in a crate's `[dependencies]` table. The facade's arrows to debug and to
codec are behind its `dev` feature (M7.6, ADR-0058): the sandbox reaches
the debug UI through the facade's `nadir::debug`. The edge the matrix
allows out of debug but it does not take, to input, is not drawn.

```mermaid
flowchart TB
    subgraph L6["Layer 6: applications"]
        n_sandbox["sandbox<br/>games/sandbox: the demo game. Field and stress scenes, replays, offscreen capture"]
    end
    subgraph L5["Layer 5: facade"]
        n_engine["nadir_engine, nadir in code<br/>App and the main loop, Config, the engine's components and systems, load_level, groups of entities, game states and a game's own modes, navigation, hot reload, crash reports, re-exports"]
    end
    subgraph L4["Layer 4: tooling inside the engine"]
        n_debug["nadir-debug<br/>the debug UI: windows, widgets, capture, places; the stats overlay, the profiler and its trace, the inspector, the console"]
        n_ui["nadir-ui<br/>the game UI toolkit: ids, rows, columns, grids and overlays laid out in one pass, anchors, focus by direction, widgets"]
    end
    subgraph L3["Layer 3: composed subsystems"]
        n_render["nadir-render<br/>sprite batching, y-sort, tilemap chunks, camera, bitmap text, the UI pass, particle pools, texture, atlas and font assets"]
        n_scene["nadir-scene<br/>reflection macros, type registry, world hash, prefabs, a level's entities, data files, game states, a game's own modes, saves"]
        n_audio["nadir-audio<br/>the mixer: voices, buses, resampling, positional sound, QOA music streamed a frame at a time, the command and return queues; the Sound and Music assets, played by handle"]
    end
    subgraph L2["Layer 2: base subsystems"]
        n_gfx["nadir-gfx<br/>RHI over OpenGL 3.3 core: device, textures, buffers, render targets, pipelines, passes"]
        n_ecs["nadir-ecs<br/>generational entities, sparse sets, resources, events, commands, schedule"]
        n_assets["nadir-assets<br/>handles, typed storage, loose and pack sources, worker threads, scopes, reload behind handles, the file watcher"]
        n_input["nadir-input<br/>physical keys, action maps, bindings of keys, mouse and gamepads, deadzones, the active device, per-tick latching, replays"]
        n_collision["nadir-collision<br/>shapes, tile grids, spatial hash, move-and-slide, sweeps, queries, triggers, A* paths, flow fields"]
        n_stats["nadir-stats<br/>a table of stats, caps, stacking groups and tags; blocks of modifiers, their values and contributions"]
    end
    subgraph L1["Layer 1: OS behavior and formats"]
        n_platform["nadir-platform<br/>window and events, GL context through EGL on Linux and WGL on Windows, audio output through ALSA on Linux and WASAPI on Windows, gamepads through evdev on Linux and XInput on Windows, user folders, error dialog, precise sleep, dev allocation counter"]
        n_codec["nadir-codec<br/>inflate, PNG behind the png feature, QOI, QOA, WAV, the sound file and resampling, KLZ, JSON and JSONC, KBJ, BMFont, CSV, Aseprite, LDtk, atlas, font, level, prefab, particle emitter, UI style, pack and save files"]
    end
    subgraph L0["Layer 0: foundations"]
        n_core["nadir-core<br/>math, color, rects, time, logging, RNG, hashing, handles, keys, profile scopes, CLI parser"]
        n_sys["nadir-sys<br/>raw FFI: Win32 and WGL, Cocoa and objc, X11, EGL, ALSA, evdev and inotify, OpenGL types, dynamic loading"]
    end

    n_sandbox --> n_engine
    n_engine --> n_assets
    n_engine --> n_audio
    n_engine --> n_collision
    n_engine --> n_core
    n_engine --> n_ecs
    n_engine --> n_gfx
    n_engine --> n_input
    n_engine --> n_platform
    n_engine --> n_render
    n_engine --> n_scene
    n_engine --> n_stats
    n_engine --> n_ui
    n_render --> n_assets
    n_render --> n_codec
    n_render --> n_core
    n_render --> n_gfx
    n_scene --> n_assets
    n_scene --> n_codec
    n_scene --> n_core
    n_scene --> n_ecs
    n_audio --> n_assets
    n_audio --> n_codec
    n_audio --> n_core
    n_gfx --> n_core
    n_gfx --> n_platform
    n_gfx --> n_sys
    n_ecs --> n_core
    n_assets --> n_codec
    n_assets --> n_core
    n_input --> n_core
    n_input --> n_platform
    n_collision --> n_core
    n_platform --> n_core
    n_platform --> n_sys
    n_codec --> n_core
    n_engine -->|"dev"| n_debug
    n_engine -->|"dev"| n_codec
    n_debug --> n_core
    n_debug --> n_codec
    n_debug --> n_ecs
    n_debug --> n_render
    n_debug --> n_scene
    n_ui --> n_core
    n_ui --> n_input
    n_ui --> n_render

    classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
    classDef component fill:#85bbf0,stroke:#5d82a8,color:#000000
    classDef planned fill:#ffffff,stroke:#888888,stroke-dasharray: 5 5,color:#555555
    class n_sandbox container
    class n_engine,n_render,n_scene,n_audio,n_gfx,n_ecs,n_assets,n_input,n_collision,n_stats,n_platform,n_codec,n_core,n_sys,n_debug,n_ui component
```

- The game reaches the subsystems through the facade, which re-exports
  assets, audio, collision, ecs, input, render, scene, stats and ui as
  modules of `nadir`.
- `nadir_engine`'s tests use `nadir-codec` too, as a dev-dependency, and
  `nadir-audio`'s and `nadir-ui`'s tests use `nadir-platform`'s
  allocation counter the same way, and `nadir-stats`'s tests use
  `nadir-core`'s random numbers; the diagram leaves dev-dependencies
  out, so nadir-stats has no arrow of its own. nadir-ui uses nadir-input
  for the keys and text that its text fields read (M15.2, ADR-0129).
- Features along these edges: the sandbox's `dev` turns on `nadir/dev`,
  which turns on `nadir-platform/dev` (the allocation counter),
  `nadir-core/profile` (the profiler's scopes), and the facade's two
  optional dependencies, `nadir-codec` and `nadir-debug`.

## 4. Components of the cook tool

The `nadir-cook` package is one library, whose `cook` function does the
work, and the CLI over it. Its modules are drawn with an arrow to each
module whose items they use, and the package's three workspace
dependencies below. The error type's module, `error.rs`, which most of
them use, is left out.

```mermaid
flowchart TB
    subgraph cook_pkg["nadir-cook: tools/cook"]
        cli["CLI, main.rs<br/>reads nadir-cook [--force] SOURCE OUT, runs cook, prints the report"]
        lib["cook, lib.rs<br/>plans the jobs, cooks data JSONC to KBJ, checks prefabs, writes each output through a temporary file"]
        scan["scan<br/>walks SOURCE and sorts what it finds into jobs"]
        config["config<br/>sprite.jsonc and sound.jsonc sidecars, and atlas.jsonc"]
        cache["cache<br/>.cache.kbj: the hashes each job read and wrote"]
        atlas["atlas<br/>images, Aseprite exports and fonts into QOI pages, a KBJ, and a glyph file for each font"]
        places["places<br/>a sidecar's points and shapes over an export's slices, by frame"]
        trace["trace<br/>a frame's solid pixels into convex parts"]
        image["image<br/>trims frames, extrudes their edges, says which pixels are solid"]
        packer["pack<br/>MaxRects rectangle packing"]
        table["table<br/>checks CSV and JSONC tables by their schema.jsonc, and their references"]
        level["level<br/>each LDtk level into levels/NAME.klvl"]
        sound["sound<br/>each WAV below audio/ into audio/PATH.kpcm or .qoa, resampled"]
        kpak["kpak<br/>writes game.kpak, reads it back with the game's reader"]
    end
    n_assets["nadir-assets<br/>AssetPath, the pack's file name"]
    n_codec["nadir-codec, with the png feature<br/>the formats the cook reads and writes"]
    n_core["nadir-core<br/>hashing, CLI parser"]

    cli --> lib
    lib --> scan
    lib --> config
    lib --> cache
    lib --> atlas
    lib --> table
    lib --> level
    lib --> sound
    lib --> kpak
    table --> scan
    table --> config
    sound --> config
    atlas --> config
    config --> places
    atlas --> places
    atlas --> trace
    places --> trace
    image --> trace
    atlas --> image
    atlas --> packer
    image --> packer
    cook_pkg -->|"feature png"| n_codec
    cook_pkg --> n_assets
    cook_pkg --> n_core
    n_assets --> n_codec
    n_assets --> n_core
    n_codec --> n_core

    classDef component fill:#85bbf0,stroke:#5d82a8,color:#000000
    class cli,lib,scan,config,cache,atlas,places,trace,image,packer,table,level,sound,kpak,n_assets,n_codec,n_core component
```

## 5. The workspace's other programs

`xtask` and `nadir-bench` are not part of the game or the cook. `xtask`
links only `nadir-core` and `nadir-codec`, and runs the other packages
through cargo.

```mermaid
flowchart TB
    xtask["xtask<br/>the checks, cook, golden, fuzz-smoke, bench, soak, site, dist"]
    bench["nadir-bench<br/>the benchmark harness and its benches, and the audio soak"]
    n_engine["nadir_engine"]
    n_render["nadir-render"]
    n_audio["nadir-audio"]
    n_ecs["nadir-ecs"]
    n_collision["nadir-collision"]
    n_platform["nadir-platform"]
    n_codec["nadir-codec"]
    n_core["nadir-core"]

    xtask -->|"feature png"| n_codec
    xtask --> n_core
    bench --> n_engine
    bench --> n_render
    bench --> n_audio
    bench --> n_ecs
    bench --> n_collision
    bench -->|"soak: open_audio"| n_platform
    bench --> n_codec
    bench --> n_core

    classDef container fill:#438dd5,stroke:#2e6295,color:#ffffff
    classDef component fill:#85bbf0,stroke:#5d82a8,color:#000000
    class xtask,bench container
    class n_engine,n_render,n_audio,n_ecs,n_collision,n_platform,n_codec,n_core component
```

## The crates

Every workspace member, its layer, its `unsafe` policy and its direct
workspace dependencies. "deny" is the workspace's `unsafe_code = "deny"`,
which every member inherits through `[lints] workspace = true`. "allowed"
is a `#![allow(unsafe_code)]` in the crate's `src/lib.rs`; there clippy's
`undocumented_unsafe_blocks` and `multiple_unsafe_ops_per_block` and rustc's
`unsafe_op_in_unsafe_fn` still deny, and `cargo xtask unsafe-audit` checks
that no other crate allows it.

| Crate | Path | Layer | `unsafe` | Direct workspace dependencies |
| :- | :- | :- | :- | :- |
| `nadir-core` | `crates/core` | 0, foundations | deny | none |
| `nadir-sys` | `crates/sys` | 0, foundations | allowed | none |
| `nadir-platform` | `crates/platform` | 1, OS behavior and formats | allowed | core, sys |
| `nadir-codec` | `crates/codec` | 1, OS behavior and formats | deny | core |
| `nadir-gfx` | `crates/gfx` | 2, base subsystems | allowed | core, platform, sys |
| `nadir-ecs` | `crates/ecs` | 2, base subsystems | deny | core |
| `nadir-assets` | `crates/assets` | 2, base subsystems | deny | core, codec |
| `nadir-input` | `crates/input` | 2, base subsystems | deny | core, platform |
| `nadir-collision` | `crates/collision` | 2, base subsystems | deny | core |
| `nadir-stats` | `crates/stats` | 2, base subsystems | deny | none (stats and modifiers, M17.5, ADR-0137) |
| `nadir-render` | `crates/render` | 3, composed subsystems | deny | assets, codec, core, gfx |
| `nadir-scene` | `crates/scene` | 3, composed subsystems | deny | assets, codec, core, ecs |
| `nadir-audio` | `crates/audio` | 3, composed subsystems | deny | assets, codec, core |
| `nadir-debug` | `crates/debug` | 4, tooling inside the engine | deny | codec, core, ecs, render, scene (the debug UI, M7.4, shown in the game by M7.6; the stats overlay and the profiler, M7.7, whose trace codec's JSON writes, ADR-0059; the inspector, M7.10, which reads the world through ecs and edits it through scene's reflection; the console, M7.11) |
| `nadir-ui` | `crates/ui` | 4, tooling inside the engine | deny | core, input, render (the game UI toolkit, M15.1, ADR-0127: its layout, anchors and focus, which the facade's menu kit uses; its widgets, M15.2, ADR-0129) |
| `nadir_engine` (`nadir` in code) | `crates/engine` | 5, facade | deny | assets, audio, collision, core, ecs, gfx, input, platform, render, scene, stats, ui; with `dev`, codec and debug (ADR-0058) |
| `nadir-cook` | `tools/cook` | 6, applications | deny | assets, codec with `png`, core |
| `xtask` | `xtask` | 6, applications | deny | codec with `png`, core |
| `sandbox` | `games/sandbox` | 6, applications | deny | `nadir_engine` |
| `nadir-bench` | `bench` | 6, applications | deny | `nadir_engine`, audio, codec, collision, core, ecs, platform, render |

## Sources

- `Cargo.toml`, `.cargo/config.toml` and each member's `Cargo.toml`
- each crate's `src/lib.rs`, `tools/cook/src/main.rs`
- `crates/engine/src/app.rs`, `crates/engine/src/pack.rs`,
  `crates/engine/src/log_file.rs`, `crates/assets/src/workers.rs`
- `games/sandbox/src/main.rs`
- `xtask/src/main.rs`, `xtask/src/watch.rs`, `xtask/src/dist.rs`,
  `xtask/src/site.rs`, `xtask/src/layers.rs`
- `.github/workflows/ci.yml`, `codeql.yml`, `pages.yml`, `release.yml`
- `docs/01-architecture.md` for the layers, and `docs/roadmap.md` for
  what is planned
