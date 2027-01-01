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

//! The game states in the main loop (ADR-0067): nadir-scene's
//! [`StateMachine`], the loading screen of [`GameState::Loading`], and the
//! world held still in [`GameState::Paused`].
//!
//! What changes between ticks is made here: the states' transitions, with the
//! levels that groups of entities get and lose (`level.rs`), the saves and
//! loads (`saves.rs`) and the changes of the game's own modes (`modes.rs`), and
//! whatever their enter and exit systems ask for in turn, all before the next
//! tick (ADR-0143).

use std::time::{Duration, Instant};

use nadir_assets::AssetServer;
use nadir_core::log::{error, info, warn};
use nadir_ecs::World;
use nadir_scene::{GameState, MAX_MODES, StateKind, StateMachine, StateSystems};

use crate::level::{self, failed_texture};
use crate::modes::GameModes;
use crate::quote::quoted;
use crate::{
    Error, Groups, LevelError, PausedBuses, Saves, fast_forward, held_sound, load_level, saves,
};

/// The most changes made at a time, each asked for by the systems of the one
/// before: enough to go through every mode a game may have. Only systems that
/// ask for each other in a circle reach it.
const MAX_CHANGES: usize = MAX_MODES;

/// Where the loading of [`GameState::Loading`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Entered at `since`: the level loads once a frame's stages have run
    /// in the state (`shown`), so that the loading screen shows first.
    Entered { shown: bool, since: Instant },
    /// The level loaded: its assets load, until none is pending.
    Waiting { since: Instant },
    /// It failed: the game stays in the state, and runs no ticks.
    Failed,
}

/// The game states' side of an [`App`](crate::App): the enter and exit
/// systems, the game's own modes, the loading, and the time held while
/// paused.
pub(crate) struct States {
    systems: StateSystems,
    modes: GameModes,
    loading: Option<Step>,
    /// Whether the frames finish the asset server's loads: they are drawn,
    /// on a device. A headless run finishes none, so the loading does not
    /// wait for them.
    finishes_loads: bool,
    /// Why the level of the loading state, or one that a system asked for a
    /// group, did not load, until the loop or the offscreen frame takes it.
    failure: Option<Error>,
    time: HeldTime,
}

impl States {
    pub(crate) fn new() -> Self {
        Self {
            systems: StateSystems::new(),
            modes: GameModes::none(),
            loading: None,
            finishes_loads: false,
            failure: None,
            time: HeldTime::default(),
        }
    }

    /// The enter and exit systems.
    pub(crate) fn systems(&self) -> &StateSystems {
        &self.systems
    }

    /// The enter and exit systems, to add to.
    pub(crate) fn systems_mut(&mut self) -> &mut StateSystems {
        &mut self.systems
    }

    /// The game's own modes, if it has any.
    pub(crate) fn modes(&self) -> &GameModes {
        &self.modes
    }

    /// The game's own modes, to add to.
    pub(crate) fn modes_mut(&mut self) -> &mut GameModes {
        &mut self.modes
    }

    /// Says that the frames are drawn on a device, which finishes the
    /// asset server's loads, so that the loading waits for them.
    pub(crate) fn finish_loads(&mut self) {
        self.finishes_loads = true;
    }

    /// Why the level of the loading state, or one that a system asked for a
    /// group, did not load, once.
    pub(crate) fn take_failure(&mut self) -> Option<Error> {
        self.failure.take()
    }

    /// Between ticks only: makes the changes that are due, and then those
    /// that the systems of each ask for, until none is left. So no tick runs
    /// in between, and a replay meets each state, each mode and the world of
    /// each save at the same tick, however its frames fall.
    pub(crate) fn settle(&mut self, world: &mut World) {
        let mut resumed = PausedBuses::NONE;
        for _ in 0..MAX_CHANGES {
            if !self.change(world, &mut resumed) {
                return;
            }
        }
        warn!(
            "the enter and exit systems asked for another state, mode, level, save or load \
             {MAX_CHANGES} times in a row: do two of them ask for each other? The next change \
             waits"
        );
    }

    /// Makes the first change that is due, and returns whether one was: the
    /// loads and unloads of groups asked for; or else the save or load asked
    /// for, on the world as it is then; or else the transition queued; or else
    /// the change of mode. `resumed` are the buses that have resumed since the
    /// last tick, to which it adds its own.
    fn change(&mut self, world: &mut World, resumed: &mut PausedBuses) -> bool {
        if self.change_groups(world) || saves::make_requested(world, &self.modes) {
            // Either may have taken emitters out of the world.
            held_sound::stop_gone(world, *resumed);
        } else if !self.transition(world, resumed) {
            return self.modes.step(world, resumed);
        }
        // A play that this began enters its mode before any other change, so
        // that a save asked for meanwhile has what the mode's systems bring.
        if !self.modes.in_play(world) {
            self.modes.step(world, resumed);
        }
        true
    }

    /// Makes the loads and unloads of groups that systems asked for, and
    /// returns whether there was one. A level that does not load ends the main
    /// loop, as the loading state's does.
    ///
    /// Once the levels of a save have loaded, and until it is restored, what the
    /// loading screen asks for is forgotten, as the save has its own groups.
    fn change_groups(&mut self, world: &mut World) -> bool {
        let loaded = matches!(self.loading, Some(Step::Waiting { .. }));
        if loaded && world.resource::<Saves>().loading().is_some() {
            world.resource_mut::<Groups>().take_asked();
            return false;
        }
        level::make_asked(world).unwrap_or_else(|failure| {
            self.failure.get_or_insert(failure);
            true
        })
    }

    /// Makes the transition queued, if one is due, and returns whether it did.
    ///
    /// The play's mode is left before the state is, if the transition ends
    /// the play. After the transition's exit and enter systems, a load that
    /// waits for its level is restored, if this was the level's loading
    /// ending in [`GameState::InGame`] (`saves.rs`). The sound is held, or
    /// goes on, as the new state has it (`held_sound.rs`), and a fast-forward
    /// ends if this left its state.
    fn transition(&mut self, world: &mut World, resumed: &mut PausedBuses) -> bool {
        *resumed = held_sound::before_transition(world, *resumed);
        let modes = &self.modes;
        let made = self.systems.apply_with(world, |world, transition| {
            modes.leave(world, transition);
        });
        let Some(transition) = made else {
            return false;
        };
        // One whose state this left ends now: by the next tick, the game may
        // be back there.
        fast_forward::goes_on(world);
        self.loading = matches!(transition.to, GameState::Loading(_)).then(|| Step::Entered {
            shown: false,
            since: Instant::now(),
        });
        saves::transitioned(world, &transition, modes);
        *resumed = held_sound::after_transition(world, *resumed);
        true
    }

    /// Before a frame's ticks: makes the changes due, and takes the loading a
    /// step on. A save or load asked for since the last frame's stages waits
    /// for a tick, or for the stages of this frame.
    pub(crate) fn start_frame(&mut self, world: &mut World) {
        saves::with_request_held(world, |world| {
            self.settle(world);
            self.go_on_loading(world);
        });
    }

    /// Takes the loading a step on, if the game is loading. A loading state
    /// whose screen has shown loads its level; one whose level has loaded goes
    /// on to [`GameState::InGame`] once no asset load is pending, or at once
    /// where the frames finish none.
    fn go_on_loading(&mut self, world: &mut World) {
        let Some(step) = self.loading else {
            return;
        };
        let GameState::Loading(level) = world.resource::<StateMachine>().state().clone() else {
            self.loading = None;
            return;
        };
        let since = match step {
            Step::Entered { shown: true, since } => {
                saves::level_loading(world);
                if let Err(error) = load_level(world, level.as_str()) {
                    return self.fail(level.as_str(), error);
                }
                saves::level_loaded(world);
                held_sound::leave(world);
                self.loading = Some(Step::Waiting { since });
                since
            }
            Step::Waiting { since } => since,
            Step::Entered { shown: false, .. } | Step::Failed => return,
        };
        if self.finishes_loads && world.resource::<AssetServer>().has_pending() {
            return;
        }
        // In a release build, a texture that failed shows nothing: the
        // level cannot be played. With `dev` or `diagnostics`, it shows its
        // placeholder.
        if !crate::PLACEHOLDERS
            && let Some((name, error)) = failed_texture(world)
        {
            return self.fail(&name, error);
        }
        let ms = since.elapsed().as_secs_f64() * 1000.0;
        info!("the level `{level}` is ready, {ms:.1} ms after the loading started");
        world.resource_mut::<StateMachine>().set(GameState::InGame);
        self.settle(world);
    }

    /// After the frame stages: notes that they ran in the loading state,
    /// so that its screen has shown, then makes the changes due.
    pub(crate) fn end_frame(&mut self, world: &mut World) {
        if let Some(Step::Entered { shown, .. }) = &mut self.loading {
            *shown = true;
        }
        self.settle(world);
    }

    /// The `RenderFrame::time` of a frame whose simulation has run
    /// `simulated`: the same, less the time spent in
    /// [`GameState::Paused`], which holds it. It is asked for after each
    /// tick too, in the state that the tick ran in, so that a frame of many
    /// ticks counts each as it was.
    pub(crate) fn frame_time(&mut self, world: &World, simulated: Duration) -> Duration {
        self.time.frame(simulated, paused(world))
    }

    /// The level `level` did not load, which is the loading state's, or that of
    /// a group whose texture failed: logged, kept for the loop, and the state
    /// stays.
    fn fail(&mut self, level: &str, cause: LevelError) {
        error!(
            "the level `{}` cannot be loaded, so the game stays in Loading: {cause}",
            quoted(level)
        );
        self.loading = Some(Step::Failed);
        self.failure = Some(Error::Level {
            name: level.to_string(),
            error: Box::new(cause),
        });
    }
}

/// A frame's time, held while the game is paused.
#[derive(Clone, Copy, Debug, Default)]
struct HeldTime {
    /// The time spent paused, left out.
    left_out: Duration,
    /// The last frame's time.
    shown: Duration,
}

impl HeldTime {
    /// The time of a frame whose simulation has run `simulated`: held at the
    /// last while `held`, and going on from there after.
    fn frame(&mut self, simulated: Duration, held: bool) -> Duration {
        if held {
            self.left_out = simulated.saturating_sub(self.shown);
        } else {
            self.shown = simulated.saturating_sub(self.left_out);
        }
        self.shown
    }
}

/// Whether the ticks run: not while loading.
pub(crate) fn ticks_run(world: &World) -> bool {
    !world.resource::<StateMachine>().is(StateKind::Loading)
}

/// Whether the game is paused.
fn paused(world: &World) -> bool {
    world.resource::<StateMachine>().is(StateKind::Paused)
}

/// The run condition of the engine's systems that move the world: not
/// while paused.
pub(crate) fn not_paused(world: &World) -> bool {
    !paused(world)
}

/// The run condition of the engine's systems that draw the world: not
/// while loading, so that the loading screen hides it.
pub(crate) fn not_loading(world: &World) -> bool {
    ticks_run(world)
}

#[cfg(test)]
mod tests {
    use std::env;

    use nadir_assets::{AssetError, OnFailure, Scope};
    use nadir_core::time::Tick;
    use nadir_core::{UVec2, Vec2};
    use nadir_ecs::{FixedStage, FrameStage};
    use nadir_gfx::GfxError;
    use nadir_render::{RenderError, RenderFrame, Texture};
    use nadir_scene::Transition;

    use super::*;
    use crate::level::tests::{Memory, app as level_app, files};
    use crate::{App, Config, CurrentLevel, Group, Offscreen, TickStats, Transform, Velocity};

    /// A frame of one tick.
    const TICK: Duration = Duration::from_nanos(16_666_667);

    /// What ran, in order, as `name: the state the game was in`.
    #[derive(Default)]
    struct Log(Vec<String>);

    fn note(world: &World, name: &str) {
        let state = world.resource::<StateMachine>().state().to_string();
        world
            .resource_mut::<Log>()
            .0
            .push(format!("{name}: {state}"));
    }

    fn log(app: &App) -> Vec<String> {
        app.world().resource::<Log>().0.clone()
    }

    fn set(app: &App, next: GameState) {
        app.world().resource_mut::<StateMachine>().set(next);
    }

    /// Asks for the state `next`, as a system does.
    fn go(world: &World, next: GameState) {
        world.resource_mut::<StateMachine>().set(next);
    }

    fn state(app: &App) -> GameState {
        app.world().resource::<StateMachine>().state().clone()
    }

    fn noted_tick(world: &World, tick: &Tick) {
        note(world, &format!("tick {}", tick.index));
    }

    #[test]
    fn transitions_happen_between_ticks_even_inside_a_frame_of_several() {
        let mut app = App::new(Config::default())
            .insert_resource(Log::default())
            .insert_resource(StateMachine::new(GameState::InGame))
            .add_fixed_system_in(
                StateKind::InGame,
                FixedStage::Gameplay,
                "pause",
                |world, tick| {
                    if tick.index == 1 {
                        world.resource_mut::<StateMachine>().set(GameState::Paused);
                    }
                },
            )
            .add_fixed_system_in(
                StateKind::InGame,
                FixedStage::Cleanup,
                "playing",
                |world, tick| {
                    note(world, &format!("playing {}", tick.index));
                },
            )
            .add_fixed_system_in(
                StateKind::Paused,
                FixedStage::Cleanup,
                "paused",
                |world, tick| {
                    note(world, &format!("paused {}", tick.index));
                },
            )
            .add_frame_system(FrameStage::Ui, "frame", |world, _| note(world, "frame"))
            .on_enter(StateKind::InGame, "enter_game", |world, transition| {
                assert_eq!(transition.from, None, "the start");
                note(world, "enter_game");
            })
            .on_exit(StateKind::InGame, "leave_game", |world, _| {
                note(world, "leave_game")
            })
            .on_enter(StateKind::Paused, "pause_menu", |world, _| {
                note(world, "pause_menu")
            });

        // One frame of three ticks: the game pauses in the second, which runs
        // to its end as play, and the third is paused.
        app.update(TICK * 3, &[]);
        assert_eq!(app.world().resource::<TickStats>().ticks, 3);
        assert_eq!(
            log(&app),
            [
                "enter_game: InGame",
                "playing 0: InGame",
                "playing 1: InGame",
                "leave_game: InGame",
                "pause_menu: Paused",
                "paused 2: Paused",
                "frame: Paused",
            ]
        );
    }

    #[test]
    fn a_transition_the_frame_stages_queue_comes_before_the_next_tick() {
        let mut app = App::new(Config::default())
            .insert_resource(Log::default())
            .add_fixed_system(FixedStage::Gameplay, "tick", noted_tick)
            .add_frame_system_in(StateKind::Boot, FrameStage::Ui, "menu", |world, _| {
                note(world, "menu");
                world
                    .resource_mut::<StateMachine>()
                    .set(GameState::MainMenu);
            })
            .on_enter(StateKind::MainMenu, "show_menu", |world, _| {
                note(world, "show_menu")
            });
        app.update(TICK, &[]);
        assert_eq!(
            state(&app),
            GameState::MainMenu,
            "made after the frame stages"
        );
        app.update(TICK, &[]);
        assert_eq!(
            log(&app),
            [
                "tick 0: Boot",
                "menu: Boot",
                "show_menu: MainMenu",
                "tick 1: MainMenu"
            ]
        );
    }

    #[test]
    fn a_state_that_enter_and_exit_systems_ask_for_comes_before_the_next_tick() {
        // Six ticks in one frame, in two, in one for each, and with frames of
        // none among them.
        for frames in [&[6][..], &[2, 4], &[4, 2], &[1; 6], &[0, 0, 1, 0, 3, 2]] {
            let mut app = App::new(Config::default())
                .insert_resource(Log::default())
                // The game goes on by itself from its start to its menu, and
                // into a play that the menu pauses as it closes.
                .on_enter(StateKind::Boot, "to_menu", |world, _| {
                    go(world, GameState::MainMenu);
                })
                .on_enter(StateKind::MainMenu, "to_play", |world, _| {
                    go(world, GameState::InGame);
                })
                .on_exit(StateKind::MainMenu, "pause", |world, _| {
                    go(world, GameState::Paused);
                })
                // A tick of pause, and one of play, which goes back to the
                // menu.
                .add_fixed_system(FixedStage::Gameplay, "tick", |world, tick| {
                    noted_tick(world, tick);
                    let paused = world.resource::<StateMachine>().is(StateKind::Paused);
                    go(
                        world,
                        if paused {
                            GameState::InGame
                        } else {
                            GameState::MainMenu
                        },
                    );
                });
            for &ticks in frames {
                app.update(TICK * ticks, &[]);
                assert_eq!(app.world().resource::<TickStats>().ticks, ticks);
            }
            assert_eq!(
                log(&app),
                [
                    "tick 0: Paused",
                    "tick 1: InGame",
                    "tick 2: Paused",
                    "tick 3: InGame",
                    "tick 4: Paused",
                    "tick 5: InGame",
                ],
                "{frames:?}"
            );
        }
    }

    #[test]
    fn a_state_that_its_own_enter_system_leaves_gets_no_tick_and_no_frame() {
        let mut app = level_app(true)
            .insert_resource(Log::default())
            .insert_resource(StateMachine::new(GameState::MainMenu))
            // A new game goes on to its level at once.
            .on_enter(StateKind::InGame, "to_level", |world, transition| {
                note(world, "enter");
                if transition.from == Some(GameState::MainMenu) {
                    go(world, GameState::Loading("pond".into()));
                }
            })
            .add_fixed_system(FixedStage::Gameplay, "tick", |world, tick| {
                noted_tick(world, tick);
                if tick.index == 0 {
                    go(world, GameState::InGame);
                }
            })
            .add_frame_system(FrameStage::Ui, "frame", |world, _| note(world, "frame"));
        // Two frames of two ticks: the loading holds the second tick back.
        for _ in 0..2 {
            app.update(TICK * 2, &[]);
        }
        assert_eq!(
            log(&app),
            [
                "tick 0: MainMenu",
                "enter: InGame",
                "frame: Loading(pond)",
                "enter: InGame",
                "tick 1: InGame",
                "tick 2: InGame",
                "tick 3: InGame",
                "frame: InGame",
            ]
        );
        assert_eq!(app.world().resource::<CurrentLevel>().name(), Some("pond"));
    }

    #[test]
    fn a_state_asked_for_before_the_first_frame_comes_before_its_first_tick() {
        let mut app = App::new(Config::default())
            .insert_resource(Log::default())
            .insert_resource(StateMachine::new(GameState::MainMenu))
            .on_enter(StateKind::MainMenu, "show_menu", |world, _| {
                note(world, "show_menu");
            })
            .add_fixed_system(FixedStage::Gameplay, "tick", noted_tick);
        set(&app, GameState::InGame);
        app.update(TICK, &[]);
        assert_eq!(log(&app), ["show_menu: MainMenu", "tick 0: InGame"]);
    }

    #[test]
    fn paused_the_world_and_its_time_stand_still_while_the_ticks_come() {
        let mut app = App::new(Config::default())
            .insert_resource(Log::default())
            .add_fixed_system_in(StateKind::Paused, FixedStage::Gameplay, "menu", noted_tick);
        let ball = app
            .world_mut()
            .spawn()
            .with(Transform::at(Vec2::ZERO))
            .with(Velocity(Vec2::new(60.0, 0.0)))
            .id();
        let x = |app: &App| {
            app.world()
                .read::<Transform>()
                .get(ball)
                .map_or(f32::NAN, |it| it.position.x)
        };
        let time = |app: &App| app.world().resource::<RenderFrame>().time;
        for _ in 0..2 {
            app.update(TICK, &[]);
        }
        assert_eq!(x(&app), 2.0);
        let before = time(&app);

        set(&app, GameState::Paused);
        for _ in 0..3 {
            app.update(TICK, &[]);
            assert_eq!(x(&app), 2.0, "the world stands still");
            assert_eq!(time(&app), before, "and so does the frames' time");
        }
        assert_eq!(
            log(&app),
            ["tick 2: Paused", "tick 3: Paused", "tick 4: Paused"],
            "the ticks still come"
        );

        // Played again, it goes on from where it stood: a tick more.
        set(&app, GameState::InGame);
        app.update(TICK, &[]);
        assert_eq!(x(&app), 3.0);
        let step = time(&app) - before;
        assert!(
            step >= Duration::from_micros(16_666) && step <= Duration::from_micros(16_667),
            "{step:?}"
        );
    }

    #[test]
    fn the_frames_time_counts_the_ticks_played_wherever_in_a_frame_the_game_pauses() {
        // Eight ticks, of which 2 to 5 are paused: in one frame, in two, and
        // in one for each.
        for frames in [&[8][..], &[3, 5], &[5, 3], &[1; 8]] {
            let mut app = App::new(Config::default())
                .insert_resource(StateMachine::new(GameState::InGame))
                .add_fixed_system(FixedStage::Gameplay, "menu", |world, tick| {
                    let next = match tick.index {
                        1 => GameState::Paused,
                        5 => GameState::InGame,
                        _ => return,
                    };
                    world.resource_mut::<StateMachine>().set(next);
                });
            for &ticks in frames {
                app.update(TICK * ticks, &[]);
                assert_eq!(app.world().resource::<TickStats>().ticks, ticks);
            }
            let time = app.world().resource::<RenderFrame>().time;
            let four = Duration::from_nanos(66_666_667);
            assert!(
                time.abs_diff(four) < Duration::from_micros(1),
                "{frames:?}: {time:?}"
            );
        }
    }

    #[test]
    fn loading_shows_its_screen_then_replaces_the_level_and_takes_no_tick() {
        let mut app = level_app(true)
            .insert_resource(Log::default())
            .add_fixed_system(FixedStage::Gameplay, "tick", noted_tick)
            .add_frame_system_in(StateKind::Loading, FrameStage::Ui, "screen", |world, _| {
                note(world, "screen");
            })
            .on_enter(
                StateKind::InGame,
                "play",
                |world, transition: &Transition| {
                    let from = transition.from.as_ref().map(ToString::to_string);
                    note(world, &format!("play from {}", from.unwrap_or_default()));
                },
            );
        app.load_level("meadow").expect("the meadow");
        let meadow = app.world().resource::<CurrentLevel>().entities().to_vec();
        let held = app
            .world()
            .resource_mut::<AssetServer>()
            .load_in::<Texture>("atlas/tiles_0.qoi", Scope::Level);
        app.update(TICK, &[]);

        set(&app, GameState::Loading("pond".into()));
        // The screen shows, in front of nothing: the world is not drawn, and
        // the last level is still there.
        app.update(TICK, &[]);
        assert_eq!(app.world().resource::<TickStats>().ticks, 0);
        assert!(app.world().resource::<RenderFrame>().tile_layers.is_empty());
        assert_eq!(
            app.world().resource::<CurrentLevel>().name(),
            Some("meadow")
        );

        // Then the level loads, in place of the last; with no frames to
        // finish its loads, the game plays at once, and the next tick is the
        // one after the last before the loading.
        app.update(TICK, &[]);
        assert_eq!(state(&app), GameState::InGame);
        assert_eq!(app.world().resource::<CurrentLevel>().name(), Some("pond"));
        assert!(meadow.iter().all(|&entity| !app.world().is_alive(entity)));
        assert_eq!(
            app.world().resource::<AssetServer>().state(held),
            None,
            "the last level's scope is unloaded"
        );
        assert_eq!(
            log(&app),
            [
                "tick 0: Boot",
                "screen: Loading(pond)",
                "play from Loading(pond): InGame",
                "tick 1: InGame",
            ]
        );
    }

    #[test]
    fn a_loading_that_a_frame_asks_for_shows_its_screen_before_the_level_loads() {
        let mut app = level_app(true)
            .insert_resource(Log::default())
            .add_frame_system(FrameStage::Ui, "frame", |world, _| note(world, "frame"))
            .add_frame_system_in(StateKind::Boot, FrameStage::Ui, "play", |world, _| {
                go(world, GameState::Loading("pond".into()));
            });
        for _ in 0..3 {
            app.update(TICK, &[]);
        }
        assert_eq!(
            log(&app),
            ["frame: Boot", "frame: Loading(pond)", "frame: InGame"]
        );
    }

    /// How many frames the loading screen has shown in.
    struct Shown(u32);

    /// A game in the meadow, with the arena and the pond in the groups 1 and 2,
    /// saved as `slot1` in `folder`. Once the level that it loads is there, its
    /// loading screen asks for the arena to go to the group 3.
    fn loading_in_groups(folder: &std::path::Path) -> App {
        let mut app = level_app(true)
            .insert_resource(StateMachine::new(GameState::InGame))
            .insert_resource(Shown(0))
            .add_frame_system_in(StateKind::Loading, FrameStage::Ui, "ask", |world, _| {
                let mut shown = world.resource_mut::<Shown>();
                shown.0 += 1;
                // The level loads before the second.
                if shown.0 == 3 {
                    let mut groups = world.resource_mut::<Groups>();
                    groups.unload(Group(1));
                    groups.load_level_into("arena", Group(3));
                }
            });
        app.load_level("meadow").expect("the meadow");
        app.load_level_into("arena", Group(1)).expect("the arena");
        app.load_level_into("pond", Group(2)).expect("the pond");
        app.world().resource_mut::<Saves>().set_folder(folder);
        app.world().resource_mut::<Saves>().save("slot1");
        app.update(TICK, &[]);
        app
    }

    #[test]
    fn a_loading_leaves_the_groups_alone_and_that_of_a_save_has_its_own() {
        // The levels of the groups 0 to 3, and how many entities there are.
        type Found<'a> = ([Option<&'a str>; 4], usize);
        let new_game: Found = ([Some("meadow"), None, Some("pond"), Some("arena")], 6);
        let saved: Found = ([Some("meadow"), Some("arena"), Some("pond"), None], 6);
        let main_alone: Found = ([Some("meadow"), None, None, None], 3);

        /// How a loading starts, for how many frames it goes on, where the game
        /// goes from it, and what is found at its end and after it.
        type Case<'a> = (fn(&App), u32, GameState, Found<'a>, Found<'a>);
        let begin = |app: &App| set(app, GameState::Loading("meadow".into()));
        let load = |app: &App| app.world().resource_mut::<Saves>().load("slot1");
        let cases: [Case; 4] = [
            (begin, 4, GameState::InGame, new_game, new_game),
            // The player gives up before the save's levels have loaded, and after
            // it: then nothing is left of them but the main one, which the next
            // loading replaces.
            (load, 1, GameState::MainMenu, new_game, new_game),
            (load, 4, GameState::MainMenu, saved, main_alone),
            (load, 4, GameState::InGame, saved, saved),
        ];
        let folder = env::temp_dir().join(format!("nadir-loading-groups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut app = loading_in_groups(&folder);
        let check = |app: &App, expected: Found, when: &str| {
            let world = app.world();
            let current = world.resource::<CurrentLevel>();
            let name = |group| current.in_group(Group(group)).map(|level| level.name());
            let found = ([0, 1, 2, 3].map(name), world.entity_count());
            assert_eq!(found, expected, "{when}");
        };
        for (case, (start, frames, end, during, after)) in cases.into_iter().enumerate() {
            app.world().resource_mut::<Shown>().0 = 0;
            start(&app);
            // The level's textures take a few frames to load.
            app.states().finishes_loads = true;
            for _ in 0..frames {
                app.update(TICK, &[]);
                assert_eq!(state(&app), GameState::Loading("meadow".into()));
            }
            check(&app, during, &format!("case {case}, at its end"));
            if end == GameState::InGame {
                app.states().finishes_loads = false;
            } else {
                set(&app, end.clone());
            }
            app.update(TICK * 2, &[]);
            assert_eq!(state(&app), end);
            check(&app, after, &format!("case {case}, after it"));
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_level_that_does_not_load_keeps_the_game_loading_and_ends_the_run() {
        let mut app = level_app(true)
            .insert_resource(Log::default())
            .insert_resource(StateMachine::new(GameState::Loading("nowhere".into())))
            .add_fixed_system(FixedStage::Gameplay, "tick", noted_tick);
        app.update(TICK, &[]);
        assert_eq!(app.states().take_failure(), None, "the screen shows first");
        app.update(TICK, &[]);
        let failure = app.states().take_failure().expect("the failure");
        assert_eq!(
            failure,
            Error::Level {
                name: "nowhere".to_string(),
                error: Box::new(LevelError::Load {
                    path: "levels/nowhere.klvl".to_string(),
                    error: AssetError::NotFound,
                }),
            }
        );
        for _ in 0..3 {
            app.update(TICK, &[]);
        }
        assert_eq!(state(&app), GameState::Loading("nowhere".into()));
        assert_eq!(app.states().take_failure(), None, "once");
        assert!(log(&app).is_empty(), "and no tick ran: {:?}", log(&app));
    }

    #[test]
    fn a_level_that_does_not_load_is_logged_with_its_name_quoted_short() {
        let name = format!("quoted_in_the_log_{}", "q".repeat(100));
        let mut app = level_app(true)
            .insert_resource(StateMachine::new(GameState::Loading(name.as_str().into())));
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        let failure = app.states().take_failure().expect("the failure");
        let cut = |text: &str| format!("{}…", text.chars().take(64).collect::<String>());
        let (name, path) = (cut(&name), cut(&format!("levels/{name}.klvl")));
        assert_eq!(
            failure.to_string(),
            format!(
                "could not load the level `{name}`: `{path}` could not be loaded: no such file"
            )
        );
        let logged: Vec<String> = nadir_core::log::tail(nadir_core::log::RING_CAPACITY)
            .into_iter()
            .filter(|record| {
                record.contains("quoted_in_the_log_") && record.contains("stays in Loading")
            })
            .collect();
        let [record] = &logged[..] else {
            panic!("one record of the failure: {logged:?}");
        };
        assert!(
            record.ends_with(&format!(
                "the level `{name}` cannot be loaded, so the game stays in Loading: `{path}` \
                 could not be loaded: no such file"
            )),
            "{record}"
        );
    }

    /// `app` drawn offscreen, or `None` where there is no offscreen
    /// context, as the system cannot make one yet (macOS, until M2.7) or the
    /// driver has no OpenGL 3.3 core, and `NADIR_EXPECT_GL_RENDERER` asks
    /// for none.
    fn offscreen(app: App) -> Option<Offscreen> {
        let expected = env::var("NADIR_EXPECT_GL_RENDERER").unwrap_or_default();
        match app.offscreen(UVec2::new(32, 18)) {
            Ok(offscreen) => {
                let renderer = offscreen.renderer();
                assert!(renderer.contains(&expected), "{renderer} is not {expected}");
                Some(offscreen)
            }
            Err(Error::Render(RenderError::Gfx(
                GfxError::NoOffscreenContext
                | GfxError::OffscreenContext(nadir_platform::PlatformError::GlTooOld { .. }),
            ))) if expected.is_empty() => None,
            Err(error) => panic!("no offscreen OpenGL context: {error}"),
        }
    }

    /// An app of the level files, the meadow's ground texture among them
    /// unless `missing`, that starts by loading the meadow.
    fn loading_meadow(missing: bool) -> App {
        let mut files = files();
        if missing {
            files.remove("atlas/tiles/ground.tiles.qoi");
        }
        App::new(Config::default())
            .insert_resource(AssetServer::with_source(Memory(files), OnFailure::Nothing))
            .collision_layers(&["World"])
            .insert_resource(StateMachine::new(GameState::Loading("meadow".into())))
    }

    #[test]
    fn drawn_the_loading_waits_for_the_levels_textures() {
        let Some(mut offscreen) = offscreen(loading_meadow(false)) else {
            return;
        };
        let state = |offscreen: &Offscreen| {
            offscreen
                .app()
                .world()
                .resource::<StateMachine>()
                .state()
                .clone()
        };
        offscreen.frame(TICK, &[]).expect("the screen");
        // The level loads, and its textures are still loading as it draws.
        offscreen.frame(TICK, &[]).expect("the level loads");
        assert_eq!(state(&offscreen), GameState::Loading("meadow".into()));
        assert_eq!(
            offscreen.app().world().resource::<CurrentLevel>().name(),
            Some("meadow")
        );
        // The offscreen frame waits for them: the next plays.
        offscreen.frame(TICK, &[]).expect("in game");
        assert_eq!(state(&offscreen), GameState::InGame);
        assert_eq!(offscreen.app().world().resource::<TickStats>().ticks, 1);
    }

    #[test]
    fn drawn_a_texture_that_fails_ends_the_run_without_dev_and_shows_with_it() {
        let Some(mut offscreen) = offscreen(loading_meadow(true)) else {
            return;
        };
        offscreen.frame(TICK, &[]).expect("the screen");
        offscreen.frame(TICK, &[]).expect("the level loads");
        let third = offscreen.frame(TICK, &[]);
        let state = offscreen
            .app()
            .world()
            .resource::<StateMachine>()
            .state()
            .clone();
        if crate::PLACEHOLDERS {
            // Its placeholder shows, and the game plays.
            assert!(third.is_ok(), "{third:?}");
            assert_eq!(state, GameState::InGame);
        } else {
            assert_eq!(
                third,
                Err(Error::Level {
                    name: "meadow".to_string(),
                    error: Box::new(LevelError::Load {
                        path: "atlas/tiles/ground.tiles.qoi".to_string(),
                        error: AssetError::NotFound,
                    }),
                })
            );
            assert_eq!(state, GameState::Loading("meadow".into()));
        }
    }

    #[test]
    fn drawn_a_texture_that_fails_in_a_group_ends_the_run_with_the_name_of_its_level() {
        let app = loading_meadow(true)
            .insert_resource(StateMachine::new(GameState::Loading("pond".into())));
        let mut groups = app.world().resource_mut::<Groups>();
        groups.load_level_into("arena", Group(1));
        drop(groups);
        let Some(mut offscreen) = offscreen(app) else {
            return;
        };
        offscreen.frame(TICK, &[]).expect("the screen");
        // The pond, which the state loads, has no texture to wait for.
        let second = offscreen.frame(TICK, &[]);
        if crate::PLACEHOLDERS {
            assert!(second.is_ok(), "{second:?}");
            return;
        }
        let Err(Error::Level { name, error }) = second else {
            panic!("the arena's texture is missing: {second:?}");
        };
        assert_eq!(name, "arena");
        assert_eq!(
            *error,
            LevelError::Load {
                path: "atlas/tiles/ground.tiles.qoi".to_string(),
                error: AssetError::NotFound,
            }
        );
    }
}
