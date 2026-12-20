# Subsystem: `nadir-core`

Foundation types used by every other crate but `nadir-sys`. No `unsafe`, no
OS calls, no dependencies.

## Contents

| Module | Provides |
| :- | :- |
| `math` | `Vec2`, `IVec2`, `UVec2`, `Mat3` (2D affine), `Affine2`, `Rect`, `IRect`, `lerp`, `approx_eq`, `clamp`, angle helpers; `sin_cos`, the same bits on every system, which `Vec2::rotate` turns by (M14.1, ADR-0106). `#[repr(C)]` where used in GPU data |
| `color` | `Color` (sRGB `u8` RGBA), `LinearColor` (`f32`), conversion with exact sRGB transfer functions, hex parsing |
| `time` | `FixedClock` (accumulator, hitch clamp, `alpha`), `Tick` (index, dt), `Frame` (dt, alpha), `Stopwatch` |
| `log` | Macros `error!`, `warn!`, `info!`, `debug!`, `trace!` with a module target; sinks: stderr, rotating file, in-memory ring buffer (last 1000 lines, for console and crash reports: `tail`, or a record at a time from a cursor with `since`, which allocates nothing); a level filter per target, set with `set_target_level` (the debug console's `log level` command), and from the facade's settings file as the game starts, with the default level (M9.3, ADR-0077) |
| `rng` | `Pcg32` (seedable, `next_u32`, `next_f32`, `range`, `shuffle`, `choose`); per-system streams derived from a world seed |
| `hash` | `fnv1a64`; `FxLikeHasher` with `FastHashMap` / `FastHashSet` aliases (deterministic, non-cryptographic); `crc32` (IEEE, table-driven), shared by `codec` (PNG chunks, pack integrity) and `cook` (the pack writer) |
| `handle` | `GenIndex { index: u32, generation: NonZeroU32 }`, `GenArena<T>` (insert/remove/get/iter, free list), typed `Handle<T>` built on it |
| `keys` | `Key` (physical keys, USB-HID-usage order), `MouseButton`, `GamepadButton`, `GamepadAxis` (standard layout, Xbox naming), `Modifiers`; each with `name` and `from_name`, its variant's name, case-sensitive, by which the settings file names it (M9.3, ADR-0077). Not built yet: `Modifiers` |
| `profile` | `profile_scope!("name")`: compiles to nothing unless feature `profile` is on; when on, records begin/end with `Instant` into a thread-local buffer; `profile::take_frame(&mut out)` moves the calling thread's records into a reused `Vec` |
| `testing` | Property-test harness (`check`, `check_sized`), `assert_approx!` (not built yet). The golden comparison lives in `xtask` (ADR-0017) |
| `cli` | Minimal argument parser for `xtask`, `cook` and the game binary (`--flag`, `--key value`, positional) |
| `civil` | UTC date/time from `SystemTime` (days-to-civil conversion) for log lines and crash-file names |
| `error` | `CoreError` and the `ErrorContext` helper for adding "while doing X" context to errors (`ErrorContext` is not built yet) |
| `jobs` | Not built yet: `JobPool`, worker threads that a system splits a heavy loop across (M22.1, ADR-0128); see "Jobs" |

## Jobs (planned, M22.1)

Not built yet. M22.1 adds `jobs`, a pool of worker threads that a system
splits a heavy loop across, for both of the schedules a game may choose
(ADR-0128: a job pool, background jobs and a parallel schedule, with the
single-threaded schedule kept). It lives here because nadir-ecs and
nadir-collision may depend on nadir-core alone, and because it needs no
OS call of its own: `std::thread` starts its workers.

A sketch, whose names and bounds M22.1 settles:

```rust
pub struct JobPool { /* its workers, each with buffers of its own */ }

impl JobPool {
    pub fn new(workers: usize) -> Self;   // 0: every chunk runs on the caller's thread
    pub fn workers(&self) -> usize;
    /// Runs `f` over `input` in chunks, writing `output` in chunk order.
    pub fn map_chunks<T, U>(&self, name: &'static str, input: &[T], output: &mut [U], f: fn(&T) -> U);
}
```

- **The same bits with any number of workers.** A chunk's size depends
  on the input's length alone, never on the number of workers, and the
  results land in chunk order. So 0 workers or 16 give the same output,
  floating-point results included, and a replay matches on every
  machine.
- **No `unsafe`.** A chunk's input is copied into a buffer its worker
  owns, and its output is copied back, through bounded channels
  (`std::sync::mpsc::sync_channel`), which M22.1 checks allocate nothing
  once warm. Lending the caller's slices to threads that outlive the call
  would need `unsafe` (ADR-0128).
- **The caller works too.** The calling thread runs chunks while it
  waits, so a pool of 0 workers runs every chunk there and starts no
  thread: the single-threaded case.
- **Panics and shutdown.** A job's panic is caught on its worker and
  raised again on the caller, naming the job. Dropping the pool joins its
  workers.
- **Profiling.** `profile_scope!` on a worker records into that thread's
  buffer; M22.6 makes `profile::take_frame` gather the workers' records
  too.

## Invariants

- `GenArena` never hands out an index whose generation matches a removed
  entry. Generations start at 1 and never wrap: a slot whose generation
  would pass `u32::MAX` is retired permanently.
- All math is `f32`. No implicit `f64` promotion in hot paths. `sin_cos`
  works in `f64` on purpose, inside, and returns `f32`.
- `math::sin_cos`, and so `Vec2::rotate`, give the same bits on every
  system: they are built from `+`, `-`, `*`, `/` and `floor`, which round
  alike everywhere, never from the platform's `sin` and `cos`. They are
  within one unit in the last place of the exact values for angles up to
  2^22 × π/2 in size (ADR-0106). Tick systems may use them (ADR-0025).
- The value of a `Key` is its id in the USB HID usage tables (keyboard page
  `0x07`), so `Key::A as u8` is `0x04`. The enum has the keys of ANSI and ISO
  keyboards, including the keypad and F1 to F24. The keys that only Japanese
  and Korean keyboards have, and media keys, are not in it yet.
- A `GamepadButton` names a place, not a label: `A` is the bottom face
  button, `B` the right, `X` the left and `Y` the top, whatever the pad
  prints on them (M8.1, ADR-0065). A stick's `GamepadAxis` goes from -1 to
  1 with +Y toward the player (down), a trigger's from 0 to 1.
- `Pcg32` output is identical across OSes for the same seed (unit-tested
  against fixed vectors).
- `FastHashMap` iteration order depends only on insertion history, not on
  per-process random state, on one target. It can differ between targets
  (x86_64 and aarch64), so a tick system that must hash alike on every
  system does not iterate one (ADR-0025). Never use
  `std::collections::HashMap` with `RandomState` in simulation code. No
  lint checks this yet.

## Tests

- Property tests:
  - `Mat3` inverse round-trips
  - `Rect` intersection is symmetric
  - sRGB↔linear round-trips within 1 unit
- `GenArena` stress test: random insert/remove sequences against a reference
  model.
- Logger rotation, using a temporary directory under `target/`.
- `sin_cos` (`math/trig.rs`): within one unit in the last place of the
  platform's `f64` sine and cosine, rounded, over 3.4 million angles up to
  100,000 radians and around every multiple of π/4 to ±500π; on the unit
  circle for angles up to the largest `f32`; and the exact bits of 16
  angles, which CI checks on Linux, Windows and macOS.
- `civil` against known timestamps, including leap years and the 2038
  boundary.
