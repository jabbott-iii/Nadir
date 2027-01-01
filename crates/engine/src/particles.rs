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

//! Particle effects in the facade (roadmap M14.3, ADR-0122, ADR-0123): the
//! [`Emitter`] asset, an emitter file the cook checked; the
//! [`ParticleEmitter`] component, which plays one on its entity; the
//! [`Particles`] resource, which keeps every pool of particles under
//! [`MAX_PARTICLES`] and plays one-off [`Particles::burst`]s; and the
//! engine's two systems, `nadir::particles`, which moves them, and
//! `nadir::extract_particles`, which draws them.
//!
//! Particles are cosmetic (`docs/subsystems/render.md`, "Particles"): they
//! have no entity each, are never saved or hashed, and run in the frame
//! with its time step, on random numbers of their own, so gameplay's
//! random numbers and the world's hash are the same at any frame rate.

use std::mem;
use std::time::Duration;

use nadir_assets::{Asset, AssetError, AssetServer, DecodeCtx, FinalizeCtx, Handle};
use nadir_codec::emitter::{self, EmitterDef};
use nadir_core::log::warn;
use nadir_core::time::Frame;
use nadir_core::{Pcg32, Vec2};
use nadir_ecs::{Component, Entity, SparseSet, World};
use nadir_render::{
    EmitterPlace, MAX_PARTICLES, ParticleClip, ParticleFrame, ParticlePool, RenderFrame, SortMode,
};

use crate::glue::{Culling, drawn};
use crate::{Clip, Clips, EntityGroups, Group, Groups, Parent, Playback, PrevTransform, Transform};

/// The seed of the particles' random numbers. Each pool made draws from a
/// stream of its own (`Pcg32::new(SEED, stream)`), counted from 0.
const SEED: u64 = 0x7061_7274_6963_6c65;

/// A particle emitter: an emitter file the cook checked and wrote as
/// `data/particles/<name>.kbj` (`assets-and-codecs.md`, "Particle
/// emitters"), loaded with the [`AssetServer`] as any asset.
///
/// A [`ParticleEmitter`] plays it on an entity, and
/// [`Particles::burst`] plays it once at a place. Its particles show the
/// clip of [`Clips`] its file names ([`EmitterDef::clip`]), such as an
/// atlas sprite's clip of its first frame, `sprites/glow`
/// ([`Clips::add_atlas`]). Under `dev`, a file that changes is read
/// again, and the pools of the emitter start anew from it.
#[derive(Clone, Debug, PartialEq)]
pub struct Emitter {
    def: EmitterDef,
}

impl Emitter {
    /// What the file says: its capacity, rate, bursts, curves, clip, blend
    /// mode and layer.
    pub fn def(&self) -> &EmitterDef {
        &self.def
    }
}

impl Asset for Emitter {
    type Decoded = EmitterDef;
    const EXTENSIONS: &'static [&'static str] = &["kbj"];

    fn decode(bytes: &[u8], ctx: &DecodeCtx<'_>) -> Result<EmitterDef, AssetError> {
        emitter::parse(bytes, ctx.limits()).map_err(AssetError::Decode)
    }

    fn finalize(def: EmitterDef, _ctx: &mut FinalizeCtx<'_>) -> Result<Self, AssetError> {
        Ok(Self { def })
    }
}

/// Plays an [`Emitter`] on its entity, for as long as the entity has this
/// component: trails, smoke, an engine's exhaust.
///
/// The system `nadir::particles`, first in the frame's `Animate` stage,
/// gives it a pool of particles of its own ([`Particles`]), and moves the
/// pool by how long the simulation ran since the last frame (the change in
/// `RenderFrame::time`), as animators move. While it emits, it makes the
/// pool's particles where its entity is drawn, `alpha` of the way between
/// the last two ticks, as `nadir::extract_sprites` draws a sprite there:
/// at [`ParticleEmitter::offset`] from the entity, turned with it, toward
/// the entity's rotation plus [`ParticleEmitter::angle`]. Between frames,
/// a new particle starts on the line between where the emitter was and
/// where it is, so a moving emitter leaves an even trail at any frame
/// rate.
///
/// - **Stopping.** With [`ParticleEmitter::emitting`] off, or no
///   [`Transform`], it makes no particles, and its emitting time stands
///   still, while its particles live on. While its entity's group is stopped
///   ([`Groups`]), its particles stand still too, and while the group is
///   hidden, they are not drawn.
/// - **Removed.** When the component goes, or its entity is despawned, or
///   it names another emitter, its particles live out their lives, and its
///   pool is then kept, empty, for the next of its emitter.
/// - **The cap.** An emitter whose pool does not fit under
///   [`MAX_PARTICLES`] waits, emitting nothing, and is counted in
///   [`Particles::waiting`], until there is room.
///
/// It is not reflected, so a prefab or a level cannot give it yet, and it
/// is never saved or hashed (ADR-0123).
///
/// ```
/// use nadir::prelude::*;
/// use nadir::{Emitter, ParticleEmitter};
///
/// fn thrusters(world: &mut World, exhaust: Handle<Emitter>) {
///     let mut emitter = ParticleEmitter::new(exhaust);
///     // From the ship's tail, which is 6 pixels behind it, backward.
///     emitter.offset = Vec2::new(-6.0, 0.0);
///     emitter.angle = std::f32::consts::PI;
///     world
///         .spawn()
///         .with(Transform::at(Vec2::new(100.0, 80.0)))
///         .with(emitter);
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ParticleEmitter {
    /// The emitter it plays.
    pub emitter: Handle<Emitter>,
    /// Where it emits from, in its entity's frame: turned by the entity's
    /// rotation. (0, 0) by default, the entity's position.
    pub offset: Vec2,
    /// The direction it emits toward, in radians clockwise, added to its
    /// entity's rotation: 0 by default, the way the entity faces.
    pub angle: f32,
    /// How its particles sort among the sprites of their layer:
    /// [`SortMode::YSort`] by default, by the y it last emitted at.
    pub sort: SortMode,
    /// Whether it makes particles: on by default.
    pub emitting: bool,
}

impl ParticleEmitter {
    /// Plays `emitter` at its entity's position, toward its rotation,
    /// y-sorted.
    pub fn new(emitter: Handle<Emitter>) -> Self {
        Self {
            emitter,
            offset: Vec2::ZERO,
            angle: 0.0,
            sort: SortMode::YSort,
            emitting: true,
        }
    }
}

impl Component for ParticleEmitter {}

/// The particles: a resource of every [`App`](crate::App), which keeps the
/// pools of the [`ParticleEmitter`]s and of the bursts, and counts what
/// they could not make.
///
/// - **Pools.** Each emitter on an entity, and each burst, plays in a pool
///   of its emitter's capacity ([`EmitterDef::capacity`]), which allocates
///   its arrays when it is made. A pool emptied of a burst, or of an
///   emitter that went, is kept for the next of its emitter, which then
///   allocates nothing.
/// - **The cap.** The capacities of the pools kept, empty ones too, add up
///   to [`MAX_PARTICLES`] at most ([`Particles::reserved`]): a pool is made
///   only if it fits, once the empty pools emptied longest ago are dropped
///   to make room (ADR-0123). A burst that does not fit is dropped, and the
///   particles of its emitter's bursts are counted as refused; an emitter
///   on an entity that does not fit waits. In a frame, the emitters on
///   entities take their pools first, in the order of their storage, then
///   the bursts asked for, in the order asked.
/// - **Refusals.** A full pool refuses new particles, and they are counted
///   too ([`Particles::refused`]), as F1's stats show them, under `dev`.
/// - **Groups.** A pool is of its entity's [`Group`], even once the entity
///   is gone, or of the one that [`Particles::burst_in`] names. It stands
///   still while the group is stopped, when it keeps its place under the
///   cap, and is not drawn while the group is hidden. Unloading the group
///   ([`unload_group`](crate::unload_group)) drops it. The pool of a
///   [`Particles::burst`] is of no group: it always plays.
/// - **Drawing.** `nadir::extract_particles`, in the frame's `Extract`
///   stage, draws each pool with the clip of [`Clips`] its emitter file
///   names, unless the box round its particles misses the camera's view
///   and those of the frame's world views, as `nadir::extract_sprites`
///   culls sprites; it counts those it leaves out
///   ([`Particles::culled`]). A clip that is not in `Clips`, or that
///   has a frame with no [`Placement`](crate::Placement), draws nothing,
///   with a warning once for the emitter.
///
/// Its counts are of the last frame, but for [`Particles::refused`], which
/// counts from the start.
pub struct Particles {
    pools: Vec<Pool>,
    /// The pool of each entity's emitter: an index into `pools`.
    by_entity: SparseSet<usize>,
    /// The bursts asked for since `nadir::particles` last ran.
    queued: Vec<Queued>,
    /// The clip each emitter's particles show, made from its clip in
    /// [`Clips`].
    clips: Vec<CachedClip>,
    /// `RenderFrame::time` when `nadir::particles` last ran.
    clock: Duration,
    /// The frames `nadir::particles` ran: when each idle pool went idle.
    frames: u64,
    /// The pools made: the stream of the next one's random numbers.
    streams: u64,
    reserved: u32,
    refused: u64,
    waiting: u32,
    culled: u32,
}

/// A pool of particles, the emitter it plays, and what it is for.
struct Pool {
    emitter: Handle<Emitter>,
    particles: ParticlePool,
    capacity: u32,
    owner: Owner,
    /// The group whose stopping and hiding it follows, if any.
    group: Option<Group>,
    sort: SortMode,
    /// The pool's refusals counted in [`Particles::refused`] so far.
    counted: u64,
}

/// What a pool is for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Owner {
    /// The emitter on an entity.
    Entity(Entity),
    /// A burst, at a place, with this much emitting time left.
    Burst { left: Duration, place: EmitterPlace },
    /// Nothing: its particles live out their lives.
    Fading,
    /// Nothing, and it is empty, since the frame of that number.
    Idle { since: u64 },
}

/// A burst asked for.
#[derive(Clone, Copy, Debug)]
struct Queued {
    emitter: Handle<Emitter>,
    place: EmitterPlace,
    group: Option<Group>,
}

/// An emitter's clip, made from the [`Clip`] of its name.
struct CachedClip {
    emitter: Handle<Emitter>,
    /// The clip it was made from, or `None` if `Clips` had no clip of the
    /// name then.
    from: Option<Handle<Clip>>,
    /// It, unless it could not be made: then a warning was logged.
    clip: Option<ParticleClip>,
    /// Whether `from` and `clip` are what `Clips` had: a hot reload of an
    /// atlas, under `dev`, which replaces clips under their handles, clears
    /// it.
    made: bool,
}

impl Particles {
    /// No pools.
    pub fn new() -> Self {
        Self {
            pools: Vec::new(),
            by_entity: SparseSet::default(),
            queued: Vec::new(),
            clips: Vec::new(),
            clock: Duration::ZERO,
            frames: 0,
            streams: 0,
            reserved: 0,
            refused: 0,
            waiting: 0,
            culled: 0,
        }
    }

    /// Plays `emitter` once at `position`, toward `direction`, in radians
    /// clockwise from +x: its bursts, and its rate's particles up to its
    /// last burst, which then live out their lives. Its particles are
    /// y-sorted by `position`'s y.
    ///
    /// The next run of `nadir::particles`, first in the frame's `Animate`
    /// stage, starts it: so a burst asked for in a tick, or in a frame
    /// system before it, shows in this frame, moved by its whole time
    /// step, as a new animator is; one asked for after it, in the next
    /// frame. A burst of an emitter that is not loaded then is dropped.
    /// One that does not fit under [`MAX_PARTICLES`] is dropped too, and
    /// its bursts' particles are counted in [`Particles::refused`].
    ///
    /// It is of no group: it plays, and is drawn, whichever are stopped or
    /// hidden ([`Groups`]).
    pub fn burst(&mut self, emitter: Handle<Emitter>, position: Vec2, direction: f32) {
        self.queue(None, emitter, position, direction);
    }

    /// Plays `emitter` once, as [`Particles::burst`] does, in `group`: an
    /// explosion in a battle, which goes with the battle. It stands still
    /// while the group is stopped, and is not drawn while the group is hidden.
    pub fn burst_in(
        &mut self,
        group: Group,
        emitter: Handle<Emitter>,
        position: Vec2,
        direction: f32,
    ) {
        self.queue(Some(group), emitter, position, direction);
    }

    fn queue(
        &mut self,
        group: Option<Group>,
        emitter: Handle<Emitter>,
        position: Vec2,
        direction: f32,
    ) {
        self.queued.push(Queued {
            emitter,
            place: EmitterPlace {
                position,
                direction,
            },
            group,
        });
    }

    /// The particles alive in every pool.
    pub fn alive(&self) -> u32 {
        let alive: usize = self.pools.iter().map(|pool| pool.particles.len()).sum();
        u32::try_from(alive).expect("the pools hold at most MAX_PARTICLES")
    }

    /// The capacities of the pools kept, empty ones too: at most
    /// [`MAX_PARTICLES`].
    pub fn reserved(&self) -> u32 {
        self.reserved
    }

    /// The particles refused since the app started: by full pools, and in
    /// bursts that did not fit under [`MAX_PARTICLES`].
    pub fn refused(&self) -> u64 {
        self.refused
    }

    /// The emitters on entities that waited in the last frame, emitting
    /// nothing, as their pools did not fit under [`MAX_PARTICLES`].
    pub fn waiting(&self) -> u32 {
        self.waiting
    }

    /// The particles that the last frame did not draw, as the boxes round
    /// their pools missed the camera's view.
    pub fn culled(&self) -> u32 {
        self.culled
    }

    /// Drops the pools of `emitter`, and its clip, which a hot reload of its
    /// file replaced: its emitters on entities get new pools from it in the
    /// next frame, and their particles, and those of its bursts, are gone.
    #[cfg(feature = "dev")]
    pub(crate) fn reloaded(&mut self, emitter: Handle<Emitter>) {
        self.remove_where(|pool| pool.emitter == emitter);
        self.clips.retain(|cached| cached.emitter != emitter);
    }

    /// Puts the pool of each emitter in the group that its entity is in now:
    /// the last frame put it in the one of then. That of an entity which is gone
    /// since stays in its last.
    pub(crate) fn regroup(&mut self, world: &World, groups: &EntityGroups<'_>) {
        for pool in &mut self.pools {
            if let Owner::Entity(entity) = pool.owner
                && world.is_alive(entity)
            {
                pool.group = Some(groups.group(entity));
            }
        }
    }

    /// Drops the pools of `group`, and the bursts asked for in it: the group
    /// is unloaded.
    pub(crate) fn unload(&mut self, group: Group) {
        self.remove_where(|pool| pool.group == Some(group));
        self.queued.retain(|burst| burst.group != Some(group));
    }

    /// Drops each pool that `goes`.
    fn remove_where(&mut self, goes: impl Fn(&Pool) -> bool) {
        let mut index = 0;
        while index < self.pools.len() {
            if goes(&self.pools[index]) {
                self.remove(index);
            } else {
                index += 1;
            }
        }
    }

    /// Makes every emitter's clip again from [`Clips`] when next drawn: a
    /// hot reload of an atlas replaced clips under their handles.
    #[cfg(feature = "dev")]
    pub(crate) fn forget_clips(&mut self) {
        for cached in &mut self.clips {
            cached.made = false;
        }
    }

    /// A pool for `emitter`, of `def`, for `owner`: an idle one of the
    /// emitter, or a new one if it fits under [`MAX_PARTICLES`] once the
    /// pools idle longest are dropped. Its index, or `None` if it does not
    /// fit.
    fn take(&mut self, emitter: Handle<Emitter>, def: &EmitterDef, owner: Owner) -> Option<usize> {
        let idle = |pool: &Pool| matches!(pool.owner, Owner::Idle { .. });
        if let Some(index) = self
            .pools
            .iter()
            .position(|pool| pool.emitter == emitter && idle(pool))
        {
            let pool = &mut self.pools[index];
            pool.particles.restart();
            pool.owner = owner;
            return Some(index);
        }
        let capacity = def.capacity.min(MAX_PARTICLES);
        while self.reserved + capacity > MAX_PARTICLES {
            let oldest = self
                .pools
                .iter()
                .enumerate()
                .filter_map(|(index, pool)| match pool.owner {
                    Owner::Idle { since } => Some((since, index)),
                    _ => None,
                })
                .min()?;
            self.remove(oldest.1);
        }
        let particles = ParticlePool::new(def, Pcg32::new(SEED, self.streams));
        self.streams += 1;
        self.reserved += capacity;
        self.pools.push(Pool {
            emitter,
            particles,
            capacity,
            owner,
            group: None,
            sort: SortMode::YSort,
            counted: 0,
        });
        Some(self.pools.len() - 1)
    }

    /// Drops the pool at `index`, and its reservation; the last pool takes
    /// its index.
    fn remove(&mut self, index: usize) {
        let pool = self.pools.swap_remove(index);
        self.reserved -= pool.capacity;
        if let Owner::Entity(entity) = pool.owner {
            self.by_entity.remove(entity);
        }
        if let Some(moved) = self.pools.get(index)
            && let Owner::Entity(entity) = moved.owner
        {
            self.by_entity.insert(entity, index);
        }
    }
}

impl Default for Particles {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Particles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Particles")
            .field("pools", &self.pools.len())
            .field("alive", &self.alive())
            .field("reserved", &self.reserved)
            .field("refused", &self.refused)
            .field("waiting", &self.waiting)
            .field("culled", &self.culled)
            .finish()
    }
}

/// When the last of `def`'s bursts fires, from its start: how long a burst
/// of it emits.
fn last_burst(def: &EmitterDef) -> Duration {
    let last = def.bursts.iter().map(|burst| burst.at_ms).max();
    Duration::from_millis(u64::from(last.unwrap_or(0)))
}

/// The particles a burst of `def` makes at once: what a burst that does not
/// fit refuses.
fn burst_particles(def: &EmitterDef) -> u64 {
    def.bursts.iter().map(|burst| u64::from(burst.count)).sum()
}

/// `nadir::particles`, first in the frame's `Animate` stage: moves every
/// pool by how long the simulation ran since the last frame (the change in
/// `RenderFrame::time`), emitting where each [`ParticleEmitter`] is drawn,
/// starts the bursts asked for, and counts the refusals ([`Particles`]). The
/// pools of the stopped groups stand still.
pub(crate) fn particles(world: &World, frame: &Frame) {
    let mut particles = world.resource_mut::<Particles>();
    let dt = {
        let now = world.resource::<RenderFrame>().time;
        let dt = now.saturating_sub(particles.clock);
        particles.clock = now;
        dt
    };
    particles.frames += 1;
    let server = world.resource::<AssetServer>();
    let groups = EntityGroups::new(world);
    let emitters = world.read::<ParticleEmitter>();

    // The pools of emitters that went, or that play another emitter now,
    // fade.
    let Particles {
        pools, by_entity, ..
    } = &mut *particles;
    for pool in pools.iter_mut() {
        if let Owner::Entity(entity) = pool.owner
            && emitters.get(entity).map(|it| it.emitter) != Some(pool.emitter)
        {
            pool.owner = Owner::Fading;
            by_entity.remove(entity);
        }
    }

    // The emitters on entities.
    let transforms = world.read::<Transform>();
    let previous = world.read::<PrevTransform>();
    let parents = world.read::<Parent>();
    let mut waiting = 0u32;
    for (entity, emitter) in emitters.iter() {
        let Some(def) = server.get(emitter.emitter).map(Emitter::def) else {
            continue;
        };
        let group = groups.group(entity);
        if !groups.groups().is_running(group) {
            if let Some(&index) = particles.by_entity.get(entity) {
                particles.pools[index].group = Some(group);
            }
            continue;
        }
        let index = match particles.by_entity.get(entity) {
            Some(&index) => index,
            None => match particles.take(emitter.emitter, def, Owner::Entity(entity)) {
                Some(index) => {
                    particles.by_entity.insert(entity, index);
                    index
                }
                None => {
                    waiting += 1;
                    continue;
                }
            },
        };
        let place = if emitter.emitting {
            drawn(&transforms, &previous, &parents, entity, frame.alpha).map(|at| EmitterPlace {
                position: at.position + emitter.offset.rotate(at.rotation),
                direction: at.rotation + emitter.angle,
            })
        } else {
            None
        };
        let pool = &mut particles.pools[index];
        pool.group = Some(group);
        pool.sort = emitter.sort;
        pool.particles.update(dt, place);
    }
    particles.waiting = waiting;

    // The bursts asked for. The queue is put back, to keep its buffer.
    let mut queued = mem::take(&mut particles.queued);
    for burst in queued.drain(..) {
        let Some(def) = server.get(burst.emitter).map(Emitter::def) else {
            continue;
        };
        let owner = Owner::Burst {
            left: last_burst(def),
            place: burst.place,
        };
        match particles.take(burst.emitter, def, owner) {
            Some(index) => {
                let pool = &mut particles.pools[index];
                pool.group = burst.group;
                pool.sort = SortMode::YSort;
            }
            None => particles.refused += burst_particles(def),
        }
    }
    particles.queued = queued;

    // The bursts and the fading pools; the refusals of every pool.
    let frames = particles.frames;
    let mut refused = 0;
    for pool in &mut particles.pools {
        let stopped = pool
            .group
            .is_some_and(|group| !groups.groups().is_running(group));
        match pool.owner {
            Owner::Entity(_) | Owner::Idle { .. } => {}
            _ if stopped => {}
            Owner::Burst { left, place } if left > dt => {
                pool.particles.update(dt, Some(place));
                pool.owner = Owner::Burst {
                    left: left - dt,
                    place,
                };
            }
            Owner::Burst { left, place } => {
                // Up to its last burst exactly, then without emitting.
                pool.particles.update(left, Some(place));
                pool.particles.update(dt - left, None);
                pool.owner = Owner::Fading;
            }
            Owner::Fading => pool.particles.update(dt, None),
        }
        if pool.owner == Owner::Fading && pool.particles.is_empty() {
            pool.owner = Owner::Idle { since: frames };
        }
        refused += pool.particles.refused() - pool.counted;
        pool.counted = pool.particles.refused();
    }
    particles.refused += refused;
}

/// `nadir::extract_particles`, in the frame's `Extract` stage: draws each
/// pool's particles into the [`RenderFrame`] with its emitter's clip,
/// unless the box round them misses the cull rect of the frame's camera
/// and of its world views, as `nadir::extract_sprites` culls sprites; it
/// counts those it leaves out ([`Particles::culled`]). Those of the hidden
/// groups are left out too, uncounted.
pub(crate) fn extract_particles(world: &World, _frame: &Frame) {
    let groups = world.resource::<Groups>();
    let server = world.resource::<AssetServer>();
    let clips = world.resource::<Clips>();
    let mut out = world.resource_mut::<RenderFrame>();
    let shown = out.culling(world.resource::<Culling>().virtual_size);
    let mut particles = world.resource_mut::<Particles>();
    let Particles {
        pools,
        clips: cached,
        culled,
        ..
    } = &mut *particles;
    let mut left_out = 0u32;
    for pool in pools.iter() {
        let hidden = pool.group.is_some_and(|group| !groups.is_shown(group));
        if hidden || pool.particles.is_empty() {
            continue;
        }
        let Some(def) = server.get(pool.emitter).map(Emitter::def) else {
            continue;
        };
        let Some(clip) = clip_of(cached, pool.emitter, def, &clips, &server) else {
            continue;
        };
        match pool.particles.bounds(clip) {
            Some(bounds) if shown.shows(pool.particles.layer(), bounds) => {
                out.particles.push(&pool.particles, clip, pool.sort);
            }
            Some(_) => {
                let len = u32::try_from(pool.particles.len()).expect("at most MAX_PARTICLES");
                left_out = left_out.saturating_add(len);
            }
            None => {}
        }
    }
    *culled = left_out;
}

/// The clip `emitter`'s particles show: the clip of [`Clips`] its file
/// names, made into a [`ParticleClip`] once, and again when `Clips` gives
/// another for the name. `None`, with a warning the first time, if `Clips`
/// has no clip of the name, or one with a frame of no placement.
fn clip_of<'c>(
    cached: &'c mut Vec<CachedClip>,
    emitter: Handle<Emitter>,
    def: &EmitterDef,
    clips: &Clips,
    server: &AssetServer,
) -> Option<&'c ParticleClip> {
    let found = clips.find(&def.clip);
    let index = match cached.iter().position(|it| it.emitter == emitter) {
        Some(index) => index,
        None => {
            cached.push(CachedClip {
                emitter,
                from: None,
                clip: None,
                made: false,
            });
            cached.len() - 1
        }
    };
    let entry = &mut cached[index];
    if !entry.made || entry.from != found {
        entry.made = true;
        entry.from = found;
        let clip = found.and_then(|handle| clips.get(handle));
        entry.clip = clip.and_then(particle_clip);
        if entry.clip.is_none() {
            let path = server.path(emitter).unwrap_or("an emitter");
            let why = if clip.is_some() {
                "which has a frame with no placement"
            } else {
                "which is not in `Clips`"
            };
            warn!(
                "the particle emitter `{path}` shows the clip `{}`, {why}: its particles are not \
                 drawn",
                def.clip
            );
        }
    }
    entry.clip.as_ref()
}

/// `clip` for particles: each frame's region, shown for its duration, at
/// the size and pivot of its placement. `None` if a frame has no
/// placement.
fn particle_clip(clip: &Clip) -> Option<ParticleClip> {
    let frames = clip
        .frames()
        .iter()
        .map(|frame| {
            let placement = frame.placement?;
            Some(ParticleFrame {
                texture: frame.texture,
                uv: frame.uv,
                size: placement.size,
                pivot: placement.pivot,
                duration: frame.duration,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    ParticleClip::new(frames, clip.playback() == Playback::Loop)
}

#[cfg(test)]
pub(crate) mod tests;
