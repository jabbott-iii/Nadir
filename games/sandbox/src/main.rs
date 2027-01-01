// Copyright 2026 Joseph Anthony Abbott III
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! The sandbox game. It drives the Nadir engine's requirements.
//!
//! It opens at its main menu (`menus.rs`): Play, Settings and Quit, or,
//! once the field has been saved, Continue, New game, Settings and Quit.
//! Play and New game load the field afresh behind a loading screen, and
//! Continue loads its save. Escape, the pad's Start, or the
//! Pause button that shows at the top-right while the mouse moves, pauses
//! it: Resume, Settings, Main menu and Quit. Settings has the display's
//! fullscreen and vsync, each sound bus's volume, and the controls, whose
//! rows rebind the walk's keys and stick and the pause to the next press
//! (`controls.rs`). Every menu works with the keys, a gamepad or the mouse
//! alone; the settings last until the game ends.
//!
//! A person walks a field, the LDtk level `assets/levels/field.ldtk`,
//! cooked to `levels/field.klvl` with its prefabs, which the game's loading
//! state loads: grass, paths, flowers and rippling water, walled in
//! stone, with tall walls, trees and rocks to walk behind and in front of. They are moved with WASD,
//! the arrow keys or a gamepad's left stick, walk in a cycle of four frames facing the way they
//! go, collide with the walls, the water, the trees and the rocks, and the
//! camera follows them. Their steps sound where their feet come down, the
//! pond's water laps, and the music crossfades from the north's tune to
//! the south's as they go south past the tall walls of row 36, and back
//! (`footsteps`, `field`). Three red guards walk their rounds, and chase
//! the person when they see them, along paths the engine finds; a violet
//! pack in the south-west hunts them down a flow field while they are in
//! the south, and goes home when they leave (`enemies.rs`). They stop
//! beside the person, and the person walks through them.
//!
//! The field is a level to finish (`level.rs`). Eight gems lie about it,
//! each found as the person walks over it; finding the last opens the
//! gate in the south wall, and walking out through it wins, which the
//! main menu's win page says. Two save points save the game as the person
//! steps onto one. A guard or the pack that catches the person sends them
//! back to where they last saved, or to the start if they have not. The
//! top-left corner counts the gems left, and a line at the bottom says
//! what just happened.
//!
//! Once a second it logs how fast the simulation ticks and the frames
//! come, how long the ticks take, and what was drawn; with the `dev`
//! feature, also how often the frames allocated. Close the window to quit.
//!
//! - `--fps N`: at most `N` frames a second; 0 for no limit (default 60)
//! - `--no-vsync`: do not wait for the display's refresh
//! - `--schedule serial|parallel`: runs the systems one after another (the
//!   default), or at the same time where they use different data, on a
//!   worker thread for each core but one (ADR-0128). The game goes the same
//!   either way, so a replay recorded under one plays under the other
//! - `--scene NAME`: `field` (the default); `stress-sprites`, where 10,000
//!   people walk about in view on a lawn of grass sprites (`stress.rs`); or
//!   `stress-entities`, where 5,000 people jostle in a maze of walls
//!   (`stress_entities.rs`)
//! - `--record FILE`: records the input, tick after tick, into a replay,
//!   hashing the world each frame, which slows the frames; it starts in the
//!   field's loading, with no main menu, as `--replay` and `--capture` do
//! - `--replay FILE`: plays a replay in place of the keys, then lets them
//!   take over; pass the scene it was recorded in
//! - `--headless`, with `--replay`: plays it with no window and no sound,
//!   as fast as it runs, then quits
//! - `--capture DIR`: draws 10 seconds of the scene offscreen, with no
//!   window and no sound, and writes the frames into `DIR`, for the demo page
//!   (`capture.rs`). In the field the person walks a tour, unless
//!   `--replay` plays a replay.
//! - `--debug-panic`, with `dev` only: panics two seconds in, on purpose,
//!   so that the engine writes a crash report, into `crashes` in the
//!   game's data folder (on Linux `~/.local/share/Sandbox/crashes`), and
//!   says where; the next launch says so again
//! - `--debug-crash`, with `dev` only: overflows its stack two seconds in,
//!   on purpose, a crash that no panic reports. On Windows the engine
//!   writes a crash dump into `crashes` in the game's data folder
//!   (`%LOCALAPPDATA%\Nadir\Sandbox\crashes`), which the next launch tells
//!   of; Linux and macOS keep such a crash themselves
//!
//! The menus' pixel font and the white image their boxes are drawn of are
//! `assets/fonts/`, which `make_font.py`, beside `src/`, made; their colors
//! and sizes are `assets/data/ui/menu.jsonc`.
//!
//! The sprites are cooked (`assets/sprites/`, cooked by `cargo xtask cook`
//! into one atlas): they are read from `assets` beside the executable, as
//! the demo page's download has them, or else from the workspace's
//! `target/cooked`. Without `dev` they are read from the cook's pack there,
//! `game.kpak`, which is all the download and the release files hold; with
//! it, from the loose files of `target/cooked` (ADR-0041). The sprites'
//! clips are the tags of their Aseprite exports: the person's,
//! `assets/sprites/person.json`, and the gem's, the gate's and the save
//! point's, which `make_sprites.py`, beside `src/`, made. The sounds are
//! cooked too, and
//! read from the same place, from the WAVs of `assets/audio/` that
//! `make_sounds.py`, beside `src/`, made; one that does not load is
//! logged, and the game goes on without it.
//!
//! A recording, when its window is closed, and its replay each log their
//! ticks and the world's hash after them (`replay.rs`); a recording whose
//! file failed logs how many ticks reached it.
//!
//! With `dev` (`cargo dev`), F8 shows and hides a debug window: a note to
//! type, what the last frame drew, and where each entity is, in a list
//! that scrolls. It drags by its title bar, collapses, resizes from its
//! corner, and keeps its place across runs, in `debug_ui.jsonc` in the
//! game's settings folder (on Linux `~/.config/Sandbox`). F1 and F3 show
//! the engine's stats overlay and profiler, whose "Write trace" writes a
//! Chrome trace beside the log file (on Linux `~/.local/share/Sandbox`).
//! F2 shows the inspector: the entities, filtered by number or component;
//! the components of the one clicked, which it outlines in the field, to
//! edit, add or remove; and "Save as prefab", which writes
//! `prefabs/<name>.jsonc` beside the log file.
//!
//! With `dev`, the game also reloads what changes while it runs
//! (ADR-0043). Run `cargo xtask cook --watch` beside it, and an edit to
//! `assets/` shows in the window within a second: a sprite's pixels, the
//! person's clips in `assets/sprites/person.json`, a prop's prefab in
//! `assets/data/prefabs/`, or the field in `assets/levels/field.ldtk`,
//! which is made again with its props, the person walking on where they
//! were. So does an edit to the engine's shaders in
//! `crates/render/shaders/`. The stress scenes' crowds walk their clips,
//! which are found again by name, but their grass, walls, trees and rocks
//! copied their regions out of the atlas at setup, so one of those moved
//! in the atlas is drawn from its old place there until the sandbox starts
//! again. An edit made while
//! `--record` records changes the world mid-run, so a replay of the
//! recording does not reach the hashes it logged.

mod capture;
mod controls;
mod enemies;
#[cfg(test)]
mod golden;
mod level;
mod map;
mod menus;
mod replay;
mod stress;
mod stress_entities;

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;
use std::{env, fmt};

use nadir::assets::Asset;
use nadir::cli::Args;
use nadir::log::{info, warn};
use nadir::prelude::*;

fn main() -> Result<(), Box<dyn Error>> {
    let options = Options::parse(Args::from_env())?;
    let config = config(&options);
    if options.headless {
        info!(
            "sandbox: scene {}, a replay with no window",
            options.scene.name()
        );
    } else {
        info!(
            "sandbox: scene {}, at most {} frames a second, vsync {}",
            options.scene.name(),
            config
                .frame_rate_limit
                .filter(|&fps| fps > 0)
                .map_or("unlimited".to_string(), |fps| fps.to_string()),
            if options.vsync { "on" } else { "off" }
        );
    }
    // A recording, a replay and a capture start in the game, with no menu
    // to play (`Start`).
    let start = if options.scene == Scene::Field
        && options.record.is_none()
        && options.replay.is_none()
        && options.capture.is_none()
    {
        Start::Menu
    } else {
        Start::Playing
    };
    let mut app = game(App::new(config), options.scene, start)?;
    // With no access, so that they go down on the thread that runs the app.
    if options.debug_panic {
        app = app.add_fixed_system(FixedStage::Gameplay, "debug_panic", debug_panic);
    }
    if options.debug_crash {
        app = app.add_fixed_system(FixedStage::Gameplay, "debug_crash", debug_crash);
    }
    let mut recording = None;
    if let Some(path) = &options.record {
        let (recorded, session) = replay::record(app, path)?;
        app = recorded;
        recording = Some(session);
    }
    if let Some(path) = &options.replay {
        app = replay::play(app, path)?;
    }
    let result = if let Some(dir) = &options.capture {
        capture::capture(app, options.scene, dir, options.replay.is_none())
    } else if options.headless {
        replay::headless(app).map(|_| ())
    } else {
        app.run().map_err(Into::into)
    };
    if let Some(recording) = recording {
        recording.report();
    }
    result
}

/// The cooked assets: `assets` beside the executable, where the demo
/// page's download and the release files have their pack (ADR-0029,
/// ADR-0041), or else the workspace's `target/cooked`, where
/// `cargo xtask cook` puts them.
fn assets() -> PathBuf {
    let beside = env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("assets")));
    match beside {
        Some(dir) if dir.is_dir() => dir,
        _ => COOKED.into(),
    }
}

/// The workspace's cooked assets.
const COOKED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/cooked");

/// The engine's configuration for `options`: the parallel schedule comes
/// with a worker for each core but one, and the serial one with none.
fn config(options: &Options) -> Config {
    Config {
        title: "Sandbox".into(),
        game: "Sandbox".into(),
        frame_rate_limit: Some(options.fps.unwrap_or(60)),
        vsync: options.vsync,
        assets: assets(),
        threads: match options.schedule {
            ScheduleMode::Serial => Workers::default(),
            ScheduleMode::Parallel => Workers::Auto,
        },
        schedule: options.schedule,
        ..Config::default()
    }
}

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
struct Options {
    fps: Option<u32>,
    vsync: bool,
    schedule: ScheduleMode,
    scene: Scene,
    record: Option<PathBuf>,
    replay: Option<PathBuf>,
    headless: bool,
    capture: Option<PathBuf>,
    debug_panic: bool,
    debug_crash: bool,
}

impl Options {
    /// Reads the options from `args`.
    ///
    /// # Errors
    ///
    /// If an option's value is missing or wrong, an argument is left over,
    /// or two options do not go together.
    fn parse(mut args: Args) -> Result<Self, Box<dyn Error>> {
        let fps: Option<u32> = args.parsed("--fps")?;
        let vsync = !args.flag("--no-vsync");
        let schedule = match args.value("--schedule")?.as_deref() {
            None | Some("serial") => ScheduleMode::Serial,
            Some("parallel") => ScheduleMode::Parallel,
            Some(name) => {
                return Err(
                    format!("there is no schedule `{name}`: try `serial` or `parallel`").into(),
                );
            }
        };
        let scene = match args.value("--scene")? {
            None => Scene::Field,
            Some(name) => Scene::from_name(&name).ok_or_else(|| {
                format!(
                    "there is no scene `{name}`: try `field`, `stress-sprites` or `stress-entities`"
                )
            })?,
        };
        let record = args.value("--record")?.map(PathBuf::from);
        let replay = args.value("--replay")?.map(PathBuf::from);
        let headless = args.flag("--headless");
        let capture = args.value("--capture")?.map(PathBuf::from);
        // Left to `finish` to refuse without `dev`.
        let debug_panic = cfg!(feature = "dev") && args.flag("--debug-panic");
        let debug_crash = cfg!(feature = "dev") && args.flag("--debug-crash");
        // `cargo dev` ends in `--` already, so `cargo dev -- --fps 144` would
        // pass the options as positionals: refuse them rather than ignore them.
        if let Some(extra) = args.finish()?.first() {
            return Err(format!("unexpected argument `{extra}`").into());
        }
        if record.is_some() && replay.is_some() {
            return Err("`--record` and `--replay` do not go together".into());
        }
        if headless && replay.is_none() {
            return Err("`--headless` plays a replay: give one with `--replay FILE`".into());
        }
        if headless && (fps.is_some() || !vsync) {
            return Err("`--headless` draws no frames: leave out `--fps` and `--no-vsync`".into());
        }
        if capture.is_some() && (headless || record.is_some()) {
            return Err(
                "`--capture` draws with no window: leave out `--headless` and `--record`".into(),
            );
        }
        if capture.is_some() && (fps.is_some() || !vsync) {
            return Err(
                "`--capture` draws a frame a tick: leave out `--fps` and `--no-vsync`".into(),
            );
        }
        if debug_panic && (headless || capture.is_some()) {
            return Err(
                "`--debug-panic` checks the crash report, which the game writes only in \
                        its window: leave out `--headless` and `--capture`"
                    .into(),
            );
        }
        if debug_crash && (headless || capture.is_some()) {
            return Err(
                "`--debug-crash` checks the crash dump, which the game writes only in its \
                 window: leave out `--headless` and `--capture`"
                    .into(),
            );
        }
        if debug_panic && debug_crash {
            return Err("`--debug-panic` and `--debug-crash` do not go together".into());
        }
        Ok(Self {
            fps,
            vsync,
            schedule,
            scene,
            record,
            replay,
            headless,
            capture,
            debug_panic,
            debug_crash,
        })
    }
}

/// What the sandbox shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    /// The person among trees and rocks.
    Field,
    /// 10,000 people walking about in view, on a lawn of grass sprites with
    /// ten trees and rocks: the field as it was before its map of tiles.
    StressSprites,
    /// 5,000 people jostling in a maze of walls.
    StressEntities,
}

impl Scene {
    /// The scene of a `--scene` name.
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "field" => Some(Scene::Field),
            "stress-sprites" => Some(Scene::StressSprites),
            "stress-entities" => Some(Scene::StressEntities),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Scene::Field => "field",
            Scene::StressSprites => "stress-sprites",
            Scene::StressEntities => "stress-entities",
        }
    }
}

/// What the player does: the gameplay's actions, which the controls menu
/// rebinds, then the menus' own (`menus.rs`), which keep their keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// Walk: WASD, the arrow keys or a gamepad's left stick.
    Move,
    /// Pause, and resume: Escape, or the pad's Start (Menu, Options, +).
    Pause,
    /// The menus' focus up, down, left and right: the arrows, WASD, the
    /// d-pad and the left stick.
    Up,
    Down,
    Left,
    Right,
    /// The menus' choice: Enter, Space or the pad's `A` (the bottom face
    /// button).
    Confirm,
    /// Back a menu: Escape, Backspace or the pad's `B` (the right face
    /// button).
    Back,
    /// The menus' click: the left mouse button.
    Click,
}

impl ActionSet for Act {
    const ALL: &'static [Self] = &[
        Act::Move,
        Act::Pause,
        Act::Up,
        Act::Down,
        Act::Left,
        Act::Right,
        Act::Confirm,
        Act::Back,
        Act::Click,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn name(self) -> &'static str {
        [
            "move", "pause", "up", "down", "left", "right", "confirm", "back", "click",
        ][self as usize]
    }

    fn kind(self) -> ActionKind {
        match self {
            Act::Move => ActionKind::Axis2,
            _ => ActionKind::Button,
        }
    }
}

/// The sandbox's bindings, as it starts: the controls menu rebinds
/// [`Act::Move`] and [`Act::Pause`] from these, and "Defaults" brings them
/// back.
///
/// # Errors
///
/// None: every binding fits its action. It returns the error a binding
/// that did not fit would give.
fn actions() -> Result<ActionMap<Act>, nadir::input::InputError> {
    let mut map = ActionMap::<Act>::new()?;
    let keys = |up, down, left, right| Binding::KeyComposite2 {
        up,
        down,
        left,
        right,
    };
    let half = |axis, sign| Binding::PadAxis { axis, sign };
    let (negative, positive) = (AxisSign::Negative, AxisSign::Positive);
    map.bind(Act::Move, 0, keys(Key::W, Key::S, Key::A, Key::D))?;
    map.bind(
        Act::Move,
        1,
        keys(Key::Up, Key::Down, Key::Left, Key::Right),
    )?;
    map.bind(Act::Move, 2, Binding::PadStick(Stick::Left))?;
    map.bind(Act::Pause, 0, Binding::Key(Key::Escape))?;
    map.bind(Act::Pause, 1, Binding::PadButton(GamepadButton::Start))?;
    let directions = [
        (
            Act::Up,
            Key::Up,
            Key::W,
            GamepadButton::DPadUp,
            GamepadAxis::LeftY,
            negative,
        ),
        (
            Act::Down,
            Key::Down,
            Key::S,
            GamepadButton::DPadDown,
            GamepadAxis::LeftY,
            positive,
        ),
        (
            Act::Left,
            Key::Left,
            Key::A,
            GamepadButton::DPadLeft,
            GamepadAxis::LeftX,
            negative,
        ),
        (
            Act::Right,
            Key::Right,
            Key::D,
            GamepadButton::DPadRight,
            GamepadAxis::LeftX,
            positive,
        ),
    ];
    for (action, arrow, letter, pad, axis, sign) in directions {
        map.bind(action, 0, Binding::Key(arrow))?;
        map.bind(action, 1, Binding::Key(letter))?;
        map.bind(action, 2, Binding::PadButton(pad))?;
        map.bind(action, 3, half(axis, sign))?;
    }
    map.bind(Act::Confirm, 0, Binding::Key(Key::Enter))?;
    map.bind(Act::Confirm, 1, Binding::Key(Key::Space))?;
    map.bind(Act::Confirm, 2, Binding::PadButton(GamepadButton::A))?;
    map.bind(Act::Confirm, 3, Binding::Key(Key::NumpadEnter))?;
    map.bind(Act::Back, 0, Binding::Key(Key::Escape))?;
    map.bind(Act::Back, 1, Binding::Key(Key::Backspace))?;
    map.bind(Act::Back, 2, Binding::PadButton(GamepadButton::B))?;
    map.bind(Act::Click, 0, Binding::MouseButton(MouseButton::Left))?;
    Ok(map)
}

/// Where the game starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Start {
    /// At the main menu, from `Boot`: the field in its window.
    Menu,
    /// Playing: loading the field, which recordings, replays and captures
    /// start in, so that they play no menu; or, in the stress scenes, which
    /// have no level and no menus, in the game.
    Playing,
}

/// How fast the person walks, in pixels a second: two a tick.
const SPEED: f32 = 120.0;

/// Where the person starts: where their feet are.
const PLAYER_START: Vec2 = Vec2::new(240.0, 160.0);

/// A step every this many ticks while the person walks: two in the
/// walk's 400 ms, as a foot comes down in its first frame and its third.
const STEP_TICKS: u32 = 12;

/// The clips of a person, the tags of their Aseprite export: standing, and
/// walking. `move_player` plays them, and the crowds walk from their own
/// points of the walk.
#[derive(Clone, Copy, Debug)]
struct Gait {
    stand: Handle<Clip>,
    walk: Handle<Clip>,
    /// How long the walk lasts, once through.
    cycle: Duration,
}

/// The cooked atlas of `assets/sprites/`.
const ATLAS: &str = "atlas/sprites.kbj";

/// The cooked sound of a step, `assets/audio/sfx/step.wav`.
const STEP: &str = "audio/sfx/step.kpcm";

/// The cooked sounds of the field: the pond's water, a loop, and the tunes
/// of its north and its south.
const POND: &str = "audio/ambience/pond.kpcm";
const NORTH: &str = "audio/music/north.qoa";
const SOUTH: &str = "audio/music/south.qoa";

/// The sprites, from the cooked atlas [`ATLAS`]: every one on its first
/// page, but for the tile set, which has its own.
struct Sprites {
    /// The person: standing, then the four frames of a walk, each a cell of
    /// 12 × 20 trimmed to its pixels (`assets/sprites/person.json`, an
    /// export in Aseprite's format).
    person: [Region; 5],
    /// The person's clips.
    gait: Gait,
    tree: Region,
    rock: Region,
    grass: Region,
    /// The tile set of the field and of the maze.
    tiles: TileSet,
}

/// A frame of a sprite of the atlas, and a [`Sprite`] of it in its page's
/// texture, placed by its sprite's pivot.
#[derive(Clone, Copy, Debug)]
struct Region {
    frame: AtlasFrame,
    sprite: Sprite,
}

impl Region {
    /// The texture of its page.
    fn texture(&self) -> Handle<Texture> {
        self.sprite.texture
    }
}

impl Sprites {
    /// Loads the atlas from the cooked assets, now, its pages in the
    /// background, as the textures they are, and adds its clips to the
    /// app's [`Clips`].
    ///
    /// # Errors
    ///
    /// If the atlas is not there, or is not `assets/` as it is now cooked:
    /// a sprite or a clip the sandbox draws is missing, or the tile set is
    /// not the map's 8 × 4. The error says to cook the assets.
    fn load(app: &App) -> Result<Self, Box<dyn Error>> {
        let mut server = app.world().resource_mut::<AssetServer>();
        let cook = "run `cargo xtask cook` to cook `assets/` into `target/cooked`";
        let atlas = server
            .load_now::<Atlas>(ATLAS, &mut FinalizeCtx::new())
            .map_err(|error| {
                format!("the sprites, `{ATLAS}`, cannot be loaded: {error}; {cook}")
            })?;
        let atlas = server.get(atlas).cloned().ok_or("the atlas did not load")?;
        let pages = atlas.load_pages(&mut server, nadir::assets::Scope::Global);
        let stale = |what: &str| format!("`{ATLAS}` is not `assets/` as it is now: {what}; {cook}");
        let sprite = |name: &str| {
            atlas
                .sprite(name)
                .ok_or_else(|| stale(&format!("it has no `{name}`")))
        };
        let region = |name: &str, index: usize| -> Result<Region, String> {
            let sprite = sprite(name)?;
            let missing = || stale(&format!("`{name}` has no frame {index}"));
            let frame = *sprite.frame(index).ok_or_else(missing)?;
            let texture = *pages.get(frame.page()).ok_or_else(missing)?;
            let drawn = Sprite::from_atlas(texture, sprite, index).ok_or_else(missing)?;
            Ok(Region {
                frame,
                sprite: drawn,
            })
        };
        let person = [0, 1, 2, 3, 4].map(|index| region("sprites/person", index));
        let person = person.into_iter().collect::<Result<Vec<_>, _>>()?;
        // The clips, each frame placed by its own trimmed size and pivot.
        let mut clips = app.world().resource_mut::<Clips>();
        clips
            .add_atlas(&atlas, &pages)
            .map_err(|error| format!("the clips of `{ATLAS}` cannot be added: {error}"))?;
        let clip = |name: &str| {
            clips
                .find(name)
                .ok_or_else(|| stale(&format!("it has no clip `{name}`")))
        };
        let walk = clip("sprites/person/walk")?;
        let gait = Gait {
            stand: clip("sprites/person/stand")?,
            walk,
            cycle: clips.get(walk).map_or(Duration::ZERO, Clip::duration),
        };
        let tiles = sprite("sprites/tiles")?;
        let tiles = tiles
            .frames()
            .first()
            .and_then(|frame| pages.get(frame.page()))
            .and_then(|&page| tiles.tile_set(page))
            .filter(|set| (set.columns, set.rows) == (map::COLUMNS, map::ROWS))
            .ok_or_else(|| stale("its tile set is not the map's 8 × 4 tiles"))?;
        Ok(Self {
            person: person
                .try_into()
                .map_err(|_| stale("the person does not have 5 frames"))?,
            gait,
            tree: region("sprites/tree", 0)?,
            rock: region("sprites/rock", 0)?,
            grass: region("sprites/grass", 0)?,
            tiles,
        })
    }
}

/// A thing that does not move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prop {
    Tree,
    Rock,
}

/// The tile layer a scene draws, and its clear color, which shows outside
/// it.
struct Ground {
    tiles: Handle<TileLayer>,
    outside: Color,
}

/// What the once-a-second report counts.
struct Report {
    stopwatch: Stopwatch,
    rate: TickRate,
    ticks: u64,
    frames: u64,
    frames_reported: u64,
    /// The ticks timed since the last report, how long they took, and the
    /// longest of them ([`TickStats`]).
    timed_ticks: u32,
    tick_time: Duration,
    longest_tick: Duration,
}

/// The person's steps, which `footsteps` sounds.
struct Footsteps {
    /// The sound of a step, unless it did not load.
    sound: Option<Handle<Sound>>,
    /// The ticks the person has moved since their last step, below
    /// [`STEP_TICKS`]: a step sounds at 0, as it is again when they stop.
    phase: u32,
    /// The steps taken, whether or not their sound loaded.
    steps: u64,
}

/// Sets the game up on `app`: its sprites, sounds, actions, entities and
/// systems.
///
/// # Errors
///
/// If the cooked sprites cannot be loaded ([`Sprites::load`]), or the
/// action map cannot be made.
fn game(app: App, scene: Scene, start: Start) -> Result<App, Box<dyn Error>> {
    let sprites = Sprites::load(&app)?;
    let step = load_sound(&app, STEP, "the person's steps are silent");

    let app = app
        .add_actions(actions()?)
        .insert_resource(Report {
            stopwatch: Stopwatch::start(),
            rate: TickRate::default(),
            ticks: 0,
            frames: 0,
            frames_reported: 0,
            timed_ticks: 0,
            tick_time: Duration::ZERO,
            longest_tick: Duration::ZERO,
        })
        .insert_resource(Footsteps {
            sound: step,
            phase: 0,
            steps: 0,
        })
        .add_fixed_system_in_with(
            StateKind::InGame,
            FixedStage::Gameplay,
            "move_player",
            move_player,
            Access::new()
                .reads_resource::<ActionState<Act>>()
                .reads_resource::<level::Play>()
                .reads_resource::<Gait>()
                .reads::<Player>()
                .writes::<Velocity>()
                .writes::<Facing>()
                .writes::<Animator>(),
        )
        .add_fixed_system_with(
            FixedStage::Cleanup,
            "count_ticks",
            count_ticks,
            Access::new().writes_resource::<Report>(),
        )
        .add_fixed_system_with(
            FixedStage::Cleanup,
            "footsteps",
            footsteps,
            Access::new()
                .reads_resource::<AssetServer>()
                .reads::<Player>()
                .reads::<Transform>()
                .reads::<PrevTransform>()
                .writes_resource::<Footsteps>()
                .writes_resource::<Audio>(),
        )
        // With no access, so that it runs on the thread that runs the app,
        // whose allocations it counts under `dev`.
        .add_frame_system(FrameStage::Ui, "report", report);
    #[cfg(feature = "dev")]
    let app = app
        .insert_resource(AllocTally::default())
        .insert_resource(DebugNote::default())
        .add_debug_window(Key::F8, "Sandbox", DEBUG_WINDOW, debug_window);
    let app = match scene {
        Scene::Field => field(app, &sprites, start)?,
        Scene::StressSprites => stress::add(app, &sprites),
        Scene::StressEntities => stress_entities::add(app, &sprites),
    };
    // The stress scenes have no level and no menus: they play from the
    // start.
    let app = match scene {
        Scene::Field => app,
        Scene::StressSprites | Scene::StressEntities => {
            app.insert_resource(StateMachine::new(GameState::InGame))
        }
    };
    Ok(app.insert_resource(sprites))
}

/// Loads the cooked sound or track at `path` now, so that it can play from
/// the first tick. One that does not load is logged, with what is
/// `without` it, and the game goes on without it.
fn load_sound<T: Asset>(app: &App, path: &str, without: &str) -> Option<Handle<T>> {
    let mut server = app.world().resource_mut::<AssetServer>();
    match server.load_now(path, &mut FinalizeCtx::new()) {
        Ok(sound) => Some(sound),
        Err(error) => {
            warn!(
                "`{path}` cannot be loaded: {error}; {without}; run `cargo xtask cook` to cook \
                 `assets/` into `target/cooked`"
            );
            None
        }
    }
}

/// A collider at the feet: a box of `half` half-extents, whose bottom edge
/// is the entity's position, on `layer`, colliding with `mask`.
fn at_feet(half: Vec2, layer: LayerMask, mask: LayerMask) -> Collider {
    Collider(nadir::collision::Collider {
        offset: Vec2::new(0.0, -half.y),
        layer,
        mask,
        ..nadir::collision::Collider::solid(Shape::Aabb { half })
    })
}

/// The names of the collision layers, bit by bit: [`map::WORLD`], then
/// [`map::PEOPLE`], as the field's prefabs and grid name them.
const COLLISION_LAYERS: [&str; 2] = ["World", "People"];

/// The field's size, in pixels: 64 × 48 tiles of 16.
const FIELD: Vec2 = Vec2::new(1024.0, 768.0);

/// Where the south begins, down the field: at the tall walls of row 36,
/// whose gap the path goes through.
const SOUTH_TOP: f32 = 576.0;

/// The middle of the pond, where its water is heard from.
const POND_AT: Vec2 = Vec2::new(560.0, 112.0);

/// The field's level: `assets/levels/field.ldtk`, cooked to
/// `levels/field.klvl`.
const FIELD_LEVEL: &str = "field";

/// What the field spawns of its own, beside its level's entities, each
/// time it is played ([`spawn_field`]), and those it spawned.
struct Field {
    /// The person as they are drawn, which the enemies are drawn as,
    /// tinted.
    person: Sprite,
    /// The pond's water, and the north's and the south's music, unless they
    /// did not load.
    pond: Option<Handle<Sound>>,
    north: Option<Handle<Music>>,
    south: Option<Handle<Music>>,
    /// The entities spawned since the field was last cleared, but the
    /// person, whom a load spawns anew.
    spawned: Vec<Entity>,
}

/// The field, on the game states: from the main menu (`start`
/// [`Start::Menu`]) or straight into the loading of the level `field`
/// ([`FIELD_LEVEL`]). The loading loads the level, its ground, grid, tall
/// walls, trees and rocks, gems, save points and gate; then the game, as
/// it enters, spawns the person, the camera on them, the field's sound,
/// the music of the north and the south, which crossfades from one to the
/// other as the camera crosses [`SOUTH_TOP`], and the pond's water, and its
/// enemies, the guards and the pack ([`spawn_field`]). The gems, the gate,
/// the saves and the catches are `level.rs`'s, and the menus `menus.rs`'s.
///
/// # Errors
///
/// If the person's prefab, the gate's clips or the menus' font cannot be
/// loaded: it says to cook the assets. A level that does not load ends the
/// game with the engine's dialog.
fn field(app: App, sprites: &Sprites, start: Start) -> Result<App, Box<dyn Error>> {
    let app = app.collision_layers(&COLLISION_LAYERS);
    let pond = load_sound::<Sound>(&app, POND, "the pond is silent");
    let north = load_sound::<Music>(&app, NORTH, "the north has no music");
    let south = load_sound::<Music>(&app, SOUTH, "the south has no music");
    // A trunk or a rock, which the level spawns, stops the person at its
    // foot, so that they are drawn behind it when they walk into it from
    // above, and in front of it from below.
    let mut person = sprites.person[0].sprite;
    person.layer = 1;
    let first = match start {
        Start::Menu => GameState::Boot,
        Start::Playing => GameState::Loading(LevelId::new(FIELD_LEVEL)),
    };
    let app = level::add(enemies::add(app))?
        .insert_resource(Field {
            person,
            pond,
            north,
            south,
            spawned: Vec::new(),
        })
        .insert_resource(sprites.gait)
        .insert_resource(StateMachine::new(first))
        .on_enter(StateKind::InGame, "spawn_field", spawn_field)
        .on_enter(StateKind::MainMenu, "clear_field", clear_field)
        .on_enter(StateKind::Loading, "clear_field", clear_field)
        .add_fixed_system_in_with(
            StateKind::InGame,
            FixedStage::Gameplay,
            "nav_grid",
            enemies::nav_grid,
            Access::new()
                .reads_resource::<Collisions>()
                .reads::<Transform>()
                .reads::<Velocity>()
                .reads::<Collider>()
                .writes_resource::<enemies::NavGrid>()
                .writes_resource::<Navigation>(),
        )
        .add_fixed_system_in_with(
            StateKind::InGame,
            FixedStage::Gameplay,
            "guards",
            enemies::guards,
            Access::new()
                .reads_resource::<Collisions>()
                .reads_resource::<enemies::NavGrid>()
                .reads_resource::<Gait>()
                .reads::<Player>()
                .reads::<Transform>()
                .writes_resource::<Navigation>()
                .writes::<enemies::Guard>()
                .writes::<Velocity>()
                .writes::<Facing>()
                .writes::<Animator>(),
        )
        .add_fixed_system_in_with(
            StateKind::InGame,
            FixedStage::Gameplay,
            "pack",
            enemies::pack,
            Access::new()
                .reads_resource::<enemies::NavGrid>()
                .reads_resource::<Gait>()
                .reads::<Player>()
                .reads::<Transform>()
                .reads::<enemies::PackMember>()
                .writes_resource::<enemies::Pack>()
                .writes::<Velocity>()
                .writes::<Collider>()
                .writes::<Facing>()
                .writes::<Animator>(),
        )
        .add_frame_system_with(
            FrameStage::Camera,
            "follow_camera",
            follow_camera,
            follow_camera_access(),
        );
    menus::add(app)
}

/// As the game enters from the loading, with the level loaded: spawns the
/// person of their prefab, with their collider at their feet
/// ([`level::spawn_person`]), the music's areas and the pond's water, then
/// the enemies, in that order, so that the level's entities and these keep
/// the ids they had when the field was set up before the game states. A
/// load that waits for the level then puts the saved person in place of
/// the new one. Back from the pause, it spawns nothing.
fn spawn_field(world: &World, transition: &Transition) {
    if !matches!(transition.from, Some(GameState::Loading(_))) {
        return;
    }
    let gait = *world.resource::<Gait>();
    let mut field = world.resource_mut::<Field>();
    let mut commands = world.commands();
    level::spawn_person(world, &mut commands);
    for (music, top, bottom) in [
        (field.north, 0.0, SOUTH_TOP),
        (field.south, SOUTH_TOP, FIELD.y),
    ] {
        if let Some(music) = music {
            let half = Vec2::new(FIELD.x, bottom - top) * 0.5;
            let area = commands
                .spawn()
                .with(Transform::at(Vec2::new(half.x, top + half.y)))
                .with(MusicArea::new(music, half))
                .id();
            field.spawned.push(area);
        }
    }
    if let Some(pond) = field.pond {
        let mut water = AudioEmitter::looped(pond);
        water.params.volume = 0.5;
        let pond = commands
            .spawn()
            .with(Transform::at(POND_AT))
            .with(water)
            .id();
        field.spawned.push(pond);
    }
    // Last, so that everything before them keeps its id.
    let person = field.person;
    enemies::spawn(world, person, &gait, &mut field.spawned);
}

/// As the game enters the main menu or the loading: despawns what
/// [`spawn_field`] spawned, and each entity with a save id that is not the
/// level's, the person, whom a load may have spawned anew, so that nothing
/// of the last play walks on behind the menu, and the next play starts
/// afresh. The level's own entities stay until the next level replaces
/// them.
fn clear_field(world: &World, _transition: &Transition) {
    let mut field = world.resource_mut::<Field>();
    let mut commands = world.commands();
    for entity in field.spawned.drain(..) {
        commands.despawn(entity);
    }
    let level = world.resource::<nadir::CurrentLevel>();
    for (entity, _) in world.read::<SaveId>().iter() {
        if !level.entities().contains(&entity) {
            commands.despawn(entity);
        }
    }
}

/// The person, at [`PLAYER_START`], drawn as `sprite`, standing as `gait`
/// stands, facing right: spawned with `commands`, to add more to.
fn spawn_player<'w>(
    commands: &mut Commands<'w>,
    sprite: Sprite,
    gait: &Gait,
) -> nadir::ecs::EntityCommands<'w> {
    commands
        .spawn()
        .with(Player)
        .with(Transform::at(PLAYER_START))
        .with(Velocity::default())
        .with(sprite)
        .with(Animator::new(gait.stand))
        .with(Facing::Right)
}

/// Walks the person by the `Move` action, faces them the way they go, and
/// plays their walk while they go, or has them stand: they stand, too,
/// while the field's enemies have caught them (`level.rs`).
fn move_player(world: &World, _tick: &Tick) {
    let caught =
        world.contains_resource::<level::Play>() && world.resource::<level::Play>().is_caught();
    let direction = if caught {
        Vec2::ZERO
    } else {
        world.resource::<ActionState<Act>>().axis2(Act::Move)
    };
    let gait = world.resource::<Gait>();
    let players = world.read::<Player>();
    let mut velocities = world.write::<Velocity>();
    let mut facings = world.write::<Facing>();
    let mut animators = world.write::<Animator>();
    for (player, _) in players.iter() {
        if let Some(velocity) = velocities.get_mut(player) {
            velocity.0 = direction * SPEED;
        }
        // The art is drawn from the side: going up or down, they keep the
        // way they faced.
        if direction.x != 0.0
            && let Some(facing) = facings.get_mut(player)
        {
            *facing = if direction.x < 0.0 {
                Facing::Left
            } else {
                Facing::Right
            };
        }
        if let Some(animator) = animators.get_mut(player) {
            animator.play(if direction == Vec2::ZERO {
                gait.stand
            } else {
                gait.walk
            });
        }
    }
}

/// The tick that `--debug-panic` panics at, and `--debug-crash` crashes at:
/// two seconds in, after the first of the reports that the log has once a
/// second.
const DEBUG_PANIC_TICK: u64 = 2 * nadir::TICK_HZ as u64;

/// Panics at [`DEBUG_PANIC_TICK`], for `--debug-panic`: the engine then
/// writes a crash report.
fn debug_panic(_world: &World, tick: &Tick) {
    if tick.index == DEBUG_PANIC_TICK {
        panic!(
            "--debug-panic: a panic on purpose, at tick {DEBUG_PANIC_TICK}, to check the crash report"
        );
    }
}

/// Overflows the stack at [`DEBUG_PANIC_TICK`], for `--debug-crash`: a
/// crash that no panic reports, which the engine writes a crash dump of on
/// Windows.
fn debug_crash(_world: &World, tick: &Tick) {
    if tick.index == DEBUG_PANIC_TICK {
        let depth = overflow(0);
        // Not reached: the stack overflows first.
        warn!("--debug-crash: the stack did not overflow, {depth}");
    }
}

/// Calls itself until the stack overflows, for `--debug-crash`. Each call
/// keeps 4 KiB on the stack, and adds to what the next returns, so the
/// calls cannot become a loop.
fn overflow(depth: u64) -> u64 {
    let frame = std::hint::black_box([depth; 512]);
    if std::hint::black_box(depth < u64::MAX) {
        overflow(depth + 1).wrapping_add(frame[511])
    } else {
        frame[0]
    }
}

fn count_ticks(world: &World, _tick: &Tick) {
    world.resource_mut::<Report>().ticks += 1;
}

/// Sounds a step at the person's feet as a foot comes down: in the first
/// tick that moves them, and every [`STEP_TICKS`] after while they keep
/// moving, every other step a little lower. Held against a wall, they do
/// not move, and make no sound.
fn footsteps(world: &World, _tick: &Tick) {
    let mut footsteps = world.resource_mut::<Footsteps>();
    let player = world.read::<Player>().entities().first().copied();
    let transforms = world.read::<Transform>();
    let previous = world.read::<PrevTransform>();
    // Where this tick took them, if it moved them from where it started.
    let moved = player.and_then(|player| {
        let feet = transforms.get(player)?.position;
        (previous.get(player)?.0.position != feet).then_some(feet)
    });
    let Some(feet) = moved else {
        footsteps.phase = 0;
        return;
    };
    if footsteps.phase == 0 {
        if let Some(sound) = footsteps.sound {
            let params = PlayParams {
                volume: 0.6,
                pitch: if footsteps.steps.is_multiple_of(2) {
                    1.0
                } else {
                    0.94
                },
                ..PlayParams::default()
            };
            let assets = world.resource::<AssetServer>();
            world
                .resource::<Audio>()
                .play_at(&assets, sound, feet, params);
        }
        footsteps.steps += 1;
    }
    footsteps.phase = (footsteps.phase + 1) % STEP_TICKS;
}

/// Where this frame draws `entity`: `alpha` of the way from where it was
/// at the start of the last tick to where that tick left it.
fn drawn_position(world: &World, entity: Entity, alpha: f32) -> Option<Vec2> {
    let current = world.read::<Transform>().get(entity)?.position;
    let previous = world.read::<PrevTransform>().get(entity).copied();
    Some(previous.map_or(current, |previous| previous.0.position.lerp(current, alpha)))
}

/// Centers the view on the person, where this frame draws them.
fn follow_camera(world: &World, frame: &Frame) {
    let player = world.read::<Player>().entities().first().copied();
    if let Some(position) = player.and_then(|player| drawn_position(world, player, frame.alpha)) {
        world.resource_mut::<RenderFrame>().camera.position = position;
    }
}

/// What [`follow_camera`] reads and writes.
fn follow_camera_access() -> Access {
    Access::new()
        .reads::<Player>()
        .reads::<Transform>()
        .reads::<PrevTransform>()
        .writes_resource::<RenderFrame>()
}

/// The scene's tile layer, under everything, and its clear color around it.
fn draw_tiles(world: &World, _frame: &Frame) {
    let ground = world.resource::<Ground>();
    let mut out = world.resource_mut::<RenderFrame>();
    out.clear = ground.outside;
    out.tile_layers.push(TileLayerDraw::new(ground.tiles));
}

/// Where the sandbox's debug window shows the first time, in the debug
/// UI's units (feature `dev`).
#[cfg(feature = "dev")]
const DEBUG_WINDOW: Rect = Rect::new(Vec2::new(16.0, 16.0), Vec2::new(256.0, 196.0));

/// A note typed into the sandbox's debug window (feature `dev`).
#[cfg(feature = "dev")]
#[derive(Default)]
struct DebugNote(String);

/// The sandbox's debug window, which F8 shows and hides (feature `dev`): a
/// note to type, what the last frame drew, and where each entity is, a
/// list that scrolls.
#[cfg(feature = "dev")]
fn debug_window(world: &World, ui: &mut nadir::debug::Ui<'_>) {
    ui.text_input("Note", &mut world.resource_mut::<DebugNote>().0);
    let stats = *world.resource::<FrameStats>();
    ui.label(format_args!(
        "drawn: {} sprites, {} tiles",
        stats.sprites, stats.tiles
    ));
    ui.separator();
    let players = world.read::<Player>();
    for (entity, transform) in world.read::<Transform>().iter() {
        let who = if players.get(entity).is_some() {
            "player"
        } else {
            "entity"
        };
        let at = transform.position;
        ui.label(format_args!("{who} {entity:?}: ({:.0}, {:.0})", at.x, at.y));
    }
}

/// How often the frames allocated since the last report (feature `dev`).
#[cfg(feature = "dev")]
#[derive(Default)]
struct AllocTally {
    /// Allocations in the frames since the last report.
    since_report: u64,
    /// What the last report's own log line allocated: the log allocates
    /// until its ring of records is full. It is not the frames' doing, so
    /// it is taken back out.
    report_line: u64,
}

/// The allocation part of a report: nothing without the `dev` feature.
struct Allocations(Option<u64>);

impl fmt::Display for Allocations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(count) => write!(f, "; allocated {count} times since the last report"),
            None => Ok(()),
        }
    }
}

/// How long the ticks took, for a report: the mean and the longest, in
/// milliseconds.
struct TickTimes {
    ticks: u32,
    time: Duration,
    longest: Duration,
}

impl fmt::Display for TickTimes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ticks == 0 {
            return write!(f, "no tick ran");
        }
        let mean = self.time.as_secs_f64() * 1000.0 / f64::from(self.ticks);
        let longest = self.longest.as_secs_f64() * 1000.0;
        write!(f, "a tick took {mean:.2} ms, {longest:.2} ms at most")
    }
}

/// Logs the tick and frame rates, how long the ticks took, and what was
/// drawn, once a second.
fn report(world: &World, _frame: &Frame) {
    // The last frame's allocations, read in this one.
    #[cfg(feature = "dev")]
    let mut tally = {
        let mut tally = world.resource_mut::<AllocTally>();
        let last = world.resource::<nadir::FrameAllocs>().0.allocations;
        let report_line = std::mem::take(&mut tally.report_line);
        tally.since_report += last.saturating_sub(report_line);
        tally
    };
    let mut report = world.resource_mut::<Report>();
    report.frames += 1;
    let ticked = *world.resource::<TickStats>();
    report.timed_ticks += ticked.ticks;
    report.tick_time += ticked.time;
    report.longest_tick = report.longest_tick.max(ticked.longest);
    let elapsed = report.stopwatch.elapsed();
    let ticks = report.ticks;
    let since = report.rate.reported_at;
    if let Some(rate) = report.rate.sample(elapsed, ticks) {
        let frames = report.frames - report.frames_reported;
        report.frames_reported = report.frames;
        let fps = frames as f64 / (elapsed - since).as_secs_f64();
        let times = TickTimes {
            ticks: std::mem::take(&mut report.timed_ticks),
            time: std::mem::take(&mut report.tick_time),
            longest: std::mem::take(&mut report.longest_tick),
        };
        let stats = *world.resource::<FrameStats>();
        #[cfg(feature = "dev")]
        let (allocations, before) = (
            Allocations(Some(std::mem::take(&mut tally.since_report))),
            nadir::thread_alloc_counts(),
        );
        #[cfg(not(feature = "dev"))]
        let allocations = Allocations(None);
        info!(
            "tick rate: {:.2} Hz over the last second, {:.2} Hz since the start \
             ({} ticks in {:.1} s); {times}; {fps:.1} frames a second; drawn: {} sprites \
             in {} batches, {} not ready, {} tiles in {} chunks{allocations}",
            rate.recent_hz,
            rate.average_hz,
            rate.ticks,
            rate.elapsed.as_secs_f64(),
            stats.sprites,
            stats.batches,
            stats.skipped,
            stats.tiles,
            stats.chunks
        );
        #[cfg(feature = "dev")]
        {
            tally.report_line = nadir::thread_alloc_counts().since(before).allocations;
        }
    }
}

/// How often the tick rate is reported.
const REPORT_INTERVAL: Duration = Duration::from_secs(1);

/// Measures the tick rate against real time.
#[derive(Debug, Default)]
struct TickRate {
    /// When the last report was made, since the start.
    reported_at: Duration,
    /// How many ticks had run by then.
    reported_ticks: u64,
}

/// One measurement of the tick rate.
#[derive(Debug, PartialEq)]
struct RateReport {
    /// The rate since the report before this one.
    recent_hz: f64,
    /// The rate since the start.
    average_hz: f64,
    /// All the ticks so far.
    ticks: u64,
    /// The time since the start.
    elapsed: Duration,
}

impl TickRate {
    /// Takes the time since the start and the ticks run so far. Returns a
    /// report if [`REPORT_INTERVAL`] has passed since the last one.
    fn sample(&mut self, elapsed: Duration, ticks: u64) -> Option<RateReport> {
        let since_report = elapsed.checked_sub(self.reported_at)?;
        if since_report < REPORT_INTERVAL {
            return None;
        }
        let recent_ticks = ticks.saturating_sub(self.reported_ticks);
        let report = RateReport {
            recent_hz: recent_ticks as f64 / since_report.as_secs_f64(),
            average_hz: ticks as f64 / elapsed.as_secs_f64(),
            ticks,
            elapsed,
        };
        self.reported_at = elapsed;
        self.reported_ticks = ticks;
        Some(report)
    }
}

#[cfg(test)]
mod tests {
    use nadir::audio::{AudioConfig, Mixer};

    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// One tick's length, as a frame: it runs one tick.
    pub(crate) const TICK: Duration = Duration::from_nanos(16_666_667);

    #[test]
    fn nothing_is_reported_within_the_first_second() {
        let mut rate = TickRate::default();
        assert_eq!(rate.sample(Duration::ZERO, 0), None);
        assert_eq!(rate.sample(500 * MS, 30), None);
        assert_eq!(rate.sample(999 * MS, 59), None);
    }

    #[test]
    fn a_report_comes_once_a_second_with_both_rates() {
        let mut rate = TickRate::default();
        let first = rate.sample(1000 * MS, 60);
        let expected = RateReport {
            recent_hz: 60.0,
            average_hz: 60.0,
            ticks: 60,
            elapsed: 1000 * MS,
        };
        assert_eq!(first, Some(expected));
        // Not again until a second after that report.
        assert_eq!(rate.sample(1016 * MS, 61), None);
        assert_eq!(rate.sample(1999 * MS, 119), None);

        // A slow second: 30 ticks. The average covers both seconds.
        let second = rate.sample(2000 * MS, 90);
        let expected = RateReport {
            recent_hz: 30.0,
            average_hz: 45.0,
            ticks: 90,
            elapsed: 2000 * MS,
        };
        assert_eq!(second, Some(expected));
    }

    #[test]
    fn a_late_report_measures_the_time_that_really_passed() {
        let mut rate = TickRate::default();
        // The frame that reports came 250 ms late, and ticks kept running.
        let report = rate.sample(1250 * MS, 75);
        assert_eq!(report.map(|report| report.recent_hz), Some(60.0));
        // The next second is counted from that report.
        assert_eq!(rate.sample(2249 * MS, 134), None);
        let report = rate.sample(2250 * MS, 135);
        assert_eq!(report.map(|report| report.recent_hz), Some(60.0));
    }

    #[test]
    fn a_report_gives_the_mean_and_the_longest_tick() {
        let times = TickTimes {
            ticks: 4,
            time: 10 * MS,
            longest: 4 * MS,
        };
        assert_eq!(times.to_string(), "a tick took 2.50 ms, 4.00 ms at most");
        let none = TickTimes {
            ticks: 0,
            time: Duration::ZERO,
            longest: Duration::ZERO,
        };
        assert_eq!(none.to_string(), "no tick ran");
    }

    /// The field, set up as the game sets it, without a window.
    pub(crate) fn sandbox() -> App {
        scene(Scene::Field)
    }

    /// A scene, set up as the game sets it, without a window, from the
    /// workspace's cooked assets, and in the game: the field straight from
    /// its loading, as a recording starts it ([`Start::Playing`]), after
    /// the frames with no tick that load it ([`in_game`]).
    pub(crate) fn scene(scene: Scene) -> App {
        scene_under(scene, ScheduleMode::Serial)
    }

    /// Both schedules, for the tests of what must be the same under each.
    pub(crate) const SCHEDULES: [ScheduleMode; 2] = [ScheduleMode::Serial, ScheduleMode::Parallel];

    /// [`scene`], under `schedule`: the parallel one with four workers,
    /// however many cores there are.
    pub(crate) fn scene_under(scene: Scene, schedule: ScheduleMode) -> App {
        let mut app = game(
            App::new(Config {
                assets: COOKED.into(),
                threads: match schedule {
                    ScheduleMode::Serial => Workers::Count(0),
                    ScheduleMode::Parallel => Workers::Count(4),
                },
                schedule,
                ..Config::default()
            }),
            scene,
            Start::Playing,
        )
        .unwrap_or_else(|error| panic!("the sandbox does not set up: {error}"));
        in_game(&mut app);
        app
    }

    /// [`scene`], drawn on a virtual image of `size`: large enough for the
    /// camera, wherever it follows the person, to see every sprite, so that
    /// extraction culls none.
    pub(crate) fn scene_seen_whole(scene: Scene, size: UVec2) -> App {
        let mut app = game(
            App::new(Config {
                assets: COOKED.into(),
                virtual_resolution: size,
                ..Config::default()
            }),
            scene,
            Start::Playing,
        )
        .unwrap_or_else(|error| panic!("the sandbox does not set up: {error}"));
        in_game(&mut app);
        app
    }

    /// Runs frames with no tick until the game is in `InGame`: the field's
    /// loading takes two, the first showing its screen, the second loading
    /// the level and entering the game, whose systems spawn the person and
    /// the rest. A stress scene is in the game from the first.
    pub(crate) fn in_game(app: &mut App) {
        for _ in 0..4 {
            app.update(Duration::ZERO, &[]);
            if app.world().resource::<StateMachine>().is(StateKind::InGame) {
                return;
            }
        }
        panic!(
            "not in the game after 4 frames: {}",
            app.world().resource::<StateMachine>().state()
        );
    }

    /// Keeps the once-a-second report quiet: it goes by the wall clock, and
    /// its log line allocates, which a count of a scene's frames leaves out
    /// as the game does (`AllocTally::report_line`).
    #[cfg(feature = "dev")]
    pub(crate) fn without_reports(app: &App) {
        app.world().resource_mut::<Report>().rate.reported_at = Duration::MAX;
    }

    /// The player.
    pub(crate) fn player(app: &App) -> Entity {
        let players = app.world().read::<Player>();
        assert_eq!(players.len(), 1, "one player");
        players.entities()[0]
    }

    pub(crate) fn position(app: &App, entity: Entity) -> Vec2 {
        let transforms = app.world().read::<Transform>();
        transforms.get(entity).expect("it has a Transform").position
    }

    /// The rate the tests hear at: the audio output's.
    pub(crate) const RATE: u32 = 48_000;

    /// The frames of sound in a tick, at [`RATE`].
    pub(crate) const BLOCK: usize = 800;

    /// A scene, as [`scene`] sets it up but with its buses at `volumes`,
    /// and its mixer, which the test renders itself.
    pub(crate) fn listening(scene: Scene, volumes: Volumes) -> (App, Mixer) {
        let config = Config {
            assets: COOKED.into(),
            volumes,
            ..Config::default()
        };
        let mut app = game(App::new(config), scene, Start::Playing)
            .unwrap_or_else(|error| panic!("the sandbox does not set up: {error}"));
        let mixer = app.take_mixer().expect("no frame has run");
        in_game(&mut app);
        (app, mixer)
    }

    /// Runs a frame of a tick with `events`, and adds the sound it sent to
    /// `out`: a tick's frames, stereo.
    pub(crate) fn hear(
        app: &mut App,
        mixer: &mut Mixer,
        events: &[nadir::Event],
        out: &mut Vec<f32>,
    ) {
        app.update(TICK, events);
        let start = out.len();
        out.resize(start + BLOCK * 2, 0.0);
        mixer.render(&mut out[start..], 2, RATE);
    }

    /// A sound heard among silence.
    #[derive(Debug)]
    pub(crate) struct Heard {
        /// The tick it began in, counted from the first in `out`.
        pub(crate) tick: usize,
        /// The ticks it lasted.
        pub(crate) ticks: usize,
        /// How loud it was, left and right: the root mean square of its
        /// samples in those ticks.
        pub(crate) rms: [f32; 2],
    }

    /// The sounds in `out`, which holds a tick's frames of sound after
    /// each tick ([`hear`]): each run of ticks with any sound in it.
    pub(crate) fn sounds_in(out: &[f32]) -> Vec<Heard> {
        let silent = |tick: &[f32]| tick.iter().all(|&sample| sample == 0.0);
        let ticks: Vec<&[f32]> = out.chunks(BLOCK * 2).collect();
        let mut heard = Vec::new();
        let mut tick = 0;
        while tick < ticks.len() {
            if silent(ticks[tick]) {
                tick += 1;
                continue;
            }
            let start = tick;
            let mut squares = [0.0f64; 2];
            while tick < ticks.len() && !silent(ticks[tick]) {
                for frame in ticks[tick].as_chunks::<2>().0 {
                    for (square, &sample) in squares.iter_mut().zip(frame) {
                        *square += f64::from(sample).powi(2);
                    }
                }
                tick += 1;
            }
            let frames = ((tick - start) * BLOCK) as f64;
            heard.push(Heard {
                tick: start,
                ticks: tick - start,
                rms: squares.map(|sum| (sum / frames).sqrt() as f32),
            });
        }
        heard
    }

    /// How much louder on the right than on the left a sound is heard
    /// `offset` to the right of the listener: as `AudioConfig::default`
    /// pans, by the constant-power law, fully to one side 480 pixels away.
    pub(crate) fn balance(offset: f32) -> f32 {
        let pan = (offset / AudioConfig::default().pan_width).clamp(-1.0, 1.0);
        ((pan + 1.0) * std::f32::consts::FRAC_PI_4).tan()
    }

    /// Checks that each of `steps` was heard on the side of `listener` that
    /// the person's feet were on as it began, `feet` by tick, and by as
    /// much as they were to that side.
    #[track_caller]
    pub(crate) fn assert_panned(steps: &[Heard], feet: &[Vec2], listener: Vec2) {
        for step in steps {
            let offset = feet[step.tick].x - listener.x;
            let [left, right] = step.rms;
            assert_eq!(right > left, offset > 0.0, "{step:?} at {offset}");
            let ratio = right / left / balance(offset);
            assert!((ratio - 1.0).abs() < 1e-3, "{step:?} at {offset}: {ratio}");
        }
    }

    fn options(args: &[&str]) -> Result<Options, String> {
        Options::parse(Args::new(args.iter().copied())).map_err(|error| error.to_string())
    }

    #[test]
    fn the_command_line_records_or_replays_and_plays_headless_only_a_replay() {
        let plain = Options {
            fps: None,
            vsync: true,
            schedule: ScheduleMode::Serial,
            scene: Scene::Field,
            record: None,
            replay: None,
            headless: false,
            capture: None,
            debug_panic: false,
            debug_crash: false,
        };
        assert_eq!(options(&[]), Ok(Options { ..plain }));
        let recording = options(&["--record", "a.nrpl", "--scene", "stress-sprites"]);
        assert_eq!(
            recording,
            Ok(Options {
                record: Some("a.nrpl".into()),
                scene: Scene::StressSprites,
                fps: None,
                vsync: true,
                schedule: ScheduleMode::Serial,
                replay: None,
                headless: false,
                capture: None,
                debug_panic: false,
                debug_crash: false,
            })
        );
        let headless = options(&["--replay", "a.nrpl", "--headless"]).expect("valid");
        assert_eq!(
            (headless.replay, headless.headless),
            (Some("a.nrpl".into()), true)
        );
        let capture = options(&["--capture", "out", "--replay", "a.nrpl"]).expect("valid");
        assert_eq!(
            (capture.capture, capture.replay),
            (Some("out".into()), Some("a.nrpl".into()))
        );
        let refused = [
            (&["--headless"][..], "give one with `--replay FILE`"),
            (
                &["--capture", "out", "--replay", "a", "--headless"],
                "with no window",
            ),
            (&["--capture", "out", "--record", "a"], "with no window"),
            (&["--capture", "out", "--fps", "30"], "a frame a tick"),
            (&["--capture", "out", "--no-vsync"], "a frame a tick"),
            (&["--capture"], "--capture"),
            (&["--record", "a", "--replay", "b"], "do not go together"),
            (
                &["--replay", "a", "--headless", "--fps", "30"],
                "draws no frames",
            ),
            (
                &["--replay", "a", "--headless", "--no-vsync"],
                "draws no frames",
            ),
            (&["--record"], "--record"),
            (&["extra"], "unexpected argument `extra`"),
        ];
        for (args, why) in refused {
            let error = options(args).expect_err("refused");
            assert!(error.contains(why), "{args:?}: {error}");
        }
    }

    #[test]
    fn a_schedule_is_chosen_by_name_and_the_parallel_one_comes_with_workers() {
        for (args, schedule, threads) in [
            (&[][..], ScheduleMode::Serial, Workers::Count(0)),
            (
                &["--schedule", "serial"],
                ScheduleMode::Serial,
                Workers::Count(0),
            ),
            (
                &["--schedule", "parallel"],
                ScheduleMode::Parallel,
                Workers::Auto,
            ),
        ] {
            let options = options(args).expect("a schedule");
            assert_eq!(options.schedule, schedule, "{args:?}");
            let config = config(&options);
            assert_eq!((config.schedule, config.threads), (schedule, threads));
        }
        assert_eq!(
            options(&["--schedule", "both"]).expect_err("refused"),
            "there is no schedule `both`: try `serial` or `parallel`"
        );
        assert_eq!(
            options(&["--schedule"]).expect_err("refused"),
            "option `--schedule` needs a value"
        );
    }

    #[test]
    fn debug_panic_is_a_development_option_for_the_game_in_its_window() {
        let asked = options(&["--debug-panic"]);
        if cfg!(feature = "dev") {
            assert_eq!(asked.map(|options| options.debug_panic), Ok(true));
            for args in [
                &["--debug-panic", "--replay", "a", "--headless"][..],
                &["--debug-panic", "--capture", "out"],
            ] {
                let error = options(args).expect_err("refused");
                assert!(error.contains("only in its window"), "{args:?}: {error}");
            }
        } else {
            let error = asked.expect_err("refused without dev");
            assert!(error.contains("--debug-panic"), "{error}");
        }
        assert_eq!(options(&[]).map(|options| options.debug_panic), Ok(false));
    }

    #[test]
    fn debug_crash_is_a_development_option_for_the_game_in_its_window() {
        let asked = options(&["--debug-crash"]);
        if cfg!(feature = "dev") {
            assert_eq!(
                asked.map(|options| (options.debug_crash, options.debug_panic)),
                Ok((true, false))
            );
            for (args, why) in [
                (
                    &["--debug-crash", "--replay", "a", "--headless"][..],
                    "`--debug-crash` checks the crash dump, which the game writes only in its \
                     window: leave out `--headless` and `--capture`",
                ),
                (
                    &["--debug-crash", "--capture", "out"],
                    "`--debug-crash` checks the crash dump, which the game writes only in its \
                     window: leave out `--headless` and `--capture`",
                ),
                (
                    &["--debug-crash", "--debug-panic"],
                    "`--debug-panic` and `--debug-crash` do not go together",
                ),
            ] {
                assert_eq!(options(args).map(|_| ()), Err(why.to_string()), "{args:?}");
            }
        } else {
            let error = asked.expect_err("refused without dev");
            assert!(error.contains("--debug-crash"), "{error}");
        }
        assert_eq!(options(&[]).map(|options| options.debug_crash), Ok(false));
    }

    /// Before its tick, `--debug-crash` does nothing; at it, the stack
    /// overflows, which the engine's crash tests check in a child process.
    #[test]
    fn debug_crash_waits_two_seconds() {
        let world = World::new();
        let tick = |index| Tick {
            index,
            dt: 1.0 / nadir::TICK_HZ as f32,
        };
        debug_crash(&world, &tick(0));
        debug_crash(&world, &tick(DEBUG_PANIC_TICK - 1));
        debug_crash(&world, &tick(DEBUG_PANIC_TICK + 1));
    }

    #[test]
    fn debug_panic_panics_two_seconds_in() {
        let world = World::new();
        let tick = |index| Tick {
            index,
            dt: 1.0 / nadir::TICK_HZ as f32,
        };
        debug_panic(&world, &tick(0));
        debug_panic(&world, &tick(DEBUG_PANIC_TICK - 1));
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            debug_panic(&world, &tick(DEBUG_PANIC_TICK));
        }));
        let payload = caught.expect_err("a panic");
        let message = payload
            .downcast_ref::<String>()
            .expect("a formatted message");
        assert!(
            message.starts_with("--debug-panic: a panic on purpose"),
            "{message}"
        );
    }

    #[test]
    fn the_schedule_runs_the_games_systems_among_the_engines() {
        let printed: Vec<String> = sandbox()
            .schedule()
            .describe()
            .map(|system| system.to_string())
            .collect();
        // The engine's that move the world wait while paused, and those
        // that draw it while loading (ADR-0067); the field's play in the
        // game alone, and each menu in its state.
        assert_eq!(
            printed,
            [
                "tick  Input: nadir::snapshot [reads Transform, Sprite, Trail, Parent; writes PrevTransform]",
                "tick  Input: nadir::groups [reads Group, Parent, Groups, Transform, Collider, Hull; writes Collisions]",
                "tick  Input: nadir::saves [writes Saves, Events<SaveEvent>]",
                "tick  Input: nadir::jobs (conditional) [reads StateMachine; writes Jobs, Navigation]",
                "tick  Input: nadir::trails (conditional) [reads StateMachine, Group, Parent, Groups, Transform; writes Trail]",
                "tick  Gameplay: nadir::timers (conditional)",
                "tick  Gameplay: nadir::stat_expiry (conditional) [reads StateMachine, Events<TimerFired<StatExpiry>>; writes Stats]",
                "tick  Gameplay: move_player (conditional) [reads ActionState<Act>, Play, Gait, Player, StateMachine; writes Velocity, Facing, Animator]",
                "tick  Gameplay: nav_grid (conditional) [reads Collisions, Transform, Velocity, Collider, StateMachine; writes NavGrid, Navigation]",
                "tick  Gameplay: guards (conditional) [reads Collisions, NavGrid, Gait, Player, Transform, StateMachine; writes Navigation, Guard, Velocity, Facing, Animator]",
                "tick  Gameplay: pack (conditional) [reads NavGrid, Gait, Player, Transform, PackMember, StateMachine; writes Pack, Velocity, Collider, Facing, Animator]",
                "tick  Gameplay: main_menu (conditional) [reads ActionState<Act>, WindowSize, VirtualResolution, Gamepads, AssetServer, Events<SaveEvent>; writes Menus, StateMachine, Input, ActionMap<Act>, Saves, DisplaySettings, Volumes, Quit]",
                "tick  Gameplay: pause_menu (conditional) [reads ActionState<Act>, WindowSize, VirtualResolution, Gamepads, AssetServer, Events<SaveEvent>; writes Menus, StateMachine, Input, ActionMap<Act>, Saves, DisplaySettings, Volumes, Quit]",
                "tick  Gameplay: pause (conditional) [reads ActionState<Act>, Input, WindowSize, VirtualResolution; writes Menus, StateMachine]",
                "tick  Movement: nadir::steering (conditional) [reads StateMachine, Group, Parent, Groups, JobPool, Collisions, Dangers, Steering, Transform, Collider; writes Velocity, SteeringScratch]",
                "tick  Movement: nadir::movement (conditional) [reads StateMachine, Group, Parent, Groups, Collider, Hull, Velocity, TimeScale; writes Transform, Collisions]",
                "tick  PostMovement: nadir::parent_offsets (conditional) [reads StateMachine, Parent; writes Transform]",
                "tick  PostMovement: nadir::triggers (conditional) [reads StateMachine, Group, Parent, Groups, JobPool, Transform, Collider, Hull; writes Collisions, Events<TriggerEnter>, Events<TriggerExit>]",
                "tick  PostMovement: nadir::navigation (conditional) [reads StateMachine, Group, Parent, Groups, Collisions; writes Navigation, Jobs]",
                "tick  PostMovement: heed_saves [reads Events<SaveEvent>, AssetServer; writes Play, Audio]",
                "tick  PostMovement: play_field (conditional) [reads Events<SaveEvent>, Events<TriggerEnter>, AssetServer, Player, Transform, Gem, SavePoint, Gate, Guard, PackMember; writes Play, Saves, Menus, StateMachine, Audio, Collider, Animator]",
                "tick  Cleanup: count_ticks [writes Report]",
                "tick  Cleanup: footsteps [reads AssetServer, Player, Transform, PrevTransform; writes Footsteps, Audio]",
                "frame Animate: nadir::animate [reads Group, Parent, Groups, RenderFrame, Clips, Facing, TimeScale; writes AnimationClock, Animator, Sprite, Events<AnimationFinished>]",
                "frame Animate: nadir::particles [reads Group, Parent, Groups, RenderFrame, AssetServer, ParticleEmitter, Transform, PrevTransform; writes Particles]",
                "frame Camera: follow_camera [reads Player, Transform, PrevTransform; writes RenderFrame]",
                "frame Ui: report",
                "frame Ui: draw_hud (conditional) [reads Play, Menus, VirtualResolution, Gem, StateMachine; writes RenderFrame]",
                "frame Ui: menu_look [reads AssetServer; writes Menus]",
                "frame Ui: draw_main_menu (conditional) [reads Menus, StateMachine; writes RenderFrame]",
                "frame Ui: draw_pause_menu (conditional) [reads Menus, StateMachine; writes RenderFrame]",
                "frame Ui: draw_pause_button (conditional) [reads Menus, StateMachine; writes RenderFrame]",
                "frame Ui: loading_screen (conditional) [reads Menus, VirtualResolution, StateMachine; writes RenderFrame]",
                "frame Extract: nadir::sound [reads Group, Parent, Groups, RenderFrame, AssetServer, Transform, PrevTransform, AudioListener, AudioEmitter, MusicArea; writes Audio, AudioState, Tracked]",
                "frame Extract: nadir::extract_sprites (conditional) [reads StateMachine, Group, Parent, Groups, Sprite, Transform, PrevTransform; writes Culling, RenderFrame]",
                "frame Extract: nadir::extract_level (conditional) [reads StateMachine, Groups; writes CurrentLevel, RenderFrame]",
                "frame Extract: nadir::extract_particles (conditional) [reads StateMachine, Groups, AssetServer, Clips, Culling; writes Particles, RenderFrame]",
                "frame Extract: nadir::extract_trails (conditional) [reads StateMachine, Group, Parent, Groups, Culling, Trail, Transform, PrevTransform; writes TrailPoints, RenderFrame]",
            ]
        );
    }

    #[test]
    fn only_the_timers_and_the_report_declare_no_access_in_every_scene() {
        for name in [Scene::Field, Scene::StressSprites, Scene::StressEntities] {
            let app = scene(name);
            let alone: Vec<_> = app
                .schedule()
                .describe()
                .filter(|system| system.access.is_none())
                .map(|system| system.name)
                .collect();
            assert_eq!(alone, ["nadir::timers", "report"], "{name:?}");
        }
    }

    #[test]
    fn the_person_walks_two_pixels_a_tick_and_faces_the_way_they_go() {
        let mut app = sandbox();
        let player = player(&app);
        // Standing, they face right, as the art is drawn.
        let facing = app.world().read::<Facing>().get(player).copied();
        assert_eq!(facing, Some(Facing::Right));
        let press = nadir::Event::Key {
            key: Key::A,
            pressed: true,
            repeat: false,
        };
        app.update(TICK, &[press]);
        assert_eq!(position(&app, player) - PLAYER_START, Vec2::new(-2.0, 0.0));
        let world = app.world();
        let previous = world.read::<PrevTransform>().get(player).copied();
        assert_eq!(previous, Some(PrevTransform(Transform::at(PLAYER_START))));
        assert!(world.read::<Sprite>().get(player).expect("drawn").flip.x);
        // Held for another tick: two more pixels.
        app.update(TICK, &[]);
        assert_eq!(position(&app, player) - PLAYER_START, Vec2::new(-4.0, 0.0));
        // Going up instead, they still face left: the art is drawn from the
        // side.
        let key = |key, pressed| nadir::Event::Key {
            key,
            pressed,
            repeat: false,
        };
        app.update(TICK, &[key(Key::A, false), key(Key::W, true)]);
        app.update(TICK, &[]);
        assert_eq!(position(&app, player).x - PLAYER_START.x, -4.0);
        let world = app.world();
        assert_eq!(world.read::<Facing>().get(player), Some(&Facing::Left));
        assert!(world.read::<Sprite>().get(player).expect("drawn").flip.x);
    }

    /// The region of frame `index` of the person in the atlas: standing,
    /// then four of a walk.
    fn person_frame(app: &App, index: usize) -> Rect {
        app.world().resource::<Sprites>().person[index].frame.uv()
    }

    /// Whether `sprite` shows a frame of the person: their frames are
    /// trimmed, so not all one size.
    fn is_person(sprites: &Sprites, sprite: &SpriteDraw) -> bool {
        sprites
            .person
            .iter()
            .any(|region| region.frame.uv() == sprite.uv)
    }

    /// Where the last frame drew the person from in the atlas.
    fn drawn_person(app: &App) -> Rect {
        let out = app.world().resource::<RenderFrame>();
        let sprites = app.world().resource::<Sprites>();
        let drawn = out
            .sprites
            .iter()
            .find(|sprite| is_person(&sprites, sprite));
        drawn.expect("the person is drawn").uv
    }

    #[test]
    fn the_person_walks_through_four_frames_while_they_go_and_stands_when_they_stop() {
        let mut app = sandbox();
        app.update(TICK, &[]);
        assert_eq!(drawn_person(&app), person_frame(&app, 0));
        let key = |pressed| nadir::Event::Key {
            key: Key::D,
            pressed,
            repeat: false,
        };
        // 25 frames, a tick each, D held: 417 ms of a walk of four frames of
        // 100 ms, in order and round again.
        app.update(TICK, &[key(true)]);
        let mut seen = vec![drawn_person(&app)];
        for _ in 1..25 {
            app.update(TICK, &[]);
            seen.push(drawn_person(&app));
        }
        seen.dedup();
        let walk = [1, 2, 3, 4, 1].map(|index| person_frame(&app, index));
        assert_eq!(seen, walk);
        // Let go: standing at once, the walk's next start from its first
        // frame.
        app.update(TICK, &[key(false)]);
        assert_eq!(drawn_person(&app), person_frame(&app, 0));
        app.update(TICK, &[key(true)]);
        assert_eq!(drawn_person(&app), person_frame(&app, 1));
    }

    #[test]
    fn the_game_s_view_draws_only_the_sprites_it_sees() {
        // The field is 1,024 × 768 pixels, and the view 480 × 270 about the
        // person.
        let mut app = sandbox();
        // Half a tick: drawn where everything is, with no tick yet.
        app.update(8 * MS, &[]);
        let world = app.world();
        let out = world.resource::<RenderFrame>();
        let cull = out
            .camera
            .cull_rect(world.resource::<nadir::VirtualResolution>().0);
        let transforms = world.read::<Transform>();
        let (mut seen, mut all) = (0, 0);
        for (entity, sprite) in world.read::<Sprite>().iter() {
            let transform = transforms.get(entity).expect("placed");
            let mut draw = sprite.draw(transform.position);
            draw.rotation += transform.rotation;
            all += 1;
            seen += usize::from(draw.bounds().intersects(cull));
        }
        assert!(seen > 0 && seen < all, "{seen} of {all} in view");
        assert_eq!(out.sprites.len(), seen);
        assert!(
            out.sprites
                .iter()
                .all(|sprite| sprite.bounds().intersects(cull))
        );
    }

    #[test]
    fn a_frame_draws_the_map_its_walls_and_props_and_the_person() {
        // A view of 2,048 × 1,536 about the person holds the whole field.
        let mut app = scene_seen_whole(Scene::Field, UVec2::new(2048, 1536));
        // Half a tick: drawn where everything is, with no tick yet.
        app.update(8 * MS, &[]);
        let world = app.world();
        let out = world.resource::<RenderFrame>();
        let sprites = world.resource::<Sprites>();
        let map = map::build(sprites.tiles);
        assert_eq!(
            out.sprites.len(),
            map.walls.len() + map.props.len() + 1 + enemies::COUNT + map.items.len()
        );
        // Every one y-sorted among the people, on layer 1, but the save
        // points, which lie on the ground, on layer 0, under the people
        // and over the tiles.
        let mut flat: Vec<(Vec2, u8, SortMode)> = out
            .sprites
            .iter()
            .filter(|sprite| sprite.layer != 1)
            .map(|sprite| (sprite.position, sprite.layer, sprite.sort))
            .collect();
        flat.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        let points: Vec<(Vec2, u8, SortMode)> = map
            .items
            .iter()
            .filter(|&&(name, _)| name == "save_point")
            .map(|&(_, feet)| (feet, 0, SortMode::Fixed(0)))
            .collect();
        assert_eq!(flat, points);
        // The person, and the enemies, people tinted.
        let tinted = |tint| {
            out.sprites
                .iter()
                .filter(|sprite| is_person(&sprites, sprite) && sprite.color == tint)
                .count()
        };
        assert_eq!(tinted(enemies::GUARD_TINT), 3);
        assert_eq!(tinted(enemies::PACK_TINT), 5);
        let drawn: Vec<&SpriteDraw> = out
            .sprites
            .iter()
            .filter(|sprite| is_person(&sprites, sprite) && sprite.color == Color::WHITE)
            .collect();
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].position, PLAYER_START);
        assert_eq!(drawn[0].layer, 1);
        // Standing, the first frame of the sheet, trimmed a pixel in from
        // the left, and drawn where its cell of 12 × 20 has those pixels.
        assert_eq!(drawn[0].uv, person_frame(&app, 0));
        let corner = drawn[0].position - drawn[0].pivot * drawn[0].size;
        let offset = sprites.person[0].frame.offset().as_vec2();
        assert_eq!(offset, Vec2::new(1.0, 0.0));
        assert_eq!(corner, PLAYER_START - Vec2::new(6.0, 20.0) + offset);
        // A tree is trimmed of its 4 clear rows at the top, and drawn where
        // its whole cell of 24 × 48 would have its pixels: its feet at its
        // position.
        let tree = out
            .sprites
            .iter()
            .find(|sprite| sprite.uv == sprites.tree.frame.uv())
            .expect("a tree");
        assert_eq!(tree.size, Vec2::new(24.0, 44.0));
        let corner = tree.position - tree.pivot * tree.size;
        assert_eq!(
            corner,
            tree.position - Vec2::new(12.0, 48.0) + Vec2::new(0.0, 4.0)
        );
        // Every one of them on one page, the tall walls but on the tile
        // set's.
        let page = sprites.person[0].texture();
        for sprite in &out.sprites {
            let texture = if sprite.size == Vec2::new(16.0, 32.0) {
                sprites.tiles.texture
            } else {
                page
            };
            assert_eq!(sprite.texture, texture, "{sprite:?}");
        }
        assert_eq!(out.camera.position, PLAYER_START);
        // The level's ground, under everything, and around it its
        // background, the stone's color.
        let level = world.resource::<nadir::CurrentLevel>();
        let [ground] = level.tile_layers() else {
            panic!("one tile layer: {:?}", level.tile_layers());
        };
        assert_eq!(out.tile_layers, [TileLayerDraw::new(ground.tiles)]);
        assert_eq!(out.clear, Color::rgb(84, 84, 96));
        let layers = world.resource::<TileLayers>();
        let tiles = layers.get(ground.tiles).expect("the ground");
        assert_eq!(tiles.size(), UVec2::new(map::WIDTH, map::HEIGHT));
    }

    /// Holds `key` down for `ticks` ticks.
    pub(crate) fn hold(app: &mut App, key: Key, ticks: u32) {
        let press = nadir::Event::Key {
            key,
            pressed: true,
            repeat: false,
        };
        app.update(TICK, &[press]);
        for _ in 1..ticks {
            app.update(TICK, &[]);
        }
        let release = nadir::Event::Key {
            key,
            pressed: false,
            repeat: false,
        };
        app.update(TICK, &[release]);
    }

    /// Moves the player to `feet`, between ticks.
    pub(crate) fn put(app: &mut App, feet: Vec2) {
        let player = player(app);
        app.world()
            .write::<Transform>()
            .insert(player, Transform::at(feet));
        app.world()
            .write::<PrevTransform>()
            .insert(player, PrevTransform(Transform::at(feet)));
    }

    #[test]
    fn the_person_slides_along_the_maps_border_wall_without_snagging() {
        // Under the top wall, whose bottom is at y = 16: with W and D held,
        // the person goes up to it, then slides along it to the right,
        // across its seams, never stopped. `Move` is a unit direction, so
        // they go 2 / √2 pixels a tick each way.
        let mut app = sandbox();
        let player = player(&app);
        put(&mut app, Vec2::new(100.5, 40.0));
        let press = |key| nadir::Event::Key {
            key,
            pressed: true,
            repeat: false,
        };
        app.update(TICK, &[press(Key::W), press(Key::D)]);
        let step = SPEED / 60.0 / 2f32.sqrt();
        let mut last = position(&app, player);
        for tick in 0..150 {
            app.update(TICK, &[]);
            let now = position(&app, player);
            assert!(
                (now.x - last.x - step).abs() < 1e-3,
                "tick {tick}: from {last:?} to {now:?}"
            );
            last = now;
        }
        // The collider's top, 6 above the feet, is at the wall's bottom.
        assert!((last.y - 22.0).abs() < 1e-2, "{last:?}");
        assert!(last.x > 100.5 + 150.0 * step - 1e-2, "{last:?}");
    }

    #[test]
    fn a_tree_is_in_front_of_the_person_above_it_and_behind_the_one_below() {
        // The tree of the map at cell (6, 9), whose feet are at (104, 160),
        // a trunk 8 wide and 6 high above them.
        let mut app = sandbox();
        let tree = Vec2::new(104.0, 160.0);
        let player = player(&app);
        // From above, walking down into the trunk: stopped above its foot.
        put(&mut app, tree - Vec2::new(0.0, 30.0));
        hold(&mut app, Key::S, 40);
        let above = position(&app, player);
        assert!((above.y - (tree.y - 6.0)).abs() < 1e-2, "{above:?}");
        // From below, walking up: stopped 6 below its foot.
        put(&mut app, tree + Vec2::new(0.0, 30.0));
        hold(&mut app, Key::W, 40);
        let below = position(&app, player);
        assert!((below.y - (tree.y + 6.0)).abs() < 1e-2, "{below:?}");
        // So the frame draws the person behind the tree, then in front.
        let mut order = |feet: Vec2| {
            put(&mut app, feet);
            app.update(TICK, &[]);
            let out = app.world().resource::<RenderFrame>();
            let sprites = app.world().resource::<Sprites>();
            let nearest = |of: &dyn Fn(&SpriteDraw) -> bool| {
                out.sprites
                    .iter()
                    .filter(|sprite| of(sprite))
                    .min_by(|a, b| {
                        (a.position - tree)
                            .length()
                            .total_cmp(&(b.position - tree).length())
                    })
                    .copied()
                    .expect("drawn")
            };
            let tree_uv = sprites.tree.frame.uv();
            let (person, tree) = (
                nearest(&|sprite| is_person(&sprites, sprite)),
                nearest(&|sprite| sprite.uv == tree_uv),
            );
            // Sorted against each other by their feet: one layer, y-sorted.
            assert_eq!((person.layer, person.sort), (tree.layer, SortMode::YSort));
            assert_eq!(tree.sort, SortMode::YSort);
            (person.position.y, tree.position.y)
        };
        let (person, tree_y) = order(above);
        assert!(person < tree_y, "{person} {tree_y}");
        let (person, tree_y) = order(below);
        assert!(person > tree_y, "{person} {tree_y}");
    }

    #[test]
    fn the_camera_follows_the_person_between_ticks() {
        let mut app = sandbox();
        let press = nadir::Event::Key {
            key: Key::D,
            pressed: true,
            repeat: false,
        };
        app.update(TICK, &[press]);
        // A quarter of the way to the next tick: drawn half a pixel on.
        app.update(TICK / 4, &[]);
        let camera = app.world().resource::<RenderFrame>().camera.position;
        assert!(
            (camera.x - (PLAYER_START.x + 0.5)).abs() < 1e-3,
            "{camera:?}"
        );
    }

    #[test]
    fn the_field_plays_the_ponds_water_and_the_music_of_its_north_and_its_south() {
        let app = sandbox();
        assert_eq!(sound_states(&app), [Some(LoadState::Loaded); 4]);
        let world = app.world();
        let server = world.resource::<AssetServer>();
        let step = world.resource::<Footsteps>().sound;
        assert_eq!(step.and_then(|step| server.path(step)), Some(STEP));
        // The field, and its south from the tall walls of row 36.
        assert_eq!(
            FIELD,
            Vec2::new(map::WIDTH as f32, map::HEIGHT as f32) * map::TILE
        );
        assert_eq!(SOUTH_TOP, 36.0 * map::TILE);
        // Each the whole width: the north down to there, the south below,
        // crossfading over 1.5 s.
        let areas = world.read::<MusicArea>();
        let found: Vec<_> = areas
            .iter()
            .map(|(entity, area)| {
                let music = server.path(area.music);
                (music, position(&app, entity), area.half, area.crossfade_ms)
            })
            .collect();
        let north = Vec2::new(512.0, 288.0);
        let south = (Vec2::new(512.0, 672.0), Vec2::new(512.0, 96.0));
        assert_eq!(
            found,
            [
                (Some(NORTH), north, north, 1_500),
                (Some(SOUTH), south.0, south.1, 1_500)
            ]
        );
        // The pond's water, in the middle of the map's water cells, looped
        // on the ambience bus at half its volume.
        let emitters = world.read::<AudioEmitter>();
        let [(pond, water)] = emitters.iter().collect::<Vec<_>>()[..] else {
            panic!("one emitter");
        };
        assert_eq!(server.path(water.sound), Some(POND));
        let cells: Vec<Vec2> = (0..)
            .zip(map::MAP)
            .flat_map(|(y, row)| {
                (0..).zip(row.bytes()).filter_map(move |(x, letter)| {
                    let middle = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) * map::TILE;
                    (letter == b'~').then_some(middle)
                })
            })
            .collect();
        let middle = cells.iter().fold(Vec2::ZERO, |sum, &cell| sum + cell) / cells.len() as f32;
        assert_eq!(position(&app, pond), middle);
        let mut looped = AudioEmitter::looped(water.sound);
        looped.params.volume = 0.5;
        assert_eq!(*water, looped);
        // Spawned after the person.
        assert!(pond.index() > player(&app).index());
    }

    /// The field, with the person's feet at `feet`, hearing their steps
    /// alone: its music and its pond at 0. Ten ticks are heard first, as
    /// the buses fade to those volumes, so that what is heard next starts
    /// from silence.
    fn steps_alone(feet: Vec2) -> (App, Mixer) {
        let volumes = Volumes {
            music: 0,
            ambience: 0,
            ..Volumes::default()
        };
        let (mut app, mut mixer) = listening(Scene::Field, volumes);
        put(&mut app, feet);
        let mut out = Vec::new();
        for _ in 0..10 {
            hear(&mut app, &mut mixer, &[], &mut out);
        }
        assert!(out[out.len() - BLOCK * 2..].iter().all(|&x| x == 0.0));
        (app, mixer)
    }

    #[test]
    fn a_step_sounds_where_the_person_walks_every_12_ticks_and_none_when_they_stop() {
        // Along the path, from the left of a listener beside it to its
        // right, stopping between two steps, then on again.
        let (mut app, mut mixer) = steps_alone(Vec2::new(240.0, 204.0));
        let listener = Vec2::new(400.0, 240.0);
        app.world_mut()
            .spawn()
            .with(Transform::at(listener))
            .with(AudioListener);
        let player = player(&app);
        let mut out = Vec::new();
        let key = |pressed| nadir::Event::Key {
            key: Key::D,
            pressed,
            repeat: false,
        };
        let mut feet = Vec::new();
        for tick in 0..230 {
            let events = match tick {
                0 | 190 => vec![key(true)],
                160 | 220 => vec![key(false)],
                _ => Vec::new(),
            };
            hear(&mut app, &mut mixer, &events, &mut out);
            feet.push(position(&app, player));
        }
        assert_eq!(feet[159].x, 240.0 + 2.0 * 160.0, "it walked on");
        assert_eq!(feet[189], feet[159], "it stood");
        assert_eq!(feet[190].x, feet[189].x + 2.0, "it set off again");
        // One as they set off, then one every 12 ticks, and none once they
        // stop, 4 ticks after a step; then one as they set off again, and
        // every 12 ticks from there.
        let steps = sounds_in(&out);
        let ticks: Vec<usize> = steps.iter().map(|step| step.tick).collect();
        let walks = (0..160).step_by(12).chain((190..220).step_by(12));
        assert_eq!(ticks, walks.collect::<Vec<_>>());
        assert_eq!(app.world().resource::<Footsteps>().steps, 17);
        assert_panned(&steps, &feet, listener);
        // Every other step a little lower, and so a little longer.
        let (high, low) = (steps[0].ticks, steps[1].ticks);
        assert!(high < low, "{steps:?}");
        for (index, step) in steps.iter().enumerate() {
            assert_eq!(step.ticks, if index % 2 == 0 { high } else { low });
        }
    }

    #[test]
    fn held_against_a_wall_the_person_takes_no_step() {
        // Below the top wall, whose bottom is at y = 16: walking up to it,
        // a step as they set off, then none, held against it.
        let (mut app, mut mixer) = steps_alone(Vec2::new(100.5, 32.0));
        let player = player(&app);
        let mut out = Vec::new();
        let up = nadir::Event::Key {
            key: Key::W,
            pressed: true,
            repeat: false,
        };
        hear(&mut app, &mut mixer, &[up], &mut out);
        for _ in 1..40 {
            hear(&mut app, &mut mixer, &[], &mut out);
        }
        assert!((position(&app, player).y - 22.0).abs() < 1e-2);
        let steps = sounds_in(&out);
        assert_eq!(steps.len(), 1, "{steps:?}");
        assert_eq!(steps[0].tick, 0);
        assert_eq!(app.world().resource::<Footsteps>().steps, 1);
    }

    #[test]
    fn a_scene_is_chosen_by_name() {
        for scene in [Scene::Field, Scene::StressSprites, Scene::StressEntities] {
            assert_eq!(Scene::from_name(scene.name()), Some(scene));
        }
        assert_eq!(Scene::from_name("Field"), None);
        assert_eq!(Allocations(None).to_string(), "");
        assert_eq!(
            Allocations(Some(0)).to_string(),
            "; allocated 0 times since the last report"
        );
    }

    #[test]
    fn without_the_cooked_sprites_the_sandbox_says_to_cook_them() {
        let empty = std::env::temp_dir().join(format!("sandbox-uncooked-{}", std::process::id()));
        std::fs::create_dir_all(&empty).expect("an empty folder");
        let config = Config {
            assets: empty.clone(),
            ..Config::default()
        };
        let error = match game(App::new(config), Scene::Field, Start::Menu) {
            Ok(_) => panic!("the sandbox set up with nothing cooked"),
            Err(error) => error.to_string(),
        };
        assert!(error.contains("`atlas/sprites.kbj`"), "{error}");
        assert!(error.contains("run `cargo xtask cook`"), "{error}");
        std::fs::remove_dir(&empty).expect("remove the folder");
    }

    #[test]
    fn without_dev_the_field_sets_up_from_the_pack_alone_as_from_the_loose_files() {
        let root = std::env::temp_dir().join(format!("sandbox-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (packed, loose) = (root.join("packed"), root.join("loose"));
        std::fs::create_dir_all(&packed).expect("a folder");
        let cooked = PathBuf::from(COOKED);
        std::fs::copy(cooked.join("game.kpak"), packed.join("game.kpak"))
            .expect("the cooked pack: run `cargo xtask cook`");
        for folder in ["atlas", "audio", "data", "levels"] {
            copy_dir(&cooked.join(folder), &loose.join(folder));
        }
        let field = |assets: &PathBuf| {
            let config = Config {
                assets: assets.clone(),
                ..Config::default()
            };
            // In the game, with the level loaded: from the pack too, without
            // `dev`.
            game(App::new(config), Scene::Field, Start::Playing).map(|mut app| {
                in_game(&mut app);
                app
            })
        };
        let from_loose =
            field(&loose).unwrap_or_else(|error| panic!("from the loose files: {error}"));
        assert_eq!(sound_states(&from_loose), [Some(LoadState::Loaded); 4]);
        let from_pack = field(&packed);
        if cfg!(feature = "dev") {
            // Dev builds read the loose files, which are not there.
            let error = match from_pack {
                Ok(_) => panic!("a dev build read the pack"),
                Err(error) => error.to_string(),
            };
            assert!(error.contains("`atlas/sprites.kbj`"), "{error}");
        } else {
            // Builds without `dev` read the pack, and need nothing else.
            let from_pack =
                from_pack.unwrap_or_else(|error| panic!("from the pack alone: {error}"));
            assert_eq!(sound_states(&from_pack), [Some(LoadState::Loaded); 4]);
            assert_eq!(from_pack.world_hash(), from_loose.world_hash());
        }
        std::fs::remove_dir_all(&root).expect("remove the folders");
    }

    /// How the game's four sounds are loaded: the step, the pond, the
    /// north's music and the south's.
    fn sound_states(app: &App) -> [Option<LoadState>; 4] {
        let server = app.world().resource::<AssetServer>();
        let sound = |path| {
            let sound = server.assets::<Sound>()?.handle(path)?;
            server.state(sound)
        };
        let music = |path| {
            let music = server.assets::<Music>()?.handle(path)?;
            server.state(music)
        };
        [sound(STEP), sound(POND), music(NORTH), music(SOUTH)]
    }

    /// Copies the files under `from` into `to`, keeping the tree.
    fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).expect("a folder");
        for entry in std::fs::read_dir(from).expect("a cooked folder") {
            let path = entry.expect("an entry").path();
            let target = to.join(path.file_name().expect("a name"));
            if path.is_dir() {
                copy_dir(&path, &target);
            } else {
                std::fs::copy(&path, &target).expect("copy a cooked file");
            }
        }
    }

    #[test]
    fn the_sprites_load_from_the_cooked_atlas_and_its_pages_in_the_background() {
        let app = sandbox();
        let world = app.world();
        let server = world.resource::<AssetServer>();
        let atlas = server
            .assets::<Atlas>()
            .and_then(|atlases| atlases.handle(ATLAS));
        assert_eq!(
            atlas.and_then(|atlas| server.state(atlas)),
            Some(LoadState::Loaded)
        );
        // The pages are textures, still loading: no frame has run.
        let sprites = world.resource::<Sprites>();
        for texture in [sprites.person[0].texture(), sprites.tiles.texture] {
            assert_eq!(server.state(texture), Some(LoadState::Loading));
        }
        assert_eq!(
            server.path(sprites.person[0].texture()),
            Some("atlas/sprites_0.qoi")
        );
        assert_eq!(
            server.path(sprites.tiles.texture),
            Some("atlas/sprites/tiles.tiles.qoi")
        );
        // The tile set is the map's: 8 × 4 tiles.
        assert_eq!(
            (sprites.tiles.columns, sprites.tiles.rows),
            (map::COLUMNS, map::ROWS)
        );
        // The person's clips, their export's tags, with each frame's
        // trimmed size and pivot, 100 ms each: standing in frame 0, and
        // walking through the other four.
        let clips = world.resource::<Clips>();
        assert_eq!(clips.name(sprites.gait.stand), Some("sprites/person/stand"));
        assert_eq!(clips.name(sprites.gait.walk), Some("sprites/person/walk"));
        let stand = clips.get(sprites.gait.stand).expect("the stand");
        let walk = clips.get(sprites.gait.walk).expect("the walk");
        assert_eq!(
            (stand.playback(), walk.playback()),
            (Playback::Loop, Playback::Loop)
        );
        assert_eq!((stand.frames().len(), walk.frames().len()), (1, 4));
        assert_eq!(sprites.gait.cycle, Duration::from_millis(400));
        let shown = stand.frames().iter().chain(walk.frames());
        for (frame, region) in shown.zip(&sprites.person) {
            assert_eq!(
                (frame.texture, frame.uv),
                (region.texture(), region.frame.uv())
            );
            assert_eq!(
                frame.placement,
                Some(Placement {
                    size: region.sprite.size,
                    pivot: region.sprite.pivot
                })
            );
            assert_eq!(frame.duration, Duration::from_millis(100));
        }
    }
}
