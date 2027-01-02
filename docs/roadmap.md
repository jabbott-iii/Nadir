# Roadmap

How to use this file:

- Work top to bottom, skipping a task that is blocked. A task is
  **unblocked** when everything in its `Depends` line is checked.
- Tick a box only after its acceptance criteria are met **and** its
  verification commands were run and passed (see "Definition of done" in
  `AGENTS.md`).
- If a criterion needs an OS you can't run, leave the box unchecked. Add an
  indented note saying exactly what remains:
  `  - ⏳ needs macOS: run example events checklist`.
- Exit criteria for a milestone are checked by a human.
- OS order within every milestone: **Linux → Windows → macOS**.
- A new task is listed last in its milestone, under the next number, so
  the numbers stay in order (`cargo xtask features` checks). An unchecked
  task above that must wait for the new one lists it in its `Depends`
  line.
- Commits and releases from before 2026-12-30 use older task numbers.
  "Old task numbers", at the end of this file, gives today's.

---

## M0 — Foundation and guardrails

**Goal:** an empty but fully guarded workspace. The constraints are
enforced by tooling from day one.

- [x] **M0.1 — Workspace skeleton**
  - Note: toolchain pinned to `1.99.0` (b940084d7 2026-09-28), the current
    stable on 2026-10-12.
  - Note: on 2026-11-24 the toolchain moved to `1.100.0`
    (0ef1bc386 2026-11-09), the current stable that day, at the user's
    request.
  - Note: members have no workspace dependencies or features yet; each
    later task adds the edges it needs. `cargo dev` fails until the sandbox
    declares its `dev` feature.
  - Note: `nadir-cook` is lib + bin; `xtask`, `sandbox` and
    `nadir-bench` are binaries; the rest are libraries.
  - Note: the root `.gitignore` already covered `target`. Its `debug`
    pattern also matched `crates/debug`, so `!/crates/debug/` was added.
  - Depends: —
  - Do:
    - Create every crate in the workspace map (`AGENTS.md`) as an empty
      library or binary with a crate-level doc comment.
    - Root `Cargo.toml`: `[workspace]`, `[workspace.package]` (edition 2024,
      version 0.1.0, license), and `[workspace.lints]` exactly as in
      `docs/01-architecture.md`.
    - `rust-toolchain.toml`: pin the current stable version, with
      components `rustfmt` and `clippy`. Record the version in the task
      note.
    - `clippy.toml`: `allow-unwrap-in-tests = true`,
      `allow-expect-in-tests = true`.
    - `.cargo/config.toml` with the aliases.
    - `../.gitignore` covering `target/`.
    - `#![allow(unsafe_code)]` in the `sys`, `platform` and `gfx` roots only.
  - Accept:
    - `cargo build --workspace` and
      `cargo clippy --workspace --all-targets -- -D warnings` succeed.
    - `Cargo.lock` lists only workspace packages.
  - Verify: `cargo build --workspace`;
    `cargo clippy --workspace --all-targets -- -D warnings`;
    `grep -c 'source = ' Cargo.lock` (expect 0)

- [x] **M0.2 — core: math and color**
  - Note: property tests use a test-only SplitMix64 generator
    (`crates/core/src/test_support.rs`), because `Pcg32` (M0.3) and
    `testing::check` (M0.4) do not exist yet. Port them in M0.4 and delete
    the stand-in.
  - Note: `CoreError` was created here with one variant
    (`InvalidHexColor`), since hex parsing needs an error type.
    `ErrorContext` is still to come.
  - Note: conventions chosen here: `Rect`/`IRect` store `min`/`max` and
    are half-open; `Mat3` is column-major; `Color` and `LinearColor` have
    no `Default`.
  - Depends: M0.1
  - Do: `Vec2`, `IVec2`, `UVec2`, `Mat3`, `Affine2`, `Rect`, `IRect`,
    `Color`, `LinearColor`, and the sRGB conversions, per
    `docs/subsystems/core.md`.
  - Accept:
    - Unit tests and property tests (inverse round-trip, rect intersection
      symmetry, sRGB round-trip ±1).
    - Every public item has docs.
  - Verify: `cargo test -p nadir-core`

- [x] **M0.3 — core: handles, hashing, RNG**
  - Note: `Handle<T>` is defined in `nadir-core::handle`, as this task and
    `core.md` say, with the shape sketched under `nadir-assets` in
    `assets-and-codecs.md`. M3.2 should re-export it, not redefine it.
  - Note: `Pcg32::range` is generic over `SampleRange` (`u32`, `i32` and
    `f32` ranges). An empty range returns its start.
  - Note: `Pcg32` reproduces the PCG reference demo output for seed
    `(42, 54)`; `FxLikeHasher` output is pinned by a test, because it
    decides `FastHashMap` iteration order.
  - Note: case generation still uses the M0.2 stand-in
    (`test_support.rs`); port to `testing::check` in M0.4.
  - Depends: M0.1
  - Do: `GenIndex`, `GenArena<T>`, `Handle<T>`, `fnv1a64`,
    `FxLikeHasher` + `FastHashMap`, `crc32`, `Pcg32`.
  - Accept:
    - `GenArena` model-based property test.
    - `Pcg32` matches fixed test vectors.
    - `crc32("123456789") == 0xCBF43926`.
  - Verify: `cargo test -p nadir-core`

- [x] **M0.4 — core: logging, civil time, CLI, test harness, profile scopes**
  - Note: the harness is `check` plus `check_sized` (user decision,
    2026-10-12). Only `check_sized` shrinks. `docs/04-quality.md` was
    updated to match. The M0.2/M0.3 property tests now use it, and the
    stand-in generator is gone.
  - Note: the log macros are `nadir_core::log::{error, warn, info, debug,
    trace}`. The file sink can rotate by size and on open
    (`FileConfig`); the defaults are 4 MiB, 3 copies, append. M1.4 picks
    the policy for the game.
  - Note: `profile::take_frame(&mut Vec<ScopeRecord>)` drains the calling
    thread only, and each thread keeps at most 65 536 records. Collecting
    from other threads is left to M7.7.
  - Note: the stderr sink has no automated test.
  - Note (2026-12-28): it has one now. `crates/core/tests/log.rs` reads the
    stderr of a child process that logs through a `log::Writer`, whose
    threads write the log so that no log call waits for a disk (ADR-0140).
  - Note: `assert_approx!` and the golden comparison helpers from
    `core.md`'s `testing` row are not part of this task. The golden
    helpers fit M2.4 (golden harness); no task lists either explicitly.
    (M2.4 put the golden comparison in `xtask` instead, ADR-0017.)
  - Depends: M0.2, M0.3
  - Do: the `log` macros and sinks (stderr, file rotation, ring buffer),
    `civil`, `cli`, `testing::check`, and `profile_scope!` (feature-gated).
  - Accept:
    - Log rotation works (tested in a temp dir under `target/`).
    - `civil` matches known timestamps, including leap years.
    - A failing `check` prints a reproducible seed.
  - Verify: `cargo test -p nadir-core --all-features`

- [x] **M0.5 — codec: JSON/JSONC parser and writer**
  - Note: the supported subset is documented in
    `docs/subsystems/assets-and-codecs.md` ("JSON and JSONC subset").
    Numbers split into `Int(i64)` and `Float(f64)`, as KBJ needs;
    duplicate keys are an error.
  - Note: `Limits` has only the three fields JSON uses (`max_depth`,
    `max_string_bytes`, `max_entries`). Later decoders add theirs.
  - Note: `nadir-codec` depends on `nadir-core` as a dev-dependency only,
    for the property-test harness.
  - Note: the parser and writers were cross-checked against Python's
    `json` module on 6,000 random documents, in both directions, with no
    differences. That check is not part of the test suite.
  - Note: the `xtask fuzz-smoke` target and `fuzz/corpus/json/` that the
    parser rules require are M0.7's job.
  - Depends: M0.1
  - Do: `nadir_codec::json` per `docs/subsystems/assets-and-codecs.md`:
    `Value`, `parse(&str, Limits)`, `to_string_pretty`, `to_string_compact`.
  - Accept:
    - RFC 8259 examples, the JSONC extensions, and the depth limit all
      behave as specified.
    - Malformed input returns errors with line and column; it never panics.
  - Verify: `cargo test -p nadir-codec`

- [x] **M0.6 — xtask: guardrail checks**
  - Note: negative demonstrations, run in a scratch copy on 2026-10-12 and
    reverted. Each made its check exit with status 1:
    - `nadir-core` given a path dependency on `nadir-render`: `layers`
      reports the edge.
    - an `unsafe` block added to `nadir-ecs`: `unsafe-audit` reports the
      file and line.
    - `left-pad-demo = "1"` added to `nadir-ecs`: `deps` reports the
      package. crates.io was replaced by a local directory source for
      this, so nothing was downloaded; cargo still reports the crates.io
      source for the package.
    - `fmt`, `clippy`, `test` and `release-no-dev` were also made to fail
      once each.
  - Note: stricter than the one-line descriptions, and now recorded in
    `docs/04-quality.md`: `deps` also rejects a path package from outside
    the workspace and requires the exact version; `layers` counts dev and
    build dependencies and fails a workspace crate that has no row;
    `unsafe-audit` fails any `unsafe` outside the three FFI crates.
  - Note: `layers` cannot tell that `sandbox` reaches `nadir-debug` only
    behind `dev`; `release-no-dev` covers that.
  - Note: `cargo metadata` runs without `--locked` or `--offline`, as
    specified. M0.8 may want `--locked` in CI.
  - Note: run on Linux only. Nothing in `xtask` is OS-specific, but the
    Windows and macOS runs first happen in M0.8's CI.
  - Depends: M0.4, M0.5
  - Do: `xtask` subcommands `fmt`, `clippy`, `test`, `deps` (+
    `xtask/deps-allowlist.txt`, empty), `layers` (matrix as a `const`),
    `unsafe-audit`, `release-no-dev`, and `ci`. Use `nadir_core::cli` and
    `nadir_codec::json`.
  - Accept:
    - `cargo xtask ci` passes on a clean tree.
    - Each check fails when deliberately violated: add a fake path dep that
      breaks the matrix, an `unsafe` block in `ecs`, an unpinned registry
      dep in a scratch copy. Revert after demonstrating.
  - Verify: `cargo xtask ci`, plus the three negative demonstrations
    (describe the results in the summary)

- [x] **M0.7 — fuzz smoke and bench harness skeletons**
  - Note: measured on 2026-10-13 (Linux, debug build of `xtask`): 60 s on
    the `json` target ran clean over 8.7 million inputs. `json_parse`:
    median 1.5 ms, p95 1.5 ms.
  - Note: the planted-panic check ran in a scratch copy and was reverted.
    Three bugs were planted in the JSON parser: a slice that was not
    bounds-checked, a subtraction that could underflow, and a `panic!` in
    place of an error. A 20 s run reported all three, with one saved
    input each. A planted endless loop was reported as a hang after the
    10 s limit, with its input saved.
  - Note: `--secs N` is the time for each target, not for the whole run,
    and defaults to 60. `docs/04-quality.md` records this and the other
    details: seeds run first and unchanged, one finding per panic
    location, a hang ends the run, `NADIR_SEED` sets the seed.
  - Note: failing inputs go to `fuzz/crashes/<target>/`, which Git now
    ignores. Copying one into `fuzz/corpus/<target>/` makes it a
    regression test.
  - Note: not caught: the allocation counter is not wired in until M3.5,
    and a stack overflow or an aborted allocation ends the fuzzer without
    saving the input.
  - Note: the bench compares against `bench/baseline.json` when that file
    exists. None is recorded yet; M3.5 records the first.
  - Depends: M0.6
  - Do:
    - `xtask fuzz-smoke [--secs N] [--target T]` with a mutation engine,
      `catch_unwind`, a hang watchdog, and crash saving. Register `json` as
      the first target, with a seed corpus in `fuzz/corpus/json/`.
    - `nadir-bench` harness with one sample benchmark (JSON parse).
  - Accept:
    - 60 s of fuzz smoke runs clean.
    - A planted panic (temporary) is detected and saved.
    - The bench prints median/p95 and writes `target/bench/latest.json`.
  - Verify: `cargo xtask fuzz-smoke --secs 60 --target json`;
    `cargo xtask bench json`

- [x] **M0.8 — CI workflow**
  - Note: no `TODO(pin)` placeholders. The pins were looked up on
    2026-10-13 and were then the latest release of each action:
    - `actions/checkout` v7.0.1 = `3d3c42e5aac5ba805825da76410c181273ba90b1`
    - `actions/cache` v6.1.0 = `55cc8345863c7cc4c66a329aec7e433d2d1c52a9`
  - Note: verified by parsing with Python's `yaml` module (PyYAML 6.0.1),
    by a script that checks the structure and compares each pin with the
    upstream tag, and by running the workflow's own commands in order in a
    clean clone on Linux (`cargo xtask ci` passed; 120 s of fuzz smoke ran
    clean).
  - Note: **the workflow has not run on GitHub yet**, so the Windows and
    macOS legs are untested. The first push will show whether the M0 exit
    criterion holds.
  - Note: the workflow turns `core.autocrlf` off before the checkout. In a
    CRLF checkout, which is Git's default on Windows, one test fails:
    `layers::tests::the_matrix_mirrors_the_architecture_document`.
  - Note: the Mesa and golden steps of the Linux leg belong to M2.5. There
    is no nightly workflow yet.
  - Depends: M0.6
  - Do: `.github/workflows/ci.yml` per `docs/04-quality.md`:
    - matrix of 3 OSes, `permissions: contents: read`
    - actions pinned by full SHA with the tag in a comment
    - cache keyed on the lockfile + toolchain
    - runs `cargo xtask ci`
    - plus a Linux fuzz-smoke step
  - Accept: valid YAML; no unpinned actions. If SHAs can't be looked up in
    this session, use `# TODO(pin): actions/checkout@vX` placeholders and
    list them in the summary for a human to fill in.
  - Verify: parse the YAML (e.g. with Python's `yaml` module if available,
    else visual review). State which applies.

**Exit criteria (M0):** `cargo xtask ci` is green locally and on all three
CI runners. `Cargo.lock` contains zero third-party packages.

---

## M1 — A window and events on every desktop

**Goal:** `Platform` opens a window, pumps events and runs the fixed-tick
loop on Linux, Windows and macOS. No GPU yet.

- [x] **M1.1 — sys: dynlib + Linux libc + X11 declarations**
  - Note: `Xlib` has 23 functions, chosen from the `Do` list of M1.2 and
    the fields of `WindowConfig`. Left for the task that first calls them:
    text input (`XOpenIM`, `XCreateIC`, `Xutf8LookupString`), visuals
    (`XGetVisualInfo`, M2.2), pointer grab, and minimize detection.
  - Note: the layout numbers come from the headers of libx11-dev 1.8.7,
    printed by a C program built with gcc 13.3 for x86_64 Linux. The
    assertions are compile-time and were built on Linux only.
  - Note: a throwaway script also compared every function type, constant
    value, field type and field offset with the headers, through gcc static
    assertions. All matched. The script is not in the repository.
  - Note: `dynlib!` is compiled only on Linux and in tests, until another
    OS has a table: an unused macro would fail `clippy -D warnings` there.
  - Note: the test that looks every function up in the installed
    `libX11.so.6` passes without checking anything on a machine that has
    no Xlib.
  - Depends: M0.6
  - Do: the `dynlib!` macro; `linux/libc.rs` (`dlopen`/`dlsym`/`dlerror`);
    `linux/x11.rs` with only the calls needed for M1.2. Use the
    `/add-ffi-binding` procedure.
  - Accept:
    - Layout asserts pass: e.g. `XEvent` is 192 bytes on x86_64 Linux.
    - Each declaration cites its header.
    - `dynlib!` reports every missing symbol by name.
  - Verify: `cargo test -p nadir-sys` (Linux)

- [x] **M1.2 — platform (Linux): X11 window and events**
  - Note: confirmed by hand on 2026-10-13, on XWayland under COSMIC: real
    key presses and releases (`Q`, `C`), `repeat: true` while `W` is held,
    real clicks, `C` hiding and showing the pointer, `Resized` while an
    edge is dragged, and `CloseRequested` from the close button.
  - Note: the automated checks passed in the same session. The example ran on
    2026-10-13 on XWayland under COSMIC. Real events seen: the scale
    factor first, focus in and out, pointer motion, and resizes, including
    the ones for entering and leaving fullscreen. Key, button and wheel
    events, the focus rules and the close message were sent to the window
    as synthetic events with `XSendEvent`, and came out right. `xprop`
    showed the title, `WM_PROTOCOLS`, the size limits and the fullscreen
    state as intended.
  - Note: `nadir_core::keys` is new here, because no earlier task made it:
    `Key` (118 keys, numbered by USB HID usage) and `MouseButton`.
    `GamepadButton`, `GamepadAxis` and `Modifiers` wait for their first
    user.
  - Note: the key table has no exceptions: every `Key` has an evdev code.
    A test checks that against the kernel's own HID table.
  - Note: `nadir-sys` gained `linux/evdev.rs`: the 118 `KEY_*` codes the
    table uses, compared with the kernel header through gcc static
    assertions.
  - Note: not done here, and left to the task that first needs each:
    `Event::Text`, `Event::Minimized` and `is_minimized`, pointer grab,
    and the `vsync` and `gpu` fields of `WindowConfig` (M2.2). The scale
    factor is read once, when the window opens.
  - Note: on Windows and macOS, `Platform::new` returns
    `PlatformError::Unsupported` until M1.5 and M1.6.
  - Depends: M1.1, M0.2
  - Do: following `docs/03-platforms.md`:
    - window creation, `WM_DELETE_WINDOW`, the event pump, the evdev → `Key`
      table, mouse, focus, resize
    - `Xft.dpi` scale factor, borderless fullscreen, cursor hide,
      `XkbSetDetectableAutoRepeat`
    - an `examples/events.rs` that prints every event
  - Accept: the key table covers every `Key` variant (or lists its
    exceptions); unit tests for the mapping and the DPI parsing.
  - Verify: `cargo test -p nadir-platform`;
    `cargo run -p nadir-platform --example events` (manual, on an X11 or
    XWayland session; describe the observed events)

- [x] **M1.3 — facade: App skeleton and fixed-tick loop**
  - Note: measured with `cargo run -p sandbox` on 2026-10-13 (Linux,
    XWayland, debug build): 606 ticks in 10.1 s, which is 60.00 Hz. Each
    one-second report was between 59.96 and 60.01 Hz.
  - Note: the hitch test stalls one tick for a real second, through the
    real loop. The next frame runs 15 ticks, not 60, and the lost three
    quarters of a second are never made up.
  - Note: `nadir_core::time` is new here, because no earlier task made it:
    `FixedClock`, `Tick`, `Frame`, `Stopwatch`. With `precise_sleep` in
    `nadir-platform` and the sandbox, the task touched four crates.
  - Note: systems are closures for now: `add_fixed_system(name, FnMut(&Tick))`
    and `add_frame_system(name, FnMut(&Frame))`. M4.4 gives them the world.
  - Note: `Config::frame_rate_limit` (default 60) is all that paces the
    loop until M2.2 brings vsync. The loop does not call `is_minimized`:
    the limiter also paces a hidden window.
  - Depends: M1.2, M0.4
  - Do:
    - `nadir::App` with `Config`, `run()` and `FixedClock` integration, as
      in the loop in `docs/01-architecture.md` minus the GPU
    - frame limiter via `platform::precise_sleep`
    - quit on `CloseRequested`
    - the sandbox logs its tick rate once per second
  - Accept:
    - The measured tick rate is 60 Hz ± 1% over 10 s.
    - A hitch (sleep 1 s, injected in a test) clamps instead of spiraling.
  - Verify: `cargo test -p nadir`; `cargo run -p sandbox` (observe the log)

- [x] **M1.4 — paths, error dialog, file logging**
  - Note: checked with the sandbox on 2026-10-17 (Linux, XWayland, debug
    build), with `XDG_DATA_HOME` in a scratch folder. Two runs left
    `nadir.log` and the first run's `nadir.log.1`. Without `DISPLAY`, the
    error reached the log file and stderr, then the dialog line, with exit
    code 1. An unwritable data folder and a relative `HOME` each gave a
    warning and no file, and the game went on.
  - Note: the folder names come from two new fields, `Config::studio` and
    `Config::game`, both `"Nadir"` by default; the sandbox sets `game`.
    `user_dirs` rejects a name that some target OS would refuse, on every
    OS.
  - Note: `user_dirs` creates no folder; `App::run` creates the logs folder.
    Each run starts a new `nadir.log` and keeps the three before it. If no
    log file can be opened, the game warns and goes on.
  - Note: `App::run` logs a window that fails to open and passes the error
    to `show_error_dialog`. On Linux that writes `<title>: <message>` to
    stderr.
  - Note: on Windows and macOS, `user_dirs` returns
    `PlatformError::Unsupported` until M1.5 and M1.6, so the game runs
    without a log file there.
  - Note (2026-12-28): a thread now writes the log file while `App::run`
    runs, and another stderr unless it is a terminal, so that a busy disk
    can't freeze a game that logs (ADR-0140). A game that is killed can lose
    its last lines.
  - Depends: M1.3
  - Do:
    - `platform::user_dirs` (Linux first, with XDG env var handling)
    - `show_error_dialog` (Linux: stderr only; the game never shells out to
      external tools at runtime)
    - wire the log file sink to the data directory
  - Accept: unit tests for path resolution with fake env vars.
  - Verify: `cargo test -p nadir-platform`

- [x] **M1.5 — sys + platform (Windows)**
  - Note: CI, which runs `cargo xtask ci` (tests included) on
    `windows-latest`, was green on 2026-10-18, as the user reported; the
    session could not see CI itself.
  - Note (2026-12-04, Windows 11 Pro 10.0.26200): the user ran the events
    example's checklist (`cargo run -p nadir-platform --example events`),
    and reports that every item passed: keys by position on a non-QWERTY
    layout, repeats, side buttons and the wheel; pointer positions in
    physical pixels from the top left; resizes, and `--fixed`; a DPI
    change; focus loss releasing held keys; F, C and T; Alt alone not
    freezing the window, and Alt+F4 and the close button giving
    `CloseRequested`; and "modal frames ran" after a drag. The output of
    two of the runs shows, among the rest: a held A repeating, each press
    followed by its `Text('a')`; Alt+Tab releasing the held A and Alt as
    focus left; F to fullscreen at 1440 × 900 and back to 640 × 360; "19
    modal frames ran while the system held the loop" after a drag; and
    `CloseRequested` from the close button and from Alt+F4.
  - Note (2026-12-04, Windows 11 Pro 10.0.26200): the sandbox
    (`target/debug/sandbox.exe`, as `cargo run -p sandbox` builds it), run
    for 22 s, ticked at 59.92 Hz over its first 10 s and 59.99 Hz over its
    last 10 s (601 ticks in 10.030 s, then in 10.018 s, by the log's
    times), within 60 Hz ± 1%. Each second's rate stayed between 59.84
    and 60.89 Hz (a second of 61 ticks), and it drew 59.8 to 60 frames a
    second with vsync. So `precise_sleep`, through `std::thread::sleep`,
    keeps the rate on Windows. The user saw it keep ticking while its
    window was dragged.
  - Note (2026-12-04, the typed-text checks moved from M7.5 on
    2026-11-11): in the events example, `Text` came after its key and
    with repeats, an emoji from Win+. came as one character, and nothing
    was typed with Control+Space, Control+1, the Windows key or Alt+key,
    as the user saw. The user chose not to run the two checks that need
    another language, Alt Gr characters on a German layout and the keys
    with Microsoft Pinyin on; both are in the roadmap's backlog.
  - Note (2026-12-04, from CI's run 47438598849, of commit `ef9697b`):
    `cargo test -p nadir-sys`, which the Verify line asks for and this
    machine's Application Control policy kept from running here, passed
    on `windows-latest`: 13 tests, the five Windows ones among them, as
    the session read in the job's log. The run passed on Linux and macOS
    too.
  - Note (2026-12-04): `cargo test -p nadir-platform --all-features`,
    the translator's typed-text tests among them, passed on Windows 11
    Pro 10.0.26200: 127 unit tests, with 5 more `#[ignore]`d that need a
    window or the audio device, and 9 others.
  - Note (2026-12-04, the crash checks that moved from M9.6, ADR-0071):
    the user ran `cargo dev --debug-panic` twice on Windows 11 Pro
    10.0.26200, and reports the crash's box as expected. Each run wrote
    its report in `%LOCALAPPDATA%\Nadir\Sandbox\crashes`, whose `System:`
    line reads `Windows 11 (10.0.26200, x86_64)`: `os_description` reads
    the system's version through `RtlGetVersion`. The second launch took
    the first report off the list of unseen reports (`unseen.txt`) before
    it wrote its own; `crash::tell_of_unseen` does that just before it
    shows the notice. At the sandbox's next launch, the notice came as a
    box that offers to open the `crashes` folder (`MB_YESNO`), and **Yes**
    opened it (`ShellExecuteW`), as the user saw; on a display scaled to
    150%, the window after the notice stayed sharp, still DPI-aware.
  - Note: written on Linux on 2026-10-17, without a Windows target or SDK
    headers. A copy of the workspace with the OS `cfg`s swapped compiled the
    Windows code on Linux:
    - `cargo check`, `clippy -D warnings` and `rustdoc -D warnings` passed
      on it
    - the 31 tests that need no Windows (key table, message decoding, the
      translator, styles, sizes, UTF-16) passed there; the four that call
      Windows were skipped
    - it showed nothing about the Win32 calls themselves
  - Note: the struct layouts, constants and signatures come from
    Microsoft's documented declarations; the layout assertions were worked
    out from them, not from Windows. The scan codes follow Microsoft's
    table in "Keyboard Input Overview", read on 2026-10-17.
  - Note: the modal-loop timer runs frames through a new
    `Platform::set_modal_frame_callback`. `ModalFrame` has the size and the
    scale, and no lifetime until it can present (M2.6). The facade keeps
    its loop state in an `Rc<RefCell<EngineCore>>`, which the callback
    shares; Linux never calls it. Three crates: sys, platform, nadir.
  - Note: not done here, and left to the task that first needs each: text
    (`WM_CHAR`), `Minimized`, `ClipCursor`, Raw Input, the embedded
    manifest, and the fake Left Control that comes with Alt Gr.
  - Depends: M1.3
  - Do:
    - Win32 declarations with layout tests
    - window, message pump, DPI awareness (V2), `WM_DPICHANGED`
    - the scan-code → `Key` table, mouse, focus
    - modal-loop timer callback, borderless fullscreen
    - `user_dirs` via `SHGetKnownFolderPath`, `MessageBoxW` error dialog
  - Accept: same acceptance as M1.2 and M1.3, on Windows.
  - Verify: on Windows: `cargo test -p nadir-sys -p nadir-platform`;
    the events example checklist; the sandbox tick rate. Cross-checks
    through CI.

- [ ] **M1.6 — sys + platform (macOS)**
  - Note: CI, which runs `cargo xtask ci` (tests included) on
    `macos-latest`, was green on 2026-10-18 after the user's fix of an
    arm64-only clippy error in `sender` (commit 177d736), as the user
    reported; the session could not see CI itself. The swapped-`cfg` build
    could not have caught that error: it compiles the x86_64 path only.
  - ⏳ needs macOS: the events example checklist (`cargo run -p
    nadir-platform --example events`):
    - keys by position on a non-QWERTY layout, ⌘ held while another key
      goes up, left and right modifiers, Caps Lock
    - on an ISO keyboard, how the keys left of `1` and right of the left
      Shift come out (expected: swapped, see the notes)
    - the wheel, a trackpad, and the scroll direction with natural
      scrolling on and off
    - pointer positions in physical pixels from the top left; a click on
      the title bar not reported
    - resizes, and the size limit of `--fixed`
    - the scale factor when the window moves between a Retina and a
      standard display
    - focus loss releasing held keys
    - F (native fullscreen), C and T
    - ⌘Q, Quit from the Dock, and the close button giving `CloseRequested`
      without quitting
    - "modal frames ran" after resizing the window
  - ⏳ needs macOS: `cargo run -p sandbox` ticks at 60 Hz ± 1% over 10 s,
    on Apple Silicon at least; Intel through the CI build.
  - ⏳ needs macOS (moved from M7.5 on 2026-11-11, the user's choice): typed
    text in the events example: `Text` after its key, and with repeats;
    Option characters (Option+a gives å); a dead key (Option+e, then e,
    gives é) through `characters`; nothing typed with ⌘ or Control; no
    character for the arrows and the function keys. And `cargo test -p
    nadir-platform` there, for the translator's typed-text tests.
  - ⏳ needs macOS (moved from M9.6 on 2026-11-19, the user's choice,
    ADR-0071), to write and run there:
    - the next launch's crash notice as an alert that offers to open the
      `crashes` folder (a second button, then `-[NSWorkspace openURL:]` on
      the folder), on the main thread, in place of `show_error_dialog`'s
      alert that names the report (`crash::tell_of_unseen` in
      `crates/engine/src/crash.rs`);
    - `os_description` with the system's version
      (`sysctlbyname("kern.osproductversion")`), in place of
      `macOS (aarch64)`;
    - `cargo dev --debug-panic`: the report in
      `~/Library/Application Support/Sandbox/crashes`, its alert once the
      window has closed, and the notice at the next launch.
  - ⏳ needs macOS (moved from M11.4 on 2026-12-06, the user's choice,
    ADR-0096), to write and run there, once M11.3 is ticked:
    - `program_load_address` from `_dyld_get_image_header(0)`, in place
      of `None`;
    - `cargo xtask dist` building the programs with line tables, and
      keeping their `.dSYM`s in the symbols archive;
    - `cargo xtask symbolicate` reading a macOS report with
      `atos -o <dSYM> -l <load address>`, checked on a `--debug-panic`
      report from a release build.
  - Note (from ADR-0141, 2026-12-28): check there too that the window leaves
    the screen as soon as the game quits while a save is still being written.
    `App::run` closes the window, and then waits for the thread that writes the
    saves without pumping any events. To see it, keep the disk busy, walk onto
    the sandbox's save point, and quit at once.
  - Note: written on Linux on 2026-10-17, without a macOS target or SDK
    headers. A copy of the workspace with the OS `cfg`s swapped compiled the
    macOS code on Linux, on its x86_64 path only (the arm64 `BOOL` and the
    plain struct return are not compiled there):
    - `cargo check`, `clippy -D warnings` and `rustdoc -D warnings` passed
      on it
    - the 25 tests that need no macOS (key table, flags, buttons, scrolling,
      the translator, paths) passed there; 18 bugs planted in them were all
      caught
    - the `nadir-sys` tests could not run there
  - Note: the layouts, constants and selectors come from Apple's documented
    declarations, not from SDK headers. `msg_send!` spells out every
    signature, and one generic cast picks `objc_msgSend_stret` for results
    over 16 bytes on x86_64.
  - Note: the pump reads key and mouse events itself, before `sendEvent:`,
    because AppKit does not pass key releases to the view while ⌘ is held.
    Live resize runs modal frames from `windowDidResize:`, not `drawRect:`.
  - Note: no key code on macOS, listed as exceptions: Print Screen, Scroll
    Lock, Pause, Menu, F21–F24. Not done: text, `Minimized`, and putting
    back the two keys that ISO keyboards swap (needs HIToolbox's keyboard
    type).
  - Note: new `PlatformError::NotMainThread`: AppKit windows only open on
    the main thread. Paths come from `HOME`, which in a sandbox is the
    container. Two crates, plus a doc line in `nadir`.
  - Depends: M1.3
  - Do:
    - the objc runtime declarations and the `msg_send!` macro with
      per-architecture `_stret`
    - runtime class building
    - `NSApplication` setup and the event poll
    - the content view subclass, `kVK` → `Key`, `flagsChanged`, Y flip
    - backing scale, the live-resize callback, the autorelease pool guard,
      the Quit menu
    - user dirs and `NSAlert` error dialog
  - Accept: same acceptance as M1.2 and M1.3, on macOS (Apple Silicon at
    least; Intel via CI build).
  - Verify: on macOS: `cargo test -p nadir-sys -p nadir-platform`;
    the events checklist; the sandbox tick rate.

**Exit criteria (M1)** — on each OS, a human runs the events example
checklist:

- Physical keys are correct on a non-QWERTY layout.
- Mouse coordinates are in physical px with a top-left origin.
- Resize is reported.
- DPI changes are reported (move the window between monitors, if available).
- Focus loss releases held keys.
- Close produces `CloseRequested`.

The sandbox ticks at 60 Hz ± 1%.

---

## M2 — GPU on every desktop

**Goal:** the `gfx` RHI on OpenGL 3.3 core everywhere, with golden-image
testing in CI.

- [x] **M2.1 — sys: GL types/enums, EGL, WGL, NSOpenGL declarations**
  - Note: `gl.rs` (shared by every system) declares 11 types, 66 constants
    and 60 function types (`PFNGL…PROC`, `extern "system"`, each with its
    GL version; 17 are GL 1.0/1.1, which Windows takes from
    `opengl32.dll`). `linux/egl.rs` declares 10 types, 41 constants and the
    `Egl` table of 18 functions, all of EGL 1.4 or earlier.
    `eglGetPlatformDisplay` (EGL 1.5) is a function type, to look up with
    `eglGetProcAddress` after a version check.
  - Note: the list is what M2.2–M2.4 will call. Four independent passes
    (EGL; GL by feature, by API method, and by pitfall) and a critic chose
    it, and a review then cut five items that no spec calls for. Deferred
    to the task that first calls them:
    - WGL to M2.6, and NSOpenGL to M2.7
    - the X11 visual declarations (`XGetVisualInfo`, `XVisualInfo`, a
      colormap) to M2.2
    - GPU timer queries to M7.7
    - the check of an sRGB default framebuffer, which no spec asks for
  - Note: generated on 2026-10-18 from the installed headers (libglvnd
    1.7.0: `glcorearb.h`, `egl.h`, `eglext.h`, `eglplatform.h`,
    `khrplatform.h`), with hand-written descriptions. The checks, which
    are not in the repository:
    - gcc static assertions, against the headers, on every type alias,
      function type, table signature and constant value, and on the type
      of the five constants whose header gives one
    - a separate comparison of all 78 signatures with the header text,
      parameter by parameter, by alias name and position, which catches a
      swapped `GLenum` and `GLuint` that gcc cannot
    - planted errors, which both checks caught
    - an adversarial review (five angles, each finding refuted twice):
      its 43 confirmed findings, all about the documentation's accuracy
      or scope, were fixed
  - Note: no struct is declared, so the only layout assertion is that an
    `EGLNativeWindowType` is the size of an X `Window`. The test loads
    `Egl` from the installed `libEGL.so.1`, checks that `eglGetProcAddress`
    returns the exported `eglGetPlatformDisplay`, and that the client
    library reports EGL 1.5 or later.
  - Depends: M1.1
  - Do: GL types and fn-pointer types (shared); `linux/egl.rs` dynlib;
    WGL and NSOpenGL declarations as they are needed.
  - Accept: layout tests; header citations.
  - Verify: `cargo test -p nadir-sys`

- [x] **M2.2 — platform (Linux): EGL context, vsync, headless GL**
  - Note: verified on 2026-10-18 on Linux under XWayland, on a machine
    whose libglvnd has both Mesa and NVIDIA EGL. The acceptance was run with
    no display server and Mesa forced:
    `env -u DISPLAY -u WAYLAND_DISPLAY
    __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json
    LIBGL_ALWAYS_SOFTWARE=1 NADIR_EXPECT_GL_RENDERER=llvmpipe cargo test -p
    nadir-platform --features headless-test`. The renderer was `llvmpipe
    (LLVM 20.1.2, 256 bits)`, giving OpenGL 4.6 core. Without the vendor
    override, NVIDIA takes Mesa's surfaceless platform and ignores
    `LIBGL_ALWAYS_SOFTWARE`. The tests then pass on the GPU, and
    `NADIR_EXPECT_GL_RENDERER` is what catches it.
  - Note: the window's context, run with `--ignored`, three windows in a
    row each time, passed on Mesa iris (4.6 core), llvmpipe, and NVIDIA
    with PRIME offload (exactly 3.3 core). Without PRIME offload, NVIDIA's
    EGL takes no X display, and `Platform::new` fails with a message that
    says so. `xwininfo` showed the window at depth 24, in the logged
    TrueColor visual, with a colormap of its own.
  - Note: the API, chosen by the user, follows ADR-0015:
    - `GlContext` is an `unsafe trait`.
    - A thread has one context at a time. A second gives the new error
      `PlatformError::GlContextExists`.
    - `HeadlessGl` is neither `Send` nor `Sync` on every system.
    - `GpuSurface` is `#[non_exhaustive]`.
    - `WindowConfig` gained `vsync`, and `gpu` waits for M10.
    - Windows and macOS return a stand-in context with no functions, and
      `create_headless_gl` returns `Unsupported` there, until M2.6 and
      M2.7.

    There are four new errors: `GpuCallFailed`, `NoGlConfig`, `GlTooOld`
    and `GlContextExists`.
  - Note: `set_swap_interval` returns `true` only for an interval that the
    config allows, because EGL clamps any other one silently. llvmpipe
    allows only 1, and does not pace even then. Under XWayland (COSMIC,
    144 Hz), interval 1 held iris and NVIDIA to about 288 swaps a second.
    The facade passes `vsync: true`, but nothing swaps yet, so the M1.3
    frame limiter still paces the loop. It stays on as a cap once there is
    rendering.
  - Note: changes to `nadir-sys`:
    - Xlib gained `XGetVisualInfo`, `XFree`, `XCreateColormap` and
      `XFreeColormap`, now 27 functions, plus `XVisualInfo` with layout
      asserts from gcc.
    - Also new in Xlib: `VisualID`, `VisualIDMask`, `TrueColor`,
      `AllocNone`, `CWBorderPixel`, `CWColormap`, and offset asserts for the
      two new fields Xlib reads.
    - Removed, since nothing calls them now: `CopyFromParent`, and
      `eglQuerySurface`, which leaves 17 functions in the `Egl` table. The
      drawable size is the window size from `ConfigureNotify`.
  - Note: CI installs `libegl1` and `libgl1-mesa-dri` on Linux from here,
    and not from M2.5, because `cargo xtask ci` turns on `headless-test`.
    It runs with `LIBGL_ALWAYS_SOFTWARE=1`, and on Linux with
    `NADIR_EXPECT_GL_RENDERER=llvmpipe`. CI, on all three systems, was
    green on 2026-10-18, as the user reported; the session could not see it
    itself. The Windows and macOS code
    compiled in copies with the OS `cfg`s swapped. Clippy, rustdoc and the
    stand-in tests passed there, and so did the `compile_fail` doctests,
    which fail once the marker that keeps `HeadlessGl` on its thread is
    removed.
  - Note: an adversarial review (five angles, two refuters for each
    finding) confirmed nine findings, all about docs or tests, and all were
    fixed. One of them showed that the threaded test caught a planted
    `eglTerminate` in the headless drop only by chance. A two-thread test
    with a fixed order now catches it in 10 runs of 10. Three crates were
    touched: sys, platform and nadir.
  - Depends: M2.1, M1.2
  - Do:
    - EGL on X11 with a matching visual
    - a 3.3 core context, swap interval
    - `create_headless_gl()` via surfaceless or pbuffer
  - Accept: headless context creation works under Mesa llvmpipe.
  - Verify: `LIBGL_ALWAYS_SOFTWARE=1 NADIR_EXPECT_GL_RENDERER=llvmpipe cargo test -p nadir-platform --features headless-test`
    (or the equivalent test name). Where libglvnd also has NVIDIA's EGL,
    add `__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json`.

- [x] **M2.3 — gfx: GL backend core**
  - Note: verified on 2026-10-18 on headless contexts, each on llvmpipe
    (`llvmpipe (LLVM 20.1.2, 256 bits)`, OpenGL 4.6 core, uniform offset
    alignment 16) and NVIDIA (`3.3.0 NVIDIA 595.104.02`, alignment 256):
    - in debug and `--release`: 35 unit, 36 GL and 5 doc tests
    - on llvmpipe, 10 runs of 10
    - `cargo test -p nadir-gfx` without the feature: the unit and doc tests,
      with the GL tests not built

    The Mesa run used no display and the vendor override, as M2.2's did.
  - Note: the API follows ADR-0016, which the user chose:
    - the device holds no borrow, and checks its context's
      `GlContextId` before each call that reaches GL
    - one device per context
    - `begin_frame` and `end_frame` take the surface
    - `begin_pass`, the setters that take ids or data, and the draws return
      `Result`
    - per-call `glGetError` under `cfg(debug_assertions)`
  - Note: the backend:
    - a `gl_fns!` loader of the 60 functions, with a compile-time check of
      each name against its type
    - one safe wrapper per function, on a token made after the liveness
      check; only the two draws are `unsafe`
    - a state cache, and a VAO per pipeline whose bindings are recorded by
      buffer id
    - base-instance emulation, and a 64 KiB uniform ring
    - four sampler objects, `GL_UNPACK_ALIGNMENT` 1, and
      `GL_FRAMEBUFFER_SRGB` always on

    Draws check every read the device sets up (`check_draw`), and refuse
    if any GL call failed unseen. Shader code is trusted, and `#extension`
    is refused.
  - Note: three crates:
    - `nadir-gfx`
    - `nadir-platform`: `GlContextId`, and the claim moved to `gpu.rs`
    - `nadir-sys`: `GL_ACTIVE_UNIFORM_BLOCKS`
  - Note: an adversarial review (five angles, two refuters a finding)
    confirmed 30 findings, all fixed, each with a test. Two were soundness
    holes, reachable from safe code:
    - In release builds, refilling the uniform ring inside a draw drained
      the error of a failed attribute-pointer call, and the draw ran on a
      vertex array that was never set: a segfault on NVIDIA. Calls that
      allocate now fail on an error an earlier call left. A test plants an
      error before a refill, and fails on the old code.
    - `B` and `B[0]` named one uniform block, which left another block
      without a binding. Two names for one block are now refused.
  - Note: not run here: Windows and macOS. There the GL tests skip on
    `Unsupported`, and `Device::new` on the stand-in gives
    `MissingFunction("glGetError")`. The copies with the OS `cfg`s swapped
    passed clippy, rustdoc and the tests that can run there. The window's
    default framebuffer (`Surface` passes, swaps) is not drawn by any test
    yet. CI, on all three systems, was green on 2026-10-18, as the user
    reported; the session could not see it itself.
  - Note (from M2.2): under libglvnd, `get_proc_address` gives a stub for
    every name that starts with `gl`. A null check therefore never finds a
    missing function on Linux, so the version check is the guard, and
    nothing beyond 3.3 core may be called without an extension check. Set
    the viewport in every pass: `GL_VIEWPORT` does not follow a resize. The
    platform's context is current from creation until it is dropped
    (ADR-0015).
  - Depends: M2.2
  - Do: following `docs/subsystems/gfx.md`:
    - the `gl_fns!` loader and the `Device`
    - textures, buffers, render targets, pipelines (UBO bindings, sampler
      units, sampler objects)
    - passes, draws, instancing, scissor/viewport
    - `read_pixels`, the state cache
    - dev-mode `glGetError` checking, `Pod` for primitives
  - Accept:
    - Using a destroyed resource returns `StaleHandle`.
    - Shader errors include the driver log.
  - Verify: `LIBGL_ALWAYS_SOFTWARE=1 NADIR_EXPECT_GL_RENDERER=llvmpipe cargo test -p nadir-gfx --features headless-test`
    (headless). Where libglvnd also has NVIDIA's EGL, add
    `__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json`.

- [x] **M2.4 — codec QOI + golden harness**
  - Note: verified on 2026-10-18:
    - `cargo test -p nadir-codec`: 69 unit, 16 JSON, 3 QOI property and 2
      doc tests.
    - `cargo xtask golden` passed on llvmpipe (`llvmpipe (LLVM 20.1.2, 256
      bits)`, Mesa forced, no display) and on NVIDIA (RTX 3070, exactly
      3.3 core), which the literal Verify line picks on this machine.
      Against the llvmpipe references, NVIDIA is off by at most 1 in any
      channel (alpha_blend 17 600 pixels, textured_quad 6 444, the rest
      exact).
    - A deliberately altered shader (`.bgra` in `TEXTURED_FS`, reverted)
      failed textured_quad (24 072 pixels over the tolerance) and
      render_target_round_trip (980), with diff images that are magenta
      exactly where red and blue differ.
    - `cargo xtask fuzz-smoke --secs 60 --target qoi`: 10.3 million inputs,
      clean. `cargo xtask ci` passed.

    The references were drawn on llvmpipe and blessed by the agent, after
    it looked at each one, converted to PNG. A human should look at them
    before they are committed. CI run 8, for the M2.4 commit `8ca3d15`,
    passed on all three systems, as the user reported. The session saw
    that on the public Actions page; the logs need a sign-in.
  - Note: the user chose two things on 2026-10-18:
    - The golden comparison lives in `xtask`, not in
      `nadir_core::testing` as `core.md` had it. The scenes are tests in
      `crates/gfx/tests/headless/golden.rs`, and write their pixels as PAM
      files when `NADIR_GOLDEN_DIR` is set; xtask compares those with the
      QOI references. Three crates: codec, gfx (tests only), xtask.
      ADR-0017 records this.
    - The QOI decoder is strict. It rejects a run past the last pixel,
      chunks that run out before it, an end marker that is missing or
      wrong, and bytes after it, all of which `qoi.h` accepts. The QOI
      subset in `assets-and-codecs.md` records this.
  - Note: the codec:
    - `qoi::decode(&[u8], Limits)` gives an `Image` (its `Header`, and
      RGBA8 pixels from the top row, whatever the channel count)
    - `qoi::encode(&Header, &[u8])` writes what `qoi.h` writes
    - new errors `CodecError::Qoi { offset, kind }` and
      `CodecError::QoiEncode { kind }`
    - new limits `max_texture_dimension` (8192) and `max_decoded_bytes`
      (256 MiB)
    - the decoder refuses a file too short for its size,
      `ceil(pixels / 62) > len − 14`, before it allocates

    The byte-exact vectors were worked out by hand. A design review
    compared the encoder with its own port of `qoi.h`, written from the
    specification, on 3000 random images: byte-identical. The fuzz seeds
    were made by another port, and `qoi::encode` writes each back byte for
    byte. Neither port is the real `qoi.h`.
  - Note: `cargo xtask golden`:
    - `--bless` writes only the references of scenes that fail, and only
      on llvmpipe; the others keep their bytes.
    - Every scene of a run must come from one renderer, the one
      `NADIR_EXPECT_GL_RENDERER` names if it is set.
    - A scene saves its pixels before its own pixel checks can fail it, and
      xtask still compares and writes the images when the scene tests fail.
    - A reference that no scene drew fails the run, so a skipped GL test
      cannot pass as empty.
    - `--backend` waits for M10.4; a `<scene>.metal.qoi` is listed and
      skipped until then.
  - Note: the six scenes (320×180), each with pixel checks of its own:
    - clear, with an alpha of 200
    - textured quad: nearest at 6× with an `update_texture` marker, a
      linear gradient at 24×, and repeat sampling through an indexed draw
      from a base vertex
    - alpha blend: all four modes, over a translucent background and a
      band, checked against a model of the blend table
    - 1000 instanced quads in two draws
    - scissor (inside, clipped, empty) and viewport
    - render-target round trip

    Colors are sRGB bytes, alphas are whole bytes, and filtered channels
    stay at 64 or above. A design review measured these choices on both
    vendors: below 64, a filtered gradient differed by up to 7, and
    stacked blends hit ±2 on 880 pixels.
  - Note: an adversarial review (five angles, two refuters a finding)
    confirmed 17 findings and left 5 contested; all 22 were acted on. The
    one that mattered most: a scene that panicked before saving, or ran on
    the wrong renderer, was reported as "its scene is gone, remove its
    reference". The renderer is now checked after the scene saves, so xtask
    can say how to choose Mesa, and a scene whose test failed before saving
    is reported as such. The rest: tests (translucent chunks, the end
    marker's every byte, other sizes, the run's wiring), stricter PAM
    parsing, dotted reference names other than `.metal` now fail, and docs.
    The allocation order of the size check waits for M3.5's counter.
  - Note (from M2.3):
    - Render targets are stored from the bottom row: sampled, `v = 0` is
      clip space `y = -1`.
    - Compare sRGB within ±1 and blends within ±2, and no value half way
      between two.
    - A `Surface` pass on a headless context draws nothing, so goldens
      render into render targets.
    - `xtask` may depend only on core and codec, so the scenes render in
      gfx tests that `xtask golden` runs.
  - Note (from M2.2): where libglvnd also has NVIDIA's EGL,
    `LIBGL_ALWAYS_SOFTWARE=1` does not choose llvmpipe: NVIDIA takes the
    surfaceless platform. Choose Mesa with
    `__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json`.
    The vendors round differently: NVIDIA reads 0.5 back as 127, and Mesa
    as 128.
  - Depends: M2.3, M0.7
  - Do:
    - `nadir_codec::qoi` (encode/decode)
    - `xtask golden [--bless]`
    - golden scenes: clear, textured quad, alpha blend, 1000 instanced
      quads, scissor, RT round trip
    - references in `tests/golden/*.qoi`
    - register a QOI fuzz target
  - Accept:
    - QOI round-trips random images.
    - Goldens pass.
    - A deliberately altered shader makes the goldens fail with a diff
      image.
  - Verify: `cargo test -p nadir-codec`;
    `LIBGL_ALWAYS_SOFTWARE=1 cargo xtask golden`. Where libglvnd also has
    NVIDIA's EGL, add
    `__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json
    NADIR_EXPECT_GL_RENDERER=llvmpipe`; without them the goldens run on
    NVIDIA.

- [x] **M2.5 — CI golden job (Linux)**
  - Note: the Linux leg runs `cargo xtask golden` after the checks, even
    when they fail, with `LIBGL_ALWAYS_SOFTWARE=1` and
    `NADIR_EXPECT_GL_RENDERER=llvmpipe` set on its own step.
    - If that step fails, the job uploads `target/golden/*.qoi` as the
      artifact `golden-failures`, with `actions/upload-artifact`.
    - The pin is v7.0.2, `cf430e030ddbb5b0abf93d22962f4752f3646cd9`. It
      was looked up on 2026-10-18, when it was the latest release; the
      tag points at the commit directly.
    - The checkout and cache pins were still the latest releases.
  - Note: verified on 2026-10-18:
    - The YAML was parsed with PyYAML 6.0.1. A script checked the order,
      conditions and inputs of the steps, and compared each pin with its
      upstream tag.
    - The Linux leg's commands ran in order in a clean clone (Mesa forced,
      no display): `cargo xtask ci`, `cargo xtask golden` (6 scenes) and
      120 s of fuzz smoke per target. All passed.
    - A planted `.bgra` in `TEXTURED_FS`, in that clone: the golden step
      exits 1, and the upload's pattern matches exactly the four `actual`
      and `diff` images.
    - With a reference removed, its `actual` image has the bytes of the
      committed reference.

    The `if:` conditions cannot run off GitHub. CI run 9, for the M2.5
    commit `7119361`, passed on all three systems, as the user reported.
    The session saw that on the public Actions page; the logs need a
    sign-in. On Linux the golden step runs whenever the steps before it
    pass, so CI's llvmpipe matched the references within the tolerance.
    Which Ubuntu image the job ran on is in the logs.
  - Note: an adversarial review (three angles, two refuters a finding)
    confirmed four findings and contested one; all five are fixed. The one
    that mattered: `cargo xtask ci` draws the same scenes, so a scene whose
    own pixel checks failed (the planted `.bgra` above, say) stopped the
    job at the checks, and the golden step never ran to upload its images.
    It now runs after failed checks too. The rest corrected the docs:
    - the GL tests do not skip on every context failure (below)
    - a runner log was cited for what came from a developer's machine
    - which DLLs each Mesa build needs
    - the macOS GL points are scoped to the arm64 images
  - Note: the runner findings are in `docs/04-quality.md`, under "GPU
    availability on hosted runners".
    - Windows runners have only GDI Generic 1.1.
    - macOS runners have Apple's software renderer for GL, and Metal on a
      paravirtual GPU.
    - So goldens run in CI on Linux only.

    The findings come from docs and other projects' reports, not from a
    job of ours. A research pass made 51 claims, and two skeptics checked
    each one. Five were refuted as overstated or out of date; their
    corrections are what the doc says.
  - Note: CI draws on Ubuntu's Mesa, not the 26.1.6 the references were
    drawn on: 25.2.8 on Ubuntu 24.04, and 26.0.8 on 26.04.
    `ubuntu-latest` moves to 26.04 between 2026-10-19 and 2026-11-19. If a
    run fails on the tolerance, the artifact holds what CI drew. Blessing
    from it needs the user's agreement, as any re-bless does.
  - Note (from M2.2): CI already installs EGL and Mesa (`libegl1`,
    `libgl1-mesa-dri`), with `LIBGL_ALWAYS_SOFTWARE=1` on `cargo xtask
    ci`. What is left here is the golden step.
  - Note (from M2.4): the step needs its own `LIBGL_ALWAYS_SOFTWARE: "1"`
    and `NADIR_EXPECT_GL_RENDERER: llvmpipe`, because `ci.yml` sets them
    on the checks step only. On failure, upload `target/golden/*.qoi` (the
    `actual` and `diff` images) with `actions/upload-artifact`, pinned by
    SHA.
  - Depends: M2.4, M0.8
  - Do: install Mesa and run `cargo xtask golden` in the Linux CI job.
    Investigate whether the hosted Windows and macOS runners expose usable
    GL, and record the findings in `docs/04-quality.md`.
  - Accept: the workflow is updated; findings are recorded.
  - Verify: workflow YAML review; CI results, if visible to the session

- [x] **M2.6 — platform (Windows): WGL context**
  - Note (2026-12-04, done on Windows 11 Pro, AMD Radeon Graphics, driver
    25.8.1): built as `docs/03-platforms.md` says, with the choices of
    ADR-0092, which the user accepted on 2026-12-04: the extensions
    load once a process through a hidden window, a driver without them
    or without a 3.3 core context fails with `GlTooOld` (no legacy
    fallback), the offscreen context has a hidden window of its own, and
    `ModalFrame<'a>` carries the window's `GpuSurface`, a break in
    `nadir-platform`'s API.
    - The window gets "OpenGL 3.3.0 Core Profile Context" with an sRGB
      pixel format. `cargo xtask golden`: all 16 scenes ok against the
      llvmpipe references, drawn by `AMD Radeon(TM) Graphics`.
    - The GL tests of platform, gfx, render and the facade also skip on
      `GlTooOld` while `NADIR_EXPECT_GL_RENDERER` is empty, as on CI's
      Windows runners: ADR-0091, the user's choice on 2026-12-04.
    - The version check moved from `linux/egl.rs` to `gl_check.rs`, which
      Linux and Windows share, with the headless tests.
    - Modal frames draw on the window's surface (`app.rs`). Whether a
      title-bar drag draws, and M3's exit criterion (`cargo dev`, a
      character that moves smoothly), are left to M1.5's checks by hand.
    - The sandbox drew its menu at 31 frames a second with vsync, in
      debug and release, and about 1,800 without: the display's refresh
      rate was not read, so whether vsync halves the rate here is not
      known yet.
    - `running_out_of_memory_loses_the_device`
      (`crates/gfx/tests/headless/resources.rs`) fails on this driver:
      `glBufferData` of 1 TiB sets no `GL_OUT_OF_MEMORY`, which the GL
      specification allows. The test is unchanged, for the user to decide.
  - Note (2026-12-04, from CI's run 47427350716, the first of this code):
    its Windows leg failed three GPU unit tests of `nadir-render`, two in
    `chunks::gpu_tests` and one in `renderer::gpu_tests`, on the runner's
    OpenGL 1.1. Their `device` helpers, in `crates/render/src/chunks.rs`
    and `renderer.rs`, skipped only on `NoOffscreenContext`: ADR-0091's
    list of helpers missed them. Both now use
    `crates/render/src/gpu_test.rs`, which skips as
    `crates/render/tests/headless/common.rs` does. CI's next run,
    47438598849, of commit `ef9697b`, passed on Linux, Windows and macOS.
  - Note (from M2.3):
    - The context takes `gpu::Claim` and overrides
      `GlContext::context_id`, or gfx refuses it with `NoContext`
      (ADR-0016).
    - `ModalFrame` gets a `GpuSurface`, so that the callback can call
      `begin_frame` and `end_frame`.
    - Until then, `Device::new` on the stand-in fails with
      `MissingFunction`, and the gfx GL tests skip.
  - Note (from M2.5): the hosted Windows runners have only GDI Generic 1.1,
    with no `WGL_ARB_create_context` (`docs/04-quality.md`).
    - The context must fail there, not fall back to a legacy one: check
      that `wglCreateContextAttribsARB` exists and that `GL_VERSION` is at
      least 3.3.
    - The gfx GL tests skip only on `Unsupported` with
      `NADIR_EXPECT_GL_RENDERER` empty (`tests/headless/common.rs`,
      `src/tests.rs`). Any other failure fails them, and so the Windows
      leg of CI. Widen the skip, or bring llvmpipe.
    - Mesa's llvmpipe could run them there, as third-party DLLs beside the
      test binary. That is the user's decision.
    - Mesa's WGL reports every pixel format as fully accelerated, llvmpipe
      included, so only `GL_RENDERER` tells it from a GPU.
  - Note (from M3.2): two more tests decide whether to skip:
    `headless_device` in `crates/gfx/tests/headless/offscreen.rs` and
    `device` in `crates/render/tests/headless/common.rs`, which `Stage::new`
    and so every render golden scene use. They skip only on
    `GfxError::NoOffscreenContext`, and render cannot name `PlatformError`,
    so widening them means matching a `GfxError`, such as
    `OffscreenContext(_)`. The same holds for M2.7.
  - Note (from M3.4): the sandbox draws now. Without this context,
    `App::run` logs "no GPU device" and runs the game without drawing.
    - Once it works, check `cargo dev` here: M3's exit criterion is a
      character that moves smoothly on all three OSes.
    - Modal frames call `EngineCore::frame(&[], None)`
      (`crates/engine/src/app.rs`). Pass the `ModalFrame`'s surface and the
      window size there, so that a title-bar drag draws.
  - Note (from M3.5): the facade's `steady_frames` test runs without
    drawing where there is no offscreen context. Once this one exists, it
    draws, and it fails rather than skips on a context that fails another
    way, as the gfx and render tests do.
  - Note (from ADR-0029): so do the facade's `offscreen_frames` tests, and
    the sandbox's `--capture`, which the demo page's workflow runs on
    Linux only.
  - Depends: M2.3, M1.5
  - Do: the dummy-window dance, `wglChoosePixelFormatARB`, a 3.3 core
    context, `wglSwapIntervalEXT`, GL 1.1 symbols from `opengl32.dll`.
  - Accept: the golden scenes render correctly on Windows hardware
    (`cargo xtask golden` locally).
  - Verify: on Windows: `cargo xtask golden`

- [ ] **M2.7 — platform (macOS): NSOpenGL context**
  - Note (from M2.3): as for M2.6: take `gpu::Claim`, override
    `context_id`, and give `ModalFrame` a surface.
  - Note (from M2.4), for M2.6 too: `cargo xtask golden` compares with the
    llvmpipe references, and `--bless` refuses any other renderer. Until
    the context exists, the scenes skip and the run fails with every
    reference "not drawn".
  - Note (from M2.5): on the hosted arm64 macOS runners, GL is only
    Apple's software renderer, which refuses a pixel format that requires
    `NSOpenGLPFAAccelerated` (`docs/04-quality.md`).
    `docs/03-platforms.md` asks for that attribute.
    - With it, the context fails there. The gfx GL tests skip only on
      `Unsupported` (see M2.6), so unless the skip is widened, the macOS
      leg of CI fails.
    - Without it, they run on a renderer whose pixels are not llvmpipe's,
      and whose rendering has known defects.
    - Choose one, and record it.
  - Note (from M3.4): the sandbox draws now. Without this context,
    `App::run` logs "no GPU device" and runs the game without drawing.
    - Once it works, check `cargo dev` here: M3's exit criterion is a
      character that moves smoothly on all three OSes.
    - Modal frames call `EngineCore::frame(&[], None)`
      (`crates/engine/src/app.rs`). Pass the `ModalFrame`'s surface and the
      window size there, so that a live resize draws.
  - Note (from M3.5): the facade's `steady_frames` test runs without
    drawing where there is no offscreen context. Once this one exists, it
    draws, and it fails rather than skips on a context that fails another
    way, as the gfx and render tests do.
  - Note (from ADR-0029): so do the facade's `offscreen_frames` tests, and
    the sandbox's `--capture`, which the demo page's workflow runs on
    Linux only.
  - Depends: M2.3, M1.6
  - Do: the pixel format, a 3.2-core-profile (4.1) context, Retina backing,
    swap interval, `dlopen` of the OpenGL framework.
  - Accept: golden scenes render correctly on macOS (`cargo xtask golden`
    locally).
  - Verify: on macOS: `cargo xtask golden`

**Exit criteria (M2):**

- The sandbox shows a textured, alpha-blended quad on all three OSes, with
  vsync on and off.
- Window resize keeps the image correct.
- Goldens pass in Linux CI.

---

## M3 — Sprites, camera, actions: a moving character

**Goal:** the first playable pixel: a character moved by actions, rendered
by the batched sprite renderer.

- [x] **M3.1 — input crate**
  - Note: the user chose three things on 2026-10-19:
    - Text mode is on the input side only. The platform has no
      `Event::Text` yet; it comes with the first text field (M7.4).
    - Keyboard and mouse bindings, with rebind conflict detection. The
      `begin_capture` flow waits for M9.2, and pad bindings and deadzones
      for M8.4, whose Accept already lists the deadzone property test.
    - Replays are fixed records, and live axes are rounded when latched,
      so that a replay is bit-identical to the live run.
  - Note: the crate, in `docs/subsystems/input.md`:
    - `ActionSet` carries each action's name, kind and `ui_allowed`, which
      the spec had in an `ActionDef`. The map holds only bindings: four
      slots an action.
    - `Input` takes events and `set_text_mode`, and `latch(&map, &mut
      state)` makes the tick's `ActionState`.
    - `InputRecorder` and `InputPlayer` write and read format version 1.
    - One error enum, `InputError`. One crate: `nadir-input`, which now
      depends on core and platform.
  - Note: the latch keeps the changes between two ticks in order, not the
    spec's counts per button. With one binding the result is the spec's
    `ButtonTrack`, and a property test checks that against the model. With
    several, an action goes down with the first input and up with the last.
  - Note: the replay reader has no fuzz target: `xtask` may depend only on
    core and codec. Property tests stand in: a replay cut inside its header
    or a tick fails where it ends, one cut at the end of a tick plays the
    ticks before the cut, and damaged ones never panic.
  - Note: verified on 2026-10-19: `cargo test -p nadir-input` gave 42 unit,
    5 property and 2 doc tests, all passing. Four planted bugs each failed
    the property tests:
    - a tap not held for its tick
    - the recorder dropping the just-released bit
    - edges counted per input, not per action
    - a button's value taken from any binding pressed during the tick

    `cargo xtask ci` passed, and rustdoc with `-D warnings` was clean. CI
    run 10, for the M3.1 commit `3e3e885`, passed on all three systems, as
    the user reported; the session saw it on the public Actions page.
  - Note: a design critique (three lenses, two refuters a point) confirmed
    two defects before any code was written:
    - With two bindings, a button's live value could be 1 while it was not
      held. The replay derives the value from held, so a replay would have
      differed from the live run. A button's value now follows held.
    - With no tick count in the format, "every prefix fails" could not
      hold. It now reads: a cut inside a tick fails, and a cut at the end
      of one plays the ticks before it.

    From the contested points, directions are shortened to length 1 after
    rounding, and the recorder is typed by the set. The adversarial review
    (three angles, two refuters a finding) then confirmed three findings,
    all about docs: the map's "strongest binding" wording, the player's
    "anything latching cannot make" claim, and a mouse binding hidden by
    text mode. All are fixed. The refuters of the third angle did not run
    (a session limit), so its six findings were checked by hand: all held,
    and all are fixed, with two new unit tests. A direction from a key
    tapped while the action is released was refuted twice as the
    documented rule, and is now spelled out.
  - Depends: M1.3, M0.2
  - Do: device state, edge latching, `ActionMap`/`ActionState`, composite
    WASD, text mode, recorder/player (format only), per
    `docs/subsystems/input.md`.
  - Accept: every test listed in the input spec passes.
  - Verify: `cargo test -p nadir-input`

- [x] **M3.2 — minimal assets: handles + synchronous loose loading**
  - Note: the user chose on 2026-10-19 that placeholders are a runtime
    setting of the server (`OnFailure::Placeholder` or `Nothing`), not a
    cargo feature. The facade picks it under its own `dev` feature, and
    assets gets a `dev` feature when something must be compiled out
    (M5.13/M5.17).
  - Note: three crates:
    - `nadir-assets`:
      - `Handle` (core's), `Assets<T>`, `LoadState`, and the `Asset`
        trait with `decode`, `finalize` and `placeholder`
      - `DecodeCtx`, and `FinalizeCtx`: up to four resources by type,
        with no allocation
      - `AssetError`, and `AssetServer`
    - `nadir-render`: the `Texture` asset, a QOI on the GPU, with a
      magenta and black 8×8 checker as its placeholder
    - `nadir-gfx`: `Device::new_headless`, `begin_offscreen_frame`,
      `end_offscreen_frame`, and `GfxError::NoOffscreenContext` and
      `OffscreenContext`
  - Note: `load` reads and decodes at once, and the asset is made by the
    next `finish_completed_loads`, as it will be once workers decode
    (M5.3). The same path gives the same handle in every state.
  - Note: paths are ASCII-lowercased, as `.claude/rules/parsers.md` asks,
    ahead of M5.3's normalization. They are then checked as one byte
    grammar on every system: no drive prefix (`:`), no `\`, no empty, `.`
    or `..` part, no Windows device name, no control character.
  - Note: verified on 2026-10-19:
    - `cargo test -p nadir-assets -p nadir-render` (the Verify line, plain)
      passed: assets 8 unit, 8 integration and 1 doc test; render 3 unit
      and 1 integration test.
    - The GPU half of the line also passed: gfx 36 unit and 45 GL tests,
      and render's 3 GL tests. The run used llvmpipe with Mesa forced and no
      display. Render's GL tests and the gfx offscreen tests also passed on
      NVIDIA.
    - Render's GL tests draw two textures and read them back: a loaded 2×2
      texture with a color in each corner, the right way up, and a missing
      file's placeholder, magenta and black texel for texel.
    - Three planted bugs each failed the tests: no dedup by path, the
      placeholder policy ignored, and the checker inverted.
    - `cargo xtask ci` passed, and rustdoc with `-D warnings` was clean.
      CI run 11, for the M3.2 commit `89de9cd`, passed on all three
      systems, as the user reported; the session saw it on the public
      Actions page.
  - Note: a design critique (three lenses, two refuters a point) confirmed
    five defects before any code was written:
    - A headless device could not run a frame, since `begin_frame` needs a
      surface that render cannot name. Hence the offscreen frames.
    - `FinalizeCtx` allocated every frame. It is now a fixed array, and
      there is `has_pending()`.
    - A decode failure that is not a codec's had no variant. Hence
      `AssetError::Invalid`.
    - The Verify line did not build render's GL tests.
    - The path check let `C:x.qoi` replace the root on Windows.

    From the contested points, a failed offscreen context carries the
    platform's error.
  - Note: the adversarial review (three angles, two refuters a finding)
    confirmed seven findings and contested two; all nine are fixed:
    - the device-name check missed `con .qoi`, `CONIN$` and the
      superscript ports
    - "`None` for a handle from another server" was false, and its test
      empty; handles are plain ids
    - `Assets::handle` did not lowercase
    - `new_headless`'s doc gave the wrong error for an old driver
    - the M2.6/M2.7 notes missed the new skip sites
    - gfx.md said assets could use `new_headless`
    - a loaded texture's pixels were not read back
    - stale wording in the M5.3 note
  - Note (from M2.3): render and assets may not depend on platform, even
    for tests, so their GPU tests need a `Device::new_headless` that owns
    its context.
  - Depends: M0.3, M2.4
  - Do:
    - `Handle<T>` and `Assets<T>`
    - an `AssetServer` with synchronous loading from loose files
    - the `Asset` trait with `decode`/`finalize`
    - a `Texture` asset in `render` (QOI → GPU)
  - Accept: loading the same path twice returns the same handle; a missing
    file shows the placeholder in dev.
  - Verify: `cargo test -p nadir-assets -p nadir-render`; for the GPU
    tests, `LIBGL_ALWAYS_SOFTWARE=1 NADIR_EXPECT_GL_RENDERER=llvmpipe cargo
    test -p nadir-gfx -p nadir-assets -p nadir-render --features
    nadir-gfx/headless-test,nadir-render/headless-test`. Where libglvnd also
    has NVIDIA's EGL, add
    `__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json`.

- [x] **M3.3 — render: sprite batcher, sort keys, camera, upscale**
  - Note: the user chose two things on 2026-10-19, recorded as ADR-0018:
    - Pixel-perfect mode snaps each unrotated sprite's corner to a whole
      virtual pixel, not only the camera.
    - It rounds the zoom to a whole number, at least 1.
  - Note: two crates, render and xtask (the golden scene list), plus four
    new references in `tests/golden/`:
    - `Renderer` with `render(device, assets, frame, output)`, `upscale`,
      `screen_to_world` and `world_to_screen`
    - `RenderFrame` (camera, clear, sprites), `SpriteDraw`, `Camera2D`,
      `SortMode`, `Flip`, `Output`, `FrameStats` and `RenderError`
    - the `sprite` and `blit` GLSL, in `crates/render/shaders`, with a
      parity test
    - render's GL tests moved to `tests/headless/`, as gfx's are
  - Note: departures from `render.md`, which now records them:
    - Ties sort by the full submission index, not `seq`. The design
      critique showed that `seq` swaps two tied sprites submitted at 255
      and 256, so tied decals would flicker.
    - The view's top-left corner snaps, with halves rounding up, not the
      center: a camera step across zero would otherwise move the view by
      two pixels.
    - The unit quad's corner is location 6, after the spec's six instance
      attributes.
    - The blit's clip-space corners and uv come from Rust (`BLIT_QUAD`),
      as `.claude/rules/shaders.md` asks.
    - That rule also asks for both sources of a program in one task. Only
      the GLSL is written; the `.metal` sources are M10.3's, as the
      roadmap schedules them.
  - Note: verified on 2026-10-20:
    - `cargo test -p nadir-render`: 29 unit tests, including the sort-key
      property test and the batching tests.
    - With `headless-test` on llvmpipe (Mesa forced, no display): 17 GL
      tests, among them order by feet, batches, snapping, placeholders,
      zoom, shake, rotation, tint and buffer growth.
    - `cargo xtask golden`: 10 scenes ok on llvmpipe and on NVIDIA, the 4
      new ones among them.

    The new references were drawn on llvmpipe and blessed by the agent,
    after it looked at each one as a PNG. A human should look at them
    before they are committed. CI run 12, for the M3.3 commit `18d2660`,
    passed on all three systems, as the user reported; the session saw it
    on the public Actions page. Its golden step drew the new scenes on
    Ubuntu's Mesa, within the tolerance of the references.
  - Note: nine planted bugs each failed the tests:
    - sorting by the top
    - an ignored flip
    - a factor taken from the width alone
    - an upside-down blit
    - the zoom left out of the uniform
    - an unrounded zoom
    - no buffer growth
    - an unconverted tint
    - counter-clockwise rotation

    `cargo xtask ci` passed, and rustdoc with `-D warnings` was clean.
  - Note: a design critique (three lenses, two refuters a point) confirmed
    nine findings, all taken:
    - unsnapped sprite corners, ADR-0018 after the user's choice
    - the `seq` tie flicker
    - halves rounding away from zero at the camera
    - a planner that needed a GPU to test
    - golden sprites at non-whole texel scales
    - upscale sizes that could not catch a width-only factor, and edges
      the scenes could not show

    The adversarial review (three angles, two refuters a finding) confirmed
    four findings and contested four; all eight are fixed:
    - `skipped` and the placeholder rule under `OnFailure::Nothing`
    - the architecture doc's `render` call
    - stale test paths
    - the fragment shaders' alpha comments
    - tests for zoom, buffer growth, tint and rotation, which four of the
      planted bugs had survived before
  - Note (from M2.3):
    - Each pass call returns a `Result`.
    - Uniforms are std140 blocks of `[f32; 4 * n]`, set again in each
      pass.
    - Shaders read instances through attributes, never `gl_InstanceID`.
    - The blit samples a render target bottom-up on GL.
  - Note (from M3.2):
    - Render's GPU tests make their device with `Device::new_headless`, and
      run frames with `begin_offscreen_frame` and `end_offscreen_frame`.
      `crates/render/tests/headless/textures.rs` draws a texture that way.
    - A sprite whose texture failed gets its placeholder from
      `AssetServer::get`, an 8×8 checker. A sprite's `uv` names a small
      region of an atlas page, which would show one texel of it: draw a
      sprite whose texture is `LoadState::Failed` with `uv` 0 to 1.
  - Note (from M2.4): render's golden scenes are tests too (ADR-0017). Add
    their `cargo test` command to `SCENES` in `xtask/src/golden.rs`, write
    PAM as `crates/gfx/tests/headless/golden.rs` does, and define them the
    same way, so that each saves before its checks.
  - Depends: M3.2
  - Do: following `docs/subsystems/render.md`:
    - the `sprite` and `blit` shaders, with an interface parity test
    - instance packing, sort keys, batching
    - `Camera2D`, pixel-perfect virtual resolution, letterboxed integer
      upscale, `screen_to_world`
  - Accept:
    - Sort-key property test; batching tests.
    - Goldens: y-sort scene, upscale at 3 window sizes.
  - Verify: `cargo test -p nadir-render`; `cargo xtask golden`. For the GPU
    tests and the goldens on llvmpipe, as for M3.2: `LIBGL_ALWAYS_SOFTWARE=1
    NADIR_EXPECT_GL_RENDERER=llvmpipe`, plus the Mesa vendor file where
    libglvnd also has NVIDIA's EGL, and `--features headless-test` for
    `cargo test`.

- [x] **M3.4 — facade + sandbox: moving character**
  - Depends: M3.1, M3.3
  - Note (from M3.3):
    - Make the `Renderer` once with the game's virtual resolution.
    - Inside each device frame, call `render(&mut gfx, &assets, &frame,
      Output { target: PassTarget::Surface, size })`, with `size` from
      `Platform::window_size()`: gfx does not expose the drawable size.
    - Keep one `RenderFrame`, and `clear()` it each frame.
    - Sprites snap to whole virtual pixels (ADR-0018), so motion is in
      whole pixels. Interpolation still matters, for when each step lands.
  - Note (from M3.2): make the `AssetServer` with
    `OnFailure::Placeholder` under the facade's `dev` feature and
    `OnFailure::Nothing` without it. Once a frame, when `has_pending()`,
    call `finish_completed_loads(&mut FinalizeCtx::new().with(&mut gfx))`.
  - Note (from M3.1): feed every event to `Input::handle`, and call
    `Input::latch` once for each tick, before the fixed systems. The first
    tick of a frame sees that frame's events, and the frame's other ticks
    see none: a held key stays held, and a tap counts once. `latch` starts
    the next tick, so a reader per frame needs an `Input` of its own.
  - Do:
    - the `App` integrates input latching, interpolation (prev/current
      positions) and render submission
    - the sandbox: a character sprite moved with the `Move` action,
      following camera, a few static props
    - plain structs for now; the ECS arrives in M4
  - Accept: movement is smooth at 60, 144 and uncapped fps (interpolation
    works); a tap between ticks moves the character exactly one tick.
  - Verify: `cargo test -p nadir`; `cargo dev` (manual)
  - Note: built on a typed resource map, `Resources`, until the ECS
    (ADR-0019).
    - Systems are `FnMut(&Resources, &Tick)` and
      `FnMut(&Resources, &Frame)`.
    - The engine provides `Input`, `AssetServer`, `RenderFrame`,
      `FrameStats`, and `ActionMap<A>` with `ActionState<A>` from
      `App::add_actions` (one set per app).
    - With no GPU device, the game runs without drawing.
  - Note: the sandbox takes `--fps <n>` (0 means no limit; 60 by default)
    and `--no-vsync`, and refuses any other argument. Its sprites are in
    the root `assets/sprites/`. The person walks 2 px a tick (120 px/s),
    so in pixel-perfect mode (ADR-0018) each tick's step is whole pixels.
  - Note: `cargo dev` on Linux (X11, Mesa 26.1.6, Intel UHD Graphics TGL
    GT1), 7 s at each setting. Every frame drew 203 sprites in 7 batches,
    with 0 not ready and no warnings or errors in the log.
    - `--fps 60`: 60.0 frames and 60.00 ticks a second
    - `--fps 144 --no-vsync`: 144.0 frames and 59.6 to 60.6 ticks a second
    - `--fps 0 --no-vsync`: 3,600 to 3,900 frames and 60.00 ticks a second
  - Note: each test that proves the acceptance was checked against a
    planted bug, then reverted. The tap test fails when only a frame's
    first tick latches. The interpolation test fails when frames draw
    `current` instead of the lerp. The render-frame test fails when the
    frame is not emptied. The wheel test fails when the loop latches only
    for a game's own action set.
  - Note: the user checked the movement on 2026-10-23, on the same Linux
    machine. `cargo dev --fps 60`, `cargo dev --fps 144 --no-vsync` and
    `cargo dev --fps 0 --no-vsync` were all smooth, and WASD and the arrow
    keys both moved the person. The runs logged 60.0, 144.0 and 3,400 to
    3,800 frames a second, 60 ticks a second, and 203 sprites in 7 or 8
    batches (the person's place in the y-sort splits a batch) with 0 not
    ready. Pass the sandbox's options after `cargo dev` with no second
    `--`: the alias ends in one, and the sandbox refuses the extra one.
    A press and release within one tick moving exactly one tick is shown
    by `a_tap_between_ticks_moves_exactly_one_tick`, not by eye.
  - Note: CI run 13, for the M3.4 commit `3a43a01`, passed on all three
    systems, as the user reported; the session saw it on the public
    Actions page.

- [x] **M3.5 — allocation counter + sprite stress benchmark**
  - Note (from M3.3):
    - `Renderer::render` reuses its plan and instance buffers. The buffer
      grows by doubling, so a steady frame should allocate nothing; this
      task's counter will tell.
    - The planner (`crates/render/src/plan.rs`) is generic over the
      texture, so the sort + batch bench can run without a GPU. It is
      crate-private: expose it for `nadir-bench`.
    - Each sprite's tint goes through `Color::to_linear`, which is three
      `powf` calls. A table or a white fast path may be needed for the 2 ms
      budget.
  - Note (from M2.4): with the counter in place, a test can show that
    `qoi::decode` of a file too short for its size (a 23-byte file that
    claims 8192×8192) allocates nothing. Today
    `a_file_too_short_for_its_size_is_rejected_before_decoding` checks the
    error only, and moving the allocation before the check would pass it.
  - Note (from M3.4):
    - The facade's frame now draws: `Graphics::draw` in
      `crates/engine/src/app.rs` renders, then calls
      `finish_completed_loads` while loads are pending.
    - The sandbox's `report` system logs a line once a second, so 100
      frames at 60 fps include one report.
  - Depends: M3.4, M0.7
  - Do:
    - the dev `#[global_allocator]` counter
    - a 10k-sprite stress scene in the sandbox (`--scene stress-sprites`)
    - a bench for sort + batch
    - a test asserting 0 allocations over 100 steady-state frames
  - Accept: 0 allocations/frame; bench results recorded in
    `bench/baseline.json`.
  - Verify: `cargo test -p nadir --features dev`; `cargo xtask bench sprite`
  - Note: the user decided on 2026-10-23 to keep this one task across five
    crates (platform, nadir, render, bench, sandbox). They also chose one
    new public render type for the bench, and a facade test with a scene
    of its own.
  - Note: built:
    - `nadir-platform`'s `dev` feature installs the counting global
      allocator (`alloc_counter.rs`): allocations, reallocations included,
      deallocations and bytes, per thread and per process.
    - The facade's `dev` turns it on and keeps `FrameAllocs`, the main
      thread's count from the end of one frame to the end of the next.
    - render's `SpriteBatcher<K>` does the sort, the batches and the
      instance packing for the `Renderer`, and for the bench without a GPU.
      Its `build` takes a closure that returns `Option<(K, bool)>`, so
      that it is the one new public type.
    - The bench `sprite_sort_batch` times one frame shaped like the stress
      scene.
    - The sandbox's `--scene stress-sprites` adds 10,000 people walking
      about in view, all drawn from `assets/sprites/atlas.qoi`, as are the
      props and the player. The camera stays on the view's center.
  - Note: measured on 2026-10-23 on an i7-11800H.
    - `steady_frames`: over 100 counted frames of 10,192 sprites in 2
      batches through the real loop, 0 allocations and 0 deallocations.
      This held on llvmpipe, on the NVIDIA RTX 3070, and with no context.
    - `bench/baseline.json`, from a full run: `sprite_sort_batch` median
      738 µs (p95 825 µs), `json_parse` 1.6 ms. render.md's 2 ms budget
      also covers the upload, and is for min-spec, not this machine.
    - The stress scene on X11 (Mesa 26.1.6, Intel UHD Graphics TGL GT1)
      drew 10,203 sprites in 2 batches, with 0 allocations in every second
      after the first. The first second's 73 are loading and growth.
      - debug, uncapped: about 119 frames a second
      - debug, `--fps 60` with vsync: 60.0
      - release, uncapped: 680 to 726
  - Note: each of these planted bugs failed its test, and was reverted:
    - the batcher making a new instance list each frame
    - `FrameAllocs` never written, or ended before the draw
    - an allocation in `App::frame`
    - an allocation in the crowd's draw
    - `qoi::decode` allocating before its size check (the M2.4 note's
      test, in `crates/engine/tests/allocations.rs`)
  - Note: the counter sees only Rust's global allocator: not what Mesa or
    Xlib allocate themselves. The fuzzer does not use it, because `xtask`
    may not link `nadir-platform` (`docs/04-quality.md`). Release builds
    stay free of it by a rule, `dev` only from `[features]` or
    dev-dependencies (`docs/01-architecture.md`); `release-no-dev` does
    not check this.
  - Note: CI run 14, for the M3.5 commit `34e0ea8`, passed on all three
    systems, as the user reported; the session saw it on the public
    Actions page.

**Exit criteria (M3):**

- The character moves smoothly on all three OSes.
- The 10k-sprite stress scene runs at ≥ 60 fps on min-spec, with ≤ 30 draw
  calls and 0 allocations per frame.

---

## M4 — Simulation: ECS, reflection, collision, tilemaps

- [x] **M4.1 — ecs crate**
  - Depends: M0.3
  - Do: everything in `docs/subsystems/ecs.md`:
    - entities, `SparseSet`, `World`, `Read`/`Write`, resources
    - commands, events, schedule with stages and run conditions
    - borrow-panic messages with the system name
  - Accept: the model-based property test, the borrow-conflict test and
    the events test pass; benchmarks are recorded.
  - Verify: `cargo test -p nadir-ecs`; `cargo xtask bench ecs`
  - Note: built as `docs/subsystems/ecs.md` describes. The spec now
    records where the code settles what it left open:
    - `Entity` wraps a `GenIndex` and has no public constructor.
    - A stale entity's insert never touches its slot's newer occupant.
    - `Component` is an explicit marker (ADR-0014: the facade defines the
      components).
    - `Read`, `Write`, `Res` and `ResMut` are aliases of `Ref` and `RefMut`.
    - Commands queue small ops, with each insert's value in its own type's
      queue: nothing is boxed.
    - `World::add_event` records how the schedule clears each event type.
    - `Schedule::run_fixed` and `run_frame` take `&mut World`, apply the
      commands and clear the events.
    - A guard restores the current system's name, also on a panic.
    - `docs/01-architecture.md`'s loop is updated to match.
  - Note: tests: 19 unit tests and 3 doc tests.
    - The model-based property test runs 300 random histories of up to 300
      steps against a `BTreeMap` model, stale entities and queued commands
      included.
    - The borrow-conflict test checks the start of each message, the
      system's name and the type's, for components, resources and an
      unregistered type.
    - The events test runs frames of 3, then 0, then 1 ticks, and compares
      exact lists.
    - Each of these planted bugs failed a test, and was reverted: the
      swap-remove fix-up left out, despawn leaving components, removes
      applied before inserts, frame events cleared at the next tick, the
      command queue or the event buffers freed instead of cleared, and
      `add_event` skipping an `Events<T>` inserted by hand.
  - Note: `bench/baseline.json`, from a full run on 2026-10-24 (i7-11800H):
    `ecs_join2_5k` 8.2 µs, `ecs_join3_5k` 14.3 µs, `ecs_spawn_despawn`
    (100 entities with 2 components, through commands) 7.4 µs. The run
    re-recorded `json_parse` (1.58 ms, 2.1% faster than the earlier
    baseline) and `sprite_sort_batch` (744 µs, 0.9% slower).
  - Note: `nadir-ecs` cannot count allocations: it may depend only on
    `nadir-core`. So a test checks only that, under a steady stream of
    commands and events, the command queue, the storages and the event
    buffers keep the same non-zero capacities. The facade's count covers
    the rest in M4.4.
  - Note: CI run 15, for the M4.1 commit `9a282c8`, passed on all three
    systems, as the user reported; the session saw it on the public
    Actions page.

- [x] **M4.2 — scene: reflection**
  - Note (from M4.1): the ecs world keeps only names and storage
    operations per component type. The reflection hooks belong to this
    crate's `TypeRegistry`. `Component` is an explicit marker, so a
    `reflect_struct!` type used as a component also needs
    `impl Component for …`.
  - Depends: M4.1, M0.5
  - Do: `reflect_struct!`, `reflect_enum!`, `reflect_newtype!`, the
    built-in impls, `TypeRegistry`, `Value` round-trip, unknown-field
    warnings.
  - Accept: the reflection tests in the scene spec pass.
  - Verify: `cargo test -p nadir-scene`
  - Note: the user decided three points on 2026-10-25 (ADR-0020):
    - `to_value` and `apply_value` take a `ReflectContext`: the source's
      name, the path, the warnings.
    - `Handle` and `Entity` impls come with M5.10 and M9.4.
    - The compact encodings: `[x, y]`, `"#rrggbb(aa)"`,
      `{"min", "max"}`.

    `docs/subsystems/scene.md` has the rest. The design critique moved
    `FromValue` to a per-type impl, because `Color` has no `Default`.
  - Note: tests: 12 unit tests, 1 integration test and 3 doc tests.
    - The field lists check names, types as written, and docs: verbatim,
      across another attribute.
    - Every built-in type, and three macro types (an enum, a newtype and a
      struct), go to JSON text and back in property tests. Floats come from random bits, so all magnitudes
      are covered; strings include quotes, controls and non-BMP
      characters.
    - Errors are checked with their paths, and hostile colors are refused.
    - Unknown fields warn in nested structs, list elements, `Rect` and
      tags.
    - The registry is checked from end to end.
    - `tests/macros.rs` uses the macros among items named `Option`,
      `Result`, `String`, `usize`, `str` and `stringify!`. It found that
      the generated code named `usize` and `str` loosely; it now uses
      absolute paths.
  - Note: each of these planted bugs failed a test, and was reverted:
    unknown fields skipped silently, field docs dropped, a large `u64`
    wrapping, and colors losing their alpha.
  - Note: CI run 16, for the M4.2 commit `fb4ee22`, passed on all three
    systems, as the user reported; the session saw it on the public
    Actions page.

- [x] **M4.3 — collision crate (without pathfinding)**
  - Depends: M0.2
  - Do: shapes, `TileGrid`, spatial hash, `move_and_slide` with substeps,
    sweeps, triggers, queries.
  - Accept: the property tests and scenario tests in the collision spec
    pass; benchmarks are recorded.
  - Verify: `cargo test -p nadir-collision`; `cargo xtask bench collision`
  - Note: the user decided four points on 2026-10-25 (ADR-0021):
    - A mover that starts inside a solid can leave toward the nearer side,
      and never goes deeper.
    - `CollisionWorld::set_position` moves colliders between rebuilds.
    - `TileGrid::layer` is every layer by default.
    - A `collision_slide_5k` benchmark, besides the required one.

    Half-cell tiles went to the backlog. `docs/subsystems/collision.md`
    has the rest, including the choices made in the task: `ignore` on the
    casts and on `nearest`, trigger movers stopped by tiles only, casts
    sharing `EPSILON` with moves, and tile seams closed for casts and for
    movers no more than `EPSILON` either side of their center.
  - Note: the design critique and the property tests found that a line
    exactly along the seam between two solid tiles slipped through a wall.
    The code review (24 findings confirmed, 1 contested) found more, all
    fixed:
    - Circle casts along a wall they rested against stopped at its inner
      seams, and long casts missed circles they went through. The circle
      maths now works from the cast's nearest point to the center.
    - Casts now share `EPSILON` with moves (ADR-0021).
    - Tile seams at cell sizes and origins that round slipped. Neighboring
      cells now share their edges exactly.
    - `aabb` on a rect as wide as f32 allows, and casts too long to
      square, overflowed.
    - Huge queries in sparse worlds walked every cell. They now walk only
      the cells that hold colliders.
    - The movement bench hardly collided. It is now a crowd among walls.
    - Most of the rest were tests that a planted bug passed.
  - Note: a verification pass after the fixes found more, also fixed. Its
    workflow crashed the desktop twice: one of its fuzzers ran the machine
    out of memory through the first of these bugs.
    - A collider with finite bounds over the whole f32 range overflowed
      the hash's cell count. A release build then walked 2^64 cells,
      growing the table until memory ran out; a debug build panicked. A
      query over such a world would hang the same way.
    - `aabb` halved a huge rect into a center and a size, which lost the
      colliders' precision near its edges. It now tests the rect's edges.
    - A cast from inside a shape, with a motion too long to square, could
      overflow its "toward the center" test.
    - `cell_rect` overflowed for the last cell there is.
    - A cast with a shape larger than the grid took up to a million
      steps. It now takes at most twice the grid's width plus height.
    - The overlap bound held only to within rounding, and the docs
      claimed it exactly within ±65,536 px. The docs now say what a test
      measures: `EPSILON` plus under 0.002 px within ±16,384 px, and under
      0.008 px within ±65,536 px.

    The fuzzer that found the overflow then ran 60,000 cases of
    non-finite and extreme values in 3 seconds, with no NaN, panic or
    runaway memory.
  - Note: tests: 34 unit tests and 29 integration tests.
    - Properties against an oracle written apart from the crate's
      geometry (overlap depths, no rays):
      - 400 random moves among random tiles and colliders: the moves end
        clear, stay within their motion, go all the way when nothing is
        in the way, stop flush, and report only what stopped them;
      - 300 worlds of queries and casts against brute force, with
        colliders moved since the rebuild, in a twin world with another
        hash layout. Casts must go into what they hit, not graze it;
      - 200 runs of trigger pairs, diffed exactly, as colliders move,
        leave and arrive in a shuffled order.

      Positions are on a 1/8 px grid half the time, so shapes touch
      exactly and motions have exact zeros.
    - Scenarios for every rule the spec and ADR-0021 state:
      - movement: seams, the inside corner, a fast projectile through a
        1 px wall, substeps, leaving what it touches, the `EPSILON`
        tolerance, contacts, layers and defaults, thin movers, and input
        that is not a number;
      - casts: lines along seams and faces at sizes that round, grazes,
        long casts, and the query order and tie rules.
    - A steady tick keeps every buffer, and a lighter tick keeps a heavier
      one's (`src/tests.rs`).
  - Note: 49 planted bugs, one at a time: 48 failed a test and were
    reverted. The 45th, widening the thin-mover check by `EPSILON`, showed
    that check was redundant once cells shared their edges, so it was
    removed. A first run of the query property passed with the drift
    widening removed, so it got probes at moved colliders' leading edges.
  - Note: `bench/baseline.json` has the two new entries, from a run on
    2026-10-26 (i7-11800H): `collision_hash_5k` (a rebuild and 5,000
    queries) 1.5 ms, and `collision_slide_5k` 2.2 ms. The other entries
    were left as they were. On 2026-10-25 the CPU ran at up to 97 °C after
    the review's agents, and in full runs `ecs_join2_5k` read 8.5 to
    11 µs, against 8.2 µs recorded. The other four stayed within 2.3% of
    their baselines.
  - Note: CI run 17, for the M4.3 commit `31002d6`, passed on all three
    systems, as the user reported; the session saw it on the public
    Actions page.

- [x] **M4.4 — facade: ECS integration and sandbox migration**
  - Note (from M3.4):
    - `Resources` (`crates/engine/src/resources.rs`) has the `World`'s
      resource calls: replace it with the `World` (ADR-0019). `ecs.md`
      names the borrows `Res` and `ResMut`, where `Resources` returns
      `Ref` and `RefMut`.
    - The sandbox snapshots its `Interpolated<Vec2>` in its own fixed
      system. `PrevTransform` and the snapshot glue system replace that.
    - The sandbox's systems are `fn` items with their state in resources,
      except `count_ticks`, a closure with no captures.
    - An app has one action set (`App::add_actions`): a second set's latch
      would see no edges. Until the game adds its set, the loop latches
      into a private set of one unbound action (`NoActions`), so that
      every tick ends and `Input::wheel` moves on.
  - Note (from M3.5):
    - `FrameAllocs` counts per frame. The M4 exit asks for 0 allocations a
      tick: a count around the fixed systems in `App::frame` would give it.
    - The 5k-entity steady test can follow `steady_frames` in
      `crates/engine/src/app.rs`, which drives the real loop offscreen.
    - The stress scene (`games/sandbox/src/stress.rs`) moves its crowd
      with `Interpolated` too, and has a test of its own systems.
  - Note (from M4.1):
    - `Schedule::run_fixed(&mut World, &Tick)` and `run_frame` apply the
      commands and clear the events themselves: the loop calls nothing
      else (`docs/01-architecture.md`).
    - `Res` and `ResMut` are aliases of `Ref` and `RefMut`, so code that
      names `Ref` or `RefMut` keeps working after the swap.
    - The current system's name is private to `nadir-ecs` (`SystemScope`
      in `system.rs`). Engine steps outside the schedule, such as the latch
      or the draw, show `(none)` in borrow panics unless the guard is made
      public.
    - `Component` is explicit: the facade implements it for each component.
    - Count a steady stream of commands and events with `FrameAllocs`; the
      ecs crate checks only that its buffers do not grow.
  - Note (from M4.2): `app.register_component::<T>()` wraps
    `TypeRegistry::register_component` and `World::register`. A component
    with a `Color` field, such as a sprite's tint, needs a hand-written
    `Default`: `Color` has none (ADR-0020). A component holding a
    `Handle<T>`, such as a sprite's texture, cannot be reflected until
    M5.10 adds the `Handle` impl: register it then, or write its `Reflect`
    by hand.
  - Note (from M4.3):
    - `Component` is a nadir-ecs trait, so the facade's `Collider`
      component wraps `nadir_collision::Collider`. It needs its own
      `Default`, and a hand-written `Reflect` for `Shape` (a data enum:
      `reflect_enum!` takes unit variants only) and for layer names.
    - Give each collider the entity's bits as its `u64` id. `Triggers`
      reports pairs by id, and `Entity` has no public constructor, so map
      ids back through this tick's and the last tick's entities: an exited
      pair's entity may be gone.
    - Each tick: `rebuild`, then for each mover `move_and_slide` and
      `set_position(index, end)` (ADR-0021), then `Triggers::update`.
    - The crate checks only that a steady tick keeps its buffers; count it
      with `FrameAllocs`.
    - `collision_slide_5k` is 2.2 ms on the i7-11800H, against a budget of
      4 ms a tick on min-spec for everything, so movement alone may not fit
      on min-spec. Profile the whole tick first. Two candidates: gather
      the hash candidates once per move instead of once per axis, and
      collect contacts in the first pass instead of a second one.
  - Depends: M4.1, M4.2, M4.3, M3.4
  - Do:
    - `App` builder with stages
    - components: `Transform`, `PrevTransform`, `Velocity`, `Sprite`,
      `Collider`, `Player`, `Parent`, `SaveId`
    - glue systems: snapshot, movement + collision, triggers → events,
      parent offsets, extract
    - migrate the sandbox
  - Accept: the sandbox behaves as in M3, now through the ECS; the
    schedule prints from a test.
  - Verify: `cargo test -p nadir`; `cargo dev` (manual)
  - Note: the user decided three points on 2026-10-26 (ADR-0022): the
    facade's `Collider` stays unreflected until prefabs give layers names
    (M5.10); the task adds the `facade_tick_5k` benchmark and the sandbox's
    `--scene stress-entities`, with tick times in the report; and since
    that tick misses its budget, M4.8 makes collision faster.
  - Note: built as ADR-0022 says. The design critique (22 findings
    survived its refuters) changed the draft:
    - `App::update` became public, the headless step for tests, the
      benchmark and M4.7.
    - `PrevTransform` is given by the engine to every drawn entity.
    - Colliders are copied from `Transform` before the triggers.
    - Parent chains are walked to their root, in the tick and in the
      draw.
    - Trigger ids resolve through two rebuilds' arrays, not hash maps.
    - The walkers face the way they go, and the player is spawned last.
    - The steady test churns entities and repeats identical passes.
    - ADR-0022 restates what stays of ADR-0019.
  - Note: `cargo xtask ci` turns on every feature, and with nadir-core's
    `profile` the schedule's scope records piled up and allocated in the
    steady tests. `App::update` now drains them each frame.
  - Note: measured on the i7-11800H (Linux, 2026-10-26):
    - `facade_tick_5k` 6.3 ms, in `bench/baseline.json`.
    - A probe of the same crowd: 3.5 ms for the first tick and 6.6 ms
      once it has jammed. `nadir::movement` takes 6.5 ms of it: 0.3 ms of
      rebuild, 5.5 ms of `move_and_slide` with 4,200 of the 5,000 moves
      stopped, and about 0.6 ms from `set_position`. `nadir::triggers`
      takes 0.15 ms, and snapshot, parents and the ECS around them almost
      nothing.
  - Note: the sandbox, run for 8 to 15 s a scene on Linux (X11, Mesa,
    Intel UHD Graphics TGL GT1), as `cargo dev` builds it, logged:
    - `field`: 203 sprites in 7 batches, 60 ticks and 60 frames a second,
      a tick 0.02 to 0.06 ms, and no allocations, as in M3.
    - `stress-sprites`: 10,203 sprites in 2 batches, a tick 2.1 to 2.7 ms
      in a debug build (the later number after the review's fixes), and no
      allocations.
    - `stress-entities`: about 30 ms a tick in a debug build, so the clock
      runs 30 ticks a second. Built in release
      (`cargo run --release -p sandbox --features dev -- --scene
      stress-entities`): 5.5 ms a tick at 60 frames a second, 8,673 sprites
      in 2 batches, and one allocation in each of the reports at 4 and 5 s,
      as the jam reached new peaks, then none to 14 s.
  - Note: the code review (15 findings survived their refuters, 6 once
    merged) and a check of its fixes found, all fixed:
    - A drawn child of a root with no `Sprite` was drawn at the root's
      latest tick, not between ticks: the root now gets a `PrevTransform`.
    - The teleport rule failed in an entity's first tick, because its
      `PrevTransform` came by command at the tick's end. The snapshot now
      adds it at once, the one structural change outside commands
      (`01-architecture.md`, "Stages").
    - Movers went in the order of whichever of the `Collider` and
      `Transform` storages was smaller, not the colliders' as documented.
    - The sandbox's stress allocation test also counted the wall-clock
      report's log line on a slow or loaded machine: it failed 3 runs of 3
      pinned to one core, and passed 3 of 3 after the fix.
    - A frame of many ticks could grow the profile buffers: they keep room
      for 1,024 records.
    - `resolve` keeps its generation check, so a `Collisions` put in
      mid-tick drops a pair rather than naming the wrong entity.
    - Docs: the parent chain's rule for entities without a `Transform`, and
      `ecs.md`'s `Sprite::from`.
  - Note: 27 planted bugs, one at a time, in a copy of the tree, each
    failed a test, except removing `resolve`'s generation check: only a
    `Collisions` put in mid-tick reaches it. Removing the stale-slot check
    in `Collisions::index` failed no test at first; a test with a stale
    slot now catches it
    (`a_despawned_entity_has_no_collider_index_though_its_slot_is_stale`).
  - Note: tests: the facade has 50 unit tests and 2 doc tests, 53 with
    every feature (`dev` adds the steady tests: 10,000 sprites through
    the real loop, 5,000 colliding entities with churn through three
    identical passes, and a hitch's frame of 15 ticks). The sandbox has
    16, 17 with `dev`, including the schedule's printout. nadir-bench
    has 2 more.
  - Note: the user checked all three scenes on 2026-10-27, on the same
    machine. The field and `stress-entities` looked right at once. In
    `stress-sprites` the person could not be found: the crowd covers each
    spot about 20 deep, and M3 drew the person the same way, y-sorted
    among it. Nothing kept them in the view either, which the camera does
    not leave. So in the stress scenes the person is now tinted yellow; in
    `stress-sprites` they are drawn a layer above the crowd (still 2
    batches) and stop at the view's edges.
    `the_person_walks_among_the_crowd_too` tests that WASD moves them there
    and that they stop. The user then saw them walk and stop.
  - Note: CI run 18, for the M4.4 commit `b3fbd60`, passed on all three
    systems, as the user reported; the session saw it on the public
    Actions page.

- [x] **M4.5 — tilemap rendering and collision grid**
  - Note (from M3.3): tile chunks draw in the renderer's world pass, into
    the virtual image, before or among the sprites by layer. Tall tiles are
    sprites (`render.md`). Draw each tile at whole pixels per texel, as the
    golden rules in `crates/render/tests/headless/golden.rs` require.
  - Note (from M4.3): build the `TileGrid` from the map's collision layer,
    and set `grid.layer` to the layer the masks call "World" (ADR-0021).
    Cells outside the grid are not solid, so the map needs border walls.
  - Note (from M4.4):
    - Set the grid with `world.resource_mut::<Collisions>().set_grid(grid)`.
      The field has no colliders yet: give the player a `Collider` at its
      feet, with an offset, as `stress-entities` gives its people.
    - `stress-entities` draws its walls as sprites from the grid, in a game
      system in `Extract`: a stand-in for tile chunks.
    - Entities' sprites are drawn by `nadir::extract_sprites`, first in
      `Extract`.
  - Depends: M4.4
  - Do:
    - the `tile_chunk` shader + chunk cache, culling, animated tiles
    - tall tiles emitted as y-sorted sprites
    - a hand-built test map in code, with a collision grid
  - Accept: tilemap goldens (including animated tiles at fixed times); the
    player slides along walls without snagging.
  - Verify: `cargo xtask golden`; `cargo test -p nadir-render -p nadir`
  - Note: the user decided four points on 2026-10-27 (ADR-0023):
    - The game's `TileLayers` store goes to `Renderer::render` beside the
      frame, a break of its signature.
    - The task spans four crates (render, the facade, the sandbox and
      nadir-bench), and adds the `tile_chunk_rebuild` benchmark that
      `04-quality.md` requires.
    - `RenderFrame.time` is a `Duration` from the simulation clock.
    - The field becomes a hand-built map, and `stress-entities` draws its
      walls as a tile layer.
  - Note: built as ADR-0023 says. The design critique (46 of 51 findings
    survived their refuters) changed the draft:
    - Revisions come from one counter for the whole process. Counted per
      layer, a layer replaced in place, or a store replaced, filled the
      same way, kept drawing the old chunks.
    - Each chunk has a `Static` buffer of its own, made when it first has
      tiles. One buffer per layer would have been made for chunks never
      shown, and an empty layer's zero-size buffer would have ended the
      game.
    - The shader's frame and tile arithmetic converts every operand to
      `uint`: GLSL 330 converts nothing by itself, and Mesa refused the
      draft's.
    - The pass binds the sprite program and buffers again after a tile
      layer.
    - The time comes from the `FixedClock`, not a sum of its own.
    - The facade's slide test is one test through `App::update`, since
      the collision crate's tests cover the matrix of shapes and sizes.
    - The sandbox moved the items `stress-sprites` shares to `stress.rs`.
    - The sandbox's colliders stand at the feet: the person's 10 × 6, a
      trunk's 8 × 6, a rock's 14 × 8.
  - Note: the sandbox's field is `games/sandbox/src/map.rs`:
    - 64 × 48 tiles of 16 pixels, written as rows of letters, from the
      hand-made tile set `assets/sprites/tiles.qoi` (8 × 4 tiles)
    - grass of three kinds, a path, flowers in 2 frames, water in 4, stone
      walls all round
    - three runs of tall walls, sprites of two tiles y-sorted by their
      feet, with their bottom cell solid
    - ten trees and six rocks, from their old textures, each with a
      collider at its foot
    - grid layer `WORLD`, the person on `PEOPLE`
  - Note: measured on the i7-11800H (Linux, 2026-10-27):
    - `tile_chunk_rebuild` 3.3 µs for a full chunk, in
      `bench/baseline.json`. In the same full run every other benchmark
      was within 2% of its baseline, but `ecs_join3_5k`, 7.6% faster.
    - The sandbox, each scene run for 10 to 14 s, logged:
      - `field`, as `cargo dev` builds it: 60 ticks and 60 frames a
        second, a tick 0.11 ms, 57 sprites in 18 batches and 1,024 tiles in
        1 chunk, and no allocations.
      - `stress-sprites`, in debug: 10,203 sprites in 2 batches, a tick
        2.8 ms, and no allocations.
      - `stress-entities`, in release: 5,001 sprites in 1 batch and 255
        tiles in 1 chunk, a tick 5.0 to 5.7 ms as in M4.4, and one
        allocation in each of the reports at 4 and 5 s, then none.
  - Note: the three new golden scenes were drawn on llvmpipe and blessed by
    the agent, after it looked at each one as a PNG. A human should look
    at them before they are committed. `cargo xtask golden` passes all 13
    scenes on llvmpipe and on the NVIDIA RTX 3070.
  - Note: the code review (23 of 27 findings survived their refuters) and
    a check of its fixes found mostly tests that could not fail; each was
    shown with a planted bug, and all are fixed:
    - The chunk cache's packing on change only, its freeing of a layer gone
      or resized, and its size change are now checked on a GPU, in
      `crates/render/src/chunks.rs` (behind `headless-test`).
    - Revisions counted per layer from a global base, layers given out of
      order, a chunk emptied, a skipped layer before a drawn one, culling
      at zoom 2, 0 frames, 0 ms, a clock past 2^24 ms, and a wrap that the
      atlas can show now each fail a test.
    - The facade's seam test was at coordinates that never round. It now
      fails without the collision crate's tolerance.
    - The facade's steady test drew its 10,000 walkers off screen. The
      ground now moves instead of the camera.
    - The sandbox's tree test now checks that the person and the tree
      y-sort in one layer.
    - Docs: ADR-0023 promised cheap tile set and origin changes that no
      setter offers; the revision doc and `stress-sprites`' descriptions
      are corrected.
  - Note: 40 planted bugs, one at a time, in a copy of the tree, through
    the render (on llvmpipe), facade and sandbox tests, with the goldens
    for those that survived. All 40 failed a test, after a near-side case
    for the cull's margin was added. The first run reused stale builds,
    because the copy kept the repo's file times, and was discarded.
  - Note: tests:
    - nadir-render: 53 unit tests, 55 with `headless-test`, and 30
      headless tests.
    - The facade: 52 unit tests, 55 with `dev`, and 2 doc tests.
    - The sandbox: 20 tests, 21 with `dev`.
    - nadir-bench: 45 tests.
  - Note: Windows and macOS were not run. The render GPU tests and the
    goldens skip there until M2.6 and M2.7 give them an OpenGL context.
  - Note: CI run 21, for the M4.5 commit `ed35dfa`, passed on all three
    systems, as the user reported; the session saw it on the public
    Actions page. CodeQL run 2 passed on the same commit.

- [x] **M4.6 — animation**
  - Note (from M4.4): `Sprite` holds `uv` and `flip`. An `Animate` system
    writes them before `nadir::extract_sprites` (`Extract`) draws them. The
    sandbox faces the player in `move_player`, and its crowds by velocity.
  - Note (from M4.5): tiles animate in the `tile_chunk` shader, from
    `RenderFrame.time`, which the facade sets from the simulation clock
    (ADR-0023). Sprite clips are this task's own; a clip that should keep
    in step with the tiles can read the same time.
  - Depends: M4.4
  - Do: the `Animator` component and clips (hand-defined until M5), a
    frame-stage system, a flip by `Facing`.
  - Accept: unit tests for clip timing, looping and one-shot completion
    events.
  - Verify: `cargo test -p nadir`
  - Note: decided by the user on 2026-10-28 (ADR-0024): clips in a store
    in the facade, `Clips`; clip time from the simulation clock, the change
    in `RenderFrame.time`; `Facing::Left` mirrors a sprite and the other
    ways unmirror it; and the sandbox's people walk, with `Facing` in place
    of its hand-written flips.
  - Note: the design critique made 43 points, and 37 survived their
    refuters. From them: `Clips` is the only source of `Handle<Clip>`;
    `ClipFrame` is `#[non_exhaustive]`, for a trimmed frame's size and
    pivot later; `Repeat` became `Playback`; `Animator::starting_at`
    replaced four phase-shifted copies of the crowds' walk; frame-state
    warnings on the getters and on `AnimationFinished`; and the event's
    allocation test moved out of the real-time `steady_frames` test, where
    a burst of finishes could fall in the counted frames or never come.
  - Note: built:
    - `crates/engine/src/animation.rs`: `Clip`, `ClipFrame`, `Playback`,
      `Clips`, `Animator` (`new`, `starting_at`, `play`, `restart`) and
      `AnimationFinished`; `Facing` beside the other components.
    - `nadir::animate`, first in the frame stage `Animate`.
    - The sandbox: `assets/sprites/person.qoi` is a sheet of 5 frames of
      12 × 20 (standing, then a walk of 4), and the atlas is 128 × 64 with
      the 4 walk frames. Each scene has a `Gait` of clips, which
      `move_player` plays; the crowds start at their own points
      (`stress::stagger`) and face by velocity.
    - nadir-bench: `facade_frame_10k`.
  - Note: measured on the i7-11800H, 2026-10-28:
    - `facade_frame_10k`: 296 µs median for a 240 Hz frame of 10,000
      animated sprites: animate and extract, and a tick's snapshot in about
      one frame in four.
    - The sandbox in release with `dev`, 13 s a scene, all at 60 frames a
      second with no allocation:
      - the field: a tick 0.02 ms;
      - `stress-sprites`: 10,203 sprites in 2 batches, a tick 0.25 to
        0.31 ms;
      - `stress-entities`: 5,001 sprites in 1 batch, a tick 5.3 to 5.4 ms.
        That is unchanged: animation runs in frames.
  - Note: the code review made 34 points, all real at least in part,
    mostly about docs and tests. Docs had wrong numbers and stale notes
    (M5.10, M5.17, M7.12); tests were missing for a late animator, phase
    with the tiles, an animator without a sprite, the person's sheet,
    stress-entities' walk, and facing while going up. All were fixed but
    one: pixel-checking the atlas regions in a test needs a QOI decoder the
    sandbox may not depend on. A separate check confirmed each fix, and
    found one more wrong sentence in ADR-0024, which was fixed.
  - Note: 47 planted bugs, one at a time, in a copy of the tree, through
    the facade (`dev`), sandbox (`dev`) and bench tests. 46 failed a test.
    The one that survived, the player spawned facing down (drawn the same
    as right), now fails one too.
  - Note: tests:
    - The facade: 69 unit tests (73 with `dev`), and 2 doc tests.
    - The sandbox: 23 tests (24 with `dev`).
    - nadir-bench: 47 tests.
  - Note: the session did not look at the walks in a window. Windows and
    macOS were not run: the facade's `steady_frames` test runs undrawn
    there.
  - Note: CI run 22, for the M4.6 commit `9cfff53`, passed on all three
    systems, as the user reported; the session saw it on the public
    Actions page. CodeQL run 3 passed on the same commit.

- [x] **M4.7 — determinism test infrastructure**
  - Note (from M4.4):
    - The headless run is `App::update(elapsed, events)` without
      `App::run`. A frame of `Duration::from_nanos(16_666_667)` runs one
      tick.
    - The `TypeRegistry` is a world resource. Of the engine's components,
      `Transform`, `Velocity`, `Player` and `SaveId` are reflected, and
      `Facing` since M4.6; `PrevTransform` follows from `Transform`;
      `Sprite`, `Collider` and `Parent` are not (ADR-0022), nor `Animator`
      (ADR-0024).
    - Movers move in the `Collider` storage's order, which its insert and
      remove history fixes. `TickStats` and the profile drain read the
      clock; nothing in the simulation reads them.
  - Note (from M4.2): hashing the world through reflection needs every
    component of every entity in a fixed order. The registry has per-entity
    hooks only: add a per-type walk in registration order. Components that
    hold a `Handle` are not reflected before M5.10 (ADR-0020): hash them
    another way, or leave them out and say so.
  - Note (from M4.5): the game's tile layers are the resource
    `TileLayers`, of nadir-render's types, which reflection does not know.
    The sandbox's maps are fixed once set up. Their chunks' revisions come
    from a counter for the whole process, so they differ from run to run:
    hash the tiles, not the revisions, if a layer must be hashed.
    `RenderFrame.time` follows the clock, and nothing in the simulation
    reads it.
  - Note (from M4.6, ADR-0024):
    - `Facing` is simulation state, set in ticks: hash it.
    - An `Animator`'s time and finished flag, and the `Sprite` texture, uv
      and flip that `nadir::animate` writes, are frame state: they move once
      a frame, by however the ticks fell into frames. Leave them out of the
      hash, and those Sprite fields once M5.10 reflects `Sprite`.
    - Frame systems may spawn and despawn cosmetic entities, on
      `AnimationFinished` say, at ticks that depend on frame timing: the
      hash must leave such entities out, or games remove them by tick
      count. The sandbox's clips all loop, and it spawns nothing in frames.
  - Depends: M4.4, M3.1
  - Note (from M3.1): `InputRecorder` and `InputPlayer` hold only the
    actions' states, tick after tick: no seed, no pointer, no wheel. Keep
    the seed beside the recording. The player replaces `Input::latch`.
  - Do: a headless run mode; input recording in the sandbox; a world hash
    via reflection; `nadir/tests/determinism.rs` with a stored recording
    and hash sequence.
  - Accept: the test passes and fails when a system is deliberately made
    nondeterministic (demonstrate, then revert).
  - Verify: `cargo test -p nadir --test determinism`
  - Note: decided by the user on 2026-10-28 (ADR-0025): the test runs a
    game of its own, from the facade's public API (the sandbox is a binary
    crate); three crates (nadir-scene, the facade, the sandbox), the App
    taking a `'static` replay; one stored hash file for all three systems;
    and the sandbox records, replays, and replays headless.
  - Note: the design critique made 61 points, and 60 survived their
    refuters. From them:
    - the replay is read a tick ahead, so it is `Ended` as soon as its last
      tick has run;
    - `hash_world` takes the `ReflectContext`, for M5.10 and M9.4;
    - zeros of either sign, and all NaNs, hash alike;
    - the stored run uses mixed frame lengths and the replays others, and
      two runs in one process are compared;
    - the run's coverage is checked, and the hashes are kept by type too.
  - Note: built:
    - nadir-scene: `Registration::each` and `TypeRegistry::hash_world`,
      whose byte form its doc gives exactly.
    - The facade: `App::play_replay`, the resource `Replay`,
      `nadir::world_hash` and `App::world_hash`, and `Pcg32` in the
      prelude.
    - The test, `crates/engine/tests/determinism.rs`, with
      `tests/determinism/replay.nrpl` (600 ticks, 3,018 bytes) and
      `hashes.txt` (601 lines of the whole hash and 9 by type).
    - The sandbox: `--record FILE`, `--replay FILE` and `--headless`
      (`games/sandbox/src/replay.rs`).
  - Note: the Accept demonstration, each change in a copy of the tree and
    never in the repo: bless it, then run the test three times.
    - A deterministic control (walkers 1 px/s faster): blessed, then 3 of
      3 passed.
    - Nondeterministic (all refused by the bless, whose second live run
      differed from tick 1, or 7 for the engine; then 3 of 3 failed):
      - the walkers' turns in a std `HashSet`'s order;
      - the player's speed scaled by the wall clock;
      - the engine moving the colliders in a std `HashSet`'s order.
    - Frame-dependent (a frame system moving a walker): refused, the replay
      at another pacing differing from tick 1; 3 of 3 failed.
  - Note: the scripted run covers 3 dashes, 8 pickups collected, 7
    entity slots reused and 177 entries into walkers' triggers.
  - Note: the sandbox, in release on the i7-11800H, 2026-10-28:
    - `stress-entities --record` for 5 s, stopped by a kill, kept 297
      ticks.
    - Two `--headless` replays of it and one in the window logged the same
      world hash.
  - Note: the code review made 34 points, all real at least in part. They
    were mostly docs and tests, and one bug: `--record` reported ticks and
    a hash its file did not hold after a failed write. All were fixed but
    one, temp files left by a failing sandbox test. A separate check
    confirmed the fixes and found four overstated sentences, which were
    corrected.
  - Note: 27 planted bugs, one at a time, in a copy of the tree, through
    the nadir-scene, facade (`dev`) and sandbox (`dev`) tests: all 27
    failed a test. One plant first did not compile, and was rewritten.
  - Note: tests:
    - nadir-scene: 18 unit tests, 1 integration test and 3 doc tests.
    - The facade: 78 unit tests (82 with `dev`), 3 determinism tests (also
      run with `dev` and `nadir-core/profile`) and 2 doc tests.
    - The sandbox: 29 tests (30 with `dev`).
  - Note: not run here:
    - Windows and macOS: whether one `hashes.txt` holds there shows first
      in CI. If it does not, the fallback is in ADR-0025.
    - A session recorded with real keys, then replayed.
  - Note: after the task, the user recorded 647 ticks of the field scene
    with real keys (`--record walk.nrpl`, release); its headless replay,
    run by the session and again by the user, logged the same tick count
    and world hash, `d6b7bf3ff9719e12`.
  - Note: CI run 23, for the M4.7 commit `367f6fb`, passed on all three
    systems; the session saw it on the public Actions page. Each job runs
    `cargo xtask ci`, the determinism test with it, so the one
    `hashes.txt` held on Windows x86_64 and macOS arm64 as well as Linux.
    macOS x86_64 is not in CI. CodeQL run 4 passed on the same commit.

- [x] **M4.8 — collision: the 5,000-entity tick within budget**
  - Note (from M4.4): `facade_tick_5k` measured 6.3 ms on the i7-11800H,
    and `--scene stress-entities` 5.5 ms a tick in release, against 4 ms
    on min-spec: ADR-0021's revisit (ADR-0022). Of a jammed tick of
    6.6 ms, `nadir::movement` is 6.5 ms: 0.3 ms of rebuild, 5.5 ms of
    `move_and_slide` with 4,200 of 5,000 moves stopped, and about 0.6 ms
    from the queries that `set_position` widens. The triggers are
    0.15 ms.
  - Note (from M4.5): `stress-entities` now draws its walls as one tile
    layer: 5,001 sprites in 1 batch, and the walls in the 1 to 4 chunks in
    view. Its tick is unchanged: 5.0 to 5.7 ms in release on the
    i7-11800H, 2026-10-27.
  - Note (from M4.7): the determinism test (`cargo test -p nadir --test
    determinism`, in this task's Verify) compares the world after every tick
    with `crates/engine/tests/determinism/hashes.txt`. A change to
    `move_and_slide`'s results changes them: bless them again
    (`NADIR_BLESS=1`) and say why. An unchanged file shows the results
    stayed bit for bit. Iterate no `FastHashMap` in the tick path: its order
    is fixed per target only, and the hashes serve every system (ADR-0025).
  - Depends: M4.4
  - Do: make `move_and_slide` and its queries cheaper in nadir-collision,
    keeping ADR-0021's rules. Candidates:
    - gather the hash's candidates once per move rather than once per
      axis;
    - find the contacts in the first pass, or skip the second pass when
      the caller wants none (the facade drops them);
    - re-bucket a moved collider rather than widen every query by the
      largest move (an ADR: it changes ADR-0021's `set_position`).
  - Accept: the collision crate's property and scenario tests pass
    unchanged; `facade_tick_5k` and `collision_slide_5k` are recorded. No
    min-spec machine is named yet (M11.6 measures on one), so the user
    judges whether the new number leaves room for 4 ms there.
  - Verify: `cargo test -p nadir-collision -p nadir`;
    `cargo xtask bench collision`; `cargo xtask bench facade`
  - Note: decided by the user on 2026-10-29 (ADR-0026): all three steps
    below, and the old defect in `CollisionWorld::candidates` that the
    critique found goes to the backlog.
  - Note: built, in nadir-collision only, with no public API change:
    - `move_and_slide` gathers once, for the whole move, the solid
      colliders near it, in a fixed array of 32. More near it, or a mover
      of negative or not-a-number size, falls back to a query per sweep.
    - Each sweep takes its contacts from the pass that finds where it
      stops, remembering up to 16 stoppers. More than 16 take a second
      pass.
    - Hash entries hold the bounds their collider was hashed with. The
      hash records its widest collider, which the gather's margin counts.
      A crate-private `near_candidates` passes over the far ones.
    - A crate-private `Shortcuts` turns each shortcut off for the tests,
      and test-only counters show the fallbacks ran.
  - Note: the design critique made 28 points, and 26 survived their
    refuters. From them:
    - giants kept aside are gathered whatever their bounds;
    - the margin also counts the widest collider in the hash;
    - negative sizes are taken as their size;
    - a differential test with boundary scenarios;
    - the arrays are filled in place;
    - the two exceptions to "bit for bit" are named.
  - Note: the code review made 21 findings, several of them one point
    seen through two lenses: 16 real, 3 partly real and 2 refuted. Fixed:
    - A giant in one saturated hash cell broke the margin's "1,024
      cells". For a mover near the origin that takes cells under
      2^-14 px; with any cells, colliders past 2^31 cells. The hash now
      records its widest collider.
    - The second exception also covers an unmoved hashed solid whose half
      extent is 2^18 px or more.
    - The differential test could not see a margin of 0. Added: a tie at
      100,000 px, and giants hashed in cells of 1e8 and 1e-6 px.
    - The coverage asserts counted stand-ins. They now count the
      fallbacks.
    - The fillers were not all zeros, which cost a memset. Zeroing them
      saved about 3% of the facade tick and 5 to 8% of
      `collision_slide_5k`, as the review measured.
    - Wrong counts and overstated sentences in the docs, the rustdoc and
      the test comments.

    Not taken: storing each entry's hull at rebuild, which measured 1 to
    2% faster.
  - Note: 24 planted bugs, one at a time, in a copy of the tree, through
    `cargo test -p nadir-collision -p nadir --features nadir/dev`: 23
    failed a test. The survivor drops the 2^-16 growth of the prefilter's
    drift, which matters only with cells and moves of millions of pixels.
    It rests on the argument in `near_candidates`'s doc.
  - Note: measured on the i7-11800H, 2026-10-29, old and new interleaved
    and pinned to one core, medians of four rounds (ADR-0026):
    - `facade_tick_5k`: 6.32–6.38 ms before, 2.40–2.43 ms after.
    - `collision_slide_5k`: 2.17–2.19 ms before, 1.04–1.07 ms after.
    - `collision_hash_5k`: 1.43–1.45 ms before, 1.50–1.54 ms after, about
      4% slower (3.7 to 7.5% round by round) from the larger entries.
    - In three full unpinned runs earlier that day, of the code before the
      review, every benchmark moved by up to ±12% from one run to the
      next. Those runs were not saved.
    - `bench/baseline.json` now has `facade_tick_5k` (2.39 ms) and
      `collision_slide_5k` (1.05 ms), from a full run pinned to one core.
      In that run the other entries were 0.6% slower to 10.9% faster than
      their baselines. Those entries were left as they were, among them
      `collision_hash_5k` at +0.4%.
  - Note: `--scene stress-entities`, 12 s in release with `dev`:
    - Headless, timing 120 ticks after 120, 600 and 1,200 ticks of
      settling: 2.50–2.63 ms a tick after, 5.81–6.57 ms before.
    - In a window with `--no-vsync --fps 1000`: 2.1–2.3 ms after; 4.8–6.4 ms
      before, settling near 5.7 ms.
    - With vsync at 60 frames a second: 5.0–5.5 ms before, after 8.0 ms
      in its first second. After, a swing from 2.0 to 6.1 ms from one
      second to the next. The likely cause is the `schedutil` governor
      lowering the clock under the light load; the clock was not
      recorded.
    - The allocation reports are the same in both builds: 268 in the
      first second, then 0 a second, but 1 in each of the 4th and 5th.
  - Note: the moves are unchanged:
    - The determinism test's `hashes.txt` is unchanged, but its game never
      reaches the gather's edge cases.
    - The permanent differential test (`src/tests.rs`) runs 15,000 moves in
      about 2 s in debug.
    - A one-off run of its generator for 200,000 moves was compared with a
      frozen copy of the old `move_and_slide`. Every end matched, with
      zeros of either sign alike, and so did every contact set; 827 lists
      came in another order. The run covered:
      - 9,045 moves that fell back to per-sweep queries;
      - 99,459 sweeps that took a second pass;
      - 38,083 moves stopped by a giant.
    - It first caught a real slip: a negative-radius circle whose inverted
      bounds still fit one hash cell was dropped. Both filters now test the
      box round such bounds.
  - Note: tests:
    - nadir-collision: 37 unit tests, 11 query, 21 slide and 1 trigger
      test. The property and scenario tests that were there before pass
      unchanged.
    - The facade: 78 unit tests (82 with `dev`, `steady_ticks` among
      them) and 3 determinism tests.
  - Note: the user judged on 2026-10-29 that 2.4 ms on the i7-11800H
    leaves room for the budget, estimated at about 3.8–4.8 ms on a
    UHD 620-class laptop (an i5-8250U, say), unmeasured. The M4 exit
    criterion stays open until a min-spec machine measures it (M11.6).
  - Note: CI run 24, for the M4.8 commit `0ffc2df`, passed on all three
    systems; the session saw it on the public Actions page. The
    determinism test's one `hashes.txt` held on Windows x86_64 and macOS
    arm64 as well as Linux. CodeQL run 5 passed on the same commit.

**Exit criteria (M4):**

- The player explores a hand-built tilemap, collides cleanly, and y-sorts
  correctly around tall tiles.
- The 5k-entity stress scene runs at ≤ 4 ms per tick on min-spec.
  - Note (from M4.4): the scene is
    `cargo run --release -p sandbox --features dev -- --scene
    stress-entities`, whose report gives the time per tick and the
    allocations. `facade_tick_5k` times the same tick. Both miss 4 ms on
    the i7-11800H: see M4.8.
  - Note (from M4.8): on the i7-11800H, `facade_tick_5k` now takes
    2.4 ms, and the scene's tick 2.1–2.6 ms with the CPU kept busy. With
    vsync at 60 frames a second the scene's tick swings from 2.0 to
    6.1 ms, likely because the `schedutil` governor lowers the clock under
    the light load. A min-spec measurement should say which governor ran
    (ADR-0026).
- The determinism test passes.
- 0 allocations per tick in steady state.

---

## M5 — Content pipeline

- [x] **M5.1 — codec: adler32, inflate, PNG subset**
  - Depends: M0.5
  - Do: per the spec. Add the hand-made PNG test vectors and register fuzz
    targets for inflate and PNG.
  - Accept: all vectors decode correctly; 10 min of fuzz smoke with no
    findings.
  - Verify: `cargo test -p nadir-codec --features png`;
    `cargo xtask fuzz-smoke --secs 600 --target png`
  - Note: the user chose on 2026-10-30 (ADR-0027):
    - Grayscale at bit depths 1, 2 and 4 is supported, beyond the spec's
      list: every PNG color type and bit depth is.
    - The decoder is strict. It rejects the damage libpng loads (a bad CRC
      in an ancillary chunk, bytes after `IEND` or after the zlib stream,
      too much image data, a palette index past the palette, `PLTE` or
      `tRNS` where they may not be), and the docs list each difference
      from libpng (as GdkPixbuf loads it) that was measured.
    - The vectors' generator, `crates/codec/tests/png/make_vectors.py`, is
      committed.
    - CI's fuzzing stays at 120 s a target (a note on M5.2).
  - Note: built, in nadir-codec and xtask:
    - `adler32::checksum`; `inflate::zlib` and `inflate::raw`; behind the
      new `png` feature, `png::decode` into an `Image` of RGBA8 pixels and
      the names of the color and text chunks it ignored.
    - `CodecError` gains `Inflate` and, with `png`, `Png`, both with the
      byte offset of the problem, and becomes `#[non_exhaustive]`.
      nadir-codec gains a normal dependency on nadir-core, for `crc32`.
    - Inflate accepts what zlib 1.3 decodes to its end given its largest
      window, but rejects bytes after the stream and output past the limit.
      16-bit samples round to the nearest 8-bit value, `round(v / 257)`.
    - Fuzz targets `inflate` and `png`, with 15 and 22 seeds. The `png`
      target repairs a copy of each input, so that mutations get past the
      checksums; the `inflate` target checks its own answers.
  - Note: a design critique made 42 points, and 21 survived their
    refuters. From them: passes of Adam7 with no columns have no rows (the
    design's sum counted their filter bytes); the PNG fuzz repair keeps the
    `IDAT` chunks as they are and finds chunks again after an insertion;
    `tRNS` values are masked to the bit depth, as libpng does; `cICP`,
    `mDCV` and `cLLI` are reported; `CodecError` is `#[non_exhaustive]`;
    the inflate target checks its answers; Go's image/png became a second
    oracle; and the vectors gained padding bits, first-row filters and
    tiny interlaced sizes.
  - Note: the code review made 37 findings: 31 confirmed by both of their
    verifiers, 5 by one and 1 by neither. Fixed:
    - A match copied a byte a call at distance 1, not doubling as its
      comment said: a 64 KiB PNG of one color took the `png` target 15 s
      in a debug build, past the hang limit.
    - The PNG decoder kept a 48-byte record for every `IDAT`, empty ones
      too, and copied split image data with a growing `Vec`. It now reads
      the chunks' headers again, so that nothing grows with their number,
      and copies once, to the exact size.
    - An image data size past a `usize` was reported as the pixels passing
      the limit: it is `ImageDataTooLarge` now.
    - An empty palette `tRNS` is accepted, as libpng and Go accept it.
    - The fuzz repair built overlapping chunks, which made it quadratic
      (a 64 KiB input took 17.6 s), inflated with the 256 MiB limit, and
      left several repairs untested. It now walks ranges, inflates to 1 MiB
      at most, also cuts bytes after the zlib stream, re-packs whenever the
      image data is the wrong size, takes the first chunk as `IHDR` of 13
      bytes, and ends at the first `IEND`; a test catches each repair taken
      out.
    - The docs' list of differences from libpng was missing cases (a second
      `tRNS`, one before `PLTE` or of a wrong length, a stray `IDAT`, a bad
      suggested `PLTE`), and their memory bound missed Adam7's filter bytes
      and the copy of split image data. Several comments had wrong numbers.

    Not taken: fuzzing a release build (on M5.2's note) and reading the
    image data across chunks without a copy.
  - Note: 36 planted bugs in the codec and the repair, one at a time, in a
    copy of the tree through `cargo test -p nadir-codec --features png` and
    `cargo test -p xtask fuzz`: 31 failed a test at first, 4 survived and
    1 did not build. Tests were added for the survivors (an ancillary CRC,
    image data compressed over 900:1, a bad code at the end of the input,
    the repair finding its place) and the plant was fixed: then all 36
    failed. Of 15 more in the reworked repair, 13 failed a test at once.
    One of the two that survived was in a step the walk made redundant,
    which was dropped; the other's step got a test. A fix check of the
    review's findings then found two more repairs no test caught (the
    walk's backward shift, and cutting a chunk short), and the IHDR guard
    applying to later chunks: fixed, with tests that fail without them.
  - Note: the evidence, from scratch tools not committed:
    - Inflate against zlib 1.3 (Python's), a stream accepted when zlib
      reaches its end with no input left: 100,000 streams (valid ones at
      every level, strategy, window and memory level; mutated ones; and
      hand-assembled dynamic and fixed blocks), and 30,000 more after the
      review's fix, with 0 mismatches. zlib also decodes all 6,000 streams
      of the property tests' encoder to the expected bytes.
    - The 109 vectors: libpng 1.6.43 (GdkPixbuf 2.42.10) gives the same
      pixels, exactly with the generator switched to truncation; Go 1.26.9's
      image/png the same on 107, all but `g2n_trns_masked` and
      `p2n_pal256`.
    - Real files: of the 48 in Go's PngSuite copy and test data and the
      4,033 PNGs under `/usr/share`, `/usr/lib` and `/usr/local/go`, every
      file that both Go and the decoder accept gives the same pixels. Each
      that either rejects is broken on purpose; the decoder alone rejects
      Go's `invalid-palette.png`, for its palette index.
    - Each documented difference from libpng was measured with a file made
      for it.
    - Of 20,000 inputs mutated from the seeds, 2 reach the image data as
      they are; repaired as the `png` target does, 9,370 (47%) do, and
      4,141 (21%) reach the filters.
  - Note: verified on 2026-10-31, on the final code:
    - `cargo test -p nadir-codec --features png`: 130 unit, 4 inflate,
      16 JSON, 6 PNG, 3 QOI and 4 doc tests. `cargo test -p xtask`: 172.
    - `cargo xtask fuzz-smoke --secs 600 --target png`: 3,768,583 inputs,
      clean. `--target inflate` for 600 s too: 9,498,312 inputs, clean.
      (Earlier runs, on the code before the review's fixes and before the
      fix check's: 8.0 and 7.4 million, then 3.9 and 9.2 million, clean.)
    - `cargo xtask ci`: ok. `cargo doc --workspace --no-deps
      --all-features` with warnings as errors: clean.
  - Note: CI run 25, for the M5.1 commit `467d86e`, passed on all three
    systems; the session saw it on the public Actions page. It took 9 min
    35 s, against 5 min 34 s for M4.8's run 24: the Linux job now fuzzes
    four targets for 120 s each. CodeQL run 6 passed on the same commit.

- [x] **M5.2 — codec: KLZ, KBJ, BMFont, WAV**
  - Note (from M5.1): CI fuzzes every target for 120 s on each push, in
    the Linux job of 30 minutes at most: 8 minutes with M5.1's `inflate`
    and `png`. M5.2's four targets would make 16. Set a total budget, or add
    the nightly job `docs/04-quality.md` describes, and run less on each
    push. The user chose on 2026-10-30 to leave CI as it is until then
    (ADR-0027). `cargo xtask` builds the fuzzer in the dev profile: a
    review measured `png` at 1/13 and `inflate` at 1/8 of their release
    speed, so a profile with optimization and overflow checks would buy
    more inputs in the same time.
  - Depends: M0.5
  - Do: per the spec, with test vectors and fuzz targets.
  - Accept: round-trips pass; malformed input is rejected.
  - Verify: `cargo test -p nadir-codec`;
    `cargo xtask fuzz-smoke --secs 300`
  - Note: the user chose on 2026-10-31 (ADR-0028):
    - CI fuzzes each target for 30 s, with `cargo xtask` built in a new
      `xtask` profile (dev at `opt-level = 3`, so overflow checks and debug
      assertions stay on). The hang limit is 2 s, not 10, and each target
      reports its slowest input. The nightly job stays with M11.7.
    - KBJ stores infinities exactly, and writes every NaN as the quiet NaN
      `0x7ff8_0000_0000_0000`, the only one `decode` accepts.
    - The WAV reader is strict, as the spec has it: 8-bit and 32-bit
      integer PCM, and a block alignment other than the format's, are
      rejected, with errors that say to export again.
  - Note: built, in nadir-codec and xtask:
    - `klz::decompress` and `klz::compress`; `kbj::encode`, which takes
      `Limits` and refuses what `decode` would, and `kbj::decode`, which
      accepts one encoding per value; `wav::decode` into a `Wave` of `f32`
      samples; `bmfont::parse` into a `Font`. `CodecError` gains `Klz`,
      `Kbj`, `KbjEncode`, `Wav` and `BmFont`.
    - Each subset is in `docs/subsystems/assets-and-codecs.md`. KLZ's spec
      now says how a stream ends: with a block of literals only, whose
      token's match half is 0.
    - Vectors: 30 KLZ streams and 21 WAV files, each set from a
      standard-library Python generator committed beside it, which shares
      no code with the codec; 6 hand-written BMFont files in the dialects
      of AngelCode's BMFont and Hiero; KBJ bytes worked out by hand in its
      unit tests. Round trips of random values for KLZ and KBJ.
    - Fuzz targets `klz`, `kbj`, `bmfont` and `wav`, with 10, 10, 6 and 8
      seeds. `klz` decodes a stream that ends short again at the size it
      reached, and round-trips each input through `compress`; `kbj`
      checks that every file that decodes encodes back to itself. The
      `png` target now decodes to 16 MiB of pixels at most, so that no
      valid input comes near the hang limit.
  - Note: measured. libsndfile 1.2.2 reads the 21 WAV vectors to the same
    samples. Of the 294 WAV files on the development machine, 288 decode to
    libsndfile's samples bit for bit; the other 6 are rejected as ADR-0028
    says (5 are 8-bit or 32-bit integer, 1 has a wrong block alignment).
    The 5 BMFont files on the machine, game fonts with DDS pages, are
    rejected: none has `page` lines. A BMFont line of 1 MiB parses in
    0.01 s. Optimized, the fuzzer runs 3 to 15 times as fast as in the dev
    build (`klz` 3.4, `png` 14.7).
  - Note: a design critique (8 agents), a code review (10) and a review of
    its fixes (6). Among what they found, and was fixed:
    - KBJ reserved room for each open container's claimed count: 1.9 GB
      for a file of 1 MB. It now reserves 1,024 entries ahead at most, and
      a test counts what is reserved.
    - BMFont ignored `charset` (Windows-1252 ids read as C1 controls),
      `packed`, `xFpBits`, the fallback glyph of id -1 and Snowb's
      `unicode=1`, and took time quadratic in a line's length (15.7 s for
      1 MiB). It now splits each line as it reaches it, in linear time.
    - WAV rejected files that leave out the pad byte after odd data, as
      GStreamer writes them; its errors for extensible formats pointed at
      the wrong field.
    - KLZ accepted a stream that ends after a match.
    - A valid PNG of 45 KB took the `png` target 1.3 to 2.1 s, as long as
      the new hang limit; hence its 16 MiB cap.
  - Note: 70 planted bugs, one at a time, in a copy of the tree through
    `cargo test -p nadir-codec --all-features` and `cargo test -p xtask`:
    69 fail a test on the final code. The first 53 left 5 survivors, and
    tests were added for 4. The one left: taking out the `kbj` target's
    encode-back assertion, which fires only when the codec is wrong.
  - Note: not taken. A Python generator for KBJ (the bytes are worked out
    by hand, and round trips cover the rest); repairing WAV inputs in the
    fuzz target (12 % of mutated inputs decode as they are); BMFont
    metamorphic checks in its target. The reservation count is a test of
    KBJ alone: the fuzzer still counts no allocations (M11.7's note).
  - Note: verified on 2026-10-31. `cargo test -p nadir-codec`: 195 tests
    passed (232 with `--all-features`). `cargo xtask fuzz-smoke --secs
    300`: no findings in any of the 8 targets, from 29.6 million inputs
    (`png`) to 715 million (`wav`). `bmfont` and `png` changed after that
    run, and ran clean again for 300 s each on the final code (107 and 28.9
    million inputs). `cargo xtask ci`: ok. CI has not run this code yet.

- [x] **M5.3 — assets: async server, worker pool, scopes, LooseSource**
  - Note (from M4.7): asset loads finish only in a drawn frame, and a
    headless run (`App::update`) finishes none. A replay recorded in the
    window must not depend on when a load finished: let ticks wait for a
    load at a tick the simulation decides, or keep tick systems off load
    state (ADR-0025).
  - Depends: M3.2
  - Note (from M3.2):
    - `load` reads and decodes at once, and `finish_completed_loads`
      finalizes, so moving decoding to workers keeps the API.
    - `load` takes `&mut self`. The spec before M3.2 had `&self`, which
      needs interior mutability: keep `&mut self` unless workers need
      otherwise.
    - Paths are already ASCII-lowercased and checked (`crates/assets/src/path.rs`).
    - Unloading a scope must destroy GPU textures, which `Asset` has no hook
      for yet.
    - The root directory is the only source so far: `AssetServer::new(root,
      ..)`.
  - Note (from M4.6): the facade's `Clips` is outside the asset server and
    its scopes, as `TileLayers` is: a level's clips must be removed with its
    scope (ADR-0024).
  - Do: worker threads; decode on workers and finalize on main; load
    states; scopes (global/level/transient); `Source`, `LooseSource`; path
    normalization.
  - Accept: a load storm of 1,000 assets completes with no main-thread
    stall over 4 ms per frame; unloading a scope frees its assets.
  - Verify: `cargo test -p nadir-assets`
  - Note: decided here, in ADR-0030 (Proposed: the user has not reviewed
    it yet):
    - `load` loads in `Scope::Global`, and `load_in(path, scope)` in
      `Global`, `Level` or `Transient`. An asset belongs to every scope it
      was loaded in, and `unload_scope` frees those it leaves in none.
    - Each server starts `clamp(cores − 2, 1, 4)` workers, not the
      architecture's `cores − 1`, which leaves the main thread a spare
      core.
    - `finish_completed_loads` makes assets for 2 ms a call at most
      (`set_finish_budget`), at least one, and never waits.
      `finish_all_loads` waits for every load. Offscreen frames call it, so
      recordings stay the same each run; a window's frames call the first.
    - The 4 ms criterion holds for every frame's finish in every build, and
      for the whole first frame, the 1,000 `load` calls included, in an
      optimized build: `cargo test --release -p nadir-assets --test storm`.
      An unoptimized `load` costs about 3 µs.
  - Note: built, in nadir-assets, nadir-render and nadir:
    - `nadir-assets`: the worker pool (`workers.rs`); `AssetPath`;
      `Source` (`read`, and `modified` for M5.17) and `LooseSource`;
      `Scope`, `AssetServer::{with_source, load_in, unload_scope,
      set_finish_budget, finish_all_loads}`; `Asset::release`, with a
      default. A panic while reading or decoding fails that asset alone.
      The M4.7 note above stands as ADR-0025 put it: a load finishes at a
      frame nobody can know ahead, so tick systems stay off load state.
    - `nadir-render`: `Texture::release` destroys the GPU texture.
    - `nadir`: `Offscreen::frame` waits for the loads. The render and
      engine tests that relied on `finish_completed_loads` making an asset
      loaded just before now wait for it with `finish_all_loads`, or find
      the frame that draws it.
  - Note: measured on the i7-11800H, 2026-10-31. The storm of 1,000 QOI
    images of 64 × 64: optimized, the 1,000 calls took 0.55 to 0.58 ms,
    the slowest finish about 1 ms, and the storm 8 ms over 5 frames.
    Unoptimized, the calls took 2.5 to 2.9 ms, every finish 2.2 ms at
    most, and the storm about 160 ms over 50 frames. On 2 to 4 CPUs
    (`taskset`), beside up to two busy processes, it passed every run. The
    sandbox's three captures, 600 frames each, are byte-identical before
    and after (HEAD's build against this one).
  - Note: one review round, 4 reviewers and a skeptic for each: 19
    findings, 16 confirmed, 2 in part and 1 refuted. Fixed:
    - With `cores − 1` workers, a busy process on 4 CPUs held the main
      thread for a time slice: frames of 4.2 to 5.6 ms. Hence `cores − 2`,
      and the storm passing in one run of three.
    - The order between types was the hash map's, and one budget let a
      type's backlog hold the others back: the types now take turns at
      going first, and the docs say the order holds within a type.
    - `Assets` had stopped being `Sync`.
    - Tests: one for offscreen frames that wait, which fails 5 of 5 if
      they do not; the worker drop test now fails if `Drop` does not wait;
      two tests that would have hung now fail; the storm's directory is
      the process's own.
    - Docs: freeing is outside the budget; a shorter scope keeps an asset
      too; M5.10's note on `load`.
  - Note: not taken. No automated check runs the optimized storm: CI and
    `cargo xtask ci` run the dev profile only, so the first-frame half of
    the criterion is checked by hand, as M4.8's numbers were. The refuted
    finding asked for a revisit trigger of 500 ms, the overview's level
    load target, which applies anyway.
  - Note: verified on 2026-10-31. `cargo test -p nadir-assets` (the Verify
    line): 19 unit, 16 server, 1 storm and 2 doc tests passed.
    `cargo test --release -p nadir-assets --test storm`: passed 3 runs of
    3. `cargo xtask ci`: ok, 1,270 tests, with GL on the RTX 3070. CI has
    not run this code yet, and neither Windows nor macOS has.
  - Note (2026-12-26, the user's choice): the 4 ms is no longer checked by
    `cargo test`, whose storm failed on busy CI machines, but by the
    benchmark `asset_storm_1k`, in release mode: `cargo xtask bench
    asset_storm` fails over 4 ms. That covers the first frame's half of the
    criterion too (ADR-0133).

- [x] **M5.4 — cook: CLI, cache, textures, atlas packer**
  - Note (from M3.5): the sandbox has a hand-made atlas,
    `assets/sprites/atlas.qoi`, with its regions as constants in
    `games/sandbox/src/stress.rs`. Cooked atlases replace both.
  - Note (from M4.5): the sandbox's tile set, `assets/sprites/tiles.qoi`
    (8 × 4 tiles of 16 pixels, its tiles named in
    `games/sandbox/src/map.rs`), is hand-made too. A `TileSet` must be a
    whole texture cut into equal tiles, with no padding (ADR-0023): pack
    tile sets as pages of their own, or revisit that ADR.
  - Note (from M4.6): the person's walk is hand-made too:
    `assets/sprites/person.qoi` (5 frames of 12 × 20 in a row, standing,
    then 4 of a walk) and the atlas's 4 walk frames (`stress::WALK`). A
    `ClipFrame` has no size or pivot of its own, so a trimmed frame would
    be stretched to its Sprite's size (ADR-0024). Pack animation frames
    untrimmed, or give `ClipFrame` (`#[non_exhaustive]` for this) a size
    and pivot that `nadir::animate` writes. Then a flip must mirror about
    the pivot: render's flip mirrors about the quad's center, for every
    sprite.
  - Note (from M5.1): `png::decode` logs nothing. It names the color and
    text chunks it ignored in `Image::ignored`, and the cook warns once for
    a file that names any, with the file's path (ADR-0027). Of the 4,033
    PNGs on the development machine, 3,109 have none of these chunks, 739
    only text chunks, 25 only `sRGB` (with text or not), and 160 another
    color chunk: decide whether text alone, or `sRGB` alone, deserves the
    warning.
  - Note (from M5.1): pass `png::decode` limits with a raised
    `max_texture_dimension`. A source sheet is sliced and packed, so it may
    be wider than any texture: one row of 129 frames of 64 px is wider than
    8,192 px. `max_decoded_bytes` still bounds it.
  - Depends: M5.1, M5.2, M2.4
  - Do: the `nadir-cook` library and CLI; the incremental cache; the
    PNG → trim → MaxRects atlas (padding + extrusion) → QOI pipeline;
    `xtask cook`.
  - Accept:
    - Cooking twice is byte-identical.
    - Changing one PNG re-cooks only its atlas group.
    - Case-colliding paths are rejected.
  - Verify: `cargo test -p nadir-cook`; `cargo xtask cook` twice and
    compare hashes
  - Note: the user chose on 2026-10-31 (ADR-0031):
    - The cook alone. PNG sources of the sandbox's sprites go into
      `assets/sprites/`, and the sandbox keeps drawing its QOIs: a runtime
      atlas loader and the sandbox's switch are M5.5, right after this
      task, which M5.6 depends on.
    - Every frame is trimmed, and the atlas records each frame's offset
      and untrimmed size, for M5.6's `ClipFrame` size and pivot. Tile sets
      are pages of their own, untrimmed and unpadded.
    - A PNG warns once for a color chunk other than `sRGB` (`gAMA`,
      `cHRM`, `iCCP`, `cICP`, `mDCV`, `cLLI`): neither text nor `sRGB`
      alone does, which changes ADR-0027's rule (M5.1's note).
    - Files no pipeline cooks yet are listed once a run and left alone.
  - Note: built, in nadir-cook and xtask:
    - `nadir_cook::cook(source, out, &Options)` and its `Report`; the CLI
      `nadir-cook [--force] SOURCE OUT`; `cargo xtask cook [--force]`,
      which runs it in release mode on `assets/` and `target/cooked/`.
    - The modules: the walk and its rules (`scan.rs`, the rules a pure
      function over what the walk lists), sidecars and `atlas.jsonc`
      (`config.rs`), trimming and extrusion (`image.rs`), MaxRects
      (`pack.rs`), a group's pages and atlas file (`atlas.rs`), the cache
      (`cache.rs`).
    - The formats, in `assets-and-codecs.md`: the sidecar, `atlas.jsonc`,
      the atlas file and the cache, both version 1.
    - Source PNGs decode with any width or height PNG allows (M5.1's
      note): a strip of 8,320 × 1 cooks into 130 frames.
    - `assets/sprites/`: `person.png` (with `{ "frames": [12, 20] }`),
      `tree.png`, `rock.png`, `grass.png` and `tiles.png` (with
      `{ "tiles": [16, 16] }`), converted pixel for pixel from the QOIs by
      a standard-library Python script (not committed). A test checks the
      cooked pixels against the QOIs. `atlas.qoi` has no source: it held
      the same sprites.
  - Note: a design critique, 3 critics and a skeptic for each, before any
    code: 35 points, 4 refuted. Among those taken: page sizes in the
    atlas, without which no `uv` can be computed; tile set pages named
    after their sprite, so that a group's other pages cannot move them;
    cache paths checked before they are read, and the cook owning
    `atlas/` rather than deleting what a cache names; group names
    lowercase; collisions found per folder, by Unicode's case; skipped
    files never failing the cook; the scan's rules tested on lists, since
    Windows and macOS cannot make two names that differ only in case.
  - Note: one code review round, 4 reviewers and a skeptic for each: 19
    findings, 18 confirmed in full or in part, 1 refuted. Fixed:
    - Sprites and tile sets' pages followed the order and case the files
      were found in: after a rename of case alone, which the cache does
      not see, a cook was up to date but not what a clean cook writes.
      They now go by name, and a test renames and compares.
    - Greek's final sigma got past the case rule (`str::to_lowercase`
      keeps `σ` and `ς` apart); names are now folded, upper then lower.
      Folders of outputs that differ in non-ASCII case would have made the
      cook remove a group's own files on Windows and macOS: refused now.
    - A link or a name not UTF-8 among the files the cook reads was
      skipped, so a linked sidecar quietly cooked its image whole: an
      error now. An argument that is not valid Unicode is a usage error,
      not a folder with its bytes replaced. A refused cook made its
      output folder inside the source: it now checks first.
    - The prune compared every pair of free rectangles: 16,000 frames took
      about 4 minutes in release. Only the new parts are checked now, to
      the same packing, which a property test checks.
    - Tests: the shipped group cooked twice (with its output sort taken
      out, the cache failed and every test passed), two packed pages, a
      sheet of two rows, the default pivot of a frame wider than tall;
      `con.txt`, which Windows 10 opens as the console, moved from the
      disk to the list tests.
  - Note: verified on 2026-10-31. `cargo test -p nadir-cook`: 22 unit, 2
    CLI and 28 integration tests passed. The Verify line, run so that it
    can fail: `cargo xtask cook`, then `cargo xtask cook --force` into the
    same folder, then into an emptied one, gave the same bytes each time
    (hashes of every file), and a plain cook after them found the group up
    to date. The atlas files were also the same as before the review's
    fixes. Two order tests fail with the name sort taken out. CI has not
    run this code, nor has Windows or macOS.

- [x] **M5.5 — the game draws cooked atlases; the sandbox's sprites are cooked**
  - Note (from M5.4, ADR-0031): the cook writes `atlas/<group>.kbj`
    (version 1) and its pages into `target/cooked/`
    (`assets-and-codecs.md`, "Atlas file"): each page's path and size, and
    each sprite's frames in page pixels, with their trimmed offset and
    untrimmed size, and its pivot, or a tile set's tile size.
    `assets/sprites/` holds the sandbox's sprites twice: the hand-made
    QOIs it draws, and the PNGs, with sidecars, that the cook packs, pixel
    for pixel the same.
  - Note (from M3.5, through M5.4): the sandbox has a hand-made atlas,
    `assets/sprites/atlas.qoi`, with its regions as constants in
    `games/sandbox/src/stress.rs`. Cooked atlases replace both.
  - Note (from M4.5, through M5.4): the field's tile set, `tiles.qoi`
    (8 × 4 tiles of 16, named in `games/sandbox/src/map.rs`), is
    `sprites/tiles.png` with `{ "tiles": [16, 16] }`: its page,
    `atlas/sprites/tiles.tiles.qoi`, is the image as it is, as ADR-0023's
    `TileSet` needs.
  - Note (from M5.4): the person's walk frames trim to 10 and 12 pixels
    wide. Until M5.6 gives `ClipFrame` a size and pivot, a trimmed frame
    is stretched to its sprite's size: keep the sheet whole with
    `"trim": false`, or place each frame by its offset.
  - Depends: M5.4
  - Do: an asset that reads an atlas file and gives its sprites by name
    with their `uv`s; the sandbox, its tests, the demo page (`xtask site`,
    ADR-0029) and the download load cooked sprites from
    `target/cooked/`, cooked first; retire the hand-made QOIs and
    `stress.rs`'s region constants.
  - Accept: the sandbox draws only cooked sprites; its three captures are
    unchanged, or each change is explained.
  - Verify: `cargo xtask cook`; `cargo test -p sandbox`; `cargo xtask
    site`
  - Done 2026-10-31 (ADR-0033). The user chose `AssetServer::load_now`, a
    `cook` check in `cargo xtask ci` before `test`, the grass on the
    sprites' page (one batch), and the change across seven crates: codec,
    assets, render, the facade, the sandbox, xtask and the cook's tests.
    - Built: `nadir_codec::atlas::parse` (strict, the version read first,
      errors by member path, fuzz target `atlas` asserting what it
      promises); the cook reads each atlas it writes with it; render's
      `Atlas` asset and `Atlas::load_pages`; `load_now(_in)`;
      `Sprite::from_atlas`; the sandbox from `target/cooked`, or `assets`
      beside its executable, refusing a missing or stale cook with "run
      `cargo xtask cook`"; the person's sheet cooked whole
      (`"trim": false`); the hand-made QOIs and `stress.rs`'s regions
      removed; `cargo xtask site` cooks first and ships
      `target/cooked/atlas` alone.
    - A design critique of 28 points before the code led to: the version
      checked first; the cook checking its output with the reader;
      `from_atlas` taking the sprite (its pivot is in pixels, the
      `Sprite`'s normalized) and saying what it does not suit; the stale
      cook refused; `load_pages`; `cook` listed once in xtask's help; the
      download taking only `atlas/`; the M3.5 feature's and the bench's
      batch counts.
    - Captures, on llvmpipe, against captures of HEAD made before the
      change: all 1,800 frames byte for byte the same, and the world
      hashes the same (field `9912a04b202a07fc`, stress-sprites
      `a1f04a806ac57d1e`, stress-entities `9a1fddda443950b8`). Mean
      batches: field 17.7 to 9.4, stress-sprites 2 to 1, stress-entities
      1. The download, unpacked, draws the field's 600 frames the same.
    - One change no capture shows: sprites on one page that tie on feet y
      are drawn in extraction order, the props before the person, where
      texture handles used to order them (ADR-0033).
    - Verify: `cargo xtask cook` cooked 1 group, 5 sprites on 2 pages;
      `cargo test -p sandbox`, 33 passed; `cargo xtask site` on llvmpipe
      wrote the page, 3 scenes, 42 features; `cargo xtask fuzz-smoke
      --target atlas --secs 20`, 12.6 million inputs, no finding.

- [x] **M5.6 — cook: Aseprite animations, data, fonts**
  - Note (from M4.6, ADR-0024):
    - Clips are `nadir::Clip`s in the facade's `Clips`, the only source of
      `Handle<Clip>`: a clip never becomes an asset of the asset server.
    - nadir-cook cannot depend on the facade. The cooked KBJ holds, per
      clip, a name, loop or once, and frames of an atlas page path, a
      region and milliseconds (`assets-and-codecs.md`). A facade loader
      resolves the pages with `AssetServer::load` and adds the clips to
      `Clips` under their names: add a name index (`find`, `name`).
    - It checks the data first: `Clip::new` panics on no frames or a frame
      of zero. Add `Clip::try_new`, or check before.
    - A tag's direction (forward, reverse, ping-pong) and repeat count
      expand to the frames Aseprite plays: no count gives
      `Playback::Loop`, and a count N the sequence N times, then
      `Playback::Once`.
    - The sandbox builds its clips in `Gait::new`
      (`games/sandbox/src/main.rs`), from the cooked atlas's
      `sprites/person` frames (`Sprites::load`, since M5.5). Its crowds
      start each walker at its own point with `Animator::starting_at`,
      from one walk clip.
  - Depends: M5.4, M4.6, M5.5
  - Note (from M5.5, ADR-0033): `assets/sprites/person.sprite.jsonc` says
    `"trim": false`, and the sandbox refuses trimmed person frames: turn
    trimming back on once a `ClipFrame` has a size and pivot, and update
    `Sprites::load`'s check. `Sprite::from_atlas` takes the trimmed size
    and normalized pivot of one frame: animating or flipping such a sprite
    needs the per-frame size and pivot, and a flip about the pivot, that
    this task adds. Its normalized pivot rounds in `f32` for some sizes
    (7/13 × 13 is 7.0000005): place by pixels, or test fractional
    positions. A sheet's frames now come by name from render's `Atlas`
    (`sprite(name)?.frames()`), with `Atlas::load_pages` for their
    textures.
  - Note (from M4.6, through M5.4): a `ClipFrame` has no size or pivot of
    its own, so a trimmed frame is stretched to its Sprite's size
    (ADR-0024). The atlas now records each frame's offset (`ox`, `oy`) and
    untrimmed size (`sw`, `sh`), and its sprite's pivot (ADR-0031): give
    `ClipFrame` (`#[non_exhaustive]` for this) a size and pivot that
    `nadir::animate` writes. Then a flip must mirror about the pivot:
    render's flip mirrors about the quad's center, for every sprite.
  - Note (from M5.4): an Aseprite sheet joins its folder's atlas group:
    `atlas::cook` takes the group's members, and a sheet's frames would
    come from its JSON rather than a sidecar's `frames`.
  - Note (from M5.2): `bmfont::parse` reads the text and nothing else.
    The font cook still has to:
    - resolve `Font::pages` beside the `.fnt` under the path rules of
      `.claude/rules/parsers.md` (no `..`, no absolute paths);
    - check that each page is a PNG of `scale_w × scale_h`;
    - check that the alpha holds the glyphs: `Font::channels[0]` is 0
      (the glyph) or 2 (glyph and outline), or `None`, as from Hiero;
    - decide what draws a character the font lacks: `Font::fallback`
      when BMFont wrote one, else `?`, else an error;
    - sort glyphs by id and kerning pairs by their ids, since `Font`
      keeps the file's order and cooked output must be deterministic.
  - Do: the Aseprite `json-array` + tags importer → clips; JSONC → KBJ;
    BMFont → font asset.
  - Accept: sandbox animations come from Aseprite exports.
  - Verify: `cargo test -p nadir-cook`; `cargo dev` (manual)
  - Done 2026-11-01 (ADR-0035). The user chose one task across six crates
    (codec, render, the facade, the cook, the sandbox, xtask), clips in the
    atlas file (version 2) rather than `anim/<name>.kbj`, render's flip
    about the pivot, and the sandbox's export written by hand in
    Aseprite's format, as Aseprite is not installed here.
    - Built: `nadir_codec::aseprite` (the json-array subset, each tag
      expanded to the frames Aseprite plays, checked against its
      `doc_exporter.cpp` and `playback.cpp`; fuzz target `aseprite`); atlas
      version 2 with each sprite's clips, and render's
      `AtlasSprite::clips`; `ClipFrame::placement` and `from_atlas`,
      `Clip::try_new`, `ClipError`, and `Clips::add_named`, `find`, `name`
      and `add_atlas`; `nadir::animate` writing a frame's size and pivot;
      the flip about the pivot, and the snapped offset rounded to 1/256; the
      cook's exports (their sheets taken, frames placed in their canvas,
      tags as clips), fonts (pages checked, glyphs as trimmed frames,
      `atlas/<font>.font.kbj`) and data (`assets/data/**/*.jsonc` →
      `data/<path>.kbj`), the cache's inputs being every file read; the
      sandbox's person from `assets/sprites/person.json`, trimmed again,
      its gait from `Clips::add_atlas`, its crowds' stagger from the walk's
      length.
    - The design critique made 33 points; its refuters threw out one. From
      them: a one-frame tag shown on every repeat, `repeat` at most 65535
      and each tag's clip counted, with those before it, before it is made;
      the sheet and pages
      claimed before grouping, matched as asset paths; a frame's own
      image, for fonts of several pages; inputs of every file read; data
      only below `data/`; fonts' files beside their atlas; `ClipFrame`'s
      one `placement`; `add_atlas` all or none, returning handles; and the
      snapped offset rounded, as the note above asked about pivots that
      round in `f32` (`pixel_perfect_sprites_snap_their_corner_as_their_pixels_would`
      fails with the rounding taken out).
    - Captures, on llvmpipe, against captures of HEAD (`e72175f`) made
      before the change: all 1,800 frames byte for byte the same, and the
      world hashes (field `9912a04b202a07fc`, stress-sprites
      `a1f04a806ac57d1e`, stress-entities `9a1fddda443950b8`) and mean
      batches (9.4, 1, 1) the same. The person's frames are 10 and 12
      wide, placed by their offsets; their pivots normalize exactly
      ((6 − 1)/10 and 6/12), so the captures do not test a pivot that
      rounds: the render test above does.
    - Verify: `cargo test -p nadir-cook`, 24 unit, 2 CLI and 41
      integration tests passed. `cargo dev` on Linux (Wayland session,
      XWayland, Mesa, Intel UHD Graphics TGL GT1), 10 s of the field: 60
      ticks and 60 frames a second, 57 sprites in 9 batches, 0 not ready,
      no warnings, and no allocation after the first second; no key was
      pressed. The session looked at captured frames of the person walking
      right and left, which step through the walk and mirror about the
      feet; no person watched the window. `cargo xtask fuzz-smoke --target
      aseprite --secs 20`, 3.7 million inputs, and `--target atlas`, 10.5
      million, found nothing.
    - The code review made 14 points, all low, every one real at least in
      part, all fixed: a font's page could name a PNG in a subfolder (now
      a file name beside the font, as an export's sheet is); data outputs
      were left out of the name check, and data jobs went by their paths
      as found rather than by name; the sandbox never checked the `stand`
      clip's frames (it now fails if the tag takes two); four of the snap
      test's six cases passed without the rounding (each now must fail
      without it); and docs that said split layers are refused, the atlas
      file's section was version 1, clips were counted with checked
      arithmetic before any was made, `add_atlas` returned handles by full
      name, and a missing glyph draws `?` whatever BMFont's fallback.
    - Not from Aseprite itself: the sandbox's export and the codec's
      vectors are written by hand from its source. A real export of the
      person can replace `person.json` without other changes.

- [x] **M5.7 — codec: LDtk, level file and prefab file readers**
  - Note (from M5.10, ADR-0038): M5.10 was split into M5.7, M5.8, M5.9
    and M5.10, each of at most three crates, run in that order. ADR-0038
    records the split, the LDtk version (1.5.3), the conventions for what
    LDtk has no notion of, the level file's format, the prefab file's, and
    the answers to the questions the split raised.
  - Note (from M4.5, ADR-0023): a level file holds tile layers, the grid
    from the IntGrid, with `grid.layer` the layer the prefabs call "World"
    (the sandbox's `map::WORLD`), and tall tiles, each a block of its tile
    set (`TileSet::block_uv`) with its feet at the bottom of its cell, as
    the sandbox's tall walls are (`games/sandbox/src/map.rs`).
  - Depends: M5.6
  - Do:
    - ADR-0038; this split in the roadmap and in `docs/features.jsonc`;
      the forward references to M5.10 in the docs pointed at the task that
      now does the work.
    - `nadir_codec::ldtk`, for the cook: `parse_project` reads a `.ldtk`
      of `jsonVersion` 1.5.x, and `parse_level` an external `.ldtkl`
      against its project, the members ADR-0038 lists, with the checks it
      lists, and errors that name the member path.
    - `nadir_codec::level`: `parse` reads `levels/<name>.klvl`, version 1
      (KBJ), strictly, version first.
    - `nadir_codec::prefab`: `parse` reads `data/prefabs/<name>.kbj`, and
      `read` the same from a JSON value.
    - Fuzz targets `ldtk` (as a project, and as an external level of a
      fixed project), `level` and `prefab`, each asserting what its reader
      promises, with seeds in `fuzz/corpus/<target>/`.
    - Test vectors written from LDtk 1.5.3's JSON schema in
      `crates/codec/tests/ldtk/`, with `crates/codec/tests/ldtk.rs`: a
      project of each layer type, an external level, entities with each
      field type, stacked tiles, other `jsonVersion`s; a test for each
      rule of the level and prefab files.
    - The subsets and formats in `docs/subsystems/assets-and-codecs.md`;
      the codec's crate doc and description.
  - Accept:
    - ADR-0038 records the version, the conventions, the formats and the
      split; the roadmap and `docs/features.jsonc` name the four tasks.
    - The LDtk reader reads every vector; a `jsonVersion` of 0.9, 1.4 or
      2.0 is refused with a note naming 1.5.3, and every refusal names its
      member path.
    - The level reader refuses a version other than 1 as not supported,
      before it reads further, and refuses an unknown member, a tile
      outside its tile set, a layer whose cells do not fill its size, and
      an animated tile of 0 ms.
    - Each reader has a fuzz target and seeds, runs 20 s with no finding,
      and has its subset documented.
  - Verify: `cargo test -p nadir-codec`; `cargo test -p xtask`;
    `cargo xtask fuzz-smoke --target ldtk --secs 20`, and the same for
    `level` and `prefab`; `cargo xtask ci`
  - Built (2026-11-01, ADR-0038): `nadir_codec::ldtk` (`parse_project`,
    `parse_level`), `nadir_codec::level` (version 1) and
    `nadir_codec::prefab` (`parse`, `read`), with `CodecError::Ldtk`,
    `Level` and `Prefab`. The LDtk vectors are written by
    `crates/codec/tests/ldtk/make_vectors.py` from LDtk 1.5.3's schema; no
    LDtk editor wrote them. The LDtk reader finds definitions by their uids
    sorted, so that no check is quadratic in a crafted project.
  - Measured on an i7-11800H: 20 s of each fuzz target with
    no finding, about 9,700 `ldtk` inputs a second (the 33 KB project
    seed), 660,000 `level` and 1,300,000 `prefab`.

- [x] **M5.8 — scene: handles, prefabs with `extends`, a level's entities; the facade reflects `Sprite`, `Collider` and `Animator`**
  - Note (from M4.2): reflect `Handle<T>` as its asset path here
    (ADR-0020).
    - Give `ReflectContext` the asset server: `AssetServer::path` writes
      the path, and `load` reads it.
    - `Registration::insert` goes through `Commands`. Prefab layers (base,
      derived, overrides) can each apply onto one value before the insert.
    - `TypeRegistry` keys types by `T::TYPE_NAME`, the name prefabs use.
  - Note (from M4.4): reflect the facade's `Sprite` (a `Handle`) and
    `Collider` here. `Collider` needs names for the collision layers, as
    scene.md's prefab example writes them, and its `Shape` is a data enum,
    so its `Reflect` is hand-written. Prefabs never list `PrevTransform`:
    the engine gives one to every entity with a `Sprite`.
    `app.register_component::<T>()` adds a game's reflected component.
  - Note (from M4.6, ADR-0024): reflect `Animator` by hand.
    - It writes only its clip's name, looked up in the facade's `Clips`,
      which `AssetServer::path` cannot see: `ReflectContext` needs a way to
      reach `Clips` beside the asset server. scene.md's
      `"clip": "enemies/slime/idle"` is a clip's name, `<sprite>/<tag>`
      (`Clips::find`, M5.6), not a file's path.
    - Its time and finished flag are transient.
    - On an entity with an `Animator`, `Sprite`'s texture and uv are written
      each frame by `nadir::animate`, and its size and pivot when the frame
      has a placement, as an atlas's clips' frames do (M5.6, ADR-0035); on
      one with a `Facing`, its `flip.x`. The other fields, and these on
      entities without the component, are the game's. (ADR-0038: while
      hashing, every sprite leaves them out.)
  - Note (from M4.7, ADR-0025): registering `Sprite`, `Collider` or
    `Animator` changes every world hash in
    `crates/engine/tests/determinism/hashes.txt`: bless it again. The hash
    must leave out what `nadir::animate` writes each frame (`Sprite`'s
    texture, uv, size, pivot and `flip.x`): a per-field "not hashed" marker in the
    reflect macros is the likely way, which M9.4's `saved` flag could share.
    `nadir::world_hash` (which `App::world_hash`, the sandbox and the test's
    whole-world column call) builds the `ReflectContext`, so it can give it
    the asset server and `Clips`; the test's per-type columns (`hash_line`)
    build their own and need the same. The test's `the_hashes_follow_the_order_the_walkers_move_in`
    compares the `Transform` column, which a reflected `Collider` leaves
    alone; the test's `each_type` must list the new types.
  - Note (from M5.3, ADR-0030): `load` loads in `Scope::Global`, so a
    level's handles, read back from their paths, are loaded with
    `load_in(path, Scope::Level)`: the context carries the scope.
  - Note (from M5.6, ADR-0035): prefabs and other data are `.jsonc` below
    `assets/data/`, which the cook writes as KBJ at `data/<path>.kbj`
    (`assets/data/prefabs/slime.jsonc` → `data/prefabs/slime.kbj`), which
    `nadir_codec::prefab::parse` reads (M5.7).
  - Depends: M5.7, M4.4, M4.6, M4.7
  - Do:
    - `ReflectContext`: the asset server, shared while hashing and
      exclusive with a `Scope` while loading; a slot for the facade's
      `Clips` and collision-layer names; `is_hashing()`; the source of
      each prefab layer for its errors. `ReflectContext::new(source)`
      stays.
    - `Handle<T>` reflected as its asset path (ADR-0020).
    - `Registration::insert_layers`: base, derived and per-instance
      override applied onto one value, then one insert.
    - `PrefabLibrary` with `extends`, as ADR-0038 has it, and a level's
      entity spawn that returns each entity with its position; `Level`, an
      asset of the level file, readable through `nadir::scene`.
    - The facade's `Sprite`, `Collider` and `Animator` reflected by hand
      and registered; `App::collision_layers`; `nadir::world_hash` and the
      determinism test's columns built with the engine's context.
    - The docs: scene.md (the context, the built-ins, the engine's
      components, Prefabs, the entity half of Levels); the lines in
      `components.rs`, `animation.rs`, `app.rs` (`App::new`) and
      `reflect.rs` that say "M5.10"; the status lines of ADR-0020, ADR-0024
      and ADR-0025; the features "Reflection" and "Deterministic replays".
  - Accept:
    - Prefab inheritance tests pass: base, derived and override apply in
      that order onto one value; a cycle, or a chain past 16, is an error
      naming the chain; a missing base is an error.
    - An unknown component name, `PrevTransform` among them, is reported
      with the prefab's file, the prefab and the name, and the failed
      spawn leaves no entity.
    - A `Handle<T>` writes its asset path and reads back to the same
      handle, loaded in the context's scope; a bad path is an error naming
      the field.
    - A level file's entities spawn through their prefabs in
      `Scope::Level`.
    - `Sprite`, `Collider` and `Animator` are reflected and registered;
      the world hash leaves out what `nadir::animate` writes;
      `hashes.txt` is blessed again with its reason, and each of the
      earlier types' columns, matched by name in its `types` line, has the
      same values at every tick.
    - The three captures' frames are byte for byte those of before
      (`cargo xtask site` on llvmpipe), and their new world hashes are
      recorded, with the reason, in this task's notes.
  - Verify: `cargo test -p nadir-scene`;
    `NADIR_BLESS=1 cargo test -p nadir_engine --test determinism`, then
    `cargo test -p nadir_engine`; `cargo xtask cook`; `cargo test -p sandbox`;
    `cargo xtask site`; `cargo xtask ci`
  - Built (2026-11-01, ADR-0038):
    - nadir-scene: `ReflectContext` with the asset server (`with_assets`,
      `loading`), resources (`with_resource`), `hashing`, `with_source`,
      `with_origin`, `key`, `at` and `warn`; `Handle<T>` reflected as its
      asset's path; `Registration::insert_layers` of `Layer`s;
      `PrefabLibrary` (`load` and `load_level`, which check the registry,
      `chain`, `check`, `spawn`, `spawn_level`), `PrefabAsset`, `Level`
      (with `nadir_codec::level`'s types) and `PrefabError`.
      `ReflectErrorKind` is `#[non_exhaustive]`, with `MissingField`,
      `NoContext`, `BadAssetPath` and `UnknownName`.
    - The facade (`crates/engine/src/reflected.rs`): `Sprite`, `Collider`
      and `Animator` reflected by hand and registered;
      `CollisionLayers` and `App::collision_layers`; `reflect_context`
      and `loading_context`; `App::new` adds a `PrefabLibrary`.
  - As built, where ADR-0038 left room: `to_value` cannot fail, so a
    handle the server does not know, and an animator's clip with no name,
    are written as `null` with a warning, and reading them back is an
    error; for a hash, a nameless clip is its handle's index and
    generation, with no warning. A sprite's `frame` or `sprite` without its
    `atlas` is an error, as a sprite keeps no atlas. Errors name each
    layer's own file and place: `components.<Type>` of a prefab's file,
    `entities[<i>].overrides.<Type>` of a level's.
  - `hashes.txt` blessed again, for three more registered types
    (`Sprite`, `Collider`, `Animator`), hashed without what
    `nadir::animate` writes: the whole-world hash changed at all 601
    ticks, and each of the nine earlier types' columns, matched by name in
    the `types` line, kept its value at every tick.
  - The captures (`sandbox --capture`, release, on llvmpipe, against HEAD
    21751b4): each scene's 600 frames the same byte for byte (SHA-256 of
    `frames.rgba`); its world hash changed for the same reason: field
    `9912a04b202a07fc` → `8587378f99a52c1a`, stress-sprites
    `a1f04a806ac57d1e` → `c47e62a4e2bb26d6`, stress-entities
    `9a1fddda443950b8` → `28e943b7c2b0247e`.
  - For M5.10: `loading_context(world, level_path, Scope::Level, …)` gives
    `PrefabLibrary::spawn_level` what the engine's components need, and
    `spawn_level` returns each entity with its position, for its
    `Transform` and for `load_level` to despawn later.

- [x] **M5.9 — cook: LDtk to `levels/<name>.klvl`; the sandbox's field as an LDtk project, and its props as prefabs**
  - Note (from M5.6, ADR-0035): every `.json` the cook finds is read as an
    Aseprite export: LDtk's own JSON must keep its `.ldtk` and `.ldtkl`
    extensions, or the scan must learn them first.
  - Note (from M5.7, ADR-0038): the conventions for animated tiles, tall
    tiles, the `Collision` layer, entities' prefabs and their fields'
    overrides, placement, drawing and side outputs are ADR-0038's; the
    level file's format and reader are M5.7's.
  - Note (from the split): `tools/cook/tests/cook/workspace.rs` cooks the
    real `assets/` and expects nothing skipped, so anything added below
    `assets/` (the level, the prefabs, no README) comes with this task.
  - Depends: M5.7, M5.8
  - Do:
    - The scan learns `.ldtk` and `.ldtkl`; each project claims its
      external levels; a tile set's `relPath` resolves to a scanned PNG,
      `..` only to stay inside `assets/`.
    - A job per project that writes each of its levels as
      `levels/<name>.klvl`, reads it back with `nadir_codec::level::parse`,
      and is cooked again when the project, one of its `.ldtkl`s, or a
      tile set's PNG or sidecar changes; the cook refuses what ADR-0038
      refuses, naming the file and member, and checks that each entity's
      prefab exists.
    - Tests on projects made by hand: each layer type, tall and animated
      tiles, entities and their fields, external levels, the mistakes; two
      cooks byte for byte; an edit to an `.ldtkl` or a sidecar cooking the
      level again to what a clean cook writes.
    - `assets/levels/field.ldtk` (and its `.ldtkl` if external), written
      once in 1.5.3's format from map.rs's `MAP` by a script that is not
      committed: the ground with its animated water (4 frames of 250 ms)
      and flowers (2 of 600 ms), the solid cells, the tall walls, and the
      trees and rocks as entities. `assets/data/prefabs/` for the trees
      and rocks, in M5.8's encodings.
    - A sandbox test that reads the cooked `levels/field.klvl` and finds
      `MAP`, cell for cell: the ground's tiles and frames, the solid
      cells, the walls and the props; and that each cooked prefab reads
      with no unknown component. Seeds: the cooked field in
      `fuzz/corpus/level/`.
    - The docs: the cook's pipelines and module doc, its description.
  - Accept:
    - The sandbox level is authored in LDtk's format: `cargo xtask cook`
      turns `assets/levels/field.ldtk` into `levels/field.klvl`, which the
      game's reader takes and which is map.rs's field, cell for cell.
    - Two cooks are byte for byte the same; an edit to an `.ldtkl` or a
      tile set's sidecar cooks the level again to what a clean cook
      writes; an `.ldtk` or `.ldtkl` is never read as an Aseprite export.
    - Each mistake ADR-0038 names is refused with its file and member.
    - The field's prefabs cook to `data/prefabs/*.kbj` and read with no
      unknown component.
  - Verify: `cargo test -p nadir-cook`; `cargo xtask cook`;
    `cargo test -p sandbox`; `cargo xtask fuzz-smoke --target level --secs 20`;
    `cargo xtask ci`
  - Built (2026-11-02, ADR-0038):
    - nadir-cook: the scan reads `.ldtk` projects and `.ldtkl` level files,
      never as exports. Each project is a job, `ldtk/<its path without
      .ldtk>`, that writes each level as `levels/<name>.klvl`
      (`tools/cook/src/level.rs`) and reads it back with
      `nadir_codec::level::parse`. The data job reads each
      `data/prefabs/<name>.jsonc` with `prefab::read` and checks its name.
      `Counts::Levels`, with `Counts` now `#[non_exhaustive]`, a break
      recorded in ADR-0038's status. The cook owns `OUT/levels/`.
    - `assets/levels/field.ldtk` (262 KB), written once from map.rs's `MAP`
      by a scratch script that takes LDtk's members from
      `crates/codec/tests/ldtk/make_vectors.py`; it is not committed, and no
      LDtk editor opened the file. It holds the ground's 3,072 tiles, the
      `Collision` IntGrid, the 40 tall walls on a `Walls` layer, and the 16
      trees and rocks as entities, with the sandbox's clear color,
      `#545460`, as the background. `assets/data/prefabs/tree.jsonc` and
      `rock.jsonc` hold an atlas frame's sprite on sort layer 1 and a
      collider at the feet, in M5.8's encodings.
    - Tests:
      - `tools/cook/tests/cook/ldtk.rs`: 12 tests on projects made by hand.
      - The workspace's cook: its four jobs, and the field and prefabs read
        by the game's readers.
      - `games/sandbox/src/map.rs`: the cooked `levels/field.klvl` is `MAP`,
        cell for cell (tiles, frames, solid cells, walls and props in
        map.rs's order), and the prefabs spawn the `Sprite` and `Collider`
        the field builds by hand.
      - The cooked field, 15 KB, is a seed in `fuzz/corpus/level/`.
  - As built, where ADR-0038 left room:
    - Only the tile sets of the layers the cook draws (shown, with tiles)
      are read, and each image is read and decoded once.
    - A layer whose tiles are all tall is no tile layer: the depths count
      the layers written, from the bottom. Tall sprites go by cell, row by
      row.
    - An entity's field with no value is left out, but its type and name
      are checked all the same; overrides are in name order.
    - A level's own fields are not cooked, with a warning.
    - Custom data other than the two conventions is an error.
    - A level's tile layers and grid hold at most 2^23 cells together,
      checked before any is made.
  - Measured: `cargo xtask fuzz-smoke --target level --secs 20` ran 4 seeds
    and 1,531,016 inputs with no finding. `cargo xtask cook --force` wrote
    the field byte for byte as before.
  - One review round confirmed 13 points, all fixed:
    - A small crafted project of many large layers made the cook abort out
      of memory. It is now refused before any cell is made.
    - An image named by many tile sets was read and decoded once for each.
    - An offset only in Y, a height or a row count was reported at the
      member for X, the width or the columns.
    - LDtk jobs were reported in the order the scan found them, not by
      name.
    - A project whose name, without `.ldtk`, ended in a dot or a space gave
      a job name the cache refuses.
    - Tests: no auto-layer, an unreached iid check, no hidden layer, no
      layer offset on tall tiles or entities.
    - Docs: the feature's summary, the README's example output, the
      `Counts` break left unrecorded, the tall tiles' wording, and two lists
      of the cook's jobs.

    A 14th point, that an unset Point field skipped the type check, was
    refuted as the rule written down. The check runs on unset fields too
    anyway, so the cook refuses a field it cannot write as soon as it is
    defined.
  - For M5.10:
    - `levels/field.klvl` has one tile layer (the ground), the 40 walls as
      tall tiles, and the 16 entities, in map.rs's order.
    - The prefabs name their colliders' layers, so the sandbox calls
      `App::collision_layers(&["World", "People"])` before it spawns them.
    - A prefab's sprite loads its atlas in the context's scope.

- [x] **M5.10 — facade: `load_level`; the sandbox's field is an LDtk level**
  - Note (from M4.5, ADR-0023):
    - nadir-scene may not depend on nadir-render, so the facade turns a
      level's tile layers into `TileLayer`s in its `TileLayers` resource,
      and draws them with `TileLayerDraw`s from an engine system in
      `Extract`.
    - A tall tile is a `Sprite` whose `uv` is `TileSet::block_uv`, with
      its feet at the bottom of its cell, as the sandbox's tall walls are
      (`games/sandbox/src/map.rs`).
    - The grid comes from the IntGrid, with `grid.layer` the layer the
      prefabs call "World" (the sandbox's `map::WORLD`).
    - A layer replaced in place on reload is drawn anew: revisions are
      unique to the process.
  - Note (from M5.3, ADR-0030): `load_level` unloads the previous level
    with `unload_scope(Scope::Level)`. `Clips` and `TileLayers` are
    not assets: `load_level` removes a level's own (M4.6's note to M5.3).
    Assets show a frame or more after their load in a window, so a loading
    state (M9.1) can wait for `has_pending` to clear.
  - Note (from M5.6, ADR-0035): a level's atlas clips come with
    `Clips::add_atlas`, which returns their handles: `load_level` removes
    them with `Clips::remove`, as it removes its `TileLayers`. Adding an
    atlas twice is `ClipError::NameTaken` (ADR-0038: `Clips` skips an
    atlas it has).
  - Note (from the split): map.rs's `MAP` stays, the reference of M5.9's
    test; map.rs's tests of `build` and `tall_wall` are rewritten against
    the level, and only `field()`'s own `draw_tiles` goes: the stress
    scenes keep theirs.
  - Depends: M5.8, M5.9, M4.5
  - Do:
    - `load_level(name)`, as ADR-0038 has it: the previous level's
      entities, tile layers, clips and `Scope::Level` assets go; the new
      level's assets load in `Scope::Level`, its tile layers go into
      `TileLayers`, its grid to `Collisions::set_grid`, its tall tiles
      become sprites, its entities spawn through their prefabs, and its
      background is the clear color.
    - An engine system in frame `Extract` that draws the level's tile
      layers with no allocation in a frame.
    - Facade tests on a small level: loading, a second level replacing the
      first, a layer replaced in place drawn anew, an unknown component
      reported.
    - The sandbox's field loads `field`, names its collision layers
      ("World", "People"), and leaves its hand-built map.
    - `cargo xtask dist` and `cargo xtask site` ship `levels/` and `data/`
      beside `atlas/`.
    - The docs: scene.md's "Levels", assets-and-codecs.md, the README, the
      cook's package texts in `xtask/src/dist.rs`, and the feature "Levels
      and prefabs".
  - Accept:
    - The sandbox level is authored in LDtk: the field draws from
      `levels/field.klvl`, its prefabs and `load_level`, with no
      hand-built map; the captures' frames are those of M5.5, and their
      world hashes M5.8's, or each change is explained.
    - `load_level` replaces a level whole: the previous level's entities,
      tile layers, clips and `Scope::Level` assets are gone.
    - An engine `Extract` system draws the tiles, with no allocation in a
      frame.
    - The download and the demo page carry `levels/` and `data/`, and run
      the field.
    - The time `load_level` takes for the field is measured and noted.
  - Verify: `cargo xtask cook`; `cargo test -p nadir-cook -p nadir-scene`;
    `cargo test -p nadir_engine`; `cargo test -p sandbox`; `cargo xtask dist`;
    `cargo xtask site`; `cargo xtask ci`; `cargo dev` (manual)
  - Built (2026-11-02, ADR-0038):
    - The facade (`crates/engine/src/level.rs`): `App::load_level`,
      `nadir::load_level` on a world, `unload_level`, the resource
      `CurrentLevel`, `LevelError`, and the engine's
      `nadir::extract_level`, in frame `Extract`, after
      `nadir::extract_sprites`. `Clips::add_atlas` holds an atlas added
      twice once more, and `Clips::release_atlas` lets go of it.
    - The sandbox: the field names its collision layers (`["World",
      "People"]`) and loads `field`. `map.rs` is now only the tests'
      reference. The stress scenes keep their own tile layers.
    - `cargo xtask dist` and `cargo xtask site` carry `atlas/`, `data/` and
      `levels/`.
    - Tests:
      - The facade's, on a level in memory:
        - its tiles, grid, tall tile, prefab entities and clips;
        - a second level replacing the first whole, the game's clear color
          coming back once none is loaded;
        - the game's atlas, added before the level or after it, keeping its
          clips;
        - an unknown component, a missing level, a bad name and an unnamed
          collision layer, each leaving nothing but the prefabs read.
      - An offscreen test: a level loaded again draws its new layer in the
        next frame.
      - The steady-frame allocation test, its ground now a level's.
      - The sandbox's field, loaded, against `MAP`, cell for cell.
  - As built, where ADR-0038 left room:
    - `LevelError` is an error of its own, so the facade's `Error` is
      unchanged.
    - A level puts back the clear color it replaced.
    - Its prefabs stay in the `PrefabLibrary` (see M5.17's note).
    - The clips of an atlas that only a prefab names are not added: the
      cook lists only tile sets' atlases among a level's assets.
  - Captures (`sandbox --capture`, release, on llvmpipe, against HEAD
    `c3e45ba` built from `git archive`):
    - Each scene's 600 frames are the same byte for byte (SHA-256 of
      `frames.rgba`).
    - The stress scenes' world hashes are unchanged: stress-sprites
      `c47e62a4e2bb26d6`, stress-entities `28e943b7c2b0247e`.
    - The field's changed, `8587378f99a52c1a` → `298521738b5650ef`: its
      colliders are now written with the names of its collision layers.
      With the names cleared before hashing, it hashed to
      `8587378f99a52c1a` again.
  - Measured on an i7-11800H: `load_level("field")` takes 0.4 ms in release,
    in the captures and in the demo page's download alike. That covers the
    level file, its two prefabs, 56 entities and a layer of 3,072 cells,
    with the sandbox's atlas already loaded; its textures stream in after.
    The 500 ms budget is M11.6's to enforce.
  - `cargo dev` on Linux (Wayland session, XWayland, Mesa, Intel UHD
    Graphics TGL GT1), 14 s of the field:
    - 60 ticks and 60 frames a second;
    - 57 sprites in 9 batches, and 1,024 tiles in 1 chunk;
    - 0 not ready, no warnings, and no allocation after the first second.

    No key was pressed, and no person watched the window.
  - `cargo xtask dist`: the archive and the sandbox's `.deb` carry
    `levels/field.klvl` and `data/prefabs/`. `cargo xtask site`: so does the
    download, which, unpacked, runs the field (`--capture`: the level loaded
    in 0.4 ms, and the same world hash).
  - One review round confirmed 18 points and refuted 3:
    - **Fixed:**
      - A game that added an atlas after a level did lost its clips when
        the level went. Clips are now held per add.
      - The clear color stayed the last level's background once none was
        loaded.
      - Formatting.
      - Docs: what the download and the release files hold, the tables of
        the engine's systems, the demo page's caption, the sandbox's crate
        doc, the feature's summary, and the load time noted here.
    - **Documented, not fixed:** a level's prefabs stay in the
      `PrefabLibrary`, even after a failed load. Taking them out needs
      nadir-scene, a fourth package for this task; it is noted for M5.17.

- [x] **M5.11 — codec: the pack file's reader**
  - Note (from M5.13, ADR-0041): M5.13 was split into M5.11, M5.12 and
    M5.13, each of at most three packages, run in that order. ADR-0041
    records the split, what the pack format's design left open, where the
    cook writes the pack, and which builds read it.
  - Note (from M5.2): an entry of codec 1 is
    `klz::decompress(stored, raw_size as usize, limits)`, which checks the
    size against the limit and the stream before it allocates.
  - Depends: M5.2
  - Do:
    - ADR-0041; this split in the roadmap and in `docs/features.jsonc`;
      the forward references to M5.13 in the docs pointed at the task that
      now does the work.
    - `nadir_codec::kpak`: the header, and the TOC with its string table,
      read and checked strictly, version first; an entry found by a binary
      search of the path hashes; an entry's stored bytes checked against
      its CRC, then decompressed.
    - Hand-made vectors in `crates/codec/tests/kpak/`, with the script that
      wrote them, and a test for each rule of the format.
    - The fuzz target `kpak`, asserting what the reader promises, on the
      input and on a copy with its checksums repaired, with seeds in
      `fuzz/corpus/kpak/`.
    - The format as built in `docs/subsystems/assets-and-codecs.md`.
  - Accept: every vector reads as its script says; each rule of the format
    is refused by a test, with its byte offset; a damaged entry is detected
    and named by its path; the TOC reader is fuzzed.
  - Verify: `cargo test -p nadir-codec`; `cargo test -p xtask`;
    `cargo xtask fuzz-smoke --target kpak --secs 300`; `cargo xtask ci`
  - Built (2026-11-02, ADR-0041):
    - nadir-codec: `kpak`, with `header` (the first 32 bytes, and the
      file's size), `toc` (the TOC's bytes), `parse` (a pack in memory),
      `Toc` (`find`, `decode`, `read`, `name`, `entries`, `has_names`),
      `Entry`, `Codec`, `Header`, `ErrorKind`, and
      `CodecError::Kpak { offset, kind }`; the constants `MAGIC`,
      `VERSION`, `HEADER_SIZE`, `ENTRY_SIZE`, `ALIGN` and `NAMES`, for the
      writer.
    - Vectors: `crates/codec/tests/kpak/make_vectors.py` and its 40 packs:
      6 that read, 31 refused, each with its error and byte, and 3 whose
      TOC reads but one entry does not; `crates/codec/tests/kpak.rs` reads
      them, and every prefix of three, and each with a bit changed.
    - xtask: the fuzz target `kpak`, on each input and a repaired copy
      (`repaired_pack`), with 7 seeds in `fuzz/corpus/kpak/`.
    - The docs: the format and the reader as built in
      `docs/subsystems/assets-and-codecs.md`, the fuzz targets in
      `docs/04-quality.md`, the codec's README, crate docs and description,
      `AGENTS.md`'s workspace map; the forward references to M5.13 that are
      now M5.12's (`crates/assets`).
  - As built:
    - The checks run in the order the module's docs list them, and the
      first that fails is the error, at the byte of the field that is wrong.
    - Two entries may share bytes only as one blob (the same offset, sizes,
      codec and CRC); an empty entry shares none.
    - Every read checks its entry's CRC, not only the first, as the design
      had it: the reader keeps no state between reads.
    - `toc` checks the entry count against its own limits too, at byte 8,
      for a caller that reads the header and the TOC with different ones.
  - Measured:
    - `cargo xtask fuzz-smoke --target kpak --secs 300`: 90,177,919 inputs
      (300,593 a second), the slowest 1.2 ms, no finding; after the review's
      fixes, again: 88,547,381 (295,158 a second, beside `cargo xtask ci`),
      the slowest 1.2 ms, no finding.
    - Of the first 20,000 inputs a run with the default seed mutates, 487
      read as they are and 3,368 once repaired; 303 reach a KLZ stream as
      they are, 1,639 repaired.
  - Review: one adversarial round, 12 findings confirmed (11 distinct), 1
    refuted. Fixed:
    - The docs listed the header's and the entries' checks in another
      order than the code runs them; the docs now give the code's.
    - `toc` reported a count past its limits at the TOC, not at byte 8.
    - Vectors that broke a second rule (entries moved into the header, off
      16, past the file; paths empty or not UTF-8), or whose moved entry
      kept its old CRC: rebuilt to break only theirs, where they can.
    - No test reached the limit on an entry's stored size: a vector of a
      KLZ entry larger than its data, and a test at its field.
    - The repair's tests: a reordering that was never out of order, a
      reserved field not set, a shifted pack whose CRCs were not checked.
    - The reach figures, measured with more mutations than a run makes:
      measured again as the fuzzer makes its inputs.

- [x] **M5.12 — cook: the pack writer; assets: `PackSource`**
  - Note (from M5.4, ADR-0031): pack the outputs `target/cooked/.cache.kbj`
    lists, not a walk of the folder. An option that changes output goes in
    the cache's `options` string, or a forced cook is the only way the
    cache sees it.
  - Note (from M5.6, ADR-0035): the cook's outputs are `atlas/` (pages,
    atlas files, fonts' `.font.kbj`), `data/` and, from M5.9, `levels/`,
    each job's listed in the cache: pack those.
  - Note (from M5.3): `PackSource` implements `Source` (`read`, with
    `modified` left at `None`), and `AssetServer::with_source` takes it.
    The workers call `read` from several threads at once
    (`Source: Send + Sync`).
  - Note (from M5.2): store an entry with codec 0 when KLZ does not make it
    smaller: noise grows by up to `n / 255 + 2` bytes. What `klz::compress`
    writes is not part of the format (ADR-0028), so changing it changes the
    cook's output, not the pack version.
  - Note (from M5.11): `nadir_codec::kpak` has the format's constants
    (`MAGIC`, `VERSION`, `HEADER_SIZE`, `ENTRY_SIZE`, `ALIGN`, `NAMES`),
    and the cook can check the pack it wrote with `kpak::parse` and
    `Toc::read`, as the atlas and level pipelines check theirs with the
    game's readers. The reader refuses entries that share bytes unless they
    are one blob, so dedup shares whole blobs. `PackSource` reads the
    header from the file's first 32 bytes (`kpak::header`, with the file's
    size), then the TOC's bytes (`kpak::toc`, its size checked against the
    limits), then an entry's stored bytes (`Toc::decode`), whose CRC each
    read checks.
  - Depends: M5.11, M5.4
  - Do: every cook writes `OUT/game.kpak` (ADR-0041), of the outputs its
    cache lists, identical blobs stored once, each entry 16-byte aligned,
    KLZ where it is smaller, with the string table; two paths of one hash
    fail the cook; `PackSource` opens a pack, finds an entry by the TOC's
    binary search, and checks its CRC.
  - Accept: the round-trip test passes: every file the cook wrote reads
    the same through `PackSource` as through `LooseSource`; two cooks write
    the same pack byte for byte; a corrupted entry is detected and named.
  - Verify: `cargo test -p nadir-assets -p nadir-cook`; `cargo xtask cook`;
    `cargo xtask ci`
  - Built (2026-11-02, ADR-0041):
    - nadir-cook: the writer, `tools/cook/src/kpak.rs`; `cook` packs the
      outputs its cache lists into `OUT/game.kpak` after the stale files
      are removed and before the cache, only when the pack's bytes change,
      read back first with `nadir_codec::kpak` and the game's limits;
      `nadir_cook::PACK`; the CLI's line for the pack, from its header;
      `CookError::OutputCollision`'s message for two paths of one hash.
    - nadir-assets: `PackSource` (`open`, `path`, `len`, `is_empty`,
      `FILE_NAME`), a `Source`; the `Source` trait's errors name `Decode`
      for a damaged pack entry.
    - Tests: `tools/cook/tests/cook/pack.rs` and `common::round_trip`
      (every file the cook wrote, and no other, read through `PackSource`
      as `LooseSource` reads it), the workspace's `assets/` round-tripped,
      the writer's own tests beside it (blobs, KLZ, a collision, a path too
      long), `PackSource`'s beside it (each way `open` fails, a damaged
      entry, a pack cut short, four threads). Two cooks byte for byte, in
      two folders and after an incremental cook, are `output.rs`'s and
      `incremental.rs`'s tests, whose outputs now hold the pack.
    - The docs: `docs/subsystems/assets-and-codecs.md` (`PackSource`, the
      writer, ownership, the CLI, the tests), the cook's and the assets'
      READMEs and crate docs, the codec's, `AGENTS.md`'s `cargo xtask cook`.
  - As built:
    - The cook's API is unchanged: the pack is not in `Report`, whose
      fields are public and which is not `#[non_exhaustive]`, so the CLI
      reads the pack's header for its line; and its errors are existing
      variants: two paths of one hash `OutputCollision`, a file or a TOC
      past the game's limits, or a pack the reader refuses, `Encode`, a
      path past 65,535 bytes `BadPath`.
    - The data region is in path order; a file of the same bytes as one
      before it shares its blob; each blob is KLZ only when that is
      smaller; an empty file is a stored entry of no bytes.
    - `PackSource` keeps the file open behind a mutex, and reads only an
      entry's bytes under it; the CRC check and decompression run after.
  - Measured: the sandbox's six cooked files, 19,030 bytes loose, pack into
    5,304, each smaller as KLZ; `cargo xtask cook` with nothing to cook
    takes 0.00 to 0.01 s, the pack's read back and comparison included.
  - Review: one adversarial round, 6 findings confirmed, 4 refuted; all in
    docs and a test, fixed:
    - `cook`'s errors: one while the cache is written leaves the new pack
      beside the old cache.
    - The `Source` trait's errors, and the design's, without `Decode`.
    - The test of a cook that changes nothing, which could not see a
      rewrite on a clock coarser than the time between two cooks: it sets
      the pack's time far back first.
    - The codec's README and crate docs, and the cook's, which said the
      cook did not write packs yet, or left M5.12 out.
  - `cargo xtask ci`: all 12 checks ok, 1,572 tests passed, 1 ignored.

- [x] **M5.13 — release builds read the pack**
  - Note (from M5.13, ADR-0041): split into M5.11, M5.12 and this task,
    which keeps M5.13's number.
  - Note (from M3.2): `AssetServer::new(root, ..)` reads loose files. If
    the `dev` feature compiles loose reading out of release builds, the
    facade's release path changes with it, as this task's Do says.
    ADR-0041 keeps `LooseSource` in every build.
  - Note (from M5.5, ADR-0033): the sandbox reads `target/cooked`, or
    `assets` beside its executable, as the demo page's download has it;
    `cargo xtask ci` cooks before its tests. Release builds reading the
    pack change both.
  - Note (from M5.12): every cook now writes `target/cooked/game.kpak`
    (`nadir_cook::PACK`, `nadir_assets::PackSource::FILE_NAME`), so the
    sandbox's tests, which run without `dev`, will read the pack once the
    facade prefers it. `PackSource::open` fails with `NotFound`, `Read` or
    `Decode`, and `App::new` cannot fail: decide whether a pack that does
    not open is logged and the loose files read, or makes every load fail.
    `site::copy_cooked`'s folders and dist's byte-for-byte check are the
    loose folders still.
  - Depends: M5.12
  - Do: the facade, without `dev`, reads `<Config::assets>/game.kpak`
    through a `PackSource` when it is there, and the loose files otherwise
    (ADR-0041); `cargo xtask dist` and `cargo xtask site` ship
    `assets/game.kpak` in place of the loose folders, and dist checks it
    byte for byte against the laid-out cook's.
  - Accept: a release build of the sandbox runs from the pack alone, its
    captures' frames byte for byte those of before; the release files and
    the download hold the pack and no loose folders; a dev build reads the
    loose files.
  - Verify: `cargo xtask cook`; `cargo test -p nadir_engine -p sandbox`;
    `cargo xtask dist`; `cargo xtask site`; `cargo xtask ci`
  - Built (2026-11-03, ADR-0041):
    - The facade: `crates/engine/src/pack.rs`, whose `asset_server`
      `App::new` calls with `!cfg!(feature = "dev")`. Without `dev`, a
      `PackSource` of `<Config::assets>/game.kpak` when it opens, and the
      loose files when there is none (`NotFound`); a pack that does not
      open is logged, and every load fails with its error. With `dev`, the
      loose files. The docs of `App::new`, `Config::assets` and the `dev`
      feature, and the README.
    - xtask: `site::PACK` and `site::copy_pack` in place of
      `COOKED_FOLDERS` and `copy_cooked`, so that the download, the
      release archives and the sandbox's `.deb` hold `assets/game.kpak`
      alone; dist's smoke compares the pack it ships with the laid-out
      cook's, byte for byte, in place of the folders (`differ` gone); the
      READMEs they write name the pack.
    - The sandbox: its docs, and a test that without `dev` the field sets
      up from a folder holding only the cooked pack, with the world hash
      it has from the loose files alone, and with `dev` does not.
    - Tests: the facade's `pack` tests make the choice themselves, so that
      `cargo xtask ci`, which tests with `dev`, runs both ways: the pack
      read in place of the loose files, the loose files with no pack or as
      with `dev`, a pack that does not open (not a pack, a damaged TOC)
      failing every load with its error; and `App::new`'s choice by its
      feature.
    - The docs: the design doc's VFS, the architecture's features table,
      `05-release.md`, `04-quality.md`, the root and facade READMEs, the
      assets' and the codec's crate docs; ADR-0041's status, and those of
      ADR-0030, ADR-0033, ADR-0036 and ADR-0038, where it overrides them;
      a note for M9.1.
  - As built:
    - A pack that is there but does not open fails every load with the
      error that opening it gave, logged by `App::new`, rather than reading
      the loose files beside it, which may be another cook's (proposed in
      ADR-0041, for review).
    - `cargo xtask ci` tests with `--all-features`, so with `dev`: there
      the sandbox's tests read the loose files of `target/cooked`, and
      `cargo test -p sandbox` without features reads the pack. In the gate
      the pack's contents are checked by the cook's round trip of the
      workspace's assets (M5.12), and the choice by the facade's tests.
  - Measured: release builds' captures of the three scenes, 600 frames of
    480 × 270 each, made from a folder holding only the sandbox and
    `assets/game.kpak`, are byte for byte those of the build before the
    change, which read the loose files (the SHA-256 of `frames.rgba`), with
    the same world hashes. The Linux archive, the sandbox's `.deb` and the
    download hold `assets/game.kpak` and no loose folders; the archive's
    pack is `target/cooked`'s, byte for byte.
  - Review: one adversarial round, 5 findings confirmed, 3 refuted; all in
    docs, fixed: the root README, which listed pack files as not built;
    `05-release.md`'s download, "with its loose `assets/`"; the assets
    crate's docs, which said the facade reads loose files; the status lines
    of ADR-0030, ADR-0033, ADR-0036 and ADR-0038; and the feature's
    summary.
  - `cargo xtask ci`: all 12 checks ok, 1,576 tests passed, 1 ignored.

- [x] **M5.14 — cook: `cargo xtask cook --watch`; outputs rewritten only when they change**
  - Note (from M5.17, ADR-0042): M5.17 was split into M5.14, M5.15, M5.16
    and M5.17, each of at most three packages, run in that order. ADR-0042
    records the split, where the watch and the reload live, and how M5.17
    is shown.
  - Note (from M5.4): `xtask` may not link `nadir-cook` (the dependency
    matrix), so `xtask cook --watch` runs the `nadir-cook` binary again on
    each change: only the groups whose files changed are cooked, and the
    cache stays right. A cook built anew cooks everything once.
  - Note (from M5.12, ADR-0041): every cook packs every output again; for
    the sandbox, a cook with nothing to cook takes 0.00 to 0.01 s, the
    pack included. M5.17's 1 s may need a cook that skips the pack: time a
    one-file cook in the watch.
  - Note (from M5.17's scoping, ADR-0042): the cook writes every output of
    a job it cooks, even when the bytes are those already there, so a game
    polling times of change would reload a whole group for one sprite, and
    the level for a prefab edit that leaves it the same; and an atlas job
    writes `atlas/<group>.kbj` before the pages it names.
  - Note (2026-12-13, from M12.2, ADR-0109): the watch moved into the
    cook, `nadir-cook --watch` (`tools/cook/src/watch.rs`), which cooks in
    its own process on each change; `cargo xtask cook --watch` runs it,
    and `xtask/src/watch.rs` is gone.
  - Depends: M5.12
  - Do:
    - ADR-0042; this split in the roadmap and in `docs/features.jsonc`;
      the forward references to M5.17 in the docs pointed at the task that
      now does the work; the architecture's threading table.
    - `cargo xtask cook --watch [--force]`: `nadir-cook` built in release
      once and a first cook, then `assets/` polled every 100 ms, each file
      by its time of change and its length; after a change and one poll
      with no further change, the built cook run again; a cook that fails
      printed, and the watch goes on; each cook's time from the change
      seen printed.
    - The cook writes an output, the cache and the pack only when their
      bytes change, and an atlas group's pages before the files that name
      them.
  - Accept: a source saved while the watch runs is cooked again, under
    0.5 s from the save to the end of the cook for the sandbox's assets;
    an output whose bytes did not change keeps its time of change, and a
    cook that changes nothing writes no file; the outputs are byte for
    byte a clean cook's.
  - Verify: `cargo test -p nadir-cook`; `cargo test -p xtask`;
    `cargo xtask cook`; `cargo xtask cook --watch`, run with a source
    edited and put back, its times noted; `cargo xtask ci`
  - Built (2026-11-03, ADR-0042):
    - The split: ADR-0042; M5.14, M5.15 and M5.16 before M5.17, which keeps
      its number, each with the notes that are its own; `docs/features.jsonc`;
      the forward references to M5.17 pointed at M5.15 (nadir-assets' crate
      docs and README, `Source::modified`, the design's `reload`) and M5.16
      (render's crate docs, README and design); `gfx.md` says who reads the
      shaders in dev; the architecture's threading table.
    - xtask: `cargo xtask cook --watch [--force]` (`xtask/src/watch.rs`):
      the cook built once with cargo's JSON messages, `snapshot` of what the
      cook's walk sees below `assets/`, and `Watch`, which says when a cook
      is due; the usage and the `cook` line of `--help`.
    - nadir-cook: `write` leaves a file that holds its bytes, under its
      name, as it is, the cache and the pack too; `pages_first` writes an
      atlas job's pages, then its atlas file, then its fonts' files.
    - Tests: a cook that changes nothing, and a forced one, write no file,
      and one image's change writes its page, the cache and the pack alone
      (`incremental.rs`); a prefab edited to the same value leaves its file
      and the level as they were (`ldtk.rs`); the order of an atlas job's
      writes, with a group named like a font's file (`lib.rs`); the watch's
      looks and when a cook is due (`watch.rs`).
    - The docs: the design's "Hot reload (dev)", the CLI and the cache's
      outputs; the cook's crate docs, `cook`'s docs and README; `AGENTS.md`
      and `CONTRIBUTING.md`'s commands.
  - As built:
    - A file that holds its bytes is left as it is only when its name in
      its folder is the one the cook gives, byte for byte: on a system that
      ignores case, a file renamed in case alone (a capital past ASCII,
      which asset paths keep) is written again under its new name, which
      the removal of files no job wrote compares byte for byte.
    - The watch looks at folders and links too, as the cook's walk sees
      them, since the cook refuses some of each; what cannot be read below
      `assets/` is marked, and the next look tells, so only `assets/` itself
      must be read.
    - The watch runs the executable cargo built when it started; a change
      to the cook's own code needs the watch started again.
  - Measured: on the sandbox's assets, a script ran the watch, saved edits
    and put them back, three times, the last on the final code. A
    prefab's comment was cooked 0.15 to 0.20 s after its save, and rewrote
    `.cache.kbj` alone; a pixel of `sprites/tree.png`, 0.16 to 0.20 s, and
    rewrote `atlas/sprites_0.qoi`, the cache and the pack. The last two
    runs ended with `target/cooked` byte for byte as after the watch's
    first cook (the first compared it with the files before that cook,
    whose cache another build of the cook had written). The cook
    took 0.01 to 0.05 s of that, the pack included, so no option skips the
    pack (ADR-0041's trigger is not met).
  - Review: one adversarial round, 7 findings confirmed, 3 refuted. Fixed:
    the watch saw neither folders nor links, so taking away a link that
    failed a cook cooked nothing again; an entry below `assets/` that could
    not be read ended the watch; on a system that ignores case, a file left
    as it was kept its old name, and was then removed as no job's; a group
    named like a font's file ranked its atlas file with the fonts'; `cook`'s
    docs said the cache is written on every cook; M5.15's Accept asked for
    an allocation count nadir-assets cannot make, now M5.17's; ADR-0042 said
    nadir-render has no features.
  - `cargo xtask ci`: all 12 checks ok, 1,581 tests passed, 1 ignored.

- [x] **M5.15 — assets: reload behind a handle; the mtime watcher**
  - Note (from M5.3): `Source::modified` gives a loose file's time of change.
    A reload keeps the handle, but the server takes a worker's result only
    for an asset in its decoding state, and frees an asset only through an
    unloaded scope: a reload needs a state of its own, and must
    `Asset::release` the old value once the new one is made.
  - Note (from M5.17's scoping, ADR-0042):
    - `finish_now` takes its handle out of the server's pending list, and
      a finish takes out those `Loaded` or `Failed`: a reload queued for
      one must stay.
    - Up to four workers take jobs from one queue, so two reloads of a
      path can finish out of order: only the later read may land.
    - One path can be loaded as two asset types; a reload by path reaches
      each.
    - `LoadState` and `Source` are public and exhaustive: a new variant,
      or a changed signature, breaks 0.2.
    - Some systems keep coarse times of change (a test of M5.12 could not
      see a rewrite): tests set them with `File::set_modified`, or use a
      source of their own.
    - The facade finishes loads only while `has_pending()`, so the
      changed paths must be drained every frame, allocating nothing when
      nothing changed. nadir-assets cannot count allocations (the
      dependency matrix): the facade's count checks the drain in M5.17.
    - The facade must learn which assets were swapped, to find an atlas's
      regions and clips again, or respawn a level.
  - Depends: M5.3
  - Do: `AssetServer::reload`: a reload state of the entry's own; the
    latest read made within the finish budget and swapped in behind the
    same handle, the value it replaces released with `Asset::release`; a
    reload that fails logged with its path, the value kept. The watcher: a
    thread its owner starts, which polls the loaded paths'
    `Source::modified` every 250 ms and hands the changed ones to the main
    thread. A way to tell which assets were swapped. The docs.
  - Accept: a reloaded asset has its new value behind the handle it had,
    and the old value is released once; a reload that fails keeps the old
    value; of two reloads finished out of order, the later read's value
    stays; a loose file changed while watched is reloaded within a poll
    and a finish; with nothing changed, draining the watcher gives nothing
    and grows no buffer.
  - Verify: `cargo test -p nadir-assets`; `cargo xtask ci`
  - Built (2026-11-04, ADR-0042):
    - nadir-assets: `AssetServer::reload`, `start_watcher`,
      `reload_changed` and `drain_swapped`. Each entry numbers its reads
      (`reads`, `landed`), and a result older than one back is dropped; a
      reload's result waits in the entry's own `reloaded`, its handle in a
      `reloading` list apart from the pending loads, and a finish makes it
      after its type's pending loads, within the budget (`swap`), releasing
      the value, or the placeholder, it replaces. The watcher
      (`watch.rs`): the thread `nadir-assets-watch`, its looks, and each
      read of a watched path taking its time of change first, if no look
      or read has (`Shared::before_read`).
    - Tests: 13 unit tests of the reload state (reads out of order, a
      reload of an asset still loading, the budget, `finish_now` with a
      reload out, `drain_swapped`) and of the watcher's looks (a time
      taken before a read, a read's time taken during a look, a path sent
      once until it is received, a source that panics or blocks, stopping);
      18 on real files and threads (`tests/reload.rs`).
    - The docs: the crate docs, with an example, its README and
      `Asset::release`'s; the design's "Handles and storage" and "Hot
      reload (dev)"; the architecture's threading table; the class and
      game-loop diagrams.
  - As built:
    - The public API only grows: `LoadState`, `Source` and `AssetError`
      keep their shapes. `start_watcher` returns `std::io::Result<()>`.
    - A change is seen through its time of change alone: on a system that
      keeps coarse times, two writes within one tick look like one. The
      tests set times with `File::set_modified`, and write through a
      rename, as the cook does.
    - `reload_changed` allocates nothing when nothing changed; a look
      through a `LooseSource` allocates on the watcher's thread, which
      makes each file's full path. nadir-assets cannot count allocations:
      M5.17's facade count checks the drain.
    - A reload of an asset still loading makes it from the latest read,
      success or failure.
    - Linux shortens the thread's name to `nadir-assets-wa` in the tools
      that read it from the system; Rust's own name for it is whole.
  - Review: one adversarial round, four lenses with a skeptic each: 34
    findings, 31 confirmed or partly (several the same across lenses), 3
    refuted. Fixed: a reload's read took no time first, so one racing the
    first read could land old bytes the watcher never reported; a read
    asked the source with the paths locked, so a load could wait for a
    worker's ask; a panic in `Source::modified` failed a load only when
    watched; a look could replace a read's newer time with its own older
    one, and reload twice; a path that changed often was reloaded as
    often; a drop waited for a whole look; the docs of `Asset::release`,
    `has_pending`, `finish_completed_loads` and `reload`, the claim that a
    look allocates nothing, the coarse times, and the crate docs' facade
    starting the watcher (M5.17); the diagrams. Nine planted bugs survived
    the first tests; each now has one, and twelve planted one at a time
    all fail the suite.

- [x] **M5.16 — render: shader reload; a texture reloaded behind its handle**
  - Note (from M5.17's scoping, ADR-0042):
    - The renderer looks each texture handle's `TextureId` up every frame,
      so a texture swapped behind its handle needs no renderer change,
      only a test.
    - `Renderer::new` builds the programs from `include_str!` sources.
      gfx checks the uniform blocks' sizes but not the attributes'
      locations, which only render's parity test (`shader.rs`, test only)
      reads from the GLSL.
    - `RenderError` is public and exhaustive: a new variant breaks 0.2.
    - The Metal sources (M10.3) will need reloading too.
  - Depends: M5.15
  - Do: a program rebuilt from sources it is given, with its interface,
    and the one it had kept when they do not compile or do not match the
    interface (the parity check moved from the tests into the crate);
    where the shader sources are, for the facade; headless tests: a
    fragment shader reloaded changes what is drawn, a broken one keeps the
    last, a texture reloaded behind its handle draws its new texels; the
    docs.
  - Accept: a reloaded program draws with its new sources from the next
    frame; sources that do not compile, or whose interface differs, are
    refused with their error, and the next frame draws as before; a
    texture reloaded behind its handle draws its new texels; the golden
    scenes are unchanged.
  - Verify: `cargo test -p nadir-render`; `cargo xtask golden`;
    `cargo xtask ci`
  - Built (2026-11-06, ADR-0042):
    - nadir-render: `Renderer::reload_program(device, program, source)`,
      the `Program` enum (`ALL`, `name`, `vertex_file`, `fragment_file`)
      and `SHADER_DIR`, this crate's `shaders/` where it was compiled. The
      parity check moved from the tests into the crate
      (`Interface::check`, a reader of the GLSL's top-level declarations),
      run on the sources given before the device builds them; `new` and
      the reload build a program through one function, `pipeline`. A
      refusal of the check reads "the shaders do not fit their pipeline".
    - Tests: 11 unit tests of the check, its reader and `SHADER_DIR`, 10
      of them new, which replace the parser's test (the files under
      `SHADER_DIR` are those included; the reader as the preprocessor
      reads, GLSL integers, branches and braces, 4,000 random inputs that
      never make it panic; refusals that say what differs; edits taken);
      one GPU unit test (a reload destroys the program it replaces, and a
      refused one nothing); 4 headless tests (`tests/headless/reload.rs`):
      each program rebuilt with its colors swapped, drawn from the next
      frame, then from its files as they are; sources that do not
      compile, at each stage, or do not link, and sources of another
      interface, refused with the last program drawn after; a sprite's
      texture, of another size, and a tile set's reloaded behind their
      handles, drawn from the finish on, the sprite's old texture
      destroyed, and a broken file keeping its texels.
    - The docs: the crate docs, with an example, and its README; the
      design's "Reloading"; gfx's shader conventions; the assets design's
      hot reload; the class and game-loop diagrams.
  - As built:
    - The public API only grows: a refusal is `RenderError::Gfx`, with
      `GfxError::Interface` (the check's, or the device's for a block's
      size) or `GfxError::Shader` (the stage and the driver's log).
      `Program` is `#[non_exhaustive]`, and `Program::ALL` a slice, so
      that a program added later breaks neither.
    - The renderer reads no file and needs no feature to reload: the
      facade is to read the files under `SHADER_DIR` and hand them over
      (M5.17).
    - The texture reload needed no renderer change, only its test: each
      frame looks the handles' `TextureId`s up again.
    - The check refuses what differs, and takes what the sources leave
      out, as the device takes an attribute, block or sampler the program
      does not use. It reads the declarations as the preprocessor reads
      the text before its directives, in one pass, the lines of `#pragma`,
      `#error` and `#extension` raw, as Mesa's are, but neither expands
      macros nor chooses a branch of an `#if`: a macro's declaration is not
      seen, every branch is read, and sources whose braces do not pair up,
      or whose branches do not each hold whole statements, are refused. A
      block's members are the device's to check, by size alone. It does
      not see an edit that keeps the interface and draws wrong: Mesa links
      a fragment shader reading an input the vertex shader does not
      write, which GLSL 330 leaves undefined.
    - `SHADER_DIR` is the compiling machine's path: from crates.io, a
      registry folder that cargo does not rebuild when its files change,
      so the shaders are edited in a path dependency or a `[patch]`.
    - The old program is destroyed as soon as the new one is built; Metal
      (M10) may need to keep it until the GPU is done.
  - Review: one review agent, then a workflow of 9 agents (planted bugs,
    a probe of the reader on Mesa, a docs check, a skeptic for each docs
    finding). They found sources that pass the check and gfx yet draw
    wrong on Mesa:
    - `attribute`; a uniform struct; `gl_FragColor` and `gl_FragData`;
    - lines joined by a `\`, comments opened on directive lines (a
      `#pragma`'s raw), lone `\r`s and `\n\r`s, vertical tabs, and joins
      that read their own output again;
    - fragment outputs at another location or index, two of them, or an
      array; an attribute with another layout qualifier (`component`);
    - braces, or `#if` branches, that split or hide a declaration.
  - They also found refusals of what GLSL takes: `LOCATION`, `0x6`, the
    same declaration in two branches, a uniform with a value, an
    initializer's commas, and an attribute or sampler left out. Further:
    six planted bugs that survived the tests, the old program never
    shown to be destroyed, and docs that overstated. Three docs findings
    were refuted. All of the rest is fixed, each with a test; the six,
    and five planted against the fixes, now fail the tests.
  - Found in passing, and fixed with this task at the user's request:
    gfx's own scan for `#extension` (`has_extension_directive`) missed
    one behind a `/*` on a `#pragma` or `#error` line, after a lone `\r`,
    or after a join that read its own output again, which Mesa enabled.
    It now reads the text as the preprocessor does, in one pass, with a
    test of each. A workflow of 3 agents checked the fix: a probe on Mesa
    found two more ways, older than the fix, that Mesa enabled an
    extension gfx missed: a name only starting with `extension`
    (`#extensionGL_…`), and a `/*` in a string, or on an unknown
    directive's line in a skipped `#if` group. Four planted bugs
    survived. gfx now takes a name's start, keeps the line of every
    directive Mesa does not take apart raw, and also reads each line on
    its own, so an `#extension` line in a block comment is refused too.
    render's reader now reads strings, keeps those lines raw, and finds a
    directive's name after comments, without crossing a newline. Each
    has a test. Of 21 bugs planted against the two scans, all fail the
    tests but one, which is equivalent, as the line pass finds what it
    would hide; the code of another, a reading of strings in gfx that the
    line pass makes needless, was removed.

- [x] **M5.17 — hot reload: the game reloads what changed**
  - Note (from M5.17, ADR-0042): split, it keeps M5.17's number and comes
    after M5.14, M5.15 and M5.16. The session runs its demonstration.
  - Note (from M5.10, ADR-0038): `PrefabLibrary` keeps every prefab a level
    read, and `load_level` uses a kept one without reading it again, so a
    prefab cooked anew needs a way out of the library (a
    `PrefabLibrary::remove` in nadir-scene) for a level loaded again to read
    it.
  - Note (from M4.6): `Clips` cannot replace a clip in place yet: add
    `get_mut` or `replace`. An animator then goes on from its time on the
    new clip: a looping one wraps it by the new duration, and a finished
    `Once` one plays the rest of a longer clip, still finished, with no
    second `AnimationFinished`. Decide then whether a finished one should
    hold the new last frame (`Animator::advance`).
  - Note (from M5.5, ADR-0033): an atlas is read once, with `load_now`,
    and its regions are copied into the game's sprites and clips at setup:
    reloading `atlas/<group>.kbj` must reach them, by name, or the game
    must look its regions up each time.
  - Note (from M5.6, ADR-0035): the atlas file holds the clips too, named
    `<sprite>/<tag>` in `Clips` (`Clips::find`), so one reload reaches
    both; `Clips::add_atlas` refuses names already there, and gives back
    the clips it made for an atlas of the same pages (ADR-0038), so a
    reload replaces each clip by name. An export's `.json`, its sheet and its
    sidecar are its group's files, as a font's `.fnt` and pages are.
  - Note (from M5.17's scoping, ADR-0042):
    - `load_level` unloads the `Level` scope before it loads, which ends
      the handles in it, and makes the tile layers' handles anew, and the
      clips' when only the level held the atlas: a level reloaded must
      keep them, or say which it cannot.
    - Prefabs' and tall tiles' `Sprite`s copy their regions at spawn and
      keep no sprite name; the sandbox's `Sprites` copies regions at setup
      for the stress scenes.
    - Captures and recordings must not reload: the demo page's are built
      without `dev`, and a reload changes the world.
    - `Config` is not `#[non_exhaustive]`: a new field breaks it.
    - render's shader folder, from its `CARGO_MANIFEST_DIR`, is in
      cargo's registry for a game that takes the engine from crates.io.
  - Depends: M5.10, M5.14, M5.15, M5.16
  - Do: under `dev`, the facade starts the asset watcher on the loose
    files and watches render's shader files; each frame it reloads what
    changed: textures, atlases (sprites' regions and clips found again by
    name), prefabs (`PrefabLibrary::remove` in nadir-scene), the current
    level, and shaders; each reload logged with its time; a test under
    `dev` that rewrites a cooked file and waits for the change; the
    sandbox's docs.
  - Accept: an edit appears in the running game within 1 s, and existing
    handles stay valid; with the watcher running and nothing changed, a
    frame allocates nothing (the facade's count, under `dev`).
  - Verify: `cargo test -p nadir_engine -p nadir-scene -p sandbox`; the
    manual demonstration in `cargo dev`, run by the session (ADR-0042):
    edits made while `cargo xtask cook --watch` runs, the window captured
    before and after, the reloads' times read from the log, and every
    edit put back; describe what was edited and what was observed;
    `cargo xtask ci`
  - Built (2026-11-07, ADR-0042, ADR-0043):
    - The facade, under `dev` only: `App::new` starts the asset watcher,
      so that what the game's setup reads is watched from before it is
      read; `App::run`'s loop, where there is a device, starts the hot
      reload (`hot_reload.rs`) and its shader watcher, the thread
      `nadir-shader-watch`. After each drawn frame it finds again what the
      finish swapped in, an atlas's clips by name (`Clips::reload_atlas`)
      and a prefab in the `PrefabLibrary`; makes the current level again
      behind its handles (`reload_level`) once an atlas, a prefab or the
      level's file was swapped and no load or reload is pending; rebuilds
      the programs whose shader files changed; and hands the paths the
      watcher saw change to the asset server. Each step is logged with its
      time. Before a level's prefabs are read, those whose files the asset
      server no longer holds are removed from the library, so that they
      are read, and watched, again.
    - In every build: `Animator::advance` holds a finished play-once
      clip's new last frame (M4.6's note), and a level holds only an atlas
      that gave it clips; neither changes anything without a reload.
    - nadir-scene: `PrefabLibrary::remove`.
    - Tests: 13 new. `Clips::reload_atlas` (replaced under their handles,
      a page gained, another atlas's names and pages left alone) and the
      animator's rule (4, `animation.rs`); `reload_level` and the hot
      reload's asset half (7, `level.rs`: handles kept and entities anew, a
      failure partway undone, prefabs read again after a level's load
      unloaded them, an atlas's first clip, a page gained, the wait for
      pending loads, a prefab's new base and a renamed file); the run loop
      on an offscreen context (`app.rs`), where a texture, an atlas, a
      prefab, the level, a level of a prefab cooked after it, and shaders,
      good and broken, are rewritten and each seen behind the handles the
      game holds, then nothing more reloads; `PrefabLibrary::remove`
      (`prefabs.rs`). The steady-frames test now runs with the hot reload,
      and still allocates nothing.
    - The docs: the facade's crate docs ("Hot reload"), README and
      `App::new` and `App::run`; the sandbox's crate docs; nadir-scene's
      and nadir-assets' crate docs and READMEs, render's `SHADER_DIR`; the
      design's "Hot reload (dev)", scene's levels and prefabs, render's
      reloading; the architecture's threads and features; the class,
      game-loop (section 11) and C4 diagrams; `AGENTS.md`, `README.md` and
      `CONTRIBUTING.md` on `cargo dev`.
  - As built:
    - The Do line's `PrefabLibrary::remove` for a prefab reloaded became
      `insert`: removed, the library would lack it until something read it
      again, and the game's own spawns of it would fail. `remove` serves
      instead the prefabs whose files a level's load unloaded, which the
      library kept, unwatched, and which an edit then never reached
      (ADR-0043).
    - Sprites' regions are found again by name by making the level again,
      which spawns its prefabs' and tall tiles' sprites from their names: a
      `Sprite` keeps no name (ADR-0038). Animated sprites follow their
      clips. What a game copied itself stays: the sandbox's stress scenes'
      grass, walls, trees and rocks. The level's entities get new ids.
    - A page an atlas gains is loaded in `Scope::Global`, as the game and
      a level may share the atlas; one only a level uses stays until the
      game ends.
    - `App::offscreen` and `App::update` never reload, so the demo page's
      captures and recordings, built without `dev` anyway, do not change.
      An edit made while the sandbox records under `dev` changes the world,
      so its replay does not reach the logged hashes (the sandbox's docs).
    - A shader edited before `App::run`'s loop starts is seen at its next
      save. A cook whose files straddle a look of the watcher makes the
      level twice, the first time maybe refused, and logged.
    - Windows and macOS reload nothing until they draw (M2.6, M2.7): loads
      finish only in drawn frames. M5's exit criterion, hot reload on all
      three systems, waits for them.
  - Measured, the demonstration (2026-11-07, this Linux machine, X11
    through XWayland, Mesa's llvmpipe): `cargo xtask cook --watch` and
    `cargo dev` ran, and a script saved six edits in turn, captured the
    window 1.5 s after each, put the file back byte for byte, and captured
    it again. From each save, by the file's time of change, to the game's
    log line of its reload, which the next frame draws:
    - `sprites/tree.png`, each color turned round: 0.28 s, the trees drawn
      in their new colors; put back, 0.23 s.
    - `sprites/person.json`'s `stand` tag on frame 2: 0.17 s, the clips
      found again by name and the field made again; the standing person
      drawn in a walk's pose; put back, 0.37 s.
    - `data/prefabs/rock.jsonc` tinted `#ff4040`: 0.32 s, the field's rocks
      drawn red; put back, 0.26 s.
    - `levels/field.ldtk`, a tree moved 64 pixels: 0.43 s, the field made
      again with the tree moved; put back, 0.38 s.
    - `crates/render/shaders/sprite/sprite.frag.glsl` tinted red: 0.11 s,
      the sprites drawn redder and the tiles not; put back, 0.05 s.
    - The same file broken: refused in 0.25 s with the compiler's error,
      and the window as before; put back, rebuilt in 0.20 s.
    - The cook took 0.01 s of each, 0.11 s after the watch saw the change;
      a level made again took 0.7 to 1.0 ms. Each capture after a put back
      matched the capture before the edits but for the flowers' animation,
      and every source and cooked file was byte for byte as before. With
      nothing changing, the sandbox's report read "allocated 0 times since
      the last report".
  - Review: two agents, one on the code and one planting bugs and
    checking the docs. The code: 8 findings. Fixed, each with a test: a
    level refused for a prefab not cooked yet was never made again once it
    was; a prefab whose file a level's load unloaded was never reloaded
    again; an atlas that gained its first clip lost it in the level made
    again; a page gained by an atlas the game shares went with the level;
    an atlas was found by another's clip names. Documented: the level
    made twice by a cook, a shader edited before the loop, the 1 s not
    asserted in the test (measured above). Planted bugs: 23, of which 17
    failed the tests, 2 could not change a result, and 5 did not fail;
    each of those 5 now has a test, and fails it. The docs: 9 findings,
    fixed (the stress scenes' crowds, which follow their clips; the class
    diagram; a log line that overstated what it timed; what builds without
    `dev` compile; `reload_level`'s doc; `CONTRIBUTING.md`).
  - `cargo xtask ci`: all 12 checks ok, 1,648 tests passed, 1 ignored.

**Exit criteria (M5):**

- All sandbox content comes from `assets/`.
- `xtask cook` is deterministic.
- Hot reload works on all three OSes.
- All parsers pass 10 minutes of fuzz smoke.

---

## M6 — Audio

- [x] **M6.1 — codec: QOA**
  - Depends: M0.5
  - Do: the encoder and decoder per the spec, with a fuzz target.
  - Accept: the round-trip SNR threshold is measured and asserted; the
    decoder never panics.
  - Verify: `cargo test -p nadir-codec`
  - Built (2026-11-07, ADR-0045):
    - nadir-codec's `qoa`: `encode(&Header, &[i16])`, `decode(&[u8],
      Limits)`, `header(&[u8])`, and `decode_frame(&[u8], &Header, offset,
      &mut [i16])`, which decodes one frame into the caller's buffer and
      allocates nothing, for M6.2's music; `CodecError::Qoa` and
      `QoaEncode`. 1 to 8 channels, as `qoa.h` takes. The decoder refuses
      what the format does not allow and the reference reads or stops at:
      frames of other samples, sizes, channels or rates than the file's
      sample count and first frame give them, a file shorter or longer
      than its frames, unused residuals that are not 0. The encoder is the
      reference's search in its 32-bit arithmetic, but goes on from the 16
      bits of each weight a frame holds.
    - The fuzz target `qoa` in `xtask`, with 9 seeds in
      `fuzz/corpus/qoa/`; a sound it decodes is encoded and decoded again.
    - Tests: 13 vectors in `crates/codec/tests/qoa/` from
      `make_vectors.py`, a Python port of the reference's encoder, each
      decoded to the port's reconstruction sample for sample and encoded to
      its bytes; frames decoded alone and in any order; every vector cut
      short or lengthened; 3,000 damaged; the limit; 13 unit tests beside
      the codec (the tables against their formulas, the division and the
      predictor, every error with its offset, the encoder's refusals and
      its 16-bit carry-over, 300 random round trips, 4,000 random inputs).
    - The docs: the module's and the crate's docs, the README, `Limits`,
      the design's "QOA subset", the audio design's tests, `SECURITY.md`.
  - Measured: the round trip's SNR, a second of each signal, asserted to
    the dB below: a 440 Hz tone at −6 dBFS 71.51 dB, a chord in stereo
    58.73, a sweep from 20 Hz to 20 kHz 64.53, a tone at −50 dBFS 39.99,
    white noise 16.44, a square wave 19.24, plucks of noise 13.48; 3.23 to
    3.24 bits a sample. `cargo xtask fuzz-smoke --target qoa --secs 60`:
    38,506,314 inputs, no finding.
  - Review: one round of four agents, each with a skeptic. Spec: an
    independent model of `qoa.h` matched the encoder byte for byte on 35
    stress signals and the decoder on 300 hostile files; no difference
    but the documented one. 13 findings confirmed, 1 refuted. Fixed: four
    vectors, for the search's penalty, its restart each frame, each
    channel's own search, and weights past 16 bits (a full-scale pattern
    of period 4 carries 57,865 into a frame, which the docs had said no
    signal does); three seeds of two frames; tests of `decode_frame` past
    the last frame and against another file's header, of each frame
    check's other side, of unused residuals in stereo; docs that called
    the reference's stop at a mid-file change of channels or rate a
    rejection, said every decoder takes `Limits`, and misdescribed
    `header`. Of the review's 59 planted bugs, 18 had passed the tests;
    run again on the fixed tests, 57 fail them, and the other 2 cannot
    change a result (a search that stops on an equal rank, and a clamp to
    ±7, which the table quantizes as ±8).
  - `cargo test -p nadir-codec`: 269 tests passed. `cargo xtask ci`: all
    12 checks ok, 1,671 tests passed, 1 ignored.

- [x] **M6.2 — audio: mixer (offline)**
  - Note (from M3.5): for the test that `render` allocates nothing, a
    dev-dependency on `nadir-platform` with `features = ["dev"]` installs the
    counter. Read `thread_alloc_counts()` around the calls. Declare no other
    `#[global_allocator]`: two in one binary do not build.
  - Depends: M6.1, M3.2
  - Do: voices, buses, constant-power pan, positional attenuation, fades,
    the resampler, stealing, the limiter, music streaming from in-memory
    QOA, the command and return queues.
  - Accept: every offline test in the audio spec passes; 0 allocations in
    `render`.
  - Verify: `cargo test -p nadir-audio`; `cargo xtask bench mixer`
  - Built (2026-11-08, ADR-0046):
    - nadir-audio's first code. `nadir_audio::new(AudioConfig)` gives the
      main thread's `Audio` and the audio thread's `Mixer`. `Audio` has the
      spec's calls, taking `&Arc<SoundData>` and `&Arc<MusicData>` until
      M6.8's handles, and `stop_music`, `update` (once a frame: drops what
      the mixer returned, logs once a second at most) and `stats`.
      `Mixer::render(out, channels, rate)` never blocks, allocates, frees
      or logs, for a callback of any size, mixed in parts of 512 frames;
      `count_underrun` is the backend's.
    - 48 voices on four buses; the 32.32 linear resampler; constant-power
      pan for mono, a balance capped at unity for stereo; positional pan
      and linear attenuation; gains moved over 16 ms; ramps of 2 ms at
      least on every start, stop and bus change; stealing of a voice
      fading out, or else the lowest priority, then the oldest, with a
      5 ms fade beside the new voice; `max_instances`; the soft limiter;
      two music voices streaming QOA a frame at a time, looped, with
      crossfades that bring back a track still sounding.
    - The command queue never grows (changes dropped past half, all past
      full, counted); what the mixer is done with waits in a buffer whose
      room is kept for it, and goes back to be dropped on the main thread.
    - `MusicData::new` decodes every frame once. Sounds take 1 or 2
      channels, 1 to 384,000 Hz, at most 2³¹ frames, samples within −1 … 1;
      volumes, pitches, pans and positions are bounded as they come in.
    - Tests: 41 offline tests in `crates/audio/tests/mixer.rs` (each the
      spec lists, and the cases the review asked for), 2 of allocations
      (`tests/allocations.rs`, counted from a new mixer's first render, one
      with the mixer holding every sound's last reference), a property test
      of 300 random sequences with NaN, infinities, `f32::MAX` and
      `u32::MAX` among their values (`tests/property.rs`), 7 unit tests and
      the crate's example.
    - The bench `mixer_32_voices`. The docs: the crate's, the audio design,
      the quality doc's bench and allocation lists, the C4 and class
      diagrams, the README and `AGENTS.md`'s status, notes for M6.3, M6.8
      and M6.9.
  - Measured on 2026-11-08 (i7-11800H, pinned to a core): `mixer_32_voices`
    median 88.4 µs (p95 90.4 µs) a callback of 512 frames, 10.7 ms of
    sound at 48 kHz, so under 1% of real time; added to
    `bench/baseline.json`, other entries left as they were. The full run
    that day, with a load average near 4, read the others up to +412%
    (`ecs_join2_5k`; 17 µs alone, against 8.2) though no code they measure
    changed.
  - Review: before the build, three critics of the design (real-time
    safety, the signal processing, the spec), whose findings shaped
    ADR-0046: a queue that grew while nothing rendered, a return queue a
    swap would empty for good, NaN and infinities reaching the device, a
    smoothing as short as a callback, a crossfade back that restarted its
    track, +3 dB on a stereo sound's near side. After it, one round of
    three reviewers with a skeptic for each finding: 25 of 26 findings
    confirmed, all low. Fixed: the audio thread held the queue's lock
    while it carried out a callback's commands; commands still queued when
    the mixer was dropped were never let go; fades rounded down below
    2 ms at 44.1 kHz; a sound near 2³² frames could overflow a voice's
    position; docs of stealing, smoothing, dropped commands, a pitch and
    the limiter; the M6.3 note. The property test had found two more:
    `stop` could not reach a voice being stolen, and `stop_music` left a
    crossfade's fade-out to run. Of the review's 45 planted bugs, 18 had
    passed the tests (among them no fade on a voice's right channel, nor
    on a stereo track's, and a NaN volume silencing the mix); run again on
    the fixed tests, with 10 more for the reviewers' findings, all 28 fail
    them. 2 of the 45 cannot change a result: the carry zeroed at a
    track's start, always written before it is read, and `<` for `<=` at
    `min_dist`, where the line gives 1 too. The 25 caught at first were not
    run again; the tests have only been added to and tightened since.
  - `cargo test -p nadir-audio`: 52 tests passed. `cargo xtask bench mixer`
    on the final code: median 81.0 µs (p95 82.0), 8.3% under the baseline.
    `cargo xtask ci`: all 12 checks ok, 1,723 tests passed, 1 ignored.

- [x] **M6.3 — platform (Linux): ALSA backend**
  - Note (from M6.2, ADR-0046):
    - `nadir_audio::new` makes the `Audio` handle and the `Mixer`, which is
      `Send`: the audio thread owns it and calls
      `Mixer::render(out, channels, rate)` for each period, with the
      device's real rate and channel count, interleaved `f32`. It never
      blocks, allocates, frees or logs, and mixes a period of any size.
      Call `Mixer::count_underrun` for each xrun; `Audio::update` logs
      them, once a second at most.
    - `nadir-platform` may not depend on `nadir-audio` (the matrix has
      audio above platform), so the backend takes a callback, and the
      facade (M6.8) hands it the mixer. The callback needs the underruns
      too, since only the closure that owns the `Mixer` can count them:
      say, `FnMut(&mut [f32], channels, rate, underruns)`, the underruns
      since the last call, which the facade's closure passes to
      `count_underrun`.
    - `AudioStats::rate` shows the main thread the rate the device runs
      at, from the first callback.
  - Depends: M6.2
  - Do: `dlopen` libasound, the audio thread, `snd_pcm_recover`.
  - Accept: the platform's example plays its beeps on the default device;
    unplugging or replugging a device recovers or logs clearly. (The
    sandbox's sound moved to M6.8 on 2026-11-08, ADR-0047.)
  - Verify: `cargo run -p nadir-platform --example audio` (manual), and with
    `NADIR_ALSA_DEVICE` naming a USB device for the unplug
  - Built (2026-11-08, ADR-0047):
    - `nadir_platform::open_audio(&AudioOutputConfig, Box<dyn
      AudioRender>)`, a free function, with the config checked on every
      system; `AudioRender::render` of any length and
      `AudioRender::underrun`; `AudioStream`, `Send` and `Sync`, with
      `latency()`, whose drop waits for its thread 2 s at most.
      `PlatformError` is `#[non_exhaustive]`, with `InvalidAudioConfig`
      and `AudioCallFailed`. Windows and macOS: `Unsupported`.
    - nadir-sys's `linux::alsa`: the PCM types and constants, the `Asound`
      table (`snd_pcm_open`, `close`, `set_params`, `get_params`, `writei`,
      `wait`, `recover`, `snd_strerror`), and `snd_lib_error_set_local`,
      looked up apart; `EAGAIN`, `EPIPE` and `ESTRPIPE` in `linux::libc`.
    - The audio thread opens ALSA's `default`, or `NADIR_ALSA_DEVICE`, with
      `SND_PCM_NONBLOCK`, and `open_audio` waits for it 2 s at most: it
      writes what fits, waits 20 ms at a time for room, holds a device with
      no clock (`null`) to the system's, recovers underruns (counted) and
      suspends, and loses the device on an error it cannot recover, four in
      a row, or 2 s without a frame taken. Then, as when no device opens at
      the start, it renders on in time and tries every second, quietly, and
      logs once at the loss, once when the device opens, and once when it
      opens but refuses the format. `latency()` is `None` once the thread
      has ended, by a panic too.
    - An example, `cargo run -p nadir-platform --example audio`: beeps on
      the left, then the right, and once a second the periods, underruns
      and latency.
    - CI's Linux runner installs `libasound2t64`, for the tests through
      ALSA's `file` device.
  - Measured on 2026-11-08 (PipeWire 1.6.8's ALSA plugin as `default`):
    the device took 1,440 frames of buffer and 360 a period (30 and
    7.5 ms); the example played about 133 periods a second with no
    underrun, on `default` and on `null`; a period 140 ms late gave its
    underrun right after it. Before the rework below, the example at
    −40 dBFS, recorded from the sink's monitor, gave 440 Hz on the left
    alone and 660 Hz on the right alone, at the level written (the
    recording was deleted); on the final code, the file device's test
    checks every sample's place.
  - Review: before the build, three critics of the design, whose findings
    reshaped it: a blocking open and blocking writes, which wait for ever
    on a busy device or a stalled sound server, a device absent at the
    start that ended the stream, stale accessors, a name taken by
    nadir-audio. After it, three reviewers with a skeptic for each
    finding: 15 of 21 confirmed, all fixed (`open_audio` could still wait
    for ever on a plugin's open; `latency()` outlived a render's panic;
    the render's drop fell outside the drop's limit; `null` ran unpaced; a
    refused format on a retry went untold; `snd_pcm_recover` printed;
    docs). Of 24 planted bugs, 9 passed the tests at first; with the
    tests added since and 6 bugs more for the fixes, 29 of the 30 fail
    them. The one that passes leaves the first device's latency to be
    stored after `open_audio` returns, a race that only the ignored
    default-device test sees, which found it.
  - Tests: `cargo test -p nadir-platform --features dev,headless-test`
    and `-p nadir-sys`; the ignored default-device test, run here with
    `--ignored`.
  - Note: "sandbox audio plays" and `cargo dev` were this task's Accept and
    Verify. They need the facade to open audio with the mixer, which is
    M6.8's Do, and M6.8 depends on this task, so on 2026-11-08 the user
    moved them to M6.8, and made the example this task's check
    (ADR-0047).
  - Checked by the user on 2026-11-08, by hand, who reported "M6.3 checks
    good for audio tests" for the two checks that were left:
    - `cargo run -p nadir-platform --example audio` plays a beep of 440 Hz
      on the left, then one of 660 Hz on the right, each second;
    - with `NADIR_ALSA_DEVICE=plughw:CARD=<its name, from aplay -L>`, while
      the sound server leaves the card alone, a USB device unplugged during
      the beeps gives one warning, with ALSA's reason, and plugged in
      again, the log says the device is open, and the beeps go on.
      Through `default`, PipeWire moves the stream instead, and ALSA
      reports nothing.

- [x] **M6.4 — platform (Windows): WASAPI backend**
  - Note (2026-12-04, written and checked on Windows 11 Pro 10.0.26200,
    on its default output device): built as `docs/03-platforms.md` says,
    with the choices of ADR-0093, which the user accepted on 2026-12-04:
    shared mode woken by its event, the whole buffer filled before the
    start, an underrun counted when a write finds the buffer empty, and
    the default device opened again every second once one is lost.
    - nadir-sys: `windows/wasapi.rs` (the COM interfaces, their GUIDs and
      the wave format) and `windows/avrt.rs`, and what `ole32` and
      `kernel32` gained, each layout, value and GUID compared with the
      Windows SDK 10.0.26100.0 by C programs.
    - nadir-platform: `windows/wasapi.rs` replaces `no_audio.rs` on
      Windows; macOS keeps the stand-in until M6.5.
    - `cargo run -p nadir-platform --example audio -- --seconds 3
      --volume 0`: 101 periods, 0 underruns and 30.0 ms of latency each
      second.
    - `cargo xtask soak --audio --minutes 1 --silent`: 6,012 callbacks,
      0 underruns, 0 late (the longest gap 10.6 ms), a period of 480
      frames (10 ms at 48 kHz), a mix p50 of 281 µs and p99 of 459 µs
      (4.6% of the period), the longest 568 µs; 29 to 38 voices; 0
      commands dropped; the memory not read; `soak: ok`.
    - Every channel count from 1 to 8 opened at 8, 44.1, 48 and 384 kHz.
    - The first build counted an underrun at a wake that found the buffer
      empty, and a test that makes one render late on the real device saw
      none: the event, which resets itself only when a wait takes it,
      still held the signal of the period before, so that wake found the
      late frames already written. Now the padding is read again just
      before each write.
    - Of 16 bugs planted by hand in the loop, the format and the errors,
      14 failed the tests at first, one passed them, and one hung them. A
      test added (a device that takes frames now and then, for four times
      the stall's time, is never given up on), and an assertion in the
      allocation test's fake device, which spun forever under a loop that
      missed its stop, make all 16 fail them.
    - Tests: 25 unit tests against a fake device and a fake clock, and 5
      on the default device, 2 of them `#[ignore]`d (every channel count
      at every rate; a render made late, counted as one underrun), run
      here with `--include-ignored`, four times.
  - Note (2026-12-04, the checks by hand, which the user ran on this
    machine): `cargo run -p nadir-platform --example audio` worked fully
    by ear; and with the default device, a USB one, unplugged while it
    played, the sound recovered.
  - Note (from M6.3, ADR-0047): keep `open_audio`'s contract, as
    `docs/03-platforms.md` lists it: `render` of any length (a wake's
    `buffer − padding`), `underrun` for a wake with nothing left to play,
    rendering in time with no device and a try every second, a panic
    ending the stream, `AudioStream` `Send` and `Sync` with a drop that
    waits 2 s at most, and `latency()`. `no_audio.rs` is the stand-in to
    replace; `cargo run -p nadir-platform --example audio` is the check by
    ear.
  - Note (from M6.9, ADR-0052): `cargo xtask soak --audio` runs here once
    `open_audio` does, with nothing else to change; it reads the memory
    only from Linux's `/proc/self/status`, so here it says "not read"
    (`GetProcessMemoryInfo`'s working set would be the reading, if a
    nightly soak needs one).
  - Depends: M6.2
  - Do: COM vtables, event-driven shared mode, avrt, device invalidation
    reopen.
  - Accept: as M6.3.
  - Verify: on Windows, `cargo run -p nadir-platform --example audio`
    (manual), with a USB device unplugged and plugged in again while it
    plays (`cargo dev` until 2026-11-08, ADR-0047)

- [ ] **M6.5 — platform (macOS): AudioUnit backend**
  - Note (from M6.3, ADR-0047): as M6.4's note. CoreAudio owns the
    callback's thread and varies its frames; a panic must be caught there,
    as unwinding out of an `extern "C"` callback aborts; the processor
    overload notification comes on another thread, and reaches the next
    callback through an atomic; with no device CoreAudio calls nothing, so
    keeping time needs a thread of the backend's.
  - Note (from M6.9, ADR-0052): as M6.4's note; the reading here would be
    `task_info`'s `MACH_TASK_BASIC_INFO`.
  - Depends: M6.2
  - Do: the DefaultOutput unit, stream format, render callback.
  - Accept: as M6.3.
  - Verify: on macOS, `cargo run -p nadir-platform --example audio`
    (manual), with a USB device unplugged and plugged in again while it
    plays (`cargo dev` until 2026-11-08, ADR-0047)

- [x] **M6.6 — codec and cook: sounds and music cooked**
  - Split from M6.8 on 2026-11-08 (ADR-0048).
  - Note (from M5.2): `wav::decode` gives `f32` samples, with floats past
    ±1 kept as they are: the cook clamps them to [−1, 1] and rounds to
    `i16` for PCM16 and QOA. At 4 bytes a sample, the default
    `max_decoded_bytes` (256 MiB) holds about 11.6 minutes of 48 kHz
    stereo; the cook raises it for music, as M5.4 raises the PNG dimension
    limit. jsfxr exports 8-bit WAV unless asked otherwise, which the reader
    refuses (ADR-0028): say so where the asset docs list the formats.
  - Note (from M6.2, ADR-0046): a sound that ends on its own is not faded,
    as a ramp at its start (2 ms) is the mixer's: the cook can make each
    sound end at 0.
  - Depends: M6.1, M5.4
  - Do: the `.kpcm` format (PCM16 sounds) and its reader and writer in
    nadir-codec, with a fuzz target; the cook's WAV job, PCM16 or QOA by a
    `<stem>.sound.jsonc` sidecar, with the resample policy the spec names;
    the cache and the pack.
  - Accept: each WAV below a source's `audio/` cooks to `.kpcm` or `.qoa`,
    as its sidecar or its folder's default says; `.kpcm` round-trips, and
    its reader refuses what is not one without panicking; a WAV the reader
    refuses is an error naming it.
  - Verify: `cargo test -p nadir-codec -p nadir-cook`; `cargo xtask
    fuzz-smoke --target kpcm`
  - Built (2026-11-08, ADR-0049):
    - nadir-codec's `kpcm`, the sound file, version 1: a 16-byte header
      (`KPCM`, the version, 1 or 2 channels, a reserved 0, the rate of 1 to
      384,000 Hz, 1 or more frames), then the interleaved little-endian
      `i16` samples, nothing after. `decode` within `Limits`, the magic
      checked first; `encode`; canonical, so a file that decodes encodes
      back to its bytes. 23 vectors written field by field by
      `tests/kpcm/make_vectors.py`, and the fuzz target `kpcm`, seeded with
      the 6 that read, which checks that canon.
    - nadir-codec's `pcm`: `resample`, a windowed sinc (32 zero crossings,
      Kaiser β = 9, −6 dB at 0.91 of the lower Nyquist frequency,
      tabulated), for rates of 1 to 384,000 Hz falling 48 times at most, a
      looped sound resampled as periodic with its length exact;
      `resampled_frames`; `to_i16`. The same bits on every system by
      construction, which hashes of its output and of its kernel pin.
    - The cook's sound job: each WAV below `audio/` is the job
      `audio/<path>`, cooked to `.kpcm` (PCM16) or `.qoa` as its
      `<stem>.sound.jsonc` (`format`, `rate`, `loop`) or its folder says
      (below `audio/music/`, QOA and looped; elsewhere PCM16, not looped),
      at 48 kHz unless the sidecar gives a rate; read back with the game's
      reader and limits; cached by the WAV's and the sidecar's hashes;
      packed; `out/audio/` the cook's. `Counts::Sound`, with
      `SoundEncoding`. A WAV elsewhere is skipped, saying why; each refusal
      names the WAV; warnings of clipping, of a one-shot whose own last
      frame is above −48 dBFS, and of 10 s or more of PCM16 by default.
  - Measured on 2026-11-08 (x86_64 Linux, optimized), alike at every ratio
    tried from 384,000 Hz to 8,000 and back: a tone up to 0.82 of the lower
    Nyquist frequency keeps its level within 0.00021 dB, and its error is
    92.2 dB below it at worst; −0.015 dB at 0.84, −0.24 dB at 0.86; a tone 1%
    above the output's Nyquist frequency down 91.3 to 91.5 dB; a loop's
    seam 100.8 dB below the tone; 10 s of mono, 44.1 kHz to 48, in 0.37 s.
    `fuzz-smoke --target kpcm`: 123.6 million inputs in 60 s, no finding.
  - Review: three critics of the design, by format and codec, DSP and
    policy, and the cook: 30 findings, 5 of them high, which reshaped it
    (the resampler moved to nadir-codec, for M6.7; its output and kernel
    bounded before it allocates; a loop's seam resampled as periodic; the
    format chosen by folder, not by length, as the output's name is its
    path; QOA held to 384,000 Hz; an xtask test the target broke). After
    the build, three reviewers with a skeptic for each finding: 19 of 23
    confirmed, all fixed, the feature's summary at the tick (the
    resampler's rates and fall unbounded in the codec; a hash that the
    `f32` output kept blind to the kernel's bits; a sound's output path
    unchecked; the "ends loud" warning taken after the resample; "−0
    dBFS"; the filter's figures, re-measured above; tests the music's loop
    and short loops lacked; docs); then a checker per lens, which found
    the fixes complete but for wording, since fixed. Of 26 planted bugs,
    11 passed the tests at first; with the tests added since, all 26 fail
    them, and so do 9 bugs more planted in the fixes.
  - Tests: `cargo test -p nadir-codec -p nadir-cook` (the cook's sounds
    from sources in temporary folders), and xtask's `kpcm` tests; `cargo
    xtask fuzz-smoke --target kpcm`; `cargo xtask ci`.
  - Note: the Accept said "each WAV of `assets/`"; the design cooks only
    those below a source's `audio/` (ADR-0049), so since the review it says
    that. `assets/` holds no sound yet: the cook's tests check the Accept,
    cooking sources of their own in temporary folders.

- [x] **M6.7 — audio: `Sound` and `Music` assets; the API takes handles**
  - Split from M6.8 on 2026-11-08 (ADR-0048).
  - Note (from M6.2, ADR-0046):
    - `Audio::play`, `play_at` and `play_music` take `&Arc<SoundData>`
      and `&Arc<MusicData>`, where `docs/subsystems/audio.md` takes
      `Handle<Sound>` and `Handle<Music>`: this task makes the assets, and
      the handles. `SoundData` takes 1 or 2 channels, 1 to 384,000 Hz and
      samples within −1 … 1; `MusicData::new` checks the whole QOA file,
      which suits a worker.
    - Convert sounds to `AudioStats::rate`, which is 0 until the device's
      first callback; until then, or after a change of rate, the mixer
      resamples.
  - Depends: M6.6, M6.2
  - Do: `Sound` (from `.kpcm` or `.qoa`) and `Music` (`.qoa`) as
    nadir-assets assets, decoded on a worker and converted to the device's
    rate; `Audio::play`, `play_at` and `play_music` taking `Handle<Sound>`
    and `Handle<Music>`; a failed sound as silence where placeholders are
    on; nadir-audio ready for crates.io (its description, a README whose
    examples `src/lib.rs` tests, `LICENSE` and `NOTICE`), published from
    the next release (ADR-0048).
  - Accept: cooked sounds and music load through the asset server and play
    through the mixer offline; the mixer's tests pass on handles; `cargo
    xtask crates` takes nadir-audio.
  - Verify: `cargo test -p nadir-audio`; `cargo xtask crates`
  - Decided with the user on 2026-11-08 (ADR-0050): `play`, `play_at` and
    `play_music` take the `AssetServer` and a handle by value, beside
    `play_sound`, `play_sound_at` and `play_track`, which take the asset;
    "converted to the device's rate" is to `LOAD_RATE`, 48 kHz, the
    output's default, which every backend opens at or converts to; and
    nadir-assets' docs, which list the engine's asset types, are a fourth
    package, docs only.
  - Built (2026-11-08, ADR-0050):
    - `Sound` and `Music`, nadir-assets assets in nadir-audio. A sound from
      `.kpcm` or `.qoa`, on a worker: QOA's header first, its samples
      within half the server's limits, so that their `f32` copy is held to
      them; converted to 48 kHz from 8,000 to 384,000 Hz if its last 2 ms
      (36 frames at least) are within −48 dBFS, else kept at its rate, for
      the mixer, so that a loop's seam holds; clamped, with a warning when
      it clips. A track from `.qoa`, held to the limits before it is
      copied. Placeholders: a frame of silence, a QOA frame of silence.
    - A handle with nothing under it plays nothing, names no voice, and is
      counted in `AudioStats::unplayed`. The same track is the same bytes
      (`MusicData`'s FNV-1a hash and length), so a level that loads its
      music again goes on playing it.
    - nadir-audio for crates.io: the others' metadata, a description and
      categories of its own, `LICENSE` and `NOTICE`, a README in
      ADR-0039's shape whose examples `src/lib.rs` tests; it goes out with
      the next release, after the maintainer raises the version from
      0.3.0, with the token's `publish-new`.
    - xtask's crates test lists it; the bench plays its sounds at their
      rates through `Sound::new` and the calls that take the asset.
  - Measured on 2026-11-08 (x86_64 Linux): `mixer_32_voices` 82.1 µs, the
    median of five runs, against 82.5 µs for HEAD alternated with it (both
    from 78 to 92 µs), so the 88.4 µs baseline stands. A seamless loop
    converted as a one-shot breaks at its seam: −31 dBFS for a 441 Hz tone
    at −6 dBFS from 22,050 Hz cut at a zero, up to −6 dBFS for higher
    tones, so such sounds keep their rate. The property test takes 3.7 s,
    from 13, loading its sounds once.
  - Review: three critics of the design: 27 findings, 6 of them high,
    which moved the same track to the same bytes, bounded the conversion
    (no conversion below 8 kHz, QOA's header first), and added the calls
    that take the asset and the placeholders. After the build, three
    reviewers with a skeptic for each finding: 15 of 21 confirmed, all
    fixed in nadir-audio and its docs (loops cooked at another rate
    clicking once converted; tests the conversion of QOA, placeholders, a
    play of nothing beside a real voice and the second load lacked; the
    music's size, the conversion's cost, stale docs), but for the cook's
    side: the cook still refuses a PCM16 sound only past 256 MiB, which a
    `Sound` reads within half that, and nadir-cook's README still lists
    the assets as not built, a task of the cook's. Of 24 planted bugs, 3
    passed the tests at first; with the tests added since, all 24 fail
    them, and so do 3 more planted in the fixes.
  - Tests: `cargo test -p nadir-audio` (11 asset tests, 41 of the mixer's
    on handles, 2 of allocation, the property test, 7 unit tests, 3 doc
    tests); `cargo xtask crates`; xtask's crates tests; `cargo xtask bench
    mixer`; `cargo xtask ci`.
  - Since, the cook's side (ADR-0049, ADR-0050): the cook refuses a sound,
    not music, whose samples the `Sound` could not hold, 256 MiB as `f32`,
    as cooked or as it would convert them, and reads it back within half
    the limits; nadir-cook's README and nadir-codec's `pcm` docs say what
    is built.

- [x] **M6.8 — facade and sandbox: the game plays sound**
  - Split on 2026-11-08 (ADR-0048): the cook's part is M6.6, the assets'
    M6.7; this task keeps M6.8's number, and the rest.
  - Note (from M6.2, ADR-0046):
    - Call `Audio::update` once a frame: it drops what the mixer is done
      with, and until it runs, the mixer takes no more sounds than its
      return buffer holds. It allocates nothing in a steady frame.
    - Positions go through `VoiceChange::Position` once a frame; the mixer
      smooths each change over 16 ms. A move of the listener is
      `set_listener`.
  - Depends: M6.7, M6.3
  - Note (from M6.3, ADR-0047):
    - Wrap the mixer: `struct MixerOutput(Mixer)` implementing
      `nadir_platform::AudioRender`, whose `render` calls
      `Mixer::render(out, usize::from(channels), sample_rate)` and whose
      `underrun` calls `Mixer::count_underrun`. `open_audio` with
      `AudioOutputConfig::default()`: a missing device is no error (the
      stream starts without one), and an `Err` should leave the game
      running without sound, logged. The `App` owns the `AudioStream` and
      drops it at exit.
    - The sandbox's `.deb` then needs `libasound2` among the libraries it
      loads (`SANDBOX_LOADS` in `xtask/src/dist.rs`, and
      `docs/05-release.md`): `dpkg-shlibdeps` cannot see a library opened
      with `dlopen`. Ubuntu 24.04's `libasound2t64` provides `libasound2`.
    - "Sandbox audio plays" and `cargo dev` came from M6.3's Accept and
      Verify on 2026-11-08 (ADR-0047).
    - A level file already has optional `music` and `ambience` asset paths
      (`docs/subsystems/assets-and-codecs.md`, "Level file").
  - Note (from M6.7, ADR-0050):
    - `Audio::play(&assets, handle, params)`, `play_at` and `play_music`
      take the `AssetServer` and a handle by value; a handle with nothing
      under it plays nothing, and `AudioStats::unplayed` counts it. A play
      of a sound still loading is lost: load what a level plays as it
      starts, its music, an emitter's looped sound, with `load_now_in`, as
      `load_level` loads the level and its atlases, or start it once its
      state is `Loaded`.
    - Unloading a scope does not stop the voices that play its sounds:
      stop a level's emitters and ambience when it goes. A level that
      loads the same music file again goes on playing it (the same bytes
      are the same track).
    - nadir-audio's README says the facade plays a game's sound through it
      "from roadmap task M6.8", which stays true once M6.8 lands, so M6.8
      need not edit nadir-audio.
  - A level's own `music` and `ambience` went to the backlog's "A level's
    music, ambience and camera bounds" on 2026-11-08 (ADR-0051): the cook
    writes neither, and this task's music comes from areas.
  - Do: the `App` opens audio with the mixer (above) and calls
    `Audio::update` once a frame; `AudioEmitter`/`AudioListener`
    components and their systems; music crossfade between areas; bus
    volumes in `Config`, which M9.3's settings file will set (ADR-0048);
    the sandbox's footsteps and its areas' music, sounds of our own;
    `libasound2` for the sandbox's `.deb`.
  - Accept: sandbox audio plays; footsteps follow the player positionally;
    music crossfades between areas.
  - Verify: `cargo test -p nadir_engine -p sandbox`; `cargo dev` (manual)
  - Checked by the user on 2026-11-08, by ear, as no test plays sound,
    who reported "6.6 by ear test good" for the check that was left:
    `cargo xtask cook`, then `cargo dev`: the north's tune fades in, the
    pond laps from the right; walking east along the path, steps twice a
    walk cycle, none when stopped or against a wall, the pond moving from
    right to left and fading; no click at a loop over 10 s standing;
    walking south through the gap at column 50, a 1.5 s crossfade to the
    south's tune, and back; the report's 0 allocations, no underrun
    warning; closing quits within 2 s. Then `cargo dev --scene
    stress-sprites`: the steps pan to the person's side of the view; and
    `cargo run -p sandbox`, from the pack, the same
    (`docs/subsystems/audio.md`, "By ear").
  - Decided with the user on 2026-11-08 (ADR-0051): nadir-cook's
    workspace test as a fourth package, as ADR-0048's revisit; bus volumes
    in percent, heard as their square (50 is −12 dB); the camera as the
    listener unless an entity has an `AudioListener`, so the player's own
    steps are centered in the field, where the camera is on them, and pan
    in `stress-sprites`, whose camera is fixed; sources of our own at 48 kHz
    mono, 1.9 MB.
  - Built: the `App` makes the mixer and opens the output in `App::run`
    alone (a missing device is no error; a failed open is logged, and the
    game runs on silent); the first `App::update` drops a mixer not taken,
    so tests, headless runs and captures are silent, and `take_mixer` gives
    it to a test; `nadir::sound`, first in `Extract`, places the listener
    and the emitters where they are drawn when they move, starts an
    `AudioEmitter` once its sound has loaded and within `max_dist`, follows
    and changes it, stops it past `max_dist + 64` or when it goes, and
    crossfades to the track of the `MusicArea` the listener is in; each
    send checked against `AudioStats::dropped`, so a dropped one is sent
    again; `Config::volumes`; `libasound2` in the `.deb`. The sandbox:
    footsteps every 12 ticks while the person moves, a pond, a north and a
    south, from `games/sandbox/make_sounds.py`.
  - Measured: the field's capture, `298521738b5650ef` → `09b32c266f3b59f4`,
    from its three new entities with a `Transform`, its 600 frames the same
    bytes; `facade_tick_5k` 2.3 ms and `facade_frame_10k` 282.6 µs, 2.2%
    and 4.6% under their baselines; the WAVs 1,927,856 bytes, the pack 10
    files in 697,109 bytes; QOA errs on a loop's first samples, its
    predictor starting empty, so each tune starts at a zero crossing (the
    backlog's QOA entry).
  - Review: three critics of the design, 31 findings, none refuted, which
    moved the module to `sound.rs`, the positions to every frame, the
    emitter to a stored copy compared each frame, the range rule, the
    looped defaults, the warnings, and found the cook's workspace test
    that needed a fourth package. After the build, three reviewers with a
    skeptic for each finding: 6 of 13 confirmed, fixed (positions sent only
    when they move, as 560 emitters sent every frame froze the live voices;
    a failed track on the area playing; a warned emitter losing its
    `Transform`; the hash; a doc's claim on stolen voices), and one refuted
    that a planted bug showed true (the steps' cadence after a stop),
    tested. Of 31 planted
    bugs, 6 passed the tests; with the tests added since, 33 of 34 fail
    them, the one left a step's volume.
  - Tests: `cargo test -p nadir_engine` and `--all-features` (the facade's
    sound tests, offline through a taken mixer, and a steady frame of 40
    emitters allocating nothing); `cargo test -p sandbox` and
    `--all-features`; `cargo test -p nadir-cook`; `cargo test -p xtask`;
    `cargo xtask bench facade`; `cargo xtask ci`.

- [x] **M6.9 — soak tooling**
  - Note (from M6.2): `AudioStats` gives the last callback's mixing time,
    the underruns `Mixer::count_underrun` counted and the commands
    dropped; a p99 needs every callback's time, which `render` could keep
    in a fixed table of atomic buckets without allocating.
    `mixer_32_voices` mixes 32 voices and a track in 88 µs a 512-frame
    callback on an i7-11800H (`bench/baseline.json`).
  - Note (from M6.3): `AudioStream::latency()` is the device's buffer, as
    it opened, for the M6 exit criterion's latency, besides what a sound
    server adds; the platform's ignored test
    `the_default_device_reports_the_underrun_of_a_late_period_and_plays_on`
    shows how to drive the default device from a test.
  - Depends: M6.8
  - Do: `xtask soak --audio --minutes N`, which logs underruns, callback
    time p99 and memory.
  - Accept: the tool runs and reports.
  - Verify: `cargo xtask soak --audio --minutes 1`
  - Built (ADR-0052): nadir-bench's second binary, `soak`
    (`bench/src/bin/soak/`), which `cargo xtask soak --audio [--minutes N]
    [--silent]` builds in release mode and runs, 10 minutes by default:
    32 random voices of five sounds made in code and two QOA tracks
    crossfading every 20 s; a line every 10 s, each underrun, late
    callback and loss of the device as it comes, and a summary; `soak:
    FAILED` and exit 1 for underruns, late callbacks, a lost device, a
    stopped audio thread or a sound not handed back. The user chose, on
    2026-11-08: the memory read in the soak from `/proc/self/status`, with
    no new API; `--silent`, which mixes and gives the device silence, with
    the tick on a silent run on the default device; that verdict, with
    dropped commands and memory told, not judged; 10 minutes by default.
  - Ticked on 2026-11-09, on the silent run below, as the user chose.
  - Measured on 2026-11-09, i7-11800H, Linux 7.2, PipeWire 1.6.8 (its
    PulseAudio server), one minute each:
    - `cargo xtask soak --audio --minutes 1 --silent`, on `default`:
      7,988 callbacks of 360 frames (7.5 ms, a buffer of 30 ms),
      0 underruns, 0 late (the longest gap 11.0 ms), the mix's p50 96 µs,
      p99 198 µs (2.6% of the period), longest 612 µs; 30 to 38 voices
      sounding; 0 commands dropped; 16.2 MiB resident, 8.6 MiB its own,
      unchanged from 0:10 to the end; every sound and track handed back
      0.1 s after the stop; `soak: ok`.
    - `NADIR_ALSA_DEVICE=null cargo xtask soak --audio --minutes 1`:
      8,020 callbacks, 0 underruns, 0 late (9.5 ms), p99 216 µs (2.9%),
      longest 704 µs; 10.9 MiB resident, 7.1 MiB its own, unchanged;
      `soak: ok`.
    - The first silent run failed on one late callback: PipeWire took
      254 ms to start the stream, its buffer full, at 0:00, which lost
      nothing; the gaps are judged from 2 s in since, and from 2 s after a
      lost device returns.
  - Not run: the Verify line as written, on the default device with
    sound, by the user's choice (`--silent` in its place); a 10-minute
    soak, on min-spec, and on Windows and macOS (M6.4, M6.5), which the
    M6 exit criteria ask for.
  - Tests: `cargo test -p nadir-bench` (the soak's 32: the histogram and
    its quantiles, late gaps and their warm-up, the render timed and
    silent, the memory's fields, the watch's lines, losses, stopped
    thread and verdicts, the command line, the load, the wind-down, and
    12 s of the load offline through the timed mixer); `cargo test -p
    xtask`; `cargo xtask ci`. Of 25 planted bugs, 9 passed the tests at
    first; of 13 planted since, those 9 among them, 12 fail the tests, and
    the one left was a condition that changed nothing, now gone.

**Exit criteria (M6):**

- Music and positional SFX on all three OSes.
- A 10-minute soak with 0 underruns on min-spec on each OS.
- Latency ≤ 50 ms, with the measurement method recorded.

---

## M7 — Developer tools

- [x] **M7.1 — codec and cook: the font file read back**
  - Split from M7.2 on 2026-11-09 (ADR-0053): the font file's reader and
    the cook's read-back; M7.2 keeps render's text.
  - Note (from M5.6, ADR-0035): the cook writes each font as
    `atlas/<font>.font.kbj`, version 1 (`assets-and-codecs.md`, "Font
    file"); it cannot yet read back what it writes, as it does the atlas
    file.
  - Depends: M5.6
  - Do: the font file's reader in codec, with its checks; a fuzz target
    with seeds; test vectors; the cook reading back each font file it
    writes.
  - Accept: the reader takes the font files the cook writes and refuses
    malformed ones with an error that says where; the cook refuses a font
    file its reader would.
  - Verify: `cargo test -p nadir-codec -p nadir-cook -p xtask`;
    `cargo xtask fuzz-smoke --target font`
  - Built (ADR-0053): `nadir_codec::font::parse` reads a font file into a
    `FontFile` (face, size, line height, base, the atlas and sprite, its
    `Glyph`s by `char`, its `Kerning` pairs, its `Fallback`), strictly, as
    `atlas::parse` reads an atlas file: the version first, each object's
    members and no others, whole numbers that fit their fields (signed for
    the offsets, advances, kerning and size), ids that are characters, the
    glyphs and pairs each after the one before, a fallback with a frame;
    `CodecError::Font { at, kind }` says where. The cook encodes and reads
    back each font file in one helper, `font_output`, the only way it
    makes one; no BMFont it takes makes a file the reader refuses, so the
    read-back guards the writer as it changes.
  - Vectors and seeds: four files the cook wrote from BMFonts made for the
    purpose by `crates/codec/tests/font/make_vectors.py`, which writes
    their pages and runs the cook, to the same bytes each time: Unicode
    with kerning and glyphs with no frame, ANSI with BMFont's fallback
    glyph and a negative size, two pages, and an empty face with no glyph
    but the fallback. They are `crates/codec/tests/font/` and
    `fuzz/corpus/font/`.
  - Left to M7.2 (its note): checking each glyph's frame against the atlas
    file's sprite, and choosing the pipeline, as the file says nothing of
    what the pages' color channels hold.
  - Measured on 2026-11-09, i7-11800H: `cargo xtask fuzz-smoke --target
    font`, 59.1 million inputs in 60 s from the 4 seeds, no finding.
  - Tests: `cargo test -p nadir-codec -p nadir-cook -p xtask` (the
    reader's 12 unit tests, a rule each, and its 5 of the vectors, each
    field, every cut and every byte changed; the cook's `font_output`,
    taking a file and refusing two, and its font test read back with the
    reader; the seeds' test); clippy for Linux, and x86_64 and aarch64
    Windows and macOS, from Linux; `cargo xtask ci`. Of 20 planted bugs, 6
    passed the tests at first; with the tests added since, 4 of those
    fail them, and the 2 left can only show in a fuzz run: the target's
    assertion of the glyphs' order dropped, and the target registered
    with another's function.

- [x] **M7.2 — render: bitmap text**
  - Split on 2026-11-09 (ADR-0053): the font file's reader is M7.1's.
  - Note (from M5.6, ADR-0035): the cook writes each font as
    `atlas/<font>.font.kbj`, version 1 (`assets-and-codecs.md`, "Font
    file"): BMFont's metrics, the atlas file and sprite of its glyphs, the
    glyphs by id (a frame of the sprite if it has pixels, BMFont's offsets
    of its untrimmed rectangle, its advance), the kerning pairs sorted, and
    the fallback glyph (BMFont's, else `?`). Each glyph's frame is trimmed:
    its atlas frame's offset places the pixels. The glyphs share the
    group's RGBA pages, alpha straight. M7.1 reads it.
  - Note (from M7.1, ADR-0053): `nadir_codec::font::parse` gives a
    `FontFile`: its glyphs by character and its kerning pairs by their two,
    each in order (a binary search finds one), each glyph's frame one of
    the atlas file's sprite's, which the reader cannot check: the font
    asset checks it against the atlas file. The file says nothing of what
    the pages' color channels hold: with BMFont's `alphaChnl=2` an outline
    is in the alpha with the glyph, and only RGB tells them apart. So
    choosing the `text` pipeline (alpha × tint) or the sprite pipeline
    (RGBA × tint) is the font asset's, or the draw's, with no change to the
    file.
  - Depends: M7.1, M5.6, M3.3
  - Do: the font asset; layout (wrap, align, kerning, color markup); the
    `text` pipeline; the missing-glyph fallback.
  - Accept: text layout unit tests and goldens pass.
  - Verify: `cargo test -p nadir-render`; `cargo xtask golden`
  - Built (ADR-0054): `Font`, the font file's asset, which lays text out
    alone (`Font::layout`, `Font::measure`: wrapping, alignment, kerning,
    the color markup, the fallback), and `Font::load_now_in`, which loads
    it with its atlas and pages and checks they fit; `TextDraw`s in
    `RenderFrame.texts`, a `TextList` of one buffer of characters; the
    glyphs drawn in the world pass as sprite instances at their text's
    layer and depth, after the sprites at a tie, with the new `text`
    program (alpha × tint) or the sprite program (`GlyphMode::Rgba`, and a
    page that failed); a text's atlas and pages found by their paths each
    frame. `FrameStats` gains `texts`, `glyphs` and `skipped_texts`, and
    `RenderFrame` is `#[non_exhaustive]`.
  - Left to M7.3, added by ADR-0054 at the user's choice: text and sprites
    on screen, the UI pass.
  - Golden: `text_alignment`, drawn on llvmpipe and blessed on 2026-11-09
    after the user looked at it; the 13 other scenes kept.
  - Tests: `cargo test -p nadir-render` with `headless-test`, on llvmpipe
    (the layout's 16, with a property test that layout and measure agree
    over 3,000 texts; the font asset's 5; the text list's 4; the glyph
    pass's 9, its logs counted once by the log's records; the plan's and
    the batcher's; headless: modes, a fade, order against a sprite, pages
    loading and failed, a font without its atlas, scopes, a reloaded page,
    and the reload test with the text program); `cargo xtask golden`;
    clippy for Linux, and x86_64 and aarch64 Windows and macOS, from
    Linux; `cargo xtask ci`. Of 18 planted bugs, 10 passed the tests at
    first and one more only the GPU's; all 11 fail the unit or headless
    tests now.
  - Not checked by a test: that a font that does not fit its atlas
    allocates nothing each frame (render may not count allocations); its
    error is a `Copy` value, formatted only when logged.

- [x] **M7.3 — render: the UI pass**
  - Added on 2026-11-09 (ADR-0054): M7.2 draws texts in the world pass
    only, and M7.4's debug UI and M9.2's menus need text and sprites on
    screen.
  - Note (from M7.2): `TextDraw` and `RenderFrame` are
    `#[non_exhaustive]`, so a text's space, or a list of screen texts, can
    come with no break. Glyphs are laid out on the CPU (`Font::layout`)
    and drawn as sprite instances with the `text` program. The debug UI
    wants clip rects for its scrolling windows (`debug-tools.md`), and
    `render.md` a UI scale in whole virtual pixels or a free one.
  - Depends: M7.2
  - Do: `RenderFrame::ui_sprites` and screen-space texts, drawn after the
    upscale at the window's resolution, by a UI scale; clip rects; the
    mapping from window to UI coordinates.
  - Accept: UI pass unit tests and goldens pass.
  - Verify: `cargo test -p nadir-render`; `cargo xtask golden`
  - Built (ADR-0055, with the user's two choices): `RenderFrame::ui`, a
    `UiList` of sprites and texts in UI units, in place of the planned
    `ui_sprites`, drawn on the output after the blit by layer, then a
    `Fixed` depth (`YSort` is 0), then in the order pushed, sprites and
    texts alike; `UiList::set_view` sets the `UiView` (a `UiScale` and a
    clip) of what is pushed after it, and `UiView::clipped` intersects.
    `UiScale::Pixel(n)` is `n` virtual pixels a unit from the image's
    corner, cut to it; `UiScale::Free(s)` is `s` output pixels a unit
    from the output's corner. `UiSpace::new`, pure, and
    `Renderer::ui_space` give where a scale puts the UI and map the
    pointer to UI units. The UI is packed in output pixels, both corners
    of a sprite snapped, a glyph's corner snapped and its size kept;
    each view's clip is a scissor, and a quad outside it is not drawn nor
    counted. `FrameStats` gains `ui_sprites`, `ui_glyphs`, `ui_texts` and
    `ui_batches`.
  - Golden: `ui_pass`, drawn on llvmpipe and blessed on 2026-11-10 after
    the user looked at it; the 14 other scenes kept.
  - Tests: `cargo test -p nadir-render`, and with `headless-test` on
    llvmpipe (the UI's 20 unit tests: each scale's space, the pointer's
    mapping, clips and their edges, the list's order and views, layers,
    depths and pushes, glyphs by page, batches by view, culling, not
    ready, held scales, both corners snapping; the frame's clear; 9
    headless: pixel UI where its space says and cut at the image, a free
    scale over the bars, the camera's part (none), clips inside clips, a
    later view over an earlier one, texts with both programs, textures
    loading and failed, texels on their pixels, the instance buffer shared
    and grown); `cargo xtask golden`; clippy for Linux, and x86_64 and
    aarch64 Windows and macOS, from Linux; `cargo xtask ci`. Review: three
    critics of the design, two reviewers with a skeptic a finding (9
    confirmed and fixed, 1 refuted); of 32 planted bugs, 3 passed the tests
    at first, and all 32 fail them now.
  - Not checked by a test: that a frame with a UI allocates nothing once
    warm (render may not count allocations); the lists are reused, as the
    world's are.

- [x] **M7.4 — debug: immediate-mode UI core**
  - Split on 2026-11-10 (ADR-0056): typed text, key repeats and capture in
    the platform and input are M7.5's, and the debug UI in the game, with
    `debug_ui.jsonc`, is M7.6's; M7.4 is nadir-debug's alone.
  - Note (from M4.7): while a replay plays (`App::play_replay`), the
    actions come from it, not from the input. Capturing input for the debug
    UI must not stop a replayed tick.
  - Depends: M7.2, M7.3, M3.1
  - Note (from M7.2): `Font::measure` sizes a row from a font, and
    `PlacedGlyph::byte` places a caret in a laid-out text; `Escaped` keeps
    a typed text's `{` from the markup, or `TextLayout::markup` turns it
    off. Text on screen comes with M7.3 (ADR-0054).
  - Note (from M7.3, ADR-0055): the UI is `RenderFrame::ui`, a `UiList`
    drawn after the world in the order pushed (by layer and a `Fixed`
    depth first). Set the debug UI's own view,
    `UiView::new(UiScale::Free(setting))`, and push after the game's UI to
    be on top of it; a window's clip is `UiView::clipped`, which
    intersects, so a scrolled region inside it is cut by both. `UiList::iter`
    gives what a frame pushed, each with its view, for the UI logic tests,
    and `UiSpace::new` maps `Input::pointer` to UI units with no GPU. The
    facade does not publish the window's size yet: a resource with it,
    set each frame, is needed to make the `UiSpace`. A panel, a label and
    a panel are three draws.
  - Note (from M3.1): typed text does not exist yet. The platform needs
    `Event::Text`:
    - on Linux, an X input method: `XOpenIM`, `XCreateIC` and
      `Xutf8LookupString`, not yet declared in `nadir-sys`
    - on Windows, `WM_CHAR`
    - on macOS, `characters`

    `nadir-debug` may not depend on `nadir-platform`, so text, and the
    key repeats that editing needs (`Input` ignores repeats), must reach
    it through `nadir-input` or the facade. `Input::set_text_mode` hides
    every key and mouse button from gameplay actions. A capture of the
    keyboard only, or of the mouse only (`wants_mouse`), needs new API.
  - Do: IDs, hot/active state, layout, windows (drag, collapse, scroll),
    the widget set, input capture, position persistence.
    - As split (ADR-0056): all in nadir-debug, fed by an input of its own
      that tests fill with synthetic events; input capture is
      `wants_mouse` and `wants_keyboard`, and position persistence each
      window's position, size and collapse state given and taken as data.
  - Accept: the UI logic tests in the debug spec pass.
  - Verify: `cargo test -p nadir-debug`
  - Built (ADR-0056; `debug-tools.md`, "As built (M7.4)"): nadir-debug's
    `DebugUi`, depending on core and render. `DebugInput` takes the
    window's events in order, a frame at most one press and one release,
    ending at its release, a press after typing waiting a frame; `frame`,
    `Frame::window` (title bar drag, collapse box, grip, wheel and thumb
    scrolling, z-order), `Frame::finish` into `RenderFrame::ui` (layer 255,
    `Fixed(u32::MAX)`); `Ui` with `with_id`, `horizontal`, `key_pressed`,
    `focus_next`, `label`, `label_colored`, `button`, `checkbox`,
    `slider_f32`, `slider_i32`, `drag_f32`, `text_input`, `combo`,
    `tree_node`, `separator`, `plot` and `color_edit`, each a `Response`;
    identity by text or `##` explicit ID; `wants_mouse`, `wants_keyboard`;
    `places`, `set_place`, `places_revision`; `TextMetrics`, and
    `FontMetrics` for a `Font`.
  - Tests: `cargo test -p nadir-debug`: 54 unit tests and the crate's
    example, all with synthetic input and a test font: the spec's three
    (a button clicks on release only after a press on it, in one frame or
    two, judged where each edge happened; sliders held in their range,
    reversed, NaN, the whole `i32`; text editing, with Shift, Control or
    Super, multi-byte text, a text the caller changed, Enter, Escape, a
    press elsewhere), windows (drag, collapse, resize, scroll by wheel and
    thumb, z-order, two calls in a frame, places on and off screen), IDs,
    the other widgets, capture, and what a frame pushes. Clippy for Linux,
    and x86_64 and aarch64 Windows and macOS, from Linux; `cargo xtask ci`.
  - Review: three critics of the design (explicit IDs, the ordered input,
    owned metrics, the text field's keys); two reviewers with a skeptic a
    finding, 19 confirmed and fixed. Of 53 planted bugs, 7 passed the tests
    at first; 6 fail them now, and the seventh, a clamp the slider's
    arithmetic cannot reach, changes nothing.
  - Not checked by a test: that a frame allocates nothing once warm
    (nadir-debug may not count allocations; M7.6's facade can, with
    `FrameAllocs`); `FontMetrics` with a real `Font`, which nadir-debug
    cannot make (it reads the pen from `Font::layout`, the caret logic
    being tested with synthetic glyphs); the golden of a debug window,
    M7.6's.

- [x] **M7.5 — platform and input: typed text, key repeats and capture**
  - Added on 2026-11-10 (ADR-0056), from M7.4's note from M3.1: typed text
    does not exist yet, `Input` ignores key repeats, and the debug UI
    needs gameplay actions held off while it has the keyboard or the
    pointer.
  - Depends: M3.1, M7.4
  - Note (from M7.4): `nadir_debug::DebugInput` takes `key(key, pressed,
    repeat)`, a repeat being a press again, and `text(&str)`, which leaves
    control characters out; `focus_lost()` when the window loses the
    focus. Text and keys must reach it in the order they happened.
  - Do: `Event::Text` from the platform: on Linux an X input method
    (`XOpenIM`, `XCreateIC`, `Xutf8LookupString`, declared in nadir-sys),
    on Windows `WM_CHAR`, on macOS `characters`; key repeats and typed text
    within reach of a UI; capturing the keyboard only, or the mouse only,
    from gameplay actions.
  - Accept: unit tests of capture and of repeats and text reaching a UI;
    on Linux, the events example shows typed text, composed characters
    included.
  - Verify: `cargo test -p nadir-platform -p nadir-input`;
    `cargo run -p nadir-platform --example events` (manual, on each OS)
  - Built on 2026-11-11 (ADR-0057, with the user's two choices: a reader
    in nadir-input, and the locale taken from the environment on Linux):
    - nadir-platform: `Event::Text(char)` after the key press that typed
      it, never a control character, none for a shortcut (the rules in a
      `text` module that every system's tests run). Linux: an X input
      method, the one `XMODIFIERS` names or Xlib's own, in the
      environment's `LC_CTYPE`; events decoded before `XFilterEvent`, keys
      it takes still keys, a server's copies of its presses left out, one
      window of the process at a time with an input method. Windows:
      `WM_CHAR`, surrogates joined, shortcuts by `GetKeyState`. macOS: a key
      press's `characters`, with its `modifierFlags`, without Apple's
      function-key characters. A focus loss now comes before the releases
      of what was held.
    - nadir-sys: Xlib's input method functions (`XCreateIC` and the other
      variadics through `dynlib!`, which now takes `...`), `setlocale`,
      `WM_CHAR`, `GetKeyState`.
    - nadir-input: `UiEvents` (`UiEvent`), a UI's reader of the window's
      keys with their repeats, typed text and mouse, in order, cleared each
      frame; `Capture` and `Input::set_capture`, which hide the keyboard or
      the mouse (and the wheel) from every action, `ui_allowed` ones too.
  - Tests: `cargo test -p nadir-sys -p nadir-platform -p nadir-input` (sys
    14, platform 126 and 2 ignored, input 58, and their doc tests): the
    text rules, each translator's text (Windows and macOS compiled only),
    an input method's copies, the server clock's wrap, capture and
    `UiEvents`; the 2 ignored window tests with `--ignored
    --test-threads=1` in this XWayland session, one of which sends key
    presses to its own window through the server and Xlib's input method
    (a, Shift+A typed; Control+A, Alt+A, Enter not). Clippy for Linux
    (x86_64 and aarch64), and x86_64 and aarch64 Windows and macOS, from
    Linux; `cargo xtask ci`.
  - Linux check of the events example, on 2026-11-11, in GNOME's XWayland:
    key presses sent to its window by a script through the X server
    (`XSendEvent`), not typed by a person, with `XCOMPOSEFILE` naming a
    Compose file of test sequences (this keymap has no dead key or Compose
    key): F12 e gave `Text('é')`, F12 o `Text('ő')`, F12 c e `Text('€')`,
    each after the press of the key that ended it and before its release;
    a gave `Text('a')`, Shift+b `Text('B')`. In the C locale the same
    sequences came out as mojibake, which the locale step avoids. The user
    then typed into it on the laptop's own keyboard: A and F each gave
    their `Text` right after the press, and Escape none; the mouse's five
    buttons and the wheel came through as before. No composed character
    was typed by hand (the layout has no dead key or Compose key).
  - Review: three critics of the design, whose findings led to decoding
    before `XFilterEvent`, the process-wide guard, GLFW's rule for copies,
    shortcuts from each press's own modifiers, capture hiding `ui_allowed`
    actions too, and the focus loss before its releases; two reviewers
    with a skeptic a finding, 8 confirmed and fixed (keys a Windows input
    method editor takes kept as keys, `GetKeyState` for Windows shortcuts,
    a stale taken time cleared, the locale name asked again, four
    comments and an offset assertion), 2 refuted. Of the 28 bugs planted
    in what Linux can test (the text rules, the X translator, capture,
    `UiEvents`), all fail the tests; one of an earlier run passed them at
    first (a press with no time, after a taken one), and a test was added.
  - Moved on 2026-11-11, the user's choice: the events example's checks
    of typed text on Windows and macOS are M1.5's and M1.6's, beside those
    systems' other events checks, so that M7.5 is ticked on Linux's. Until
    they are done, Windows's and macOS's typed text is compiled and
    linted only.

- [x] **M7.6 — facade: the debug UI in the game**
  - Added on 2026-11-10 (ADR-0056): M7.4 builds the debug UI in
    nadir-debug alone, which may depend on neither nadir-platform nor
    nadir-codec.
  - Note (from M4.7): while a replay plays (`App::play_replay`), the
    actions come from it, not from the input. Capturing input for the debug
    UI must not stop a replayed tick.
  - Depends: M7.4, M7.5, M7.3
  - Note (from M7.4): `DebugUi::new(font, FontMetrics::new(font.clone()),
    white)`: a copy of the loaded `Font` measures the text, so a frame
    borrows no asset; `white` is a texture of white texels, which the
    asset server loads only from a file (one in the engine's or the game's
    assets). `DebugUi::frame(&mut input, virtual_resolution, output_size)`
    each rendered frame, windows, then `Frame::finish(&mut
    render_frame.ui)` after the game's UI. Feed `DebugInput` with every
    window event in order (`pointer_moved`, `button`, `wheel`, `key`,
    `text`, `focus_lost`). `wants_mouse` and `wants_keyboard` hold the
    game's input off. `places()` and `set_place` are the windows' places;
    write `debug_ui.jsonc` when `places_revision()` changes. When the
    facade depends on nadir-debug, `publish = false` goes (ADR-0036): then
    `cargo xtask crates` wants a description, the root's `LICENSE` and
    `NOTICE` in its folder, a README whose examples lib.rs tests
    (ADR-0039), and an entry in `[workspace.dependencies]`. Checking that
    a frame of the debug UI allocates nothing once warm is the facade's
    (`FrameAllocs`): nadir-debug cannot count allocations.
  - Note (from M7.5, ADR-0057):
    - Feed a `nadir_input::UiEvents` with the frame's events beside
      `Input`, and `DebugInput` from it in order: `PointerMoved` to
      `pointer_moved`, `Button` to `button`, `Wheel` to `wheel`, `Key` to
      `key`, `Text(c)` to `text(c.encode_utf8(..))`, `FocusLost` to
      `focus_lost`. Clear it every frame, also while the debug UI is hidden
      (then `DebugInput::clear()` too): past 4096 events it drops the oldest
      half, releases among them.
    - `Input::set_capture(Capture { keyboard: wants_keyboard, mouse:
      wants_mouse })` holds the game's actions off, `ui_allowed` ones too,
      and the wheel's turns; set it before the frame's events are fed, and
      to `Capture::NONE` while the debug UI is hidden.
    - `wants_mouse` is the last frame's: a press in the frame the pointer
      arrives over a window reaches the game for a tick, and is then
      released; one in the frame it leaves is hidden from the game. Feeding
      `Input` an event at a time, with the capture decided at each press by
      a hit test against the last frame's windows, avoids both.
    - `Capture` is one value: combine the debug UI's with any the game's
      own UI sets. A game UI that reads `UiEvents` too must skip what the
      debug UI took.
    - On Linux, one window of the process at a time has an X input method.
  - Do: under `dev`: the window's size as a resource; the debug UI's input
    fed from window events; the debug UI drawn into `RenderFrame::ui` at
    the settings' free scale, after the game's UI, in a font of the
    engine's; gameplay actions held off while it wants the pointer or the
    keyboard; its windows' places read from and written to
    `debug_ui.jsonc` in the user config directory; the spec's golden of a
    fixed debug window layout.
  - Accept: facade unit tests and the golden pass; manual: in `cargo dev`
    a debug window drags, collapses, scrolls, takes typed text, and keeps
    its place across runs.
  - Verify: `cargo test -p nadir_engine`; `cargo xtask golden`; `cargo dev`
    (manual)
  - Built on 2026-11-13 (ADR-0058, with the user's choices: a game API and
    the sandbox's own window, a key for each window, a pixel font in the
    facade's source, the window's scale factor rounded to a whole number,
    and one task across four packages):
    - nadir_engine, with `dev`: `App::add_debug_window(toggle, title, first,
      window)`, a `DebugWindow` (`fn(&World, &mut Ui)`), each shown and
      hidden by its own key, filled after the frame stages into
      `RenderFrame::ui`, after the game's UI; `nadir::debug`, nadir-debug
      re-exported; the resource `WindowSize`, set by `App::run` and
      `Offscreen::frame`. The debug UI is made the first time a window
      opens, in the engine's 5 × 7 ASCII pixel font, whose cooked files
      and a white texel the asset server's source (`EngineFiles`) makes in
      memory at `nadir/debug/`, with nadir-codec, now an optional
      dependency beside nadir-debug. Its scale is `Free` of the window's
      scale factor, whole, at least 1. Its input comes through a
      `UiEvents`, in order. The keys are held back from the game while a
      debug field has them; the mouse is decided at each press and turn
      of the wheel, by who holds the left button and else by
      `DebugUi::is_over`, never by where the pointer rests. `App::run`
      reads `debug_ui.jsonc` (version 1) in the user config folder and
      writes it, synced and renamed, each time the places change.
    - nadir-debug: `DebugUi::is_over`; for crates.io: a description,
      `LICENSE`, `NOTICE`, a README whose example `lib.rs` tests, and an
      entry in `[workspace.dependencies]`.
    - sandbox, with `dev`: a window on F8, a note to type, what the last
      frame drew, and every entity's place, a list that scrolls.
    - xtask: `golden` runs the facade's scene (`cargo test -p nadir_engine
      --features dev --lib -- golden::`); the crates test lists nadir-debug.
  - Tests: `cargo test -p nadir_engine` (123 unit tests and the doc tests,
    without `dev`) and `cargo test -p nadir_engine --features dev` (162 and
    the doc tests, 19 of them the debug UI's: the window on its key after
    the game's UI; what the game's actions miss of a click, a wheel and
    typing, a press in the frame the pointer arrives or leaves, a release
    and a press in one frame, a button the game holds as the pointer
    passes a window, a second button while the window holds the left,
    opening over a held button; a replay through a field's keyboard; a
    steady frame allocating nothing; the places written on a move and read
    back, an explicit ID with `##`, the file's reader on damaged files;
    the scale; the engine's files and font); `cargo test -p nadir-debug`
    (55 and 2 doc tests). `cargo xtask golden`: 16 scenes, `debug_window`
    new, blessed after a look, on llvmpipe. `cargo xtask ci`.
  - Linux check of `cargo dev`, on 2026-11-13, in this XWayland session,
    with the config and data folders pointed at a scratch folder: events
    sent to the window by a script through the X server (`XSendEvent`),
    not by a person, and the window captured. F8 showed the window; a
    click on its field and `hello` and Backspace left `hell` in it, and
    the field's keys and the wheel left the world outside the window
    unchanged; the wheel scrolled the list; its title bar dragged it to
    (316, 216); its box collapsed it; `debug_ui.jsonc` held the place,
    collapsed; after a restart, F8 showed it there, collapsed, and its box
    opened it. The reports said 0 allocations a second with the window
    open, after about 3,600 in the second it first opened.
  - Review: two reviewers, one of the wiring and one of the rest, found
    four ways the mouse went to the wrong side (a release and a press in
    one frame judged by the old holder; a button the game held released
    as the pointer passed a window; a second button outside while the
    window held the left; opening over a held button), a place lost for
    an ID with `##`, no sync before the rename, and docs that overstated
    the golden or kept 14 crates: all fixed, each fix's test failing on
    the old code.

- [x] **M7.7 — stats overlay and profiler**
  - Note (from M2.3): `Caps` has no timer-query field yet. It is
    `#[non_exhaustive]`, so adding one breaks nothing.
  - Note (from M3.5): `FrameAllocs`, the last frame's allocations, is a
    facade resource holding `nadir-platform`'s `AllocCounts`, and
    `nadir-debug` may depend on neither. So the overlay takes plain numbers,
    which the facade copies in each frame. Only Rust's allocator is counted.
  - Note (from M4.4): `TickStats` holds each frame's ticks and how long
    they took. `App::update` drains the `profile` feature's scope records
    each frame into a buffer the `App` keeps (`profile`, in
    `crates/engine/src/app.rs`): hand them to the profiler's ring there.
  - Note (from M4.5): `FrameStats` has `tiles` and `chunks` beside the
    sprites and batches: the chunk draws count as draw calls too.
  - Note (from M7.2): `FrameStats` has `texts`, `glyphs` and
    `skipped_texts`; `batches` counts the draws of sprites and glyphs, so
    the draw calls into the virtual image are `batches + chunks`. The
    overlay's own text counts in `glyphs`, not `sprites`.
  - Note (from M7.3, ADR-0055): an overlay drawn in the UI counts in
    `ui_sprites`, `ui_glyphs`, `ui_texts` and `ui_batches`, not in the
    world's counts; the draws onto the window are the blit and
    `ui_batches`.
  - Depends: M7.4, M7.6, M0.4
  - Note (from M7.6, ADR-0058): the facade's debug UI is
    `crates/engine/src/debug_ui.rs`: `DebugTools` fills its open windows
    after the frame stages, each a `DebugWindow`, `fn(&World, &mut Ui)`,
    shown by its own key (`App::add_debug_window` for a game's). The
    engine's tools can be windows there on their spec keys, reading
    `TickStats`, `FrameStats` and `FrameAllocs` from the world. Its font is
    the engine's 5 × 7 ASCII pixel font, 6 pixels a character and 10 a
    line. A steady frame with a window open allocates nothing
    (`a_steady_frame_of_an_open_debug_window_allocates_nothing`); opening
    the debug UI the first time allocates. F8 is the sandbox's window.
  - Note (from M7.4): `Ui::plot(text, values, Plot { range, height,
    selected })` gives the value under the pointer and the one clicked;
    `label_colored` colors a line; a scope tree's nodes keep their state
    through a changing text with an explicit ID (`"render 1.2 ms##render"`).
    A window without a title bar, or that takes no input, for the overlay
    is not built: an option of `Frame::window`, additive.
  - Do: the overlay; profiler ring, graph and scope tree; Chrome trace
    export. (GL timer queries: M7.8, split off on 2026-11-13, ADR-0059.)
  - Accept: the exported trace parses with our JSON parser; manual: it
    opens in Perfetto UI.
  - Verify: `cargo test -p nadir-debug`; manual check described
  - Built on 2026-11-13 (ADR-0059, with the user's choices: the GL timer
    queries split off to M7.8, nadir-debug allowed nadir-codec, and
    `dev` turning on nadir-core's `profile`):
    - nadir-debug: `Stats` and its `show`; `Profiler`, the last 300
      frames with their scopes in one pool of 32,768 records, paused or
      not, its window (a graph of each frame's processor time, the scopes
      of the frame clicked as a tree, "Write trace") and `trace_json`, in
      whole microseconds rounded down; `FrameTiming`, `ProfiledFrame`,
      `ProfilerResponse`; nadir-codec a dependency.
    - nadir_engine, with `dev`: the stats overlay on F1 and the profiler
      on F3, windows of the engine's (`nadir::stats`, `nadir::profiler`);
      `App::update` collects the scopes as it starts, and pushes the last
      frame with its processor time, the present's wait aside; the scopes
      `nadir::tick`, `nadir::frame_stages`, `nadir::debug_ui`,
      `nadir::render`, `nadir::present` and `nadir::finish_loads`; "Write
      trace" writes `trace-<UTC time>.json` beside `nadir.log`, from
      `App::run`.
    - xtask: nadir-debug's row of the matrix allows nadir-codec.
  - Linux check of `cargo dev`, on 2026-11-13, in this XWayland session,
    with the config and data folders pointed at a scratch folder and
    events sent by a script through the X server (`XSendEvent`): F1
    showed 60 fps, 2.69 ms of CPU a frame, a tick, 28 draw calls, 57
    sprites, 60 entities, 0 allocations, 1 voice and 0 underruns; F3 a
    graph of 300 frames; a click on it selected frame 1129, 19 scopes and
    4.862 ms of CPU, whose tick opened to its 7 systems; "Write trace"
    wrote a trace of 498 KB beside `nadir.log`. That first trace, in
    fractional microseconds, had 26 pairs of frames whose `ts + dur`,
    added in floating point, passed the next frame's `ts`: the trace is
    now in whole microseconds. The trace of a second run, 6,001 events
    over 300 frames, parsed with nadir-codec's parser (a scratch
    program), no event crossing another.
  - Tests: `cargo test -p nadir-debug` (67 and 2 doc tests, 12 of them
    the tools': the ring's frames, numbers and pool, a frame of many
    records, pausing, the order of scopes started on one tick, the trace
    parsed with our parser with its frames and scopes nested, sub-microsecond
    times, escaped names; the window's graph, tree, pause, trace button and
    note; the overlay's lines); `cargo test -p nadir_engine` (123) and
    `cargo test -p nadir_engine --features dev` (165, 3 of them new: F1
    and F3 over a game, the tree of the engine's scopes and the systems',
    the note without `App::run`; a written trace parsed; a steady frame of
    both tools allocating nothing once the ring is full). `cargo xtask ci`
    passed with Mesa forced and `NADIR_EXPECT_GL_RENDERER=llvmpipe`.
  - Review: one reviewer found the tree sorted by start time, which put a
    scope under the wrong parent when two started on one tick of the
    clock (common at Windows' 100 ns), and the overlay's docs calling this
    frame's ticks the last frame's: both fixed, the order's test failing
    on the old sort.
  - Perfetto UI check, on 2026-11-13, with the user's go-ahead: the second
    run's trace opened in Perfetto UI v59.1 (ui.perfetto.dev, in the
    user's Chrome) as one thread, `main`, of 6,000 slices, with no error
    or data-loss stat; its SQL said the 300 frames are all the slices at
    depth 0, with 1,800 at depth 1 (the engine's six steps a frame), 3,884
    at depth 2 and 16 at 3, every `nadir::snapshot` inside a
    `nadir::tick` and every `nadir::tick` inside a `frame`. The scopes
    shorter than a microsecond show as instants.

- [x] **M7.8 — gfx and render: GPU timer queries**
  - Split from M7.7 on 2026-11-13 (ADR-0059), the user's choice: M7.7's
    GL timer queries, past three crates with the rest of it.
  - Split again on 2026-11-14 (ADR-0060), the user's choice: the timers,
    in nadir-sys, nadir-gfx and nadir-render, here; showing them in the
    profiler, in nadir-debug and the facade, is M7.9.
  - Note (from M2.3): `Caps` has no timer-query field yet. It is
    `#[non_exhaustive]`, so adding one breaks nothing.
  - Depends: M7.7
  - Do: the GL query declarations (`/add-ffi-binding`: `glGenQueries`,
    `glDeleteQueries`, `glBeginQuery`, `glEndQuery`, `glGetQueryObjectiv`
    for `GL_QUERY_RESULT_AVAILABLE`, `glGetQueryObjectui64v`,
    `GL_TIME_ELAPSED`); a `Caps` flag and a query API in nadir-gfx; render
    timing each pass, read back two frames later so it never stalls.
  - Accept: unit tests of the query ring (no read before its result is
    available, two frames of latency); a headless test of a timed pass on
    llvmpipe.
  - Verify: `cargo test -p nadir-gfx`; `cargo test -p nadir-render`; and
    their GPU tests, `LIBGL_ALWAYS_SOFTWARE=1
    NADIR_EXPECT_GL_RENDERER=llvmpipe cargo test -p nadir-gfx --features
    headless-test` and the same for nadir-render (as written, the first
    two leave out the headless test the Accept asks for)
  - Built on 2026-11-14 (ADR-0060):
    - nadir-sys: `GLuint64`, `GL_TIME_ELAPSED`, `GL_QUERY_COUNTER_BITS`,
      `GL_QUERY_RESULT`, `GL_QUERY_RESULT_AVAILABLE`, and the function
      types of the six functions above and `glGetQueryiv`, each quoted
      from `GL/glcorearb.h` (libglvnd 1.7.0).
    - nadir-gfx: `Caps::timer_queries` (the counter of `GL_TIME_ELAPSED`
      has bits); `TimerId`; `Device::create_timer`, `begin_timer`,
      `end_timer` and `timer_result`, which never waits; `destroy` of a
      timer; `ResourceId::Timer` and `ResourceKind::Timer`, both enums
      now `#[non_exhaustive]` (a break); `GfxError::Unsupported`. The
      loader looks up 67 functions.
    - nadir-render: `Renderer::set_gpu_timing`, `gpu_timing` and
      `gpu_times`; `GpuTimes { renders_ago, world, output }`, read two
      renders later, from a ring of four slots of two timers; times
      longer than the wall time since their render started dropped.
  - Finding: llvmpipe (Mesa 26.1.6, LLVM 20.1.2) times a context's first
    drawing at about 43,400 s; every timer after it is right. The ring
    drops it, with a warning once.
  - Measured on llvmpipe, in render's test of 200 sprites at 320 × 180
    onto 640 × 360: about 0.14 ms for the world pass and 0.29 ms for the
    output.
  - Tests, on 2026-11-14, with Mesa forced and
    `NADIR_EXPECT_GL_RENDERER=llvmpipe`: `cargo test -p nadir-gfx` (30 and
    4 and 5 doc tests) and with `--features headless-test` (38, of them 2
    new: a result read from GL once and only once GL says it is there, and
    in release a timer that runs only if GL runs it; headless 49, 4 new:
    a timed pass, one timer at a time inside a frame, a frame that ends on
    a running timer, a destroyed timer); `cargo test -p nadir-render`
    (137, 6 new: the ring) and with `--features headless-test` (140;
    headless 55, 2 new: renders read back two later, and a render that
    fails in its world pass); the timer tests in release builds too;
    `cargo test -p nadir-sys` (14). `cargo xtask ci` passed.
  - Layout: the new items are an integer type, constants and function
    types: no struct, so no layout assertion. Built on Linux only.
  - Review: one reviewer found `glBeginQuery` unchecked in release builds,
    which could leave a timer counted as running that GL did not run, and
    `end_frame` on a running timer skipping the frame's error check: both
    fixed, with a test in release mode. Also the Verify line above, which
    without `--features headless-test` skips the GPU tests, and a missing
    note that a timer of the caller's around `render` fails it.

- [x] **M7.9 — debug and facade: GPU timings in the profiler**
  - Split from M7.8 on 2026-11-14 (ADR-0060), the user's choice.
  - Note (from M7.7, ADR-0059): the profiler is nadir-debug's `Profiler`,
    which the facade's `DebugTools` (`crates/engine/src/debug_ui.rs`)
    pushes each frame as the next starts (`start_profile`), with a
    `FrameTiming` (`#[non_exhaustive]`: a GPU time is a field more). A
    frame is one `App::update` and, in `App::run`, its drawing
    (`Graphics::draw` in `crates/engine/src/app.rs`): a time read back two
    frames later belongs to the frame two pushes back. Its graph shows the
    processor's time; its trace is one track, `pid` 1 and `tid` 1, so the
    GPU's passes would be a track of their own (another `tid`, named by a
    `thread_name` event).
  - Note (from M7.8, ADR-0060): `Renderer::set_gpu_timing(true)` turns
    the timing on (off at first, and nothing on a device without
    `Caps::timer_queries`); after each `render`, `Renderer::gpu_times()`
    gives the times it read back, oldest first, usually one, none at the
    first two renders or while the GPU is behind, and up to four at once.
    Each `GpuTimes` has `renders_ago` (2 while the GPU keeps up), `world`
    and `output` (the blit and the UI), and `total()`. A frame the facade
    does not draw (a modal frame, no GPU) is no render: count renders, not
    frames, to find the frame a time belongs to. `GL_TIME_ELAPSED` gives
    lengths only, not when the GPU started: the GPU track places them
    (after the processor's `nadir::render` scope, say), or declares
    `glQueryCounter` and `GL_TIMESTAMP`. A device runs one timer at a
    time: with timing on, a timer of the facade's around `render` fails
    it with `FrameOrder`. On llvmpipe the context's first
    drawing is dropped, with a warning. The ring allocates nothing once
    its four slots are made: the facade's test that a steady frame of the
    tools allocates nothing can run with timing on.
  - Depends: M7.8
  - Do: the profiler's GPU time beside the processor's, the renderer's
    timing turned on under `dev`, and a GPU track in the trace.
  - Accept: manual: the profiler shows the GPU's time in `cargo dev`.
  - Verify: `cargo test -p nadir-debug`; `cargo test -p nadir_engine
    --features dev`; `cargo dev` (manual)
  - Built on 2026-11-14 (ADR-0061, accepted by the user as recorded):
    - nadir-debug: `GpuTiming { submitted, world, output }`;
      `ProfiledFrame::gpu`; `Profiler::next_index` and `set_gpu`, for a
      frame held. The window's second graph, "GPU ms", under the
      processor's, on its scale (0 to 33 ms), a gap for a frame without
      one; the hovered frame's GPU time; the selected frame's
      `GPU t ms: world w, output o`, or `no GPU time`. The trace's track
      `gpu` (`tid` 2): each frame's event over `world` then `output`,
      from the later of the drawing's start and the frame before's end.
      `Ui::plot` draws a value with no finite one beside it as a dot.
    - nadir_engine, with `dev`: the main loop turns the renderer's timing
      on; after each frame drawn, `DebugTools::rendered` gives each time
      read back to the frame of the render `renders_ago` back, from the
      last 8 renders. `App::offscreen` does not time.
  - Finding: on a headless context, under the 60 Hz limiter, NVIDIA
    595.104.02 gave the results in pairs, logged render by render: every
    other render read back the two before it, three and two back, the
    next none. llvmpipe (Mesa 26.1.6) left the same last frames untimed.
    In a window, only the last two frames were untimed, as two back
    gives.
  - Linux check of `cargo dev`, on 2026-11-14, in this XWayland session,
    driven as M7.7's was (`XSendEvent`, the config and data folders in a
    scratch folder, `NADIR_ALSA_DEVICE=null`), on two GPUs:
    - llvmpipe (Mesa forced): F3 showed the two graphs; the pointer on
      the GPU's said `frame 1157: 6.28 ms CPU, 4.49 ms GPU, 16.67 ms
      long`; a click on it selected frame 1144, `GPU 4.366 ms: world
      2.157, output 2.209`, over its tree. "Write trace" wrote 518 KB:
      tracks `main` and `gpu`, 300 frames and 298 GPU frames (the last two
      not read back yet), the GPU's frames at depth 0 over 596 passes,
      none crossing; GPU median 3.52 ms (1.65 to 7.19; world 1.52, output
      2.13) against 5.17 ms of CPU. The first drawing's 46,018 s dropped,
      with the warning.
    - Intel UHD Graphics (TGL GT1, Mesa 26.1.6), the window's own GPU
      when Mesa is not forced: `frame 575: 3.23 ms CPU, 0.29 ms GPU,
      16.64 ms long`; frame 1221 `GPU 0.820 ms: world 0.158, output
      0.662`. Its trace: 298 of 300 frames timed, GPU median 0.83 ms
      (0.22 to 0.93; world 0.15, output 0.67) against 2.95 ms of CPU; no
      warning.
  - Tests: `cargo test -p nadir-debug` (71 and 2 doc tests, 4 new: a
    frame held takes its GPU time and one dropped, paused or not pushed
    does not; the GPU track's passes after their submission and the frame
    before, nesting apart from the processor's; the window's GPU graph,
    its hover, a click on it and the selected frame's GPU line; a plot's
    value between gaps a dot);
    `cargo test -p nadir_engine --features dev` (167, 2 new: each time to
    the frame its render drew, past a modal frame, and one nine renders
    back dropped; and through the main loop on a headless context, F3,
    "Write trace", a GPU track whose frames each start after their own
    frame's update and, where the frame before on the track had ended, no
    later than its `nadir::render` scope) and without `dev` (123).
    Mutants that each test catches: the frame recorded one too early or
    too late (both), the too-old guard removed (the first), the drawing's
    start taken after the drawing (the second). The main loop's
    steady-frame test, which counts no allocation, now runs with timing
    on. Run with Mesa forced and `NADIR_EXPECT_GL_RENDERER=llvmpipe`, and
    on NVIDIA.
  - Review: one reviewer and a review workflow (four finders, each
    finding put to three skeptics, 8 of 11 kept) found, all fixed: the
    test's too-old case at eight renders back, which lands on the frame
    being drawn and so passed without the guard; docs saying the GPU
    track never starts a pass before the GPU could have, where a frame
    placed from its drawing's start begins before the renderer issues its
    passes (10 to 72 µs before `nadir::render` in `cargo dev`); no test
    pinning the drawing's start; a lone GPU time between gaps drawn as
    nothing; the demo page calling the stacked graphs "side by side"; and
    two doc slips (two frames later, later than 8). Kept as they are: no
    allocation test with the profiler open while GPU times arrive (the
    reviewers measured none in a scratch copy), and the window test not
    checking the GPU graph's lines. A check of the commit message then
    found the docs' bounds on how early the track starts a frame too
    strong for a frame placed after the frame before; made exact, at the
    user's request, on 2026-11-14 (ADR-0061's status).

- [x] **M7.10 — inspector**
  - Note (from M4.2): `Registration::inspect` and `inspect_mut` hold the
    type's borrow while their callback runs: edit through `inspect_mut`
    alone. There is no remove hook yet, and `World` cannot list entities:
    the entity list needs one of those. `FieldInfo::doc` keeps each line's
    leading space; trim it for display.
  - Note (from M4.4): the `TypeRegistry` is a world resource.
  - Note (from M4.7): edits from the inspector or the console (teleports,
    spawns, values) are not input, so a replay does not hold them: a world
    edited by hand replays differently.
  - Depends: M7.4, M7.6, M4.2
  - Note (from M7.7, ADR-0059): the engine's own windows are variants of
    `Content` in the facade's `DebugTools` (`crates/engine/src/debug_ui.rs`),
    each with its key, title and first place (`STATS`, `PROFILER`), filled
    with what `DebugTools` holds beside the world: the inspector on F2
    would be one more.
  - Note (from M7.6, ADR-0058): a debug window runs after the frame
    stages and their commands, with `&World`: commands it queues apply
    after the next tick or the next frame's stages.
  - Note (from M7.4): a component's fields go under its own `tree_node`
    (a scope of their own); `slider_i32` covers `i32`, but no drag of a
    wider integer (`u64`, `i64`) is built yet, nor a tooltip for a field's
    doc, nor rows called back only in view for a long entity list: each
    is additive.
  - Do: the entity list with filter; component editors via `Reflect`;
    add/remove; despawn; save as prefab.
  - Accept: the reflect round-trip edit test passes.
  - Verify: `cargo test -p nadir-debug`
  - Built on 2026-11-14 (ADR-0062; the user chose the listing in
    nadir-ecs, four crates, the prefabs beside the log, and what they
    leave out; the rest Proposed):
    - nadir-ecs: `World::entities_into(&mut Vec<Entity>)`, every entity
      alive by slot, the buffer kept, nothing left borrowed.
    - nadir-scene: `Registration::remove`; `Reflect::variants`, `&[]` by
      default, an enum's names from `reflect_enum!`, a newtype's
      forwarded.
    - nadir-debug, now over nadir-ecs and nadir-scene: `Inspector` and
      `InspectorResponse { save_prefab }`. The filter (each word an
      entity's number, `3v1`, or a component's name, ignoring case),
      pages of 16 rows; the selected entity's "Despawn", "Save as
      prefab", "Add" (from the JSONC typed beside it, `{}` at first) and
      each node's "Remove", through commands; fields edited as
      `docs/subsystems/debug-tools.md` ("As built (M7.10)") lists, each
      change applied at once with `apply_value`, a member alone or a list
      whole, one refused not set and named in the note and the log.
    - nadir_engine, with `dev`: F2, `nadir::inspector`, at (584, 8) to
      (944, 508), its context `loading_context` in `Scope::Level`; the
      selected entity outlined in amber in the world (its sprite as
      drawn, else its collider, else a box 8 wide at its place);
      `prefabs/<name>.jsonc` in the logs folder, without `Transform` and
      `SaveId`.
  - Tests: `cargo test -p nadir-debug` (86 and 2 doc tests, 15 new: the
    round trip, `editing_a_component_through_reflect_changes_the_world_value`,
    which edits a whole number, a float, an enum, a checkbox, a pair, a
    color, a nested field and a string through the window and reads the
    value back; the list's filter and pages; add (a type refusing `{}`,
    then from typed data; a newtype from `7`; text that is not JSON),
    remove and despawn through commands; a value refused, a text that is
    no number, Escape and a press elsewhere; a value reflected whole
    edited by its parts, each applied alone; the prefab's name and text;
    a world with no registry; each row of numbers its own field's; an
    edit dropped when its window is not drawn; a `u64` past an `i64`
    typed back; a newtype of a `String` as text; and 4 of the helpers);
    `cargo test -p nadir-ecs` (20 and 6 doc tests, 1 new);
    `cargo test -p nadir-scene` (18, 1, 9 and 7 doc tests, two extended:
    the variants and the remove); `cargo test -p nadir_engine --features
    dev` (169, 2 new: F2, a row clicked, the outline, a position dragged
    through the engine's context, `nul` refused as a prefab's name, and
    `prefabs/hero.jsonc` written without `Transform` and `SaveId`; an
    outline from a collider, a mark, or nothing) and without `dev` (123).
    Mutants caught: applying no edit fails the round trip; and each of
    the review's four fixes in nadir-debug, undone, fails its test. Run
    with Mesa forced and `NADIR_EXPECT_GL_RENDERER=llvmpipe`.
  - Linux check of `cargo dev`, on 2026-11-14, in this XWayland session,
    driven as M7.9's was (`XSendEvent`, the config and data folders in a
    scratch folder, `NADIR_ALSA_DEVICE=null`, Mesa forced), at the user's
    request: F2 showed 60 entities by pages of 16; "player" filtered them
    to 1; the person, clicked, was outlined in amber; its position dragged
    from 240 to 250, Facing set to Left from the combo (the prefab then
    held `flip.x: true`), the color's red slid to 0 (the person cyan), 300
    typed as the sprite's `u8` layer refused with its note, Escape dropping
    a typed 7 and Enter applying a 2; the collider's `shape.Aabb.half`
    dragged from 5 to 15 inside the value reflected whole; Facing removed;
    0v1 despawned (59 entities, its note); the last page `49-59 of 59`;
    `hero.jsonc` and `hero2.jsonc` written beside the log, without
    `Transform` and `SaveId`. It found "Add" failing for every newtype and
    enum (`SaveId`: expected an integer, found an object): "Add" now makes
    the component from JSONC typed beside the combo, and a rebuilt run
    added `[20, 0]` as a rock's `Velocity`, which slid right, outlined. The
    log held no warning but llvmpipe's first timer (ADR-0060).
  - Review: a workflow of three checks and a skeptic for each finding,
    on 2026-11-14. The prefabs saved in the check, cooked with a scratch
    copy of `assets/` and spawned through the facade's `PrefabLibrary`,
    read back every value. Of 12 findings, 6 were upheld and fixed, each
    with a test (ADR-0062's consequences list them: shared IDs in rows of
    numbers, an edit kept across a closed window, `-` in a prefab's name,
    a large `u64`, a newtype of a `String` that writes a color, a Windows
    device's name); 6 were judged the debug UI's design (a note kept until
    the next, across selections and edits; the data field kept after an
    "Add"; rows moving down when the first note appears; a long row cut
    at the window's edge; a pair's label left of a single control's).

- [x] **M7.11 — console**
  - Note (from M4.1): `Schedule::describe()` lists the systems in run
    order as `SystemInfo`, which displays as `tick  Gameplay:
    player_move`, with `(conditional)` for a system with a run condition.
  - Note (from M4.4): `App::schedule()` gives the schedule. The engine's
    own systems are named `nadir::snapshot`, `nadir::movement`, and so on.
  - Depends: M7.4, M7.6
  - Note (from M7.7, ADR-0059): `profile dump [path]` is
    `Profiler::trace_json` and the facade's `write_trace`
    (`crates/engine/src/debug_ui.rs`), which writes
    `trace-<UTC time>.json` into the logs folder `App::run` names, or says
    in the profiler's note that there is none; a path given would replace
    that. The console, a window of `DebugTools` as the profiler is, can
    reach it.
  - Note (from M7.6, ADR-0058): a window's toggle key works while a text
    field has the keyboard, and the field sees it too: on the backtick, the
    console's own field would take a typed `` ` `` as it closes or opens.
  - Note (from M7.4): the command line is a `text_input`: `submitted` on
    Enter, which keeps the keyboard; `Ui::key_pressed` for Up, Down and
    Tab, which the field leaves to its caller; `Ui::focus_next` to give it
    the keyboard when the console opens. A log of thousands of lines wants
    a scroll area that sticks to its bottom, and rows called back only in
    view: not built yet, additive.
  - Do: the command registry, history, completion, the log view, the
    initial command set.
  - Accept: unit tests for parsing and completion.
  - Verify: `cargo test -p nadir-debug`
  - Built on 2026-11-14 (ADR-0063; the user chose `god` left to games, the
    time scale built now for `timescale`, and `AssetServer::reload_all`,
    four crates: core, assets, debug and the facade; the rest Proposed):
    - nadir-core: `log::since(cursor, each) -> u64`, each record after a
      cursor that the ring still holds, allocating nothing, `each` under
      the log's lock.
    - nadir-assets: `AssetServer::reload_all`, `reload` of every path.
    - nadir-debug: `Console<C>`, commands registered by a usage that names
      their arguments (words, `<values>`, `[optional]`, `<a|b>` choices),
      checked before the command, handed back with its `Args` to run
      (`run_line`, `show`); lines split at whitespace, quotes grouping;
      Tab completing names, words and choices; a history of 100; a log of
      1000 lines, the engine's records added by the caller, warnings amber
      and errors red; a line run brings it to its newest. `DebugInput`
      ends a frame at a press of Enter, Tab, Up, Down, PageUp or PageDown,
      so the caller handles each in order with the typing.
    - nadir_engine, with `dev`: the console on the backtick,
      `nadir::console`, at (8, 316) to (944, 556); `ConsoleCommand`,
      `App::add_console_command`; `schedule`, `spawn <prefab> [x] [y]`,
      `tp`, `timescale` (0.25 to 4, each frame's length scaled before the
      clock), `level`, `reload`, `profile dump [path]`, `log level`,
      `quit`; the text a window's toggle types fed to no debug field.
  - Tests: `cargo test -p nadir-debug` (109 and 3 doc tests, 23 new: the
    splitting of lines, the usage's slots and the arguments' checks,
    `Args`, completion of names, words, choices and `help`'s argument,
    the common prefix, the usages refused, lines run, `help`, the
    history, Tab's list, the log's tones and its strings reused; in the
    window, the keyboard taken when shown and Enter, the rows from the
    bottom with only those in view drawn and no scrollbar, the wheel and
    the page keys holding the view, Tab, Up and Down with the keyboard
    only, the typing after Enter going to the next line and Up then Enter
    running the line recalled, the keys of the frame that shows it not its
    own, a wheel turn that is not finite, a line run bringing the log to
    its newest; and `take` ending a frame at those keys;
    `keys_a_field_does_not_use_reach_its_caller` now sees Up and Tab one
    frame each, in order); `cargo test -p nadir-core` (1 new and a doc
    test: `since`); `cargo test -p nadir-assets --test reload` (1 new:
    `reload_all`); `cargo test -p nadir_engine --features dev` (173, 4 new:
    each engine command through the window, the log's records, `help` and
    Tab, the backtick typed into no field, the time scale) and without
    `dev` (123). `cargo xtask ci` passed, with Mesa forced and
    `NADIR_EXPECT_GL_RENDERER=llvmpipe`. Mutant caught: the new test of a
    line run fails without the scroll's reset.
  - Review: a workflow of five reviewers and a skeptic for each finding, on
    2026-11-14, upheld 15 of 18 findings, all minor, all fixed with a test
    or a narrowed doc (ADR-0063's consequences list them); 3 were refuted
    (the console's first place overlapping the inspector's, `level`
    leaving no level when one does not load, which `load_level` documents,
    and the features file, which the tick updates).
  - Linux check of `cargo dev`, on 2026-11-14, in this XWayland session,
    driven by `XSendEvent` from a script, the window captured, the config
    and data folders in a scratch folder, `NADIR_ALSA_DEVICE=null`, Mesa
    forced, at the user's request: the backtick showed the console over
    the log's records, its line with the keyboard and no backtick in it;
    `help` listed the commands in columns; `ti` and Tab made `timescale `,
    and `timescale 2` made the game tick at 120 Hz; `timescale 9`,
    `timescale fast`, `tp 1` and `warp` were refused in red, naming the
    argument and the usage; `schedule` listed the systems; the wheel
    scrolled the log, which held its lines as records came, and PageDown
    came back; `tp 100 100` moved the player, the camera with it;
    `spawn rock` spawned one where the camera looked (61 entities in the
    inspector); `spawn rock 5` and `spawn boulder` were refused;
    `level nowhere` was refused, leaving no level, and `level field` made
    it again; `reload` read every loaded file again and the hot reload
    made the level again; `profile dump` wrote its traces beside the log;
    `log level sandbox warn` silenced the game's records; Tab on an empty
    line listed the commands one a line; Up recalled the lines run; the
    backtick, with the inspector's filter holding `pl`, hid and showed the
    console with no backtick in the filter, the console's line taking the
    keyboard; `quit` ended the game, its log saying so. It found the log
    left scrolled up after a line ran, its output out of view: a line run
    now brings the log to its newest, checked again in a second run. Not
    explained: in the first run, a frame of 1.3 s as the console first
    opened, and twice a typed line or a turn of the wheel handled only
    when the next sent event came; neither came back in a second and a
    third run (F1 first, then the console, and the console first; five
    timed lines each handled in 0.4 s, the time the typing takes), and the
    platform's pump drains Xlib's queue every frame (`XPending`), so the
    input method or the server holding synthetic events is the likelier
    cause.

- [x] **M7.12 — debug draw toggles and time control**
  - Note (from M4.3): `CollisionWorld` gives each collider (`len`,
    `collider`, `position`) and the grid. The spatial hash's cells are
    private: add a read-only visitor for the F4 overlay.
  - Note (from M4.5): `RenderFrame.time`, which animated tiles show, is the
    `FixedClock`'s ticks and `alpha` (`simulated_time` in
    `crates/engine/src/app.rs`). Pausing or scaling the clock pauses or
    scales the tiles; a pause that stops the ticks some other way does not.
  - Note (from M4.6): sprite clips follow `RenderFrame.time` too
    (ADR-0024): a frame of zero length holds every clip, and a step of the
    clock steps them. Such a frame sends `AnimationFinished` only for a
    `Once` animator started at or past its end.
  - Note (from M4.7): a step must go through `App::update`, which takes the
    replay's next tick (`App::play_replay`); a run of `run_fixed` alone
    would skip it.
  - Depends: M7.4, M7.6, M4.3
  - Note (from M7.7, ADR-0059): the profiler's "Paused" holds its frames,
    not the game; the frames of a paused game are still pushed, their
    ticks 0.
  - Note (from M7.6, ADR-0058): debug windows run after `Extract`, so a
    tool's window can still push to the frame's sprites and texts before
    it is drawn; F4 to F7 reach it as keys while no debug field has the
    keyboard.
  - Note (from M7.10, ADR-0062): the inspector's outline (`outline` in
    `crates/engine/src/debug_ui.rs`) is four sprites of the debug UI's
    white texel in layer 255 at `SortMode::Fixed(u32::MAX)`, pushed after
    the windows: F4's overlays can draw the same way.
  - Note (from M7.11, ADR-0063): the time scale is built: `DebugTools`'s
    `time_scale` (1 at start), which `DebugTools::scaled` multiplies each
    frame's length by before `FixedClock::begin_frame`, in
    `App::update`; the console's `timescale` sets it, 0.25 to 4
    (`TIME_SCALES` in `crates/engine/src/debug_ui.rs`). F7 can step it in
    that range; pause and step need more than a scale, as 0 is refused.
  - Do: the F4 overlays and the F5–F7 time controls.
  - Accept: manual check on the sandbox.
  - Verify: `cargo dev` (manual); `cargo xtask release-no-dev`
  - Built on 2026-11-14 (ADR-0064; the user chose the overlays as sprites
    in the facade, F4 as a window of checkboxes, the camera's cross and
    view with the nav grid and paths left to M9.5, and a corner label; the
    rest Proposed):
    - nadir-collision: `CollisionWorld::hash_cells`, each cell that holds
      colliders as the last rebuild left it, its rect and count.
    - nadir_engine, with `dev` (`debug_ui/draw.rs`, `debug_ui/time.rs`):
      F4's window, `nadir::debug_draw`, at (952, 8) to (1092, 128), a
      checkbox for each overlay (colliders, triggers, the tile grid, the
      spatial hash, tile chunks, the camera), the ticked ones drawn while
      it is open as sprites of the white texel a virtual pixel wide, on
      whole pixels, culled to the view, children's colliders at their
      roots'; F5 pause, F6 step a tick, F7 and Shift+F7 the scale through
      0.25 to 4, taken before the clock and given to it as
      `DebugTools::game_time`; a label at the top-right, under the
      windows, while the time is not real.
  - Tests: `cargo test -p nadir_engine --features dev` (184, 11 new: the
    overlays' rects and colors, a click on a box, collapsed and closed; a
    box off the pixel grid as a closed ring, a thin one as a fill; a
    child's collider at its root's drawn place over fractional frames; F5,
    F6 (repeats too) and F7, Shift+F7 and the label, under a window; a step
    taking a replay's next tick; a steady frame of every overlay and the
    label with no allocation; and in `time.rs` a tick's length, the keys,
    the scales' wrap, the scale's note, the label's text) and without
    `dev` (123); `cargo test -p nadir-collision` (39 in its lib,
    2 new: the hash's cells and `hash_cells`' rects). `cargo xtask ci`
    passed, `release-no-dev` with it, with Mesa forced and
    `NADIR_EXPECT_GL_RENDERER=llvmpipe`. Mutants caught: the outline's
    snap and the child's root, each undone, fail their tests.
  - Review: a workflow of four reviewers and a skeptic for each finding, on
    2026-11-14, upheld 9 of 14 findings, all minor, all fixed (ADR-0064's
    consequences list them); 5 were refuted (input latched after a pause,
    a name not toggling its box, the tests of claims the hand check made,
    rects of cells past 2^24, and a log's wording, fixed anyway).
  - Linux check of `cargo dev`, on 2026-11-14, in this XWayland session,
    driven by `XSendEvent` from a script, the window captured, the config
    and data folders in a scratch folder, `NADIR_ALSA_DEVICE=null`, Mesa
    forced: F4 showed the window, its names in their colors; the colliders
    outlined the trees', the player's and the rocks' feet, a virtual pixel
    wide, the wall's solid cells tinted; ticking the spatial hash, the
    chunks and the camera drew the hash's 64-unit cells with their counts
    (a rock across a cell edge in two), the camera's cross at the player
    and its view around the image, and, after `tp 520 200`, the edge of
    the layer's first two chunks at x 512; collapsed, it drew on, and
    closed, nothing. F5 froze the pond's animated tiles (two captures
    0.7 s apart the same, which differed running) and the ticks (0 Hz, 60
    frames a second), the label saying `paused`; three F6s ran 3 ticks
    (5075 to 5078); F7 made it `paused, x2`, and F5 `time x2` at 120 Hz;
    Shift+F7 twice made it `time x0.5` at 30 Hz, and F7 took the label
    away at 1. After the review's fixes, a second run showed the player's
    box closed on its feet as it walked, and the label. The log held no
    warning but llvmpipe's first timer (ADR-0060).

**Exit criteria (M7):** all tools work on all three OSes, and
`release-no-dev` passes.

---

## M8 — Gamepads

- [x] **M8.1 — Linux: evdev + inotify hotplug**
  - Note: checked by hand with a real pad on 2026-11-21, on Linux (x86_64,
    COSMIC with XWayland), while `cargo run -p nadir-platform --example
    events` ran. The pad was a PDP Rematch wired Xbox controller
    (0e6f:0303, USB), on `xpad`, which names it "Generic X-Box pad"; its
    face buttons were read by label, as for every vendor but Sony and
    Nintendo (ADR-0065).
    - Each button came as the `GamepadButton` of its name, pressed then
      released: A, B, X and Y, both bumpers, the d-pad's four directions,
      Back, Start, Guide, and both stick clicks.
    - Both triggers went from 0 to 1 and back to 0. Both sticks were
      negative up and left. The left stick stopped short of its ends, at
      -0.97 up and -0.99 left; the right reached -1 both ways (M8.4's
      note).
    - Nothing came from the pad at rest, in the 46 s before the first
      press.
    - Unplugged while A was held (and B, pressed as the cable came out), it
      let both go and set its sticks back to 0, then sent
      `GamepadDisconnected`. Plugged in again 2.8 s later, without a
      restart, it came back as gamepad 2, at rest, then A, still held, as
      an event.
    - `cargo test -p nadir-platform`: 167 passed, 0 failed, 2 ignored.
  - Note: written and checked on Linux (x86_64, COSMIC with XWayland) on
    2026-11-14 (ADR-0065, accepted the same day):
    - nadir-core: `GamepadButton` (15, by place, Xbox names) and
      `GamepadAxis` (6).
    - nadir-sys: the evdev structs, codes and requests, and `ioctl`,
      `inotify_init1`, `inotify_add_watch`, `inotify_event`, `timeval`,
      the flags, `ENODEV` and `_IOC_*`, each value and layout compared with
      the headers through gcc 13.3 static assertions on x86_64. The layout
      assertions also compiled for aarch64 Linux (`cargo clippy --target
      aarch64-unknown-linux-gnu`); not run there.
    - nadir-platform: `GamepadId`, `GamepadState`, the four events,
      `poll_gamepads` and `gamepad_state`, `linux/evdev.rs`; a stand-in
      that reports no pads on Windows and macOS, which compiled and passed
      clippy for both architectures of each, not run there.
  - Note: with no pad at hand, virtual pads made through `/dev/uinput` (a
    C program in the session's scratch folder) stood in, the events
    example running: a pad there before it started was reported first,
    with its held B and its stick; one plugged in 2 s later was seen
    without a restart, its 0x133 read as X (vendor 045e, by label), its
    hat, trigger and stick right, and unplugged while holding Y it let Y
    go before `GamepadDisconnected`; a Sony one (054c) on the same node
    got a new id, its 0x133 read as Y and 0x134 as X, its stick of 0 to
    255 up at -1. 3000 reports at once overflowed the kernel's buffer:
    `SYN_DROPPED` came, the state was read again, and the pad ended with
    A held and its stick at 12345 / 32767. udev gave each virtual pad's
    node to the user (`uaccess`), as it does a real pad's. The permission
    hint was not seen: it needs a gamepad whose node the user cannot
    open.
  - Note: a review the same day (ADR-0065) found a resync after
    `SYN_DROPPED` that applied the rest of its read over the state, which
    `EVIOCGKEY` had made stale: on a virtual pad, 130 overflows each with A
    tapped inside left A held at 25 markers; after the fix, which drops what
    was read and drains the device first, at none (in both runs nearly
    every overflow lost most of its records, so the trials did overflow).
    It found an Xbox pad over Bluetooth's right stick (`ABS_Z`/`ABS_RZ`) read
    as its triggers: now read by what the pad has, and a virtual pad of that
    layout (045e:0b13, Bluetooth, 0 to 65535, `ABS_BRAKE`/`ABS_GAS` 0 to
    1023) gave its right stick, both triggers and no trigger at rest above 0.
    And it found a stick of two values that never reached 1: its property
    test, which failed with `NADIR_SEED` 81, 694 and 1271, passes with them.
  - Note: the facade did not call `poll_gamepads` yet, and `nadir-input`
    ignored the pads' events: both were M8.4's, done on 2026-11-21.
  - Depends: M3.1, M1.2
  - Do: the evdev declarations (`/add-ffi-binding`); device detection via
    `EVIOCGBIT`; axis ranges via `EVIOCGABS`; non-blocking reads; `inotify`
    on `/dev/input` (`IN_CREATE` + `IN_ATTRIB`); `Gamepad*` events.
  - Accept: unit tests for the code → button/axis mapping and axis
    normalization; manual: an Xbox pad works, and hotplug works without
    restart.
  - Verify: `cargo test -p nadir-platform`;
    `cargo run -p nadir-platform --example events` (manual)

- [x] **M8.2 — Windows: XInput with throttled probing**
  - Note (2026-12-04, written and checked on Windows 11 Pro 10.0.26200):
    built as `docs/03-platforms.md` says, with the choices of ADR-0094,
    which the user accepted on 2026-12-04: XInput loaded from the
    system's folder alone, each pad read every poll, an empty slot read
    again a second after it was last read and one a poll after the first,
    any read error taken as an unplug, and no Guide button.
    - nadir-sys: `windows/xinput.rs` (the state, the button bits, the
      errors and the `XInput` table, whose `XInputGetState` is safe, as
      ADR-0090 asks of a new table), and `LoadLibraryExW` with
      `LOAD_LIBRARY_SEARCH_SYSTEM32` in `kernel32`; `dynlib!` now builds
      on Windows too. A C program compared every layout and value with
      the Windows SDK 10.0.26100.0: 30 checks, none failed.
    - nadir-platform: `windows/xinput.rs` replaces `no_gamepads.rs` on
      Windows; macOS keeps the stand-in until M8.3.
    - Of 16 bugs planted by hand in the reader, 15 failed the tests at
      first. The one that passed them logged "no gamepad ids are left"
      at every poll; a test that counts that warning makes all 16 fail
      them.
    - Tests: 8 unit tests against a fake XInput and a fake clock, and one
      on the system's XInput, which reads each slot or says it is empty,
      and refuses a fifth. Two tests in nadir-sys, that both XInput DLLs
      have the table, and that a DLL is not loaded from outside the
      system's folder, were not run: this machine's Application Control
      policy blocked nadir-sys's test program (os error 4551).
  - Note (2026-12-04): the user ran `cargo run -p nadir-platform
    --example events` with a pad on this machine: it connected as
    "XInput controller 1", of the Xbox family, and nothing came from it
    at rest; every button came out in the terminal; both triggers and
    both sticks worked, the sticks negative up and left; and the pad,
    unplugged and plugged in again while in use, connected again. The
    window stays black, as the example draws nothing.
  - Note (2026-12-04, from CI's run 47438598849, of commit `ef9697b`):
    nadir-sys's two tests above,
    `both_xinputs_have_the_table_and_read_every_slot_or_say_it_is_empty`
    and `a_dll_that_is_not_in_the_system_s_folder_does_not_load_from_it`,
    passed on `windows-latest`, as the session read in the job's log.
  - Note (from M8.5, ADR-0074): a backend makes each pad's state with
    `GamepadState::new(name, family)`. XInput reads Xbox pads, and pads
    that act as one, so its pads are of the `Xbox` family.
  - Depends: M3.1, M1.5
  - Do: `dynlib!` for `xinput1_4.dll` (fallback `xinput9_1_0.dll`); poll
    connected slots every frame and disconnected slots at most once per
    second; diff the states into events.
  - Accept: unit tests for state diffing; manual as M8.1.
  - Verify: on Windows: `cargo test -p nadir-platform`; the events
    example (manual)

- [ ] **M8.3 — macOS: GameController.framework**
  - Note (from M8.5, ADR-0074): a backend makes each pad's state with
    `GamepadState::new(name, family)`. Take the family from what
    GameController says the pad is, or from its vendor id with
    `GamepadFamily::from_vendor`; a DualSense is `PlayStation`.
  - Depends: M3.1, M1.6
  - Do: connect/disconnect notifications; per-frame `extendedGamepad`
    sampling; diff into events.
  - Accept: manual as M8.1, plus DualSense.
  - Verify: on macOS: `cargo test -p nadir-platform`; the events example
    (manual)

- [x] **M8.4 — input: pad bindings, deadzones, active device, prompt data**
  - Note: built and checked on Linux (x86_64, COSMIC with XWayland) on
    2026-11-21 (ADR-0073). The user chose that day to move the prompt
    table to a new task, M8.5, with the pad families it needs, and the
    design shown with that choice:
    - nadir-input: `Binding::PadButton`, `PadAxis` and `PadStick`, with
      `Stick` and `AxisSign`; `Deadzones` (a stick's radial, 0.2 to 0.95;
      a trigger's, 0.1; a half of an axis as a button pressing at 0.5 and
      letting go below 0.4) and `Input::set_deadzones`; `Device` and
      `Input::active_device`; `BindErrorKind::NoNegativeHalf` and
      `InputError::Deadzones`. Every connected pad drives the bindings as
      one. The pads' buttons, halves of axes and sticks are codes in the
      change log, so taps, text mode and the bound on changes work for
      them as for keys. While the window lacks the focus, the pads are
      held back from every action, and what they hold when it comes back
      stays hidden until let go.
    - The facade calls `poll_gamepads` after `pump_events`, once a frame;
      the prelude has `GamepadButton`, `GamepadAxis`, `Stick` and
      `AxisSign`. The sandbox walks with the left stick too.
    - Replays stay at version 1: analog values reach them only through
      `Axis1` and `Axis2`. The determinism test's fixtures did not change.
    - Tests: the spec's deadzone property test (2000 cases); 10 unit tests
      of pads in `input.rs`, the active device's switching among them, 2 in
      `binding.rs`, 4 more in `pad.rs` and 1 in `state.rs`; the property
      tests of latching and replays now bind pads and send their events,
      focus changes and disconnections; and 2 in the facade, a stick moving
      as the keys do and the loop polling the pads.
    - By hand, with M8.1's wired Xbox pad: the sandbox recorded with
      `--record` while the pad walked it, 10,396 ticks, 742 of them moving
      at less than full length (as little as 0.013), and none moving with
      the stick at rest; replayed with `--headless`, the recording reached
      the same world hash, c06094982e583452.
  - Note (from M8.1, ADR-0065):
    - The facade's loop must call `Platform::poll_gamepads` beside
      `pump_events` (`docs/01-architecture.md`), or no pad is heard.
    - A pad's events add up to its state: it connects at rest, what is held
      then follows as events, and it goes back to rest by events before
      `GamepadDisconnected`. `GamepadId::from_raw` makes ids for tests.
    - A real stick may stop short of its ends: the wired Xbox pad M8.1
      was checked with reached -0.97 up and -0.99 left on its left stick.
      The radial deadzone needs an outer edge as well as an inner one, or
      such a stick never moves a character at full speed.
    - Pads are read whether or not the window has the focus. SDL holds them
      at rest in the background by default: decide here, beside
      `Focused(false)`'s releases.
  - Note (from M4.7): a pad's analog values go into replays as the keys'
    do. If the recorder moves to a version 2, bless the determinism test's
    fixtures again: its live run compares its recording with `replay.nrpl`
    byte for byte. To keep a version 1 fixture instead, check the live
    run's recording by playing it back, and keep `InputPlayer` reading
    version 1. A handover from a replay to live input loses edges
    (ADR-0025): latching from a given state would keep them.
  - Depends: M8.1
  - Note (from M3.1):
    - `Binding` is not `#[non_exhaustive]`: adding the pad variants breaks
      the workspace's matches, which is the point.
    - A replay of version 1 derives a button's value from held. An analog
      button value needs format version 2 and a reader for version 1, or
      the analog half-axis goes through an `Axis1` instead.
    - Directions are already shortened to length 1 after rounding.
      `Axis1` values need rounding and clamping to 0..1: M3.1 had no
      analog input, so it has no function for that.
    - The spec's deadzone property test is this task's.
  - Do: `PadButton`/`PadAxis`/`PadStick` bindings; radial and trigger
    deadzones; active-device tracking; prompt-glyph data table (per device
    family) in `assets/data/` (moved to M8.5, ADR-0073).
  - Accept: deadzone property tests; active-device switching tests.
  - Verify: `cargo test -p nadir-input`

- [x] **M8.5 — platform and facade: pad families and button prompts**
  - Note: built and checked on Linux (x86_64, COSMIC with XWayland) on
    2026-11-22 (ADR-0074). The user chose that day to read the face buttons
    by place for the PlayStation and Nintendo families however told
    (amending ADR-0065), to skip Steam's virtual pad as SDL does, and to
    label the triggers and the sticks as well as the buttons:
    - nadir-platform: `GamepadFamily` (Xbox, PlayStation, Nintendo, Other)
      and `GamepadState::family`. On Linux, the family is the driver's, from
      sysfs (`xpad`, `microsoft`, `playstation`, `sony`, `nintendo`), and
      else the vendor id's; the face buttons by place for the PlayStation
      and Nintendo families; `SDL_GAMECONTROLLER_IGNORE_DEVICES`,
      `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT` (each also as `@` and a
      file's path) and `SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD`,
      read once as SDL reads them. The events example prints a pad's
      family.
    - The facade: the resource `Gamepads`, which the loop keeps after each
      poll; the asset `ButtonPrompts`, read from `data/input/prompts.kbj`,
      whose table must label every family's 15 buttons, 2 triggers and 2
      sticks. `nadir-codec` is now a regular dependency of the facade (the
      dependency matrix allows it), not one for `dev` and tests alone.
    - `assets/data/input/prompts.jsonc`, the sandbox's table, which `cargo
      xtask cook` writes (1230 bytes) and packs. The sandbox shows no
      prompts yet (M9.2's menus).
    - Tests: in nadir-platform, 2 in `gamepad.rs` and 7 in
      `linux/evdev.rs`: the family from drivers and vendor ids, the face
      buttons by family, the driver from a sysfs tree in a scratch folder,
      Steam's lists read by hand, by a property test of 500 lists written
      with any separators and from a file, and decided as SDL decides, and
      SDL's true and false. In the facade, 5 in `gamepads.rs` (the sandbox's
      table labels every button, trigger and stick of every family; a table
      that lacks one, or has a name it does not know, is refused, naming the
      place; the cooked table loads through the asset server; the resource
      follows connections) and 1 in `app.rs` (the loop keeps each pad's
      family).
    - By hand, with M8.1's wired pad, while the events example ran: it
      connected as "Generic X-Box pad" (0e6f:0303, PDP's), driver `xpad`,
      of the Xbox family, read by label; by its vendor id alone it would
      have been `Other`. Listed in `SDL_GAMECONTROLLER_IGNORE_DEVICES`,
      directly or in a file named with `@`, or left out of a non-empty
      `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT`, it was skipped; listed in
      both, it was read.
    - Not checked with a real pad: the PlayStation and Nintendo families
      (the M8 exit criteria's DualSense and Switch Pro), a Hori pad on
      `hid-nintendo`, and a game started by Steam.
  - Note (from M8.4, ADR-0073): split off M8.4 at the user's choice on
    2026-11-21, with M8.4's prompt table.
    - `A` is the bottom face button on every pad. The prompt table maps
      places to each family's labels, but the platform gives only the pad's
      name (`GamepadState::name`) yet: a family, or the vendor and product
      ids it comes from on Linux, needs adding to `GamepadState`.
    - Under Steam Input, a PlayStation or Switch pad comes twice: its own
      node and Steam's virtual Xbox pad. Steam lists the ids to skip, as
      `0xVVVV/0xPPPP` pairs, in `SDL_GAMECONTROLLER_IGNORE_DEVICES` (and
      `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT`), which SDL games read:
      the platform's Linux backend should skip them, before a game ships on
      Steam.
    - `Input::active_device` gives the pad last used as a `GamepadId`: the
      facade can keep each pad's family as it connects, from the
      platform's `gamepad_state`.
  - Depends: M8.4
  - Do: a pad's family (Xbox, PlayStation, Nintendo, other) in
    `GamepadState`, from its vendor id and, on Linux, its driver; the
    facade keeps each connected pad's family for the game; a prompt table
    per family in `assets/data/`, cooked and loaded; on Linux, skip the
    pads Steam lists.
  - Accept: unit tests for the family from vendor ids and drivers and for
    reading Steam's list; the table gives each family's label for every
    `GamepadButton`; manual: the wired Xbox pad is of the Xbox family.
  - Verify: `cargo test -p nadir-platform -p nadir_engine`

**Exit criteria (M8):**

- An Xbox pad works on all three OSes.
  - Note (from M8.1): checked on Linux with a wired Xbox pad on `xpad`
    on 2026-11-21. Windows and macOS are M8.2's and M8.3's.
- DualSense and Switch Pro work on Linux and macOS.
  - ⏳ needs hardware: a DualSense and a Switch Pro Controller on Linux,
    checked as M8.1's Xbox pad was, while `cargo run -p nadir-platform
    --example events` runs: their face buttons by place (✕ and Nintendo
    B are `A`), the Switch's ZL and ZR as triggers of 0 or 1, and their
    families, which the example prints: `PlayStation` and `Nintendo`
    (M8.5). Before
    M8.1, virtual pads with Sony's layout stood in on Linux.
- Hotplug works without restart.
  - Note (from M8.1): on Linux, checked with the Xbox pad unplugged and
    plugged in again.

---

## M9 — Vertical slice

- [x] **M9.1 — game states and level transitions**
  - Note: built and checked on Linux (x86_64) on 2026-11-18 (ADR-0067,
    accepted that day):
    - nadir-scene: `LevelId`, `GameState`, `StateKind` (run conditions by
      kind), `StateMachine`, `Transition` and `StateSystems`, whose `apply`
      makes one queued transition between ticks: the old kind's exit
      systems, then the new kind's enter systems, each group's commands
      after it. nadir-ecs: `run_system`, so that they are named in borrow
      panics.
    - The facade: a `StateMachine` in `Boot` in every `App`;
      `add_fixed_system_in`, `add_frame_system_in`, `on_enter`, `on_exit`;
      transitions as a frame starts, after each tick and after the frame
      stages. `Loading(level)` runs no tick and draws no world, loads the
      level the frame after its screen shows (unloading the last level's
      `Scope::Level`), waits for the asset server where frames are drawn,
      then goes to `InGame`; a level that fails, or without `dev` a texture
      of it, ends `App::run` with the new `Error::Level` after the dialog
      (`Error` is `#[non_exhaustive]` and no longer `Eq`). `Paused` runs the
      ticks but not `nadir::movement`, `parent_offsets` or `triggers`, and
      holds `RenderFrame::time`.
    - Tests: 7 in `crates/scene/tests/states.rs` (enter and exit order, no
      transition mid-tick, the last queued wins); 7 in the facade's
      `states.rs`, 2 of them drawn offscreen on llvmpipe (the loading waits
      a frame for its textures; a missing one is `Error::Level` without
      `dev`, its placeholder with it). The determinism test's hashes did not
      change. The sandbox's schedule test now lists the engine's systems as
      conditional; the sandbox is otherwise unchanged (M9.2's note).
    - A run of `cargo xtask ci` failed once in nadir-platform's
      `the_file_device_gets_every_sample_in_order` (`latency()` was `None`):
      the `file:` device had taken over `OPEN_WAIT` (2 s) to open, which
      `start` allows, and the test asked for the latency at once. It did not
      fail again in 20 runs of the test binary, nor in 24 with four at once,
      and what slowed the open was not found. The test now asks for the
      latency once the device has played, and, where the stream had none at
      once, that `start` waited its whole `open_wait`: with a zero wait the
      old check failed as CI's did, and the new ones passed five times; a
      `start` that waits for nothing fails them.
  - Note (from M4.7): a level transition must finish at a tick the
    simulation decides, the same with or without a window, or a replay
    recorded in the window drifts (ADR-0025).
  - Note (from M5.3): a load finishes at a frame nobody knows ahead, and a
    headless run finishes none. `AssetServer::finish_all_loads` waits for
    every load, but needs the device in its context, which the facade has
    and tick systems do not (ADR-0030).
  - Note (from M5.13, ADR-0041): in a build without `dev`, a pack that does
    not open fails every load with the error that opening it gave, which
    `App::new` logs before `App::run` opens the log file: the loading
    state's dialog for a failed load should say it.
  - Note (2027-01-01, from M18.3, ADR-0143, the user's choice): `App::update`
    makes a transition that an enter or exit system queues before the next tick.
    Until now it waited for the end of the frame or of the next tick, whichever
    came first, so a replay could meet it a tick sooner or later. A state that
    its own enter system leaves no longer gets a tick or a frame.
  - Depends: M5.10
  - Do: the `GameState` machine with on-enter/on-exit and run conditions;
    a loading screen; level transitions that unload the previous level's
    asset scope.
  - Accept: the state tests in the scene spec pass; no transition happens
    mid-tick.
  - Verify: `cargo test -p nadir-scene -p nadir_engine`

- [x] **M9.2 — menu kit and game UI**
  - Note: built and checked on Linux (x86_64) on 2026-11-23 (ADR-0076,
    accepted that day; the user chose one task across nadir-input, the
    facade and the sandbox, the rebinding on `Input` as `begin_rebind`,
    the menus reading the game's own actions in tick systems, and a
    Display page of fullscreen and vsync):
    - nadir-input: `Input::begin_rebind(kind)`, `rebound`,
      `cancel_rebind`, `is_rebinding` and `Rebound`: the next press of any
      device, a key, mouse button, pad button, or half of a stick or
      trigger past the press point, as a binding of the action's kind (a
      stick for an `Axis2`); Escape cancels; the modifiers, a captured
      press and the pads in the background are passed over. 12 tests.
    - The facade: `nadir::menu`, an immediate-mode kit read in tick systems
      and drawn in frame systems (`Menu`, `MenuPage`, `MenuInput`,
      `MenuActions`, `Press`, `MenuStyle`, `MenuColors`; titles, text,
      buttons, binding rows, toggles and sliders in a column; up and down
      repeat after 24 ticks, then every 6; the pointer focuses what it
      moves onto, a click activates, a drag sets a slider); `WindowSize` in
      every build, `VirtualResolution`, `DisplaySettings`, which `App::run`
      applies after the frame (a vsync the driver refuses is put back), and
      `Quit`. 20 kit tests (focus navigation, repeat, widgets, the mouse,
      layout, drawing, the input read from the world) and a loop test.
    - The sandbox: a pixel font with the prompts' ✕ ○ □ △ − and a white
      image (`assets/fonts/`, from `make_font.py`); nine actions in place of
      one, so recordings from before are refused; the field on
      `Boot` → `MainMenu` → `Loading("field")` → `InGame` ⇄ `Paused`, its
      person, music, pond and enemies spawned as the game enters from the
      loading and despawned at the main menu; main, pause, settings,
      display, audio and controls pages, each with a Back button and a
      line naming choose and back for the device last used; a Pause button
      for the mouse while it moves. Recordings, replays and captures start
      in the loading (the capture runs it before its 600 frames, all play);
      the stress scenes in the game. 11 tests of the menus played with the
      keys, a pad and the mouse alone (one, under `dev`, that a steady menu
      frame allocates nothing), and 6 of the controls' rows and swaps; the
      replay and schedule tests follow the nine actions.
    - In the window (`cargo run -p sandbox`, Mesa's llvmpipe, XWayland):
      every page with synthetic X keys alone; with synthetic mouse moves
      and clicks alone (Play, the Pause button, the pause menu, the
      settings, Main menu, Quit, which ended the game); and with a virtual
      Xbox pad from uinput alone (Settings, Controls, a rebinding of the
      pad's pause, Play, the pause, Main menu, Quit). Fullscreen entered
      and left at 1920 × 1080. Vsync off was refused, as llvmpipe offers a
      swap interval of 1 alone, and the toggle went back on.
  - Checked by hand on 2026-11-23: the user reported that every menu
    works with their own gamepad alone and with their own mouse alone, as
    the acceptance asks.
  - Depends: M7.2, M7.3, M8.4, M8.5
  - Note (from M8.5, ADR-0074):
    - A prompt for a pad is `ButtonPrompts::button` (or `trigger`, or
      `stick`) of the family that `Gamepads::family` gives for the pad in
      `Input::active_device`. The sandbox loads no table yet: load
      `ButtonPrompts::PATH` with the menus.
    - The sandbox's table labels PlayStation's face buttons ✕, ○, □ and △,
      and Nintendo's middle buttons − and +: the menus' font needs those
      glyphs, or the table other labels.
  - Note (from M9.1, ADR-0067):
    - The sandbox still loads its field at setup (`App::load_level`): move
      it onto `Boot` → `MainMenu` → `Loading("field")` → `InGame` ⇄
      `Paused` here, as the user chose on 2026-11-18. Its captures and
      replays then start with a loading frame or two.
    - A pause menu reads its input in tick systems of `StateKind::Paused`:
      the ticks come while paused. A loading screen is a frame system of
      `StateKind::Loading`, on the clear color, which it sets; its
      frames' `dt` is real, and `RenderFrame::time` stands still.
    - A transition queued by a frame system (a menu clicked) is made at a
      frame boundary, which a replay does not reproduce: queue those that
      replays must hold from tick systems.
    - A system for two kinds of state (a HUD in `InGame` and `Paused`) is
      added once for each. The console's `schedule` lists no enter or exit
      system yet.
  - Note (from M7.2): text is drawn in the world pass only until M7.3, the
    UI pass (ADR-0054); `Font` and `TextDraw` are reached as
    `nadir::render::*`, not from `nadir::prelude`.
  - Note (from M7.3, ADR-0055): menus go into `RenderFrame::ui`, a
    `UiList`, in pixel UI (`UiScale::Pixel(n)`, the default) or at the
    settings' free scale (`UiScale::Free`), and are drawn in the order
    pushed. `UiSpace::new` maps `Input::pointer` to UI units with no GPU,
    given the window's size, which the facade does not publish yet.
    `UiList`, `UiView`, `UiScale` and `UiSpace` are `nadir::render::*`.
  - Note (from M7.6, ADR-0058): `WindowSize`, the window's size, is a
    resource of `dev` only: menus need it in every build. With `dev`, the
    debug UI sets `Input::set_capture` while it has the pointer or the
    keyboard, replacing a game's own, and lets go after: a game UI that
    captures must combine the two.
  - Note (from M3.1): `ActionMap::conflict` returns the first other slot
    whose binding shares a key or button. A swap is an `unbind` and a
    `bind`. `begin_capture` is this task's.
  - Do: in the facade, focusable buttons, sliders and toggles with
    keyboard, mouse and gamepad navigation; the main menu, pause menu and
    settings (display, audio, controls with rebinding).
  - Accept: focus-navigation unit tests; manual: every menu is fully usable
    with gamepad only and with mouse only.
  - Verify: `cargo test -p nadir_engine`; `cargo dev` (manual)

- [x] **M9.3 — settings file**
  - Note: built and checked on Linux (x86_64) on 2026-11-23 (ADR-0077,
    accepted that day; the user chose one task across nadir-core,
    nadir-codec, the facade, xtask and the sandbox; the UI scale, the
    deadzones, the log's levels and a language beside what the menus
    change; bindings as objects; and saving from the engine's comparison
    of its resources):
    - nadir-core: `name` and `from_name` on `Key`, `MouseButton`,
      `GamepadButton` and `GamepadAxis`, the variants' names,
      case-sensitive. 2 tests.
    - nadir-codec: `settings::read` over the game's defaults, each setting
      falling back alone with a `Warning`, the members it does not know
      kept in the source, a log target that is not a module path left out;
      refused whole over 1 MiB, not JSONC, not an object, with no version,
      or of a newer one. `settings::write` over the file's tree, every
      unknown member where it was, the settings alone if keeping them would
      pass 1 MiB. 20 unit tests, and 4 of the hand-written vectors in
      `crates/codec/tests/settings/`, one the writer's exact text.
    - xtask: the `settings` fuzz target, its seeds in
      `fuzz/corpus/settings/`, asserting every setting in its range and the
      text written read back as the same settings and written again the
      same. `cargo xtask fuzz-smoke --target settings --secs 120`: 18,760,640
      inputs, about 156,000 a second, no finding.
    - The facade: `App::run` reads `settings.jsonc` from the config folder
      before the window opens, and applies it to `Config`,
      `DisplaySettings`, `Volumes` (now a resource, which the buses follow
      over 50 ms after the frame), `UiSettings` (new: the UI scale, which
      the debug UI takes, and the language), `Input`'s deadzones, the log
      and the game's `ActionMap`; then writes it after each frame that
      changes one, and after the one that quits, through a temporary file.
      A binding its action's kind refuses and deadzones out of order keep
      their defaults; a file that cannot be read is kept as
      `settings.jsonc.bad` at the first write; a newer game's is never
      written over; a failed write is warned of once. 12 tests of the rules
      (13 with `dev`, one that a frame without a change allocates nothing),
      one of the loop's writes, one of a bus following `Volumes`, and one
      of the debug UI taking the player's scale.
    - The sandbox: its audio page sets `Volumes`, and the menus save
      nothing themselves.
    - In the window (`cargo run -p sandbox`, Mesa's llvmpipe, XWayland,
      the XDG folders pointed at a scratch folder): a hand-edited file read
      with three warnings (a volume of 250, an unknown member, a key for
      `move`); the music turned down on the audio page with synthetic X
      keys, written at once, keeping the unknown member and the edited
      pause binding; the next run warned of the unknown member alone.
    - Not run on Windows or macOS: there the folder comes from
      `user_dirs` (M1.4), and the reads, writes and rename are `std::fs`.
      M9's exit criteria check that settings persist on each OS.
  - Note (2026-12-28): a thread now writes the file while `App::run` runs, as
    it does the saves, so that a busy disk can't freeze a game whose settings
    change (ADR-0141).
  - Note (from M6.8, ADR-0048): the bus volumes, which M6.8 puts in the
    facade's `Config`, come from the settings file here.
  - Note (from M4.2): apply settings field by field (`fields()` and
    `field_mut()`), so that an invalid value can fall back alone. Keep the
    source `Value` to preserve unknown keys: `apply_value` warns about them
    and leaves them out.
  - Depends: M9.2
  - Note (from M7.3, ADR-0055): the UI scale setting is a
    `UiScale::Free(s)` in physical output pixels, held to 1/8 to 64; a
    default from the window's scale factor (`Platform::scale_factor`) keeps
    the UI its size on a display that doubles its pixels.
  - Note (from M7.6, ADR-0058): until then the debug UI's free scale is
    the window's scale factor rounded to a whole number
    (`debug_ui.rs`, `whole_scale`), for its pixel font; the setting
    replaces it.
  - Note (from M3.1): bindings are saved by action name
    (`ActionSet::from_name`). `Key` and `MouseButton` have no names to
    read back yet, beyond their `Debug` text.
  - Note (from M9.2, ADR-0076): the sandbox's settings menus change, for
    the session alone, the facade's `DisplaySettings` (fullscreen, vsync),
    the buses' volumes (`Menus::volumes`, sent with
    `Audio::set_bus_volume`), and the bindings in its `ActionMap<Act>`
    (rows of `controls.rs`, a composite's keys rebound one at a time). Load
    them as the game starts, and save them as the menus change them.
  - Do: `settings.jsonc` load, validate and save; unknown keys preserved;
    invalid values fall back to defaults with a warning; fuzz target.
  - Accept: a test for each fallback rule; the fuzz target is registered.
  - Verify: `cargo test -p nadir_engine`;
    `cargo xtask fuzz-smoke --target settings --secs 120`

- [x] **M9.4 — saves**
  - Note: built and checked on Linux (x86_64) on 2026-11-18 (ADR-0068,
    accepted that day; the user chose its scope, scene-level saves with the
    facade left to M9.8, and spawns that record their prefab):
    - nadir-codec `ksav`: the file, a 24-byte header, the game's version
      and the KBJ payload, with a CRC-32 over every byte after it
      (`header`, `parse`, `encode`), and version 1's payload, `read` into
      a `SaveData` of `next_id`, `globals` and `entities`;
      `CodecError::Ksav`, `KsavEncode` and `KsavData`.
    - nadir-scene `save`: `SaveId` (moved from the facade, which
      re-exports it as `nadir::SaveId`), `SaveIds`, `SaveIdMap`,
      `SpawnedFrom` (which `spawn` and `spawn_level` give), `Entity`
      reflected as its id through `ReflectContext::with_save_ids`;
      `TypeRegistry::register_saved_component` and
      `register_saved_resource`; `capture`, `restore` (every value made
      before anything changes), `write_file` (read back first, then
      `.tmp`, `sync_all`, `.bak`, rename), `read_file` (the backup when
      the file fails), `migrate` and `MIGRATIONS` (none yet), and
      `PrefabLibrary::load_save`.
    - Tests: 10 in `crates/scene/tests/saves.rs` (the round trip through a
      file into another world; the backup when the file is damaged, cut,
      empty or missing, and neither readable; the version 1 fixture,
      `tests/saves/v1.ksav` from its own script, loaded, and written byte
      for byte by today's writer; the migrations' order; eight loads that
      fail and change nothing; an `Entity` as its id), 1 more in
      `tests/prefabs.rs`; in nadir-codec, 5 in `tests/ksav.rs` over 48
      vectors from `make_vectors.py` (5 that read, each written again byte
      for byte, 19 that break the container, 24 the payload) and 4 beside
      the reader.
    - `cargo xtask fuzz-smoke --target ksav --secs 120`: 3,167,130 inputs
      (26,393 a second), no finding.
    - Not done here: M4.7's note (`nadir::world_hash` given a
      `SaveIdMap`) and M7.10's ("Save as prefab" of the saved components
      only), both "may"s; the facade's part is M9.8's (its note), split
      into M9.7 on 2026-11-24.
  - Note (from M4.2): reflect `Entity` as its `SaveId` here (ADR-0020).
    - Give `ReflectContext` the map between them. `Entity` has no
      `Default`, so implement `FromValue` for it directly.
    - Registrations need a `saved` flag (scene.md "Saves").
    - `reflect_newtype!` already makes `SaveId(u64)` transparent. Values
      too large for an `i64` are written as strings.
  - Note (from M4.4): `SaveId` is a facade component, reflected as an
    integer. The world-level counter that assigns them is not built.
  - Note (from M4.6): `Facing` is reflected: save it, and the flip follows
    from it. An `Animator` is reflected as its clip's name only (M5.8,
    ADR-0038), and its time is transient: rebuild a held pose from
    gameplay state. A `Once` clip started at its end with
    `Animator::starting_at` holds its last frame, but sends
    `AnimationFinished` on its first frame.
  - Note (from M4.7): `TypeRegistry::hash_world` takes the
    `ReflectContext`, so `nadir::world_hash` (and the determinism test's
    `hash_line`, for its columns) can give it the SaveId map once
    `Entity` is reflected. A hash compared across a save and a load needs
    entity numbers that do not depend on slots (first seen, say): today it
    hashes each entity's index and generation (ADR-0025).
  - Note (from M7.10, ADR-0062): the inspector's "Save as prefab" leaves
    out `Transform` and `SaveId` by name (`NOT_IN_PREFABS` in
    `crates/engine/src/debug_ui.rs`); with a `saved` flag, a prefab may
    want only the saved components.
  - Depends: M4.2, M9.1
  - Do: the `.ksav` format; atomic write with `.bak`; CRC; migration
    scaffolding with a v1 fixture; fuzz target.
  - Accept: the save tests in the scene spec pass.
  - Verify: `cargo test -p nadir-scene`;
    `cargo xtask fuzz-smoke --target ksav --secs 120`

- [x] **M9.5 — pathfinding and enemy AI**
  - Note (from M4.3): A* reads `TileGrid::is_solid`, `cell_at` and
    `cell_rect`. Cells outside the grid are not solid, so keep the search
    inside it. `segment` with the grid's layer gives a line of sight for
    string-pulling. Casts take an `ignore` collider for the caster's own.
  - Note (from M4.4): AI queries go through the `Collisions` resource:
    `index(entity)` gives a caster's own collider to `ignore`, and
    `entity(index)` turns a hit into an entity. Until `nadir::movement`,
    it holds the last tick's colliders, so AI in `Gameplay` checks that an
    entity it finds is alive.
  - Depends: M4.3
  - Note (from M7.12, ADR-0064): the debug drawing's spec lists a nav grid
    and the current paths among F4's overlays; M7.12 left them to this
    task. Add each as a checkbox of `draw::Overlays`
    (`crates/engine/src/debug_ui/draw.rs`), drawn with its `Pen`.
  - Do: A* with budget and smoothing; flow fields; sandbox enemies that
    chase and patrol.
  - Accept: the A* tests in the collision spec pass; the A* benchmark is
    recorded.
  - Verify: `cargo test -p nadir-collision`; `cargo xtask bench astar`
  - Note: built and checked on Linux (x86_64) on 2026-11-18 (ADR-0069,
    accepted that day; the user chose its scope, a path queue in the
    facade with F4's overlays, and its enemies, guards and a pack):
    - nadir-collision: `Pathfinder`, A* 8-connected with no corner cut,
      steps of 1,000 and 1,414, a `BinaryHeap` and an arena kept from
      search to search (`find_cells`, `find`, `expansions`);
      `PathRequest` with the agent's clearance; `line_of_sight` for a box
      over the grid, in `f64` and the same both ways, which string-pulling
      smooths with, legs of 16 cells at most; `PathQueue<K>`, the queue's
      order, 1,024 expansions an update and 65,536 a search by default;
      `FlowField`, a Dijkstra and its directions, following a goal at most
      once every 10 ticks. `TileGrid` takes a new stamp at each edit, which
      starts a search under way, or a flow field, again.
    - The facade: the `Navigation` resource, searched by
      `nadir::navigation` after `nadir::triggers`, not while paused, on a
      grid of its own if the game gives it one (`set_grid`); F4's "Nav
      grid" (off at first) and "Paths" (on); the prelude's `Navigation`,
      `PathRequest` and `PathResult`.
    - The sandbox (`games/sandbox/src/enemies.rs`): the enemies' grid, the
      level's with its trees' and rocks' cells solid, which `Navigation`
      searches; three guards that walk their rounds and chase the person
      on sight along its paths; a pack of five that hunts them down a flow
      field in the south and goes home when they leave.
    - `astar_256`, in `bench/baseline.json`: a median of 5.3 ms (p95
      5.6 ms) on an i7-11800H for a search of 22,264 expansions, 4.2 ms of
      it the search, about 190 ns an expansion, and 1.1 ms the smoothing,
      before the review. The queue's default budget came down from 4,096
      to 1,024 for it. After the review's 16-cell legs, under a load
      average of 5 to 12 from another program, 5.6 to 7.1 ms, and, in the
      same runs, 5.4 ms without smoothing: the baseline is the first run,
      before that program.
    - Review: a workflow of seven reviewers and a skeptic or two for each
      finding upheld 34 findings (some found twice), all fixed (ADR-0069
      lists them): a re-asked request that starved the queue, unbudgeted
      quadratic smoothing, searches over an edited grid, smoothing round
      the start's and goal's cells, the line of sight's rounding far away,
      the enemies pinned on props, a stuck guard asking every tick, and
      docs. A sweep of 119 cells of the south then left no pack member
      pinned, and each one home.
    - Tests: 18 in `crates/collision/tests/paths.rs`, against a Dijkstra
      oracle written apart from the crate, and a buffer test; 4 of
      `Navigation`; 2 of F4's overlays, and the steady frame of every
      overlay still allocating nothing; 5 of the sandbox's enemies. Of 27 bugs
      planted after the first five, 15 had passed the tests: the new tests
      catch 14 of them, and the 15th, a flow field blind to its grid's
      place, can no longer happen, a grid elsewhere being another grid,
      with another stamp. Of 7 more planted to undo the review's fixes,
      they catch 6; the 7th, the line of sight walking from either end,
      gives the same answers on every input tried.

- [x] **M9.6 — crash reporting basics**
  - Note: built and checked on Linux (x86_64) on 2026-11-19 (ADR-0071,
    accepted on 2026-11-20; the user chose its two open points: Windows
    and macOS's prompt that opens the folder, and their OS versions, moved
    to M1.5 and M1.6, and the build hash left to M11.1):
    - nadir-platform: `os_description`, one line: on Linux the
      distribution's `PRETTY_NAME` from `os-release`, the kernel's version
      and the architecture; on Windows and macOS the system's name and the
      architecture.
    - The facade (`crates/engine/src/crash.rs`): `App::run` sets the panic
      hook before anything else, keeping the hook set before it. Every
      panic, on any thread, writes `crashes/<stamp>.txt` in the data folder
      (the game, the engine's version, `build unknown` until M11.1, the
      time, the system, the GPU once the device is made, the thread, the
      panic's place and message, a backtrace, the log's last 200 records)
      and names it in `crashes/unseen.txt`. A panic that ends `run` is
      shown with `show_error_dialog` once unwinding has closed the window,
      and unwinds on; the next launch tells of the unseen reports, in the
      log and the dialog, and removes the list.
    - The sandbox: `--debug-panic`, with `dev` only, panics at tick 120;
      refused with `--headless` and `--capture`, which do not call
      `App::run`.
    - Tests: 5 in `crash.rs`. One is the hook itself in a child process
      (the test binary run again with `NADIR_CRASH_TEST_FOLDER`), after a
      hook of its own and two installs: a panic on a thread of its own, one
      caught on the test's, two with no data folder, whose reports reach
      the log without its records, and one out of `run_reporting`, which
      drops what it held, shows the dialog's line naming its report and
      ends the child with 101. The others: the report's text, the names to
      `-100` and a report that cannot be listed, the unseen list (lines
      that name nothing, a cut list, a folder whose list cannot be
      removed), the notice. 5 in nadir-platform (the `os-release` reader as
      a shell reads it, this system's description against its files) and 2
      in the sandbox (`--debug-panic`, and its tick). The refusal without
      `dev` is a branch of the first, which `cargo xtask ci`, with
      `--all-features`, does not take: `cargo test -p sandbox` took it
      here, and by hand below.
    - `cargo dev --debug-panic`, with the XDG folders in a scratch folder:
      exit code 101; a report with every part (the backtrace through
      `sandbox::debug_panic` and `main`, the GPU as `Mesa Intel(R) UHD
      Graphics (TGL GT1), by Intel; OpenGL 4.6 (Core Profile) Mesa 26.1.6`,
      the log's last 9 records, from before the log file opened); the
      dialog's line on stderr after the window closed. The next launch
      told of it once, the one after did not, and the report stayed.
      `cargo run -p sandbox -- --debug-panic`, without `dev`, is refused.
    - Review: one round of five reviewers and a skeptic for each serious
      finding (ADR-0071 lists them) upheld 7, all fixed, the worst a
      report that could not be written logged with the log's records,
      which doubled with each (40 MB after 14 panics in the reviewer's
      trial). Of 8 bugs planted after the fixes (5 in `crash.rs`, 3 in the
      `os-release` reader), the tests caught 7; the 8th, the kernel's
      version read from another file, once the description's test checked
      that it is a version.
  - Depends: M1.4
  - Do: the panic-hook report (message, backtrace, version, OS, GPU string,
    log tail); the native error dialog; the "open crash folder" prompt on
    the next launch.
  - Accept: a forced panic (`--debug-panic` flag, dev only) produces a
    complete report.
  - Verify: `cargo test -p nadir_engine`;
    `cargo dev --debug-panic`, then inspect the report (manual)

- [x] **M9.7 — facade and cook: saves in the game**
  - Split from M9.8 on 2026-11-24 (ADR-0078): the user chose the facade's
    saves first, a level's entities saved by ids made of their LDtk
    iids, and M9.8 for the level's content.
  - Note: built and checked on Linux (x86_64) on 2026-11-24 (ADR-0078,
    accepted that day: the user's choices above, and the agent's design
    for the rest):
    - nadir-codec: the level file's version 2, each entity's `id` from
      `level::MIN_ID` (2^62) to 2^63 − 1, none twice in a level
      (`ErrorKind::DuplicateId`); version 1 refused as any other. 4 more
      rule tests (an id missing, below the range twice, one twice), and
      the ids read at both ends of the range.
    - The cook: `entity_id`, 2^62 plus the low 62 bits of the FNV-1a hash
      of the entity's iid; two entities of one id refused, naming both.
      Tests: the meadow's two ids as written numbers, one iid twice
      refused, and ids in the range for an LDtk iid, the tests' and an
      empty one. The branch for two iids that hash alike is not tested:
      no such pair is known.
    - xtask: the `level` target checks the ids' range and that none is
      twice; its four seeds are version 2. `cargo xtask fuzz-smoke
      --target level --secs 120`: 9,769,655 inputs, 81,414 a second, no
      finding.
    - The facade: `Saves` (slots in `<data>/saves`, `save`, `load`,
      `path`, `exists`, `loading`, `set_folder`), `SaveEvent`, `SavedLevel`,
      `SaveIds` in every `App`, `Config::version`,
      `App::register_saved_component` and `register_saved_resource`; the
      engine's `nadir::saves`, after `nadir::snapshot`; `load_level` gives
      a level's entities their `SaveId`s; `Parent` reflected by hand and,
      with `Transform`, `Player` and `Facing`, saved; the inspector's
      "Save as prefab" leaves `Parent` out. 7 tests in
      `crates/engine/src/saves/tests.rs`: a save and its load through the
      level (the hero's saved components and not its velocity, a child
      following the new hero, a broken stone gone, a pushed one in place
      with the level's override, the gold, the counter, the enter system
      told of the load, the next unload taking the restored stone); a
      damaged file loaded from its backup, with the CRC's reason; a slot
      missing, four names that are not a slot's, a child of an unsaved
      parent, and no folder, each failing with nothing written; a load whose
      loading the game leaves, and a save asked for while loading; a save
      of no level restored between ticks, with its game version; a save's
      level read from its globals; the components saved.
    - The determinism test's `hashes.txt` blessed again, with the user's
      agreement, for `Parent`'s registration: its replay the same byte for
      byte, each of the 7,212 hashes by type of the 12 types before (601
      ticks) the same, every whole hash changed, and the new column one
      value throughout.
    - Not run on Windows or macOS: the slots' folder comes from
      `user_dirs` (M1.4), and the writes are nadir-scene's `std::fs`. Not
      checked in the window: the sandbox saves nothing until M9.8's save
      point.
  - Note (2026-12-28): a thread now writes the saves while `App::run` runs, so
    that a busy disk can't freeze a game that saves (ADR-0141). A save's event
    comes once its file is on the disk, not always in the next tick.
    `App::run` returns once every save is written, and a game that is killed
    keeps the save before. Checked in a window on Linux: with the disk kept
    busy, the longest frame of a game that saved every 3 s was 17 ms, and 25 s
    without this change. The runs of a game take turns to write, so that a game
    started again at once can't lose a save to the run before it. `Saved` waits
    until the save's folder is flushed too, except on Windows.
  - Note (2027-01-01, from M18.3, ADR-0143, the user's choice): a save or a load
    that an enter or exit system asks for is made before the next tick, once the
    change that the system runs in is made. Until now it waited as a transition
    did (M9.1).
  - Note (2027-01-01): a save of a slot now takes the place of an earlier one
    that is already written too, until the game has heard of that one, as the
    docs of `Saves` say. Until now the game heard of both if the first write had
    ended by the time the engine looked: always with no thread, and now and then
    with one. So a test of two saves between two ticks failed now and then.
  - Note (from M9.4, ADR-0068): nadir-scene saves, but the facade does not
    yet. For the save point:
    - give every `App` a `SaveIds`, and save and load a slot in the user
      data folder (`nadir_platform::user_dirs`) with `write_file` and
      `read_file`; tell the player when `LoadedSave::from_backup` is set;
    - load a save after its level: `PrefabLibrary::load_save`, then
      `restore`, which despawns every entity with a `SaveId`, so a level's
      entity with one that the save lacks (a killed enemy) stays gone;
    - register `Transform`, `Facing` and `Player` with
      `register_saved_component`, and leave `Velocity`, `Sprite`,
      `Collider` and `Animator` unsaved, rebuilt or given by the prefab;
    - reflect `Parent` by hand (`Entity` has no `Default`), its entity as
      the parent's `SaveId`;
    - give a level's entities `SaveId`s that do not change between runs
      (from LDtk's iids, say), apart from those `SaveIds` gives out;
    - a component an entity of a prefab lost comes back from the prefab
      on a load, even of a saved type: version 1 writes no removals.
  - Depends: M9.4, M9.1, M5.9
  - Do: the level file's version 2, each entity with an id the cook makes
    of its LDtk iid, from 2^62 up; the facade's `Saves` slots in the data
    folder, saved and loaded between ticks, a load through its level's
    loading; `SaveIds` in every `App`; the engine's components saved or
    not; `Parent` reflected; `SaveEvent`.
  - Accept: a save and its load bring back the game's entities and the
    level's, by their ids, with the level's overrides, and a level's
    entity the save lacks stays gone; a damaged save loads from its
    backup and says why; a save or load that cannot be made says why and
    changes nothing; the level file refuses version 1 and two entities of
    one id, and the cook gives an entity the same id at each cook.
  - Verify: `cargo test -p nadir_engine -p nadir-codec -p nadir-cook
    -p nadir-scene`; `cargo xtask fuzz-smoke --target level --secs 120`

- [ ] **M9.8 — content: one complete level of the real game**
  - Split on 2026-11-24 (ADR-0078): the facade's saves, which M9.4's note
    asked of this task, are M9.7's. The user chose the level's design the
    same day: gems scattered in the field, which open a gate in the south
    once all are found; walking through the gate wins; a guard or the pack
    that catches the person sends them back to the last save point.
  - Note: built and checked on Linux (x86_64) on 2026-12-05, as the user
    designed it: the sandbox, its content and the cook's workspace test,
    with no engine crate changed.
    - The content: the LDtk level's eight gems, two save points and the
      gate (27 entities with the 16 trees and rocks), and a path from the
      path of row 40 down to the gate, columns 33–34 of rows 41–46; the
      prefabs `gem`, `gate`, `save_point` and `person`; the sprites, as
      Aseprite exports made by `games/sandbox/make_sprites.py` (the gem's
      `shine`, the gate's
      `closed`, `opening` and `open`, the save point's `glow`); and five
      sounds made by `make_sounds.py` (`gem`, `saved`, `gate`, `caught`,
      `win`). The music is M6.8's two tunes.
    - `games/sandbox/src/level.rs`: a gem the person walks over is found;
      the gate is solid until no gem is left, then a trigger whose gateway
      wins, which the main menu's win page says. A save point saves into
      the slot `field`. An enemy within 16 px of the person (`CATCH`,
      `REACH` + 2) catches them: they stand still for 60 ticks, then the
      slot loads if this play saved into it or loaded it, or else the
      field starts afresh, as it does when that load fails. The top-left
      corner counts the gems left, and a line at the bottom says what
      happened, for 3 s, allocating nothing.
    - The main menu: Continue while the slot exists, New game, and the
      win page; a Continue whose save does not load says so.
    - The meadow guard's round (M9.5's second) starts at its south-east
      corner, (61, 22), so that it does not catch the demo page's tour,
      which now finds the gem on the path of row 12.
    - 18 new tests: 13 in `level/tests.rs`, 3 in `menus/tests.rs`, and 2
      split from the enemies' tests, which are rewritten for catches. The
      cook's workspace test checks the new files (23 in the pack).
    - For the playtest: the guard on the path of row 12 sees a person who
      stands still at the start within about a second, and catches them.
  - ⏳ needs a person on Linux, Windows and macOS: a playtester outside the
    team finishes the level (every gem found, then out through the gate)
    with the keys and with a gamepad, including a catch, a save point and
    Continue after quitting, and writes playtest notes per OS. macOS waits
    for M1.6, M2.7, M6.5 and M8.3 (its window, OpenGL, sound and pads).
  - Note (2026-12-28): a save's event now comes once its file is on the disk
    (ADR-0141). The save point plays its sound and says "Saved" then, whatever
    state the game is in. A person caught before that already goes back to the
    new save. The main menu says so when a save could not be written.
  - Note (from M9.7, ADR-0078), for the save point:
    - `Saves::save("slot")` at the save point, `Saves::load` on a catch and
      for "Continue" (`Saves::exists` shows it), and `SaveEvent` to tell
      the player (`Loaded`'s `from_backup`, `LoadFailed`'s `missing`);
      `Config::version` is the game's version in each save.
    - A load restores after the game's enter systems of `InGame`, which
      `spawn_field` is: the person it spawns, given a `SaveId` from
      `SaveIds`, is replaced by the saved one. The saved person gets only
      its saved components, so spawn the person of a prefab (its sprite,
      collider and animator then come back), or give it the rest after the
      load (`SaveEvent::Loaded`).
    - A load gives saved entities new `Entity`s: `Field::spawned` would
      hold dead ones. Despawn the entities with a `SaveId` that are not
      the level's (`CurrentLevel::entities`) in `clear_field`, or hold
      `SaveId`s.
    - The gems and the gate are a level's entities, saved by their ids: a
      gem picked up (despawned) stays gone after a load; the gate's state
      is a saved component, or follows from the gems left.
    - The guards and the pack are spawned by the game: with no `SaveId`
      they start afresh at each load, which a catch's reload wants.
  - Note (from M9.5, ADR-0069): enemies ask `Navigation` for paths, or
    follow a `FlowField` in a crowd; the sandbox's `enemies.rs` shows
    both. Paths see a grid's tiles only, and asking again does not route
    round a prop: give `Navigation` (`set_grid`) and the flow fields a grid
    with the props' cells solid, as the sandbox's `NavGrid` does. Most
    searches across a 64 × 48 level fit the default budget of 1,024
    expansions; one to a goal it cannot reach takes up to 3 ticks.
  - Depends: M9.1–M9.7, M6.8
  - Do: build the level with LDtk and Aseprite content, enemies, pickups,
    music, a save point and a win condition.
  - Accept: a playtester outside the team finishes the level on each OS.
  - Verify: playtest notes per OS (manual, by a human)

**Exit criteria (M9):**

- One level is playable start to finish on all three OSes, with keyboard
  and mouse and with a gamepad.
- Save, quit and load resumes correctly.
- Settings persist.

---

## M10 — Metal backend (macOS)

- [ ] **M10.1 — sys + platform: Metal, QuartzCore, CAMetalLayer surface**
  - Depends: M1.6
  - Do: the Metal and QuartzCore declarations (`/add-ffi-binding`);
    `MTLCreateSystemDefaultDevice`; `CAMetalLayer` on the content view;
    `contentsScale` and `drawableSize` on resize; `GpuSurface::Metal`.
  - Accept: the layer is created and resizes correctly (manual, with a
    clear color via a minimal path).
  - Verify: on macOS: `cargo test -p nadir-sys -p nadir-platform`

- [ ] **M10.2 — gfx: Metal device**
  - Note (from M2.3): passes start with nothing bound, as encoders do. The
    blend table in `gfx.md` gives the factors to bake. The device keeps no
    borrow of its layer (ADR-0016).
  - Depends: M10.1, M2.3
  - Note (from M7.9, ADR-0061): with `dev`, the main loop times every
    render (`Renderer::set_gpu_timing`), and the facade gives each
    `GpuTimes` read back to the frame of the render `renders_ago` back,
    keeping the last 8 renders. Metal's timers (`create_timer`,
    `begin_timer`, `end_timer`, `timer_result`, which never waits) keep
    that meaning, or the profiler's GPU graph and the trace's `gpu` track
    show other frames' times.
  - Do: resources, pipelines (blend baked in), passes,
    `setVertexBytes`/`setFragmentBytes` uniforms, triple-buffered dynamic
    buffers, readback.
  - Accept: the stale-handle test and RHI unit tests pass on Metal.
  - Verify: on macOS: `cargo test -p nadir-gfx`

- [ ] **M10.3 — MSL for every shader + parity test**
  - Note (from M3.3):
    - The interface constants are in `crates/render/src/shader.rs`, and
      the GLSL in `crates/render/shaders/`.
    - The blit's uv, in `BLIT_QUAD` in `crates/render/src/renderer.rs`,
      samples the virtual image bottom-up, as a GL render target is stored.
      Metal's is top-down. `pack_image` in `crates/render/src/ui.rs` flips
      the uv of a world view's image for the same reason (M15.5).
    - `.claude/rules/shaders.md` asks for both sources of a program in the
      same task. M3.3 wrote GLSL only, since this task is where the `.metal`
      sources are scheduled.
    - An output smaller than the virtual image sets a viewport outside the
      target. Metal's validation refuses that, so clamp the viewport and
      the uv then.
  - Note (from M4.5): `tile_chunk` (ADR-0023) has a second uniform block,
    `TileLayer`, whose last member is a `uvec4` clock that Rust fills as
    `u32`s (`layer_uniform` in `crates/render/src/chunks.rs`): `uint4` in
    MSL. Its frame and tile arithmetic is unsigned.
  - Note (2026-12-11, ADR-0104): the space fleet milestones add programs:
    `strip` (M14.4), the post-processing passes (M19.1, M19.2) and the
    lights (M19.4). Those that come before this task are GLSL only, and
    this task writes their `.metal` sources too; one that comes after it
    writes its own, with the parity test (`.claude/rules/shaders.md`).
  - Note (from M13.5, ADR-0118): `sprite.frag.glsl` and `text.frag.glsl`
    have an `#ifdef NADIR_MULTIPLY` branch that mixes the color toward
    white by its alpha, which the multiply pipelines turn on with a
    define after the `#version` line (`with_multiply` in
    `crates/render/src/renderer.rs`). Their MSL twins need the same
    variant, as a function constant or a second entry point.
  - Note (from M15.5, ADR-0132): the sprite program has a fourth pipeline,
    `BlendMode::PremultipliedAlpha`, for the world views' images. It needs
    no variant of the source.
  - Depends: M10.2
  - Do: write a `.metal` source for every program; extend the parity test
    to parse MSL attributes.
  - Accept: the parity test passes for every program.
  - Verify: `cargo test -p nadir-render` (the parity test is pure Rust
    and runs on any OS)

- [ ] **M10.4 — goldens on Metal; Metal is the macOS default**
  - Note (from M2.4): `cargo xtask golden` takes only `--bless` so far. Add
    `--backend`, and check the `<scene>.metal.qoi` overrides, which it
    lists and skips until then.
  - Note (from M2.5): the arm64 macOS runners have Metal on `Apple
    Paravirtual device` (`docs/04-quality.md`), so Metal goldens could run
    in CI there.
    - Its highest family is Apple5, and it has no Metal 4.
    - The Intel runners hang on multisampled Metal work.
    - Apple's docs say the process must link CoreGraphics for
      `MTLCreateSystemDefaultDevice` to return a device, which a
      command-line tool such as a test binary usually has to do
      explicitly. `nadir-sys` links AppKit, which loads CoreGraphics, but
      no test shows yet that this is enough.
  - Depends: M10.3
  - Do: `GpuPreference::Auto` picks Metal on macOS; keep the GL fallback via
    `--gpu gl`.
  - Accept: all goldens match the GL references within tolerance, run
    locally on a Mac and recorded. Performance is ≥ GL on the test Mac.
  - Verify: on macOS: `cargo xtask golden --backend metal`; benchmark notes

**Exit criteria (M10):** macOS runs on Metal by default, with GL selectable.

---

## M11 — Production hardening and release

- [ ] **M11.1 — packaging for all three OSes**
  - Note (from M9.6, ADR-0071): crash reports read the build's git hash
    from `NADIR_BUILD_HASH` when the facade is compiled
    (`option_env!`), and say `build unknown` without it: set it to the short
    hash in the packages' builds, and in `cargo xtask dist`'s. Cargo
    compiles the facade again when it changes.
  - Note (ADR-0075): waits for M20.5, Lua scripting's last task, so that
    the first release can be scripted.
  - Note (2026-12-11, the user's choice of 2026-12-10, ADR-0105): no longer
    waits for M20.5. The first release ships without scripting, which
    comes after the space fleet milestones (M13 to M15 and M17 to M19)
    while Lunite finishes; M22 releases scripting and mods.
  - Depends: M9.8
  - Do: `xtask package <os>`:
    - Windows: manifest and resources via `rc.exe`
    - macOS: `.app` + `Info.plist` + `.icns` + universal binary via `lipo`
    - Linux: tarball, plus optional AppImage
    - `LICENSES.txt`
    - no signing locally
  - Accept: the package layout matches `docs/05-release.md`; the packaged
    game launches on each OS.
  - Verify: `cargo xtask package <os>` on each OS, plus a manual launch

- [ ] **M11.2 — signing and notarization in the CI release workflow**
  - Depends: M11.1
  - Do: write `.github/workflows/release.yml` per `docs/05-release.md`,
    with protected environments and a manually approved store-upload job.
    Document the required secret **names** only. A human creates the
    secrets.
  - Accept: the workflow passes YAML review; the secret names are
    documented; no secret values appear anywhere in the repo.
  - Verify: YAML parse/review; `git diff` reviewed for secret material
  - Note (2026-11-01, ADR-0036): `.github/workflows/release.yml` exists:
    it publishes the engine's programs for six targets, a signed apt
    repository, the cook's image and the crates on a `v*` tag, with the
    environments `release` and `crates-io` (`docs/05-release.md`,
    "Engine releases"). This task adds the game's signed and notarized
    packages and the approved store upload to it, and signs the engine's
    archives too.

- [x] **M11.3 — platform, facade and xtask: symbols and `xtask symbolicate` (Linux)**
  - Note (2026-12-06): built as ADR-0096 describes. The load address is
    the start of the last mapping of offset 0, at or below the code, of
    the file that holds `program_load_address`'s own code, named by
    device and inode: std maps the program again, read-only, to read its
    symbols for a backtrace. `symbolicate` looks each frame up at its
    address less the load address, less 1, since a return address points
    past its call, and prints `addr2line`'s lines under the report's.
  - Note (2026-12-06): checked end to end on x86_64 Linux: the sandbox,
    built in release with `dev` and line tables, stripped by `objcopy`,
    run with `--debug-panic`; `cargo xtask symbolicate` found 21 of the
    report's 24 frames, `sandbox::debug_panic` at
    `games/sandbox/src/main.rs:976` among them, with the calls inlined
    into it. The same report with its load address unknown, or as from
    Windows, was refused, saying why. Sizes at 0.5.0: the symbols archive
    8.7 MB; the sandbox 20.9 MB unstripped, 4.2 MB shipped.
  - Note (for M11.4 and M1.6): `Target::symbols_task` in
    `xtask/src/dist.rs`, `Report::parse` in `xtask/src/symbolicate.rs`
    and `load_address` in `crates/platform/src/system.rs` name the task
    that builds each OS's part; each OS's task replaces its `None` or
    refusal there.
  - Split from M11.4 on 2026-12-06 (ADR-0096), the user's choice: the
    symbols first, in a task that Linux can check end to end. M11.4 keeps
    the Windows minidumps and Windows's part of this task, and M1.6 takes
    macOS's.
  - Depends: M9.6
  - Do:
    - `nadir_platform::program_load_address`, on Linux from
      `/proc/self/maps` (`docs/subsystems/sys-and-platform.md`);
    - the report's `Program:` line and its backtrace in full, with each
      frame's address (`docs/05-release.md`, "Crash reporting");
    - `cargo xtask dist` on Linux: its programs built with line tables,
      shipped stripped with `objcopy`, and kept as built in
      `nadir-<version>-<triple>-symbols.tar.gz`;
    - `cargo xtask symbolicate REPORT [--symbols DIR]` over binutils'
      `addr2line` ("Symbolication").
  - Accept: a panic in a stripped program built as `dist` builds gives a
    report whose game frames `cargo xtask symbolicate` names with their
    functions, files and lines, from the symbols archive; a report of
    Windows or macOS, or with no load address, is refused, saying why.
  - Verify: `cargo test -p nadir-platform -p nadir_engine -p xtask`;
    `cargo xtask dist`; the sandbox built in release with `dev` as `dist`
    builds, stripped, and run with `--debug-panic`, then
    `cargo xtask symbolicate` on its report (manual)

- [ ] **M11.4 — Windows minidumps, symbol archiving, `xtask symbolicate`**
  - ⏳ needs Windows: `cargo xtask ci` there, with Debugging Tools for
    Windows installed (the Windows SDK's cdb), which runs the facade's
    forced stack overflow in a child process, the DbgHelp table test, and
    `symbolicate`'s test that has cdb name its own frames; `cargo xtask
    dist`; the sandbox built in release with `dev` and line tables, as
    `dist` builds it, run with `--debug-crash` (expect a `.dmp` in
    `%LOCALAPPDATA%\Nadir\Sandbox\crashes`, told of at the next launch)
    and with `--debug-panic`; then `cargo xtask symbolicate` on that dump
    and that report with the symbols `.zip` (manual). Also compare the
    sizes and offsets that `crates/sys/src/windows/dbghelp.rs` asserts
    with the SDK's `minidumpapiset.h`.
  - Note (2026-12-10, the user's choice): on Windows CI, `symbolicate`'s
    test of its own frames showed that cdb's `ln` prints the file and line
    on a line of their own, above the symbol's line:
    `D:\…\symbolicate.rs(2255)+0x4`, where `+0x4` is how far the address
    is past the start of that line's code. `symbolicate` expected
    `[file @ line]` in front of the symbol, a format written from
    Microsoft's documentation (ADR-0098), so it gave the frame's function
    without its file and line, and the test failed. It now reads only the
    format cdb printed, and its tests of `ln` read lines in that shape. It
    also reads the line without `+0x…`, which cdb is expected to print for
    an address at the start of a line, though no run has shown it yet. Of
    10 bugs planted by hand in the new reading, each applied and compiled,
    the tests caught 10. `kn`'s frames, which it reads from a dump, have
    not been checked against a run yet.
  - Note (2026-12-07): written as ADR-0098 describes, the user's choices
    of 2026-12-07 among them: the dump's comment is a report's head, it
    holds `MiniDumpNormal | MiniDumpFilterModulePaths`, the process ends
    with `EXCEPTION_EXECUTE_HANDLER` and no WER, and the sandbox has
    `--debug-crash`. The dump is written by a thread that
    `set_crash_dump_handler` starts, since the thread whose stack
    overflowed has too little stack left. Built and tested on Linux only:
    the Windows code is type-checked by `cargo clippy --target
    x86_64-pc-windows-msvc`, and `symbolicate`'s reading of dumps, PE
    headers and cdb's output is tested on Linux against bytes and text
    written from Microsoft's documentation, not from a run.
  - Note (2026-12-07): checked on x86_64 Linux. `symbolicate`, reworked
    for Windows, still reads Linux reports end to end: the sandbox, built
    in release with `dev` and line tables, stripped, run with
    `--debug-panic`, gave a report of which it found 21 of 24 frames,
    `sandbox::debug_panic` at `games/sandbox/src/main.rs:998` among them.
    `--debug-crash` overflowed the stack (SIGABRT, exit 134). Of 14 bugs
    planted by hand in the new code of `symbolicate` and `dist`, each
    applied and compiled, the tests caught 14.
  - Note (2026-12-06, ADR-0096, the user's choice): split. M11.3 takes the
    symbols and `symbolicate` for Linux: the report's `Program:` line and
    full backtrace, `nadir_platform::program_load_address`, the symbols
    archive that `cargo xtask dist` packs, and `addr2line`. macOS's part
    moved to M1.6. This task keeps the minidumps and Windows's part of
    symbolication, and now waits for M11.3.
  - Note (from M9.6, ADR-0071): a panic's report is `crashes/<stamp>.txt`
    in the data folder (`crates/engine/src/crash.rs`), named in
    `crashes/unseen.txt`, which the next launch tells of. A dump named
    there is skipped today: `is_report_name` takes `.txt` names only, and
    the notice speaks of crash reports; widen both for dumps. A report's
    backtrace has the build's version and `NADIR_BUILD_HASH` (M11.1's note)
    above it, for `symbolicate` to find the symbols by.
  - Depends: M9.6, M11.3
  - Do:
    - `SetUnhandledExceptionFilter` → `MiniDumpWriteDump`, from
      `dbghelp.dll` loaded out of the system's folder
      (`docs/02-dependency-policy.md`), into `crashes/<ts>.dmp`, named in
      `unseen.txt`;
    - `program_load_address` on Windows (`GetModuleHandleW(NULL)`);
    - `cargo xtask dist` on Windows: the programs built with line tables,
      and their `.pdb`s in the symbols archive;
    - `cargo xtask symbolicate` reading a Windows report, and a `.dmp`,
      with `cdb` (Debugging Tools for Windows).
  - Accept: a forced native crash on Windows writes a `.dmp`, which the
    next launch tells of; a Windows panic report and a `.dmp` symbolicate
    with the release's symbols archive (manual).
  - Verify: on Windows: forced crash (manual); `cargo xtask symbolicate` on
    a sample report and dump

- [ ] **M11.5 — `--smoke-test` mode and the release smoke step**
  - Depends: M11.1
  - Do: `--smoke-test` boots, loads the first level, simulates 600 ticks
    and exits 0; add the step to the release workflow.
  - Accept: exits 0 on all three OSes from the packaged build.
  - Verify: run the packaged binary with `--smoke-test` on each OS

- [ ] **M11.6 — min-spec performance pass**
  - Note (2026-12-11, ADR-0105): measures the budgets of what is built
    when it runs. M22.1 measures every budget again after M21, the
    scripting budget that M20.5 sets among them.
  - Depends: M9.8
  - Do: measure every budget in `docs/00-overview.md` on the recorded
    min-spec machine; fix the violations.
  - Accept: every budget is met, or the exception is recorded with an ADR.
  - Verify: measurement notes with numbers, per OS

- [x] **M11.7 — security pass**
  - Note (2026-12-14): the clean nightly run. The scheduled run of
    December 14, 2026 (run 49205983236, whose id is its seed,
    `0xb74e7b804`) ran at `06b802b`, the commit with ADR-0112's fix (a
    save's members read only in the order the writer writes them). Each
    of its 20 jobs fuzzed one target, `cook_report` among them, for
    30 minutes under the 4 GiB cap, and each ended `fuzz-smoke: ok`, with
    no finding. The inputs ran from 10,842,665 (`ldtk`) to 5,621,094,899
    (`wav`), and `ksav` ran 143,204,065. The slowest input took 29.5 ms
    (`png`), far under the 2 s hang limit. Read from the jobs' logs on
    GitHub. No parser, fuzz target or seed changed between `06b802b` and
    `85b1c2b`, the last commit before this tick.
  - Note (2026-12-07, ADR-0099, the user's choices): item 29, `cargo
    fuzz`, is rejected, and coverage guidance written in-house is in the
    backlog. `.github/workflows/nightly.yml` fuzzes each target for 30
    minutes, one job a target, under a 4 GiB cap on the fuzzer's address
    space (`ulimit -v 4194304`), with `NADIR_SEED` from the run's id. The
    allocation counter stays out of the fuzzer: the cap stands in for it.
    On this machine, a `Vec::with_capacity` of 5 GiB that is never written
    to succeeds without the cap, and aborts under it with `memory
    allocation of 5368709120 bytes failed`. A test in
    `xtask/src/fuzz.rs` checks that the workflow lists every target, and
    `cargo xtask workflows` allows the workflow `actions/checkout` and
    `actions/upload-artifact` alone, with no write.
  - Note (2026-12-07): the limits review read every loader: nadir-codec's
    readers, nadir-scene's prefabs, levels and saves, nadir-assets'
    sources, the facade's file reads, the cook's inputs, `cargo xtask
    symbolicate`, and nadir-platform's readers of `/proc` and `/sys`. It
    found no panic that input can reach. What it found is split into
    M11.8 (the shipped game) and M11.9 (the development tools), the
    user's choice on 2026-12-07, since fixing it here would touch six
    crates. Fixed here:
    - `symbolicate` took the report's version unchecked into the name of
      the folder it empties and unpacks into, and into cdb's paths: a
      version such as `a/../../victim` could delete a folder outside
      `target/symbolicate`. A version now has only letters, digits, `.`,
      `+` and `-`; the test fails without the check.
    - Tests at each limit and one past it, where one side was missing, in
      nadir-codec; and the docs of `Limits` and the spec's "Limits", which
      claimed that `max_decoded_bytes` bounds JSON and KBJ.
  - Note (2026-12-07): each of the 19 targets fuzzed for 120 s on x86_64
    Linux, four at a time, under the nightly workflow's 4 GiB cap, with
    `NADIR_SEED=20261207`: no finding, from 420,496 inputs (`ldtk`) to
    125,594,135 (`wav`), at most 14.6 MiB of memory (`png`). `qoi`'s
    slowest input took 1,798.8 ms, near the 2 s hang limit, on a machine
    that was swapping; alone, with the same seed, its 125,540,016 inputs
    in 160 s, past the first run's 97,702,506, took 0.4 ms at most. A
    nightly runner busier than that could report a hang that is not one.
    Of the 40 bugs planted by hand at the limits that tests were added
    for (KLZ, PNG, BMFont, atlas, Aseprite, LDtk, level, pack and
    settings), each applied and compiled, the tests caught 40; the PNG
    test that was there missed its bug. The tests of the nightly
    workflow's targets and of `symbolicate`'s version each failed with
    their check undone.
  - Note (2026-12-13, ADR-0112, the user's choices): the nightly runs of
    December 9, 10 and 11 (48221307117, 48464881288 and 48706183721, each
    its id as its seed) each failed in `ksav` alone, with "a payload is
    not written back as it was read"; the 18 other targets of then found
    nothing. Each of the three inputs, of 61 or 72 bytes, is a save whose
    payload has its members as `entities`, `next_id`, `globals`, which
    `ksav::read` took in any order. The runs of December 12 and 13
    (48925260945 at `9887fa3`, 49061824207 at `25690f6`) found nothing in
    the 19 targets of then, but on code that still had the bug, so they
    are not the clean runs this task records. Fixed:
    - `ksav::read` refuses an object's members out of the order
      `SaveData::to_value` writes them (`DataErrorKind::OutOfOrder`), the
      last of each object's checks; the format stays at version 1.
    - The `ksav` target compares the file written again from the data
      read with the input, as bytes. Its comparison of values also failed
      on a save that holds a NaN, which KBJ writes back byte for byte:
      found by hand, not by the runs.
    - The three inputs are seeds,
      `fuzz/corpus/ksav/members_out_of_order*.ksav`. Four vectors
      (`out_of_order`, `entity_out_of_order`, `prefab_last` and
      `order_checked_last`), two unit tests in `ksav.rs` and one in
      `xtask/src/fuzz.rs` check the fix. Of 7 bugs planted by hand at it,
      each applied and compiled, the tests caught 7.
    - `cargo xtask fuzz-smoke --target ksav --secs 1800` on x86_64 Linux,
      under the nightly workflow's 4 GiB cap, three at a time, with each
      failing night's seed: no finding, from 111,994,827 to 114,042,277
      inputs, the slowest 9.4 ms. With 8 seeds now, not 5, the inputs are
      not those of the nights that failed.
  - Note (from M3.5): the fuzzer does not count allocations. The counter
    is in `nadir-platform`, which `xtask` may not link. Decide where the
    targets run, or the matrix edge, with the user (`docs/04-quality.md`).
  - Depends: M9.4
  - Note (from M5.2): CI fuzzes each target for 30 s in the optimized
    `xtask` profile (ADR-0028). For the nightly job: one matrix job per
    target, so a hang ends one target only, with a `timeout-minutes` past
    30; `NADIR_SEED` from the run's id, so that each night tries new
    inputs; `fuzz/crashes/` uploaded when a job fails. GitHub disables a
    public repo's scheduled workflows after 60 days without activity.
  - Do: nightly 30-minute fuzz smoke per parser; review the limits in
    every loader; ask the user to decide dependency-policy item 29
    (coverage-guided fuzzing).
  - Accept: clean fuzz runs are recorded; item 29 is decided and recorded.
  - Verify: `cargo xtask fuzz-smoke --secs 1800` per target (nightly CI
    logs)

- [x] **M11.8 — codec, scene, assets and facade: the limits of the game's loaders**
  - Split from M11.7 on 2026-12-07, the user's choice: what M11.7's review
    of the limits found in the code the game ships. It touches four
    crates, which the user accepted with the split.
  - Note (from M11.7, measured on 2026-12-07 on x86_64 Linux): a `Value`
    of nadir-codec's JSON is 32 bytes, and a KBJ list of 524,289 `null`s,
    524,297 bytes, decodes to a list whose buffer is 33,554,432 bytes, 64
    times the file. A save's payload may be 256 MiB, which could decode
    to about 16 GiB. In a `FastHashMap<u64, _>`, keys built to collide
    under `FxLikeHasher` (bits 31–63 of `key × 0x517cc1b727220a95` the
    same) took 0.08 s for 10,000, 0.31 s for 20,000 and 1.27 s for
    40,000, against 0.001 s for 40,000 others.
  - Note (2026-12-08): the user chose the budget's first option, both
    decoders counting their trees against `max_decoded_bytes` (ADR-0100);
    and, of the smaller risks below, all four fixes in this task: caps on
    the crash reports, at most 1,024 log targets in the settings, a
    prefab chain walked without copying its names, and the regular-file
    check for the pack, the settings file, the places file and the crash
    notes too. The decoded assets waiting on the workers and the prefab
    chain's work for each entity, which need budgets, went to a new task,
    M11.10, the user's choice.
  - Note (2026-12-08, x86_64 Linux, test profile unless named): built as
    the items say, with these results.
    - JSON's and KBJ's decoders count the tree they build, 32 bytes a
      value and 56 a member, plus each string's bytes, against
      `max_decoded_bytes`, and refuse the first value past it with
      `TooLarge` (ADR-0100). A save's payload of 256 MiB now decodes to
      at most 256 MiB of values, not about 16 GiB. A tree is always larger
      than its KBJ, so a payload at the limit can no longer be read whole;
      `ksav::encode` checks the payload's size, then the tree's.
    - The readers reserve at most 1,024 items of a list ahead
      (`MOST_RESERVED`, at 27 places). Names from files are quoted to 64
      characters, then `…`, in errors and warnings.
    - The level's check of duplicate ids and `SaveIdMap` use B-trees. With
      the old hash maps, 20,000 ids made to collide took 2.79 s in the
      level reader and 6.04 s in `SaveIdMap`, against 16.6 ms and 8.0 ms
      for other ids; with the fix, the level's took 30–34 ms against
      28–29 ms. The two tests compare those two timings, with bounds of 10
      and 20 times the other ids', and the old code took about 17 and 37
      times its bound.
    - Regular files only, refused before they are opened: in
      `LooseSource` (up to 256 MiB), `PackSource::open`, the save reader,
      the settings file, the places file and the crash notes. The FIFO
      tests skip where `mkfifo` is missing (Windows).
    - Crash reports: a run's first 8 panics alone, each message and log
      record cut to 4 KiB after the folders' placeholders, so a report of
      200 long records stays under 1 MiB.
    - A save's `next_id` is checked against its entities
      (`SaveError::BadNextId`); reflection keeps 32 warnings
      (`MAX_WARNINGS`) and counts the rest; slot names refuse Windows's
      device names. The settings reader takes 1,024 log targets
      (`MAX_TARGETS`), so the writer stays under 1 MiB: a file of 80,972
      targets was written back as 1,696,949 bytes before.
    - A prefab chain is walked without copying its names: an entity of the
      longest chain, 17 prefabs with names of 1,000 bytes, takes 13
      allocations and 3,247 bytes, against 219 and 183,855 before.
    - Two tests changed, as ADR-0100 requires: KBJ's
      `what_is_reserved_does_not_grow_with_the_nesting` turns the budget
      off, since the budget now refuses its input sooner, and
      `a_payload_over_the_limit_is_refused_before_it_is_read`
      (`crates/codec/tests/ksav.rs`) reads the payload with the tree's own
      size as the limit, and expects `TooLarge` one byte under it.
    - Of 134 bugs planted by hand at the fixes, each applied and compiled,
      the tests caught 133. The one missed is in the level reader's
      `Key(At::Root, _)` arm, which no input reaches. On Linux, the folder
      tests pass without the check too, since the system gives the same
      error kind; the FIFO tests are the ones that prove it.
    - `cargo xtask fuzz-smoke --secs 120`, under the nightly workflow's
      4 GiB cap, three targets at a time, with `NADIR_SEED=20261208`: no
      finding in `json` (63,598,923 inputs), `kbj` (92,930,004), `level`
      (7,823,427), `ksav` (4,927,357) or `settings` (20,217,832); the
      slowest input took 1.0 ms (`ksav`).
    - Left for later: after 8 other panics, the panic that ends `App::run`
      gets no report; a backtrace is not cut; the writers of `unseen.txt`
      and of the settings' and places' temporary files still wait on a
      FIFO in their place; another program can put a FIFO there between
      the check and the open; the settings reader warns once per unknown
      member, about 170,000 times for a 1 MiB file; and the quote helper
      exists three times (codec, scene and facade).
  - Depends: M9.7
  - Decide first: a budget for the trees of JSON and KBJ. Count the bytes
    of the values made (32 a `Value`, and each string's and list's own)
    against `max_decoded_bytes` in `json::parse` and `kbj::decode`, or
    lower the payload a save may claim, or both.
  - Do:
    - The budget decided above, in nadir-codec, with
      `docs/subsystems/assets-and-codecs.md` ("Limits").
    - `LooseSource::read` (nadir-assets) and the save reader
      (`read_one` in `crates/scene/src/save.rs`) open regular files only,
      and refuse a file larger than the most it may hold before reading
      it: a FIFO in their place hangs the game today, and `/dev/zero` or a
      file of 10 GB fills its memory.
    - The level reader's check of duplicate ids and nadir-scene's
      `SaveIdMap` keep ids from files in sorted order or a `BTreeMap`, not
      a `FastHashMap`: `FxLikeHasher` has no seed, so ids made to collide
      make a load, and every save after it, take time quadratic in the
      entities.
    - Errors that quote a value from a file quote a short prefix of it:
      the facade's `saved_level` copies the whole value, so a save can
      make one log record of about 1.5 GiB; level and component names
      quote up to 1 MiB.
    - Reflection's warnings of unknown members (`reflect.rs`) kept and
      logged up to a cap, with a count of the rest.
    - A save's `next_id` checked against its entities' ids and the range
      of a level's ids: today a save can make every later save fail with
      `DuplicateId`.
    - `Saves` refuses the device names of Windows (`con`, `nul`, `aux`,
      `prn`, `com1`–`com9`, `lpt1`–`lpt9`) as slot names, as `AssetPath`
      does.
    - The readers of levels, atlases, LDtk projects, Aseprite exports and
      saves reserve a bounded number of items ahead, as KBJ does
      (`MOST_RESERVED`), not a whole list before its first item is
      checked (up to about 88 MB today).
    - The crash report's log tail without the player's user name: lines
      in it name the data folder (`log_file.rs`, the previous crash's
      notice, the save slot's path), which the `Program:` line takes care
      to leave out.
    - Tests that prove their limits in the facade: `debug_ui/places.rs`'s
      file of `MAX_BYTES + 1` spaces fails as JSON whatever the cap, and
      no test reaches the settings reader's "larger than" branch.
    - Decided in the task, each a smaller risk: a cap on the reports in
      the crash folder; the settings writer's fallback, which can outgrow
      the 1 MiB its reader takes; the prefab chain's work for each
      entity; the decoded assets waiting on the workers, which no total
      bounds.
  - Accept: each item above has a test that fails without its fix, and
    each new limit refuses the first value past it and takes the limit.
  - Verify: `cargo test -p nadir-codec -p nadir-scene -p nadir-assets
    -p nadir_engine --all-features`; `cargo xtask fuzz-smoke --secs 120`
    for `json`, `kbj`, `level`, `ksav` and `settings`

- [ ] **M11.9 — cook, codec and xtask: the limits of the development tools' inputs**
  - ⏳ needs Windows: `cargo xtask symbolicate` on a crash dump one of
    whose modules names its PDB on a share (`\\host\share\game.pdb`),
    checking by hand that cdb does not connect to the share; and `cargo
    test -p xtask` there, whose test runs cdb through the new
    `Cdb::command`.
  - Note (2026-12-09, x86_64 Linux): everything else is done (ADR-0101).
    - A panic's message is written with each line indented by two spaces,
      so that none reads `Backtrace:`: the user's choice of 2026-12-09.
      Reports written before still can fake the line.
    - The cook reads regular files of at most 512 MiB, its own outputs and
      cache too (`CookError::Config`, no new variant); `pcm::MAX_RISE` is
      48 (`ErrorKind::TooFarUp`), so the cook refuses a WAV below 1,000 Hz
      cooked to 48 kHz; `ldtk::LevelReader` reads a project's level files;
      BMFont's `max_entries` bounds a line's pairs, and counts the
      fallback glyph wherever its line is; `symbolicate` reads 1 MiB and
      1,024 frames, saying when it left any, escapes control characters
      as `\u{…}`, and runs cdb with `-sicv`.
    - The packer is not quadratic, so it is unchanged. In release, on an
      i7-11800H: 1,000,000 frames of 5 px pack in 0.27 s, of 5–20 px in
      0.89 s, and of 20–60 px in 1.14–1.43 s (96 pages); frames of
      20–300 px take 94 ms, 304 ms, 780 ms and 1.68 s for 8,000, 16,000,
      32,000 and 64,000 frames: doubling the frames about doubles the
      time.
    - LDtk, in a debug build: a level file of a project of 50,000
      definitions and 40,000 level files read in 1.1–1.3 times the time
      of a small project's, against 35 times when indexed for each file
      and 21 times with a search one by one; the test's bound is 5.
    - Tests changed for the behavior this task asks for: the resampler's
      `TooManyBytes` and exact-limit cases now rise from 8,000 Hz, not
      1 Hz, with the same expectations; BMFont's three limit tests use a
      `max_entries` of 9, not 1 or 2, as a font's lines have up to 9
      pairs, and expect exact fonts and positions; the cook's `too_long`
      WAV is 2,796,203 frames at 8 kHz, its old 1 Hz WAV now expects the
      rise's refusal, and `too_many_frames` became a test of its own, of
      a 179 MB WAV, about 9 s and 530 MB in a debug build; five crash
      tests expect the message indented; and `symbolicate`'s input test
      expects `cut: false`.
    - Planted bugs: the tests catch 29 of 30. The one left drops the
      cook's size check before reading, whose error the read's own bound
      of 512 MiB and a byte gives too, after reading. `symbolicate`'s
      notes are tested apart from the summary that prints them.
  - Split from M11.7 on 2026-12-07, the user's choice: what M11.7's review
    of the limits found in the cook and `cargo xtask symbolicate`, whose
    inputs are a developer's assets and the crash reports players send.
  - Depends: M11.3
  - Do:
    - The cook reads regular files only (`scan.rs` takes a FIFO, a socket
      or a device for a file, and a FIFO hangs the cook), each up to a
      size cap; the spec's figure for the memory of a sound's job made
      true, since chunks a WAV's reader skips can make its file 4 GiB.
    - The resampler, or the cook, refuses a rate that rises past a bound:
      `pcm::resample` takes any rate from 1 Hz, and music skips the
      game's size check, so a WAV of 1 Hz under `audio/music/` resamples
      to 512 MiB, about 110 s of work by the module's own speed
      (estimated, not run).
    - The LDtk reader builds its index of a project's definitions once,
      not once for each external level (`parse_level`, quadratic in the
      levels).
    - BMFont: the pairs of one line bounded, and the glyph limit not
      depending on where the `id=-1` line is.
    - The packer's time on 1,000,000 frames measured, and bounded if it is
      quadratic, as the review suspects.
    - `symbolicate`: a report's control characters replaced before it is
      printed; a cap near 1 MiB on a report (16 MiB today, untested) and
      on its frames; a panic message that cannot fake the `Backtrace:`
      line; and, on Windows, cdb told to ignore the PDB paths in a dump's
      modules (`SYMOPT_IGNORE_CVREC`), or shown not to need it, so that a
      hostile dump cannot send it to a network share.
  - Accept: each item above has a test that fails without its fix.
  - Verify: `cargo test -p nadir-cook -p nadir-codec -p xtask
    --all-features`; `cargo xtask cook`; on Windows, `cargo xtask
    symbolicate` on a dump whose module names a share (manual)

- [x] **M11.10 — assets and scene: budgets for decoded assets and prefab work**
  - Split from M11.8 on 2026-12-08, the user's choice: the two risks of
    M11.8's review that need more than a small fix.
  - Note (from M11.8, 2026-12-08, x86_64 Linux): the asset server's job
    channel and its result channels are unbounded, and its 1–4 workers
    decode every job queued whether or not the main thread takes the
    results. A QOI of one color, 8192 pixels a side, is about 1.08 MB on
    disk and 256 MiB decoded, so 64 such pages make 16 GiB if the main
    thread stalls (derived). A prefab's values are reflected again for
    each entity made of it: one of 1,000,000 integers took 77–88 ms and
    4 MB for each entity, in the test profile (measured), so a level of
    1,000 entities made of it needs about 4 GB and 80 s (derived).
  - Note (2026-12-09): the user chose the prefab work budget: a setting of
    `PrefabLibrary`, with a named default of 64 MiB, counted in the bytes
    of the value trees as ADR-0100 counts them (32 a value, 56 a member,
    and the bytes of each name and string), so that no API breaks and a
    game or a tool can raise it. The sandbox's prefabs are 1.0–1.4 KB
    each.
  - Note (2026-12-09, x86_64 Linux on an i7-11800H): built as the items
    say, with these results.
    - nadir-scene: `PrefabLibrary` counts each prefab's values once, when
      it adds the prefab (`Prefab::work`). An entity costs its chain's
      counts plus its overrides', and the entities of one `spawn`,
      `spawn_level` or `restore` share `work_budget()`, 64 MiB unless
      `set_work_budget` changes it. The entity that would pass it is
      refused before any of its values is made, with
      `PrefabError::OverBudget` (ADR-0102). At the default, 20 entities of
      a prefab of 100,000 integers, 64,002,460 bytes, spawn in 126–144 ms
      in the test profile and 32–44 ms in release, and the 21st is
      refused.
    - nadir-assets: the workers share a gate of `read_ahead()` places,
      twice the workers unless `set_read_ahead` changes it. A decoded
      file keeps its place until the main thread makes or drops it; the
      gate opens while the main thread waits in `finish_all_loads` or
      `load_now`, and closes when the server drops (ADR-0103, Proposed:
      the user has not reviewed it yet). With a read-ahead of 3, a test
      finds at most three decoded values alive, of ten loads and of ten
      reloads. In release, the load storm's 1,000 images of 64 × 64 pixels
      took 125 frames and 138–144 ms, against 5–8 frames and 7.5–11.3 ms
      before; the slowest finish fell from 0.77–1.56 ms to 0.09–0.21 ms.
    - 17 new tests: 6 in `crates/scene/tests/prefabs.rs`, 5 in
      `crates/assets/src/workers.rs` and 6 in
      `crates/assets/tests/server.rs`. Older tests changed only in how
      they call the changed internals: a worker's job takes a permit,
      `work` and `finish_now` take the gate, and the storage's tests build
      their results with a `decoded` helper. No assertion changed.
    - Of 36 bugs planted by hand at the two budgets, each applied and
      compiled, the tests catch all 36. Two were missed at first, an
      array's items left out of the count and a reload's place never
      given back, and the tests gained a prefab with strings, objects and
      arrays inside an array, and a reload made by a finish of no budget.
    - Left for later: whether the facade's `Loading` state (M9.1) raises
      the read-ahead while a level loads, measured on a level of the real
      game (ADR-0103's follow-up).
  - Depends: M11.8
  - Decide first: the value of the prefab work budget, and where it lives:
    a constant of nadir-scene, or a field of `Limits`, which breaks code
    that names every field.
  - Do:
    - nadir-assets: a bound on the decoded assets waiting for the main
      thread, such as twice the workers' count (about 2 GiB at 256 MiB
      each), without changing the `Asset` trait;
      `docs/subsystems/assets-and-codecs.md`.
    - nadir-scene: count each prefab's values once, and refuse a level or
      save whose entities' prefab chains and overrides take more than the
      budget, with a new `PrefabError` variant; an ADR;
      `docs/subsystems/scene.md`.
  - Accept: each has a test that fails without it; a stalled main thread
    holds at most the bound of decoded assets.
  - Verify: `cargo test -p nadir-assets -p nadir-scene -p nadir_engine
    --all-features`

- [ ] **M11.11 — documentation**
  - Note (from M9.6): the crash reports are in `crashes` in the data
    folder: on Linux `~/.local/share/<game>/crashes`, on Windows
    `%LOCALAPPDATA%\<studio>\<game>\crashes`, on macOS
    `~/Library/Application Support/<game>/crashes`.
  - Depends: M11.1
  - Do: a player-facing note on log, save and crash locations;
    `cargo doc --workspace --no-deps` with no warnings.
  - Accept: the docs build cleanly; the player note exists in the package.
  - Verify: `cargo doc --workspace --no-deps`

- [ ] **M11.12 — release-candidate dry run**
  - Note (2026-12-07): waits for M11.8 and M11.9 too, which were split
    from M11.7 that day, the user's choice.
  - Note (2026-12-08): waits for M11.10 too, split from M11.8 that day,
    the user's choice.
  - Depends: M11.2–M11.11
  - Do: work through the full release checklist in `docs/05-release.md`.
  - Accept: every checklist item is checked, with evidence linked.
  - Verify: the completed checklist (human sign-off)

**Exit criteria (M11):** CI produces signed, notarized packages for all
three OSes from a tag, and the release checklist is complete.

---

## M12 — Studio: the development GUI

The studio is a desktop GUI for making a game with the engine: it manages
a project's assets, edits its LDtk levels, launches the game as a demo
build, shows that build's diagnostics live, and files bug tickets with
screenshots into a folder. From M12.12 it is the core binary of a release,
beside the crates (ADR-0070, accepted on 2026-11-18; the user chose its
four open points that day: LDtk projects edited in the studio, this
milestone after M11, the demo as a release build with a `diagnostics`
feature, and the site's fonts baked as bitmap fonts).

**Note (2026-12-06, the user's choice, ADR-0097):** the studio is built
from Nadir's own code, as the rest of the engine is, and from none of
Cargobay's crates. Its look and layout are those of Cargobay, the user's
own integrated development environment (IDE), in place of the look
ADR-0070 took from jabbott.dev's stylesheet on 2026-11-18.

- It is built from the engine's own parts, with no third-party crates: a
  window of the facade, the immediate-mode UI of nadir-debug, the cook,
  the codecs. It never links the game: it runs the cook and the demo as
  processes, and talks to the demo over the child's pipes. Nothing leaves
  the machine: no network, no upload.
- **Its look is Cargobay's IDE style** (ADR-0097). Cargobay
  (<https://github.com/jabbott-iii/Cargobay>) follows jabbott.dev's
  dark "deep space" theme, with smaller type than the site's, as an IDE
  fits more into a window. The
  reference is Cargobay's `docs/subsystems/ui-and-theme.md` (its theme,
  `cargobay-dark`) and `docs/subsystems/editor.md` ("Shell layout"),
  read at its commit `8de6e96` on 2026-12-06. The studio takes their
  values and shares no code with Cargobay.
  - Layout: a title strip with a teal glow rule; an activity bar (a
    column of icons down the left edge) of the studio's pages (Assets,
    Levels, Demo, Tickets, Settings), each an outline icon with a
    tooltip; a side panel beside a splitter (a divider dragged to resize
    the panes on each side), with the page's list (assets by kind,
    levels, sessions, tickets); the
    main area, with what is open (an asset's preview, the level being
    edited, a ticket); a bottom panel of tabs (the demo's live log, the
    cook's output, problems such as broken references); a status bar,
    with the cook's and the demo's state as status dots and the
    project's path; and a command palette (a search field that finds
    any of the studio's commands by name and runs it). The side and
    bottom panels can be hidden.
  - Surfaces: background `#0b0c0d`, raised `#121517`, panels
    `rgba(16,19,21,0.78)` over the backdrop (`#14181a` solid, for menus
    and tooltips), slate `#29353a` and `#1b2326`; lines white at 8% and
    16%; the status bar `rgba(30,37,40,0.72)`.
  - Text `#eef2f3`, secondary `#b3bdc1`, muted `#7d898e`.
  - Accents: teal `#5ccbcb` (hover `#8fe5e5`, a wash at 10%, a glow at
    35%), the main one, for focus, links and selection; amber `#f2c200`
    for the one action that matters most; green `#3ddc97`, rust
    `#f09a4a` and violet `#a58cff` to tell kinds apart; red `#ff8a80`
    for errors.
  - Type: Saira for the UI, its body at 13 px and 1.5 line height,
    labels of buttons, chips and tabs at 12 px and weight 600, eyebrows
    (the small labels over a group) and table headers at 11 px;
    JetBrains Mono for paths, numbers and
    logs, at 12 px in the status bar.
  - Motifs: labels, buttons and panel tabs in capitals, letter-spaced;
    buttons as tiles in four kinds (ghost, teal, amber and slate): a
    panel's fill in a hairline border, with bracket corners in the
    button's accent color and a glow in one corner; panels
    with a hairline border, and bracket corners on the focused one, the
    palette and dialogs; section titles with a 3 px teal rule; a 2 px
    teal focus ring; status dots; jabbott.dev's backdrop behind an empty
    main area.

- [x] **M12.1 — studio: the crate, its window, theme and fonts**
  - Note (2026-12-06, the user's choice, ADR-0097): the theme takes
    Cargobay's values, and the shell Cargobay's layout in place of a
    sidebar of pages. The code stays Nadir's own.
  - Note (2026-12-11, the user's choice, ADR-0107): no longer waits for
    M11.12, the release-candidate dry run, which waits for a playtester,
    Windows, macOS and GitHub; it depends on the tasks that built what it
    uses. M12.12 still waits for M11.2.
  - Note (2026-12-11, the user's choices, ADR-0108): the studio draws
    nadir-debug's UI itself, without the facade's `dev` feature; the
    facade gives every
    build the frame's window events (`UiEvents`) and re-exports
    `user_dirs`; the studio keeps the window's size but not its place,
    which the backlog holds; the TrueType files are committed in
    `tools/studio/fonts/`; and the task stays one task, touching
    nadir-debug, the facade, the studio and xtask. The facade's
    `ScaleFactor` resource and its `GfxError` re-export were added
    during the task, and the user accepted them after reviewing it, so
    ADR-0108 is Accepted in full.
  - Note (2026-12-11): built as `docs/subsystems/studio.md` and "As built
    (M12.1)" in `docs/subsystems/debug-tools.md` describe: nadir-debug's
    theme (`Style`'s tokens, `TextStyle`, `LabelCase`), its areas,
    splitters, chords, tabs, tooltips, headings, eyebrows and painting,
    and its command palette; the `nadir-studio` library and program, its
    shell in Cargobay's layout, and `studio.json`; and the cook of
    `tools/studio/assets` into `target/cooked-studio`, by
    `cargo xtask cook` and CI's `cook` check. `cargo xtask cook --watch`
    watches `assets/` alone. The facade sets `ScaleFactor` as the window
    opens, since X11 reports the factor once and sends no event for it.
  - Note (2026-12-11): the fonts were baked by
    `tools/studio/make_fonts.py` with the system's FreeType 2.13.2: Saira
    1.101 and JetBrains Mono 2.304, at Cargobay's sizes, with no kerning
    pairs (the fonts keep their kerning in GPOS tables, which FreeType's
    kerning call does not read). The SIL OFL 1.1 texts are beside the
    TrueType files and the baked ones, and the cook warns on each run that
    it does not cook the two beside the baked fonts. No release holds the
    studio yet, so the release's notices are left to M12.12.
  - Note (2026-12-11): `cargo xtask ci` and `cargo xtask golden` passed
    on Linux with Mesa's llvmpipe; the 16 golden images before this task,
    `debug_window` among them, are unchanged. `studio_shell` and
    `studio_palette` were blessed after the session looked at them; a
    person should look at them before they are committed. The studio was
    run on XWayland under COSMIC and driven through X11 by the session,
    which looked at its captures; no person watched it. It opened in the
    theme, its palette, shortcuts, page icons and splitters worked,
    Ctrl+Q quit, and a second run reopened the last project with the
    bottom panel still hidden. Windows, where the studio should draw as
    the sandbox does, was not run; macOS has no OpenGL context yet
    (M2.7).
  - Note (2026-12-11): the tests caught 22 of 23 bugs planted by hand,
    each checked to apply and compile: 9 in nadir-debug, 11 in the
    studio, 2 in the facade's `UiEvents` and `ScaleFactor`, and 1 in
    xtask's cook. Two outline and bracket bugs, and an off-by-one beside
    them, were caught only after the tests gained a check of each. The
    one missed cannot change what the studio does: a click on the shown
    page's icon with the side panel hidden asks to show that page, and a
    toggle in its place shows the panel on the same page.
  - Note (2026-12-11): left out of the look until a task needs each:
    jabbott.dev's backdrop behind an empty main area (the panels and the
    status bar are the solid colors that Cargobay's translucent ones make
    over its background), the buttons' four kinds and their glow, and an
    ellipsis for a path too long for the side panel, which is cut at the
    panel's edge. The UI draws at the window's scale factor, or the
    settings' UI scale, so at a factor of 1.5 or 2 the fonts, baked for
    1, are scaled.
  - Depends: M7.1, M7.6, M9.3
  - Do:
    - `tools/studio`, package `nadir-studio`, in layer 6, with its row in
      the dependency matrix (the facade, nadir-debug, nadir-codec,
      nadir-core) and its line in `AGENTS.md`'s workspace map. The cook,
      in the same layer, runs as a process.
    - The UI outside `dev`: the facade's debug UI is `dev` only, and the
      studio ships as a release build. Let an app draw nadir-debug's UI in
      a release build without hot reload, placeholders or the engine's
      own debug windows (an ADR), and keep the shipped game's tree free of
      it (`cargo xtask release-no-dev`).
    - A theme for nadir-debug's UI: its colors, fonts, type sizes,
      spacing, bracket corners and its widgets' states as tokens, the
      engine's present look the default; the studio's from Cargobay's
      look above.
    - Saira and JetBrains Mono baked to bitmap fonts at the type's sizes
      above with a BMFont-compatible generator (ADR-0012 keeps fonts in
      such tools), cooked by the font pipeline (M7.1), their SIL OFL 1.1
      text beside them and in the release's notices.
    - The shell in the layout above: the title strip, the activity bar,
      the side and bottom panels beside splitters, the status bar and
      the command palette, as widgets of nadir-debug's UI, which the
      later tasks fill with each page's content; the window's place, the
      panels shown and the last project kept across runs.
  - Accept: the studio opens a window in the theme; golden images of its
    shell, and of the shell with the command palette open; the default
    theme leaves every existing golden image as it is; no third-party
    crate and no Cargobay crate; the shipped game's tree has no studio
    UI.
  - Verify: `cargo xtask ci`; `cargo xtask golden`; `cargo run -p
    nadir-studio`, looked at (manual)

- [x] **M12.2 — codec, cook and xtask: the cook's report, `--check` and `--watch`**
  - Note: built as ADR-0109 describes. nadir-codec's `cook_report`,
    version 1: seven records (`report`, `start`, `job`, `skipped`,
    `warning`, `failed`, `end`), four kinds, four states and 14 roles, a
    line of at most 16 MiB, and paths that `cook_report::is_path` takes.
    nadir-cook: `check`; `JobState` (fresh, cooked, stale);
    `JobReport::kind` and `inputs`; `CookError::file`; the command's
    `--check`, `--report` and `--watch` (`tools/cook/src/main.rs`,
    `records.rs`, and `watch.rs`, moved from `xtask/src/watch.rs` with its
    two tests).
  - Note: a job whose name, or a file it reads, is not a path the report
    takes (a data file named `x..jsonc` makes the job `data/x.`) is a
    warning in the report in place of its `job` line, and so is a file not
    cooked whose name is not one, in place of its `skipped` line.
  - Note: the watch cooks a file as it is when two looks in a row, 100 ms
    apart, see it the same, so a save that stalls that long halfway is
    cooked half written, which can fail, and cooked again once whole
    (ADR-0042's design). The first run of the command's tests after a
    build, under memory and disk pressure, hit it once, and a writer that
    truncates, waits 0.5 s and writes reproduces it: a failed run, then a
    good one. The tests replace a file by a rename, as many editors save.
  - Note: verified on 2026-12-13 on Linux (x86_64, Mesa's llvmpipe):
    `cargo test -p nadir-codec -p nadir-cook -p xtask --all-features`
    passed; `cargo xtask fuzz-smoke --target cook_report` tried 1,317,679
    inputs in 60 s, with no finding; `cargo xtask cook` cooked, and
    `nadir-cook --check` then found all 19 of the sandbox's jobs up to
    date; `cargo xtask cook --watch`, with `data/prefabs/gem.jsonc` edited
    and put back, cooked the prefab and the field 0.12 s after the edit was
    seen and 0.13 s after it was put back, and stopped on SIGINT, as with
    Ctrl+C; `cargo xtask ci` passed. Planted bugs: the tests caught
    16 of 16.
  - Split from M12.4 on 2026-12-13, the user's choice (ADR-0109): the
    cook's side of M12.4's job states, which the studio reads in M12.3. It
    touches nadir-codec, nadir-cook and xtask; the user moved the studio's
    Cook tab to M12.3 the same day, to keep it to three crates.
  - Depends: M5.14
  - Do:
    - nadir-codec: `cook_report`, the report's format, version 1: a line
      of JSON for each record (the report's version; a run's start; a
      job's name, kind, state and source files with their roles; a file
      not cooked; a warning; a failure's file and message; a run's end),
      its writer, and its reader, which checks each line as untrusted
      input; `docs/subsystems/assets-and-codecs.md`.
    - nadir-cook: `check`, a run that writes nothing and says which jobs
      are stale; `JobReport`'s state, kind and inputs; the options
      `--report`, `--check` and `--watch`, which moves from xtask with its
      tests; a failed cook in a report followed by a check, the job that
      reads the failure's file marked failed.
    - xtask: `cargo xtask cook --watch` runs `nadir-cook --watch`; the
      fuzz target `cook_report`, with seeds, in CI's smoke and the nightly
      workflow.
  - Accept: a report of the sandbox's assets names every job with its
    source files and their roles; a check writes nothing and says which
    jobs are stale; a failed cook's report names the failure's file and
    message, the job that reads it, and the other jobs' states; the
    watch's report has a run for each change; every line the cook writes
    reads back as the record written, and malformed lines are refused;
    hand-made lines beside the tests, and a fuzz target.
  - Verify: `cargo test -p nadir-codec -p nadir-cook -p xtask
    --all-features`; `cargo xtask fuzz-smoke --target cook_report`;
    `cargo xtask cook`; `cargo xtask cook --watch`, run with a source
    edited and put back (manual); `cargo xtask ci`

- [x] **M12.3 — studio: a project, its cook and its assets**
  - Note: built as `docs/subsystems/studio.md` describes ("The project",
    "The cook", "The asset list", "Importing a file", "Broken
    references"), in `tools/studio/src/`: `project.rs`, `browser.rs`,
    `cook.rs`, `report.rs`, `catalog.rs`, `import.rs` and `references.rs`,
    with the shell's Command+O, Command+I and Command+R. It touches the
    studio alone.
  - Note: conventions chosen. A project is a folder with an `assets`
    folder, cooked into its `target/cooked/` and packed into
    `target/cooked/game.kpak`, as `cargo xtask cook` lays out the
    workspace. The cook is `nadir-cook` beside the studio's program, or
    else the workspace's `target/release/nadir-cook`, or else the one on
    the `PATH`; its standard error is the studio's, and stopping it kills
    it. A first line that is not the report's version line stops the
    cook. A run that fails before it lists jobs keeps the last list.
  - Note: verified on 2026-12-13 on Linux (x86_64, Mesa's llvmpipe):
    `cargo test -p nadir-studio --all-features` passed, 78 tests, among
    them the real cook on a project of its own (its first run, an imported
    PNG cooked into the atlas, a data file failing the run with its file
    and message, the fix, a restart and its stop). `cargo run -p
    nadir-studio -- --project .` ran on XWayland, driven through X11 by
    the session, which looked at its captures; no person watched it. All
    35 of the sandbox's files were accounted for: 27 assets listed in
    eight kinds, and 8 parts of others (four Aseprite sheets, a font page
    and three sidecars). A planted `data/bad.jsonc` failed the run, shown
    with its file and message in the Cook tab and as "cook failed" in the
    status bar. `Flower.png`, imported as `sprites/Flower.png`, became
    `sprites/flower.png` and was cooked into `atlas/sprites.kbj`. A
    sprite and a clip renamed in `data/prefabs/gem.jsonc` were both listed
    in the Problems tab. Ctrl+Q stopped the cook. The sandbox's assets
    were put back and cooked again.
  - Note: `studio_shell` and `studio_palette` were blessed again after
    the session looked at them: only the side panel's empty text, now
    "No assets folder here.", and the status bar's "cook idle: no assets
    folder" changed. A person should look at them before they are
    committed. The other 16 golden images are unchanged.
  - Note: the tests caught 19 of 20 bugs planted by hand, each checked to
    apply and compile; a test of the project's page was made stricter
    after the first round, as the studio starts on Assets. The one missed
    is the import's check, just before its rename, that nothing took the
    name since it was checked: a race with another writer, which no test
    of one thread reaches.
  - Note: limits left as they are. The studio's text does not wrap, so a
    long line is cut at its panel's edge. The import form does not know
    the cook's own rules, such as an image at the root of `assets`, which
    the cook then fails on (ADR-0109 keeps those rules in the cook). A
    debug studio runs the debug cook beside it, which packs slowly, so
    broken references show some seconds after a change. A folder with
    any folder named `assets` in it, `crates/` among them, is marked as a
    project. A level's overrides, tile sets and music are not checked.
  - Note: Windows and macOS were not run; Clippy type-checked the studio
    for both (`--target x86_64-pc-windows-msvc` and
    `aarch64-apple-darwin`). CI's `cargo xtask ci` runs the real cook's
    test on both. On Windows the studio and the cook are
    console programs, so the cook shares the studio's console; if M12.12
    ships the studio as a windowed program, starting the cook needs
    Windows's flag for no console window, from nadir-platform. macOS draws
    no window until its OpenGL context lands (M2.7).
  - Split from M12.4 on 2026-12-13, the user's choice (ADR-0109): the
    project, the cook's job states, the asset list, importing and broken
    references; the user moved the Cook tab here from M12.2 the same day.
  - Depends: M12.1, M12.2
  - Do:
    - Open a game's project: its `assets/`, its cooked output and its
      package, through a file browser of the studio's own (Linux has no
      native file dialog without a third-party library).
    - Run `nadir-cook --watch --report` on the project as a child
      process, read its report (`nadir_codec::cook_report`), and show each
      job's state (up to date, stale, failed with its file and message)
      in the Cook tab and the status bar; restart it for another project,
      and stop it as the studio quits.
    - Assets by kind (sprites and Aseprite exports, tile sets, sounds,
      music, fonts, prefabs, data files, LDtk projects), from the report's
      jobs, their inputs' roles and the files not cooked.
    - Import a file into `assets/` under the cook's path rules (lowercase,
      `/`, no `..`, no names that collide by case).
    - Broken references, by the engine's own fields: a prefab's `Sprite`
      atlas and sprite, its `Animator` clip, and the prefab an LDtk entity
      names, each checked against the cooked output.
  - Accept: the sandbox's project opens, every asset listed by kind; a
    cook failure shows its file and message; an imported PNG is cooked
    into the atlas; a planted broken reference is listed.
  - Verify: `cargo test -p nadir-studio`; `cargo run -p nadir-studio --
    --project .` with the sandbox (manual)

- [x] **M12.4 — studio: previews of a project's assets**
  - Note (2026-12-13, the user's choice, ADR-0109): split in three, as it
    would have touched the studio, nadir-cook, nadir-codec, xtask,
    nadir-debug and the facade. M12.2 takes the cook's report, `--check`
    and `--watch`; M12.3 the project, the cook's job states, the asset
    list, importing and broken references. This task keeps the previews,
    under a new title (it was "studio: projects and assets"), and now
    waits for both.
  - Note (2026-12-13, the user's choices, ADR-0110): the studio reads a
    project's cooked files through an asset server of its own, below a
    hidden `.project/` folder, with no change to the facade; nadir-debug
    gains `Ui::paint_image`; an LDtk project's preview is a summary of
    its levels, and drawing them is left to M12.6.
  - Note: built as `docs/subsystems/studio.md` describes ("Previews"), in
    `tools/studio/src/`: `files.rs` (the asset server's source, reading
    the project's cooked files below `.project/`), `preview.rs` (one
    preview a kind) and the shell's clickable asset list; the catalog
    keeps the job each asset's preview reads, and the cook counts the
    runs that ended, on which the preview opens again. nadir-debug gains
    `Ui::paint_image` and `Frame::scroll_area_to_top`
    (`docs/subsystems/debug-tools.md`, "As built (M12.4)"). It touches
    the studio and nadir-debug alone; the facade is unchanged.
  - Note: conventions chosen. Previews load in the asset server's
    transient scope, let go when the preview changes or another project
    opens. A sprite or tile set is drawn at the largest whole zoom that
    fits, up to 16, and a font at a whole zoom up to 4. A sound's
    waveform is 256 columns, a data file at most 2,000 lines, a value at
    most 160 characters. Sounds play on the effects bus, music on the
    music bus, looped, each stopped with a fade of 50 ms. A prefab's
    engine components are made from the file through reflection, as a
    check, with no game set-up: the engine's `Sprite`, `Animator` and
    `Collider`, reflected as whole values (ADR-0038), show the file's
    members and say how far they were checked.
  - Note: verified on 2026-12-13 on Linux (x86_64, Mesa's llvmpipe):
    `cargo test -p nadir-studio --all-features` passed, 112 tests, among
    them every asset of a copy of the sandbox's `assets` folder, cooked
    by the real cook, listed in eight kinds and previewed with no error
    (the textures read and decoded; a test has no GPU to make them on).
    `cargo run -p nadir-studio -- --project .` ran on XWayland, driven
    through X11 by the session, which looked at its captures; no person
    watched it or heard it. A sprite and its clips (the person's walk
    playing frame by frame), the tile set under its 16 × 16 grid, a
    sound's waveform and **Play**, music, the menu font's glyphs, a
    prefab's components, the prompts' data file and the field's level
    were each shown; a file the cook skips, renamed into `assets/`,
    reopened the preview shown when its run ended, was listed and
    previewed as not cooked, and closed its preview when removed. Sound
    went to ALSA's null device (`NADIR_ALSA_DEVICE=null`). The run found
    two bugs, both fixed with tests: a preview opened where the one
    before was scrolled to, and a font's negative BMFont size was shown
    as it is written. Ctrl+Q stopped the cook; the workspace's cooked
    files were unchanged.
  - Note: the tests caught 20 of 20 bugs planted by hand, each checked
    to apply and compile, after one test was added: in the first round,
    a sound left playing when another preview took its place was
    missed, which the end-to-end test now checks through the test app's
    own mixer. The golden images are unchanged.
  - Note: limits left as they are. A level is summarized, not drawn
    (M12.6 draws it). A game's own components are shown as the file
    gives them, unchecked, as the studio does not link the game. A
    preview opened again by a run starts its clip over, on the first
    tab, and stops what it played. A level file below the project's
    folder by its path may still be a link to elsewhere. The folder
    browser keeps the main area's scroll from one folder to the next.
  - Note: Windows and macOS were not run; Clippy type-checked the studio
    and nadir-debug for both (`--target x86_64-pc-windows-msvc` and
    `aarch64-apple-darwin`). CI's `cargo xtask ci` runs the end-to-end
    test on both. macOS draws no window until its OpenGL context lands
    (M2.7).
  - Depends: M12.1, M12.2, M12.3
  - Do:
    - Previews of the assets M12.3 lists: a texture, a clip playing, a
      sound through the mixer, a prefab's fields through reflection.
  - Accept: every asset of the sandbox's project is previewed.
  - Verify: `cargo test -p nadir-studio`; `cargo run -p nadir-studio --
    --project .` with the sandbox (manual)

- [x] **M12.5 — codec and xtask: the LDtk writer**
  - Note (2026-12-13, the user's choices, ADR-0111): split from M12.6,
    which would have touched nadir-codec, xtask, the studio and
    nadir-debug. This task takes M12.6's LDtk writer, its round trip and
    its fuzz check; the user chose the round trip byte for byte, the
    values of the fields that LDtk's definitions declare, and refusing to
    edit the IntGrid of auto-layer rules.
  - Note (2026-12-13): built as ADR-0111 and the spec's "LDtk writer"
    say: `ldtk::Writer` (`new`, `project`, `entity`, `resize`, `write`,
    which returns `Written`), over `json::parse_spans`, inside the crate.
    The reader now reads a layer's own offset, `pxOffsetX` and
    `pxOffsetY`, as `LayerInstance::own_offset` (0 when left out; an
    `i32` when there), which a level's size needs; `ldtk::ErrorKind` has
    15 kinds more, for the writer's refusals; `TilesetDef::tile_source`
    and `TileInstance::new` place a tile as LDtk does. A level with a
    layer that auto-layer rules make tiles of or read is not resized.
  - Note (2026-12-13): fixtures `writer.ldtk`, `writer_apart.ldtk` and
    `writer_apart/0000-Cave.ldtkl`, from `make_vectors.py` in LDtk's
    layout; both projects are `ldtk` seeds too (4 projects and 2 level
    files). `tests/ldtk_writer.rs` has 27 tests, and writes back the
    vectors and the sandbox's `field.ldtk` byte for byte. Of 20 bugs
    planted by hand in the writer, each applied and compiled, the tests
    caught 19; the one missed, the separator of an IntGrid list that was
    empty and gets cells, now has a test that catches it. The tests found
    a bug: a level made fewer rows sent its layers with no tiles to the
    tiles' path, which refused them. `cargo xtask fuzz-smoke --target
    ldtk` on the final code: 266,857 inputs in 60 s, the slowest 7.5 ms,
    no finding.
  - Depends: M5.7
  - Do:
    - `ldtk::Writer` in nadir-codec, beside the reader: a project, read
      as `ldtk::parse_project` reads it, whose levels are written back
      with their edits into the project's text or their level file's,
      replacing only the text of what changed (ADR-0111;
      `docs/subsystems/assets-and-codecs.md`, "LDtk writer"). The edits:
      a tile layer's tiles, an IntGrid's cells, entities placed, moved
      and deleted, the values of their fields, and a level's size; with
      the members LDtk reads, and the `__` members the reader reads, as
      LDtk 1.5.3 computes them (`ldtk::VERSION`).
    - The JSON parser records where each value is in its text, for the
      writer.
    - The `ldtk` fuzz target checks that each input that reads is
      written back unchanged with no edit, and that an edit of it reads
      back as made.
  - Accept: a project and a level file read and written with no edit are
    the same bytes; each edit reads back through the reader as made, with
    LDtk's own members beside it; each edit the writer refuses names
    where and why; the reader and writer agree on every fuzz input that
    reads; fixtures beside the tests.
  - Verify: `cargo test -p nadir-codec`; `cargo xtask fuzz-smoke --target
    ldtk`

- [ ] **M12.6 — studio: editing LDtk levels**
  - Note (2026-12-13, the user's choices, ADR-0111): split. M12.5 takes
    the LDtk writer, its round trip and its fuzz check, and this task now
    waits for it. Reloading a saved level into a running demo moves to
    M12.9, which launches the demo; until then, the cook the studio runs
    cooks the saved level again, and a `cargo dev` game reloads it
    (M5.17). The user chose too: the studio edits the values of the fields
    an entity's LDtk definition declares, and places only entities of the
    project's definitions, leaving new definitions to LDtk; and it does
    not edit an IntGrid layer with auto-layer rules, or one that an
    auto-layer with rules reads, which LDtk edits.
  - ⏳ needs a person with LDtk: in the studio, edit the sandbox's field
    (a tile painted, a collision cell set, an entity placed and moved, the
    level resized) and save it, then open `assets/levels/field.ldtk` in
    LDtk 1.5 and check that it opens with the edits; put the file back
    after. Then tick this task.
  - Note: built as `docs/subsystems/studio.md` describes ("Editing
    levels"), in `tools/studio/src/levels.rs` (a level opened, its edits,
    undo, redo and saving), `levels/edit.rs` (the edits on the LDtk
    reader's layers), `levels/canvas.rs` (the level drawn and the
    pointer's strokes), `levels/inspector.rs`, and the shell's Levels
    page and four commands (save, undo, redo, delete). nadir-debug gains
    `Ui::pointer`, `Ui::wheel` and `Ui::content_width`
    (`docs/subsystems/debug-tools.md`, "As built (M12.6)"). It touches the
    studio and nadir-debug alone; the facade and nadir-codec are
    unchanged.
  - Note: conventions chosen. Undo keeps whole levels, for the last 100
    edits. Each edit is written once by the writer, not to disk, before
    it is kept, so an edit it refuses is taken back at once: on the
    sandbox's field (267 KB, Intel Core i7-11800H, Linux), 0.17 ms in a
    release build and 0.63 ms in a debug build. Snapping to the grid is
    on at first, and a snapped drag moves by whole cells. A tile is
    painted unflipped and opaque. Entities are drawn as boxes about their
    pivots, and IntGrid values and entities in six colors of the theme's,
    not LDtk's. A save over a file changed on disk is refused, and
    **Reload** loses the edits. The inspector is 330 units wide, which
    fits a tile layer's five tools in a row.
  - Note: verified on 2026-12-13 on Linux (x86_64, Mesa's llvmpipe):
    `cargo test -p nadir-studio` passed, 154 tests, among them the
    sandbox's field, in a copy of its `assets` folder cooked by the real
    cook, opened, a cell of its collision grid made solid and saved, and
    the cook's next run cooking it solid. The studio ran on the workspace
    beside a `cargo dev` sandbox, both on XWayland, driven through X11 by
    the session, which looked at its captures; no person watched. Four
    wall tiles painted beside the start, then a rock placed and a tree
    dragged two cells, were each saved and shown by the running sandbox
    in a capture four seconds after the save (its log:
    `levels/field.klvl: reloaded`, with 67, then 71 and 72 entities); undoing all three edits and saving gave
    `assets/levels/field.ldtk` its bytes back, and `cargo xtask cook`
    the workspace's cooked files theirs. The run found two bugs, both
    fixed with tests: the level's width and height fields shared one
    identity, so the width could not be typed in, and the inspector's
    wrapped notes ran past its padding, measured against its bounds,
    which `Ui::content_width` replaces. It showed a tile layer's fifth
    tool cut off, and an entity with no fields saying nothing of its
    prefab; the inspector is wider now, and names the prefab.
  - Note: the tests caught all 19 of the bugs planted by hand that
    remained meaningful, each checked to apply and compile, after three
    tests were added: in the first round, a drag rounded down, a pivot at
    an entity's far edge left out of its cell, and a fit's offset not on
    a whole pixel were missed. Of 21 planted, one hit a check that could
    never fire (redo's bound: undo and redo hold at most 100 levels
    between them), which is removed, and one did not plant the bug it
    meant; its replacement is caught. The golden images are unchanged.
  - Note: limits left as they are. The studio cannot ask about edits not
    saved when its window is closed from outside it (the close button or
    the system), as the facade ends the loop at once; Command+Q asks.
    An entity is placed where the press is and a drag after it does not
    move it. LDtk's own colors for values and entities are not read.
  - Depends: M12.4, M12.5
  - Note (from M12.5): make a `Writer` of each file's text as it is now
    for each save, and new entities with `Writer::entity`, a level's size
    with `Writer::resize`. The writer refuses, naming where: string
    values with a backslash, a quote or a line break (a `Multilines`
    field keeps one line); fields of arrays, colors, points, entity
    references and tiles; and any resize of a level with a layer of
    auto-layer rules. `write` does not check that an entity is inside its
    level.
  - Note: ADR-0070 replaces ADR-0012's "no custom level editor": the
    studio edits LDtk projects, which LDtk still opens.
  - Do:
    - Editing, written through M12.5's writer: tile layers (paint,
      erase, fill, pick), the IntGrid that the collision grid comes from,
      entities (place, move, delete, the values of their fields beside
      the prefab's own through the prefab registry), a level's size; undo
      and redo; saving writes the files, which the studio's cook cooks
      again.
  - Accept: the sandbox's field opens, is edited and saved, LDtk opens the
    saved file, and the cooked level shows the change in the game (a
    `cargo dev` sandbox reloads it).
  - Verify: `cargo test -p nadir-studio`; an edit opened in LDtk, and
    seen in a running `cargo dev` (manual)

- [x] **M12.7 — codec and xtask: the diagnostics channel's format**
  - Split from M12.8 on 2026-12-14, the user's choice (ADR-0113): M12.8
    would have touched six crates. This task takes its format, the
    fixture, the documented subset and the fuzz target; M12.8 keeps the
    feature, the checks, the metrics and the channel's threads.
  - Note (2026-12-14): built at version 1, as
    `docs/subsystems/assets-and-codecs.md` ("The diagnostics channel")
    describes. The vectors hold 18 lines of a game's and 15 of a
    studio's; `crates/codec/tests/diagnostics.rs` has 22 tests, and the
    module 5 of its own. Of 23 bugs planted by hand in the module, each
    applied and compiled first, the tests caught 23. The fuzz target's
    seeds are the two vectors, a JSONC file with `\r\n` lines and members
    out of order, and 14 lines both readers refuse, each with a pair of
    reasons of its own. A run of 60 s with the default seed, on this x86_64
    Linux machine under the nightly's 4 GiB cap, tried 743,148 inputs
    with no finding, the slowest 13.9 ms. The module's `Members` helper
    is a copy of the cook report's, not shared, as each gives its own
    format's error.
  - Depends: M12.2
  - Do:
    - `nadir_codec::diagnostics`, version 1: lines of JSON, as the cook's
      report is (ADR-0109). The game's records (`diagnostics`, `log`,
      `finding`, `metrics`, `dropped`) and the studio's (`studio`,
      `category`, `check`, `log`), each with a writer that gives one line
      and a reader that checks one (ADR-0113;
      `docs/subsystems/assets-and-codecs.md`, "The diagnostics channel").
    - Test vectors written by hand: a game's session with every record,
      category and level, and a studio's settings.
    - The fuzz target `diagnostics`, with seeds, in the nightly workflow.
  - Accept: each vector's line reads as its record and is written back as
    the same line; each refusal names its member and kind; every record
    within the format's limits fits one line; the fuzz target finds
    nothing.
  - Verify: `cargo test -p nadir-codec -p xtask`; `cargo xtask fuzz-smoke
    --target diagnostics`

- [x] **M12.8 — engine: the `diagnostics` feature and its report channel**
  - Note (2026-12-14, the user's choices, ADR-0113): split. The format,
    its fixture, its documented subset and its fuzz target are M12.7's.
    The user also chose that a diagnostics build counts allocations (the
    facade's `diagnostics` turns on nadir-platform's `dev`, the counting
    allocator alone), that each check sends at most one record a second
    (the first fault of the second and how many it found), and that a
    failed asset shows its placeholder. `App::add_diagnostic` exists only
    with `diagnostics`, and the log's records come through
    `nadir_core::log::since`. A voice stolen needs a count in
    nadir-audio's `AudioStats`.
  - Note (from M12.7): `diagnostics::write` refuses a `message` over
    8 KiB (`MAX_MESSAGE_BYTES`) and a log `target` that
    `settings::is_module_path` does not take, so the game cuts a long
    message, at a character's boundary, before it writes it. The log
    macros' targets are `module_path!()`, which the format takes, but
    `nadir_core::log::__log` is public and takes any text, so the channel
    decides what to do with a record whose target it refuses. `Metrics`
    is `#[non_exhaustive]`: it is built from `Metrics::default()`.
  - Note (2026-12-14): built as `docs/01-architecture.md` ("Demo builds:
    the `diagnostics` feature") describes, in
    `crates/engine/src/diagnostics.rs` and its folder. Choices made here:
    - The checks run only while a channel is connected: `App::run`
      connects the standard output and input, and
      `App::connect_diagnostics(capacity)` connects a test's or a tool's
      channels. Every check starts on, and every category at `info`.
    - A second is the sum of the frames' `elapsed`, not the wall clock,
      so tests are exact; a long frame carries at most half a second into
      the next.
    - A log record's `tick` is the ticks run when it was written, and a
      record whose target the format refuses goes out as `unknown`.
    - One check more than `Do` lists, `parent_chain_too_long`: a chain of
      more than 8 parents, which the engine leaves where it is, as it
      does a loop.
    - `tick_over_budget` uses 4 ms, the budget for 5,000 entities;
      `frame_hitch` the longer of 20 ms and one and a half frames of
      `Config::frame_rate_limit`.
    - nadir-audio counts stolen voices (`AudioStats::stolen`), only those
      still sounding: a field added to a public struct, which breaks a
      struct literal of it (ADR-0113).
    - `cargo xtask bench` runs two builds of nadir-bench, the user's
      choice: one without its `diagnostics` feature for every benchmark
      but the `diagnostics_*` ones, and one with it for those, which need
      it and add their results to the report (`--append`). The feature's
      counting allocator made `json_parse` take 11% longer when every
      benchmark ran with it (`docs/04-quality.md`).
    - `release-no-dev` now reads the features in the sandbox's tree and
      fails on the facade's `dev` or `diagnostics`, or nadir-platform's
      `dev`.
  - Note (2026-12-14): 48 tests in the module, one per check with exact
    findings (a planted loop, a dead parent and a chain of 9 parents
    among them), and `crates/engine/tests/diagnostics.rs`, whose steady
    frames with every check at work allocate nothing; a finding sent at a
    second's end allocates its name and message, 2 allocations. Of 26
    bugs planted by hand in the module, the mixer's count and
    `release-no-dev`, each applied and compiled first, the tests caught
    26. Measured in release mode on this x86_64 Linux machine:
    `diagnostics_tick_5k` 2.38 ms against `facade_tick_5k` 2.37 ms, and
    `diagnostics_frame_10k` 384 µs against `facade_frame_10k` 352 µs;
    later runs, on the machine busier, are in `docs/01-architecture.md`
    ("What the checks cost"). The sandbox's demo build ran on Linux and
    wrote lines that each parse (M12.9's note). Its tick timing is real
    time, so a busy machine makes `tick_over_budget` find ticks: the
    tests turn it off but in its own, which feeds it durations.
  - Note (2026-12-27): a game that printed froze in a demo build. The
    writer held the standard output's lock from `App::run` to the game's
    end, so the game's first `println!` waited for it until then. It now
    locks the output for one line at a time. What a game may print is in
    the docs of `nadir::diagnostics`, "What the game prints".
  - Depends: M9.6, M12.7
  - Do:
    - A facade feature, `diagnostics`, apart from `dev`: the demo build is
      a release build with it. A shipped game has none of it, checked as
      `release-no-dev` checks `dev`.
    - Checks the engine runs, each on or off, with a level (info, warn,
      error) and a category the studio sets while the demo runs: runtime
      inconsistencies (a `Transform` or `Velocity` that is not a number,
      an entity outside the level), broken hierarchy (a `Parent` that is
      dead, or a chain of parents that loops), assets (a placeholder
      shown, a sprite with no texture, an animator's clip missing),
      timing (a tick over its budget, a frame's hitch), audio (an
      underrun, a voice stolen), paths not found, and the game's own
      checks (`App::add_diagnostic`).
    - Metrics sampled each second: tick and frame times, entities, draw
      calls, sprites, voices, allocations a frame.
    - The channel: records of a versioned format of our own (with the
      log's records) written to the child's stdout, the studio's settings
      read from its stdin; bounded, so a slow reader costs the game drops,
      counted, never a stall.
  - Accept: a test for each check, a planted broken hierarchy among them;
    a steady tick with every check on allocates nothing; the channel
    writes M12.7's format; the cost of the checks is benchmarked.
  - Verify: `cargo test -p nadir_engine --features diagnostics`; `cargo
    xtask bench diagnostics`

- [ ] **M12.9 — studio: launching the demo and its live log**
  - Note (2026-12-13, the user's choice, ADR-0111): from M12.6, a level
    saved in the studio reloads into the demo it launched, as a
    `cargo dev` game reloads a level whose cooked file changes (M5.17).
  - Note (2026-12-14, the user's choices, ADR-0114): split. The reload of
    a saved level into the running demo moves to M12.10, which makes
    demo builds run M5.17's hot reload of the assets. The user chose too:
    the studio builds the package whose manifest says
    `[package.metadata.nadir] demo = true` (the sandbox's gains it),
    found with `cargo metadata`; and with `diagnostics`, the facade takes
    the folder in `NADIR_ASSETS` over `Config::assets`, which the studio
    sets to the project's `target/cooked`.
  - Note (from M12.8): run the sandbox's demo build with `cargo run -p
    sandbox --release --features diagnostics`, after `cargo xtask cook`.
    Its standard output carries the channel's lines alone: the log goes
    to standard error and `nadir.log`. Run for 4 s on December 14, 2026,
    it wrote 18 lines, each of which parses, and a `log` setting on its
    standard input for the target `sandbox`, at `warn`, stopped that
    target's info records. Its reader refuses each line before the
    studio's `studio` line, so the studio writes that line first. A
    record the game has no room for is dropped, not waited on, so the
    studio reads the output as it comes. A demo build has no hot reload,
    which is `dev`'s alone (M5.17): the level saved in the studio that
    this task reloads into the running demo needs it in `diagnostics`
    builds too, or another way.
  - Note (2026-12-14): built on Linux as "The demo" in
    `docs/subsystems/studio.md` describes; the Windows and macOS builds
    type-check (`cargo clippy --target`). The tests' stand-in demo is a
    Rust program of no dependencies that they write under
    `target/tmp/nadir-studio-stand-in` and build the way the studio builds
    a project's demo, through `cargo metadata` and `cargo build`. An
    example of nadir-studio cannot stand in: `cargo test` only
    type-checks examples, so it runs a stale program or none. The
    studio's library has 199 tests, 43 of them the demo's; they take
    about 3 s once the stand-in is built.
  - Note (2026-12-14): checked by hand on Linux, on an Intel Core
    i7-11800H with Mesa's llvmpipe. F5 found the marked `sandbox`, built
    it and launched it, and its log records and metrics arrived live; it
    logged that it read `target/cooked` from `NADIR_ASSETS`. The sandbox
    finds no faults at its menu, so its process was paused for 1 s
    (`SIGSTOP`, then `SIGCONT`) to make a frame hitch, and a
    `timing/frame_hitch` finding arrived. With `timing` switched off, a
    second pause sent none while the log and metrics went on, and
    switched on again, a third sent one. Command+F5 stopped the demo; a
    `SIGKILL` from outside showed "demo killed" and "signal: 9
    (SIGKILL)"; and the first run's saved session reopened with its
    findings. The check found two flaws, both fixed: the Log tab's filter
    names sat beside the next filter, and this run's file was listed
    twice. The sandbox also reported hitches of 307 ms and 3,207 ms with
    no pause, likely while its window was hidden behind the studio's,
    which can hold up a swap with vsync on.
  - Note (2026-12-14): 14 bugs planted by hand, each applied and
    compiled, one at a time; the tests caught 13. The 14th removed a
    check that a part of an entity query is not empty, which
    `str::parse` refuses anyway, so the check was removed.
  - Depends: M12.4, M12.8
  - Do:
    - Build the project's demo (`--release --features diagnostics`) where
      a toolchain is present, or run the demo build shipped beside the
      studio; launch it as a child process on the project's assets; stop
      and restart it.
    - The live log: the demo's records and log filtered by level,
      category, entity and text; a category or threshold changed in the
      studio reaches the running demo; metrics as graphs; a demo that
      exits or crashes reported with its code and M9.6's crash report.
    - Each run's records saved as a session in the project.
  - Accept: the sandbox's demo launches from the studio and its records
    arrive live; a category switched off stops arriving; a demo killed is
    reported; a saved session reopens.
  - Verify: `cargo test -p nadir-studio` (with a stand-in child
    process); the sandbox's demo launched and stopped (manual, Linux)
  - ⏳ needs Windows and macOS: launching, the pipes and a crash, by hand

- [ ] **M12.10 — facade and studio: a saved level reloads into the running demo**
  - Split from M12.9 on 2026-12-14, the user's choice (ADR-0114): a demo
    build reads the cook's pack and reloads nothing (M12.8's note), so
    the reload needs the facade to change. The user chose the way: demo
    builds run M5.17's hot reload of the assets.
  - Depends: M12.9
  - Do:
    - With the facade's `diagnostics`, `App::run` runs M5.17's hot reload
      of the assets (ADR-0043), without its watcher of nadir-render's
      shader files, and the asset server reads the loose cooked files,
      not the pack, as with `dev`; `docs/01-architecture.md` ("Feature
      flags", "Demo builds") says so.
    - A level saved in the studio (M12.6), which the cook the studio
      runs cooks again, reloads into the demo the studio launched.
  - Accept: a level edited and saved in the studio shows its change in
    the running demo; a demo build's hot reload passes the tests that
    M5.17's passes under `dev`; a shipped game's tree still has neither
    feature (`release-no-dev`).
  - Verify: `cargo test -p nadir_engine --features diagnostics`; `cargo
    test -p nadir-studio`; the sandbox's field edited and saved in the
    studio, and seen in its running demo (manual, Linux)

- [ ] **M12.11 — studio: bug tickets and screenshots**
  - Depends: M12.9
  - Do:
    - A key in the demo, and a form in the studio, that file a ticket: a
      title, what happened, steps, a severity, labels; with the game's
      version, the OS and GPU (M9.6's report), the session's last records
      and log, and the session's replay (`--record`), to reproduce it.
    - An optional screenshot: the renderer reads back the frame it last
      presented, and the demo writes it beside the ticket.
    - The ticket folder: `tickets/<time>-<slug>/` in the project, a
      `ticket` file of a versioned format of our own, the screenshot, the
      records and the replay. The studio lists, opens, edits and closes
      tickets, and shows the screenshot.
  - Accept: a ticket filed by the demo's key and one filed in the studio
    each land in the folder, screenshot included; the studio lists and
    reopens them; a ticket's replay plays its session's ticks again to
    the same world hash; the format has a fixture and a fuzz target.
  - Verify: `cargo test -p nadir-studio`; `cargo xtask fuzz-smoke
    --target ticket`; a ticket filed from the sandbox's demo (manual)

- [ ] **M12.12 — the studio in the release**
  - Note (from M12.1, 2026-12-11): put the SIL OFL 1.1 texts of Saira and
    JetBrains Mono, from `tools/studio/fonts/`, in the release's notices
    when the studio first ships in one. M12.1's `Do` asked for it, but no
    release held the studio then (ADR-0108).
  - Note (2026-12-14, the user's choice, ADR-0114): it waits for M12.10
    too, which M12.9's split made. Lay the sandbox's demo build out
    beside the studio as `nadir-demo`, the program the studio runs on a
    project with no `Cargo.toml`.
  - Depends: M12.6, M12.11, M12.10, M11.2
  - Do:
    - Make `nadir-studio` the core binary of a release: in the archives
      of the six targets, a `.deb`, the packages of M11.1 (a signed and
      notarized `.app` on macOS through M11.2's workflow), with the
      sandbox's demo build beside it; the crates published as before.
    - `docs/05-release.md`'s "What a release publishes", the READMEs and
      the release checklist.
  - Accept: a pre-release tag's release holds the studio for every
    target, and it launches on each OS; the shipped game's tree still has
    neither `dev` nor `diagnostics`.
  - Verify: the release workflow on a pre-release tag (a human runs it);
    the studio launched from each package (manual)
  - ⏳ needs Windows and macOS: the packages launched there

**Exit criteria (M12):** on each OS, a developer opens a project in the
studio, edits a level, cooks it, launches the demo, watches its
diagnostics, and files a ticket with a screenshot; and a release ships the
studio.

---

## M13 — Ships that turn and hit exactly

**Goal:** entities turn, and their children turn with them; hit shapes fit
a turned outline; sprites can glow with additive blending; what the view
misses is culled; games draw their own debug overlays. A small space fleet
game, `games/fleet`, pulls each of these in.

M13 to M15 and M17 to M19 plan the engine gaps of the space fleet study,
`docs/space-fleet-games.md` (G1 to G22, and its two shared libraries, L1
and L2), which the user asked for on 2026-12-10 and approved as planned
here on 2026-12-11 (ADR-0104). The user chose on 2026-12-10:

- a second game in the workspace, `games/fleet` (a working name), a small
  single-player space fleet game that pulls these features in, as the
  sandbox does the rest; each milestone ends with a task that uses its
  features there (ADR-0104);
- the optional gaps planned too: post-processing (G13), 2D lighting (G14)
  and larger worlds (G22), and stats (L1) and rules (L2) as engine crates,
  where the study had recommended writing them in a game first;
- the data tables (G17) kept for the game's own data, while mods and every
  other customization go through Lunite files (ADR-0105, M21);
- these milestones after the studio (M12) in this file, with scripting
  (M20) and mods (M21) after them, as both wait for Lunite, and the
  first release (M11) no longer waiting for scripting (ADR-0105).

Their tasks depend only on what they use, so `/next-task` reaches them
while the release waits for macOS and a playtester (M9.8).
The study gives each gap's reasoning, design, tests and open questions;
the specs say what each task builds. Every new shader program is written
in GLSL; M10.3 writes its MSL twin if it comes later, and the task writes
it if M10.3 is ticked first (`.claude/rules/shaders.md`).

- [x] **M13.1 — facade: rotation in `Transform` and `Parent`**
  - Note (2026-12-11): the study's G1, planned at the user's request
    (ADR-0104).
  - Note (2026-12-11, the user's choices): `Sprite::rotation` becomes an
    offset from the entity's rotation, and `Transform` gets no scale.
    `nadir::parent_offsets` turns offsets in the tick, where ADR-0025
    allows no `sin` or `cos` of the platform's: nadir-core gains a
    `sin_cos` of its own, from `+`, `-`, `*`, `/` and `floor` alone, so
    that turned children hash alike on every system.
  - Note (2026-12-11, x86_64 Linux, i7-11800H): `nadir_core::math::sin_cos`
    works in `f64`: it subtracts whole quarter turns, with π/2 split in two
    parts so that the subtraction is exact (Cody–Waite reduction), and sums
    the Taylor series to the 14th power. Its tests hold its results within
    one unit in the last place (ulp) of the exact values at the angles they
    try, up to 2^22·π/2 in size, and pin 16 results bit for bit; of
    4,000,002 angles checked outside the tests, every result was the
    nearest `f32`. Past that size it is less exact, but still on the unit
    circle. It takes about 23 ns a call, against 10 ns for std's `sin_cos`,
    in a release build (measured).
  - Note (2026-12-11): the version 1 save fixture,
    `crates/engine/tests/saves/v1.ksav`, was written by `Saves::save` at
    commit 8556768, before rotation: an entity at (3, 4), and a child at
    offset (0, −8) from it.
  - Note (2026-12-11): the determinism test's game now turns its walkers,
    and some walkers carry a flag, one of them with a pennant, through
    turned `Parent`s. `tests/determinism/hashes.txt` was blessed twice, as
    ADR-0106 lists: for the hash's new member alone, which changed the
    whole hash and the `Transform` column and nothing else, then for the
    turning game. `replay.nrpl` did not change.
  - Note (2026-12-11): the tests caught 16 of 16 bugs planted by hand, each
    checked to apply and compile: 6 in `sin_cos` and 10 in the facade. One
    change can't be caught on Linux: `Vec2::rotate` going back to std's
    `sin_cos` passes every test here, the determinism hashes included, so
    only those hashes on another system, if its `sin` and `cos` round
    differently, would show it.
  - Note (2026-12-11): colliders don't turn yet (M13.4). F4's collider
    boxes and the inspector's sprite outline (F2) are drawn unturned.
  - Depends: M4.4, M4.7, M9.7
  - Decide first: whether `Sprite::rotation` stays absolute or becomes an
    offset from the entity's rotation (recommended: an offset); whether
    `Transform` gets a scale too (recommended: no, as neither study needs
    one).
  - Do:
    - `Transform { position, rotation }`, `PrevTransform` with the angle,
      and `Parent { entity, offset, rotation }` in
      `crates/engine/src/components.rs`, as `docs/subsystems/ecs.md`,
      "Rotation", describes.
    - The extract stage interpolates the angle the short way round,
      `prev + angle_delta(prev, current) * alpha`.
    - `nadir::parent_offsets` turns a child's offset by its parent's
      rotation and adds the rotations, along chains as deep as today's.
    - A sprite is drawn turned by its entity's rotation and its own.
    - Saves and replays: a version 1 save loads with every rotation 0;
      the world hash covers the rotation; the stored replays and hashes
      that change are updated, each listed in the ADR with the reason.
    - `docs/subsystems/collision.md` says that boxes stay axis-aligned.
    - An ADR: the break in `nadir_engine`'s public API, which the 0.5
      series allows with a record, and the new meaning of saved data.
  - Accept: an angle interpolated across ±π takes the short way; a child
    at offset (10, 0) of a parent turned by π/2 sits at (0, 10); a chain
    of three parents; the version 1 save fixture loads with rotation 0; a
    replay of turning entities matches its live run; a steady tick
    allocates nothing.
  - Verify: `cargo test -p nadir_engine`; `cargo xtask golden`;
    `cargo xtask ci`

- [x] **M13.2 — collision: convex polygons and overlap queries**
  - Note (2026-12-11): the study's G2, first part (ADR-0104).
  - Note (from M13.1): turn a polygon's points with `Vec2::rotate` or
    `nadir_core::math::sin_cos`, which give the same bits on every system.
    ADR-0025 bars std's `sin` and `cos` from the tick, because they round
    differently from one system to another (ADR-0106).
  - Note (2026-12-14, the user's choices, ADR-0115): a part holds at most
    16 points. `CollisionWorld::rebuild_turned` takes each collider's
    rotation, and `rebuild` stays, with rotation 0. The facade reads and
    writes polygons in prefabs and saves, and F4 draws them unturned,
    from this task rather than M13.4. Until M13.3, casts and
    `move_and_slide` take a polygon for a box: the box round it as
    turned when it is in the way, the square that holds it at every
    rotation when it moves.
  - Note (2026-12-14): built as ADR-0115 says. A `Shape` is now 136 bytes
    and a `Collider` 156, from 12 and 32, as the 16 points are kept in
    the shape. So that queries don't read 156 bytes for each candidate,
    the world keeps a record of 32 bytes for each collider (layer, mask,
    kind, offset, and the shape, a polygon by where its turned box and
    points are), and `move_and_slide` copies only those fields of the
    collider it moves. `geometry::overlaps_rect`, `CollisionWorld::placed`
    and the world's `place` are forced inline: without that, the compiler
    stopped inlining them and a query of boxes ran 25% slower; without the
    record, 75% slower.
  - Note (2026-12-14, i7-11800H, Linux, release builds pinned to one
    core, alternating with HEAD (`a67b4b6`) in runs of 5 and 7 rounds;
    single runs moved by up to 50% on this machine):
    `collision_polygons_5k`, a rebuild of 5,000 turned polygons of 3 to 8
    points and 5,000 box queries, 2.7 to 3.3 ms. Against HEAD,
    `collision_hash_5k` 1.52 → 1.71 ms, +12% by the fastest round (+7% to
    +12% by the median); `collision_slide_5k` −0.2% to +3%;
    `facade_tick_5k` +6% to +13% by the fastest round, +3% to +11% by the
    median. The rest is reading and copying 156-byte colliders: a rebuild
    of the 5,000 boxes and circles alone takes 330 µs against 259 (+27%),
    of which the copy into the world is about 25 µs. ADR-0115's revisit
    trigger, a benchmark more than 10% slower because colliders grew, is
    met by `collision_hash_5k`; the user kept the points in the shape
    (2026-12-14, recorded in ADR-0115). `bench/baseline.json` is not
    re-recorded.
  - Note (2026-12-14): planted bugs, each applied and compiled alone: 24
    in `polygon.rs`, `world.rs`, `geometry.rs`, `slide.rs`, `trigger.rs`,
    `reflected.rs` and `debug_ui/draw.rs`. The tests caught 22; the other
    two (a polygon's box test counting touching on one side, and a cast
    meeting a polygon's box at the collider's center rather than the
    box's) are caught by tests added for them.
  - Depends: M4.3, M4.8
  - Decide first: the most vertices a part may have (recommended: 16).
  - Do:
    - `Shape::Polygon(ConvexPolygon)`, a fixed-size shape in local space;
      `ConvexPolygon::new` refuses fewer than 3 points, more than the
      limit, a shape that isn't convex, and one with no area, each with
      its own `ShapeError` (`collision.md`, "Polygons").
    - A collider's rotation, given at each rebuild; the hash stores the
      box round each turned polygon, turned once per rebuild into a
      reused buffer, not once per query.
    - Overlap queries against polygons by the separating axis test, with
      the same `EPSILON`, the same order of results (by index, then
      part), and the same bounds far from the origin as today.
  - Accept: property tests against a brute-force check that samples
    points, at rotations through a full turn; one test per refusal, with
    the exact error; a steady rebuild and query allocate nothing; a
    benchmark of 5,000 polygons beside `collision_hash_5k`.
  - Verify: `cargo test -p nadir-collision`;
    `cargo xtask bench collision_polygons`

- [x] **M13.3 — collision: casts and sweeps against polygons**
  - Note (2026-12-11): the study's G2, second part (ADR-0104).
  - Note (2026-12-14, the user's choices, ADR-0116): polygons stop what
    `move_and_slide` moves but are never moved exactly by it: one that it
    moves still moves as its square, as since M13.2. A push into a
    slanted edge stops that axis, as moves stay axis by axis (ADR-0021).
    `SweepHit` gains `point` and `edge` and becomes `#[non_exhaustive]`,
    a break in nadir-collision's public API that the 0.5 series allows
    with that record.
  - Note (2026-12-14): built as ADR-0116 says, with the choices it lists
    as made in writing it: one clipping of the cast's line against the
    polygon grown by the moving shape serves casts and moves; casts graze
    by `EPSILON`, and moves by the box round the polygon across the
    motion; a cast or a move that starts inside takes the middle of its
    path through the polygon for its center. Tiles, boxes and circles
    stop moves bit for bit as before: the shortcut test, now with turned
    polygons among its solids, still ends every move at the same bits.
  - Note (2026-12-14): the brute-force cast test found a bug in the first
    version: a segment that met a sliver's level edge got, as its point,
    one end of the edge rather than where it touched. `Turned::touch`
    now finds the point from the polygon's farthest points and the box's
    nearest corners. The cast test runs 300 cases, 3,600 casts, of which
    1,425 hit, 1,090 of them on a polygon's edge, and 1,414 have a normal
    the oracle gives exactly; the move test runs 1,500 cases, as 400 gave
    only 93 polygon contacts.
  - Note (2026-12-14, i7-11800H, Linux, release builds): against HEAD
    (`bfc8f70`, the code of `c5f955b`), built apart and run in 4
    alternating rounds, `collision_hash_5k` is the same and
    `collision_slide_5k` about 2% slower (about 1.13 ms against 1.11 ms),
    within the 4 ms budget for 5,000 entities with collision.
    `cargo xtask bench collision` on the final code: `collision_slide_5k`
    988.5 µs (−5.8% against the baseline), `collision_hash_5k` 1.6 ms
    (+7.4%), `collision_polygons_5k` 2.5 ms; a run before it flagged one
    of the three above +10%, as runs on this machine vary that much.
    `bench/baseline.json` is not re-recorded.
  - Note (2026-12-14): planted bugs, each applied and compiled alone: 14
    in `polygon.rs`, `geometry.rs` and `slide.rs`, all caught. Two are
    caught by one test each: a polygon stopping a move 0.005 px inside
    it, by `moves_stop_at_a_polygon_s_outline_and_move_one_as_its_square`;
    a polygon's middle taken as its box's center, by
    `moves_among_turned_polygons_never_end_inside_one`. A cast that
    allocates is caught by the facade's allocation test,
    `casts_and_moves_among_turned_polygons_allocate_nothing`.
  - Note (from M13.2): casts and moves take a polygon for a box through
    `geometry::Solid`, a box or a circle. `CollisionWorld::solid(index)`
    gives a polygon in the way as its turned box, and `Solid::moving` a
    moving polygon as the square of its `half_extents`; replace both for
    polygons. The world keeps each polygon's turned box and points in
    `turned`, found through its `Kept` record; `placed(index)` gives them
    as a `Form::Polygon(Turned)`, whose `edges()` give each edge's start
    and outward normal. The tests that pin the box behavior, which this
    task changes, are `casts_meet_a_polygon_s_box_until_they_meet_polygons_exactly`
    and `moves_meet_a_polygon_s_box_and_move_one_as_its_square`
    (`src/tests.rs`).
  - Depends: M13.2
  - Decide first: whether polygons may move under `move_and_slide` later
    (recommended: no; they stop what moves, and a polygon that moves
    while it turns isn't swept as it turns).
  - Do:
    - `segment` and the sweeps hit a polygon by casting against its
      edges, and a circle against the polygon grown by the circle's
      radius; a hit reports `t`, the point, the normal and the edge
      (`collision.md`, "Polygons").
    - Polygons stop the boxes and circles that `move_and_slide` moves.
    - The spec says what is left out: sweeps of a polygon that turns.
  - Accept: a fast sweep can't pass through a thin polygon; each edge and
    corner gives its exact normal; property tests against a brute-force
    cast; a steady sweep allocates nothing; `collision_slide_5k` within
    its budget.
  - Verify: `cargo test -p nadir-collision`; `cargo xtask bench collision`

- [x] **M13.4 — facade: polygon colliders in parts**
  - Note (2026-12-11): the study's G2, third part (ADR-0104).
  - Note (from M13.1): `Transform::rotation` holds each entity's angle, a
    child's included once `nadir::parent_offsets` has run (tick
    `PostMovement`). `glue::drawn` gives an entity's position and angle as
    drawn between ticks, parents included; F4's overlay already uses it to
    place the boxes, which it draws unturned.
  - Note (2026-12-14, the user's choice, ADR-0115): M13.2 reads and
    writes polygons in prefabs and saves (`reflected.rs`), as
    `{"Polygon": {"points": [[x, y], ...]}}`, and F4 draws their outline
    unturned, as `Shape::Polygon` broke both `match`es. What is left
    here: the parts, the glue's rotation (`rebuild_turned`), and turning
    F4's drawing.
  - Note (from M13.2): the glue calls `rebuild` in
    `Collisions::rebuild` (`crates/engine/src/collisions.rs`). F4's
    polygon arm in `debug_ui/draw.rs` draws the outline unturned, and the
    test `a_polygon_collider_is_drawn_as_its_outline_not_yet_turned`
    (`debug_ui.rs`) expects that; this task turns both.
  - Note (from M13.3): a cast's `SweepHit` gives the polygon's `edge`,
    numbered as `ConvexPolygon::points` numbers its first point, and the
    `point` where they touch, in world coordinates, which the inverse of
    the hull's transform turns into the hull's own. Its `obstacle` is a
    collider's index, so the glue maps it to the entity and the part.
    `SweepHit` is `#[non_exhaustive]` (ADR-0116): tests in the facade read
    its fields, and cannot build one.
  - Note (2026-12-14, the user's choices, ADR-0117): a hit names its
    entity and a part number, which `Collisions::part` gives: 0 for the
    entity's `Collider`, `n` for the `n`th part of a new `Hull` component,
    which holds up to 32 colliders beside it. Colliders that share an id
    are one body in nadir-collision: `move_and_slide`, and `segment`, the
    sweeps and `nearest` when told to ignore a collider, skip every
    collider with its id, and so do `Triggers`; the overlap queries still
    give each part.
  - Note (2026-12-15): built as ADR-0117 says. The glue rebuilds the world
    with `rebuild_turned` and each entity's rotation. An entity's
    colliders sit at consecutive indices, its `Collider` first, and its
    `Hull`'s parts follow it whether it slides or moves freely. A part's
    offset does not turn (ADR-0106), so parts give their points round the
    entity's position, with no offset. Trigger events still name entities
    alone. Prefabs read a hull as `{"parts": [...]}`; saves leave it out,
    as they leave out `Collider`. F4 draws each part turned.
    `tests/determinism/hashes.txt` was re-blessed because the registry
    gained `Hull`: the `types` line, the new `Hull` column (the same at
    every tick, as the test's game has no hulls) and the whole-world hash
    changed; the other 13 columns and `replay.nrpl` did not.
  - Note (2026-12-15): planted bugs, each applied and compiled alone: 5 in
    nadir-collision (the move's gather, its sweeps, casts, `nearest` and
    `Triggers` comparing indices rather than ids) and 12 in the facade.
    The tests caught 16. The other, a hull with no `Collider` that moves
    freely leaving its parts behind, was hidden by `nadir::triggers`,
    which moves every collider to its entity's position in the
    `PostMovement` stage; a test now looks at the parts during the
    `Movement` stage, and catches it.
  - Note (2026-12-15, i7-11800H, Linux, release builds pinned to one
    core, alternating with HEAD (`f977a22`) built apart; other sessions
    were compiling and benchmarking on the machine, so HEAD itself ran 25%
    to 30% above the baseline): `collision_slide_5k`, `collision_hash_5k`
    and `collision_polygons_5k` stay within 4% of HEAD either way over 6
    rounds (the medians of the rounds 0.6%, 0.6% and 0.9% faster), so the
    id checks cost nothing measurable and ADR-0117's revisit trigger is
    not met. `facade_tick_5k` is 4% to 5% slower over 8 rounds (fastest
    3.04 ms against 2.89 ms, median 3.10 against 2.97), which the
    collision benchmarks don't show, so it comes from the glue's work for
    parts at each rebuild and move (not profiled). `bench/baseline.json`
    is not re-recorded.
  - Depends: M13.1, M13.3, M5.8, M7.12
  - Decide first: how a hit names its part (recommended: the entity and a
    part number).
  - Do:
    - The facade's `Collider` takes polygons, and a concave outline
      becomes several convex parts on one entity, each with the entity's
      id and a part number (`collision.md`, "Polygons").
    - The collision glue gives each collider its entity's rotation
      (M13.1); a hit reports the entity and the part.
    - Prefabs give polygon colliders (`crates/engine/src/reflected.rs`).
    - F4's collider overlay draws polygons, turned.
  - Accept: a hit on a turned hull reports its part, and the inverse of
    the hull's transform turns the hit point into the hull's own
    coordinates (for an armor grid); a prefab with a polygon collider
    loads; F4 draws it.
  - Verify: `cargo test -p nadir_engine`; `cargo xtask ci`

- [x] **M13.5 — render and facade: blend modes per sprite**
  - Note (2026-12-11): the study's G8 (ADR-0104).
  - Note (2026-12-15, the user's choice, ADR-0118): nadir-gfx's
    `Multiply` is `src × dst` and ignores alpha, so clear texels would
    draw black. The sprite and text fragment shaders mix their color
    toward white by its alpha in an `#ifdef NADIR_MULTIPLY` branch, and
    the renderer makes the multiply pipelines from the same files with
    `#define NADIR_MULTIPLY` added after the `#version` line. The sprite
    and text programs have three pipelines each, eight in all, and a
    reload rebuilds all three or keeps all three.
  - Note (2026-12-15): built as ADR-0118 says. `SpriteBlend` is on
    `SpriteDraw`, `TextDraw` (the UI's too) and the facade's `Sprite`,
    which prefabs read and write as `"blend": "Additive"`.
    The struct literals of `SpriteDraw` and `Sprite` break; `TextDraw` is
    `#[non_exhaustive]`. The golden scene `blend_modes` is new, and the
    other 18 scenes are unchanged. `tests/determinism/hashes.txt` did not
    change: the test's game has no sprites. Two tests edit the sprite's
    fragment shader, which no longer writes `out_color` from the texture
    directly, so they now edit the line `vec4 color = texture(...)`, with
    the same assertions: `an_edit_inside_the_interface_is_taken`
    (`shader.rs`) still expects the edit to be taken, and
    `sources_that_do_not_build_are_refused_and_the_last_program_stays`
    (`tests/headless/reload.rs`) still expects the broken source refused
    at the fragment stage.
  - Note (2026-12-15): planted bugs, each applied and compiled alone: 17
    in nadir-render (the shaders' mix, the pipelines' modes and define,
    the reload, the batcher, the glyphs, the UI, `SpriteDraw::new`) and 6
    in the facade (`Sprite::draw` and the reflection). The tests caught
    22 of 23. The other, a reload whose multiply pipeline fails leaking
    the additive pipeline it made, no test could see, as nadir-gfx had
    no count of live pipelines. `Device::live_pipelines` now counts them
    (the user's choice, the same day), and the renderer's reload tests
    check that the device holds its eight pipelines and no more. Of seven
    bugs planted in the count and the reload, that leak among them, the
    tests catch six.
    The seventh leaks the alpha pipeline when the additive one fails,
    which no test can cause: the two build from the same sources and
    differ only in their blend mode.
  - Depends: M3.5, M7.3
  - Do:
    - `Sprite::blend: SpriteBlend { Alpha, Additive, Multiply }`, `Alpha`
      by default, for sprites, texts and UI quads (`render.md`, "Blend
      modes").
    - One sprite pipeline per mode from the same shaders; a batch breaks
      where the mode changes, as it does where the texture changes.
  - Accept: a golden scene of each mode over dark and light backgrounds;
    the batch count when modes alternate; every other golden scene
    unchanged.
  - Verify: `cargo test -p nadir-render -p nadir_engine`;
    `cargo xtask golden`

- [x] **M13.6 — facade: culling what the view misses**
  - Note (2026-12-11): the study's G12 (ADR-0104).
  - Note (2026-12-15, the user's choice, ADR-0119): the facade extracts no
    world texts, which games push into `RenderFrame::texts` themselves,
    so nadir-render's text pass culls the world's glyphs one by one, and
    counts them in a new `FrameStats::culled_glyphs`. That breaks struct
    literals of `FrameStats`.
  - Note (2026-12-15): built as ADR-0119 says. `Camera2D::cull_rect` is
    the view as the renderer draws it, shake included, grown by half a
    virtual pixel, and `SpriteDraw::bounds` the box round a sprite's
    quad, turned, mirrored and placed by its pivot. `nadir::extract_sprites`
    skips each sprite whose box misses the rect, for
    `Config::virtual_resolution`, and F1 adds a line such as `culled 9880
    sprites, 31 glyphs`. Every golden scene is unchanged.
  - Note (2026-12-15, the user's choice, ADR-0119): the user accepted the
    two details the task chose itself: the half-pixel margin, and the
    view moved by its shake rather than grown by it.
  - Note (2026-12-15): four tests drew sprites outside the default
    480 × 270 view, which now culls them. Each keeps its assertions, and
    looks where its sprites are instead: the facade's interpolation test
    looks from (150, 0); the teleport test jumps to x = 200, not 500; the
    sandbox's field and stress-entities frame tests draw on virtual
    images of 2,048 × 1,536 and 4,096 × 4,096, which hold their whole
    level. `facade_frame_10k`'s crowd now stands 4.5 × 2.4 px apart, not
    5 × 3, with the camera on it, so that all 10,000 sprites are still
    extracted. Two literals of `FrameStats` gained `culled_glyphs: 0`.
  - Note (2026-12-15): benchmarks on this x86_64 Linux machine, under a
    load average of 7 to 15: `facade_cull_50k` took 729 to 845 µs (no
    baseline yet). In alternating runs, `facade_frame_10k` took 395 to
    450 µs with culling and 389 to 403 µs at HEAD, both far over the
    baseline's 296 µs, which the load explains; `bench/baseline.json` is
    unchanged.
  - Note (2026-12-15): of 22 bugs planted by hand, one at a time, in the
    margin, the cull rect, the bounds, the glyph pass, extraction and F1,
    the tests caught 21 at first; the one missed looked a culled glyph's
    page up before culling it, so the text pass's test library now counts
    its lookups, and catches it too.
  - Depends: M13.1, M7.7
  - Do:
    - `nadir::extract_sprites` skips a sprite whose bounds, from its
      size, pivot and rotation, miss the camera's view grown by its shake
      and a margin; texts get the same test (`render.md`, "Culling").
    - The frame's stats (F1) count what was culled.
  - Accept: a sprite one pixel outside the view isn't submitted, and one
    that overlaps its edge is; turned bounds; the culled count in the
    stats; every golden scene unchanged; a benchmark of 50,000 sprites,
    most of them off screen.
  - Verify: `cargo test -p nadir_engine`; `cargo xtask golden`;
    `cargo xtask bench cull`

- [x] **M13.7 — facade and debug: debug drawing for games**
  - Note (2026-12-11): the study's G21 (ADR-0104).
  - Note (2026-12-15): built as `debug-tools.md`, "Debug drawing for
    games", describes. `DebugDraw`, `DebugPen`, `DebugSpace` and
    `DebugLifetime` are in `crates/engine/src/debug_draw.rs`, at the
    crate root with `dev`; `App::add_debug_overlay` adds a box to F4's
    window, which grows a row for it; and `debug_ui/draw.rs` draws the
    marks with F4's pen, which now pushes into the frame's UI as well as
    its sprites. The task chose these details itself, for the user to
    review: a game's overlay is ticked at first; it draws only while F4's
    window is open, as the engine's do; a mark of ticks is counted off as
    each tick starts, so it stays while the time is paused; an overlay's
    marks are dropped once it stops drawing; the screen's units are pixel
    UI's (`UiScale::Pixel(1)`); an arc is its curve alone; and an arrow's
    head is two lines 4 virtual pixels long, half a radian from the
    arrow. nadir-debug is unchanged.
  - Note (2026-12-15): 13 new tests, 7 in `debug_draw.rs` and 6 in
    `debug_ui.rs`, and a doc test. No game draws with it yet: the sandbox
    is unchanged, and M13.8's fleet is the first. The type exists only
    with the facade's `dev`, which `cargo xtask release-no-dev` checks the
    sandbox's release tree leaves off.
  - Note (2026-12-15): 32 bugs planted by hand, each applied and compiled
    alone, in the resource, the drawing, F4's window and the tick loop.
    The tests caught 30. A test then drew an arrow a pixel outside the
    view whose head reaches into it, and caught a 31st, the cull's margin
    for heads dropped. The 32nd removes the debug tools' check that F4's
    window is open before they draw the marks, which `DebugDraw::marks`
    makes again, so it changes nothing.
  - Depends: M7.12
  - Do:
    - A `DebugDraw` resource with `dev` only: lines, arrows, circles,
      arcs, rectangles and texts, each with a color and a lifetime of one
      frame or a number of ticks, in world or screen space, over every
      sprite (`debug-tools.md`, "Debug drawing for games").
    - `App::add_debug_overlay(name)` adds a checkbox to F4; the game's
      system draws only while it is ticked.
    - Drawn as F4's overlays are, with thin sprites, until M14.5 moves it
      onto strips.
  - Accept: nothing is drawn while the box is off; lifetimes end on time;
    a steady frame allocates nothing; the shipped game's tree doesn't
    have it.
  - Verify: `cargo test -p nadir_engine --features dev`;
    `cargo xtask release-no-dev`

- [x] **M13.8 — fleet: the game, a ship flown by hand, and a first battle**
  - Note (2026-12-11): the game the user chose to pull in M13 to M15 and
    M17 to M19 (ADR-0104). It takes the studies' mechanics, not their
    content: its own setting, names, art and maps.
  - Note (from M13.7): add the headings' overlay with
    `App::add_debug_overlay` and draw it from a tick system under the
    game's own `dev` feature, which turns on the engine's: `DebugDraw::pen`
    gives a pen only while F4's window is open and the box ticked. Draw
    with `DebugLifetime::Ticks(1)`, or the arrows go missing from the
    frames that run no tick.
  - Note (from M13.6, ADR-0119): F1's line `culled … sprites, … glyphs`
    shows what M13's exit criteria ask. Extraction culls the entities'
    sprites only: a sprite the game pushes into `RenderFrame::sprites`
    itself is drawn wherever it is, unless the game skips it with
    `Camera2D::cull_rect` and `SpriteDraw::bounds`.
  - Note (from M13.1): nadir-core has no `atan2` of its own, and ADR-0025
    bars std's from the tick. To turn a ship toward a target, take the
    sign of the cross product of its heading and the direction to the
    target, or first add an `atan2` that gives the same bits everywhere,
    as `sin_cos` does (ADR-0106).
  - Note (2026-12-15): the user's choices, asked on that date (ADR-0120):
    the game keeps its working title, Fleet, with no setting of its own
    yet; its assets live in `games/fleet/assets/` and cook into
    `target/cooked-fleet/`, beside the studio's, not inside
    `target/cooked/` as this task first suggested; and yes to both:
    `cargo xtask ci` cooks and tests it, and `cargo xtask release-no-dev`
    checks its release tree as well as the sandbox's.
  - Note (2026-12-15): built in `games/fleet/src/`: `flight.rs` (a
    `Helm` that the keys or a raider's mind set, and `Flight`'s turn
    rate, thrust, half thrust astern, top speed and damping, in an arena
    of 2,400 × 1,600 whose edges stop a ship along that axis), `weapons.rs`
    (turrets as children, shots cast as segments each tick, hits, glows),
    `raiders.rs`, `battle.rs` (waves, the player's return, the camera,
    bars over hit ships), `art.rs` and `replay.rs`. `make_sprites.py`
    draws the ships and writes their hulls' prefabs from the same
    polygons, so a hull's outline is its pixels'; `ship.jsonc` and
    `raider.jsonc` extend them by hand. `cargo xtask cook` cooks every
    game, then the studio's fonts, and `--game sandbox|fleet` one game's
    alone.
  - Note (2026-12-15): the task chose these numbers itself, for the user
    to review. The player's ship: thrust 260 px/s², turn rate 3.2 rad/s,
    top speed 170 px/s, damping 0.6, integrity 100, and two turrets on
    its wings (reach 280 px, 6 rad/s, a shot every 10 ticks at 520 px/s,
    4 damage, fired where they point). A raider: 200, 2.4, 130, 0.6,
    integrity 24, and one turret (reach 240 px, 3 rad/s, a shot every 90
    ticks after 90 ticks' grace, at 300 px/s, 4 damage, fired only within
    about 4.6° of its target). A turret aims off by its ship's velocity
    across the line of fire, which its shots carry. Shots fly 50 ticks.
    Waves of three raiders, then one more a wave up to six, two seconds
    after the last breaks up; the player's ship comes back in the
    middle 2.5 s after it breaks up; 900 stars. A raider's wish is round
    the ship and in from beyond 110 px or out from within, so it spirals
    in and circles a ship that sits still about 170 px out.
  - Note (2026-12-15): 29 tests with no window, 30 with `dev`: flight
    (7), the turrets' aim and choice of target (2), the game (17: its
    options, the opening, turrets and the flame following and turning
    with the ship, shots meeting each hull part at the exact point in
    the ship's frame, one into the notch between body and wing that a
    single convex hull would stop 11 px sooner, a near miss inside the
    circle round the hull, damage and a break-up, a shot fading, a hit's
    spark fading out, a turret firing once each cooldown, a raider's
    turret holding its fire until its foe is in its sights, a raider's
    thrust and turn toward its wish, raiders pushing apart within 48 px,
    raiders closing in and firing, the next wave, the player's return,
    the view culling the stars it misses, the bars), the replay (3: a 600-tick fight recorded, then replayed in
    frames of six lengths from none to four ticks, matches the live
    run's world hash after each frame, headless too, and a file that is
    not a replay of the fleet is refused), and the `headings` overlay
    with `dev`.
  - Note (2026-12-15): Linux check of `cargo run -p fleet --features
    dev`, in this XWayland session, driven by `XSendEvent` from a script,
    not played by a person, with Mesa forced, the config and data
    folders in a scratch folder and `NADIR_ALSA_DEVICE=null`, and the
    window captured. W, A, D and Space flew the ship and fired; the
    turrets turned with it; the shots glowed, and sparked on the hulls;
    F1 said it culled 880 to 899 sprites and 0 glyphs, at 57 to 60 fps,
    with no allocations a frame; F4's `headings` drew the arrows. The
    first run found the raiders breaking up the ship 3.5 s in, before it
    moved, so their fire was slowed to the numbers above and the ship's
    integrity raised from 60 to 100; the second fought for 10 s with the
    ship's bar still green.
  - Note (2026-12-15): 45 bugs planted by hand, one at a time, each
    applied and compiled, 41 in the game and 4 in `xtask`'s new code:
    the tests catch 44. The first round's tests caught 33 of the 41 that
    applied, so tests were added for the rest: the arena's other two
    edges, the turrets' mounts, a hit's spark fading out, the cooldown,
    the sights, raiders pushing apart, and their thrust. The cooldown's
    test found the turrets firing one tick later than their cooldown
    says, which is fixed. The one bug left draws the wish arrow of a
    ship with no wish, which draws nothing either way, as the debug UI
    skips an arrow of no length.
  - Note (2026-12-15): the user played `cargo run -p fleet` for the
    check by hand this task left (that the ship turns smoothly, its
    turrets turn with it, and the battle is a fight that can be won and
    lost), and asked for the box to be ticked. The balance numbers above
    stand as they are.
  - Depends: M13.4, M13.5, M13.6, M13.7
  - Decide first: the game's name and setting; where its assets live and
    how `cargo xtask cook` cooks them (recommended: `games/fleet/assets/`,
    with `cargo xtask cook --game fleet` into `target/cooked/fleet/`);
    whether `cargo xtask ci` cooks and tests it and `cargo xtask
    release-no-dev` checks it (recommended: yes to both).
  - Do:
    - `games/fleet`, package `fleet`, in layer 6, not published: its row
      in the dependency matrix (`nadir_engine`, and `nadir-debug` behind
      `dev`), and its line in `AGENTS.md`'s workspace map.
    - Its sprites and sounds made by scripts, as the sandbox's are
      (`games/sandbox/make_sprites.py`), and the cook's step for a second
      game's assets.
    - A ship flown by hand: thrust, a turn rate, a top speed, damping and
      a heading on M13.1; turrets as children that turn with it; a hull
      outline in polygon parts (M13.4); projectiles with no collider,
      tested with sweeps; additive glows (M13.5); an overlay of desired
      and actual headings (M13.7).
    - A few AI ships that close in and fire, to fight.
    - Tests with no window, as the sandbox's: flight, a hit on a hull
      part, a replay that matches.
  - Accept: `cargo run -p fleet` flies a ship that fights a few AI ships;
    shots hit the hulls' outlines; the replay matches its live run;
    `cargo xtask ci` passes with the game in it.
  - Verify: `cargo xtask ci`; `cargo run -p fleet`, played (manual)

**Exit criteria (M13):** in the fleet game, a ship flown by hand turns
smoothly, its turrets turn with it, shots hit hull outlines exactly and
glow, and F1 shows the sprites off screen culled.

---

## M14 — Effects, steering and timers

**Goal:** particles, trails, beams and vector shapes; ships that steer
round each other; saved timers that schedule a game's work.

- [x] **M14.1 — facade: saved timers**
  - Note (2026-12-11): the study's G5 (ADR-0104). Stats (M17.5) and rules
    (M18.8) expire their entries through it.
  - Note (2026-12-15): the user's choice, asked on that date (ADR-0121):
    a key names the entity its timer is for as an `Entity`, through
    `TimerKey::entity`, not as a `SaveId` in the key, as the study's
    example had it. A save writes the entity as its `SaveId`, as it
    writes a `Parent`, and a due timer whose entity is despawned is
    dropped unfired, a check of the entity's generation.
  - Note (2026-12-15): built in `crates/engine/src/timers.rs`. One
    `Timers` resource holds a binary heap for each key type, which
    `App::add_timers::<K>()` adds with its `TimerFired<K>` event. The
    timers keep a clock of their own, which `App::update` moves on as
    each tick starts unless the game is paused; `nadir::timers`, first
    in `Gameplay`, doesn't run while paused. A wait or period of 0 counts
    as 1, a repeating timer that fired late comes due again on its grid,
    and `cancel` reads every timer of its key type. A save writes the
    global `Timers`: the clock, the next sequence, and each key type's
    timers by due tick and sequence, leaving out those whose entity has
    no `SaveId`. The save format stays at version 1.
  - Note (2026-12-15): 15 tests in `crates/engine/src/timers/tests.rs`,
    of which the one that counts allocations needs `dev`, and two doc
    examples.
    Of 25 bugs planted by hand in `timers.rs`, `app.rs` and
    `reflected.rs`, one at a time, each applied and compiled, the tests
    caught all 25. `cargo xtask bench timers` on December 15, 2026, on an
    x86_64 Linux machine under a load average of 12 to 20:
    `timers_tick_100k` 15.8 µs median and `timers_cancel_100k` 332 µs.
    Neither is in `bench/baseline.json` yet.
  - Depends: M9.7
  - Do: a `Timers` resource with `schedule_in`, `schedule_every` and
    `cancel`, keyed by a reflected value of the game's; an engine system,
    first in `Gameplay`, that turns due timers into `TimerFired` events;
    timers saved, naming entities by `SaveId` (`ecs.md`, "Saved timers").
  - Accept: timers fire by due tick, then by sequence; a cancel holds; a
    repeating timer doesn't drift over 10^6 periods; a save and load in
    the middle of a wait fires at the same tick; a timer for a despawned
    entity is dropped; no allocation once warm; a benchmark of 100,000
    timers.
  - Verify: `cargo test -p nadir_engine`; `cargo xtask bench timers`

- [x] **M14.2 — render and cook: particle pools and emitter files**
  - Note (2026-12-11): the study's G9, first part (ADR-0104).
  - Note (2026-12-15): the user's choices, asked on that date
    (ADR-0122): at most 20,000 particles alive at once
    (`MAX_PARTICLES`), and a budget of their own in
    `docs/00-overview.md`, beside the 10,000 sprites: moved and packed
    in 2 ms or less a frame, one draw call per emitter and atlas page.
    Drawing the pools' runs moved to M14.3, with the change it needs to
    `RenderFrame`, the renderer's plan and `FrameStats`; the user also
    approved this task's change across five crates (codec, render, cook,
    bench and xtask).
  - Note (2026-12-15): built as `render.md`, "Particles", and
    `assets-and-codecs.md`, "Emitter file reader" and "Particle
    emitters", describe. The emitter file is read by `nadir-codec`
    (`emitter::read` and `emitter::parse`), as the cook may not depend on
    nadir-render; the cook checks every `.jsonc` below `data/particles/`
    and fails on a malformed one with its file and field. Its rate is an
    `f64` and its bursts' times whole milliseconds, and a pool's
    emitting clock counts whole nanoseconds, so that a pool makes
    exactly `floor(rate × t)` particles in `t` seconds, at 144 a second
    in steps of 6,944,444 ns or at 0.7 a second alike. With too little
    room, a pool keeps the newest particles and counts the rest as
    refused. A new fuzz target, `emitter`, with three seeds, is in the
    nightly workflow's list too.
  - Note (2026-12-15): 13 tests beside the reader, 14 beside the pools
    (one of them, that a pool allocates nothing once warm, by its arrays'
    capacities and addresses, as nadir-render can't count allocations),
    two in the cook's data tests, and one in xtask that reads the fuzz
    seeds. Of 56 bugs planted by hand in `emitter.rs`, `particles.rs` and
    the cook, one at a time, each applied and compiled, the tests caught
    48 at first; four tests of the pools were made stricter, and then
    caught 55. The one left mixes a curve between its keys as
    `a + (b − a) × t`, which changes a value there by rounding alone: at
    a key, the curve gives the key's value without mixing.
    `cargo xtask bench particles` on December 15, 2026, on an x86_64
    Linux machine under a load average of about 8: `particles_20k`
    (40 pools of 500, full, updated and packed each iteration) 322.1 µs
    median and 329.0 µs p95, and 387.2 µs and 397.4 µs in a later run.
    It is not in `bench/baseline.json` yet. The
    fuzz smoke of `emitter` ran 22,590,693 inputs in 30 s with no
    finding.
  - Depends: M13.5, M5.6
  - Decide first: the cap on live particles (recommended: 20,000), and
    whether particles count in the 10,000-sprite budget or get a budget
    of their own in `docs/00-overview.md` (the user's to set).
  - Do:
    - A `particles` module in `nadir-render` that knows nothing of
      entities: a pool per emitter with a fixed capacity, kept as arrays;
      the update; packing into sprite instances, one sort key per emitter
      (`render.md`, "Particles").
    - `EmitterDef`, cooked from `data/particles/*.jsonc` and checked by
      the cook: rates and bursts; ranges of lifetime, speed and spread;
      drag and acceleration; size and color curves of up to eight keys;
      the atlas clip; the blend mode; the layer
      (`assets-and-codecs.md`, "Particle emitters").
  - Accept: a pool allocates nothing after warm-up; an emitter makes
    exactly its rate at a fixed step; curves evaluate exactly at their
    keys; a malformed definition fails the cook with its file and field,
    never a panic; a benchmark of 20,000 particles updated and packed.
  - Verify: `cargo test -p nadir-render -p nadir-cook`;
    `cargo xtask bench particles`; `cargo xtask cook`

- [x] **M14.3 — facade: particle emitters and bursts**
  - Note (2026-12-16): done. `crates/engine/src/particles.rs` has the
    `Emitter` asset, the `ParticleEmitter` component and the `Particles`
    resource, run by `nadir::particles` (frame `Animate`) and drawn by
    `nadir::extract_particles` (frame `Extract`, not while loading).
    Render draws `RenderFrame::particles`, a `ParticleList`, each run
    after the sprites and glyphs of its layer and depth, counted in
    `FrameStats::particles`; the golden scene `particle_burst` shows it.
    F1 has two more lines: the particles drawn and culled, and those
    refused with the emitters waiting, amber once either is above 0.
    The clip is checked as a pool is drawn, not as its file loads, since
    a game may make the clip in code; one missing is logged once. The
    determinism test (`crates/engine/tests/determinism.rs`) gives trails
    to the walkers with flags and bursts each pickup, and still matches
    its hashes, blessed before particles existed, at three pacings. A
    steady frame of particles allocates nothing (`dev`'s counter). Not
    measured: the facade's extraction against the 2 ms budget, which
    M14.2's `particles_20k` bench covers for the pools alone.
  - Note (2026-12-11): the study's G9, second part (ADR-0104).
  - Note (from M14.2, 2026-12-15, the user's choice, ADR-0122): this task
    also draws the pools' `ParticleRun`s: a list of them in
    `RenderFrame`, the renderer's plan placing each run at its sort key
    among the sprites and tile layers, and a count in `FrameStats`. It
    keeps the particles of every pool together to `MAX_PARTICLES`
    (20,000), counts a pool's refusals in F1's stats, and loads emitter
    files as assets, checking that each one's clip is in an atlas.
  - Note (from M13.6, ADR-0119): cull particles with
    `Camera2D::cull_rect`, as `nadir::extract_sprites` culls sprites: a
    box that only touches the rect is culled.
  - Note (2026-12-16): the user's choices, asked on that date
    (ADR-0123): each pool reserves its capacity under the cap, so a burst
    that does not fit is dropped and counted as refused, and an emitter
    that does not fit waits; `Clips::add_atlas` gives each untagged sprite
    a clip of its first frame, named by the sprite, which an emitter file
    may name; and `ParticleEmitter` is added in code, not reflected (the
    backlog has reflecting it).
  - Depends: M14.2, M13.1, M13.6, M5.17
  - Do: a `ParticleEmitter` component that follows its entity and its
    rotation; `Particles::burst(def, position, direction)`; particles run
    in the `Animate` frame stage on a random stream of their own, are
    never saved or hashed, and are culled as sprites are; a full pool
    refuses new particles and counts them in F1's stats; definitions
    reload while `cargo dev` runs (`render.md`, "Particles").
  - Accept: a golden scene of a burst; gameplay's random numbers don't
    change with the frame rate; a replay matches with emitters on; a full
    pool's refusals are counted.
  - Verify: `cargo test -p nadir_engine`; `cargo xtask golden`

- [x] **M14.4 — render: strips and vector shapes**
  - Note (2026-12-16): done. `crates/render/src/strip.rs` has
    `StripList`, `StripPoint`, `StripDraw`, `StripFill`, `StripShape`
    (not `Shape`, which the prelude has from collision) and
    `StripVertex`; a list makes each strip's vertices as it is pushed,
    mitered up to `STRIP_MITER_LIMIT` (4) and beveled past it, its ends
    square. `RenderFrame::strips` is drawn after the tile layers,
    sprites, glyphs and particles of its layer and depth, and
    `UiList::strip` and `shape` keep their place among the UI's sprites
    and texts; a run of one texture and blend mode, with nothing between,
    is one draw of the new `strip` program, which has a pipeline in each
    mode (11 pipelines in all). `FrameStats::strips` and `ui_strips` count
    them. Golden scenes `strip_joins`, `strip_thin_lines` and
    `strip_arcs`, drawn on llvmpipe and blessed after the session looked
    at them, 8 times enlarged; a person should look at them before they
    are committed. The facade's steady-frame test
    (`crates/engine/src/app.rs`, `steady_frames`) draws three world strips
    and a UI ring and counts no allocation. The shader parity test,
    `the_glsl_declares_exactly_the_interface`, covers the strip program.
    Of 10 bugs planted by hand, each applied and compiled, the tests
    caught 9; the tenth, dropping the check of a point's `u`, changes
    nothing, as every vertex's `u` is checked after. A `u` per point
    skews a texture a little over the segments beside a mitered turn,
    whose outer side is longer, so `strip_joins` repeats its texture
    along a straight strip. Not measured: strips against a frame budget;
    no bench draws them.
  - Note (2026-12-16): the user's choices, asked on that date
    (ADR-0124): a strip moves whole onto the pixel grid, by the offset
    that puts its first point on a pixel's center (lines) or on a whole
    pixel (fills), in the world and in the UI. The rest of ADR-0124 is
    this task's own design, Proposed.
  - Note (2026-12-16, as M14.5 started): the user accepted the rest of
    ADR-0124 as it stood, which is now Accepted.
  - Note (2026-12-11): the study's G10, first part (ADR-0104).
  - Depends: M13.5, M7.3
  - Decide first: whether pixel-perfect mode snaps a strip's points to
    whole virtual pixels.
  - Do:
    - Strips in `RenderFrame` and in `UiList`: points, each with a width,
      a color and a `u` along the texture; mitered joins up to a limit;
      an atlas region stretched or repeated; any blend mode; a run with
      one texture and mode is one draw; a new `strip` program
      (`render.md`, "Strips and vector shapes").
    - Helpers on strips: line, polyline, circle, arc, rectangle outline,
      convex fill, ring and sector.
  - Accept: golden scenes of joins, thin lines at zoom 1, and arcs; no
    allocation once warm; repeated points, zero widths and NaN drawn as
    nothing, without a panic; the shader parity test passes.
  - Verify: `cargo test -p nadir-render`; `cargo xtask golden`

- [x] **M14.5 — facade: trails, and debug drawing on strips**
  - Note (2026-12-17): the user accepted the rest of ADR-0125, this
    task's own design, when M14.7 was started.
  - Note (2026-12-16): done. `crates/engine/src/trails.rs` has `Trail`
    (`#[non_exhaustive]`: `new(draw, ticks, width, color)`, `ticks`,
    `places` and `clear`, and the public fields `draw`, `width` and
    `color`) and `MAX_TRAIL_TICKS` (3,600). `nadir::trails`, in the
    tick's `Input` stage after `nadir::saves`, and not while paused, keeps
    where the last tick left each trailed entity, in a ring of `ticks + 1`
    places made with the trail; `nadir::extract_trails`, in `Extract`
    after the particles, and not while loading, draws each trail as one
    strip from where its entity is drawn, each place `k + alpha` ticks
    old, its end between its two oldest places at `ticks` old, so it
    shrinks smoothly; the width, the color's alpha and the `u` follow the
    age. Paused, a trail is drawn at `alpha` 1, where the paused sprites
    stand. `nadir::snapshot` gives a trailed entity a `PrevTransform`.
    Render has `WorldToScreen`, which `Renderer::world_to_screen` now uses.
    F4's overlays and the game's marks draw their lines as UI strips 1
    output pixel wide, in a view at `UiScale::Free(1.0)` cut to the
    virtual image, after the game's UI and before the debug windows (their
    texts and the inspector's outline are as they were); a circle is one
    strip, not 24 lines. The 13 debug UI tests that read the overlays'
    sprites now read the UI strips, mapped back to the world, for the same
    shapes, and fleet's
    `the_headings_overlay_draws_each_ships_headings_while_f4_shows_it`
    counts strips: an arrow is 2, not 3 sprites. A test was added for an
    arc of a negative radius, drawn through its center on the other side,
    as before. The facade's golden scene `trail` (320 × 180), a trail 30
    ticks long turning a corner, was drawn on llvmpipe and blessed after
    the session looked at it, 3 times enlarged; a person should look at
    it before it is committed. It shows the virtual image's pixels: the
    width falls 2 pixels at a time, the last stretch under a pixel wide
    is not drawn, and one pixel stands out at the head's corner, where
    width 8 puts an edge on a pixel center (ADR-0124's even widths). The
    facade's steady-frame test draws four trails beside its strips (7
    strips in 2 batches) and counts no allocation, as does
    `a_steady_frame_of_trails_allocates_nothing`. Of 15 bugs planted by
    hand, each applied and compiled, the tests catch all 15; one, an arc
    of a negative radius on the wrong side, only through the test added
    for it.
  - Note (2026-12-16): the user's choices, asked on that date
    (ADR-0125): the debug lines go in the UI at the window's pixels, over
    the game's HUD and under the debug windows; trails are added in code
    only, never reflected, saved or hashed. The rest of ADR-0125 is this
    task's own design, Proposed.
  - Note (2026-12-11): the study's G10, second part (ADR-0104).
  - Note (from M14.4, ADR-0124): a strip snaps and y-sorts by its first
    point, so a trail should push its newest point, at its entity, first:
    it then moves with the entity and sorts where it is. The renderer
    culls no world strip. `RenderFrame::strips` draws into the virtual
    image, whose pixels are scaled up into the window, so a line a
    screen pixel wide at any zoom needs the UI list
    at `UiScale::Free(1.0)`, its points mapped with
    `Renderer::world_to_screen`.
  - Note (from M13.6, ADR-0119): cull strips by their box with
    `Camera2D::cull_rect`, as sprites are culled.
  - Note (from M13.7): the game's marks are drawn by `marks` in
    `crates/engine/src/debug_ui/draw.rs`, with the same `Pen` as F4's
    overlays: the world's into `RenderFrame::sprites`, the screen's into
    `RenderFrame::ui` in its default view, before the debug UI's windows.
    The pen's thin sprites are what strips replace, in both.
  - Depends: M14.4, M13.7
  - Do: a `Trail` component that keeps an entity's last positions, one a
    tick, in a ring buffer, drawn as a strip that narrows and fades;
    `DebugDraw` (M13.7) and F4's overlays drawn with strips, a screen
    pixel wide at any zoom (`debug-tools.md`, "Debug drawing for
    games").
  - Accept: a golden scene of a trail; a steady frame allocates nothing;
    F4's overlays show what they showed.
  - Verify: `cargo test -p nadir_engine --features dev`;
    `cargo xtask golden`

- [x] **M14.6 — collision and facade: steering and local avoidance**
  - Note (2026-12-17): the user accepted the rest of ADR-0126, this
    task's own design, when M14.7 was started.
  - Note (2026-12-11): the study's G7 (ADR-0104).
  - Note (from M13.1): sample directions round the desired one with
    `Vec2::rotate`, which gives the same bits on every system; nadir-core
    has no `atan2` of its own, and ADR-0025 bars std's from the tick.
  - Note (2026-12-16, the user's choices, ADR-0126): the game's AI writes
    the desired velocity into `Steering`, and the engine only avoids; and
    `Steering` is added in code, not reflected or saved. The user first
    chose reciprocal sampling (each of two agents that steer takes half
    the avoiding), from a prototype of two agents of equal speed; wider
    tests the same day showed it overlapping and switching direction up
    to 75 times, and the user then chose to predict a neighbor that
    steers by the velocity it wants, with a convention to keep right.
  - Note (2026-12-16, as built): `nadir-collision`'s behaviors (`seek`,
    `flee`, `arrive`, `orbit`, `follow_path`, `pursue`,
    `intercept_point`) and avoidance (`Agent`, `Neighbor`, `Danger`,
    `neighbors`, `avoid`); the facade's `Steering` component, `Dangers`
    resource and `nadir::steering`, first in `Movement` and held while
    paused; F4's overlay "Steering"; and `steering_1k`
    (`collision.md`, "Steering"; ADR-0126, still `Proposed` in the parts
    that are M14.6's own design).
  - Note (2026-12-16, measured on an i7-11800H, one thread):
    `steering_1k`'s median is 3.1 to 3.4 ms over three runs (p95 3.4 to
    3.6 ms), of which the `circle` queries are about 1.4 ms; it was 4.1
    ms before `neighbors` kept the 8 nearest in one pass and `avoid`
    returned a desired velocity that meets nothing at once. It has no
    entry in `bench/baseline.json`, like the other benchmarks of M13 and
    M14. The 2,000 head-on pairs and 1,000 crossings never overlap, and
    changed direction at most 7 times when the tests were written (they
    allow 10); the crowd of
    12 overlaps by 6.24 px, which is not asserted, and its hash is pinned
    at `7_751_119_967_361_036_951`. Of 14 bugs planted by hand, the tests
    caught 13, and the last (an agent's own hull taken for its neighbor)
    once a test of a ship with a tail was added.
  - Depends: M9.5, M13.7
  - Do:
    - Pure functions in `nadir-collision`: seek, arrive, flee, orbit,
      follow a path and pursue, each giving a desired velocity;
      `intercept_point` for leading a moving target; avoidance by
      sampling 16 directions round the desired one, scored by the time
      until meeting at most eight neighbors and by the danger zones a
      game registers (`collision.md`, "Steering").
    - A `Steering` component and an engine system before movement that
      writes `Velocity` for the entities that have one, with an F4
      overlay of desired against actual velocity and the danger zones.
  - Accept: two agents head-on pass without overlapping; arrive stops
    within its tolerance without overshooting; the intercept point hits
    a target at constant velocity; the same input gives the same result;
    a benchmark of 1,000 agents.
  - Verify: `cargo test -p nadir-collision -p nadir_engine`;
    `cargo xtask bench steering`

- [x] **M14.7 — fleet: effects, cooldowns and ships that steer**
  - Note (2026-12-17): the user played `cargo run -p fleet` and asked
    for the box to be ticked, which closed the check by hand this task
    was waiting on: that the trails, bursts and explosions, the
    shields' arcs and flashes, the beam and its cooldown, and a wave
    that comes in its V and breaks off to circle the ship play as a
    fight. Which of the beam's three bindings were tried was not said.
  - Note (2026-12-17): the user's choices, asked on that date: every
    ship has a shield, an arc round its nose that stops shots before its
    hull, the player's strong and wide and a raider's weak and narrow, so
    that flanking a raider gets past it; it drops when its points run out
    and comes back after a delay on a timer. The player fires a beam, a
    second weapon held on Shift, the right mouse button or the pad's `B`,
    with a cooldown on a timer; replays recorded before it no longer
    play. A wave arrives in a V behind a leader that heads for the
    player's ship, and breaks off to circle it once near or once one of
    them is hit. The user also accepted ADR-0125 and ADR-0126 whole.
  - Note (2026-12-17): built in `games/fleet/src/`: `shields.rs` and
    `beam.rs` (new), `weapons.rs`, `raiders.rs`, `battle.rs`,
    `flight.rs`, `art.rs`, `main.rs` and `replay.rs`; the emitters
    `data/particles/spark`, `shield`, `explosion` and `debris.jsonc`;
    `sprites/beam.png`, from `make_sprites.py`; and a `Shield` in both
    ships' prefabs and a `Beam` in the player's.
  - Note (2026-12-17): effects. Each flame leaves a `Trail` (the ship's
    30 ticks and 5 px wide, a raider's 20 and 4), of the glow's right
    half, drawn added in the flames' layer under the hulls, as bright as
    the flame: alpha 60 at rest to 255 at full thrust. A hit bursts
    particles back the way the shot came (`Particles::burst`, the shot's
    rotation plus π, no `atan2`): 10 sparks on a hull, 12 blue on a
    shield; a ship that breaks up bursts 40 of fire and 12 embers. The
    bursts are made in code, so no entity carries an emitter, and the
    backlog's reflected `ParticleEmitter` is still not needed. The
    sprite glows with a `Fade` are gone.
  - Note (2026-12-17): shields. `Shield { points, max, arc, radius,
    recharge, flash }`: the player's 40 points, half a turn wide, 22 px
    out, full again 240 ticks after the last hit on it; a raider's 12, a
    third of a turn, 20 px, 300 ticks. A shot or the beam that crosses
    the shield's circle where its arc covers it stops there (a segment's
    entry into a circle, with `+ - * / sqrt` alone), before the hull: a
    weapon checks the foes' shields and the hulls in the collision
    world, and a shield as near as a hull wins. At 0 points it is down
    and lets everything through until its `Recharge` timer fires; a hit
    on it puts the timer back. It is drawn as an `Arc` strip of the glow,
    4 px wide, added, in its side's color with alpha 70 to 200 as its
    points go, and white for the 6 ticks after a hit; one that is down
    is not drawn.
  - Note (2026-12-17): the beam. `Beam { reach: 240, damage: 0.75,
    most: 60, cooldown: 180 }`, from the ship's nose, 15 px ahead, on
    `Act::Beam` (the left Shift, the right mouse button, the pad's `B`):
    each tick it fires, a segment cast along the ship's heading stops at
    the first shield or hull, which takes its damage. It fires 60 ticks at
    most, then cools 180 on its `Cooled` timer, from the tick it is let
    go if sooner. Its touch bursts particles each fourth tick of the
    timers' clock, and plays no sound. It is drawn as a strip of
    `sprites/beam`, repeated each 16 px and scrolling outward 8 lengths a
    second with the simulation's time, so it stands still in a pause.
  - Note (2026-12-17): timers, one key type each: `Reload` (a turret's
    cooldown; a raider's turrets also wait 90 ticks after it comes, which
    was `Turret::wait`), `Recharge`, `Cooled`, and `Next` (`Wave`,
    `Return`). The first three name an entity, so a broken-up ship's are
    dropped. A wave now comes exactly `WAVE_PAUSE` (120) ticks after the
    tick that finds the raiders gone, and the player's ship `RESPAWN`
    (150) ticks after it breaks up: a tick sooner than the counters
    were. The turrets fire on the same ticks as before.
  - Note (2026-12-17): the raiders steer with `Steering::new(19)`, their
    hull reaching 18.4 px. Each tick `pilot_raiders` writes `desired`: in
    formation, the leader `pursue`s the player's ship at 90 px/s and each
    of the others goes at the leader's velocity plus `arrive` at its slot
    (60 px/s, slowing within 45 px); once the wave breaks off, each
    `orbit`s the ship 150 px out at its top speed, every other one the
    other way. `course` first holds that to what the raider's flight
    allows in a tick (a turn of 2.4 rad/s, a change of speed of its
    thrust, its top speed), and its hull turns toward it; `fly` skips a
    ship that steers, so a raider's `damping` goes unused. The wave comes
    in a V, its leader 520 px out the way of `wave_bearing`, each rank
    30 px further back and 32 px further out, the odd ones to port; it
    breaks off when its leader is within 260 px of the ship, when one of
    it is hit, on its shield or its hull, or when its leader is gone.
  - Note (2026-12-17): measured over 900 ticks of a wave against a ship
    that sits still, sampled each 10 ticks to tick 300 and each 30 after:
    the others held their slots within 1.5 px; the wave broke off between
    ticks 181 and 190, its leader just within 260 px; the first raider
    fired between ticks 201 and 210; from tick 600 they circled 146 to
    184 px out; and two raiders came as near as 35.8 px, center to
    center, under twice the steering's radius, as avoidance does its best
    (ADR-0126). Counted each tick, their 24 shots all met the ship's
    shield or hull. The battle's test checks each tick that no hull meets
    another, by an exact test of their convex parts, the others within
    2 px of their slots, the break within 4 px inside 260, and the ring
    from tick 600 within 140 to 230 px.
  - Note (2026-12-17): 50 tests with no window, 51 with `dev`: flight
    (7), the turrets' aim (2), the raiders (5: the V's slots, `course`
    turning by the turn rate, changing speed by the thrust up to the top
    speed, and stopping on a wish that is not a number), the shields (5:
    a segment's entry into a circle and each way it misses, the arc's
    cover, meeting only while up, the arc's color), the game (28, among
    them the opening in a V with shields, the beam, steering and trails;
    a trail as bright as the thrust; sparks where a hit lands, back the
    way the shot came, gone after 0.3 s; a shot stopped on a shield and
    one from the side on the hull; a shield's flash and color; a shield
    with no points letting shots through until it recharges on tick 303;
    the beam stopping at the shield, then the hull, its damage each tick,
    its bursts each fourth tick, and its draw; the beam's 60 ticks, then
    180 of cooling, and cooling from the tick it is let go; a hit or a
    lost leader breaking the V; a 900-tick battle; a raider with no ship
    slowing to a stop; the drawn place and turn across ±π; the wave and
    the return each on one timer), and the replay (3), now with Shift
    held from frame 330 to 400.
  - Note (2026-12-17): the tests M13.8 wrote that changed: the opening
    (a V 520 px out, not a ring at 320); the shots at a hull's outline,
    which first take the raider's shield down, as it now stops a shot
    from ahead; the spark and the break-up, which count particles, not
    glows; the sights (`cooling` for `wait`); the raiders' thrust and
    push apart, gone with the push, for `course`'s tests, the stop and
    the battle's hulls; the raiders closing in, now the 900-tick battle;
    the next wave and the player's return, on their timers, a tick
    sooner, and with no second timer; and the replay's fight, which
    holds the beam.
  - Note (2026-12-17): 25 bugs planted by hand, one at a time, each
    applied and compiled: the tests catch all 25. The first round caught
    23 of 24; the one left, a ship drawn at its new rotation rather than
    turned between its last two ticks, is caught by the test of the drawn
    place and turn added then, as is a second, a turn the long way
    across ±π. Before the round, a reading of what no test checked added
    the beam's bursts each fourth tick to its test, and dropped the
    turrets' `Timers::cancel` before a reload as dead code: a turret
    fires only while it is not cooling, so it has no timer then.
  - Note (2026-12-17): Linux check of `cargo run -p fleet --features
    dev` in this XWayland session, driven by `XSendEvent` from a script,
    not played by a person, with Mesa forced, the config and data
    folders in a scratch folder and `NADIR_ALSA_DEVICE=null`, and the
    window captured: the wave came in its V with its shield arcs ahead of
    it; the engines left trails; the player's shield arc showed round
    its nose; Shift drew the beam from the nose; the first wave broke up
    in bursts of fire, and the second came. F1 said 60 fps, no
    allocations a frame, and no particles refused. That run's first
    capture, before the script sent a key, showed a trail behind the
    ship, as if it had moved, which is not explained; a second run that
    sent no input showed the ship still, with no trail. The captures
    are stills: the beam's scroll was not seen moving.
  - Note (2026-12-11): the fleet game pulls in M14 (ADR-0104).
  - Note (from M13.8): the game counts its cooldowns and respawns in
    ticks itself: `Turret::wait` and `cooldown`, and `Battle`'s
    `next_wave` and `respawn` (`games/fleet/src/battle.rs`), which move
    onto timers here. Its raiders steer in `raiders.rs`, spiraling onto
    a ring round the player's ship and pushing off each other within
    48 px, which the steering of M14.6 replaces; its glows are sprites
    with a `Fade`, which particles replace.
  - Note (from M14.5, ADR-0125): add a ship's trail in code,
    `Trail::new(draw, ticks, width, color)`, with an additive
    `StripDraw` of a glow texture. A trail sorts by its first point,
    where its entity is drawn, and a strip is drawn after the sprites of
    its layer and depth, so one in the ship's layer covers the ship: give
    its `StripDraw` a lower layer to draw it under the ships. Give the
    trail to the ship's entity, or to a child at its engines, which it
    follows. A respawn that moves a ship draws a line from where it died:
    call `Trail::clear` then.
  - Note (from M14.6, ADR-0126): give each raider `Steering::new(radius)`
    and, in `Gameplay`, write its `desired` from `orbit` round the
    player's ship or `pursue`, in place of `raiders.rs`'s push within
    48 px. `nadir::steering` writes the `Velocity` of every entity with a
    `Steering` each tick, so the game sets only `desired`; to slow a
    ship, give it a slower `desired`, as avoidance keeps its speed. A
    neighbor is a solid collider on a layer in the `Steering`'s `mask`,
    and incoming fire can be `Dangers` zones that move.
  - Note (from M14.1, ADR-0121): give each kind of timer a key type of
    its own, add it with `App::add_timers::<K>()` before scheduling one,
    and read its `TimerFired<K>` events in `Gameplay`. A timer whose
    key names the ship through `TimerKey::entity` is dropped unfired
    when it comes due after the ship is despawned, so a destroyed
    turret's cooldown needs no cancel.
  - Depends: M13.8, M14.1, M14.3, M14.5, M14.6
  - Do: engine trails, explosions, hits on shields, beams and shield
    arcs; weapon cooldowns and respawns on timers; AI ships that hold
    formation, circle a target and keep clear of each other; tests with
    no window.
  - Accept: a battle with effects and steering ships plays, and its
    replay matches.
  - Verify: `cargo xtask ci`; `cargo run -p fleet`, played (manual)

**Exit criteria (M14):** a fleet battle shows trails, explosions, beams
and shields; ships steer round each other; cooldowns and respawns run on
saved timers.

---

## M15 — Game UI: screens, drag and drop, world views

**Goal:** the menu kit grows into a UI toolkit for game screens: layout,
widgets, scrolling, tooltips, modal windows, drag and drop, styles, and
views of the world inside a panel.

- [x] **M15.1 — facade: the UI toolkit's layout and containers**
  - Note (2026-12-11): the study's G16, first part (ADR-0104). It grows
    the menu kit's immediate-mode model (ADR-0076).
  - Note (2026-12-19): the user's choices, asked on that date: the
    toolkit is a crate of its own, `nadir-ui`, at layer 4 over
    nadir-render (not layer 3, which a crate over nadir-render cannot
    be), and nadir-debug's UI keeps its own code (ADR-0127, whose other
    part, M15.1's own design, is proposed until the user accepts it).
  - Note (2026-12-19): the user accepted the rest of ADR-0127, M15.1's
    own design, later that day.
  - Note (2026-12-19): built in `crates/ui/` (new: `id.rs`, `layout.rs`,
    `anchor.rs` and `focus.rs`, their tests, `tests/allocations.rs`, a
    README, and copies of `LICENSE` and `NOTICE`), re-exported as
    `nadir::ui`; the menu kit in `crates/engine/src/menu.rs` on its
    `Layout`, its API unchanged; `docs/subsystems/ui.md`. nadir-ui is in
    the dependency matrix (`docs/01-architecture.md`,
    `xtask/src/layers.rs`) and is the 16th crate for crates.io
    (`xtask/src/crates.rs`): the release after 0.5.0 publishes it first,
    with a token that may make new crates (`docs/05-release.md`).
  - Note (2026-12-19): no golden scene drew the sandbox's menus, so
    four were added (`games/sandbox/src/golden.rs`: `menu_main`,
    `menu_display`, `menu_audio`, `menu_controls`, at 480×270 in the
    cooked font) and blessed from the menu kit before it moved; after,
    each matched with 0 pixels differing.
  - Note (2026-12-19): review found that a fill along the flow of a row
    or a column that fits its children grew each pass by the room of
    the children after it, as it took the rest of the size from the
    pass before. It now fits there, with a regression test that failed
    before the fix.
  - Note (2026-12-19): 24 bugs planted by hand (19 in nadir-ui, 5 in the
    menu kit's move), each checked to apply once and compile. The tests
    caught 21; two tests were then added (a hundred widgets of one id,
    whose first a sort that drops their order loses, and the weight of
    a gap across against one along), and they caught 23. The 24th,
    `space` moving a grid's cursor, changes nothing, as a grid never
    reads its cursor.
  - Depends: M9.2, M7.3
  - Decide first: whether the toolkit stays in the facade's `menu`
    module or becomes a crate of its own, `nadir-ui` at layer 3 over
    `nadir-render` and `nadir-input` (an ADR either way); whether the
    debug UI shares its code.
  - Do:
    - `docs/subsystems/ui.md`, in the specs' shape, with its row in
      `AGENTS.md`'s "Read before working".
    - Rows, columns, grids of fixed cells and overlays, with padding,
      spacing, sizes, and anchors to the screen's edges or to a world
      position through `world_to_screen`; each widget's last size kept by
      its id, so layout is one pass a frame.
    - Ids from a hash of the label path, explicit for list rows; focus
      moving to the nearest widget in the pressed direction, scoped per
      window.
    - The menu kit's screens on the new layout, showing what they show
      today.
  - Accept: layout tests with exact rectangles; focus moves; the
    sandbox's menus unchanged in their golden scenes; no allocation once
    warm.
  - Verify: `cargo test -p nadir_engine` (and the toolkit's crate, if it
    has one); `cargo xtask golden`

- [x] **M15.2 — facade: the UI toolkit's widgets**
  - Note (2026-12-11): the study's G16, second part (ADR-0104).
  - Note (from M15.1, 2026-12-19): the toolkit is the crate nadir-ui
    (ADR-0127): build the widgets there, each measuring itself and
    placed by `Layout::widget` or `Layout::focusable`, and the facade's
    glue in the facade. nadir-ui gets nadir-input as a dependency when a
    widget reads input; the matrix allows it already.
  - Note (2026-12-19, as built; ADR-0129): nadir-ui's `Ui`
    and `UiPass`, whose methods are the widgets; `UiInput` and `Press`;
    `TextMeasure`, `FontMeasure` and `GlyphAt`; `UiStyle`, `UiColors`
    and `NineSlice`; and `Container::scrolled` with `Layout::current`,
    `extent` and `scope`. The facade's `TickUiEvents` and
    `read_ui_input` (`ui.md`, "Widgets"). "A drag" in the Do line is the
    scroll bar's thumb; dragging the content is not built. A pass's
    recording is replayed by `Ui::draw` in a frame system.
  - Note (2026-12-19, measured on an i7-11800H, one thread): `ui_500`,
    a pass of 500 widgets in a scroll area and its replay into the UI
    list, has a median of 103 to 109 µs over three runs (p95 106 to
    112 µs). It leaves out the renderer's glyphs and batches, and has no
    entry in `bench/baseline.json`, like the other benchmarks of M13 to
    M15. The golden scene is `ui_widgets`; the allocation test runs a
    screen of every kind of widget for 20 warm passes. Of 19 bugs planted
    by hand, the tests first caught 16; three tests were made stricter
    (a held direction among seven buttons, a slider drag that rounds up,
    a press on the track below the thumb), and then caught all 19.
  - Note (2026-12-21): the user accepted ADR-0129, M15.2's design, as
    written.
  - Depends: M15.1, M7.5
  - Do: panels framed by nine-slice sprites (corners kept, edges and
    middle stretched), labels that wrap, rich text
    with colors and inline icons, images, buttons, toggles, sliders,
    progress bars, lists with selection, scroll areas clipped by
    `UiView::clipped` and moved by the wheel, a drag or a pad, tabs, and
    text fields on the text input mode (`ui.md`).
  - Accept: a test per widget, scroll limits among them; a golden scene
    of a reference screen; a screen of 500 widgets laid out and drawn,
    with its time recorded in the task's notes; no allocation once warm.
  - Verify: `cargo test -p nadir_engine`; `cargo xtask golden`;
    `cargo xtask bench ui`

- [x] **M15.3 — facade: drag and drop, tooltips, modal windows and menus**
  - Note (2026-12-11): the study's G16, third part (ADR-0104).
  - Note (2026-12-21): built as ADR-0130 describes, in nadir-ui
    (`widgets/drag.rs`, `widgets/popup.rs`), nadir-input (replay format
    version 2) and the facade (`player_commands.rs`, `ui_press`). Asked
    how a drop by the pointer should reach replays, the user chose player
    commands: the game sends each change a click or a drop makes as a
    command of its own type, which replays record with the actions. The
    user accepted the rest of ADR-0130 as written the same day.
  - Note (2026-12-21): `DRAG_START` is 3 UI units and `TOOLTIP_DELAY` 30
    passes (0.5 s). The pad carries only within the active focus scope;
    a modal window and a context menu hold the pointer from the pass after
    they first show to the end of the first pass that does not show them.
    `UiInput` gained `menu`, and `ReplayErrorKind` `UnreadableCommands`:
    breaks recorded in ADR-0130.
  - Note (2026-12-21): of 14 bugs planted by hand (slots, tooltips, modal
    windows, context menus, player commands and the replay format), the
    tests caught 13; the 14th, a pointer carry judging a slot by the
    focus, is caught by a test added for it. The review also found that a
    context menu closed by back was still drawn for a pass: fixed, with a
    regression test.
  - Depends: M15.2
  - Do: drag and drop with a payload of a game type that each target
    accepts or refuses, by pointer and by pad (confirm picks up, focus
    moves, confirm drops); tooltips; modal dialogs; context menus. A
    click that changes the game reaches it as an action or an event that
    a replay records (`ui.md`).
  - Accept: drag and drop by pointer and by pad; a refused drop returns
    its payload; a modal holds focus; a replay of a session with drags
    matches.
  - Verify: `cargo test -p nadir_engine`

- [x] **M15.4 — facade and cook: UI styles**
  - Note (from M15.3, 2026-12-21): `UiColors` gained `shade`, `accepts`
    and `refuses` (ADR-0130); cook them with the rest of `UiStyle`.
  - Note (2026-12-11): the study's G16, fourth part (ADR-0104).
  - Note (from M15.2, 2026-12-19): `ui_500`, 500 widgets laid out and
    replayed, takes 103 to 109 µs at the median on an i7-11800H, without
    the renderer's glyphs and batches, for the budget to set here.
    `UiStyle` is in code now, with sizes and colors of its own, not the
    menu kit's (ADR-0129).
  - Note (2026-12-21): the user set the UI budget at 0.5 ms for 500
    widgets, and chose one file for both looks: the toolkit's `UiStyle`
    and the menu kit's `MenuStyle`. Built as ADR-0131 describes: the
    reader `nadir_codec::ui_style`, the cook's check of `data/ui/`, the
    facade's `UiTheme` asset and `MenuStyle::of`, and the sandbox's menus
    on `assets/data/ui/menu.jsonc`. The user accepted the rest of ADR-0131
    as written the same day.
  - Note (2026-12-21): `UiColors` gained `title` and `dim`, and its `shade`
    is the menus' 144 of 255, not 128. A frame's sprite must not be
    trimmed: give its PNG a sidecar with `"trim": false`.
  - Note (2026-12-21): with `cargo xtask cook --watch` beside the `dev`
    build, ten edits of the style reached the menus 204 to 444 ms after
    they were saved (median 324 ms), and a malformed one failed the cook
    with its file and field, the menus staying as they were. All 29 golden
    scenes are unchanged. Of 29 bugs planted by hand, in the reader, the
    cook's check, `UiTheme`, its hot reload, `MenuStyle::of` and the
    sandbox's menus, the tests caught all 29.
  - Depends: M15.2, M5.17
  - Decide first: a UI budget for `docs/00-overview.md`, from M15.2's
    measurement (the study proposes about 0.5 ms for 500 widgets; the
    user's to set).
  - Do: a `UiStyle` cooked from data (fonts, colors, frames, spacing),
    checked by the cook, reloaded while `cargo dev` runs; the menu kit's
    look as the default style (`ui.md`; `assets-and-codecs.md`, "UI
    styles").
  - Accept: a style change shows without a restart in `cargo dev`; a
    malformed style fails the cook with its file and field; every golden
    scene unchanged under the default style.
  - Verify: `cargo test -p nadir_engine -p nadir-cook`;
    `cargo xtask golden`; `cargo dev` with a style edited (manual)

- [x] **M15.5 — render and facade: world views inside the UI**
  - Note (2026-12-11): the study's G15 (ADR-0104).
  - Note (2026-12-21): built as ADR-0132 describes, which the user accepted
    as written the same day: `RenderFrame::views` with four `ViewSlot`s,
    `UiList::view_image`, and the toolkit's `UiPass::world_view`. It
    touches nadir-ui, for the widget, and nadir-debug, for the profiler,
    beside nadir-render and the facade.
  - Note (2026-12-21): the golden scene is `world_views`; the 29 others are
    unchanged. Of 36 bugs planted by hand in the four crates, the tests
    caught all 36.
  - Note (2026-12-21): `WorldCulling::shows` asks whether the frame has
    views before it looks at them. Without that, `facade_cull_50k`, whose
    frames have none, took about 1.0 ms in place of 0.86 ms on an
    i7-11800H; with it, the medians of the last commit and of this one, run
    in turn, are within 1%. `sprite_sort_batch` is within noise too. What a
    crowded view costs on the GPU is not measured on real hardware.
  - Depends: M7.3, M13.6
  - Do: extra views in `RenderFrame`, each with a camera, a size and a
    mask of the sprite layers it draws, drawn into pooled render targets
    before the UI pass and shown as an image in a rectangle; at most four
    (`render.md`, "Views inside the UI").
  - Accept: a golden scene with a view in a panel; views share pooled
    targets; a view masked to one layer draws only that layer; each
    view's GPU time in the profiler.
  - Verify: `cargo test -p nadir-render -p nadir_engine`;
    `cargo xtask golden`

- [x] **M15.6 — fleet: a refit screen, a cargo grid and a minimap**
  - Note (from M15.5, ADR-0132): set a world view in the frame's `Camera`
    stage (`RenderFrame::views`), and show it with `UiPass::world_view`.
    The main camera has no mask of layers, so icons for the map alone stand
    far from the battle, or are drawn as UI strips over the map. A view
    shows a unit of the world in one pixel at least: for a wide battle, make
    its image larger than its rectangle.
  - Note (from M15.3): send each move of the refit screen and the cargo
    grid as a player command (`nadir::PlayerCommands`, ADR-0130), and
    record the fleet's replays with `InputRecorder::with_commands`, so
    that a drop by the mouse replays; bind a menu press with
    `nadir::ui_press` for context menus.
  - Note (2026-12-11): the fleet game pulls in M15 (ADR-0104).
  - Note (2026-12-22): the user played `cargo run -p fleet` on Linux, was
    asked how the screens play with the mouse and a real pad, and answered
    that they work and to tick the task. That session's log shows the
    refit screen opened twice and no gamepad connected, so the pad's
    evidence is the virtual pad of 2026-12-21, not a real one.
  - Note (2026-12-21): the user's choices, asked on that date: the refit
    screen opens at any time, and the battle holds still until it closes;
    the hold starts with a fixed stock (a heavy cannon, a repeater, a
    second beam and some goods), with no salvage; and the ship has three
    slots, one on each wing for a gun and one in the nose for a beam.
  - Note (2026-12-21): built in `games/fleet/src/`: `loadout.rs` (the
    items, the slots and the hold), `refit.rs` (the screen and its
    orders), `hud.rs` (the map and the bars) and `look.rs` (the style),
    all new, and `battle.rs`, `flight.rs`, `art.rs`, `replay.rs` and
    `main.rs`; eight item icons and two frames from `make_sprites.py`; the
    sandbox's font, written by its `make_font.py`; and the game's own UI
    style, `data/ui/fleet.jsonc`.
  - Note (2026-12-21): Tab, or the pad's `Back`, sets the game to
    `Paused`, and the battle's systems run `InGame` alone. The screen
    changes nothing itself: a drop is the player command `Order::Move`,
    and closing is `Order::Close`, as whether back closes the screen
    depends on what the pointer carries, which a replay does not hold.
    Replays recorded before this task no longer play.
  - Note (2026-12-21): a weapon fitted during a battle cools for its whole
    cooldown first, so that swapping never fires more often than keeping
    one. A trigger still held as the screen closes fires nothing until it
    is let go, as the pad's `B` closes the screen and also fires the beam.
    A ship that comes back has what the last one had. The `Loadout` is a
    resource, so the world's hash leaves it out, and the replay's test
    compares it beside the hash.
  - Note (2026-12-21): the map is a world view, 96 by 64 pixels, a
    twenty-fifth of the arena, of marks set 4,000 pixels below the
    battle's middle. In a `dev` build, a steady frame of the battle, and
    one of the screen with an item carried, allocates nothing.
  - Note (2026-12-21): checked by 28 new tests (the fleet's tests catch
    all 36 bugs planted by hand), and by the built game, which a script
    drove with a mouse, the keys and a virtual pad. Five sessions with a
    refit by the mouse, recorded from the window, replayed with no window
    to the same hash. No person has played it, and no real pad was used.
    The help names an Xbox pad's buttons on every pad: `InputPrompts`, as
    the sandbox uses it, would name each family's.
  - Depends: M14.7, M15.3, M15.4, M15.5
  - Do: a refit screen where weapons are dragged into slots, by mouse and
    by pad; a cargo grid; tooltips on items; a minimap of the battle;
    bars over ships, anchored to their world positions.
  - Accept: the screens work with the mouse and with a pad; a refit
    changes the ship in battle; the replay matches.
  - Verify: `cargo xtask ci`; `cargo run -p fleet`, played with the mouse
    and a pad (manual)

**Exit criteria (M15):** the fleet game's refit, cargo and map screens
work with a mouse and with a pad, styled from cooked data.

---

## M16 — Threads: a job pool, background jobs and a parallel schedule

**Goal:** heavy loops split across worker threads, slow work that runs
in the background and lands on a fixed tick, and a schedule that runs
systems at the same time when their data doesn't overlap. A game
chooses the single-threaded schedule, the default, or the parallel
one, and both give the same world hash (ADR-0128).

- [x] **M16.1 — core: the job pool**
  - Note (2026-12-19): the user's request: a job pool and background
    jobs for the single-threaded schedule, and a parallel schedule a
    game may choose; `unsafe` only if absolutely necessary (ADR-0128).
  - Note (2026-12-22): the user's choices, asked on that date: the pool
    lives in `nadir_core::jobs`, and ADR-0128's pool design, whose chunks
    are copied into buffers the workers own, is accepted. The question
    gave a throwaway prototype's numbers: copying 5,000 elements in and
    out took 5 to 7 µs, and a warm call allocated nothing.
  - Note (2026-12-22): built as `core.md` ("Jobs") describes, in
    `crates/core/src/jobs.rs`. What the design left open: a loop has at
    most 64 chunks and a pool at most 63 workers; each worker has a queue
    of its own, with room for two chunks; the last chunk is always the
    calling thread's; the function is a closure, cloned for each chunk,
    not a function pointer, so that it can hold an `Arc` of what every
    element reads; and a loop started while the workers share another
    runs on its own thread.
  - Note (2026-12-22): `jobs_map_5k`, the 5,000 moves of
    `collision_slide_5k`, on an i7-11800H (8 cores, 16 threads), x86_64
    Linux: with 15 workers, a median of 0.25 ms in each of three runs of
    `cargo xtask bench jobs`, begun with the CPUs 93% idle; with none
    (`jobs_map_5k_alone`), 1.1 ms, as `collision_slide_5k` itself. Seven
    runs before them, while other projects' tests came and went, gave 0.22
    to 0.41 ms and 1.1 to 1.3 ms. Copying the data in and out takes 2.0 to
    2.4 µs on one thread, about 1% of the pooled loop.
  - Note (2026-12-22): 20 new tests: 19 in `crates/core/src/jobs/tests.rs`
    and the allocations' in `crates/engine/tests/jobs.rs`, a file of its
    own because it counts the whole process; and 2 of the benchmark. The
    pool's tests ran 60 times on a busy machine with no failure. Of 26
    bugs planted by hand in a copy of nadir-core, the tests catch all 26.
    One was missed at first, chunks still given out after a panic, and the
    tests gained a check. Another showed that a loop inside the last chunk
    could take the workers, which the caller now keeps until that chunk
    has run.
  - Note (2026-12-19): the milestone is listed after M15, the user's
    choice, so that the bounds M16.6 adds to `Component` come before
    scripting (M20) and mods (M21) freeze the API.
  - Depends: —
  - Decide first: where the pool lives: `nadir_core::jobs`, which every
    crate can reach (recommended), or a crate of its own; and accept
    ADR-0128's pool design, in which a chunk's data is copied into
    buffers the workers own, so that no `unsafe` lends them the
    caller's slices.
  - Do: `JobPool`, its number of workers fixed when it starts (0 for
    none), the calling thread working too; `map_chunks` splits a slice
    into chunks whose size depends on its length alone, never on the
    number of workers, and writes the results in chunk order; a job's
    panic reaches the caller with the job's name; dropping the pool
    joins its workers; a benchmark `jobs_map_5k` (`core.md`, "Jobs").
  - Accept: results equal, bit for bit, with 0, 1, 2 and 7 workers; a
    warm `map_chunks` allocates nothing (a test with the `dev`
    allocation counter in the facade's tests, as nadir-core may not
    depend on nadir-platform); no new `unsafe`; `jobs_map_5k` measured
    with 0 workers and with all of them, the numbers in a note.
  - Verify: `cargo test -p nadir-core`; `cargo test -p nadir_engine
    --features dev`; `cargo xtask bench jobs`; `cargo xtask ci`

- [x] **M16.2 — facade and collision: the engine's heavy loops on the pool**
  - Note (2026-12-19): the user's request (ADR-0128).
  - Note (from M16.1): `map_chunks` takes elements that are `Copy` and a
    closure that borrows nothing, so what a loop reads for every entity,
    such as `Collisions`' `CollisionWorld`, must be behind an `Arc`, which
    is the caller's alone again after the call (`Arc::get_mut`), and what
    it reads of each entity is copied into a slice first. A loop's scratch
    buffers (`SteeringScratch`'s `found` and `near`) go in a
    `thread_local!`, as `bench/src/benches/jobs.rs` does with its
    contacts. A loop under about 50 µs is faster on one thread.
  - Note (from M16.1): a function that panics on every entity can panic on
    each worker at once, and each panic takes one of the 8 crash reports a
    run may write (M9.6), before the caller's, which names the job.
  - Note (2026-12-22): built as `ecs.md` ("The pool in the facade")
    describes. `Config::threads` is a `Workers`, `Count(0)` by default, as
    ADR-0128 has a game that changes nothing run on one thread. Two loops
    are split: the choices of `nadir::steering`, from 128 entities, and
    the searches of `nadir::triggers`, from 1,000 triggers, in
    `Triggers::update_with`.
  - Note (2026-12-22): no loop of `nadir::movement` is split. An entity
    that slides along colliders sees where the ones before it went. Those
    that move freely don't read each other's results, but moving 5,000 of
    them takes 10 µs on one thread, and 81 µs on the pool with the copies
    in and out. Rebuilding the collision world fills one table in order.
  - Note (2026-12-22): on an i7-11800H (8 cores, 16 threads), x86_64
    Linux, medians of three runs of `cargo xtask bench facade`, begun with
    the CPUs 99% idle. `facade_tick_5k`, in which nothing steers and 500
    triggers are too few to split: 2.6 to 2.7 ms with 0 workers, and 2.7
    to 3.1 ms with 15 (`facade_tick_5k_pool`). `facade_steer_5k`, a new
    benchmark of 5,000 steering ships: 20.2 to 23.8 ms with 0 workers, and
    4.5 to 4.6 ms with 15 (`facade_steer_5k_pool`). Held to two cores, so
    with one worker, that tick takes 11.5 ms, against 18.3 ms. With 0
    workers, neither tick is slower than before this task.
  - Note (2026-12-22): 10 new tests: the pairs with and without workers
    (3, in `trigger.rs`); the steering (4) and `Workers` (1) in the facade;
    5,000 ships for 600 ticks with 0, 1 and 4 workers
    (`crates/engine/tests/threads.rs`, about 30 s unoptimized); and the
    allocations of a warm tick on every thread
    (`tests/worker_allocations.rs`). 1 more is the benchmark's. Of 22 bugs
    planted by hand in a copy of the workspace, the tests catch all 22.
    One was missed at first, a ship's own velocity left out of its choice,
    and the tests gained a check.
  - Depends: M16.1
  - Do: `Config::threads` sets the workers (`Workers::Auto`, one fewer
    than the cores, or `Workers::Count(n)`) and puts the `JobPool` in
    the world as a resource; the loops of `nadir::movement`,
    `nadir::triggers` and `nadir::steering` whose entities don't read
    each other's results that tick split their entities across it, and
    a loop that does stays on one thread (`ecs.md`, "The pool in the
    facade").
  - Accept: the world hash after 600 ticks of 5,000 steering entities
    matches with 0, 1 and 4 workers; a warm tick with workers allocates
    nothing; `facade_tick_5k` measured with 0 workers and with all,
    the numbers in a note.
  - Verify: `cargo test -p nadir-collision`; `cargo test -p nadir_engine
    --all-features`; `cargo xtask bench facade`; `cargo xtask ci`

- [x] **M16.3 — facade: background jobs that land on a fixed tick**
  - Note (2026-12-19): the user's request (ADR-0128).
  - Note (2026-12-22, the user's choices): frame systems get no result
    before its tick until a game asks; ADR-0128's design for background
    jobs is accepted, the jobs running on the pool's own workers, their
    ticks standing still while the game is paused, and a result not taken
    in the tick it lands on dropped; and `Navigation` gains the background
    search as an option, off by default.
  - Note (2026-12-22): built as `ecs.md` ("Background jobs") describes, in
    two parts: `JobPool::background` in nadir-core (`core.md`, "Background
    jobs"), which runs a job on a worker, or on the thread that waits for
    it if no worker has begun it; and the facade's `Jobs`, which lands each
    on its tick in a new engine system, `nadir::jobs`, in the tick stage
    `Input`. `Navigation::in_background(ticks)` is the option.
  - Note (2026-12-22): on an i7-11800H (8 cores, 16 threads), x86_64
    Linux, begun with the CPUs 98% idle: `facade_tick_5k`'s crowd run at 60
    ticks a second for 8 s, with `astar_256`'s search (4.7 ms alone) begun
    every 40 ticks and landing 10 later. With 1 worker or 15, the median
    tick is 2.4 to 2.5 ms with the search and without it, and so is the
    median tick a search lands on. With 0 workers, that tick takes 7.4 ms,
    against 2.4 ms, as the whole search runs in it. In
    `cargo xtask bench facade`, whose ticks follow one another with no
    pause, `facade_tick_5k_search` takes 2.5 ms and `facade_tick_5k_pool`
    2.4 ms. That is one round: another program ran during the next two.
  - Note (2026-12-22): a tick that starts no job allocates nothing on any
    thread, even as one runs or lands. Starting one allocates 3 times (104
    bytes for a job that takes and gives a `u64`), and up to 5 on macOS,
    by how std's locks are made there, which was not run.
  - Note (2026-12-22): 36 new tests: the pool's jobs (15), `Jobs` (12),
    `Navigation` (6), a replay's hashes with 0, 1 and 4 workers and with
    jobs held past the tick before the one they land on
    (`crates/engine/tests/background_jobs.rs`), the allocations
    (`tests/job_allocations.rs`), and the benchmark's. Of 26 bugs planted by
    hand in a copy of the workspace, the tests catch all 26. Three were
    missed at first, and three tests were made stricter.
  - Note (2026-12-22): the profiler's list of a tick's systems is a row
    longer, so the test of F3 turns the wheel to reach the game's system.
    Its assertions are as they were. The engine's and the sandbox's tests
    of the whole schedule list the new system.
  - Depends: M16.2
  - Decide first: whether frame systems may also take a result as soon
    as it is ready, which no replay can repeat (recommended: not until
    a game asks).
  - Do: a `Jobs` resource whose `spawn` takes a name, an owned input, a
    function and a number of ticks, and returns a `JobId`; the result
    comes back at the start of the tick that many ticks later, and that
    tick waits for it if no worker has finished it, so a slow machine
    gives the same world as a fast one; with no workers the job runs on
    the main thread when its tick comes; `Navigation` may search its
    paths as a background job (`ecs.md`, "Background jobs").
  - Accept: a replay with background jobs gives the same hashes with 0
    and 4 workers, and with a job slowed past its tick on purpose; a
    256 × 256 A* search in the background, the tick's time measured
    with and without it, the numbers in a note; a tick that spawns no
    job allocates nothing, and the allocations of one that does are
    counted in a note.
  - Verify: `cargo test -p nadir_engine --all-features`; `cargo xtask ci`

- [x] **M16.4 — assets and debug: types that threads can share**
  - Note (2026-12-22): split from M16.6, which needed changes in seven
    crates, as its `Do` line asks past three (the user's choice). It is
    done first, as M16.6's bounds fail to compile without it.
  - Note (2026-12-22): 2 new tests, and one that checked `Assets` alone
    now checks a type whose `Decoded` holds a `Cell`, and `AssetServer`.
    No other test changed. No asset type or text metrics in the workspace
    needed a change for the new bounds.
  - Depends: —
  - Do:
    - nadir-assets: `Asset` asks for `Sync` beside `Send`, a break, so that
      `AssetServer` is `Send + Sync`. `Asset::Decoded` stays `Send` alone:
      what waits to be finalized is kept in a `Mutex`, reached through
      `&mut`, as the workers' channel is.
    - nadir-debug: `TextMetrics` asks for `Send + Sync`, a break, and
      `FontMetrics` keeps its buffer in a `Mutex` in place of a `RefCell`,
      so that `DebugUi` is `Send + Sync`.
  - Accept: `AssetServer`, `Assets` of a type whose `Decoded` is not
    `Sync`, `DebugUi` and `FontMetrics` are `Send + Sync`, checked when the
    tests compile; every test passes as it is.
  - Verify: `cargo test -p nadir-assets`; `cargo test -p nadir-debug`;
    `cargo xtask ci`

- [x] **M16.5 — studio, sandbox and fleet: resources that threads can share**
  - Note (2026-12-22): split from M16.6 (the user's choice), as M16.4 was.
  - Note (2026-12-22): each `Recording` is an `Arc` of a `Mutex`, and the
    studio's receivers are in an `Inbox`, a `Receiver` in a `Mutex`, which
    only the thread that draws the studio takes from. 5 new tests. Two lines
    of a sandbox test that reached through the `Rc` call the new
    `Recording::session` instead; its assertions are as they were.
  - Depends: M16.4
  - Do: the resources these programs keep in their worlds made `Send +
    Sync`: the sandbox's and the fleet's `Recording`, an `Rc` of a
    `RefCell`, and the studio's `Studio`, which holds the receivers of the
    threads that read the cook's report, the demo's output and saved
    sessions.
  - Accept: each of the three is `Send + Sync`, checked when the tests
    compile; every test passes as it is.
  - Verify: `cargo test -p nadir-studio`; `cargo test -p sandbox`;
    `cargo test -p fleet`; `cargo xtask ci`

- [x] **M16.6 — ecs: a world that threads can share**
  - Note (2026-12-19): the user's request (ADR-0128).
  - Note (from M16.3): the facade's `Jobs` holds results of types that are
    only `Send`, so it is not `Sync`. Either it keeps them behind a
    `Mutex`, or `Jobs::spawn` asks that a result be `Sync` too, a break.
  - Note (2026-12-22, the user's choices): ADR-0128's storage design is
    accepted, with what it costs commands that spawn and despawn. A
    resource that can't be `Send + Sync` isn't allowed, and there is no
    store of the main thread's until a game needs one: in a trial, nothing
    in the engine, either game or the studio did. The engine's tests that
    share an `Rc` or a `Cell` with an app get an `Arc`, a lock or an atomic
    in its place, their assertions as they were. What the other crates
    need moved to M16.4 and M16.5.
  - Note (2026-12-22): built as `ecs.md` ("A world threads can share")
    describes. `Res` and `ResMut` are types of nadir-ecs's own in place of
    aliases of `std::cell`'s, so a game that named `Ref` or `RefMut` for a
    borrow, or called `Ref::map` on one, changes. `App::add_actions` asks
    that the action set be `Send + Sync`; nadir-input's `ActionSet` is as
    it was. `Jobs` keeps each result in a `Mutex` that is never locked, so
    `Jobs::spawn` asks no more of a result than before.
  - Note (2026-12-22): medians on an i7-11800H (8 cores, 16 threads),
    x86_64 Linux, of runs of the build before and the build after in turn.
    Another project's tests kept about one CPU busy, but not during the
    tick's:

    | Benchmark | Before | After |
    | :- | :- | :- |
    | `ecs_join2_5k` | 9.3 µs | 9.1 µs |
    | `ecs_join3_5k` | 13.6 µs | 14.5 µs (+7%) |
    | `ecs_spawn_despawn` | 7.3 µs | 13.6 µs (+87%) |
    | `facade_tick_5k` | 2.75 ms | 2.7 ms |
    | `facade_frame_10k` | 410 µs | 401 µs |

    Such a tick takes about 100 locks, which add less than its runs differ:
    2.6 to 3.1 ms before, and 2.6 to 2.8 ms after.
    `cargo xtask bench` flags `ecs_spawn_despawn`, `facade_tick_5k` and
    `facade_frame_10k` as slower than `bench/baseline.json`; the last two
    were as slow before the change.
  - Note (2026-12-22): 10 new tests: the lock's (4), the world's (4), a doc
    test that a resource holding an `Rc` doesn't compile, and the facade's
    that `Jobs` is `Sync`. Of 13 bugs planted by hand in a copy of the
    workspace, M16.5's `Inbox` included, the tests catch 13. One was missed
    at first: a second `insert_resource` that didn't replace the first.
  - Depends: M16.4, M16.5
  - Decide first: accept ADR-0128's storage design: storages,
    resources, the entity allocator and the command queue behind
    `std::sync` locks in place of `RefCell`, taken without waiting, so
    that a conflict still panics naming the system and the type;
    `Component` and resources become `Send + Sync`, which breaks a game
    whose component holds an `Rc` or a `Cell`; and whether a resource
    that can't be `Send + Sync` goes in a store of the main thread's,
    read only by systems that run there (recommended), or isn't
    allowed.
  - Do: the change, with no `unsafe`; the facade's components and
    resources made `Send + Sync`; `ecs_join2_5k`, `ecs_join3_5k`,
    `ecs_spawn_despawn` and `facade_tick_5k` measured before and after
    (`ecs.md`, "A world threads can share"). If more than three crates
    need changes, split the task.
  - Accept: every test passes as it is; the borrow-conflict test panics
    with the same message; `World` is `Send + Sync`, checked when the
    tests compile; the benchmarks within the 10% that `cargo xtask
    bench` flags, or the cost recorded in ADR-0128 for the user.
  - Verify: `cargo test -p nadir-ecs`; `cargo test -p nadir_engine
    --all-features`; `cargo xtask bench ecs`; `cargo xtask bench
    facade`; `cargo xtask ci`

- [x] **M16.7 — ecs: declared access and the parallel schedule**
  - Note (2026-12-19): the user's request (ADR-0128).
  - Note (from M16.6): the commands' queue and each type's queued inserts
    are behind locks, which make spawning and despawning through commands
    take 1.8 times as long. A buffer of each system's own needs no lock
    while the system runs, which could win that back. A push that meets
    another thread's panics, but two that miss each other don't, so the
    buffers, not the locks, must keep the order.
  - Note (2026-12-22, the user's choices): ADR-0128's design for the
    parallel schedule is accepted, the world reaching the workers in an
    `Arc` that the schedule lends for a tick: a trial needed no `unsafe`
    and allocated nothing once warm. A system's access is checked under
    both schedules. The threads take systems from a list they share, in
    place of a loop on `JobPool::map_chunks`, whose caller waits for
    workers that have not woken yet. That adds a method to nadir-core.
  - Note (2026-12-22): built with no `unsafe`, and no allocation in a warm
    tick (`process_alloc_counts`, in a throwaway program: no crate's own
    test counts them until M16.8's). `Schedule::set_workers` chooses the
    parallel schedule, on a `JobPool`'s workers, and
    `Background::invite` asks them to help. A stage's systems run in
    waves, so a heavy system holds up those that follow its wave, as it
    does under the serial schedule. `add_fixed_if_with` and
    `add_frame_if_with` were added too, for the 12 of the engine's
    systems that have a condition. `ecs.md` has the times.
  - Note (2026-12-22): `is_alive` now waits for a spawn that is under way,
    where M16.6 made it panic: a system may ask while another spawns.
    M16.6's test keeps its other checks, and a new one checks the wait.
  - Note (2026-12-22): the queues won back none of M16.6's cost, as each
    command still takes a lock: `ecs_spawn_despawn` takes 14.4 µs at
    best, against 13.8 µs before (medians 16.8 and 16.9 µs of 6 runs
    each, i7-11800H, on a busy machine). `facade_tick_5k` is no slower.
    Of 49 bugs planted by hand, the tests catch all, five of them after
    new tests or a simpler queue lookup.
  - Note (2026-12-23): `Background::invite` asked only workers that were
    free, and one that has just ended its share counts as busy for a
    moment more, so a wave that began in that moment ran on fewer
    threads. The world came out the same, but a test whose two systems
    wait for each other failed on Windows in CI. An invitation now waits
    for such a worker.
  - Note (2027-01-01): the pool's list of the invitations that wait began
    with no room, and grew once the workers were late enough, which
    allocates. So M16.8's test that a warm tick allocates nothing failed now
    and then, such as on macOS in CI (1 allocation of 192 bytes). The list
    now has room from the start for two invitations a worker: one for the
    systems of the ticks, and one for those of the frames.
  - Depends: M16.1, M16.6
  - Decide first: how the world reaches the workers with no `unsafe`
    and no allocation a tick: kept in an `Arc` the schedule lends the
    workers for a stage and takes back after (recommended to try
    first); `std::thread::scope` spawns threads and allocates on every
    call, so it misses the budget. If no safe way meets it, stop and
    ask before writing any `unsafe`.
  - Do: `Access` lists the component, resource and event types a
    system reads and writes, and whether it spawns; `add_fixed_with`
    and `add_frame_with` add a system with its access; in parallel
    mode a stage runs the systems whose accesses don't conflict at
    once, on the workers, keeps insertion order between those that do,
    and runs a system with no declared access alone; each system's
    commands go in a buffer of its own, applied in insertion order; a
    borrow outside a system's access panics, naming the system and the
    type; `describe()` shows each system's access (`ecs.md`, "The
    parallel schedule").
  - Accept: a seeded property test over random systems, accesses and
    worlds: the parallel run's world equals the serial run's, with 1, 2
    and 4 workers; an undeclared borrow panics with both names; the
    serial schedule runs as before.
  - Verify: `cargo test -p nadir-ecs`; `cargo xtask ci`

- [x] **M16.8 — facade, core and debug: choosing the parallel schedule**
  - Note (2026-12-19): the user's request (ADR-0128).
  - Note (from M16.2): `Config::threads` is a `Workers`, which has no
    room for the schedule. Either it becomes a struct of both, a break, or
    `ScheduleMode` gets a field of its own in `Config`.
  - Note (from M16.7): `Schedule::set_workers(Some(pool.background()))`
    is the switch. A system that splits a loop with the `JobPool` must
    declare that it reads that resource, and shares the workers with the
    systems beside it; one with no access has them all.
    `World::entity_count` and `entities_into` need `Access::spawns`. The
    scratch buffers that steering, navigation and slides keep in a
    `thread_local!` grow on each thread that runs them, so the allocation
    test must warm every worker. `App::add_fixed_system_in` and its kind
    add a condition that reads the game's state, which the access must
    list. `profile_scope!` on a worker keeps records that nothing collects
    until this task.
  - Note (2026-12-24, the user's choice): `ScheduleMode` gets a field of its
    own, `Config::schedule`, beside `Config::threads`, so a `Workers` stays as
    it is. The parallel schedule with no workers logs a warning and runs the
    systems one at a time.
  - Note (2026-12-24): built. Every `nadir::*` system declares its access but
    `nadir::timers`, which sends events of key types only the game knows, and
    so runs alone. `add_fixed_system_in_with` and `add_frame_system_in_with`
    were added too, for a game's systems that run in one state. A record says
    which thread made it, `ScopeRecord::thread`. A system's panic on a worker
    goes on in the main thread, where the crash notice didn't find its report:
    it now looks for the report by the panic's message, the main thread's own
    first. Of 31 bugs planted by hand, the tests catch all, five of them after
    new or stricter tests.
  - Note (2026-12-24): `facade_tick_5k` takes 3.1 ms under the serial schedule
    with no worker, 3.3 ms with 15, and 2.9 ms under the parallel one with 15
    (medians of three runs each, taken in turns; i7-11800H, on a busy machine,
    where the runs of one schedule differ by up to 0.9 ms). So the parallel
    schedule neither slows this tick nor speeds it up: the engine's heavy
    systems use one another's types.
  - Depends: M16.2, M16.7
  - Do: `Config::threads` chooses `ScheduleMode::Serial` (the default)
    or `ScheduleMode::Parallel`; the engine's `nadir::*` systems declare
    their access; `add_fixed_system_with` and `add_frame_system_with`
    add a game's with theirs, and `add_fixed_system` keeps adding one
    that runs alone; `profile::take_frame` gathers the workers' records
    too, and the trace export shows a track per thread (`ecs.md`, "The
    parallel schedule").
  - Accept: the facade's determinism test (ADR-0025) gives the same
    hashes under both schedules, with 1 and 4 workers; a warm parallel
    tick allocates nothing; `facade_tick_5k` measured under both, the
    numbers in a note; the profiler shows the workers' scopes.
  - Verify: `cargo test -p nadir-core --features profile`;
    `cargo test -p nadir_engine --all-features`; `cargo test -p
    nadir-debug`; `cargo xtask bench facade`; `cargo xtask ci`

- [x] **M16.9 — sandbox and fleet: both schedules, the same replays**
  - Note (2026-12-19): the user's request (ADR-0128).
  - Note (from M16.8): `Config::schedule` is the switch, and needs workers
    from `Config::threads`. `App::add_fixed_system_in_with` and
    `add_frame_system_in_with` add the read of `StateMachine` themselves. A
    system that plays a sound declares that it writes `Audio`. An access shows
    in the printed schedule, so the sandbox's test that lists its systems
    changes with each one declared. The engine's heavy systems run one after
    another, so what a battle's tick gains comes from the fleet's own.
  - Note (2026-12-24): built. `--schedule parallel` comes with
    `Workers::Auto`, and serial stays the default in both games. Every
    system declares its access but the few that must run alone, which
    `ecs.md` lists ("The parallel schedule"). One could declare its access
    if the facade let it: the fleet's `run_battle`, whose `loading_context`
    reads a resource that only the facade can name. It is alone in its stage,
    so it holds nothing up today.
  - Note (2026-12-24): a throwaway build that recorded every borrow of both
    games' tests found each access exact, but for `Audio`, which changes
    through a shared borrow and is declared as written, and for the settings
    and quit that one of the sandbox's two menu states uses and the other
    doesn't. Line coverage shows no borrow in either game's systems that the
    tests don't reach. The tests catch all 18 bugs planted by hand, nine in
    each game.
  - Note (2026-12-24, measured): a tick of the fleet's battle, four ships,
    takes 43 to 73 µs under the serial schedule, and 82 to 274 µs under the
    parallel one with 3 or 15 workers (medians of 1,800 ticks, 4 ms apart,
    six runs of each, taken in turns with no window; i7-11800H, on a busy
    machine). Its 95th percentile is 67 to 92 µs, against 119 µs to 1.8 ms.
    With ticks 15 ms apart, nearer a game's, the medians of three shorter
    runs are 75 to 107 µs, against 62 to 294 µs. So the parallel schedule
    makes this tick slower, though still far under the 16.7 ms it has. Of the
    battle's 14 systems with an access, 11 ran on a worker in 29 to 63% of
    their runs, with 15 workers.
  - Note (2026-12-24): Linux check of `cargo run -p fleet -- --schedule
    parallel --record`, a release build in this XWayland session, driven by
    `XSendEvent` from a script, not played by a person, with Mesa forced,
    the config and data folders in a scratch folder and
    `NADIR_ALSA_DEVICE=null`, and the window captured. The ship flew, turned
    and fired its turrets and beam; the shield, trail, stars and map drew;
    the battle held still behind the refit screen, where a heavy cannon went
    onto the port wing by the keys. The recording, of 1,551 ticks, replays
    with no window to the same hash under both schedules.
  - Note (2026-12-26): the user played `cargo run -p fleet -- --schedule
    parallel` on Linux for five and a half minutes, to wave 8, and says it
    played the same. The log has 18 audio underruns, where three earlier
    sessions of the fleet, before it had the option, have none; other
    programs kept the machine busy, and CI logs were being searched on it
    during nine of them. A throwaway test that ran the battle beside the
    audio device, with no window, had no underrun under either schedule in
    150 s of each, and no more late callbacks under the parallel one, on a
    less busy machine. So nothing ties them to the schedule, but their cause
    is not known.
  - Note (2026-12-26): CI run 51850488165, for `472d3a7`, passed both games'
    replay tests on Linux and macOS, and the fleet's on Windows. The Windows
    job then failed on the asset storm test's 4 ms limit (ADR-0034), before
    it reached the sandbox's tests.
  - Note (2026-12-26): CI run 52009234831, for `25bf72a`, passed both games'
    replay tests on Linux, Windows and macOS, the sandbox's on Windows for
    the first time. That commit moved the storm test's 4 ms limit into a
    benchmark (ADR-0133), so it no longer stops the job before them.
  - Depends: M16.3, M16.8
  - Do: the sandbox's and the fleet's systems declare their access;
    both games take `--schedule serial|parallel`; their replay tests
    run under both.
  - Accept: each game's recorded replays give the same hashes under
    both schedules, in CI on Linux, Windows and macOS; a fleet battle's
    tick measured under both, the numbers in a note; the fleet played
    under the parallel schedule looks and plays the same.
  - Verify: `cargo test -p sandbox`; `cargo test -p fleet`;
    `cargo run -p fleet -- --schedule parallel`, played (manual);
    `cargo xtask ci`

**Exit criteria (M16):** the fleet game's battle runs under the
parallel schedule, its systems spread over the workers, and its replays
give the single-threaded run's hashes on every OS; a game that changes
nothing runs as before.

---

## M17 — Data: checked tables, authored shapes and stats

**Goal:** the game's data in CSV and JSONC tables that the cook checks
against schemas; hit shapes and attachment points authored with sprites
or traced from them; stats with modifiers.

- [x] **M17.1 — codec: the CSV reader and its fuzz target**
  - Note (2026-12-11): the study's G17, first part (ADR-0104). The user
    chose on 2026-12-10 to keep it for the game's own data; mods change data
    through Lunaferra files (ADR-0105).
  - Note (2026-12-26): built as `nadir_codec::csv`, as
    `assets-and-codecs.md` ("CSV subset") describes. It takes the RFC's
    grammar and no more, but for UTF-8 and lines that end with LF, so a tab
    is refused as any control character. Its limits are the fields that
    `Limits` had: `max_entries` for the rows and for the columns,
    `max_string_bytes` for a cell, and `max_decoded_bytes` for the table.
    It has no feature of its own, as LDtk's reader has none.
  - Note (2026-12-26): the RFC's seven examples are in
    `crates/codec/tests/csv/`, with their notice in
    `crates/codec/tests/csv.rs`. It is not the BSD license that RFC 8259's
    examples have: RFC 4180 is of 2005, from before the IETF Trust gave
    code in RFCs that license, so they keep the short notice that BCP 78 of
    the time (RFC 3978, section 5.6) gives for a part taken from an RFC.
  - Note (2026-12-26): the tests catch all 28 bugs planted by hand in the
    reader that change what it does, and the fuzz target the 6 tried on it.
    The fuzz target ran 60 s with the default seed under the nightly's
    4 GiB cap: 32,112,232 inputs with no finding, the slowest 0.4 ms. With a
    target more, CI's fuzz smoke takes 30 s longer.
  - Depends: M5.2
  - Do: a CSV reader in `nadir-codec` for the cook only, as PNG and LDtk
    are: RFC 4180 (quoted fields, doubled quotes, LF or CRLF), UTF-8, a
    header row, and limits on rows, columns and cell size
    (`assets-and-codecs.md`, "CSV subset"); a fuzz target, `csv`, with
    seeds in `fuzz/corpus/csv/`, in the nightly workflow too.
  - Accept: the RFC's examples, kept with their license beside them, as
    ADR-0037 asks; a test at each limit and one past it; no input
    panics.
  - Verify: `cargo test -p nadir-codec`;
    `cargo xtask fuzz-smoke --target csv`

- [x] **M17.2 — cook: table schemas and references**
  - Note (2026-12-11): the study's G17, second part (ADR-0104).
  - Note (from M17.1): `csv::parse` keeps the header as written, so the
    cook refuses an empty name and one that is there twice before it keys
    records by them. `Row::line` is the line to report; the column in
    `CodecError::Csv` counts characters in that line, not the table's
    columns. The reader takes a `&str`, so the cook reports a file that is
    not UTF-8, as a spreadsheet's plain "CSV" may be. An empty cell and `""`
    read the same, and line breaks in a cell are kept as the file has them.
  - Note (2026-12-26): built in `tools/cook/src/table.rs`, as
    `assets-and-codecs.md` ("Table schemas") describes. What the task and
    the study left open is in ADR-0134, which the user accepted on
    2026-12-26: a CSV file must have a schema, a `.jsonc` list may have
    one, a field is required unless its schema says otherwise, and a
    list's items in a cell are separated by commas.
  - Note (2026-12-26): the cache and the report keep their formats. A
    table's job lists the files of each table it refers to among its
    inputs, which is what has it checked again, with the role `sidecar`,
    so the studio lists each table once.
  - Note (2026-12-26): `xtask` may not depend on the cook, so no fuzz
    target reads schemas; a test reads damaged ones in their place, for
    M22.2's review to weigh.
  - Note (2026-12-26): of 43 bugs planted by hand in the table code, the
    scan and the report, the tests caught 42. The other, a range whose
    ends are equal refused, has a test now.
  - Depends: M17.1, M5.6, M5.14
  - Do:
    - A cook job that turns `data/<path>.csv` into a KBJ array of
      records keyed by its header.
    - `<table>.schema.jsonc` beside each table type: each field's type
      (number, integer, boolean, string, enum, list, or a reference to
      another table's id), range, whether it is required, and its
      default; the cook checks every table, its ids' uniqueness, and
      every reference, and reports the file, the row or line, and the
      column (`assets-and-codecs.md`, "Table schemas").
    - The incremental cache checks a table again when a table it
      references changes.
  - Accept: one test per schema error, with its exact message; a broken
    reference fails the cook; the cache checks again after a referenced
    table changes.
  - Verify: `cargo test -p nadir-cook`; `cargo xtask cook`

- [x] **M17.3 — codec and cook: points and shapes with sprites**
  - Note (2026-12-11): the study's G18, first part (ADR-0104).
  - Note (from M13.4): a shape of several convex parts becomes a `Hull`
    (`Hull::new`, at most `Hull::MAX_PARTS`, 32, parts), and a shape of
    one part a `Collider`. A part's offset does not turn with its entity
    (ADR-0106), so give each part its points round the pivot, with no
    offset, for it to turn about the entity's position (ADR-0117).
  - Note (2026-12-26): built in `tools/cook/src/places.rs`, as
    `assets-and-codecs.md` ("Sidecar") describes, with ADR-0135, whose
    three open points the user chose on 2026-12-26: the sidecar lists
    entries by name, a slice with no pivot gives its box's center as its
    point, and only Rust makes colliders of shapes for now. The atlas file
    is at version 3.
  - Note (2026-12-26): the rule for a convex outline moved from
    `ConvexPolygon::new` to `nadir_core::math::convex_winding`, as neither
    the codec nor the cook may depend on `nadir-collision`. A slice's box
    is the one shape with an offset that its entity's rotation leaves as it
    is.
  - Note (2026-12-26): `xtask` may not depend on the cook, so no fuzz
    target reads sidecars; the tests of `places.rs` cover each error, for
    M22.2's review to weigh.
  - Note (2026-12-26): 68 bugs planted by hand in the cook, the codec, core,
    render and the facade: the tests caught 67. The last drops
    `convex_winding`'s check for fewer than three points, which changes
    nothing: two points enclose no area either way.
  - Note (2026-12-26): the debug UI's own font writes its atlas in code
    (`crates/engine/src/debug_ui/font.rs`), now at
    `nadir_codec::atlas::VERSION`, so that the next version needs no edit
    there.
  - Depends: M5.4, M5.6, M13.4
  - Do:
    - The sidecar's `"points"` (a name, a position, an optional angle)
      and `"shapes"` (named polygons and circles), in a frame's pixels
      from the pivot, per frame or for the whole sheet; the Aseprite
      reader's slices as named boxes and points (`assets-and-codecs.md`,
      "Sidecar").
    - The atlas file carries them, at a new version, with new fixtures
      and fuzz seeds.
    - The facade gives a sprite's points and shapes by name, and a
      `Collider` made from a named shape.
  - Accept: a sidecar's points and shapes reach the game; a slice
    becomes a box and a point; a malformed sidecar fails with its place;
    the version bump with its fixtures.
  - Verify: `cargo test -p nadir-codec -p nadir-cook -p nadir_engine`;
    `cargo xtask fuzz-smoke --target atlas`

- [x] **M17.4 — cook: shapes traced from a sprite**
  - Note (2026-12-11): the study's G18, second part (ADR-0104).
  - Note (from M17.3): `tools/cook/src/places.rs` lays a sidecar's entries
    over an export's slices, by name and frame (`resolve`), so a traced
    shape can be one more layer under them. A part it writes is held to
    `nadir_core::math::convex_winding`, 16 points and 32 parts a shape
    (`nadir_codec::atlas::MAX_POLYGON_POINTS`, `MAX_SHAPE_PARTS`), after its
    points are `f32`.
  - Note (2026-12-27): built in `tools/cook/src/trace.rs`, as
    `assets-and-codecs.md` ("Traced shapes") describes, with ADR-0136, whose
    three open points the user chose on 2026-12-27: a trace is an entry of
    the sidecar's `shapes`, it stays within 1 px of the pixels of alpha 128
    or more unless told otherwise, and one of more than 32 parts stops the
    cook.
  - Note (2026-12-27): a test of wandering lines found a corner 1.13 px from
    its outline at a tolerance of 1 px: an edge split to keep it off another
    outline left corners farther from its halves than from the whole. Each
    half is now simplified again.
  - Note (2026-12-27): 60 bugs planted by hand in the cook: the tests
    caught 59. The last drops the early stop at 512 kept corners, which
    changes only how long a refused outline takes.
  - Note (2026-12-27): `xtask` may not depend on the cook, so no fuzz target
    reaches the tracer; its tests trace 6,000 seeded random masks and check
    each part against the pixels, for M22.2's review to weigh.
  - Depends: M17.3, M13.2
  - Do: the cook traces a shape from a sprite's alpha when its sidecar
    asks: marching squares, Douglas–Peucker simplification within a
    tolerance, and a convex decomposition into M13.2's parts; kept in
    the incremental cache; a shape in the sidecar replaces it
    (`assets-and-codecs.md`, "Sidecar").
  - Accept: traced squares, L shapes and rings give the expected parts
    within the tolerance; every part is convex and within the vertex
    limit, and together they cover the outline.
  - Verify: `cargo test -p nadir-cook`; `cargo xtask cook`

- [x] **M17.5 — stats: stats and modifiers**
  - Note (2026-12-11): the study's L1, an engine crate, the user's choice
    on 2026-12-10 (ADR-0104).
  - Note (from M14.1, ADR-0121): `Timers::cancel` reads every timer of
    its key type: 332 µs among 100,000 in the `timers_cancel_100k`
    benchmark. A modifier removed early can leave its timer to fire and
    be ignored, rather than cancel it. A timer whose key names its
    entity through `TimerKey::entity` is dropped unfired when it comes
    due after the entity is despawned.
  - Note (2026-12-27): built as `docs/subsystems/stats.md` describes, with
    ADR-0137, whose three open points the user chose on 2026-12-27: a crate
    of its own, `nadir-stats`, which crates.io gets as its 17th; a table of
    names, `StatDefs`; and the order flat, percent, multiply, then the caps.
    The library uses no other crate: its tests use nadir-core's `Pcg32`.
  - Note (2026-12-27): stats are off until a game calls `App::add_stats`, so
    the saves and world hashes of a game without them did not change. Every
    app's tick has one more engine system, `nadir::stat_expiry`, which the
    two tests that print a schedule, the facade's and the sandbox's, now
    expect.
  - Note (2026-12-27): the engine has no debug window of stat sources, as
    only a game can name a source. `StatBlock::contributions` is what one
    shows, through `App::add_debug_window`.
  - Note (2026-12-27): 84 bugs planted by hand: the tests caught 81, and one
    more once a test held a multiplier to its exact value. The last two
    change nothing: they let a despawned entity's timer fire, or let the
    system run while the game is paused.
  - Note (2026-12-27): the release token must be able to make new crates for
    `nadir-stats`, as for `nadir-ui` (`docs/05-release.md`).
  - Depends: M14.1, M4.2
  - Decide first: the crate's place (recommended: `crates/stats`,
    package `nadir-stats`, over `nadir-core` alone, with the facade
    reflecting its types), with an ADR; whether crates.io gets it.
  - Do:
    - A `StatBlock` per entity: a base per stat, and modifiers, each with
      a source id, an operation (flat, percent added, multiplier, or a
      stacking group with its own rule), a value, conditions as tag
      masks, and an expiry tick through `Timers` (M14.1); a fixed order
      of evaluation; caps per stat; only changed stats recalculated.
    - Each stat's list of contributions, for tooltips and for a debug
      window of stat sources.
    - `docs/subsystems/stats.md`, the crate's rows in the layer table,
      the dependency matrix and the workspace map, and what crates.io
      needs if it gets it.
  - Accept: the order of evaluation and each operation, with exact
    values; caps; expiry at its tick; a stat's contributions add up to
    it; saves round-trip; no allocation in a steady recalculation.
  - Verify: `cargo test -p nadir-stats -p nadir_engine`;
    `cargo xtask layers`

- [x] **M17.6 — fleet: hulls and weapons as checked tables**
  - Note (2026-12-11): the fleet game pulls in M17 (ADR-0104).
  - Note (2026-12-27): the user played `cargo run -p fleet` on Linux, was
    asked whether a refit feels right in a fight, and answered that it feels
    good, which closed the check by hand this task was waiting on. That
    session's log shows the refit screen open for 26 s during the first
    wave, then the fight again, and no second wave. It doesn't say what was
    fitted, or whether the real Xbox-family pad that was connected was used.
  - Note (from M15.6): the weapons' stats are in `Item::fitting`, and the
    slots' places in `Slot::mount`, both in `games/fleet/src/loadout.rs`;
    the player's beam is no longer in `ship.jsonc`. The tooltips' text is
    built from those stats once, in `Refit::new`.
  - Note (from M17.2): the cooked table is a list of objects, whose members
    are in the schema's order. A field with `"required": false` and no
    value is left out of its object. A `number` written as a whole number
    cooks to an integer, so the game reads it with `Value::as_f64`.
  - Note (from M17.3): `AtlasSprite::point(name, frame)` gives a slot's
    place and angle, in pixels from the pivot, and `Collider::from_atlas`
    and `Hull::from_atlas` make colliders of a named shape. A prefab cannot
    name a shape yet: the user chose Rust only for now on 2026-12-26
    (ADR-0135), to be looked at again here.
  - Note (from M17.4): traced with `"trace": {}`, the ship's hull is 5 convex
    parts of 25 points between them, and the raider's 5 of 27.
  - Note (from M17.5): `App::add_stats` takes the table of the game's stats,
    and gives the world an `Arc<StatDefs>`, which `Stats::new` takes. A
    fitting's modifiers share a `SourceId`, so `StatBlock::remove_source`
    takes them all off when it is unfitted. A save keeps the number, so it
    must mean the same after a load. `StatBlock::contributions` lists a
    stat's sources for a tooltip, and `nadir::stats` holds the types.
  - Note (2026-12-27): the user's choices, asked on that date (ADR-0138): a
    weapon changes the ship's stats while it is in a slot, and the slots and
    the hold's stock stay as they were; three skills from a table are always
    on, until the campaign has the pilot earn them (M18.9); Rust builds a
    ship from its row and its sprite, so the fleet's four prefab files went,
    and a prefab still cannot name a shape; and a game reads its tables
    through a small engine asset, `nadir::scene::DataFile`.
  - Note (2026-12-27): built in `games/fleet/assets/data/`, eight CSV files,
    each beside its schema: `stats`, `hulls`, `guns`, `beams`, `items`,
    `modifiers`, `skills` and `loadout`. `games/fleet/src/tables.rs`, new,
    reads and checks them. The refit screen, in `refit.rs`, lists the ship's
    stats, each with a tooltip of where it comes from, and an item's tooltip
    says what it changes. `Item::fitting`, `Slot::mount` and `ship.jsonc`,
    which the notes above name, are gone.
  - Note (2026-12-27): `make_sprites.py` writes each ship's points and its
    outline into its sidecar. The outline is the three convex parts that the
    ship is drawn from, and that its prefab had, not a traced one.
  - Note (2026-12-27): the ship that the player starts with has the numbers
    it had, as the hull's dropped to match the skills. Four fights of 3,600
    ticks each came out the same as before the task, byte for byte: every
    ship's place, hull and shield, the shots, the turrets and the beams on
    each tick, and the frame drawn every 30 ticks.
  - Note (2026-12-27): what the weapons change is a first guess, for the
    user to balance: the heavy cannon takes 15% off the turn rate, the
    repeater adds 5% to it, and the cutter takes 8 points off the shield.
  - Note (2026-12-27): `run_battle` declares what it uses now, as it spawns
    ships without a prefab, so no system of the battle runs alone under
    `--schedule parallel`.
  - Note (2026-12-27): checked by 37 new tests. With the older ones, they
    catch all 76 bugs planted by hand, 25 of them by an independent review:
    nine of those got past the tests until some were added. A script also
    drove the built game on Linux. With the mouse, it put the heavy cannon on
    the port wing (turn rate 3.2 to 2.72) and the cutter in the nose (shield
    40 to 30), read the tooltips that say so, and fought. Two sessions
    recorded from the window, one under each schedule, replayed with no
    window to the same hash under both.
  - Note (2026-12-27): under `dev`, checked with the real cook over a copy of
    the assets: an edited table, or a slot's place moved in the ship's
    sidecar, reached the next weapon fitted; the cook refused a broken
    reference, and the game played on; and an item's row waited for its icon.
    The facade takes the list of the atlases that were read again before a
    game can (`AssetServer::drain_swapped`), so the fleet compares the atlas
    itself. A turret's, a shot's and a star's sprite still go by the atlas
    that the game started with.
  - Depends: M15.6, M17.2, M17.4, M17.5
  - Do: hulls, weapons and items in CSV tables with schemas; weapon
    slots and engine points from sprites' points; hull outlines traced
    or authored; ship stats with modifiers from refits and skills, shown
    in tooltips; a test that loads every table through the game's own
    loaders.
  - Accept: a broken reference fails the cook; a refit's modifiers show
    in the ship's stats and tooltips; the replay matches.
  - Verify: `cargo xtask ci`; `cargo run -p fleet`, played (manual)

**Exit criteria (M17):** the fleet game's hulls, weapons and items live
in checked tables, with outlines and slots authored with their sprites,
and its ships' stats show where each number comes from.

---

## M18 — Campaign: game speed, modes, routes and zoom

**Goal:** a campaign map beside the battles: speed controls and
fast-forward, game-defined modes with groups that sleep, routes on a
graph, a camera that zooms out, and rules for encounters and dialog.

- [x] **M18.1 — facade: game speed and time per entity**
  - Note (2026-12-11): the study's G3, first part (ADR-0104).
  - Note (2026-12-27): the user's choices, asked on that date (ADR-0139): the
    development keys sit on `SimSpeed`, as a layer that multiplies it and
    never changes it; a frame runs at most 32 ticks; the speed scales the
    ticks of play alone, so menus tick in real time and `Frame::dt` stays
    the frame's real length; and `TimeScale` is saved, and prefabs can give
    it.
  - Note (2026-12-27): built. nadir-core's `FixedClock` takes a speed
    (`begin_frame_at`) and drops the ticks over a cap (`cap_ticks`). The
    facade's `SimSpeed`, `SimLag` and `MAX_TICKS_PER_FRAME` are in
    `crates/engine/src/speed.rs`, and `TimeScale` is in `components.rs`.
    `Boot` counts as play, for a game that never changes its state.
  - Note (2026-12-27): `TimeScale` is a new reflected type, so all 601
    whole-world hashes of the determinism test's `hashes.txt` changed. The
    hashes of the 15 older types, and `replay.nrpl`, are the same as before,
    byte for byte.
  - Note (2026-12-27, measured): with no `TimeScale` in the world, a tick of
    5,000 colliding entities (`facade_tick_5k`) takes as long as before,
    within the noise of a busy machine: medians of 2.6 to 3.2 ms before, and
    2.4 to 3.0 ms after, in four runs of each, taken in turns (i7-11800H).
    `nadir::movement` alone, for 5,000 entities that move freely, takes a
    little longer: 18 to 21 µs before, 26 to 31 µs after, and 36 to 45 µs
    with a `TimeScale` on each, in twelve runs of each on the same machine.
  - Note (2026-12-27): the loop in a real window, for 1.2 s at each speed at
    60 frames a second (the same machine, Intel graphics): 60.0 ticks a
    second at 1, 120.0 at 2, 240.0 at 4, 479.9 at 8, 30.0 at 0.5 and none at
    0. At 100, each frame ran 32, and `SimLag` had the rest.
  - Note (2026-12-27): an independent review of the change found two faults,
    both fixed. F5 pressed while a level loads let the ticks run that the
    frame before had left due. And the events that frame systems send piled
    up while no tick ran, so `Schedule::run_frame` now clears the tick's
    buffers after a frame that had no tick (`ecs.md`, "Events").
  - Note (2026-12-27): checked by 47 new tests, which with the older ones
    catch all 41 bugs planted by hand. Five of those got past the tests
    until some were made stricter and others added.
  - Depends: M7.12, M4.7
  - Decide first: whether the development keys (F5–F7) sit on
    `SimSpeed` (recommended: yes); the cap on ticks a frame
    (recommended: 32).
  - Do: a `SimSpeed` resource that scales the frame's length before
    `FixedClock::begin_frame`, ticks staying 1/60 s; a cap on ticks a
    frame, and a `SimLag` resource when the game can't keep up; a
    `TimeScale` component that the engine's movement and animation apply
    (`01-architecture.md`, "The main loop").
  - Accept: a speed of 2 runs twice the ticks for the same frames, and 0
    runs none; the cap holds and `SimLag` reports it; a `TimeScale` of
    0.5 halves the distance moved; a replay across speed changes
    matches.
  - Verify: `cargo test -p nadir_engine`

- [x] **M18.2 — facade and audio: fast-forward, and sound that pauses**
  - Note (2026-12-11): the study's G3, second part (ADR-0104).
  - Note (from M18.1, ADR-0139): three things stop the world: a `SimSpeed` of
    0, the `Paused` state, whose menu ticks in real time, and F5 in
    development builds. `speed::of` in `crates/engine/src/speed.rs` is 0 for
    the first alone, so decide whether the other two hold the sound too. The
    cap of 32 ticks a frame is on the clock's ticks (`speed::begin_frame`),
    so a fast-forward needs only its own budget of time.
  - Note (2026-12-31, ADR-0142): the user's choices. A pause holds the `Sfx`
    and `Ambience` buses, and music and the interface play on, unless the
    game chooses others. The hold applies whenever the world stands still (a
    `SimSpeed` of 0, the `Paused` state, F5 in development builds) and during
    a fast-forward. A fast-forward ends where the game stops or leaves the
    state it began in.
  - Note (2026-12-31): built. nadir-core's `FixedClock::step` gives a tick
    before its time. nadir-audio's `Audio` has `pause_bus`, `resume_bus` and
    `stop_unlooped`. The facade's `FastForward` is in
    `crates/engine/src/fast_forward.rs`, and `PausedBuses` in
    `held_sound.rs`. `App::run` takes the app, so a running game starts a
    fast-forward through the resource, with `FastForward::start`, and
    `App::fast_forward` is for tests and tools. Each of its frames still runs
    the frame stages once, after its ticks, for the loading screen to draw.
  - Note (2026-12-31, measured): the fleet's battle, with nobody at the helm,
    in a real window at 60 frames a second, for 2.5 s at each budget (a release
    build on an i7-11800H with Intel graphics, Linux). With 8 ms of each frame,
    30,800 ticks a second ran, 513 times real time; with 12 ms, 43,800, 730
    times; and with 14 ms, 51,500, 859 times. The window drew at least 59.7
    frames a second at each of them.
  - Note (2026-12-31): an independent review of the change found six faults
    in the facade, where the game goes from one state to another. All are
    fixed, each with a test that fails without the fix. A tick that paused
    the game in a fast-forward took that frame's ticks out of
    `RenderFrame::time`, which clips and particles follow. A save loaded in a
    fast-forward did not end it. One whose state was left went on if the game
    was back there before the next check. One asked for in a pause menu let
    the held sounds through for four frames. A loop whose entity went as a
    pause ended was heard for about 0.1 s. And with the mixer's queue full, a
    held effect was heard over the main menu. The review also found that the
    docs said too much about what a fast-forward's ticks can't read, which is
    corrected (ADR-0142).
  - Note (2026-12-31): checked by 78 new tests, which with the older ones
    catch all 93 bugs planted by hand. Seven of those got past the tests
    until some were made stricter and others added.
  - Note (2026-12-31): the user ran `cargo run -p sandbox` on Linux, paused
    it four times and loaded a save in between, and answered that it "sounds
    right".
  - Depends: M18.1, M6.8
  - Decide first: which buses a pause holds (recommended: the effect
    buses, with music and the UI playing on, as the game chooses).
  - Do: `App::fast_forward(ticks, budget_per_frame)` runs ticks with no
    frame stages, spread over frames within a budget, in a state of the
    game's choosing; the mixer pauses and resumes buses (`audio.md`,
    "Pausing with the game").
  - Accept: a fast-forward of N ticks gives the same world hash as N
    ticks played live; a pause holds the effect buses and lets music
    play; a loading screen shows progress.
  - Verify: `cargo test -p nadir_engine -p nadir-audio`

- [x] **M18.3 — scene and facade: game-defined modes**
  - Note (2026-12-11): the study's G4, first part (ADR-0104).
  - Note (from M18.2, ADR-0142): a fast-forward ends where the game leaves
    the `GameState` it began in. A mode changes inside `InGame`, so a
    fast-forward would go on across a change of mode, such as from the
    campaign map to a battle. Decide whether it should end there.
  - Note (2026-12-31, the user's choices, ADR-0143): a fast-forward ends at a
    change of mode. A pause stops a mode's tick systems, and not its frame
    systems, so a battle stays drawn behind the pause menu. Each play starts
    in the mode given to `App::add_mode`, unless the game asks for another
    along with the level, or a save that is loaded brings its own.
  - Note (2026-12-31): built. nadir-scene's `crates/scene/src/mode.rs` has the
    trait `Mode`, the resource `Modes` and the enter and exit systems,
    `ModeSystems`. The facade's `crates/engine/src/modes.rs` changes the mode
    after each transition of the state. It makes every change that is due
    before the next tick runs, up to 32 in a row: with one change a call, a tick
    would run between two chained changes at some lengths of a frame and not at
    others, and a replay would differ. Before a save with no level ends the play
    that it replaces, nadir-scene's new `check_restore` makes all of its values
    and drops them, so one that doesn't fit leaves the player in their battle.
  - Note (2026-12-31): an independent review of the change found nine faults.
    Seven were in the code, and are fixed, each with a test that fails without
    the fix. A save made in the tick that asks for a level kept the mode asked
    for with that level. A looping sound that a change of mode takes away was
    heard for about 0.1 s if a pause or an earlier change had let the sound go
    on just before. A mode asked for along with a level stayed for the next play
    if the game left that level's loading. Where a mode's enter systems asked
    for a level and its mode, the game came to the mode in the level that it
    was leaving. A save with no level lost its entities to an exit system that
    despawns what it doesn't know. A new game begun from the main menu was told
    that it goes on from a save that was loaded there before. And a save from
    before the game had modes could start in a mode chosen earlier, not in the
    first. The eighth was a limit as old as M9.1: a state, a save or a load that
    the enter or exit systems of a state or a mode ask for waited for the end of
    the frame or of the next tick, whichever came first, so a replay might meet
    it a tick sooner or later. The notes of 2027-01-01 say how it was lifted.
    The ninth was a case that no test covered.
  - Note (2026-12-31): checked by 73 new tests, which with the older ones
    catch all 113 bugs planted by hand. Four of those got past the tests until
    some were made stricter. In one test, a campaign of 1,200 ticks matches
    itself in 12 replays, tick by tick, in its modes and its world's hash.
    In the review, 600 random games also went the same at four pacings of their
    frames, and 1,500 more, in which any system asks for anything, kept every
    rule about when a play starts and ends.
  - Note (2027-01-01, the user's choice, ADR-0143): a state, a save or a load
    that the enter and exit systems of a state or a mode ask for now comes before
    the next tick, as a change of mode already did. `States::settle`
    (`crates/engine/src/states.rs`) makes the save or the load, the transition
    and the change of mode one at a time, then whatever their systems ask for,
    up to 32 in a row. In a state of play, each tick now has its mode. What a
    frame system asks for still depends on the frames.
  - Note (2027-01-01): checked by 18 new tests, and by the campaign, whose enter
    systems now pause, save and load too. An older test of the fast-forward
    expects something else now: a pause that closes at once closes before its
    frame ends. On the code before, 15 of the new and changed tests failed. The
    tests catch all 34 bugs planted by hand in the new code. And 4,000 random
    games, whose enter and exit systems ask for modes, states, saves and loads,
    went the same at four pacings of their frames.
  - Depends: M9.1
  - Do: a second state machine with the game's own enum, inside
    `InGame`, under `GameState`'s rules: a change queued and made between
    ticks; systems on entering, on leaving, or while in a mode;
    transitions logged; `App::add_mode`; modes saved (`scene.md`,
    "Modes").
  - Accept: enter and leave systems run in order; a save made in a mode
    loads into it; a replay across mode changes matches.
  - Verify: `cargo test -p nadir-scene -p nadir_engine`

- [x] **M18.4 — facade: sleeping groups and additive levels**
  - Note (2026-12-11): the study's G4, second part (ADR-0104).
  - Note (from M18.3, ADR-0143): a game can stop one mode's group and wake
    another's in the systems that it adds with `App::on_exit_mode` and
    `App::on_enter_mode`. They run between ticks. A load is restored after the
    exit systems and before the enter systems, so these find a saved `Groups`.
    A change of mode moves no entity and despawns none.
  - Note (2027-01-01, the user's choices, ADR-0144): every entity stays in one
    world, in one of 65,536 groups, by a `u16`. Each engine system passes over
    what is in a stopped or hidden group, and a game's own systems ask
    `EntityGroups`. One tile grid is in use at a time: that of the
    lowest-numbered group that runs and has one. The timers that name a stopped
    group's entities, and the stat modifiers of theirs that expire, wait with
    the group.
  - Note (2027-01-01): built. `crates/engine/src/groups.rs` has `Group`, `Groups`
    and `EntityGroups`, and the system `nadir::groups`, second in each tick,
    rebuilds `Collisions` once a group stops or starts.
    `crates/engine/src/level.rs` has `load_level_into` and `unload_group`. A
    system asks `Groups` for either, and `States::settle` makes it between ticks,
    before a save, a load, or a change of state or mode. Three crates below the
    facade have a small part of it: nadir-assets the scope `Scope::Group`,
    nadir-stats `StatBlock::postpone`, and nadir-collision
    `PathQueue::update_where`.
  - Note (2027-01-01): `Group` is one more reflected type, so the hash of every
    world is another than before. The stored hashes
    (`crates/engine/tests/determinism/hashes.txt`) were taken anew. In them, the
    hash of each older type is the same at every tick, and the recording
    (`replay.nrpl`) is the same file.
  - Note (2027-01-01): what it costs, in instructions counted by `perf stat` on
    an i7-11800H under Linux, as the machine was too busy to time anything. For a
    game that uses no groups, a tick of 5,000 colliding entities went from
    20.63 to 20.87 million (+1.2%), and a frame of 10,000 sprites from 3.24 to
    3.35 million (+3.1%). With 5,000 more entities in a group asleep, the tick
    takes 22.14 million (+6.1%).
  - Note (2027-01-01): an independent review of the change found nine faults.
    Seven were in the code, and are fixed, each with a test that fails without
    the fix. A save whose main level another group had by then could not load,
    and ended the run. A level that loaded while groups slept and woke between
    two ticks could leave the wrong tile grid in use, so that a battle had no
    walls, or a map had the arena's. An entity that left a stopped group between
    a tick's movement and its triggers had its pairs end and begin again, and
    one that joined a stopped group there could begin one in its sleep. As a
    group was unloaded, an emitter's particles went by the group that it was in
    a frame before. In the game of a save with no levels, a level stayed that an
    exit system of the play before had asked for. A save with no main level, one
    of whose levels was the main group's by then, was refused only once the play
    had ended. And what the loading screen of a save asked of `Groups` was made
    over the groups of the save. The other two were in the documents, one of
    which didn't say that a `Loading` leaves the other groups as they are. An
    eighth fault in the code showed as they were put right: if the player left a
    save's loading for the main menu, the levels of the save's other groups
    stayed.
  - Note (2027-01-01): checked by 93 new tests, which with the older ones catch
    all 159 bugs planted by hand. Of those, 20 got past the tests until some were
    added or made stricter. In one test, a campaign that sleeps, saves and loads
    goes the same way at three pacings of its frames under both schedules. In the
    review, games at random kept each rule that they were held to, on trigger
    pairs, timers and modifiers, looping sounds, tile grids, and levels with
    saves. They also went the same at four pacings under three schedules. All but
    the sounds ran again on the fixed code.
  - Depends: M18.3, M5.10, M9.7
  - Decide first: groups or a second world (recommended: groups); how
    many groups (recommended: a `u16`); what tile layers and the
    collision grid do per group, of which a world has one today (an
    ADR).
  - Do: a `Group` component and a `Groups` resource that stop a group's
    simulation, its drawing, or both, in every engine system (movement,
    triggers, pathfinding, animation, extraction, sound emitters); a
    stopped group's colliders leave the collision world until it wakes;
    a query helper for game systems; `load_level_into(name, group)` and
    `unload_group`; groups saved (`ecs.md`, "Groups").
  - Accept: a sleeping group's entity doesn't move, isn't drawn,
    triggers nothing, and wakes with its state intact; unloading a group
    removes only its entities; a save in a battle loads into it.
  - Verify: `cargo test -p nadir_engine`

- [ ] **M18.5 — collision: pathfinding on a graph**
  - Note (2026-12-11): the study's G6 (ADR-0104), placed here, where the
    fleet game's campaign map uses it, rather than in the study's second
    group.
  - Note (from M18.4, ADR-0144): `PathQueue::update_where` passes over the keys
    that are not ready. `nadir::navigation` calls it, so that the requests of a
    stopped group's entities wait. Keep it for a graph's searches too.
  - Depends: M9.5
  - Do: `Graph` (nodes with positions; directed edges with whole-number
    costs and masks); `GraphPathfinder::find`, with an estimate that
    never overestimates, a cost callback per search, ties toward the
    lower index, and a reused node arena; `PathQueue` over either kind
    of search, so `Navigation` budgets graph searches too
    (`collision.md`, "Graphs").
  - Accept: the same costs as a plain Dijkstra search, as a reference, on
    random graphs; one-way edges;
    masks; an unreachable goal within the limit; equal costs resolved
    the same way every run; no allocation when warm.
  - Verify: `cargo test -p nadir-collision`;
    `cargo xtask bench graph_path`

- [ ] **M18.6 — render: the native-resolution camera and camera helpers**
  - Note (from M15.5, ADR-0132): a world view (`WorldView`) rounds its zoom
    to a whole number, at least 1, as the pixel-perfect camera does. Give
    views the new mode and its fractional zooms too, so that a minimap can
    show more than a unit a pixel.
  - Note (2026-12-11): the study's G11, first part (ADR-0104). It builds
    the smooth mode that `render.md` has planned since M3.3.
  - Depends: M3.3, M13.6
  - Decide first: which mode is the default (recommended: pixel-perfect
    stays the default, as the overview's assumptions have it).
  - Do: the world drawn at the window's size, at any positive zoom
    within the game's limits, with unrotated sprites not snapped;
    `screen_to_world` and `world_to_screen` agree in every mode; camera
    limits, smooth follow, and zoom to fit a rectangle (`render.md`,
    "Camera and resolution").
  - Accept: a golden scene per mode at fractional zooms; mapping round
    trips in each mode.
  - Verify: `cargo test -p nadir-render -p nadir_engine`;
    `cargo xtask golden`

- [ ] **M18.7 — cook and gfx: linear filtering and mipmaps per atlas group**
  - Note (2026-12-11): the study's G11, second part (ADR-0104).
  - Depends: M18.6, M5.4
  - Decide first: how many mip levels (recommended: two or three);
    Metal's share of the work (M10).
  - Do: a filter per atlas group in the cook's sidecar (`"filter":
    "linear"`), so pixel art stays sharp beside painted art; mipmaps for
    groups drawn small, each region padded by at least 2^levels pixels;
    `nadir-gfx`'s mipmapped textures (`gfx.md`; `assets-and-codecs.md`,
    "Atlas groups").
  - Accept: a golden scene at one-quarter scale with no bleeding; pixel
    art unchanged at whole zooms; the atlas file's version and fixtures,
    if its layout changes.
  - Verify: `cargo test -p nadir-gfx -p nadir-cook`;
    `cargo xtask golden`; `cargo xtask cook`

- [ ] **M18.8 — rules: rules, dialog and scoped memory**
  - Note (2026-12-11): the study's L2, an engine crate, the user's choice
    on 2026-12-10 (ADR-0104). M21.7 adds conditions and commands written in
    Lunite.
  - Note (from M14.1, ADR-0121): a save writes a timer whose key names
    an entity only if the entity has a `SaveId`, so memory at entity
    and person scopes expires across a save only for saved entities.
    `Timers::cancel` reads every timer of its key type (332 µs among
    100,000), so let an entry's timer fire and be ignored rather than
    cancel it when the entry is replaced.
  - Note (from M18.4, ADR-0144): a timer whose key names an entity waits while
    that entity's group is stopped. So what the people of a sleeping map
    remember doesn't expire during a battle, while an entry at the global or the
    faction scope, whose key names no entity, does.
  - Depends: M17.2, M14.1
  - Decide first: the crate's place (recommended: `crates/rules`,
    package `nadir-rules`, over `nadir-core` alone, with the facade
    joining it to tables, timers and saves), with an ADR; how conditions
    are written in a table's cells.
  - Do:
    - Rule tables from M17.2's CSV or JSONC; matching by trigger, then
      by the most specific conditions; commands as Rust functions
      registered by name; memory at global, faction, entity and person
      scopes, whose entries expire through `Timers`; tables reloaded
      while `cargo dev` runs.
    - `docs/subsystems/rules.md`, the crate's rows in the layer table,
      the dependency matrix and the workspace map.
  - Accept: the most specific rule wins, ties the same every run; an
    entry expires at its tick; memory saves and loads; a rule naming a
    command the game didn't register fails the load with the rule and
    the name.
  - Verify: `cargo test -p nadir-rules -p nadir_engine`;
    `cargo xtask layers`

- [ ] **M18.9 — fleet: a campaign map with routes, encounters and battles**
  - Note (2026-12-11): the fleet game pulls in M18 (ADR-0104).
  - Note (from M17.6, ADR-0138): no prefab describes a fleet ship, so after
    a load the game has to put each ship's sprite, outline and turrets back
    from its `Tables`. A save keeps the number of each modifier's source: 0
    to 2 for the slots, and 16 and up for the skills, by their rows. So add
    a slot after the last one, and a skill after the last row.
  - Note (from M17.6): the pilot's three skills are always on until this task
    has the pilot earn them. The ship's thrust, hull and shield in
    `hulls.csv` were lowered to match them: without the skills, the ship is
    weaker than it was.
  - Note (from M18.1, ADR-0139): at a `SimSpeed` of 0 no tick runs in
    `InGame`, so what must work while the map stands still, its speed buttons
    first, has to run in a frame stage, from the `UiEvents` resource:
    `read_ui_input` reads the actions, which only a tick latches. A quick
    save made then sends its `SaveEvent` once ticks run again and its file is
    on the disk (ADR-0141), and a map that starts at 0 has no colliders to
    pick with, so stop it in its first tick.
    A screen in the `Paused` state, as the refit screen is, ticks in real
    time at any speed.
  - Note (from M18.2, ADR-0142): start the new game's fast-forward with
    `FastForward::start`, in a system that runs as the game enters `InGame`,
    or before the level loads, as it waits until the game plays. The world is
    drawn as it rushes by, so draw the loading screen over it. An encounter
    that sets the speed to 0, or that pauses the game, ends the fast-forward:
    start another for the ticks left. While the map stands still, its effects
    are held, so a dialog's sounds belong on `Bus::Ui`.
  - Note (from M18.3, ADR-0143): the map and the battle are two modes of an
    enum given to `App::add_mode`. A change to the battle ends the new game's
    fast-forward too, so start another for the ticks left once the battle is
    over. Ask for a change from a tick system, or the replay won't match.
  - Note (from M18.4, ADR-0144): keep the map in the main group, and each battle
    in `Group(1)`. In the battle's enter system, put the map to sleep with
    `Groups::sleep` and ask for the arena with `Groups::load_level_into`, unless
    `ModeChange::restored` says that a save has both. In its exit system, wake
    the map and ask for `Groups::unload`. The fleet's own systems meet the
    sleeping ships too: run them in the battle's mode alone, or ask
    `EntityGroups`. Timers that name a ship of the map wait during a battle, and
    those that name no entity, such as a date in the campaign, go on. Play a
    battle's explosions with `Particles::burst_in`, or they outlast it. To keep a
    ship that was captured, spawn another in the map's group: one that the arena
    spawned goes with the arena.
  - Depends: M17.6, M18.2, M18.4, M18.5, M18.7, M18.8
  - Do: a campaign map of star systems in a mode of its own, which zooms
    out and in; speed buttons; routes on a graph; encounters that open a
    dialog run by rules, then a battle in another mode while the map's
    group sleeps; a new game that simulates its first days by
    fast-forward.
  - Accept: a trip across the map, an encounter, a battle and the way
    back keep the map's state; a save in a battle loads into it; the
    replay matches.
  - Verify: `cargo xtask ci`; `cargo run -p fleet`, played (manual)

**Exit criteria (M18):** the fleet game's campaign map runs at the
player's chosen speed, zooms out and in, routes fleets across a graph,
and opens dialogs and battles that return to the map as it was.

---

## M19 — Polish and limits: post-processing, lighting, saves, larger worlds

**Goal:** bloom, fades and distortion; sprites lit by suns and
explosions; saves that survive content changes; collision exact far from
the origin.

- [ ] **M19.1 — render: the post-processing chain, with fade, tint and grade**
  - Note (2026-12-11): the study's G13, first part (ADR-0104). It builds
    the `RenderFrame::post` that `render.md` has listed.
  - Depends: M7.8
  - Do: an ordered chain of full-screen passes between the world pass
    and the blit, over two render targets at the world's resolution; a
    fade, a tint and a color-grading table, each a fixed program the
    engine owns, set in `PostSettings`; a pass that is off costs nothing
    (`render.md`, "Post-processing").
  - Accept: a golden scene per pass; no pass drawn when all are off;
    targets reused; each pass's GPU time in the profiler.
  - Verify: `cargo test -p nadir-render`; `cargo xtask golden`

- [ ] **M19.2 — render: bloom and distortion**
  - Note (2026-12-11): the study's G13, second part (ADR-0104).
  - Depends: M19.1, M13.5
  - Do: bloom (bright pixels kept, shrunk through smaller targets,
    blurred and added back); distortion (sprites drawn as offsets into a
    two-channel target that the composite pass reads) (`render.md`,
    "Post-processing").
  - Accept: a golden scene of each; targets pooled; GPU times recorded.
  - Verify: `cargo test -p nadir-render`; `cargo xtask golden`

- [ ] **M19.3 — cook: normal maps**
  - Note (2026-12-11): the study's G14, first part (ADR-0104). It
    promotes the backlog's "2D lighting pass" row, whose trigger was art
    direction asking for it: the user chose on 2026-12-10 to plan it for the
    fleet game.
  - Depends: M5.4, M5.14
  - Do: normal maps packed as a second set of atlas pages in the color
    pages' layout, from `<name>.normal.png` beside the color image or
    generated from the alpha channel and kept in the incremental cache
    (`assets-and-codecs.md`, "Normal maps").
  - Accept: generated normals of a known shape; the two sets of pages
    share one layout; the atlas file's version and fixtures, if it
    changes.
  - Verify: `cargo test -p nadir-cook -p nadir-codec`; `cargo xtask cook`

- [ ] **M19.4 — render: 2D lights**
  - Note (2026-12-11): the study's G14, second part (ADR-0104).
  - Depends: M19.3, M13.1
  - Decide first: forward or deferred shading (recommended: forward);
    how many lights a batch may have.
  - Do: point and directional lights in `RenderFrame`; the sprite shader
    shades with each batch's nearest lights, turning each normal by the
    sprite's rotation (`render.md`, "Lighting").
  - Accept: golden scenes of a lit, turned sprite; the cost per light in
    the GPU timings; every unlit golden scene unchanged.
  - Verify: `cargo test -p nadir-render`; `cargo xtask golden`

- [ ] **M19.5 — scene and facade: saves that survive content changes**
  - Note (2026-12-11): the study's G20, without its mods, which M21.6
    adds (ADR-0104).
  - Note (from M17.5): a saved `Stats` names every stat of the game, so a
    stat renamed or removed later fails the load, inside a component the
    game still knows. The policies below are for whole types, so this case
    needs a decision of its own.
  - Depends: M9.7
  - Do: a policy for components and resources the game no longer knows:
    `Error` (today's, the default), `KeepAside`, which keeps their raw
    values and writes them back at the next save, or `Drop`, which logs
    each type once; a reflected `CustomData` component of string keys
    and values, whose shape M20.3's script state is to share
    (`scene.md`, "Content that changes").
  - Accept: the version 1 fixture still loads; each policy with an
    unknown component; a `KeepAside` round trip keeps the bytes;
    `CustomData` round-trips; a migration, fixture and fuzz seeds if the
    save's layout changes.
  - Verify: `cargo test -p nadir-scene -p nadir_engine`;
    `cargo xtask fuzz-smoke --target ksav`

- [ ] **M19.6 — collision: queries exact far from the origin**
  - Note (2026-12-11): the study's G22 (ADR-0104). It promotes the
    backlog's row on `CollisionWorld::candidates`, whose trigger
    includes a level past 2^17 px from the origin, which the fleet
    game's campaign map may reach. The row's cases, kept here:
    - `CollisionWorld::candidates` widens a query only by the drift, so a
      query can miss a collider by a rounding step. A moved collider
      whose center rounds a step further than its move is missed by a
      step anywhere: `nearest((9, 576.00006103515625), 0.0, ALL, None)`
      misses a box of half (4, 64 - 2^-13 - 2^-14), offset (0, 2^-15),
      rebuilt at (9, 512 + 2^-13) and moved to (9, 512 + 3 × 2^-14), and
      finds it after a rebuild.
    - Past about 2^17 px the miss exceeds `EPSILON`, which
      `move_and_slide`'s sweeps add: `nearest((9, 268553.40625), 0.0,
      ALL, None)` misses a box of half (2, 2.03125), offset (0, 0.015625),
      rebuilt at (9, 268541.9375) and moved to (9, 268551.34375).
    - Unmoved, a hashed solid whose half extent is 2^18 px or more is
      missed in cells over 512 px. `move_and_slide`'s gather finds the
      last two (ADR-0026).
  - Depends: M4.8
  - Do: widen a query by a few `f32` steps of the moved collider's
    coordinates and of the widest collider in the hash; the spec says how
    far from the origin queries are exact, and that a game gives each mode
    its own scale rather than one world past that (`collision.md`, "Far
    from the origin").
  - Accept: the three cases in the note each find their collider; the
    tolerance tests hold out to the new bound; `collision_hash_5k` within
    its budget.
  - Verify: `cargo test -p nadir-collision`; `cargo xtask bench collision`

- [ ] **M19.7 — fleet: glow, light and a long campaign**
  - Note (2026-12-11): the fleet game pulls in M19 (ADR-0104).
  - Depends: M18.9, M19.2, M19.4, M19.5, M19.6
  - Do: bloom on lasers and suns, a fade for jumps, distortion for
    shockwaves; ships lit by their system's sun and by explosions; the
    campaign map at its full size; a save from an earlier build of the
    game that loads with a removed item kept aside.
  - Accept: the effects show in play; the old save loads; the replay
    matches.
  - Verify: `cargo xtask ci`; `cargo run -p fleet`, played (manual)

**Exit criteria (M19):** the fleet game glows and is lit, its campaign
map runs at full size, and saves from its earlier builds load.

---

## M20 — Scripting

Games will write gameplay in scripts, run inside the engine by Lunite,
the user's own language and interpreter in safe Rust
(<https://github.com/jabbott-iii/Lunite>), so that nobody installs
anything. ADR-0075, accepted on 2026-11-22: the user asked for Lua with
its interpreter included, and a place before the release. ADR-0079,
accepted on 2026-11-24: the user chose Lunite, taken from crates.io as
first-party code behind `nadir-script`, over an interpreter written in
Nadir, and with it Lua 5.5 in place of 5.4. ADR-0082, accepted the same
day: the scripts are in Lunite's own language, derived from Lua 5.5
with Python's operators and indexes from 0, which Lunite's ADR-0023
made its language in place of Lua 5.5. ADR-0085, accepted the same day,
takes in what Lunite's ADR-0025 and ADR-0026 then added: f-strings,
locals by default, lists, tuples and sets, and Python's truth. Its number
comes after the studio's, but its work comes before the release: M20.1
starts after M9.8 and a Lunite release that meets ADR-0079's
requirements, and M11.1 (packaging) waits for M20.5. ADR-0086, accepted
the same day, asks Lunite for such a release on crates.io after its
M4, before its JIT and its tools, so that this milestone need not wait
for Lunite's last one.

**Note (2026-12-11, the user's choice of 2026-12-10, ADR-0105):** the order
the paragraph above gives has changed. The release (M11.1) no longer waits
for this milestone, and its work comes after the space fleet milestones,
M13 to M15 and M17 to M19, near the back while Lunite finishes, with
M21's mods after it. M22 releases scripting and mods, and M22.1, not
M11.6, measures the scripting budget on the min-spec machine.

**Note (2026-11-24, the user's choice, ADR-0079):** the interpreter's work
left this roadmap for Lunite's. M20.1 gave up its values and its lexer
and became the crate over Lunite. Three tasks were removed: the parser
and the compiler (then M13.2), the virtual machine and the garbage
collector (then M13.3), and the standard library (then M13.4). ADR-0079
lists what Lunite must give Nadir.

**Note (2026-11-25, the user's choice):** Cargobay
(<https://github.com/jabbott-iii/Cargobay>), the user's own integrated
development environment (IDE) in Rust, will be the IDE integrated with
the engine. Nadir will use it for two things: writing a game's scripts,
and modding games, that is, making mods (a player's own changes and
additions to a game that has shipped). Cargobay is at version 0.1, and
its own plugins are to run on Lunite too. ADR-0087, accepted the
same day, keeps Cargobay a program of its own, outside the workspace
and the game, and has it reach Nadir's scripts through Lunite's
language server and debug adapter. It leaves the integration's design
and mods to records of their own. The backlog lists both, with their
triggers, and no task builds either yet. Today a release build reads
only its pack, as ADR-0041 (every cook writes `game.kpak`, which release
builds read) decided, and hot reload runs only in development builds
(ADR-0042); each record names mods as a reason to revisit it.

**Note (2026-12-29, the user's rename):** Lunite was named Lunaferra
until 2026-12-21, and its files end in `.lit` (its ADR-0092). ADR-0082
has the names in this plan that said Lua follow Lunite's, so scripts
here are `.lit` files, and the console's command and the fuzz target are
`lunite`. The step of M20.1 that waited for those names is gone.

- **The language** is Lunite's (ADR-0082, ADR-0085): the statements,
  values, tables, metatables, closures, coroutines, and standard library
  of Lua 5.5, with Python's operators, `in`, `is`, chained comparisons,
  and conditional expressions, no conversion between strings and
  numbers, and indexes from 0 with ranges that leave out their end; and
  f-strings, locals that reach their whole function unless declared
  `global` or `nonlocal`, lists, tuples and sets beside tables, and
  Python's truth, in which `0`, `""` and empty collections are false.
  Lunite's ADR-0023 to ADR-0026 define them, and the Lunite release
  Nadir pins implements them. It goes without what ADR-0075 leaves out: the `io`,
  `os`, `package`, and `debug` libraries (but `debug.traceback`),
  `dofile`, `loadfile`, `string.dump`, and binary chunks. That way a
  script reaches only what the engine gives it. Finalizers (`__gc`) and
  weak tables (`__mode`) stay, with loops collected at one point of each
  tick, and `collectgarbage` answers only `"count"` (ADR-0081).
- **Deterministic:** a table's keys are visited in the same order in
  every run from the same game seed, which sets the hash seed (ADR-0080);
  `math.random` draws from a seeded `Pcg32` (the engine's random number
  generator); and no script reads the clock, so replays and the
  determinism test hold with scripts.
- **Bounded:** each state (one running Lua world, with its own globals and
  heap) has a memory cap, and each call from the engine an instruction
  budget; Lua calls do not recurse on the Rust stack. A runaway script is
  a Lua error with a traceback, never a hang or a crash.
- **In the engine:** scripts are cooked assets, run by a `Script`
  component's hooks in the tick, and reach components through reflection.
  State that must last lives in reflected components, so saves, the
  inspector, and replays see it.

- [ ] **M20.1 — script: the crate over Lunite, its spec, and the fuzz target**
  - Note: 2026-11-24, the user's choice (ADR-0079): this task was "the
    crate, its spec, values, and the lexer". Lunite builds the values
    and the lexer now, with the rest of the interpreter.
  - Note: 2026-11-24, where Lunite's plan stands on ADR-0079's
    requirements: its ADR-0018 (a loop collector run by the bytes
    allocated) and ADR-0019 (object IDs, never addresses, in `tostring`)
    answer requirements 8 and 3, and its ADR-0020 with
    `Options::hash_seed` answers requirement 1 (ADR-0080). Its probe steps
    count against the instruction limit (the user's choice, the same
    day), so the budget of each call from the engine bounds a table
    operation too. ADR-0081 replaced requirement 7 the same day: Nadir
    keeps finalizers and weak tables, and asks instead that `Lua::collect`
    charge its finalizers to that call's budget, and that bytes count
    alike on all six targets. Lunite's ADR-0021, accepted the same day,
    plans both: an instruction limit for each call from the host,
    finalizers included, and bytes counted by fixed charges rather than
    by the target. Its ADR-0022 answers requirement 10 (no JIT linked):
    the JIT is an optional `jit` feature of the `lunite` crate, off by
    default. Its ADR-0023, accepted the same day, then made its
    language its own, with Python's operators, 0-based indexes and no
    Lua 5.5 mode; ADR-0082, accepted the same day, decides what Nadir
    offers. Its ADR-0027 and ADR-0028, accepted the same day, answer
    requirement 11 (Nadir's six targets): its library builds for 11
    targets, Nadir's six among them, with CI on each from its M3.18.
    The date of its first crates.io release is still open: its M12,
    whose first task waits for the end of its JIT work, its M11.5 (the
    optimizing JIT's budget) and its M13.6 (the JIT's CI on every
    target that has one).
  - Note: 2026-11-24, the user's choice: ADR-0085 takes in Lunite's
    ADR-0025 and ADR-0026 (f-strings, locals by default for the whole
    function, lists, tuples and sets, and Python's truth), which this
    task's spec and `lunite` seeds cover; ADR-0086 asks Lunite for an
    early crates.io release of the crates `lunite` links without its
    JIT, after its M4, which this task waits for if it meets ADR-0079's
    requirements. Lunite's record and task for that release are still
    to be made.
  - Depends: M9.8, and a Lunite release on crates.io that meets
    ADR-0079's requirements: the early release that ADR-0086 asks for,
    after Lunite's M4, if it does
  - Do:
    - `crates/script`, package `nadir-script`, in layer 2 with `core` as
      its only workspace dependency: its rows in the layer table and the
      dependency matrix (`docs/01-architecture.md`), its line in
      `AGENTS.md`'s workspace map, and what crates.io needs (a
      description, copies of `LICENSE` and `NOTICE`, a `README.md` whose
      examples `src/lib.rs` tests; ADR-0039). `xtask`'s row gains
      `script`, for the fuzz target.
    - Lunite's crates, in `nadir-script`'s manifest alone, from
      crates.io by exact versions (`= x.y.z`), each listed in
      `xtask/deps-allowlist.txt` with ADR-0079
      (`docs/02-dependency-policy.md`, "First-party crates from outside
      the workspace"). `lunite`'s `jit` feature stays off, and no
      feature of `nadir-script` turns it on, since `cargo xtask test`
      builds with `--all-features` (Lunite's ADR-0022). If they need a
      newer Rust than `rust-toolchain.toml` pins, Nadir's toolchain
      moves first, in a commit of its own.
    - `cargo xtask deps`'s report, and the demo page's count of
      third-party crates (`cargo xtask site`), count Lunite's crates
      as first party; `SECURITY.md` points to Lunite's security policy
      for its advisories.
    - The wrapper: a state made without what ADR-0075 leaves out, with
      its memory cap, its instruction budget, and the hash seed the
      engine gives it (ADR-0080); `math.random` and
      `math.randomseed` over nadir-core's `Pcg32`; `print` to the
      engine's log; `require` that finds only what the engine gives it
      (M20.2); errors with their tracebacks; Lunite's automatic
      collection runs off, a call that collects loops under a budget of
      its own, and a `collectgarbage` that answers only `"count"`
      (ADR-0081). No Lunite type appears in its public API.
    - `docs/subsystems/script.md`: the design of ADR-0075, ADR-0079 to
      ADR-0083 and ADR-0085, the limits and their defaults, the Lunite
      version Nadir pins and each of its crates Nadir links that allows
      `unsafe`, every difference from Lunite's language, and how that
      language differs from Lua 5.5, for authors who know Lua, which
      each task of M20 keeps up to date. The scoping and truth rules
      come first among those differences, as the two that change what
      ported Lua code does without an error (ADR-0085).
    - The fuzz target `lunite`, with seeds in `fuzz/corpus/lunite/`,
      among them f-strings, list, tuple and set literals, and `global` and
      `nonlocal` declarations (ADR-0085): it compiles each input through
      `nadir-script`, and runs what compiles under a small budget and
      memory cap.
  - Accept: tests through `nadir-script` of what Nadir needs from Lunite
    (ADR-0079, ADR-0080, ADR-0081, ADR-0082): a table's keys visited in
    the same order in two runs with one seed, for string keys and for
    tables and entities used as keys, and `tostring` of a table the same
    in both; `math.random` the same from the same seed; a runaway loop, a
    deep recursion, a table that grows without end, and a pattern that
    would backtrack for long each stop at their limit, uncaught by
    `pcall`; an input nested 100,000 levels deep refused with an error,
    not a stack overflow; a walk of `_G` that finds no way to a file, a
    process, the clock, or the environment; `collectgarbage` that answers
    `"count"` and raises an error naming any other option; a collection of
    loops whose finalizers stop at its budget; a lexical and a syntax
    error that each name the chunk, the line, and the token, in Lunite's
    wording, which is PUC-Rio's where the two languages share the
    construct (`slime.lit:3: malformed number near '0x'`); no input
    panics; `cargo xtask deps` passes with Lunite's crates listed and no
    `lunite-jit` in `Cargo.lock`; the crate passes `cargo xtask crates`.
  - Verify: `cargo test -p nadir-script`;
    `cargo xtask fuzz-smoke --target lunite`; `cargo xtask deps`;
    `cargo xtask layers`; `cargo xtask crates`

- [ ] **M20.2 — engine and cook: script assets and the `Script` component**
  - Note: 2026-11-24 (ADR-0079): this task depended on the standard
    library's (then M13.4) until that task left for Lunite's roadmap.
  - Note (from M18.4, ADR-0144): every system of the engine leaves the entities
    of a stopped group as they are. So `nadir::scripts` has to ask `EntityGroups`
    before it calls an entity's `on_tick`.
  - Depends: M20.1
  - Do:
    - The cook's script job: each `assets/scripts/**/*.lit`, under the
      cook's path rules, is compiled to check it, and one that fails
      stops the cook with its file, line, and column; the source is
      packed as `scripts/<path>.lit`. `nadir-cook`'s row in the dependency
      matrix gains `script`.
    - A script asset in the facade, compiled when it loads.
      `require("enemies/slime")` finds `scripts/enemies/slime.lit`. Each
      module has an environment of its own, so that one script's globals
      do not leak into another's.
    - The game's Lua state: one per `App`, with its memory cap and budget
      in `Config`, and its `Pcg32` and its hash seed derived from the
      game's seed, each on a stream of its own (ADR-0080), so that
      replays match.
    - The `Script` component (reflected, naming its script), and an
      engine system, `nadir::scripts`, in the tick's `Gameplay` stage. It
      calls `on_spawn` once for a new scripted entity, `on_tick` each
      tick, and `on_despawn` before the entity goes. An error stops that
      entity's script, is logged once with its traceback, and the game
      goes on.
    - The collection of the state's loops at the end of the tick's
      `Gameplay` stage, after every hook: every tick, or every n ticks
      that the game sets in `Config`, with the budget of the finalizers it
      runs in `Config` too. An error in one of those finalizers is logged
      once and stops no entity's script (ADR-0081).
    - The determinism test gains scripted entities, among them scripts
      that make loops with finalizers and keep a weak table.
  - Accept: a planted syntax error fails the cook with its place; a
    test checks the hooks' order; an entity whose script fails stops
    alone; a loop's finalizer runs at the end of the tick, not inside a
    hook, and an error in it stops no script; the world hashes match
    across the determinism test's pacings with scripted entities; a
    steady tick of scripts that make no new tables or strings allocates
    nothing (the `dev` allocation counter).
  - Verify: `cargo test -p nadir-cook`; `cargo test -p nadir_engine`;
    `cargo xtask cook`; `cargo xtask layers`

- [ ] **M20.3 — engine: the script API**
  - Note: 2026-11-24, the user's choice (ADR-0085, Lunite's lists,
    tuples and sets, and Python's truth): sequences go to scripts as
    lists, the API gives `nil` where there is no value, an entity is
    true whether or not it is alive, and script state holds lists,
    tuples and sets, as the steps below now say.
  - Note (2026-12-11, ADR-0104): M19.5 plans `CustomData`, a reflected
    component of string keys and values for the state a game, its
    scripts or a mod keep per entity (`docs/subsystems/scene.md`,
    "Content that changes"). If M19.5 is ticked first, the script state
    takes its shape; if not, M19.5 takes the shape this task records.
  - Depends: M20.2
  - Do:
    - Entities in Lua: values of their own type, made only by the
      engine, and compared by id. A script reads a despawned entity as
      dead (`e:alive()` is false), never as the entity that reused its
      slot. An entity has no `__bool`, so it is true whether or not it
      is alive, and `e:alive()` is the test (ADR-0085).
    - Components by field name, through reflection, as in
      `e.Health.current = e.Health.current - 1`: the reflected types in
      the `TypeRegistry` only. A number or a boolean field is read and
      written without allocating. A field or a type that does not fit is
      a Lua error that names the component and the field.
    - Spawning a prefab at a place, and despawning, through `Commands`;
      sending events, and reading the tick's in `on_event`, for the event
      types a game registers as reflected; input actions by name
      (pressed, held, released, an axis's value); a sound played at an
      entity; the collision world's queries.
    - A sequence the engine hands a script, such as a query's results,
      is a Lunite list with the indexes of its Rust slice, not a
      table. The API gives `nil` where there is no value, never `0`,
      `""` or an empty collection in its place, and the docs say that a
      field holding `0` tests false (ADR-0085).
    - A game's own functions, added from Rust through the facade.
    - Script state: a reflected component of plain values (numbers,
      strings, booleans, and tables, lists, tuples and sets of them), so
      that a script's lasting state is saved, hashed, and shown in the
      inspector. Lists and tuples keep their order, `nil` elements
      included. A table's keys and a set's members are written in an
      order that does not depend on the hash seed, so saves and the
      world hash do not either (ADR-0080, ADR-0085). The task designs
      its shape and records it in an ADR.
    - The API documented in `docs/subsystems/script.md` and the facade's
      docs, and a guide example (`crates/engine/examples/guide_*.rs`)
      that runs a script, for the instructions page (ADR-0072).
  - Accept: a test for each function of the API; a script reads a stale
    entity as dead; a list the engine hands a script has the length and
    indexes of its slice; saving and loading a scripted entity keeps its
    script state, lists, tuples and sets included; a script state with
    a set saves and hashes the same under two hash seeds; a replay with
    scripted entities matches its live run.
  - Verify: `cargo test -p nadir_engine`

- [ ] **M20.4 — dev tools: hot reload, the console, and the profiler**
  - Note: 2026-11-24, the user's choice (ADR-0085): under Lunite's
    locals by default, the console's `lunite` command keeps the names one
    line assigns for the next, as the console's step below now says.
  - Depends: M20.3
  - Do:
    - Hot reload: in `cargo dev`, beside `cargo xtask cook --watch`, a
      changed script is compiled again and its entities' hooks replaced.
      State kept in components survives. A script that no longer compiles
      leaves the old one running, and its error is logged.
    - The console: `lunite <code>` runs a chunk in the game's state and
      prints its results. Each line compiles as if `global *` covered
      its top level, in an environment of the console's own that falls
      back to the state's globals, given through `load`'s environment
      argument, so a name one line assigns is there on the next and no
      script's environment changes (ADR-0085). `scripts` lists the
      loaded scripts, and the entities whose scripts stopped, with their
      errors.
    - The profiler: a profile scope for each script's hooks, so that the
      time shows by script, and one for the collection of loops at the end
      of each tick (ADR-0081).
    - The inspector shows the `Script` component and the script state.
  - Accept: tests for the console's commands, among them a name one
    `lunite` line assigns that the next line reads, and a script that
    cannot see it; a test for a reload that keeps the state; a reload
    while `cargo dev` runs (manual, recorded in the task's note).
  - Verify: `cargo test -p nadir_engine --features dev`;
    `cargo test -p nadir-debug`; `cargo dev` with a script edited
    (manual)

- [ ] **M20.5 — sandbox: a behavior in Lua, and the scripting budget**
  - Note (2026-12-11, ADR-0105): M22.1, not M11.6, measures the scripting
    budget on the min-spec machine, as the release no longer waits for
    this milestone.
  - Depends: M20.4
  - Do:
    - Move one of the sandbox's behaviors from Rust into a script, such
      as the guards' rounds and chase (`games/sandbox/src/enemies.rs`,
      M9.5), so that the game pulls the feature in.
    - A bench, `scripted_entities`: 1,000 entities, each running an
      `on_tick` that reads and writes a few components.
    - From its numbers, propose a scripting budget for the table in
      `docs/00-overview.md`, for the user to set. M11.6 measures it on
      the min-spec machine.
    - Rewrite the feature in `docs/features.jsonc` for what is built.
  - Accept: the sandbox plays as before, with the behavior in Lua (its
    tests pass, its replay matches); the user has set the budget, and the
    bench meets it on the machine it ran on.
  - Verify: `cargo xtask ci`; `cargo xtask bench scripted_entities`;
    `cargo run -p sandbox`, played (manual)

**Exit criteria (M20):** a game's gameplay can be written in Lua scripts
that ship inside it, with nothing to install; the scripts stay within
their memory and time limits, replay exactly, and hot reload in
development builds.

---

## M21 — Mods and customization in Lunite

**Goal:** a shipped game loads players' mods, and every customization, a
mod's manifest, its data changes and its hooks, is a Lunite file, run
under the scripts' caps.

**Note (2026-12-10, the user's choice, ADR-0105):** modding uses
Lunite entirely, as scripting does: all customization goes through
Lunite files. A mod may still bring art and sound, which the cook
builds as it does the game's. ADR-0087 left mods' design to a record of
their own, which M21.1 writes. This milestone promotes the backlog's
"Mods" row, whose trigger was M20.5.

- [ ] **M21.1 — assets: the mods decision record, and mounts in load order**
  - Note (2026-12-11): the study's G19, first part (ADR-0105).
  - Depends: M19.5, M20.5
  - Decide first: ADR-0087's open points: which files a release build
    reads from outside its pack, where mods live, what a mod may add or
    replace, whether a mod's scripts get caps of their own beside
    ADR-0075's, and whether mods become a goal in the overview.
  - Do:
    - The decision record, which revisits ADR-0041 (release builds read
      only the pack) for mods.
    - `nadir-assets`' file system as a stack: the base pack first, then
      each enabled mod, as a pack or, in development, a loose folder, in
      load order; a read takes the highest source that has the path; a
      mod's paths can't leave it (`assets-and-codecs.md`, "Mounts").
  - Accept: override order with three sources; a path that escapes is
    refused; a damaged mod pack fails alone, with the mod named.
  - Verify: `cargo test -p nadir-assets`;
    `cargo xtask fuzz-smoke --target kpak`

- [ ] **M21.2 — script and facade: a mod's manifest and the load order**
  - Note (2026-12-11): the study's G19, second part (ADR-0105).
  - Depends: M21.1, M20.3
  - Do: the manifest, a Lunite file that returns a mod's id, name,
    version, the game versions it supports, its dependencies with
    version ranges, order hints and kind, read in a state with no API
    under small caps; the load order, a topological sort with ties
    broken by id; a missing dependency or a cycle fails with a message
    that names the mods; the enabled mods kept in the settings file.
  - Accept: one test per order rule and per error, with its exact
    message; a manifest that loops or allocates without end stops at its
    cap.
  - Verify: `cargo test -p nadir-script -p nadir_engine`

- [ ] **M21.3 — facade: a mod's hooks and data changes in Lunite**
  - Note (2026-12-11): the study's G19, third part (ADR-0105).
  - Note (from M17.2): the schemas are not in the pack, and their reader
    and checks are in `nadir-cook` (`tools/cook/src/table.rs`), which no
    game links. Checking a mod's records needs both at run time
    (ADR-0134).
  - Depends: M21.2, M17.2
  - Do: each mod's scripts as Lunite modules under the caps, each in
    an environment of its own; hooks the engine calls in a fixed order:
    on load, on new game, after generation, and on game load; an API
    through which a mod adds, changes, replaces or removes records of the
    game's tables (M17.2) and extends or replaces prefabs by name,
    checked against the tables' schemas.
  - Accept: each change (add, change, replace, remove) with exact
    results; two mods changing one record apply in load order; a change
    that breaks a schema or a reference fails with the mod, the table
    and the field; a mod's error stops that mod alone.
  - Verify: `cargo test -p nadir_engine`

- [ ] **M21.4 — facade: priority registries**
  - Note (2026-12-11): the study's G19, fourth part (ADR-0105).
  - Depends: M21.3
  - Do: a `Registry<K, V>` where providers, in Rust or in a mod's
    scripts, register with a priority and the highest wins, ties broken
    by load order, for what a game lets mods replace, such as an AI's
    choices.
  - Accept: the highest priority wins; ties go by load order; a mod
    removed leaves the next provider.
  - Verify: `cargo test -p nadir_engine`

- [ ] **M21.5 — cook: building a mod**
  - Note (2026-12-11): the study's G19, fifth part (ADR-0105).
  - Depends: M21.2, M17.2
  - Do: `nadir-cook` builds a mod's folder into a pack: its art and
    sounds as the game's are, its Lunite files compiled to check
    them, and its manifest read; a mod's paths under the cook's rules
    (`assets-and-codecs.md`, "Mods").
  - Accept: a mod with art, a manifest and scripts cooks into a pack the
    game mounts; a script with a syntax error fails the cook with its
    place.
  - Verify: `cargo test -p nadir-cook`

- [ ] **M21.6 — scene and facade: saves that record their mods**
  - Note (2026-12-11): the study's G20, its mods part (ADR-0105).
  - Depends: M21.2, M19.5
  - Do: a save records its mods and their versions; a save loaded
    without one of its mods warns and keeps that mod's data aside
    (M19.5's `KeepAside`), so adding it back loses nothing (`scene.md`,
    "Content that changes").
  - Accept: a save whose mod is gone loads with a warning that names
    it; adding the mod back restores its data; a migration, fixture and
    fuzz seeds if the layout changes.
  - Verify: `cargo test -p nadir-scene -p nadir_engine`

- [ ] **M21.7 — facade: rule conditions and commands in Lunite**
  - Note (2026-12-11): the study's L2, its script part (ADR-0105).
  - Depends: M18.8, M20.3
  - Do: rule conditions and commands as Lunite functions, from the
    game's own scripts and from mods, beside the Rust ones; an error in
    one stops that rule, logged with its traceback (`rules.md`).
  - Accept: a condition and a command in Lunite; an error in one
    stops that rule alone; a replay with them matches.
  - Verify: `cargo test -p nadir_engine`

- [ ] **M21.8 — fleet: a sample mod**
  - Note (2026-12-11): the fleet game pulls in M21 (ADR-0105).
  - Depends: M18.9, M21.3, M21.4, M21.5, M21.6, M21.7
  - Do: a sample mod for the fleet game, all in Lunite files with art
    of its own: a new hull and weapon, a changed table value, a dialog
    rule and a hook after generation, loaded by a release build from the
    mods folder.
  - Accept: the release build plays with the mod on and off; a save made
    with it loads without it, warns, and keeps its data.
  - Verify: `cargo xtask ci`; the fleet game's release build played with
    and without the mod (manual)

**Exit criteria (M21):** a player drops a mod into the fleet game's mods
folder, enables it, and plays with it; it runs within its caps, and saves
made with it still load without it.

---

## M22 — The full release: scripting, mods and the space fleet features

**Goal:** a release of everything since the first: the space fleet
features, scripting and mods, measured, reviewed and documented as M11
did for the first (ADR-0105).

- [ ] **M22.1 — min-spec performance pass for the full engine**
  - Note (2026-12-11): ADR-0105 moved the scripting budget's measurement
    here from M11.6.
  - Depends: M11.6, M19.7, M21.8
  - Do: measure every budget in `docs/00-overview.md` on the min-spec
    machine that M11.6 recorded, the budgets set since among them
    (particles in M14.2, the UI in M15.4, scripting in M20.5), with the
    fleet game's battles and campaign as well as the sandbox; fix the
    violations.
  - Accept: every budget is met, or its exception is recorded with an
    ADR.
  - Verify: measurement notes with numbers, per OS

- [ ] **M22.2 — security pass for mods and the new formats**
  - Note (2026-12-11): a second pass after M11.7's, for what M13 to M15
    and M17 to M21 add (ADR-0105).
  - Depends: M11.7, M21.8
  - Do: review the limits of every loader added since M11.7 (CSV, table
    schemas, emitter files, UI styles, the atlas file's points, shapes
    and normal pages, saves' kept-aside data, mod packs and manifests);
    put each new parser in the nightly fuzz workflow; treat a mod as
    hostile input: its paths, its sizes, its scripts' caps, and the data
    changes it makes.
  - Accept: the review recorded in the task's notes; each limit tested
    at itself and one past it; clean nightly runs of the new targets.
  - Verify: `cargo xtask fuzz-smoke` for each new target; the nightly
    workflow's logs

- [ ] **M22.3 — documentation for modders and the new features**
  - Note (2026-12-11): ADR-0105.
  - Depends: M11.11, M21.8
  - Do: a modder's guide (a mod's folder, its manifest, its hooks, the
    data API, versions and load order) beside the player note; the
    instructions page's guides for the new features; `cargo doc
    --workspace --no-deps` with no warnings.
  - Accept: the docs build cleanly; the guide's sample mod is M21.8's,
    and it cooks.
  - Verify: `cargo doc --workspace --no-deps`; `cargo xtask site`

- [ ] **M22.4 — release-candidate dry run for the full release**
  - Note (2026-12-11): ADR-0105.
  - Depends: M22.1, M22.2, M22.3, M11.12, M12.12
  - Decide first: whether the fleet game ships in the release, as a
    second demo beside the sandbox's.
  - Do: add steps for scripts and mods to the release checklist in
    `docs/05-release.md`, and work through it.
  - Accept: every checklist item is checked, with evidence linked.
  - Verify: the completed checklist (human sign-off)

**Exit criteria (M22):** CI produces signed packages for all three OSes
from a tag, with scripting and mods, and the release checklist is
complete for them.

---

## Backlog (each needs a trigger or a decision)

| Item | Trigger / reason |
| :- | :- |
| Native Wayland (`libwayland-client` via `dlopen`, xdg-shell, `libxkbcommon`, client-side decorations) | A target distro ships without XWayland by default, or player reports from Wayland-only setups |
| HID gamepads on Windows (DualSense, Switch Pro) | Player demand; Steam Input covers many Steam players meanwhile |
| IME (`NSTextInputClient`, XIM preedit, Windows IMM): macOS types through a key press's `characters` only, with no input method, and no system shows a text being composed; on Linux and Windows a key that an input method takes still reaches gameplay and a UI as a key (M7.5, ADR-0057) | Localization into CJK languages, a name-entry feature, or a Mac whose dead keys do not compose through `characters` |
| TrueType rasterizer in cook (glyf outlines → bitmap atlases) | Localization beyond the hand-made bitmap fonts |
| Native PipeWire audio | ALSA-compatibility issues reported |
| The studio's window reopened where it was left: `studio.json` keeps the window's size, the panels shown and the last project, and the window manager places the window (M12.1, ADR-0108). nadir-platform reads and sets no window's position on X11 or macOS; X11's window managers may move a window as they choose, Wayland gives a client no position, and a position kept must be checked against the monitors still plugged in | A user reports the studio reopening on the wrong monitor, or far from where they left it |
| Typed text on Windows checked by hand in another language: Alt Gr characters on a German layout (`@` from AltGr+Q), and the keys still reported with Microsoft Pinyin on. Written and unit-tested in M1.5; left unchecked by the user's choice on 2026-12-04 | A player reports an Alt Gr character missing or wrong on Windows, or the IME row is scheduled |
| Windows' sound following the default output device as it changes (`IMMNotificationClient`, ADR-0093): today a stream stays on the device it opened until that device is lost | A player reports that the sound stays on the old device after they change the default in Windows' settings |
| A level's music, ambience and camera bounds: the cook maps an LDtk level's own fields to the level file's `music`, `ambience` and `camera`, which it writes none of yet (it drops a level's fields with a warning, ADR-0038); `load_level` loads the music and the ambience with `load_now_in` in `Scope::Level` and plays them, the ambience looped on `Bus::Ambience`, and `unload_level` stops them. The task decides how a level's music and its `MusicArea`s share the music (ADR-0051) | A game that needs music, ambience or camera bounds of each level |
| QOA's first frame primed for a loop: the cook's encoder starts a file with an empty predictor, so a looped track whose first samples are loud decodes them wrong (by up to 593 of 32,768 in a draft of the sandbox's south tune) and ticks each time the loop comes round. QOA keeps the predictor's state in each frame's header, so the cook could write the first frame's from the loop's last samples; until then the sandbox's tunes start at a zero crossing (M6.8, ADR-0051) | Music whose loop must start loud |
| Windows installer | A non-Steam/itch distribution channel requires one |
| Opt-in crash upload | Volume of player bug reports; requires a privacy review |
| Native file watchers (inotify, FSEvents, `ReadDirectoryChangesW`) | Polling cost on large asset trees |
| Play-in-editor tooling: the game running inside the studio's level editor, rather than as the demo it launches (M12) | After M12, if level iteration is the bottleneck |
| Cargobay's integration with the engine (ADR-0087): a declaration file of the script API for Lunite's language server, written by the cook or by `nadir-script`; whether a development build lets Lunite's debug adapter attach to its scripts, over what channel, and who may connect; whether Cargobay plugins run the cook, the game and the console; and what Cargobay and the studio each do. A decision record of its own comes first | M20.3 (the script API) is ticked, and Lunite's language server (its M9) and Cargobay's LSP client (its M6.1) both work |
| ECS change detection | A profiled need (e.g. render extract of static sprites) |
| Lock-free audio command queue | Measured `try_lock` contention |
| Localization pipeline (string tables, plurals) | Before the first non-English release |
| Per-cell tile shapes in `TileGrid` (half cells, corner triangles; M4.3 has full cells) | A level needs half-height ledges or diagonal walls |
| Paths round props and for big agents: A* and flow fields see a grid's tiles only, so a game marks its props' cells solid in a grid of its own and gives it to `Navigation` (`set_grid`), as the sandbox does; a path a cell wide may not fit an agent wider than a cell (M9.5, ADR-0069). A nav grid the engine derives from the level's static solids, or a clearance per cell | Two games doing the marking by hand, props that move, or an agent wider than a cell |
| `inflate_10mb` times stored and fixed-Huffman blocks only: the workspace has no DEFLATE encoder, so the bench writes its own stream. The dynamic blocks that zlib writes for most PNG image data are not timed: their headers, and their codes longer than 9 bits, which the decoder reads a bit at a time. A stream of them needs a Huffman code builder in the bench, or an encoder | When cook times matter (M5.4), or inflate shows in a profile |
| A determinism lint (clippy `disallowed-methods` or `xtask`): std `HashMap::new`/`HashSet::new`, `Instant::now`, `sin`/`cos`/`atan2` in tick systems; and `FxLikeHasher`'s rustdoc saying its order holds on one target only (ADR-0025) | A determinism regression that slipped past review, or CI disagreeing with the stored hashes |
| Coverage guidance for the fuzzer, written in-house: the smoke fuzzer keeps no inputs for the code they reach, so it gets deep into a format only through its seeds, the checksums its targets repair, and chance. On stable Rust, the counters of `-C instrument-coverage`, or the callbacks of LLVM's SanitizerCoverage, are reached only through linker symbols and `unsafe`, whose home is the user's decision; about 2 to 4 weeks. `cargo fuzz`, policy item 29, was rejected on 2026-12-07 (ADR-0099) | A parser bug that the nightly runs could have found reaches a player, or is found by hand or by review |
| Reflecting `ParticleEmitter`, so that prefabs and levels can give an entity its particle effects: M14.3 adds it in code alone (ADR-0123) | A game needs emitters in its prefabs or levels, as the fleet's ships might once their engines leave trails (M14.7) |
| A store in the world for resources that must stay on the main thread, such as one holding an OS handle or an `Rc`, read only by systems that run there: a resource is `Send + Sync`, and inserting another kind doesn't compile (M16.6, ADR-0128) | A game has a resource that it can neither make `Send + Sync`, as with a `Mutex`, nor keep in a `thread_local!` of its own |

---

## Old task numbers

On 2026-12-30, at the user's request, the tasks and milestones were
renumbered in the order this file lists them. The rest of the repository
took the new numbers the same day, the decision log included. Commits and
releases from before that day keep the old ones. This table gives today's
number for each old one; a number it leaves out has not changed.

| Old milestone | Old number → today's |
| :- | :- |
| M5 | M5.5 → M5.6, M5.6 → M5.10, M5.7 → M5.13, M5.8 → M5.17, M5.9 → M5.5, M5.10 → M5.7, M5.11 → M5.8, M5.12 → M5.9, M5.13 → M5.11, M5.14 → M5.12, M5.15 → M5.14, M5.16 → M5.15, M5.17 → M5.16 |
| M6 | M6.6 → M6.8, M6.7 → M6.9, M6.8 → M6.6, M6.9 → M6.7 |
| M7 | M7.1 → M7.2, M7.2 → M7.4, M7.3 → M7.7, M7.4 → M7.10, M7.5 → M7.11, M7.6 → M7.12, M7.7 → M7.1, M7.8 → M7.3, M7.9 → M7.5, M7.10 → M7.6, M7.11 → M7.8, M7.12 → M7.9 |
| M9 | M9.7 → M9.8, M9.8 → M9.7 |
| M11 | M11.3 → M11.4, M11.4 → M11.5, M11.5 → M11.6, M11.6 → M11.7, M11.7 → M11.11, M11.8 → M11.12, M11.9 → M11.3, M11.10 → M11.8, M11.11 → M11.9, M11.12 → M11.10 |
| M12 | M12.2 → M12.4, M12.3 → M12.6, M12.4 → M12.8, M12.5 → M12.9, M12.6 → M12.11, M12.7 → M12.12, M12.8 → M12.2, M12.9 → M12.3, M12.10 → M12.5, M12.11 → M12.7, M12.12 → M12.10 |
| M13, now M20 | M13.1 → M20.1, M13.5 → M20.2, M13.6 → M20.3, M13.7 → M20.4, M13.8 → M20.5. M13.2, M13.3 and M13.4 were removed on 2026-11-24 (ADR-0079) |
| M14, now M13 | M14.1 to M14.8 → M13.1 to M13.8, in the same order |
| M15, now M14 | M15.1 to M15.7 → M14.1 to M14.7, in the same order |
| M16, now M15 | M16.1 to M16.6 → M15.1 to M15.6, in the same order |
| M20, now M21 | M20.1 to M20.8 → M21.1 to M21.8, in the same order |
| M21, now M22 | M21.1 to M21.4 → M22.1 to M22.4, in the same order |
| M22, now M16 | M22.1 → M16.1, M22.2 → M16.2, M22.3 → M16.3, M22.4 → M16.6, M22.5 → M16.7, M22.6 → M16.8, M22.7 → M16.9, M22.8 → M16.4, M22.9 → M16.5 |
