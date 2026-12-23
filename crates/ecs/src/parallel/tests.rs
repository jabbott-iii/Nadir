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

//! Tests of declared access and the parallel schedule. Those that need two
//! systems to meet wait for up to [`PATIENCE`], and fail after it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use nadir_core::Pcg32;
use nadir_core::jobs::JobPool;
use nadir_core::testing::check_sized;
use nadir_core::time::{Frame, Tick};

use crate::{
    Access, Component, Entity, Events, FixedStage, FixedSystem, FrameStage, FrameSystem,
    RunCondition, Schedule, World, run_system,
};

/// The longest a test waits for a thread. A test that gets there fails.
const PATIENCE: Duration = Duration::from_secs(30);

const TICK: Tick = Tick {
    index: 0,
    dt: 1.0 / 60.0,
};
const FRAME: Frame = Frame {
    dt: 1.0 / 60.0,
    alpha: 0.0,
};

/// The message of the panic that `f` ends in.
fn panic_message(f: impl FnOnce()) -> String {
    let payload = catch_unwind(AssertUnwindSafe(f)).expect_err("a panic");
    match payload.downcast::<String>() {
        Ok(message) => *message,
        Err(payload) => payload
            .downcast_ref::<&str>()
            .map_or_else(String::new, ToString::to_string),
    }
}

// ---- Random schedules --------------------------------------------------

/// A component, a resource and an event type for each `T`.
struct Part<const T: usize>(u64);
impl<const T: usize> Component for Part<T> {}
struct Store<const T: usize>(u64);
#[derive(Clone)]
struct News<const T: usize>(u64);

const TYPES: u32 = 3;
const SYSTEMS: usize = 12;

/// What system `N` has seen so far, folded into a number. Its own, so it
/// conflicts with no other system.
struct Seen<const N: usize>(u64);

/// What each system does, and the entities it may do it to. Systems only
/// read it.
struct Table {
    programs: Vec<Program>,
    people: Vec<Entity>,
}

/// One thing a system does. Each number picks a type or an entity.
#[derive(Clone, Copy, Debug)]
enum Act {
    Read(usize),
    Write(usize),
    ReadStore(usize),
    WriteStore(usize),
    ReadNews(usize),
    SendNews(usize),
    Spawn(usize),
    Count,
    IsAlive(usize),
    Insert(usize, usize),
    Remove(usize, usize),
    Despawn(usize),
    /// Takes a moment, so that the threads come in another order.
    Pause(u32),
}

#[derive(Clone, Debug)]
struct Program {
    /// One of the tick's stages, then of the frame's.
    stage: usize,
    conditional: bool,
    /// Whether it is added with its access.
    declared: bool,
    acts: Vec<Act>,
}

/// A number below `end`.
fn below(rng: &mut Pcg32, end: u32) -> usize {
    rng.range(0..end) as usize
}

fn act(rng: &mut Pcg32) -> Act {
    let (kind, who) = (below(rng, TYPES), below(rng, 1000));
    match rng.range(0..16u32) {
        0 | 1 => Act::Read(kind),
        2 => Act::Write(kind),
        3 | 4 => Act::ReadStore(kind),
        5 => Act::WriteStore(kind),
        6 => Act::ReadNews(kind),
        7 => Act::SendNews(kind),
        8 => Act::Spawn(kind),
        9 => Act::Count,
        10 => Act::IsAlive(who),
        11 | 12 => Act::Insert(kind, who),
        13 => Act::Remove(kind, who),
        14 => Act::Despawn(who),
        _ => Act::Pause(rng.range(0..4000u32)),
    }
}

fn program(rng: &mut Pcg32, size: u32) -> Program {
    // Mostly the same few stages, so that each has several systems.
    let stage = [1, 1, 1, 2, 5, 5, below(rng, 9)][below(rng, 7)];
    Program {
        stage,
        conditional: rng.range(0..4u32) == 0,
        declared: rng.range(0..8u32) != 0,
        acts: (0..rng.range(0..size / 12 + 2)).map(|_| act(rng)).collect(),
    }
}

/// Folds `value` into `seen`, so that the order of the values counts.
fn fold(seen: &mut u64, value: u64) {
    *seen = (*seen ^ value)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .rotate_left(29);
}

fn fold_entity(seen: &mut u64, entity: Entity) {
    fold(seen, u64::from(entity.index()));
    fold(seen, u64::from(entity.generation().get()));
}

/// Calls a function that has a type for each number with the one of `$kind`.
macro_rules! of_type {
    ($kind:expr, $function:ident $arguments:tt) => {
        match $kind {
            0 => $function::<0> $arguments,
            1 => $function::<1> $arguments,
            _ => $function::<2> $arguments,
        }
    };
}

fn read<const T: usize>(world: &World, seen: &mut u64) {
    for (entity, part) in world.read::<Part<T>>().iter() {
        fold_entity(seen, entity);
        fold(seen, part.0);
    }
}

fn write<const T: usize>(world: &World, seen: &mut u64) {
    for (_, part) in world.write::<Part<T>>().iter_mut() {
        fold(seen, part.0);
        part.0 = *seen;
    }
}

fn read_store<const T: usize>(world: &World, seen: &mut u64) {
    fold(seen, world.resource::<Store<T>>().0);
}

fn write_store<const T: usize>(world: &World, seen: &mut u64) {
    let mut store = world.resource_mut::<Store<T>>();
    fold(seen, store.0);
    store.0 = *seen;
}

fn read_news<const T: usize>(world: &World, seen: &mut u64) {
    let news = world.resource::<Events<News<T>>>();
    for one in news.tick_events().iter().chain(news.frame_events()) {
        fold(seen, one.0);
    }
}

fn send_news<const T: usize>(world: &World, seen: &mut u64) {
    world.resource_mut::<Events<News<T>>>().send(News(*seen));
}

fn spawn<const T: usize>(world: &World, seen: &mut u64) {
    let entity = world.commands().spawn().with(Part::<T>(*seen)).id();
    fold_entity(seen, entity);
}

fn insert<const T: usize>(world: &World, who: Entity, seen: u64) {
    world.commands().insert(who, Part::<T>(seen));
}

fn remove<const T: usize>(world: &World, who: Entity) {
    world.commands().remove::<Part<T>>(who);
}

impl Act {
    fn run(self, world: &World, people: &[Entity], seen: &mut u64) {
        let pick = |who: usize| people[who % people.len()];
        match self {
            Self::Read(kind) => of_type!(kind, read(world, seen)),
            Self::Write(kind) => of_type!(kind, write(world, seen)),
            Self::ReadStore(kind) => of_type!(kind, read_store(world, seen)),
            Self::WriteStore(kind) => of_type!(kind, write_store(world, seen)),
            Self::ReadNews(kind) => of_type!(kind, read_news(world, seen)),
            Self::SendNews(kind) => of_type!(kind, send_news(world, seen)),
            Self::Spawn(kind) => of_type!(kind, spawn(world, seen)),
            Self::Count => {
                fold(seen, world.entity_count() as u64);
                let mut all = Vec::new();
                world.entities_into(&mut all);
                all.into_iter().for_each(|entity| fold_entity(seen, entity));
            }
            Self::IsAlive(who) => fold(seen, world.is_alive(pick(who)).into()),
            Self::Insert(kind, who) => of_type!(kind, insert(world, pick(who), *seen)),
            Self::Remove(kind, who) => of_type!(kind, remove(world, pick(who))),
            Self::Despawn(who) => world.commands().despawn(pick(who)),
            Self::Pause(turns) => {
                (0..turns).for_each(|_| std::hint::spin_loop());
                thread::yield_now();
            }
        }
    }

    fn add_to(self, access: Access) -> Access {
        fn reads<const T: usize>(access: Access) -> Access {
            access.reads::<Part<T>>()
        }
        fn writes<const T: usize>(access: Access) -> Access {
            access.writes::<Part<T>>()
        }
        fn reads_store<const T: usize>(access: Access) -> Access {
            access.reads_resource::<Store<T>>()
        }
        fn writes_store<const T: usize>(access: Access) -> Access {
            access.writes_resource::<Store<T>>()
        }
        fn reads_news<const T: usize>(access: Access) -> Access {
            access.reads_events::<News<T>>()
        }
        fn sends_news<const T: usize>(access: Access) -> Access {
            access.sends_events::<News<T>>()
        }
        match self {
            Self::Read(kind) => of_type!(kind, reads(access)),
            Self::Write(kind) => of_type!(kind, writes(access)),
            Self::ReadStore(kind) => of_type!(kind, reads_store(access)),
            Self::WriteStore(kind) => of_type!(kind, writes_store(access)),
            Self::ReadNews(kind) => of_type!(kind, reads_news(access)),
            Self::SendNews(kind) => of_type!(kind, sends_news(access)),
            Self::Spawn(_) | Self::Count => access.spawns(),
            // Commands, and asking who is alive, need no access.
            Self::IsAlive(_)
            | Self::Insert(..)
            | Self::Remove(..)
            | Self::Despawn(_)
            | Self::Pause(_) => access,
        }
    }
}

/// System `N`: does what the table says.
fn system<const N: usize, C>(world: &World, _: &C) {
    let table = world.resource::<Table>();
    let mut seen = world.resource_mut::<Seen<N>>();
    for act in &table.programs[N].acts {
        act.run(world, &table.people, &mut seen.0);
    }
}

/// Holds every other time or so, by what the systems before it did.
fn sometimes(world: &World) -> bool {
    !world.resource::<Store<0>>().0.is_multiple_of(2)
}

/// The systems by number, as `add` and the others need them.
struct Numbered {
    fixed: FixedSystem,
    frame: FrameSystem,
    declare: fn(Access) -> Access,
    set_up: fn(&mut World),
    seen: fn(&World) -> u64,
}

const fn numbered<const N: usize>() -> Numbered {
    Numbered {
        fixed: system::<N, Tick>,
        frame: system::<N, Frame>,
        declare: |access| {
            access
                .reads_resource::<Table>()
                .writes_resource::<Seen<N>>()
        },
        set_up: |world| world.insert_resource(Seen::<N>(N as u64)),
        seen: |world| world.resource::<Seen<N>>().0,
    }
}

const NUMBERED: [Numbered; SYSTEMS] = [
    numbered::<0>(),
    numbered::<1>(),
    numbered::<2>(),
    numbered::<3>(),
    numbered::<4>(),
    numbered::<5>(),
    numbered::<6>(),
    numbered::<7>(),
    numbered::<8>(),
    numbered::<9>(),
    numbered::<10>(),
    numbered::<11>(),
];
const NAMES: [&str; SYSTEMS] = [
    "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11",
];

fn schedule_of(programs: &[Program]) -> Schedule {
    let mut schedule = Schedule::new();
    for ((program, numbered), name) in programs.iter().zip(&NUMBERED).zip(NAMES) {
        let mut access = (numbered.declare)(Access::new());
        for act in &program.acts {
            access = act.add_to(access);
        }
        let condition: RunCondition = sometimes;
        if program.conditional {
            access = access.reads_resource::<Store<0>>();
        }
        let kind = (program.conditional, program.declared);
        if let Some(&stage) = FixedStage::ALL.get(program.stage) {
            let run = numbered.fixed;
            match kind {
                (false, false) => schedule.add_fixed(stage, name, run),
                (true, false) => schedule.add_fixed_if(stage, name, run, condition),
                (false, true) => schedule.add_fixed_with(stage, name, run, access),
                (true, true) => schedule.add_fixed_if_with(stage, name, run, condition, access),
            };
        } else {
            let stage = FrameStage::ALL[program.stage - FixedStage::ALL.len()];
            let run = numbered.frame;
            match kind {
                (false, false) => schedule.add_frame(stage, name, run),
                (true, false) => schedule.add_frame_if(stage, name, run, condition),
                (false, true) => schedule.add_frame_with(stage, name, run, access),
                (true, true) => schedule.add_frame_if_with(stage, name, run, condition, access),
            };
        }
    }
    schedule
}

/// All there is to see of a world: the components and events in their order,
/// the resources, the entities, and what each system saw.
#[derive(Debug, PartialEq)]
struct Picture {
    parts: Vec<Vec<(Entity, u64)>>,
    stores: Vec<u64>,
    news: Vec<[Vec<u64>; 2]>,
    entities: Vec<Entity>,
    seen: Vec<u64>,
}

fn picture(world: &World) -> Picture {
    fn parts<const T: usize>(world: &World) -> Vec<(Entity, u64)> {
        let parts = world.read::<Part<T>>();
        parts
            .iter()
            .map(|(entity, part)| (entity, part.0))
            .collect()
    }
    fn store<const T: usize>(world: &World) -> u64 {
        world.resource::<Store<T>>().0
    }
    fn news<const T: usize>(world: &World) -> [Vec<u64>; 2] {
        let news = world.resource::<Events<News<T>>>();
        [news.tick_events(), news.frame_events()].map(|some| some.iter().map(|one| one.0).collect())
    }
    let mut entities = Vec::new();
    world.entities_into(&mut entities);
    Picture {
        parts: vec![parts::<0>(world), parts::<1>(world), parts::<2>(world)],
        stores: vec![store::<0>(world), store::<1>(world), store::<2>(world)],
        news: vec![news::<0>(world), news::<1>(world), news::<2>(world)],
        entities,
        seen: NUMBERED.iter().map(|system| (system.seen)(world)).collect(),
    }
}

fn world_of(programs: &[Program]) -> World {
    let mut world = World::new();
    world.register::<Part<0>>();
    world.register::<Part<1>>();
    world.register::<Part<2>>();
    world.insert_resource(Store::<0>(1));
    world.insert_resource(Store::<1>(2));
    world.insert_resource(Store::<2>(3));
    world.add_event::<News<0>>();
    world.add_event::<News<1>>();
    world.add_event::<News<2>>();
    NUMBERED
        .iter()
        .for_each(|system| (system.set_up)(&mut world));
    let people = (0..5)
        .map(|n| world.spawn().with(Part::<0>(n)).with(Part::<1>(n)).id())
        .collect();
    world.insert_resource(Table {
        programs: programs.to_vec(),
        people,
    });
    world
}

/// The world after each of a few ticks and frames.
fn history(schedule: &Schedule, programs: &[Program]) -> Vec<Picture> {
    let mut world = world_of(programs);
    let mut pictures = Vec::new();
    for index in 0..6 {
        schedule.run_fixed(&mut world, &Tick { index, dt: 0.5 });
        pictures.push(picture(&world));
        if index % 2 == 1 {
            schedule.run_frame(&mut world, &FRAME);
            pictures.push(picture(&world));
        }
        // Commands queued between ticks are made before the systems' own.
        let who = world.resource::<Table>().people[0];
        world.commands().insert(who, Part::<2>(index));
        // Those spawned meanwhile can be picked too.
        let mut alive = Vec::new();
        world.entities_into(&mut alive);
        world.resource_mut::<Table>().people.extend(alive.last());
    }
    pictures
}

#[test]
fn the_parallel_schedule_gives_the_serial_ones_world() {
    let pools = [0, 1, 2, 4].map(JobPool::new);
    check_sized(
        "the parallel schedule's world is the serial one's",
        200,
        |rng, size| -> Vec<Program> { (0..SYSTEMS).map(|_| program(rng, size)).collect() },
        |programs| {
            let mut schedule = schedule_of(programs);
            let serial = history(&schedule, programs);
            for pool in &pools {
                schedule.set_workers(Some(pool.background()));
                let parallel = history(&schedule, programs);
                if let Some(at) = (0..serial.len()).find(|&at| serial[at] != parallel[at]) {
                    return Err(format!(
                        "{} workers, run {at}: {:?}, not {:?}",
                        pool.workers(),
                        parallel[at],
                        serial[at]
                    ));
                }
            }
            Ok(())
        },
    );
}

// ---- Which systems run at the same time --------------------------------

/// How many systems have come to a meeting.
#[derive(Default)]
struct Meeting(AtomicUsize);

/// Waits for `count` systems, this one included, to run at the same time.
fn meet(world: &World, count: usize) {
    let meeting = world.resource::<Meeting>();
    meeting.0.fetch_add(1, Ordering::AcqRel);
    let start = Instant::now();
    while meeting.0.load(Ordering::Acquire) < count {
        assert!(start.elapsed() < PATIENCE, "the others never came");
        thread::yield_now();
    }
}

fn meets() -> Access {
    Access::new().reads_resource::<Meeting>()
}

#[test]
fn systems_that_do_not_conflict_run_at_the_same_time() {
    let mut world = World::new();
    world.insert_resource(Meeting::default());
    world.insert_resource(Store::<0>(0));
    world.insert_resource(Store::<1>(0));
    let mut schedule = Schedule::new();
    schedule
        .add_fixed_with(
            FixedStage::Gameplay,
            "one",
            |world, _| {
                let mut store = world.resource_mut::<Store<0>>();
                meet(world, 3);
                store.0 += 1;
            },
            meets().writes_resource::<Store<0>>(),
        )
        .add_fixed_with(
            FixedStage::Gameplay,
            "two",
            |world, _| {
                let mut store = world.resource_mut::<Store<1>>();
                meet(world, 3);
                store.0 += 1;
            },
            meets().writes_resource::<Store<1>>(),
        )
        .add_fixed_with(FixedStage::Gameplay, "three", |w, _| meet(w, 3), meets());
    let pool = JobPool::new(2);
    schedule.set_workers(Some(pool.background()));
    schedule.run_fixed(&mut world, &TICK);
    assert_eq!(world.resource::<Store<0>>().0, 1);
    assert_eq!(world.resource::<Store<1>>().0, 1);
}

#[test]
fn a_worker_that_ends_one_wave_is_there_for_the_next() {
    let mut world = World::new();
    let mut schedule = Schedule::new();
    for name in ["one", "two"] {
        schedule.add_fixed_with(FixedStage::Gameplay, name, |w, _| meet(w, 2), meets());
    }
    // One worker, so each run needs the one that has just ended the last.
    let pool = JobPool::new(1);
    schedule.set_workers(Some(pool.background()));
    for _ in 0..5000 {
        world.insert_resource(Meeting::default());
        schedule.run_fixed(&mut world, &TICK);
    }
}

/// Each system that ran, and on which thread.
#[derive(Default)]
struct Ran(Mutex<Vec<(&'static str, ThreadId)>>);

fn ran(world: &World, name: &'static str) {
    let ran = world.resource::<Ran>();
    let mut ran = ran.0.lock().expect("no system panics here");
    ran.push((name, thread::current().id()));
}

#[test]
fn a_system_without_an_access_runs_alone_on_the_thread_that_runs_the_schedule() {
    let log = || Access::new().reads_resource::<Ran>();
    let mut schedule = Schedule::new();
    schedule
        .add_fixed_with(FixedStage::Input, "a1", |w, _| ran(w, "a"), log())
        .add_fixed_with(FixedStage::Input, "a2", |w, _| ran(w, "a"), log())
        .add_fixed(FixedStage::Input, "alone", |w, _| ran(w, "alone"))
        .add_fixed_with(FixedStage::Input, "b1", |w, _| ran(w, "b"), log())
        .add_fixed_with(FixedStage::Input, "b2", |w, _| ran(w, "b"), log())
        // Another stage waits for the one before it.
        .add_fixed_with(FixedStage::Gameplay, "c1", |w, _| ran(w, "c"), log())
        .add_fixed_with(FixedStage::Gameplay, "c2", |w, _| ran(w, "c"), log());
    let pool = JobPool::new(3);
    schedule.set_workers(Some(pool.background()));
    let mut world = World::new();
    for _ in 0..200 {
        world.insert_resource(Ran::default());
        schedule.run_fixed(&mut world, &TICK);
        let ran = world.resource_get_mut::<Ran>().expect("just inserted");
        let ran = std::mem::take(ran.0.get_mut().expect("no system panicked"));
        let names: Vec<_> = ran.iter().map(|&(name, _)| name).collect();
        assert_eq!(names, ["a", "a", "alone", "b", "b", "c", "c"]);
        assert_eq!(ran[2].1, thread::current().id());
    }
}

#[test]
fn a_worker_that_wakes_late_takes_no_system_that_has_no_access() {
    /// The thread that runs the schedule.
    struct Home(ThreadId);
    let mut schedule = Schedule::new();
    // Workers are woken for these, which are over before they come.
    for name in ["one", "two", "three"] {
        schedule.add_fixed_with(FixedStage::Input, name, |_, _| {}, Access::new());
    }
    for _ in 0..100 {
        schedule.add_fixed(FixedStage::Input, "alone", |world, _| {
            assert_eq!(world.resource::<Home>().0, thread::current().id());
        });
    }
    let pool = JobPool::new(2);
    schedule.set_workers(Some(pool.background()));
    let mut world = World::new();
    world.insert_resource(Home(thread::current().id()));
    for _ in 0..500 {
        schedule.run_fixed(&mut world, &TICK);
    }
}

#[test]
fn systems_that_conflict_keep_their_order_and_the_rest_wait_for_nothing_else() {
    fn waves(accesses: Vec<Option<Access>>) -> Vec<Vec<usize>> {
        let mut schedule = Schedule::new();
        let system: FixedSystem = |_, _| {};
        for (access, name) in accesses.into_iter().zip(NAMES) {
            match access {
                Some(access) => schedule.add_fixed_with(FixedStage::Movement, name, system, access),
                None => schedule.add_fixed(FixedStage::Movement, name, system),
            };
        }
        let plan = super::Plan::new(schedule.fixed_entries());
        plan.waves
            .iter()
            .map(|wave| {
                let wave = &plan.systems[wave.clone()];
                wave.iter().map(|system| system.queue - 1).collect()
            })
            .collect()
    }
    let read = || Some(Access::new().reads::<Part<0>>());
    let write = || Some(Access::new().writes::<Part<0>>());
    let other = || Some(Access::new().writes::<Part<1>>());
    let spawn = || Some(Access::new().spawns());
    assert_eq!(waves(vec![]), Vec::<Vec<usize>>::new());
    assert_eq!(waves(vec![read(), read(), read()]), [vec![0, 1, 2]]);
    assert_eq!(waves(vec![write(), read(), read()]), [vec![0], vec![1, 2]]);
    assert_eq!(waves(vec![read(), write(), read()]), [[0], [1], [2]]);
    assert_eq!(
        waves(vec![write(), write(), other(), read()]),
        [vec![0, 2], vec![1], vec![3]]
    );
    assert_eq!(
        waves(vec![spawn(), other(), spawn()]),
        [vec![0, 1], vec![2]]
    );
    assert_eq!(
        waves(vec![other(), None, read(), other(), None, None]),
        [vec![0], vec![1], vec![2, 3], vec![4], vec![5]]
    );
}

#[test]
fn a_run_waits_for_no_busy_worker_and_needs_none() {
    let mut world = World::new();
    world.insert_resource(Store::<0>(0));
    world.insert_resource(Store::<1>(0));
    let mut schedule = Schedule::new();
    let add: [(FixedSystem, Access); 2] = [
        (
            |world, _| world.resource_mut::<Store<0>>().0 += 1,
            Access::new().writes_resource::<Store<0>>(),
        ),
        (
            |world, _| world.resource_mut::<Store<1>>().0 += 1,
            Access::new().writes_resource::<Store<1>>(),
        ),
    ];
    for (run, access) in add {
        schedule.add_fixed_with(FixedStage::Gameplay, "add", run, access);
    }
    let pool = JobPool::new(1);
    let (open, opened) = std::sync::mpsc::channel::<()>();
    let (began, begun) = std::sync::mpsc::channel();
    let gate = pool.background().spawn("gate", move || {
        began.send(()).expect("the test waits");
        opened.recv_timeout(PATIENCE).is_ok()
    });
    begun.recv_timeout(PATIENCE).expect("a worker begins it");
    schedule.set_workers(Some(pool.background()));
    schedule.run_fixed(&mut world, &TICK);
    assert_eq!(world.resource::<Store<1>>().0, 1);
    open.send(()).expect("the job waits for it");
    assert!(gate.wait(), "the run waited for the job");
    // With the pool gone, the schedule's own thread does it all.
    drop(pool);
    schedule.run_fixed(&mut world, &TICK);
    assert_eq!(world.resource::<Store<0>>().0, 2);
    assert_eq!(world.resource::<Store<1>>().0, 2);
}

#[test]
fn a_system_added_after_a_run_runs_in_the_next() {
    let count = || Access::new().writes_resource::<Store<0>>();
    let mut world = World::new();
    world.insert_resource(Store::<0>(0));
    let pool = JobPool::new(1);
    let mut schedule = Schedule::new();
    schedule.set_workers(Some(pool.background()));
    schedule.add_fixed_with(
        FixedStage::Input,
        "one",
        |world, _| world.resource_mut::<Store<0>>().0 += 1,
        count(),
    );
    schedule.add_frame_with(
        FrameStage::Ui,
        "ten",
        |world, _| world.resource_mut::<Store<0>>().0 += 10,
        count(),
    );
    let round = |schedule: &Schedule, world: &mut World| {
        schedule.run_fixed(world, &TICK);
        schedule.run_frame(world, &FRAME);
        world.resource::<Store<0>>().0
    };
    assert_eq!(round(&schedule, &mut world), 11);
    schedule.add_fixed(FixedStage::Input, "hundred", |world, _| {
        world.resource_mut::<Store<0>>().0 += 100;
    });
    schedule.add_frame(FrameStage::Ui, "thousand", |world, _| {
        world.resource_mut::<Store<0>>().0 += 1000;
    });
    assert_eq!(round(&schedule, &mut world), 1122);
}

#[test]
fn without_workers_set_one_system_runs_at_a_time_again() {
    let mut world = World::new();
    world.insert_resource(Ran::default());
    let log = || Access::new().reads_resource::<Ran>();
    let mut schedule = Schedule::new();
    schedule
        .add_fixed_with(
            FixedStage::Gameplay,
            "slow",
            |world, _| {
                // Time for a worker to run the next one, if it may.
                thread::sleep(Duration::from_millis(30));
                ran(world, "slow");
            },
            log(),
        )
        .add_fixed_with(FixedStage::Gameplay, "next", |w, _| ran(w, "next"), log());
    let pool = JobPool::new(1);
    schedule.set_workers(Some(pool.background()));
    schedule.set_workers(None);
    schedule.run_fixed(&mut world, &TICK);
    let ran = world.resource_get_mut::<Ran>().expect("it is inserted");
    let here = thread::current().id();
    assert_eq!(
        *ran.0.get_mut().expect("no system panicked"),
        [("slow", here), ("next", here)]
    );
}

/// A schedule that one of its own systems runs, on a world of its own.
static NESTED: OnceLock<Schedule> = OnceLock::new();

#[test]
fn a_system_can_run_its_own_schedule_on_another_world() {
    struct Depth(u32);
    let pool = JobPool::new(2);
    let mut schedule = Schedule::new();
    schedule.set_workers(Some(pool.background()));
    schedule.add_fixed(FixedStage::Input, "nested", |world, tick| {
        let mut depth = world.resource_mut::<Depth>();
        if depth.0 == 0 {
            let mut inner = World::new();
            inner.insert_resource(Depth(1));
            NESTED.get().expect("set below").run_fixed(&mut inner, tick);
            depth.0 = 10 * inner.resource::<Depth>().0;
        } else {
            depth.0 += 1;
        }
    });
    let schedule = NESTED.get_or_init(|| schedule);
    let mut world = World::new();
    world.insert_resource(Depth(0));
    schedule.run_fixed(&mut world, &TICK);
    assert_eq!(world.resource::<Depth>().0, 20);
}

// ---- Commands ----------------------------------------------------------

#[test]
fn commands_are_made_in_the_order_of_the_systems_whoever_queues_first() {
    /// The entity that both systems change.
    struct Target(Entity);
    #[derive(Default)]
    struct Second(AtomicBool);
    let access = || {
        Access::new()
            .reads_resource::<Target>()
            .reads_resource::<Second>()
    };
    let mut world = World::new();
    world.register::<Part<0>>();
    let target = world.spawn().id();
    world.insert_resource(Target(target));
    world.insert_resource(Second::default());
    let mut schedule = Schedule::new();
    schedule
        .add_fixed_with(
            FixedStage::Gameplay,
            "first",
            |world, _| {
                let start = Instant::now();
                while !world.resource::<Second>().0.load(Ordering::Acquire) {
                    assert!(start.elapsed() < PATIENCE, "`second` never ran");
                    thread::yield_now();
                }
                let target = world.resource::<Target>().0;
                world.commands().insert(target, Part::<0>(1));
            },
            access(),
        )
        .add_fixed_with(
            FixedStage::Gameplay,
            "second",
            |world, _| {
                let target = world.resource::<Target>().0;
                world.commands().insert(target, Part::<0>(2));
                world.resource::<Second>().0.store(true, Ordering::Release);
            },
            access(),
        );
    let pool = JobPool::new(1);
    schedule.set_workers(Some(pool.background()));
    schedule.run_fixed(&mut world, &TICK);
    let parts = world.read::<Part<0>>();
    assert_eq!(parts.get(target).map(|part| part.0), Some(2));
}

#[test]
fn a_steady_parallel_run_keeps_its_buffers() {
    let mut world = World::new();
    world.register::<Part<0>>();
    world.register::<Part<1>>();
    let mut schedule = Schedule::new();
    schedule
        .add_fixed_with(
            FixedStage::Gameplay,
            "spawn",
            |world, _| {
                for n in 0..50 {
                    world.commands().spawn().with(Part::<0>(n));
                }
            },
            Access::new().spawns(),
        )
        .add_fixed_with(
            FixedStage::Gameplay,
            "despawn",
            |world, _| {
                for &entity in world.read::<Part<0>>().entities() {
                    world.commands().insert(entity, Part::<1>(1));
                    world.commands().despawn(entity);
                }
            },
            Access::new().reads::<Part<0>>(),
        );
    let pool = JobPool::new(1);
    schedule.set_workers(Some(pool.background()));
    for _ in 0..3 {
        schedule.run_fixed(&mut world, &TICK);
    }
    let warm = world.capacities();
    // Two queues, each with its commands and its inserts of a type beside
    // that type's components.
    assert_eq!(warm.len(), 6);
    assert!(warm[1..].iter().filter(|&&capacity| capacity > 0).count() >= 4);
    for _ in 0..100 {
        schedule.run_fixed(&mut world, &TICK);
    }
    assert_eq!(world.capacities(), warm);
    assert_eq!(world.entity_count(), 50);
}

#[test]
fn a_system_may_ask_who_is_alive_while_another_spawns() {
    struct Old(Entity);
    let mut world = World::new();
    let old = world.spawn().id();
    world.insert_resource(Old(old));
    world.insert_resource(Meeting::default());
    let mut schedule = Schedule::new();
    schedule
        .add_fixed_with(
            FixedStage::Gameplay,
            "spawn",
            |world, _| {
                meet(world, 2);
                for _ in 0..20_000 {
                    world.commands().spawn();
                }
            },
            meets().spawns(),
        )
        .add_fixed_with(
            FixedStage::Gameplay,
            "ask",
            |world, _| {
                let old = world.resource::<Old>().0;
                meet(world, 2);
                assert!((0..20_000).all(|_| world.is_alive(old)));
            },
            meets().reads_resource::<Old>(),
        );
    let pool = JobPool::new(1);
    schedule.set_workers(Some(pool.background()));
    schedule.run_fixed(&mut world, &TICK);
    assert_eq!(world.entity_count(), 20_001);
}

// ---- Panics ------------------------------------------------------------

#[test]
fn a_panic_reaches_the_caller_and_leaves_the_world_and_the_schedule_whole() {
    let fails = |access: Access| access.reads_resource::<Meeting>();
    let mut world = World::new();
    world.insert_resource(Meeting::default());
    world.insert_resource(Store::<0>(7));
    let mut schedule = Schedule::new();
    schedule
        .add_fixed_with(
            FixedStage::Gameplay,
            "first",
            |world, _| {
                // The later one panics first, or at the same time.
                if world.resource::<Store<0>>().0 == 7 {
                    meet(world, 2);
                    thread::sleep(Duration::from_millis(5));
                    panic!("the first fails");
                }
            },
            fails(Access::new().reads_resource::<Store<0>>()),
        )
        .add_fixed_with(
            FixedStage::Gameplay,
            "second",
            |world, _| {
                if world.resource::<Store<0>>().0 == 7 {
                    meet(world, 2);
                    panic!("the second fails");
                }
            },
            fails(Access::new().reads_resource::<Store<0>>()),
        )
        .add_fixed(FixedStage::Cleanup, "after", |world, _| {
            world.resource_mut::<Store<0>>().0 += 1;
        });
    let pool = JobPool::new(1);
    schedule.set_workers(Some(pool.background()));
    for _ in 0..3 {
        let message = panic_message(|| schedule.run_fixed(&mut world, &TICK));
        assert_eq!(message, "the first fails");
        assert_eq!(world.resource::<Store<0>>().0, 7, "a later stage ran");
        world.insert_resource(Meeting::default());
    }
    // A panic in a system that runs alone gives the world back too.
    world.resource_mut::<Store<0>>().0 = 8;
    schedule.add_fixed(FixedStage::Cleanup, "alone", |world, _| {
        assert_ne!(world.resource::<Store<0>>().0, 9, "alone fails");
    });
    let message = panic_message(|| schedule.run_fixed(&mut world, &TICK));
    assert!(message.contains("alone fails"), "{message}");
    schedule.run_fixed(&mut world, &TICK);
    assert_eq!(world.resource::<Store<0>>().0, 10);
}

#[test]
fn no_system_begins_after_one_that_panicked() {
    let mut world = World::new();
    world.insert_resource(Store::<0>(7));
    let mut schedule = Schedule::new();
    schedule
        .add_fixed_with(
            FixedStage::Gameplay,
            "fails",
            |_, _| panic!("it fails"),
            Access::new(),
        )
        .add_fixed_with(
            FixedStage::Gameplay,
            "next",
            |world, _| world.resource_mut::<Store<0>>().0 = 8,
            Access::new().writes_resource::<Store<0>>(),
        );
    // With no workers, this thread takes both, one after the other.
    schedule.set_workers(Some(JobPool::new(0).background()));
    let message = panic_message(|| schedule.run_fixed(&mut world, &TICK));
    assert_eq!(message, "it fails");
    assert_eq!(world.resource::<Store<0>>().0, 7);
}

#[test]
fn a_borrow_outside_the_access_panics_with_both_names_under_both_schedules() {
    let declared = || {
        Access::new()
            .reads::<Part<0>>()
            .reads_resource::<Store<0>>()
            .reads_events::<News<0>>()
    };
    let cases: [(FixedSystem, &str); 10] = [
        (
            |world, _| drop(world.write::<Part<0>>()),
            "the component `nadir_ecs::parallel::tests::Part<0>` is changed",
        ),
        (
            |world, _| drop(world.read::<Part<1>>()),
            "the component `nadir_ecs::parallel::tests::Part<1>` is read",
        ),
        (
            |world, _| drop(world.write::<Part<1>>()),
            "the component `nadir_ecs::parallel::tests::Part<1>` is changed",
        ),
        (
            |world, _| drop(world.resource_mut::<Store<0>>()),
            "the resource `nadir_ecs::parallel::tests::Store<0>` is changed",
        ),
        (
            |world, _| drop(world.resource::<Store<1>>()),
            "the resource `nadir_ecs::parallel::tests::Store<1>` is read",
        ),
        (
            |world, _| world.resource_mut::<Events<News<0>>>().send(News(1)),
            "the resource `nadir_ecs::events::Events<nadir_ecs::parallel::tests::News<0>>` is \
             changed",
        ),
        (
            |world, _| {
                world.commands().spawn();
            },
            "entities are spawned",
        ),
        (
            |world, _| assert_eq!(world.entity_count(), 0),
            "entities are counted",
        ),
        (
            |world, _| world.entities_into(&mut Vec::new()),
            "entities are listed",
        ),
        // A system that this one runs is held to this one's access.
        (
            |world, tick| {
                let inner: FixedSystem = |world, _| drop(world.read::<Part<1>>());
                run_system(world, "guilty", inner, tick);
            },
            "the component `nadir_ecs::parallel::tests::Part<1>` is read",
        ),
    ];
    let pool = JobPool::new(1);
    for (run, start) in cases {
        let mut messages = Vec::new();
        for (workers, company) in [(None, false), (Some(&pool), false), (Some(&pool), true)] {
            let mut world = world_of(&[]);
            let mut schedule = Schedule::new();
            schedule.set_workers(workers.map(JobPool::background));
            schedule.add_fixed_with(FixedStage::Gameplay, "guilty", run, declared());
            if company {
                let idle: FixedSystem = |_, _| {};
                schedule.add_fixed_with(FixedStage::Gameplay, "idle", idle, Access::new());
            }
            messages.push(panic_message(|| schedule.run_fixed(&mut world, &TICK)));
            // Once the system has ended, nothing is held to its access.
            drop(world.write::<Part<1>>());
            assert_eq!(world.entity_count(), 5);
        }
        let expected = format!("{start} outside the system's access (system `guilty`)");
        for message in messages {
            assert!(message.starts_with(&expected), "{message}");
        }
    }
}

#[test]
fn a_condition_is_held_to_the_access_of_its_system() {
    let mut world = world_of(&[]);
    // The condition does not hold, so the system would not run.
    world.insert_resource(Store::<0>(2));
    let mut schedule = Schedule::new();
    schedule.add_frame_if_with(
        FrameStage::Animate,
        "conditional",
        |_, _| {},
        sometimes,
        Access::new(),
    );
    let message = panic_message(|| schedule.run_frame(&mut world, &FRAME));
    assert!(
        message.starts_with(
            "the resource `nadir_ecs::parallel::tests::Store<0>` is read outside the system's \
             access (system `conditional`)"
        ),
        "{message}"
    );
}

#[test]
fn an_access_holds_for_the_schedules_world_and_no_other() {
    let mut world = World::new();
    let mut schedule = Schedule::new();
    schedule.add_fixed_with(
        FixedStage::Gameplay,
        "private",
        |world, _| {
            let mut own = World::new();
            own.register::<Part<0>>();
            let entity = own.commands().spawn().with(Part::<0>(3)).id();
            own.apply_commands();
            assert_eq!(own.read::<Part<0>>().get(entity).map(|p| p.0), Some(3));
            assert_eq!(own.entity_count(), 1);
            world.commands().despawn(entity);
        },
        Access::new(),
    );
    let pool = JobPool::new(1);
    schedule.run_fixed(&mut world, &TICK);
    schedule.set_workers(Some(pool.background()));
    schedule.run_fixed(&mut world, &TICK);
    assert_eq!(world.queued(), 0);
}

#[test]
fn a_schedule_lists_the_access_of_each_system() {
    let mut schedule = Schedule::new();
    schedule
        .add_fixed(FixedStage::Input, "any", |_, _| {})
        .add_fixed_with(
            FixedStage::Movement,
            "move",
            |_, _| {},
            Access::new().reads::<Part<1>>().writes::<Part<0>>(),
        )
        .add_frame_if_with(
            FrameStage::Ui,
            "show",
            |_, _| {},
            sometimes,
            Access::new().reads_resource::<Store<0>>().spawns(),
        );
    let listed: Vec<String> = schedule
        .describe()
        .map(|system| system.to_string())
        .collect();
    assert_eq!(
        listed,
        [
            "tick  Input: any",
            "tick  Movement: move [reads Part<1>; writes Part<0>]",
            "frame Ui: show (conditional) [reads Store<0>; spawns]",
        ]
    );
    let accesses: Vec<_> = schedule.describe().map(|system| system.access).collect();
    let moves = Access::new().reads::<Part<1>>().writes::<Part<0>>();
    assert_eq!(accesses[..2], [None, Some(&moves)]);
}
