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

//! The facade's benchmarks: a whole tick of the engine for 5,000 colliding
//! entities, and for 5,000 that steer, each on one thread and with the job
//! pool's workers; the first again under the parallel schedule, and with a
//! long search in the background; a frame of 10,000 animated sprites; and a
//! frame of 50,000 sprites, most of them out of view and culled.

use std::hint::black_box;
use std::num::NonZeroU32;
use std::sync::OnceLock;
use std::time::Duration;

use nadir::ecs::{Access, Component, Events, FixedStage, FrameStage, World};
use nadir::{
    AnimationFinished, Animator, App, Clip, ClipFrame, Clips, Collider, Collisions, Config,
    Dangers, Facing, Navigation, Playback, ScheduleMode, Sprite, Steering, TickStats, Transform,
    Velocity, Workers,
};
use nadir_collision::ColliderKind;
use nadir_collision::{Danger, PathRequest, Shape, seek};
use nadir_core::time::{Frame, Tick};
use nadir_core::{GenIndex, Handle, Pcg32, Rect, Vec2};
use nadir_render::{RenderFrame, Texture};

use super::collision::{maze, scene};
use crate::harness::Bencher;

/// A frame one tick long: it runs one tick.
pub(super) const TICK: Duration = Duration::from_nanos(16_666_667);

/// How often a body turns: once in this many ticks, each at its own time.
const TURN_TICKS: u64 = 120;

/// Ticks run before the harness's own warm-up, so that the crowd has met
/// its walls and neighbors, as a game's has.
pub(super) const SETTLE_TICKS: usize = 60;

/// A body's number, which says when it turns.
#[derive(Clone, Copy)]
struct Body(u32);

impl Component for Body {}

/// Turns each body by 2.4 radians, once every [`TURN_TICKS`] at its own
/// time, so that the crowd keeps moving rather than piling up.
fn turn(world: &World, tick: &Tick) {
    let bodies = world.read::<Body>();
    let mut velocities = world.write::<Velocity>();
    let (sin, cos) = 2.4f32.sin_cos();
    for (entity, &Body(index)) in bodies.iter() {
        if (tick.index + u64::from(index)).is_multiple_of(TURN_TICKS)
            && let Some(velocity) = velocities.get_mut(entity)
        {
            let Vec2 { x, y } = velocity.0;
            velocity.0 = Vec2::new(x * cos - y * sin, x * sin + y * cos);
        }
    }
}

/// The app of [`tick`]: `collision_slide_5k`'s crowd and walls as
/// entities, a tenth of them triggers, with no sprites to draw.
pub(super) fn crowd(threads: Workers, schedule: ScheduleMode) -> App {
    let (grid, bodies) = scene();
    let config = Config {
        threads,
        schedule,
        ..Config::default()
    };
    let access = Access::new().reads::<Body>().writes::<Velocity>();
    let mut app =
        App::new(config).add_fixed_system_with(FixedStage::Gameplay, "turn", turn, access);
    let world = app.world_mut();
    world.register::<Body>();
    world.resource_mut::<Collisions>().set_grid(grid);
    for (index, &(_, at, collider, velocity)) in (0u32..).zip(&bodies) {
        let kind = if index.is_multiple_of(10) {
            ColliderKind::Trigger
        } else {
            ColliderKind::Solid
        };
        world
            .spawn()
            .with(Transform::at(at))
            .with(Velocity(velocity * 60.0))
            .with(Collider(nadir_collision::Collider { kind, ..collider }))
            .with(Body(index));
    }
    app
}

/// `facade_tick_5k`: a frame of one tick, through `App::update`, of
/// 5,000 entities moving 2 to 4 px among walls, a tenth of them
/// triggers: the engine's systems (rebuild, `move_and_slide` for each,
/// triggers and their events) and the ECS around them. Nothing is drawn.
/// The M4 exit budget is 4 ms a tick for 5,000 entities on the min-spec
/// machine.
pub(crate) fn tick(bencher: &mut Bencher) {
    ticks(bencher, crowd(Workers::Count(0), ScheduleMode::Serial));
}

/// `facade_tick_5k_pool`: the same with a worker for each of the machine's
/// cores but one (M22.2, ADR-0128). Nothing in this crowd steers, its 500
/// triggers are too few to share, and moving along walls and neighbors
/// can't be split, so it shows what idle workers cost.
pub(crate) fn tick_pool(bencher: &mut Bencher) {
    ticks(bencher, crowd(Workers::Auto, ScheduleMode::Serial));
}

/// `facade_tick_5k_parallel`: the same as `facade_tick_5k_pool` under the
/// parallel schedule (M22.6, ADR-0128). The engine's heavy systems use one
/// another's types, so they run one after another here too, and it shows
/// what that schedule costs a tick it can't speed up.
pub(crate) fn tick_parallel(bencher: &mut Bencher) {
    ticks(bencher, crowd(Workers::Auto, ScheduleMode::Parallel));
}

/// How many ticks a search of [`searching`] takes to land: the benchmark's
/// ticks follow one another with no pause, so more than a game would give
/// it, for a worker to end the search before the tick it lands on.
const SEARCH_TICKS: u64 = 40;

/// Asks for the path across the maze whenever none is searched.
fn search(world: &World, _tick: &Tick) {
    let mut navigation = world.resource_mut::<Navigation>();
    let bodies = world.read::<Body>();
    let entity = bodies.entities()[0];
    if !navigation.is_pending(entity) {
        navigation.request(entity, maze_request());
    }
}

/// The request of `astar_256`, whose grid [`searching`] gives `Navigation`.
fn maze_request() -> PathRequest {
    static REQUEST: OnceLock<PathRequest> = OnceLock::new();
    *REQUEST.get_or_init(|| maze().1)
}

/// The app of [`tick_search`]: [`crowd`]'s, with a search under way in the
/// background at every tick.
fn searching(threads: Workers) -> App {
    let app = crowd(threads, ScheduleMode::Serial)
        .insert_resource(Navigation::in_background(SEARCH_TICKS))
        .add_fixed_system(FixedStage::Gameplay, "search", search);
    app.world()
        .resource_mut::<Navigation>()
        .set_grid(Some(maze().0));
    app
}

/// `facade_tick_5k_search`: the tick of `facade_tick_5k_pool`, while a
/// worker runs the search of `astar_256` in the background, one after
/// another (M22.3, ADR-0128): what a long search costs the ticks it runs
/// beside, which without a worker would wait for the whole of it.
pub(crate) fn tick_search(bencher: &mut Bencher) {
    ticks(bencher, searching(Workers::Auto));
}

/// Times a tick of `app`, once it has settled.
fn ticks(bencher: &mut Bencher, mut app: App) {
    for _ in 0..SETTLE_TICKS {
        app.update(TICK, &[]);
    }
    bencher.iter(|| {
        app.update(black_box(TICK), &[]);
        app.world().resource::<TickStats>().ticks
    });
}

/// How many ships steer in [`fleet`], and the side of the square they
/// cross, in pixels: as crowded as `steering_1k`'s.
const SHIPS: usize = 5_000;
const SEA: f32 = 4_580.0;

/// Where a ship heads, and how fast.
#[derive(Clone, Copy)]
struct Course(Vec2, f32);

impl Component for Course {}

/// Each ship heads for its goal, then back across the middle.
fn sail(world: &World, _tick: &Tick) {
    let transforms = world.read::<Transform>();
    let mut courses = world.write::<Course>();
    for (entity, steering) in world.write::<Steering>().iter_mut() {
        if let (Some(course), Some(at)) = (courses.get_mut(entity), transforms.get(entity)) {
            if at.position.distance(course.0) < 20.0 {
                course.0 = Vec2::splat(SEA) - course.0;
            }
            steering.desired = seek(at.position, course.0, course.1);
        }
    }
}

/// The app of [`steer`]: [`SHIPS`] ships of 6 to 9 px that cross the square
/// at 60 to 120 px/s, steering round each other and 4 danger zones.
fn fleet(threads: Workers) -> App {
    let config = Config {
        threads,
        ..Config::default()
    };
    let mut app = App::new(config).add_fixed_system(FixedStage::Gameplay, "sail", sail);
    let world = app.world_mut();
    world.register::<Course>();
    let mut rng = Pcg32::new(0x666c_6565, 0);
    let anywhere = |rng: &mut Pcg32| Vec2::new(rng.range(0.0..SEA), rng.range(0.0..SEA));
    for _ in 0..SHIPS {
        let radius = rng.range(6.0..9.0);
        world
            .spawn()
            .with(Transform::at(anywhere(&mut rng)))
            .with(Collider::solid(Shape::Circle { radius }))
            .with(Steering::new(radius))
            .with(Course(anywhere(&mut rng), rng.range(60.0..120.0)));
    }
    for _ in 0..4 {
        let danger = Danger::new(anywhere(&mut rng), rng.range(40.0..80.0), 1.0);
        world.resource_mut::<Dangers>().add(danger);
    }
    app
}

/// `facade_steer_5k`: a frame of one tick, through `App::update`, of 5,000
/// ships that steer round each other and slide along those they touch, on
/// one thread.
pub(crate) fn steer(bencher: &mut Bencher) {
    ticks(bencher, fleet(Workers::Count(0)));
}

/// `facade_steer_5k_pool`: the same with a worker for each of the machine's
/// cores but one, which share the steering (M22.2, ADR-0128). The time
/// depends on the number of cores.
pub(crate) fn steer_pool(bencher: &mut Bencher) {
    ticks(bencher, fleet(Workers::Auto));
}

/// How many sprites animate in [`frame`].
const ANIMATED: u32 = 10_000;

/// A frame at 240 Hz, a quarter of a tick: about one in four runs a tick.
pub(super) const QUARTER_TICK: Duration = Duration::from_nanos(4_166_667);

/// Frames of [`QUARTER_TICK`] run before the harness's own warm-up, so that
/// the clips are under way: 250 ms.
pub(super) const SETTLE_FRAMES: usize = 60;

/// How often a clip ended, which [`replay`] restarted.
#[derive(Default)]
struct Replayed(usize);

/// Restarts each clip that ended, as a game replays an effect.
fn replay(world: &World, _frame: &Frame) {
    let events = world.resource::<Events<AnimationFinished>>();
    let mut animators = world.write::<Animator>();
    for ended in events.frame_events() {
        if let Some(animator) = animators.get_mut(ended.entity) {
            animator.restart();
        }
    }
    world.resource_mut::<Replayed>().0 += events.frame_events().len();
}

/// A texture that no asset server has: [`frame`]'s sprite sheet, which
/// is not drawn.
fn unloaded() -> Handle<Texture> {
    Handle::new(GenIndex::new(0, NonZeroU32::MIN))
}

/// Where [`animated`]'s crowd stands: 100 a row, 4.5 px apart, and rows
/// 2.4 px apart, so that its sprites, 12 × 20 from their feet, fill 457.5
/// × 257.6 px, from (−6, −20).
const CROWD_STEP: Vec2 = Vec2::new(4.5, 2.4);

/// The crowd's center, where the camera looks, so that the default 480 ×
/// 270 view holds every sprite and extraction culls none.
const CROWD_CENTER: Vec2 = Vec2::new(222.75, 108.8);

/// The app of [`frame`], built on `app`: 10,000 sprites of `sheet` that
/// stand still, each with an animator and a facing, all in the camera's
/// view. Three in four walk: a clip of 4 frames of 100 ms that loops, each
/// started at its own point. One in four plays a clip of 2 frames of 20 ms
/// once, which [`replay`] restarts when it ends. No texture is loaded:
/// nothing is drawn.
pub(super) fn animated(app: App, sheet: Handle<Texture>) -> App {
    let mut app = app.insert_resource(Replayed::default()).add_frame_system(
        FrameStage::Animate,
        "replay",
        replay,
    );
    let frame = |index: u32, ms: u64| {
        let left = index as f32 / 8.0;
        let uv = Rect::new(Vec2::new(left, 0.0), Vec2::new(left + 0.125, 1.0));
        ClipFrame::new(sheet, uv, Duration::from_millis(ms))
    };
    let (walk, puff) = {
        let mut clips = app.world().resource_mut::<Clips>();
        let walk = (0..4).map(|index| frame(index, 100)).collect();
        let puff = (4..6).map(|index| frame(index, 20)).collect();
        (
            clips.add(Clip::new(walk, Playback::Loop)),
            clips.add(Clip::new(puff, Playback::Once)),
        )
    };
    let ways = [Facing::Down, Facing::Up, Facing::Left, Facing::Right];
    let world = app.world_mut();
    for index in 0..ANIMATED {
        let animator = if index % 4 == 0 {
            Animator::new(puff)
        } else {
            Animator::starting_at(walk, Duration::from_millis(u64::from(index % 400)))
        };
        let at = Vec2::new((index % 100) as f32, (index / 100) as f32) * CROWD_STEP;
        world
            .spawn()
            .with(Transform::at(at))
            .with(Sprite::new(sheet, Vec2::new(12.0, 20.0)))
            .with(animator)
            .with(ways[index as usize % 4]);
    }
    world.resource_mut::<RenderFrame>().camera.position = CROWD_CENTER;
    app
}

/// `facade_frame_10k`: a 240 Hz frame, through `App::update`, of 10,000
/// animated sprites. `nadir::animate` advances each animator, writes its
/// frame into its sprite, sends the events of the clips that end (2,500
/// every tenth frame: clips of 40 ms, which a frame system restarts), and
/// mirrors the sprites that face left; `nadir::extract_sprites` tests each
/// against the camera's view, which holds them all, and puts them into the
/// `RenderFrame`. About one frame in four also runs a tick, whose
/// `nadir::snapshot` copies 10,000 `PrevTransform`s. Nothing is drawn.
pub(crate) fn frame(bencher: &mut Bencher) {
    let mut app = animated(App::new(Config::default()), unloaded());
    for _ in 0..SETTLE_FRAMES {
        app.update(QUARTER_TICK, &[]);
    }
    bencher.iter(|| {
        app.update(black_box(QUARTER_TICK), &[]);
        app.world().resource::<RenderFrame>().sprites.len()
    });
}

/// How many sprites [`cull`] tests against the view.
const SCATTERED: u32 = 50_000;

/// How many of [`scattered`]'s sprites stand in a row, and how far apart
/// the sprites and the rows are: 250 a row and 200 rows, 16 px apart, over
/// 3,984 × 3,184 px.
const SCATTER_ROW: u32 = 250;
const SCATTER_STEP: f32 = 16.0;

/// The app of [`cull`]: 50,000 sprites of 12 × 20 that stand still on a
/// grid, every other one turned, by a different angle each, with the
/// camera at the grid's center. The default 480 × 270 view overlaps about
/// 1% of them. No texture is loaded: nothing is drawn.
fn scattered() -> App {
    let mut app = App::new(Config::default());
    let world = app.world_mut();
    for index in 0..SCATTERED {
        let at =
            Vec2::new((index % SCATTER_ROW) as f32, (index / SCATTER_ROW) as f32) * SCATTER_STEP;
        let rotation = if index % 2 == 0 {
            0.0
        } else {
            index as f32 * 0.1
        };
        world
            .spawn()
            .with(Transform {
                position: at,
                rotation,
            })
            .with(Sprite::new(unloaded(), Vec2::new(12.0, 20.0)));
    }
    let rows = SCATTERED / SCATTER_ROW;
    world.resource_mut::<RenderFrame>().camera.position =
        Vec2::new((SCATTER_ROW - 1) as f32, (rows - 1) as f32) * SCATTER_STEP * 0.5;
    app
}

/// `facade_cull_50k`: a frame with no tick, through `App::update`, of
/// [`scattered`]'s 50,000 sprites: `nadir::extract_sprites` places each,
/// finds the box round its quad, tests it against the camera's view, and
/// puts into the `RenderFrame` the few hundred it overlaps. Half of the
/// boxes are of turned quads, which take a sine and a cosine each. Nothing
/// is drawn.
pub(crate) fn cull(bencher: &mut Bencher) {
    let mut app = scattered();
    bencher.iter(|| {
        app.update(black_box(Duration::ZERO), &[]);
        app.world().resource::<RenderFrame>().sprites.len()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::benches::collision::COLLIDERS;
    use crate::harness::Config;

    #[test]
    fn a_frame_of_the_benchmark_runs_one_tick_of_5k_colliders() {
        let mut app = crowd(Workers::Count(0), ScheduleMode::Serial);
        let before: Vec<Vec2> = app
            .world()
            .read::<Transform>()
            .iter()
            .map(|(_, transform)| transform.position)
            .collect();
        app.update(TICK, &[]);
        let world = app.world();
        assert_eq!(world.resource::<TickStats>().ticks, 1);
        assert_eq!(world.resource::<Collisions>().world().len(), COLLIDERS);
        let moved = world
            .read::<Transform>()
            .iter()
            .zip(&before)
            .filter(|((_, transform), before)| transform.position != **before)
            .count();
        assert!(moved > COLLIDERS * 2 / 3, "{moved} moved");
    }

    #[test]
    fn the_benchmark_times_its_work() {
        for run in [tick, tick_pool, steer, steer_pool] {
            let mut bencher = Bencher::new(Config::fast());
            run(&mut bencher);
            let measurement = bencher.finish().unwrap();
            assert!(measurement.median_ns() > 0.0);
        }
    }

    #[test]
    fn the_steering_benchmark_turns_a_share_of_its_ships() {
        let mut app = fleet(Workers::Count(3));
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        let world = app.world();
        let velocities = world.read::<Velocity>();
        let turned = world
            .read::<Steering>()
            .iter()
            .filter(|&(ship, steering)| {
                velocities
                    .get(ship)
                    .is_some_and(|velocity| velocity.0 != steering.desired)
            })
            .count();
        assert_eq!(velocities.len(), SHIPS);
        assert!(turned > SHIPS / 10 && turned < SHIPS, "{turned} turned");
    }

    #[test]
    fn frames_of_the_animation_benchmark_change_the_sprites_and_end_clips() {
        let mut app = animated(App::new(nadir::Config::default()), unloaded());
        let uvs = |app: &App| -> Vec<Rect> {
            let sprites = app.world().read::<Sprite>();
            sprites.iter().map(|(_, sprite)| sprite.uv).collect()
        };
        app.update(QUARTER_TICK, &[]);
        let first = uvs(&app);
        let mut ticks = 0;
        for _ in 0..24 {
            app.update(QUARTER_TICK, &[]);
            ticks += app.world().resource::<TickStats>().ticks;
        }
        let world = app.world();
        let changed = first
            .iter()
            .zip(&uvs(&app))
            .filter(|(before, after)| before != after)
            .count();
        assert!(changed > ANIMATED as usize / 4, "{changed} changed");
        // 104 ms: each clip of 40 ms that plays once ended, was restarted
        // and ended again.
        assert_eq!(world.resource::<Replayed>().0, ANIMATED as usize / 2);
        assert_eq!(ticks, 6, "a tick in about four frames");
        let out = world.resource::<RenderFrame>();
        assert_eq!(out.sprites.len(), ANIMATED as usize);
        let mirrored = out.sprites.iter().filter(|sprite| sprite.flip.x).count();
        assert_eq!(mirrored, ANIMATED as usize / 4);
    }

    #[test]
    fn the_animation_benchmark_s_view_holds_all_its_sprites() {
        let mut app = animated(App::new(nadir::Config::default()), unloaded());
        app.update(Duration::ZERO, &[]);
        let out = app.world().resource::<RenderFrame>();
        assert_eq!(out.sprites.len(), ANIMATED as usize);
        let view = out
            .camera
            .cull_rect(nadir::Config::default().virtual_resolution);
        // With a pixel to spare on every side.
        for sprite in &out.sprites {
            let bounds = sprite.bounds();
            assert!(
                bounds.min.x >= view.min.x + 1.0
                    && bounds.min.y >= view.min.y + 1.0
                    && bounds.max.x <= view.max.x - 1.0
                    && bounds.max.y <= view.max.y - 1.0,
                "{bounds:?} in {view:?}"
            );
        }
    }

    #[test]
    fn the_search_benchmark_finds_the_same_path_again_and_again() {
        let mut app = searching(Workers::Count(1));
        let mut found = 0;
        let mut pending = false;
        for _ in 0..3 * (SEARCH_TICKS + 1) {
            app.update(TICK, &[]);
            let navigation = app.world().resource::<Navigation>();
            let entity = app.world().read::<Body>().entities()[0];
            // A new search begins in the tick the last one lands on.
            pending |= navigation.is_pending(entity);
            if let Some(path) = navigation.path(entity) {
                found += 1;
                let points = path.points().expect("a way across");
                assert!(points.len() > 10, "{}", points.len());
            }
        }
        assert!(pending);
        assert_eq!(found, 2 * (SEARCH_TICKS + 1) + 1);
    }

    #[test]
    fn the_cull_benchmark_draws_only_the_sprites_its_view_overlaps() {
        let mut app = scattered();
        app.update(Duration::ZERO, &[]);
        let world = app.world();
        let out = world.resource::<RenderFrame>();
        let view = out
            .camera
            .cull_rect(nadir::Config::default().virtual_resolution);
        let transforms = world.read::<Transform>();
        let sprites = world.read::<Sprite>();
        let (mut seen, mut turned) = (0, 0);
        for (entity, sprite) in sprites.iter() {
            let transform = transforms.get(entity).expect("placed");
            let mut draw = sprite.draw(transform.position);
            draw.rotation += transform.rotation;
            if draw.bounds().intersects(view) {
                seen += 1;
                turned += usize::from(draw.rotation != 0.0);
            }
        }
        assert_eq!(sprites.len(), SCATTERED as usize);
        assert_eq!(out.sprites.len(), seen);
        // About 1% in view, half of them turned.
        assert!(seen > 400 && seen < 700, "{seen} in view");
        assert!(
            turned > seen / 3 && turned < seen * 2 / 3,
            "{turned} turned"
        );
    }

    #[test]
    fn the_cull_benchmark_times_its_work() {
        let mut bencher = Bencher::new(Config::fast());
        cull(&mut bencher);
        let measurement = bencher.finish().unwrap();
        assert!(measurement.median_ns() > 0.0);
    }

    #[test]
    fn the_animation_benchmark_times_its_work() {
        let mut bencher = Bencher::new(Config::fast());
        frame(&mut bencher);
        let measurement = bencher.finish().unwrap();
        assert!(measurement.median_ns() > 0.0);
    }
}
