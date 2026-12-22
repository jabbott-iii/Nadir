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

//! That background jobs change nothing but when the work is done (roadmap
//! M22.3, ADR-0128): a replay of a game that finds its paths and plans in
//! background jobs reaches the same world hashes with no workers and with
//! four, and with jobs made to end after the tick they land on has begun.
//!
//! The game: walkers chase a player round the walls of a maze, along paths
//! that `Navigation` finds in the background; and a job started every few
//! ticks works out where the walkers crowd, from which each is then pushed
//! away.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nadir::collision::{PathRequest, TileGrid};
use nadir::ecs::{Component, FixedStage, World};
use nadir::input::{
    ActionKind, ActionMap, ActionSet, ActionState, Binding, InputPlayer, InputRecorder,
};
use nadir::prelude::*;
use nadir::{Event, Replay, world_hash};

/// A tick, as the app's clock counts it, and how many the game runs.
const TICK: Duration = Duration::from_nanos(16_666_667);
const TICKS: u64 = 280;

/// The maze: 64 × 48 cells of 16 px, whose walls leave a gap at one end.
const COLUMNS: i32 = 64;
const ROWS: i32 = 48;
const CELL: f32 = 16.0;

const WALKERS: u64 = 24;

/// How many ticks a path takes to come, and a plan.
const PATH_TICKS: u64 = 6;
const PLAN_TICKS: u64 = 4;

/// The longest a slowed job waits for the ticks before the one it lands on.
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Move;

impl ActionSet for Move {
    const ALL: &'static [Self] = &[Move];

    fn index(self) -> usize {
        0
    }

    fn name(self) -> &'static str {
        "move"
    }

    fn kind(self) -> ActionKind {
        ActionKind::Axis2
    }
}

/// The keys the player presses and lets go, by tick.
const SCRIPT: [(u64, Key, bool); 8] = [
    (5, Key::D, true),
    (90, Key::S, true),
    (110, Key::D, false),
    (150, Key::S, false),
    (155, Key::A, true),
    (210, Key::W, true),
    (240, Key::A, false),
    (270, Key::W, false),
];

/// A walker's number, which says when it asks for a path.
#[derive(Clone, Copy)]
struct Walker(u64);

impl Component for Walker {}

/// The replay being recorded.
struct Recorder(InputRecorder<Move>);

/// The plan under way, and what became of the plans.
struct Plans {
    /// Whether every fourth plan is slowed.
    slowed: bool,
    job: Option<JobId<Vec<Vec2>>>,
    started: u64,
    landed: u64,
    /// How many ticks have ended.
    ended: Arc<AtomicU64>,
    /// How many plans a worker still ran once every tick before the one they
    /// land on had ended.
    late: Arc<AtomicU64>,
}

/// Takes until `ticks` ticks have ended, and then some. Returns whether it
/// did, on a worker: a job that no worker began runs in the tick it lands
/// on, too late to be slowed.
fn outlast(ticks: u64, ended: &AtomicU64) -> bool {
    let is_done = || ended.load(Ordering::SeqCst) >= ticks;
    let was_done = is_done();
    let start = Instant::now();
    while !is_done() {
        assert!(start.elapsed() < PATIENCE, "the ticks waited for the job");
        thread::sleep(Duration::from_micros(200));
    }
    thread::sleep(Duration::from_millis(3));
    !was_done
}

fn record(world: &World, _: &Tick) {
    let state = world.resource::<ActionState<Move>>();
    world.resource_mut::<Recorder>().0.record(&state);
}

fn steer(world: &World, _: &Tick) {
    let direction = world.resource::<ActionState<Move>>().axis2(Move);
    let mut velocities = world.write::<Velocity>();
    for (player, _) in world.read::<Player>().iter() {
        if let Some(velocity) = velocities.get_mut(player) {
            velocity.0 = direction * 110.0;
        }
    }
}

/// Asks for each walker's path to the player now and then, each at its own
/// time, and walks it along the last that came.
fn chase(world: &World, tick: &Tick) {
    let transforms = world.read::<Transform>();
    let Some(&player) = world.read::<Player>().entities().first() else {
        return;
    };
    let goal = transforms.get(player).expect("it has a place").position;
    let mut navigation = world.resource_mut::<Navigation>();
    let mut velocities = world.write::<Velocity>();
    for (entity, &Walker(number)) in world.read::<Walker>().iter() {
        let at = transforms.get(entity).expect("it has a place").position;
        if (tick.index + number).is_multiple_of(15) && !navigation.is_pending(entity) {
            let half = Vec2::splat(5.0);
            navigation.request(entity, PathRequest::new(at, goal).with_clearance(half));
        }
        let points = navigation.path(entity).and_then(|path| path.points());
        let next = points.and_then(|points| points.iter().find(|to| to.distance(at) > 8.0));
        if let (Some(&next), Some(velocity)) = (next, velocities.get_mut(entity)) {
            velocity.0 = (next - at).normalize_or_zero() * 70.0;
        }
    }
}

/// The push on each of `places` from those near it.
fn pushes(places: &[Vec2]) -> Vec<Vec2> {
    let push = |&at: &Vec2| {
        let others = places.iter().map(|&other| at - other);
        others
            .filter(|away| (0.01..24.0).contains(&away.length()))
            .fold(Vec2::ZERO, |sum, away| sum + away.normalize_or_zero())
    };
    places.iter().map(push).collect()
}

/// Starts a plan whenever none is under way, and carries out each that
/// lands.
fn plan(world: &World, tick: &Tick) {
    let walkers = world.read::<Walker>();
    let transforms = world.read::<Transform>();
    let mut jobs = world.resource_mut::<Jobs>();
    let mut plans = world.resource_mut::<Plans>();
    if let Some(job) = plans.job
        && let Some(pushes) = jobs.take(job)
    {
        plans.landed += 1;
        plans.job = None;
        let mut velocities = world.write::<Velocity>();
        for ((entity, _), push) in walkers.iter().zip(pushes) {
            if let Some(velocity) = velocities.get_mut(entity) {
                velocity.0 += push * 40.0;
            }
        }
    }
    if plans.job.is_none() {
        let places: Vec<Vec2> = walkers
            .iter()
            .filter_map(|(entity, _)| Some(transforms.get(entity)?.position))
            .collect();
        let slow = plans.slowed && plans.started.is_multiple_of(4);
        let (ended, late) = (Arc::clone(&plans.ended), Arc::clone(&plans.late));
        let lands = tick.index + PLAN_TICKS;
        let work = move |places: Vec<Vec2>| {
            let pushes = pushes(&places);
            // Ticks count from 0, so as many end before that one.
            if slow && outlast(lands, &ended) {
                late.fetch_add(1, Ordering::SeqCst);
            }
            pushes
        };
        plans.job = Some(jobs.spawn("plan", places, work, PLAN_TICKS));
        plans.started += 1;
    }
}

/// What a run comes to: the world's hash after each tick.
struct Run {
    hashes: Vec<u64>,
    replay: Vec<u8>,
    plans: u64,
    late: u64,
}

/// Runs the game with `workers` workers: from `replay`, or live, from
/// [`SCRIPT`].
fn run(workers: usize, slowed: bool, replay: Option<&[u8]>) -> Run {
    let mut map = ActionMap::<Move>::new().expect("a valid set");
    let wasd = Binding::KeyComposite2 {
        up: Key::W,
        down: Key::S,
        left: Key::A,
        right: Key::D,
    };
    map.bind(Move, 0, wasd).expect("fits");
    let mut app = App::new(Config {
        threads: Workers::Count(workers),
        ..Config::default()
    })
    .add_actions(map)
    .insert_resource(Navigation::in_background(PATH_TICKS))
    .insert_resource(Recorder(InputRecorder::new().expect("a valid set")))
    .insert_resource(Plans {
        slowed,
        job: None,
        started: 0,
        landed: 0,
        ended: Arc::new(AtomicU64::new(0)),
        late: Arc::new(AtomicU64::new(0)),
    })
    .add_fixed_system(FixedStage::Input, "record", record)
    .add_fixed_system(FixedStage::Gameplay, "steer", steer)
    .add_fixed_system(FixedStage::Gameplay, "chase", chase)
    .add_fixed_system(FixedStage::Gameplay, "plan", plan);
    if let Some(bytes) = replay {
        let bytes: &'static [u8] = Box::leak(bytes.to_vec().into_boxed_slice());
        app = app.play_replay(InputPlayer::<Move>::new(bytes).expect("a replay of the test's"));
    }

    let mut grid = TileGrid::new(COLUMNS as u32, ROWS as u32, CELL, Vec2::ZERO);
    for y in 0..ROWS {
        for x in 0..COLUMNS {
            let edge = x == 0 || y == 0 || x == COLUMNS - 1 || y == ROWS - 1;
            // Walls 8 cells apart, open at the top and the bottom in turn.
            let gap = if x / 8 % 2 == 0 { y > ROWS - 5 } else { y < 4 };
            if edge || (x % 8 == 0 && !gap) {
                grid.set_solid(IVec2::new(x, y), true);
            }
        }
    }
    let world = app.world_mut();
    world.register::<Walker>();
    world.resource_mut::<Collisions>().set_grid(grid);
    let circle = Collider::solid(Shape::Circle { radius: 5.0 });
    world
        .spawn()
        .with(Transform::at(Vec2::new(72.0, 72.0)))
        .with(Velocity::default())
        .with(circle)
        .with(Player);
    let mut rng = Pcg32::new(0x6a6f_6273, 0);
    for number in 0..WALKERS {
        // In the middle of a corridor.
        let corridor = rng.range(1..7_u32) as f32 * 8.0 + 4.0;
        let row = rng.range(5..ROWS as u32 - 5) as f32;
        let at = Vec2::new(corridor + 0.5, row + 0.5) * CELL;
        world
            .spawn()
            .with(Transform::at(at))
            .with(Velocity::default())
            .with(circle)
            .with(Walker(number));
    }

    let mut hashes = Vec::new();
    for tick in 0..TICKS {
        let pressed = SCRIPT.iter().filter(|&&(at, _, _)| at == tick);
        let events: Vec<Event> = pressed
            .filter(|_| replay.is_none())
            .map(|&(_, key, pressed)| Event::Key {
                key,
                pressed,
                repeat: false,
            })
            .collect();
        app.update(TICK, &events);
        hashes.push(world_hash(app.world()));
        let plans = app.world().resource::<Plans>();
        plans.ended.store(tick + 1, Ordering::SeqCst);
    }
    if replay.is_some() {
        let replay = app.world().resource::<Replay>();
        assert!(
            matches!(*replay, Replay::Ended { ticks: TICKS }),
            "{replay:?}"
        );
    }
    let plans = app.world().resource::<Plans>();
    Run {
        hashes,
        replay: app.world().resource::<Recorder>().0.bytes().to_vec(),
        plans: plans.landed,
        late: plans.late.load(Ordering::SeqCst),
    }
}

#[test]
fn a_replay_gives_the_same_hashes_whatever_runs_the_background_jobs() {
    let live = run(0, false, None);
    // Once the first paths have come, the world changes from each tick to
    // the next, and the plans land in the ticks they were given.
    let moving = &live.hashes[PATH_TICKS as usize + 1..];
    assert!(moving.windows(2).all(|pair| pair[0] != pair[1]));
    assert_eq!(live.plans, (TICKS - 1) / PLAN_TICKS);
    assert_eq!(live.late, 0);

    let replay = live.replay.as_slice();
    // At the same time, so that the test takes as long as the slowest.
    let runs = thread::scope(|scope| {
        [(0, false), (1, false), (4, false), (4, true)]
            .map(|(workers, slowed)| {
                let run = scope.spawn(move || run(workers, slowed, Some(replay)));
                (workers, slowed, run)
            })
            .map(|(workers, slowed, run)| (workers, slowed, run.join().expect("no panic")))
    });
    for (workers, slowed, run) in runs {
        assert_eq!(run.replay, live.replay, "{workers} workers");
        assert!(
            run.hashes == live.hashes,
            "with {workers} workers, slowed: {slowed}, tick {:?} differs",
            run.hashes
                .iter()
                .zip(&live.hashes)
                .position(|(a, b)| a != b)
        );
        assert_eq!(run.plans, live.plans);
        // A worker began some of the slowed plans in time to be late.
        assert_eq!(run.late > 0, slowed, "{} were late", run.late);
    }
}
