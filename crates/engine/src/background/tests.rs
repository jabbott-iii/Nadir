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

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use nadir_core::jobs::JobPool;
use nadir_ecs::FixedStage;
use nadir_scene::{GameState, StateMachine};

use super::*;
use crate::{App, Config, Workers};

/// A tick, as the app's clock counts it.
const TICK: Duration = Duration::from_nanos(16_666_667);

fn app(workers: usize) -> App {
    App::new(Config {
        threads: Workers::Count(workers),
        ..Config::default()
    })
}

fn tick(app: &mut App) {
    app.update(TICK, &[]);
}

/// Starts `function` between the ticks of `app`.
fn spawn<T: Send + 'static>(
    app: &App,
    function: impl FnOnce(()) -> T + Send + 'static,
    ticks: u64,
) -> JobId<T> {
    let mut jobs = app.world().resource_mut::<Jobs>();
    jobs.spawn("test", (), function, ticks)
}

fn take<T: Send + 'static>(app: &App, id: JobId<T>) -> Option<T> {
    app.world().resource_mut::<Jobs>().take(id)
}

fn pending<T>(app: &App, id: JobId<T>) -> bool {
    app.world().resource::<Jobs>().is_pending(id)
}

/// The tick each job landed on, as the game's first system of a tick sees it.
#[derive(Default)]
struct Seen {
    job: Option<JobId<u32>>,
    started: u64,
    landed: Vec<(u64, u32)>,
}

/// In the tick's first stage: takes the job's result, and starts one in tick 3.
fn watch(world: &World, tick: &Tick) {
    let mut jobs = world.resource_mut::<Jobs>();
    let mut seen = world.resource_mut::<Seen>();
    if let Some(job) = seen.job
        && let Some(result) = jobs.take(job)
    {
        seen.landed.push((tick.index, result));
    }
    if seen.job.is_none() && tick.index == 3 {
        seen.started = tick.index;
        seen.job = Some(jobs.spawn("double", 21, |n: u32| n * 2, 5));
    }
}

#[test]
fn a_result_lands_as_many_ticks_after_its_start_as_asked() {
    for workers in [0, 1, 4] {
        let mut app = app(workers)
            .insert_resource(Seen::default())
            .add_fixed_system(FixedStage::Input, "watch", watch);
        for _ in 0..12 {
            tick(&mut app);
            // Long enough for a worker to have the result ready early.
            thread::sleep(Duration::from_millis(1));
        }
        let seen = app.world().resource::<Seen>();
        assert_eq!(seen.started, 3);
        assert_eq!(seen.landed, [(8, 42)], "{workers} workers");
    }
}

#[test]
fn a_job_started_between_ticks_counts_from_the_last_tick() {
    let mut app = app(1);
    let first = spawn(&app, |()| 'a', 1);
    let none = spawn(&app, |()| 'b', 0);
    let second = spawn(&app, |()| 'c', 2);
    assert_eq!(take(&app, first), None);
    tick(&mut app);
    assert_eq!(take(&app, first), Some('a'));
    assert_eq!(take(&app, none), Some('b'), "a wait of 0 counts as 1");
    assert_eq!(take(&app, second), None);
    tick(&mut app);
    assert_eq!(take(&app, second), Some('c'));
    let last = spawn(&app, |()| 'd', 1);
    tick(&mut app);
    assert_eq!(take(&app, last), Some('d'));
}

#[test]
fn a_tick_waits_for_a_job_that_is_late() {
    for workers in [0, 1] {
        let mut app = app(workers);
        let ended = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&ended);
        let late = move |()| {
            thread::sleep(Duration::from_millis(60));
            counter.fetch_add(1, Ordering::SeqCst);
            7
        };
        let job = spawn(&app, late, 3);
        for index in 1..=3 {
            assert!(pending(&app, job), "before tick {index}");
            tick(&mut app);
            if index < 3 {
                assert_eq!(take(&app, job), None, "tick {index}");
            }
        }
        assert_eq!(ended.load(Ordering::SeqCst), 1);
        assert_eq!(take(&app, job), Some(7), "{workers} workers");
        assert!(!pending(&app, job));
    }
}

#[test]
fn with_no_workers_a_job_runs_in_the_tick_it_lands_on() {
    let mut app = app(0);
    let job = spawn(&app, |()| thread::current().id(), 2);
    let ran = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&ran);
    spawn(&app, move |()| counter.fetch_add(1, Ordering::SeqCst), 2);
    tick(&mut app);
    assert_eq!(ran.load(Ordering::SeqCst), 0);
    tick(&mut app);
    assert_eq!(ran.load(Ordering::SeqCst), 1);
    assert_eq!(take(&app, job), Some(thread::current().id()));
}

#[test]
fn jobs_of_every_result_land_together_and_run_by_tick_then_by_start() {
    let mut app = app(0);
    // With no workers, they run as they land: the order shows.
    let order = Arc::new(std::sync::Mutex::new(Vec::new()));
    let note = |name: &'static str| {
        let order = Arc::clone(&order);
        move |()| order.lock().unwrap().push(name)
    };
    spawn(&app, note("third"), 2);
    spawn(&app, note("first"), 1);
    spawn(&app, note("fourth"), 2);
    spawn(&app, note("last"), 3);
    // A wait of 0 counts as 1, so it keeps its place.
    spawn(&app, note("second"), 0);
    let number = spawn(&app, |()| 1.5_f32, 2);
    let text = spawn(&app, |()| "text".to_string(), 2);
    tick(&mut app);
    assert_eq!(*order.lock().unwrap(), ["first", "second"]);
    tick(&mut app);
    assert_eq!(
        *order.lock().unwrap(),
        ["first", "second", "third", "fourth"]
    );
    assert_eq!(take(&app, text).as_deref(), Some("text"));
    assert_eq!(take(&app, number), Some(1.5));
}

/// Counts itself as it is dropped.
struct Dropped(Arc<AtomicUsize>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn a_result_is_given_once_and_only_in_its_tick() {
    let mut app = app(0);
    let drops = Arc::new(AtomicUsize::new(0));
    let result = || {
        let drops = Arc::clone(&drops);
        move |()| Dropped(drops)
    };
    let taken = spawn(&app, result(), 1);
    let left = spawn(&app, result(), 1);
    tick(&mut app);
    let held = take(&app, taken).expect("it landed");
    assert!(take(&app, taken).is_none(), "taken already");
    assert!(!pending(&app, left));
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    tick(&mut app);
    // The one no one took is gone, and the other is its taker's.
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert!(take(&app, left).is_none());
    drop(held);
    assert_eq!(drops.load(Ordering::SeqCst), 2);
}

#[test]
fn a_cancelled_job_never_runs_and_no_tick_waits_for_it() {
    let mut app = app(0);
    let ran = Arc::new(AtomicUsize::new(0));
    let count = || {
        let ran = Arc::clone(&ran);
        move |()| ran.fetch_add(1, Ordering::SeqCst)
    };
    let kept = spawn(&app, count(), 2);
    let gone = spawn(&app, count(), 2);
    let landed = spawn(&app, |()| 'x', 1);
    let cancel = |id| app.world().resource_mut::<Jobs>().cancel(id);
    assert!(cancel(gone));
    assert!(!cancel(gone), "it is gone already");
    assert!(!pending(&app, gone));
    assert!(pending(&app, kept));
    tick(&mut app);
    // One that has landed loses its result.
    assert!(app.world().resource_mut::<Jobs>().cancel(landed));
    assert_eq!(take(&app, landed), None);
    tick(&mut app);
    assert_eq!(ran.load(Ordering::SeqCst), 1);
    assert_eq!(take(&app, kept), Some(0));
    assert_eq!(take(&app, gone), None);
}

#[test]
fn the_ticks_of_a_paused_game_do_not_count() {
    for workers in [0, 1] {
        let mut app = app(workers);
        // The first frame enters the state the game starts in.
        app.world()
            .resource_mut::<StateMachine>()
            .set(GameState::InGame);
        tick(&mut app);
        let job = spawn(&app, |()| 'p', 2);
        tick(&mut app);
        app.world()
            .resource_mut::<StateMachine>()
            .set(GameState::Paused);
        for _ in 0..5 {
            tick(&mut app);
            assert!(pending(&app, job));
        }
        app.world()
            .resource_mut::<StateMachine>()
            .set(GameState::InGame);
        tick(&mut app);
        assert_eq!(take(&app, job), Some('p'), "{workers} workers");
    }
}

#[test]
fn a_job_s_panic_ends_the_tick_it_lands_on_with_its_name() {
    for workers in [0, 1] {
        let mut app = app(workers);
        spawn(&app, |()| -> u8 { panic!("no {}", "route") }, 2);
        tick(&mut app);
        let ended = catch_unwind(AssertUnwindSafe(|| tick(&mut app)));
        let payload = ended.expect_err("the second tick panics");
        let text = payload.downcast_ref::<String>().expect("a message");
        assert_eq!(text, "background job `test` panicked: no route");
    }
}

#[test]
fn an_id_can_go_in_a_component_and_is_its_job_s_alone() {
    fn shared<T: Send + Sync + Copy>() {}
    // Whatever the result is.
    shared::<JobId<Cell<String>>>();
    let app = app(0);
    let one = spawn(&app, |()| 1, 1);
    let two = spawn(&app, |()| 2, 1);
    let copy = one;
    assert_eq!(one, copy);
    assert_ne!(one, two);
    assert_eq!(format!("{one:?} {two:?}"), "JobId(0) JobId(1)");
    let ids: std::collections::HashSet<_> = [one, two, copy].into();
    assert_eq!(ids.len(), 2);
    assert_eq!(
        format!("{:?}", app.world().resource::<Jobs>()),
        "Jobs { tick: 0, under_way: 2, landed: 0, .. }"
    );
}

#[test]
fn threads_can_share_the_jobs_even_when_a_result_is_one_thread_s_at_a_time() {
    fn shared<T: Send + Sync>() {}
    shared::<Jobs>();
    let mut app = app(0);
    let id = spawn(&app, |()| Cell::new(7), 1);
    tick(&mut app);
    assert_eq!(take(&app, id).map(|result| result.get()), Some(7));
}

#[test]
fn an_id_of_another_app_s_job_takes_nothing_of_another_type() {
    let (mut mine, theirs) = (app(0), app(0));
    let number = spawn(&mine, |()| 1_u8, 1);
    let text = spawn(&theirs, |()| "theirs".to_string(), 1);
    tick(&mut mine);
    assert_eq!(take(&mine, text), None);
    assert_eq!(take(&mine, number), Some(1), "it is still there");
}

#[test]
fn a_steady_flow_of_jobs_keeps_its_lists() {
    let pool = JobPool::new(0);
    let mut jobs = Jobs::new(pool.background());
    for _ in 0..200 {
        for wait in 1..=8 {
            jobs.spawn("steady", wait, |n: u64| n, wait);
        }
        jobs.land();
        // One of each of the last eight rounds.
        assert!(jobs.landed.len() <= 8);
        assert!(jobs.under_way.len() <= 28);
    }
    assert_eq!(jobs.landed.len(), 8);
    assert_eq!(jobs.under_way.len(), 28);
}
