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

//! The engine's systems, which connect the components to the subsystems:
//! interpolation, movement and collision, triggers, parents, animation and
//! drawing.
//!
//! Turning a child's offset by its parent's rotation, in the tick, uses
//! `Vec2::rotate`, whose sine and cosine are nadir-core's own and the same
//! on every system, so that a replay of turning entities hashes alike
//! everywhere (ADR-0025, ADR-0106).
//! [`App::new`](crate::App::new) adds each first in its stage (ADR-0022).

use std::sync::atomic::{AtomicBool, Ordering};

use nadir_core::jobs::JobPool;
use nadir_core::log::warn;
use nadir_core::math::angle_delta;
use nadir_core::time::{Frame, Tick};
use nadir_core::{UVec2, Vec2};
use nadir_ecs::{Entity, Events, SparseSet, World};
use nadir_render::RenderFrame;

use crate::animation::AnimationClock;
use crate::speed::scaled;
use crate::{
    AnimationFinished, Animator, Clips, Collider, Collisions, EntityGroups, Facing, Parent,
    PrevTransform, Sprite, TimeScale, Transform, TriggerEnter, TriggerExit, Velocity,
};

/// The most steps from a child up to the entity it goes with.
pub(crate) const MOST_PARENTS: usize = 8;

/// Whether a chain of parents too long, or a loop, has been reported.
static WARNED_OF_CHAIN: AtomicBool = AtomicBool::new(false);

/// Whether an animator of a clip no longer in [`Clips`] has been reported.
static WARNED_OF_CLIP: AtomicBool = AtomicBool::new(false);

/// `nadir::snapshot`, first in the tick's `Input` stage: remembers where
/// each entity is before the tick moves it, for frames to draw from. It
/// gives a [`PrevTransform`] to every drawn entity that has none, one with
/// a [`Sprite`] or a [`Trail`](crate::Trail), and to the root of every
/// drawn child, which the child is drawn from.
pub(crate) fn snapshot(world: &World, _tick: &Tick) {
    let transforms = world.read::<Transform>();
    let sprites = world.read::<Sprite>();
    let trails = world.read::<crate::Trail>();
    let parents = world.read::<Parent>();
    let mut previous = world.write::<PrevTransform>();
    for (entity, previous) in previous.iter_mut() {
        if let Some(&transform) = transforms.get(entity) {
            previous.0 = transform;
        }
    }
    // Added at once, not through a command, so that a system later in this
    // tick can write it: a teleport in an entity's first tick.
    let sprited = sprites.iter().map(|(entity, _)| entity);
    let trailed = trails.iter().map(|(entity, _)| entity);
    for drawn in sprited.chain(trailed) {
        let root = if parents.contains(drawn) {
            root(&parents, drawn).map(|(root, _)| root)
        } else {
            None
        };
        for entity in [Some(drawn), root].into_iter().flatten() {
            if !previous.contains(entity)
                && world.is_alive(entity)
                && let Some(&transform) = transforms.get(entity)
            {
                previous.insert(entity, PrevTransform(transform));
            }
        }
    }
}

/// `nadir::groups`, in the tick's `Input` stage after `nadir::snapshot`, paused
/// or not: if the game has stopped or started a group since the last rebuild
/// of the [`Collisions`] world, rebuilds it with the groups that run, so that
/// no system of the tick meets a collider of a stopped one.
pub(crate) fn groups(world: &World, _tick: &Tick) {
    let mut collisions = world.resource_mut::<Collisions>();
    let groups = EntityGroups::new(world);
    if !collisions.follows(&groups) {
        rebuild(world, &mut collisions, &groups, &world.read());
    }
    collisions.warn_of_grids();
}

/// Rebuilds the `collisions` world, each collider where `transforms` has its
/// entity.
fn rebuild(
    world: &World,
    collisions: &mut Collisions,
    groups: &EntityGroups<'_>,
    transforms: &SparseSet<Transform>,
) {
    let colliders = world.read::<Collider>();
    let hulls = world.read::<crate::Hull>();
    collisions.rebuild(groups, &colliders, &hulls, transforms);
}

/// `nadir::movement`, first in the tick's `Movement` stage: rebuilds the
/// [`Collisions`] world, then moves every entity with a [`Velocity`], for a
/// tick of its own time ([`TimeScale`]), but those of the stopped groups. One
/// with a [`Collider`] slides along what it meets, and the ones after it see
/// where it went; one without moves freely. A [`Hull`](crate::Hull)'s parts
/// go where their entity goes.
///
/// All of it runs on one thread, whatever the job pool: each entity that
/// slides reads what the ones before it wrote, and moving 5,000 freely
/// takes 26 to 45 µs, less than the 81 µs they took when split among the
/// workers.
pub(crate) fn movement(world: &World, tick: &Tick) {
    let mut collisions = world.resource_mut::<Collisions>();
    let groups = EntityGroups::new(world);
    let velocities = world.read::<Velocity>();
    let scales = world.read::<TimeScale>();
    let mut transforms = world.write::<Transform>();
    rebuild(world, &mut collisions, &groups, &transforms);
    collisions.move_colliders(&velocities, &scales, &mut transforms, tick.dt);
    for (entity, velocity) in velocities.iter() {
        // Part 0 is a `Collider`, which moved its entity.
        let first = collisions.index(entity);
        if first.is_some_and(|first| collisions.part(first) == 0) {
            continue;
        }
        // One of a stopped group has no collider there, even if it has a
        // `Collider`.
        if !groups.is_running(entity) {
            continue;
        }
        if let Some(transform) = transforms.get_mut(entity) {
            transform.position += velocity.0 * (tick.dt * TimeScale::of(&scales, entity));
            if let Some(first) = first {
                collisions.follow(first, transform.position);
            }
        }
    }
}

/// `nadir::parent_offsets`, first in the tick's `PostMovement` stage: puts
/// each entity with a [`Parent`] where its chain of parents puts it, and
/// turns it as far.
pub(crate) fn parent_offsets(world: &World, _tick: &Tick) {
    let parents = world.read::<Parent>();
    let mut transforms = world.write::<Transform>();
    for (child, _) in parents.iter() {
        let Some((root, from)) = root(&parents, child) else {
            continue;
        };
        // The root has no parent, so this loop never writes it.
        let Some(&at) = transforms.get(root) else {
            continue;
        };
        if let Some(transform) = transforms.get_mut(child) {
            *transform = from.place(at);
        }
    }
}

/// `nadir::triggers`, after `nadir::parent_offsets`: moves every collider
/// to its entity's position, then sends the trigger pairs that began and
/// ended as [`TriggerEnter`] and [`TriggerExit`] events, but those of stopped
/// groups' entities, which wait. The job pool shares the searches of a crowd
/// of triggers.
pub(crate) fn triggers(world: &World, _tick: &Tick) {
    let mut collisions = world.resource_mut::<Collisions>();
    let groups = EntityGroups::new(world);
    let transforms = world.read::<Transform>();
    if collisions.follows(&groups) {
        collisions.sync(&transforms);
    } else {
        // A system stopped or started a group since the movement.
        rebuild(world, &mut collisions, &groups, &transforms);
    }
    let pool = world.resource::<JobPool>();
    let mut enter = world.resource_mut::<Events<TriggerEnter>>();
    let mut exit = world.resource_mut::<Events<TriggerExit>>();
    collisions.update_triggers(world, &groups, &pool, &mut enter, &mut exit);
}

/// `nadir::animate`, first in the frame's `Animate` stage: advances every
/// [`Animator`] by how long the simulation ran since the last frame (the
/// change in `RenderFrame::time`), in its entity's own time ([`TimeScale`]),
/// writes the texture and uv of the frame it shows into its entity's
/// [`Sprite`], and its size and pivot if the frame has a placement, and sends
/// [`AnimationFinished`] for each clip that plays once and ended. Those of the
/// stopped groups stay at their frames. Then it mirrors the Sprite of
/// each entity that faces [`Facing::Left`], and unmirrors the rest that
/// have a `Facing`.
pub(crate) fn animate(world: &World, _frame: &Frame) {
    let by = {
        let now = world.resource::<RenderFrame>().time;
        let mut clock = world.resource_mut::<AnimationClock>();
        let by = now.saturating_sub(clock.0);
        clock.0 = now;
        by
    };
    let clips = world.resource::<Clips>();
    let groups = EntityGroups::new(world);
    let scales = world.read::<TimeScale>();
    let mut animators = world.write::<Animator>();
    let mut sprites = world.write::<Sprite>();
    let mut finished = world.resource_mut::<Events<AnimationFinished>>();
    for (entity, animator) in animators.iter_mut() {
        if !groups.is_running(entity) {
            continue;
        }
        let Some(clip) = clips.get(animator.clip()) else {
            if !WARNED_OF_CLIP.swap(true, Ordering::Relaxed) {
                warn!(
                    "{entity:?} plays {:?}, which is not in `Clips`: it stays where it is",
                    animator.clip()
                );
            }
            continue;
        };
        let by = scaled(by, TimeScale::of(&scales, entity));
        let (index, ended) = animator.advance(clip, by);
        if ended {
            finished.send(AnimationFinished {
                entity,
                clip: animator.clip(),
            });
        }
        if let Some(sprite) = sprites.get_mut(entity) {
            let frame = clip.frames()[index];
            sprite.texture = frame.texture;
            sprite.uv = frame.uv;
            if let Some(placement) = frame.placement {
                sprite.size = placement.size;
                sprite.pivot = placement.pivot;
            }
        }
    }
    for (entity, &facing) in world.read::<Facing>().iter() {
        if let Some(sprite) = sprites.get_mut(entity) {
            sprite.flip.x = facing == Facing::Left;
        }
    }
}

/// What `nadir::extract_sprites` culls by, and what it culled: a
/// resource of the engine's alone, which the stats overlay reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Culling {
    /// The virtual image's size, as the renderer was made with it:
    /// [`Config::virtual_resolution`](crate::Config::virtual_resolution),
    /// whatever a game puts in [`VirtualResolution`](crate::VirtualResolution).
    pub(crate) virtual_size: UVec2,
    /// The sprites the last frame left out.
    pub(crate) culled: u32,
}

impl Culling {
    pub(crate) fn new(virtual_size: UVec2) -> Self {
        Self {
            virtual_size,
            culled: 0,
        }
    }
}

/// `nadir::extract_sprites`, first in the frame's `Extract` stage: draws
/// every entity with a [`Sprite`] and a [`Transform`], the frame's `alpha`
/// of the way from its [`PrevTransform`], turned by its rotation plus the
/// sprite's own. A child is drawn where its parent is drawn, by its offset
/// and rotation ([`drawn`]). A sprite whose bounds miss the camera's view,
/// its [`cull_rect`](nadir_render::Camera2D::cull_rect) for the frame's
/// camera, and that of each of the frame's world views that draws its
/// layer, is left out and counted in [`Culling`]; one of a hidden group is
/// left out, uncounted. The game's `Camera` stage has set the camera and the
/// views.
pub(crate) fn extract_sprites(world: &World, frame: &Frame) {
    let groups = EntityGroups::new(world);
    let sprites = world.read::<Sprite>();
    let transforms = world.read::<Transform>();
    let previous = world.read::<PrevTransform>();
    let parents = world.read::<Parent>();
    let mut culling = world.resource_mut::<Culling>();
    let mut out = world.resource_mut::<RenderFrame>();
    let shown = out.culling(culling.virtual_size);
    let mut culled = 0u32;
    for (entity, sprite) in sprites.iter() {
        if !groups.is_shown(entity) {
            continue;
        }
        if let Some(place) = drawn(&transforms, &previous, &parents, entity, frame.alpha) {
            let mut draw = sprite.draw(place.position);
            draw.rotation += place.rotation;
            if shown.shows(draw.layer, draw.bounds()) {
                out.sprites.push(draw);
            } else {
                culled = culled.saturating_add(1);
            }
        }
    }
    culling.culled = culled;
}

/// Where `entity` is drawn, and how far turned, in a frame `alpha` of the
/// way from the last tick to the next: [`between`] its [`PrevTransform`]
/// and its [`Transform`], or, for a child, where its root is drawn, by the
/// offsets and rotations of its chain of parents ([`root`]). A child whose
/// chain cannot be followed, or whose root has no `Transform`, is drawn by
/// its own. `None` for an entity with neither. The inspector's outline,
/// under `dev`, places a sprite by it.
pub(crate) fn drawn(
    transforms: &SparseSet<Transform>,
    previous: &SparseSet<PrevTransform>,
    parents: &SparseSet<Parent>,
    entity: Entity,
    alpha: f32,
) -> Option<Transform> {
    let own = |entity| {
        let current = *transforms.get(entity)?;
        Some(
            previous
                .get(entity)
                .map_or(current, |previous| between(previous.0, current, alpha)),
        )
    };
    let parented = if parents.contains(entity) {
        root(parents, entity).and_then(|(root, from)| Some(from.place(own(root)?)))
    } else {
        None
    };
    parented.or_else(|| own(entity))
}

/// `alpha` of the way from `from` to `to`: the position along the line,
/// and the angle the short way round, `from + angle_delta(from, to) ×
/// alpha`, so that a turn across ±π does not spin the long way.
fn between(from: Transform, to: Transform, alpha: f32) -> Transform {
    Transform {
        position: from.position.lerp(to.position, alpha),
        rotation: from.rotation + angle_delta(from.rotation, to.rotation) * alpha,
    }
}

/// Where a child is from the entity its chain of parents ends at, its
/// root: an offset in the root's frame, which turns with the root, and a
/// rotation added to the root's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct FromRoot {
    offset: Vec2,
    rotation: f32,
}

impl FromRoot {
    /// Where the child is, and how far it is turned, when its root is at
    /// `root`.
    pub(crate) fn place(self, root: Transform) -> Transform {
        Transform {
            position: root.position + self.offset.rotate(root.rotation),
            rotation: root.rotation + self.rotation,
        }
    }
}

/// The entity that `child` goes with, the first up its chain of parents
/// that has none, and where the child is from it. `None`, after a warning
/// the first time, if the chain is longer than [`MOST_PARENTS`] or loops.
pub(crate) fn root(parents: &SparseSet<Parent>, child: Entity) -> Option<(Entity, FromRoot)> {
    let mut at = child;
    let mut from = FromRoot::default();
    for _ in 0..=MOST_PARENTS {
        let Some(parent) = parents.get(at) else {
            return Some((at, from));
        };
        at = parent.entity;
        // Where the child was from the last entity, it now is from that
        // entity's parent: turned by the step's rotation, then moved by
        // its offset.
        from = FromRoot {
            offset: parent.offset + from.offset.rotate(parent.rotation),
            rotation: parent.rotation + from.rotation,
        };
    }
    if !WARNED_OF_CHAIN.swap(true, Ordering::Relaxed) {
        warn!(
            "{child:?} has more than {MOST_PARENTS} parents above it, or its parents loop: it \
             stays where it is"
        );
    }
    None
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::time::Duration;

    use std::f32::consts::{FRAC_PI_2, PI, TAU};

    use nadir_assets::Handle;
    use nadir_collision::{LayerMask, Shape, TileGrid};
    use nadir_core::{GenIndex, IVec2, Rect};
    use nadir_ecs::{FixedStage, FrameStage};
    use nadir_render::{Camera2D, Flip, Texture, ViewLayers, ViewSlot, WorldView};

    use super::*;
    use crate::{App, Clip, ClipFrame, Config, Hull, Placement, Playback};

    /// One tick's length, as a frame: it runs one tick.
    const TICK: Duration = Duration::from_nanos(16_666_667);
    const MS: Duration = Duration::from_millis(1);

    fn app() -> App {
        App::new(Config::default())
    }

    /// A texture handle, which nothing loads.
    fn texture() -> Handle<Texture> {
        Handle::new(GenIndex::new(0, std::num::NonZeroU32::MIN))
    }

    fn square(half: f32) -> Shape {
        Shape::Aabb {
            half: Vec2::splat(half),
        }
    }

    /// A velocity of `x` pixels a tick, to the right.
    fn per_tick(x: f32) -> Velocity {
        Velocity(Vec2::new(x * 60.0, 0.0))
    }

    fn at(x: f32, y: f32) -> Transform {
        Transform::at(Vec2::new(x, y))
    }

    fn position(app: &App, entity: Entity) -> Vec2 {
        app.world()
            .read::<Transform>()
            .get(entity)
            .expect("it has a Transform")
            .position
    }

    fn rotation(app: &App, entity: Entity) -> f32 {
        app.world()
            .read::<Transform>()
            .get(entity)
            .expect("it has a Transform")
            .rotation
    }

    /// A `Transform` at (`x`, `y`), turned by `rotation`.
    fn turned(x: f32, y: f32, rotation: f32) -> Transform {
        Transform {
            position: Vec2::new(x, y),
            rotation,
        }
    }

    #[track_caller]
    fn assert_turned(found: f32, expected: f32) {
        assert!((found - expected).abs() < 1e-5, "{found}, not {expected}");
    }

    #[track_caller]
    fn assert_near(found: Vec2, expected: Vec2) {
        let off = (found - expected).abs();
        assert!(off.x < 1e-3 && off.y < 1e-3, "{found:?}, not {expected:?}");
    }

    // -- movement -----------------------------------------------------------

    #[test]
    fn colliders_slide_against_walls_and_the_rest_move_freely() {
        let mut app = app();
        let mut grid = TileGrid::new(10, 10, 16.0, Vec2::ZERO);
        // A wall from x = 80 to 96.
        grid.set_solid(IVec2::new(5, 0), true);
        app.world().resource_mut::<Collisions>().set_grid(grid);
        let world = app.world_mut();
        let slider = world
            .spawn()
            .with(at(60.0, 8.0))
            .with(per_tick(10.0))
            .with(Collider::solid(square(4.0)))
            .id();
        let ghost = world.spawn().with(at(60.0, 8.0)).with(per_tick(10.0)).id();
        let resting = world.spawn().with(at(20.0, 30.0)).with(per_tick(0.0)).id();
        for _ in 0..3 {
            app.update(TICK, &[]);
        }
        assert_near(position(&app, slider), Vec2::new(76.0, 8.0));
        assert_near(position(&app, ghost), Vec2::new(90.0, 8.0));
        assert_eq!(position(&app, resting), Vec2::new(20.0, 30.0));
    }

    #[test]
    fn a_time_scale_scales_how_far_a_velocity_moves_an_entity() {
        // 8 pixels a tick for 4 ticks: 32 in the game's own time.
        for (scale, moved) in [
            (None, 32.0),
            (Some(1.0), 32.0),
            (Some(TimeScale::default().0), 32.0),
            (Some(0.5), 16.0),
            (Some(0.0), 0.0),
            (Some(2.0), 64.0),
            // Below 0, and not finite: it stands still.
            (Some(-1.0), 0.0),
            (Some(f32::NAN), 0.0),
            (Some(f32::INFINITY), 0.0),
        ] {
            for collides in [false, true] {
                let mut app = app();
                let world = app.world_mut();
                let ship = world.spawn().with(at(10.0, 20.0)).with(per_tick(8.0)).id();
                if collides {
                    let collider = Collider::solid(square(4.0));
                    world.write::<Collider>().insert(ship, collider);
                }
                if let Some(scale) = scale {
                    world.write::<TimeScale>().insert(ship, TimeScale(scale));
                }
                for _ in 0..4 {
                    app.update(TICK, &[]);
                }
                let what = format!("{scale:?}, a collider: {collides}");
                let found = position(&app, ship);
                assert_eq!(found, Vec2::new(10.0 + moved, 20.0), "{what}");
                // The velocity stays what the game set.
                let velocities = app.world().read::<Velocity>();
                assert_eq!(velocities.get(ship), Some(&per_tick(8.0)), "{what}");
            }
        }
    }

    #[test]
    fn a_time_scale_is_its_entity_s_alone_and_holds_from_the_tick_it_changes() {
        let mut app = app();
        let world = app.world_mut();
        let slowed = world
            .spawn()
            .with(at(0.0, 0.0))
            .with(per_tick(8.0))
            .with(TimeScale(0.5))
            .id();
        let other = world.spawn().with(at(0.0, 9.0)).with(per_tick(8.0)).id();
        app.update(TICK, &[]);
        assert_eq!(position(&app, slowed).x, 4.0);
        assert_eq!(position(&app, other).x, 8.0);
        app.world()
            .write::<TimeScale>()
            .insert(slowed, TimeScale(0.25));
        app.update(TICK, &[]);
        assert_eq!(position(&app, slowed).x, 6.0);
        app.world().write::<TimeScale>().remove(slowed);
        app.update(TICK, &[]);
        assert_eq!(position(&app, slowed).x, 14.0);
        assert_eq!(position(&app, other).x, 24.0);
    }

    #[test]
    fn a_slowed_collider_slides_and_one_at_0_still_stands_in_the_way() {
        let mut app = app();
        let mut grid = TileGrid::new(10, 10, 16.0, Vec2::ZERO);
        // A wall from x = 80 to 96.
        grid.set_solid(IVec2::new(5, 0), true);
        app.world().resource_mut::<Collisions>().set_grid(grid);
        let world = app.world_mut();
        // Down the wall's face, pushed into it, at half the pace.
        let slider = world
            .spawn()
            .with(at(76.0, 6.0))
            .with(Velocity(Vec2::new(600.0, 120.0)))
            .with(Collider::solid(square(4.0)))
            .with(TimeScale(0.5))
            .id();
        // One held still, though it has a velocity, and one that runs
        // into it.
        let held = world
            .spawn()
            .with(at(40.0, 60.0))
            .with(per_tick(8.0))
            .with(Collider::solid(square(4.0)))
            .with(TimeScale(0.0))
            .id();
        let runner = world
            .spawn()
            .with(at(20.0, 60.0))
            .with(per_tick(8.0))
            .with(Collider::solid(square(4.0)))
            .id();
        for _ in 0..3 {
            app.update(TICK, &[]);
        }
        assert_near(position(&app, slider), Vec2::new(76.0, 9.0));
        assert_eq!(position(&app, held), Vec2::new(40.0, 60.0));
        assert_near(position(&app, runner), Vec2::new(32.0, 60.0));
    }

    #[test]
    fn a_player_slides_along_a_wall_of_tiles_without_stopping_at_a_seam() {
        // A floor of 40 tiles of 16 px, its top at y = 160.3, on layer 1,
        // and a player's collider at the feet: 10 × 5.4, on layer 0,
        // colliding with layer 1. Pushed 1.7 px a tick into the floor and
        // 1.3 along it, the player reaches it in six ticks, and then slides
        // 1.3 px every tick across 25 seams. The floor and the collider are
        // off the binary fractions, so that the contact rounds, and only the
        // collision crate's tolerance keeps the seams from stopping it.
        let mut app = app();
        let mut grid = TileGrid::new(40, 20, 16.0, Vec2::new(0.0, 0.3));
        for x in 0..40 {
            grid.set_solid(IVec2::new(x, 10), true);
        }
        grid.layer = LayerMask::bit(1);
        app.world().resource_mut::<Collisions>().set_grid(grid);
        let feet = |mask| {
            Collider(nadir_collision::Collider {
                offset: Vec2::new(0.0, -2.7),
                layer: LayerMask::bit(0),
                mask,
                ..nadir_collision::Collider::solid(Shape::Aabb {
                    half: Vec2::new(5.0, 2.7),
                })
            })
        };
        let push = Velocity(Vec2::new(1.3, 1.7) * 60.0);
        let world = app.world_mut();
        let player = world
            .spawn()
            .with(at(20.5, 150.3))
            .with(push)
            .with(feet(LayerMask::bit(1)))
            .id();
        // A mover whose mask lacks the tiles' layer, and the player's, goes
        // through them.
        let ghost = world
            .spawn()
            .with(at(20.5, 150.3))
            .with(push)
            .with(feet(LayerMask::bit(2)))
            .id();
        let mut last = position(&app, player);
        for tick in 1..=300 {
            app.update(TICK, &[]);
            let now = position(&app, player);
            assert!(
                (now.x - last.x - 1.3).abs() < 1e-3,
                "tick {tick}: from {last:?} to {now:?}"
            );
            assert!(
                now.y <= 160.3 + 1e-3,
                "tick {tick}: into the floor at {now:?}"
            );
            if tick > 6 {
                assert!(
                    now.y > 160.3 - 0.02,
                    "tick {tick}: off the floor at {now:?}"
                );
            }
            last = now;
        }
        assert!(last.x > 20.5 + 25.0 * 16.0 - 16.0);
        assert!(position(&app, ghost).y > 600.0, "the ghost fell through");
    }

    /// Two boxes 10 px apart: `front` moves 10 px, `back` 20 px after it.
    fn convoy(front_first: bool) -> (App, Entity, Entity) {
        let mut app = app();
        let spawn = |world: &mut World, x: f32, speed: f32| {
            world
                .spawn()
                .with(at(x, 0.0))
                .with(per_tick(speed))
                .with(Collider::solid(square(5.0)))
                .id()
        };
        let world = app.world_mut();
        let (front, back) = if front_first {
            let front = spawn(world, 20.0, 10.0);
            (front, spawn(world, 0.0, 20.0))
        } else {
            let back = spawn(world, 0.0, 20.0);
            (spawn(world, 20.0, 10.0), back)
        };
        app.update(TICK, &[]);
        (app, front, back)
    }

    #[test]
    fn a_later_mover_sees_where_an_earlier_one_went() {
        // The colliders move in the order they were added.
        let (app, front, back) = convoy(true);
        assert_near(position(&app, front), Vec2::new(30.0, 0.0));
        assert_near(position(&app, back), Vec2::new(20.0, 0.0));
        // Moved first, the back one meets the front one where it was.
        let (app, front, back) = convoy(false);
        assert_near(position(&app, front), Vec2::new(30.0, 0.0));
        assert_near(position(&app, back), Vec2::new(10.0, 0.0));
    }

    #[test]
    fn movers_go_in_the_colliders_order_whatever_the_transforms_order() {
        let mut app = app();
        let world = app.world_mut();
        let collider = || Collider::solid(square(5.0));
        let front = world.spawn().with(per_tick(10.0)).with(collider()).id();
        let back = world.spawn().with(per_tick(20.0)).with(collider()).id();
        // A collider with no Transform, so that the Transforms are fewer,
        // and the Transforms in the other order.
        world.spawn().with(collider());
        world.write::<Transform>().insert(back, at(0.0, 0.0));
        world.write::<Transform>().insert(front, at(20.0, 0.0));
        app.update(TICK, &[]);
        assert_near(position(&app, front), Vec2::new(30.0, 0.0));
        assert_near(position(&app, back), Vec2::new(20.0, 0.0));
    }

    #[test]
    fn a_despawned_entity_has_no_collider_index_though_its_slot_is_stale() {
        let mut app = app();
        let world = app.world_mut();
        let gone = world
            .spawn()
            .with(at(0.0, 0.0))
            .with(Collider::solid(square(1.0)))
            .id();
        let kept = world
            .spawn()
            .with(at(50.0, 0.0))
            .with(Collider::solid(square(1.0)))
            .id();
        app.update(TICK, &[]);
        assert_eq!(app.world().resource::<Collisions>().index(gone), Some(0));
        app.world_mut().despawn(gone);
        // Two rebuilds on, the maps are the first's again, where `gone`'s
        // slot still says 0: now `kept`'s index.
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        let collisions = app.world().resource::<Collisions>();
        assert_eq!(collisions.index(gone), None);
        assert_eq!(collisions.index(kept), Some(0));
        assert_eq!(collisions.entity(0), kept);
    }

    #[test]
    fn a_solid_child_is_in_its_parents_way_unless_its_layer_is_not_in_the_mask() {
        let run = |child: Collider| {
            let mut app = app();
            let world = app.world_mut();
            let parent = world
                .spawn()
                .with(at(0.0, 0.0))
                .with(per_tick(30.0))
                .with(Collider(nadir_collision::Collider {
                    mask: LayerMask::bit(0),
                    ..nadir_collision::Collider::solid(square(4.0))
                }))
                .id();
            world.spawn().with(at(20.0, 0.0)).with(child).with(Parent {
                entity: parent,
                offset: Vec2::new(20.0, 0.0),
                rotation: 0.0,
            });
            app.update(TICK, &[]);
            position(&app, parent).x
        };
        // In the way: the move stops 12 px on, where the boxes touch.
        let solid = Collider::solid(square(4.0));
        assert!((run(solid) - 12.0).abs() < 1e-3);
        // Not in the way: a trigger, or a layer the parent does not hit.
        assert!((run(Collider::trigger(square(4.0))) - 30.0).abs() < 1e-3);
        let elsewhere = Collider(nadir_collision::Collider {
            layer: LayerMask::bit(1),
            ..nadir_collision::Collider::solid(square(4.0))
        });
        assert!((run(elsewhere) - 30.0).abs() < 1e-3);
    }

    // -- triggers -------------------------------------------------------------

    /// The trigger events of each tick, by tick.
    #[derive(Default)]
    struct Seen(Vec<(u64, &'static str, Entity, Entity)>);

    fn record(world: &World, tick: &Tick) {
        let mut seen = world.resource_mut::<Seen>();
        for event in world.resource::<Events<TriggerEnter>>().tick_events() {
            seen.0
                .push((tick.index, "enter", event.trigger, event.other));
        }
        for event in world.resource::<Events<TriggerExit>>().tick_events() {
            seen.0
                .push((tick.index, "exit", event.trigger, event.other));
        }
    }

    fn recording_app() -> App {
        app().insert_resource(Seen::default()).add_fixed_system(
            FixedStage::Cleanup,
            "record",
            record,
        )
    }

    /// A trigger box from x = 90 to 110 and y = -10 to 10.
    fn zone(world: &mut World) -> Entity {
        world
            .spawn()
            .with(at(100.0, 0.0))
            .with(Collider::trigger(square(10.0)))
            .id()
    }

    #[test]
    fn triggers_send_events_by_entity_and_an_exit_for_a_despawned_one() {
        let mut app = recording_app();
        let world = app.world_mut();
        let zone = zone(world);
        let mover = world
            .spawn()
            .with(at(80.0, 0.0))
            .with(per_tick(10.0))
            .with(Collider::solid(Shape::Circle { radius: 4.0 }))
            .id();
        // Tick 0 moves it into the zone, and tick 1 further in.
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        assert_eq!(
            app.world().resource::<Seen>().0,
            [(0, "enter", zone, mover)]
        );
        app.world_mut().despawn(mover);
        app.update(TICK, &[]);
        assert_eq!(
            app.world().resource::<Seen>().0[1..],
            [(2, "exit", zone, mover)],
            "the exit names the entity that left, though it is dead"
        );
        assert!(!app.world().is_alive(mover));
    }

    #[test]
    fn a_trigger_that_leaves_exits_and_one_that_a_game_moves_in_enters_at_once() {
        fn teleport(world: &World, tick: &Tick) {
            if tick.index == 1 {
                let jumper = world.resource::<Jumper>().0;
                if let Some(transform) = world.write::<Transform>().get_mut(jumper) {
                    transform.position = Vec2::new(100.0, 0.0);
                }
            }
        }
        struct Jumper(Entity);
        let mut app = recording_app().add_fixed_system(FixedStage::Movement, "teleport", teleport);
        let world = app.world_mut();
        let zone = zone(world);
        // Tick 0 takes it to x = 90, just inside the zone, and tick 1 out.
        let leaver = world
            .spawn()
            .with(at(100.0, 0.0))
            .with(per_tick(-10.0))
            .with(Collider::trigger(square(2.0)))
            .id();
        let jumper = world
            .spawn()
            .with(at(300.0, 0.0))
            .with(Collider::solid(square(2.0)))
            .id();
        app = app.insert_resource(Jumper(jumper));
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        let mut seen = app.world().resource::<Seen>().0.clone();
        seen.sort_by_key(|&(tick, kind, trigger, other)| {
            (tick, kind, trigger.index(), other.index())
        });
        // Two triggers detect each other. The game moved the jumper after
        // the engine's movement, and the zone still saw it this tick.
        let mut expected = vec![
            (0, "enter", zone, leaver),
            (0, "enter", leaver, zone),
            (1, "enter", zone, jumper),
            (1, "exit", zone, leaver),
            (1, "exit", leaver, zone),
        ];
        expected.sort_by_key(|&(tick, kind, trigger, other)| {
            (tick, kind, trigger.index(), other.index())
        });
        assert_eq!(seen, expected);
    }

    #[test]
    fn a_childs_collider_follows_its_parent_before_the_triggers_look() {
        let mut app = recording_app();
        let world = app.world_mut();
        // A zone from x = 27 to 33.
        let zone = world
            .spawn()
            .with(at(30.0, 0.0))
            .with(Collider::trigger(square(3.0)))
            .id();
        let parent = world.spawn().with(at(0.0, 0.0)).with(per_tick(10.0)).id();
        let child = world
            .spawn()
            .with(at(20.0, 0.0))
            .with(Collider::solid(Shape::Circle { radius: 2.0 }))
            .with(Parent {
                entity: parent,
                offset: Vec2::new(20.0, 0.0),
                rotation: 0.0,
            })
            .id();
        app.update(TICK, &[]);
        assert_near(position(&app, child), Vec2::new(30.0, 0.0));
        assert_eq!(
            app.world().resource::<Seen>().0,
            [(0, "enter", zone, child)]
        );
        let index = app.world().resource::<Collisions>().index(child);
        let collisions = app.world().resource::<Collisions>();
        let index = index.expect("the child has a collider");
        assert_eq!(collisions.entity(index), child);
        assert_near(collisions.world().position(index), Vec2::new(30.0, 0.0));
    }

    // -- hulls ----------------------------------------------------------------

    /// A part of `points`, solid on every layer.
    fn polygon_part(points: &[Vec2]) -> Collider {
        let polygon = nadir_collision::ConvexPolygon::new(points).expect("a convex polygon");
        Collider::solid(Shape::Polygon(polygon))
    }

    /// An L of two parts round its entity's position: part 1 a square from
    /// (-10, -10) to (10, 10), and part 2 a bar from (10, -10) to (30, 0).
    /// The notch below the bar, from (10, 0) to (30, 10), is in neither.
    /// Each part's edge 1 is its right side, and edge 2 its bottom.
    fn l_hull() -> Hull {
        let v = Vec2::new;
        Hull::new([
            polygon_part(&[
                v(-10.0, -10.0),
                v(10.0, -10.0),
                v(10.0, 10.0),
                v(-10.0, 10.0),
            ]),
            polygon_part(&[v(10.0, -10.0), v(30.0, -10.0), v(30.0, 0.0), v(10.0, 0.0)]),
        ])
    }

    #[test]
    fn a_hit_on_a_turned_hull_names_its_part_and_its_point_in_the_hull_s_own_frame() {
        use nadir_collision::Obstacle;

        let mut app = app();
        let ship_at = turned(100.0, 50.0, 0.6);
        // Its `Collider`, a circle round the hull on layer 1, which the
        // shots' mask leaves out: what moves it.
        let round = nadir_collision::Collider {
            layer: LayerMask::bit(1),
            ..nadir_collision::Collider::solid(Shape::Circle { radius: 32.0 })
        };
        let ship = app
            .world_mut()
            .spawn()
            .with(ship_at)
            .with(Collider(round))
            .with(l_hull())
            .id();
        app.update(TICK, &[]);
        let collisions = app.world().resource::<Collisions>();
        let first = collisions.index(ship).expect("its colliders");
        assert_eq!(collisions.world().len(), 3);
        assert_eq!(
            (0..3)
                .map(|n| collisions.part(first + n))
                .collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert_eq!(
            (0..3)
                .map(|n| collisions.entity(first + n))
                .collect::<Vec<_>>(),
            [ship; 3]
        );

        let world_point = |own: Vec2| ship_at.position + own.rotate(ship_at.rotation);
        let v = Vec2::new;
        // Shots in the ship's own frame: from, to, the part and edge hit,
        // and where.
        let shots = [
            (v(50.0, -5.0), v(-50.0, -5.0), 2, 1, v(30.0, -5.0)),
            (v(50.0, 5.0), v(-50.0, 5.0), 1, 1, v(10.0, 5.0)),
            // Up into the notch, to the bar's bottom.
            (v(25.0, 40.0), v(25.0, -40.0), 2, 2, v(25.0, 0.0)),
        ];
        for (from, to, part, edge, point) in shots {
            let hit = collisions
                .world()
                .segment(world_point(from), world_point(to), LayerMask::bit(0), None)
                .expect("a hit");
            let Obstacle::Collider(index) = hit.obstacle else {
                panic!("a collider, not {hit:?}");
            };
            assert_eq!(
                (collisions.entity(index), collisions.part(index)),
                (ship, part)
            );
            assert_eq!(hit.edge, Some(edge), "{hit:?}");
            // The inverse of the ship's transform puts the point in its
            // own frame, where its parts' points are.
            let own = (hit.point - ship_at.position).rotate(-ship_at.rotation);
            assert_near(own, point);
        }
    }

    #[test]
    fn a_polygon_collider_turns_with_its_entity() {
        let mut app = app();
        let v = Vec2::new;
        let bar = polygon_part(&[v(0.0, -1.0), v(40.0, -1.0), v(40.0, 1.0), v(0.0, 1.0)]);
        app.world_mut()
            .spawn()
            .with(turned(0.0, 0.0, FRAC_PI_2))
            .with(bar);
        app.update(TICK, &[]);
        let collisions = app.world().resource::<Collisions>();
        let mut out = Vec::new();
        // A quarter turn clockwise points the bar down, +Y.
        collisions
            .world()
            .point(v(0.0, 30.0), LayerMask::ALL, &mut out);
        assert_eq!(out, [0]);
        collisions
            .world()
            .point(v(30.0, 0.0), LayerMask::ALL, &mut out);
        assert_eq!(out, []);
    }

    #[test]
    fn an_entity_s_own_hull_never_stops_it_and_follows_it_for_the_movers_after_it() {
        let mut app = app();
        let world = app.world_mut();
        // Its `Collider` inside its own square part.
        let ship = world
            .spawn()
            .with(at(0.0, 0.0))
            .with(per_tick(10.0))
            .with(Collider::solid(square(2.0)))
            .with(l_hull())
            .id();
        // Moved after the ship, toward where its bar went: the bar's right
        // side, at x = 30 when the tick began, is at 40 after the ship's
        // move.
        let after = world
            .spawn()
            .with(at(60.0, -5.0))
            .with(per_tick(-20.0))
            .with(Collider::solid(square(1.0)))
            .id();
        app.update(TICK, &[]);
        assert_near(position(&app, ship), Vec2::new(10.0, 0.0));
        assert_near(position(&app, after), Vec2::new(41.0, -5.0));
        let collisions = app.world().resource::<Collisions>();
        let first = collisions.index(ship).expect("its colliders");
        for index in first..first + 3 {
            assert_eq!(collisions.world().position(index), position(&app, ship));
        }
    }

    #[test]
    fn a_hull_without_a_collider_moves_freely_and_its_parts_follow() {
        /// Where the parts are for a game's system after the engine's
        /// movement, before `nadir::triggers` puts every collider at its
        /// entity again.
        #[derive(Default)]
        struct Between(Vec<Vec2>);

        fn look(world: &World, _: &Tick) {
            let collisions = world.resource::<Collisions>();
            let parts = [1, 2].map(|index| collisions.world().position(index));
            world.resource_mut::<Between>().0.extend(parts);
        }

        let mut app = app().insert_resource(Between::default()).add_fixed_system(
            FixedStage::Movement,
            "look",
            look,
        );
        let world = app.world_mut();
        let wall = world
            .spawn()
            .with(at(15.0, 0.0))
            .with(Collider::solid(square(2.0)))
            .id();
        let drifter = world
            .spawn()
            .with(at(0.0, 0.0))
            .with(per_tick(10.0))
            .with(l_hull())
            .id();
        app.update(TICK, &[]);
        assert_near(position(&app, drifter), Vec2::new(10.0, 0.0));
        assert_eq!(position(&app, wall), Vec2::new(15.0, 0.0));
        // The colliders' entities first, then the hulls without one.
        let collisions = app.world().resource::<Collisions>();
        assert_eq!(collisions.index(wall), Some(0));
        assert_eq!(collisions.index(drifter), Some(1));
        assert_eq!([0, 1, 2].map(|index| collisions.part(index)), [0, 1, 2]);
        assert_eq!(collisions.entity(2), drifter);
        for index in [1, 2] {
            assert_eq!(collisions.world().position(index), position(&app, drifter));
        }
        let drifted = position(&app, drifter);
        assert_eq!(app.world().resource::<Between>().0, [drifted; 2]);
    }

    #[test]
    fn a_cast_that_ignores_an_entity_skips_its_whole_hull() {
        use nadir_collision::Obstacle;

        let mut app = app();
        let world = app.world_mut();
        let ship = world
            .spawn()
            .with(at(0.0, 0.0))
            .with(Collider::solid(square(2.0)))
            .with(l_hull())
            .id();
        let target = world
            .spawn()
            .with(at(60.0, -5.0))
            .with(Collider::solid(square(2.0)))
            .id();
        app.update(TICK, &[]);
        let collisions = app.world().resource::<Collisions>();
        let shot = |ignore: Option<u32>| {
            let hit = collisions.world().segment(
                Vec2::new(-40.0, -5.0),
                Vec2::new(100.0, -5.0),
                LayerMask::ALL,
                ignore,
            );
            match hit.map(|hit| hit.obstacle) {
                Some(Obstacle::Collider(index)) => {
                    Some((collisions.entity(index), collisions.part(index)))
                }
                _ => None,
            }
        };
        assert_eq!(shot(None), Some((ship, 1)));
        assert_eq!(shot(collisions.index(ship)), Some((target, 0)));
    }

    #[test]
    fn a_hull_in_a_trigger_is_one_pair_and_never_sets_off_its_own_trigger() {
        let mut app = recording_app();
        let world = app.world_mut();
        let zone = zone(world);
        // Its bar enters the zone in tick 0, and its square in tick 2.
        let ship = world
            .spawn()
            .with(at(60.0, 0.0))
            .with(per_tick(10.0))
            .with(l_hull())
            .id();
        // A hull whose trigger part overlaps its solid part, far away.
        world.spawn().with(at(300.0, 300.0)).with(Hull::new([
            Collider::trigger(square(10.0)),
            Collider::solid(square(5.0)),
        ]));
        for _ in 0..3 {
            app.update(TICK, &[]);
        }
        assert_eq!(position(&app, ship), Vec2::new(90.0, 0.0));
        assert_eq!(app.world().resource::<Seen>().0, [(0, "enter", zone, ship)]);
    }

    #[test]
    fn a_prefab_s_polygon_collider_and_hull_spawn_and_collide() {
        use nadir_scene::{PrefabLibrary, TypeRegistry};

        let mut app = app();
        let ship = r#"{"name": "ship", "components": {
            "Collider": {"shape": {"Polygon": {"points": [[-4, -2], [4, -2], [0, 6]]}}},
            "Hull": {"parts": [
                {"shape": {"Polygon": {"points": [[-10, -10], [10, -10], [10, 10], [-10, 10]]}}},
                {"shape": {"Polygon": {"points": [[10, -10], [30, -10], [30, 0], [10, 0]]}}}
            ]}}}"#;
        let value = nadir_codec::json::parse(ship, nadir_codec::Limits::default()).expect("JSON");
        let file = nadir_codec::prefab::read(&value).expect("a prefab");
        app.world_mut()
            .resource_mut::<PrefabLibrary>()
            .insert("data/prefabs/ship.kbj", file);
        let ship = {
            let world = app.world();
            let registry = world.resource::<TypeRegistry>();
            let library = world.resource::<PrefabLibrary>();
            let mut commands = world.commands();
            let ship = crate::reflect_context(world, "test", |mut cx| {
                library.spawn("ship", &[], &registry, &mut commands, &mut cx)
            })
            .expect("the ship spawns");
            commands.insert(ship, turned(0.0, 0.0, 0.6));
            ship
        };
        app.world_mut().apply_commands();
        assert_eq!(app.world().read::<Hull>().get(ship), Some(&l_hull()));
        let v = Vec2::new;
        let triangle = polygon_part(&[v(-4.0, -2.0), v(4.0, -2.0), v(0.0, 6.0)]);
        assert_eq!(app.world().read::<Collider>().get(ship), Some(&triangle));
        app.update(TICK, &[]);
        let collisions = app.world().resource::<Collisions>();
        assert_eq!(collisions.world().len(), 3);
        assert_eq!([0, 1, 2].map(|index| collisions.part(index)), [0, 1, 2]);
        // Turned with the ship: a point of the bar, in its own frame, is in
        // part 2 where the ship's rotation puts it.
        let mut out = Vec::new();
        let bar = Vec2::new(20.0, -5.0);
        collisions
            .world()
            .point(bar.rotate(0.6), LayerMask::ALL, &mut out);
        assert_eq!(out, [2]);
        collisions.world().point(bar, LayerMask::ALL, &mut out);
        assert_eq!(out, []);
    }

    // -- parents --------------------------------------------------------------

    #[test]
    fn a_chain_of_parents_puts_the_last_child_in_the_same_place_in_any_order() {
        for hand_first in [true, false] {
            let mut app = app();
            let world = app.world_mut();
            let root = world.spawn().with(at(10.0, 10.0)).with(per_tick(1.0)).id();
            let hand = world.spawn().with(at(0.0, 0.0)).id();
            let sword = world.spawn().with(at(0.0, 0.0)).id();
            let to_hand = Parent {
                entity: root,
                offset: Vec2::new(5.0, 0.0),
                rotation: 0.0,
            };
            let to_sword = Parent {
                entity: hand,
                offset: Vec2::new(0.0, 3.0),
                rotation: 0.0,
            };
            {
                let mut parents = world.write::<Parent>();
                if hand_first {
                    parents.insert(hand, to_hand);
                    parents.insert(sword, to_sword);
                } else {
                    parents.insert(sword, to_sword);
                    parents.insert(hand, to_hand);
                }
            }
            app.update(TICK, &[]);
            assert_near(position(&app, hand), Vec2::new(16.0, 10.0));
            assert_near(position(&app, sword), Vec2::new(16.0, 13.0));
        }
    }

    #[test]
    fn a_loop_of_parents_or_a_dead_parent_leaves_the_children_where_they_are() {
        let mut app = app();
        let world = app.world_mut();
        let a = world.spawn().with(at(1.0, 0.0)).id();
        let b = world.spawn().with(at(2.0, 0.0)).id();
        let dead = world.spawn().with(at(50.0, 0.0)).id();
        let orphan = world.spawn().with(at(3.0, 0.0)).id();
        world.despawn(dead);
        {
            let mut parents = world.write::<Parent>();
            let to = |entity| Parent {
                entity,
                offset: Vec2::ONE,
                rotation: 0.0,
            };
            parents.insert(a, to(b));
            parents.insert(b, to(a));
            parents.insert(orphan, to(dead));
        }
        app.update(TICK, &[]);
        assert_eq!(position(&app, a), Vec2::new(1.0, 0.0));
        assert_eq!(position(&app, b), Vec2::new(2.0, 0.0));
        assert_eq!(position(&app, orphan), Vec2::new(3.0, 0.0));
    }

    #[test]
    fn eight_parents_up_is_as_far_as_a_chain_goes() {
        let chain = |length: usize| {
            let mut app = app();
            let world = app.world_mut();
            let mut above = world.spawn().with(at(100.0, 0.0)).id();
            for _ in 0..length {
                let child = world.spawn().with(at(0.0, 0.0)).id();
                world.write::<Parent>().insert(
                    child,
                    Parent {
                        entity: above,
                        offset: Vec2::new(1.0, 0.0),
                        rotation: 0.0,
                    },
                );
                above = child;
            }
            app.update(TICK, &[]);
            position(&app, above).x
        };
        assert_eq!(chain(8), 108.0);
        assert_eq!(chain(9), 0.0, "too long: left where it was");
    }

    #[test]
    fn a_child_of_a_parent_turned_a_quarter_turn_sits_below_it_turned_too() {
        let mut app = app();
        let world = app.world_mut();
        let parent = world.spawn().with(turned(0.0, 0.0, FRAC_PI_2)).id();
        let child = world
            .spawn()
            .with(at(0.0, 0.0))
            .with(Parent {
                entity: parent,
                offset: Vec2::new(10.0, 0.0),
                rotation: 0.25,
            })
            .id();
        app.update(TICK, &[]);
        // +Y is down, and a positive rotation clockwise: (10, 0) turns to
        // (0, 10), below the parent.
        assert_near(position(&app, child), Vec2::new(0.0, 10.0));
        assert_eq!(rotation(&app, child), FRAC_PI_2 + 0.25);
        assert_eq!(rotation(&app, parent), FRAC_PI_2, "the parent stays");
    }

    #[test]
    fn a_chain_of_three_parents_turns_each_offset_by_the_rotations_above_it() {
        // In every order the parents could be stored in.
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let mut app = app();
            let world = app.world_mut();
            // Moved to (101, 50) by the tick, before the parents' offsets.
            let root = world
                .spawn()
                .with(turned(100.0, 50.0, FRAC_PI_2))
                .with(per_tick(1.0))
                .id();
            let [a, b, c] = [(); 3].map(|()| world.spawn().with(at(0.0, 0.0)).id());
            let links = [
                (a, root, Vec2::new(10.0, 0.0), FRAC_PI_2),
                (b, a, Vec2::new(5.0, 0.0), -FRAC_PI_2),
                (c, b, Vec2::new(0.0, 2.0), 0.0),
            ];
            {
                let mut parents = world.write::<Parent>();
                for index in order {
                    let (child, entity, offset, rotation) = links[index];
                    parents.insert(
                        child,
                        Parent {
                            entity,
                            offset,
                            rotation,
                        },
                    );
                }
            }
            app.update(TICK, &[]);
            // a: (10, 0) turned a quarter, from (101, 50), turned a half;
            // b: (5, 0) turned a half, from a, turned a quarter; c: (0, 2)
            // turned a quarter, from b.
            assert_near(position(&app, a), Vec2::new(101.0, 60.0));
            assert_turned(rotation(&app, a), PI);
            assert_near(position(&app, b), Vec2::new(96.0, 60.0));
            assert_turned(rotation(&app, b), FRAC_PI_2);
            assert_near(position(&app, c), Vec2::new(94.0, 60.0));
            assert_turned(rotation(&app, c), FRAC_PI_2);
        }
    }

    // -- interpolation and drawing ----------------------------------------------

    /// Where each frame drew its sprites, in order, and how far turned.
    #[derive(Default)]
    struct Drawn(Vec<Vec<(Vec2, f32)>>);

    fn record_drawn(world: &World, _: &Frame) {
        let places = world
            .resource::<RenderFrame>()
            .sprites
            .iter()
            .map(|sprite| (sprite.position, sprite.rotation))
            .collect();
        world.resource_mut::<Drawn>().0.push(places);
    }

    fn drawing_app() -> App {
        app().insert_resource(Drawn::default()).add_frame_system(
            FrameStage::Extract,
            "record_drawn",
            record_drawn,
        )
    }

    fn last_drawn(app: &App) -> Vec<Vec2> {
        last_places(app).into_iter().map(|(at, _)| at).collect()
    }

    /// How far the last frame turned its sprites, in order.
    fn last_turns(app: &App) -> Vec<f32> {
        last_places(app).into_iter().map(|(_, turn)| turn).collect()
    }

    fn last_places(app: &App) -> Vec<(Vec2, f32)> {
        app.world()
            .resource::<Drawn>()
            .0
            .last()
            .cloned()
            .unwrap_or_default()
    }

    /// The angle the test's system `turn_to` turns every entity without a
    /// parent to, in each tick.
    struct TurnTo(f32);

    fn turn_to(world: &World, _: &Tick) {
        let to = world.resource::<TurnTo>().0;
        let parents = world.read::<Parent>();
        for (entity, transform) in world.write::<Transform>().iter_mut() {
            if !parents.contains(entity) {
                transform.rotation = to;
            }
        }
    }

    fn turning_app(to: f32) -> App {
        drawing_app().insert_resource(TurnTo(to)).add_fixed_system(
            FixedStage::Gameplay,
            "turn_to",
            turn_to,
        )
    }

    #[test]
    fn a_drawn_entity_gets_a_prev_transform_and_is_drawn_between_ticks() {
        let mut app = drawing_app();
        let world = app.world_mut();
        let walker = world
            .spawn()
            .with(at(0.0, 0.0))
            .with(per_tick(6.0))
            .with(Sprite::new(texture(), Vec2::ONE))
            .id();
        let undrawn = world.spawn().with(at(0.0, 0.0)).with(per_tick(6.0)).id();
        // No tick yet: drawn where it is.
        app.update(5 * MS, &[]);
        assert_eq!(last_drawn(&app), [Vec2::ZERO]);
        assert!(!app.world().read::<PrevTransform>().contains(walker));
        // One tick, and 0.3 of the next: drawn 0.3 of the way.
        app.update(TICK, &[]);
        assert_near(last_drawn(&app)[0], Vec2::new(1.8, 0.0));
        let previous = app.world().read::<PrevTransform>();
        assert_eq!(previous.get(walker), Some(&PrevTransform(at(0.0, 0.0))));
        assert!(!previous.contains(undrawn), "only drawn entities get one");
    }

    /// The tick in which the teleport test's system teleports.
    struct TeleportAt(u64);

    #[test]
    fn a_teleport_that_writes_both_transforms_draws_nothing_on_the_way() {
        fn teleport(world: &World, tick: &Tick) {
            if tick.index == world.resource::<TeleportAt>().0 {
                // Far from 0 to 6, and still in the view, 480 wide about
                // the origin, which culls what it misses.
                let jump = Transform::at(Vec2::new(200.0, 0.0));
                let parents = world.read::<Parent>();
                for (entity, transform) in world.write::<Transform>().iter_mut() {
                    if !parents.contains(entity) {
                        *transform = jump;
                    }
                }
                for (entity, previous) in world.write::<PrevTransform>().iter_mut() {
                    if !parents.contains(entity) {
                        previous.0 = jump;
                    }
                }
            }
        }
        // In the entity's first tick too, which gives it its PrevTransform;
        // and a root that is not drawn, with a drawn child, which gets one
        // as well.
        for (tick, drawn_root) in [(0, true), (1, true), (0, false), (1, false)] {
            let mut app = drawing_app()
                .insert_resource(TeleportAt(tick))
                .add_fixed_system(FixedStage::Gameplay, "teleport", teleport);
            let world = app.world_mut();
            let root = world.spawn().with(at(0.0, 0.0)).with(per_tick(6.0)).id();
            let sprite = Sprite::new(texture(), Vec2::ONE);
            if drawn_root {
                world.write::<Sprite>().insert(root, sprite);
            } else {
                world.spawn().with(at(0.0, 0.0)).with(sprite).with(Parent {
                    entity: root,
                    offset: Vec2::ZERO,
                    rotation: 0.0,
                });
            }
            // Frames up to and past tick 1.
            for _ in 0..10 {
                app.update(4 * MS, &[]);
                let x = last_drawn(&app)[0].x;
                assert!(
                    x <= 6.0 + 1e-3 || x >= 200.0 - 1e-3,
                    "tick {tick}, drawn root {drawn_root}: drawn at {x}"
                );
            }
            assert!(last_drawn(&app)[0].x >= 200.0, "the teleport ran");
        }
    }

    #[test]
    fn a_child_is_drawn_where_its_parent_is_drawn_from_its_first_frame() {
        let mut app = drawing_app();
        let world = app.world_mut();
        let parent = world
            .spawn()
            .with(at(0.0, 0.0))
            .with(per_tick(6.0))
            .with(Sprite::new(texture(), Vec2::ONE))
            .id();
        world
            .spawn()
            .with(at(0.0, 0.0))
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Parent {
                entity: parent,
                offset: Vec2::new(0.0, -10.0),
                rotation: 0.0,
            });
        // Before any tick has placed the child.
        app.update(5 * MS, &[]);
        assert_eq!(last_drawn(&app), [Vec2::ZERO, Vec2::new(0.0, -10.0)]);
        app.update(TICK, &[]);
        let drawn = last_drawn(&app);
        assert_near(drawn[0], Vec2::new(1.8, 0.0));
        assert_near(drawn[1], Vec2::new(1.8, -10.0));
    }

    #[test]
    fn a_child_of_an_undrawn_root_is_drawn_between_ticks_too() {
        let mut app = drawing_app();
        let world = app.world_mut();
        let root = world.spawn().with(at(0.0, 0.0)).with(per_tick(6.0)).id();
        world
            .spawn()
            .with(at(0.0, 0.0))
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Parent {
                entity: root,
                offset: Vec2::new(0.0, -10.0),
                rotation: 0.0,
            });
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        // 0.3 of the way from tick 1's 6 px to tick 2's 12 px.
        app.update(5 * MS, &[]);
        assert_near(last_drawn(&app)[0], Vec2::new(7.8, -10.0));
        assert!(app.world().read::<PrevTransform>().contains(root));
    }

    #[test]
    fn a_turn_across_half_a_turn_is_drawn_the_short_way_round() {
        // From just short of +π to just past it, and back: 0.28 radians
        // each way, not 6.
        let short = TAU - 6.0;
        for (from, to, way) in [(3.0, -3.0, short), (-3.0, 3.0, -short)] {
            let mut app = turning_app(to);
            app.world_mut()
                .spawn()
                .with(turned(0.0, 0.0, from))
                .with(Sprite::new(texture(), Vec2::ONE));
            // No tick yet: drawn as it is.
            app.update(5 * MS, &[]);
            assert_eq!(last_turns(&app), [from]);
            // One tick, and 0.3 of the next: 0.3 of the short way.
            app.update(TICK, &[]);
            assert_turned(last_turns(&app)[0], from + way * 0.3);
            assert_eq!(
                app.world()
                    .read::<PrevTransform>()
                    .iter()
                    .next()
                    .map(|(_, it)| it.0),
                Some(turned(0.0, 0.0, from)),
                "it remembers the angle"
            );
        }
    }

    #[test]
    fn a_sprite_is_drawn_turned_by_its_entity_and_by_its_own_rotation() {
        let mut app = drawing_app();
        let world = app.world_mut();
        let mut sprite = Sprite::new(texture(), Vec2::ONE);
        sprite.rotation = 0.5;
        let ship = world.spawn().with(turned(0.0, 0.0, 1.0)).with(sprite).id();
        let mut turret = Sprite::new(texture(), Vec2::ONE);
        turret.rotation = 0.25;
        world.spawn().with(at(0.0, 0.0)).with(turret).with(Parent {
            entity: ship,
            offset: Vec2::new(4.0, 0.0),
            rotation: 0.125,
        });
        app.update(TICK, &[]);
        let turns = last_turns(&app);
        assert_turned(turns[0], 1.0 + 0.5);
        assert_turned(turns[1], 1.0 + 0.125 + 0.25);
        // The turret's offset turns with the ship, not with the ship's
        // sprite.
        assert_near(last_drawn(&app)[1], Vec2::new(4.0, 0.0).rotate(1.0));
    }

    #[test]
    fn a_sprite_is_drawn_in_its_blend_mode() {
        let mut app = app();
        let mut glow = Sprite::new(texture(), Vec2::ONE);
        glow.blend = nadir_render::SpriteBlend::Additive;
        let mut shadow = glow;
        shadow.blend = nadir_render::SpriteBlend::Multiply;
        let world = app.world_mut();
        world.spawn().with(at(0.0, 0.0)).with(glow);
        world.spawn().with(at(0.0, 4.0)).with(shadow);
        world
            .spawn()
            .with(at(0.0, 8.0))
            .with(Sprite::new(texture(), Vec2::ONE));
        app.update(TICK, &[]);
        let blends: Vec<nadir_render::SpriteBlend> = app
            .world()
            .resource::<RenderFrame>()
            .sprites
            .iter()
            .map(|sprite| sprite.blend)
            .collect();
        assert_eq!(
            blends,
            [
                nadir_render::SpriteBlend::Additive,
                nadir_render::SpriteBlend::Multiply,
                nadir_render::SpriteBlend::Alpha,
            ]
        );
    }

    #[test]
    fn a_child_is_drawn_turned_with_its_parent_between_ticks() {
        let mut app = turning_app(FRAC_PI_2);
        let world = app.world_mut();
        let root = world.spawn().with(at(0.0, 0.0)).id();
        world
            .spawn()
            .with(at(0.0, 0.0))
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Parent {
                entity: root,
                offset: Vec2::new(10.0, 0.0),
                rotation: 0.0,
            });
        app.update(5 * MS, &[]);
        app.update(TICK, &[]);
        // The tick turned the root a quarter turn, and the child to (0, 10);
        // 0.3 of the way there, the child is drawn on the arc between.
        let angle = FRAC_PI_2 * 0.3;
        assert_near(
            last_drawn(&app)[0],
            Vec2::new(angle.cos(), angle.sin()) * 10.0,
        );
        assert_turned(last_turns(&app)[0], angle);
        assert_near(position(&app, root), Vec2::ZERO);
        let child = app.world().read::<Parent>().entities()[0];
        assert_near(position(&app, child), Vec2::new(0.0, 10.0));
    }

    // -- culling ------------------------------------------------------------------

    /// Where the last frame drew its sprites, in order.
    fn extracted(app: &App) -> Vec<Vec2> {
        app.world()
            .resource::<RenderFrame>()
            .sprites
            .iter()
            .map(|sprite| sprite.position)
            .collect()
    }

    fn culled(app: &App) -> u32 {
        app.world().resource::<Culling>().culled
    }

    /// An entity at (`x`, `y`) with a sprite 8 × 8 from its feet.
    fn standing(app: &mut App, x: f32, y: f32) -> Entity {
        app.world_mut()
            .spawn()
            .with(at(x, y))
            .with(Sprite::new(texture(), Vec2::splat(8.0)))
            .id()
    }

    #[test]
    fn a_sprite_a_pixel_out_of_view_is_culled_and_one_over_its_edge_is_drawn() {
        // The default view, 480 × 270 about the origin: from (−240, −135)
        // to (240, 135). Each sprite is 8 × 8, its feet at its position.
        let mut app = app();
        let kept = [
            // Over the left edge, and over the bottom one.
            Vec2::new(-240.0, 0.0),
            Vec2::new(0.0, 138.0),
            // A quarter of a pixel out, left and below: inside the cull
            // rect's margin of half a pixel.
            Vec2::new(-244.25, 0.0),
            Vec2::new(0.0, 143.25),
        ];
        let out = [
            // A pixel out on each side: left, right, above and below.
            Vec2::new(-245.0, 0.0),
            Vec2::new(245.0, 0.0),
            Vec2::new(0.0, -136.0),
            Vec2::new(0.0, 144.0),
            // Half a pixel out: it touches the cull rect, and does not
            // overlap it.
            Vec2::new(-244.5, 0.0),
            // Far out.
            Vec2::new(-5000.0, 3000.0),
        ];
        for place in kept.iter().chain(&out) {
            standing(&mut app, place.x, place.y);
        }
        app.update(5 * MS, &[]);
        assert_eq!(extracted(&app), kept);
        assert_eq!(culled(&app), 6);
        // Counted afresh each frame.
        app.update(5 * MS, &[]);
        assert_eq!(culled(&app), 6);
    }

    #[test]
    fn a_turned_sprite_is_culled_by_the_box_round_its_turned_quad() {
        // A bar 100 long and 2 high, from its left end, 40 px left of the
        // view: it reaches 60 px into it pointing right, and away from it
        // pointing left, turned half a turn by its entity, its sprite, or
        // both by a quarter.
        let mut app = app();
        let mut bar = Sprite::new(texture(), Vec2::new(100.0, 2.0));
        bar.pivot = Vec2::new(0.0, 0.5);
        let world = app.world_mut();
        let right = world.spawn().with(at(-280.0, 0.0)).with(bar).id();
        let by_entity = world.spawn().with(turned(-280.0, 10.0, PI)).with(bar).id();
        let by_sprite = world
            .spawn()
            .with(at(-280.0, 20.0))
            .with(Sprite {
                rotation: PI,
                ..bar
            })
            .id();
        let by_both = world
            .spawn()
            .with(turned(-280.0, 30.0, FRAC_PI_2))
            .with(Sprite {
                rotation: FRAC_PI_2,
                ..bar
            })
            .id();
        // Below the view, pointing up the screen, it reaches 80 px into it.
        let up = world
            .spawn()
            .with(turned(0.0, 180.0, -FRAC_PI_2))
            .with(bar)
            .id();
        app.update(5 * MS, &[]);
        assert_eq!(
            extracted(&app),
            [Vec2::new(-280.0, 0.0), Vec2::new(0.0, 180.0)]
        );
        assert_eq!(culled(&app), 3);
        // Turned the other way, each swaps.
        let mut transforms = app.world().write::<Transform>();
        for (entity, rotation) in [
            (right, PI),
            (by_entity, 0.0),
            (by_both, -FRAC_PI_2),
            (up, FRAC_PI_2),
        ] {
            transforms.get_mut(entity).expect("placed").rotation = rotation;
        }
        app.world()
            .write::<Sprite>()
            .get_mut(by_sprite)
            .expect("drawn")
            .rotation = 0.0;
        drop(transforms);
        // Turned by a teleport, as no tick has run: drawn where it is.
        app.update(5 * MS, &[]);
        assert_eq!(
            extracted(&app),
            [
                Vec2::new(-280.0, 10.0),
                Vec2::new(-280.0, 20.0),
                Vec2::new(-280.0, 30.0)
            ]
        );
        assert_eq!(culled(&app), 2);
    }

    #[test]
    fn a_child_is_culled_where_its_parent_draws_it() {
        // A root out of view to the right, its child offset back into it,
        // and a root in view whose child it turns out of view.
        let mut app = app();
        let far = standing(&mut app, 400.0, 0.0);
        let near = standing(&mut app, 200.0, 0.0);
        let world = app.world_mut();
        world
            .spawn()
            .with(at(0.0, 0.0))
            .with(Sprite::new(texture(), Vec2::splat(8.0)))
            .with(Parent {
                entity: far,
                offset: Vec2::new(-300.0, 0.0),
                rotation: 0.0,
            });
        world
            .spawn()
            .with(at(0.0, 0.0))
            .with(Sprite::new(texture(), Vec2::splat(8.0)))
            .with(Parent {
                entity: near,
                offset: Vec2::new(0.0, 100.0),
                rotation: 0.0,
            });
        app.world()
            .write::<Transform>()
            .get_mut(near)
            .expect("placed")
            .rotation = -FRAC_PI_2;
        app.update(5 * MS, &[]);
        // The near root, and the far one's child at 400 − 300; the near
        // one's child is 100 px to its right, turned with it, at x = 300.
        let mut drawn = extracted(&app);
        drawn.sort_by(|a, b| a.x.total_cmp(&b.x));
        assert_eq!(drawn.len(), 2, "{drawn:?}");
        assert_near(drawn[0], Vec2::new(100.0, 0.0));
        assert_near(drawn[1], Vec2::new(200.0, 0.0));
        assert_eq!(culled(&app), 2);
    }

    #[test]
    fn culling_follows_the_camera_its_zoom_and_its_shake_as_this_frame_sets_them() {
        fn aim(world: &World, _: &Frame) {
            let aim = *world.resource::<Camera2D>();
            world.resource_mut::<RenderFrame>().camera = aim;
        }
        let mut app = app()
            .insert_resource(Camera2D {
                position: Vec2::new(1000.0, 0.0),
                ..Camera2D::default()
            })
            .add_frame_system(FrameStage::Camera, "aim", aim);
        // The view about x = 1000 from the frame's `Camera` stage.
        for x in [0.0, 1000.0, 1236.0, 1250.0] {
            standing(&mut app, x, 0.0);
        }
        app.update(5 * MS, &[]);
        assert_eq!(
            extracted(&app),
            [Vec2::new(1000.0, 0.0), Vec2::new(1236.0, 0.0)]
        );
        // At zoom 2 the view is 240 wide, to x = 1120.
        app.world().resource_mut::<Camera2D>().zoom = 2.0;
        app.update(5 * MS, &[]);
        assert_eq!(extracted(&app), [Vec2::new(1000.0, 0.0)]);
        // Shaken 20 px right, back at zoom 1, to x = 1260.
        *app.world().resource_mut::<Camera2D>() = Camera2D {
            position: Vec2::new(1000.0, 0.0),
            zoom: 1.0,
            shake: Vec2::new(20.0, 0.0),
        };
        app.update(5 * MS, &[]);
        assert_eq!(
            extracted(&app),
            [
                Vec2::new(1000.0, 0.0),
                Vec2::new(1236.0, 0.0),
                Vec2::new(1250.0, 0.0)
            ]
        );
        assert_eq!(culled(&app), 1);
    }

    #[test]
    fn culling_takes_the_virtual_resolution_the_renderer_is_made_with() {
        // A view of 64 × 36, about the origin: to x = 32. A game's own
        // `VirtualResolution` changes what its systems read, not the view.
        let mut app = App::new(Config {
            virtual_resolution: UVec2::new(64, 36),
            ..Config::default()
        })
        .insert_resource(crate::VirtualResolution(UVec2::new(480, 270)));
        standing(&mut app, 20.0, 0.0);
        standing(&mut app, 100.0, 0.0);
        app.update(5 * MS, &[]);
        assert_eq!(extracted(&app), [Vec2::new(20.0, 0.0)]);
        assert_eq!(culled(&app), 1);
    }

    #[test]
    fn a_sprite_out_of_the_camera_s_view_is_drawn_for_a_view_of_its_layer() {
        // Two views of 32 × 32 far from the camera, the first of layer 3
        // alone, which the game's `Camera` stage sets.
        let mut app = app().add_frame_system(FrameStage::Camera, "views", |world, _| {
            let mut frame = world.resource_mut::<RenderFrame>();
            for (slot, x, layers) in [
                (ViewSlot::A, 1000.0, ViewLayers::only(3)),
                (ViewSlot::D, 2000.0, ViewLayers::ALL),
            ] {
                let camera = Camera2D {
                    position: Vec2::new(x, 0.0),
                    ..Camera2D::default()
                };
                let mut view = WorldView::new(camera, UVec2::new(32, 32));
                view.layers = layers;
                frame.views.set(slot, view);
            }
        });
        let mut place = |x: f32, layer: u8| {
            let mut sprite = Sprite::new(texture(), Vec2::splat(8.0));
            sprite.layer = layer;
            app.world_mut().spawn().with(at(x, 0.0)).with(sprite);
        };
        place(0.0, 0);
        place(1000.0, 3);
        // Of a layer the view there does not draw.
        place(1000.0, 0);
        place(2000.0, 0);
        // Beside the view.
        place(1030.0, 3);
        app.update(5 * MS, &[]);
        let kept = [0.0, 1000.0, 2000.0].map(|x| Vec2::new(x, 0.0));
        assert_eq!(extracted(&app), kept);
        assert_eq!(culled(&app), 2);
        // Set anew each frame, by the same system, and not kept over it.
        app.update(5 * MS, &[]);
        assert_eq!(extracted(&app), kept);
    }

    // -- animation ----------------------------------------------------------------

    /// A texture handle other than [`texture`]'s: the clips' own.
    fn sheet() -> Handle<Texture> {
        Handle::new(GenIndex::new(1, NonZeroU32::MIN))
    }

    /// The region of frame `index` of a strip of 8 across [`sheet`].
    fn strip(index: u32) -> Rect {
        let left = index as f32 / 8.0;
        Rect::new(Vec2::new(left, 0.0), Vec2::new(left + 0.125, 1.0))
    }

    /// A clip of frames of `ms` milliseconds each, the i-th showing
    /// `strip(i)` of [`sheet`], added to the app's [`Clips`].
    fn add_clip(app: &App, ms: &[u64], playback: Playback) -> Handle<Clip> {
        let frames = (0..)
            .zip(ms)
            .map(|(index, &ms)| ClipFrame::new(sheet(), strip(index), Duration::from_millis(ms)))
            .collect();
        app.world()
            .resource_mut::<Clips>()
            .add(Clip::new(frames, playback))
    }

    fn sprite_of(app: &App, entity: Entity) -> Sprite {
        *app.world().read::<Sprite>().get(entity).expect("a sprite")
    }

    fn animator_of(app: &App, entity: Entity) -> Animator {
        *app.world()
            .read::<Animator>()
            .get(entity)
            .expect("an animator")
    }

    // `RenderFrame::time` can be a few nanoseconds short of the frames' sum,
    // except at multiples of 50 ms (three ticks), so the tests' frames end
    // a millisecond or more from the clips' frame ends, or on 50 ms.

    #[test]
    fn an_animator_draws_its_clips_frames_texture_and_uv() {
        let mut app = app();
        let clip = add_clip(&app, &[30, 30, 30], Playback::Loop);
        app.world_mut()
            .spawn()
            .with(at(0.0, 0.0))
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Animator::new(clip));
        // At 10, 35, 65 and 95 ms: the last is 5 ms into the second time
        // round.
        for (elapsed, frame) in [(10 * MS, 0), (25 * MS, 1), (30 * MS, 2), (30 * MS, 0)] {
            app.update(elapsed, &[]);
            let drawn = app.world().resource::<RenderFrame>().sprites[0];
            assert_eq!(
                (drawn.texture, drawn.uv),
                (sheet(), strip(frame)),
                "frame {frame}"
            );
        }
    }

    #[test]
    fn animators_follow_the_simulation_clock_not_the_frames_length() {
        let mut app = app();
        let clip = add_clip(&app, &[100, 100, 100], Playback::Loop);
        let walker = app
            .world_mut()
            .spawn()
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Animator::new(clip))
            .id();
        // A long frame while the clock stands still, as in a pause.
        animate(
            app.world(),
            &Frame {
                dt: 0.1,
                alpha: 0.0,
            },
        );
        assert_eq!(animator_of(&app, walker).elapsed(), Duration::ZERO);
        // The clock goes on 150 ms in a frame of 1 ms.
        app.world().resource_mut::<RenderFrame>().time = 150 * MS;
        animate(
            app.world(),
            &Frame {
                dt: 0.001,
                alpha: 0.0,
            },
        );
        assert_eq!(animator_of(&app, walker).elapsed(), 150 * MS);
        assert_eq!(sprite_of(&app, walker).uv, strip(1));
        // And back, which it never goes: nothing moves.
        app.world().resource_mut::<RenderFrame>().time = 100 * MS;
        animate(
            app.world(),
            &Frame {
                dt: 0.001,
                alpha: 0.0,
            },
        );
        assert_eq!(animator_of(&app, walker).elapsed(), 150 * MS);
    }

    #[test]
    fn a_time_scale_scales_how_fast_an_entity_s_animator_plays() {
        for (scale, elapsed, frame) in [
            (None, 150 * MS, 1),
            (Some(1.0), 150 * MS, 1),
            (Some(0.5), 75 * MS, 0),
            (Some(0.0), Duration::ZERO, 0),
            (Some(1.5), 225 * MS, 2),
            (Some(-1.0), Duration::ZERO, 0),
            (Some(f32::NAN), Duration::ZERO, 0),
            (Some(f32::INFINITY), Duration::ZERO, 0),
        ] {
            let mut app = app();
            let clip = add_clip(&app, &[100, 100, 100], Playback::Loop);
            let world = app.world_mut();
            let ship = world
                .spawn()
                .with(at(0.0, 0.0))
                .with(Sprite::new(texture(), Vec2::ONE))
                .with(Animator::new(clip))
                .id();
            if let Some(scale) = scale {
                world.write::<TimeScale>().insert(ship, TimeScale(scale));
            }
            // Three frames of 50 ms.
            for _ in 0..3 {
                app.update(50 * MS, &[]);
            }
            let off = animator_of(&app, ship).elapsed().abs_diff(elapsed);
            assert!(off < Duration::from_micros(1), "{scale:?}: {off:?} off");
            assert_eq!(sprite_of(&app, ship).uv, strip(frame), "{scale:?}");
        }
    }

    #[test]
    fn a_child_goes_with_a_slowed_parent_and_plays_in_its_own_time() {
        let mut app = app();
        let clip = add_clip(&app, &[100, 100, 100], Playback::Loop);
        let world = app.world_mut();
        let ship = world
            .spawn()
            .with(at(0.0, 0.0))
            .with(per_tick(8.0))
            .with(TimeScale(0.5))
            .id();
        let engine = world
            .spawn()
            .with(at(0.0, 0.0))
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Animator::new(clip))
            .with(Parent {
                entity: ship,
                offset: Vec2::new(-10.0, 0.0),
                rotation: 0.0,
            })
            .id();
        app.update(150 * MS, &[]);
        // Nine ticks: 36 pixels at half the pace.
        assert_near(position(&app, ship), Vec2::new(36.0, 0.0));
        assert_near(position(&app, engine), Vec2::new(26.0, 0.0));
        assert_eq!(animator_of(&app, engine).elapsed(), 150 * MS);
    }

    #[test]
    fn a_clip_of_a_slowed_entity_ends_as_much_later() {
        let mut app = app().insert_resource(Finishes::default()).add_frame_system(
            FrameStage::Ui,
            "record",
            record_finishes,
        );
        let clip = add_clip(&app, &[20, 30], Playback::Once);
        let burst = app
            .world_mut()
            .spawn()
            .with(Animator::new(clip))
            .with(TimeScale(0.5))
            .id();
        // Its 50 ms are 100 ms of the game's time.
        for _ in 0..3 {
            app.update(50 * MS, &[]);
        }
        let ended = AnimationFinished {
            entity: burst,
            clip,
        };
        let finishes = app.world().resource::<Finishes>();
        assert_eq!(finishes.frames, [vec![], vec![ended], vec![]]);
    }

    #[test]
    fn a_prefab_gives_a_time_scale_as_a_number() {
        use nadir_scene::{PrefabLibrary, TypeRegistry};

        let mut app = app();
        let drifter = r#"{"name": "drifter", "components": {
            "Transform": {"position": [0, 0]}, "Velocity": [480, 0], "TimeScale": 0.5}}"#;
        let limits = nadir_codec::Limits::default();
        let value = nadir_codec::json::parse(drifter, limits).expect("JSON");
        let file = nadir_codec::prefab::read(&value).expect("a prefab");
        app.world_mut()
            .resource_mut::<PrefabLibrary>()
            .insert("data/prefabs/drifter.kbj", file);
        let drifter = {
            let world = app.world();
            let registry = world.resource::<TypeRegistry>();
            let library = world.resource::<PrefabLibrary>();
            let mut commands = world.commands();
            crate::reflect_context(world, "test", |mut cx| {
                library.spawn("drifter", &[], &registry, &mut commands, &mut cx)
            })
            .expect("it spawns")
        };
        app.world_mut().apply_commands();
        let scale = app.world().read::<TimeScale>().get(drifter).copied();
        assert_eq!(scale, Some(TimeScale(0.5)));
        app.update(TICK, &[]);
        assert_eq!(position(&app, drifter), Vec2::new(4.0, 0.0));
    }

    #[test]
    fn a_time_scale_is_in_the_world_s_hash() {
        let hash = |scale: Option<f32>| {
            let mut app = app();
            let ship = app.world_mut().spawn().with(at(0.0, 0.0)).id();
            if let Some(scale) = scale {
                app.world()
                    .write::<TimeScale>()
                    .insert(ship, TimeScale(scale));
            }
            crate::world_hash(app.world())
        };
        let hashes = [None, Some(1.0), Some(0.5)].map(hash);
        assert_ne!(hashes[0], hashes[1]);
        assert_ne!(hashes[1], hashes[2]);
        assert_eq!(hashes, [None, Some(1.0), Some(0.5)].map(hash));
    }

    /// What the frames' readers of [`AnimationFinished`] saw, frame by
    /// frame, and how many the ticks' readers saw.
    #[derive(Default)]
    struct Finishes {
        frames: Vec<Vec<AnimationFinished>>,
        ticks: usize,
    }

    fn record_finishes(world: &World, _: &Frame) {
        let events = world.resource::<Events<AnimationFinished>>();
        let seen = events.frame_events().to_vec();
        world.resource_mut::<Finishes>().frames.push(seen);
    }

    fn count_tick_finishes(world: &World, _: &Tick) {
        let seen = world
            .resource::<Events<AnimationFinished>>()
            .tick_events()
            .len();
        world.resource_mut::<Finishes>().ticks += seen;
    }

    #[test]
    fn a_clip_that_plays_once_is_announced_once_in_the_frame_it_ends() {
        let mut app = app()
            .insert_resource(Finishes::default())
            .add_fixed_system(FixedStage::Gameplay, "count", count_tick_finishes)
            .add_frame_system(FrameStage::Ui, "record", record_finishes);
        let once = add_clip(&app, &[20, 30], Playback::Once);
        let looping = add_clip(&app, &[10, 10], Playback::Loop);
        let world = app.world_mut();
        let burst = world
            .spawn()
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Animator::new(once))
            .id();
        world
            .spawn()
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Animator::new(looping));
        // 50 ms, three ticks: exactly to the clip's end.
        app.update(50 * MS, &[]);
        assert_eq!(sprite_of(&app, burst).uv, strip(1));
        assert!(animator_of(&app, burst).is_finished());
        for _ in 0..4 {
            app.update(TICK, &[]);
        }
        assert_eq!(sprite_of(&app, burst).uv, strip(1), "held at its end");
        app.world()
            .write::<Animator>()
            .get_mut(burst)
            .expect("an animator")
            .restart();
        app.update(60 * MS, &[]);
        app.update(TICK, &[]);

        let ended = AnimationFinished {
            entity: burst,
            clip: once,
        };
        let finishes = app.world().resource::<Finishes>();
        // Once at its end, and once more after the restart; the looping
        // clip, round 9 times, never.
        let none = Vec::new();
        assert_eq!(
            finishes.frames,
            [
                vec![ended],
                none.clone(),
                none.clone(),
                none.clone(),
                none.clone(),
                vec![ended],
                none,
            ]
        );
        // Sent in a frame, the event is cleared before the next tick's
        // systems run: a guard against `nadir::animate` in a tick stage.
        assert_eq!(finishes.ticks, 0);
    }

    #[test]
    fn facing_left_mirrors_a_sprite_and_every_other_way_unmirrors_it() {
        let mut app = app();
        let mut mirrored = Sprite::new(texture(), Vec2::ONE);
        mirrored.flip = Flip { x: true, y: true };
        let world = app.world_mut();
        let facing = world.spawn().with(mirrored).with(Facing::Up).id();
        let animated_clip = add_clip(&app, &[30], Playback::Loop);
        let world = app.world_mut();
        let animated = world
            .spawn()
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Animator::new(animated_clip))
            .with(Facing::Left)
            .id();
        let unfacing = world.spawn().with(mirrored).id();
        let mut flips = Vec::new();
        for way in [
            Facing::Up,
            Facing::Left,
            Facing::Right,
            Facing::Left,
            Facing::Down,
        ] {
            *app.world()
                .write::<Facing>()
                .get_mut(facing)
                .expect("a facing") = way;
            app.update(TICK, &[]);
            flips.push(sprite_of(&app, facing).flip);
        }
        let flip = |x| Flip { x, y: true };
        assert_eq!(
            flips,
            [
                flip(false),
                flip(true),
                flip(false),
                flip(true),
                flip(false)
            ]
        );
        assert!(sprite_of(&app, animated).flip.x, "an animated one too");
        // Without a Facing, the flip is the game's.
        assert_eq!(sprite_of(&app, unfacing).flip, flip(true));
    }

    #[test]
    fn an_animator_added_late_moves_by_its_first_frames_step_only() {
        let mut app = app();
        let once = add_clip(&app, &[20, 30], Playback::Once);
        // 200 ms with no animator.
        app.update(200 * MS, &[]);
        let late = app
            .world_mut()
            .spawn()
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Animator::new(once))
            .id();
        app.update(10 * MS, &[]);
        assert_eq!(sprite_of(&app, late).uv, strip(0));
        assert!(!animator_of(&app, late).is_finished());
    }

    #[test]
    fn an_animator_without_a_sprite_plays_and_announces_its_end() {
        let mut app = app().insert_resource(Finishes::default()).add_frame_system(
            FrameStage::Ui,
            "record",
            record_finishes,
        );
        let once = add_clip(&app, &[20, 30], Playback::Once);
        let bare = app.world_mut().spawn().with(Animator::new(once)).id();
        app.update(50 * MS, &[]);
        assert!(animator_of(&app, bare).is_finished());
        let ended = AnimationFinished {
            entity: bare,
            clip: once,
        };
        assert_eq!(app.world().resource::<Finishes>().frames, [vec![ended]]);
    }

    /// The entity to start an animator on in tick 20, and its clip.
    #[derive(Clone, Copy)]
    struct Late(Entity, Handle<Clip>);

    /// Starts an animator in tick 20, at the time of the frame before.
    fn start_in_step(world: &World, tick: &Tick) {
        if tick.index == 20 {
            let Late(entity, clip) = *world.resource::<Late>();
            let time = world.resource::<RenderFrame>().time;
            world
                .write::<Animator>()
                .insert(entity, Animator::starting_at(clip, time));
        }
    }

    #[test]
    fn an_animator_started_at_the_frames_time_keeps_in_step_with_the_tiles() {
        let mut app = app().add_fixed_system(FixedStage::Gameplay, "start", start_in_step);
        let clip = add_clip(&app, &[100, 100, 100], Playback::Loop);
        let walker = app
            .world_mut()
            .spawn()
            .with(Sprite::new(texture(), Vec2::ONE))
            .id();
        let mut app = app.insert_resource(Late(walker, clip));
        let mut checked = 0;
        for _ in 0..200 {
            app.update(7 * MS, &[]);
            let time = app.world().resource::<RenderFrame>().time;
            let started = app.world().read::<Animator>().contains(walker);
            // A millisecond or more from a frame's end: the tiles' time is
            // whole milliseconds.
            let into = time.as_nanos() % 100_000_000;
            if started && (1_000_000..99_000_000).contains(&into) {
                // The frame tiles of 3 frames of 100 ms show (the
                // `tile_chunk` shader).
                let tile = (time.as_millis() / 100 % 3) as u32;
                assert_eq!(sprite_of(&app, walker).uv, strip(tile), "at {time:?}");
                checked += 1;
            }
        }
        assert!(checked > 100, "{checked}");
    }

    #[test]
    fn a_placed_frame_sets_the_sprite_s_size_and_pivot_and_an_unplaced_one_keeps_them() {
        let mut app = app();
        // Two trimmed frames, each its own size and pivot; then a clip of
        // frames with no placement.
        let placed = |index: u32, size: Vec2, pivot: Vec2| {
            let mut frame = ClipFrame::new(sheet(), strip(index), 30 * MS);
            frame.placement = Some(Placement { size, pivot });
            frame
        };
        let trimmed = app.world().resource_mut::<Clips>().add(Clip::new(
            vec![
                placed(0, Vec2::new(10.0, 20.0), Vec2::new(0.5, 1.0)),
                placed(1, Vec2::new(9.0, 18.0), Vec2::new(4.0 / 9.0, 1.0)),
            ],
            Playback::Loop,
        ));
        let plain = add_clip(&app, &[30], Playback::Loop);
        let walker = app
            .world_mut()
            .spawn()
            .with(at(0.0, 0.0))
            .with(Sprite::new(texture(), Vec2::new(12.0, 20.0)))
            .with(Animator::new(trimmed))
            .with(Facing::Left)
            .id();
        app.update(10 * MS, &[]);
        let sprite = sprite_of(&app, walker);
        assert_eq!(
            (sprite.size, sprite.pivot),
            (Vec2::new(10.0, 20.0), Vec2::new(0.5, 1.0))
        );
        app.update(30 * MS, &[]);
        let drawn = app.world().resource::<RenderFrame>().sprites[0];
        assert_eq!((drawn.uv, drawn.size), (strip(1), Vec2::new(9.0, 18.0)));
        assert_eq!(drawn.pivot, Vec2::new(4.0 / 9.0, 1.0));
        // Mirrored about that pivot by render, as its flip says.
        assert!(drawn.flip.x);
        // A frame with no placement leaves the last one's.
        app.world()
            .write::<Animator>()
            .get_mut(walker)
            .expect("an animator")
            .play(plain);
        app.update(10 * MS, &[]);
        let sprite = sprite_of(&app, walker);
        assert_eq!(sprite.uv, strip(0));
        assert_eq!(
            (sprite.size, sprite.pivot),
            (Vec2::new(9.0, 18.0), Vec2::new(4.0 / 9.0, 1.0))
        );
    }

    #[test]
    fn an_animator_whose_clip_was_removed_leaves_its_sprite_as_it_was() {
        let mut app = app();
        let clip = add_clip(&app, &[30, 30], Playback::Loop);
        let walker = app
            .world_mut()
            .spawn()
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Animator::new(clip))
            .id();
        app.update(10 * MS, &[]);
        assert_eq!(sprite_of(&app, walker).uv, strip(0));
        let before = animator_of(&app, walker);
        app.world().resource_mut::<Clips>().remove(clip);
        app.update(30 * MS, &[]);
        assert_eq!(sprite_of(&app, walker).uv, strip(0));
        assert_eq!(animator_of(&app, walker), before);
    }

    /// 5,000 colliding entities tick after tick, with entities spawned
    /// and despawned through commands and trigger events each tick:
    /// nothing allocates once the buffers have grown (the M4 exit, and the
    /// M4.1 note on commands and events).
    #[cfg(feature = "dev")]
    mod steady_ticks {
        use nadir_core::Pcg32;
        use nadir_platform::{AllocCounts, thread_alloc_counts};

        use super::*;

        const BODIES: usize = 5_000;
        /// Trigger zones that stay put.
        const ZONES: usize = 40;
        /// Triggers spawned each tick, each despawned [`CHURN_TICKS`]
        /// later.
        const CHURN: usize = 10;
        const CHURN_TICKS: usize = 4;
        /// Frames in a pass, every sixth of two ticks: 28 ticks, a whole
        /// number of churns.
        const FRAMES: usize = 24;

        /// Where each body starts, to start each pass from.
        struct Start(Vec<(Entity, Transform, Velocity)>);

        /// The churning triggers: where each slot of the ring spawns its
        /// trigger, and which entity holds it now.
        struct Churn {
            spots: Vec<Vec2>,
            live: Vec<Entity>,
            next: usize,
        }

        /// What the counted ticks did.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        struct Tally {
            enters: u32,
            exits: u32,
            /// Exits that name an entity despawned since.
            dead_exits: u32,
        }

        fn churn(world: &World, _: &Tick) {
            let mut churn = world.resource_mut::<Churn>();
            let mut commands = world.commands();
            for _ in 0..CHURN {
                let slot = churn.next;
                if let Some(&old) = churn.live.get(slot) {
                    commands.despawn(old);
                }
                let trigger = commands
                    .spawn()
                    .with(Transform::at(churn.spots[slot]))
                    .with(Collider::trigger(Shape::Circle { radius: 10.0 }))
                    .with(Sprite::new(texture(), Vec2::ONE))
                    .id();
                if slot < churn.live.len() {
                    churn.live[slot] = trigger;
                } else {
                    churn.live.push(trigger);
                }
                churn.next = (slot + 1) % (CHURN * CHURN_TICKS);
            }
        }

        fn tally(world: &World, _: &Tick) {
            let mut tally = world.resource_mut::<Tally>();
            let enters = world.resource::<Events<TriggerEnter>>().tick_events().len();
            tally.enters += u32::try_from(enters).expect("a few");
            for exit in world.resource::<Events<TriggerExit>>().tick_events() {
                tally.exits += 1;
                if !world.is_alive(exit.trigger) || !world.is_alive(exit.other) {
                    tally.dead_exits += 1;
                }
            }
        }

        /// The crowd of `collision_slide_5k` (nadir-bench): 16 px tiles,
        /// one in five solid; boxes and circles 10 to 14 px across, a
        /// tenth of them triggers, moving 2 to 4 px a tick; and the zones
        /// and the churning triggers' spots among them.
        fn scene() -> App {
            let mut app = app()
                .add_fixed_system(FixedStage::Gameplay, "churn", churn)
                .add_fixed_system(FixedStage::Cleanup, "tally", tally)
                .insert_resource(Tally::default());
            let mut rng = Pcg32::new(0x5_7ead, 0);
            let mut grid = TileGrid::new(128, 128, 16.0, Vec2::ZERO);
            let mut open = Vec::new();
            for y in 0..128 {
                for x in 0..128 {
                    if rng.range(0..5u32) == 0 {
                        grid.set_solid(IVec2::new(x, y), true);
                    } else {
                        open.push(grid.cell_rect(IVec2::new(x, y)).center());
                    }
                }
            }
            rng.shuffle(&mut open);
            let world = app.world_mut();
            let mut start = Vec::with_capacity(BODIES);
            for (index, &middle) in open[..BODIES].iter().enumerate() {
                let half = Vec2::new(rng.range(5.0..7.0), rng.range(5.0..7.0));
                let shape = if index % 2 == 0 {
                    Shape::Circle { radius: half.x }
                } else {
                    Shape::Aabb { half }
                };
                let collider = if index % 10 == 0 {
                    Collider::trigger(shape)
                } else {
                    Collider::solid(shape)
                };
                let jitter = Vec2::new(rng.range(-1.0..1.0), rng.range(-1.0..1.0));
                let angle = rng.range(0.0..std::f32::consts::TAU);
                let velocity = Velocity(Vec2::from_angle(angle) * rng.range(2.0..4.0) * 60.0);
                // One in 25 turned, with a hull of two triangles: the
                // rebuild turns them each tick.
                let hulled = index % 25 == 0;
                let transform = Transform {
                    position: middle + jitter,
                    rotation: if hulled { angle } else { 0.0 },
                };
                let body = world
                    .spawn()
                    .with(transform)
                    .with(velocity)
                    .with(collider)
                    .with(Sprite::new(texture(), half * 2.0))
                    .id();
                if hulled {
                    world.write::<Hull>().insert(body, two_triangles(half.x));
                }
                start.push((body, transform, velocity));
            }
            for &middle in &open[BODIES..BODIES + ZONES] {
                world
                    .spawn()
                    .with(Transform::at(middle))
                    .with(Collider::trigger(Shape::Circle { radius: 24.0 }));
            }
            let spots = open[BODIES + ZONES..][..CHURN * CHURN_TICKS].to_vec();
            world.resource_mut::<Collisions>().set_grid(grid);
            app.insert_resource(Start(start)).insert_resource(Churn {
                spots,
                live: Vec::with_capacity(CHURN * CHURN_TICKS),
                next: 0,
            })
        }

        /// A hull of two triangles that meet at the middle, `size` pixels
        /// out each way.
        fn two_triangles(size: f32) -> Hull {
            let v = Vec2::new;
            Hull::new([
                polygon_part(&[v(0.0, -size), v(size, 0.0), v(0.0, size)]),
                polygon_part(&[v(0.0, size), v(-size, 0.0), v(0.0, -size)]),
            ])
        }

        /// Puts every body back where it started, in place.
        fn restart(app: &App) {
            let world = app.world();
            let start = world.resource::<Start>();
            let mut transforms = world.write::<Transform>();
            let mut velocities = world.write::<Velocity>();
            let mut previous = world.write::<PrevTransform>();
            for &(body, transform, velocity) in &start.0 {
                *transforms.get_mut(body).expect("a body") = transform;
                *velocities.get_mut(body).expect("a body") = velocity;
                if let Some(previous) = previous.get_mut(body) {
                    previous.0 = transform;
                }
            }
        }

        /// Runs a pass from the start and returns what it allocated.
        fn pass(app: &mut App) -> AllocCounts {
            restart(app);
            *app.world().resource_mut::<Tally>() = Tally::default();
            let before = thread_alloc_counts();
            for frame in 0..FRAMES {
                let ticks = if frame % 6 == 5 { 2 } else { 1 };
                app.update(TICK * ticks, &[]);
            }
            thread_alloc_counts().since(before)
        }

        #[test]
        fn a_steady_tick_of_5k_colliding_entities_allocates_nothing() {
            let mut app = scene();
            // The first pass grows the buffers, and the second starts as
            // the third will, after a pass: nothing it needs is new.
            assert_ne!(pass(&mut app), AllocCounts::default(), "the first grows");
            pass(&mut app);
            let second = *app.world().resource::<Tally>();
            let third = pass(&mut app);
            assert_eq!(third, AllocCounts::default(), "the steady pass allocated");

            // The pass did what it should have to count.
            let tally = *app.world().resource::<Tally>();
            assert_eq!(tally, second, "the same pass, the same events");
            assert!(tally.enters > 100 && tally.exits > 100, "{tally:?}");
            assert!(tally.dead_exits >= 10, "{tally:?}");
            let start = app.world().resource::<Start>();
            let transforms = app.world().read::<Transform>();
            let stopped = start
                .0
                .iter()
                .filter(|&&(body, from, velocity)| {
                    let went = transforms.get(body).expect("a body").position - from.position;
                    // 28 ticks of free movement.
                    went.length() < velocity.0.length() * 28.0 / 60.0 * 0.9
                })
                .count();
            assert!(stopped > 500, "{stopped} bodies were stopped");
            // The last frame ran two ticks.
            assert_eq!(app.world().resource::<crate::TickStats>().ticks, 2);
        }
    }

    /// Animators by the thousand, a quarter of them on a clip that plays
    /// once and that a frame system restarts when it ends, in frames of
    /// fixed lengths, some with no tick and some with two.
    #[cfg(feature = "dev")]
    mod steady_animation {
        use nadir_platform::{AllocCounts, thread_alloc_counts};

        use super::*;

        /// How many animate.
        const ANIMATORS: u32 = 10_000;
        /// The frames of a pass: three of a third of a tick, then one of
        /// two ticks, eight times, 400 ms in all.
        const FRAMES: usize = 32;

        /// Each animator as it starts a pass.
        struct Start(Vec<(Entity, Animator)>);

        /// The clips that ended in the counted frames.
        #[derive(Default)]
        struct Finished(usize);

        /// Restarts each clip that ended, as a game replays an effect.
        fn replay(world: &World, _: &Frame) {
            let events = world.resource::<Events<AnimationFinished>>();
            let mut animators = world.write::<Animator>();
            for ended in events.frame_events() {
                if let Some(animator) = animators.get_mut(ended.entity) {
                    animator.restart();
                }
            }
            world.resource_mut::<Finished>().0 += events.frame_events().len();
        }

        fn scene() -> App {
            let mut app = app().insert_resource(Finished::default()).add_frame_system(
                FrameStage::Animate,
                "replay",
                replay,
            );
            // Longer than a tick: between two ends of these clips a tick
            // clears the events' tick buffer, which frame sends fill too.
            let once = add_clip(&app, &[20, 20], Playback::Once);
            // A walk of trimmed frames, each of its own size and pivot.
            let frames = (0..4)
                .map(|index| {
                    let mut frame = ClipFrame::new(sheet(), strip(index), 100 * MS);
                    frame.placement = Some(Placement {
                        size: Vec2::new(10.0 + index as f32, 20.0),
                        pivot: Vec2::new(0.5, 1.0),
                    });
                    frame
                })
                .collect();
            let walk = app
                .world()
                .resource_mut::<Clips>()
                .add(Clip::new(frames, Playback::Loop));
            let ways = [Facing::Down, Facing::Up, Facing::Left, Facing::Right];
            let world = app.world_mut();
            let mut start = Vec::with_capacity(ANIMATORS as usize);
            for index in 0..ANIMATORS {
                let animator = if index % 4 == 0 {
                    Animator::new(once)
                } else {
                    Animator::starting_at(walk, MS * index)
                };
                let entity = world
                    .spawn()
                    .with(at(index as f32, 0.0))
                    .with(Sprite::new(texture(), Vec2::ONE))
                    .with(animator)
                    .with(ways[index as usize % 4])
                    .id();
                start.push((entity, animator));
            }
            app.insert_resource(Start(start))
        }

        /// Runs a pass from the start and returns what it allocated.
        fn pass(app: &mut App) -> AllocCounts {
            {
                let world = app.world();
                let start = world.resource::<Start>();
                let mut animators = world.write::<Animator>();
                for &(entity, animator) in &start.0 {
                    *animators.get_mut(entity).expect("an animator") = animator;
                }
                world.resource_mut::<Finished>().0 = 0;
            }
            let before = thread_alloc_counts();
            for frame in 0..FRAMES {
                let length = if frame % 4 == 3 { TICK * 2 } else { TICK / 3 };
                app.update(length, &[]);
            }
            thread_alloc_counts().since(before)
        }

        #[test]
        fn a_steady_frame_of_10k_animators_allocates_nothing() {
            let mut app = scene();
            assert_ne!(pass(&mut app), AllocCounts::default(), "the first grows");
            pass(&mut app);
            let second = app.world().resource::<Finished>().0;
            let third = pass(&mut app);
            assert_eq!(third, AllocCounts::default(), "the steady pass allocated");
            // Each of the 2,500 clips of 40 ms ended in each 50 ms of
            // frames, in the frame of two ticks, and was restarted.
            let finished = app.world().resource::<Finished>().0;
            assert_eq!((finished, second), (2_500 * 8, 2_500 * 8));
        }
    }
}
