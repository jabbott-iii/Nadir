# nadir_engine

The engine crate of Nadir: the `App` and its main loop, the engine's
components and systems, and the subsystems a game uses, in one crate. Code
names it `nadir`.

It is part of [Nadir](https://github.com/jabbott-iii/Nadir), a 2D engine for
top-down games on Windows, macOS and Linux, written in Rust with no
third-party crates. This is the crate a game depends on: it re-exports the
ECS, input, rendering, sound, collision, assets and reflection as
`nadir::ecs`, `nadir::input`, `nadir::render`, `nadir::audio`,
`nadir::collision`, `nadir::assets` and `nadir::scene`, so a game needs
nothing else.

## Status

Version 0.5: the API will change before 1.0.

Built:

- a window, with keyboard, mouse and gamepad input, on Linux (X11);
- a fixed 60 Hz simulation, which drawing interpolates between ticks, at a
  speed the game sets (`SimSpeed`): faster, slower, or stopped, with menus
  and frames in real time, and the `SimLag` resource saying when the
  machine can't keep up; a time of its own for any one entity
  (`TimeScale`), which its movement and animation follow; and a
  fast-forward (`FastForward`), which runs many ticks as fast as the
  machine can, behind a loading screen that says how far it is;
- an ECS of entities, components, resources and events, with systems in
  stages;
- entities that turn: a rotation beside each position, drawn turning
  smoothly between ticks, and children (a `Parent`) whose offsets and
  rotations turn with their parent;
- input actions, with bindings of keys, mouse buttons and gamepads (their
  sticks with deadzones), latched once a tick, and replays of them; and
  each pad's family, with a table of what each family prints on its
  buttons, for button prompts;
- an OpenGL 3.3 renderer: y-sorted sprite batches, tile layers with
  animated tiles, bitmap text in the world, sprites and texts that blend
  additively for glows or by multiplying for shadows, and a
  pixel-perfect camera; sprites and the world's glyphs that the camera's
  view misses are left out before they are sorted (culled); and strips
  and vector shapes (lines, circles, arcs, rings and fills), which a game
  pushes into the `RenderFrame` resource's `strips` or its UI list;
- kinematic collision: boxes, circles and convex polygons of up to 16
  points, which turn with their entity, and hulls of up to 32 convex parts
  on one entity, which a hit names by entity and part; a grid of solid
  tiles, move-and-slide, triggers, queries and casts, which meet a polygon
  by its outline; and paths, by A* through `Navigation` within a budget
  each tick, and flow fields for crowds;
- steering: a `Steering` component holds the velocity a game's AI wants,
  which the engine turns aside from the entity's neighbors and the danger
  zones of the `Dangers` resource, and writes into its `Velocity`, the
  same on every system;
- sprite animation, from clips made in code or from Aseprite's tags;
- particles, only for show: emitter files the cook checks, emitters on
  entities that turn with them, and bursts played once at a place, up to
  20,000 particles alive at once, run each frame on random numbers of
  their own, so replays still match, and left out where the camera's view
  misses them;
- trails behind entities, a `Trail` each: their last places, one a tick,
  drawn as a strip that narrows and fades to nothing behind where the
  entity is drawn;
- sound on Linux, through ALSA: a mixer of voices on four buses, sounds
  that play at entities and pan and fade by where they are from the
  listener, and music that crossfades as the listener goes from one area
  to another; while the world stands still, as in a pause, the effects and
  the ambience keep their place in silence and the music plays on, or
  whichever buses the game chooses (`PausedBuses`);
- prefabs, which extend one another, spawned through the
  `PrefabLibrary`, with the engine's sprites, colliders and animators
  reflected for them;
- levels made in LDtk and cooked, which `App::load_level` loads whole, in
  place of the last: their tile layers drawn, their grid collided with,
  their tall tiles and entities spawned;
- game states, made between ticks: systems that run in one kind of state
  or as one is entered or left, a loading state that loads a level behind
  the game's loading screen, and a paused state that holds the world
  still;
- modes of the game's own inside play, such as a campaign map and a battle,
  from an enum it defines: systems that run in one mode alone, or as one is
  entered or left, and saves that load into the mode they were made in;
- groups of entities that the game stops, hides or both, so that a campaign map
  sleeps while one of its battles is fought and wakes as it was; each group can
  have a level of its own, loaded beside the main one, and a save made in a
  battle loads into it;
- a kit for menus, `nadir::menu`: pages of buttons, sliders, toggles and
  rows that rebind an action to the next press, which the keys, a gamepad
  or the mouse each work alone; and resources a game's settings change
  while it runs, `DisplaySettings` (fullscreen, vsync) and `Quit`;
- a toolkit for game screens, `nadir::ui` (the crate nadir-ui), which
  lays the menus out: rows, columns, grids and overlays placed in one
  pass, anchors to the screen's edges or to a point in the world, and a
  focus that moves to the nearest widget in the pressed direction; and
  widgets on it, from nine-slice panels and buttons to lists, scroll
  areas and text fields, with `read_ui_input` and `TickUiEvents` to run
  them in ticks; drag and drop by the mouse and by the keys or a gamepad,
  tooltips, modal windows and context menus; live views of the world from
  up to four more cameras, such as a minimap; and player commands, which
  carry what a click or a drop changes into replays; and `UiTheme`, a
  style file the cook checks, whose font, frames, sizes and colors dress
  the toolkit's widgets and, through `MenuStyle::of`, the menus;
- assets loaded on worker threads, and an offline cook that packs images,
  Aseprite exports and bitmap fonts into atlases, makes level files of
  LDtk projects, turns WAVs into the game's sounds and music, and puts
  all it cooks in one pack file, which release builds read;
- hot reload in development builds: textures, atlases and their clips,
  prefabs, the current level, particle emitters, UI styles and shaders,
  reloaded while the game runs, behind the handles it holds;
- a debug UI in development builds: windows the game adds, each shown by a
  key of its own, with widgets from `nadir::debug`, drawn over the game in
  the engine's own pixel font, and keeping their places across runs; and
  the engine's own, a stats overlay on F1 and a profiler on F3, whose
  graphs of the last 300 frames' processor and GPU times show a frame's
  scopes as a tree, and which writes them as a Chrome trace for Perfetto
  UI; an inspector on F2, of the world's entities and their components,
  each field edited through reflection, components added and removed, an
  entity despawned or written as a prefab; a console on the backtick,
  over the log, with history, Tab completion, the engine's commands and
  the game's; debug drawing on F4
  (colliders, triggers, the collision grid, the nav grid, the paths,
  steering's desired and chosen velocities and its danger zones, the
  spatial hash, tile chunks, the camera), with overlays the game adds and
  draws in through the `DebugDraw` resource (lines, arrows, circles, arcs,
  rectangles and texts, in the world or on the screen, for a frame or a
  number of ticks), its lines a pixel of the window wide at any zoom; and
  time controls, F5 to pause, F6 to step a tick, F7
  to scale the game's time;
- a world hash, to check that a replay gives the same simulation;
- worker threads, if the game asks for them (`Config::threads`), that share
  the steering of a crowd and the searches of 1,000 triggers or more, and
  any loop a game's system splits across the `JobPool` resource, with the
  same result, bit for bit, for any number of them;
- a parallel schedule, if the game chooses it (`Config::schedule`), which
  runs systems on those workers at the same time when the types they declare
  don't overlap, and gives the same world as running them one at a time;
- background jobs, for work that takes longer than a tick: a system starts
  one through the `Jobs` resource, the workers run it, and its result lands
  on a tick fixed when it starts, so a replay matches on any machine; path
  searches run as such jobs if the game asks;
- crash reports: from the start of `App::run`, each of a run's first 8
  panics, on any thread, writes a report into the game's data folder, and on Windows a
  crash that no panic reports writes a crash dump there (roadmap task
  M11.4, not yet run on Windows); the next launch tells the player;
- saves: slots in the game's data folder, taken between ticks, and written by
  a thread while the game goes on, through a temporary file beside a backup of
  the save before; they load through the save's level, whose entities are
  found again by the ids the cook gives them;
- timers that schedule a game's work by tick, once or repeating, keyed by
  the game's own values: they pause with the game, fire as events, drop a
  despawned entity's, and are saved with the game;
- stats with modifiers, `nadir::stats` (the crate nadir-stats): the game
  lists its stats by name in `App::add_stats`, and the component `Stats`
  keeps an entity's, with flat, percent and multiplying modifiers applied
  in one fixed order, stacking groups, conditions, caps, modifiers that
  expire at a tick, and a list of where each value comes from; saves keep
  them;
- a settings file, `settings.jsonc` in the game's settings folder, which
  `App::run` reads as the game starts and a thread writes after each frame
  that changes a setting: fullscreen and vsync, the buses' volumes, the UI
  scale and language, the pads' deadzones, the bindings, and the log's
  levels, each falling back to its default alone, with what the file holds
  that the engine does not know kept;
- demo builds, with the `diagnostics` feature, for Nadir's studio: the
  engine's checks of the world (numbers that are not finite, entities
  outside the level, broken parents, missing textures and clips, slow
  ticks and frames, audio underruns and stolen voices, paths not found)
  and the game's own, each second's metrics, and the log, sent as lines
  of JSON on the game's standard output, with the studio's settings read
  from its standard input;
- in every build, for a tool's own UI, the frame's window events
  (`nadir::input::UiEvents`), the window's size and scale factor
  (`WindowSize`, `ScaleFactor`), and the user's folders (`user_dirs`):
  what Nadir's studio draws nadir-debug's UI with, outside `dev`.

Not built yet:

- drawing on macOS: the window stays empty until its OpenGL context lands
  (roadmap task M2.7);
- sound on macOS (M6.5);
- gamepads on macOS (roadmap task M8.3);
- the Metal backend for macOS (M10).

## What you need

- Rust, from [rustup](https://rustup.rs). The engine is built and tested
  with the stable toolchain its repository pins (`rust-toolchain.toml`);
  older versions are not tested.
- On Linux: an X11 session, or Wayland with XWayland, and OpenGL 3.3. The
  engine loads `libX11`, `libEGL` and OpenGL at run time, and ALSA's
  `libasound` for sound, so it needs no development packages to build.
  Without `libasound` the game runs, silent.
- On Windows: the MSVC build tools and the Windows SDK. On macOS: the
  Xcode command-line tools. A game builds and runs on both, but its window
  stays empty for now (see [Platforms](#platforms)).

## Usage

```toml
[dependencies]
nadir_engine = "0.5"
```

The package is `nadir_engine`, since `nadir` was taken on crates.io, and its
library is `nadir`. A game needs only this crate:

```rust,no_run
use nadir::prelude::*;

fn main() -> Result<(), nadir::Error> {
    App::new(Config::default())
        .add_fixed_system(FixedStage::Gameplay, "hello", |_, tick| {
            if tick.index == 0 {
                nadir::log::info!("the first tick");
            }
        })
        .run()
}
```

`App::run` opens the window and the audio output, and runs the game until
the window is closed.

### A walking hero

This game has a hero who walks with WASD or the arrow keys, animated and
facing the way they go, on a field of grass walled in by stone that they
collide with, and a camera that follows them. Its art is cooked by
`nadir-cook` (see [Cooking assets](#cooking-assets)) from these files:

```text
assets/sprites/hero.png      the hero's sheet, exported from Aseprite
assets/sprites/hero.json     its frames and its tags, `stand` and `walk`
assets/sprites/tiles.png     a tile set: grass is tile 0, stone tile 1
assets/sprites/tiles.sprite.jsonc
                             { "tiles": [16, 16] }: cut it into 16-pixel tiles
```

```rust,no_run
use std::error::Error;

use nadir::assets::Scope;
use nadir::prelude::*;

/// What the player does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Move,
}

impl ActionSet for Act {
    const ALL: &'static [Self] = &[Act::Move];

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

/// The hero's clips: the tags of their Aseprite export.
struct Gait {
    stand: Handle<Clip>,
    walk: Handle<Clip>,
}

/// The ground's tile layer.
struct Ground(Handle<TileLayer>);

/// How fast the hero walks, in pixels a second.
const SPEED: f32 = 120.0;
/// The field's size in tiles, and a tile's side in pixels.
const WIDTH: u32 = 30;
const HEIGHT: u32 = 17;
const TILE: f32 = 16.0;

fn main() -> Result<(), Box<dyn Error>> {
    let mut map = ActionMap::<Act>::new()?;
    let keys = |up, down, left, right| Binding::KeyComposite2 { up, down, left, right };
    map.bind(Act::Move, 0, keys(Key::W, Key::S, Key::A, Key::D))?;
    map.bind(Act::Move, 1, keys(Key::Up, Key::Down, Key::Left, Key::Right))?;

    let mut app = App::new(Config {
        title: "My game".into(),
        game: "My game".into(),
        assets: "cooked".into(),
        ..Config::default()
    })
    .add_actions(map)
    .add_fixed_system(FixedStage::Gameplay, "walk", walk)
    .add_frame_system(FrameStage::Camera, "follow", follow)
    .add_frame_system(FrameStage::Extract, "draw_ground", draw_ground);

    let world = app.world_mut();
    // The cooked atlas, made now, and its pages, which load in the
    // background and are drawn once they have.
    let (atlas, pages) = {
        let mut server = world.resource_mut::<AssetServer>();
        let atlas = server.load_now::<Atlas>("atlas/sprites.kbj", &mut FinalizeCtx::new())?;
        let atlas = server.get(atlas).cloned().ok_or("the atlas did not load")?;
        let pages = atlas.load_pages(&mut server, Scope::Global);
        (atlas, pages)
    };
    let page = |sprite: &AtlasSprite| {
        let first = sprite.frames().first().ok_or("a sprite with no frame")?;
        pages.get(first.page()).copied().ok_or("a frame on no page")
    };
    let gait = {
        let mut clips = world.resource_mut::<Clips>();
        clips.add_atlas(&atlas, &pages)?;
        Gait {
            stand: clips.find("sprites/hero/stand").ok_or("no clip `stand`")?,
            walk: clips.find("sprites/hero/walk").ok_or("no clip `walk`")?,
        }
    };
    let hero = atlas.sprite("sprites/hero").ok_or("no sprite `sprites/hero`")?;
    let hero = Sprite::from_atlas(page(hero)?, hero, 0).ok_or("the hero has no frame")?;
    let tiles = atlas.sprite("sprites/tiles").ok_or("no sprite `sprites/tiles`")?;
    let set = tiles.tile_set(page(tiles)?).ok_or("`sprites/tiles` is not a tile set")?;

    // The ground to draw, and the grid of solid cells to collide with.
    let mut ground = TileLayer::new(set, UVec2::new(WIDTH, HEIGHT), TILE, Vec2::ZERO);
    let mut grid = TileGrid::new(WIDTH, HEIGHT, TILE, Vec2::ZERO);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let cell = IVec2::new(x as i32, y as i32);
            let stone = x == 0 || y == 0 || x == WIDTH - 1 || y == HEIGHT - 1;
            ground.set(cell, Some(Tile::new(if stone { 1 } else { 0 })));
            grid.set_solid(cell, stone);
        }
    }
    let ground = world.resource_mut::<TileLayers>().add(ground);
    world.resource_mut::<Collisions>().set_grid(grid);

    world
        .spawn()
        .with(Player)
        .with(Transform::at(Vec2::new(240.0, 136.0)))
        .with(Velocity::default())
        .with(hero)
        .with(Animator::new(gait.stand))
        .with(Facing::Right)
        // A box at the hero's feet, which their Transform is.
        .with(Collider::solid(Shape::Aabb { half: Vec2::new(5.0, 3.0) }));
    world.insert_resource(gait);
    world.insert_resource(Ground(ground));

    app.run()?;
    Ok(())
}

/// Walks the hero by the `Move` action, faces them the way they go, and
/// plays their walk while they go. The engine's `nadir::movement`, after
/// this in the tick, moves them and slides them along the walls.
fn walk(world: &World, _tick: &Tick) {
    let direction = world.resource::<ActionState<Act>>().axis2(Act::Move);
    let gait = world.resource::<Gait>();
    let players = world.read::<Player>();
    let mut velocities = world.write::<Velocity>();
    let mut facings = world.write::<Facing>();
    let mut animators = world.write::<Animator>();
    for (player, _) in players.iter() {
        if let Some(velocity) = velocities.get_mut(player) {
            velocity.0 = direction * SPEED;
        }
        if let Some(facing) = facings.get_mut(player) {
            if direction.x < 0.0 {
                *facing = Facing::Left;
            } else if direction.x > 0.0 {
                *facing = Facing::Right;
            }
        }
        if let Some(animator) = animators.get_mut(player) {
            animator.play(if direction == Vec2::ZERO { gait.stand } else { gait.walk });
        }
    }
}

/// Centers the camera on the hero, where this frame draws them: part of the
/// way from where the last tick started to where it left them.
fn follow(world: &World, frame: &Frame) {
    let Some(player) = world.read::<Player>().entities().first().copied() else {
        return;
    };
    let Some(now) = world.read::<Transform>().get(player).map(|it| it.position) else {
        return;
    };
    let then = world.read::<PrevTransform>().get(player).map_or(now, |it| it.0.position);
    world.resource_mut::<RenderFrame>().camera.position = then.lerp(now, frame.alpha);
}

/// Draws the ground, behind every sprite.
fn draw_ground(world: &World, _frame: &Frame) {
    let ground = world.resource::<Ground>().0;
    world.resource_mut::<RenderFrame>().tile_layers.push(TileLayerDraw::new(ground));
}
```

### Running frames without a window

`App::update` runs one frame, with the window's events you give it, and
draws nothing. Tests use it to drive a game tick by tick:

```rust
use std::time::Duration;

use nadir::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Move,
}

impl ActionSet for Act {
    const ALL: &'static [Self] = &[Act::Move];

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

fn walk(world: &World, _tick: &Tick) {
    let direction = world.resource::<ActionState<Act>>().axis2(Act::Move);
    let players = world.read::<Player>();
    let mut velocities = world.write::<Velocity>();
    for (player, _) in players.iter() {
        if let Some(velocity) = velocities.get_mut(player) {
            velocity.0 = direction * 120.0;
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut map = ActionMap::<Act>::new()?;
    let wasd = Binding::KeyComposite2 { up: Key::W, down: Key::S, left: Key::A, right: Key::D };
    map.bind(Act::Move, 0, wasd)?;
    let mut app = App::new(Config::default())
        .add_actions(map)
        .add_fixed_system(FixedStage::Gameplay, "walk", walk);
    let player = app
        .world_mut()
        .spawn()
        .with(Player)
        .with(Transform::at(Vec2::ZERO))
        .with(Velocity::default())
        .id();

    // D goes down, and a frame of one tick runs: 120 pixels a second is 2
    // a tick.
    let tick = Duration::from_nanos(16_666_667);
    let d = nadir::Event::Key { key: Key::D, pressed: true, repeat: false };
    app.update(tick, &[d]);
    let at = app.world().read::<Transform>().get(player).map(|it| it.position);
    assert_eq!(at, Some(Vec2::new(2.0, 0.0)));
    Ok(())
}
```

## How a game fits together

### The app and the main loop

A game makes an `App` from a `Config`, adds its resources, actions and
systems with the builder methods, sets its world up through
`App::world_mut`, and calls `App::run`. That opens the log file, the
window and the audio output, and then each frame:

1. hands the window's events to `Input`;
2. runs the simulation ticks that are due, 60 for each second of the
   game's time, however fast the frames come; each tick latches the game's
   actions, then runs the tick stages;
3. runs the frame stages once, which fill the `RenderFrame`;
4. draws it, and makes the assets the workers have loaded.

A frame counts for at most 250 ms, so after a stall the game falls behind
rather than running a burst of ticks to catch up; "Game speed", below, says
how fast the ticks come. `Config` sets the window
(title, size, resizing, fullscreen), the pacing (`frame_rate_limit`, 60 by
default, and `vsync`), the size of the image the world is drawn into
(`virtual_resolution`, 480 × 270 by default), the folder the assets
load from (`assets`), each sound bus's volume as the game starts
(`volumes`), the worker threads that share a tick's heaviest loops
(`threads`, none by default), and whether they also run systems at the same
time (`schedule`, one at a time by default). `studio` and `game` name the
folders of the log file.

### The world, systems and stages

The game's state is a `World` (`nadir::ecs`): entities, their components,
and resources, which are values of any type, one of each. All of them are
`Send` and `Sync`: one that holds an `Rc` or a `Cell` doesn't compile, so
hold an `Arc`, an atomic or a `Mutex` instead.

- A component is a type with `impl Component for MyType {}`, registered
  with `app.world_mut().register::<MyType>()` before use. A reflected one,
  defined with `nadir::scene::reflect_struct!`, `reflect_enum!` or
  `reflect_newtype!`, is registered with `App::register_component` instead:
  the world hash covers the reflected components.
- A system is a plain function, `fn(&World, &Tick)` for a stage of each
  tick or `fn(&World, &Frame)` for a stage of each frame. A closure that
  captures nothing will do too; systems keep their state in resources.
- Systems read and write through the world: `world.read::<T>()`,
  `world.write::<T>()`, `world.resource::<R>()` and
  `world.resource_mut::<R>()`. These are borrowed at run time: borrowing
  the same storage mutably twice at once panics, naming the system and the
  type.
- Inside a system, spawn and despawn through `world.commands()`. Commands
  apply after the tick's stages, or after the frame's. During setup,
  `world.spawn()` spawns at once.
- Events are resources too: `App::add_event::<T>()`, then
  `world.resource_mut::<Events<T>>().send(event)`. Tick systems read
  `tick_events()`, the tick's own; frame systems read `frame_events()`, all
  the ticks' since the last frame.

The stages of a tick are `Input`, `Gameplay`, `Movement`, `PostMovement`
and `Cleanup`; those of a frame `Animate`, `Camera`, `Ui` and `Extract`.
Systems run in stage order, then in the order they were added. The engine
adds its own first in their stages:

| Stage | Engine system | What it does |
| :- | :- | :- |
| tick `Input` | `nadir::snapshot` | Copies each `Transform` into its `PrevTransform` |
| tick `Input` | `nadir::groups` | Takes the colliders of the groups that the game has stopped out of `Collisions`, and puts those of the groups it has started back |
| tick `Input` | `nadir::saves` | Sends a `SaveEvent` for each load that `Saves` made, and each save that was written, since the last tick |
| tick `Input` | `nadir::jobs` | Lands the background jobs of `Jobs` due this tick |
| tick `Movement` | `nadir::movement` | Moves each entity with a `Velocity`, at its `TimeScale` if it has one; one with a `Collider` slides along what it meets |
| tick `PostMovement` | `nadir::parent_offsets` | Puts each entity with a `Parent` at its parent's position, plus its offset turned by the parent's rotation, and turns it with its parent |
| tick `PostMovement` | `nadir::triggers` | Sends `TriggerEnter` and `TriggerExit` |
| tick `PostMovement` | `nadir::navigation` | Searches the paths asked of `Navigation`, within its budget of expansions a tick |
| frame `Animate` | `nadir::animate` | Advances each `Animator`, at its entity's `TimeScale` if it has one, writes its frame into its `Sprite`, and mirrors the sprites that face left |
| frame `Extract` | `nadir::sound` | Puts the listener at the `AudioListener` or the camera, plays each `AudioEmitter` at its entity, and sends the track of the `MusicArea` the listener is in |
| frame `Extract` | `nadir::extract_sprites` | Draws each `Sprite` into the `RenderFrame`, between the last two ticks, and leaves out (culls) those that the camera's view, and the frame's world views, miss |
| frame `Extract` | `nadir::extract_level` | Draws the `CurrentLevel`'s tile layers, with its background as the clear color, and those of the levels in other [groups](#groups) |

So a game sets velocities in `Gameplay`, and reacts to the moves after the
engine's, in `Movement` or `PostMovement`. Gameplay goes in tick systems,
which run with a fixed step of 1/60 s; the camera and other things that
only show go in frame systems.

### Game speed

The resource `SimSpeed` is how fast the game runs, as a factor of real time.
It starts at 1. At 2, twice as many ticks run in the same time, and at 0
none, which stops the game but not its drawing. A tick is 1/60 s of the
game's time at any speed, so the simulation takes the same steps, and a
replay plays the same.

```rust
use nadir::prelude::*;

/// Doubles the speed, up to 8 times, as a campaign map's button would.
fn faster(world: &World) {
    let mut speed = world.resource_mut::<SimSpeed>();
    speed.0 = (speed.0 * 2.0).clamp(1.0, 8.0);
}

/// Holds an entity's own time to half: it moves and animates half as fast.
fn slow_down(world: &World, entity: Entity) {
    world.commands().insert(entity, TimeScale(0.5));
}

/// Whether the machine ran too few ticks in this frame for the speed.
fn is_behind(world: &World) -> bool {
    !world.resource::<SimLag>().0.is_zero()
}
```

- The speed scales the ticks of play alone, in the states `Boot` and
  `InGame`. The main menu and a pause menu tick in real time, and
  `Frame::dt` is always real time, so menus work and a camera scrolls while
  the game stands still. Sound keeps its own pace too, but a speed of 0
  holds the effects and the ambience ("Sound", below).
- At 0 no tick runs, so only a frame system can set the speed again. It
  reads the keys from the resource `nadir::input::UiEvents`, not from the
  actions, which are read once a tick. A save made then tells how it went
  (`SaveEvent`) once ticks run again.
- A frame runs at most 32 ticks (`MAX_TICKS_PER_FRAME`). `SimLag` is the
  game's time that the last frame left out, beyond those or beyond 250 ms.
- `TimeScale` is reflected, so a prefab can give it, and saved. The engine
  applies it to movement and animation; a game's own systems multiply
  `tick.dt` by it where they should follow it.

A new campaign that starts a year in has to live through that year first.
The resource `FastForward` runs many ticks as fast as the machine can. Each
frame spends a budget of its time on them and still draws, so a loading
screen can say how far it is, and let the player skip the rest:

```rust
use std::time::Duration;

use nadir::TICK_HZ;
use nadir::input::{UiEvent, UiEvents};
use nadir::prelude::*;

/// Ten minutes of the game's time, on 12 ms of each frame.
fn live_through_the_past(world: &World) {
    let ticks = 10 * 60 * u64::from(TICK_HZ);
    let budget = Duration::from_millis(12);
    world.resource_mut::<FastForward>().start(ticks, budget);
}

/// The width of the loading screen's bar, a frame system: Escape ends the
/// fast-forward where it is.
fn bar(world: &World, _: &Frame) {
    let mut forward = world.resource_mut::<FastForward>();
    if !forward.is_running() {
        return;
    }
    let _width = forward.progress() * 200.0;
    let escape = |event: &UiEvent| {
        matches!(event, UiEvent::Key { key: Key::Escape, pressed: true, .. })
    };
    if world.resource::<UiEvents>().events().iter().any(escape) {
        forward.stop();
    }
}
# let _ = (live_through_the_past, bar);
```

- Its ticks are as any others, but the actions they read hold nothing that
  the player does meanwhile. So the world after 36,000 of them is the same as
  after ten minutes in which nothing was pressed, whatever the budget and the
  machine.
- It runs in the state the game plays in when it begins, `InGame` or
  `Boot`, and waits for one while a menu or a loading screen is up. It ends
  with its last tick, or when the game leaves that state, goes to another of
  its own modes ([Modes](#modes)), stops at a speed of 0, or loads a save;
  `ticks_run` says how many ran, for a game that goes on with the rest later.
- A test runs one with no frames between: `App::fast_forward(ticks,
  Duration::MAX)`, then one `App::update`.

### Systems at the same time

A game with several heavy systems can choose the parallel schedule. Each
system then says which types it reads and writes, and those of a stage that
don't conflict (neither writes a type the other uses) run at the same time,
on the workers and the main thread. Those that conflict keep the order they
were added in, so the world comes out the same as with one thread:

```rust
use nadir::prelude::*;

struct Heat(f32);

impl Component for Heat {}

struct Hunger(f32);

impl Component for Hunger {}

fn cool(world: &World, tick: &Tick) {
    for (_, heat) in world.write::<Heat>().iter_mut() {
        heat.0 -= heat.0 * 0.1 * tick.dt;
    }
}

fn starve(world: &World, tick: &Tick) {
    for (_, hunger) in world.write::<Hunger>().iter_mut() {
        hunger.0 += tick.dt;
    }
}

let mut app = App::new(Config {
    threads: Workers::Auto,
    schedule: ScheduleMode::Parallel,
    ..Config::default()
})
.add_fixed_system_with(FixedStage::Gameplay, "cool", cool, Access::new().writes::<Heat>())
.add_fixed_system_with(FixedStage::Gameplay, "starve", starve, Access::new().writes::<Hunger>());
let world = app.world_mut();
world.register::<Heat>();
world.register::<Hunger>();
world.spawn().with(Heat(90.0)).with(Hunger(0.0));
app.update(std::time::Duration::from_millis(17), &[]);
```

A system that borrows a type it didn't declare panics, with its name and the
type's, under either schedule. One added with `add_fixed_system`, with no
access, runs alone. A system that plays sounds declares that it writes
`Audio`, though it borrows it with `resource`. Waking a worker takes tens of
microseconds, so this pays off for systems that each take longer than that.

### Input actions

Gameplay reads actions, never keys. The game names its actions with an
enum that implements `ActionSet`, binds keys and mouse buttons to them in an
`ActionMap` (up to four bindings an action), and adds it with
`App::add_actions`. Each tick, before the tick stages, the input is
latched into the resource `ActionState<A>`: `pressed`, `just_pressed`,
`just_released`, `value` and `axis2`. A key pressed and released between
two ticks is still seen. Read edges such as `just_pressed` in tick systems:
a frame system sees only the last tick's. The resource `Input` also holds
the pointer and the wheel.

A gamepad binds the same way: `Binding::PadButton(GamepadButton::A)`, a
stick for a direction (`Binding::PadStick(Stick::Left)`), or half of a
stick's axis or a trigger (`Binding::PadAxis { axis, sign }`) for a button
or a value from 0 to 1. Every connected pad drives the bindings. The
sticks' and triggers' deadzones (the part of their travel that reads as 0)
are on `Input`, with `set_deadzones`, and `Input::active_device` says
whether the keyboard and mouse or a pad was used last, for the game's
prompts. While the window is in the background, the pads are held at rest.
Pads work on Linux and Windows, where XInput reads Xbox pads and pads that
act as one (roadmap task M8.2); macOS has none yet (M8.3).

A button prompt names the button as the player's pad prints it. A
`GamepadButton` names a place, so `A` is the bottom face button on every
pad: A on an Xbox pad, ✕ on a PlayStation one, B on a Nintendo one. The
resource `Gamepads` gives each connected pad's `GamepadFamily` (Xbox,
PlayStation, Nintendo or `Other`), and the asset `ButtonPrompts`, loaded
from `ButtonPrompts::PATH` (`data/input/prompts.kbj`, which the cook makes
of `assets/data/input/prompts.jsonc`), each family's label for each button,
trigger and stick. So, when `Input::active_device` is
`Device::Gamepad(id)`, `prompts.button(family, GamepadButton::A)` with that
pad's family is what to show. On Linux, the pads Steam tells a game to skip
are skipped, as SDL skips them.

A controls menu rebinds an action to the next press:
`Input::begin_rebind(kind)` listens, and `Input::rebound()` gives the
binding once heard, or that Escape canceled it. The game then places it in
its `ActionMap`, after `ActionMap::conflict` finds another action that has
its key.

### Menus

`nadir::menu` makes a game's menus: a column of buttons, sliders, toggles
and rows naming a binding, with a focus that the keys, a gamepad or the
mouse moves alone. A tick system reads the tick's `MenuInput` from the
game's own actions, named in a `MenuActions` (up, down, left, right,
confirm, back, and a click on the left mouse button), and lists the page's
items on its `Menu`, each call returning what the player did:
`page.button("Play")` is `true` in the tick it is chosen, and
`page.slider("Music", &mut percent, 0, 100, 10)` changes `percent`. A
frame system draws the last tick's items with `Menu::draw`, into
`RenderFrame::ui`, in a `MenuStyle` of a font and a white texture, or of
the style file a `UiTheme` was loaded from (`MenuStyle::of`). Up and down
move the focus, held they repeat, left and right step a slider or flip a
toggle, and the mouse focuses what it moves onto, clicks, and drags a
slider. The sandbox's main menu, pause menu and settings show it whole.

Each `Menu` lays its column out with the game UI toolkit, `nadir::ui`: a
`Layout` that places containers and widgets in one pass each tick, keeps
each one's rect by its id, and moves a focus to the nearest focusable
widget in the pressed direction. A game can build screens of its own with
the toolkit's widgets: a `nadir::ui::Ui` run in a tick system, from the
input `nadir::read_ui_input` reads and the text the `TickUiEvents`
resource holds, and drawn in a frame system with `Ui::draw`.

A screen can show the world from a second camera, such as a minimap. The
widget `UiPass::world_view` places the picture of one of four slots, and a
frame system in the `Camera` stage says what that slot looks at. The
engine draws the view only while the UI shows it:

```rust
use nadir::ecs::World;
use nadir::prelude::*;
use nadir::render::{ViewLayers, ViewSlot, WorldView};

/// The layer the game draws its map icons in.
const ICONS: u8 = 9;

/// The minimap's camera, over the player: 256 × 256 units of the world, of
/// which it draws the icons alone.
fn map_camera(world: &World, _: &Frame) {
    let mut frame = world.resource_mut::<RenderFrame>();
    let mut map = WorldView::new(frame.camera, UVec2::new(256, 256));
    map.camera.zoom = 1.0;
    map.layers = ViewLayers::only(ICONS);
    frame.views.set(ViewSlot::A, map);
}

/// The minimap, 64 units square, in the UI's top right corner.
fn map_panel(pass: &mut nadir::ui::UiPass<'_>) {
    use nadir::ui::{Anchor, Container, Edge};

    let corner = Anchor::edge(Edge::TopRight, Vec2::new(-4.0, 4.0));
    pass.panel(pass.id("map"), Container::column().anchored(corner));
    pass.world_view(ViewSlot::A, Vec2::splat(64.0));
    pass.close();
}

let app = App::new(Config::default())
    .add_frame_system(nadir::ecs::FrameStage::Camera, "map_camera", map_camera);
# let _ = (app, map_panel);
```

[nadir-ui's README](https://github.com/jabbott-iii/Nadir/blob/main/crates/ui/README.md)
has examples.

### Sprites and the camera

An entity with a `Transform` and a `Sprite` is drawn. Its position is the
sprite's pivot, the middle of its bottom edge unless set otherwise: its
feet. Sprites are sorted by layer, higher in front, and within a layer by
the pivot's y, so that what is lower on screen is in front.
`Sprite::new(texture, size)` shows a whole texture, and
`Sprite::from_atlas` a frame of a cooked atlas.

A `Transform` holds a `rotation` too, in radians, clockwise on screen from
+X. The sprite is drawn turned about its pivot by its entity's rotation
plus its own `Sprite::rotation`: give art drawn facing up the screen a
`Sprite::rotation` of `FRAC_PI_2`. A `Parent` puts a child at its parent's
position plus an offset in the parent's frame, turned by the parent's
rotation, and turns the child as far, plus its own `rotation`: a turret at
offset (10, 0) of a ship turned a quarter turn sits at (0, 10) from it.
A polygon collider turns with its entity, about its center; a box stays
aligned with the axes, and a collider's offset does not turn.

Frames draw each sprite part of the way from where it was at the start of
the last tick to where the tick left it, turned the short way round
between the two angles. The engine keeps the `PrevTransform` that this
needs. To move an entity at once, with nothing drawn on the way, write
both its `Transform` and its `PrevTransform`.

The world is drawn into an image of `Config::virtual_resolution` pixels,
scaled up into the window by the largest whole factor that fits, with bars
of `RenderFrame::clear`'s color around it. The camera is the
`RenderFrame`'s `camera`: a frame system in the `Camera` stage sets its
`position`, the world point at the center of the view, and it keeps it from
one frame to the next.

### Tile layers

A `TileLayer` is a grid of cells showing tiles of a `TileSet`, a texture cut
into columns and rows; `Tile::animated` cycles through tiles with no work on
the CPU. Add the layer to the resource `TileLayers`, and push a
`TileLayerDraw` of its handle into `RenderFrame::tile_layers` each frame, in
the `Extract` stage. Tiles do not collide by themselves: the collision grid
is a `TileGrid`, set with `Collisions::set_grid`.

### Collision

Collision is kinematic: no forces, no rigid bodies. A `Collider` is a box,
a circle or a convex polygon (`Shape`) on collision layers (`LayerMask`),
offset from its entity's `Transform`. `Collider::solid` stops movers;
`Collider::trigger` only notices them, and the engine sends `TriggerEnter`
and `TriggerExit` events when a collider starts and stops overlapping it.

An outline that no one convex polygon fits, such as an L-shaped hull, is a
`Hull` of up to 32 parts beside the entity's `Collider`, each a collider of
its own. The `Collider` moves the entity; the parts follow it, never stop
it, and never set off its own triggers. Give the parts' points from the
entity's position, with no offset, so they turn together:

```rust
use std::time::Duration;

use nadir::collision::{ConvexPolygon, Obstacle, ShapeError};
use nadir::prelude::*;

fn main() -> Result<(), ShapeError> {
    let mut app = App::new(Config::default());
    let v = Vec2::new;
    // An L: a square, and a bar out to its right.
    let square = [v(-10.0, -10.0), v(10.0, -10.0), v(10.0, 10.0), v(-10.0, 10.0)];
    let bar = [v(10.0, -10.0), v(30.0, -10.0), v(30.0, 0.0), v(10.0, 0.0)];
    let part = |points: &[Vec2]| -> Result<Collider, ShapeError> {
        Ok(Collider::solid(Shape::Polygon(ConvexPolygon::new(points)?)))
    };
    let at = Transform { position: v(100.0, 50.0), rotation: 0.6 };
    let ship = app
        .world_mut()
        .spawn()
        .with(at)
        .with(Hull::new([part(&square)?, part(&bar)?]))
        .id();
    app.update(Duration::from_millis(17), &[]);

    // A shot along the ship's own y = -5 meets the bar's right side: part
    // 2, at (30, -5) in the ship's own frame.
    let collisions = app.world().resource::<Collisions>();
    let (from, to) = (v(50.0, -5.0), v(-50.0, -5.0));
    let (from, to) = (at.position + from.rotate(at.rotation), at.position + to.rotate(at.rotation));
    let hit = collisions.world().segment(from, to, LayerMask::ALL, None);
    if let Some(hit) = hit
        && let Obstacle::Collider(index) = hit.obstacle
    {
        assert_eq!((collisions.entity(index), collisions.part(index)), (ship, 2));
        let own = (hit.point - at.position).rotate(-at.rotation);
        assert!((own - v(30.0, -5.0)).length() < 1e-3);
    } else {
        panic!("the bar is in the way");
    }
    Ok(())
}
```

Shapes can be drawn or written with the art instead. The cook reads them
from a sprite's sidecar or its Aseprite slices, and
`Collider::from_atlas(sprite, "body", 0)` makes a collider of the shape
named `body` on the sprite's frame 0; `Hull::from_atlas` makes the parts of
a shape of several. `AtlasSprite::point` finds a named point, such as a
hand. It is in pixels from the pivot as the art is drawn, so turn it with
`Vec2::rotate` for an entity that turns.

The resource `Collisions` holds the colliders, rebuilt each tick. Its
`world()` answers queries (`point`, `aabb`, `circle`, `nearest`, and the
casts `segment`, `sweep_aabb` and `sweep_circle`) with collider indices,
which `Collisions::entity` turns into entities, and `Collisions::part`
into the part of the entity: 0 for its `Collider`, and 1 and up for its
`Hull`'s parts. A cast that ignores `Collisions::index(entity)` ignores all
of them.

The resource `Navigation` finds paths across the tile grid. A system asks
it for one with `request(entity, PathRequest::new(from, to))`, adding
`with_clearance(half)` for the entity's size, and the engine searches it
in the same tick, within a budget of expansions a tick shared by every
request, the oldest first; `path(entity)` gives it from the next tick on,
or a tick or more later if the budget ran out, the points to walk
through, smoothed where the entity can see past a corner. Paths see the
grid's tiles only: a game whose props stand in the way gives `Navigation`
a grid of its own with their cells solid (`set_grid`). A crowd heading to
one place follows a `nadir::collision::FlowField` instead: the way to it
from every cell, computed again as the goal moves.

A game with worker threads can have each path searched whole in the
background: insert `Navigation::in_background(ticks)` in place of the
engine's `Navigation`, and a path comes `ticks` ticks after it was asked
for, whatever the machine.

### Work longer than a tick

The resource `Jobs` runs a function in the background, on the workers that
`Config::threads` asks for, and gives its result a fixed number of ticks
later. That tick waits for the job if it hasn't ended, so the world is the
same on a slow machine as on a fast one. With no workers, the default, the
job runs in the tick it lands on.

```rust
use nadir::prelude::*;

/// The map's danger, worked out in the background, and the job at work on it.
#[derive(Default)]
struct Danger {
    job: Option<JobId<Vec<u32>>>,
    cells: Vec<u32>,
}

fn update_danger(world: &World, _tick: &Tick) {
    let mut jobs = world.resource_mut::<Jobs>();
    let mut danger = world.resource_mut::<Danger>();
    if let Some(cells) = danger.job.and_then(|job| jobs.take(job)) {
        danger.cells = cells;
        danger.job = None;
    }
    if danger.job.is_none() {
        // The job owns its input. Its result is there in 30 ticks, 0.5 s.
        let width = 256_u32;
        let job = jobs.spawn("danger", width, |width| vec![0; (width * width) as usize], 30);
        danger.job = Some(job);
    }
}

let app = App::new(Config { threads: Workers::Auto, ..Config::default() })
    .insert_resource(Danger::default())
    .add_fixed_system(FixedStage::Gameplay, "update_danger", update_danger);
```

`Jobs::take` gives a result only in the tick it lands on; one that no
system takes there is dropped. A job's ticks don't count while the game is
paused, and a save keeps no jobs. The function must depend on its input
alone, with no clock and no random state of its own, or replays won't match.

### Animation

A `Clip` is a list of frames, each a region of a texture shown for a time,
which loops or plays once. The resource `Clips` keeps them: `add`,
`add_named`, or `add_atlas` for every clip of a cooked atlas, named like
`sprites/hero/walk` from Aseprite's tags. An `Animator` plays a clip on its
entity's `Sprite`; `Animator::play` changes the clip, and does nothing if
it is the one playing, so a tick system can call it every tick. An entity
whose `Facing` is `Left` has its sprite mirrored. A clip that plays once
sends `AnimationFinished` when it ends.

Animators move in frames, by how long the simulation ran, times their
entity's `TimeScale` if it has one. Their time is frame state: decide
nothing in a tick system by it.

### Sound

The resource `Audio` (`nadir::audio`) is the game's handle on the mixer,
which runs on the audio output's thread. `audio.play(&assets, sound,
params)` plays a `Sound`, a cooked `.kpcm` or `.qoa`, on a `Bus` (music,
sound effects, the interface or ambience), and `play_at` plays one at a
position in the world, which pans and fades it by where it is from the
listener. `play_music` crossfades from one `Music` track to another.
`Config::volumes` sets each bus's volume as the game starts, in percent,
heard as its square: 50 is −12 dB.

Entities make sound through the engine's `nadir::sound`, each frame:

- an `AudioEmitter` plays its sound at its entity, following it, from
  when it is within 800 pixels of the listener; it stops a little past
  that, or when its entity or the emitter goes. `AudioEmitter::looped`
  makes one for an ambient loop;
- the listener is the first entity with an `AudioListener`, or else the
  camera;
- a `MusicArea` is a box around its entity whose track plays when the
  listener comes into it; outside every area, the music plays on.

A sound played once, as something happens, plays only if it has loaded:
load it before with `AssetServer::load_now`. `App::update` and
`App::offscreen` play nothing, so tests and recordings are silent;
`App::take_mixer` hands a test the mixer to render itself.

While the world stands still, at a speed of 0 or in the state `Paused`, and
while a `FastForward` runs, the engine holds the buses of the effects and
the ambience. They fall silent, and what played on them goes on from there
once the world does. The music and the interface's sounds play on. The
resource `PausedBuses` says which buses are held:

```rust
use nadir::prelude::*;

/// The music stops with the world too.
fn hold_the_music(world: &World) {
    world.resource_mut::<PausedBuses>().music = true;
}
# let _ = hold_the_music;
```

A sound played once on a held bus is left out, so that nothing bursts out
as the world goes on: play a pause menu's sounds on `Bus::Ui`. One that
loops waits with the rest.

### Assets

The resource `AssetServer` loads files from `Config::assets`. A relative
path there is found from the folder the game runs in.

- `load::<Texture>(path)` returns a handle at once. A worker thread reads
  and decodes the file, and the main loop makes the texture, a couple of
  milliseconds' worth a frame. A sprite whose texture has not loaded yet is
  not drawn.
- `load_now` makes the asset before it returns, for what the game needs to
  set up, such as an `Atlas`. Before the window opens there is no GPU, so
  only an asset that needs none, an atlas but not a texture, can be made
  then.
- The asset types so far are `Texture`, a QOI image, `Atlas`, the cook's
  `atlas/<group>.kbj`, `nadir::render::Font`, the cook's
  `atlas/<font>.font.kbj`, which `Font::load_now_in` loads with its atlas
  and pages, `nadir::audio`'s `Sound`, a `.kpcm` or `.qoa`, and
  `Music`, a `.qoa`, and `nadir::scene`'s `Level` and `PrefabAsset`,
  which `App::load_level` and the `PrefabLibrary` load, and `DataFile`,
  any other file cooked from `data/`, such as a table of a game's weapons,
  which `DataFile::read` makes the game's own structs of. Asset paths are
  lowercase.
- Assets load in a `Scope`, `Global`, `Level`, `Transient` or that of a
  [group](#groups) of entities, and `unload_scope` frees those of one.
- Loads finish only in drawn frames, at no frame known in advance, so tick
  systems must not depend on whether an asset has loaded.

### Game states

The resource `StateMachine` holds the game's `GameState`: `Boot` as it
starts, `Loading(level)`, `MainMenu`, `InGame` or `Paused`. A system
queues a transition with `StateMachine::set`, and the engine makes it after
the tick, or the frame stages, that queued it: a tick runs to its end in
the state it started in.

- `App::add_fixed_system_in(StateKind::InGame, …)` and
  `App::add_frame_system_in` add a system that runs only in one kind of
  state. Systems added without one run in every state.
- `App::on_exit` and `App::on_enter` add systems that run once as a kind of
  state is left or entered, given the `Transition`, from where to where:
  the old state's exits, then the new state's enters. The first frame
  enters the state the game starts in; insert `StateMachine::new(state)`
  to start elsewhere. What these systems ask for in turn, such as another
  state or a save, comes before the next tick too.
- In `Loading(level)` no tick runs and the engine does not draw the world:
  the game's frame systems of `StateKind::Loading` draw its loading screen.
  The level loads a frame after the screen first shows, in place of the
  last, whose `Scope::Level` assets go, and once the asset server has no
  load pending the game goes on to `InGame` by itself. A level that does
  not load, or, in a release build, one whose texture failed to load,
  ends `App::run` with `nadir::Error::Level`, after a dialog.
- In `Paused` the ticks come, so that a pause menu's tick systems see the
  input, but the engine moves nothing, fires no trigger, finds no path,
  and holds the frames' time, which animators and animated tiles follow,
  and the sound of the effects and the ambience.

### Modes

A game that plays in more than one way, such as on a campaign map and in
battles, has modes of its own. They are the variants of an enum made with
`reflect_enum!`, and the game is in one of them while it plays, in `InGame`
and `Paused`:

```rust
use nadir::prelude::*;

nadir::scene::reflect_enum! {
    /// The ways to play.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Scene { Map, Battle }
}

impl Mode for Scene {}

/// The fleet reached an enemy this tick.
fn meet_the_enemy(world: &World, _tick: &Tick) {
    world.resource_mut::<Modes<Scene>>().set(Scene::Battle);
}

/// The ships of the battle, unless a save has them.
fn spawn_ships(_world: &World, change: &ModeChange<Scene>) {
    if change.restored {
        return;
    }
    // Spawn them here.
}

/// The battle's display, which stays behind the pause menu.
fn draw_hud(_world: &World, _frame: &Frame) {}

let app = App::new(Config::default())
    .add_mode(Scene::Map)
    .add_fixed_system_in_mode(Scene::Map, FixedStage::Gameplay, "meet_the_enemy", meet_the_enemy)
    .add_frame_system_in_mode(Scene::Battle, FrameStage::Ui, "draw_hud", draw_hud)
    .on_enter_mode(Scene::Battle, "spawn_ships", spawn_ships);
# let _ = app;
```

- `Modes::set` queues a change, which the engine makes between ticks, after
  the state's transition. The exit systems of the old mode run, then the
  enter systems of the new one. Those may ask for another mode or state, a save
  or a load. The engine makes it before the next tick, so a replay meets it at
  the same tick, whatever its frames. After 32 changes in a row, as where two
  modes ask for each other, it logs a warning, and leaves the next until after
  another tick or the end of the frame.
- A tick system added for a mode stops in a pause, and a frame system added
  for one goes on, so what the mode draws stays on the screen.
- Each play starts in the mode given to `App::add_mode`: after the main menu,
  and in each level. To start a level in another mode, set the mode in the tick
  that asks for `GameState::Loading`. That is for this level alone: the mode is
  forgotten if the game leaves the loading. The modes begin once the game is in
  `InGame`, so a game with no menu starts there, with
  `StateMachine::new(GameState::InGame)`.
- A save keeps the mode. The enter systems of a mode that a save brings are
  told so by `ModeChange::restored`, as the save has what they would spawn.
- A change of mode ends a `FastForward`, so that a battle starts in real time.
- A game has one enum of modes, of up to 32.

### Groups

While a battle is fought, its campaign map has to wait: nothing on it may move,
show, sound or bump into the battle's ships, and it has to go on as it was once
the battle is over. Each entity is in a group, and the resource `Groups` stops a
group, hides it, or puts it to sleep, which is both:

```rust
use nadir::prelude::*;

nadir::scene::reflect_enum! {
    /// The ways to play.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Scene { Map, Battle }
}

impl Mode for Scene {}

/// The battle's entities. The map's are in the main group, as every entity is
/// that has no `Group`.
const BATTLE: Group = Group(1);

/// The map falls asleep, and the arena loads beside it.
fn begin_battle(world: &World, change: &ModeChange<Scene>) {
    if change.restored {
        // The save has both as they were.
        return;
    }
    let mut groups = world.resource_mut::<Groups>();
    groups.sleep(Group::MAIN);
    groups.load_level_into("arena", BATTLE);
}

/// The battle's entities and its arena go, and the map wakes.
fn end_battle(world: &World, _change: &ModeChange<Scene>) {
    let mut groups = world.resource_mut::<Groups>();
    groups.unload(BATTLE);
    groups.wake(Group::MAIN);
}

/// How much fuel a ship has left.
struct Fuel(f32);
impl Component for Fuel {}

/// Each ship burns fuel, unless its group is stopped.
fn burn(world: &World, tick: &Tick) {
    let groups = EntityGroups::new(world);
    for (ship, fuel) in world.write::<Fuel>().iter_mut() {
        if groups.is_running(ship) {
            fuel.0 -= 0.5 * tick.dt;
        }
    }
}

let app = App::new(Config::default())
    .add_mode(Scene::Map)
    .on_enter_mode(Scene::Battle, "begin_battle", begin_battle)
    .on_exit_mode(Scene::Battle, "end_battle", end_battle)
    .add_fixed_system(FixedStage::Gameplay, "burn", burn);
# let _ = app;
```

- An entity without a `Group` is in that of its `Parent`, and else in the main
  one, `Group::MAIN`. So a ship's turrets sleep with their ship.
- The engine's systems pass over what is stopped or hidden. The game's own meet
  every entity, and ask `EntityGroups` about each, as `burn` does, or run only in
  the mode that the entities belong to. The docs of `Groups` say what each part of
  the engine does with a stopped group, and with a hidden one.
- A level that a system asks for loads before the next tick, and its textures show
  a frame or more later. During setup, `App::load_level_into` loads one at once.
- One tile grid is in use at a time: that of the lowest-numbered group that runs
  and has one. If the groups of two levels with walls run at the same time, the
  log warns that only the first one's count.
- A save keeps which groups are stopped or hidden, and the level of each group,
  so a game saved in a battle loads into it, with its map asleep.
- The level of a new game replaces the main group's alone, and leaves the groups
  as they are. So put them right as the battle's mode ends, as `end_battle` does.
  The mode's exit systems also run when the player leaves a battle for the main
  menu.

### Saves

The resource `Saves` saves the game into a slot, a file in the game's
data folder (on Linux `~/.local/share/<game>/saves/<slot>.ksav`), and
loads it back. Only entities with a `SaveId` are saved, with their
components of the types registered as saved: of the engine's,
`Transform`, `Player`, `Facing`, `Parent`, `TimeScale` and `Group`, and a game's
own through `App::register_saved_component`. A level's entities have ids of their
own, which the cook makes from their LDtk instance ids; a game gives the
entities it spawns ids from the `SaveIds` resource.

```rust
use nadir::prelude::*;

/// The person reached the save point this tick.
fn save_point(world: &World, _tick: &Tick) {
    world.resource_mut::<Saves>().save("slot1");
}

/// "Continue" on the main menu.
fn continue_game(world: &World, _tick: &Tick) {
    world.resource_mut::<Saves>().load("slot1");
}

/// How each went: a load a tick later, a save once its file is written.
fn tell_the_player(world: &World, _frame: &Frame) {
    for event in world.resource::<Events<SaveEvent>>().frame_events() {
        if let SaveEvent::Loaded { from_backup: Some(why), .. } = event {
            // The last save was damaged, and the one before it loaded.
            let _ = why;
        }
    }
}
# let _ = (save_point, continue_game, tell_the_player);
```

The engine makes a save or a load after the tick that asked, before any
transition the tick queued. One that an enter or exit system asks for comes
once its state or mode has changed, so an autosave as a battle begins has the
battle's ships. None can be made while a level loads: ask for a save of the
level that the game leaves in the tick that asks for the next one.

A load goes through `Loading` of the save's level. Once the game enters
`InGame` and its enter systems have run, the save replaces every entity with a
`SaveId`. Then the enter systems of the save's mode run, if the game has
[modes](#modes). A load gives the saved entities new `Entity` values: keep
their `SaveId`s across one.

A save can take seconds to reach the disk while other programs keep it busy.
So while `App::run` runs, a thread writes the file, and the game goes on:

- `SaveEvent::Saved` comes in the first tick after the file is on the disk. By
  then the game may be paused or in its main menu, so run the system that
  hears of saves in every state. Which tick it comes in differs from one run
  to the next, so let nothing that a replay must repeat depend on it.
- The slot has its new save at once: until the file is written, a load of the
  slot restores the save from memory. If the slot is saved again meanwhile,
  one event comes, about the later save.
- As the game ends, the window closes, and `App::run` returns once every save
  is written, however long that takes. A game that is killed, or that ends
  itself with `std::process::exit`, loses the saves that are not written yet,
  and each of their slots keeps the save it had.
- If the player starts the game again before the last run has written its
  saves, the new run finds the save before until then, and writes its own after
  them. The runs take turns by the lock of `saves.lock`, an empty file in the
  game's data folder.

### Logs and errors

Log with `nadir::log::{error, warn, info, debug, trace}`. Records go to
standard error, and `App::run` also writes them to `nadir.log` in the
game's logs folder, keeping the last three runs' files beside it. On Linux
that folder is `$XDG_DATA_HOME/<game>` (`~/.local/share/<game>` by
default), on Windows `%LOCALAPPDATA%\<studio>\<game>`, and on macOS
`~/Library/Logs/<game>`. If the file cannot be opened, the game goes on
without it.

While `App::run` runs, a thread writes the file, and another writes standard
error unless it is a terminal, so a busy disk never holds up a frame that
logs. `App::run` waits for them before it returns, for up to 30 s, and so does
a panic. A game that is killed can lose the lines of its last moments. So can
one that ends itself with `std::process::exit`: call `nadir::log::flush`
first. If the disk falls more than 1 MiB of lines behind, about 10,000, the
next ones are left out of the file, and a line in their place says how many
are missing.

`App::run` returns a `nadir::Error` when the window cannot open, the
renderer cannot start, a frame cannot be drawn, or the level of the
`Loading` state cannot be loaded. It logs the error and
shows it to the player first: on standard error on Linux, and in a message
box on Windows or an alert on macOS.

`App::run` also sets a panic hook as it starts, and keeps the one set
before it, which runs first. Each of the process's first 8 panics from
then on, on any thread, writes a crash report into `crashes` in the game's
data folder, on Linux `~/.local/share/<game>/crashes`, named after the
time: the panic's message and place, the backtrace in full, with each
frame's address, the engine's version, the program with its target and the
address it was loaded at (on Linux and Windows; macOS says it is unknown,
for now), the system, the GPU, and the log's last 200 records, the message
and each record cut to 4 KiB; a later panic gets none, and the first of
them logs that. The load address lets a tool find each frame in the
program's symbols, as `cargo xtask symbolicate`, in Nadir's repository,
does for the programs of Nadir's Linux and Windows releases. On Windows, a
crash that no panic reports, such as an access violation or a stack
overflow, writes a crash dump (a minidump, `crashes/<time>.dmp`) of every
thread's stack, with the report's head as its comment, then ends the game
without Windows Error Reporting; the next launch tells of it as of a
report. A panic that ends `App::run` is shown to the player once the
window has closed, with where its report is, or why it has none, and the
next launch tells the player of the reports written since the last. A
panic in the game's setup, before `App::run`, gets no report.

### Replays

`nadir::input::InputRecorder` records the game's `ActionState` tick by
tick, from a tick system, and `App::play_replay` plays a recording in place
of the live input. `App::world_hash` hashes the reflected components. After
the same ticks of the same replay, from the same start, it is the same
however the frames fell, as long as frame systems change no reflected
component and spawn or despawn nothing, and tick systems decide nothing by
what frames set, by whether an asset has loaded, by when a save's event
comes, or by the pointer or the wheel.

What a game's UI changes by the pointer or typed text, such as an item
dropped into a slot, replays as a player command: a value of the game's
own type, implementing `nadir::PlayerCommand`, sent through the
`PlayerCommands` resource that `App::add_player_commands` adds. A
recorder made by `InputRecorder::with_commands` writes each tick's
commands with its actions, and while a replay plays, its commands take
the place of those sent live.

## Cooking assets

The engine loads cooked assets. `nadir-cook` makes them from source files:

```bash
cargo install nadir-cook
nadir-cook assets cooked
```

`nadir-cook [--force] SOURCE OUT` cooks the files below `SOURCE` into
`OUT`:

- Each folder's PNG images, Aseprite exports and BMFont fonts go into an
  atlas named after the folder, its group: pages `atlas/<group>_<n>.qoi`
  and the index `atlas/<group>.kbj`, with each font's glyphs in
  `atlas/<font>.font.kbj`. `sprites/hero.png` is the sprite
  `sprites/hero` in the group `sprites`. An `atlas.jsonc` in a folder can
  name another group, and an image directly in `SOURCE` is an error.
- An Aseprite export is the JSON of
  `aseprite -b hero.aseprite --sheet hero.png --data hero.json --format json-array --list-tags --list-slices`;
  its tags become the sprite's clips, and its slices named boxes and points.
- A sidecar `<name>.sprite.jsonc` beside an image can cut it into frames,
  set its pivot, or make it a tile set: `{ "tiles": [16, 16] }`. Beside an
  image or an export, it can also name points and shapes on the sprite's
  frames, in pixels from the pivot:
  `{ "points": [ { "name": "hand", "at": [4, -9] } ] }`. A shape can be
  traced from the pixels too:
  `{ "shapes": [ { "name": "hull", "trace": {} } ] }`.
- Each JSONC file below `data/` becomes `data/<name>.kbj`; a prefab,
  `data/prefabs/<name>.jsonc`, is checked as one.
- Each LDtk 1.5.3 project, `.ldtk`, with its `.ldtkl` level files, becomes
  a level file of each level, `levels/<name>.klvl`, whose entities spawn
  the prefabs of their names.
- Each WAV below `audio/` becomes a sound: `audio/sfx/step.wav` the sound
  file `audio/sfx/step.kpcm`, and one below `audio/music/` a QOA track,
  `audio/music/field.qoa`; a sidecar `<name>.sound.jsonc` can set its
  format, its rate and whether it loops.
- Every file above goes into one pack too, `game.kpak`, each file of the
  same bytes stored once, compressed where that makes it smaller.

A job whose files did not change since the last cook into `OUT` is skipped,
unless `--force`. Point `Config::assets` at `OUT`. A build without `dev`
reads the pack there when there is one, and the loose files otherwise, so
a release of the game needs only `game.kpak`; a pack that does not open
fails every load, with its error. A build with `dev` reads the loose
files. `App::load_level`
loads a level file into the world, its prefabs with it. A cooked font is
`nadir::render::Font`: `Font::load_now_in` loads it with its atlas and
pages, and a system pushes texts into `RenderFrame::texts`, drawn in the
world (M7.2), or into `RenderFrame::ui` with the UI's sprites, drawn on the
window after it (M7.3). The engine has no asset type for the other data files yet.

## Features

- `dev`: for development builds.
  - The assets are the loose files of `Config::assets`, not its pack.
  - A texture that failed to load shows a placeholder, a magenta and black
    checker, rather than nothing.
  - The global allocator counts allocations. The resource `FrameAllocs`
    holds what the last frame allocated, and `nadir::thread_alloc_counts`
    and `nadir::process_alloc_counts` give the counts so far. With it on,
    no other crate in the program may declare a `#[global_allocator]`.
  - `App::run` reloads what changes while it runs: the loaded files, such
    as those `cargo xtask cook --watch` cooks again, and the engine's
    shaders. A texture draws its new texels behind its handle; an atlas's
    clips are replaced by name; a prefab is replaced in the
    `PrefabLibrary`; the current level is made again, and so is that of each
    group, behind the handles
    of its assets, tile layers and clips, its entities spawned anew; and a
    shader rebuilds its program. Whatever fails to reload is logged, and
    what it would replace stays. What the game copied out of an asset
    itself, such as an atlas's regions, does not change.
    `App::offscreen` never reloads.
  - The debug UI shows the windows of `App::add_debug_window` and the
    engine's: the stats overlay on F1, the inspector on F2, the profiler
    on F3, the debug drawing on F4, with the game's overlays of
    `App::add_debug_overlay` beside the engine's, and the console on the
    backtick, with F5 to F7 for the game's time, on top of the game's own
    speed. The `DebugDraw` resource,
    which the game draws its overlays with, exists only with `dev`.
    nadir-core's `profile` feature is on, so each system and the engine's
    steps record their scopes, which the profiler keeps for the last 300
    frames, with the GPU's time over each frame's drawing, which the
    renderer times in `App::run`; its "Write trace" button writes them,
    from `App::run`, to `trace-<time>.json` beside the log file.

- `diagnostics`: for demo builds, which Nadir's studio runs.
  - A release build otherwise: the assets are the pack, and nothing of
    `dev` is in it but the placeholders and the allocation count.
  - The assets are read from the folder in the environment variable
    `NADIR_ASSETS`, when it is set and not empty, in place of
    `Config::assets`: Nadir's studio points it at the project's cooked
    files.
  - A texture that failed to load shows its placeholder, as with `dev`, and
    the global allocator counts allocations, for the metrics.
  - `App::run` writes, on the game's standard output, a line of JSON for
    each of the log's records, for each second's metrics (frame and tick
    times, entities, draw calls, sprites, voices, allocations), and for
    what each of the engine's checks found that second: the first fault,
    its entity, and how many. It reads the studio's settings, which turn
    checks and their categories on and off and set the log's levels, from
    the game's standard input. Its threads never hold the game up: a
    record with no room is dropped and counted.
  - The game may print on its standard output too: what `println!` writes
    goes out between those lines, and the studio passes over it. Print
    nothing before `App::run`, as the studio stops a demo whose output
    starts with anything but the channel's first line. Finish each line
    you print, as a record written after half a line is lost with it. The
    studio shows the log and the standard error (`eprintln!`), so use
    those for what you want to see there. Leave the standard input to the
    engine: a read of the game's own would never return.
  - `App::add_diagnostic` adds the game's own checks, and
    `App::connect_diagnostics` connects the checks to channels of a
    test's or a tool's, as `nadir::diagnostics` describes.

Turn them on from your game's own features, so that a release build leaves
them out:

```toml
[dependencies]
nadir_engine = "0.5"

[features]
dev = ["nadir_engine/dev"]
diagnostics = ["nadir_engine/diagnostics"]
```

```bash
cargo run --features dev
```

## Platforms

- **Linux:** everything above works, under X11, or under Wayland through
  XWayland. Drawing needs OpenGL 3.3, through EGL, and sound ALSA's
  `libasound.so.2`, whose `default` device a sound server, PipeWire or
  PulseAudio, usually provides.
- **Windows** 10 and later: drawing works as on Linux, and needs OpenGL
  3.3, through WGL (Windows' own OpenGL interface). Sound plays through
  WASAPI to the default output device, and to the new default once that
  one is lost (roadmap task M6.4). Gamepads are read through XInput: Xbox
  pads and pads that act as one, four at most, each of the Xbox family,
  with no Guide button (M8.2).
- **macOS:** a game builds, and the engine's tests pass, but its window
  stays empty: there is no OpenGL context there yet (M2.7). `App::run` logs
  the error and runs the game without drawing, and so without reloading;
  `App::offscreen` returns the error. Nor is there audio output yet (M6.5):
  `App::run` logs that, and the game is silent. Gamepads are not read there
  yet (M8.3).
- Call `App::run` on the main thread: macOS opens windows only there.

## The sandbox

The repository's sandbox game is the full example, and the one each
feature is built for. Its
[`main.rs`](https://github.com/jabbott-iii/Nadir/blob/main/games/sandbox/src/main.rs)
has a main menu, a pause menu and settings, among them controls to rebind;
a tile map with animated water and flowers, loaded behind a loading
screen; a person cooked from an Aseprite export who walks and collides, a
camera that follows them, guards who walk their rounds and chase them, a
pack that hunts them down a flow field, stress scenes of thousands of
sprites and colliders, recorded and replayed input, and frames drawn with
no window for the demo page. To run it:

```bash
git clone https://github.com/jabbott-iii/Nadir.git
cd Nadir
cargo xtask cook
cargo run -p sandbox
```

## Documentation

- API reference: https://docs.rs/nadir_engine
- Design: https://github.com/jabbott-iii/Nadir/blob/main/docs/01-architecture.md
  (the main loop, stages and threads) and
  https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/ecs.md
- The engine: https://github.com/jabbott-iii/Nadir

## License

Apache License 2.0: see [LICENSE](LICENSE) and [NOTICE](NOTICE).
