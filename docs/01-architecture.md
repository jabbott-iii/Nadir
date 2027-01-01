# 01 — Architecture

## Principles

1. **Layered crates, one-way dependencies.** Lower layers never know about
   higher ones. `cargo xtask layers` enforces the matrix below.
2. **Subsystems are ECS-agnostic libraries.**
   - `render`, `audio`, `input`, `collision` and `assets` expose plain Rust
     APIs and know nothing about entities.
   - The `nadir` facade crate owns the components and the glue systems that
     connect them to the ECS.
   - This keeps each subsystem testable in isolation and swappable.
3. **The OS is quarantined.** OS declarations live in `sys`. OS behavior
   lives in `platform` (and the GPU backends in `gfx`). Nothing else touches
   an OS API, contains `unsafe`, or has a `target_os` cfg.
4. **Data-oriented hot paths.** Contiguous arrays, generational indices, sort
   keys, reused buffers, no per-frame allocation.
5. **The engine owns the loop, and it's a plain loop.** Because we only ship
   on desktops, the main loop polls the OS for events. There's no inverted
   control flow and no async runtime (ADR-0001).

## Layers

A crate may only depend on crates in lower layers, and only on the specific
crates its row in the dependency matrix allows.

| Layer | Crates |
| :- | :- |
| 6 — applications | `games/sandbox`, `tools/cook`, `tools/studio`, `xtask`, `bench` |
| 5 — facade | `nadir` (App, main loop, components, ECS glue systems) |
| 4 — tooling inside the engine | `debug`, `ui` (the game UI toolkit, ADR-0127) |
| 3 — composed subsystems | `render`, `audio`, `scene` |
| 2 — base subsystems | `gfx`, `ecs`, `assets`, `input`, `collision`, `stats` |
| 1 — OS behavior and formats | `platform`, `codec` |
| 0 — foundations | `core`, `sys` |

`diagrams/c4-architecture.md` draws these layers and each crate's
dependencies, `diagrams/game-loop-sequence.md` follows the main loop
through the code, and `diagrams/class-diagram.md` shows the main types.

## Dependency matrix

A crate may depend on the workspace crates listed in its row and nothing else,
but for the first-party crates from outside the workspace that its row also
names (ADR-0084: crates that only the user's accounts own and publish). The
first will be Lunite's, in `nadir-script` alone (ADR-0079 and ADR-0082: the
user's own language, derived from Lua 5.5, and its interpreter in Rust).
No crate may depend on a third-party crate unless the dependency policy
approves it.

| Crate | Allowed workspace dependencies |
| :- | :- |
| `nadir-core` | — |
| `nadir-sys` | — |
| `nadir-platform` | `core`, `sys` |
| `nadir-gfx` | `core`, `sys`, `platform` |
| `nadir-codec` | `core` |
| `nadir-ecs` | `core` |
| `nadir-input` | `core`, `platform` |
| `nadir-assets` | `core`, `codec` |
| `nadir-render` | `core`, `gfx`, `assets`, `codec` |
| `nadir-audio` | `core`, `platform`, `assets`, `codec` |
| `nadir-collision` | `core` |
| `nadir-stats` (ADR-0137: stats and modifiers; core for its tests alone) | `core` |
| `nadir-scene` | `core`, `ecs`, `assets`, `codec` |
| `nadir-debug` | `core`, `codec`, `ecs`, `scene`, `render`, `input` |
| `nadir-ui` (ADR-0127: the game UI toolkit; platform for its tests alone) | `core`, `platform`, `input`, `render` |
| `nadir_engine` (facade, `nadir` in code; ADR-0036, ADR-0039) | all crates above |
| `nadir-cook` | `core`, `codec`, `assets`, `scene` |
| `nadir-studio` (ADR-0108: it draws nadir-debug's UI without `dev`) | `nadir_engine`, `debug`, `codec`, `core` |
| `xtask` | `core`, `codec` |
| `nadir-bench` | any workspace crate |
| `sandbox` | `nadir_engine`, `nadir-debug` (behind `dev` feature) |
| `fleet` (ADR-0104, ADR-0120: the second game, not published) | `nadir_engine`, `nadir-debug` (behind `dev` feature) |

## Workspace layout

```
.
├── Cargo.toml                # [workspace], [workspace.package], [workspace.dependencies], [workspace.lints], profiles
├── rust-toolchain.toml       # pinned stable toolchain + rustfmt, clippy
├── clippy.toml               # allow-unwrap-in-tests = true, allow-expect-in-tests = true
├── .cargo/config.toml        # aliases: xtask, dev; static C runtime on Windows MSVC (ADR-0036)
├── crates/{core,sys,platform,gfx,codec,ecs,input,render,audio,assets,collision,stats,scene,debug,ui,engine}/
├── tools/cook/
├── tools/studio/             # the studio (M12), its fonts and their cooked sources
├── xtask/
├── bench/
├── games/sandbox/
├── games/fleet/              # the second game (ADR-0104), its assets in games/fleet/assets/ (ADR-0120)
├── assets/                   # source assets for the sandbox
├── tests/golden/             # golden-image references (.qoi)
├── fuzz/corpus/              # seed inputs per parser
├── diagrams/                 # C4, game-loop sequence and class diagrams (Mermaid)
└── docs/
```

`.cargo/config.toml`:

```toml
[alias]
xtask = "run --profile xtask --package xtask --"
dev   = "run --package sandbox --features dev --"

# Windows: every executable links the C runtime in (ADR-0036).
[target.'cfg(all(target_os = "windows", target_env = "msvc"))']
rustflags = ["-C", "target-feature=+crt-static"]
```

Workspace lints (`Cargo.toml`); every member uses `[lints] workspace = true`:

```toml
[workspace.lints.rust]
unsafe_code = "deny"              # sys, platform, gfx override with #![allow(unsafe_code)]
unsafe_op_in_unsafe_fn = "deny"
missing_docs = "warn"
unreachable_pub = "warn"

[workspace.lints.clippy]
undocumented_unsafe_blocks = "deny"
multiple_unsafe_ops_per_block = "deny"
unwrap_used = "deny"
print_stdout = "deny"
print_stderr = "deny"
dbg_macro = "deny"
todo = "deny"
```

`unsafe_code` is `deny` rather than `forbid` on purpose. `forbid` cannot be
overridden by an inner attribute, and the three FFI crates need
`#![allow(unsafe_code)]` at their crate root. `cargo xtask unsafe-audit`
checks that the allow attribute appears nowhere else.

## The main loop

There is one main thread. It owns the window, the GL context (or Metal
layer), the ECS world and rendering.

```rust
// App::run (crates/engine/src/app.rs), with App::update inlined and
// condensed: error handling, the modal frames and the `dev` allocation
// counter are left out.
pub fn run(mut app: App) -> Result<(), Error> {
    crash::install(&app.config);                            // the panic hook: a report for each panic
    let _log = log_file::start(&app.config.studio, &app.config.game); // nadir.log, the last three kept, and the
                                                            // threads that write the log, done last (ADR-0140)
    let disk = DiskThread::start(lock);                     // the thread that writes the saves and the settings, in turn
                                                            // with the game's other runs, by the lock of saves.lock; as
                                                            // the run ends, waited for once the window closed (ADR-0141)
    app.world.resource_mut::<Saves>().write_on(disk.disk());
    crash::tell_of_unseen(&app.config.title);               // the reports since the last launch
    let mut settings = SettingsFile::load(path, disk.disk(), &mut app.config, &app.world, bindings); // settings.jsonc (ADR-0077)
    let mut platform = Platform::new(&app.config.window())?;
    let mut gfx = Device::new(platform.gpu_surface())?;     // keeps no borrow (ADR-0016)
    let render = RenderConfig { virtual_resolution: app.config.virtual_resolution };
    let mut renderer = Renderer::new(&mut gfx, &render)?;
    let mixer = MixerOutput(app.mixer.take());              // the mixer App::new made
    let stream = open_audio(&AudioOutputConfig::default(),  // the audio thread; on Err a warning,
                            Box::new(mixer));               // and the game runs silent (ADR-0051)
    let mut limiter = FrameLimiter::new(app.config.frame_rate_limit, Instant::now());
    let mut stopwatch = Stopwatch::start();
    let mut events = Vec::with_capacity(256);

    loop {
        platform.pump_events(&mut events);                   // non-blocking
        platform.poll_gamepads(&mut events);                 // the pads' (ADR-0065), after the window's (ADR-0073)
        if events.contains(&Event::CloseRequested) { break; }
        gamepads.handle(&events, |id| platform.gamepad_state(id).map(|pad| pad.family())); // the Gamepads resource: each new pad's family, for prompts (ADR-0074)

        // App::update(elapsed, events): everything a frame does but draw.
        for event in &events { input.handle(event); }        // the Input resource: edges accumulate here
        states.start_frame(&mut app.world);                  // a transition queued, the game's own mode, and what their systems ask for (ADR-0143); the loading's step (ADR-0067)
        let forward = fast_forward::start_frame(&app.world); // the time this frame gives a fast-forward, if one runs (ADR-0142)
        held_sound::follow(&app.world);                      // the effects and the ambience held, while the world stands still (ADR-0142)
        let speed = speed::of(&app.world);                   // the game's SimSpeed in play, 1 in its menus (ADR-0139)
        let (frame, lag) = speed::begin_frame(&mut app.clock, // clamps hitches, scales by the speed, 32 ticks at most; the clock
                                              stopwatch.lap(), speed); // is not told the time while Loading or in a fast-forward
        while !loading && let Some(tick) = app.clock.consume_tick() { // in a fast-forward: clock.step(), until `forward` is spent
            latch(&mut input, &app.world);                   // edges -> this tick's actions; or a replay's (ADR-0025), or none in a fast-forward
            app.schedule.run_fixed(&mut app.world, &tick);   // snapshot first; then its commands (ecs.md)
            states.settle(&mut app.world);                   // what the tick asked for: a save or load, the transition, the mode; then what their systems ask for
            if speed::of(&app.world) == 0.0 { app.clock.cap_ticks(0); } // a tick that stops the game is the last
        }
        draw.clear();                                        // the RenderFrame resource
        draw.time = simulated_time(&app.clock);              // ticks + alpha, less the time paused: animated tiles (ADR-0023)
        app.schedule.run_frame(&mut app.world, &frame);      // frame.dt, frame.alpha; Extract sends the sound, fills `draw`
        states.end_frame(&mut app.world);                    // what the frame stages asked for, in the same order
        app.follow_volumes(50);                              // a bus the Volumes resource changed, over 50 ms (ADR-0077)

        gfx.begin_frame(platform.gpu_surface())?;
        renderer.render(&mut gfx, &assets, &tiles, &draw,    // the AssetServer and TileLayers resources
                        Output { target: PassTarget::Surface, size: platform.window_size() })?;
        gfx.end_frame(platform.gpu_surface())?;              // present: the GL swap
        if assets.has_pending() {                            // GPU uploads on the main thread, within a budget
            assets.finish_completed_loads(&mut FinalizeCtx::new().with(&mut gfx));
        }
        if app.world.resource::<Quit>().requested() { break; }  // a main menu's Quit (ADR-0076)
        apply_display(&mut platform, &mut display, asked);   // DisplaySettings changed: fullscreen, vsync (ADR-0076)
        settings.save_if_changed(&app.world, bindings);      // settings.jsonc, handed to `disk` after a frame that changed one (ADR-0077)
        events.clear();

        if let Some(due) = limiter.end_of_frame(Instant::now()) {
            precise_sleep(due);                              // the frame limiter: "Pacing", below
        }
    }
    drop(stream);                                           // the sound stops, 2 s at most, before an error shows
    Ok(())
}
```

As built (ADR-0022), `App::update(elapsed, events)` is everything from
feeding the events to the frame stages, and `App::run` calls it once a
frame before drawing. If `Device::new` fails, `App::run` logs it and runs
the loop without drawing; any other error ends the loop, and is shown to
the player (`nadir_platform::show_error_dialog`) before `run` returns it.
The snapshot and the extract are the engine's own systems,
`nadir::snapshot` and `nadir::extract_sprites` (see "Stages").
`App::offscreen(size)` runs the same frames with no window: each
`Offscreen::frame` updates, draws into a render target on an offscreen
context, makes the loaded assets, and returns the pixels. The sandbox's
`--capture` records the demo page's scenes with it (ADR-0029).

Sound (M6.8, ADR-0051): `App::new` makes the mixer and the `Audio`
resource, and `App::run` hands the mixer to the audio output once the
window and the device are open. Each frame, the engine's `nadir::sound`,
in `Extract`, sends the listener, the emitters and the music areas to the
mixer and calls `Audio::update`. Only `App::run` opens the output:
`App::update`'s first call drops a mixer the app still holds, so tests,
headless runs and `App::offscreen` are silent. Before a frame's ticks, the
engine holds the buses that the resource `PausedBuses` names, the effects'
and the ambience's unless the game says otherwise, if the world stands still
or a fast-forward runs (M18.2, ADR-0142; `docs/subsystems/audio.md`,
"Pausing with the game").

Demo builds (M12.8): with the facade's `diagnostics` feature, `App::update`
also runs the engine's checks after each tick and each frame, and
`App::run` connects them to the studio over the game's standard input and
output ("Demo builds: the `diagnostics` feature", below).

Rules:

- **Fixed tick: 60 Hz.**
  - Gameplay, AI, movement and collision run only in fixed stages, with
    `dt = 1/60`.
  - Animation playback, the camera, UI and cosmetic effects run in frame
    stages.
- **Hitch clamp:** a frame longer than 250 ms of real time is clamped. The
  game slows down briefly instead of running dozens of catch-up ticks (the
  "spiral of death").
- **The clock is exact and does not read the time.** `FixedClock` is told how
  long each frame took, and at what speed, so the same frame lengths and
  speeds give the same ticks on every machine. It accumulates in nanoseconds
  times the tick rate, which makes a tick a whole number of units: at real
  time, the rate does not drift.
- **Interpolation:** `PrevTransform` is copied before each tick. Extract lerps
  `prev → current` by `alpha`. The engine gives a `PrevTransform` to every
  entity with a `Sprite` and to the root of every drawn child; to teleport,
  write both (ADR-0022).
- **Pacing:**
  - Use vsync (swap interval 1) when available.
  - Keep a limiter as well, which sleeps to about 1 ms before the deadline
    and then spins. A driver can accept an interval of 1 and not wait for
    the display: llvmpipe, and XWayland (see `GlContext::set_swap_interval`).
  - The limiter keeps a schedule: each frame is due one interval after the
    last was due. A frame that overruns starts the schedule again from where
    it ended, so no frames hurry to make up for it.
  - On Windows the sleep uses a high-resolution waitable timer; see
    `docs/03-platforms.md`.
- **Minimized windows** are paced like any other window. Some drivers stop
  blocking on swap when the window is hidden; with `Config::frame_rate_limit`
  set (60 by default), the limiter still holds the rate, and with no limit a
  hidden window runs unpaced. The loop does not ask whether the window is
  minimized, because `Platform` cannot tell yet.
- **Window modal loops** (Windows title-bar drag/resize, macOS live resize)
  are handled in `platform`, which calls back into the loop
  (`Platform::set_modal_frame_callback`), so the ticks and frame stages keep
  running. Those frames are unpaced. `ModalFrame` carries the window's
  GPU surface (ADR-0092), on which the facade draws each of them; on
  macOS it is a stand-in, which draws nothing until M2.7. See
  `docs/03-platforms.md`.
- **Game speed** (M18.1, ADR-0139; `docs/space-fleet-games.md`, G3): the
  resource `SimSpeed` is how fast the game runs, as a factor of real time: 1
  at the start.
  - `FixedClock::begin_frame_at` scales each frame's length by it, after the
    hitch clamp, so 2 runs twice the ticks and 0 runs none. A tick stays
    1/60 s, so a replay, which records input per tick, matches at any speed.
  - It scales play alone: the ticks of the `Boot` and `InGame` states. The
    menus, `MainMenu` and `Paused`, tick in real time, and `Frame::dt` stays
    the frame's real length. So a pause menu works, and a camera scrolls,
    while the game stands still.
  - A frame runs at most 32 ticks (`MAX_TICKS_PER_FRAME`), and the ticks
    over that never run. `SimLag` is the game's time that the last frame left
    out, over the cap or cut off by the hitch clamp, so that a game can tell
    the player when the machine can't keep up.
  - A new speed holds from the next frame, but a tick that sets it to 0 is
    the last to run. From then on no tick runs that could set it again, so a
    frame system has to, from the `UiEvents` resource. What ticks do waits
    for the next one: the actions, the player commands, the `SaveEvent` of a
    save, and the colliders of what is spawned.
  - In development builds, the time controls (F5–F7) are a layer over it: F7
    multiplies it, F5 stops the game at any speed, and F6 steps one tick at
    any speed. They never change it. They scale every state's ticks and
    `Frame::dt` too, as they change the time that the clock is given, so
    F7's scale comes before the hitch clamp.
  - The component `TimeScale` scales one entity's time in `nadir::movement`
    and `nadir::animate`, for effects that slow one ship. Saves keep it, and
    prefabs can give it. Steering, timers, stats that expire, particles and
    trails go on in the game's time, and sound in real time.
- **Fast-forward** (M18.2, ADR-0142; `docs/space-fleet-games.md`, G3): the
  resource `FastForward` runs many ticks as fast as the machine can, for a
  campaign that lives through its first months before the player takes over.
  A game starts one with `FastForward::start(ticks, budget_per_frame)`, and a
  test or a tool with `App::fast_forward`.
  - Each frame takes ticks from `FixedClock::step`, in place of those that are
    due, until its budget of real time is spent. That is checked after each
    tick, and one runs at least. Then the frame stages run once and the frame
    is drawn, so a loading screen can say how far it is (`progress`) and let
    the player skip the rest (`stop`).
  - The clock is not told the time meanwhile, so no tick is owed at the end.
  - It runs in the state the game plays in as it begins, `InGame` or `Boot`.
    In a menu, during a loading and at a speed of 0, it waits to begin. It
    ends with its last tick, or before it where the game leaves that state,
    goes to another of its own modes (M18.3), stops at a speed of 0, or loads a
    save, and `ticks_run` says how many ran.
  - The actions its ticks read hold nothing that the player does: they latch
    an `Input` in which nothing is down, and what came meanwhile is dropped,
    so that the first live tick does not read it either. A replay feeds them
    as it feeds any. So N ticks fast-forwarded leave the world as N played
    live with nothing pressed, whatever the budget, and the test of
    determinism compares the hashes.
  - What reaches any tick by another way reaches these. A player command that
    a frame system sends (`PlayerCommands`) is the next tick's, so a loading
    screen sends none. And the live input itself can still be read: the
    pointer's place and the device used last, from the resource `Input`, and
    the frame's events, from `UiEvents`. No replay holds those, so no tick may
    go by them, in a fast-forward or out of one.
  - How many ticks a frame runs depends on the time they take, and so on the
    machine. A tick must decide nothing by how far it is, which is in no save,
    replay or hash.
  - F5 holds it, and F6 runs one of its ticks. `SimSpeed` and F7 do not change
    its pace.

## Stages

```rust
pub enum FixedStage { Input, Gameplay, Movement, PostMovement, Cleanup }
pub enum FrameStage { Animate, Camera, Ui, Extract }
```

- Systems run in stage order, then insertion order within a stage. The main
  loop logs the order at debug level when it starts (`Schedule::describe`),
  and the debug console's `schedule` command prints it (M7.11).
- `App::new` adds the engine's systems first in their stages (ADR-0022), so a
  game's systems in the same stage run after them:

  | Stage | Engine system | Does |
  | :- | :- | :- |
  | tick `Input` | `nadir::snapshot` | copies `Transform` into `PrevTransform` |
  | tick `Input` | `nadir::groups` | rebuilds `Collisions` with the groups of entities that run, if the game has stopped or started one since the last rebuild, and warns if two that run have a tile grid each (M18.4, ADR-0144) |
  | tick `Input` | `nadir::saves` | sends a `SaveEvent` for each load that `Saves` made between ticks, and each save whose file was written, since the last tick (M9.7, ADR-0078, ADR-0141) |
  | tick `Input` | `nadir::jobs` | lands the background jobs of `Jobs` due this tick, waiting for those not finished, and gives `Navigation` the paths among them (M16.3, ADR-0128) |
  | tick `Input` | `nadir::trails` | keeps where the last tick left each entity with a `Trail` in its ring of places (M14.5, ADR-0125) |
  | tick `Gameplay` | `nadir::timers` | sends a `TimerFired` for each timer of the `Timers` that is due, by due tick, then by the order they were scheduled (M14.1, ADR-0121) |
  | tick `Gameplay` | `nadir::stat_expiry` | removes from each `Stats` the modifiers whose timer fired this tick, in a game with stats (`App::add_stats`, M17.5, ADR-0137) |
  | tick `Movement` | `nadir::steering` | writes into each `Steering` entity's `Velocity` the velocity its AI wants, turned aside from its neighbors in last tick's `Collisions` and from the `Dangers` (M14.6, ADR-0126) |
  | tick `Movement` | `nadir::movement` | rebuilds `Collisions`, moves each `Velocity`, at its entity's `TimeScale` (M18.1), sliding `Collider`s |
  | tick `PostMovement` | `nadir::parent_offsets` | puts each `Parent`'s child at its root plus the offsets |
  | tick `PostMovement` | `nadir::triggers` | sends `TriggerEnter` and `TriggerExit` |
  | tick `PostMovement` | `nadir::navigation` | forgets despawned entities' paths, then searches the `Navigation` requests on the grid, within its budget (M9.5, ADR-0069), or starts a background job for each (M16.3) |
  | frame `Animate` | `nadir::animate` | advances each `Animator` by the clock's step, times its entity's `TimeScale` (M18.1), writes its frame into its `Sprite`, sends `AnimationFinished`, mirrors each Sprite that faces left and unmirrors the rest with a `Facing` (ADR-0024) |
  | frame `Extract` | `nadir::sound` | puts the listener at the first `AudioListener` or the camera, plays each `AudioEmitter` at its entity between the last two ticks, sends the track of the `MusicArea` the listener is in, then calls `Audio::update` (ADR-0051) |
  | frame `Extract` | `nadir::extract_sprites` | draws each `Sprite` between the last two ticks, but those that the camera's view, and the frame's world views, miss, which it culls (M13.6, ADR-0119; M15.5, ADR-0132) |
  | frame `Extract` | `nadir::extract_level` | draws the `CurrentLevel`'s tile layers, its background the clear color; since M18.4, those of each group that is drawn, the first one's background the clear color |
  | frame `Extract` | `nadir::extract_trails` | draws each `Trail` as a strip from where its entity is drawn, but those whose box the camera's view and the frame's world views miss (M14.5, ADR-0125) |

  `nadir::jobs`, `nadir::trails`, `nadir::timers`, `nadir::stat_expiry`,
  `nadir::steering`, `nadir::movement`, `nadir::parent_offsets`, `nadir::triggers` and
  `nadir::navigation` do not run while the game state is `Paused`, when the timers' clock and
  the background jobs' ticks stand still too, and `nadir::extract_sprites`, `nadir::extract_level` and
  `nadir::extract_trails` not while it is `Loading`, when no tick runs
  either (M9.1, ADR-0067;
  `docs/subsystems/scene.md`, "Game states"). Those that move entities, or draw
  them, pass over the ones in a group that is stopped, or hidden ("Groups of
  entities", below).
- **Game states** change only between ticks: `App::update` makes the
  transition queued as the frame starts, after each tick, and after the
  frame stages. What the systems that it runs ask for, such as another state
  or a save, comes before the next tick too (ADR-0143). A game adds a system
  for one kind of state with
  `App::add_fixed_system_in` or `App::add_frame_system_in`, and systems
  that run as one is entered or left with `App::on_enter` and
  `App::on_exit`.
- **A game's own modes** (M18.3, ADR-0143), such as a campaign map and a
  battle, are a second state machine inside `InGame`, over an enum of the
  game's that `App::add_mode` takes. The mode changes after the state, at the
  same three places. Systems run in one mode alone by
  `App::add_fixed_system_in_mode` and `App::add_frame_system_in_mode`, or as one
  is entered or left by `App::on_enter_mode` and `App::on_exit_mode`
  (`docs/subsystems/scene.md`, "Modes").
- **Groups of entities** (M18.4, ADR-0144) keep the parts of a world apart, such
  as the campaign map and the battle. Each entity is in one. The resource
  `Groups` stops a group, hides it, or both, so the map sleeps while the battle
  runs and wakes as it was. Each group can have a level of its own beside the
  main one. A system asks `Groups` for it, and it loads between ticks, before the
  state or the mode changes (`docs/subsystems/ecs.md`, "Groups").
- Structural changes (spawn, despawn, add or remove component) are deferred
  through `Commands`. They are applied after each fixed tick and after the
  frame stages, never mid-iteration. The one exception is the engine's
  `nadir::snapshot`, first in the tick: it adds a missing `PrevTransform` at
  once, so that a system can write it in an entity's first tick (ADR-0022).
- Each event goes into two buffers (see `docs/subsystems/ecs.md`). The
  tick's is cleared as each tick starts, so a tick system sees what its own
  tick sent before it ran; the frame's holds everything sent since the last
  frame, across its ticks, and is cleared after the frame stages.

## Public API sketch (game-facing)

```rust
use nadir::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Move,
}

impl ActionSet for Action {
    const ALL: &'static [Self] = &[Action::Move];

    fn index(self) -> usize {
        self as usize
    }

    fn name(self) -> &'static str {
        "move"
    }

    fn kind(self) -> ActionKind {
        ActionKind::Axis2
    }
}

const PLAYER_SPEED: f32 = 120.0;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut actions = ActionMap::<Action>::new()?;
    actions.bind(
        Action::Move,
        0,
        Binding::KeyComposite2 { up: Key::W, down: Key::S, left: Key::A, right: Key::D },
    )?;

    let mut app = App::new(Config {
        title: "Sandbox".into(),
        virtual_resolution: UVec2::new(480, 270),
        ..Config::default()
    })
    .add_actions(actions)
    .add_fixed_system(FixedStage::Gameplay, "player_move", player_move)
    .add_frame_system(FrameStage::Camera, "camera_follow", camera_follow);

    let world = app.world_mut();
    let hero = world.resource_mut::<AssetServer>().load::<Texture>("hero.qoi");
    world
        .spawn()
        .with(Player)
        .with(Transform::at(Vec2::new(240.0, 135.0)))
        .with(Velocity::default())
        // Drawn, so the engine keeps a PrevTransform for it too.
        .with(Sprite::new(hero, Vec2::new(16.0, 16.0)));

    app.run()?;
    Ok(())
}

fn player_move(world: &World, _tick: &Tick) {
    let input = world.resource::<ActionState<Action>>();
    let players = world.read::<Player>();
    let mut velocities = world.write::<Velocity>();
    for (player, _) in players.iter() {
        if let Some(velocity) = velocities.get_mut(player) {
            velocity.0 = input.axis2(Action::Move) * PLAYER_SPEED;
        }
    }
}

fn camera_follow(world: &World, frame: &Frame) {
    let Some(player) = world.read::<Player>().entities().first().copied() else {
        return;
    };
    let Some(now) = world.read::<Transform>().get(player).map(|it| it.position) else {
        return;
    };
    // Where the last tick started: the camera moves between ticks, as the
    // sprite is drawn.
    let then = world.read::<PrevTransform>().get(player).map_or(now, |it| it.0.position);
    world.resource_mut::<RenderFrame>().camera.position = then.lerp(now, frame.alpha);
}
```

Systems are plain functions `fn(&World, &Tick)` (fixed) or
`fn(&World, &Frame)` (frame). Storages use interior mutability with runtime
borrow checks (see the ECS spec). Borrow conflicts panic with the system name
and component type, so they are caught on the first run in tests.

There are no plugins (ADR-0022): `App::new` adds the engine's systems and
resources itself, `nadir::movement` among them, which moves the player by
the `Velocity` that `player_move` sets. A game adds its actions with
`App::add_actions`, its reflected components with
`App::register_component::<T>()`, and its entities through
`App::world_mut()` during setup. Closures that capture nothing coerce to the
system type; systems keep their state in resources. The facade's README
(`crates/engine/README.md`) has a fuller game, with sprites, tiles and
collision, and the sandbox (`games/sandbox/src/main.rs`) is the engine's
own.

## Data flow per frame

```
OS events ─► platform::Event ─► input (device state, edge accumulation)
                                   │ latch per tick
                                   ▼
                     ┌─────── fixed tick ×N ────────┐
                     │ gameplay → movement/collision│◄── resources: time, RNG, events
                     │ → triggers → cleanup         │
                     └──────────────┬───────────────┘
                                    ▼
                     frame stages: animate → camera → UI
                                    ▼
             extract (ECS → RenderFrame: sprite instances, tile chunks, text, debug)
                                    ▼
             render (sort, batch, upload, passes) ─► gfx ─► GL / Metal ─► present

             extract's nadir::sound ──► command queue ──► audio thread (mixer) ─► OS device
```

## Threading model

| Thread | Owns | Talks to others via |
| :- | :- | :- |
| Main | Window, GPU context, ECS world, renderer, input | Channels to workers; a command queue to audio |
| Audio (one), `nadir-audio`: started by `nadir_platform::open_audio` (on Linux from M6.3, ADR-0047), which calls the mixer through `AudioRender`; the facade's `App::run` starts it with the game's mixer (M6.8, ADR-0051) | Mixer state, voices, streaming decoders, OS audio device | Command queue in; atomic counters/status out; logs only when the device is lost and when it opens again |
| Workers (N = clamp(cores − 2, 1, 4), the asset server's, ADR-0030) | File reads, decode (QOI, QOA, data) | `std::sync::mpsc` jobs in, results out, at most `read_ahead` files (2N unless set) held until main makes them (ADR-0103); GPU uploads happen on main |
| Hot-reload watcher, `nadir-assets-watch` (M5.15; the facade starts it under `dev` in `App::new`, M5.17, ADR-0042) | Polling of the mtimes of the loaded cooked files every 250 ms; `cargo xtask cook --watch` cooks, in its own process | Channel of changed paths to main |
| Shader watcher, `nadir-shader-watch` (M5.17; the facade's, under `dev`, from `App::run`, ADR-0043) | Polling of the mtimes of render's shader files every 250 ms | An atomic mask of the changed programs, read by main |
| Log writers, `nadir-log` and, unless stderr is a terminal, `nadir-log-err` (`nadir_core::log::Writer`'s, which the facade keeps while `App::run` runs, ADR-0140) | `nadir.log`, and the standard error | A queue each, of at most 1 MiB of lines, behind a lock that is held only to copy a line in or to take those that wait. No thread that logs waits on it: a line with no room is left out and counted. `App::run` waits for them at its end, and the panic hook after a report, for 30 s at most |
| Disk writer, `nadir-disk` (the facade's, while `App::run` runs, ADR-0141) | The writes of the saves and of `settings.jsonc`, one at a time, each forced to the disk | A queue behind a lock that is never held during a write, with at most one write waiting for each file: the settings, and the saves of at most 16 slots. How a write went comes back in a cell that is set once, which main looks at each tick. The lock of the file `saves.lock`, held from the first write until none waits, so that the runs of a game take turns. `App::run` waits for the thread once the window has closed, for as long as it takes |
| Diagnostics writer, `nadir-diagnostics-out` (M12.8; the facade's, under `diagnostics`, from `App::run`, ADR-0113) | The standard output, locked for one line at a time: each record main sends, written as a line of `nadir_codec::diagnostics` | A bounded channel of 1,024 records in, which main never waits on; `App::run` waits up to 1 s for it at the end |
| Diagnostics reader, `nadir-diagnostics-in` (M12.8, as above) | The standard input: the studio's settings, a line of at most 64 KiB at a time | A bounded channel of 64 settings out, which main drains at the start of each frame; left blocked on the input when the game ends |
| Job workers, `nadir-jobs-N`: those of the app's `nadir_core::jobs::JobPool` (M16.1, ADR-0128), a resource that `App::new` makes with as many as `Config::threads` asks for, none by default (M16.2) | Chunks of a loop: `nadir::steering`'s from 128 entities, `nadir::triggers`' from 1,000 triggers, and those a game's systems split; and background jobs, those a game starts with `Jobs` and the searches of a `Navigation` made for them (M16.3). Under the parallel schedule, which `Config::schedule` chooses, whole systems (M16.7, M16.8) | Bounded channels of chunks in and results out; the thread that calls works too, and waits for the loop's last chunks. A queue of background jobs behind a lock; the tick that a job lands on waits for it, or runs it there if no worker has begun it |

- No thread touches the GPU except main.
- No thread touches an `App`'s ECS except main, and under the parallel
  schedule the job workers.
- An `App`'s systems run one at a time, on main (ADR-0006), unless the game
  chooses the parallel schedule (`Config::schedule`, M16.8).
- A system may split a heavy loop across the job pool (M16.1), and
  `nadir::steering` and `nadir::triggers` do (M16.2; `ecs.md`, "The pool in
  the facade"). What the loop reads is copied out of the ECS world, or
  behind an `Arc`, and the result is the same, bit for bit, with any number
  of workers.
- A system may also start work that takes longer than a tick, as a
  background job (`Jobs`, M16.3; `ecs.md`, "Background jobs"). Its input is
  its own, and its result lands on a tick fixed when it starts, which waits
  for it, so the workers' speed never changes the world.
- Under the parallel schedule (M16.7, M16.8; `ecs.md`, "The parallel
  schedule"), main and the workers run a stage's systems at the same time on
  the shared world, each within the types it declares. A system that declares
  none runs alone, on main. It gives the serial schedule's world (ADR-0128).

## Feature flags

| Feature | Crates | Enables |
| :- | :- | :- |
| `dev` | `nadir`, `platform`, `sandbox` | A failed asset shows its placeholder; the allocation counter is the global allocator, read through `FrameAllocs` (and `thread_alloc_counts`, `process_alloc_counts`); hot reload: `App::run` reloads the loose files and shaders that change (M5.17, ADR-0043); the debug UI: the windows a game adds with `App::add_debug_window`, each on a key of its own, drawn over the game's UI in the engine's font, holding the game's input back while they have the pointer or a field, their places kept in `debug_ui.jsonc` (M7.6, ADR-0058); the engine's own windows, the stats overlay on F1 and the profiler on F3, with nadir-core's `profile` feature on, so that each system's scope and the engine's are recorded, and its traces written beside the log file (M7.7, ADR-0059). the inspector on F2 (M7.10, ADR-0062), the console on the backtick (M7.11, ADR-0063), and the debug drawing on F4 and the time controls on F5 to F7 (M7.12, ADR-0064), with the game's own overlays in F4, which it draws through `DebugDraw` (M13.7) |
| `diagnostics` | `nadir`, `sandbox`, `bench`; it turns on `platform`'s `dev` | Demo builds, which the studio runs (M12.8, ADR-0113): a release build that runs the engine's checks, samples metrics each second, and sends them with the log's records over standard output, reading the studio's settings from standard input ("Demo builds", below); `App::add_diagnostic` and `App::connect_diagnostics`; a failed asset shows its placeholder; the allocation counter is the global allocator, for the metrics. `cargo xtask bench` turns it on in a build of its own, which runs only the `diagnostics_*` benchmarks, so the counter slows no other |
| (none) | — | Release behavior: a failed asset shows nothing, there is no allocation counter, and no debug code is compiled in. Assets load from the cook's pack, `game.kpak`, in `Config::assets`, or from its loose files where there is no pack (M5.13, ADR-0041); with `dev`, from the loose files |

Run dev builds with `cargo dev` (the alias above), and the sandbox's demo
build with `cargo run -p sandbox --release --features diagnostics`.
Release builds never include `dev` or `diagnostics`. `cargo xtask
release-no-dev` checks this in the sandbox's dependency tree, without its
features: `nadir-debug` must not appear in it, and neither the facade's
`dev` or `diagnostics` nor nadir-platform's `dev` may be on (M12.8).

A member turns a `dev` or `diagnostics` feature on only from its
`[features]` table or a dev-dependency, never from a normal dependency
(M3.5). A build of the whole workspace unifies features, and `dev` in
`nadir-platform` replaces the global allocator. A dev-dependency reaches
only builds of test, bench or example targets, which a release build does
not make. `release-no-dev` checks the rule for the sandbox alone; nothing
checks the other members.

## Demo builds: the `diagnostics` feature

Built in M12.8 (ADR-0113: each check reports at most once a second, and a
demo build counts allocations and shows placeholders). A demo build is a
release build of the game with the facade's `diagnostics` feature, which
the studio runs as a process of its own (M12.9). It runs the engine's
checks over the world, samples metrics each second, and sends both, with
the log's records, to the studio over the process's standard output. It
reads the studio's settings from its standard input. Both directions are
lines of `nadir_codec::diagnostics` ("The diagnostics channel" in
`docs/subsystems/assets-and-codecs.md`). The code is
`crates/engine/src/diagnostics.rs` and its folder.

**The assets.** A demo build's `App::new` reads its assets from the
folder in the environment variable `NADIR_ASSETS`, when it is set and not
empty, in place of `Config::assets`, and logs that it did (M12.9,
ADR-0114). The studio sets it to the open project's `target/cooked/`, so
a game that finds its assets beside its program, as the sandbox does,
runs on the project's own cooked files. A build without `diagnostics`
never reads the variable.

**Why one record a second.** A fault found in one tick is usually found
again in the next: a `Transform` that is not a number stays so. Sending
each fault every tick would flood the channel, and the records dropped for
want of room would hide the other checks'. Keeping a record for each
entity instead would grow with the world. So each check keeps the first
fault of the second (its tick, its entity and a message) and counts the
rest, and the second's end sends one `finding` with the count. The studio
sees one entity of many, and the count says how many there were.

**When the checks run.** Only while a channel is connected. `App::run`
connects one to the standard input and output as it starts; a test or a
tool connects one with `App::connect_diagnostics(capacity)`, which returns
the studio's end: a `SyncSender<Control>` for settings and a
`Receiver<Record>`. Without a channel, as in `App::update` in tests and in
`App::offscreen`, nothing is checked or sent. The checks:

| Check | Category | Level | Runs | Finds |
| :- | :- | :- | :- | :- |
| `transform_not_finite` | runtime | error | after each tick | a `Transform` whose position or rotation is not finite |
| `velocity_not_finite` | runtime | error | after each tick | a `Velocity` that is not finite |
| `outside_level` | runtime | warn | after each tick | a `Transform` outside the current level, which spans (0, 0) to its size in pixels, edges included; since M18.4, outside the level of its entity's own group; nothing while no level is loaded there |
| `parent_dead` | hierarchy | error | after each tick | a `Parent` whose entity is not alive |
| `parent_loop` | hierarchy | error | after each tick | an entity whose chain of parents loops, which the engine leaves where it is: each entity in the loop, and each hanging from it |
| `parent_chain_too_long` | hierarchy | error | after each tick | an entity with more than 8 parents above it, which the engine leaves where it is |
| `placeholder_shown` | assets | error | after each frame | a sprite whose texture failed to load, so that its placeholder shows |
| `sprite_without_texture` | assets | error | after each frame | a sprite whose texture is neither loaded nor loading, which is not drawn |
| `clip_missing` | assets | error | after each frame | an `Animator` whose clip is not in `Clips` |
| `tick_over_budget` | timing | warn | after each tick | a tick longer than 4 ms, the budget for 5,000 entities (`docs/00-overview.md`) |
| `frame_hitch` | timing | warn | after each frame | a frame longer than one and a half frames of `Config::frame_rate_limit`, or than 20 ms, whichever is longer: 25 ms at 60 frames a second |
| `audio_underrun` | audio | warn | after each frame | the audio output's underruns since the frame before (`AudioStats::underruns`) |
| `voice_stolen` | audio | info | after each frame | sounding voices stopped for new sounds since the frame before (`AudioStats::stolen`) |
| `path_not_found` | paths | warn | after each tick | an entity whose last path request in `Navigation` found no path |

A game adds checks of its own, in the category `game`, with
`App::add_diagnostic(name, level, check)`. A check is a
`fn(&World, &mut Faults)`, run after each tick, which calls
`Faults::found(entity, format_args!(...))` for each fault it finds;
`Faults::count` says how many it found in the second so far, so that it
can stop early. A name the format refuses (`diagnostics::is_name`), or one
already taken, is logged and not added. The method exists only with the
feature, so a game adds its checks behind a `diagnostics` feature of its
own, as it adds its debug windows behind `dev`.

**What a finding costs.** A check formats its message only for the first
fault of a second, into a buffer kept from one second to the next, of
256 bytes until a longer message grows it, and cuts it to 8 KiB at a
character's boundary. So a check that finds nothing, or finds again what
it found, allocates nothing; a second
that sends a finding allocates the check's name and message for it.
`crates/engine/tests/diagnostics.rs` counts steady frames, every check at
work, allocating nothing.

**The studio's settings.** Until the studio says otherwise, every
category is on at level info, and every check is on. A `category` record
turns a category on or off and sets the least severe level it sends; a
`check` record turns one check on or off by name, and a name the game
lacks is logged; a `log` record sets the log's level, or a target's. A
check runs only while it and its category are on and its level is at
least as severe as its category's. Turning a check off drops what it
counted in the second. Settings apply at the start of the next frame.

**The log's records.** After each tick, before its checks, and after each
frame's checks, the game reads the log's ring buffer from where it last read
(`nadir_core::log::since`), and sends each new record with the ticks run
when it was written. The first read sends what the ring still holds, its
last 1,000 records. A target the format refuses, which only
`nadir_core::log::__log` can give, is sent as `unknown`, and a message over
8 KiB is cut.

**Metrics.** A second is the sum of the frames' lengths that `App::update`
is told, and a long frame carries at most half a second into the next.
Its end sends its findings, then the number of records dropped so far if
it grew, then `metrics`: the frames and ticks run; the mean and longest
frame and tick, in microseconds; the entities alive; the last frame's draw
calls (sprite batches, tile chunks and UI batches) and sprites; the
audio's voices playing; and the main thread's allocations in the second
and in its worst frame, as nadir-platform's counting allocator counts
them.

**The threads.** `App::run` starts two (see "Threading model"). The
writer takes records from a channel of 1,024 and writes each as a line to
the standard output, flushed at once. It locks the output for one line at
a time, so that what the game prints there goes out between two lines: a
lock held for the whole run would stop the game at its first `println!`.
The reader reads the studio's lines from the standard input and passes
each setting to the main thread through a channel of 64. It refuses, with
a warning each, the lines before the studio's `studio` line, a second
`studio` line, a line over 64 KiB or not UTF-8, and the lines the format
refuses; it stops at a newer version. The main thread never waits on them:
a record with no room in the channel is dropped and counted, and the count
goes out as a `dropped` record, the total so far, at the end of a later
second with room. Once the studio's end is gone, the checks stop, with a
warning. As the game ends, `App::run` sends what the second found so far
and waits up to 1 s for the writer; the reader, blocked on the standard
input, ends with the process.

**What the checks cost.** Measured on December 14, 2026, on the
development machine (Linux, x86_64, 16 threads), in release mode and in
the same run: `diagnostics_tick_5k`, a tick of 5,000 colliding entities
with every check at work, took 2.38 ms, and `facade_tick_5k` 2.37 ms;
`diagnostics_frame_10k`, a frame of 10,000 animated sprites, 384 µs, and
`facade_frame_10k` 352 µs, about 3 ns a sprite. Two later runs, on the
machine busier, gave the ticks 2.84 and 2.55 ms against 2.75 and 3.07 ms,
and the frames 406 µs twice against 406 and 369 µs: the tick's checks cost
less than its noise from one run to the next. `cargo xtask bench` now runs
the `facade_*` benchmarks in a build without the counting allocator and
the `diagnostics_*` ones in a build with it (`docs/04-quality.md`); its
first full run gave the ticks 2.3 ms against 2.5 ms and the frames 370 µs
against 391 µs. The min-spec machine is not named yet (M11.6).

## Configuration and user data

- Settings live in `settings.jsonc` in the user config directory (paths
  per OS are in `docs/03-platforms.md`; roadmap task M9.3, ADR-0077):
  fullscreen and vsync, the volume of each bus, the UI scale and the
  language, the pads' deadzones, the input bindings by action name, and
  the log's levels.
  - **Where they live while the game runs:** in the engine's resources,
    which a game's settings menu changes: `DisplaySettings`, which
    `App::run` applies to the window; `Volumes`, which the buses follow
    after each frame, over 50 ms; `UiSettings`, the UI scale and the
    language; the deadzones on `Input`; and the bindings in the game's
    `ActionMap`.
  - **Read as the game starts:** `App::run` reads the file before the
    window opens, and applies it. Only `App::run` reads or writes it, so
    tests, headless runs, and recordings never see a player's settings.
  - **Written as they change:** after each frame that changed one of those
    resources, `App::run` has the whole file written again, through a
    temporary file renamed over it, so that a crash leaves the old file or
    the new. A thread writes it, so that no frame waits for the disk
    (ADR-0141). A frame that changed nothing costs a comparison and no
    allocation.
- The file is versioned (version 1). A setting that is missing, of the
  wrong type, or out of its range falls back to its default alone, with a
  logged warning, never a crash. Members the engine does not know, and the
  bindings of actions the game does not have, are kept as they were when
  the file is written; comments are not.
  - A file that cannot be read, or anything there that is not a regular
    file, such as a folder or a FIFO, refused before it is opened
    (M11.8), is the defaults, and is kept as
    `settings.jsonc.bad` the next time the settings are written, so that a
    hand edit gone wrong is not lost.
  - A file of a newer version, which a newer game wrote, is the defaults
    and is never written over: settings changed in that run last for the
    run.
  - nadir-codec's `settings` module reads and writes the text, and
    `cargo xtask fuzz-smoke --target settings` fuzzes it
    (`docs/subsystems/assets-and-codecs.md`, "Settings file reader and
    writer").
- Development builds (`dev`) keep the debug UI's windows' places in
  `debug_ui.jsonc` beside it, which only `App::run` reads and writes
  (M7.6, ADR-0058).
- Saves live in the user data directory: binary format, versioned, written
  atomically (see `docs/subsystems/scene.md`), by the same thread as the
  settings. `App::run` returns once all are written; a game that is killed
  keeps the files it had before. The runs of a game take turns to write both,
  by the lock of `saves.lock`, an empty file in that directory (ADR-0141).
- Logs: `nadir.log` plus 3 rotated copies, in the user data directory
  (on macOS, in `~/Library/Logs`). Each run starts a new file. If none can
  be opened, the game runs without one, after a warning. A thread writes
  the file, so that a busy disk never holds up the game; a game that is
  killed can lose its last lines (ADR-0140).
- The folders are named after `Config::game`; on Windows they sit inside a
  folder named after `Config::studio` (`nadir_platform::user_dirs`). Both
  must be valid folder names on every OS.
- Crash reports: the `crashes/` directory in user data, with `unseen.txt`
  naming those the player has not been told of yet (see
  `docs/05-release.md`, ADR-0071).
