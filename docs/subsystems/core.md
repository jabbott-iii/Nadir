# Subsystem: `nadir-core`

Foundation types used by every other crate but `nadir-sys`. No `unsafe`, no
OS calls, no dependencies.

## Contents

| Module | Provides |
| :- | :- |
| `math` | `Vec2`, `IVec2`, `UVec2`, `Mat3` (2D affine), `Affine2`, `Rect`, `IRect`, `lerp`, `approx_eq`, `clamp`, angle helpers; `sin_cos`, the same bits on every system, which `Vec2::rotate` turns by (M13.1, ADR-0106); `convex_winding`, whether points are the corners of a convex outline and which way round, the one rule for the collision world, the atlas file and the cook (M17.3, ADR-0135). `#[repr(C)]` where used in GPU data |
| `color` | `Color` (sRGB `u8` RGBA), `LinearColor` (`f32`), conversion with exact sRGB transfer functions, hex parsing |
| `time` | `FixedClock` (accumulator, hitch clamp, `alpha`; a frame begun at a speed, `begin_frame_at`, and a cap on the ticks due, `cap_ticks`, for the facade's game speed: M18.1, ADR-0139; the next tick at once, due or not, `step`, for its fast-forward: M18.2, ADR-0142), `Tick` (index, dt), `Frame` (dt, alpha), `Stopwatch` |
| `log` | Macros `error!`, `warn!`, `info!`, `debug!`, `trace!` with a module target; sinks: stderr, rotating file, in-memory ring buffer (last 1000 lines, for console and crash reports: `tail`, or a record at a time from a cursor with `since`, which allocates nothing); a log call writes stderr and the file itself, or hands its record to threads that do while a `Writer` lives (ADR-0140; see "The log's threads"); a level filter per target, set with `set_target_level` (the debug console's `log level` command), and from the facade's settings file as the game starts, with the default level (M9.3, ADR-0077) |
| `rng` | `Pcg32` (seedable, `next_u32`, `next_f32`, `range`, `shuffle`, `choose`); per-system streams derived from a world seed |
| `hash` | `fnv1a64`; `FxLikeHasher` with `FastHashMap` / `FastHashSet` aliases (deterministic, non-cryptographic); `crc32` (IEEE, table-driven), shared by `codec` (PNG chunks, pack integrity) and `cook` (the pack writer) |
| `handle` | `GenIndex { index: u32, generation: NonZeroU32 }`, `GenArena<T>` (insert/remove/get/iter, free list), typed `Handle<T>` built on it |
| `keys` | `Key` (physical keys, USB-HID-usage order), `MouseButton`, `GamepadButton`, `GamepadAxis` (standard layout, Xbox naming), `Modifiers`; each with `name` and `from_name`, its variant's name, case-sensitive, by which the settings file names it (M9.3, ADR-0077). Not built yet: `Modifiers` |
| `profile` | `profile_scope!("name")`: compiles to nothing unless feature `profile` is on; when on, records begin/end with `Instant` into a thread-local buffer; `profile::take_frame(&mut out)` moves the calling thread's records, and those of the workers of the job pools it started (M16.8), into a reused `Vec`, each record with its thread's number |
| `testing` | Property-test harness (`check`, `check_sized`), `assert_approx!` (not built yet). The golden comparison lives in `xtask` (ADR-0017) |
| `cli` | Minimal argument parser for `xtask`, `cook` and the game binary (`--flag`, `--key value`, positional) |
| `civil` | UTC date/time from `SystemTime` (days-to-civil conversion) for log lines and crash-file names |
| `error` | `CoreError` and the `ErrorContext` helper for adding "while doing X" context to errors (`ErrorContext` is not built yet) |
| `jobs` | `JobPool`: worker threads that share a heavy loop with the thread that calls, with the same result for any number of workers (M16.1, ADR-0128), and run jobs in the background (`Background`, M16.3); see "Jobs" |

## Jobs

Built in M16.1. `jobs` has `JobPool`, a pool of worker threads that a
system splits a heavy loop across, for both of the schedules a game may
choose once M16 is done (ADR-0128: a job pool, background jobs and a
parallel schedule, with the single-threaded schedule kept). It lives here
because nadir-ecs and nadir-collision may depend on nadir-core alone, and
because it needs no OS call of its own: `std::thread` starts its workers.
The facade puts one in each app, with the workers `Config::threads` asks
for, and its heaviest loops use it (M16.2; `ecs.md`, "The pool in the
facade").

```rust
pub struct JobPool { /* its workers, and the chunks it keeps for them */ }

impl JobPool {
    pub fn new(workers: usize) -> Self;   // 0: every loop runs on the caller's thread
    pub fn workers(&self) -> usize;
    /// Sets each of `output` to `function` of the element of `input` at its place.
    pub fn map_chunks<T, U, F>(&self, name: &'static str, input: &[T], output: &mut [U], function: F)
    where
        T: Copy + Send + 'static,
        U: Copy + Send + 'static,
        F: Fn(&T) -> U + Clone + Send + 'static;
}
```

- **The same bits with any number of workers.** The input is split into
  at most 64 chunks, whose length (the input's divided by 64, rounded up)
  depends on the input's length alone, never on the number of workers, and
  the results land in the input's order. Each chunk runs a clone of the
  function of its own, so even a function that keeps a buffer or a count
  gives the same output with 0 workers or 16, floating-point results
  included, and a replay matches on every machine.
- **No `unsafe`.** A chunk's input is copied into a buffer its worker
  owns, and its output is copied back. Lending the caller's slices to
  threads that outlive the call would need `unsafe` (ADR-0128). So the
  elements are `Copy`, and neither they nor the function may borrow: what
  every element reads, such as the collision world, goes into the function
  behind an `Arc`. Every clone of the function is dropped before the call
  returns, so the caller can then change that data again
  (`Arc::get_mut`). A loop that needs a buffer of its own keeps it in a
  `thread_local!`, as the benchmark does: one in the function would be a
  new one for each chunk.
- **Bounded channels.** Each worker has a queue
  (`std::sync::mpsc::sync_channel`) with room for the chunk it runs and
  one that waits, and hands its chunks back through one channel they all
  share. The chunks and their buffers are kept for the next loop of the
  same types, so a warm loop allocates nothing on any thread. The pool is
  warm once a loop of those types and that length has run, and each worker
  has waited for work once, as the standard library allocates a thread's
  waker at its first wait.
- **The caller works too.** The calling thread runs chunks while the
  workers do, straight from the input into the output, with no copy, and
  the last chunk is always its own. A pool of 0 workers starts no thread:
  the single-threaded case. A pool has 63 workers at most, as more could
  never all have a chunk. If the system refuses a thread, the pool warns
  in the log and goes on with those it has.
- **One loop at a time.** A loop that starts while the workers share
  another, on another thread or inside the other's function, runs on the
  thread that called it, with the same result, so loops inside loops
  cannot deadlock.
- **Panics and shutdown.** A panic in the function is caught on the
  thread it happens on. The chunks already handed out finish, no more are,
  and the caller panics with the job's name and the message of the first
  element, in the input's order, that panicked, the same with any number
  of workers. The panic hook runs on the thread of each panic, and again
  for the caller's, so a crash report has the backtrace of the worker's
  thread.
  Dropping the pool joins its workers.
- **Profiling.** The pool records no scope of its own: the system's covers
  the loop. `profile_scope!` in the function, a background job or shared
  work records on the thread it runs on. `profile::take_frame` gathers a
  worker's records for the thread that started its pool, and for no other
  (M16.8). `ScopeRecord::thread` is 0 for that thread's own, 1 for the first
  worker's and so on. A worker keeps its records behind a lock that only it
  and that thread take. It has room for 1,024 from the start, so a warm frame
  in which no worker records more allocates nothing, whichever worker runs
  what. They can still be taken after the pool is dropped, until the thread
  starts another.
- **What it costs.** On an i7-11800H (8 cores, 16 threads; Linux), the
  5,000 moves of `collision_slide_5k` take 1.1 ms on one thread, the same
  as without the pool, and 0.25 ms with 15 workers (`jobs_map_5k`,
  December 22, 2026). Copying their data takes about 2 µs, measured on one
  thread, far from the quarter of the loop's time at which ADR-0128 asks
  to look again. Waking the workers takes tens of microseconds, so a loop
  shorter than about 50 µs is faster on one thread.

### Background jobs

Built in M16.3. The pool's workers also run whole jobs while the threads
that started them go on. The facade's `Jobs` builds on this, and adds the
tick each result lands on (`ecs.md`, "Background jobs").

```rust
impl JobPool {
    /// What starts jobs on this pool's workers: cheap to clone, and good on any thread.
    pub fn background(&self) -> Background;
}

impl Background {
    pub fn spawn<T, F>(&self, name: &'static str, function: F) -> BackgroundJob<T>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static;
    /// Invites up to `most` workers to share in `work`, called once for each (M16.7).
    pub fn invite(&self, work: &Arc<dyn Fn() + Send + Sync>, most: usize) -> usize;
}

impl<T> BackgroundJob<T> {
    /// The result, once there is one.
    pub fn wait(self) -> T;
}
```

- **In order.** Free workers begin the jobs in the order they were started.
- **`wait` never waits for a job that no worker has begun.** The calling
  thread takes that job and runs it there. So a pool of no workers runs
  each job as it is waited for, and jobs that wait for other jobs cannot
  deadlock.
- **Loops go on without a busy worker.** A worker that runs a job is left
  out of the loops `map_chunks` splits, whose results are the same without
  it. So a loop doesn't wait for the jobs started before it. It may wait for
  one that another thread starts while it runs, if that job takes a worker
  that still has a chunk to run.
- **Giving up.** Dropping a `BackgroundJob` takes its job off the queue if
  no worker has begun it, and otherwise lets it run and drops its result.
  Dropping the pool waits for the jobs begun; the rest run when they are
  waited for.
- **Panics.** A job's panic is caught on the thread that runs it, and
  `wait` panics with the job's name and the message.
- **Allocations.** Starting a job allocates. Running it and waiting for it
  don't, but for what the function does.
- **Invitations** (M16.7). `invite` asks workers to share in work of the
  caller's own, where threads take one piece at a time from a list, as
  the parallel schedule takes systems (`ecs.md`, "The parallel schedule").
  It returns at once, and the caller takes pieces too, so it never waits for
  a worker that hasn't woken: it waits only for pieces that others have
  begun. `map_chunks` deals every chunk out first, so its caller does wait.
  A worker may come when nothing is left, so the work must then return at
  once. If too few workers are free, the other invitations wait for the first
  to end what they do: a worker that has just finished its share counts as
  busy for a moment more, and would otherwise miss the next. At most one for
  each worker waits for the same work. A worker that shares in work is left
  out of loops until it is done. The list of what waits has room from the
  start for two invitations a worker. The parallel schedule needs no more:
  the systems of an app's ticks and those of its frames are two kinds of
  work, and each may invite every worker. So inviting for them allocates
  nothing, even while every worker is late. The list grows if more waits, as
  when background jobs wait too. A panic in the work is logged and leaves the
  worker running.

## The log's threads

Built on December 28, 2026, for ADR-0140 (threads write the log while a game
runs, so that no log call waits for a disk). By default, a log call writes
its own record to stderr and to the file. That takes about a microsecond,
but it can take seconds where another program keeps the disk busy. A program
that must not wait starts a `Writer`, as the facade does while `App::run`
runs.

```rust
/// Threads that write the log while this lives.
pub struct Writer(/* private */);

impl Writer {
    pub fn start() -> io::Result<Self>;   // or shares the threads of a writer that lives
}

impl Drop for Writer { /* the last one waits for the threads, 30 s at most */ }

/// Waits until the records logged before this call are written, and returns whether they are.
pub fn flush(limit: Duration) -> bool;
```

- **Two threads.** `nadir-log` writes the file and `nadir-log-err` stderr,
  so that neither holds up the other. A stderr that is a terminal gets no
  thread: it is no disk, and its lines stay in order with what else the
  program prints.
- **A queue for each** (`log/queue.rs`). A log call formats its record and
  adds it to the ring buffer, as it does without a `Writer`, then copies it
  behind the records that wait. The thread takes all that wait by swapping
  the queue's buffer for an empty one, and writes them with the queue's lock
  released, so a slow write holds up no log call. Once both buffers have
  grown to what a burst needs, logging allocates nothing.
- **At most 1 MiB waits**, about 10,000 lines. A record that finds no room
  is left out and counted, and so is each one after it until the thread has
  taken those that wait. The thread then writes one line in their place, such
  as `WARN  nadir_core::log: 12 records are missing here: records came faster
  than they could be written`. The ring buffer misses none.
- **In order.** `open_file` and `close_file` first wait for the records
  logged before them, so that each is in the file that was open when it was
  logged. As the last `Writer` goes, it holds the logger's lock until the
  threads are done, so a log call made meanwhile waits, and the record it
  then writes itself comes after theirs. A thread that is not done after 30 s
  stays at work and gets the later records too.
- **Locks.** The queues and the open file each have a lock of their own, and
  whoever takes one of them and the logger's takes the logger's first. The
  threads never take the logger's lock. Nor does `flush`: a panic can come
  while its thread holds that lock, and the panic hook flushes.
- **What can be lost.** What the threads have not written when the process
  ends, as when a game is killed. So a program calls `flush` before
  `std::process::exit` and in its panic hook. The facade does the second, and
  flushes after a crash dump too.
- **What it costs.** On an i7-11800H (Linux, NVMe SSD; December 28, 2026), a
  log call takes 0.7 µs in the median, against 1.2 µs without a `Writer`.
  While another program kept the disk busy for 28 s, the longest call took
  0.22 ms, against 8.6 s.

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
- `JobPool::map_chunks` gives the same output, bit for bit, with any
  number of workers, and the same panic, for a function whose value
  depends on its element alone. A warm call allocates nothing on any
  thread.
- A background job runs once at most, and `BackgroundJob::wait` returns
  whatever the number of workers.
- While a `log::Writer` lives, no log call waits for a write. What the
  threads write is every record whole and in the order they were logged, but
  for those that found no room, whose number stands in their place.

## Tests

- Property tests:
  - `Mat3` inverse round-trips
  - `Rect` intersection is symmetric
  - sRGB↔linear round-trips within 1 unit
- `GenArena` stress test: random insert/remove sequences against a reference
  model.
- Logger rotation, using a temporary directory under `target/`.
- The log's threads (`log.rs`, `log/queue.rs` and `tests/log.rs`): log calls
  that return while the writes of the file and of stderr are stuck; the
  records of four threads, whole and in order; the queue's limit, and the
  line that counts what it left out; the same rotation as when the calls
  write; files opened and closed while a `Writer` lives; a last `Writer`
  whose thread is stuck; `flush`'s limit, and that it returns while the
  logger is locked; and a child process that logs on although nobody reads
  its stderr. The facade's tests (`crates/engine/src/log_file.rs`,
  `crash.rs`) add a log file that takes nothing, that the file and stderr
  are whole after a normal end and after a panic, and that a panic on a
  thread that holds stderr's lock still writes its crash report.
- `sin_cos` (`math/trig.rs`): within one unit in the last place of the
  platform's `f64` sine and cosine, rounded, over 3.4 million angles up to
  100,000 radians and around every multiple of π/4 to ±500π; on the unit
  circle for angles up to the largest `f32`; and the exact bits of 16
  angles, which CI checks on Linux, Windows and macOS.
- `civil` against known timestamps, including leap years and the 2038
  boundary.
- `jobs` (`jobs/tests.rs`): the bits of a loop's output against a plain
  loop's, for 0, 1, 2 and 7 workers and lengths around each change of the
  chunks', and for 200 random loops; where each chunk starts; that the
  workers and the caller run chunks at the same time, by having them wait
  for each other; panics, in the function and in its clones, the pool used
  again after each; loops inside loops, and from several threads; and that
  a drop waits for the workers.
- Background jobs (`jobs/background/tests.rs`): their order, on a worker
  and on the thread that waits; a job given up before it begins and while
  it runs; loops beside a job that holds a worker; jobs that wait for jobs;
  panics; and a pool dropped with jobs left. Invitations: the work is
  called once for each, only free workers are asked, a loop leaves out those that
  came, a panic leaves its worker to the next job, and the list has room as
  two works each invite every worker while none is free.
- The pool's allocations, with the `dev` allocation counter, in the
  facade's tests (`crates/engine/tests/jobs.rs`), as nadir-core may not
  depend on nadir-platform: none on any thread in 1,000 rounds of two
  loops, with 0, 1, 3 and 7 workers.
- Benchmark: `jobs_map_5k` and `jobs_map_5k_alone` in `nadir-bench`
  (`cargo xtask bench jobs`): the moves of `collision_slide_5k` through a
  pool, with a worker for each core but one, and with none.
