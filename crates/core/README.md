# nadir-core

Foundation types for the Nadir engine: 2D math, color, fixed-step time,
logging, random numbers, hashing, generational handles, key names, profile
scopes, a job pool, a command-line parser and a property-test harness.

It is part of [Nadir](https://github.com/jabbott-iii/Nadir), a 2D engine for
top-down games on Windows, macOS and Linux, written in Rust with no
third-party crates. Most of Nadir's other crates build on it. Games use the
common parts through [nadir_engine](https://crates.io/crates/nadir_engine),
which re-exports the logger as `nadir::log`, the argument parser as
`nadir::cli`, and `Vec2`, `IVec2`, `UVec2`, `Rect`, `Color`, `Key`,
`MouseButton`, `Pcg32`, `Tick`, `Frame` and `Stopwatch` in `nadir::prelude`.
Depend on it directly for the rest, such as `FastHashMap`, `GenArena` or
`Affine2`, or to use it on its own.

## Status

Version 0.5: the API will change before 1.0.

What is built:

- `f32` vectors, rectangles and transforms (`Vec2`, `Rect`, `Affine2`,
  `Mat3`), and their integer forms (`IVec2`, `UVec2`, `IRect`);
- `math::sin_cos`, a sine and cosine that give the same bits on every OS,
  which `Vec2::rotate` turns by;
- `math::convex_winding`, which says whether points are the corners of a
  convex outline;
- `Color` (8-bit sRGB) and `LinearColor`, with exact sRGB conversion and hex
  parsing;
- `FixedClock`, which turns frames into fixed ticks plus an interpolation
  factor, at real time or at any speed, can cap the ticks a frame runs, and
  gives ticks that are not due to a game that runs ahead; and `Stopwatch`;
- logging macros with a level filter per module, and three sinks: stderr, a
  file that rotates by size, and a ring buffer of the last 1000 lines; and
  `log::Writer`, threads that write the first two, so that no log call waits
  for a disk;
- `Pcg32`, a seeded generator that gives the same numbers on every OS;
- FNV-1a, CRC-32, and `FastHashMap` / `FastHashSet` with a hasher that has
  no random state;
- `GenArena`, `GenIndex` and the typed `Handle<T>`;
- `Key` (118 physical keys, numbered by USB HID usage), `MouseButton`, and
  a gamepad's `GamepadButton` and `GamepadAxis`;
- `profile_scope!` timers, behind the `profile` feature;
- `jobs::JobPool`, worker threads that share a heavy loop with the thread
  that calls, with the same result for any number of threads, and that run
  whole jobs in the background, or take pieces of work from a list that
  threads share (`jobs::Background`);
- `cli::Args`, a small argument parser;
- `civil::DateTime`, UTC calendar time for log lines and file names;
- `testing::check` and `testing::check_sized`, a property-test harness.

Not yet:

- media keys, and the keys that only Japanese and Korean keyboards have;
- collecting profile records from threads other than the calling one and the
  workers of its job pools.

## Usage

```toml
[dependencies]
nadir-core = "0.5"
```

Math, color and random numbers. World space is +X right and +Y down, in
pixels:

```rust
use nadir_core::{Color, CoreError, IVec2, Pcg32, Rect, Vec2};

fn main() -> Result<(), CoreError> {
    let player = Rect::from_center_size(Vec2::new(40.0, 40.0), Vec2::splat(16.0));
    let door = Rect::from_min_size(Vec2::new(44.0, 30.0), Vec2::new(8.0, 24.0));
    assert!(player.intersects(door));

    // The 16-pixel tile under the player's center.
    let tile = (player.center() / 16.0).floor().as_ivec2();
    assert_eq!(tile, IVec2::new(2, 2));

    // The same seed and stream give the same numbers on every OS.
    let mut rng = Pcg32::new(1234, 0);
    let mut replay = Pcg32::new(1234, 0);
    assert_eq!(rng.range(0..100), replay.range(0..100));

    let tint = Color::from_hex("#ff8000")?;
    assert_eq!(tint, Color::rgb(255, 128, 0));
    Ok(())
}
```

A fixed-step loop with logging. The clock does not read the time itself: the
caller says how long each frame took.

```rust
use std::time::Duration;

use nadir_core::FixedClock;
use nadir_core::log::info;

// 60 ticks a second, and no frame counts for more than 250 ms.
let mut clock = FixedClock::new(60, Duration::from_millis(250));

// A frame of 50 ms holds three ticks of 1/60 s.
let frame = clock.begin_frame(Duration::from_millis(50));
while let Some(tick) = clock.consume_tick() {
    // Step the simulation by `tick.dt` seconds here.
    info!("tick {}", tick.index);
}
assert_eq!(clock.ticks(), 3);
// Then draw, blending the last two ticks by `frame.alpha`.
assert_eq!(frame.alpha, 0.0);
```

By default, each log call writes its own line, and waits as long as that
takes: seconds, where another program keeps the disk busy. While a
`log::Writer` lives, threads write the lines instead. Dropping it waits until
they are done. A process that is killed, or that ends through
`std::process::exit` without `log::flush` before it, loses what they had not
written yet.

```rust
use std::time::Duration;

use nadir_core::log::{self, info};

fn main() -> std::io::Result<()> {
    let _writer = log::Writer::start()?;
    info!("handed to a thread, which writes it");
    // Before something that must find the log written:
    assert!(log::flush(Duration::from_secs(5)));
    Ok(())
}
```

A heavy loop shared by worker threads. The input is copied to the workers
in chunks, so the elements are `Copy`, and what every element reads goes into
the closure behind an `Arc`. Loops shorter than about 50 µs are faster on one
thread.

```rust
use std::sync::Arc;

use nadir_core::jobs::JobPool;

// Three threads, started once and kept. With 0, the caller does all the work.
let pool = JobPool::new(3);

let heights = Arc::new(vec![2.0_f32; 256]);
let columns: Vec<usize> = (0..5_000).collect();
let mut ground = vec![0.0; columns.len()];
pool.map_chunks("ground", &columns, &mut ground, move |&x| heights[x % 256] * 0.5);
assert_eq!(ground[4_999], 1.0);
```

Work that takes longer than its caller can wait, on the same threads. `wait`
gives the result, and runs the job itself if no thread has begun it.

```rust
use nadir_core::jobs::JobPool;

let pool = JobPool::new(3);
let job = pool.background().spawn("sum", || (1..=1_000_u64).sum::<u64>());
// The calling thread goes on with its own work here.
assert_eq!(job.wait(), 500_500);
```

## Features

- `profile`: `profile_scope!` records how long each scope ran, and
  `profile::take_frame` collects the records, those of the job pool's
  workers included. Off by default, when the
  scopes compile to nothing. Cargo builds nadir-core once, with every
  feature that any crate in the build asks for, so this also times each
  system that nadir-ecs's schedule runs:

  ```toml
  [dependencies]
  nadir-core = { version = "0.5", features = ["profile"] }
  ```

## Documentation

- API reference: https://docs.rs/nadir-core
- Design: https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/core.md
- The engine: https://github.com/jabbott-iii/Nadir

## License

Apache License 2.0: see [LICENSE](LICENSE) and [NOTICE](NOTICE).
