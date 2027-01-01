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

//! [`ScheduleMode`], and the engine's own systems with the types that each
//! reads and writes.

use nadir_assets::AssetServer;
use nadir_audio::Audio;
use nadir_core::jobs::JobPool;
use nadir_ecs::{Access, FixedStage, FrameStage, Schedule};
use nadir_render::RenderFrame;
use nadir_scene::StateMachine;

use crate::animation::AnimationClock;
use crate::entity_stats::StatExpiry;
use crate::glue::{self, Culling};
use crate::sound::{AudioState, Tracked};
use crate::steering::SteeringScratch;
use crate::trails::TrailPoints;
use crate::{
    AnimationFinished, Animator, AudioEmitter, AudioListener, Clips, Collider, Collisions,
    CurrentLevel, Dangers, Facing, Group, Groups, Hull, Jobs, MusicArea, Navigation, Parent,
    ParticleEmitter, Particles, PrevTransform, SaveEvent, Saves, Sprite, Stats, Steering,
    TimeScale, TimerFired, Trail, Transform, TriggerEnter, TriggerExit, Velocity,
};

/// How an app runs the systems of a stage:
/// [`Config::schedule`](crate::Config::schedule).
///
/// The world comes out the same either way, so a replay gives the same
/// hashes, if the access of each system names all that the system uses
/// (ADR-0128).
///
/// ```
/// use nadir::prelude::*;
///
/// struct Score(u32);
/// struct Wind(Vec2);
///
/// // Neither uses what the other changes, so they may run at the same time.
/// let mut app = App::new(Config {
///     threads: Workers::Count(1),
///     schedule: ScheduleMode::Parallel,
///     ..Config::default()
/// })
/// .insert_resource(Score(0))
/// .insert_resource(Wind(Vec2::ZERO))
/// .add_fixed_system_with(
///     FixedStage::Gameplay,
///     "score",
///     |world, _| world.resource_mut::<Score>().0 += 1,
///     Access::new().writes_resource::<Score>(),
/// )
/// .add_fixed_system_with(
///     FixedStage::Gameplay,
///     "blow",
///     |world, tick| world.resource_mut::<Wind>().0.x += tick.dt,
///     Access::new().writes_resource::<Wind>(),
/// );
/// app.update(std::time::Duration::from_millis(17), &[]);
/// assert_eq!(app.world().resource::<Score>().0, 1);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScheduleMode {
    /// One after another, in the order they were added, on the thread that
    /// runs the app: the default.
    #[default]
    Serial,
    /// At the same time where their accesses allow it, on that thread and
    /// the workers of [`Config::threads`](crate::Config::threads). A system
    /// added without an access runs alone, on the app's thread. With no
    /// workers it is the serial schedule, and the log warns of it.
    ///
    /// Waking a worker takes tens of microseconds, so it pays when a stage
    /// has several systems that take longer than that.
    Parallel,
}

/// A schedule of the engine's own systems, each with its access but
/// `nadir::timers`: that one sends the events of key types that only the
/// game knows, so it runs alone.
pub(crate) fn engine_systems() -> Schedule {
    // Paused, the world stands still; loading, it is not drawn.
    let still = crate::states::not_paused;
    let hidden = crate::states::not_loading;
    // What both conditions read.
    let stated = || Access::new().reads_resource::<StateMachine>();
    // What `EntityGroups` reads.
    let grouped = |access: Access| {
        access
            .reads::<Group>()
            .reads::<Parent>()
            .reads_resource::<Groups>()
    };
    let mut schedule = Schedule::new();
    schedule
        .add_fixed_with(
            FixedStage::Input,
            "nadir::snapshot",
            glue::snapshot,
            Access::new()
                .reads::<Transform>()
                .reads::<Sprite>()
                .reads::<Trail>()
                .reads::<Parent>()
                .writes::<PrevTransform>(),
        )
        .add_fixed_with(
            FixedStage::Input,
            "nadir::groups",
            glue::groups,
            grouped(Access::new())
                .reads::<Transform>()
                .reads::<Collider>()
                .reads::<Hull>()
                .writes_resource::<Collisions>(),
        )
        .add_fixed_with(
            FixedStage::Input,
            "nadir::saves",
            crate::saves::send_events,
            Access::new()
                .writes_resource::<Saves>()
                .sends_events::<SaveEvent>(),
        )
        .add_fixed_if_with(
            FixedStage::Input,
            "nadir::jobs",
            crate::background::land,
            still,
            stated()
                .writes_resource::<Jobs>()
                .writes_resource::<Navigation>(),
        )
        .add_fixed_if_with(
            FixedStage::Input,
            "nadir::trails",
            crate::trails::record,
            still,
            grouped(stated()).reads::<Transform>().writes::<Trail>(),
        )
        .add_fixed_if(
            FixedStage::Gameplay,
            "nadir::timers",
            crate::timers::fire,
            still,
        )
        .add_fixed_if_with(
            FixedStage::Gameplay,
            "nadir::stat_expiry",
            crate::entity_stats::expire,
            still,
            stated()
                .reads_events::<TimerFired<StatExpiry>>()
                .writes::<Stats>(),
        )
        .add_fixed_if_with(
            FixedStage::Movement,
            "nadir::steering",
            crate::steering::steering,
            still,
            grouped(stated())
                .reads_resource::<JobPool>()
                .reads_resource::<Collisions>()
                .reads_resource::<Dangers>()
                .reads::<Steering>()
                .reads::<Transform>()
                .reads::<Collider>()
                .writes::<Velocity>()
                .writes_resource::<SteeringScratch>(),
        )
        .add_fixed_if_with(
            FixedStage::Movement,
            "nadir::movement",
            glue::movement,
            still,
            grouped(stated())
                .reads::<Collider>()
                .reads::<Hull>()
                .reads::<Velocity>()
                .reads::<TimeScale>()
                .writes::<Transform>()
                .writes_resource::<Collisions>(),
        )
        .add_fixed_if_with(
            FixedStage::PostMovement,
            "nadir::parent_offsets",
            glue::parent_offsets,
            still,
            stated().reads::<Parent>().writes::<Transform>(),
        )
        .add_fixed_if_with(
            FixedStage::PostMovement,
            "nadir::triggers",
            glue::triggers,
            still,
            grouped(stated())
                .reads_resource::<JobPool>()
                .reads::<Transform>()
                .reads::<Collider>()
                .reads::<Hull>()
                .writes_resource::<Collisions>()
                .sends_events::<TriggerEnter>()
                .sends_events::<TriggerExit>(),
        )
        .add_fixed_if_with(
            FixedStage::PostMovement,
            "nadir::navigation",
            crate::navigation::navigation,
            still,
            grouped(stated())
                .reads_resource::<Collisions>()
                .writes_resource::<Navigation>()
                .writes_resource::<Jobs>(),
        )
        .add_frame_with(
            FrameStage::Animate,
            "nadir::animate",
            glue::animate,
            grouped(Access::new())
                .reads_resource::<RenderFrame>()
                .reads_resource::<Clips>()
                .reads::<Facing>()
                .reads::<TimeScale>()
                .writes_resource::<AnimationClock>()
                .writes::<Animator>()
                .writes::<Sprite>()
                .sends_events::<AnimationFinished>(),
        )
        .add_frame_with(
            FrameStage::Animate,
            "nadir::particles",
            crate::particles::particles,
            grouped(Access::new())
                .reads_resource::<RenderFrame>()
                .reads_resource::<AssetServer>()
                .reads::<ParticleEmitter>()
                .reads::<Transform>()
                .reads::<PrevTransform>()
                .writes_resource::<Particles>(),
        )
        .add_frame_with(
            FrameStage::Extract,
            "nadir::sound",
            crate::sound::sound,
            grouped(Access::new())
                .reads_resource::<RenderFrame>()
                .reads_resource::<AssetServer>()
                .reads::<Transform>()
                .reads::<PrevTransform>()
                .reads::<AudioListener>()
                .reads::<AudioEmitter>()
                .reads::<MusicArea>()
                // Its commands go through a shared borrow, in their order.
                .writes_resource::<Audio>()
                .writes_resource::<AudioState>()
                .writes::<Tracked>(),
        )
        .add_frame_if_with(
            FrameStage::Extract,
            "nadir::extract_sprites",
            glue::extract_sprites,
            hidden,
            grouped(stated())
                .reads::<Sprite>()
                .reads::<Transform>()
                .reads::<PrevTransform>()
                .writes_resource::<Culling>()
                .writes_resource::<RenderFrame>(),
        )
        .add_frame_if_with(
            FrameStage::Extract,
            "nadir::extract_level",
            crate::level::extract_level,
            hidden,
            stated()
                .reads_resource::<Groups>()
                .writes_resource::<CurrentLevel>()
                .writes_resource::<RenderFrame>(),
        )
        .add_frame_if_with(
            FrameStage::Extract,
            "nadir::extract_particles",
            crate::particles::extract_particles,
            hidden,
            stated()
                .reads_resource::<Groups>()
                .reads_resource::<AssetServer>()
                .reads_resource::<Clips>()
                .reads_resource::<Culling>()
                .writes_resource::<Particles>()
                .writes_resource::<RenderFrame>(),
        )
        .add_frame_if_with(
            FrameStage::Extract,
            "nadir::extract_trails",
            crate::trails::extract_trails,
            hidden,
            grouped(stated())
                .reads_resource::<Culling>()
                .reads::<Trail>()
                .reads::<Transform>()
                .reads::<PrevTransform>()
                .writes_resource::<TrailPoints>()
                .writes_resource::<RenderFrame>(),
        );
    schedule
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    use nadir_core::log;
    use nadir_ecs::World;
    use nadir_scene::{GameState, Mode, Modes, StateKind};

    use super::*;
    use crate::{App, Config, Workers};

    /// A frame one tick long.
    const TICK: Duration = Duration::from_nanos(16_666_667);

    /// How long two systems that must run at the same time wait for each
    /// other before the test fails.
    const PATIENCE: Duration = Duration::from_secs(30);

    fn app(threads: usize, schedule: ScheduleMode) -> App {
        App::new(Config {
            threads: Workers::Count(threads),
            schedule,
            ..Config::default()
        })
    }

    /// How many of the pair `PAIR` have come.
    #[derive(Default)]
    struct Pair<const PAIR: usize>(AtomicU32);

    /// Waits for the other system of the pair to run at the same time.
    fn meet<const PAIR: usize>(world: &World) {
        let come = &world.resource::<Pair<PAIR>>().0;
        come.fetch_add(1, Ordering::AcqRel);
        let start = Instant::now();
        while come.load(Ordering::Acquire) < 2 {
            assert!(start.elapsed() < PATIENCE, "the other never came");
            thread::yield_now();
        }
    }

    fn meets<const PAIR: usize>() -> Access {
        Access::new().reads_resource::<Pair<PAIR>>()
    }

    nadir_scene::reflect_enum! {
        /// The game's modes.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Scene { Map, Battle }
    }

    impl Mode for Scene {}

    #[test]
    fn the_parallel_schedule_runs_two_systems_at_the_same_time_however_they_are_added() {
        let playing = StateKind::InGame;
        let mut app = app(1, ScheduleMode::Parallel)
            .insert_resource(StateMachine::new(GameState::InGame))
            .add_mode(Scene::Map)
            .insert_resource(Pair::<0>::default())
            .insert_resource(Pair::<1>::default())
            .insert_resource(Pair::<2>::default())
            .insert_resource(Pair::<3>::default())
            .insert_resource(Pair::<4>::default())
            .insert_resource(Pair::<5>::default());
        for name in ["one", "other"] {
            app = app
                .add_fixed_system_with(
                    FixedStage::Input,
                    name,
                    |world, _| meet::<0>(world),
                    meets::<0>(),
                )
                .add_fixed_system_in_with(
                    playing,
                    FixedStage::Gameplay,
                    name,
                    |world, _| meet::<1>(world),
                    meets::<1>(),
                )
                .add_frame_system_with(
                    FrameStage::Camera,
                    name,
                    |world, _| meet::<2>(world),
                    meets::<2>(),
                )
                .add_frame_system_in_with(
                    playing,
                    FrameStage::Ui,
                    name,
                    |world, _| meet::<3>(world),
                    meets::<3>(),
                )
                .add_fixed_system_in_mode_with(
                    Scene::Map,
                    FixedStage::Cleanup,
                    name,
                    |world, _| meet::<4>(world),
                    meets::<4>(),
                )
                .add_frame_system_in_mode_with(
                    Scene::Map,
                    FrameStage::Animate,
                    name,
                    |world, _| meet::<5>(world),
                    meets::<5>(),
                );
        }
        app.update(TICK, &[]);
        let world = app.world();
        let come = [
            &world.resource::<Pair<0>>().0,
            &world.resource::<Pair<1>>().0,
            &world.resource::<Pair<2>>().0,
            &world.resource::<Pair<3>>().0,
            &world.resource::<Pair<4>>().0,
            &world.resource::<Pair<5>>().0,
        ]
        .map(|come| come.load(Ordering::Acquire));
        assert_eq!(come, [2; 6]);
    }

    /// How often each kind of system ran: a tick's, then a frame's.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Runs(u32, u32);

    #[test]
    fn a_system_of_a_state_with_an_access_runs_in_that_state_alone() {
        for schedule in [ScheduleMode::Serial, ScheduleMode::Parallel] {
            let mut app = app(1, schedule)
                .insert_resource(StateMachine::new(GameState::InGame))
                .insert_resource(Runs::default())
                .add_fixed_system_in_with(
                    StateKind::InGame,
                    FixedStage::Gameplay,
                    "play",
                    |world, _| world.resource_mut::<Runs>().0 += 1,
                    // Not the state machine, which its condition reads.
                    Access::new().writes_resource::<Runs>(),
                )
                .add_frame_system_in_with(
                    StateKind::Paused,
                    FrameStage::Ui,
                    "menu",
                    |world, _| world.resource_mut::<Runs>().1 += 1,
                    Access::new().writes_resource::<Runs>(),
                );
            app.update(TICK, &[]);
            app.update(TICK, &[]);
            assert_eq!(*app.world().resource::<Runs>(), Runs(2, 0), "{schedule:?}");
            app.world()
                .resource_mut::<StateMachine>()
                .set(GameState::Paused);
            app.update(TICK, &[]);
            assert_eq!(*app.world().resource::<Runs>(), Runs(2, 1), "{schedule:?}");
        }
    }

    #[test]
    fn a_system_of_a_mode_with_an_access_runs_in_that_mode_alone() {
        for schedule in [ScheduleMode::Serial, ScheduleMode::Parallel] {
            let counts = || Access::new().writes_resource::<Runs>();
            let mut app = app(1, schedule)
                .insert_resource(StateMachine::new(GameState::InGame))
                .insert_resource(Runs::default())
                .add_mode(Scene::Map)
                // None of them names what its condition reads.
                .add_fixed_system_in_mode_with(
                    Scene::Battle,
                    FixedStage::Gameplay,
                    "fight",
                    |world, _| world.resource_mut::<Runs>().0 += 1,
                    counts(),
                )
                .add_frame_system_in_mode_with(
                    Scene::Battle,
                    FrameStage::Ui,
                    "fleet_bar",
                    |world, _| world.resource_mut::<Runs>().1 += 1,
                    counts(),
                )
                // One that asks for another mode changes what its condition
                // reads.
                .add_fixed_system_in_mode_with(
                    Scene::Map,
                    FixedStage::Gameplay,
                    "meet",
                    |world, _| world.resource_mut::<Modes<Scene>>().set(Scene::Battle),
                    Access::new().writes_resource::<Modes<Scene>>(),
                );
            let mut runs = || {
                app.update(TICK, &[]);
                *app.world().resource::<Runs>()
            };
            // The first tick is the map's, and its frame the battle's.
            assert_eq!(runs(), Runs(0, 1), "{schedule:?}");
            assert_eq!(runs(), Runs(1, 2), "{schedule:?}");
            let world = app.world();
            world.resource_mut::<StateMachine>().set(GameState::Paused);
            app.update(TICK, &[]);
            assert_eq!(*app.world().resource::<Runs>(), Runs(1, 3), "{schedule:?}");
        }
    }

    #[test]
    fn a_borrow_that_an_access_leaves_out_panics_under_both_schedules() {
        for schedule in [ScheduleMode::Serial, ScheduleMode::Parallel] {
            let mut tick = app(1, schedule).add_fixed_system_with(
                FixedStage::Gameplay,
                "sneaky_tick",
                |world, _| drop(world.write::<Velocity>()),
                Access::new().reads::<Velocity>(),
            );
            let mut frame = app(1, schedule).add_frame_system_with(
                FrameStage::Camera,
                "sneaky_frame",
                |world, _| drop(world.resource::<Clips>()),
                Access::new(),
            );
            for (app, system, borrowed) in [
                (&mut tick, "sneaky_tick", "Velocity"),
                (&mut frame, "sneaky_frame", "Clips"),
            ] {
                let caught = catch_unwind(AssertUnwindSafe(|| app.update(TICK, &[])));
                let payload = caught.expect_err("the borrow is outside the access");
                let said = payload.downcast_ref::<String>().expect("a message");
                assert!(
                    said.contains(system) && said.contains(borrowed),
                    "{schedule:?}: {said}"
                );
            }
        }
    }

    #[test]
    fn the_parallel_schedule_without_workers_warns_and_runs_the_systems() {
        let mut app = app(0, ScheduleMode::Parallel)
            .insert_resource(Runs::default())
            .add_fixed_system_with(
                FixedStage::Gameplay,
                "count",
                |world, _| world.resource_mut::<Runs>().0 += 1,
                Access::new().writes_resource::<Runs>(),
            );
        let warned = "the parallel schedule has no worker threads, so the systems run one after \
                      another: give the app some with `Config::threads`";
        // Other tests' records may come between, but not hundreds.
        assert!(
            log::tail(usize::MAX)
                .iter()
                .any(|record| record.contains("WARN") && record.ends_with(warned)),
            "no warning in the log"
        );
        app.update(TICK, &[]);
        assert_eq!(app.world().resource::<Runs>().0, 1);
    }
}
