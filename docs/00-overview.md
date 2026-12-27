# 00 — Overview

## Purpose

Nadir is a 2D engine specialized for top-down games: action-adventure,
farming/life sims, twin-stick shooters, small-scale tactics. It is built in
Rust for Windows, macOS and Linux, almost entirely from first principles.

It is developed alongside one real game (`games/sandbox`, later the shipping
title). The rule is: **the game pulls features in, the engine never pushes
them.** A subsystem is not "done" until the sandbox uses it. From M14, a
second, small game, `games/fleet`, a single-player space fleet game, pulls
in what top-down space games need, such as rotation, polygon hit shapes,
effects, a game UI toolkit and a campaign map, as the sandbox pulls in the
rest (ADR-0104).

## Goals

1. Ship a commercial-quality top-down game on Windows, macOS and Linux.
2. Own the entire stack above the OS and GPU driver, so that any bug can be
   understood and fixed in-house.
3. Keep the engine small enough for one or two engineers to hold in their
   heads. As an estimate, about 35–45k lines of Rust at M11.
4. Fast iteration: hot reload of textures, data, levels, shaders and audio in
   dev builds.

## Non-goals

- Web/WASM, Android, iOS, consoles (ADR-0001).
- 3D rendering of any kind; skeletal animation; rigid-body physics (ADR-0011).
- A general-purpose editor. Levels are authored in LDtk; sprites in Aseprite
  or any PNG tool (ADR-0012). The studio planned for M12 manages assets,
  edits LDtk projects and launches the game as a demo for bug reports
  (ADR-0070). A game's scripts, and mods of a game, are to be written in
  Cargobay, the user's own integrated development environment, a program
  of its own that is to be integrated with the engine (ADR-0087).
- Networking/multiplayer. Not in scope; it would require a new ADR because it
  changes simulation determinism requirements.
- Scripting languages other than Lunaferra's. Gameplay is Rust, scripts in
  Lunaferra's language, derived from Lua 5.5 (run by Lunaferra, the user's
  own interpreter in Rust, which ships inside the engine), and data files
  (ADR-0075, ADR-0079, ADR-0082, M13).
- Native Wayland, which waits in the roadmap's backlog (ADR-0009).

## Performance budgets

These are the numbers we test against. "Min-spec" is the slowest machine we
promise to support. No min-spec machine is named yet: record one here
before M11.5 measures every budget on it.

| Budget | Target |
| :- | :- |
| Frame rate | 60 fps sustained at 1920×1080 on min-spec |
| Min-spec GPU class | Integrated GPU, about 2018 (e.g. Intel UHD 620); must support OpenGL 3.3 core |
| Sprites on screen | 10,000 at 60 fps on min-spec, ≤ 30 draw calls |
| Particles | 20,000 alive at once at 60 fps on min-spec, on top of the 10,000 sprites; moved and packed in ≤ 2 ms per frame; one draw call per emitter and atlas page (ADR-0122) |
| Simulated entities | 5,000 active entities with collision at 60 Hz, ≤ 4 ms per tick on min-spec |
| Game UI | 500 widgets of the UI toolkit laid out and replayed in ≤ 0.5 ms a pass on min-spec, without the renderer's glyphs and batches (ADR-0131) |
| Frame-time spikes | 99th percentile frame ≤ 20 ms during gameplay |
| Cold start to menu | ≤ 2 s from SSD |
| Level load | ≤ 500 ms for a 256×256-tile level |
| Audio latency | ≤ 50 ms trigger-to-speaker; zero underruns in a 10-minute soak |
| Steady-state allocations | 0 heap allocations per frame in render, ECS iteration, audio callback, collision |
| Shipped binary | ≤ 15 MB per platform (excluding assets) |

## Assumptions

Revisit these if any turns out to be wrong.

- One or two engineers, with an AI coding agent doing much of the
  implementation under review.
- Single-player only.
- Pixel-art-friendly rendering is the default. Smooth (non-pixel) scaling is
  supported but secondary.
- OpenGL 3.3 core remains available on macOS for the near term. The Metal
  backend (M10) removes this risk.
- Content creators use LDtk for levels and Aseprite, or any tool that exports
  PNG plus JSON, for sprites.
- Desktop machines have at least 4 GB RAM, a dual-core CPU and an SSD.

## Scope estimate

Sizes are rough line-count estimates for planning, not commitments.
S ≈ <1k lines, M ≈ 1–3k, L ≈ 3–6k, XL ≈ 6k+.

| Area | Size | Why |
| :- | :- | :- |
| `sys` bindings (all OSes) | L | Hundreds of declarations, mostly mechanical, each needs layout tests |
| `platform` Windows | L | Win32 window, input, WGL, WASAPI, XInput, DPI, modal-loop handling |
| `platform` Linux | L | X11, EGL, ALSA, evdev gamepads, inotify hotplug |
| `platform` macOS | L | Objective-C runtime glue, Cocoa, NSOpenGL/CAMetalLayer, AudioUnit, GameController |
| `gfx` GL 3.3 backend | M | Small RHI, function loader, state cache |
| `gfx` Metal backend | M | Same RHI over objc messaging |
| `codec` | M | inflate, PNG, QOI, QOA, WAV, LZ, JSON, Adler-32 |
| `ecs` | M | Sparse sets, queries/joins, resources, events, commands, schedule |
| Threads | L | A job pool in `core`, background jobs that land on a fixed tick, a world threads can share and a parallel schedule in `ecs`, and the facade's choice of schedule (M22, ADR-0128) |
| `render` | L | Batcher, sort keys, tilemaps, camera, text, debug draw; from M14 to M19, blend modes, particles, strips, views in the UI, the native-resolution camera, post-processing and lighting (ADR-0104) |
| `audio` | M | Mixer, voices, buses, resampler, streaming |
| `assets` | M | Handles, storage, VFS, pack format, hot reload, worker pool |
| `collision` | L | Shapes, spatial hash, move-and-slide, queries, pathfinding; from M14 to M19, rotated polygons, steering and graph routes (ADR-0104) |
| `scene` | M | Reflection macro, prefabs, level import, saves, states |
| `script` | S | A wrapper over Lunaferra, the user's own language and interpreter in Rust, derived from Lua 5.5: a state with its caps, seeded random numbers, the engine's log and tracebacks, and tests of what Nadir needs from it; Lunaferra builds the interpreter (ADR-0079) |
| `debug` | L | Immediate-mode UI, inspector, console, profiler |
| Game UI toolkit | L | Layout, widgets, scrolling, drag and drop by pointer and pad, tooltips, styles (M16), in the facade or a crate of its own, as M16.1 decides (ADR-0104) |
| `stats` | M | Stats with modifiers, stacking rules, caps and expiry (M17.5, ADR-0104, ADR-0137) |
| `rules` | M | Rule tables, matching, commands and scoped memory for encounters and dialog (M18.8, ADR-0104) |
| Mods | L | Mounts in load order, a manifest, hooks and data changes in Lunaferra files, mod packs, saves that record their mods (M20, ADR-0105), across `assets`, the cook, `scene`, the facade and `script` |
| `cook` | M | Atlas packer, importers, pack writer, incremental cache |
| `xtask` + harnesses | M | CI checks, golden tests, fuzz smoke, packaging |

The biggest risk is not any one subsystem. It is **breadth of OS surface**:
three windowing systems, three audio APIs, three gamepad APIs and two GPU
APIs, all through hand-written bindings. The roadmap reflects this. Linux
lands first (it is where CI and agents run), then Windows, then macOS. Every
binding gets layout tests.

## Top risks and mitigations

| Risk | Mitigation |
| :- | :- |
| Hand-written FFI has subtle ABI or layout bugs | Bindings only in `sys`; `size_of`/`align_of` asserts against values taken from official headers; safe wrappers in `platform`; `/add-ffi-binding` skill enforces the procedure |
| Apple removes OpenGL | Metal backend at M10; RHI designed for both from day one; pull M10 earlier if Apple announces removal |
| Wayland-only systems without XWayland | Rare today on desktop distros; native Wayland in the backlog with a written trigger condition |
| Scope creep (editor, render graph, a second scripting language) | Explicit non-goals; anything new needs an ADR |
| Lunaferra is slower than the reference C interpreter, misses one of Nadir's requirements, changes its language again (ADR-0082, ADR-0085), or is not on crates.io when M13.1 is due | Lunaferra's conformance scripts, each checked against the output PUC-Rio Lua 5.5 gives for its Lua twin; Nadir's own tests of ADR-0079's requirements through `nadir-script`; every difference listed in `docs/subsystems/script.md`; exact pins, each update a change of its own; an early crates.io release of the crates Nadir links, after Lunaferra's M4 and before its JIT and tools, asked for so that M13.1 need not wait for Lunaferra's last milestone (ADR-0086); a scripting budget set in M13.8 and measured on min-spec in M11.5; the reference C interpreter as the register's fallback (ADR-0075, ADR-0079) |
| Untrusted file parsing (saves, mods, downloaded content) | Runtime loads only simple formats; every parser fuzzed; size and allocation caps; Lua scripts, which are code, run with no access to files, the OS or the clock, under memory and time caps that also bound a table lookup's probe steps, so crafted keys cannot stall a tick, and their compiler is fuzzed, in Lunaferra and through `nadir-script` (ADR-0075, ADR-0079, ADR-0080) |
| Gamepad diversity | XInput, evdev and GameController cover mainstream pads; HID-level support is backlog |
| The game UI toolkit (M16) is the largest of the space fleet milestones' pieces, and the fleet game's screens wait on it | Grown from the menu kit's immediate-mode model (ADR-0076), not a new retained design; split into four tasks that each leave the menus working; a 500-widget screen timed in M16.2, with a budget set in M16.4 |
| Every new shader program (strips, post-processing, lights) needs a twin in MSL, Metal's shading language, so effects cost more than their GLSL | Fixed programs the engine owns, with no shaders written by games; M10.3 writes the twins of programs that come before it, and each later program's task writes its own, checked by the parity test (ADR-0104) |
| Mods freeze data tables, prefabs and the script API as a public interface | Mods wait until scripting and the space fleet milestones have settled those formats (M20, ADR-0105); a mod states the game versions it supports; saves record their mods and keep a missing mod's data aside (M20.6) |
| The parallel schedule (M22) gives a world that differs from the single-threaded one's, or hides a race the tests miss | Systems declare the types they read and write, and a borrow outside them panics; commands apply in insertion order, and spawning counts as access; chunk sizes depend on the data, never on the number of cores; a seeded property test, the facade's determinism test and both games' replays run under both schedules on every OS (M22.5 to M22.7, ADR-0128) |
