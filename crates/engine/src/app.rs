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

//! [`App`]: the game's configuration, its world and systems, and the main
//! loop.

use std::any::type_name;
use std::cell::RefCell;
use std::num::NonZero;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use nadir_assets::{AssetServer, FinalizeCtx, OnFailure};
use nadir_audio::{AudioConfig, Bus, Mixer};
use nadir_core::UVec2;
use nadir_core::jobs::JobPool;
use nadir_core::log::{debug, error, info, warn};
use nadir_core::profile::{self, ScopeRecord};
use nadir_core::profile_scope;
use nadir_core::time::{FixedClock, Frame, Stopwatch};
use nadir_ecs::{
    Access, Component, FixedStage, FixedSystem, FrameStage, FrameSystem, Schedule, World,
};
use nadir_gfx::{Device, PassTarget, RenderTargetId, TextureFormat};
use nadir_input::{ActionKind, ActionMap, ActionSet, ActionState, Input, InputPlayer, UiEvents};
use nadir_platform::{
    AudioOutputConfig, AudioStream, Event, GamepadFamily, GamepadId, GamepadState, GpuSurface,
    ModalFrame, Platform, WindowConfig, open_audio, precise_sleep, show_error_dialog,
};
use nadir_render::{FrameStats, Output, RenderConfig, RenderFrame, Renderer, TileLayers};
use nadir_scene::{
    FromValue, Mode, ModeSystem, Modes, PrefabLibrary, SaveIds, StateKind, StateMachine,
    TransitionSystem, TypeRegistry,
};

use crate::animation::AnimationClock;
use crate::disk::{Disk, DiskThread, LOCK_FILE};
use crate::held_sound::{self, HeldSound};
use crate::limiter::FrameLimiter;
use crate::player_commands::{CommandHooks, PlayerCommand, PlayerCommands};
use crate::replay::{PlayReplay, ReplayInput};
use crate::settings::{Kept, KeptBindings, SettingsFile, UiSettings};
use crate::sound::{AudioState, MixerOutput, Tracked};
use crate::{
    AnimationFinished, Animator, AudioEmitter, AudioListener, Clips, Collider, CollisionLayers,
    Collisions, CurrentLevel, Error, Facing, FastForward, Gamepads, Group, Groups, LevelError,
    MusicArea, Parent, PausedBuses, Player, PrevTransform, Replay, SaveId, ScheduleMode, SimLag,
    SimSpeed, Sprite, TickStats, TimeScale, Transform, TriggerEnter, TriggerExit, Velocity, crash,
    fast_forward, log_file, speed,
};

/// How many ticks the simulation runs to a second of the game's time, which
/// is a second of real time at a [`SimSpeed`] of 1.
pub const TICK_HZ: u32 = 60;

/// The longest that one frame counts for, in real time. After a stall, the
/// simulation falls behind real time by the rest, which is better than a
/// long burst of ticks to catch up. See [`FixedClock`].
pub(crate) const MAX_FRAME: Duration = Duration::from_millis(250);

/// How many profile scope records each frame's buffer holds before it
/// must grow: a frame of [`MAX_TICKS_PER_FRAME`](crate::MAX_TICKS_PER_FRAME)
/// ticks, 32, of 60 systems each. A frame of a fast-forward may run more, so
/// the first such frames grow it, to 65,536 at most
/// ([`profile::MAX_RECORDS_PER_THREAD`]).
const PROFILE_RECORDS: usize = 2_048;

/// How long a bus takes to reach a volume the [`Volumes`] resource changed
/// to, in milliseconds: short enough to follow a slider, long enough not to
/// click.
const VOLUME_FADE_MS: u32 = 50;

/// The folder of the save slots, in the game's data folder, which
/// [`App::run`] gives the [`Saves`](crate::Saves).
const SAVES_FOLDER: &str = "saves";

/// What a game asks of the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// The text in the window's title bar.
    pub title: String,
    /// Who makes the game. On Windows the game's folders for settings, saves
    /// and logs are inside a folder of this name.
    pub studio: String,
    /// The name of the game's folders for settings, saves and logs. Keep it
    /// the same from one release to the next, or players lose their
    /// settings and saves. Two games with the same name and studio share
    /// their folders.
    ///
    /// This and [`studio`](Self::studio) must each be a valid folder name
    /// on every system (the rules are at [`nadir_platform::user_dirs`]). If
    /// one is not, the game runs without a log file, and a warning says why.
    pub game: String,
    /// The game's version, such as `1.0.3`, which each save file's header
    /// keeps ([`Saves`](crate::Saves)), so that a later version can tell
    /// what wrote one. Empty by default.
    pub version: String,
    /// The size of the inside of the window, in logical pixels.
    pub window_size: UVec2,
    /// The smallest size the user can give the window, in logical pixels.
    /// A zero means no limit in that direction.
    pub min_window_size: UVec2,
    /// Whether the user can resize the window.
    pub resizable: bool,
    /// Whether the window starts in borderless fullscreen, unless the
    /// settings file says otherwise ([`App::run`]).
    pub fullscreen: bool,
    /// The most frames to run in a second. `None` and `Some(0)` mean no
    /// limit. With [`vsync`](Self::vsync) the display paces the loop too,
    /// but some drivers accept vsync and do not wait (llvmpipe, XWayland),
    /// so the limit stays as a cap. Without either, the loop runs as fast as
    /// it can and keeps a processor core busy.
    pub frame_rate_limit: Option<u32>,
    /// Whether each frame waits for the display's refresh, so that it does
    /// not tear (a swap interval of 1), unless the settings file says
    /// otherwise ([`App::run`]).
    pub vsync: bool,
    /// The size of the image the world is drawn into, in pixels. It is
    /// scaled up into the window by the largest whole factor that fits
    /// (pixel-perfect mode, ADR-0018).
    pub virtual_resolution: UVec2,
    /// The folder the game's assets are loaded from: the cook's output,
    /// whose pack `game.kpak` builds without `dev` read when it is there
    /// ([`App::new`]). A demo build reads the folder in the environment
    /// variable `NADIR_ASSETS` instead, when it is set (ADR-0114).
    pub assets: PathBuf,
    /// The volume of each of the mixer's buses as the game starts, unless
    /// the settings file gives them ([`App::run`]): full, by default.
    pub volumes: Volumes,
    /// The worker threads that share the heaviest loops of a tick with the
    /// thread that runs the app, and run its background jobs
    /// ([`Jobs`](crate::Jobs)): none, by default. [`App::new`] starts them,
    /// in the resource [`JobPool`], which a game's own systems may use too.
    /// The simulation gives the same results with any number of them.
    pub threads: Workers,
    /// Whether the systems of a stage run one after another, the default, or
    /// at the same time, on the workers of [`threads`](Self::threads) too,
    /// where the types they declare allow it
    /// ([`App::add_fixed_system_with`]).
    pub schedule: ScheduleMode,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            title: "Nadir".to_string(),
            studio: "Nadir".to_string(),
            game: "Nadir".to_string(),
            version: String::new(),
            window_size: UVec2::new(1280, 720),
            min_window_size: UVec2::new(320, 180),
            resizable: true,
            fullscreen: false,
            frame_rate_limit: Some(60),
            vsync: true,
            virtual_resolution: UVec2::new(480, 270),
            assets: PathBuf::from("assets"),
            volumes: Volumes::default(),
            threads: Workers::default(),
            schedule: ScheduleMode::default(),
        }
    }
}

/// How many worker threads an app's [`JobPool`] has: [`Config::threads`].
///
/// The thread that runs the app works beside them, so with none, the
/// default, everything the app simulates runs on that thread alone.
///
/// ```
/// use nadir::jobs::JobPool;
/// use nadir::prelude::*;
///
/// let app = App::new(Config {
///     threads: Workers::Count(3),
///     ..Config::default()
/// });
/// assert_eq!(app.world().resource::<JobPool>().workers(), 3);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Workers {
    /// One fewer than the processor's cores, as many as the system says the
    /// game may use. A core that runs two threads at once counts as two.
    Auto,
    /// This many, 63 at most ([`JobPool::new`]). With 0, no thread starts.
    Count(usize),
}

impl Default for Workers {
    /// None: `Workers::Count(0)`.
    fn default() -> Self {
        Self::Count(0)
    }
}

impl Workers {
    /// How many workers to start on this machine.
    fn count(self) -> usize {
        match self {
            // One thread for each core, the one that runs the app included.
            // None if the system cannot say how many cores there are.
            Self::Auto => {
                thread::available_parallelism().map_or(0, |cores| NonZero::get(cores) - 1)
            }
            Self::Count(count) => count,
        }
    }
}

/// The volume of each of the mixer's buses, in percent of full: 0 to 100,
/// and more counts as 100. A percent is heard as its square
/// ([`Volumes::gain`]), so 50 is −12 dB, nearer half as loud than the
/// −6 dB of half the gain.
///
/// It is also a resource. [`App::new`] puts [`Config::volumes`] in it and
/// sets the buses to it, and [`App::run`] sets both from the settings file
/// as the game starts. A game changes a bus while it runs, from its
/// settings menu say, by changing the resource: after each frame,
/// [`App::update`] moves each bus whose volume it changed to it over
/// 50 ms, and [`App::run`] writes it to the settings file. A game may also
/// call `audio.set_bus_volume(bus, volumes.gain(bus), fade)`
/// ([`Audio::set_bus_volume`](nadir_audio::Audio::set_bus_volume)) itself,
/// for a fade of its own, which the settings file does not keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volumes {
    /// The music's: [`Bus::Music`].
    pub music: u8,
    /// The sound effects': [`Bus::Sfx`].
    pub sfx: u8,
    /// The interface's sounds': [`Bus::Ui`].
    pub ui: u8,
    /// The ambient loops': [`Bus::Ambience`].
    pub ambience: u8,
}

impl Default for Volumes {
    /// Every bus at 100: as its sounds are.
    fn default() -> Self {
        Self {
            music: 100,
            sfx: 100,
            ui: 100,
            ambience: 100,
        }
    }
}

impl Volumes {
    /// The percent of `bus`.
    pub const fn get(&self, bus: Bus) -> u8 {
        match bus {
            Bus::Music => self.music,
            Bus::Sfx => self.sfx,
            Bus::Ui => self.ui,
            Bus::Ambience => self.ambience,
        }
    }

    /// Sets the percent of `bus`: for a menu that goes through
    /// [`Bus::ALL`].
    pub fn set(&mut self, bus: Bus, percent: u8) {
        let volume = match bus {
            Bus::Music => &mut self.music,
            Bus::Sfx => &mut self.sfx,
            Bus::Ui => &mut self.ui,
            Bus::Ambience => &mut self.ambience,
        };
        *volume = percent;
    }

    /// The gain of `bus`, for
    /// [`Audio::set_bus_volume`](nadir_audio::Audio::set_bus_volume): its
    /// percent, at most 100, as a part of 100, squared. 50 is 0.25.
    pub fn gain(&self, bus: Bus) -> f32 {
        let part = f32::from(self.get(bus).min(100)) / 100.0;
        part * part
    }
}

impl Config {
    /// The window this configuration asks for.
    fn window(&self) -> WindowConfig {
        WindowConfig {
            title: self.title.clone(),
            size: self.window_size,
            min_size: self.min_window_size,
            resizable: self.resizable,
            fullscreen: self.fullscreen,
            vsync: self.vsync,
        }
    }
}

/// Latches the input into the game's action state.
pub(crate) type LatchFn = Box<dyn FnMut(&mut Input, &World)>;

/// The game's action set: latches the input into its state once a tick, or
/// plays a replay into it.
struct Actions {
    /// The set's type, for messages, or `None` before the game adds one.
    set: Option<&'static str>,
    latch: LatchFn,
    /// The replay that [`App::play_replay`] plays, until it ends.
    replay: Option<Box<dyn PlayReplay>>,
    /// The bindings the settings file keeps, once the game adds its set.
    bindings: Option<Box<dyn KeptBindings>>,
}

impl Actions {
    /// Before the game adds its actions: a latch into a set of its own, so
    /// that each tick still ends, and [`Input::wheel`] moves on.
    fn none() -> Self {
        Self {
            set: None,
            latch: latch_into_nothing(),
            replay: None,
            bindings: None,
        }
    }
}

/// A latch of the input into a set of its own, which nothing reads.
fn latch_into_nothing() -> LatchFn {
    let map = ActionMap::<NoActions>::new().expect("a set of one action is valid");
    let mut state = ActionState::new();
    Box::new(move |input, _| input.latch(&map, &mut state))
}

/// The action set the input is latched into before the game adds its own:
/// one action, bound to nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoActions {
    Nothing,
}

impl ActionSet for NoActions {
    const ALL: &'static [Self] = &[NoActions::Nothing];

    fn index(self) -> usize {
        0
    }

    fn name(self) -> &'static str {
        "nothing"
    }

    fn kind(self) -> ActionKind {
        ActionKind::Button
    }
}

/// What the loop runs while the system's own event loop holds it: a frame,
/// given the size of the inside of the window, in physical pixels, and the
/// surface to draw it on, if there is one.
type ModalCallback = Box<dyn FnMut(UVec2, Option<GpuSurface<'_>>)>;

/// Where the loop gets the window's events from, and the surface it draws
/// on: the platform in a game, and a script in tests.
trait EventSource {
    /// Appends the events that arrived since the last call. Does not wait.
    fn pump_events(&mut self, out: &mut Vec<Event>);

    /// Appends the gamepads' events since the last call: their plugging in
    /// and out, their buttons and their axes. Does not wait. A source with no
    /// pads appends nothing.
    fn poll_gamepads(&mut self, _out: &mut Vec<Event>) {}

    /// The family of the pad `id`, while it is plugged in. A source with no
    /// pads knows none.
    fn gamepad_family(&self, _id: GamepadId) -> Option<GamepadFamily> {
        None
    }

    /// Sets what to call while the system's own event loop keeps
    /// [`EventSource::pump_events`] from returning.
    fn set_modal_frame_callback(&mut self, callback: ModalCallback);

    /// The surface to draw on, if there is one.
    fn gpu_surface(&self) -> Option<GpuSurface<'_>> {
        None
    }

    /// The size of the inside of the window, in physical pixels.
    fn window_size(&self) -> UVec2 {
        UVec2::ZERO
    }

    /// Enters or leaves borderless fullscreen. A source with no window
    /// does nothing.
    fn set_fullscreen(&mut self, _on: bool) {}

    /// Turns vsync on or off: whether the driver took it. A source with no
    /// surface takes nothing.
    fn set_vsync(&mut self, _on: bool) -> bool {
        false
    }
}

impl EventSource for Platform {
    fn pump_events(&mut self, out: &mut Vec<Event>) {
        Platform::pump_events(self, out);
    }

    fn poll_gamepads(&mut self, out: &mut Vec<Event>) {
        Platform::poll_gamepads(self, out);
    }

    fn gamepad_family(&self, id: GamepadId) -> Option<GamepadFamily> {
        self.gamepad_state(id).map(GamepadState::family)
    }

    fn set_modal_frame_callback(&mut self, mut callback: ModalCallback) {
        Platform::set_modal_frame_callback(
            self,
            Box::new(move |frame: ModalFrame<'_>| callback(frame.size, Some(frame.surface))),
        );
    }

    fn gpu_surface(&self) -> Option<GpuSurface<'_>> {
        Some(Platform::gpu_surface(self))
    }

    fn window_size(&self) -> UVec2 {
        Platform::window_size(self)
    }

    fn set_fullscreen(&mut self, on: bool) {
        Platform::set_fullscreen(self, on);
    }

    fn set_vsync(&mut self, on: bool) -> bool {
        match Platform::gpu_surface(self) {
            GpuSurface::Gl(gl) => gl.set_swap_interval(i32::from(on)),
            _ => false,
        }
    }
}

/// The GPU side of the loop, where there is a device.
struct Graphics {
    // The renderer's resources are the device's, so it goes first.
    renderer: Renderer,
    device: Device,
}

impl Graphics {
    /// Draws the frame the frame systems made, shows it, and then makes the
    /// assets the workers have decoded, within the asset server's budget.
    /// Returns how long showing it took: the swap, which may wait for the
    /// display.
    fn draw(
        &mut self,
        world: &World,
        surface: GpuSurface<'_>,
        size: UVec2,
    ) -> Result<Duration, Error> {
        self.device.begin_frame(surface)?;
        {
            profile_scope!("nadir::render");
            self.render(world, PassTarget::Surface, size)?;
        }
        let shown = Instant::now();
        {
            profile_scope!("nadir::present");
            self.device.end_frame(surface)?;
        }
        let present = shown.elapsed();
        {
            profile_scope!("nadir::finish_loads");
            self.finish_loads(world, false);
        }
        Ok(present)
    }

    /// Draws the frame the frame systems made into `target`, of `size`, on
    /// the device's offscreen context, as [`Graphics::draw`] does on the
    /// window, and reads it back. It then makes every asset loaded so far,
    /// waiting for the workers, so that a recording shows the same frames
    /// each time.
    fn draw_offscreen(
        &mut self,
        world: &World,
        target: RenderTargetId,
        size: UVec2,
    ) -> Result<Vec<u8>, Error> {
        self.device.begin_offscreen_frame()?;
        self.render(world, PassTarget::RenderTarget(target), size)?;
        self.device.end_offscreen_frame()?;
        self.finish_loads(world, true);
        Ok(self.device.read_pixels(target)?)
    }

    /// Renders the frame into `target`, and sets [`FrameStats`].
    fn render(&mut self, world: &World, target: PassTarget, size: UVec2) -> Result<(), Error> {
        let stats = {
            let assets = world.resource::<AssetServer>();
            let tiles = world.resource::<TileLayers>();
            let frame = world.resource::<RenderFrame>();
            let output = Output { target, size };
            self.renderer
                .render(&mut self.device, &assets, &tiles, &frame, output)?
        };
        *world.resource_mut::<FrameStats>() = stats;
        Ok(())
    }

    /// Makes the assets the workers have decoded, and frees those of
    /// unloaded scopes. With `wait`, it waits for every load first.
    fn finish_loads(&mut self, world: &World, wait: bool) {
        let pending = world.resource::<AssetServer>().has_pending();
        if pending {
            let mut server = world.resource_mut::<AssetServer>();
            let mut ctx = FinalizeCtx::new().with(&mut self.device);
            if wait {
                server.finish_all_loads(&mut ctx);
            } else {
                server.finish_completed_loads(&mut ctx);
            }
        }
    }
}

/// Everything a frame needs, shared by the main loop and the modal frame
/// callback.
struct EngineCore {
    app: App,
    stopwatch: Stopwatch,
    graphics: Option<Graphics>,
    /// An error that ends the loop, from a frame the loop did not run
    /// itself (a modal one).
    error: Option<Error>,
    /// The main thread's heap use at the end of the last frame.
    #[cfg(feature = "dev")]
    allocs_at_frame_end: nadir_platform::AllocCounts,
    /// The hot reload, where there is a device to draw what it reloads.
    #[cfg(feature = "dev")]
    reload: Option<crate::hot_reload::HotReload>,
}

impl EngineCore {
    /// Runs one frame, for the time since the last, with the events that
    /// came before it. Draws it on `window`'s surface, if there is one.
    fn frame(&mut self, events: &[Event], window: Option<(GpuSurface<'_>, UVec2)>) {
        let elapsed = self.stopwatch.lap();
        if let Some((_, size)) = window {
            *self.app.world.resource_mut::<crate::WindowSize>() = crate::WindowSize(size);
        }
        self.app.update(elapsed, events);
        // A level the loading state could not load ends the loop.
        if let Some(error) = self.app.states.take_failure() {
            self.error.get_or_insert(error);
        }
        if let (Some(graphics), Some((surface, size))) = (&mut self.graphics, window) {
            #[cfg(feature = "dev")]
            let drawing = Instant::now();
            let drawn = graphics.draw(&self.app.world, surface, size);
            #[cfg(feature = "dev")]
            if drawn.is_ok()
                && let Some(reload) = &mut self.reload
            {
                reload.frame(
                    &mut self.app.world,
                    &mut graphics.renderer,
                    &mut graphics.device,
                );
            }
            // The processor's work on the frame, the wait to show it aside;
            // and the GPU's times this render read back, for the frames
            // they were timed in. A frame that fails to draw ends the loop.
            #[cfg(feature = "dev")]
            if let Ok(present) = drawn {
                let work = drawing.elapsed().saturating_sub(present);
                self.app.debug.add_work(work);
                self.app
                    .debug
                    .rendered(drawing, graphics.renderer.gpu_times());
            }
            if let Err(error) = drawn {
                self.error.get_or_insert(error);
            }
        }
        #[cfg(feature = "dev")]
        {
            let now = nadir_platform::thread_alloc_counts();
            let allocs = crate::FrameAllocs(now.since(self.allocs_at_frame_end));
            *self.app.world.resource_mut::<crate::FrameAllocs>() = allocs;
            self.allocs_at_frame_end = now;
        }
    }
}

/// A game: its configuration, its [`World`] of entities and resources, and
/// its systems in stages. [`App::run`] opens the log file and the window,
/// and runs the main loop; [`App::update`] runs one frame without them.
///
/// Systems are functions of the world and the tick, or the frame, added to
/// a stage with a name. They run in stage order, then in the order they
/// were added (`docs/subsystems/ecs.md`), or as if they did
/// ([`Config::schedule`]). The engine adds its own first in their stages:
///
/// - `nadir::snapshot` (tick `Input`): copies each [`Transform`] into its
///   [`PrevTransform`], and gives one to every entity with a [`Sprite`] or
///   a [`Trail`](crate::Trail) and to the root of every drawn child;
/// - `nadir::groups` (tick `Input`): rebuilds [`Collisions`] with the groups
///   that run, if the game has stopped or started one since the last tick
///   ([`Groups`]);
/// - `nadir::saves` (tick `Input`): sends a [`SaveEvent`](crate::SaveEvent)
///   for each load made, and each save written, since the last tick
///   ([`Saves`](crate::Saves));
/// - `nadir::jobs` (tick `Input`): lands the background jobs of
///   [`Jobs`](crate::Jobs) due this tick, waiting for those not finished;
/// - `nadir::trails` (tick `Input`): keeps where the last tick left each
///   entity with a [`Trail`](crate::Trail) in its trail;
/// - `nadir::timers` (tick `Gameplay`): sends a
///   [`TimerFired`](crate::TimerFired) for each timer of the
///   [`Timers`](crate::Timers) that is due;
/// - `nadir::stat_expiry` (tick `Gameplay`): removes the modifiers that
///   expire this tick from each [`Stats`](crate::Stats), once the game has
///   stats ([`App::add_stats`]);
/// - `nadir::steering` (tick `Movement`): writes into the [`Velocity`] of
///   each entity with a [`Steering`](crate::Steering) the velocity its AI
///   wants, turned aside from its neighbors and the
///   [`Dangers`](crate::Dangers);
/// - `nadir::movement` (tick `Movement`): rebuilds [`Collisions`] and
///   moves every entity with a [`Velocity`], at its [`TimeScale`] if it has
///   one, sliding the ones with a [`Collider`];
/// - `nadir::parent_offsets` (tick `PostMovement`): puts each entity with
///   a [`Parent`] where its parent is, plus its offset turned by the
///   parent's rotation, and turns it with its parent;
/// - `nadir::triggers` (tick `PostMovement`): sends [`TriggerEnter`] and
///   [`TriggerExit`];
/// - `nadir::navigation` (tick `PostMovement`): forgets the paths of
///   entities despawned and searches the [`Navigation`](crate::Navigation)
///   requests, within its budget, or starts a background job for each;
/// - `nadir::animate` (frame `Animate`): advances every [`Animator`], at its
///   entity's [`TimeScale`] if it has one, and writes its frame into its
///   [`Sprite`], sends [`AnimationFinished`], mirrors the Sprite of each
///   entity that faces [`Facing::Left`], and unmirrors the rest with a
///   [`Facing`];
/// - `nadir::particles` (frame `Animate`): runs the
///   [`Particles`](crate::Particles): the pools of each
///   [`ParticleEmitter`](crate::ParticleEmitter), where its entity is
///   drawn, and the bursts asked for, over the frame's time;
/// - `nadir::sound` (frame `Extract`): puts the listener at the
///   [`AudioListener`], or else the camera, plays each [`AudioEmitter`] at
///   its entity, sends the track of the [`MusicArea`] the listener is in,
///   and calls [`Audio::update`](nadir_audio::Audio::update);
/// - `nadir::extract_sprites` (frame `Extract`): draws every [`Sprite`]
///   into the [`RenderFrame`], between the last two ticks, turned by its
///   entity's rotation and its own;
/// - `nadir::extract_level` (frame `Extract`): draws the tile layers of the
///   [`CurrentLevel`], with its background as the clear color, and those of
///   the levels in other groups;
/// - `nadir::extract_particles` (frame `Extract`): draws the particles of
///   each pool the camera's view meets;
/// - `nadir::extract_trails` (frame `Extract`): draws each
///   [`Trail`](crate::Trail) the camera's view meets, as a strip from where
///   its entity is drawn.
///
/// While the game is paused ([`StateMachine`]), `nadir::jobs`,
/// `nadir::trails`, `nadir::timers`, `nadir::stat_expiry`,
/// `nadir::steering`, `nadir::movement`, `nadir::parent_offsets`, `nadir::triggers` and
/// `nadir::navigation` do not run, the timers' clock and the background
/// jobs' ticks stand still, and the sound of the [`PausedBuses`] is held;
/// while it loads, `nadir::extract_sprites`,
/// `nadir::extract_level`, `nadir::extract_particles` and
/// `nadir::extract_trails` do not, and no tick does ([`App::update`],
/// ADR-0067). The systems that do run leave out the entities of the groups
/// that are stopped or hidden ([`Groups`]).
///
/// So a game sets velocities in `Gameplay`, and reacts to the moves after
/// the engine's, in `Movement` or `PostMovement`. It sets [`Facing`] and
/// plays clips in ticks too, and reacts to finished clips in frames.
///
/// The engine's resources:
///
/// - [`Input`], which latches the keys and buttons into the actions, and
///   holds the pointer and the wheel
/// - with [`App::add_actions`], the game's [`ActionMap`] and its
///   [`ActionState`], latched once a tick before the tick stages
/// - [`AssetServer`], loading from [`Config::assets`]
/// - [`RenderFrame`], emptied before the frame stages, which fill it; the
///   loop then draws it. Its `time`, which animated tiles show and
///   animators follow, is how long the simulation has run, ticks and
///   `alpha`, less the time it was paused.
/// - [`TileLayers`], the game's tile layers, which the frame's
///   `tile_layers` name and the loop draws from
/// - [`FrameStats`], what the last frame drew
/// - [`TickStats`], how long this frame's ticks took
/// - [`SimSpeed`], how fast the game runs, which the game sets, and
///   [`SimLag`], what this frame left out because it could not keep up
/// - [`FastForward`], which runs many ticks as fast as the machine can, once
///   the game or [`App::fast_forward`] starts one, and says how far it is
/// - [`Collisions`], the colliders
/// - [`Clips`], the clips that animators play
/// - [`TypeRegistry`], the reflected component types
/// - [`PrefabLibrary`], the prefabs the game loads, none until it loads
///   them
/// - [`CollisionLayers`], the names of the game's collision layers, none
///   until [`App::collision_layers`] gives them
/// - [`CurrentLevel`], the level [`App::load_level`] loaded, none until it
///   loads one, and those that [`App::load_level_into`] loaded into groups
/// - [`Groups`], which groups of entities run and which are drawn: all of
///   them, until the game stops or hides one
/// - [`StateMachine`], the game's state, [`GameState::Boot`](nadir_scene::GameState::Boot)
///   until the game replaces it or queues a transition
/// - [`Audio`](nadir_audio::Audio), the game's handle on the mixer, whose
///   buses start at [`Config::volumes`], [`AudioState`], what
///   `nadir::sound` plays, and [`PausedBuses`], the buses held while the
///   world stands still, which the game may set
/// - with [`App::play_replay`], [`Replay`], how far the replay got
/// - [`WindowSize`](crate::WindowSize), the size of the window the frame is
///   drawn at, [`ScaleFactor`](crate::ScaleFactor), its density, and
///   [`VirtualResolution`](crate::VirtualResolution), the virtual image's,
///   from [`Config::virtual_resolution`]
/// - [`UiEvents`](nadir_input::UiEvents), the frame's window events, for a
///   UI a frame system draws ([`App::update`]), and
///   [`TickUiEvents`](crate::TickUiEvents), those since the last tick, for
///   a UI a tick system runs, such as the game UI toolkit's
/// - [`DisplaySettings`](crate::DisplaySettings), fullscreen and vsync, as
///   [`Config`] opens the window, which [`App::run`] applies as they change
/// - [`Volumes`], from [`Config::volumes`], which the buses follow
///   ([`App::update`]), and [`UiSettings`](crate::UiSettings), the UI scale
///   and the language, at their defaults: [`App::run`] sets these and
///   [`DisplaySettings`](crate::DisplaySettings) from the settings file
/// - [`Quit`](crate::Quit), which ends [`App::run`] once a system asks
/// - [`Timers`](crate::Timers), the game's timers, of the key types
///   [`App::add_timers`] adds, each with its event,
///   [`TimerFired`](crate::TimerFired)
/// - with [`App::add_stats`], the table of the game's stats, an
///   `Arc<StatDefs>`
/// - [`Jobs`](crate::Jobs), the work that runs in the background while the
///   ticks go on, and [`JobPool`], the worker threads that run it and share
///   heavy loops, as many as [`Config::threads`] asks for
/// - [`Navigation`](crate::Navigation), the paths systems ask for
/// - [`Particles`](crate::Particles), the particles of the emitters and
///   the bursts
/// - [`Dangers`](crate::Dangers), the danger zones that steering keeps
///   out of, none until the game adds them
/// - the events [`TriggerEnter`], [`TriggerExit`] and [`AnimationFinished`]
/// - with the `dev` feature, `FrameAllocs`, what the last frame allocated,
///   and `DebugDraw`, the game's debug drawing
///   ([`App::add_debug_overlay`])
///
/// ```no_run
/// use nadir::prelude::*;
///
/// struct Spin(f32);
///
/// fn simulate(world: &World, tick: &Tick) {
///     // 60 times to a second of the game's time: move things by `tick.dt`.
///     world.resource_mut::<Spin>().0 += tick.dt;
/// }
///
/// fn main() -> Result<(), nadir::Error> {
///     App::new(Config {
///         title: "My game".into(),
///         ..Config::default()
///     })
///     .insert_resource(Spin(0.0))
///     .add_fixed_system(FixedStage::Gameplay, "simulate", simulate)
///     .add_frame_system(FrameStage::Ui, "show", |world, frame| {
///         // Once for each frame, after its ticks.
///         let _ = (world.resource::<Spin>().0, frame.alpha);
///     })
///     .run()
/// }
/// ```
pub struct App {
    config: Config,
    world: World,
    schedule: Schedule,
    actions: Actions,
    /// What the ticks of a fast-forward latch in place of the live input:
    /// nothing is down in it.
    no_input: Input,
    /// Latches the live input meanwhile, for no one to read.
    unheard: LatchFn,
    /// The game's player commands, once it adds their type.
    commands: Option<CommandHooks>,
    clock: FixedClock,
    /// The last frame's profile scopes (the `profile` feature of
    /// `nadir-core`, which `dev` turns on), collected as each frame starts
    /// so that the recorder keeps its buffer, and with `dev` given to the
    /// profiler.
    profile: Vec<ScopeRecord>,
    /// The folder of the shader files the hot reload watches: render's
    /// `shaders/`, or a test's.
    #[cfg(feature = "dev")]
    shader_dir: PathBuf,
    /// The mixer that [`Audio`](nadir_audio::Audio) sends to, until
    /// [`App::run`] hands it to the audio output, [`App::take_mixer`] takes
    /// it, or [`App::update`] drops it.
    mixer: Option<Mixer>,
    /// The debug UI and the game's debug windows.
    #[cfg(feature = "dev")]
    debug: crate::debug_ui::DebugTools,
    /// The game states' enter and exit systems, the loading, and the time
    /// held while paused.
    states: crate::states::States,
    /// The volumes the buses were last set to, which [`App::update`]
    /// compares the [`Volumes`] resource with.
    volumes: Volumes,
    /// The settings file, which only [`App::run`] reads and writes.
    settings: Option<SettingsFile>,
    /// The checks, the metrics and the channel of a demo build.
    #[cfg(feature = "diagnostics")]
    pub(crate) diagnostics: crate::diagnostics::Diagnostics,
}

impl App {
    /// An app with the engine's resources, components and systems, and no
    /// entities.
    ///
    /// Its [`AssetServer`] loads from [`Config::assets`]. With the `dev`
    /// feature, it reads the loose files there, watches each file loaded
    /// from then on for the hot reload of [`App::run`], and a failed asset
    /// shows its placeholder. Without it, it reads the cook's pack there,
    /// `game.kpak`, when there is one, and the loose files otherwise; a
    /// pack that does not open is logged, and every load then fails with
    /// its error (ADR-0041); and a failed asset shows nothing. With the
    /// `diagnostics` feature, a demo build, the folder in the environment
    /// variable `NADIR_ASSETS`, when it is set and not empty, takes the
    /// place of [`Config::assets`], which the app's config then holds
    /// (ADR-0114), and a failed asset shows its placeholder.
    ///
    /// Of the engine's components, [`Transform`], [`Velocity`], [`Player`],
    /// [`SaveId`], [`Facing`], [`Sprite`], [`Collider`],
    /// [`Hull`](crate::Hull), [`Animator`] and [`TimeScale`] are reflected,
    /// so that prefabs and levels can give them (ADR-0038), and so is
    /// [`Parent`], which only a save can give, as it names an entity. Saves
    /// keep [`Transform`], [`Player`], [`Facing`], [`Parent`] and
    /// [`TimeScale`]; the others a load rebuilds, or a prefab gives
    /// (ADR-0078).
    /// [`PrevTransform`] is the engine's own. Its resources include a
    /// [`PrefabLibrary`] with no prefabs, [`CollisionLayers`] with no names
    /// ([`App::collision_layers`]), [`SaveIds`](nadir_scene::SaveIds), which
    /// gives out save ids from 1, [`Saves`](crate::Saves), in no folder
    /// until [`App::run`], [`Timers`](crate::Timers), at tick 0 and of no
    /// key type until [`App::add_timers`] adds one, and
    /// [`UiEvents`](nadir_input::UiEvents) and
    /// [`TickUiEvents`](crate::TickUiEvents), which [`App::update`] fills.
    ///
    /// It makes the mixer, of [`AudioConfig::default`], and sets each bus
    /// to [`Config::volumes`], which it puts in the [`Volumes`] resource.
    /// It reads no settings file: [`App::run`] does. [`AudioListener`],
    /// [`AudioEmitter`] and [`MusicArea`] are not reflected: a game gives
    /// them in code.
    pub fn new(config: Config) -> Self {
        // A demo build reads the folder the studio names (ADR-0114).
        #[cfg(feature = "diagnostics")]
        let config = Config {
            assets: crate::diagnostics::assets_folder(
                config.assets,
                std::env::var_os(crate::diagnostics::ASSETS_VARIABLE),
            ),
            ..config
        };
        let on_failure = if crate::PLACEHOLDERS {
            OnFailure::Placeholder
        } else {
            OnFailure::Nothing
        };
        let mut world = World::new();
        world.insert_resource(Input::new());
        world.insert_resource(UiEvents::new());
        world.insert_resource(crate::TickUiEvents::new());
        world.insert_resource(Gamepads::default());
        #[cfg_attr(not(feature = "dev"), expect(unused_mut))]
        let mut server =
            crate::pack::asset_server(&config.assets, on_failure, !cfg!(feature = "dev"));
        // Watched from before the game's setup reads a file, so that the
        // hot reload of `App::run` sees an edit made after the read.
        #[cfg(feature = "dev")]
        if let Err(cause) = server.start_watcher() {
            nadir_core::log::warn!(
                "the assets will not reload: their watcher did not start: {cause}"
            );
        }
        world.insert_resource(server);
        world.insert_resource(RenderFrame::new());
        world.insert_resource(TileLayers::new());
        world.insert_resource(FrameStats::default());
        world.insert_resource(TickStats::default());
        world.insert_resource(SimSpeed::default());
        world.insert_resource(SimLag::default());
        world.insert_resource(FastForward::default());
        world.insert_resource(Groups::default());
        let pool = JobPool::new(config.threads.count());
        let mut schedule = crate::schedule::engine_systems();
        match config.schedule {
            ScheduleMode::Serial => {}
            ScheduleMode::Parallel if pool.workers() == 0 => warn!(
                "the parallel schedule has no worker threads, so the systems run one after \
                 another: give the app some with `Config::threads`"
            ),
            ScheduleMode::Parallel => {
                schedule.set_workers(Some(pool.background()));
            }
        }
        world.insert_resource(crate::Jobs::new(pool.background()));
        world.insert_resource(pool);
        world.insert_resource(Collisions::new());
        world.insert_resource(crate::Navigation::new());
        world.insert_resource(Clips::new());
        world.insert_resource(CollisionLayers::default());
        world.insert_resource(PrefabLibrary::new());
        world.insert_resource(CurrentLevel::default());
        world.insert_resource(StateMachine::default());
        world.insert_resource(AnimationClock::default());
        let sound = AudioConfig::default();
        let (audio, mixer) = nadir_audio::new(sound).expect("the default audio config is valid");
        // Queued, for the mixer's first callback.
        for bus in Bus::ALL {
            audio.set_bus_volume(bus, config.volumes.gain(bus), 0);
        }
        world.insert_resource(audio);
        world.insert_resource(AudioState::new(&sound));
        world.insert_resource(PausedBuses::default());
        world.insert_resource(HeldSound::new());
        #[cfg(feature = "dev")]
        world.insert_resource(crate::FrameAllocs::default());
        #[cfg(feature = "dev")]
        world.insert_resource(crate::hot_reload::Reloads::default());
        #[cfg(feature = "dev")]
        world.insert_resource(crate::DebugDraw::new());
        world.insert_resource(crate::WindowSize::default());
        world.insert_resource(crate::ScaleFactor::default());
        world.insert_resource(crate::VirtualResolution(config.virtual_resolution));
        world.insert_resource(crate::glue::Culling::new(config.virtual_resolution));
        world.insert_resource(crate::DisplaySettings {
            fullscreen: config.fullscreen,
            vsync: config.vsync,
        });
        world.insert_resource(config.volumes);
        world.insert_resource(UiSettings::default());
        world.insert_resource(crate::Quit::default());
        world.add_event::<TriggerEnter>();
        world.add_event::<TriggerExit>();
        world.add_event::<AnimationFinished>();
        world.insert_resource(SaveIds::new());
        world.insert_resource(crate::Saves::new(&config.version));
        world.insert_resource(crate::SavedLevel::default());
        world.insert_resource(crate::saves::SavedGroups::default());
        world.add_event::<crate::SaveEvent>();
        world.insert_resource(crate::Timers::new());
        world.insert_resource(crate::timers::TimerKeys::new());
        world.insert_resource(crate::Particles::new());
        world.insert_resource(crate::trails::TrailPoints::default());
        world.insert_resource(crate::Dangers::new());
        world.insert_resource(crate::steering::SteeringScratch::default());

        let mut registry = TypeRegistry::new();
        registry.register_saved_component::<Transform>();
        registry.register_component::<Velocity>();
        registry.register_saved_component::<Player>();
        registry.register_component::<SaveId>();
        registry.register_saved_component::<Facing>();
        registry.register_component::<Sprite>();
        registry.register_component::<Collider>();
        registry.register_component::<crate::Hull>();
        registry.register_component::<Animator>();
        registry.register_saved_component::<Parent>();
        registry.register_saved_component::<TimeScale>();
        registry.register_saved_component::<Group>();
        registry.register_saved_resource::<crate::SavedLevel>();
        registry.register_saved_resource::<crate::saves::SavedGroups>();
        registry.register_components(&mut world);
        world.insert_resource(registry);
        world.register::<PrevTransform>();
        world.register::<Sprite>();
        world.register::<Collider>();
        world.register::<crate::Hull>();
        world.register::<Parent>();
        world.register::<Animator>();
        world.register::<AudioListener>();
        world.register::<AudioEmitter>();
        world.register::<MusicArea>();
        world.register::<Tracked>();
        world.register::<crate::ParticleEmitter>();
        world.register::<crate::Trail>();
        world.register::<crate::Steering>();

        let volumes = config.volumes;
        #[cfg(feature = "diagnostics")]
        let diagnostics =
            crate::diagnostics::Diagnostics::new(&config.title, config.frame_rate_limit);
        Self {
            config,
            world,
            schedule,
            actions: Actions::none(),
            no_input: Input::new(),
            unheard: latch_into_nothing(),
            commands: None,
            clock: FixedClock::new(TICK_HZ, MAX_FRAME),
            profile: Vec::new(),
            #[cfg(feature = "dev")]
            shader_dir: PathBuf::from(nadir_render::SHADER_DIR),
            mixer: Some(mixer),
            #[cfg(feature = "dev")]
            debug: crate::debug_ui::DebugTools::new(),
            states: crate::states::States::new(),
            volumes,
            settings: None,
            #[cfg(feature = "diagnostics")]
            diagnostics,
        }
    }

    /// Takes the mixer, for a test or a tool that renders it itself
    /// ([`Mixer::render`]): [`App::run`] then opens no audio output. Take it
    /// before the first [`App::update`], which drops a mixer the app still
    /// holds: `None` then, and once it is taken.
    pub fn take_mixer(&mut self) -> Option<Mixer> {
        self.mixer.take()
    }

    /// Adds `resource`, or replaces the one of its type. It is `Send` and
    /// `Sync`, as threads can share the world (`World::insert_resource`).
    #[must_use]
    pub fn insert_resource<R: Send + Sync + 'static>(mut self, resource: R) -> Self {
        self.world.insert_resource(resource);
        self
    }

    /// Adds the event type `T`: the resource `Events<T>`, which the
    /// schedule clears (`World::add_event`).
    #[must_use]
    pub fn add_event<T: Clone + Send + Sync + 'static>(mut self) -> Self {
        self.world.add_event::<T>();
        self
    }

    /// Adds the reflected component type `T` to the world and to the
    /// [`TypeRegistry`], under its reflected name. A component that is not
    /// reflected is added with `app.world_mut().register::<T>()`.
    ///
    /// # Panics
    ///
    /// If another type has the same reflected name.
    #[must_use]
    pub fn register_component<T: Component + FromValue>(mut self) -> Self {
        self.world
            .resource_mut::<TypeRegistry>()
            .register_component::<T>();
        self.world.register::<T>();
        self
    }

    /// Adds the reflected component type `T`, as
    /// [`App::register_component`] does, as one that saves keep: a save
    /// writes each entity's of the type, and a load puts it back
    /// ([`Saves`](crate::Saves)). A component of a type registered without
    /// it is transient: a load rebuilds it, or the entity's prefab gives
    /// it.
    ///
    /// # Panics
    ///
    /// If another type has the same reflected name.
    #[must_use]
    pub fn register_saved_component<T: Component + FromValue>(mut self) -> Self {
        self.world
            .resource_mut::<TypeRegistry>()
            .register_saved_component::<T>();
        self.world.register::<T>();
        self
    }

    /// Adds the reflected resource type `T`, under its reflected name, as
    /// one that saves keep: a save writes the world's, and a load replaces
    /// it with the saved one ([`Saves`](crate::Saves)). Insert the resource
    /// too ([`App::insert_resource`]): a load of a save that has one fails
    /// in a world without it.
    ///
    /// # Panics
    ///
    /// If another resource type has the same reflected name.
    #[must_use]
    pub fn register_saved_resource<T: FromValue + 'static>(self) -> Self {
        self.world
            .resource_mut::<TypeRegistry>()
            .register_saved_resource::<T>();
        self
    }

    /// Adds the timer key type `K` ([`TimerKey`](crate::TimerKey)): the
    /// [`Timers`](crate::Timers) schedule timers keyed by it, and the
    /// game's systems hear them fire through the event
    /// [`TimerFired<K>`](crate::TimerFired). From then on, saves keep the
    /// timers ([`Saves`](crate::Saves)). Adding it again does nothing.
    ///
    /// # Panics
    ///
    /// If another key type has the same reflected name: a save could not
    /// tell their timers apart.
    #[must_use]
    pub fn add_timers<K: crate::TimerKey>(mut self) -> Self {
        crate::timers::add::<K>(&mut self.world);
        self
    }

    /// Gives the game its stats: `defs`, with every stat, stacking group and
    /// tag it uses. From then on:
    ///
    /// - an entity may have the component [`Stats`](crate::Stats), which
    ///   saves keep ([`Saves`](crate::Saves)), and which a prefab or a
    ///   level may give;
    /// - the world has the table, as the resource
    ///   `Arc<`[`StatDefs`](nadir_stats::StatDefs)`>`, which
    ///   [`Stats::new`](crate::Stats::new) takes;
    /// - the modifiers added with [`Stats::add_for`](crate::Stats::add_for)
    ///   expire, by timers of the engine's own key type, `StatExpiry`. So
    ///   saves keep the timers too, as with [`App::add_timers`].
    ///
    /// # Panics
    ///
    /// If the game gave its stats already: the blocks made from the first
    /// table would not fit the second. If a component type of the game's is
    /// named `Stats`, or a timer key type `StatExpiry`.
    #[must_use]
    pub fn add_stats(mut self, defs: nadir_stats::StatDefs) -> Self {
        assert!(
            !self.world.contains_resource::<Arc<nadir_stats::StatDefs>>(),
            "`App::add_stats` was called twice: a game has one table of stats"
        );
        self.world.insert_resource(Arc::new(defs));
        self.register_saved_component::<crate::Stats>()
            .add_timers::<crate::entity_stats::StatExpiry>()
    }

    /// Gives the game modes of its own, such as a campaign map and a battle:
    /// the values of its enum `M` ([`Mode`]), one of which it is in while it
    /// plays. That is a second state machine, inside
    /// [`GameState::InGame`](nadir_scene::GameState::InGame), so a game that
    /// uses no states starts in
    /// `StateMachine::new(GameState::InGame)`, or its modes never begin.
    ///
    /// - The resource [`Modes<M>`](Modes) says the mode, and a system asks it
    ///   for another ([`Modes::set`]). The engine changes the mode between
    ///   ticks, as it does the state.
    /// - Systems can run only in a mode ([`App::add_fixed_system_in_mode`],
    ///   [`App::add_frame_system_in_mode`]), and once as the game enters it
    ///   or leaves it ([`App::on_enter_mode`], [`App::on_exit_mode`]).
    /// - **A play** starts in the mode `first`: as the game comes to `InGame`
    ///   from its main menu, and from the loading of each level. To have one
    ///   start in another mode, set the mode in the menu, or along with the
    ///   state that loads the level. A mode asked for with a level is for that
    ///   level alone: if the game leaves the loading, for another level or for
    ///   its main menu, it is forgotten. A play ends as the game leaves for a
    ///   menu or a level.
    /// - **A pause** is a part of the play. It stops the mode's tick systems,
    ///   and its frame systems go on, so that what they draw stays behind the
    ///   pause menu.
    /// - **Saves** keep the mode, under the enum's name, and the change that
    ///   is queued, so a save made in a battle loads into the battle
    ///   ([`Saves`](crate::Saves)). A save from before the game had modes
    ///   loads into `first`.
    ///
    /// ```
    /// use std::time::Duration;
    ///
    /// use nadir::prelude::*;
    ///
    /// nadir::scene::reflect_enum! {
    ///     /// What the player is doing.
    ///     #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    ///     pub enum Scene { Map, Battle }
    /// }
    ///
    /// impl Mode for Scene {}
    ///
    /// /// The ships of a battle.
    /// struct Ships(u32);
    ///
    /// let mut app = App::new(Config::default())
    ///     .insert_resource(StateMachine::new(GameState::InGame))
    ///     .insert_resource(Ships(0))
    ///     .add_mode(Scene::Map)
    ///     .add_fixed_system_in_mode(Scene::Map, FixedStage::Gameplay, "meet", |world, tick| {
    ///         // Two fleets meet in the third tick.
    ///         if tick.index == 2 {
    ///             world.resource_mut::<Modes<Scene>>().set(Scene::Battle);
    ///         }
    ///     })
    ///     .on_enter_mode(Scene::Battle, "spawn_ships", |world, change| {
    ///         // A save of a battle has its ships already.
    ///         if !change.restored {
    ///             world.resource_mut::<Ships>().0 = 12;
    ///         }
    ///     });
    /// for _ in 0..3 {
    ///     app.update(Duration::from_nanos(16_666_667), &[]);
    /// }
    /// assert!(app.world().resource::<Modes<Scene>>().is(Scene::Battle));
    /// assert_eq!(app.world().resource::<Ships>().0, 12);
    /// ```
    ///
    /// # Panics
    ///
    /// If the game has modes already: it has one enum of them. If the enum has
    /// more than [`MAX_MODES`](nadir_scene::MAX_MODES) variants, or a saved
    /// resource of the game's has its name.
    #[must_use]
    pub fn add_mode<M: Mode>(mut self, first: M) -> Self {
        self.states.modes_mut().add(first);
        self.world.insert_resource(Modes::new(first));
        self.register_saved_resource::<Modes<M>>()
    }

    /// Loads the level `name`, `levels/<name>.klvl`, in place of the one the
    /// world holds, as [`load_level`](crate::load_level) says: its prefabs
    /// and tile sets are read before this returns, its entities spawned,
    /// and its tile layers drawn from the next frame.
    ///
    /// # Errors
    ///
    /// A [`LevelError`] if it cannot be loaded. The previous level is gone
    /// then, and nothing of the new one is in the world.
    pub fn load_level(&mut self, name: &str) -> Result<(), LevelError> {
        crate::load_level(&mut self.world, name)
    }

    /// Loads the level `name` into the group `group`, in place of the level
    /// which that group has, and beside those of the other groups, as
    /// [`load_level_into`](crate::load_level_into) says. While the game runs, a
    /// system asks [`Groups::load_level_into`] for the same.
    ///
    /// # Errors
    ///
    /// A [`LevelError`] if it cannot be loaded. The group's previous level is
    /// gone then, and nothing of the new one is in the world.
    pub fn load_level_into(&mut self, name: &str, group: Group) -> Result<(), LevelError> {
        crate::load_level_into(&mut self.world, name, group)
    }

    /// Removes the group `group`: its level, if it has one, and every entity in
    /// it, as [`unload_group`](crate::unload_group) says. While the game runs,
    /// a system asks [`Groups::unload`] for the same.
    pub fn unload_group(&mut self, group: Group) {
        crate::unload_group(&mut self.world, group);
    }

    /// Names the game's collision layers: bit 0 of a
    /// [`LayerMask`](nadir_collision::LayerMask) the first, bit 1 the next,
    /// and so on, as prefabs and levels write a collider's layers
    /// (`["World", "People"]`). It replaces the [`CollisionLayers`]
    /// resource, which has no names until then.
    ///
    /// # Panics
    ///
    /// If there are more than 32 names, one is empty, or two are the same.
    #[must_use]
    pub fn collision_layers(self, names: &[&str]) -> Self {
        *self.world.resource_mut::<CollisionLayers>() = CollisionLayers::new(names);
        self
    }

    /// Adds the game's actions, with their bindings: the resources
    /// [`ActionMap<A>`] and [`ActionState<A>`], whose state is latched from
    /// the input once a tick, before the tick stages.
    ///
    /// Read edges (`just_pressed`) in fixed systems. A frame system sees
    /// only the last tick's: it misses those of a frame's earlier ticks, and
    /// sees one again when a frame has no tick.
    ///
    /// # Panics
    ///
    /// An app has one action set: adding another type panics. Adding the
    /// same type again replaces its bindings. Adding actions while a replay
    /// plays panics: [`App::play_replay`] comes after `add_actions`.
    #[must_use]
    pub fn add_actions<A: ActionSet + Send + Sync>(mut self, map: ActionMap<A>) -> Self {
        let set = type_name::<A>();
        if let Some(existing) = self.actions.set {
            assert!(
                existing == set,
                "an App has one action set: it has `{existing}`, so it cannot add `{set}`",
            );
        }
        assert!(
            self.actions.replay.is_none(),
            "a replay is playing: play_replay must come after add_actions"
        );
        let bindings: Box<dyn KeptBindings> = Box::new(Kept::new(map.clone()));
        self.world.insert_resource(map);
        self.world.insert_resource(ActionState::<A>::new());
        self.actions = Actions {
            set: Some(set),
            latch: Box::new(|input, world| {
                let map = world.resource::<ActionMap<A>>();
                let mut state = world.resource_mut::<ActionState<A>>();
                input.latch(&map, &mut state);
            }),
            replay: None,
            bindings: Some(bindings),
        };
        self
    }

    /// Plays `replay` into the game's actions in place of the live input:
    /// each tick from the next on takes its [`ActionState<A>`] from the
    /// replay's next tick. It adds the resource [`Replay`], which says how
    /// far it got. The replay is read a tick ahead, so it is
    /// [`Replay::Ended`] as soon as its last tick has run, and the ticks
    /// after that are latched live.
    ///
    /// While it plays, the live input still reaches [`Input`], but not the
    /// actions. The pointer and the wheel stay live: replays do not hold
    /// them, so a fixed system that reads them does not replay. A replay of
    /// version 2 also holds each tick's player commands
    /// ([`App::add_player_commands`]), which take the place of those the
    /// tick sends: a click or a drag of the pointer that the game made a
    /// command replays. When the replay ends, the first live tick's edges
    /// are those of the live keys alone: an action held in the replay's
    /// last tick is not just released, and a key held all along is held but
    /// not just pressed.
    ///
    /// A damaged tick ends the replay as [`Replay::Failed`], after an error
    /// in the log; the ticks before it play. So does a tick whose commands
    /// the game's [`PlayerCommand`] type cannot read, or that has commands
    /// when the game added no type. A replay with no ticks is
    /// [`Replay::Ended`] at once. Playing another replay replaces this one.
    ///
    /// # Panics
    ///
    /// If the game's action set, added with [`App::add_actions`], is not
    /// `A`.
    #[must_use]
    pub fn play_replay<A: ActionSet>(mut self, replay: InputPlayer<'static, A>) -> Self {
        let set = type_name::<A>();
        assert!(
            self.actions.set == Some(set),
            "a replay of `{set}` plays into those actions: add them with add_actions first"
        );
        let replay = ReplayInput::new(replay, latch_into_nothing(), self.commands, &self.world);
        let status = match replay.ahead() {
            Ok(true) => Replay::Playing { ticks: 0 },
            Ok(false) => Replay::Ended { ticks: 0 },
            Err(error) => failed(0, error),
        };
        let playing = matches!(status, Replay::Playing { .. });
        self.actions.replay = playing.then(|| Box::new(replay) as Box<dyn PlayReplay>);
        if let Some(commands) = self.commands {
            (commands.set_replaying)(&self.world, playing);
        }
        self.world.insert_resource(status);
        self
    }

    /// Adds the game's player commands, of the type `C`: the resource
    /// [`PlayerCommands<C>`], through which its tick systems send and read
    /// the changes the player asks for through a UI or the pointer, which
    /// the actions do not hold. A replay holds each tick's, so that those
    /// changes replay too (ADR-0130).
    ///
    /// # Panics
    ///
    /// An app has one type of commands: adding another panics, and adding
    /// `C` again changes nothing. Adding them while a replay plays panics:
    /// [`App::play_replay`] comes after `add_player_commands`.
    #[must_use]
    pub fn add_player_commands<C: PlayerCommand>(mut self) -> Self {
        let set = type_name::<C>();
        if let Some(existing) = self.commands {
            assert!(
                existing.set == set,
                "an App has one type of player commands: it has `{}`, so it cannot add `{set}`",
                existing.set
            );
            return self;
        }
        assert!(
            self.actions.replay.is_none(),
            "a replay is playing: play_replay must come after add_player_commands"
        );
        self.world.insert_resource(PlayerCommands::<C>::new());
        self.commands = Some(CommandHooks::of::<C>());
        self
    }

    /// The [`world_hash`](crate::world_hash) of the world: the same after
    /// the same ticks of the same replay, from the same start, whatever the
    /// frames were, under the conditions that function gives.
    pub fn world_hash(&self) -> u64 {
        crate::world_hash(&self.world)
    }

    /// Adds a system to a stage of each simulation tick, after the stage's
    /// others. [`TICK_HZ`] ticks come to a second of the game's time
    /// ([`SimSpeed`]), however fast frames come.
    #[must_use]
    pub fn add_fixed_system(
        mut self,
        stage: FixedStage,
        name: &'static str,
        system: FixedSystem,
    ) -> Self {
        self.schedule.add_fixed(stage, name, system);
        self
    }

    /// Adds a system to a stage of each tick, as
    /// [`App::add_fixed_system`] does, with the types it reads and writes.
    /// Under [`ScheduleMode::Parallel`] it may run at the same time as the
    /// stage's others, on any thread; one added without an access runs alone,
    /// on the thread that runs the app.
    ///
    /// A borrow that `access` leaves out panics, under both schedules, and
    /// names the system and the type. [`Access`] says what else to declare. Of
    /// the engine's resources, [`Audio`](nadir_audio::Audio) alone changes
    /// through a shared borrow: a system that plays a sound writes it. One that
    /// splits a loop with the [`JobPool`] reads that.
    #[must_use]
    pub fn add_fixed_system_with(
        mut self,
        stage: FixedStage,
        name: &'static str,
        system: FixedSystem,
        access: Access,
    ) -> Self {
        self.schedule.add_fixed_with(stage, name, system, access);
        self
    }

    /// Adds a system to a stage of each frame, after the stage's others.
    /// A frame's stages run after its ticks.
    #[must_use]
    pub fn add_frame_system(
        mut self,
        stage: FrameStage,
        name: &'static str,
        system: FrameSystem,
    ) -> Self {
        self.schedule.add_frame(stage, name, system);
        self
    }

    /// Adds a system to a stage of each frame, as
    /// [`App::add_frame_system`] does, with the types it reads and writes, as
    /// [`App::add_fixed_system_with`] does for a tick's.
    #[must_use]
    pub fn add_frame_system_with(
        mut self,
        stage: FrameStage,
        name: &'static str,
        system: FrameSystem,
        access: Access,
    ) -> Self {
        self.schedule.add_frame_with(stage, name, system, access);
        self
    }

    /// Adds a system to a stage of each tick, as
    /// [`App::add_fixed_system`] does, to run only while the game is in a
    /// state of `state` ([`StateMachine`]): the state the tick started in,
    /// as transitions happen between ticks.
    #[must_use]
    pub fn add_fixed_system_in(
        mut self,
        state: StateKind,
        stage: FixedStage,
        name: &'static str,
        system: FixedSystem,
    ) -> Self {
        self.schedule
            .add_fixed_if(stage, name, system, state.condition());
        self
    }

    /// Adds a system to a stage of each tick, to run only while the game is
    /// in a state of `state`, as [`App::add_fixed_system_in`] does, with the
    /// types it reads and writes, as [`App::add_fixed_system_with`] does.
    /// `access` need not name the [`StateMachine`], which this adds.
    #[must_use]
    pub fn add_fixed_system_in_with(
        mut self,
        state: StateKind,
        stage: FixedStage,
        name: &'static str,
        system: FixedSystem,
        access: Access,
    ) -> Self {
        let access = access.reads_resource::<StateMachine>();
        self.schedule
            .add_fixed_if_with(stage, name, system, state.condition(), access);
        self
    }

    /// Adds a system to a stage of each frame, as
    /// [`App::add_frame_system`] does, to run only while the game is in a
    /// state of `state` ([`StateMachine`]): a loading screen in
    /// [`StateKind::Loading`], say, or a pause menu in
    /// [`StateKind::Paused`].
    #[must_use]
    pub fn add_frame_system_in(
        mut self,
        state: StateKind,
        stage: FrameStage,
        name: &'static str,
        system: FrameSystem,
    ) -> Self {
        self.schedule
            .add_frame_if(stage, name, system, state.condition());
        self
    }

    /// Adds a system to a stage of each frame, to run only while the game is
    /// in a state of `state`, as [`App::add_frame_system_in`] does, with the
    /// types it reads and writes, as [`App::add_fixed_system_in_with`] does
    /// for a tick's.
    #[must_use]
    pub fn add_frame_system_in_with(
        mut self,
        state: StateKind,
        stage: FrameStage,
        name: &'static str,
        system: FrameSystem,
        access: Access,
    ) -> Self {
        let access = access.reads_resource::<StateMachine>();
        self.schedule
            .add_frame_if_with(stage, name, system, state.condition(), access);
        self
    }

    /// Adds a system to run each time the game enters a state of `state`,
    /// between ticks, after the state's others, with the
    /// [`Transition`](nadir_scene::Transition): from where, to where. Its
    /// commands apply before the next tick. The state the game starts in is
    /// entered as the first frame starts, from `None`.
    ///
    /// The engine's own work comes after: entering
    /// [`GameState::Loading`](nadir_scene::GameState::Loading), the level
    /// loads a frame later, behind the loading screen ([`App::update`]).
    ///
    /// It can ask for another state or mode, a level for a group of entities
    /// ([`Groups::load_level_into`]), a save or a load, which comes before the
    /// next tick too. So a state that an enter system leaves at once gets no
    /// tick.
    #[must_use]
    pub fn on_enter(
        mut self,
        state: StateKind,
        name: &'static str,
        system: TransitionSystem,
    ) -> Self {
        self.states.systems_mut().on_enter(state, name, system);
        self
    }

    /// Adds a system to run each time the game leaves a state of `state`,
    /// between ticks, after the state's others and before the enter systems
    /// of the next, with the [`Transition`](nadir_scene::Transition). The
    /// [`StateMachine`] is still in the state it leaves while it runs.
    ///
    /// What it asks for, such as a save, comes once the game is in the next
    /// state, and before the next tick ([`App::update`]).
    #[must_use]
    pub fn on_exit(
        mut self,
        state: StateKind,
        name: &'static str,
        system: TransitionSystem,
    ) -> Self {
        self.states.systems_mut().on_exit(state, name, system);
        self
    }

    /// Adds a system to a stage of each tick, as [`App::add_fixed_system`]
    /// does, to run only while the game plays in the mode `mode`: not while
    /// it is paused. That is the mode the tick started in, as the modes
    /// change between ticks.
    ///
    /// # Panics
    ///
    /// If the game has no modes of `M` ([`App::add_mode`]).
    #[must_use]
    pub fn add_fixed_system_in_mode<M: Mode>(
        mut self,
        mode: M,
        stage: FixedStage,
        name: &'static str,
        system: FixedSystem,
    ) -> Self {
        self.check_mode::<M>();
        self.schedule
            .add_fixed_if(stage, name, system, Modes::tick_condition(mode));
        self
    }

    /// Adds a system to a stage of each tick, to run only while the game
    /// plays in the mode `mode`, as [`App::add_fixed_system_in_mode`] does,
    /// with the types it reads and writes, as [`App::add_fixed_system_with`]
    /// does. `access` need not name the [`StateMachine`] and the
    /// [`Modes<M>`](Modes), which this adds to read: a system that asks for
    /// another mode writes the [`Modes<M>`](Modes).
    ///
    /// # Panics
    ///
    /// If the game has no modes of `M` ([`App::add_mode`]).
    #[must_use]
    pub fn add_fixed_system_in_mode_with<M: Mode>(
        mut self,
        mode: M,
        stage: FixedStage,
        name: &'static str,
        system: FixedSystem,
        access: Access,
    ) -> Self {
        self.check_mode::<M>();
        let access = access
            .reads_resource::<StateMachine>()
            .reads_resource::<Modes<M>>();
        self.schedule
            .add_fixed_if_with(stage, name, system, Modes::tick_condition(mode), access);
        self
    }

    /// Adds a system to a stage of each frame, as [`App::add_frame_system`]
    /// does, to run only while the game is in the mode `mode`, paused or not,
    /// so that what it draws stays behind a pause menu. A system that must
    /// stop with the pause asks the [`StateMachine`] itself.
    ///
    /// # Panics
    ///
    /// If the game has no modes of `M` ([`App::add_mode`]).
    #[must_use]
    pub fn add_frame_system_in_mode<M: Mode>(
        mut self,
        mode: M,
        stage: FrameStage,
        name: &'static str,
        system: FrameSystem,
    ) -> Self {
        self.check_mode::<M>();
        self.schedule
            .add_frame_if(stage, name, system, Modes::frame_condition(mode));
        self
    }

    /// Adds a system to a stage of each frame, to run only while the game is
    /// in the mode `mode`, as [`App::add_frame_system_in_mode`] does, with the
    /// types it reads and writes, as [`App::add_frame_system_with`] does.
    /// `access` need not name the [`Modes<M>`](Modes), which this adds to
    /// read.
    ///
    /// # Panics
    ///
    /// If the game has no modes of `M` ([`App::add_mode`]).
    #[must_use]
    pub fn add_frame_system_in_mode_with<M: Mode>(
        mut self,
        mode: M,
        stage: FrameStage,
        name: &'static str,
        system: FrameSystem,
        access: Access,
    ) -> Self {
        self.check_mode::<M>();
        let access = access.reads_resource::<Modes<M>>();
        self.schedule
            .add_frame_if_with(stage, name, system, Modes::frame_condition(mode), access);
        self
    }

    /// Adds a system to run each time the game enters the mode `mode`,
    /// between ticks, after the mode's others, with the
    /// [`ModeChange`](nadir_scene::ModeChange): from which mode, `None` as a
    /// play starts, and whether a save brought the play's world, whose things
    /// are then there already. Its commands apply before the next tick.
    ///
    /// As a play starts, the mode's enter systems run after those of the
    /// state ([`App::on_enter`]), and after a save that is loaded is restored.
    ///
    /// It can ask for another mode or state, a level for a group of entities
    /// ([`Groups::load_level_into`]), a save or a load, which comes before the
    /// next tick too ([`App::update`]).
    ///
    /// # Panics
    ///
    /// If the game has no modes of `M` ([`App::add_mode`]).
    #[must_use]
    pub fn on_enter_mode<M: Mode>(
        mut self,
        mode: M,
        name: &'static str,
        system: ModeSystem<M>,
    ) -> Self {
        let systems = self.states.modes_mut().systems_mut::<M>();
        systems.on_enter(mode, name, system);
        self
    }

    /// Adds a system to run each time the game leaves the mode `mode`,
    /// between ticks, after the mode's others and before the enter systems of
    /// the next, with the [`ModeChange`](nadir_scene::ModeChange): to which
    /// mode, or `None` as the play ends. [`Modes`] still says the mode it
    /// leaves while it runs.
    ///
    /// As a play ends, the mode's exit systems run before those of the state
    /// ([`App::on_exit`]), which then find the mode that the next play starts
    /// in, and before a save that is loaded replaces the world.
    ///
    /// What it asks for comes once the game is in the next mode, and before
    /// the next tick ([`App::update`]).
    ///
    /// # Panics
    ///
    /// If the game has no modes of `M` ([`App::add_mode`]).
    #[must_use]
    pub fn on_exit_mode<M: Mode>(
        mut self,
        mode: M,
        name: &'static str,
        system: ModeSystem<M>,
    ) -> Self {
        let systems = self.states.modes_mut().systems_mut::<M>();
        systems.on_exit(mode, name, system);
        self
    }

    /// Panics if the game has no modes of `M`.
    fn check_mode<M: Mode>(&mut self) {
        self.states.modes_mut().systems_mut::<M>();
    }

    /// Adds a window to the debug UI, in development builds (feature
    /// `dev`): `toggle` shows and hides it, and it starts hidden. While it
    /// shows, `window` fills it with widgets each frame, after the frame
    /// stages, through the [`Ui`](nadir_debug::Ui) of
    /// [`nadir::debug`](crate::debug).
    ///
    /// - It shows at `first`, in the debug UI's units, the first time;
    ///   [`App::run`] keeps its place, its size and whether it is collapsed
    ///   from then on, across runs, in `debug_ui.jsonc` in the game's
    ///   settings folder, by its name: its title, or the explicit ID after
    ///   `##` in `"Title##id"`.
    /// - It is drawn after the game's UI, over it, in the engine's own
    ///   font, at the player's UI scale
    ///   ([`UiSettings::scale`](crate::UiSettings::scale)), or, where they
    ///   chose none, at the window's scale factor rounded to a whole
    ///   number.
    /// - While the pointer is over a debug window, or a debug widget is held,
    ///   the game's actions do not see the mouse's buttons or the wheel;
    ///   while one of its text fields has the keyboard, they do not see the
    ///   keys (`Input::set_capture`, which the debug UI then sets; a replay
    ///   still plays). A press goes where the pointer was when it went
    ///   down, by the windows drawn in the frame before.
    /// - `toggle` works whenever it is pressed, a text field's keyboard or
    ///   not, and the game's actions see it too, as they see any key no
    ///   debug field has. One key may toggle several windows.
    /// - `window` gets the world to read, or to change through its
    ///   resources and storages, as a frame system does.
    /// - The engine has five windows of its own, hidden at start: the
    ///   stats overlay on F1, named `nadir::stats`; the inspector on F2,
    ///   `nadir::inspector`, which outlines the entity it shows and writes
    ///   its prefabs into the folder `prefabs` beside the log file; the
    ///   profiler on F3, `nadir::profiler`, which writes its traces beside
    ///   the log file; the debug drawing on F4, `nadir::debug_draw`, whose
    ///   ticked overlays draw into the world while it is open; and the
    ///   console on the backtick, `nadir::console`
    ///   ([`App::add_console_command`]; `docs/subsystems/debug-tools.md`).
    ///   A game's window on one of those keys shows and hides with it.
    /// - F5, F6 and F7 control the game's time: pause, step a tick, scale
    ///   (with Shift, down). A game's window on one of them still shows
    ///   and hides, and the time changes too.
    ///
    /// Only [`App::run`] reads and writes `debug_ui.jsonc`:
    /// [`App::update`] and [`App::offscreen`] start each window at `first`.
    #[cfg(feature = "dev")]
    #[must_use]
    pub fn add_debug_window(
        mut self,
        toggle: nadir_core::Key,
        title: &'static str,
        first: nadir_core::Rect,
        window: crate::DebugWindow,
    ) -> Self {
        self.debug.add(toggle, title, first, window);
        self
    }

    /// Adds the overlay `name` to the game's debug drawing
    /// ([`DebugDraw`](crate::DebugDraw)): in development builds only
    /// (feature `dev`).
    ///
    /// - It is a checkbox in the debug drawing's window, on F4, named
    ///   `nadir::debug_draw`, under the engine's own overlays, ticked at
    ///   first: the window grows a row for it.
    /// - A system draws in it with the pen
    ///   [`DebugDraw::pen`](crate::DebugDraw::pen) gives while the window is
    ///   open and the box ticked, and none otherwise.
    /// - An overlay of a name already added is not added again.
    #[cfg(feature = "dev")]
    #[must_use]
    pub fn add_debug_overlay(mut self, name: &'static str) -> Self {
        if self
            .world
            .resource_mut::<crate::DebugDraw>()
            .add_overlay(name)
        {
            self.debug.add_overlay_row();
        }
        self
    }

    /// Adds a command to the debug console, under `usage`, whose first word
    /// is its name, followed by its arguments, with `help`, a line of what
    /// it does: in development builds only (feature `dev`).
    ///
    /// - The console is a window of the engine's on the backtick (`` ` ``,
    ///   [`Key::Grave`](nadir_core::Key::Grave)), named `nadir::console`:
    ///   a command line, with history and Tab completion, under the log's
    ///   records and what the commands print. Its commands are `help` and
    ///   the engine's (`schedule`, `spawn`, `tp`, `timescale`, `level`,
    ///   `reload`, `profile dump`, `log level`, `quit`;
    ///   `docs/subsystems/debug-tools.md`).
    /// - The usage names each argument: a word to type as it is, a value
    ///   (`<x>`, or `[x]` if it may be left out), or a choice (`<on|off>`).
    ///   A line that does not fit it is refused with why, and `command` is
    ///   not called.
    /// - `command` gets the world, as a debug window does, the arguments,
    ///   and where to print. Commands it queues apply after the next tick
    ///   or the next frame's stages.
    /// - A command of a name already there replaces it, the engine's too. A
    ///   usage that starts with no name (a placeholder, a quote, `help`) is
    ///   logged as an error, and nothing is added.
    #[cfg(feature = "dev")]
    #[must_use]
    pub fn add_console_command(
        mut self,
        usage: &str,
        help: &str,
        command: crate::ConsoleCommand,
    ) -> Self {
        self.debug.add_command(usage, help, command);
        self
    }

    /// Adds the game's check `check`, named `name`, whose faults are as
    /// severe as `level`, in demo builds (feature `diagnostics`; ADR-0113).
    /// It runs after each tick, after the engine's checks, while a channel
    /// is open ([`App::run`], [`App::connect_diagnostics`]), it is on, and
    /// its category, `game`, is on and sends findings as severe as `level`:
    /// the studio sets these.
    ///
    /// - `name` is 1 to 64 ASCII lowercase letters, digits and `_`, the
    ///   first a letter, as `ammo_not_negative`, and names no other check,
    ///   the engine's included (`nadir::diagnostics`). Otherwise the log
    ///   says why, as an error, and nothing is added.
    /// - `check` gets the world, to read it, and [`Faults`] to tell of
    ///   each fault it finds. The first fault of each second is sent, with
    ///   how many it found in the second.
    ///
    /// A game adds its checks behind a `diagnostics` feature of its own,
    /// which turns this one on.
    ///
    /// [`Faults`]: crate::diagnostics::Faults
    #[cfg(feature = "diagnostics")]
    #[must_use]
    pub fn add_diagnostic(
        mut self,
        name: &'static str,
        level: crate::diagnostics::Severity,
        check: crate::diagnostics::Diagnostic,
    ) -> Self {
        self.diagnostics.add(name, level, check);
        self
    }

    /// Opens the diagnostics' channel in demo builds (feature
    /// `diagnostics`; ADR-0113), for a test, a benchmark or a tool that
    /// reads the records itself: [`App::run`] opens one on the standard
    /// output and input instead. Returns where the studio's settings go in,
    /// and where the records come out, in place of any channel before.
    ///
    /// - The first record is the channel's first line,
    ///   [`Record::Diagnostics`](crate::diagnostics::Record::Diagnostics),
    ///   with the game's title, cut to 256 bytes, and the engine's version.
    ///   Then come the log's records, from the oldest the log's ring buffer
    ///   holds, and, as each [`App::update`] runs, the checks' findings and
    ///   the metrics at the end of each second of the frames' lengths
    ///   (`nadir::diagnostics`).
    /// - The channel holds `capacity` records, at least one: what comes
    ///   while it is full is dropped and counted, and the count sent at the
    ///   end of the second, never waited for.
    /// - Each setting sent in applies as the next frame starts: no first
    ///   `studio` line is needed here.
    /// - With no channel, the checks do not run. Once the records' receiver
    ///   is dropped, the channel closes, the log says so, and the checks
    ///   stop.
    #[cfg(feature = "diagnostics")]
    pub fn connect_diagnostics(
        &mut self,
        capacity: usize,
    ) -> (
        std::sync::mpsc::SyncSender<crate::diagnostics::Control>,
        std::sync::mpsc::Receiver<crate::diagnostics::Record>,
    ) {
        self.diagnostics.connect(capacity)
    }

    /// The world, to read it.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// The world, for setup: spawning entities, loading assets,
    /// registering components that are not reflected.
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// The debug UI's state, for the tests beside it.
    #[cfg(all(test, feature = "dev"))]
    pub(crate) fn debug_tools(&mut self) -> &mut crate::debug_ui::DebugTools {
        &mut self.debug
    }

    /// The game states' side of the app, for the tests beside it.
    #[cfg(test)]
    pub(crate) fn states(&mut self) -> &mut crate::states::States {
        &mut self.states
    }

    /// The systems, in stages: [`Schedule::describe`] lists them in the
    /// order they run.
    pub fn schedule(&self) -> &Schedule {
        &self.schedule
    }

    /// Asks for a fast-forward of `ticks` ticks, which spends
    /// `budget_per_frame` of each frame's time on them, from the next
    /// [`App::update`]: what [`FastForward::start`] does, which a system of
    /// the game calls. [`FastForward`] says how one runs, and when it ends.
    ///
    /// With no end to the budget, one call of [`App::update`] runs them all,
    /// as a test or a tool may want:
    ///
    /// ```
    /// use std::time::Duration;
    ///
    /// use nadir::prelude::*;
    ///
    /// let mut app = App::new(Config::default());
    /// app.fast_forward(3_600, Duration::MAX);
    /// app.update(Duration::ZERO, &[]);
    /// // A minute of the game's time.
    /// assert_eq!(app.world().resource::<FastForward>().ticks_run(), 3_600);
    /// ```
    pub fn fast_forward(&mut self, ticks: u64, budget_per_frame: Duration) {
        self.world
            .resource_mut::<FastForward>()
            .start(ticks, budget_per_frame);
    }

    /// Runs one frame that comes `elapsed` after the last, with the events
    /// that came before it, without drawing it:
    ///
    /// 1. collects the profile scopes recorded since the last frame
    ///    started, with the `profile` feature of `nadir-core`, so that they
    ///    do not pile up; with the `dev` feature, which turns it on, it
    ///    gives them to the profiler with the last frame's timing; with the
    ///    `diagnostics` feature, it counts the last frame's allocations and
    ///    applies the studio's settings sent since;
    /// 2. feeds the events to [`Input`], holding back from the game's
    ///    actions, with the `dev` feature, what the debug UI has;
    /// 3. makes the changes of the game's state and mode, and of the levels of
    ///    its groups, that were asked for since the last frame's stages, if
    ///    any (the first frame enters the state the game starts in), and takes
    ///    the loading a step on (below).
    ///    A save or a load asked for since then waits for the first tick, or
    ///    for the frame stages if there is none;
    /// 4. runs the ticks that are due, of a frame `elapsed` long at the
    ///    game's [`SimSpeed`], [`MAX_TICKS_PER_FRAME`](crate::MAX_TICKS_PER_FRAME)
    ///    at most, or with the `dev` feature as the time controls leave the
    ///    game's time (none while paused but a tick for each F6, whatever
    ///    the speed; `elapsed` times the scale of F7 or the console's
    ///    `timescale`, and times the speed). While a [`FastForward`] runs,
    ///    its ticks come in their place, for as long as its budget of time.
    ///    For each tick, it
    ///    latches the actions, or takes them from the replay that
    ///    [`App::play_replay`] plays, with the `dev` feature counts the
    ///    tick off the debug drawing's marks of ticks
    ///    ([`App::add_debug_overlay`]), runs the tick stages, which apply
    ///    their commands, and then makes what the tick asked for (below); with
    ///    the `diagnostics` feature and a channel connected, it then sends the
    ///    log's records and runs the checks of a tick;
    /// 5. sets [`TickStats`] and [`SimLag`];
    /// 6. empties the [`RenderFrame`], sets its `time` to how long the
    ///    simulation has run, less the time it was paused, and runs the
    ///    frame stages, then makes what they asked for (below);
    /// 7. with the `dev` feature, fills the open debug windows into the
    ///    `RenderFrame`'s UI, after the game's
    ///    ([`App::add_debug_window`]), draws the game's debug drawing while
    ///    F4's window is open ([`App::add_debug_overlay`]), and then loads
    ///    the level the console's `level` asked for, if it did;
    /// 8. with the `diagnostics` feature and a channel connected
    ///    (`App::connect_diagnostics`), runs the checks of a frame, sends
    ///    the log's records, and at the end of each second, the sum of the
    ///    frames' `elapsed`, sends what the checks found, the records
    ///    dropped so far, and the second's metrics.
    ///
    /// The game states ([`StateMachine`], ADR-0067) and the game's own modes
    /// ([`Modes`], ADR-0143) change only between ticks, and a save is made or
    /// loaded there too ([`Saves`](crate::Saves)), as are the levels that
    /// groups of entities get and lose ([`Groups`], ADR-0144). So a tick runs
    /// to its end in the state and the mode it started in, and no load
    /// replaces its world. What was asked for comes in this order: the levels
    /// of groups, the save or the load, the transition, the change of mode.
    /// Then comes what their enter and exit systems ask for, in the same
    /// order, until nothing is left. No tick
    /// runs in between, so a replay meets all that a tick leads to right after
    /// that tick, whatever its frames. What a frame system asks for comes at
    /// the end of its frame. After 32 changes in a row, as where two systems
    /// ask for each other's state, the engine logs a warning, and leaves the
    /// rest until after the next tick or the frame stages.
    ///
    /// In [`GameState::Loading`](nadir_scene::GameState::Loading) no tick runs
    /// and the clock is not told the time, so the tick after the loading is
    /// the one after the last before it, however long it took; the frame
    /// stages run, with the frame's real `dt`, and the engine does not draw
    /// the world, so that the game's loading screen, its frame systems of
    /// [`StateKind::Loading`], shows on the clear color. Once a frame's
    /// stages have run in the state, the next frame loads its level with
    /// [`load_level`](crate::load_level), in place of the last, whose
    /// `Scope::Level` it unloads; the frames after wait until the asset
    /// server has no load pending, where they are drawn ([`App::run`],
    /// [`App::offscreen`]), and not at all here; then the game goes to
    /// [`GameState::InGame`](nadir_scene::GameState::InGame). A level that
    /// does not load, or, without the `dev` and `diagnostics` features, one
    /// of whose textures failed to load, be it a group's, is logged, the game
    /// stays in the state, and [`App::run`] ends with [`Error::Level`] after
    /// showing it to the player. In
    /// [`GameState::Paused`](nadir_scene::GameState::Paused) the
    /// ticks come, but the engine's systems that move the world do not run,
    /// nor do the tick systems of the game's mode
    /// ([`App::add_fixed_system_in_mode`]), and the frames' time stands still,
    /// and so do animators, animated tiles and the sound of the
    /// [`PausedBuses`].
    ///
    /// The engine's scopes are `nadir::tick` (each tick),
    /// `nadir::frame_stages` and `nadir::debug_ui`, beside each system's
    /// (`docs/subsystems/ecs.md`); [`App::run`] adds `nadir::render`,
    /// `nadir::present` and `nadir::finish_loads` for the drawing.
    ///
    /// [`App::run`] calls it once a frame, then draws the `RenderFrame`.
    /// Tests, benchmarks and headless runs call it themselves. A frame of
    /// `Duration::from_nanos(16_666_667)` runs one tick: the third of a
    /// nanosecond it holds past a tick adds up to another only after 50
    /// million frames. Asset loads finish only in a drawn frame, so a
    /// headless run finishes none: tick systems must not depend on whether
    /// an asset has loaded.
    ///
    /// The frame's events go to [`Input`], and to the
    /// [`UiEvents`](nadir_input::UiEvents) resource, cleared first, so that
    /// a frame system can drive a UI of its own with them, as the studio
    /// drives its debug UI (`nadir-debug`). They stay there until the next
    /// call, in every build. They also go to the
    /// [`TickUiEvents`](crate::TickUiEvents) resource, which each tick
    /// empties once it has run, for a UI that runs in ticks. A scale factor
    /// among them sets [`ScaleFactor`](crate::ScaleFactor).
    ///
    /// Before the ticks, the [`PausedBuses`] fall silent over 50 ms if the
    /// world stands still, and rise again if it goes on. After the frame
    /// stages, each bus whose volume the [`Volumes`] resource changed moves
    /// to it over 50 ms.
    ///
    /// It plays no sound. Its first call drops the mixer, unless
    /// [`App::take_mixer`] took it, and [`Audio`](nadir_audio::Audio) then
    /// does nothing: so tests, benchmarks, headless runs and
    /// [`App::offscreen`] are silent, and [`App::run`] after it opens no
    /// audio output.
    pub fn update(&mut self, elapsed: Duration, events: &[Event]) {
        #[cfg(feature = "dev")]
        let started = Instant::now();
        // The frame's own length, before the time controls change it.
        #[cfg(feature = "diagnostics")]
        let frame_length = elapsed;
        #[cfg(feature = "diagnostics")]
        self.diagnostics.start_frame();
        profile::take_frame(&mut self.profile);
        // Records came back, so the feature is on. The recorder gets this
        // buffer back next frame: make it big enough that a frame of many
        // ticks does not grow it.
        if !self.profile.is_empty() {
            let more = PROFILE_RECORDS.saturating_sub(self.profile.len());
            self.profile.reserve(more);
        }
        #[cfg(feature = "dev")]
        self.debug.start_profile(started, &self.profile);
        // Nothing renders it here: dropped, it leaves no queue to fill.
        self.mixer = None;
        {
            let mut input = self.world.resource_mut::<Input>();
            let mut ui = self.world.resource_mut::<UiEvents>();
            let mut tick_ui = self.world.resource_mut::<crate::TickUiEvents>();
            let mut scale = self.world.resource_mut::<crate::ScaleFactor>();
            ui.clear();
            #[cfg(feature = "dev")]
            self.debug.start_frame(&mut input);
            for event in events {
                #[cfg(feature = "dev")]
                self.debug.handle(&mut input, event);
                input.handle(event);
                ui.handle(event);
                tick_ui.handle(event);
                if let Event::ScaleFactorChanged(factor) = *event
                    && factor.is_finite()
                    && factor > 0.0
                {
                    scale.0 = factor;
                }
            }
        }
        // Between the last frame's stages and this frame's ticks: what was
        // queued since, and the loading's next step.
        self.states.start_frame(&mut self.world);
        // The time controls (F5 to F7) and the console's `timescale` pause,
        // step and scale the game's time, under the speed the game set.
        // While they have it paused, that speed has nothing to scale but
        // F6's steps, which are a tick each at any speed.
        #[cfg(feature = "dev")]
        let stepping = self.debug.game_time_is_paused();
        #[cfg(not(feature = "dev"))]
        let stepping = false;
        #[cfg(feature = "dev")]
        let elapsed = self.debug.game_time(elapsed);
        let speed_now = |world: &World| if stepping { 1.0 } else { speed::of(world) };
        // A fast-forward runs its ticks in place of those that are due,
        // within this budget of the frame's time.
        let forward = fast_forward::start_frame(&self.world);
        if forward.is_some() {
            self.drop_input();
        }
        held_sound::follow(&self.world, stepping);
        if stepping || forward.is_some() {
            // Nor do ticks run that the frame which began a loading left.
            self.clock.cap_ticks(0);
        }
        // While loading, no tick runs and the clock is not told the time, so
        // the first tick after it comes as if the loading took no time. Nor
        // is it told while a fast-forward runs, but of F6's steps.
        let told = crate::states::ticks_run(&self.world) && (stepping || forward.is_none());
        let (frame, lag) = if told {
            speed::begin_frame(&mut self.clock, elapsed, speed_now(&self.world))
        } else {
            let frame = Frame {
                dt: elapsed.min(MAX_FRAME).as_secs_f32(),
                alpha: self.clock.alpha(),
            };
            (frame, SimLag::default())
        };
        let mut stats = TickStats::default();
        let ticking = Instant::now();
        while crate::states::ticks_run(&self.world) {
            let tick = match forward {
                // One at least, so that it goes on whatever its budget is.
                Some(budget) if !stepping => {
                    if stats.ticks > 0 && ticking.elapsed() >= budget {
                        break;
                    }
                    self.clock.step()
                }
                _ => match self.clock.consume_tick() {
                    Some(tick) => tick,
                    None => break,
                },
            };
            profile_scope!("nadir::tick");
            let start = Instant::now();
            if forward.is_some() {
                fast_forward::count_tick(&self.world);
            }
            let replayed = {
                let mut input = self.world.resource_mut::<Input>();
                match &mut self.actions.replay {
                    Some(replay) => {
                        let ticks = replay.latch(&mut input, &self.world);
                        *self.world.resource_mut::<Replay>() = Replay::Playing { ticks };
                        true
                    }
                    None => {
                        let input = match forward {
                            Some(_) => &mut self.no_input,
                            None => &mut *input,
                        };
                        (self.actions.latch)(input, &self.world);
                        false
                    }
                }
            };
            // The tick counts off the debug drawing's marks of ticks.
            #[cfg(feature = "dev")]
            self.world.resource_mut::<crate::DebugDraw>().start_tick();
            // The timers' clock counts the ticks that move the world, from
            // before the tick's first stage, so that each of its systems
            // reads the same tick.
            if crate::states::not_paused(&self.world) {
                self.world.resource_mut::<crate::Timers>().advance();
            }
            self.schedule.run_fixed(&mut self.world, &tick);
            // A UI that runs in ticks has read what was typed, and the
            // tick's systems have made the player's commands.
            self.world.resource_mut::<crate::TickUiEvents>().clear();
            if let Some(commands) = self.commands {
                (commands.end_tick)(&self.world);
            }
            if replayed {
                self.end_replay_tick();
            }
            // The tick counts in the frames' time as played or as paused by
            // the state it ran in.
            let time = simulated_time(&self.clock);
            self.states.frame_time(&self.world, time);
            // Between ticks: the levels of groups this tick asked for, a save
            // or load on the world that leaves, then a transition it queued
            // and a change of mode, and what their systems ask for.
            self.states.settle(&mut self.world);
            // A tick that stopped the game, or asked for a fast-forward, is
            // the last, though the frame held more.
            if speed_now(&self.world) == 0.0 || fast_forward::is_due(&self.world) {
                self.clock.cap_ticks(0);
            }
            let took = start.elapsed();
            stats.ticks += 1;
            stats.time += took;
            stats.longest = stats.longest.max(took);
            #[cfg(feature = "diagnostics")]
            self.diagnostics.after_tick(&self.world, took);
            if forward.is_some() && !fast_forward::goes_on(&self.world) {
                break;
            }
        }
        *self.world.resource_mut::<TickStats>() = stats;
        *self.world.resource_mut::<SimLag>() = lag;
        let time = self
            .states
            .frame_time(&self.world, simulated_time(&self.clock));
        {
            let mut out = self.world.resource_mut::<RenderFrame>();
            out.clear();
            out.time = time;
        }
        {
            profile_scope!("nadir::frame_stages");
            self.schedule.run_frame(&mut self.world, &frame);
        }
        // After the frame stages: what they asked for, in the same order.
        self.states.end_frame(&mut self.world);
        self.follow_volumes(VOLUME_FADE_MS);
        #[cfg(feature = "dev")]
        {
            profile_scope!("nadir::debug_ui");
            self.debug.frame(
                &self.world,
                &self.schedule,
                self.config.virtual_resolution,
                frame.alpha,
            );
            // The console's `level`, which needs the world whole.
            if let Some(name) = self.debug.take_level() {
                let result = crate::load_level(&mut self.world, &name);
                self.debug.level_loaded(&name, result);
            }
        }
        #[cfg(feature = "diagnostics")]
        self.diagnostics.after_frame(&self.world, frame_length);
        #[cfg(feature = "dev")]
        self.debug.add_work(started.elapsed());
    }

    /// Opens the log file and the window, and runs the main loop until the
    /// user closes the window, a system asks to [`Quit`](crate::Quit), or,
    /// with the `dev` feature, the console's `quit` does. After each frame
    /// it applies the [`DisplaySettings`](crate::DisplaySettings) that
    /// changed: it enters or leaves fullscreen, and turns vsync on or off,
    /// putting back the value that holds where the driver refuses it.
    ///
    /// Before the window opens, it reads the settings file,
    /// `settings.jsonc` in the game's settings folder (on Linux
    /// `~/.config/<game>`), and applies it: fullscreen and vsync, to the
    /// window and [`DisplaySettings`](crate::DisplaySettings); the buses'
    /// volumes, to them and [`Volumes`]; the UI scale and the language, to
    /// [`UiSettings`](crate::UiSettings); the pads' deadzones, to
    /// [`Input`]; the log's levels; and the bindings of each action the
    /// game added ([`App::add_actions`]), by the action's name. What the
    /// file does not give stays as the game set it before `run`, and the
    /// log's level is `info`.
    ///
    /// - A file that is not there is no settings, quietly. A setting of the
    ///   wrong type or out of its range, a binding the action's kind does
    ///   not take, and deadzones that break their rules together keep their
    ///   defaults, each alone, with a warning.
    /// - A file that cannot be read keeps every default, with a warning,
    ///   and is kept as `settings.jsonc.bad` when the settings are next
    ///   written; one a newer game wrote, of a newer version, is never
    ///   written over, so the settings changed in the run last for the run.
    /// - After each frame that changed one of those resources or the
    ///   action map, and after the one that quits, it has the whole file
    ///   written again, through a temporary file renamed over it. Members of
    ///   the file it does not know, an action's bindings that the game does
    ///   not have, and the log's levels stay as they were; comments do not.
    ///   A frame that changed nothing allocates nothing for it. A write that
    ///   fails is a warning, and is tried again at the next change.
    ///
    /// Only `run` reads and writes the file: [`App::update`] and
    /// [`App::offscreen`] leave it alone, so that tests and recordings do
    /// not see a player's settings.
    ///
    /// It gives the [`Saves`](crate::Saves) their folder, `saves` in the
    /// game's data folder (on Linux `~/.local/share/<game>/saves`), unless
    /// the game set one before.
    ///
    /// While it runs, a thread writes the settings file and the saves, so
    /// that the game goes on while the disk is busy. Before it returns, once
    /// the window has closed, it waits until they are written, however long
    /// that takes. A game that ends without returning from it, killed or by
    /// [`std::process::exit`], loses those that are not written yet, and
    /// keeps the files it had. A run that is started meanwhile writes its own
    /// after them: the runs of a game take turns by the lock of `saves.lock`,
    /// an empty file in the game's data folder.
    ///
    /// The log file is `nadir.log`, in the game's logs folder: on Linux
    /// `~/.local/share/<game>`. Each run starts a new file and keeps the
    /// last three runs' files beside it, as `nadir.log.1` to `nadir.log.3`.
    /// If the file cannot be opened, the game goes on without it.
    ///
    /// While it runs, threads write that file, and stderr unless it is a
    /// terminal ([`log::Writer`](nadir_core::log::Writer)), so that a busy
    /// disk never holds up the game as it logs. Before it returns, it waits
    /// until they are done, for up to 30 s. What they have not written when
    /// the process ends is lost, as when the game is killed. Before
    /// [`std::process::exit`], call [`log::flush`](nadir_core::log::flush).
    ///
    /// Where the system has no OpenGL device yet (macOS, until roadmap
    /// M2.7), the error is logged and the game runs
    /// without drawing.
    ///
    /// It opens the default audio output, 48 kHz stereo, with the mixer,
    /// once the window is open, and closes it when the loop ends, before an
    /// error is shown. Where it does not open (macOS until roadmap M6.5,
    /// Linux without `libasound.so.2`), a warning
    /// says why and the game runs without sound; with no mixer left
    /// ([`App::take_mixer`], or an [`App::update`] before), the log says so.
    /// A missing device is no error: the output starts without one, and
    /// opens it once it comes.
    ///
    /// With the `dev` feature, it reloads what changes while it runs: the
    /// loaded assets' files and render's shaders, after each drawn frame
    /// (the crate's docs, "Hot reload"); and it keeps the debug windows'
    /// places in `debug_ui.jsonc` in the game's settings folder, on Linux
    /// `~/.config/<game>`, reading them before the loop and writing them
    /// as they change ([`App::add_debug_window`]). The renderer times its
    /// passes on the GPU, where the device has timer queries, and the
    /// profiler shows each frame's GPU time once it is read back, two
    /// renders later or more.
    ///
    /// With the `diagnostics` feature, the build is a demo build, which a
    /// studio runs: it connects the checks (the `diagnostics` module) to
    /// the game's standard output, which a thread of its own writes their
    /// records to, one line each, and to its standard input, which another
    /// reads the studio's settings from. A record the output has no room
    /// for is dropped and counted, so the game never waits on it. As the
    /// loop ends, it sends what the second found so far and waits up to
    /// 1 s for the output's thread.
    ///
    /// Before anything else, it sets a panic hook that writes a crash
    /// report for each of the process's first 8 panics, on any thread, from
    /// then on: a file in `crashes` in the game's data folder, on Linux
    /// `~/.local/share/<game>/crashes`, named after the time, as
    /// `2026-11-19_12-34-56.txt`. It has the panic's message and place, a
    /// backtrace, the engine's version, the system, the GPU and the log's
    /// last 200 records, the message and each record cut to 4 KiB; the hook
    /// set before it runs first. The hook waits until the log is written, for
    /// up to 5 s before the one set before it runs, and for up to 30 s after
    /// the report. A later panic gets no report, and the first
    /// of them logs that. A panic that ends `run` is shown to the player
    /// with [`show_error_dialog`] once the window has closed, with where its
    /// report is, or why it has none, and goes on unwinding. The next launch
    /// tells the player of the reports written since the last, in the log
    /// and with the same dialog. Where the data folder is not known, a
    /// panic's report goes into the log alone. A panic in a game's setup,
    /// before `run`, gets no report.
    ///
    /// # Errors
    ///
    /// Fails if the window cannot be opened, the renderer cannot start, or
    /// a frame cannot be drawn. Before it returns the error, it logs it and
    /// shows it to the player with [`show_error_dialog`].
    pub fn run(self) -> Result<(), Error> {
        crash::install(&self.config);
        let title = self.config.title.clone();
        // Unwinding out of `run_window` closes the window, then the player
        // is told.
        crash::run_reporting(&title, || self.run_window())
    }

    /// [`App::run`]'s work, after the panic hook is set.
    fn run_window(mut self) -> Result<(), Error> {
        // However the run ends, dropping this waits until the log is
        // written, once the window has closed.
        let _log = log_file::start(&self.config.studio, &self.config.game);
        let dirs = nadir_platform::user_dirs(&self.config.studio, &self.config.game);
        // Dropped once the window has closed, too, and before the log ends,
        // whose last lines say how it went: it waits until the saves and the
        // settings are written.
        let lock = dirs.as_ref().ok().map(|dirs| dirs.data.join(LOCK_FILE));
        let disk = DiskThread::start(lock);
        self.world
            .resource_mut::<crate::Saves>()
            .write_on(disk.disk());
        // First, so that the studio hears of the start as it happens: the
        // log's records since the process started come with it.
        #[cfg(feature = "diagnostics")]
        let stdio = self.diagnostics.start_stdio();
        crash::tell_of_unseen(&self.config.title);
        // Before the window opens, which takes its fullscreen and vsync.
        match &dirs {
            Ok(dirs) => {
                self.load_settings(dirs.config.join(crate::settings::FILE_NAME), disk.disk());
                self.world
                    .resource_mut::<crate::Saves>()
                    .default_folder(dirs.data.join(SAVES_FOLDER));
            }
            Err(error) => warn!("the settings are not read, nor kept, and saves fail: {error}"),
        }
        #[cfg(feature = "dev")]
        match dirs {
            Ok(dirs) => {
                self.debug
                    .keep_places_in(dirs.config.join(crate::debug_ui::FILE_NAME));
                self.debug.write_traces_in(dirs.logs);
            }
            Err(error) => {
                warn!(
                    "the debug UI's windows are not kept, nor the profiler's traces and the \
                     inspector's prefabs: {error}"
                );
            }
        }
        let title = self.config.title.clone();
        let mut platform =
            Platform::new(&self.config.window()).map_err(|error| fatal(&title, error.into()))?;
        // The window's scale factor as it opens: Windows and macOS report it
        // in their first events too, but X11 reads it once and never does.
        let factor = platform.scale_factor();
        if factor.is_finite() && factor > 0.0 {
            self.world.resource_mut::<crate::ScaleFactor>().0 = factor;
        }
        let graphics = match Device::new(platform.gpu_surface()) {
            Ok(mut device) => {
                let caps = device.caps();
                crash::set_gpu(format!(
                    "{}, by {}; {} {}",
                    caps.renderer,
                    caps.vendor,
                    caps.backend.name(),
                    caps.version
                ));
                let config = RenderConfig {
                    virtual_resolution: self.config.virtual_resolution,
                };
                let renderer = Renderer::new(&mut device, &config)
                    .map_err(|error| fatal(&title, error.into()))?;
                Some(Graphics { renderer, device })
            }
            Err(error) => {
                error!("no GPU device, so the game draws nothing: {error}");
                crash::set_gpu(format!("none: {error}"));
                None
            }
        };
        // The stream stops as it drops, at the end of the block, so that the
        // sound stops before an error is shown.
        let result = {
            let _stream = self.start_audio();
            self.run_loop(&mut platform, graphics)
        };
        // The loop let go of the channel: what it sent is written, before
        // an error is shown.
        #[cfg(feature = "diagnostics")]
        if let Some(stdio) = stdio {
            stdio.finish();
        }
        result.map_err(|error| fatal(&title, error))
    }

    /// Opens the audio output with the mixer, if the app still holds it.
    /// `None`, after the log says why, where the game plays no sound.
    fn start_audio(&mut self) -> Option<AudioStream> {
        let Some(mixer) = self.mixer.take() else {
            info!(
                "the game plays no sound: its mixer was taken (App::take_mixer), or dropped by an \
                 App::update before App::run"
            );
            return None;
        };
        let config = AudioOutputConfig::default();
        match open_audio(&config, Box::new(MixerOutput(mixer))) {
            Ok(stream) => Some(stream),
            Err(error) => {
                warn!("no audio output, so the game plays no sound: {error}");
                None
            }
        }
    }

    /// The main loop: events, then the frame and its ticks, then drawing.
    ///
    /// While the system runs an event loop of its own, as Windows does while
    /// the window is dragged and macOS while it is resized, the pump does not
    /// return. Frames then run from the modal frame callback, unpaced, and
    /// drawn on the surface the callback is given: the system calls it every
    /// 10 to 16 ms on Windows, and once for each step of the resize on
    /// macOS, which draws nothing until it has an OpenGL context (roadmap
    /// M2.7).
    fn run_loop(
        mut self,
        window: &mut dyn EventSource,
        graphics: Option<Graphics>,
    ) -> Result<(), Error> {
        debug!("the systems, in the order they run:");
        for system in self.schedule.describe() {
            debug!("  {system}");
        }
        for system in self.states.systems().describe() {
            debug!("  {system}");
        }
        for system in self.states.modes().describe() {
            debug!("  {system}");
        }
        // Drawn frames finish the loads, which the loading state waits for.
        if graphics.is_some() {
            self.states.finish_loads();
        }
        #[cfg(feature = "dev")]
        let reload = graphics
            .is_some()
            .then(|| crate::hot_reload::HotReload::start(&self.world, &self.shader_dir));
        // The profiler shows the GPU's time over each frame's passes, read
        // back two frames later: every render is timed, from the first.
        #[cfg(feature = "dev")]
        let graphics = graphics.map(|mut graphics| {
            graphics.renderer.set_gpu_timing(true);
            graphics
        });
        let mut limiter = FrameLimiter::new(self.config.frame_rate_limit, Instant::now());
        let core = Rc::new(RefCell::new(EngineCore {
            app: self,
            stopwatch: Stopwatch::start(),
            graphics,
            error: None,
            #[cfg(feature = "dev")]
            allocs_at_frame_end: nadir_platform::thread_alloc_counts(),
            #[cfg(feature = "dev")]
            reload,
        }));
        let modal_core = Rc::clone(&core);
        window.set_modal_frame_callback(Box::new(move |size, surface| {
            // The loop borrows the core only between pumps, and this runs
            // during one, so the borrow always succeeds.
            if let Ok(mut core) = modal_core.try_borrow_mut() {
                core.frame(&[], surface.map(|surface| (surface, size)));
            }
        }));
        let mut events = Vec::with_capacity(256);
        // As the window opened.
        let mut display = *core.borrow().app.world.resource::<crate::DisplaySettings>();
        loop {
            window.pump_events(&mut events);
            // The pads' events follow the window's, so within one frame a key
            // and a pad's button keep each device's own order, not the order
            // between the two.
            window.poll_gamepads(&mut events);
            if events.contains(&Event::CloseRequested) {
                break;
            }
            {
                let mut core = core.borrow_mut();
                // Each pad's family, while the platform still has the pads
                // this poll reported.
                core.app
                    .world
                    .resource_mut::<Gamepads>()
                    .handle(&events, |id| window.gamepad_family(id));
                let surface = window
                    .gpu_surface()
                    .map(|surface| (surface, window.window_size()));
                core.frame(&events, surface);
                if let Some(error) = core.error.take() {
                    #[cfg(feature = "diagnostics")]
                    core.app.diagnostics.disconnect();
                    return Err(error);
                }
                if core.app.world.resource::<crate::Quit>().requested() {
                    info!("the game asked to quit");
                    break;
                }
                let asked = *core.app.world.resource::<crate::DisplaySettings>();
                if asked != display {
                    apply_display(window, &mut display, asked);
                    // What the window took: a vsync it refused shows as it is.
                    *core.app.world.resource_mut::<crate::DisplaySettings>() = display;
                }
                core.app.keep_settings();
                #[cfg(feature = "dev")]
                if core.app.debug.quit() {
                    info!("the console's `quit` ends the game");
                    break;
                }
            }
            events.clear();

            if let Some(due) = limiter.end_of_frame(Instant::now()) {
                precise_sleep(due);
            }
        }
        // The frame that quit, which the loop left before keeping them.
        core.borrow_mut().app.keep_settings();
        // The modal frame callback holds the app until the window closes:
        // the channel is let go of here, with the last second's findings.
        #[cfg(feature = "diagnostics")]
        core.borrow_mut().app.diagnostics.disconnect();
        Ok(())
    }

    /// Draws the game offscreen, with no window, in frames of `size`
    /// pixels: [`Offscreen::frame`] runs a frame, draws it as a window of
    /// that size would show it, and returns its pixels. For recordings of
    /// the game, such as the demo page's (ADR-0029). It opens no log file.
    ///
    /// # Errors
    ///
    /// [`Error::Render`] where there is no offscreen OpenGL context
    /// ([`GfxError::NoOffscreenContext`](nadir_gfx::GfxError) on macOS,
    /// until roadmap M2.7) or it cannot be made, or the
    /// renderer or a target of `size` cannot be.
    pub fn offscreen(mut self, size: UVec2) -> Result<Offscreen, Error> {
        let mut device = Device::new_headless()?;
        self.states.finish_loads();
        let config = RenderConfig {
            virtual_resolution: self.config.virtual_resolution,
        };
        let renderer = Renderer::new(&mut device, &config)?;
        let target = device.create_render_target(size, TextureFormat::Rgba8Srgb)?;
        Ok(Offscreen {
            app: self,
            graphics: Graphics { renderer, device },
            target,
            size,
        })
    }
}

/// A game drawn offscreen, a frame at a time, with no window. Made by
/// [`App::offscreen`].
pub struct Offscreen {
    // The app goes first, as in the main loop: its assets are the device's.
    app: App,
    graphics: Graphics,
    /// What each frame is drawn into.
    target: RenderTargetId,
    size: UVec2,
}

impl Offscreen {
    /// Runs one frame that comes `elapsed` after the last, with the events
    /// that came before it, as [`App::update`] does. Then draws it as
    /// [`App::run`] does, waits for every asset loaded so far and makes it,
    /// and returns the frame's pixels: RGBA8, sRGB-encoded, from the top
    /// row, 4 bytes a pixel.
    ///
    /// Unlike [`App::run`], it waits for the asset server's workers, so that
    /// each frame shows every asset loaded before it, and a recording is the
    /// same each time. The assets loaded before the first frame are made
    /// after it is drawn, so it shows none of them. A first frame of
    /// [`Duration::ZERO`] makes them without a tick.
    ///
    /// # Errors
    ///
    /// [`Error::Render`] if the frame cannot be drawn or read back;
    /// [`Error::Level`] if the level of the game state `Loading` could not
    /// be loaded, as [`App::run`] would end with it: then the frame is not
    /// drawn, and the game stays in the state.
    pub fn frame(&mut self, elapsed: Duration, events: &[Event]) -> Result<Vec<u8>, Error> {
        *self.app.world.resource_mut::<crate::WindowSize>() = crate::WindowSize(self.size);
        self.app.update(elapsed, events);
        if let Some(error) = self.app.states.take_failure() {
            return Err(error);
        }
        self.graphics
            .draw_offscreen(&self.app.world, self.target, self.size)
    }

    /// The game.
    pub fn app(&self) -> &App {
        &self.app
    }

    /// The size of each frame, in pixels.
    pub fn size(&self) -> UVec2 {
        self.size
    }

    /// The renderer that draws the frames, as the driver names it: for
    /// instance `llvmpipe (LLVM 20.1.2, 256 bits)`.
    pub fn renderer(&self) -> &str {
        &self.graphics.device.caps().renderer
    }
}

impl App {
    /// Drops what the player did since the last tick, so that no tick of a
    /// fast-forward reads it, nor the first tick after one.
    fn drop_input(&mut self) {
        let mut input = self.world.resource_mut::<Input>();
        // The first takes in the wheel's turns, which a tick would read
        // (`Input::wheel`), and the second none.
        for _ in 0..2 {
            (self.unheard)(&mut input, &self.world);
        }
        self.world.resource_mut::<crate::TickUiEvents>().clear();
    }

    /// Moves each bus whose volume the [`Volumes`] resource changed, since
    /// the buses were last set to it, to it over `fade_ms`.
    fn follow_volumes(&mut self, fade_ms: u32) {
        let asked = *self.world.resource::<Volumes>();
        if asked == self.volumes {
            return;
        }
        let audio = self.world.resource::<nadir_audio::Audio>();
        for bus in Bus::ALL {
            if asked.get(bus) != self.volumes.get(bus) {
                audio.set_bus_volume(bus, asked.gain(bus), fade_ms);
            }
        }
        self.volumes = asked;
    }

    /// Reads the settings file at `path`, applies it, and keeps it, to
    /// write on `disk` as the settings change. The buses go to its volumes at
    /// once.
    fn load_settings(&mut self, path: PathBuf, disk: Disk) {
        let file = SettingsFile::load(
            path,
            disk,
            &mut self.config,
            &self.world,
            self.actions.bindings.as_deref_mut(),
        );
        self.settings = Some(file);
        self.follow_volumes(0);
    }

    /// Has the settings file written, if the game has one and a setting
    /// changed since it was read or last written.
    fn keep_settings(&mut self) {
        if let Some(settings) = &mut self.settings {
            settings.save_if_changed(&self.world, self.actions.bindings.as_deref_mut());
        }
    }

    /// After a replayed tick: if it was the replay's last, or the next
    /// cannot be read, says so in [`Replay`] and lets the live input latch
    /// from the next tick on.
    fn end_replay_tick(&mut self) {
        let Some(replay) = &self.actions.replay else {
            return;
        };
        let ticks = replay.ticks();
        let status = match replay.ahead() {
            Ok(true) => return,
            Ok(false) => Replay::Ended { ticks },
            Err(error) => failed(ticks, error),
        };
        *self.world.resource_mut::<Replay>() = status;
        self.actions.replay = None;
        if let Some(commands) = self.commands {
            (commands.set_replaying)(&self.world, false);
        }
    }
}

/// [`Replay::Failed`] after `ticks` ticks, logged.
fn failed(ticks: u64, error: &nadir_input::InputError) -> Replay {
    error!(
        "the replay's tick {} cannot be read: {error}; the input is live from now on",
        ticks + 1
    );
    Replay::Failed {
        ticks,
        error: error.clone(),
    }
}

/// Applies the display settings a frame `asked` for, where they differ from
/// those `applied` before, and keeps what the window took as applied: a
/// vsync the driver refused stays as it was.
fn apply_display(
    window: &mut dyn EventSource,
    applied: &mut crate::DisplaySettings,
    asked: crate::DisplaySettings,
) {
    if asked.fullscreen != applied.fullscreen {
        info!(
            "the window {} fullscreen",
            if asked.fullscreen { "enters" } else { "leaves" }
        );
        window.set_fullscreen(asked.fullscreen);
        applied.fullscreen = asked.fullscreen;
    }
    if asked.vsync != applied.vsync {
        let on = if asked.vsync { "on" } else { "off" };
        if window.set_vsync(asked.vsync) {
            info!("vsync {on}");
            applied.vsync = asked.vsync;
        } else {
            warn!("vsync cannot be turned {on}: the driver did not take it");
        }
    }
}

/// How long the simulation has run, as a frame shows it: the ticks so far
/// and the `alpha` of a tick more. Whatever slows or stops the clock slows
/// or stops what follows this, such as animated tiles.
fn simulated_time(clock: &FixedClock) -> Duration {
    let hz = u128::from(TICK_HZ);
    let ticks = u128::from(clock.ticks()) * 1_000_000_000 / hz;
    let part = (f64::from(clock.alpha()) * 1e9 / TICK_HZ as f64) as u128;
    Duration::from_nanos(u64::try_from(ticks + part).unwrap_or(u64::MAX))
}

/// Logs an error that ends the game and shows it to the player. Returns it,
/// for [`App::run`] to return.
fn fatal(title: &str, error: Error) -> Error {
    error!("{error}");
    show_error_dialog(title, &error.to_string());
    error
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;

    use nadir_core::time::{Frame, Tick};
    use nadir_core::{GamepadAxis, Key, Vec2};
    use nadir_ecs::Entity;
    use nadir_input::{Binding, InputRecorder, Stick};
    use nadir_platform::GamepadId;

    use super::*;
    use crate::disk::tests::BusyDisk;
    use crate::sync_cells::{SyncCell, SyncRefCell};

    /// One tick's length, as a frame: it runs one tick.
    const TICK: Duration = Duration::from_nanos(16_666_667);
    const MS: Duration = Duration::from_millis(1);

    fn app() -> App {
        App::new(Config::default())
    }

    /// What the systems of a test saw, shared with the test through a
    /// resource, so that it outlives an app that the loop consumed.
    #[derive(Default)]
    struct Log {
        ticks: SyncCell<u64>,
        frames: SyncCell<u64>,
        seen: SyncRefCell<Vec<String>>,
        values: SyncRefCell<Vec<f32>>,
    }

    type Shared = Arc<Log>;

    fn shared() -> Shared {
        Arc::default()
    }

    fn count_ticks(world: &World, _: &Tick) {
        let log = world.resource::<Shared>();
        log.ticks.set(log.ticks.get() + 1);
    }

    fn count_frames(world: &World, _: &Frame) {
        let log = world.resource::<Shared>();
        log.frames.set(log.frames.get() + 1);
    }

    /// An app whose systems count ticks and frames into `log`.
    fn counting_app(log: &Shared) -> App {
        app()
            .insert_resource(Arc::clone(log))
            .add_fixed_system(FixedStage::Gameplay, "count_ticks", count_ticks)
            .add_frame_system(FrameStage::Ui, "count_frames", count_frames)
    }

    /// Runs frames of one length until `total` has passed.
    fn simulate(app: &mut App, frame_length: Duration, total: Duration) {
        let mut passed = Duration::ZERO;
        while passed < total {
            let step = frame_length.min(total - passed);
            app.update(step, &[]);
            passed += step;
        }
    }

    // -- configuration ------------------------------------------------------

    #[test]
    fn the_default_configuration_is_a_resizable_window_at_60_frames() {
        let config = Config::default();
        assert_eq!(config.title, "Nadir");
        assert_eq!(config.studio, "Nadir");
        assert_eq!(config.game, "Nadir");
        assert_eq!(config.window_size, UVec2::new(1280, 720));
        assert_eq!(config.min_window_size, UVec2::new(320, 180));
        assert!(config.resizable);
        assert!(!config.fullscreen);
        assert_eq!(config.frame_rate_limit, Some(60));
        assert!(config.vsync);
        assert_eq!(config.virtual_resolution, UVec2::new(480, 270));
        assert_eq!(config.assets, PathBuf::from("assets"));
        for bus in Bus::ALL {
            assert_eq!(config.volumes.get(bus), 100, "{bus:?}");
            assert_eq!(config.volumes.gain(bus), 1.0, "{bus:?}");
        }
        assert_eq!(config.threads, Workers::Count(0));
        assert_eq!(config.schedule, ScheduleMode::Serial);
    }

    #[test]
    fn an_app_has_the_workers_its_configuration_asks_for() {
        let workers = |threads: Workers| {
            let app = App::new(Config {
                threads,
                ..Config::default()
            });
            let pool = app.world().resource::<JobPool>();
            pool.workers()
        };
        assert_eq!(workers(Workers::default()), 0);
        assert_eq!(workers(Workers::Count(2)), 2);
        // A loop is split into 64 chunks at most, one of them the caller's.
        assert_eq!(workers(Workers::Count(1_000)), 63);
        let cores = thread::available_parallelism().unwrap().get();
        assert_eq!(workers(Workers::Auto), (cores - 1).min(63));
    }

    #[test]
    fn a_volume_is_heard_as_its_square_and_held_to_100() {
        let mut volumes = Volumes::default();
        volumes.set(Bus::Music, 50);
        volumes.set(Bus::Ui, 0);
        volumes.set(Bus::Ambience, 250);
        assert_eq!(
            volumes,
            Volumes {
                music: 50,
                sfx: 100,
                ui: 0,
                ambience: 250
            }
        );
        // 50 is a quarter of the gain: −12 dB.
        assert_eq!(volumes.gain(Bus::Music), 0.25);
        assert_eq!(volumes.gain(Bus::Ui), 0.0);
        assert_eq!(volumes.gain(Bus::Ambience), 1.0);
        assert_eq!(volumes.get(Bus::Ambience), 250);
    }

    #[test]
    fn the_window_is_the_one_the_configuration_asks_for() {
        let config = Config {
            title: "Sandbox".to_string(),
            studio: "Studio".to_string(),
            game: "Game".to_string(),
            version: "1.0.3".to_string(),
            window_size: UVec2::new(960, 540),
            min_window_size: UVec2::new(480, 270),
            resizable: false,
            fullscreen: true,
            frame_rate_limit: None,
            vsync: false,
            virtual_resolution: UVec2::new(320, 180),
            assets: PathBuf::from("data"),
            volumes: Volumes {
                music: 60,
                sfx: 80,
                ui: 100,
                ambience: 40,
            },
            threads: Workers::Count(2),
            schedule: ScheduleMode::Parallel,
        };
        let expected = WindowConfig {
            title: "Sandbox".to_string(),
            size: UVec2::new(960, 540),
            min_size: UVec2::new(480, 270),
            resizable: false,
            fullscreen: true,
            vsync: false,
        };
        assert_eq!(config.window(), expected);
    }

    // -- the schedule and the world -----------------------------------------

    #[test]
    fn the_schedule_prints_the_engines_systems_first_in_their_stages() {
        let app = app()
            .add_frame_system(FrameStage::Extract, "draw_ground", |_, _| {})
            .add_fixed_system(FixedStage::Movement, "bounce", |_, _| {})
            .add_fixed_system_in(StateKind::InGame, FixedStage::Gameplay, "walk", |_, _| {})
            .add_frame_system(FrameStage::Camera, "follow", |_, _| {})
            .add_frame_system_in(StateKind::Paused, FrameStage::Ui, "menu", |_, _| {})
            .add_frame_system(FrameStage::Animate, "react", |_, _| {});
        let printed: Vec<String> = app
            .schedule()
            .describe()
            .map(|system| system.to_string())
            .collect();
        // Those that move the world wait while paused, and those that draw
        // it while loading (ADR-0067).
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
                "tick  Gameplay: walk (conditional)",
                "tick  Movement: nadir::steering (conditional) [reads StateMachine, Group, Parent, Groups, JobPool, Collisions, Dangers, Steering, Transform, Collider; writes Velocity, SteeringScratch]",
                "tick  Movement: nadir::movement (conditional) [reads StateMachine, Group, Parent, Groups, Collider, Hull, Velocity, TimeScale; writes Transform, Collisions]",
                "tick  Movement: bounce",
                "tick  PostMovement: nadir::parent_offsets (conditional) [reads StateMachine, Parent; writes Transform]",
                "tick  PostMovement: nadir::triggers (conditional) [reads StateMachine, Group, Parent, Groups, JobPool, Transform, Collider, Hull; writes Collisions, Events<TriggerEnter>, Events<TriggerExit>]",
                "tick  PostMovement: nadir::navigation (conditional) [reads StateMachine, Group, Parent, Groups, Collisions; writes Navigation, Jobs]",
                "frame Animate: nadir::animate [reads Group, Parent, Groups, RenderFrame, Clips, Facing, TimeScale; writes AnimationClock, Animator, Sprite, Events<AnimationFinished>]",
                "frame Animate: nadir::particles [reads Group, Parent, Groups, RenderFrame, AssetServer, ParticleEmitter, Transform, PrevTransform; writes Particles]",
                "frame Animate: react",
                "frame Camera: follow",
                "frame Ui: menu (conditional)",
                "frame Extract: nadir::sound [reads Group, Parent, Groups, RenderFrame, AssetServer, Transform, PrevTransform, AudioListener, AudioEmitter, MusicArea; writes Audio, AudioState, Tracked]",
                "frame Extract: nadir::extract_sprites (conditional) [reads StateMachine, Group, Parent, Groups, Sprite, Transform, PrevTransform; writes Culling, RenderFrame]",
                "frame Extract: nadir::extract_level (conditional) [reads StateMachine, Groups; writes CurrentLevel, RenderFrame]",
                "frame Extract: nadir::extract_particles (conditional) [reads StateMachine, Groups, AssetServer, Clips, Culling; writes Particles, RenderFrame]",
                "frame Extract: nadir::extract_trails (conditional) [reads StateMachine, Group, Parent, Groups, Culling, Trail, Transform, PrevTransform; writes TrailPoints, RenderFrame]",
                "frame Extract: draw_ground",
            ]
        );
    }

    #[test]
    fn the_engines_components_are_registered_and_twelve_are_reflected() {
        let app = app();
        let world = app.world();
        assert!(world.is_registered::<Transform>());
        assert!(world.is_registered::<PrevTransform>());
        assert!(world.is_registered::<Velocity>());
        assert!(world.is_registered::<Sprite>());
        assert!(world.is_registered::<Collider>());
        assert!(world.is_registered::<crate::Hull>());
        assert!(world.is_registered::<Player>());
        assert!(world.is_registered::<Parent>());
        assert!(world.is_registered::<SaveId>());
        assert!(world.is_registered::<Facing>());
        assert!(world.is_registered::<Animator>());
        assert!(world.is_registered::<AudioListener>());
        assert!(world.is_registered::<AudioEmitter>());
        assert!(world.is_registered::<MusicArea>());
        assert!(world.is_registered::<crate::ParticleEmitter>());
        assert!(world.is_registered::<crate::Trail>());
        assert!(world.is_registered::<crate::Steering>());
        assert!(world.is_registered::<TimeScale>());
        assert!(world.is_registered::<Group>());
        let registry = world.resource::<TypeRegistry>();
        let names: Vec<&str> = registry.iter().map(|it| it.name()).collect();
        assert_eq!(
            names,
            [
                "Transform",
                "Velocity",
                "Player",
                "SaveId",
                "Facing",
                "Sprite",
                "Collider",
                "Hull",
                "Animator",
                "Parent",
                "TimeScale",
                "Group"
            ]
        );
        // The engine's own, the prefabs a game loads, no level yet, and
        // the mixer's handle, with no music sent.
        assert!(world.contains_resource::<CollisionLayers>());
        assert!(world.contains_resource::<PrefabLibrary>());
        assert_eq!(world.resource::<CurrentLevel>().name(), None);
        assert!(world.contains_resource::<nadir_audio::Audio>());
        assert_eq!(world.resource::<AudioState>().music_area(), None);
        assert!(world.resource::<crate::Dangers>().as_slice().is_empty());
    }

    nadir_scene::reflect_newtype! {
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        struct Score(u32);
    }

    impl Component for Score {}

    #[test]
    fn a_game_registers_its_reflected_components_and_events() {
        #[derive(Clone)]
        struct Scored;
        let mut app = app()
            .register_component::<Score>()
            .add_event::<Scored>()
            .add_fixed_system(FixedStage::Gameplay, "score", |world, _| {
                world
                    .resource_mut::<nadir_ecs::Events<Scored>>()
                    .send(Scored);
            });
        assert!(
            app.world()
                .resource::<TypeRegistry>()
                .get("Score")
                .is_some()
        );
        let entity = app.world_mut().spawn().with(Score(3)).id();
        assert_eq!(app.world().read::<Score>().get(entity), Some(&Score(3)));
        app.update(TICK, &[]);
        let events = app.world().resource::<nadir_ecs::Events<Scored>>();
        assert_eq!(events.frame_events().len(), 0, "cleared after the frame");
    }

    // -- one frame ----------------------------------------------------------

    fn note(world: &World, text: String) {
        world.resource::<Shared>().seen.borrow_mut().push(text);
    }

    #[test]
    fn a_frame_runs_its_ticks_and_then_its_frame_stages_in_order() {
        let log = shared();
        let mut app = app()
            .insert_resource(Arc::clone(&log))
            .add_fixed_system(FixedStage::Gameplay, "a", |world, tick| {
                note(world, format!("a tick {}", tick.index));
            })
            .add_frame_system(FrameStage::Ui, "c", |world, _| note(world, "c".into()))
            .add_fixed_system(FixedStage::Input, "b", |world, tick| {
                note(world, format!("b tick {}", tick.index));
            })
            .add_frame_system(FrameStage::Camera, "d", |world, _| note(world, "d".into()));
        // 40 ms hold two ticks.
        app.update(40 * MS, &[]);
        assert_eq!(
            *log.seen.borrow(),
            ["b tick 0", "a tick 0", "b tick 1", "a tick 1", "d", "c"]
        );
    }

    #[test]
    fn a_frame_shorter_than_a_tick_still_runs_the_frame_stages() {
        let log = shared();
        let mut app = counting_app(&log);
        app.update(5 * MS, &[]);
        app.update(5 * MS, &[]);
        assert_eq!((log.ticks.get(), log.frames.get()), (0, 2));
        app.update(10 * MS, &[]);
        assert_eq!((log.ticks.get(), log.frames.get()), (1, 3));
    }

    #[test]
    fn systems_get_the_tick_length_and_the_frame_time() {
        let log = shared();
        let mut app = app()
            .insert_resource(Arc::clone(&log))
            .add_fixed_system(FixedStage::Gameplay, "tick", |world, tick| {
                let log = world.resource::<Shared>();
                log.values.borrow_mut().push(tick.dt);
            })
            .add_frame_system(FrameStage::Ui, "frame", |world, frame| {
                let log = world.resource::<Shared>();
                log.values.borrow_mut().extend([frame.dt, frame.alpha]);
            });
        app.update(20 * MS, &[]);
        let values = log.values.borrow();
        assert_eq!(values[..2], [1.0 / 60.0, 0.02]);
        // 20 ms is one tick of 16.67 ms and a fifth of the next.
        assert!((values[2] - 0.2).abs() < 1e-6, "{values:?}");
    }

    #[test]
    fn tick_stats_count_this_frames_ticks_for_its_frame_stages() {
        let log = shared();
        let mut app = app()
            .insert_resource(Arc::clone(&log))
            .add_fixed_system(FixedStage::Gameplay, "slow", |_, tick| {
                if tick.index == 1 {
                    thread::sleep(3 * MS);
                }
            })
            .add_frame_system(FrameStage::Ui, "read", |world, _| {
                let stats = *world.resource::<TickStats>();
                note(world, format!("{}", stats.ticks));
            });
        app.update(40 * MS, &[]);
        let two = *app.world().resource::<TickStats>();
        assert_eq!(two.ticks, 2);
        assert!(two.longest >= 3 * MS && two.time >= two.longest, "{two:?}");
        app.update(5 * MS, &[]);
        assert_eq!(*app.world().resource::<TickStats>(), TickStats::default());
        assert_eq!(*log.seen.borrow(), ["2", "0"]);
    }

    // -- the tick rate ------------------------------------------------------

    #[test]
    fn the_frame_time_is_how_long_the_simulation_has_run() {
        let mut app = app();
        // A quarter of a tick: no tick yet.
        app.update(TICK / 4, &[]);
        let time = |app: &App| app.world().resource::<RenderFrame>().time;
        let close = |found: Duration, expected: Duration| {
            assert!(
                found.abs_diff(expected) < Duration::from_micros(1),
                "{found:?}, not {expected:?}"
            );
        };
        close(time(&app), TICK / 4);
        for _ in 0..3 {
            app.update(TICK, &[]);
        }
        close(time(&app), TICK * 3 + TICK / 4);
        // A hitch counts for a quarter of a second, as the ticks do.
        app.update(Duration::from_secs(5), &[]);
        close(time(&app), TICK * 3 + TICK / 4 + Duration::from_millis(250));
        // Emptying the frame for the next leaves the time to the engine.
        app.world().resource_mut::<RenderFrame>().clear();
        assert!(time(&app) > Duration::ZERO);
    }

    #[test]
    fn ten_seconds_run_600_ticks_whatever_the_frame_rate() {
        let frame_lengths = [
            TICK,                            // 60 frames a second
            Duration::from_nanos(6_944_444), // 144
            Duration::from_micros(33_333),   // 30
            Duration::from_millis(3),
            Duration::from_millis(110),
        ];
        for frame_length in frame_lengths {
            let log = shared();
            let mut app = counting_app(&log);
            simulate(&mut app, frame_length, Duration::from_secs(10));
            // The task asks for 60 Hz within 1%. The clock is exact.
            assert_eq!(log.ticks.get(), 600, "frames of {frame_length:?}");
            assert!(log.frames.get() >= 90, "frames of {frame_length:?}");
        }
    }

    #[test]
    fn a_simulated_hitch_runs_a_quarter_second_of_ticks_and_no_more() {
        let log = shared();
        let mut app = counting_app(&log);
        simulate(&mut app, 10 * MS, Duration::from_secs(1));
        assert_eq!(log.ticks.get(), 60);

        // One frame takes a whole second.
        app.update(Duration::from_secs(1), &[]);
        assert_eq!(log.ticks.get(), 60 + 15);

        // Nothing is owed afterwards: the next second is an ordinary one.
        simulate(&mut app, 10 * MS, Duration::from_secs(1));
        assert_eq!(log.ticks.get(), 60 + 15 + 60);
    }

    // -- the loop -----------------------------------------------------------

    /// A window that reports a few events and asks to close when its script
    /// says so. During a pump, it can also hold the loop as a system's own
    /// event loop does, and run modal frames.
    struct Script {
        pumps: u32,
        close: Box<dyn FnMut(u32) -> bool>,
        asked_to_close: bool,
        /// How many modal frames to run during the pump of this number.
        modal_frames: Box<dyn FnMut(u32) -> u32>,
        modal_frame_callback: Option<ModalCallback>,
    }

    impl Script {
        fn closing_when(close: impl FnMut(u32) -> bool + 'static) -> Self {
            Self {
                pumps: 0,
                close: Box::new(close),
                asked_to_close: false,
                modal_frames: Box::new(|_| 0),
                modal_frame_callback: None,
            }
        }

        fn with_modal_frames(mut self, modal_frames: impl FnMut(u32) -> u32 + 'static) -> Self {
            self.modal_frames = Box::new(modal_frames);
            self
        }
    }

    impl EventSource for Script {
        fn pump_events(&mut self, out: &mut Vec<Event>) {
            // A loop that missed the request would never end. Fail instead.
            assert!(!self.asked_to_close, "the loop went on after a close");
            self.pumps += 1;
            for _ in 0..(self.modal_frames)(self.pumps) {
                let callback = self.modal_frame_callback.as_mut();
                // A window with nothing to draw on, as the loop has no
                // device here.
                (callback.expect("the loop set a modal frame callback"))(
                    UVec2::new(800, 600),
                    None,
                );
            }
            // Other events do not end the loop.
            out.push(Event::Focused(true));
            out.push(Event::Resized(UVec2::new(800, 600)));
            if (self.close)(self.pumps) {
                self.asked_to_close = true;
                out.push(Event::CloseRequested);
            }
        }

        fn set_modal_frame_callback(&mut self, callback: ModalCallback) {
            self.modal_frame_callback = Some(callback);
        }
    }

    #[test]
    fn the_loop_runs_until_the_window_asks_to_close() {
        let log = shared();
        let mut app = counting_app(&log);
        app.config.frame_rate_limit = None;
        let mut window = Script::closing_when(|pumps| pumps == 8);
        app.run_loop(&mut window, None)
            .expect("no error without a device");
        // Seven frames ran, and the eighth pump ended the loop before its
        // frame.
        assert_eq!(window.pumps, 8);
        assert_eq!(log.frames.get(), 7);
    }

    #[test]
    fn a_close_request_on_the_first_pump_runs_no_frame() {
        let log = shared();
        let app = counting_app(&log);
        app.run_loop(&mut Script::closing_when(|_| true), None)
            .expect("no error without a device");
        assert_eq!((log.ticks.get(), log.frames.get()), (0, 0));
    }

    #[test]
    fn while_the_system_holds_the_loop_frames_run_from_the_callback() {
        let log = shared();
        let mut app = counting_app(&log);
        app.config.frame_rate_limit = None;
        // The second pump holds the loop for five modal frames, as a drag
        // of the window does on Windows.
        let mut window = Script::closing_when(|pumps| pumps == 3)
            .with_modal_frames(|pumps| if pumps == 2 { 5 } else { 0 });
        app.run_loop(&mut window, None)
            .expect("no error without a device");
        // One frame after the first pump, five during the second and one
        // after it, and none after the third.
        assert_eq!(log.frames.get(), 7);
    }

    #[test]
    fn modal_frames_keep_the_simulation_on_time() {
        let log = shared();
        let mut app = counting_app(&log)
            .add_frame_system(FrameStage::Ui, "wait", |_, _| thread::sleep(10 * MS));
        app.config.frame_rate_limit = None;
        // The first pump holds the loop for 300 ms or more, in modal frames
        // of at least 10 ms.
        let start = Instant::now();
        let mut window = Script::closing_when(|pumps| pumps == 2)
            .with_modal_frames(|pumps| if pumps == 1 { 30 } else { 0 });
        app.run_loop(&mut window, None)
            .expect("no error without a device");
        let elapsed = start.elapsed();
        assert_eq!(log.frames.get(), 30 + 1);
        // The ticks kept up with real time while the loop was held: 60 a
        // second for 300 ms is 18, less one for rounding. Without modal
        // frames, the frame after the hold would have counted only a
        // quarter of a second: 15.
        let ticks = log.ticks.get();
        assert!(ticks >= 17, "{ticks} ticks in {elapsed:?}");
    }

    #[test]
    fn the_limiter_paces_the_loop() {
        let log = shared();
        let mut app = counting_app(&log);
        app.config.frame_rate_limit = Some(200);
        let start = Instant::now();
        app.run_loop(&mut Script::closing_when(|pumps| pumps == 21), None)
            .expect("no error without a device");
        // Twenty frames of 5 ms each. A busy machine can make them longer,
        // but nothing makes them shorter.
        assert_eq!(log.frames.get(), 20);
        assert!(
            start.elapsed() >= Duration::from_millis(100),
            "{:?}",
            start.elapsed()
        );
    }

    /// What the hitch test's systems saw.
    #[derive(Default)]
    struct Hitch {
        /// Each frame's ticks and `dt`.
        frames: SyncRefCell<Vec<(u32, f32)>>,
        ticks_this_frame: SyncCell<u32>,
        stalled: SyncCell<bool>,
        frames_since_stall: SyncCell<u32>,
    }

    #[test]
    fn a_real_hitch_of_one_second_is_clamped_and_does_not_spiral() {
        let hitch: Arc<Hitch> = Arc::default();
        let app = app()
            .insert_resource(Arc::clone(&hitch))
            .add_fixed_system(FixedStage::Gameplay, "stall_once", |world, tick| {
                let hitch = world.resource::<Arc<Hitch>>();
                hitch.ticks_this_frame.set(hitch.ticks_this_frame.get() + 1);
                // The hitch: the third tick takes a second.
                if tick.index == 2 {
                    thread::sleep(Duration::from_secs(1));
                    hitch.stalled.set(true);
                }
            })
            .add_frame_system(FrameStage::Ui, "record", |world, frame| {
                let hitch = world.resource::<Arc<Hitch>>();
                let ticks = hitch.ticks_this_frame.take();
                hitch.frames.borrow_mut().push((ticks, frame.dt));
                if hitch.stalled.get() {
                    hitch
                        .frames_since_stall
                        .set(hitch.frames_since_stall.get() + 1);
                }
            });

        // Run on for a few frames after the one that stalled. If the stall
        // never comes, give up after ten seconds of frames, so that a bug
        // fails this test and does not hang it.
        let start = Instant::now();
        let script = Arc::clone(&hitch);
        app.run_loop(
            &mut Script::closing_when(move |pumps| {
                script.frames_since_stall.get() > 6 || pumps > 600
            }),
            None,
        )
        .expect("no error without a device");
        let elapsed = start.elapsed();
        assert!(hitch.stalled.get(), "the stall never happened");

        let frames = hitch.frames.borrow();
        let most_ticks = frames.iter().map(|&(ticks, _)| ticks).max();
        let longest_dt = frames.iter().map(|&(_, dt)| dt).fold(0.0, f32::max);
        let total_ticks: u32 = frames.iter().map(|&(ticks, _)| ticks).sum();

        // The frame after the stall saw a second go by. It counted a
        // quarter of one: 15 ticks. Unclamped, it would have run 60.
        assert_eq!(most_ticks, Some(15), "{frames:?}");
        assert_eq!(longest_dt, 0.25, "{frames:?}");

        // And the loop did not try to win the lost time back later: over
        // the whole run, the ticks stay at least three quarters of a second
        // behind real time.
        let behind = elapsed.as_secs_f64() - f64::from(total_ticks) / 60.0;
        assert!(
            behind >= 0.74,
            "{behind} s behind after {elapsed:?}: {frames:?}"
        );
    }

    // -- actions, movement and drawing ----------------------------------------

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

    /// Pixels a second: two a tick.
    const SPEED: f32 = 120.0;

    /// The entity that moves.
    struct Mover(Entity);

    /// A texture handle, which nothing loads.
    fn texture() -> nadir_assets::Handle<nadir_render::Texture> {
        nadir_assets::Handle::new(nadir_core::GenIndex::new(0, std::num::NonZeroU32::MIN))
    }

    /// An app that moves an entity with `Act::Move`, bound to WASD, and
    /// notes in `log` where each frame draws it.
    fn moving_app(log: &Shared) -> App {
        let mut map = ActionMap::<Act>::new().expect("a valid set");
        let wasd = Binding::KeyComposite2 {
            up: Key::W,
            down: Key::S,
            left: Key::A,
            right: Key::D,
        };
        map.bind(Act::Move, 0, wasd).expect("fits");
        let mut app = app()
            .add_actions(map)
            .insert_resource(Arc::clone(log))
            .add_fixed_system(FixedStage::Gameplay, "steer", |world, _| {
                let direction = world.resource::<ActionState<Act>>().axis2(Act::Move);
                let mover = world.resource::<Mover>().0;
                if let Some(velocity) = world.write::<Velocity>().get_mut(mover) {
                    velocity.0 = direction * SPEED;
                }
            })
            .add_frame_system(FrameStage::Extract, "record", |world, _| {
                let x = world.resource::<RenderFrame>().sprites[0].position.x;
                world.resource::<Shared>().values.borrow_mut().push(x);
            });
        let mover = app
            .world_mut()
            .spawn()
            .with(Transform::at(Vec2::ZERO))
            .with(Velocity::default())
            .with(Sprite::new(texture(), Vec2::splat(8.0)))
            .id();
        // The view, 480 wide, on the mover's way right, up to about 300 px,
        // so that extraction never culls it.
        app.world().resource_mut::<RenderFrame>().camera.position = Vec2::new(150.0, 0.0);
        app.insert_resource(Mover(mover))
    }

    fn key(key: Key, pressed: bool) -> Event {
        Event::Key {
            key,
            pressed,
            repeat: false,
        }
    }

    fn x(app: &App) -> f32 {
        let mover = app.world().resource::<Mover>().0;
        app.world()
            .read::<Transform>()
            .get(mover)
            .expect("it is")
            .position
            .x
    }

    #[test]
    fn a_tap_between_ticks_moves_exactly_one_tick() {
        let mut app = moving_app(&shared());
        // D goes down and up within a frame too short for a tick.
        app.update(5 * MS, &[key(Key::D, true), key(Key::D, false)]);
        assert_eq!(x(&app), 0.0, "no tick yet");
        // The next frame's tick moves it once.
        app.update(12 * MS, &[]);
        assert_eq!(x(&app), SPEED / 60.0);
        for _ in 0..10 {
            app.update(16 * MS, &[]);
        }
        assert_eq!(x(&app), SPEED / 60.0, "and never again");
        // In a frame of two ticks, the second sees no edge either.
        app.update(34 * MS, &[key(Key::D, true), key(Key::D, false)]);
        assert_eq!(x(&app), 2.0 * SPEED / 60.0);
    }

    #[test]
    fn a_held_key_moves_every_tick() {
        let mut app = moving_app(&shared());
        app.update(Duration::ZERO, &[key(Key::D, true)]);
        // Exactly a second of 60 Hz frames: sixty ticks.
        for _ in 0..60 {
            app.update(TICK, &[]);
        }
        assert!((x(&app) - SPEED).abs() < 1e-3, "{}", x(&app));
        app.update(Duration::ZERO, &[key(Key::D, false)]);
        app.update(20 * MS, &[]);
        assert!((x(&app) - SPEED).abs() < 1e-3, "it stops: {}", x(&app));
    }

    #[test]
    fn a_frame_system_reads_the_frame_s_window_events_and_only_them() {
        let log = shared();
        let mut app = app().insert_resource(Arc::clone(&log)).add_frame_system(
            FrameStage::Ui,
            "ui",
            |world, _| {
                let events = world.resource::<UiEvents>().events().to_vec();
                world
                    .resource::<Shared>()
                    .seen
                    .borrow_mut()
                    .push(format!("{events:?}"));
            },
        );
        app.update(
            Duration::ZERO,
            &[
                key(Key::D, true),
                Event::Text('d'),
                Event::Resized(nadir_core::UVec2::new(8, 8)),
            ],
        );
        app.update(Duration::ZERO, &[]);
        let ui = |events: &[nadir_input::UiEvent]| format!("{events:?}");
        assert_eq!(
            *log.seen.borrow(),
            [
                ui(&[
                    nadir_input::UiEvent::Key {
                        key: Key::D,
                        pressed: true,
                        repeat: false,
                    },
                    nadir_input::UiEvent::Text('d'),
                ]),
                ui(&[]),
            ]
        );
    }

    #[test]
    fn the_scale_factor_follows_the_window_and_ignores_a_bad_one() {
        let mut app = app();
        let scale = |app: &App| app.world().resource::<crate::ScaleFactor>().0;
        assert_eq!(scale(&app), 1.0);
        app.update(Duration::ZERO, &[Event::ScaleFactorChanged(2.0)]);
        assert_eq!(scale(&app), 2.0);
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            app.update(Duration::ZERO, &[Event::ScaleFactorChanged(bad)]);
            assert_eq!(scale(&app), 2.0, "{bad}");
        }
        app.update(
            Duration::ZERO,
            &[
                Event::ScaleFactorChanged(1.5),
                Event::ScaleFactorChanged(1.25),
            ],
        );
        assert_eq!(scale(&app), 1.25);
    }

    /// A pad's event: its left stick's x.
    fn left_x(value: f32) -> Event {
        Event::GamepadAxis {
            id: GamepadId::from_raw(1),
            axis: GamepadAxis::LeftX,
            value,
        }
    }

    #[test]
    fn a_pad_s_stick_moves_as_the_keys_do() {
        let mut app = moving_app(&shared());
        app.world()
            .resource_mut::<ActionMap<Act>>()
            .bind(Act::Move, 1, Binding::PadStick(Stick::Left))
            .expect("fits");
        // Inside the deadzone: nothing.
        app.update(Duration::ZERO, &[left_x(0.1)]);
        app.update(TICK, &[]);
        assert_eq!(x(&app), 0.0);
        // All the way right, for exactly sixty ticks.
        app.update(Duration::ZERO, &[left_x(1.0)]);
        for _ in 0..60 {
            app.update(TICK, &[]);
        }
        assert!((x(&app) - SPEED).abs() < 1e-3, "{}", x(&app));
        assert_eq!(
            app.world().resource::<Input>().active_device(),
            nadir_input::Device::Gamepad(GamepadId::from_raw(1))
        );
        app.update(Duration::ZERO, &[left_x(0.0)]);
        app.update(20 * MS, &[]);
        assert!((x(&app) - SPEED).abs() < 1e-3, "it stops: {}", x(&app));
    }

    /// A window with a pad that connects with its left stick pushed right,
    /// and closes on the third pump.
    #[derive(Default)]
    struct PadWindow {
        pumps: u32,
        polls: u32,
    }

    impl EventSource for PadWindow {
        fn pump_events(&mut self, out: &mut Vec<Event>) {
            self.pumps += 1;
            if self.pumps == 3 {
                out.push(Event::CloseRequested);
            }
        }

        fn poll_gamepads(&mut self, out: &mut Vec<Event>) {
            self.polls += 1;
            if self.polls == 1 {
                out.push(Event::GamepadConnected(GamepadId::from_raw(1)));
                out.push(left_x(1.0));
            }
        }

        fn set_modal_frame_callback(&mut self, _callback: ModalCallback) {}
    }

    #[test]
    fn the_loop_polls_the_pads_beside_the_window() {
        let log = shared();
        let mut app = app().insert_resource(Arc::clone(&log)).add_frame_system(
            FrameStage::Ui,
            "device",
            |world, _| {
                let device = world.resource::<Input>().active_device();
                let names = &world.resource::<Shared>().seen;
                names.borrow_mut().push(format!("{device:?}"));
            },
        );
        app.config.frame_rate_limit = None;
        let mut window = PadWindow::default();
        app.run_loop(&mut window, None)
            .expect("no error without a device");
        assert_eq!(
            (window.pumps, window.polls),
            (3, 3),
            "a poll after each pump"
        );
        // Its events reached the input in the first frame.
        assert_eq!(
            *log.seen.borrow(),
            ["Gamepad(GamepadId(1))", "Gamepad(GamepadId(1))"]
        );
    }

    /// A window whose first poll connects a Nintendo pad, 1, and a pad, 2,
    /// that is gone again within the poll; whose second poll disconnects 1;
    /// and that closes on the third pump.
    #[derive(Default)]
    struct FamilyWindow {
        pumps: u32,
        polls: u32,
    }

    impl EventSource for FamilyWindow {
        fn pump_events(&mut self, out: &mut Vec<Event>) {
            self.pumps += 1;
            if self.pumps == 3 {
                out.push(Event::CloseRequested);
            }
        }

        fn poll_gamepads(&mut self, out: &mut Vec<Event>) {
            self.polls += 1;
            let (one, two) = (GamepadId::from_raw(1), GamepadId::from_raw(2));
            match self.polls {
                1 => out.extend([
                    Event::GamepadConnected(one),
                    Event::GamepadConnected(two),
                    Event::GamepadDisconnected(two),
                ]),
                2 => out.push(Event::GamepadDisconnected(one)),
                _ => {}
            }
        }

        fn gamepad_family(&self, id: GamepadId) -> Option<GamepadFamily> {
            // As the platform answers after the first poll: 1 plugged in,
            // 2 gone; and after the second, none.
            (self.polls == 1 && id.raw() == 1).then_some(GamepadFamily::Nintendo)
        }

        fn set_modal_frame_callback(&mut self, _callback: ModalCallback) {}
    }

    #[test]
    fn the_loop_keeps_each_pads_family() {
        let log = shared();
        let mut app = app().insert_resource(Arc::clone(&log)).add_frame_system(
            FrameStage::Ui,
            "families",
            |world, _| {
                let pads: Vec<_> = world.resource::<Gamepads>().iter().collect();
                let seen = &world.resource::<Shared>().seen;
                seen.borrow_mut().push(format!("{pads:?}"));
            },
        );
        app.config.frame_rate_limit = None;
        let mut window = FamilyWindow::default();
        app.run_loop(&mut window, None)
            .expect("no error without a device");
        assert_eq!(*log.seen.borrow(), ["[(GamepadId(1), Nintendo)]", "[]"]);
    }

    /// A window that never asks to close, and keeps what the loop asked of
    /// it: fullscreen and vsync, in order. Its driver refuses vsync off.
    #[derive(Default)]
    struct SettingsWindow {
        pumps: u32,
        asked: Vec<String>,
    }

    impl EventSource for SettingsWindow {
        fn pump_events(&mut self, _out: &mut Vec<Event>) {
            self.pumps += 1;
            assert!(self.pumps < 10, "the game did not quit");
        }

        fn set_modal_frame_callback(&mut self, _callback: ModalCallback) {}

        fn set_fullscreen(&mut self, on: bool) {
            self.asked.push(format!("fullscreen {on}"));
        }

        fn set_vsync(&mut self, on: bool) -> bool {
            self.asked.push(format!("vsync {on}"));
            on
        }
    }

    #[test]
    fn the_loop_applies_the_display_settings_as_they_change_and_ends_on_quit() {
        // Frame 1 changes nothing; 2 goes fullscreen; 3 turns vsync off and
        // back on within itself, which is no change; 4 turns it off, which
        // the window refuses, and 5 sees it on again; 5 quits, after which
        // no frame runs.
        let mut app = app().add_frame_system(FrameStage::Ui, "settings", |world, _| {
            let mut display = world.resource_mut::<crate::DisplaySettings>();
            let mut count = world.resource_mut::<FrameCount>();
            count.0 += 1;
            match count.0 {
                2 => display.fullscreen = true,
                3 => {
                    display.vsync = false;
                    display.vsync = true;
                }
                4 => display.vsync = false,
                5 => {
                    assert!(display.vsync, "the refused vsync is put back");
                    assert!(display.fullscreen);
                    world.resource_mut::<crate::Quit>().request();
                }
                _ => {}
            }
        });
        app = app.insert_resource(FrameCount(0));
        app.config.frame_rate_limit = None;
        assert_eq!(
            *app.world().resource::<crate::DisplaySettings>(),
            crate::DisplaySettings {
                fullscreen: false,
                vsync: true
            },
            "as the configuration opens the window"
        );
        let mut window = SettingsWindow::default();
        app.run_loop(&mut window, None)
            .expect("no error without a device");
        assert_eq!(window.pumps, 5, "it ended after the frame that quit");
        assert_eq!(window.asked, ["fullscreen true", "vsync false"]);
    }

    /// The frames run so far.
    struct FrameCount(u32);

    /// Where a test's settings file is.
    struct SettingsPath(PathBuf);

    #[test]
    fn the_loop_writes_the_settings_after_a_frame_that_changes_them_and_the_one_that_quits() {
        use std::{env, fs, process};
        let dir = env::temp_dir().join(format!("nadir-engine-loop-settings-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join(crate::settings::FILE_NAME);
        // Frame 2 turns the music down; 3 finds it written; 4 changes the
        // UI scale and quits.
        let log = shared();
        let mut app = app()
            .insert_resource(Arc::clone(&log))
            .insert_resource(FrameCount(0))
            .insert_resource(SettingsPath(path.clone()))
            .add_frame_system(FrameStage::Ui, "settings", |world, _| {
                let mut count = world.resource_mut::<FrameCount>();
                count.0 += 1;
                match count.0 {
                    2 => world.resource_mut::<Volumes>().music = 30,
                    3 => {
                        let path = &world.resource::<SettingsPath>().0;
                        let text = fs::read_to_string(path).unwrap_or_default();
                        let seen = &world.resource::<Shared>().seen;
                        seen.borrow_mut()
                            .push(format!("{}", text.contains("\"music\": 30")));
                    }
                    4 => {
                        world.resource_mut::<UiSettings>().scale = Some(2.0);
                        world.resource_mut::<crate::Quit>().request();
                    }
                    _ => {}
                }
            });
        app.config.frame_rate_limit = None;
        app.load_settings(path.clone(), Disk::default());
        let mut window = SettingsWindow::default();
        app.run_loop(&mut window, None)
            .expect("no error without a device");
        assert_eq!(*log.seen.borrow(), ["true"], "written after frame 2");
        let text = fs::read_to_string(&path).expect("written");
        assert!(text.contains("\"scale\": 2.0"), "{text}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_the_last_frame_saves_is_written_after_the_loop_has_ended() {
        use std::{env, fs, process};
        let dir = env::temp_dir().join(format!("nadir-engine-loop-saves-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        let settings = dir.join(crate::settings::FILE_NAME);
        // Frame 2 saves the game, turns the music down and quits.
        let mut app = app().insert_resource(FrameCount(0)).add_frame_system(
            FrameStage::Ui,
            "save_and_quit",
            |world, _| {
                let mut count = world.resource_mut::<FrameCount>();
                count.0 += 1;
                if count.0 == 2 {
                    world.resource_mut::<crate::Saves>().save("slot1");
                    world.resource_mut::<Volumes>().music = 30;
                    world.resource_mut::<crate::Quit>().request();
                }
            },
        );
        app.config.frame_rate_limit = None;
        let busy = BusyDisk::start();
        app.load_settings(settings.clone(), busy.disk());
        {
            let mut saves = app.world().resource_mut::<crate::Saves>();
            saves.set_folder(&dir);
            saves.write_on(busy.disk());
        }
        app.run_loop(&mut SettingsWindow::default(), None)
            .expect("no error without a device");
        // The loop and the app are gone, and the window may close, while the
        // disk is still busy.
        assert!(!dir.exists(), "nothing is written yet");
        drop(busy.free());
        assert!(dir.join("slot1.ksav").is_file());
        let text = fs::read_to_string(&settings).expect("written");
        assert!(text.contains("\"music\": 30"), "{text}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_wheel_moves_on_each_tick_without_an_action_set() {
        let log = shared();
        let mut app = app().insert_resource(Arc::clone(&log)).add_fixed_system(
            FixedStage::Input,
            "zoom",
            |world, _| {
                let wheel = world.resource::<Input>().wheel();
                world.resource::<Shared>().values.borrow_mut().push(wheel.y);
            },
        );
        // A tick each.
        app.update(20 * MS, &[Event::MouseWheel(Vec2::new(0.0, 3.0))]);
        app.update(20 * MS, &[]);
        assert_eq!(*log.values.borrow(), [3.0, 0.0]);
    }

    #[test]
    fn interpolation_draws_where_the_mover_was_one_tick_ago_at_any_frame_rate() {
        // Held from the start, the mover is drawn at SPEED · (t − 1/60): one
        // tick behind the clock, so every frame moves it by its own length,
        // whatever that is.
        let mut irregular = nadir_core::Pcg32::new(7, 1);
        let rates: [(&str, Vec<Duration>); 5] = [
            ("60", vec![TICK; 120]),
            ("59.94", vec![Duration::from_nanos(16_683_350); 120]),
            ("144", vec![Duration::from_nanos(6_944_444); 288]),
            ("1 ms", vec![MS; 2000]),
            (
                "irregular",
                (0..500)
                    .map(|_| Duration::from_micros(u64::from(irregular.range(1000..9000u32))))
                    .collect(),
            ),
        ];
        for (name, frames) in rates {
            let log = shared();
            let mut app = moving_app(&log);
            app.update(Duration::ZERO, &[key(Key::D, true)]);
            let mut t = Duration::ZERO;
            let mut expected = vec![0.0];
            for frame in frames {
                app.update(frame, &[]);
                t += frame;
                let x = SPEED as f64 * (t.as_secs_f64() - 1.0 / 60.0).max(0.0);
                expected.push(x);
            }
            let drawn = log.values.borrow();
            assert_eq!(drawn.len(), expected.len(), "{name}");
            for (i, (&drawn, &expected)) in drawn.iter().zip(&expected).enumerate() {
                assert!(
                    (f64::from(drawn) - expected).abs() < 2e-3,
                    "{name}: frame {i} drew {drawn}, not {expected}"
                );
            }
        }
    }

    #[test]
    #[should_panic(expected = "an App has one action set")]
    fn a_second_action_set_is_refused() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Menu {
            Back,
        }

        impl ActionSet for Menu {
            const ALL: &'static [Self] = &[Menu::Back];

            fn index(self) -> usize {
                0
            }

            fn name(self) -> &'static str {
                "back"
            }

            fn kind(self) -> ActionKind {
                ActionKind::Button
            }
        }

        let map = ActionMap::<Menu>::new().expect("a valid set");
        let _ = moving_app(&shared()).add_actions(map);
    }

    #[test]
    fn the_same_action_set_again_replaces_its_bindings() {
        let mut map = ActionMap::<Act>::new().expect("a valid set");
        let arrows = Binding::KeyComposite2 {
            up: Key::Up,
            down: Key::Down,
            left: Key::Left,
            right: Key::Right,
        };
        map.bind(Act::Move, 0, arrows).expect("fits");
        let mut app = moving_app(&shared()).add_actions(map);
        app.update(20 * MS, &[key(Key::D, true)]);
        assert_eq!(x(&app), 0.0, "D is no longer bound");
        app.update(20 * MS, &[key(Key::Right, true)]);
        assert_eq!(x(&app), SPEED / 60.0, "one latch a tick, with the new map");
    }

    // -- replays ----------------------------------------------------------------

    /// The replay of a run of `moving_app` that gets `frames`' events, a
    /// frame of one tick each.
    fn recording(frames: &[&[Event]]) -> &'static [u8] {
        let mut app = moving_app(&shared())
            .insert_resource(InputRecorder::<Act>::new().expect("a valid set"))
            .add_fixed_system(FixedStage::Input, "record", |world, _| {
                let state = world.resource::<ActionState<Act>>();
                world.resource_mut::<InputRecorder<Act>>().record(&state);
            });
        for events in frames {
            app.update(TICK, events);
        }
        let bytes = app
            .world()
            .resource::<InputRecorder<Act>>()
            .bytes()
            .to_vec();
        Box::leak(bytes.into_boxed_slice())
    }

    fn replaying(bytes: &'static [u8]) -> App {
        let player = InputPlayer::<Act>::new(bytes).expect("a replay of Act");
        moving_app(&shared()).play_replay(player)
    }

    fn replay(app: &App) -> Replay {
        app.world().resource::<Replay>().clone()
    }

    /// `Act::Move`'s held, just pressed and just released, in the last tick.
    fn moving(app: &App) -> (bool, bool, bool) {
        let state = app.world().resource::<ActionState<Act>>();
        (
            state.pressed(Act::Move),
            state.just_pressed(Act::Move),
            state.just_released(Act::Move),
        )
    }

    /// One tick's move at [`SPEED`].
    const STEP: f32 = SPEED / 60.0;

    #[test]
    fn a_replay_moves_as_the_recording_did_whatever_the_live_input() {
        let bytes = recording(&[&[key(Key::D, true)], &[], &[]]);
        let mut app = replaying(bytes);
        assert_eq!(replay(&app), Replay::Playing { ticks: 0 });
        // Live input that the recording did not have. Losing the focus
        // releases every key, so A goes down after it.
        let noise = [
            Event::Focused(false),
            Event::MouseWheel(Vec2::new(0.0, 3.0)),
            Event::MouseMoved(Vec2::new(5.0, 5.0)),
            key(Key::A, true),
        ];
        app.update(TICK, &noise);
        assert_eq!(
            (x(&app), replay(&app)),
            (STEP, Replay::Playing { ticks: 1 })
        );
        assert_eq!(moving(&app), (true, true, false));
        app.update(TICK, &[]);
        assert_eq!(replay(&app), Replay::Playing { ticks: 2 });
        // The last tick: ended as soon as it has run.
        app.update(TICK, &[]);
        assert_eq!(
            (x(&app), replay(&app)),
            (3.0 * STEP, Replay::Ended { ticks: 3 })
        );
        // Then the live input: A, held since the first tick, with no edge.
        app.update(TICK, &[]);
        assert_eq!(x(&app), 2.0 * STEP);
        assert_eq!(moving(&app), (true, false, false));
        assert_eq!(replay(&app), Replay::Ended { ticks: 3 });
    }

    #[test]
    fn a_frame_of_two_ticks_plays_two_replayed_ticks_and_a_short_frame_none() {
        let bytes = recording(&[&[key(Key::D, true)], &[], &[], &[]]);
        let mut app = replaying(bytes);
        app.update(40 * MS, &[]);
        assert_eq!(
            (x(&app), replay(&app)),
            (2.0 * STEP, Replay::Playing { ticks: 2 })
        );
        app.update(5 * MS, &[]);
        assert_eq!(
            (x(&app), replay(&app)),
            (2.0 * STEP, Replay::Playing { ticks: 2 })
        );
        app.update(40 * MS, &[]);
        assert_eq!(
            (x(&app), replay(&app)),
            (4.0 * STEP, Replay::Ended { ticks: 4 })
        );
    }

    #[test]
    fn after_a_replay_the_live_ticks_have_only_the_live_keys_edges() {
        // Held at the replay's end: not just released after it.
        let mut app = replaying(recording(&[&[key(Key::D, true)], &[]]));
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        assert_eq!(replay(&app), Replay::Ended { ticks: 2 });
        app.update(TICK, &[]);
        assert_eq!(moving(&app), (false, false, false));

        // A tap during the replay was latched into nothing: no edge after.
        let mut app = replaying(recording(&[&[], &[]]));
        app.update(TICK, &[key(Key::D, true), key(Key::D, false)]);
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        assert_eq!(moving(&app), (false, false, false));
        assert_eq!(x(&app), 0.0);
    }

    /// What `Replay` said in each tick, as its systems saw it.
    #[derive(Default)]
    struct SeenReplays(Vec<Replay>);

    #[test]
    fn each_tick_sees_its_own_count_and_the_first_after_the_end_sees_it_ended() {
        let mut app = replaying(recording(&[&[], &[], &[], &[]]))
            .insert_resource(SeenReplays::default())
            .add_fixed_system(FixedStage::Gameplay, "see", |world, _| {
                let replay = world.resource::<Replay>().clone();
                world.resource_mut::<SeenReplays>().0.push(replay);
            });
        // Frames of two ticks and of three: the second runs past the end.
        app.update(TICK * 2, &[]);
        app.update(TICK * 3, &[]);
        let playing = |ticks| Replay::Playing { ticks };
        assert_eq!(
            app.world().resource::<SeenReplays>().0,
            [
                playing(1),
                playing(2),
                playing(3),
                playing(4),
                Replay::Ended { ticks: 4 }
            ]
        );
    }

    #[test]
    fn a_damaged_tick_fails_the_replay_and_the_input_goes_live() {
        let mut bytes = recording(&[&[key(Key::D, true)], &[], &[]]).to_vec();
        // The header is 16 bytes and a kind; each tick a flag byte and an
        // x and a y. Bit 7 of the second tick's flags belongs to no action.
        bytes[17 + 5] |= 0x80;
        let mut app = replaying(Box::leak(bytes.into_boxed_slice()));
        app.update(TICK, &[key(Key::A, true)]);
        assert_eq!(x(&app), STEP, "the first tick plays");
        let Replay::Failed { ticks: 1, error } = replay(&app) else {
            panic!("{:?}", replay(&app));
        };
        assert!(error.to_string().contains("22"), "{error}");
        // A, live from now on.
        app.update(TICK, &[]);
        assert_eq!(x(&app), 0.0);
    }

    #[test]
    fn a_replay_of_no_ticks_ends_at_once() {
        let mut app = replaying(recording(&[]));
        assert_eq!(replay(&app), Replay::Ended { ticks: 0 });
        app.update(TICK, &[key(Key::D, true)]);
        assert_eq!(x(&app), STEP, "live");
    }

    #[test]
    #[should_panic(expected = "add them with add_actions first")]
    fn a_replay_needs_its_actions_first() {
        let bytes = recording(&[&[]]);
        let _ = app().play_replay(InputPlayer::<Act>::new(bytes).expect("a replay"));
    }

    #[test]
    #[should_panic(expected = "play_replay must come after add_actions")]
    fn the_actions_cannot_be_added_while_a_replay_plays() {
        let map = ActionMap::<Act>::new().expect("a valid set");
        let _ = replaying(recording(&[&[]])).add_actions(map);
    }

    // -- player commands --------------------------------------------------------

    /// A player command: the number of a slot picked.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Pick(u8);

    impl PlayerCommand for Pick {
        fn encode(&self, out: &mut Vec<u8>) {
            out.push(self.0);
        }

        fn decode(bytes: &[u8]) -> Option<Self> {
            match *bytes {
                [slot] => Some(Pick(slot)),
                _ => None,
            }
        }
    }

    /// The slot the live "UI" picks in each tick, which the test sets: it
    /// stands for a click of the pointer, which replays do not hold.
    struct Picking(SyncCell<Option<u8>>);

    /// A recording of commands, a resource.
    struct CommandRecorder(InputRecorder<Act>, Vec<u8>);

    /// `moving_app` with commands: a "UI" that sends the slot of
    /// [`Picking`], and a system that notes each tick's commands in the
    /// log's `seen`, as `t<tick>:<slot>`.
    fn picking_app(log: &Shared) -> App {
        moving_app(log)
            .add_player_commands::<Pick>()
            .insert_resource(Picking(SyncCell::new(None)))
            .add_fixed_system(FixedStage::Input, "ui", |world, _| {
                if let Some(slot) = world.resource::<Picking>().0.get() {
                    world
                        .resource_mut::<PlayerCommands<Pick>>()
                        .send(Pick(slot));
                }
            })
            .add_fixed_system(FixedStage::Gameplay, "apply", |world, tick| {
                let commands = world.resource::<PlayerCommands<Pick>>();
                let log = world.resource::<Shared>();
                for Pick(slot) in commands.iter() {
                    log.seen
                        .borrow_mut()
                        .push(format!("t{}:{slot}", tick.index));
                }
            })
    }

    /// The replay, with commands, of a run of `picking_app` that picks the
    /// slots of `picks`, a frame of one tick each, D held in the first.
    fn recording_picks(picks: &[Option<u8>]) -> &'static [u8] {
        let log = shared();
        let mut app = picking_app(&log)
            .insert_resource(CommandRecorder(
                InputRecorder::<Act>::with_commands().expect("a valid set"),
                Vec::new(),
            ))
            .add_fixed_system(FixedStage::Cleanup, "record", |world, _| {
                let state = world.resource::<ActionState<Act>>();
                let commands = world.resource::<PlayerCommands<Pick>>();
                let mut recorder = world.resource_mut::<CommandRecorder>();
                let CommandRecorder(recorder, bytes) = &mut *recorder;
                bytes.clear();
                commands.encode(bytes);
                recorder.record_with(&state, bytes);
            });
        for (tick, pick) in picks.iter().enumerate() {
            app.world().resource::<Picking>().0.set(*pick);
            let events = if tick == 0 {
                vec![key(Key::D, true)]
            } else {
                Vec::new()
            };
            app.update(TICK, &events);
        }
        let bytes = app.world().resource::<CommandRecorder>().0.bytes().to_vec();
        Box::leak(bytes.into_boxed_slice())
    }

    #[test]
    fn a_tick_reads_the_commands_its_systems_sent_and_they_end_with_it() {
        let log = shared();
        let mut app = picking_app(&log).add_frame_system(FrameStage::Ui, "after", |world, _| {
            let left = world.resource::<PlayerCommands<Pick>>().len();
            world
                .resource::<Shared>()
                .seen
                .borrow_mut()
                .push(format!("left {left}"));
        });
        app.world().resource::<Picking>().0.set(Some(4));
        app.update(TICK, &[]);
        app.world().resource::<Picking>().0.set(None);
        app.update(TICK, &[]);
        assert_eq!(*log.seen.borrow(), ["t0:4", "left 0", "left 0"]);
    }

    #[test]
    fn a_command_sent_in_a_frame_waits_for_the_next_tick() {
        let log = shared();
        let mut app = picking_app(&log).add_frame_system(FrameStage::Ui, "send", |world, _| {
            world.resource_mut::<PlayerCommands<Pick>>().send(Pick(9));
        });
        // A frame with no tick, then one with a tick.
        app.update(Duration::ZERO, &[]);
        assert!(log.seen.borrow().is_empty());
        app.update(TICK, &[]);
        assert_eq!(*log.seen.borrow(), ["t0:9"]);
    }

    #[test]
    fn a_replay_plays_its_commands_in_place_of_the_live_ones() {
        let bytes = recording_picks(&[Some(1), None, Some(3)]);
        let log = shared();
        let player = InputPlayer::<Act>::new(bytes).expect("a replay of Act");
        let mut app = picking_app(&log).play_replay(player);
        assert!(app.world().resource::<PlayerCommands<Pick>>().replaying());
        // The live "UI" picks slot 7 all along.
        app.world().resource::<Picking>().0.set(Some(7));
        for _ in 0..3 {
            app.update(TICK, &[]);
        }
        assert_eq!(replay(&app), Replay::Ended { ticks: 3 });
        assert_eq!(x(&app), 3.0 * STEP, "the replay's actions played too");
        assert!(!app.world().resource::<PlayerCommands<Pick>>().replaying());
        // Live again after the replay's end.
        app.update(TICK, &[]);
        assert_eq!(*log.seen.borrow(), ["t0:1", "t2:3", "t3:7"]);
    }

    #[test]
    fn a_tick_whose_commands_cannot_be_read_fails_the_replay() {
        let mut bytes = recording_picks(&[Some(1), Some(2)]).to_vec();
        // The header is 16 bytes and a kind; each tick a flag byte, an x
        // and a y, then 4 bytes of length, and a command of 4 and 1. The
        // second tick's command says 2 bytes, which `Pick` does not read.
        let second = 17 + 5 + 9;
        bytes[second + 5] = 2;
        bytes.push(0);
        let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        let log = shared();
        let player = InputPlayer::<Act>::new(bytes).expect("a replay of Act");
        let mut app = picking_app(&log).play_replay(player);
        app.world().resource::<Picking>().0.set(Some(7));
        app.update(TICK, &[]);
        let Replay::Failed { ticks: 1, error } = replay(&app) else {
            panic!("{:?}", replay(&app));
        };
        assert_eq!(
            error,
            nadir_input::InputError::Replay {
                offset: second + 9,
                kind: nadir_input::ReplayErrorKind::UnreadableCommands,
            }
        );
        // The first tick played; live from the next.
        app.update(TICK, &[]);
        assert_eq!(*log.seen.borrow(), ["t0:1", "t1:7"]);
    }

    #[test]
    fn a_replay_with_commands_fails_in_a_game_with_none() {
        let bytes = recording_picks(&[None, Some(5)]);
        let player = InputPlayer::<Act>::new(bytes).expect("a replay of Act");
        let mut app = moving_app(&shared()).play_replay(player);
        app.update(TICK, &[]);
        let Replay::Failed { ticks: 1, error } = replay(&app) else {
            panic!("{:?}", replay(&app));
        };
        // The second tick's commands start after its record and length.
        let commands = 17 + 9 + 5 + 4;
        assert_eq!(
            error,
            nadir_input::InputError::Replay {
                offset: commands,
                kind: nadir_input::ReplayErrorKind::UnreadableCommands,
            }
        );
    }

    #[test]
    fn a_replay_of_version_1_plays_in_a_game_with_commands() {
        let bytes = recording(&[&[key(Key::D, true)], &[]]);
        let log = shared();
        let player = InputPlayer::<Act>::new(bytes).expect("a replay of Act");
        let mut app = picking_app(&log).play_replay(player);
        app.world().resource::<Picking>().0.set(Some(7));
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        assert_eq!(replay(&app), Replay::Ended { ticks: 2 });
        assert!(
            log.seen.borrow().is_empty(),
            "no commands, and no live ones"
        );
    }

    #[test]
    #[should_panic(expected = "an App has one type of player commands")]
    fn a_second_type_of_commands_is_refused() {
        let _ = picking_app(&shared()).add_player_commands::<u8Command>();
    }

    #[test]
    fn the_same_type_of_commands_again_changes_nothing() {
        let log = shared();
        let mut app = picking_app(&log);
        app.world().resource::<Picking>().0.set(Some(2));
        app.update(Duration::ZERO, &[]);
        let mut app = app
            .add_frame_system(FrameStage::Ui, "send", |world, _| {
                world.resource_mut::<PlayerCommands<Pick>>().send(Pick(1));
            })
            .add_player_commands::<Pick>();
        app.update(Duration::ZERO, &[]);
        app.update(TICK, &[]);
        assert_eq!(*log.seen.borrow(), ["t0:1", "t0:2"]);
    }

    #[test]
    #[should_panic(expected = "play_replay must come after add_player_commands")]
    fn commands_cannot_be_added_while_a_replay_plays() {
        let _ = replaying(recording(&[&[]])).add_player_commands::<Pick>();
    }

    /// Another type of commands.
    #[expect(non_camel_case_types, reason = "named for what it holds")]
    struct u8Command;

    impl PlayerCommand for u8Command {
        fn encode(&self, _: &mut Vec<u8>) {}

        fn decode(_: &[u8]) -> Option<Self> {
            Some(u8Command)
        }
    }

    #[test]
    fn the_world_hash_follows_the_reflected_components_only() {
        let mut app = app();
        let walker = app
            .world_mut()
            .spawn()
            .with(Transform::at(Vec2::ZERO))
            .with(Sprite::new(texture(), Vec2::ONE))
            .id();
        let start = app.world_hash();
        assert_eq!(app.world_hash(), start);
        app.world()
            .write::<Sprite>()
            .get_mut(walker)
            .expect("drawn")
            .size = Vec2::splat(2.0);
        assert_eq!(
            app.world_hash(),
            start,
            "a Sprite's size is left out, as animators write it"
        );
        app.world()
            .write::<Sprite>()
            .get_mut(walker)
            .expect("drawn")
            .layer = 2;
        let layered = app.world_hash();
        assert_ne!(layered, start, "a Sprite's layer is the game's, and hashed");
        app.world()
            .write::<Transform>()
            .get_mut(walker)
            .expect("placed")
            .position
            .x = 1.0;
        assert_ne!(app.world_hash(), layered);
    }

    #[test]
    fn the_render_frame_is_emptied_before_each_frame() {
        let log = shared();
        let mut app = app().insert_resource(Arc::clone(&log)).add_frame_system(
            FrameStage::Camera,
            "draw",
            |world, _| {
                let mut frame = world.resource_mut::<RenderFrame>();
                let size = frame.sprites.len() as f32;
                world.resource::<Shared>().values.borrow_mut().push(size);
                frame.sprites.push(nadir_render::SpriteDraw::new(
                    texture(),
                    Vec2::ZERO,
                    Vec2::ONE,
                ));
            },
        );
        for _ in 0..3 {
            app.update(16 * MS, &[]);
        }
        assert_eq!(*log.values.borrow(), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_missing_resource_names_the_system_that_asked() {
        let mut app = app().add_fixed_system(FixedStage::Gameplay, "needs_a_score", |world, _| {
            let _ = world.resource::<u64>();
        });
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            app.update(20 * MS, &[]);
        }));
        let payload = result.expect_err("a panic");
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        assert!(
            message.contains("`needs_a_score`") && message.contains("u64"),
            "{message}"
        );
    }

    /// A script whose first pump taps D.
    struct Tapping {
        pumps: u32,
    }

    impl EventSource for Tapping {
        fn pump_events(&mut self, out: &mut Vec<Event>) {
            self.pumps += 1;
            match self.pumps {
                1 => out.extend([key(Key::D, true), key(Key::D, false)]),
                // A few frames later, enough for a tick or more.
                40 => out.push(Event::CloseRequested),
                _ => thread::sleep(MS),
            }
        }

        fn set_modal_frame_callback(&mut self, _callback: ModalCallback) {}
    }

    #[test]
    fn the_loop_feeds_pumped_keys_to_the_actions() {
        let log = shared();
        let mut app = moving_app(&log).add_frame_system(FrameStage::Ui, "report", |world, _| {
            let mover = world.resource::<Mover>().0;
            let x = world
                .read::<Transform>()
                .get(mover)
                .expect("it is")
                .position
                .x;
            world
                .resource::<Shared>()
                .seen
                .borrow_mut()
                .push(x.to_string());
        });
        app.config.frame_rate_limit = None;
        app.run_loop(&mut Tapping { pumps: 0 }, None)
            .expect("no error without a device");
        let seen = log.seen.borrow();
        let last: f32 = seen.last().expect("frames ran").parse().expect("a number");
        assert_eq!(last, SPEED / 60.0, "the tap moved it one tick");
    }

    /// A hitch's frame of 15 ticks, after frames of one, allocates nothing:
    /// with nadir-core's `profile` feature too, whose records it holds.
    #[cfg(feature = "dev")]
    #[test]
    fn a_frame_of_many_ticks_after_frames_of_one_allocates_nothing() {
        let mut app = app();
        app.world_mut()
            .spawn()
            .with(Transform::at(Vec2::ZERO))
            .with(Velocity(Vec2::ONE))
            .with(Sprite::new(texture(), Vec2::ONE));
        for _ in 0..5 {
            app.update(TICK, &[]);
        }
        let start = nadir_platform::thread_alloc_counts();
        app.update(Duration::from_secs(1), &[]);
        let allocated = nadir_platform::thread_alloc_counts().since(start);
        assert_eq!(app.world().resource::<TickStats>().ticks, 15);
        assert_eq!(allocated, nadir_platform::AllocCounts::default());
    }

    /// The longest frame, of 32 ticks at a high speed, after frames of one,
    /// allocates nothing either (M18.1), with a slowed entity in it.
    #[cfg(feature = "dev")]
    #[test]
    fn a_frame_of_the_most_ticks_after_frames_of_one_allocates_nothing() {
        let mut app = app();
        app.world_mut()
            .spawn()
            .with(Transform::at(Vec2::ZERO))
            .with(Velocity(Vec2::ONE))
            .with(TimeScale(0.5))
            .with(Sprite::new(texture(), Vec2::ONE));
        for _ in 0..5 {
            app.update(TICK, &[]);
        }
        app.world().resource_mut::<SimSpeed>().0 = 100.0;
        for _ in 0..3 {
            let start = nadir_platform::thread_alloc_counts();
            app.update(TICK, &[]);
            let allocated = nadir_platform::thread_alloc_counts().since(start);
            assert_eq!(app.world().resource::<TickStats>().ticks, 32);
            assert_eq!(allocated, nadir_platform::AllocCounts::default());
        }
    }

    /// Nor does a fast-forward's frame (M18.2): from the first on for one of
    /// 32 ticks, and for a longer one, once the profiler's records have
    /// grown to it.
    #[cfg(feature = "dev")]
    #[test]
    fn a_fast_forward_s_frames_allocate_nothing() {
        let mut app = app();
        app.world_mut()
            .spawn()
            .with(Transform::at(Vec2::ZERO))
            .with(Velocity(Vec2::ONE))
            .with(Sprite::new(texture(), Vec2::ONE));
        for _ in 0..5 {
            app.update(TICK, &[]);
        }
        for (ticks, warm_up) in [(32, 0), (1_000, 2)] {
            for frame in 0..warm_up + 3 {
                let start = nadir_platform::thread_alloc_counts();
                app.fast_forward(ticks, Duration::MAX);
                app.update(TICK, &[]);
                let allocated = nadir_platform::thread_alloc_counts().since(start);
                assert_eq!(app.world().resource::<TickStats>().ticks, ticks as u32);
                if frame >= warm_up {
                    let none = nadir_platform::AllocCounts::default();
                    assert_eq!(allocated, none, "frame {frame} of {ticks} ticks");
                }
            }
        }
    }

    /// A hitch's frame of 15 ticks of a turning ship, with a turned turret
    /// and a gun on the turret, all drawn, allocates nothing (M13.1).
    #[cfg(feature = "dev")]
    #[test]
    fn a_frame_of_ticks_of_turning_parents_allocates_nothing() {
        fn spin(world: &World, _: &Tick) {
            let parents = world.read::<Parent>();
            for (entity, transform) in world.write::<Transform>().iter_mut() {
                if !parents.contains(entity) {
                    transform.rotation += 0.1;
                }
            }
        }
        let mut app = app().add_fixed_system(FixedStage::Gameplay, "spin", spin);
        let world = app.world_mut();
        let ship = world
            .spawn()
            .with(Transform::at(Vec2::ZERO))
            .with(Velocity(Vec2::ONE))
            .with(Sprite::new(texture(), Vec2::ONE))
            .id();
        let turret = world
            .spawn()
            .with(Transform::default())
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Parent {
                entity: ship,
                offset: Vec2::new(8.0, 0.0),
                rotation: 0.5,
            })
            .id();
        let gun = world
            .spawn()
            .with(Transform::default())
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Parent {
                entity: turret,
                offset: Vec2::new(4.0, 0.0),
                rotation: -0.25,
            })
            .id();
        for _ in 0..5 {
            app.update(TICK, &[]);
        }
        let start = nadir_platform::thread_alloc_counts();
        app.update(Duration::from_secs(1), &[]);
        let allocated = nadir_platform::thread_alloc_counts().since(start);
        assert_eq!(app.world().resource::<TickStats>().ticks, 15);
        assert_eq!(allocated, nadir_platform::AllocCounts::default());
        // They turned: 20 ticks of 0.1, and the gun 0.25 less.
        let transforms = app.world().read::<Transform>();
        let turn = |entity| transforms.get(entity).map(|it| it.rotation);
        assert!((turn(ship).expect("turned") - 2.0).abs() < 1e-4);
        assert!((turn(gun).expect("turned") - 2.25).abs() < 1e-4);
    }

    /// [`App::offscreen`]: frames drawn with no window, for recordings
    /// (ADR-0029). Behind `dev`, as `steady_frames` is, since they need an
    /// offscreen context.
    #[cfg(feature = "dev")]
    mod offscreen_frames {
        use std::{env, fs, process};

        use nadir_codec::qoi::{self, Channels, ColorSpace, Header};
        use nadir_core::{Color, Vec2};
        use nadir_gfx::GfxError;
        use nadir_render::RenderError;

        use super::*;

        /// The frames' size: the virtual resolution, so a pixel of the game
        /// is a pixel of the frame.
        const SIZE: UVec2 = UVec2::new(32, 18);
        const CLEAR: [u8; 4] = [0, 0, 255, 255];
        const RED: [u8; 4] = [255, 0, 0, 255];

        /// An app of one red sprite, 8 pixels square, its feet 4 pixels
        /// right of the view's center, on blue, whose systems count the ticks
        /// into `log`. It is off the center so that a frame upside down or
        /// mirrored shows it elsewhere.
        fn app(test: &str, log: &Shared) -> App {
            let assets = env::temp_dir().join(format!("nadir-engine-{test}-{}", process::id()));
            fs::create_dir_all(&assets).expect("make the asset folder");
            let header = Header {
                width: 8,
                height: 8,
                channels: Channels::Rgba,
                color_space: ColorSpace::Srgb,
            };
            let bytes = qoi::encode(&header, &RED.repeat(64)).expect("a valid image");
            fs::write(assets.join("red.qoi"), bytes).expect("write the texture");
            let mut app = App::new(Config {
                virtual_resolution: SIZE,
                assets,
                ..Config::default()
            })
            .insert_resource(Arc::clone(log))
            .add_fixed_system(FixedStage::Gameplay, "count_ticks", count_ticks)
            .add_frame_system(FrameStage::Camera, "look", |world, _| {
                let mut frame = world.resource_mut::<RenderFrame>();
                frame.clear = Color::rgb(CLEAR[0], CLEAR[1], CLEAR[2]);
                frame.camera.position = Vec2::ZERO;
            });
            let red = app
                .world()
                .resource_mut::<AssetServer>()
                .load::<nadir_render::Texture>("red.qoi");
            app.world_mut()
                .spawn()
                .with(Transform::at(Vec2::new(4.0, 0.0)))
                .with(Sprite::new(red, Vec2::splat(8.0)));
            app
        }

        /// `app` drawn offscreen, or `None` where there is no offscreen
        /// context, as the system cannot make one yet (macOS, until M2.7)
        /// or the driver has no OpenGL 3.3 core, and
        /// `NADIR_EXPECT_GL_RENDERER` asks for none.
        fn offscreen(app: App, size: UVec2) -> Option<Offscreen> {
            let expected = env::var("NADIR_EXPECT_GL_RENDERER").unwrap_or_default();
            let assets = app.config.assets.clone();
            match app.offscreen(size) {
                Ok(offscreen) => {
                    let renderer = offscreen.renderer();
                    assert!(renderer.contains(&expected), "{renderer} is not {expected}");
                    Some(offscreen)
                }
                Err(Error::Render(RenderError::Gfx(
                    GfxError::NoOffscreenContext
                    | GfxError::OffscreenContext(nadir_platform::PlatformError::GlTooOld { .. }),
                ))) if expected.is_empty() => {
                    fs::remove_dir_all(&assets).expect("remove the asset folder");
                    None
                }
                Err(error) => panic!("no offscreen OpenGL context: {error}"),
            }
        }

        /// Removes the app's asset folder, once a frame has waited for its
        /// texture to be read: later frames need no file.
        fn remove_assets(offscreen: &Offscreen) {
            fs::remove_dir_all(&offscreen.app().config.assets).expect("remove the asset folder");
        }

        fn pixel(frame: &[u8], x: u32, y: u32) -> [u8; 4] {
            let at = ((y * SIZE.x + x) * 4) as usize;
            frame[at..at + 4].try_into().expect("4 bytes")
        }

        #[test]
        fn each_frame_runs_its_ticks_and_draws_what_a_window_would_show() {
            let log = shared();
            let Some(mut offscreen) = offscreen(app("offscreen-frames", &log), SIZE) else {
                return;
            };
            assert_eq!(offscreen.size(), SIZE);

            // The texture is made after the first frame is drawn, so that
            // frame shows only the clear color, and a frame of no time runs
            // no tick.
            let first = offscreen.frame(Duration::ZERO, &[]).expect("a frame");
            remove_assets(&offscreen);
            assert_eq!(first.len(), (SIZE.x * SIZE.y * 4) as usize);
            assert!(first.as_chunks::<4>().0.iter().all(|&p| p == CLEAR));
            assert_eq!(log.ticks.get(), 0);
            let stats = *offscreen.app().world().resource::<FrameStats>();
            assert_eq!((stats.sprites, stats.skipped), (0, 1));

            // Then the sprite: 8 pixels square, its feet at the center,
            // (16, 9), 4 pixels right, so rows 1 to 8 and columns 16 to 23.
            let second = offscreen.frame(TICK, &[]).expect("a frame");
            assert_eq!(log.ticks.get(), 1);
            assert_eq!(offscreen.app().world().resource::<FrameStats>().sprites, 1);
            for (x, y, expected) in [
                (16, 1, RED),
                (23, 8, RED),
                (20, 4, RED),
                (15, 4, CLEAR),
                (24, 4, CLEAR),
                (20, 0, CLEAR),
                (20, 9, CLEAR),
                (0, 0, CLEAR),
            ] {
                assert_eq!(pixel(&second, x, y), expected, "({x}, {y})");
            }
            offscreen.frame(TICK * 3, &[]).expect("a frame");
            assert_eq!(log.ticks.get(), 4);
        }

        #[test]
        fn a_frame_waits_for_the_textures_asked_for_before_it_ends() {
            let log = shared();
            let app = app("offscreen-wait", &log);
            // Noise, which takes a worker far longer to decode than the rest
            // of the frame takes after it asks.
            const SIDE: u32 = 512;
            let mut seed = 1u32;
            let noise: Vec<u8> = (0..SIDE * SIDE)
                .flat_map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    let [r, g, b, _] = seed.to_le_bytes();
                    [r, g, b, 255]
                })
                .collect();
            let header = Header {
                width: SIDE,
                height: SIDE,
                channels: Channels::Rgba,
                color_space: ColorSpace::Srgb,
            };
            let bytes = qoi::encode(&header, &noise).expect("a valid image");
            fs::write(app.config.assets.join("noise.qoi"), bytes).expect("write the texture");
            // Each frame shows the noise, asked for just before the frame
            // draws and finishes its loads.
            let app = app.add_frame_system(FrameStage::Camera, "noise", |world, _| {
                let noise = world
                    .resource_mut::<AssetServer>()
                    .load::<nadir_render::Texture>("noise.qoi");
                for (_, sprite) in world.write::<Sprite>().iter_mut() {
                    sprite.texture = noise;
                }
            });
            let Some(mut offscreen) = offscreen(app, SIZE) else {
                return;
            };
            offscreen.frame(Duration::ZERO, &[]).expect("a frame");
            remove_assets(&offscreen);
            offscreen.frame(TICK, &[]).expect("a frame");
            let stats = *offscreen.app().world().resource::<FrameStats>();
            assert_eq!(
                (stats.sprites, stats.skipped),
                (1, 0),
                "the second frame did not draw the texture the first asked for"
            );
        }

        #[test]
        fn frames_bigger_than_the_view_are_scaled_up_by_whole_numbers() {
            let log = shared();
            let Some(mut offscreen) = offscreen(app("offscreen-scaled", &log), SIZE * 2) else {
                return;
            };
            offscreen.frame(Duration::ZERO, &[]).expect("a frame");
            remove_assets(&offscreen);
            let frame = offscreen.frame(TICK, &[]).expect("a frame");
            let width = SIZE.x * 2;
            let at = |x: u32, y: u32| {
                let i = ((y * width + x) * 4) as usize;
                <[u8; 4]>::try_from(&frame[i..i + 4]).expect("4 bytes")
            };
            assert_eq!(frame.len(), (width * SIZE.y * 2 * 4) as usize);
            assert_eq!(at(32, 2), RED);
            assert_eq!(at(47, 17), RED);
            assert_eq!(at(31, 2), CLEAR);
            assert_eq!(at(32, 1), CLEAR);
            assert_eq!(at(48, 17), CLEAR);
            assert_eq!(at(47, 18), CLEAR);
        }

        /// Writes the level `plot` into `assets`: a layer over the whole
        /// view of the tile `tile` of a tile set of two tiles of 8 pixels,
        /// green then yellow, the texture `tiles.qoi`.
        fn write_plot(assets: &std::path::Path, tile: u16) {
            use nadir_codec::{Limits, json, kbj};
            let write_kbj = |path: &str, text: &str| {
                let value = json::parse(text, Limits::default()).expect("the test's JSON");
                let bytes = kbj::encode(&value, Limits::default()).expect("KBJ");
                let path = assets.join(path);
                fs::create_dir_all(path.parent().expect("a folder")).expect("make the folder");
                fs::write(path, bytes).expect("write the file");
            };
            let header = Header {
                width: 16,
                height: 8,
                channels: Channels::Rgba,
                color_space: ColorSpace::Srgb,
            };
            let pixels: Vec<u8> = (0..16 * 8)
                .flat_map(|at| if at % 16 < 8 { GREEN } else { YELLOW })
                .collect();
            let texture = qoi::encode(&header, &pixels).expect("a valid image");
            fs::write(assets.join("tiles.qoi"), texture).expect("write the texture");
            write_kbj(
                "tiles.kbj",
                r#"{ "version": 3, "pages": [ { "path": "tiles.qoi", "w": 16, "h": 8 } ],
                     "sprites": [ { "name": "tiles", "tiles": [8, 8],
                       "frames": [ { "page": 0, "x": 0, "y": 0, "w": 16, "h": 8,
                                     "ox": 0, "oy": 0, "sw": 16, "sh": 8 } ] } ] }"#,
            );
            let cell = 1 + tile;
            write_kbj(
                "levels/plot.klvl",
                &format!(
                    r#"{{ "version": 2, "size": [32, 24], "background": [0, 0, 255],
                         "assets": ["tiles.kbj"],
                         "tilesets": [ {{ "atlas": "tiles.kbj", "sprite": "tiles", "columns": 2,
                                          "rows": 1, "animations": [] }} ],
                         "layers": [ {{ "tileset": 0, "size": [4, 3], "cell": 8, "origin": [-16, -9],
                                        "layer": 0, "depth": 0, "cells": [{}] }} ],
                         "tall": [], "entities": [] }}"#,
                    vec![cell.to_string(); 12].join(", ")
                ),
            );
        }

        const GREEN: [u8; 4] = [0, 255, 0, 255];
        const YELLOW: [u8; 4] = [255, 255, 0, 255];

        /// How many of a frame's pixels are `color`.
        fn count(frame: &[u8], color: [u8; 4]) -> usize {
            frame
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|&&p| p == color)
                .count()
        }

        #[test]
        fn a_level_loaded_again_draws_its_new_layer_at_once() {
            let log = shared();
            let mut app = app("offscreen-level", &log);
            let assets = app.config.assets.clone();
            write_plot(&assets, 0);
            // The tile set's texture is the game's own, so that loading the
            // level again replaces only its layer.
            {
                let world = app.world();
                let mut server = world.resource_mut::<AssetServer>();
                let atlas = server
                    .load_now::<nadir_render::Atlas>("tiles.kbj", &mut FinalizeCtx::new())
                    .expect("the atlas");
                let atlas = server.get(atlas).cloned().expect("the atlas");
                atlas.load_pages(&mut server, nadir_assets::Scope::Global);
            }
            app.load_level("plot").expect("the plot");
            let Some(mut offscreen) = offscreen(app, SIZE) else {
                return;
            };
            // The texture is made after the first frame.
            offscreen.frame(Duration::ZERO, &[]).expect("a frame");
            let first = offscreen.frame(TICK, &[]).expect("a frame");
            assert!(count(&first, GREEN) > 0, "the green tiles are drawn");
            assert_eq!(count(&first, YELLOW), 0);

            // The same level, its layer now yellow: the layer it replaces in
            // the tile layers is drawn anew in the very next frame.
            write_plot(&assets, 1);
            offscreen.app.load_level("plot").expect("the plot again");
            let second = offscreen.frame(TICK, &[]).expect("a frame");
            fs::remove_dir_all(&assets).expect("remove the asset folder");
            assert!(count(&second, YELLOW) > 0, "the yellow tiles are drawn");
            assert_eq!(count(&second, GREEN), 0, "no green tile is left");
            assert_eq!(count(&first, YELLOW) + count(&second, GREEN), 0);
        }
    }

    /// The hot reload, under `dev` (M5.17): files rewritten while the loop
    /// runs reach the game behind the handles it holds.
    #[cfg(feature = "dev")]
    mod hot_reload {
        use std::fs::{self, File};
        use std::path::{Path, PathBuf};
        use std::time::SystemTime;
        use std::{env, process};

        use nadir_assets::Handle;
        use nadir_codec::qoi::{self, Channels, ColorSpace, Header};
        use nadir_core::Rect;
        use nadir_platform::HeadlessGl;
        use nadir_render::{Atlas, Program, SHADER_DIR, Texture, TileLayer};

        use super::steady_frames::{headless, write_kbj};
        use super::*;
        use crate::hot_reload::Reloads;
        use crate::{Clip, Clips};

        /// The atlas `atlas/sprites.kbj`: a hero of two frames, who walks
        /// in `walk`'s steps; a rock, its frame at `rock` pixels across;
        /// and a tile set of two tiles of 8 pixels, on a page of its own.
        fn atlas(walk: &str, rock: u32) -> String {
            format!(
                r#"{{ "version": 3,
                     "pages": [ {{ "path": "atlas/sprites_0.qoi", "w": 32, "h": 32 }},
                                {{ "path": "atlas/ground.qoi", "w": 16, "h": 8 }} ],
                     "sprites": [
                       {{ "name": "sprites/hero", "pivot": [4.0, 8.0],
                          "frames": [ {{ "page": 0, "x": 0, "y": 0, "w": 8, "h": 8, "ox": 0, "oy": 0, "sw": 8, "sh": 8 }},
                                      {{ "page": 0, "x": 8, "y": 0, "w": 8, "h": 8, "ox": 0, "oy": 0, "sw": 8, "sh": 8 }} ],
                          "clips": [ {{ "name": "walk", "loop": true, "frames": [{walk}] }} ] }},
                       {{ "name": "sprites/rock", "pivot": [4.0, 8.0],
                          "frames": [ {{ "page": 0, "x": {rock}, "y": 8, "w": 8, "h": 8, "ox": 0, "oy": 0, "sw": 8, "sh": 8 }} ] }},
                       {{ "name": "tiles/ground", "tiles": [8, 8],
                          "frames": [ {{ "page": 1, "x": 0, "y": 0, "w": 16, "h": 8, "ox": 0, "oy": 0, "sw": 16, "sh": 8 }} ] }} ] }}"#
            )
        }

        /// The prefab `name`: a sprite of the atlas's rock, in `layer`.
        fn rock(name: &str, layer: u8) -> String {
            format!(
                r#"{{ "name": "{name}", "components": {{ "Transform": {{}},
                     "Sprite": {{ "atlas": "atlas/sprites.kbj", "sprite": "sprites/rock", "frame": 0,
                                  "layer": {layer} }} }} }}"#
            )
        }

        /// The level `yard`: a layer of 4 × 2 cells of the tile `tile`, and
        /// an entity of the prefab `prop`.
        fn yard(tile: u16, prop: &str) -> String {
            let cells = vec![(tile + 1).to_string(); 8].join(", ");
            format!(
                r#"{{ "version": 2, "size": [32, 16], "background": [0, 0, 255],
                     "assets": ["atlas/sprites.kbj"],
                     "tilesets": [ {{ "atlas": "atlas/sprites.kbj", "sprite": "tiles/ground",
                                      "columns": 2, "rows": 1, "animations": [] }} ],
                     "layers": [ {{ "tileset": 0, "size": [4, 2], "cell": 8, "origin": [-16, -8],
                                    "layer": 0, "depth": 0, "cells": [{cells}] }} ],
                     "tall": [],
                     "entities": [ {{ "id": 4611686018427387905, "prefab": "{prop}", "position": [0, 0],
                                     "overrides": {{}} }} ] }}"#
            )
        }

        /// A QOI texture of `size`, of one color.
        fn texture(size: UVec2) -> Vec<u8> {
            let header = Header {
                width: size.x,
                height: size.y,
                channels: Channels::Rgba,
                color_space: ColorSpace::Srgb,
            };
            let pixels = [200, 80, 40, 255].repeat((size.x * size.y) as usize);
            qoi::encode(&header, &pixels).expect("a valid image")
        }

        /// What the last frame saw.
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        struct Seen {
            /// The size of the atlas's first page.
            page: Option<UVec2>,
            /// How long the walk lasts, under the handle the game holds.
            walk: Option<Duration>,
            /// The level's rock: its region, and its layer.
            rock: Option<(Rect, u8)>,
            /// The level's first layer, and the tile of its first cell.
            layer: Option<(Handle<TileLayer>, Option<u16>)>,
            reloads: Reloads,
        }

        type SharedSeen = Arc<SyncRefCell<Seen>>;

        /// The game's handles, which `look` reads.
        struct Game {
            page: Handle<Texture>,
            walk: Handle<Clip>,
        }

        fn look(world: &World, _: &Frame) {
            let game = world.resource::<Game>();
            let server = world.resource::<AssetServer>();
            let current = world.resource::<CurrentLevel>();
            let rock = current.entities().first().and_then(|&rock| {
                let sprites = world.read::<Sprite>();
                sprites.get(rock).map(|sprite| (sprite.uv, sprite.layer))
            });
            let layer = current.tile_layers().first().map(|draw| {
                let layers = world.resource::<TileLayers>();
                let tile = layers
                    .get(draw.tiles)
                    .and_then(|layer| layer.get(nadir_core::IVec2::ZERO))
                    .map(|tile| tile.index);
                (draw.tiles, tile)
            });
            *world.resource::<SharedSeen>().borrow_mut() = Seen {
                page: server.get(game.page).map(Texture::size),
                walk: world.resource::<Clips>().get(game.walk).map(Clip::duration),
                rock,
                layer,
                reloads: *world.resource::<Reloads>(),
            };
        }

        /// An edit, and what shows it was reloaded.
        struct Step {
            name: &'static str,
            edit: fn(&Files),
            done: fn(&Seen, &Seen) -> bool,
        }

        /// Where the game's files are.
        struct Files {
            assets: PathBuf,
            shaders: PathBuf,
        }

        impl Files {
            /// Writes `bytes` at `path` as the cook does, through a file
            /// beside it and a rename, with a time of change `ahead`
            /// seconds from now, so that a system that keeps coarse times
            /// sees each write.
            fn write(path: &Path, bytes: &[u8], ahead: u64) {
                let temporary = path.with_extension("tmp");
                fs::write(&temporary, bytes).expect("write the file");
                File::options()
                    .write(true)
                    .open(&temporary)
                    .and_then(|file| {
                        file.set_modified(SystemTime::now() + Duration::from_secs(ahead))
                    })
                    .expect("set its time");
                fs::rename(&temporary, path).expect("rename it into place");
            }

            fn kbj(&self, path: &str, json: &str, ahead: u64) {
                let temporary = self.assets.join("edit.kbj");
                write_kbj(&temporary, json);
                let bytes = fs::read(&temporary).expect("the file just written");
                fs::remove_file(&temporary).expect("remove it");
                Self::write(&self.assets.join(path), &bytes, ahead);
            }

            fn sprite_shader(&self) -> PathBuf {
                self.shaders.join(Program::Sprite.fragment_file())
            }
        }

        /// The edits, one after another, each waited for.
        const STEPS: &[Step] = &[
            Step {
                name: "a texture of another size",
                edit: |files| {
                    let page = files.assets.join("atlas/sprites_0.qoi");
                    Files::write(&page, &texture(UVec2::new(64, 64)), 10);
                },
                done: |_, now| now.page == Some(UVec2::new(64, 64)),
            },
            Step {
                name: "an atlas whose walk is longer and whose rock moved",
                edit: |files| {
                    files.kbj(
                        "atlas/sprites.kbj",
                        &atlas("[0, 50], [1, 50], [0, 50]", 24),
                        20,
                    )
                },
                done: |first, now| {
                    now.walk == Some(Duration::from_millis(150))
                        && now.rock.map(|rock| rock.0) != first.rock.map(|rock| rock.0)
                },
            },
            Step {
                name: "a prefab in another layer",
                edit: |files| files.kbj("data/prefabs/rock.kbj", &rock("rock", 3), 30),
                done: |_, now| now.rock.map(|rock| rock.1) == Some(3),
            },
            Step {
                name: "a level of other tiles",
                edit: |files| files.kbj("levels/yard.klvl", &yard(1, "rock"), 40),
                done: |first, now| {
                    now.layer.map(|layer| layer.1) == Some(Some(1))
                        && now.layer.map(|layer| layer.0) == first.layer.map(|layer| layer.0)
                },
            },
            Step {
                name: "a level of a prefab not cooked yet",
                edit: |files| files.kbj("levels/yard.klvl", &yard(1, "boulder"), 50),
                done: |_, now| now.reloads.levels_refused == 1,
            },
            Step {
                name: "the prefab cooked after its level",
                edit: |files| files.kbj("data/prefabs/boulder.kbj", &rock("boulder", 5), 60),
                done: |_, now| now.rock.map(|rock| rock.1) == Some(5),
            },
            Step {
                name: "a shader edited",
                edit: |files| {
                    let path = files.sprite_shader();
                    let mut text = fs::read_to_string(&path).expect("the shader");
                    text.push_str("\n// Edited.\n");
                    Files::write(&path, text.as_bytes(), 70);
                },
                done: |_, now| now.reloads.shaders == 1,
            },
            Step {
                name: "a shader that does not compile",
                edit: |files| {
                    let broken =
                        "#version 330 core\nout vec4 color;\nvoid main() { color = oops; }\n";
                    Files::write(&files.sprite_shader(), broken.as_bytes(), 80);
                },
                done: |_, now| now.reloads.shaders_refused == 1,
            },
        ];

        /// The window: an offscreen context, which makes each edit once the
        /// last is seen, and closes after the last, or once one is not seen
        /// in [`PATIENCE`].
        struct Editing {
            gl: Option<HeadlessGl>,
            seen: SharedSeen,
            files: Files,
            /// What the first frame that drew the page saw.
            first: Option<Seen>,
            /// The step being waited for, and when its edit was made.
            step: usize,
            since: Option<Instant>,
            /// How long each step took to be seen.
            took: Vec<Duration>,
            started: Instant,
            /// When the last step was seen.
            quiet: Option<Instant>,
        }

        /// How long the loop runs on after the last edit is seen: more than
        /// two looks of the watchers.
        const QUIET: Duration = Duration::from_millis(600);

        /// How long an edit may take to be seen, which a loaded machine
        /// running the tests stretches: the watchers look every 250 ms.
        const PATIENCE: Duration = Duration::from_secs(5);

        impl EventSource for Editing {
            fn pump_events(&mut self, out: &mut Vec<Event>) {
                let seen = *self.seen.borrow();
                let Some(first) = self.first else {
                    // The first frames make the assets loaded at setup.
                    if seen.page.is_some() {
                        self.first = Some(seen);
                    } else if self.started.elapsed() > PATIENCE {
                        out.push(Event::CloseRequested);
                    }
                    return;
                };
                let Some(step) = STEPS.get(self.step) else {
                    // A while with no edit, in which nothing more reloads.
                    let quiet = self.quiet.get_or_insert_with(Instant::now);
                    if quiet.elapsed() > QUIET {
                        out.push(Event::CloseRequested);
                    }
                    return;
                };
                match self.since {
                    None => {
                        (step.edit)(&self.files);
                        self.since = Some(Instant::now());
                    }
                    Some(since) if (step.done)(&first, &seen) => {
                        self.took.push(since.elapsed());
                        self.step += 1;
                        self.since = None;
                    }
                    Some(since) if since.elapsed() > PATIENCE => out.push(Event::CloseRequested),
                    Some(_) => {}
                }
            }

            fn set_modal_frame_callback(&mut self, _callback: ModalCallback) {}

            fn gpu_surface(&self) -> Option<GpuSurface<'_>> {
                self.gl.as_ref().map(|gl| GpuSurface::Gl(gl))
            }

            fn window_size(&self) -> UVec2 {
                UVec2::new(64, 36)
            }
        }

        #[test]
        fn files_rewritten_while_the_game_runs_reach_it_behind_its_handles() {
            let expected = env::var("NADIR_EXPECT_GL_RENDERER").unwrap_or_default();
            let Some(gl) = headless(&expected) else {
                return;
            };
            let root = env::temp_dir().join(format!("nadir-engine-hot-reload-{}", process::id()));
            let files = Files {
                assets: root.join("assets"),
                shaders: root.join("shaders"),
            };
            for &program in Program::ALL {
                for file in [program.vertex_file(), program.fragment_file()] {
                    let to = files.shaders.join(file);
                    fs::create_dir_all(to.parent().expect("a folder")).expect("make the folder");
                    fs::copy(Path::new(SHADER_DIR).join(file), to).expect("copy the shader");
                }
            }
            let assets = &files.assets;
            fs::create_dir_all(assets.join("atlas")).expect("make the folder");
            fs::write(
                assets.join("atlas/sprites_0.qoi"),
                texture(UVec2::splat(32)),
            )
            .expect("write the page");
            fs::write(assets.join("atlas/ground.qoi"), texture(UVec2::new(16, 8)))
                .expect("write the page");
            write_kbj(
                &assets.join("atlas/sprites.kbj"),
                &atlas("[0, 100], [1, 100]", 16),
            );
            write_kbj(&assets.join("data/prefabs/rock.kbj"), &rock("rock", 1));
            write_kbj(&assets.join("levels/yard.klvl"), &yard(0, "rock"));

            let seen = Arc::new(SyncRefCell::new(Seen::default()));
            let mut app = App::new(Config {
                assets: assets.clone(),
                virtual_resolution: UVec2::new(32, 18),
                ..Config::default()
            })
            .insert_resource(Arc::clone(&seen))
            .add_frame_system(FrameStage::Ui, "look", look);
            app.shader_dir = files.shaders.clone();
            // The game adds the atlas's clips, as the sandbox does, and
            // holds the walk's handle and the first page's.
            let game = {
                let world = app.world();
                let mut server = world.resource_mut::<AssetServer>();
                let handle = server
                    .load_now::<Atlas>("atlas/sprites.kbj", &mut FinalizeCtx::new())
                    .expect("the atlas");
                let atlas = server.get(handle).cloned().expect("the atlas");
                let pages = atlas.load_pages(&mut server, nadir_assets::Scope::Global);
                world
                    .resource_mut::<Clips>()
                    .add_atlas(&atlas, &pages)
                    .expect("the clips");
                let walk = world
                    .resource::<Clips>()
                    .find("sprites/hero/walk")
                    .expect("walk");
                Game {
                    page: pages[0],
                    walk,
                }
            };
            app = app.insert_resource(game);
            app.load_level("yard").expect("the yard");

            let mut device = Device::new(GpuSurface::Gl(&gl)).expect("a device");
            let config = RenderConfig {
                virtual_resolution: UVec2::new(32, 18),
            };
            let renderer = Renderer::new(&mut device, &config).expect("a renderer");
            let mut window = Editing {
                gl: Some(gl),
                seen: Arc::clone(&seen),
                files,
                first: None,
                step: 0,
                since: None,
                took: Vec::new(),
                started: Instant::now(),
                quiet: None,
            };
            app.run_loop(&mut window, Some(Graphics { renderer, device }))
                .expect("the frames draw");
            fs::remove_dir_all(&root).expect("remove the test's folder");

            let first = window.first.expect("the page loaded");
            assert!(first.reloads.started, "the hot reload started");
            for (step, took) in STEPS.iter().zip(&window.took) {
                nadir_core::log::info!("{}: seen after {} ms", step.name, took.as_millis());
            }
            let missed = STEPS.get(window.took.len()).map(|step| step.name);
            assert_eq!(missed, None, "an edit was not seen within {PATIENCE:?}");
            let reloads = seen.borrow().reloads;
            assert_eq!(reloads.atlases, 1, "{reloads:?}");
            assert_eq!(reloads.prefabs, 1, "{reloads:?}");
            assert_eq!(
                (reloads.levels, reloads.levels_refused),
                (4, 1),
                "{reloads:?}"
            );
            assert_eq!(
                (reloads.shaders, reloads.shaders_refused),
                (1, 1),
                "{reloads:?}"
            );
        }
    }

    /// A steady frame of 10,000 sprites allocates nothing (roadmap M3.5),
    /// now drawn from entities, over a level's tile layer, which the
    /// engine's `nadir::extract_level` draws (M5.10), with the hot reload
    /// watching its files and nothing changing (M5.17), and with strips
    /// that move in the world and one in the UI (M14.4), and with a world
    /// view in the UI (M15.5).
    #[cfg(feature = "dev")]
    mod steady_frames {
        use std::env;
        use std::fs;
        use std::hint::black_box;
        use std::path::PathBuf;
        use std::process;

        use nadir_assets::Handle;
        use nadir_codec::qoi::{self, Channels, ColorSpace, Header};
        use nadir_codec::{Limits, json, kbj};
        use nadir_core::{Color, Rect, Vec2};
        use nadir_platform::{
            AllocCounts, HeadlessGl, PlatformError, create_headless_gl, thread_alloc_counts,
        };
        use nadir_render::{
            SortMode, StripDraw, StripPoint, StripShape, Texture, ViewImage, ViewLayers, ViewSlot,
            WorldView,
        };

        use super::*;
        use crate::{Clip, ClipFrame, FrameAllocs, Playback};

        /// How many sprites walk about.
        const CROWD: usize = 10_000;
        /// How many trails go about with them.
        const TRAILS: usize = 4;
        /// The ground under them: a tile layer of 64 × 64 cells of 16
        /// pixels, so chunks of 32 × 32 cells, a quarter of them animated.
        /// Its four chunks meet at the view's center.
        const GROUND: u32 = 64;
        /// Frames before the counting starts: the textures are made at the
        /// end of the first frame after the workers decode them (the first
        /// frame, unless they are slow), the buffers grow in the frames
        /// after it, and the camera moves from the ground's first chunk to
        /// the view, where four meet, packing three more.
        const WARM_UP: usize = 10;
        /// The frame of the warm-up from which the camera is where four
        /// chunks meet.
        const MOVED: usize = 6;
        /// Frames counted.
        const COUNTED: usize = 100;
        /// The view, which the walkers stay inside.
        const VIEW: Vec2 = Vec2::new(480.0, 270.0);
        /// The world view's image, in the UI's corner: some hundred walkers
        /// over the corners of the four chunks.
        const CLOSE: UVec2 = UVec2::new(64, 48);

        /// The frames drawn so far, by which the camera moves.
        struct Ground(usize);

        /// The texture of the strips.
        struct Traced(Handle<Texture>);

        /// What each frame saw: the last frame's allocations and drawing,
        /// and the ticks so far. Room for every frame is made up front, and
        /// the test keeps it when the loop drops the app.
        struct Seen {
            frames: Vec<(AllocCounts, FrameStats, u64)>,
            ticks: u64,
            /// Whether the hot reload ran.
            reloading: bool,
        }

        type SharedSeen = Arc<SyncRefCell<Seen>>;

        /// The window: an offscreen context, if there is one. It notes the
        /// thread's heap use as each pump starts, and closes after the
        /// counted frames.
        struct Offscreen {
            gl: Option<HeadlessGl>,
            at_pumps: Vec<AllocCounts>,
        }

        impl EventSource for Offscreen {
            fn pump_events(&mut self, out: &mut Vec<Event>) {
                self.at_pumps.push(thread_alloc_counts());
                if self.at_pumps.len() > WARM_UP + COUNTED {
                    out.push(Event::CloseRequested);
                }
            }

            fn set_modal_frame_callback(&mut self, _callback: ModalCallback) {}

            fn gpu_surface(&self) -> Option<GpuSurface<'_>> {
                self.gl.as_ref().map(|gl| GpuSurface::Gl(gl))
            }

            fn window_size(&self) -> UVec2 {
                UVec2::new(960, 540)
            }
        }

        /// An offscreen context, or `None` where there is none and no
        /// renderer is asked for in `NADIR_EXPECT_GL_RENDERER`, as for the
        /// gfx and render tests: where `nadir-platform` cannot make one yet
        /// (macOS, until M2.7), or the driver has no OpenGL 3.3 core. Any
        /// other failure fails the test.
        pub(super) fn headless(expected: &str) -> Option<HeadlessGl> {
            match create_headless_gl() {
                Ok(gl) => Some(gl),
                Err(PlatformError::Unsupported | PlatformError::GlTooOld { .. })
                    if expected.is_empty() =>
                {
                    None
                }
                Err(error) => panic!(
                    "no offscreen OpenGL context: {error}. With libglvnd, Mesa can be chosen \
                     with __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json"
                ),
            }
        }

        /// Writes a texture of one color, opaque.
        fn write_texture(path: &PathBuf, size: u32, color: [u8; 4]) {
            let header = Header {
                width: size,
                height: size,
                channels: Channels::Rgba,
                color_space: ColorSpace::Srgb,
            };
            let pixels = color.repeat((size * size) as usize);
            let bytes = qoi::encode(&header, &pixels).expect("a valid image");
            fs::write(path, bytes).expect("write a texture");
        }

        /// Turns each walker back at the edges of the view, and faces it
        /// the way it goes.
        fn walk(world: &World, tick: &Tick) {
            let transforms = world.read::<Transform>();
            let mut velocities = world.write::<Velocity>();
            let mut facings = world.write::<Facing>();
            for (entity, velocity) in velocities.iter_mut() {
                let Some(transform) = transforms.get(entity) else {
                    continue;
                };
                let next = transform.position + velocity.0 * tick.dt;
                if !(8.0..=VIEW.x - 8.0).contains(&next.x) {
                    velocity.0.x = -velocity.0.x;
                }
                if !(16.0..=VIEW.y).contains(&next.y) {
                    velocity.0.y = -velocity.0.y;
                }
                if let Some(facing) = facings.get_mut(entity) {
                    *facing = facing_of(velocity.0);
                }
            }
            world.resource::<SharedSeen>().borrow_mut().ticks += 1;
        }

        fn facing_of(velocity: Vec2) -> Facing {
            if velocity.x < 0.0 {
                Facing::Left
            } else {
                Facing::Right
            }
        }

        fn move_camera(world: &World, _: &Frame) {
            let mut ground = world.resource_mut::<Ground>();
            let mut out = world.resource_mut::<RenderFrame>();
            // Over the first chunk only, then on the walkers, where four
            // chunks meet.
            out.camera.position = if ground.0 < MOVED {
                VIEW * 0.5 - Vec2::splat(256.0)
            } else {
                VIEW * 0.5
            };
            ground.0 += 1;
            // The middle of what the camera sees, but for the strips.
            let mut view = WorldView::new(out.camera, CLOSE);
            view.layers = ViewLayers::ALL.without(2);
            out.views.set(ViewSlot::B, view);
        }

        /// Draws three strips over the walkers, which move a fraction of a
        /// pixel each frame, so they snap anew, and in the UI a ring and
        /// the picture of the world view.
        fn trace(world: &World, _: &Frame) {
            let texture = world.resource::<Traced>().0;
            let shift = (world.resource::<Ground>().0 % 8) as f32 * 0.375;
            let mut out = world.resource_mut::<RenderFrame>();
            let mut draw = StripDraw::new(texture);
            draw.layer = 2;
            draw.sort = SortMode::Fixed(0);
            let point = |x: f32, y: f32, width: f32| {
                StripPoint::new(Vec2::new(x + shift, y), width, Color::WHITE, x / 100.0)
            };
            out.strips.push(
                draw,
                &[
                    point(20.0, 20.0, 3.0),
                    point(60.0, 30.0, 2.0),
                    point(100.0, 20.0, 0.0),
                ],
            );
            let white = Color::WHITE;
            let center = VIEW * 0.5 + Vec2::new(shift, 0.0);
            out.strips.shape(
                draw,
                StripShape::Circle {
                    center,
                    radius: 60.0,
                    width: 2.0,
                    color: white,
                },
            );
            let (start, end) = (0.5, 2.5);
            out.strips.shape(
                draw,
                StripShape::Arc {
                    center,
                    radius: 90.0,
                    start,
                    end,
                    width: 4.0,
                    color: white,
                },
            );
            let ring = StripShape::Ring {
                center: Vec2::new(20.0, 20.0),
                inner: 6.0,
                outer: 10.0,
                color: white,
            };
            out.ui.shape(StripDraw::new(texture), ring);
            let corner = Rect::from_min_size(Vec2::new(40.0, 8.0), CLOSE.as_vec2());
            out.ui.view_image(ViewImage::new(ViewSlot::B, corner));
        }

        /// Writes `json` as KBJ at `path`.
        pub(super) fn write_kbj(path: &std::path::Path, json: &str) {
            let value = json::parse(json, Limits::default()).expect("the test's JSON");
            let bytes = kbj::encode(&value, Limits::default()).expect("KBJ");
            fs::create_dir_all(path.parent().expect("a folder")).expect("make the folder");
            fs::write(path, bytes).expect("write the file");
        }

        /// Writes the ground as the level `ground`: a tile set of 2 × 2
        /// tiles of 16 pixels, the texture `ground.qoi`, and a layer of it,
        /// a quarter of its tiles animated, with its corner at `corner`.
        fn write_ground(assets: &std::path::Path, corner: Vec2) {
            write_kbj(
                &assets.join("ground.kbj"),
                r#"{ "version": 3, "pages": [ { "path": "ground.qoi", "w": 32, "h": 32 } ],
                     "sprites": [ { "name": "ground", "tiles": [16, 16],
                       "frames": [ { "page": 0, "x": 0, "y": 0, "w": 32, "h": 32,
                                     "ox": 0, "oy": 0, "sw": 32, "sh": 32 } ] } ] }"#,
            );
            let mut cells = Vec::new();
            for y in 0..GROUND {
                for x in 0..GROUND {
                    // Tile 1, animated, or tile 0.
                    cells.push(if (x + y) % 4 == 0 { "2" } else { "1" });
                }
            }
            let side = GROUND * 16;
            let level = format!(
                r#"{{ "version": 2, "size": [{side}, {side}], "background": [0, 0, 0],
                     "assets": ["ground.kbj"],
                     "tilesets": [ {{ "atlas": "ground.kbj", "sprite": "ground", "columns": 2, "rows": 2,
                                      "animations": [ {{ "tile": 1, "frames": 3, "ms": 100 }} ] }} ],
                     "layers": [ {{ "tileset": 0, "size": [{GROUND}, {GROUND}], "cell": 16,
                                    "origin": [{}, {}], "layer": 0, "depth": 0, "cells": [{}] }} ],
                     "tall": [], "entities": [] }}"#,
                corner.x as i32,
                corner.y as i32,
                cells.join(", ")
            );
            write_kbj(&assets.join("levels/ground.klvl"), &level);
        }

        fn probe(world: &World, _: &Frame) {
            let seen = world.resource::<SharedSeen>();
            let mut seen = seen.borrow_mut();
            let entry = (
                world.resource::<FrameAllocs>().0,
                *world.resource::<FrameStats>(),
                seen.ticks,
            );
            seen.frames.push(entry);
            seen.reloading = world.resource::<crate::hot_reload::Reloads>().started;
            // In a warm-up frame, a known allocation, which that frame's
            // count must show.
            if seen.frames.len() == 5 {
                drop(black_box(Box::new(5u64)));
            }
        }

        /// The scene's app, loading its textures from `assets`, and noting
        /// in `seen` what each frame sees.
        fn scene(assets: PathBuf, seen: &SharedSeen) -> App {
            let mut app = App::new(Config {
                assets,
                // Frames then sleep in the limiter, which the count covers.
                frame_rate_limit: Some(500),
                ..Config::default()
            })
            .insert_resource(Arc::clone(seen))
            .add_fixed_system(FixedStage::Gameplay, "walk", walk)
            .add_frame_system(FrameStage::Camera, "move_camera", move_camera)
            .add_frame_system(FrameStage::Ui, "trace", trace)
            .add_frame_system(FrameStage::Ui, "probe", probe);
            let walker = app.world().resource_mut::<AssetServer>().load("walker.qoi");
            app = app.insert_resource(Traced(walker));
            // Cell (32, 32), the corner of four chunks, at the view's center.
            write_ground(&app.config.assets, VIEW * 0.5 - Vec2::splat(512.0));
            app.load_level("ground").expect("the ground's level");
            // A walk of 4 frames, the quarters of the walker's texture. Clips
            // that play once, and the events they send, are in
            // `glue::tests::steady_animation`, whose frames are not timed by
            // the clock on the wall.
            let quarter = |index: u32| {
                let left = index as f32 * 0.25;
                let uv = Rect::new(Vec2::new(left, 0.0), Vec2::new(left + 0.25, 1.0));
                ClipFrame::new(walker, uv, 100 * MS)
            };
            let walk = app
                .world()
                .resource_mut::<Clips>()
                .add(Clip::new((0..4).map(quarter).collect(), Playback::Loop));
            let mut seed = 1u32;
            let mut random = move || {
                // A xorshift: the same walkers every run.
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed % 10_000) as f32 / 10_000.0
            };
            for index in 0..CROWD {
                let position = Vec2::new(
                    8.0 + random() * (VIEW.x - 16.0),
                    16.0 + random() * (VIEW.y - 16.0),
                );
                let velocity = Vec2::new(random() * 120.0 - 60.0, random() * 120.0 - 60.0);
                let mut sprite = Sprite::new(walker, Vec2::new(8.0, 16.0));
                sprite.layer = 1;
                if index % 4 == 0 {
                    sprite.color = Color::rgb(255, 200, 200);
                }
                let phase = 400 * MS * (index % 4) as u32 / 4;
                app.world_mut()
                    .spawn()
                    .with(Transform::at(position))
                    .with(Velocity(velocity))
                    .with(sprite)
                    .with(Animator::starting_at(walk, phase))
                    .with(facing_of(velocity));
            }
            // Trails with no sprite, drawn with the strips of `trace`, in
            // the same draw; their rings full from the start, so each is
            // as long from the first frame to the last.
            for index in 0..TRAILS {
                let position = Vec2::new(40.0 + 100.0 * index as f32, 100.0);
                let velocity = Vec2::new(45.0, 30.0);
                let mut draw = StripDraw::new(walker);
                draw.layer = 2;
                draw.sort = SortMode::Fixed(0);
                let mut trail = crate::Trail::new(draw, 6, 3.0, Color::WHITE);
                for age in (1..=7).rev() {
                    trail.record(position - velocity * (age as f32 / 60.0));
                }
                app.world_mut()
                    .spawn()
                    .with(Transform::at(position))
                    .with(Velocity(velocity))
                    .with(trail);
            }
            app.insert_resource(Ground(0))
        }

        #[test]
        fn a_steady_frame_of_10k_animated_sprites_and_a_tile_layer_allocates_nothing() {
            // The counter is the global allocator, so a known allocation
            // shows: a count of zero below means something.
            let start = thread_alloc_counts();
            drop(black_box(Box::new(0u64)));
            assert_eq!(thread_alloc_counts().since(start).allocations, 1);

            let assets = env::temp_dir().join(format!("nadir-engine-steady-{}", process::id()));
            fs::create_dir_all(&assets).expect("make the asset folder");
            write_texture(&assets.join("walker.qoi"), 8, [200, 120, 60, 255]);
            write_texture(&assets.join("ground.qoi"), 32, [90, 140, 70, 255]);
            let seen = Arc::new(SyncRefCell::new(Seen {
                frames: Vec::with_capacity(WARM_UP + COUNTED),
                ticks: 0,
                reloading: false,
            }));
            let app = scene(assets.clone(), &seen);

            let expected = env::var("NADIR_EXPECT_GL_RENDERER").unwrap_or_default();
            let mut window = Offscreen {
                gl: headless(&expected),
                at_pumps: Vec::with_capacity(WARM_UP + COUNTED + 2),
            };
            let graphics = window.gl.as_ref().map(|gl| {
                let mut device = Device::new(GpuSurface::Gl(gl)).expect("a device");
                let renderer = device.caps().renderer.clone();
                assert!(renderer.contains(&expected), "{renderer} is not {expected}");
                let config = RenderConfig {
                    virtual_resolution: VIEW.as_uvec2(),
                };
                let renderer = Renderer::new(&mut device, &config).expect("a renderer");
                Graphics { renderer, device }
            });
            let drawn = graphics.is_some();
            app.run_loop(&mut window, graphics)
                .expect("the frames draw");
            fs::remove_dir_all(&assets).expect("remove the asset folder");
            assert_eq!(
                seen.borrow().reloading,
                drawn,
                "the hot reload runs where it draws"
            );
            let seen = &seen.borrow().frames;

            // Frame f runs after pump f; `seen[f - 1]` is what frame f saw,
            // so `seen[f].0` is frame f's own count.
            let pumps = &window.at_pumps;
            assert_eq!(pumps.len(), WARM_UP + COUNTED + 1);
            assert_eq!(seen.len(), WARM_UP + COUNTED);

            // The counted frames: the loop between two pumps, from frame
            // WARM_UP + 1 to the last.
            let counted = pumps[WARM_UP + COUNTED].since(pumps[WARM_UP]);
            assert_eq!(
                counted,
                AllocCounts::default(),
                "the steady frames allocated"
            );
            let ticks = seen[WARM_UP + COUNTED - 1].2 - seen[WARM_UP].2;
            assert!(ticks > 0, "no tick ran in the counted frames");

            // `FrameAllocs` counts the same as the pumps, frame by frame,
            // warm-up included: the probe's allocation in frame 5, and with
            // a GPU, the first frame that draws the textures.
            for frame in 2..WARM_UP + COUNTED {
                let between_pumps = pumps[frame].since(pumps[frame - 1]);
                assert_eq!(seen[frame].0, between_pumps, "frame {frame}");
            }
            assert!(seen[5].0.allocations >= 1, "the probe's allocation");

            if drawn {
                // A frame makes the textures after it draws, so the first
                // to draw them all is the second at the soonest, in the
                // frames checked against the pumps above.
                let full = (1..WARM_UP)
                    .find(|&frame| seen[frame].1.sprites == CROWD as u32)
                    .expect("the sprites are drawn in the warm-up");
                assert!(full >= 2, "frame {full} drew the sprites");
                assert!(
                    seen[full].0.allocations > 0,
                    "the first full draw grows its lists"
                );
                // The sprites, then the strips, the trails' and `trace`'s,
                // in one draw each.
                let all = FrameStats {
                    sprites: CROWD as u32,
                    skipped: 0,
                    batches: 2,
                    tiles: 4 * 32 * 32,
                    chunks: 4,
                    texts: 0,
                    glyphs: 0,
                    culled_glyphs: 0,
                    skipped_texts: 0,
                    ui_sprites: 0,
                    ui_glyphs: 0,
                    ui_texts: 0,
                    // The ring, then the world view's picture.
                    ui_batches: 2,
                    particles: 0,
                    strips: 3 + TRAILS as u32,
                    ui_strips: 1,
                    ui_views: 1,
                    views: 1,
                    // The four chunks, then the walkers.
                    view_draws: 5,
                };
                assert_eq!(seen[WARM_UP].1, all, "drawn before the counting starts");
                assert_eq!(seen[WARM_UP + COUNTED - 1].1, all);
            }
        }
    }

    /// The profiler shows each drawn frame's GPU time (roadmap M7.9): the
    /// main loop times every render, and gives each time read back to the
    /// frame it was timed in.
    #[cfg(feature = "dev")]
    mod gpu_profile {
        use std::path::PathBuf;
        use std::{env, fs, process};

        use nadir_codec::Limits;
        use nadir_codec::json::{self, Value};
        use nadir_core::MouseButton;
        use nadir_platform::HeadlessGl;
        use nadir_render::UiDraw;

        use super::*;

        /// The frame whose click writes the trace.
        const FRAMES: u32 = 40;
        const SIZE: UVec2 = UVec2::new(640, 360);

        fn tap(key: Key) -> [Event; 2] {
            [true, false].map(|pressed| Event::Key {
                key,
                pressed,
                repeat: false,
            })
        }

        /// Where the profiler's "Write trace" button is: found by a frame
        /// of an app like the test's, with the profiler open.
        fn write_trace_button() -> Vec2 {
            let mut app = App::new(Config::default());
            *app.world_mut().resource_mut::<crate::WindowSize>() = crate::WindowSize(SIZE);
            app.update(Duration::ZERO, &tap(Key::F3));
            let frame = app.world().resource::<RenderFrame>();
            let at = frame.ui.iter().find_map(|(draw, _)| match draw {
                UiDraw::Text(draw, "Write trace") => Some(draw.position),
                _ => None,
            });
            at.expect("the button") + Vec2::new(2.0, 2.0)
        }

        /// The window: an offscreen context. It opens the profiler, clicks
        /// "Write trace" in frame `FRAMES`, and closes. At the start of each
        /// frame it waits for the GPU to finish the frame before, so that
        /// the GPU never falls behind, however busy the machine is.
        struct Profiling {
            gl: HeadlessGl,
            pumps: u32,
            button: Vec2,
        }

        impl EventSource for Profiling {
            fn pump_events(&mut self, out: &mut Vec<Event>) {
                self.gl.finish().expect("the GPU's work done");
                self.pumps += 1;
                if self.pumps == 1 {
                    out.extend(tap(Key::F3));
                } else if self.pumps == FRAMES {
                    out.push(Event::MouseMoved(self.button));
                    out.extend([true, false].map(|pressed| Event::MouseButton {
                        button: MouseButton::Left,
                        pressed,
                    }));
                } else if self.pumps > FRAMES {
                    out.push(Event::CloseRequested);
                }
            }

            fn set_modal_frame_callback(&mut self, _callback: ModalCallback) {}

            fn gpu_surface(&self) -> Option<GpuSurface<'_>> {
                Some(GpuSurface::Gl(&self.gl))
            }

            fn window_size(&self) -> UVec2 {
                SIZE
            }
        }

        /// A complete event of the trace: its track, name, start and end,
        /// and its frame's number, for a frame.
        #[derive(Debug)]
        struct Span {
            tid: i64,
            name: String,
            start: i64,
            end: i64,
            index: Option<i64>,
        }

        fn spans(text: &str) -> (Vec<(i64, String)>, Vec<Span>) {
            let value = json::parse(text, Limits::default()).expect("the trace parses");
            let events = value
                .get("traceEvents")
                .and_then(Value::as_array)
                .expect("its events");
            let (mut threads, mut spans) = (Vec::new(), Vec::new());
            for event in events {
                let int = |key: &str| event.get(key).and_then(Value::as_i64);
                let text =
                    |value: Option<&Value>| value.and_then(Value::as_str).map(str::to_string);
                let args = event.get("args");
                let tid = int("tid").expect("a track");
                match text(event.get("ph")).as_deref() {
                    Some("M") => {
                        let name = text(args.and_then(|args| args.get("name")));
                        threads.push((tid, name.expect("a thread's name")));
                    }
                    Some("X") => {
                        let start = int("ts").expect("a start");
                        spans.push(Span {
                            tid,
                            name: text(event.get("name")).expect("a name"),
                            start,
                            end: start + int("dur").expect("a length"),
                            index: args
                                .and_then(|args| args.get("index"))
                                .and_then(Value::as_i64),
                        });
                    }
                    other => panic!("an event of phase {other:?}"),
                }
            }
            (threads, spans)
        }

        #[test]
        fn the_loop_times_each_render_for_the_profiler_and_its_trace_has_a_gpu_track() {
            let expected = env::var("NADIR_EXPECT_GL_RENDERER").unwrap_or_default();
            let Some(gl) = super::steady_frames::headless(&expected) else {
                return;
            };
            let button = write_trace_button();
            let mut window = Profiling {
                gl,
                pumps: 0,
                button,
            };
            let mut device = Device::new(GpuSurface::Gl(&window.gl)).expect("a device");
            let renderer = device.caps().renderer.clone();
            assert!(renderer.contains(&expected), "{renderer} is not {expected}");
            if !device.caps().timer_queries {
                assert!(expected.is_empty(), "`{renderer}` has no timer queries");
                return;
            }
            let config = RenderConfig {
                virtual_resolution: Config::default().virtual_resolution,
            };
            let renderer = Renderer::new(&mut device, &config).expect("a renderer");
            let folder = env::temp_dir().join(format!("nadir-engine-gpu-trace-{}", process::id()));
            let _ = fs::remove_dir_all(&folder);
            let mut app = App::new(Config::default());
            app.debug.write_traces_in(folder.clone());
            app.run_loop(&mut window, Some(Graphics { renderer, device }))
                .expect("the frames draw");
            let files: Vec<PathBuf> = fs::read_dir(&folder)
                .expect("the trace's folder")
                .map(|entry| entry.expect("an entry").path())
                .collect();
            let [file] = &files[..] else {
                panic!("one trace: {files:?}");
            };
            let text = fs::read_to_string(file).expect("the trace");
            fs::remove_dir_all(&folder).expect("remove the folder");

            let (threads, spans) = spans(&text);
            assert_eq!(threads, [(1, "main".to_string()), (2, "gpu".to_string())]);
            let frames: Vec<&Span> = spans
                .iter()
                .filter(|span| span.tid == 1 && span.name == "frame")
                .collect();
            // Frames 0 to 38 were pushed when frame 39 wrote the trace.
            assert_eq!(frames.len(), FRAMES as usize - 1);
            let gpu: Vec<&Span> = spans.iter().filter(|span| span.tid == 2).collect();
            // Each timed frame, then its passes. The window waited for the
            // GPU each frame, so each render's times were read back two
            // renders later: every frame has them but the last two, whose
            // times were not read back yet, and on llvmpipe the first, which
            // it times at hours.
            assert!(gpu.len().is_multiple_of(3), "{gpu:?}");
            let untimed: Vec<i64> = frames
                .iter()
                .filter_map(|cpu| cpu.index)
                .filter(|&index| !gpu.iter().any(|span| span.index == Some(index)))
                .collect();
            let unread = [i64::from(FRAMES) - 3, i64::from(FRAMES) - 2];
            assert!(
                untimed == unread || untimed == [0, unread[0], unread[1]],
                "frames without a GPU time: {untimed:?}"
            );
            let mut free = 0;
            let mut last = None;
            for passes in gpu.chunks(3) {
                let [frame, world, output] = passes else {
                    unreachable!()
                };
                let names = [&frame.name, &world.name, &output.name].map(String::as_str);
                assert_eq!(names, ["frame", "world", "output"]);
                // The passes fill the frame, one after the other, after the
                // frame before on the GPU.
                assert_eq!((world.start, world.end), (frame.start, output.start));
                assert_eq!(output.end, frame.end);
                assert!(frame.start >= free, "{frame:?} starts before {free}");
                let index = frame.index.expect("a GPU frame's number");
                assert!(last < Some(index), "frame {index} after {last:?}");
                last = Some(index);
                // Each frame's GPU time is its own, placed from when its
                // drawing started: inside the frame on the processor, after
                // its update, so its passes start no sooner; and where the
                // frame before on the track had ended, then, before the
                // renderer's own scope.
                let cpu = frames
                    .iter()
                    .find(|cpu| cpu.index == Some(index))
                    .expect("its frame on the processor");
                let updated = spans
                    .iter()
                    .filter(|span| span.tid == 1 && span.name == "nadir::debug_ui")
                    .find(|span| cpu.start <= span.start && span.end <= cpu.end)
                    .expect("its debug UI's scope");
                assert!(frame.start >= updated.end, "{frame:?} before {updated:?}");
                if frame.start > free {
                    let render = spans
                        .iter()
                        .filter(|span| span.tid == 1 && span.name == "nadir::render")
                        .find(|span| cpu.start <= span.start && span.end <= cpu.end)
                        .expect("its render's scope");
                    assert!(frame.start <= render.start, "{frame:?} after {render:?}");
                }
                free = frame.end;
            }
        }
    }
}
