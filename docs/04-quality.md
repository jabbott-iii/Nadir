# 04 — Quality: testing, checks, CI

Because we write our own bindings, codecs and graphics backends, testing has
to do the job that "battle-tested crate" would otherwise do. Every harness
below is our own code (dependency policy items 26–28).

## Test layers

| Layer | Where | Runs in | What it catches |
| :- | :- | :- | :- |
| Unit tests | `#[cfg(test)]` beside code | `cargo test` on all OSes | Logic errors in math, codecs, ECS, collision, the mixer, and the game's sound through it, rendered offline |
| Layout tests | `nadir-sys` tests | `cargo test` on each OS | FFI struct size/alignment/offset mismatches |
| Property tests | `nadir-core::testing::check` | `cargo test` | Edge cases: collision never leaves overlap, codecs round-trip, sort keys monotonic |
| Integration tests | `crates/*/tests/` | `cargo test` | Cross-module behavior (asset load → GPU upload with the headless device) |
| Golden-image tests | `xtask golden`; scenes in the GL test binaries and the facade's, the studio's and the sandbox's unit tests, references in `tests/golden/` | Linux CI (llvmpipe); Windows and macOS locally before release | Rendering regressions, backend divergence |
| Determinism tests | `crates/engine/tests/determinism.rs`, `threads.rs` for the same hashes with any number of worker threads, `modes.rs` for a campaign that goes from one of its own modes to another, and `drags.rs` for a UI's drags replayed as player commands | `cargo test` | Replays producing different world state |
| Fuzz smoke | `xtask fuzz-smoke` | CI (30 s a target); the nightly workflow (30 minutes a target, ADR-0099) | Panics, hangs, huge allocations in parsers |
| Soak tests | `xtask soak --audio` (M6.9; manual or nightly) | Real hardware | Audio underruns and late callbacks, the mix's time, memory growth, sounds the mixer never hands back |
| Benchmarks | `nadir-bench` | Manual; not yet in the nightly workflow, which only fuzzes (ADR-0099) | Performance regressions versus the stored baseline, and a median over its benchmark's limit (ADR-0133) |

## Own harnesses

### Property testing — `nadir_core::testing`

```rust
/// Runs `property` on `cases` inputs generated from a seeded PCG32. On
/// failure, panics with the seed and case index so the failure can be
/// replayed exactly.
pub fn check<T: std::fmt::Debug>(
    name: &str,
    cases: u32,
    generate: impl Fn(&mut Pcg32) -> T,
    property: impl Fn(&T) -> Result<(), String>,
);

/// The same, for inputs with a natural size. `generate` also receives a
/// size from 0 to `MAX_SIZE` (100), which grows over the run.
pub fn check_sized<T: std::fmt::Debug>(
    name: &str,
    cases: u32,
    generate: impl Fn(&mut Pcg32, u32) -> T,
    property: impl Fn(&T) -> Result<(), String>,
);
```

- The default seed comes from `NADIR_SEED`, or else from a fixed value, so
  runs are reproducible.
- `nadir-platform`'s tests of a device that does not exist and of a
  format the device refuses make alsa-lib print its own `ALSA lib ...`
  lines to stderr, which the test harness does not capture: they are
  meant, and say nothing of a failure.
- `NADIR_EXPECT_GL_RENDERER`, when set and not empty, makes the headless
  OpenGL tests of `nadir-platform`, `nadir-gfx`, `nadir-render` and the
  facade fail unless the renderer's name contains it (`llvmpipe` in CI).
  Otherwise they log the renderer and take any. Where there is no
  offscreen context, because `nadir-platform` cannot make one yet (macOS,
  until M2.7) or the driver has no OpenGL 3.3 core context
  (`PlatformError::GlTooOld`, as on CI's Windows runners: ADR-0091, the
  user's choice to skip rather than bring Mesa), the platform, gfx and
  render tests skip, the facade's steady-frame test runs without drawing,
  and its offscreen-frame tests (`App::offscreen`, ADR-0029) return early,
  but only while the variable is unset.
  - The facade's tests are behind its `dev` feature, not `headless-test`,
    so `cargo test -p nadir_engine --features dev` on Linux needs EGL and an
    OpenGL 3.3 driver.
- Running the property tests with random seeds each night, printing the
  seeds used, has no task yet: the nightly workflow only fuzzes
  (ADR-0099).
- Shrinking is deliberately minimal, and only `check_sized` does it: the
  harness retries a failing case at every smaller size and reports the
  smallest size that still fails.
- A property or generator that panics is reported like any other failure,
  with its seed.

### Golden-image tests

- A scene is a test in the OpenGL test binary of the crate that draws it
  (ADR-0017), or, for the facade's, in its unit tests behind `dev`, where
  the debug UI is (ADR-0058). It draws into an offscreen render target of fixed size, e.g.
  320×180, and checks a few of its pixels.
  - The `gfx` scenes, from M2.4, draw through the `gfx` API, in
    `crates/gfx/tests/headless/golden.rs`: clear, textured quad (nearest,
    linear, and repeat through an indexed draw), alpha blend (every blend
    mode but `Opaque`), 1000 instanced quads, scissor and viewport, and the
    render target round trip.
  - The `render` scenes, from M3.3, draw through the `render` API, in
    `crates/render/tests/headless/golden.rs`:
    - `y_sort`: a person behind a tree and one in front, a flipped sprite, a
      ground decal, and a missing texture's placeholder
    - the upscale of a 64×36 image, with a dot in each corner, at three
      output sizes: `upscale_320x180` (an exact fit),
      `upscale_300x200` (bars all round) and `upscale_333x147` (bars of
      uneven widths)
    - `tile_layers` (M4.5): a ground layer across a chunk edge, with
      flipped tiles and animated water at time 0, a decal on it, a tall
      tile between two people, a roof layer over a third, and a failed
      tile set's placeholder
    - `animated_tiles_0ms` and `animated_tiles_350ms` (M4.5): four
      animated or flipped tiles at two fixed times, one of them wrapping
      past the tile set's last tile
    - `text_alignment` (M7.2): a pixel font's text aligned left, in the
      middle and right in a box, over a panel at its depth; a paragraph
      wrapped and kerned, with a glyph left of its block; a color run; the
      fallback for a missing character; a glyph with a black ring in its
      own colors and as a mask; and a text placed by its middle
    - `ui_pass` (M7.3): the UI over a 64×36 image upscaled by 2 into
      151×91, with bars of uneven widths: in pixel UI, a panel and its
      label, a text clipped through a glyph, and a sprite cut at the
      image's corner; at a free scale of 3, pushed later, a panel over a
      pixel-UI sprite and over the bars, with its label
    - `blend_modes` (M13.5, ADR-0118): a row for each blend mode, alpha,
      additive and multiply, over a dark half and a light half, each with
      a world sprite, a yellow text and a UI sprite; the sprites' texels
      are clear black, clear white, and opaque orange and blue
    - `particle_burst` (M14.3, ADR-0123): four additive particles of a
      two-frame clip, y-sorted in front of one sprite and behind a post
      that hides one, and above, in layer 1, a particle at a fixed depth
      in front of a sprite at that depth
    - the strips (M14.4, ADR-0124), each strip moved whole onto the pixel
      grid by its first point: `strip_joins`, a right angle and a zigzag
      mitered, a sharp V beveled, a line narrowing from 7 pixels to 1, and
      a texture repeated along a strip; `strip_thin_lines`, lines 1 pixel
      wide at zoom 1 (across, down, at 45° and at 1 in 3, one off the
      grid, a rectangle's outline and a right angle) and one 3 wide; and
      `strip_arcs`, circles 1 and 3 wide, a quarter arc with a texture
      stretched along it, a ring, a half-disc sector, a hexagon, a
      rectangle's outline 3 wide, and a disc in the UI

    Each sprite is drawn at a whole number of pixels per texel, with its
    corner on a whole pixel, so that every GPU draws it alike.
  - The facade's scenes, from M7.6, draw through `App::offscreen` in its
    unit tests behind `dev`, in `crates/engine/src/debug_ui/golden.rs`:
    - `debug_window`, two debug windows at a free scale of 1 in the
      engine's font over a game's UI box: `Tools`, behind, with a label, a
      checkbox, two sliders, a text field, two buttons in a row, a
      separator, a combo and a tree node, too tall for it, so that it
      shows a scrollbar; and `Stats`, collapsed, in front (ADR-0058). It
      has no plot, whose lines are rotated sprites.
    - `trail` (M14.5, ADR-0125): a trail 30 ticks long and 8 pixels wide
      behind an entity that turns a right-angled corner, drawn half way
      between two ticks, with a square in front where the entity is
      drawn: it narrows and fades to nothing, mitered at the corner.
    - `ui_widgets` (M15.2, ADR-0129): a reference screen of the game UI
      toolkit's widgets at 1 pixel a unit in the engine's font, in a
      panel nine-sliced from a frame of 12 texels: tabs, colored text,
      text that wraps, text with icons, an image, progress bars, buttons
      framed by a second nine-slice, a toggle, a slider, a list scrolled
      part way, its rows clipped, and a text field being edited.
    - `world_views` (M15.5, ADR-0132): a panel of the toolkit's with two
      views of the world: a map that draws only the layer of its icons,
      twice as large, over the panel's own ground, and leaves out a slab
      of another layer; and the ship from close by, over a ground of its
      own; with the main camera's world beside the panel.

    `cargo xtask golden` runs `cargo test -p nadir_engine --features dev
    --lib -- golden::` for them, after the gfx and render scenes.
  - The studio's scenes, from M12.1, draw through `App::offscreen` in its
    unit tests, in `tools/studio/src/golden.rs`, at 800×480 and 1 pixel a
    unit, in its theme and cooked fonts, on a fixed project path:
    `studio_shell`, the shell at rest, and `studio_palette`, the command
    palette open by Ctrl+Shift+P on the query `tog`, the first of its two
    matches picked (ADR-0108). They draw nadir-debug's theme, which the
    facade's `debug_window` draws at its defaults. `cargo xtask golden`
    runs `cargo test -p nadir-studio --lib -- golden::` for them, after
    the facade's; they need the studio's cooked fonts, which
    `cargo xtask cook` makes and CI's `cargo xtask ci` makes before
    `cargo xtask golden`.
  - The sandbox's scenes, from M15.1, draw its menus through
    `App::offscreen` in its unit tests, in `games/sandbox/src/golden.rs`,
    at 480×270 in its cooked font, three ticks after each page opens on
    the main menu: `menu_main`, `menu_display`, `menu_audio` and
    `menu_controls`. They were drawn by the menu kit before it moved
    onto nadir-ui's layout, and show that the move changed no pixel
    (ADR-0127). `cargo xtask golden` runs
    `cargo test -p sandbox --bin sandbox -- golden::` for them, last;
    they need the sandbox's cooked assets, from `cargo xtask cook`.
  - A scene is defined with the `scene!` macro, which names it after its
    test, and saves its pixels before its own checks can fail it.
- Readback uses `glReadPixels` or Metal `getBytes`, flipped to a top-left
  origin.
- `cargo xtask golden` empties `target/golden/`, then runs the scene tests
  with `NADIR_GOLDEN_DIR` set to `target/golden/rendered/`. Each scene
  writes its pixels there as `<scene>.pam` (Netpbm PAM, RGBA8), with the
  renderer in a `# renderer` comment. Without the variable, as under
  `cargo xtask ci`, the scenes draw and check but write nothing.
- xtask compares each scene with `tests/golden/<scene>.qoi`, which is
  encoded with our own QOI encoder.
  - References are generated with the GL backend, on llvmpipe, as CI draws
    them. `--bless` refuses any other renderer.
  - `--backend metal` is to render with Metal and compare against the same
    references, from M10.4. Cross-backend parity is the point. Until then
    the command takes only `--bless`.
  - A scene may carry a per-backend override (`<scene>.metal.qoi`) only with
    a recorded reason. Until M10.4 such a file is listed and skipped. Any
    other name with a dot, such as a copied `<scene>.actual.qoi`, fails the
    run.
  - Every scene of a run must come from one renderer, and from the one
    `NADIR_EXPECT_GL_RENDERER` names, if it is set.
- Tolerance: per-channel difference ≤ 2 (alpha included), and at most 0.1%
  of pixels may exceed it: 57 of the 57 600 in a 320×180 scene.
- A scene fails when it has no reference, its reference has another size
  or cannot be decoded, or it is over the tolerance. A reference that no
  scene drew fails too: its scene is gone, its test failed before it saved
  (on a GL error, say), or the tests skipped for want of an offscreen
  context.
- On failure, write `target/golden/<scene>.actual.qoi`, and for a scene
  over the tolerance `<scene>.diff.qoi`: magenta where a pixel is over,
  and elsewhere the reference in dim gray, opaque throughout.
- If the scene tests fail, xtask still compares what they drew and writes
  the images, then fails. A scene whose own pixel checks fail, or whose
  renderer is not the one asked for, has saved its pixels first. One that
  stops earlier, on a GL error, has saved nothing, and its reference is
  reported as not drawn.
- `cargo xtask golden --bless` writes the reference of every scene that
  fails, and keeps those within tolerance byte for byte, so blessing
  on another machine does not churn them. It blesses nothing when the scene
  tests fail, and it cannot mend a reference without a scene: remove that
  file by hand. Run it only after a human has looked at the images.
- The exit status is 0 when every scene matches (or, with `--bless`, now
  does), 1 otherwise, and 2 for a command line not understood.
- Commands, where libglvnd also has NVIDIA's EGL:

  ```text
  __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json \
  LIBGL_ALWAYS_SOFTWARE=1 NADIR_EXPECT_GL_RENDERER=llvmpipe cargo xtask golden [--bless]

  __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/10_nvidia.json \
  NADIR_EXPECT_GL_RENDERER=NVIDIA cargo xtask golden
  ```

  Without the first variable, `LIBGL_ALWAYS_SOFTWARE=1` does not choose
  llvmpipe there: NVIDIA takes the surfaceless platform.

### Determinism

- A recording is an initial seed plus the per-tick `ActionState` stream.
  As built (M4.7, ADR-0025), the seed is the test's constant `SEED`,
  written as the `seed` line of `hashes.txt` and checked against it; the
  stream is `replay.nrpl`.
- The test, `crates/engine/tests/determinism.rs`, runs a game of its own
  built from the facade's public API (the sandbox is a binary crate): a
  player, 200 walkers on a grid of tiles, triggers and pickups, all from one
  seeded `Pcg32`. The walkers spin as they walk, and every tenth carries a
  flag that turns with it and swings, the first with a pennant on its flag
  (M13.1): a replay of turning entities and their turned children.
- Before each tick, and after the last, it hashes the world
  (`TypeRegistry::hash_world`: reflection, a byte form, FNV-1a 64), whole
  and by type. It compares the sequence with the stored one in
  `crates/engine/tests/determinism/hashes.txt`:
  - for a live run of a scripted input in frames of mixed lengths, which
    must also record `crates/engine/tests/determinism/replay.nrpl` byte for
    byte, and must match a second live run in the same process;
  - for that replay, played in frames of one tick, of seven (whose last
    runs live ticks after the replay's end) and of other mixed lengths
    (`App::play_replay`);
  - for that replay at twice real time, and at a `SimSpeed` that changes
    every frame, so that some frames run no tick and some the 32 that a
    frame may (M18.1);
  - for that replay under the parallel schedule, with 1 worker and with 4
    (M16.8). The game's systems declare the types they use, but for the one
    that hashes the world, which runs alone;
  - for that replay fast-forwarded, a tick a frame, for 1 ms of each frame,
    and all in one (M18.2).
- A run played live while its `SimSpeed` changes every frame records a
  replay that reaches that run's hashes in real time, and at other speeds
  (M18.1). So does a run with a fast-forward in it, in real time (M18.2).
- The game left alone, with nothing pressed, reaches the same hash after
  every tick whether its ticks are played live or fast-forwarded, on each of
  the three budgets above, with no workers and with 4 (M18.2). These two
  tests compare runs of one build, so nothing is stored for them.
- `crates/engine/tests/modes.rs` records a campaign of 1,200 ticks that
  changes its mode often, pauses, loads a level and loads four saves (M18.3).
  Its enter systems ask for much of that, such as the pause that each battle
  opens with. At each tick, its replay must meet the same state, the same mode
  and the same hash of the world: at three pacings of the frames, each under
  the serial schedule and under the parallel one with 1 worker and with 4, and
  in fast-forwards on three budgets. It compares runs of one build, so nothing
  is stored for it.
- `crates/engine/tests/groups.rs` plays two games of groups of entities, with no
  input (M18.4). In one, a map sleeps through a battle that has a group and a
  level of its own, is saved as it begins, and is loaded once. Each tick must
  find the same places, trigger events, mode, levels and hash at three pacings
  of the frames, under both schedules. In the other, the ships of three groups
  stop and start by turns, and what they come to after each turn must be the
  same under both schedules. Nothing is stored for these either.
- Both games' replay tests run under both schedules too (M16.9): a replay
  recorded under either gives the same world hashes under the other, with 4
  workers. The tests record what they play, so no hash is compared between
  two systems.
- The runs are headless: `App::update` with no window. Every frame stage
  runs, logs go to the standard error, and no asset load finishes.
- `NADIR_BLESS=1 cargo test -p nadir_engine --test determinism` writes the
  fixtures, after it checks two live runs alike and their replay at three
  pacings.
- Scope: the same build. One hash file serves Linux, Windows and macOS for
  the test's game, which keeps the rules of ADR-0025:
  - no `sin`, `cos`, `atan2` or the like of the platform's in tick systems:
    nadir-core's own `math::sin_cos`, and `Vec2::rotate`, which turns by
    it, give the same bits everywhere, and `nadir::parent_offsets` turns
    children by them (ADR-0106);
  - no iteration of `FastHashMap` or `FastHashSet`, whose order is fixed
    per target only;
  - no state set by a zero's sign or a NaN's bits.
  Games that break them are deterministic on one system only, as the
  sandbox's stress scenes are. Cross-system float determinism is not a
  goal for games (single-player).
- A game's UI replays only through the actions and player commands: what
  the pointer, the wheel or typed text change in the game is sent as a
  `PlayerCommand`, which a recorder made by `InputRecorder::with_commands`
  (replay format version 2) records (M15.3, ADR-0130).
  `crates/engine/tests/drags.rs` records a session of drags in a UI by
  the pointer and the keys, and checks that its replay, over other live
  input, holds each tick's state.
- A game replays alike at any frame rate only if its frame systems write
  no reflected state and spawn or despawn nothing, and its tick systems
  read nothing that frames set (an `Animator`'s time, the `Sprite` fields
  `nadir::animate` writes, `TickStats`, `SimLag`, or a `SimSpeed` that a
  frame system changes). The engine's `nadir::sound` keeps
  to it: the marker it puts on the emitters it plays is not reflected
  (ADR-0051). Such a game also asks for its states, modes, saves and loads in
  tick systems, or in the enter and exit systems of a state or a mode, whose
  requests the engine makes before the next tick (ADR-0143). Where a frame
  system asks for one, the tick at which the engine makes it depends on the
  frames.
- Each new reflected type, or change to the simulation's results, changes
  the stored hashes: bless them again, and say why.

### Fuzz smoke (stable Rust, no dependencies)

- `xtask fuzz-smoke --secs 60` loads `fuzz/corpus/<parser>/` seeds.
  - `--secs N` is the time for **each** target (default 60).
    `--target NAME` runs one target instead of all of them.
  - Every seed runs unchanged first, even with `--secs 0`. After that each
    input is a random seed with 1 to 16 random mutations.
- Mutations: bit flips, byte insert/delete, splice, length-field tweaks,
  "interesting" integers (0, 1, 255, 65535, `u32::MAX`).
- The fuzzer runs in the `xtask` profile, which `cargo xtask` builds with:
  the dev profile at `opt-level = 3`, so debug assertions and overflow
  checks stay on. It makes 3 to 15 times as many inputs a second as the
  dev build, depending on the target: `klz` about 3, which compresses
  each input; `png` about 15 (94,798 against 6,453; ADR-0028).
- Each mutated input goes to the parser inside `catch_unwind`, with a
  watchdog for hangs and the allocation counter for blow-ups.
  - A panic does not stop the run. Panics raised at the same source
    location count as one finding.
  - A hang is an input the target does not finish within 2 s. In M5.2's
    run of 300 s a target, on a machine busy with other work, the slowest
    input of any target took 61 ms. The slowest valid input there can be,
    a PNG at the 64 KiB input cap that inflates to the `png` target's
    16 MiB of pixels, takes about 325 ms. A hang ends the whole run,
    because the stuck thread cannot be stopped.
  - Each target's report gives its slowest input, its time and its length,
    so that an input heading for a hang shows before it is one.
  - The allocation counter is not wired in. It lives in `nadir-platform`
    (M3.5), which `xtask` may not depend on (the dependency matrix), and
    the user chose on 2026-12-07 to leave it out (ADR-0099). Instead, the
    nightly workflow runs each target under a 4 GiB cap on the fuzzer's
    address space (`ulimit -v 4194304`): an allocation past it aborts the
    run with `memory allocation of <n> bytes failed`. Without the cap, an
    allocation of several gigabytes that is never written to succeeds on
    Linux, which overcommits memory. An allocation below the cap goes
    unseen; the limits review of M11.7 and each parser's tests check
    those.
  - A stack overflow or an aborted allocation kills the fuzzer, and the
    input is then not saved. The seed, which the fuzzer prints, makes the
    same inputs again: run the target with that `NADIR_SEED` under the
    same cap.
- Crashes are saved to `fuzz/crashes/`, which Git ignores, as
  `<target>/panic-<hash>.bin` or `<target>/hang-<hash>.bin`. Only the first
  input of each finding is saved.
  - To see a finding again, or to keep it as a regression test, copy the
    file into `fuzz/corpus/<target>/`.
- The run is reproducible: the seed is fixed unless `NADIR_SEED` is set,
  as for property tests, and it is printed. How far a run gets in its time
  still depends on the machine.
- The exit status is 0 for a clean run and 1 if there is a finding.
- Every parser in `nadir-codec`, `nadir-assets` and the save loader registers
  a fuzz target, and so does the settings loader: `settings`, nadir-codec's
  reader of `settings.jsonc` (M9.3, ADR-0077); the reader of the cook's
  report, `cook_report`, which the studio reads from the cook's process
  (M12.2, ADR-0109); and the readers of the diagnostics channel,
  `diagnostics`, whose lines a demo build of the game and the studio send
  each other (M12.7, ADR-0113).
  - A target may do more than call its parser. One whose format carries
    checksums repairs a copy of each input, so that mutations get past
    them (`png`, `kpak`, `ksav`). One that can check its own answers asserts them, so that
    a wrong answer is a finding too (`inflate`, `klz`, `kbj`, `kpcm`, `ksav`, `csv`), and so does
    one whose reader makes promises its users rely on (`atlas`, `font`,
    `aseprite`, `ldtk`, `level`, `prefab`, `emitter`, `ui_style`, `kpak`,
    `ksav`, `settings`, `cook_report`, `diagnostics`). See
    `docs/subsystems/assets-and-codecs.md`. The save loader's is `ksav`
    (M9.4), nadir-codec's reader of the save file.
- Coverage-guided fuzzing with `cargo fuzz` (policy item 29) was rejected
  on 2026-12-07 (ADR-0099): it is third party, and the smoke fuzzer stays
  Nadir's only fuzzer. Coverage guidance written in-house is in the
  roadmap's backlog.

### Allocation counter (dev)

- `nadir-platform` provides a `#[global_allocator]` wrapper around `System`
  under feature `dev` (`crates/platform/src/alloc_counter.rs`).
  - It counts allocations (reallocations included, as that is how a `Vec`
    grows), deallocations and the bytes asked for, per thread
    (`thread_alloc_counts`) and for the process (`process_alloc_counts`).
  - It sees only Rust's global allocator: C libraries that call `malloc`
    themselves (Mesa, Xlib, EGL) are not counted.
  - On macOS, std's `Mutex` and `Condvar`, and so its `Barrier`, which has one
    of each, allocate when they are first used, not when they are made. So a
    test that counts should use its own once before the count starts, or it may
    fail on macOS alone.
  - Every binary that links `nadir-platform` with `dev` allocates through
    it, so no other crate may declare a `#[global_allocator]`. Turn `dev` on
    only from a `[features]` table or a dev-dependency, never from a normal
    dependency, so that no release build carries it.
- The facade re-exports it under its own `dev`, and keeps the main thread's
  count for the last frame in the resource `FrameAllocs`: from the end of
  the frame before to the end of this one. The sandbox reports it once a
  second.
- The stats overlay (F1 in `cargo dev`, M7.7) shows the last frame's
  allocations and their bytes.
- Tests assert **0 allocations** in steady state:
  - the facade's unit test `steady_frames` in `crates/engine/src/app.rs`
    draws 10,000 sprite entities of its own through the real loop,
    offscreen, for 100 frames (`cargo test -p nadir_engine --features dev`), and
    checks `FrameAllocs` against its own count frame by frame. Since M4.5
    the ground is a tile layer of 64 × 64 cells, a quarter of them
    animated, whose view moves in the warm-up to where four chunks meet:
    the counted frames draw 4 chunks. Since M4.6 the walkers are animated,
    a quarter at each of four points of a looping walk, 100 ms apart, and
    face the way they go;
  - the facade's unit test `steady_ticks` in `crates/engine/src/glue.rs`
    runs 5,000 colliding entities, a tenth of them triggers, with 10
    entities spawned and 10 despawned through commands each tick. It runs
    three identical passes of 28 ticks, frames of two ticks among them,
    and counts the third: movement, triggers and their events, commands
    and drawing (M4.4);
  - the facade's unit test `steady_animation` in `crates/engine/src/glue.rs`
    animates 10,000 sprites, a quarter of them on a clip of 40 ms that
    plays once and that a frame system restarts on `AnimationFinished`. It
    runs three identical passes of 32 frames, of a third of a tick or two
    ticks, and counts the third: 20,000 finishes and their events,
    facings and drawing (M4.6). Its frames have fixed lengths, unlike
    `steady_frames`', whose real-time frames could not place a burst of
    finishes before the counting;
  - the facade's unit test
    `a_steady_frame_of_moving_emitters_a_listener_and_areas_allocates_nothing`
    in `crates/engine/src/sound.rs` moves 40 looped emitters in and out of
    the listener's range, and the listener from one music area to another
    and back, rendering the taken mixer offline each frame. It runs three
    identical passes of 120 frames of a tick, and counts the third, on
    the one thread: `nadir::sound`'s plays, stops, moves and tracks,
    `Audio::update` and the mixer's render. Each pass starts and stops
    voices and changes area twice (M6.8);
  - the facade's unit test
    `a_steady_frame_with_a_group_asleep_allocates_nothing` in
    `crates/engine/src/groups/tests.rs` runs 200 ships beside 200 that are in
    a group asleep, whose timers and modifiers are put off each tick (M18.4);
  - the sandbox's stress scene, `--scene stress-sprites`, runs 100 frames
    through `App::update`, without a GPU.
- The sandbox's `--scene stress-entities` (5,000 colliding entities)
  reports its allocations once a second. As its crowd jams, its buffers
  grow now and then to a new peak, then stay.
- `App::update` drains the scope records of nadir-core's `profile`
  feature each frame, into buffers with room for 1,024 records, so a build
  with it allocates nothing for them in steady state, even in a frame of
  many ticks (`a_frame_of_many_ticks_after_frames_of_one_allocates_nothing`
  in `crates/engine/src/app.rs`, which `cargo xtask ci` runs with the
  feature on).
- `crates/engine/tests/allocations.rs` holds checks of code outside the
  loop, such as a QOI file too short for its size being refused before
  anything is allocated.
- `crates/engine/tests/jobs.rs` counts the allocations of a warm job pool
  (`nadir_core::jobs`, M16.1) on every thread, its workers' included: 0 in
  1,000 rounds of two loops. The count is the whole process's, so the file
  has that one test. `crates/engine/tests/worker_allocations.rs` does the
  same for 60 warm ticks of an app whose steering and triggers the workers
  share, with 0, 1 and 4 of them (M16.2), and with 1 and 4 under the
  parallel schedule, where every thread runs a system in each tick (M16.8).
  Under that schedule it runs 10 ticks more with every worker held by a
  background job, so that every invitation to run systems waits.
  `crates/engine/tests/job_allocations.rs`
  counts a background job's (M16.3): 0 in a tick that starts none, even as
  one runs or lands, and 3 to start one, or up to 5 on macOS.
- `crates/audio/tests/allocations.rs` counts every `Mixer::render` of a
  new mixer, from its first, through steals, refusals, music frames,
  loops and crossfades, a change of rate, a main thread that does not
  call `update` for a while, and what is stopped, stolen or crossfaded away
  on a paused bus (M18.2): 0 allocations and 0 deallocations, the audio
  thread's rule. The test lets go of each sound once it is queued, so that
  one freed in `render` would be counted (M6.2): since M6.7 it plays each
  from a handle, loaded in a scope of its own that it unloads once the
  sound is queued, and checks that only the mixer holds it before the
  render it counts.
- `nadir-platform`'s audio thread (`crates/platform/src/linux/alsa.rs`,
  M6.3) allocates nothing as it plays: a period with underruns and waits
  for room, against a fake device, and the real thread writing ALSA's
  `file` device, counted from inside the render (with `headless-test` and
  `dev`; with `headless-test` alone there is no counter, and that half of
  the test checks nothing).
  libasound allocates through the C library, which the counter does not
  see. A device lost or opened again allocates, once a second at most.

### Benchmarks — `nadir-bench`

- Run with `cargo xtask bench [filter]`, which builds in release mode and
  runs the benchmarks whose name contains the filter.
  - It runs two builds of the harness, one after the other (M12.8). The
    `diagnostics_*` benchmarks need nadir-bench's `diagnostics` feature,
    which makes the counting allocator the global allocator, and that
    slows the benchmarks that allocate most: on December 14, 2026, in two
    runs of each build on this x86_64 Linux machine, `json_parse` took
    2.10 to 2.17 ms without the feature and 2.35 to 2.37 ms with it, 11%
    longer. So the first build, without the feature, runs every other
    benchmark and writes the report, and the second, with it, runs only
    the `diagnostics_*` ones and adds them to the report (the harness's
    `--append`). Each build checks the filter against every benchmark's
    name and says how many of those chosen run in the other.
- Each benchmark: warm-up for 0.5 s, then 50 samples of an auto-scaled
  iteration count. Report median and p95.
  - The iteration count is scaled so that one sample takes about 10 ms.
  - The times are per iteration. p95 is the 48th of the 50 samples in
    ascending order.
  - A benchmark can report its own time instead, such as the longest frame
    of many: a sample is then one run of its work.
- Results go to `target/bench/latest.json` and are compared against
  `bench/baseline.json`. A slowdown above 10% is flagged; it is not a failure.
  - Medians are compared. A benchmark without a baseline entry is reported
    as such.
  - To record a baseline, copy `latest.json` to `bench/baseline.json`
    after a run of every benchmark: a filtered run writes only what it ran.
    The numbers only mean something on the machine that recorded them.
- A benchmark can have a limit, which its median must keep to on whatever
  machine runs it. Over it, the run writes its report, says which benchmark
  it was, and fails (exit 1), before the second build runs. Only
  `asset_storm_1k` has one, of 4 ms (ADR-0133). CI runs no benchmark, so
  run `cargo xtask bench asset_storm` after a change to the asset server.
- Required benchmarks:
  - sprite sort + batch for 10k sprites (`sprite_sort_batch`, M3.5)
  - tilemap chunk rebuild (`tile_chunk_rebuild`, M4.5: packing a full chunk
    of 1,024 tiles)
  - ECS join over 5k entities (`ecs_join2_5k`, `ecs_join3_5k`, with
    `ecs_spawn_despawn` for churn, M4.1)
  - spatial hash rebuild and query (`collision_hash_5k`, M4.3, with
    `collision_slide_5k` for a tick of movement, ADR-0021), and the same
    for 5,000 turned convex polygons (`collision_polygons_5k`, M13.2,
    ADR-0115)
  - a whole tick of the facade for 5,000 colliding entities
    (`facade_tick_5k`, M4.4, ADR-0022), with a frame of 10,000 animated
    sprites (`facade_frame_10k`, M4.6, ADR-0024), and a frame of 50,000
    sprites, half of them turned and about 1% in view, which extraction
    culls (`facade_cull_50k`, M13.6, ADR-0119)
  - a tick of the facade with 5,000 steering ships (`facade_steer_5k`), and
    that tick and `facade_tick_5k`'s with a worker for each core but one
    (`facade_steer_5k_pool`, `facade_tick_5k_pool`, M16.2, ADR-0128), whose
    times depend on the machine's cores; and the second again under the
    parallel schedule (`facade_tick_5k_parallel`, M16.8), and while a
    worker runs `astar_256`'s search in the background
    (`facade_tick_5k_search`, M16.3)
  - a tick of the facade with 100,000 timers waiting, about 77 firing in a
    tick, and a cancel among them (`timers_tick_100k`,
    `timers_cancel_100k`, M14.1, ADR-0121)
  - 20,000 particles in 40 pools of 500, moved and packed into sprite
    instances in a frame (`particles_20k`, M14.2, ADR-0122: at most 20,000
    alive at once, moved and packed in 2 ms or less)
  - the same tick and frame in a demo build, with every check of the
    `diagnostics` feature at work and finding nothing
    (`diagnostics_tick_5k`, `diagnostics_frame_10k`, M12.8, ADR-0113),
    against the two above for what a demo build costs: its checks, and its
    counting allocator, which a steady tick or frame does not call
  - A* on 256×256 (`astar_256`, M9.5: from corner to corner of 256 × 256
    cells, 30% solid, smoothed for a 10 × 6 box, ADR-0069)
  - a loop shared by the job pool (`jobs_map_5k`, M16.1, ADR-0128: the
    5,000 moves of `collision_slide_5k`, with a worker for each core but
    one, so its time depends on the machine's cores), and the same with no
    workers (`jobs_map_5k_alone`)
  - a tick of steering for 1,000 agents (`steering_1k`, M14.6, ADR-0126:
    each agent's neighbors found by a `circle` query in a square of 2,048
    px, and its velocity chosen among 16 or more against them and 4
    danger zones)
  - a pass of the game UI toolkit over 500 widgets (`ui_500`, M15.2,
    ADR-0129: 50 rows of ten kinds of widget in a scroll area, laid out,
    hit-tested and recorded, then replayed into the frame's UI list; the
    renderer's glyphs and batches are left out), against the budget of
    0.5 ms on min-spec (ADR-0131)
  - a storm of loads (`asset_storm_1k`, M5.3, ADR-0133: the longest that a
    frame spends on assets on the main thread, while 1,000 images of
    64 × 64 that one frame asks for are loaded over the frames that follow)
  - mixer with 32 voices (`mixer_32_voices`, M6.2: a callback of 512
    frames at 48 kHz with 32 looping voices, most resampled and half at a
    position, and a QOA track streaming)
  - QOI decode 2048² (`qoi_decode_2048`: an RGBA image of five kinds of
    tile, so that every kind of chunk is common)
  - inflate 10 MB (`inflate_10mb`: a zlib stream of 10 MiB, noise in stored
    blocks and literals and matches in fixed-Huffman blocks, written by the
    bench; it has no dynamic blocks, see the roadmap backlog)

### Soak — `xtask soak`

- Run with `cargo xtask soak --audio [--minutes N] [--silent]`, which
  builds nadir-bench's second binary, `soak`, in release mode and runs it
  (ADR-0052): `N` minutes, 10 by default, the M6 exit criterion's. It
  needs an audio device: Linux's `default`, or the ALSA device that
  `NADIR_ALSA_DEVICE` names, such as `null`, which plays nothing; Windows'
  default output device (M6.4, where it reads no memory: the report says
  "not read"); macOS once M6.5 opens output there.
- **The load:** 32 voices, each replaced at random as it ends, from five
  sounds made in code from a fixed seed: mono and stereo, at 48 kHz and at
  44.1 and 22.05 kHz, which the mixer resamples, three played once and two
  looped, stopped after 2 to 8 s with fades of 50 to 500 ms. They play on
  the Sfx, UI and ambience buses, at pitches of 0.5 to 2, a third panned,
  a third at a position and a third moving, about a listener that goes
  round a circle, as a camera would. Two 8 s QOA tracks crossfade every
  20 s. The main thread runs at 60 Hz, with `Audio::update` each frame.
  `--silent` mixes all of it, then gives the device silence: the pacing
  and the underruns are the device's, and nothing is heard.
- **What it measures:** the soak's render times each mix into a histogram
  of 1 µs buckets up to 100 ms, allocated at the start, so that the audio
  thread only adds to atomics; and it counts a callback as late when it
  starts more than the device's buffer after the one before, since the
  device then ran dry or the render fell behind, which counts even on a
  device that reports no underruns, as `null`. Gaps are judged from 2 s
  in, once the device plays, and again from 2 s after a lost device
  comes back, while it is there: PipeWire took 254 ms to start the
  stream while the buffer waited full, which lost nothing, and a loss's
  gaps are the loss's. The memory is `VmRSS`,
  `RssAnon` and `VmHWM` from `/proc/self/status`, where there is one: its
  growth is `RssAnon`'s, the process's own, from the first line (10 s in)
  to the last.
- **Report:** a line every 10 s of the callbacks, underruns, late
  callbacks, the mix's p99 and longest against the period, the voices
  sounding, the commands dropped and the memory; each underrun, late
  callback, loss and return of the device as it comes; and at the end a
  summary, with the device's buffer, which is not the latency from
  trigger to speaker.
- **Verdict:** at the end every voice and the music stop, and the mixer
  has 3 s to hand back every sound and track, watched as the run was, so
  that an underrun, a late callback or a loss then counts too. A run the
  audio thread stopped says when. The soak prints `soak: ok`,
  or `soak: FAILED (...)` and exits 1, for an underrun, a late callback, a
  loss of the device, an audio thread that stopped (no callback for 5 s),
  or a sound or track not handed back. No device at the start is an error.
  Dropped commands and the memory's growth are told, not judged.
- CI does not run it: it needs a device, and minutes. Its own logic is
  tested offline, the mixer rendered on the test's thread
  (`cargo test -p nadir-bench`).

## `xtask` checks

| Check | Implementation |
| :- | :- |
| `fmt` | `cargo fmt --all -- --check` |
| `clippy` | `cargo clippy --workspace --all-targets --all-features -- -D warnings` |
| `cook` | `cargo run --release --package nadir-cook -- assets target/cooked`, then the same from `games/fleet/assets` into `target/cooked-fleet` and from `tools/studio/assets` into `target/cooked-studio`, as `cargo xtask cook` runs them: before `test`, since the sandbox's tests draw the cooked sprites, read the cooked level and prefabs, and load the cooked sounds (ADR-0033), the fleet's tests spawn its ships from their cooked prefabs (ADR-0120), and the studio's golden scenes draw its cooked fonts (M12.1). It cooks the jobs (atlas groups, sounds, data files, LDtk projects) whose files changed, so it is quick when nothing did. nadir-cook's own test of the workspace's `assets/` (`tools/cook/tests/cook/workspace.rs`) cooks them apart, and checks each job, the sounds' among them, with nothing skipped and no warning |
| `test` | `cargo test --workspace --all-features` |
| `deps` | `cargo metadata --format-version 1`, parsed with `nadir-codec::json`; every package with a non-null `source` must appear in `xtask/deps-allowlist.txt` with its exact version. A path package from outside the workspace also fails (vendored code) |
| `layers` | Same metadata; each workspace crate's dependencies (normal, dev and build) must be a subset of its row in the dependency matrix, and a workspace crate without a row fails. The matrix is a `const` table in `xtask` that mirrors `docs/01-architecture.md`; a unit test compares the two |
| `crates` | Same metadata (ADR-0036). Each workspace member that crates.io gets (no `publish = false`) must have a description, a license and a repository, and copies of the root's `LICENSE` and `NOTICE` in its folder, byte for byte, as cargo leaves them out of its package otherwise (ADR-0037); be at `nadir_engine`'s version; and depend on workspace crates only if crates.io gets them too, by the requirement `^<version>`. Notes the crates it checked |
| `unsafe-audit` | Scans `*.rs`, ignoring comments and string literals: no `unsafe` outside `sys`/`platform`/`gfx`; `allow`, `expect` or `warn(unsafe_code)` only in those three crate roots; every `unsafe {` / `unsafe impl` preceded by a `// SAFETY:` comment that ends at most 3 lines above it; prints a per-crate `unsafe` count (reviewed if it grows) |
| `headers` | Walks the workspace (not the top-level `target`, nor hidden folders but `.github`) for source files, by extension or name: `.rs`, `.glsl`, `.metal`, `.py`, `.sh`, `.js`, `.css`, `.html`, `Makefile`, `Dockerfile` and `.github/workflows/*.yml` (or `.yaml`). Each must start with the Apache-2.0 header of `LICENSE`'s appendix in its comment syntax, then a blank line: on line 1, or after a GLSL `#version` line, a `#!` line or an HTML doctype. Names the first line that differs and what it should be (ADR-0037) |
| `workflows` | Reads each file of `.github/workflows` line by line (ADR-0032). Fails a workflow with no row in its table of the actions each may use and the jobs that may grant `write`, with the permissions each may; an action not in its row, not pinned by a full commit SHA, or with no `# v…` tag comment on its line (a list item is read however it is spaced); top-level permissions other than `{}` or `contents: read`, or none; a job's `write` on any permission its row does not name, or permissions written on one line (`write-all`, `read-all`, `{ … }`); `pull_request_target`; and an `actions/checkout` without `persist-credentials: false` |
| `release-no-dev` | Runs `cargo tree -p sandbox -e normal --prefix none -f "{p} [{f}]"` without the sandbox's features, then the same for `fleet`, and fails if `nadir-debug` appears in either tree, or if the facade (`nadir_engine`) has its `dev` or `diagnostics` feature on or nadir-platform its `dev` (M12.8, ADR-0113, ADR-0120) |
| `features` | Reads `docs/features.jsonc` with `nadir-codec::json` and the roadmap's task lines (`- [x] **M3.3 — …**`, or `[X]`). Fails when a line looks like a task's (a list item, indented, quoted or numbered or not, with a checkbox of one character and, anywhere after it, the start of a task ID such as `M5.3` or `m5.3`, bold or not, outside a longer word) but cannot be read as one, two tasks share an ID, a task is listed after one with a higher number (`M5.9` after `M5.10`, or after any task of M6; a skipped number passes, as a task that left the roadmap keeps its own), a ticked task belongs to no feature, a feature's `ticked` (the tasks ticked when its summary was written) is not what the roadmap ticks or names a task the feature does not need, a feature names a task the roadmap lacks or names one twice, two features share a name, or an entry is not an object of `name`, `area`, `summary` (none blank) and `tasks` (at least one ID). Notes how many features are shipped, in progress and planned (ADR-0029) |
| `ci` | All of the above in order; stops at the first failure and prints a summary table |

Each check is also a subcommand (`cargo xtask deps`). The exit status is 0
when the check passes, 1 when it fails, and 2 when the command line is not
understood.

## CI (GitHub Actions)

- **Every PR / push, matrix `ubuntu-latest`, `windows-latest`, `macos-latest`**
  (`.github/workflows/ci.yml`):
  1. Install the pinned toolchain (from `rust-toolchain.toml`).
  2. Linux only: install EGL and Mesa (`libegl1`, `libgl1-mesa-dri`; from
     M2.2, because `cargo xtask ci` runs the headless OpenGL tests), and
     ALSA (`libasound2t64`; from M6.3, for `nadir-platform`'s tests through
     ALSA's file device, which plays nothing).
  3. `cargo xtask ci`, with `LIBGL_ALWAYS_SOFTWARE=1` and, on Linux,
     `NADIR_EXPECT_GL_RENDERER=llvmpipe`: the OpenGL tests fail on any other
     renderer. Its `cook` check cooks `assets/` into `target/cooked` before
     the tests, on all three systems (ADR-0033).
  4. Linux only, from M2.5: `cargo xtask golden`, with the same two
     variables, set on that step too.
     - It runs even when the checks fail: they draw the same scenes, and
       fail first when a scene's own pixel checks do.
     - If it fails, the job uploads `target/golden/*.qoi` as the artifact
       `golden-failures`: each failed scene's `actual` image, and its
       `diff` image if it was compared.
     - An `actual` image holds the bytes `--bless` would write on the
       runner's llvmpipe. Once a human has looked at it, it can become the
       reference.
  5. Linux only: `cargo xtask fuzz-smoke --secs 30`, 30 s for each
     target in the optimized `xtask` profile: in a quarter of the time,
     more inputs than 120 s each in the dev build, for every target but
     `klz`, which compresses each input and runs about 3.4 times as fast
     (ADR-0028).

  The images already have `libx11-6`, through `xvfb`, which their
  software lists include.

  Before the checkout, the workflow turns Git's `core.autocrlf` off. A
  Windows runner would otherwise check the files out with CRLF line
  endings, and tests that read committed files expect them as committed.

  A newer push to a pull request cancels its older run. Any other run is a
  concurrency group of its own, so every commit of `main` gets its verdict.
- **Code scanning** (`.github/workflows/codeql.yml`, ADR-0032): CodeQL
  reads the Rust code and the workflows, with no build, using the
  `security-extended` queries, on pushes to `main`, on pull requests,
  weekly and by hand, and reports to the repository's Security tab. Its
  analysis job has `contents: read` and `security-events: write`.
- **Nightly** (`.github/workflows/nightly.yml`, ADR-0099): each day at
  03:17 UTC, and by hand. GitHub turns a public repository's schedule off
  after 60 days without activity in it.
  - Its job `fuzz` fuzzes each target of `cargo xtask fuzz-smoke` for 30
    minutes, one matrix job a target on `ubuntu-latest`, each limited to
    45 minutes. A test in `xtask/src/fuzz.rs` checks that the matrix lists
    every target.
  - Each job builds xtask, then runs `cargo xtask fuzz-smoke --target
    <target> --secs 1800` under a 4 GiB cap on its address space, with
    `NADIR_SEED` set to the run's id: new inputs each night, and the same
    ones when the run is run again.
  - A job that fails uploads `fuzz/crashes/` as the artifact
    `fuzz-crashes-<target>`.
  - Not in it yet, with no task: `xtask bench`, the property
    tests with random seeds, and a full cook of `assets/`.
- **Release (tag `v*`)** (`.github/workflows/release.yml`, ADR-0036): a
  gate checks the tag against the workspace's version, `main` and CI's
  verdict on the commit; six runners, one per target
  (`ubuntu-24.04`, `ubuntu-24.04-arm`, `windows-2025`, `windows-11-arm`,
  `macos-15-intel`, `macos-15`), each run `cargo --locked xtask dist`;
  then the crates go to crates.io, and after them the GitHub release with
  the signed apt repository and the cook's image on ghcr.io.
  `docs/05-release.md`, "Engine releases", has the steps and the secrets.
  It uses no cache: a release builds from its commit alone.
- **Demo page** (`.github/workflows/pages.yml`, ADR-0029, ADR-0088):
  publishes the site at <https://jabbott.dev/Nadir/> through GitHub
  Pages, whose source must be "GitHub Actions" in the repository's
  settings.
  1. It runs after CI succeeds on a push to `jabbott-iii/Nadir`'s `main`
     (`workflow_run`), or by hand from `main`. A first job, `gate`, which
     waits for nothing, stops there if `main` has moved past the commit:
     that commit's own run publishes, so the page never goes back to an
     older commit. It also stops there if the run's own commit
     (`GITHUB_SHA`, `main`'s when the run started), which the build checks
     out, is not that commit. A run by hand also stops there unless CI has a
     successful run of a push of that commit to `main` (`actions: read`).
     Only then does a run join the queues below, so a run that will not
     publish never displaces one that will.
     - The build and the deploy each have a queue of their own
       (`pages-build`, `pages-deploy`): one runs at a time, and one that
       waits is replaced by the next one let through, a newer commit's.
     - The build checks `main` again when it starts, since it may have
       waited. The deploys then run in the order the builds did, which is
       the order of `main`'s commits.
     - The build and the deploy run only in the attempt whose gate let
       them through: a re-run of only the failed jobs, which keeps the
       gate's old answer, skips them. "Re-run all jobs", which asks the
       gate again, or a run by hand is how to retry. Each attempt uploads
       its own artifact, `github-pages-<attempt>`, since an artifact
       belongs to the whole run and `actions/deploy-pages` refuses two of
       one name.
     - When the newest commit fails CI, the page waits for the next one
       that passes.
  2. On `ubuntu-latest`, with `contents: read`, the build checks out the
     commit CI passed: the run's own commit, with no `ref:` taken from the
     event, so what it runs never comes from the event's payload (and
     CodeQL, which reports any such `ref:` as a checkout of untrusted
     code, has nothing to report). It installs EGL, Mesa and GStreamer
     (`gstreamer1.0-tools`, `-plugins-base`, `-plugins-good`), and no
     libasound, as a capture opens no audio output (ADR-0051), and runs
     `cargo xtask site` with `LIBGL_ALWAYS_SOFTWARE=1`:
     - it checks `docs/features.jsonc` as `cargo xtask features` does;
     - builds the sandbox in release, and captures each scene with
       `--capture`: 600 frames of 480 × 270, a tick each, drawn by
       llvmpipe;
     - encodes each into a VP9 WebM at twice the size (each pixel a square
       of four, which 4:2:0 chroma keeps whole) and a PNG poster;
     - cooks `assets/` into `target/cooked` first, as `cargo xtask cook`
       does: the sandbox draws the cooked sprites (ADR-0033), which a
       release build reads from the pack there, `game.kpak` (ADR-0041);
     - packs the sandbox and its cooked assets, the pack `game.kpak` of
       `target/cooked` and nothing else of that folder, in `assets/`
       beside it (M5.13), with a
       `README.txt`, `LICENSE` and `NOTICE` (ADR-0037), into
       `downloads/nadir-sandbox-linux-x86_64.tar.gz`, with its SHA-256 and
       the oldest glibc it runs on, read from the version names in the
       executable;
     - draws every Mermaid diagram of `diagrams/` as SVG, and turns
       those files' prose into HTML (ADR-0088);
     - and writes each page into its folder, its body from `site/pages/`
       inside `site/layout.html`, filled from the commit, the workspace,
       the roadmap, the features, the captures' `capture.json`, the
       diagrams, and the guide's examples; then `sitemap.xml`, and
       `site/llms.txt`, the site as plain text for language models,
       beside `site/nadir.css`, `site/nadir.js`, `site/diagrams.css`, and
       `site/favicon.svg`.
  3. `actions/upload-pages-artifact` uploads `target/site`, and the deploy
     job, the only one with `pages: write` and `id-token: write`, publishes
     it with `actions/deploy-pages`.

  The site (ADR-0088) is a home page and four sections, in the shape of
  Doctrina's site, each page its body in `site/pages/` and the list of
  pages in `xtask/src/site/pages.rs`:

  | Page | Address | What it shows |
  | :- | :- | :- |
  | Home | `/Nadir/` | What Nadir is, the build's facts, and a tile for each section |
  | Features | `/Nadir/features/` | Every feature of `docs/features.jsonc`, by area, with its status and its tasks linked to the roadmap; a filter by words and status |
  | Demos and Plans | `/Nadir/demos-and-plans/` | The scenes, the build, and the download; the roadmap, every milestone and task with its state; the backlog |
  | Instructions | `/Nadir/instructions/` | The developer's guide (ADR-0072) |
  | Architecture | `/Nadir/architecture/`, `game-loop/`, `types/` | One page for each file of `diagrams/`: its prose, and each of its diagrams drawn as SVG |

  The pages load jabbott.dev's own stylesheet and script as that site
  serves them, and their backdrop repeats that site's: a change to that
  site's markup or classes may need `site/layout.html` and the bodies to
  follow. Their header and footer are Nadir's own, and so is the mark in
  them and in the home page's hexagon: the N of the logo in
  `docs/images/` (`logo-on-dark.svg` and `logo-on-light.svg`), which the
  README's `banner.svg` and `site/favicon.svg` draw too. Change the logo
  in all of these at once. The pages follow jabbott.dev's two color
  themes: dark by default, and light once a reader presses the header's
  theme button. That site's script runs the button
  and keeps the choice in the browser's local storage, under the key that
  site uses: the two sites share an origin, so one choice covers both.
  `nadir.css` and `diagrams.css` color Nadir's own parts with that site's
  tokens, so they change with the theme. The scenes' screen stays black,
  and the C4 diagrams' boxes keep the colors their `classDef` gives them.
  Each page's head carries what search and answer engines read: a title
  and a description of its own (a test keeps them within 60 and 160
  characters), the canonical address, Open Graph and Twitter cards with
  the first scene's
  poster (and its video on the home page and Demos and Plans),
  breadcrumbs, and one JSON-LD graph of the site, its author, the engine
  (`SoftwareSourceCode`), and the page, with what it holds: the sections
  or the features as an `ItemList`, the scenes (`VideoObject`) and the
  download (`SoftwareApplication`), or the article (`TechArticle`). The
  graph refers to jabbott.dev's `WebSite` and `Person` by their `@id`.
  `sitemap.xml` lists every page; jabbott.dev's `robots.txt` names it
  once that site's `_data/deployments.yml` gives it as Nadir's `sitemap`.
  `llms.txt` gives the build, the pages, the scenes' numbers, the
  download, every feature by status, the diagrams, and each milestone's
  open tasks. The site's own files, `nadir.css`, `nadir.js`, the media,
  and the download, carry the commit in their addresses (`?v=`), so a
  page and the files it names stay together through browsers' caches. A
  site built on a developer's machine (`cargo xtask site`, about a
  minute) needs the same packages. `--out DIR` must be new, empty, or
  made by an earlier run, which leaves the mark `.nadir-site`; a run
  removes only what an earlier one wrote.

  The guide (ADR-0072), `https://jabbott.dev/Nadir/instructions/`, is in
  jabbott.dev's article layout. Its version comes from `nadir_engine`'s,
  and each of its Rust programs is one of the engine's examples,
  `crates/engine/examples/guide_<name>.rs`, which `cargo xtask site`
  copies into its `{{example_<name>}}` placeholder without the comments
  it starts with. `cargo test` and clippy build those examples, so the
  guide's code always compiles; an API change that breaks one fails CI,
  and its prose, which nothing checks, is updated with it. A test fails
  if the template and the list of examples (`GUIDE_EXAMPLES` in
  `xtask/src/site.rs`) disagree.

  The Architecture pages draw the Mermaid of `diagrams/` with `xtask`'s
  own renderer (`xtask/src/site/diagram.rs`, ADR-0088), so they show the
  diagrams at the site's commit, with no script. It reads only the syntax
  those files use, and fails on anything else, naming the line: a test
  draws every diagram in the repository, so a diagram it cannot draw
  fails `cargo xtask test`. Each SVG's title and description say in
  words what it draws.
- **Supply-chain hygiene for CI itself:**
  - Pin every action by full commit SHA, with the tag as a comment.
    Dependabot (`.github/dependabot.yml`) proposes new pins and comments
    each week, in one pull request, for releases at least a week old; CI
    checks it and a maintainer reviews it. It watches only
    `github-actions`: there are no crates to update.
  - Grant `permissions: contents: read`, or none, by default, and elevate
    only in release jobs, the demo page's workflow and code scanning:
    `actions: read` for the demo page's and the release's gates, to find
    CI's runs of a commit, `pages: write` and `id-token: write` for the
    page's deploy job, `security-events: write` for CodeQL's analysis job,
    and, in the release (ADR-0036), `contents: write` for its `release`
    job and `packages: write` for its `image` job.
  - Use no third-party actions beyond `actions/checkout`,
    `actions/cache` and `actions/upload-artifact`/`download-artifact`, and,
    in the demo page's workflow only, `actions/upload-pages-artifact` and
    `actions/deploy-pages` (ADR-0029), and in the code scanning workflow
    only, `github/codeql-action/init` and `analyze` (ADR-0032). The nightly
    workflow uses `actions/checkout` and `actions/upload-artifact` alone,
    and keeps no cache (ADR-0099). The release
    workflow uses `actions/checkout` and the artifact actions alone, and
    `docker`, `gh`, `gpg` and `cargo` commands for the rest (ADR-0036).
    Install the toolchain with `rustup` commands directly.
  - Never run on `pull_request_target`, and check out with
    `persist-credentials: false`.
  - `cargo xtask workflows` checks these rules in every workflow.
- **Caching:** cache `~/.cargo/registry` and `target/` keyed on the
  `Cargo.lock` + `rust-toolchain.toml` hash using `actions/cache`
  (SHA-pinned).

**GPU availability on hosted runners.** This was looked into at M2.5, on
2026-10-18, from GitHub's docs, the `actions/runner-images` repository
and other projects' CI logs and issues. No Nadir job has drawn on a Windows
or macOS runner yet, so the "reported" points are other projects'.

- **Linux** (`ubuntu-latest`): no GPU. llvmpipe, from Ubuntu's Mesa, draws
  the goldens.
  - The references were drawn on Mesa 26.1.6. Ubuntu 24.04 has 25.2.8 and
    26.04 has 26.0.8, so the tolerance has to cover the version
    difference.
  - `ubuntu-latest` moves to Ubuntu 26.04 between 2026-10-19 and
    2026-11-19 (runner-images #14748). A failure that starts with the
    move is the new Mesa: compare the uploaded images before blessing.
- **Windows** (`windows-latest` is Windows Server 2025, and `windows-2022`
  is the other x64 image):
  - No GPU. The display is Hyper-V Video. DXGI lists only Microsoft Basic
    Render Driver (WARP), so Direct3D 11 and 12 work in software.
  - OpenGL is Microsoft's GDI Generic 1.1. A job on `windows-2025` failed
    with "the graphics driver provides only OpenGL 1.1.0 (GDI Generic)"
    (tasksmack#2256). The same project found, on its own machine, that GDI
    Generic has no `WGL_ARB_create_context` (tasksmack#2113), so it has no
    3.3 core context.
  - Since M2.6, the GL tests skip on this runner: the WGL context fails
    with `PlatformError::GlTooOld`, and ADR-0091 (the user's choice on
    2026-12-04) skips the tests on that error while
    `NADIR_EXPECT_GL_RENDERER` is empty. Any other error still fails
    them. So the Windows leg draws nothing, and the WGL code is checked
    on a developer's Windows machine.
  - The image installs no Mesa and no other OpenGL driver.
  - Jobs run in an interactive desktop session, where windows can be
    created (reported, not documented).
  - Other projects get llvmpipe there, at GL 4.x, by putting Mesa's
    `opengl32.dll` next to the test binary (`target/<profile>/deps`). The
    builds:
    - `pal1000/mesa-dist-win`: built on a private server, with no build
      log. It needs `libgallium_wgl.dll` beside it, and before 25.0
      `libglapi.dll` too.
    - `mmozeiko/build-mesa`: built in public CI. It is one static
      `opengl32.dll`.
    - MSYS2: signed packages, but a rolling release, and the DLL needs
      MSYS2's other DLLs.
  - With `LIBGL_ALWAYS_SOFTWARE=1`, Mesa's WGL chooses llvmpipe over its
    D3D12 driver on WARP.
  - Each of these is a third-party binary in CI, which
    `docs/02-dependency-policy.md` does not cover: using one is the user's
    decision. Each is also another build of Mesa, with another LLVM, than
    the one that drew the references.
- **macOS** (`macos-latest` is macOS 26 on a 3-core M1 virtual machine).
  The other images are `macos-15`, `macos-15-intel` and `macos-26-intel`.
  `macos-14` is retired on 2026-11-02.
  - The virtual GPU, `Apple Paravirtual device`, accelerates Metal only.
    - Plain Metal works on the arm64 images: wgpu and Bevy run Metal tests
      there.
    - It reports Apple5 as its highest family, and no Metal 4.
    - On the Intel images, multisampled Metal work hangs or gives wrong
      results (runner-images #14836, open).
  - On the arm64 images, OpenGL runs on Apple's CPU `Apple Software
    Renderer`. No recent report gives the Intel images' GL renderer.
    - A 3.2 core request gave 4.1 core on `macos-14`.
    - A pixel format that asks for `NSOpenGLPFAAccelerated` is refused.
    - Its output has known defects (wrong lines and textures, closed as
      an Apple bug in runner-images #9712), and it is not llvmpipe, so
      it cannot be compared with the references.
  - The image logs the runner user in to a GUI session.
- **So:** goldens run in CI only on Linux. Windows and macOS goldens run
  locally before each release, and the release checklist requires it.
  Look again:
  - Mesa on the Windows runner, if the user approves the binary: M2.6
    skipped the GL tests there instead (ADR-0091)
  - at M2.7: the software renderer, which needs references of its own
  - at M10.4: Metal goldens on the arm64 runners, within Apple5

## Unsafe and FFI review checklist

Use this in code review for any diff touching `sys`, `platform` or `gfx`.

- [ ] Declarations match the official headers or documentation, and the
      source is cited in a comment (header name or doc URL).
- [ ] Every new `#[repr(C)]` struct has a `const` assertion on `size_of` and
      `align_of` against values from the header, plus offset checks for
      fields we read.
- [ ] Function pointer types match the calling convention: `"system"` on
      Windows, `"C"` elsewhere.
- [ ] Ownership is documented for every returned pointer: who frees it, and
      with what.
- [ ] Every `unsafe` block is minimal, with one unsafe operation per block
      and a `// SAFETY:` comment.
- [ ] Errors from the OS (HRESULT, `errno`, `NSError`, EGL error) are
      converted to our error type with context, never ignored.
- [ ] Threading assumptions are stated (e.g. "AppKit calls must happen on
      the main thread").
