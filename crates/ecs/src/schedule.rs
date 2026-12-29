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

//! [`Schedule`]: the systems, in stages, and the order they run in.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError, TryLockError};

use nadir_core::jobs::Background;
use nadir_core::time::{Frame, Tick};

use crate::parallel::Crew;
use crate::system::{Grant, GrantScope, SystemScope};
use crate::{Access, World};

/// The stages of a tick, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FixedStage {
    /// Reading the latched input into the world.
    Input,
    /// Game logic: AI, abilities, damage.
    Gameplay,
    /// Moving things, with collision.
    Movement,
    /// What follows from the moves: children follow parents, triggers.
    PostMovement,
    /// The end of the tick: timers, despawns.
    Cleanup,
}

impl FixedStage {
    /// Every stage, in order.
    pub const ALL: [Self; 5] = [
        Self::Input,
        Self::Gameplay,
        Self::Movement,
        Self::PostMovement,
        Self::Cleanup,
    ];
}

/// The stages of a frame, after its ticks, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameStage {
    /// Animation playback.
    Animate,
    /// The camera, between the ticks' positions.
    Camera,
    /// The interface.
    Ui,
    /// Filling the frame to draw from the world.
    Extract,
}

impl FrameStage {
    /// Every stage, in order.
    pub const ALL: [Self; 4] = [Self::Animate, Self::Camera, Self::Ui, Self::Extract];
}

/// A system that runs once a tick.
pub type FixedSystem = fn(&World, &Tick);
/// A system that runs once a frame.
pub type FrameSystem = fn(&World, &Frame);
/// Whether a system runs: asked right before each time it would.
pub type RunCondition = fn(&World) -> bool;

/// A system and what it needs to run.
#[derive(Clone)]
pub(crate) struct Entry<C> {
    name: &'static str,
    run: fn(&World, &C),
    condition: Option<RunCondition>,
    /// What it may borrow: anything, if `None`.
    access: Option<Arc<Access>>,
}

impl<C> Entry<C> {
    /// Whether it must not run at the same time as `other`.
    pub(crate) fn conflicts_with(&self, other: &Self) -> bool {
        match (&self.access, &other.access) {
            (Some(mine), Some(others)) => mine.conflicts_with(others),
            _ => true,
        }
    }

    /// Runs it, if its condition holds, named for panic messages, timed for
    /// the profiler, and held to its access. Its commands go to `queue`, a
    /// place in the world's queues.
    pub(crate) fn run(&self, world: &World, context: &C, queue: usize) {
        let _named = SystemScope::enter(self.name);
        let _granted = (queue > 0 || self.access.is_some())
            .then(|| GrantScope::enter(Grant::new(world, self.access.clone(), queue)));
        nadir_core::profile_scope!(self.name);
        if self.condition.is_none_or(|condition| condition(world)) {
            (self.run)(world, context);
        }
    }

    fn info(&self, stage: Stage) -> SystemInfo<'_> {
        SystemInfo {
            stage,
            name: self.name,
            conditional: self.condition.is_some(),
            access: self.access.as_deref(),
        }
    }
}

/// A stage, of a tick or of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    /// A stage of each tick.
    Fixed(FixedStage),
    /// A stage of each frame.
    Frame(FrameStage),
}

/// One system, as [`Schedule::describe`] lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemInfo<'a> {
    /// Its stage.
    pub stage: Stage,
    /// Its name.
    pub name: &'static str,
    /// Whether a run condition decides each time if it runs.
    pub conditional: bool,
    /// The access it was added with, if any.
    pub access: Option<&'a Access>,
}

impl fmt::Display for SystemInfo<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.stage {
            Stage::Fixed(stage) => write!(f, "tick  {stage:?}: {}", self.name)?,
            Stage::Frame(stage) => write!(f, "frame {stage:?}: {}", self.name)?,
        }
        if self.conditional {
            write!(f, " (conditional)")?;
        }
        if let Some(access) = self.access {
            write!(f, " [{access}]")?;
        }
        Ok(())
    }
}

/// The systems of a game, by stage. They run strictly in stage order, then
/// in the order they were added, one at a time. Nothing is reordered.
///
/// [`Schedule::set_workers`] makes it the parallel schedule, which runs
/// systems of one stage at the same time, those whose [`Access`] allows it.
/// The world comes out the same.
///
/// ```
/// use nadir_core::time::Tick;
/// use nadir_ecs::{FixedStage, Schedule, World};
///
/// struct Ticks(u64);
///
/// let mut world = World::new();
/// world.insert_resource(Ticks(0));
/// let mut schedule = Schedule::new();
/// schedule.add_fixed(FixedStage::Gameplay, "count", |world, _| {
///     world.resource_mut::<Ticks>().0 += 1;
/// });
/// schedule.run_fixed(&mut world, &Tick { index: 0, dt: 1.0 / 60.0 });
/// assert_eq!(world.resource::<Ticks>().0, 1);
/// ```
pub struct Schedule {
    fixed: [Vec<Entry<Tick>>; FixedStage::ALL.len()],
    frame: [Vec<Entry<Frame>>; FrameStage::ALL.len()],
    /// `None` for the serial schedule.
    parallel: Option<Parallel>,
}

/// What the parallel schedule keeps. A run holds its lock from end to end.
struct Parallel {
    fixed: Mutex<Crew<Tick>>,
    frame: Mutex<Crew<Frame>>,
}

impl Schedule {
    /// A schedule with no systems.
    pub fn new() -> Self {
        Self {
            fixed: std::array::from_fn(|_| Vec::new()),
            frame: std::array::from_fn(|_| Vec::new()),
            parallel: None,
        }
    }

    /// Chooses the parallel schedule, on `workers` and the thread that runs
    /// it, or with `None` the serial one, which a new schedule is.
    ///
    /// Under the parallel schedule, the systems of a stage whose accesses
    /// don't conflict run at the same time. Two that conflict keep the order
    /// they were added in, and a system added without an access runs alone,
    /// on the thread that runs the schedule. The stages keep their order, and
    /// each ends before the next begins.
    ///
    /// Each system's commands are kept apart, and made in the order of the
    /// systems. So the world comes out as the serial schedule leaves it, if
    /// each access names all that its system uses ([`Access`] says what that
    /// is). What systems do outside the world, such as logging, may come in
    /// another order.
    ///
    /// A run allocates nothing once its buffers have grown. A worker that is
    /// busy with a background job is not waited for. If a system panics,
    /// those that others have begun end first, then the panic goes on in the
    /// caller; systems after it in the stage may have run.
    ///
    /// ```
    /// use nadir_core::jobs::JobPool;
    /// use nadir_core::time::Tick;
    /// use nadir_ecs::{Access, FixedStage, Schedule, World};
    ///
    /// struct Score(u32);
    /// struct Wind(f32);
    ///
    /// let mut world = World::new();
    /// world.insert_resource(Score(0));
    /// world.insert_resource(Wind(0.0));
    /// let mut schedule = Schedule::new();
    /// schedule
    ///     .add_fixed_with(
    ///         FixedStage::Gameplay,
    ///         "score",
    ///         |world, _| world.resource_mut::<Score>().0 += 1,
    ///         Access::new().writes_resource::<Score>(),
    ///     )
    ///     .add_fixed_with(
    ///         FixedStage::Gameplay,
    ///         "blow",
    ///         |world, tick| world.resource_mut::<Wind>().0 += tick.dt,
    ///         Access::new().writes_resource::<Wind>(),
    ///     );
    /// let pool = JobPool::new(1);
    /// schedule.set_workers(Some(pool.background()));
    /// schedule.run_fixed(&mut world, &Tick { index: 0, dt: 0.5 });
    /// assert_eq!((world.resource::<Score>().0, world.resource::<Wind>().0), (1, 0.5));
    /// ```
    pub fn set_workers(&mut self, workers: Option<Background>) -> &mut Self {
        self.parallel = workers.map(|workers| Parallel {
            fixed: Mutex::new(Crew::new(workers.clone())),
            frame: Mutex::new(Crew::new(workers)),
        });
        self
    }

    fn push_fixed(&mut self, stage: FixedStage, entry: Entry<Tick>) -> &mut Self {
        self.fixed[stage as usize].push(entry);
        if let Some(parallel) = &mut self.parallel {
            let crew = parallel.fixed.get_mut();
            crew.unwrap_or_else(PoisonError::into_inner).forget_plan();
        }
        self
    }

    fn push_frame(&mut self, stage: FrameStage, entry: Entry<Frame>) -> &mut Self {
        self.frame[stage as usize].push(entry);
        if let Some(parallel) = &mut self.parallel {
            let crew = parallel.frame.get_mut();
            crew.unwrap_or_else(PoisonError::into_inner).forget_plan();
        }
        self
    }

    /// Adds a system to a stage of each tick, after the stage's others.
    pub fn add_fixed(
        &mut self,
        stage: FixedStage,
        name: &'static str,
        run: FixedSystem,
    ) -> &mut Self {
        let entry = Entry {
            name,
            run,
            condition: None,
            access: None,
        };
        self.push_fixed(stage, entry)
    }

    /// Adds a system to a stage of each tick, to run when `condition` holds.
    pub fn add_fixed_if(
        &mut self,
        stage: FixedStage,
        name: &'static str,
        run: FixedSystem,
        condition: RunCondition,
    ) -> &mut Self {
        let entry = Entry {
            name,
            run,
            condition: Some(condition),
            access: None,
        };
        self.push_fixed(stage, entry)
    }

    /// Adds a system to a stage of each tick, as [`Schedule::add_fixed`]
    /// does, with the types it reads and writes. The parallel schedule may
    /// run it at the same time as others, on any thread.
    ///
    /// A borrow that `access` leaves out panics, under both schedules.
    pub fn add_fixed_with(
        &mut self,
        stage: FixedStage,
        name: &'static str,
        run: FixedSystem,
        access: Access,
    ) -> &mut Self {
        let entry = Entry {
            name,
            run,
            condition: None,
            access: Some(Arc::new(access)),
        };
        self.push_fixed(stage, entry)
    }

    /// Adds a system as [`Schedule::add_fixed_with`] does, to run when
    /// `condition` holds. `access` lists what `condition` reads too.
    pub fn add_fixed_if_with(
        &mut self,
        stage: FixedStage,
        name: &'static str,
        run: FixedSystem,
        condition: RunCondition,
        access: Access,
    ) -> &mut Self {
        let entry = Entry {
            name,
            run,
            condition: Some(condition),
            access: Some(Arc::new(access)),
        };
        self.push_fixed(stage, entry)
    }

    /// Adds a system to a stage of each frame, after the stage's others.
    pub fn add_frame(
        &mut self,
        stage: FrameStage,
        name: &'static str,
        run: FrameSystem,
    ) -> &mut Self {
        let entry = Entry {
            name,
            run,
            condition: None,
            access: None,
        };
        self.push_frame(stage, entry)
    }

    /// Adds a system to a stage of each frame, to run when `condition`
    /// holds.
    pub fn add_frame_if(
        &mut self,
        stage: FrameStage,
        name: &'static str,
        run: FrameSystem,
        condition: RunCondition,
    ) -> &mut Self {
        let entry = Entry {
            name,
            run,
            condition: Some(condition),
            access: None,
        };
        self.push_frame(stage, entry)
    }

    /// Adds a system to a stage of each frame, as [`Schedule::add_frame`]
    /// does, with the types it reads and writes. The parallel schedule may
    /// run it at the same time as others, on any thread.
    ///
    /// A borrow that `access` leaves out panics, under both schedules.
    pub fn add_frame_with(
        &mut self,
        stage: FrameStage,
        name: &'static str,
        run: FrameSystem,
        access: Access,
    ) -> &mut Self {
        let entry = Entry {
            name,
            run,
            condition: None,
            access: Some(Arc::new(access)),
        };
        self.push_frame(stage, entry)
    }

    /// Adds a system as [`Schedule::add_frame_with`] does, to run when
    /// `condition` holds. `access` lists what `condition` reads too.
    pub fn add_frame_if_with(
        &mut self,
        stage: FrameStage,
        name: &'static str,
        run: FrameSystem,
        condition: RunCondition,
        access: Access,
    ) -> &mut Self {
        let entry = Entry {
            name,
            run,
            condition: Some(condition),
            access: Some(Arc::new(access)),
        };
        self.push_frame(stage, entry)
    }

    /// Runs one tick: clears the events' tick buffers, runs the fixed
    /// stages' systems, then applies their commands.
    pub fn run_fixed(&self, world: &mut World, tick: &Tick) {
        world.clear_tick_events();
        let crew = self.parallel.as_ref().map(|parallel| &parallel.fixed);
        run_stages(world, &self.fixed, crew, tick);
        world.apply_commands();
    }

    /// Runs the frame, after its ticks: runs the frame stages' systems,
    /// applies their commands, then clears the events' frame buffers, and
    /// their tick buffers too if the frame had no tick.
    pub fn run_frame(&self, world: &mut World, frame: &Frame) {
        let crew = self.parallel.as_ref().map(|parallel| &parallel.frame);
        run_stages(world, &self.frame, crew, frame);
        world.apply_commands();
        world.clear_frame_events();
    }

    /// The tick's systems, by stage, for the tests of the plan.
    #[cfg(test)]
    pub(crate) fn fixed_entries(&self) -> &[Vec<Entry<Tick>>] {
        &self.fixed
    }

    /// Every system, in the order they run: the tick's, then the frame's.
    /// The parallel schedule's order is this one too, except that it runs
    /// some at the same time.
    pub fn describe(&self) -> impl Iterator<Item = SystemInfo<'_>> + '_ {
        let fixed = FixedStage::ALL.iter().zip(&self.fixed);
        let frame = FrameStage::ALL.iter().zip(&self.frame);
        let fixed = fixed.flat_map(|(&stage, entries)| {
            entries
                .iter()
                .map(move |entry| entry.info(Stage::Fixed(stage)))
        });
        fixed.chain(frame.flat_map(|(&stage, entries)| {
            entries
                .iter()
                .map(move |entry| entry.info(Stage::Frame(stage)))
        }))
    }
}

impl Default for Schedule {
    fn default() -> Self {
        Self::new()
    }
}

/// Runs every system of `stages`: with `crew` if there is one, and else one
/// at a time.
fn run_stages<C: Copy + Send + 'static>(
    world: &mut World,
    stages: &[Vec<Entry<C>>],
    crew: Option<&Mutex<Crew<C>>>,
    context: &C,
) {
    // A crew in use is not waited for: a system may be running this schedule,
    // on a world of its own. A panic leaves a crew ready for its next run.
    let crew = crew.and_then(|crew| match crew.try_lock() {
        Ok(crew) => Some(crew),
        Err(TryLockError::Poisoned(crew)) => Some(crew.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    });
    if let Some(mut crew) = crew {
        return crew.run(world, stages, context);
    }
    for entry in stages.iter().flatten() {
        entry.run(world, context, 0);
    }
}

/// Runs `system` once, with `context`, as the schedule runs its own: under
/// `name`, which a borrow that panics in it names, and inside
/// `nadir_core::profile_scope!` of that name. It applies no commands.
///
/// For systems that run outside the stages, such as the enter and exit
/// systems of nadir-scene's game states, which run between ticks.
///
/// ```
/// use nadir_ecs::{World, run_system};
///
/// struct Visits(u32);
///
/// let mut world = World::new();
/// world.insert_resource(Visits(0));
/// run_system(&world, "visit", |world, by: &u32| world.resource_mut::<Visits>().0 += by, &2);
/// assert_eq!(world.resource::<Visits>().0, 2);
/// ```
pub fn run_system<C>(world: &World, name: &'static str, system: fn(&World, &C), context: &C) {
    let _named = SystemScope::enter(name);
    nadir_core::profile_scope!(name);
    system(world, context);
}
