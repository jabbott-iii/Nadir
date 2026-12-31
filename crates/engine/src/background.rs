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

//! Background jobs (roadmap M16.3, ADR-0128): the [`Jobs`] resource, which
//! runs work that takes longer than a tick on the job pool's workers, and
//! the engine's system that lands each job's result on its own tick.

use std::any::Any;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::mem;
use std::sync::{Mutex, PoisonError};

use nadir_core::jobs::{Background, BackgroundJob};
use nadir_core::log::debug;
use nadir_core::time::Tick;
use nadir_ecs::World;

use crate::Navigation;

/// Work that takes longer than a tick, such as a search across a large map:
/// a resource of every [`App`](crate::App), which runs each job in the
/// background and gives its result on a tick fixed when the job starts.
///
/// - **Starting.** [`Jobs::spawn`] takes a name, an input, a function that
///   uses it up, and a number of ticks. The workers of
///   [`Config::threads`](crate::Config::threads) run the jobs while the
///   ticks go on, in the order they were started.
/// - **Landing.** The result comes back that many ticks later, at the start
///   of the tick, before the game's first system: never sooner, even if it
///   is ready, and never later. If the job hasn't ended by then, the tick
///   waits for it; if no worker has begun it, the tick runs it there. So a
///   slow machine gives the same world as a fast one, and a replay matches.
///   At a high [`SimSpeed`](crate::SimSpeed), and in a
///   [`FastForward`](crate::FastForward), the ticks come sooner, so a job has
///   less time before its tick waits for it. With no workers, the default,
///   every job runs in the tick it lands on, and that tick takes as long as
///   the job does.
/// - **Taking.** [`Jobs::take`] gives the result, in the tick it lands on.
///   A result not taken is dropped as the next tick starts, so a job whose
///   entity is gone leaves nothing behind. Take it in a tick system: a
///   frame may run several ticks before its frame systems.
/// - **Counting.** The ticks counted are those that run while the game is
///   not paused, as for [`Timers`](crate::Timers), so the jobs' ticks stand
///   still with the world. The workers go on meanwhile.
/// - **Giving up.** [`Jobs::cancel`] drops a job. A save keeps no jobs, and
///   a load leaves those under way as they are: cancel those that the
///   loaded world has no use for, and start again what it needs.
///
/// The function must give the same result for the same input whenever it
/// runs, and on any thread, or replays won't match: it reads no clock, and
/// nothing that other threads change. It reads nothing of the world either,
/// so what it needs goes in its input, copied or behind an
/// [`Arc`](std::sync::Arc).
///
/// A tick that starts no job allocates nothing for this, once the lists have
/// grown to the most jobs they held. Starting a job allocates.
///
/// Dropping the app waits for the jobs that a worker has begun.
///
/// ```
/// use std::time::Duration;
///
/// use nadir::prelude::*;
///
/// /// The sum that a job is working out, then the sum.
/// #[derive(Default)]
/// struct Sum {
///     job: Option<JobId<u64>>,
///     sum: Option<u64>,
/// }
///
/// fn add_up(world: &World, _tick: &Tick) {
///     let mut jobs = world.resource_mut::<Jobs>();
///     let mut sum = world.resource_mut::<Sum>();
///     match sum.job {
///         None => {
///             let numbers: Vec<u64> = (1..=1_000).collect();
///             let job = jobs.spawn("add up", numbers, |numbers| numbers.iter().sum(), 30);
///             sum.job = Some(job);
///         }
///         Some(job) => {
///             if let Some(result) = jobs.take(job) {
///                 sum.sum = Some(result);
///             }
///         }
///     }
/// }
///
/// let mut app = App::new(Config {
///     threads: Workers::Auto,
///     ..Config::default()
/// })
/// .insert_resource(Sum::default())
/// .add_fixed_system(FixedStage::Gameplay, "add_up", add_up);
/// // The first tick starts the job, and the 31st has its result.
/// for tick in 1..=31 {
///     app.update(Duration::from_nanos(16_666_667), &[]);
///     let sum = app.world().resource::<Sum>().sum;
///     assert_eq!(sum, (tick == 31).then_some(500_500));
/// }
/// ```
pub struct Jobs {
    background: Background,
    /// The ticks that have started while the game was not paused.
    tick: u64,
    /// The id the next job gets.
    next_id: u64,
    /// The jobs whose tick has not come, by that tick, then in the order
    /// they were started.
    under_way: Vec<Started>,
    /// The jobs that landed this tick, whose results wait to be taken.
    landed: Vec<Started>,
}

/// A job that [`Jobs::spawn`] started, whose result is a `T`.
///
/// It is good for one app. [`Jobs`] never gives the same one again.
pub struct JobId<T> {
    id: u64,
    /// A function, so that an id is `Send` and `Sync` whatever its result
    /// is.
    result: PhantomData<fn() -> T>,
}

// By hand: derived, each would ask the same of `T`.
impl<T> Clone for JobId<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for JobId<T> {}

impl<T> PartialEq for JobId<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<T> Eq for JobId<T> {}

impl<T> Hash for JobId<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<T> fmt::Debug for JobId<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "JobId({})", self.id)
    }
}

/// A job, from its start until its result is taken.
struct Started {
    id: u64,
    name: &'static str,
    /// The tick it lands on, by [`Jobs::tick`].
    due: u64,
    /// In a mutex only so that [`Jobs`] is `Sync`, as a job's result need
    /// not be: it is reached through `&mut`, and never locked.
    job: Mutex<Box<dyn Job>>,
}

impl Started {
    fn job(&mut self) -> &mut dyn Job {
        // Nothing panics while holding it, since it is never locked.
        self.job
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
    }
}

/// A [`Held`] of any type.
trait Job: Any + Send {
    /// Waits for the result, or runs the job, and keeps the result.
    fn land(&mut self);
}

/// A job's result, or the job that will give it.
enum Held<T> {
    UnderWay(BackgroundJob<T>),
    Landed(T),
    /// Between the two, and after a job that panicked.
    Neither,
}

impl<T: Send + 'static> Job for Held<T> {
    fn land(&mut self) {
        if let Self::UnderWay(job) = mem::replace(self, Self::Neither) {
            *self = Self::Landed(job.wait());
        }
    }
}

impl Jobs {
    /// No jobs, at tick 0, to run on the workers of `background`.
    pub(crate) fn new(background: Background) -> Self {
        Self {
            background,
            tick: 0,
            next_id: 0,
            under_way: Vec::new(),
            landed: Vec::new(),
        }
    }

    /// Starts `function` on `input` in the background. Its result lands
    /// `ticks` ticks after this one, at the start of the tick, where
    /// [`Jobs::take`] gives it. Started between ticks, by a frame system or
    /// before the first tick, it counts from the last tick that ran. A wait
    /// of 0 counts as 1.
    ///
    /// Give it as many ticks as the job takes on the slowest machine the game
    /// is for: the tick it lands on waits for whatever is left of it.
    ///
    /// If the function panics, the tick it lands on panics, with `name` and
    /// the panic's message.
    pub fn spawn<I, T, F>(
        &mut self,
        name: &'static str,
        input: I,
        function: F,
        ticks: u64,
    ) -> JobId<T>
    where
        I: Send + 'static,
        T: Send + 'static,
        F: FnOnce(I) -> T + Send + 'static,
    {
        let id = self.next_id;
        self.next_id += 1;
        let due = self.tick.saturating_add(ticks.max(1));
        let job = self.background.spawn(name, move || function(input));
        let place = self.under_way.partition_point(|other| other.due <= due);
        let started = Started {
            id,
            name,
            due,
            job: Mutex::new(Box::new(Held::UnderWay(job))),
        };
        self.under_way.insert(place, started);
        JobId {
            id,
            result: PhantomData,
        }
    }

    /// The result of the job `id`, if it landed at the start of this tick.
    /// `None` before then, once it is taken, and from the next tick on.
    pub fn take<T: Send + 'static>(&mut self, id: JobId<T>) -> Option<T> {
        // The type is checked too, for an id of another app's.
        let place = self.landed.iter_mut().position(|landed| {
            landed.id == id.id && {
                let job: &dyn Any = landed.job();
                job.is::<Held<T>>()
            }
        })?;
        let job: Box<dyn Any> = self
            .landed
            .swap_remove(place)
            .job
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        match job.downcast().map(|held| *held) {
            Ok(Held::Landed(result)) => Some(result),
            _ => None,
        }
    }

    /// Whether the job `id` is still to land. Once it is not, and
    /// [`Jobs::take`] gives nothing, its result was taken or dropped, or the
    /// job was cancelled.
    pub fn is_pending<T>(&self, id: JobId<T>) -> bool {
        self.under_way.iter().any(|job| job.id == id.id)
    }

    /// Gives up the job `id`, or drops its result if it landed this tick.
    /// Whether there was either. A job that no worker has begun never runs;
    /// one that runs goes on to its end, but no tick waits for it.
    pub fn cancel<T>(&mut self, id: JobId<T>) -> bool {
        for list in [&mut self.under_way, &mut self.landed] {
            if let Some(place) = list.iter().position(|job| job.id == id.id) {
                list.remove(place);
                return true;
            }
        }
        false
    }

    /// Starts a tick: drops the results left from the last, then lands the
    /// jobs due.
    fn land(&mut self) {
        for left in self.landed.drain(..) {
            debug!(
                "the result of the job `{}` was dropped: no system took it in its tick",
                left.name
            );
        }
        self.tick = self.tick.saturating_add(1);
        let due = self.under_way.partition_point(|job| job.due <= self.tick);
        self.landed.extend(self.under_way.drain(..due));
        for landed in &mut self.landed {
            landed.job().land();
        }
    }
}

impl fmt::Debug for Jobs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Jobs")
            .field("tick", &self.tick)
            .field("under_way", &self.under_way.len())
            .field("landed", &self.landed.len())
            .finish_non_exhaustive()
    }
}

/// `nadir::jobs`, in the tick stage `Input`: lands the background jobs due
/// this tick, and gives [`Navigation`] the paths among them.
pub(crate) fn land(world: &World, _tick: &Tick) {
    let mut jobs = world.resource_mut::<Jobs>();
    jobs.land();
    world.resource_mut::<Navigation>().take_paths(&mut jobs);
}

#[cfg(test)]
mod tests;
