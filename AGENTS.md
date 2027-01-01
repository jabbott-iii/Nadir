# Nadir — 2D top-down game engine (Rust, desktop only)

**Status:** in development, at version 0.5. `docs/roadmap.md` ticks each task
once it is done and verified. A task whose code is written but still needs a
check on another OS stays unticked, with a `⏳ needs <OS>` note. The next task
is the first unticked one whose dependencies are all ticked, skipping one
whose remaining work needs an OS you cannot run. This document also describes
what is not built yet, such as the Metal backend (and
`cargo xtask golden --backend`), audio's device on macOS (its mixer, its
assets and its output on Linux and Windows are built), and gamepads on
macOS (GameController, M8.3; evdev on Linux, XInput on Windows, pad
bindings and button prompts are built, M8.1, M8.2, M8.4 and M8.5).
Some of what it mentions may not exist yet, and some exists before its
roadmap task is ticked: check before assuming.

## What we are building

- An engine for top-down 2D games: tilemaps, y-sorted sprites, kinematic
  movement, many entities, bitmap text, mixed audio, gamepad support.
- **Targets (only these):**
  - Windows 10+ (x86_64 and aarch64, MSVC)
  - macOS 12+ (Apple Silicon and Intel; the game's packages are a universal
    binary)
  - Linux (x86_64 and aarch64, X11; Wayland sessions run through XWayland
    until native Wayland lands, see the roadmap backlog)
  - aarch64 Windows and Linux joined with the release pipeline (ADR-0036).
- **Out of scope:** web/WASM, Android, iOS, consoles, 3D, networking.
- **Built from the ground up:** zero third-party runtime crates. We write our
  own OS bindings, graphics backends, math, ECS, codecs, mixer, UI and tools.
  Scripts will run on Lunite, the user's own language and interpreter
  in Rust, derived from Lua 5.5, whose crates count as first party
  (ADR-0079, ADR-0082), as does any crate that only the user's accounts
  own and publish (ADR-0084).

## Read before working

| If you are touching… | Read first |
| :- | :- |
| Anything | `docs/00-overview.md`, then `docs/01-architecture.md` |
| `crates/core` | `docs/subsystems/core.md` |
| `Cargo.toml`, `Cargo.lock`, a new crate | `docs/02-dependency-policy.md` |
| `crates/sys`, `crates/platform` | `docs/subsystems/sys-and-platform.md`, `docs/03-platforms.md` |
| `crates/gfx` | `docs/subsystems/gfx.md` |
| `crates/render` | `docs/subsystems/render.md` |
| `crates/ecs`, `crates/scene` | `docs/subsystems/ecs.md`, `docs/subsystems/scene.md` |
| `crates/input` | `docs/subsystems/input.md` |
| `crates/audio` | `docs/subsystems/audio.md` |
| `crates/codec`, `crates/assets`, `tools/cook` | `docs/subsystems/assets-and-codecs.md` |
| `crates/collision` | `docs/subsystems/collision.md` |
| `crates/stats`, `crates/engine/src/entity_stats.rs` | `docs/subsystems/stats.md` |
| `crates/debug` | `docs/subsystems/debug-tools.md` |
| `crates/ui`, `crates/engine/src/menu.rs` | `docs/subsystems/ui.md`, then ADR-0127 (the game UI toolkit is a crate of its own; nadir-debug's UI keeps its own code) |
| `tools/studio` | `docs/subsystems/studio.md`, then the roadmap's M12 and ADR-0108 (the studio draws nadir-debug's UI itself, outside `dev`) |
| Tests, CI, `xtask` | `docs/04-quality.md` |
| The site (the demo page): `site/`, `xtask/src/site/`, `docs/features.jsonc`, `diagrams/`, `.github/workflows/pages.yml`, `crates/engine/examples/guide_*.rs` | `docs/04-quality.md` ("Demo page"), ADR-0029, ADR-0072, ADR-0088 |
| Packaging, signing, crash reports | `docs/05-release.md` |
| Releases: `.github/workflows/release.yml`, `.github/release/`, `tools/cook/Dockerfile`, `xtask` `dist` and `crates` | `docs/05-release.md` ("Engine releases"), ADR-0036 |
| A game in the space fleet genre, `games/fleet` (from M13.8), or the engine gaps such games would pull in (rotation, polygon hit shapes, game UI, effects, time control, modes, data checks, mods), which M13 to M15, M17 to M19, M21 and M22 plan (ADR-0104, ADR-0105) | `docs/space-fleet-games.md`, then the roadmap's M13 |
| Why something is the way it is | `docs/decisions.md` |

## Non-negotiable rules

1. **No third-party dependencies.** Do not add any crate outside this
   workspace to any `[dependencies]`, `[dev-dependencies]` or
   `[build-dependencies]` table, unless `docs/02-dependency-policy.md` lists
   it as `Approved`, or it is first party: only the user's accounts own and
   publish it, the user approved it, and it comes by an exact pin (ADR-0084;
   Lunite's crates go in `nadir-script` alone, ADR-0079). If you believe a
   third-party one is needed, stop. Write the evaluation
   the policy describes and ask the user. `cargo xtask deps` enforces this.
2. **Layering is one-way.** A crate may depend only on crates listed for it in
   `docs/01-architecture.md` → "Dependency matrix". `cargo xtask layers`
   enforces this.
3. **`unsafe` lives in three crates only:** `nadir-sys`, `nadir-platform`,
   `nadir-gfx`. Every other crate inherits `unsafe_code = "deny"`.
   - Every `unsafe` block carries a `// SAFETY:` comment explaining why it is
     sound.
   - Every `pub unsafe fn` has a `# Safety` doc section.
   - Raw OS declarations live only in `nadir-sys`.
   - This rule covers the workspace's own crates. First-party crates from
     outside it, such as Lunite's, may contain `unsafe` (ADR-0083,
     ADR-0084), which `cargo xtask unsafe-audit` does not read.
4. **Platform `cfg` lives in a few places only.** `#[cfg(target_os = ...)]`
   appears only in `nadir-sys`, `nadir-platform`, the `nadir-gfx`
   backend selection, and `xtask` packaging code. Game-facing APIs are
   identical on all three OSes.
5. **Honest verification.**
   - Never state that a build, test, benchmark or check passed unless you ran
     it in this session and saw it pass.
   - If a command does not exist yet, say so instead of guessing.
   - Report what you did not run.
6. **Smallest complete change.**
   - No unrelated refactors, renames, reformatting or "while I'm here" fixes.
   - Preserve public APIs unless the task authorizes a break; record breaks
     in `docs/decisions.md`.
7. **Agents commit only when asked.** Since 2026-12-14 (the user's choice),
   an agent may stage and commit when the user asks for that commit in the
   current conversation, staging each file by its path. One request covers
   one commit. Never amend, rebase, merge, tag, push, force-push or rewrite
   history. Leave every change the user hasn't asked to commit uncommitted,
   for human review.
8. **No secrets.** Never write signing identities, certificates, tokens or
   store credentials into the repo. Release secrets exist only in CI secret
   storage (see `docs/05-release.md`).

## Workspace map

| Path | Package | Purpose | `unsafe` |
| :- | :- | :- | :- |
| `crates/core` | `nadir-core` | Math, color, rects, time, logging, RNG, hashing/CRC32, generational handles, key enums, profiling scopes, a job pool (threads that share a loop, and run jobs in the background), CLI parsing, errors, test helpers | deny |
| `crates/sys` | `nadir-sys` | Hand-written raw FFI declarations (Win32, WASAPI, XInput, Cocoa/objc, X11, EGL, GL, ALSA, evdev and inotify; CoreAudio to come) | allowed |
| `crates/platform` | `nadir-platform` | Windows, event loop, input devices, GL/Metal surfaces, audio device output, paths, dynamic loading, crash dumps | allowed |
| `crates/gfx` | `nadir-gfx` | Small render hardware interface (RHI) with an OpenGL 3.3 core backend and, from M10, a Metal backend | allowed |
| `crates/codec` | `nadir-codec` | Adler-32, inflate, PNG (feature `png`, cook only), QOI, QOA, WAV, the sound file (KPCM) and a resampler, KLZ block compression, JSON(C), binary JSON (KBJ), BMFont, CSV tables, Aseprite exports and LDtk projects (cook only; LDtk's levels written back with edits, for the studio), the cook's atlas, font and level files, prefab files, particle emitter files, UI style files, pack files, save files (KSAV), the diagnostics channel's lines between a demo build and the studio | deny |
| `crates/ecs` | `nadir-ecs` | Generational entities, sparse-set storage, resources, events, commands, schedule | deny |
| `crates/input` | `nadir-input` | Physical keys, device state, action maps, per-tick latching, bindings | deny |
| `crates/render` | `nadir-render` | Sprite batching, y-sort, tilemap chunks, camera, bitmap text, particle pools, debug draw, passes | deny |
| `crates/audio` | `nadir-audio` | Mixer, voices, buses, resampling, streaming, sound assets | deny |
| `crates/assets` | `nadir-assets` | Handles, typed storage, VFS (loose/pack), loaders, hot reload, worker pool | deny |
| `crates/collision` | `nadir-collision` | Shapes, spatial hash, move-and-slide, queries, A*, flow fields | deny |
| `crates/stats` | `nadir-stats` | Stats and modifiers: a game's table of stats, caps, stacking groups and tags by name, blocks of stats worked out as they change, and where each value comes from; the facade's `Stats` component saves one for an entity and removes what expires | deny |
| `crates/scene` | `nadir-scene` | Reflection macros, prefabs, levels, a game's own data files, saves, game states, a game's own modes | deny |
| `crates/debug` | `nadir-debug` | Immediate-mode debug UI, inspector, console, profiler, trace export (feature `dev`) | deny |
| `crates/ui` | `nadir-ui` | The game UI toolkit: ids, rows, columns, grids and overlays laid out in one pass, anchors, focus by direction, and widgets from nine-slice panels and buttons to lists, scroll areas and text fields, drag and drop, tooltips, modal windows and context menus; the menu kit lays its column out with it | deny |
| `crates/engine` | `nadir_engine` (`nadir` in code; ADR-0036, ADR-0039) | Facade: `App`, main loop, components, re-exports | deny |
| `tools/cook` | `nadir-cook` | Offline asset pipeline (library + CLI) | deny |
| `tools/studio` | `nadir-studio` | The studio, a desktop tool for making a game (M12): its shell, theme and fonts, and a project's cook, assets, imports, broken references and previews so far | deny |
| `xtask` | `xtask` | Build automation: CI checks, goldens, packaging | deny |
| `games/sandbox` | `sandbox` | The game that drives requirements | deny |
| `games/fleet` | `fleet` | The second game, of ships in space (ADR-0104): a ship flown by hand against waves of raiders, and refitted from its hold; its assets in `games/fleet/assets/` (ADR-0120), and in their `data/` the tables of its ships, weapons, items and skills (ADR-0138) | deny |
| `bench` | `nadir-bench` | Own micro-benchmark harness and benches; the audio soak (`soak`) | deny |

## Commands (verify one exists before relying on it)

| Command | What it does |
| :- | :- |
| `cargo xtask ci` | Runs fmt check, clippy (`-D warnings`), `cook`, tests, `deps`, `layers`, `crates`, `unsafe-audit`, `headers`, `workflows`, `release-no-dev`, `features`: the full PR gate |
| `cargo xtask fmt`, `clippy`, `test`, `cook` | Runs one of `ci`'s checks alone, as `ci` runs it; so does any other check's name below |
| `cargo xtask deps` | Fails if `Cargo.lock` contains any non-workspace package not approved in the policy |
| `cargo xtask layers` | Fails if a crate depends on a crate the dependency matrix forbids |
| `cargo xtask crates` | Fails if a crate that crates.io gets lacks a description, license or repository, or copies of the root's `LICENSE` and `NOTICE` in its folder; is at another version than `nadir_engine`; or depends on a workspace crate crates.io does not get or by another version (ADR-0036, ADR-0037) |
| `cargo xtask unsafe-audit` | Fails if `unsafe` appears outside the allowed crates or lacks a `SAFETY:` comment |
| `cargo xtask headers` | Fails if a source file lacks the Apache-2.0 header of `LICENSE`'s appendix, or has it altered or out of place (ADR-0037) |
| `cargo xtask workflows` | Fails if a GitHub workflow uses an action it is not allowed, pins one by anything but a commit SHA, or gives its token more than it may (ADR-0032) |
| `cargo xtask release-no-dev` | Fails if `nadir-debug` is in the sandbox's or the fleet's dependency tree without the `dev` feature, or either tree turns on the facade's `dev` or `diagnostics` or nadir-platform's `dev` (ADR-0113, ADR-0120) |
| `cargo xtask features` | Fails if a ticked roadmap task belongs to no feature in `docs/features.jsonc`, a feature's `ticked` is not what the roadmap ticks, or the roadmap's tasks are not listed in the order of their numbers |
| `cargo xtask golden [--bless] [--backend gl\|metal]` | Renders golden scenes offscreen and compares them to references |
| `cargo xtask fuzz-smoke [--secs N] [--target T]` | Runs the dependency-free mutation fuzzer over every parser, or over one |
| `cargo xtask cook [--game sandbox\|fleet] [--force] [--watch]` | Cooks `assets/` into `target/cooked/`, skipping the jobs (atlas groups, sounds, data files, LDtk projects) whose files did not change, unless `--force`, and packs all its outputs into `target/cooked/game.kpak`, writing only the files whose bytes changed. Then it cooks the fleet's, `games/fleet/assets/`, into `target/cooked-fleet/`, and the studio's fonts, `tools/studio/assets/`, into `target/cooked-studio/`, the same way (ADR-0120). `--game` cooks that game's assets alone. `--watch` runs `nadir-cook --watch`, which keeps cooking `assets/`, or the game's that `--game` names, in its own process, whenever a file in them changes, until stopped (ADR-0042, ADR-0109) |
| `cargo xtask bench [filter]` | Runs the benchmark harness in release mode; fails if a benchmark's median is over its limit, which the storm of asset loads has (`asset_storm_1k`, ADR-0133) |
| `cargo xtask soak --audio [--minutes N] [--silent]` | Plays 32 random voices and music through the audio device for `N` minutes (10), in release mode, and reports underruns, late callbacks, the mix's p99 and the memory; fails on an underrun, a late callback, a lost device or a sound not handed back. It plays sound: `--silent` gives the device silence, and `NADIR_ALSA_DEVICE=null` plays nothing on Linux (ADR-0052) |
| `cargo xtask dist [--out DIR]` | Builds this machine's release files into `target/dist`: runs the laid-out programs, then packs the archive and, on Linux, the `.deb`s (needs `dpkg-dev`; ADR-0036), and keeps the programs' symbols: on Linux it ships the programs stripped by `objcopy`, keeping them as built in `nadir-<version>-<target>-symbols.tar.gz` (ADR-0096), and on Windows packs the programs and their PDBs into `nadir-<version>-<target>-symbols.zip` (ADR-0098) |
| `cargo xtask symbolicate REPORT [--symbols DIR]` | Prints a crash report with each frame's function, file and line, from the report's symbols archive in `DIR` (`target/dist`): a Linux report's read by binutils' `addr2line` (ADR-0096); on Windows, a Windows report's, or a crash dump's comment and the stack of its thread that crashed, read by the Windows SDK's cdb (ADR-0098); refuses a macOS report, one with no load address, or a Windows one away from Windows, saying why |
| `cargo xtask site [--out DIR]` | Builds the site into `target/site`, or a new, empty or earlier `DIR`: the home page, Features, Demos and Plans (captures, videos, the Linux download, the roadmap), Instructions, Architecture (every diagram of `diagrams/`, drawn as SVG), and the sitemap (needs EGL and GStreamer; ADR-0088) |
| `cargo run -p nadir-studio [-- --project PATH]` | Runs the studio (opens a window) on a project folder, one with an `assets` folder, or on the last one, and runs `nadir-cook --watch --report` on the project as a process of its own. It draws in its cooked fonts, and takes the cook beside its program or else the workspace's release build: run `cargo xtask cook` first |
| `cargo run -p fleet [--features dev] [-- --schedule parallel]` | Runs the fleet game (opens a window, and on Linux the audio output): a ship flown by hand, with WASD or the arrows, Space for its turrets and Shift for its beam, against waves of raiders. Tab opens the refit screen, with the ship's stats, and holds the battle still. It reads its cooked assets from `target/cooked-fleet`: run `cargo xtask cook` first. With `dev`, F1 shows the engine's stats and F4's window the overlay `headings`. `--schedule parallel` runs its systems at the same time where they use different data (ADR-0128), and `serial`, the default, one after another |
| `cargo run -p sandbox [-- --schedule parallel]` | Runs the sandbox game (opens a window, and on Linux the audio output). It draws the cooked sprites: run `cargo xtask cook` first, which `cargo xtask ci` also does, as the sandbox's tests need them too. It takes `--schedule` as the fleet does |
| `cargo dev` | Runs the sandbox with its `dev` feature (an alias in `.cargo/config.toml`): a development build, which reads the loose cooked files, not the pack, reloads those that change, and render's shaders, while it runs (with `cargo xtask cook --watch` beside it), shows a missing asset's placeholder, and logs how often the frames allocate |
| `make release VERSION=v<version> [DRY_RUN=1]` | For maintainers, never agents (rule 7): checks that HEAD is on `main` at that version, then tags it and pushes the tag, which starts the release workflow (`docs/05-release.md`) |

`xtask` never uploads, publishes or signs with real credentials. Publishing
happens only in CI: the release workflow (`.github/workflows/release.yml`,
ADR-0036), and the demo page's workflow (`.github/workflows/pages.yml`,
ADR-0029).

## Conventions

- **Toolchain and edition:** Rust edition 2024, stable toolchain pinned in
  `rust-toolchain.toml`. In edition 2024, `extern` blocks must be written as
  `unsafe extern "C" { ... }`.
- **Coordinates:** world space is +X right, **+Y down**, which matches tile
  editors and screen space. Units are pixels at zoom 1. Angles are radians;
  positive rotation is clockwise on screen.
- **Time:** simulation runs at a fixed 60 Hz tick. Rendering interpolates
  between the last two ticks.
- **Errors:**
  - Each crate defines its own error enum implementing `Display` and
    `std::error::Error`.
  - No `unwrap()` in library code (`clippy::unwrap_used` is denied outside
    tests). Use `expect("why this cannot fail")` only for real invariants.
- **Logging:** use the `nadir_core::log` macros (`error!`, `warn!`,
  `info!`, `debug!`, `trace!`). `print!`/`eprint!` are denied in library
  crates.
- **Allocation:** no per-frame heap allocation in steady-state render, ECS
  iteration, audio callbacks or collision. Reuse buffers. The dev allocation
  counter (see `docs/04-quality.md`) checks this.
- **Docs:** every `pub` item has a doc comment (`missing_docs` = warn, `-D` in
  CI). Follow `.claude/rules/writing.md` when writing docs or doc
  comments: plain but exact wording, terms explained on first use, and
  American English. Then reread the draft as a second-year computer
  science student and as a senior engineer.
- **License headers:** every source file (Rust, GLSL, scripts, the site's
  HTML, CSS and JS, the `Makefile`, the Dockerfile, the workflows) starts
  with the Apache-2.0 header from `LICENSE`'s appendix, in its comment
  syntax. It goes after a shebang, an HTML doctype or a GLSL
  `#version 330 core`, which nadir-gfx requires on line 1. A new file gets
  it too (`cargo xtask headers` checks). A new crate for crates.io gets
  copies of `LICENSE` and `NOTICE` in its folder (`cargo xtask crates`), and a
  `README.md` of its own, in the shape the others have, whose examples
  `src/lib.rs` tests (ADR-0039).
  `NOTICE` holds only what a license requires there; anything else not
  ours keeps its own license and notice beside it, as the RFC 8259
  examples do in `crates/codec/tests/json.rs` and the RFC 4180 ones in
  `crates/codec/tests/csv.rs` (ADR-0037).
- **Tests:**
  - Unit tests live in `#[cfg(test)] mod tests` beside the code.
  - Integration tests live in each crate's `tests/`.
  - Golden images live in `tests/golden/`.

## Definition of done for a roadmap task

1. Every acceptance criterion for the task in `docs/roadmap.md` is met.
2. The task's verification commands were run. Report each command and its
   real result.
3. The checkbox is ticked only after steps 1 and 2.
4. Docs are updated if behavior or design changed. If a decision changed,
   add an ADR in `docs/decisions.md`. A ticked task belongs to a feature in
   `docs/features.jsonc`, which the demo page lists: add it to one, or
   describe a new one, and rewrite the feature's summary for what is built
   now and update its `ticked` (`cargo xtask features` checks).
5. The final message summarizes:
   - changes and files affected
   - validation performed
   - checks not run, and why
   - assumptions
   - unresolved issues and residual risks
