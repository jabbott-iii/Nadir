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

//! The Nadir game engine: [`App`] and its main loop, the engine's
//! components and systems, and the subsystems a game uses.
//!
//! [Nadir](https://github.com/jabbott-iii/Nadir) is a 2D engine for
//! top-down games on Windows, macOS and Linux, written in Rust with no
//! third-party crates. This crate is its facade, the one a game depends on:
//! its package is `nadir_engine`, and code names it `nadir`. It re-exports
//! the subsystems as modules, and [`prelude`] holds what most games use. A
//! game needs only this crate:
//!
//! ```no_run
//! use nadir::prelude::*;
//!
//! fn main() -> Result<(), nadir::Error> {
//!     App::new(Config::default())
//!         .add_fixed_system(FixedStage::Gameplay, "hello", |_, tick| {
//!             if tick.index == 0 {
//!                 nadir::log::info!("the first tick");
//!             }
//!         })
//!         .run()
//! }
//! ```
//!
//! This is version 0.5, and the API will change before 1.0. The engine
//! draws on Linux (X11) and Windows, and plays sound on Linux (ALSA) and
//! Windows (WASAPI). On macOS a game runs, but its window stays empty until
//! roadmap task M2.7, and it plays no sound until M6.5. Text is
//! drawn in the world
//! (`nadir::render::Font`, `RenderFrame::texts`), and on the window with
//! the UI's sprites (`RenderFrame::ui`); development builds show a
//! [debug UI](#the-debug-ui) of the game's own windows and the engine's
//! debug tools. On Linux and Windows, a game binds gamepads to its actions
//! as it binds keys; macOS has no pads yet (M8.3). Saves are
//! nadir-scene's (`nadir::scene`), not yet the `App`'s. The
//! [README](https://github.com/jabbott-iii/Nadir/blob/main/crates/engine/README.md)
//! is a guide to how the parts fit together, with a game that walks a hero
//! about a tile map.
//!
//! # The app and the main loop
//!
//! [`App`] holds the game's [`Config`], its world and its systems. A game
//! adds resources, actions and systems with its builder methods, sets its
//! world up through [`App::world_mut`], and calls [`App::run`], which opens
//! the log file, the window and the audio output and runs the main loop
//! until the window is closed. Each frame, the loop:
//!
//! 1. hands the window's [`Event`]s to [`Input`](input::Input);
//! 2. runs the ticks that are due, [`TICK_HZ`] to each second of the game's
//!    time, however fast the frames come: each latches the game's actions,
//!    then runs the tick stages;
//! 3. sets [`TickStats`] and [`SimLag`], and runs the frame stages, which
//!    fill the [`RenderFrame`](render::RenderFrame);
//! 4. draws it, and makes the assets that the workers have loaded.
//!
//! A frame counts for at most 250 ms of real time, and runs at most
//! [`MAX_TICKS_PER_FRAME`] ticks: after a stall the simulation falls behind
//! real time rather than running a burst of ticks, and [`SimLag`] says by how
//! much.
//!
//! - The resource [`SimSpeed`] is how fast the game runs, as a factor of real
//!   time, for speed buttons, or for a pause that leaves the world on the
//!   screen: at 2 twice as many ticks run, and at 0 none. The menus' ticks
//!   and the frames keep real time. The component [`TimeScale`] is how fast
//!   the time of one entity runs (roadmap M18.1, ADR-0139).
//! - The resource [`FastForward`] runs many ticks as fast as the machine can,
//!   for a new campaign that starts a year in: each frame spends a budget of
//!   its time on them, and still draws, so that a loading screen can show how
//!   far it is and offer to end it. The world after N of them is the same as
//!   after N ticks played with nothing pressed. A system starts one with
//!   [`FastForward::start`], and a test or a tool with [`App::fast_forward`]
//!   (M18.2, ADR-0142).
//! - [`App::update`] runs steps 1 to 3 without a window: tests, benchmarks
//!   and headless runs call it themselves.
//! - [`App::offscreen`] draws frames with no window: [`Offscreen::frame`]
//!   returns each frame's pixels, for recordings.
//! - [`Error`] is what ends [`App::run`], besides the window closing and
//!   the resource [`Quit`], which a system asks to end the game, from a
//!   main menu's Quit.
//! - The resource [`DisplaySettings`], fullscreen and vsync, is what a
//!   settings menu changes: [`App::run`] applies a change after the frame.
//!   So are the resources [`Volumes`], which [`App::update`] moves the
//!   buses to, and [`UiSettings`], the UI scale and the language.
//! - **The settings file**, `settings.jsonc` in the game's settings folder
//!   (on Linux `~/.config/<game>`), keeps those, the pads' deadzones, the
//!   game's bindings and the log's levels from one run to the next:
//!   [`App::run`] reads it as the game starts, and has a thread write it
//!   after each frame that changed one. Each setting the file gets wrong
//!   falls back to the game's default alone, with a warning, and what the
//!   file holds that the engine does not know is written back as it was.
//! - The resources [`WindowSize`] and [`VirtualResolution`] are the
//!   window's size and the virtual image's, which map the pointer to the
//!   UI's units.
//!
//! # The world, systems and stages
//!
//! The game's state is a [`World`](ecs::World) of entities, components and
//! resources, from [`ecs`]. Systems are plain functions: a
//! [`FixedSystem`](ecs::FixedSystem), `fn(&World, &Tick)`, runs in a
//! [`FixedStage`](ecs::FixedStage) of each tick, added with
//! [`App::add_fixed_system`]; a [`FrameSystem`](ecs::FrameSystem),
//! `fn(&World, &Frame)`, in a [`FrameStage`](ecs::FrameStage) of each
//! frame, added with [`App::add_frame_system`]. They run in stage order,
//! then in the order they were added, after the engine's own, which
//! [`App`] lists with the resources the engine adds.
//!
//! - [`App::insert_resource`] adds a resource; systems read it with
//!   [`World::resource`](ecs::World::resource) and write it with
//!   [`World::resource_mut`](ecs::World::resource_mut).
//! - A component implements [`Component`](ecs::Component), and is
//!   registered before use: with [`App::register_component`] if it is
//!   reflected (defined with [`scene::reflect_struct!`] and its siblings),
//!   or with [`World::register`](ecs::World::register).
//! - Systems spawn, despawn, add and remove through
//!   [`Commands`](ecs::Commands), which apply after the tick's stages or the
//!   frame's.
//! - [`App::add_event`] adds an event type, the resource
//!   [`Events`](ecs::Events): tick systems read a tick's events, and frame
//!   systems all those since the last frame.
//! - [`App::add_timers`] adds a type of key for [`Timers`], which schedule
//!   a game's work by tick, once or repeating, and pause with the game; the
//!   event [`TimerFired`] says when a timer comes due, and saves keep the
//!   timers.
//! - [`App::add_stats`] gives the game its [`stats`]: the component
//!   [`Stats`] keeps an entity's, with modifiers that may expire, and saves
//!   keep it.
//! - [`Jobs`], a resource of every app, runs work that takes longer than a
//!   tick in the background, and gives each result on a tick fixed when the
//!   job starts.
//!
//! # The engine's components
//!
//! | Component | What it is |
//! | :- | :- |
//! | [`Transform`] | Where an entity is, in world pixels, +Y down, and how far it is turned |
//! | [`Velocity`] | How fast it moves, in pixels a second: the engine moves it each tick |
//! | [`TimeScale`] | How fast its own time runs: 0.5 halves how far it moves, and slows its [`Animator`] by half |
//! | [`Collider`] | What it collides with, solid or a trigger, and what moves it |
//! | [`Hull`] | More colliders on it, the convex parts of an outline: a hit names the part |
//! | [`Sprite`] | What it looks like, drawn at its `Transform`, turned by it |
//! | [`Animator`] | Plays a [`Clip`] on its `Sprite` |
//! | [`Facing`] | Which way it faces: facing left mirrors its `Sprite` |
//! | [`Parent`] | Puts it at another entity's position, plus an offset that turns with that entity, and turns it with it |
//! | [`Player`] | A tag for the entity the player controls |
//! | [`Group`] | The part of the world it is in, which the game can stop or hide as a whole ("Groups", below) |
//! | [`SaveId`] | Its id in saves, nadir-scene's (roadmap M9.4): [`Saves`] saves only the entities that have one |
//! | [`PrevTransform`] | Where it was at the start of the last tick, for drawing between ticks: the engine keeps it |
//! | [`AudioListener`] | Where the game hears from, in place of the camera |
//! | [`AudioEmitter`] | A sound that plays at it, and follows it |
//! | [`MusicArea`] | A box whose music plays while the listener is in it |
//! | [`ParticleEmitter`] | Particles of an [`Emitter`] that it emits, from an offset that turns with it |
//! | [`Trail`] | Its last places, one a tick, drawn behind it as a strip that narrows and fades |
//! | [`Steering`] | The velocity its AI wants, which the engine turns aside from what is in its way and writes into its `Velocity` |
//!
//! [`Transform`], [`Velocity`], [`TimeScale`], [`Player`], [`Group`],
//! [`SaveId`], [`Facing`], [`Sprite`], [`Collider`], [`Hull`] and
//! [`Animator`] are reflected, so prefabs and levels can give them.
//! [`Parent`] is reflected too, but names another entity by its [`SaveId`],
//! so only a save can give one. Saves keep [`Transform`], [`Player`],
//! [`Facing`], [`Parent`], [`TimeScale`] and [`Group`] ("Saves", below).
//! [`AudioListener`], [`AudioEmitter`], [`MusicArea`], [`ParticleEmitter`],
//! [`Trail`] and [`Steering`] are not reflected, and [`PrevTransform`] is the engine's own, and is never in
//! data. A
//! [`Sprite`] is written with its texture's path, and a prefab may name a
//! frame of a cooked atlas instead, `{"atlas": "atlas/sprites.kbj",
//! "sprite": "sprites/hero", "frame": 0}`; a [`Collider`]'s layers by the
//! names [`App::collision_layers`] gives them, `["World", "People"]`, and a
//! [`Hull`] as `{"parts": [...]}` of colliders written so; an
//! [`Animator`] as its clip's name in the [`Clips`]. The world hash leaves
//! out what `nadir::animate` writes: a sprite's texture, uv, size, pivot
//! and `flip.x` (ADR-0038).
//!
//! # Prefabs
//!
//! A prefab is a set of component values, cooked from
//! `assets/data/prefabs/<name>.jsonc` to `data/prefabs/<name>.kbj`, that
//! may extend another. The [`PrefabLibrary`](scene::PrefabLibrary)
//! resource loads prefabs and their bases, and spawns entities of them;
//! [`loading_context`] gives it a reflect context with what the engine's
//! components need, the asset server, the clips and the collision layers,
//! and [`reflect_context`] one for writing them, as a hash or a save
//! does.
//!
//! # Levels
//!
//! The cook makes a level file, `levels/<name>.klvl`, of each level of an
//! LDtk project. [`App::load_level`] (or [`load_level`] on a world) loads
//! one in place of the last: its prefabs are read and checked before it
//! returns, its assets load in `Scope::Level`, its tall tiles and entities
//! spawn, its tile layers go into the [`TileLayers`](render::TileLayers)
//! and its grid into the [`Collisions`], and the engine draws its tile
//! layers each frame, its background the clear color. [`CurrentLevel`]
//! says what it made, and the next load removes it whole; a
//! [`LevelError`] says why one did not load (ADR-0038). Each of its
//! entities has a [`SaveId`], the id the cook made of its LDtk instance id,
//! from 2^62 up, which stays the same from one run to the next.
//! [`App::load_level_into`] loads one beside it, into a group of entities of
//! its own ("Groups", below).
//!
//! # Saves
//!
//! The resource [`Saves`] keeps the game's save slots, files in the game's
//! data folder that [`App::run`] gives it (on Linux
//! `~/.local/share/<game>/saves`). [`Saves::save`] and [`Saves::load`] ask,
//! from any system, and the engine makes the save or load after the tick,
//! or the frame stages, that asked, before the transition they queued
//! (roadmap M9.7, ADR-0078). One that an enter or exit system asks for comes
//! once its state or mode has changed, before the next tick:
//!
//! - A save writes each entity with a [`SaveId`], with its components of
//!   the types registered as saved ([`App::register_saved_component`]),
//!   each resource registered as saved ([`App::register_saved_resource`]),
//!   the game's mode, if it has any ([`App::add_mode`]), the level the world
//!   holds, and which groups are stopped or hidden, with their levels
//!   ([`Groups`]). A game gives the entities it spawns their ids from the
//!   [`SaveIds`] resource.
//! - A load goes to the loading of the save's level. Once the game enters
//!   `InGame` from it and its enter systems have run, the save replaces
//!   every entity with a [`SaveId`]: a level's entity is made of its
//!   prefab, the level's overrides and its saved components, and one the
//!   save lacks, one killed before the save, stays gone.
//! - While [`App::run`] runs, a thread writes the save's file and the game
//!   goes on, as a busy disk can take seconds (ADR-0141). `run` returns once
//!   every save is written.
//! - A [`SaveEvent`] says how each went: a load's comes in the next tick, and
//!   a save's in the first tick after its file is on the disk.
//!
//! # Game states
//!
//! The resource [`StateMachine`](scene::StateMachine) holds the game's
//! [`GameState`](scene::GameState): `Boot`, as it starts, `Loading` a
//! level, `MainMenu`, `InGame` or `Paused`. A system queues a transition
//! with [`StateMachine::set`](scene::StateMachine::set), and the engine
//! makes it between ticks, after the tick or the frame stages that queued
//! it, so a tick runs to its end in the state it started in (ADR-0067).
//!
//! - [`App::add_fixed_system_in`] and [`App::add_frame_system_in`] add a
//!   system that runs only in one kind of state, a
//!   [`StateKind`](scene::StateKind); a system added without one runs in
//!   every state.
//! - [`App::on_exit`] and [`App::on_enter`] add systems that run once as a
//!   kind of state is left or entered, with the
//!   [`Transition`](scene::Transition): the old state's exits, then the new
//!   state's enters. The first frame enters the state the game starts in.
//!   To start elsewhere, insert a `StateMachine::new(state)`. They may ask
//!   for another state, which comes before the next tick too.
//! - `Loading(level)` is the loading screen: no tick runs and the world is
//!   not drawn, while the game's frame systems of `StateKind::Loading` draw
//!   its screen. The level loads a frame after the screen first shows, in
//!   place of the last, and once its assets have loaded the game goes to
//!   `InGame` by itself. A level that does not load ends [`App::run`] with
//!   [`Error::Level`], after a dialog.
//! - `Paused` holds the world still: the ticks come, so that a pause menu's
//!   tick systems see the input, but the engine's steering, movement,
//!   parent offsets, triggers and navigation do not run, the frames' time,
//!   which animators and animated tiles follow, stands still, and the
//!   effects and the ambience are held ([`PausedBuses`]).
//!
//! ```
//! use std::time::Duration;
//!
//! use nadir::prelude::*;
//!
//! /// The hero's steps, which the pause leaves alone.
//! #[derive(Default)]
//! struct Steps(u32);
//!
//! let mut app = App::new(Config::default())
//!     .insert_resource(Steps::default())
//!     .insert_resource(StateMachine::new(GameState::InGame))
//!     .add_fixed_system_in(StateKind::InGame, FixedStage::Gameplay, "walk", |world, _| {
//!         world.resource_mut::<Steps>().0 += 1;
//!     })
//!     .on_enter(StateKind::Paused, "pause_menu", |_, transition: &Transition| {
//!         assert_eq!(transition.from, Some(GameState::InGame));
//!     });
//! let tick = Duration::from_nanos(16_666_667);
//! app.update(tick, &[]);
//! app.world().resource_mut::<StateMachine>().set(GameState::Paused);
//! app.update(tick, &[]);
//! assert_eq!(app.world().resource::<Steps>().0, 1);
//! ```
//!
//! # Modes
//!
//! A game that plays in more than one way, such as on a campaign map and in
//! battles, has modes of its own inside `InGame` and `Paused` (ADR-0143): the
//! variants of an enum made with
//! [`reflect_enum!`](scene::reflect_enum), which [`App::add_mode`] takes the
//! first of. The resource [`Modes`] holds the mode, and [`Modes::set`] asks
//! for another, which the engine changes to between ticks, after the state's
//! transition.
//!
//! - [`App::add_fixed_system_in_mode`] and [`App::add_frame_system_in_mode`]
//!   add a system that runs only in one mode. A pause stops the first sort
//!   and not the second, so that what a mode draws stays behind a pause menu.
//! - [`App::on_exit_mode`] and [`App::on_enter_mode`] add systems that run
//!   once as a mode is left or entered, with the [`ModeChange`]: the old
//!   mode's exits, then the new mode's enters.
//! - Each play starts in the first mode: after the main menu, and in each
//!   level. A system that sets a mode in the same tick as
//!   `Loading(level)` chooses another for that level.
//! - A save keeps the mode, so a game saved in a battle loads into it. The
//!   [`ModeChange::restored`] of its enter systems is true then, as what they
//!   would spawn is in the save.
//! - A change of mode ends a [`FastForward`], so that a battle starts in real
//!   time.
//! - The systems that run as a mode or a state is entered or left may ask for
//!   another mode or state, a level for a group ("Groups", below), a save or a
//!   load. The engine makes it before the next tick, so a replay meets it at
//!   the same tick, whatever its frames.
//!   After 32 changes in a row, as where two modes ask for each other, it logs
//!   a warning, and leaves the next until after another tick or the end of the
//!   frame.
//!
//! # Groups
//!
//! A part of the world can sleep while the rest goes on, as a campaign map does
//! while one of its battles is fought (roadmap M18.4, ADR-0144):
//!
//! - The component [`Group`] says which of 65,536 groups an entity is in. One
//!   without it is in its [`Parent`]'s, or else in the main one,
//!   [`Group::MAIN`].
//! - The resource [`Groups`] stops a group ([`Groups::stop`]), hides it
//!   ([`Groups::hide`]), or both ([`Groups::sleep`]), and wakes it as it was.
//!   Its docs say what each means for every part of the engine.
//! - A game's own systems ask [`EntityGroups`] whether an entity's group runs,
//!   and whether it is drawn.
//! - [`App::load_level_into`] loads a level into a group, beside those of the
//!   other groups, and [`App::unload_group`] removes a group whole. Systems
//!   ask for the same with [`Groups::load_level_into`] and [`Groups::unload`].
//!   [`CurrentLevel::in_group`] has what the level of a group made.
//!
//! # Collision
//!
//! [`Collisions`] is the resource of the colliders, which the engine
//! rebuilds and moves each tick: systems query its
//! [`world`](Collisions::world), a [`CollisionWorld`](collision::CollisionWorld),
//! and turn the collider indices it gives into entities with
//! [`Collisions::entity`], and into the part of the entity they are with
//! [`Collisions::part`]: 0 for its [`Collider`], and 1 and up for the parts
//! of its [`Hull`]. Its tile grid, [`Collisions::set_grid`], is how
//! tiles collide: each group of entities can have one, and one is in use at a
//! time. [`TriggerEnter`] and [`TriggerExit`] are the events of
//! colliders that start and stop overlapping a trigger. [`collision`] has
//! the shapes, the layers and the queries. [`Collider::from_atlas`] and
//! [`Hull::from_atlas`] make colliders of a shape named on a cooked sprite,
//! and [`AtlasSprite::point`](render::AtlasSprite::point) finds a point
//! named on one, such as the muzzle of a gun.
//!
//! [`Navigation`] is the resource of paths: a system asks it for a path for
//! an entity, and the engine searches the tile grid, or a grid the game
//! gives it, each tick, within a budget of expansions, so that the path is
//! there by the next tick, or, if the budget runs out first, a tick or more
//! later. A crowd heading to one place follows a
//! [`FlowField`](collision::FlowField) instead. One made with
//! [`Navigation::in_background`] searches each path in a background job.
//!
//! A [`Steering`] entity keeps clear of the others as it moves: a game's
//! AI writes the velocity it wants, with [`collision`]'s behaviors such as
//! [`arrive`](collision::arrive) and [`pursue`](collision::pursue), and the
//! engine, before it moves anything, turns that aside from the entity's
//! neighbors and from the danger zones of the [`Dangers`] resource, and
//! writes it into its [`Velocity`] (roadmap M14.6, ADR-0126).
//!
//! # Animation
//!
//! A [`Clip`] is a list of [`ClipFrame`]s, each a region of a texture shown
//! for a time, maybe with its own [`Placement`]. It loops or plays once
//! ([`Playback`]). The resource [`Clips`] keeps the clips by handle and
//! name, and [`Clips::add_atlas`] adds a cooked atlas's, from Aseprite's
//! tags, and a clip of its first frame for each sprite with no tags. An
//! [`Animator`] plays one on its entity's [`Sprite`], and sends
//! [`AnimationFinished`] when a clip that plays once ends. [`ClipError`]
//! says why a clip could not be made or added.
//!
//! # Particles and trails
//!
//! An [`Emitter`] is a particle emitter file, which the cook makes from a
//! JSON one: how many particles live at once, at what rate or in what
//! bursts they are born, and how they move, grow and fade, with the clip
//! they show. A [`ParticleEmitter`] emits on its entity, from an offset
//! that turns with it; [`Particles::burst`] plays an emitter's bursts once,
//! at a place. The particles are only for show: they run in the frames,
//! on random numbers of their own, and are never saved or hashed, so a
//! replay matches with them on. The resource [`Particles`] caps the
//! particles alive at once at 20,000, and counts those it refuses.
//!
//! A [`Trail`] keeps its entity's last places, one a tick, up to
//! [`MAX_TRAIL_TICKS`], and draws them each frame as one of render's strips,
//! from where the entity is drawn back to the oldest, narrowing and fading
//! to nothing (roadmap M14.5, ADR-0125). Like the particles, trails are
//! added in code and never saved or hashed.
//!
//! # Sound
//!
//! The resource [`Audio`](audio::Audio), from [`audio`], is the game's
//! handle on the mixer: it plays a [`Sound`](audio::Sound), cooked to a
//! `.kpcm` or `.qoa` file, on a [`Bus`](audio::Bus), at a position in the
//! world or not, and crossfades from one [`Music`](audio::Music) track to
//! another. [`Config::volumes`] sets each bus's volume as the game starts
//! ([`Volumes`]). [`App::run`] opens the audio output with it, while
//! [`App::update`] and [`App::offscreen`] play nothing, and
//! [`App::take_mixer`] hands a test the mixer to render itself.
//!
//! The engine's `nadir::sound` plays the world's sound each frame. An
//! [`AudioEmitter`] plays its sound at its entity, panned and fading by
//! where it is from the listener: the first [`AudioListener`], or else the
//! camera. When the listener comes into a [`MusicArea`], the music
//! crossfades to its track, and [`AudioState`] says whose track was sent
//! last. An emitter and an area wait for what they play to load; a sound
//! played once as something happens, a footstep say, is lost if it has
//! not loaded, so load it first with
//! [`AssetServer::load_now`](assets::AssetServer::load_now).
//!
//! While the world stands still, at a [`SimSpeed`] of 0 or in a pause, the
//! engine holds the effects and the ambience: they fall silent, and go on
//! from there once the world does. The music and the interface's sounds play
//! on. It holds them during a [`FastForward`] too. The resource
//! [`PausedBuses`] chooses other buses (M18.2, ADR-0142).
//!
//! # Input, drawing and assets
//!
//! - [`input`]: the game's actions. An [`ActionSet`](input::ActionSet)
//!   names them, an [`ActionMap`](input::ActionMap) binds keys and mouse
//!   buttons to them, and [`App::add_actions`] adds both; tick systems read
//!   the resource [`ActionState`](input::ActionState).
//! - Button prompts: the resource [`Gamepads`] gives the family of each
//!   gamepad connected ([`GamepadFamily`]: Xbox, PlayStation, Nintendo or
//!   another), and the asset [`ButtonPrompts`], from the cooked table
//!   [`ButtonPrompts::PATH`], what each family prints on each button,
//!   trigger and stick. With [`Input::active_device`](input::Input::active_device),
//!   a game shows "A" on an Xbox pad, "✕" on a PlayStation one.
//! - [`render`]: the resource [`RenderFrame`](render::RenderFrame), with
//!   its [`Camera2D`](render::Camera2D), which frame systems fill and the
//!   loop draws; the resource [`TileLayers`](render::TileLayers), whose
//!   layers a frame names in [`RenderFrame::tile_layers`](render::RenderFrame::tile_layers);
//!   the texts a frame draws in the world, in
//!   [`RenderFrame::texts`](render::RenderFrame::texts); the UI it draws on
//!   the window, in [`RenderFrame::ui`](render::RenderFrame::ui); and the
//!   [`Texture`](render::Texture), [`Atlas`](render::Atlas) and
//!   [`Font`](render::Font) assets.
//! - [`assets`]: the resource [`AssetServer`](assets::AssetServer), which
//!   loads from [`Config::assets`] on worker threads, and frees assets by
//!   [`Scope`](assets::Scope).
//!
//! # Menus
//!
//! [`menu`] is a kit for a game's menus (roadmap M9.2, ADR-0076): a column
//! of buttons, sliders, toggles and rows naming a binding, whose focus the
//! keys, a gamepad or the mouse moves. A tick system reads a
//! [`MenuInput`](menu::MenuInput) from the game's own actions, named in a
//! [`MenuActions`](menu::MenuActions), and lists a page's items on the
//! [`Menu`](menu::Menu) of the page, each call saying what the player did
//! to it; a frame system draws the last tick's items into
//! [`RenderFrame::ui`](render::RenderFrame::ui). A controls menu rebinds
//! an action to the next press with
//! [`Input::begin_rebind`](input::Input::begin_rebind). The sandbox's
//! menus, on the game states, are a whole example
//! (`games/sandbox/src/menus.rs`).
//!
//! [`ui`] is the game UI toolkit the menu kit grows into (roadmap M15,
//! ADR-0127): a [`Layout`](ui::Layout) of rows, columns, grids and
//! overlays, done in one pass, with anchors to the screen's edges or to
//! world points, and a focus that moves to the nearest widget in the
//! pressed direction. The menu kit lays its column out with it. Its
//! widgets, a [`Ui`](ui::Ui) of the game's, run in a tick system on
//! [`read_ui_input`]'s input. One of them,
//! [`UiPass::world_view`](ui::UiPass::world_view), shows the picture of a
//! second camera on the world, such as a minimap's, which a system of the
//! frame's `Camera` stage sets in the frame's
//! [`RenderFrame::views`](render::RenderFrame::views). The pointer is not in replays, so what a
//! click or a drop changes in the game, such as an item moved from one
//! slot to another, reaches it as a [`PlayerCommand`] sent through
//! [`PlayerCommands`], which a replay records (ADR-0130).
//!
//! A [`UiTheme`] is a UI style file, which the cook makes from a `.jsonc`
//! below `data/ui/`: the font, frames, sizes and colors of the toolkit's
//! [`UiStyle`](ui::UiStyle), and of the menu kit's
//! [`MenuStyle`](menu::MenuStyle::of) (ADR-0131).
//!
//! # Hot reload
//!
//! With the `dev` feature, [`App::run`] reloads the files that change while
//! the game runs, such as those `cargo xtask cook --watch` cooks again, and
//! nadir-render's shaders, from its `shaders/` folder
//! ([`SHADER_DIR`](render::SHADER_DIR)). Watchers look at the files' times
//! of change every 250 ms, and an edit is drawn a frame or two after it is
//! seen; a shader edited before the loop starts is seen at its next save.
//! The handles the game holds stay good (ADR-0043):
//!
//! - a texture's handle draws its new texels;
//! - an atlas's clips are replaced by name under their handles, so its
//!   animators play the new frames on from their time;
//! - a prefab is replaced in the [`PrefabLibrary`](scene::PrefabLibrary)
//!   under its name;
//! - the current level is made again from its files, behind the handles of
//!   its assets, tile layers and clips, once its file, an atlas or a prefab
//!   changed; its entities are spawned anew;
//! - a program is rebuilt from its shader files;
//! - a particle emitter's pools start anew from its new file, and its
//!   particles show the clips of their atlas's new frames;
//! - a [`UiTheme`] gives the style its new file describes, with the font
//!   and the atlas it names loaded.
//!
//! A file that fails to load, a level that cannot be made again, or shaders
//! that do not compile or fit their program are logged, and what they
//! would replace stays. Each reload is logged with its time. What the game
//! copied out of an asset, such as an atlas's regions into its own sprites,
//! and the entities it spawned of prefabs itself, do not change.
//! [`App::offscreen`] and [`App::update`] never reload, so recordings stay
//! the same, and builds without `dev` hold none of the reload.
//!
//! # The debug UI
//!
//! With the `dev` feature, a game adds windows of its own to a debug UI
//! with `App::add_debug_window`, each shown and hidden by a key, and fills
//! them each frame with the widgets of `nadir::debug`, the `nadir-debug`
//! crate: labels, buttons, checkboxes, sliders, text fields, lists, trees,
//! plots. They are drawn over the game's UI in the engine's own pixel
//! font; they drag, collapse, resize and scroll; while one has the
//! pointer, or one of their text fields the keys, the game's actions do not
//! see them; and [`App::run`] keeps their places in `debug_ui.jsonc` in the
//! game's settings folder.
//! The engine's own windows are the stats overlay (F1), the inspector (F2),
//! the profiler (F3), the debug drawing (F4), whose overlays draw over
//! the world, their lines a pixel of the window wide, and the console (the backtick), which runs the engine's commands
//! and those a game adds with `App::add_console_command`. F5 pauses the
//! game's time and runs it again, F6 steps it a tick, and F7 and Shift+F7
//! scale it, a label at the top-right saying so. They act on top of the
//! game's own [`SimSpeed`], and never change it, and F5 holds the sound of
//! the [`PausedBuses`] too. A game adds overlays of
//! its own to F4's window with `App::add_debug_overlay`, and its systems
//! draw lines, arrows, circles, arcs, rectangles and texts in them, in the
//! world or on the screen, for a frame or a number of ticks, through the
//! resource `DebugDraw`.
//!
//! ```
//! # #[cfg(feature = "dev")]
//! # {
//! use nadir::prelude::*;
//!
//! /// A note the developer types in.
//! #[derive(Default)]
//! struct Note(String);
//!
//! let app = App::new(Config::default())
//!     .insert_resource(Note::default())
//!     .add_debug_window(
//!         Key::F8,
//!         "Notes",
//!         Rect::new(Vec2::new(16.0, 16.0), Vec2::new(216.0, 116.0)),
//!         |world, ui| {
//!             ui.text_input("Note", &mut world.resource_mut::<Note>().0);
//!             let ticks = world.resource::<TickStats>().ticks;
//!             ui.label(format_args!("{ticks} ticks this frame"));
//!         },
//!     );
//! # let _ = app;
//! # }
//! ```
//!
//! # Replays and determinism
//!
//! [`App::play_replay`] plays a recording of the game's actions, made with
//! an [`InputRecorder`](input::InputRecorder), in place of the live input,
//! and the resource [`Replay`] says how far it got. A game whose UI sends
//! [`PlayerCommands`] records each tick's after its actions, with
//! [`InputRecorder::with_commands`](input::InputRecorder::with_commands),
//! and the replay sends them in place of the live ones. [`world_hash`] and
//! [`App::world_hash`] hash the reflected components, so that a test can
//! check that a replay reaches the same world, tick after tick.
//!
//! # The modules
//!
//! | Module | Crate | What it holds |
//! | :- | :- | :- |
//! | [`assets`] | `nadir-assets` | Handles, the asset server, sources and scopes |
//! | [`audio`] | `nadir-audio` | Sounds, music, the mixer, its buses and voices |
//! | [`collision`] | `nadir-collision` | Shapes, layers, the tile grid, move-and-slide, triggers, queries |
//! | [`ecs`] | `nadir-ecs` | The world, components, resources, events, commands, the schedule |
//! | [`input`] | `nadir-input` | Actions, bindings, their state, rebinding, replays |
//! | [`menu`] | this crate | The menu kit: pages of buttons, sliders, toggles and bindings |
//! | [`render`] | `nadir-render` | The frame to draw, sprites, tiles, the camera, textures, atlases |
//! | [`scene`] | `nadir-scene` | Reflection: the macros that define reflected types, and the type registry; prefabs, levels, data files and game states |
//! | [`stats`] | `nadir-stats` | Stats and modifiers: the table of a game's stats, stacking groups, and where a value comes from |
//! | [`ui`] | `nadir-ui` | The game UI toolkit: ids, containers laid out in one pass, anchors, focus by direction, and widgets |
//! | [`log`] | `nadir-core` | The log macros, `error!` to `trace!` |
//! | [`cli`] | `nadir-core` | A small parser of command lines |
//!
//! [`Vec2`](prelude::Vec2), [`IVec2`](prelude::IVec2), [`UVec2`](prelude::UVec2),
//! [`Rect`](prelude::Rect), [`Color`](prelude::Color), [`Key`](prelude::Key),
//! [`MouseButton`](prelude::MouseButton), [`Pcg32`](prelude::Pcg32) and the
//! time types [`Tick`](prelude::Tick), [`Frame`](prelude::Frame) and
//! [`Stopwatch`](prelude::Stopwatch) are in the [`prelude`]; the rest of
//! `nadir-core`, such as its matrices and linear colors, is a dependency
//! of its own. The OS
//! layer, the GPU layer and the codecs are the engine's own, and a game
//! does not use them, except for the window's [`Event`]s, which
//! [`App::update`] takes, and the gamepads' [`GamepadId`] and
//! [`GamepadFamily`].
//!
//! # Examples
//!
//! A frame of one tick moves an entity by its velocity, with no window:
//!
//! ```
//! use std::time::Duration;
//!
//! use nadir::prelude::*;
//!
//! let mut app = App::new(Config::default());
//! let ball = app
//!     .world_mut()
//!     .spawn()
//!     .with(Transform::at(Vec2::ZERO))
//!     .with(Velocity(Vec2::new(60.0, 0.0)))
//!     .id();
//! // 1/60 of a second, rounded up to the nanosecond: one tick.
//! app.update(Duration::from_nanos(16_666_667), &[]);
//! let at = app.world().read::<Transform>().get(ball).map(|it| it.position);
//! assert_eq!(at, Some(Vec2::new(1.0, 0.0)));
//! ```
//!
//! A trigger counts who steps on it, in a tick system after the engine's
//! `nadir::triggers`:
//!
//! ```
//! use std::time::Duration;
//!
//! use nadir::prelude::*;
//!
//! /// How many times something stepped on the plate.
//! #[derive(Default)]
//! struct Steps(usize);
//!
//! fn count_steps(world: &World, _tick: &Tick) {
//!     let entered = world.resource::<Events<TriggerEnter>>().tick_events().len();
//!     world.resource_mut::<Steps>().0 += entered;
//! }
//!
//! let mut app = App::new(Config::default())
//!     .insert_resource(Steps::default())
//!     .add_fixed_system(FixedStage::PostMovement, "count_steps", count_steps);
//! let world = app.world_mut();
//! // A plate 8 pixels across at x = 20.
//! world
//!     .spawn()
//!     .with(Transform::at(Vec2::new(20.0, 0.0)))
//!     .with(Collider::trigger(Shape::Aabb { half: Vec2::splat(4.0) }));
//! // Someone who walks right across it, at 2 pixels a tick.
//! world
//!     .spawn()
//!     .with(Transform::at(Vec2::ZERO))
//!     .with(Velocity(Vec2::new(120.0, 0.0)))
//!     .with(Collider::solid(Shape::Aabb { half: Vec2::splat(2.0) }));
//! for _ in 0..30 {
//!     app.update(Duration::from_nanos(16_666_667), &[]);
//! }
//! assert_eq!(app.world().resource::<Steps>().0, 1);
//! ```
//!
//! An animator shows the frame of its clip that the simulated time has
//! reached. The texture need not have loaded: the clip writes its regions
//! into the sprite all the same.
//!
//! ```
//! use std::time::Duration;
//!
//! use nadir::prelude::*;
//!
//! let mut app = App::new(Config::default());
//! let world = app.world_mut();
//! let sheet = world.resource_mut::<AssetServer>().load::<Texture>("hero.qoi");
//! // The sheet's left and right halves, 100 ms each, over and over.
//! let half = |x: f32| {
//!     let uv = Rect::new(Vec2::new(x, 0.0), Vec2::new(x + 0.5, 1.0));
//!     ClipFrame::new(sheet, uv, Duration::from_millis(100))
//! };
//! let clip = Clip::new(vec![half(0.0), half(0.5)], Playback::Loop);
//! let walk = world.resource_mut::<Clips>().add(clip);
//! let hero = world
//!     .spawn()
//!     .with(Transform::at(Vec2::ZERO))
//!     .with(Sprite::new(sheet, Vec2::new(16.0, 16.0)))
//!     .with(Animator::new(walk))
//!     .id();
//! // 9 ticks, 150 ms: the second frame shows.
//! for _ in 0..9 {
//!     app.update(Duration::from_nanos(16_666_667), &[]);
//! }
//! let uv = app.world().read::<Sprite>().get(hero).map(|it| it.uv.min.x);
//! assert_eq!(uv, Some(0.5));
//! ```
//!
//! # Using it well
//!
//! - **Threads.** The world, the systems, the window and the GPU all live
//!   on the thread that runs the app, and systems run one at a time, unless
//!   [`Config::schedule`] chooses the parallel schedule: then the workers run
//!   systems too, at the same time when the types they declare
//!   ([`App::add_fixed_system_with`]) don't overlap. A
//!   system may split a heavy loop across the workers of the resource
//!   [`JobPool`](jobs::JobPool), with the same result for any number of
//!   them. [`Config::threads`] sets how many there are, none by default,
//!   and the engine shares the steering of 128 entities or more with them,
//!   and the searches of 1,000 triggers or more. They also run the
//!   background jobs a system starts through [`Jobs`], for work that takes
//!   longer than a tick, each of whose results lands on a tick fixed when it
//!   starts. The asset server reads and
//!   decodes files on 1 to 4 worker threads of its own, the mixer runs
//!   on the audio output's thread, which [`Audio`](audio::Audio)'s commands
//!   reach through a queue, and a thread of [`App::run`]'s writes the saves
//!   and the settings file. Call [`App::run`] on the main thread: macOS
//!   opens windows only there.
//! - **What a world holds.** Components, resources, events, timer keys,
//!   player commands and action sets are `Send` and `Sync`, so that threads
//!   can share the world. One that holds an `Rc` or a `Cell` doesn't
//!   compile: hold an `Arc`, an atomic or a `Mutex` instead.
//! - **Borrows.** Storages and resources are borrowed at run time. A system
//!   that borrows one mutably while it is borrowed panics, with the
//!   system's name and the type.
//! - **Determinism.** Ticks have a fixed length, and the clock counts
//!   frames' lengths exactly, so the same frames give the same ticks. Keep
//!   gameplay in tick systems. What frames set, such as an
//!   [`Animator`]'s time, whether an asset has loaded, the tick in which a
//!   save's [`SaveEvent`] comes, and the pointer and the wheel differ from
//!   run to run: [`world_hash`] gives the conditions under which a replay
//!   reproduces the world.
//! - **Assets.** Loads finish only in drawn frames, so [`App::update`]
//!   finishes none, and a tick system must not depend on whether an asset
//!   has loaded. Before the window opens there is no GPU device, so only
//!   assets that need none, such as an [`Atlas`](render::Atlas), can be
//!   made then, with [`AssetServer::load_now`](assets::AssetServer::load_now).
//! - **Allocation.** The engine's own systems and drawing do not allocate in
//!   a steady frame: its tests count a frame of 10,000 animated sprites and
//!   a tile layer with the `dev` feature's counter. Systems are function
//!   pointers; keep their buffers in resources and reuse them.
//! - **Errors and logs.** [`App::run`] logs an [`Error`] and shows it to the
//!   player before it returns it: on standard error on Linux, and in a
//!   message box on Windows or an alert on macOS. The [`log`] macros write to standard
//!   error, and [`App::run`] also writes the log to `nadir.log` in the
//!   game's logs folder, named by [`Config::studio`] and [`Config::game`].
//!   While it runs, threads do that writing, so that a busy disk never holds
//!   up the game; a game that is killed can lose its last lines, and so can
//!   one that calls [`std::process::exit`] without [`log::flush`] before it.
//!   From [`App::run`] on, each of a run's first 8 panics writes a crash
//!   report into `crashes` in the game's data folder, which the player is
//!   told of when it ends the game and again at the next launch
//!   ([`App::run`]). On Windows, a crash that no panic reports, such as a
//!   stack overflow, writes a crash dump there, which the next launch
//!   tells of too.
//! - **Platforms.** On Linux the engine needs X11, or XWayland, and OpenGL
//!   3.3, which it loads at run time, and plays sound through ALSA's
//!   `libasound.so.2`, loaded at run time too: without it the game is
//!   silent. On Windows and macOS it has no OpenGL context yet:
//!   [`App::run`] logs that and runs the game without drawing, and so
//!   without reloading, and [`App::offscreen`] fails; nor has it audio
//!   output, so the game is silent there.
//!
//! # Features
//!
//! - `dev`: development builds. The assets are the loose files of
//!   [`Config::assets`], not the cook's pack there, which builds without
//!   `dev` read when it is there (ADR-0041). A texture that failed to load
//!   shows a placeholder rather than nothing, and the global allocator counts
//!   allocations: the resource `FrameAllocs` holds the last frame's, and
//!   `thread_alloc_counts` and `process_alloc_counts` give the counts so
//!   far, as `AllocCounts`. No other crate in the program may then declare
//!   a `#[global_allocator]`. [`App::run`] reloads what changes while it
//!   runs ("Hot reload", above), and the game's debug windows show ("The
//!   debug UI", above), with `nadir::debug`, `App::add_debug_window` and
//!   `DebugWindow`. Turn it on from a feature of the game,
//!   never from a normal dependency, so that release builds leave it out.
//! - `diagnostics`: demo builds, which a studio runs (ADR-0113). They are
//!   release builds, but that a texture that failed to load shows its
//!   placeholder, and the global allocator counts allocations, as with
//!   `dev`. [`App::run`] sends the engine's checks, each second's metrics
//!   and the log's records to the studio on the game's standard output, and
//!   reads the studio's settings from its standard input: the module
//!   `nadir::diagnostics`, with `App::add_diagnostic` for the game's own
//!   checks and `App::connect_diagnostics` for a channel of a test's or a
//!   tool's. [`App::new`] reads the assets from the folder in the
//!   environment variable `NADIR_ASSETS`, when it is set, in place of
//!   [`Config::assets`]: the studio points it at the project's cooked
//!   files (ADR-0114). Turn it on from a feature of the game, as `dev`.

// The README's examples are compiled as doc tests too.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

/// Whether a failed asset shows its placeholder: in development builds
/// (`dev`) and demo builds (`diagnostics`, ADR-0113). A release build shows
/// nothing in its place.
pub(crate) const PLACEHOLDERS: bool = cfg!(any(feature = "dev", feature = "diagnostics"));

mod animation;
mod app;
mod background;
mod collisions;
mod components;
mod crash;
#[cfg(feature = "dev")]
mod debug_draw;
#[cfg(feature = "dev")]
mod debug_ui;
#[cfg(feature = "diagnostics")]
pub mod diagnostics;
mod disk;
mod display;
mod entity_stats;
mod error;
mod fast_forward;
#[cfg(feature = "dev")]
mod frame_allocs;
mod gamepads;
mod glue;
mod groups;
mod held_sound;
#[cfg(feature = "dev")]
mod hot_reload;
mod level;
mod limiter;
mod log_file;
pub mod menu;
mod modes;
mod navigation;
mod pack;
mod particles;
mod player_commands;
mod quote;
mod reflected;
mod regular_file;
mod replay;
mod saves;
mod schedule;
mod settings;
mod sound;
mod speed;
mod states;
mod steering;
#[cfg(test)]
mod sync_cells;
mod tick_stats;
mod timers;
mod trails;
mod ui_input;
mod ui_theme;
mod window_size;

pub use nadir_core::{cli, jobs, log};
#[cfg(feature = "dev")]
pub use nadir_debug as debug;
pub use nadir_gfx::GfxError;
#[cfg(feature = "dev")]
pub use nadir_platform::{AllocCounts, process_alloc_counts, thread_alloc_counts};
pub use nadir_platform::{Event, GamepadFamily, GamepadId, PlatformError, UserDirs, user_dirs};
pub use {
    nadir_assets as assets, nadir_audio as audio, nadir_collision as collision, nadir_ecs as ecs,
    nadir_input as input, nadir_render as render, nadir_scene as scene, nadir_stats as stats,
    nadir_ui as ui,
};

pub use animation::{
    AnimationFinished, Animator, Clip, ClipError, ClipFrame, Clips, Placement, Playback,
};
pub use app::{App, Config, Offscreen, TICK_HZ, Volumes, Workers};
pub use background::{JobId, Jobs};
pub use collisions::{Collisions, TriggerEnter, TriggerExit};
pub use components::{
    AudioEmitter, AudioListener, Collider, Facing, Hull, MusicArea, Parent, Player, PrevTransform,
    Sprite, TimeScale, Transform, Velocity,
};
#[cfg(feature = "dev")]
pub use debug_draw::{DebugDraw, DebugLifetime, DebugPen, DebugSpace};
#[cfg(feature = "dev")]
pub use debug_ui::{ConsoleCommand, DebugWindow};
pub use display::{DisplaySettings, Quit};
pub use entity_stats::Stats;
pub use error::Error;
pub use fast_forward::FastForward;
#[cfg(feature = "dev")]
pub use frame_allocs::FrameAllocs;
pub use gamepads::{ButtonPrompts, Gamepads};
pub use groups::{EntityGroups, Group, Groups};
pub use held_sound::PausedBuses;
pub use level::{
    CurrentLevel, LevelError, LoadedLevel, load_level, load_level_into, unload_group, unload_level,
};
pub use nadir_scene::{Mode, ModeChange, Modes, SaveId, SaveIds};
pub use navigation::Navigation;
pub use particles::{Emitter, ParticleEmitter, Particles};
pub use player_commands::{PlayerCommand, PlayerCommands};
pub use reflected::{CollisionLayers, loading_context, reflect_context};
pub use replay::{Replay, world_hash};
pub use saves::{SaveEvent, SavedLevel, Saves};
pub use schedule::ScheduleMode;
pub use settings::UiSettings;
pub use sound::AudioState;
pub use speed::{MAX_TICKS_PER_FRAME, SimLag, SimSpeed};
pub use steering::{Dangers, Steering};
pub use tick_stats::TickStats;
pub use timers::{TimerFired, TimerKey, Timers};
pub use trails::{MAX_TRAIL_TICKS, Trail};
pub use ui_input::{TickUiEvents, read_ui_input, ui_press};
pub use ui_theme::UiTheme;
pub use window_size::{ScaleFactor, VirtualResolution, WindowSize};

/// What most games use, for one `use nadir::prelude::*`.
pub mod prelude {
    pub use nadir_assets::{AssetServer, FinalizeCtx, Handle, LoadState};
    pub use nadir_audio::{Audio, Bus, Music, PlayParams, Sound, VoiceChange, VoiceId};
    pub use nadir_collision::{LayerMask, PathRequest, PathResult, Shape, TileGrid};
    pub use nadir_core::time::{Frame, Stopwatch, Tick};
    pub use nadir_core::{
        Color, GamepadAxis, GamepadButton, IVec2, Key, MouseButton, Pcg32, Rect, UVec2, Vec2,
    };
    pub use nadir_ecs::{
        Access, Commands, Component, Entity, Events, FixedStage, FrameStage, Res, ResMut, World,
    };
    pub use nadir_input::{
        ActionKind, ActionMap, ActionSet, ActionState, AxisSign, Binding, Input, Stick,
    };
    pub use nadir_render::{
        Atlas, AtlasClip, AtlasClipFrame, AtlasFrame, AtlasPage, AtlasPoint, AtlasShape,
        AtlasShapePart, AtlasSprite, Camera2D, Flip, FrameStats, RenderFrame, SortMode,
        SpriteBlend, SpriteDraw, Texture, Tile, TileLayer, TileLayerDraw, TileLayers, TileSet,
    };
    pub use nadir_scene::{GameState, LevelId, StateKind, StateMachine, Transition};

    pub use crate::{
        AnimationFinished, Animator, App, AudioEmitter, AudioListener, AudioState, ButtonPrompts,
        Clip, ClipError, ClipFrame, Clips, Collider, Collisions, Config, Dangers, Emitter,
        EntityGroups, Facing, FastForward, GamepadFamily, Gamepads, Group, Groups, Hull, JobId,
        Jobs, Mode, ModeChange, Modes, MusicArea, Navigation, Parent, ParticleEmitter, Particles,
        PausedBuses, Placement, Playback, Player, PrevTransform, SaveEvent, SaveId, SaveIds, Saves,
        ScheduleMode, SimLag, SimSpeed, Sprite, Stats, Steering, TickStats, TimeScale, TimerFired,
        TimerKey, Timers, Trail, Transform, TriggerEnter, TriggerExit, Velocity, Volumes, Workers,
    };
}
