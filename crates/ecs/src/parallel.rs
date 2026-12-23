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

//! Running a schedule's stages on several threads: the systems whose
//! accesses don't conflict at the same time, and the rest in order.
//!
//! No thread can borrow the caller's `&mut World` for longer than a call, and
//! a scope that could would spawn threads each tick. So the world is moved
//! into an [`Arc`] for the run, which each thread clones for as long as it
//! runs a system, and moved back once every clone is gone.

use std::any::Any;
use std::mem;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use nadir_core::jobs::Background;

use crate::World;
use crate::schedule::Entry;

/// What the stages of a tick, or of a frame, need to run on several threads.
/// `C` is what each system is given: the tick, or the frame.
pub(crate) struct Crew<C> {
    workers: Background,
    /// An empty world between runs. During one, the world that is run.
    spare: Arc<World>,
    /// Made by the first run after a change to the schedule.
    plan: Option<Arc<Plan<C>>>,
    team: Arc<Team<C>>,
    /// What a worker is invited to do: run systems of the team's.
    work: Arc<dyn Fn() + Send + Sync>,
}

impl<C: Copy + Send + 'static> Crew<C> {
    pub(crate) fn new(workers: Background) -> Self {
        let team = Arc::new(Team {
            wave: Mutex::new(Wave::default()),
            ended: Condvar::new(),
        });
        let theirs = Arc::clone(&team);
        Self {
            workers,
            spare: Arc::new(World::new()),
            plan: None,
            team,
            work: Arc::new(move || {
                if theirs.work().running == 0 {
                    theirs.ended.notify_one();
                }
            }),
        }
    }

    /// Forgets the order of the systems, which were changed.
    pub(crate) fn forget_plan(&mut self) {
        self.plan = None;
    }

    /// Runs every system of `stages` on `world`. If one panics, the panic
    /// goes on here once no other thread uses the world, which is whole.
    pub(crate) fn run(&mut self, world: &mut World, stages: &[Vec<Entry<C>>], context: &C) {
        let plan = self.plan.get_or_insert_with(|| Arc::new(Plan::new(stages)));
        world.make_queues(plan.systems.len());
        let lent = Lent::new(world, &mut self.spare);
        for wave in &plan.waves {
            // One system alone runs here: it may need this thread, and the
            // workers are free for a loop that it splits.
            if let [alone] = &plan.systems[wave.clone()] {
                alone.entry.run(lent.to, context, alone.queue);
                continue;
            }
            self.team.begin(Wave {
                shared: Some(Shared {
                    world: Arc::clone(lent.to),
                    plan: Arc::clone(plan),
                    context: *context,
                }),
                left: wave.clone(),
                ..Wave::default()
            });
            self.workers.invite(&self.work, wave.len() - 1);
            drop(self.team.work());
            if let Some(payload) = self.team.end() {
                resume_unwind(payload);
            }
        }
    }
}

/// A world moved into an [`Arc`], and moved back when this is dropped, also
/// by a panic.
struct Lent<'a> {
    from: &'a mut World,
    to: &'a mut Arc<World>,
}

impl<'a> Lent<'a> {
    fn new(from: &'a mut World, to: &'a mut Arc<World>) -> Self {
        let mut lent = Self { from, to };
        lent.swap();
        lent
    }

    fn swap(&mut self) {
        let to = Arc::get_mut(self.to).expect("each thread drops its clone before a wave ends");
        mem::swap(self.from, to);
    }
}

impl Drop for Lent<'_> {
    fn drop(&mut self) {
        self.swap();
    }
}

/// The order that a schedule's systems are taken in.
struct Plan<C> {
    /// By wave, then in the order they were added.
    systems: Vec<Planned<C>>,
    /// Where each wave lies in `systems`: the systems that run at the same
    /// time. A wave ends before the next begins.
    waves: Vec<Range<usize>>,
}

/// A system, and the place of its command queue in the world, from 1.
/// The queues are in the order the serial schedule runs the systems.
#[derive(Clone)]
struct Planned<C> {
    queue: usize,
    entry: Entry<C>,
}

impl<C: Clone> Plan<C> {
    fn new(stages: &[Vec<Entry<C>>]) -> Self {
        let (mut systems, mut waves) = (Vec::new(), Vec::new());
        let mut queue = 0;
        for stage in stages {
            let numbers = waves_of(stage);
            for number in 0..stage.len() {
                let start = systems.len();
                for (at, entry) in stage.iter().enumerate() {
                    if numbers[at] == number {
                        systems.push(Planned {
                            queue: queue + at + 1,
                            entry: entry.clone(),
                        });
                    }
                }
                if systems.len() > start {
                    waves.push(start..systems.len());
                }
            }
            queue += stage.len();
        }
        Self { systems, waves }
    }
}

/// The wave of each of a stage's systems: the first one after those of every
/// earlier system that it conflicts with.
fn waves_of<C>(stage: &[Entry<C>]) -> Vec<usize> {
    let mut waves: Vec<usize> = Vec::with_capacity(stage.len());
    for (at, entry) in stage.iter().enumerate() {
        let earlier = stage[..at].iter().zip(&waves);
        let wave = earlier
            .filter(|(other, _)| other.conflicts_with(entry))
            .map(|(_, wave)| wave + 1)
            .max();
        waves.push(wave.unwrap_or(0));
    }
    waves
}

/// What the threads that run a wave share.
struct Team<C> {
    wave: Mutex<Wave<C>>,
    /// Told when no system of the wave runs, and none is left to begin.
    ended: Condvar,
}

/// The systems that run at the same time.
struct Wave<C> {
    /// `None` between waves.
    shared: Option<Shared<C>>,
    /// The systems that no thread has taken, in the plan.
    left: Range<usize>,
    /// How many systems run.
    running: usize,
    /// The panic of the first system in the plan that ended in one.
    panic: Option<(usize, Payload)>,
}

/// What a thread needs to run a system of a wave.
struct Shared<C> {
    world: Arc<World>,
    plan: Arc<Plan<C>>,
    context: C,
}

/// What a panic carries.
type Payload = Box<dyn Any + Send>;

impl<C> Default for Wave<C> {
    fn default() -> Self {
        Self {
            shared: None,
            left: 0..0,
            running: 0,
            panic: None,
        }
    }
}

impl<C: Copy> Wave<C> {
    /// Takes the next system to run, with its place in the plan.
    fn take(&mut self) -> Option<(usize, Planned<C>, Arc<World>, C)> {
        let shared = self.shared.as_ref()?;
        let at = self.left.next()?;
        self.running += 1;
        let system = shared.plan.systems[at].clone();
        Some((at, system, Arc::clone(&shared.world), shared.context))
    }
}

impl<C: Copy> Team<C> {
    fn lock(&self) -> MutexGuard<'_, Wave<C>> {
        // No system runs under the lock, so a panic leaves the wave whole.
        self.wave.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, wave: Wave<C>) {
        *self.lock() = wave;
    }

    /// Runs systems until none is left to begin. Gives the wave as this
    /// thread left it.
    fn work(&self) -> MutexGuard<'_, Wave<C>> {
        let mut wave = self.lock();
        while let Some((at, system, world, context)) = wave.take() {
            drop(wave);
            // Unwind safe: the panic goes on in the thread that runs the
            // schedule, so its caller sees the world as after any panic.
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                system.entry.run(&world, &context, system.queue);
            }));
            // Before the system counts as ended, when the world goes back.
            drop(world);
            wave = self.lock();
            wave.running -= 1;
            if let Err(payload) = outcome {
                // Systems are taken in order, so every earlier one has begun,
                // and the first panic is the same however the threads ran.
                wave.left.start = wave.left.end;
                if wave.panic.as_ref().is_none_or(|&(first, _)| at < first) {
                    wave.panic = Some((at, payload));
                }
            }
        }
        wave
    }

    /// Waits for the systems that other threads run, and lets go of the
    /// world. Gives the panic, if there was one.
    fn end(&self) -> Option<Payload> {
        let mut wave = self
            .ended
            .wait_while(self.lock(), |wave| wave.running > 0)
            .unwrap_or_else(PoisonError::into_inner);
        wave.shared = None;
        wave.panic.take().map(|(_, payload)| payload)
    }
}

#[cfg(test)]
mod tests;
