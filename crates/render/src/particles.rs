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

//! Particles: the short-lived quads an emitter makes, kept in a pool of a
//! fixed size, moved each frame, and packed into sprite instances
//! (`docs/subsystems/render.md`, "Particles"; ADR-0104, ADR-0122).
//!
//! It knows nothing of entities. A [`ParticlePool`] runs one emitter, from
//! its [`EmitterDef`], a cooked emitter file; [`ParticlePool::update`]
//! moves its particles and makes new ones where an [`EmitterPlace`] says;
//! [`ParticlePool::pack`] writes them as sprite instances showing a
//! [`ParticleClip`], in [`ParticleRun`]s that share one sort key; a
//! frame's [`ParticleList`] holds them for the renderer, which draws each
//! run at its sort key among the sprites and tile layers.

use std::time::Duration;

use nadir_assets::Handle;
use nadir_codec::emitter::{Blend, Burst, EmitterDef, Key, Span};
use nadir_core::{Color, LinearColor, Pcg32, Rect, Vec2};

use crate::{SPRITE_INSTANCE_FLOATS, SortMode, SpriteBlend, Texture};

/// The most particles alive at once, in every pool together (ADR-0122):
/// no pool holds more. The engine's facade keeps the total to it.
pub const MAX_PARTICLES: u32 = nadir_codec::emitter::MAX_PARTICLES;

/// Nanoseconds in a second.
const NANOS: f64 = 1e9;

/// How near a whole number of particles a rate's count may fall short and
/// still make it: room for the rounding of `rate × time` in `f64`, a few
/// parts in 10¹⁶ of it, so that a rate of 0.7 a second makes its seventh
/// particle at 10 s, not a step later. A step a nanosecond short of its
/// time falls short by `rate × 10⁻⁹`: more than this for any rate above
/// 1 a second, so such a step makes nothing early.
const DUE_SLACK: f64 = 1e-9;

/// Where an emitter is as it emits, and which way it points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EmitterPlace {
    /// Where its particles start, in the world.
    pub position: Vec2,
    /// The angle they fly at, before the spread: radians, clockwise on
    /// screen from `+x`, so `π/2` is down (`+y`).
    pub direction: f32,
}

/// A frame a particle shows: where it is on its texture, how large it is,
/// and for how long it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleFrame {
    /// The texture, usually an atlas page.
    pub texture: Handle<Texture>,
    /// The region of the texture, normalized, as [`SpriteDraw::uv`](crate::SpriteDraw::uv).
    pub uv: Rect,
    /// Its size in world units, at a scale of 1.
    pub size: Vec2,
    /// The point of the frame at the particle's position, normalized: (0.5,
    /// 0.5) is its middle.
    pub pivot: Vec2,
    /// How long it shows before the next frame.
    pub duration: Duration,
}

/// The frames an emitter's particles show, played from each particle's
/// birth: once, holding the last frame, or over and over.
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleClip {
    frames: Vec<ParticleFrame>,
    /// When each frame ends, in seconds from the first frame's start.
    ends: Vec<f32>,
    looping: bool,
    /// The frames' textures, each once, in the order of the frames.
    textures: Vec<Handle<Texture>>,
    /// The farthest a corner of a frame is from its pivot, at a scale of 1.
    reach: f32,
}

impl ParticleClip {
    /// A clip of `frames`, played once or `looping`. `None` if there are no
    /// frames.
    pub fn new(frames: Vec<ParticleFrame>, looping: bool) -> Option<Self> {
        if frames.is_empty() {
            return None;
        }
        let mut end = Duration::ZERO;
        let ends = frames
            .iter()
            .map(|frame| {
                end = end.saturating_add(frame.duration);
                end.as_secs_f32()
            })
            .collect();
        let mut textures: Vec<Handle<Texture>> = Vec::new();
        for frame in &frames {
            if !textures.contains(&frame.texture) {
                textures.push(frame.texture);
            }
        }
        let reach = frames.iter().map(reach).fold(0.0, f32::max);
        Some(Self {
            frames,
            ends,
            looping,
            textures,
            reach,
        })
    }

    /// A clip of one frame, which shows for good.
    pub fn still(texture: Handle<Texture>, uv: Rect, size: Vec2, pivot: Vec2) -> Self {
        let frame = ParticleFrame {
            texture,
            uv,
            size,
            pivot,
            duration: Duration::ZERO,
        };
        Self {
            frames: vec![frame],
            ends: vec![0.0],
            looping: false,
            textures: vec![texture],
            reach: reach(&frame),
        }
    }

    /// Its frames, in the order they play.
    pub fn frames(&self) -> &[ParticleFrame] {
        &self.frames
    }

    /// Whether it plays over and over.
    pub fn is_looping(&self) -> bool {
        self.looping
    }

    /// The frame a particle `age` seconds old shows: the first frame whose
    /// end is after it, wrapped round the clip's length if it loops, and
    /// the last frame once a clip that plays once has ended.
    fn frame_at(&self, age: f32) -> &ParticleFrame {
        let total = self.ends.last().copied().unwrap_or(0.0);
        let time = if self.looping && total > 0.0 {
            age.rem_euclid(total)
        } else {
            age
        };
        let index = self.ends.partition_point(|&end| end <= time);
        // Past the end of a clip that plays once: its last frame. A clip
        // has a frame at least, so the last index is one.
        let index = index.min(self.frames.len() - 1);
        &self.frames[index]
    }
}

/// The farthest a corner of `frame` is from its pivot, at a scale of 1:
/// how far its quad reaches from the particle's position, however it is
/// turned.
fn reach(frame: &ParticleFrame) -> f32 {
    [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE]
        .map(|corner| ((corner - frame.pivot) * frame.size).length())
        .into_iter()
        .fold(0.0, f32::max)
}

/// A run of a pool's particles packed together, which share a texture:
/// one batch, drawn at its emitter's one sort key, its `layer` and `sort`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleRun {
    /// The texture of its particles' frames.
    pub texture: Handle<Texture>,
    /// Its emitter's layer.
    pub layer: u8,
    /// Its emitter's depth in its layer.
    pub sort: SortMode,
    /// The y it is ordered by when `sort` is [`SortMode::YSort`], as a
    /// sprite is by its pivot's: where its emitter was at the pool's last
    /// update that emitted ([`ParticlePool::update`]).
    pub y: f32,
    /// Its emitter's blend mode.
    pub blend: SpriteBlend,
    /// Its first instance, counted in instances, not floats.
    pub start: u32,
    /// Its instances.
    pub count: u32,
}

/// A curve of up to eight keys over a particle's life: linear between its
/// keys, and level before the first and after the last.
#[derive(Clone, Debug, PartialEq)]
struct Curve<T> {
    /// (time of life, value), times rising; one at least.
    keys: Vec<(f32, T)>,
}

/// A value a curve mixes between its keys.
trait Mix: Copy {
    /// `a` at 0, `b` at 1, and a straight line between.
    fn mix(a: Self, b: Self, t: f32) -> Self;
}

impl Mix for f32 {
    fn mix(a: Self, b: Self, t: f32) -> Self {
        // Exactly `a` at 0 and `b` at 1, which `a + (b - a) × t` is not.
        a * (1.0 - t) + b * t
    }
}

impl Mix for LinearColor {
    fn mix(a: Self, b: Self, t: f32) -> Self {
        LinearColor::new(
            f32::mix(a.r, b.r, t),
            f32::mix(a.g, b.g, t),
            f32::mix(a.b, b.b, t),
            f32::mix(a.a, b.a, t),
        )
    }
}

impl<T: Mix> Curve<T> {
    /// The curve of `keys`, each value made by `value`; `fallback` alone
    /// if there are none, which the emitter file's reader refuses.
    fn new<K: Copy>(keys: &[Key<K>], value: impl Fn(K) -> T, fallback: T) -> Self {
        let mut keys: Vec<(f32, T)> = keys
            .iter()
            .map(|key| (key.time, value(key.value)))
            .collect();
        if keys.is_empty() {
            keys.push((0.0, fallback));
        }
        Self { keys }
    }

    /// Its value at the time of life `t`: a key's own value at its time.
    fn at(&self, t: f32) -> T {
        let mut before = self.keys[0];
        if t <= before.0 {
            return before.1;
        }
        for &key in &self.keys[1..] {
            if t == key.0 {
                return key.1;
            }
            if t < key.0 {
                return T::mix(before.1, key.1, (t - before.0) / (key.0 - before.0));
            }
            before = key;
        }
        before.1
    }
}

/// One emitter's particles: a pool of a fixed size, kept as arrays, one
/// for each thing a particle has.
///
/// It allocates its arrays when it is made, the size of its emitter's
/// `capacity`, and never again: a full pool refuses new particles, and
/// counts them in [`ParticlePool::refused`]. Its random numbers come from
/// the [`Pcg32`] it is given, its own stream, so that its particles take
/// none of the game's.
///
/// While it emits, it makes particles at its emitter's rate, `floor(rate ×
/// t)` of them in `t` seconds of emitting, however its updates divide the
/// time; and each of its bursts once, as `t` reaches it. Each new particle
/// is placed where it would be at the end of the update it is made in: it
/// starts on the line between where the emitter was at the last update
/// and where it is now, at its time of birth, and has moved for its age
/// since. A moving emitter leaves an even trail.
#[derive(Clone, Debug)]
pub struct ParticlePool {
    capacity: usize,
    rate: f64,
    bursts: Vec<Burst>,
    lifetime: Span,
    speed: Span,
    spread: Span,
    drag: f32,
    acceleration: Vec2,
    scale: Curve<f32>,
    color: Curve<LinearColor>,
    blend: SpriteBlend,
    layer: u8,

    rng: Pcg32,
    /// Nanoseconds it has emitted for.
    clock: u64,
    /// The particles its rate has made, those refused among them.
    made: u64,
    /// Its first burst not made yet.
    next_burst: usize,
    /// Where it was at its last update that emitted.
    last: Option<Vec2>,
    /// The y of the place it last emitted at, which a y-sorted run of it
    /// is ordered by; 0 before it has emitted.
    anchor: f32,
    refused: u64,

    positions: Vec<Vec2>,
    velocities: Vec<Vec2>,
    ages: Vec<f32>,
    lifetimes: Vec<f32>,
    rotations: Vec<f32>,
    scales: Vec<f32>,
    colors: Vec<LinearColor>,
}

impl ParticlePool {
    /// An empty pool for `def`'s emitter, which has not emitted yet, its
    /// random numbers from `rng`.
    pub fn new(def: &EmitterDef, rng: Pcg32) -> Self {
        let capacity = def.capacity.min(MAX_PARTICLES) as usize;
        Self {
            capacity,
            rate: def.rate,
            bursts: def.bursts.clone(),
            lifetime: def.lifetime,
            speed: def.speed,
            spread: def.spread,
            drag: def.drag,
            acceleration: def.acceleration,
            scale: Curve::new(&def.scale, |scale| scale, 1.0),
            color: Curve::new(&def.color, Color::to_linear, LinearColor::WHITE),
            blend: match def.blend {
                Blend::Alpha => SpriteBlend::Alpha,
                Blend::Additive => SpriteBlend::Additive,
                Blend::Multiply => SpriteBlend::Multiply,
            },
            layer: def.layer,
            rng,
            clock: 0,
            made: 0,
            next_burst: 0,
            last: None,
            anchor: 0.0,
            refused: 0,
            positions: Vec::with_capacity(capacity),
            velocities: Vec::with_capacity(capacity),
            ages: Vec::with_capacity(capacity),
            lifetimes: Vec::with_capacity(capacity),
            rotations: Vec::with_capacity(capacity),
            scales: Vec::with_capacity(capacity),
            colors: Vec::with_capacity(capacity),
        }
    }

    /// The particles alive.
    pub fn len(&self) -> usize {
        self.ages.len()
    }

    /// Whether no particle is alive.
    pub fn is_empty(&self) -> bool {
        self.ages.is_empty()
    }

    /// The most particles it holds at once: its emitter's capacity.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// The particles it refused, since it was made, because it was full.
    pub fn refused(&self) -> u64 {
        self.refused
    }

    /// The layer its particles are drawn in.
    pub fn layer(&self) -> u8 {
        self.layer
    }

    /// How its particles meet what is under them.
    pub fn blend(&self) -> SpriteBlend {
        self.blend
    }

    /// Starts its emitting again, as a pool just made would: its emitting
    /// time goes back to 0, so its bursts fire again and its rate counts
    /// from 0, and its next update that emits starts where it is given,
    /// with no trail from where it was. The particles alive stay, and so
    /// does its count of those refused. It allocates nothing, so an empty
    /// pool can play its effect again.
    pub fn restart(&mut self) {
        self.clock = 0;
        self.made = 0;
        self.next_burst = 0;
        self.last = None;
    }

    /// The box, in the world, that holds every particle's quad as `clip`
    /// shows it, however it is turned: each particle's position, grown on
    /// every side by the farthest a corner of the clip's frames is from
    /// its pivot, times the particle's scale. `None` with no particle
    /// alive.
    ///
    /// A pool whose box does not overlap the camera's
    /// [`cull_rect`](crate::Camera2D::cull_rect) draws no pixel, so it need
    /// not be packed: a box that only touches the rect is outside it.
    pub fn bounds(&self, clip: &ParticleClip) -> Option<Rect> {
        let mut particles = self.positions.iter().zip(&self.scales);
        let (&first, &scale) = particles.next()?;
        let grow = |scale: f32| Vec2::splat(clip.reach * scale);
        let (mut min, mut max) = (first - grow(scale), first + grow(scale));
        for (&position, &scale) in particles {
            min = min.min(position - grow(scale));
            max = max.max(position + grow(scale));
        }
        Some(Rect::new(min, max))
    }

    /// Moves time on by `dt`: ages its particles, removes those whose life
    /// is over, and moves the rest. Then, if `place` is given, it emits
    /// there for `dt`: the particles its rate is due, and its bursts whose
    /// time has come. With `None`, it emits nothing and its emitting time
    /// stands still, so it takes up again where it stopped.
    ///
    /// Its particles keep their order, oldest first; within an update, its
    /// bursts' new particles come before its rate's.
    pub fn update(&mut self, dt: Duration, place: Option<EmitterPlace>) {
        let step = dt.as_secs_f32();
        self.age(step);
        match place {
            Some(place) => {
                self.anchor = place.position.y;
                self.emit(dt, place);
            }
            None => self.last = None,
        }
    }

    /// Ages every particle by `step` seconds, drops those whose life is
    /// over, and moves the rest, keeping their order.
    fn age(&mut self, step: f32) {
        let keep = (-self.drag * step).exp();
        let gain = self.acceleration * step;
        let mut kept = 0;
        for index in 0..self.ages.len() {
            let age = self.ages[index] + step;
            let lifetime = self.lifetimes[index];
            if age >= lifetime {
                continue;
            }
            let velocity = (self.velocities[index] + gain) * keep;
            self.positions[kept] = self.positions[index] + velocity * step;
            self.velocities[kept] = velocity;
            self.ages[kept] = age;
            self.lifetimes[kept] = lifetime;
            self.rotations[kept] = self.rotations[index];
            let t = age / lifetime;
            self.scales[kept] = self.scale.at(t);
            self.colors[kept] = self.color.at(t);
            kept += 1;
        }
        self.positions.truncate(kept);
        self.velocities.truncate(kept);
        self.ages.truncate(kept);
        self.lifetimes.truncate(kept);
        self.rotations.truncate(kept);
        self.scales.truncate(kept);
        self.colors.truncate(kept);
    }

    /// Makes the particles due in the `dt` of emitting that ends at `place`.
    fn emit(&mut self, dt: Duration, place: EmitterPlace) {
        let start = self.clock;
        let end = start.saturating_add(u64::try_from(dt.as_nanos()).unwrap_or(u64::MAX));
        self.clock = end;
        let from = self.last.unwrap_or(place.position);
        self.last = Some(place.position);
        let (start_s, end_s) = (start as f64 / NANOS, end as f64 / NANOS);
        let length = end_s - start_s;
        // Where the emitter was at `birth`, seconds into its emitting.
        let origin = |birth: f64| {
            if length > 0.0 {
                let along = ((birth - start_s) / length).clamp(0.0, 1.0);
                from.lerp(place.position, along as f32)
            } else {
                place.position
            }
        };

        while let Some(&burst) = self.bursts.get(self.next_burst) {
            let at = u64::from(burst.at_ms) * 1_000_000;
            if at > end {
                break;
            }
            self.next_burst += 1;
            let birth = at as f64 / NANOS;
            let origin = origin(birth);
            let age = (end_s - birth) as f32;
            for made in 0..burst.count {
                if self.ages.len() == self.capacity {
                    self.refused += u64::from(burst.count - made);
                    break;
                }
                self.spawn(origin, place.direction, age);
            }
        }

        if self.rate <= 0.0 {
            return;
        }
        // The rate has made `floor(rate × t)` particles by `t`: the `k`th is
        // born at `k / rate`. `as` saturates, at worst at `u64::MAX`.
        let due = (end_s * self.rate + DUE_SLACK).floor() as u64;
        if due <= self.made {
            return;
        }
        // Those born the longest life or more before the end are gone by
        // it, unseen: they are skipped, not refused. The `k`th is alive
        // only if `k > (end - longest) × rate`.
        let gone = ((end_s - f64::from(self.lifetime.max)) * self.rate).floor();
        let first = self
            .made
            .saturating_add(1)
            .max((gone.max(0.0) as u64).saturating_add(1));
        self.made = due;
        if first > due {
            return;
        }
        // With too little room, the newest are kept, as they would outlive
        // the others; so an update makes at most a pool's worth.
        let count = due - first + 1;
        let room = (self.capacity - self.ages.len()) as u64;
        let take = count.min(room);
        self.refused = self.refused.saturating_add(count - take);
        for k in due - take + 1..=due {
            let birth = k as f64 / self.rate;
            let age = (end_s - birth).max(0.0) as f32;
            self.spawn(origin(birth), place.direction, age);
        }
    }

    /// Makes a particle at `origin`, flying off near `direction`, and moves
    /// it on by its `age`. One whose life is over by then is not kept.
    fn spawn(&mut self, origin: Vec2, direction: f32, age: f32) {
        let lifetime = self.rng.range(self.lifetime.min..self.lifetime.max);
        let angle = direction + self.rng.range(self.spread.min..self.spread.max);
        let speed = self.rng.range(self.speed.min..self.speed.max);
        if age >= lifetime {
            return;
        }
        let (sin, cos) = angle.sin_cos();
        let velocity =
            (Vec2::new(cos, sin) * speed + self.acceleration * age) * (-self.drag * age).exp();
        let t = age / lifetime;
        self.positions.push(origin + velocity * age);
        self.velocities.push(velocity);
        self.ages.push(age);
        self.lifetimes.push(lifetime);
        self.rotations.push(angle);
        self.scales.push(self.scale.at(t));
        self.colors.push(self.color.at(t));
    }

    /// Packs its particles into `instances` as sprite instances
    /// ([`SPRITE_INSTANCE_FLOATS`] floats each, as the sprites' are), each
    /// showing the frame of `clip` for its age, and adds a run to `runs`
    /// for each texture of the clip that a particle shows: one run, for a
    /// clip on one atlas page. Each run has the pool's layer and blend
    /// mode, and the depth `sort`; a y-sorted one is ordered by the y of
    /// the place the pool last emitted at ([`ParticleRun::y`]).
    ///
    /// A particle's pivot, its frame's pivot, is at its position; its size
    /// is its frame's times its scale; its color is linear; and it is
    /// turned by the angle it flew off at, so that a frame drawn pointing
    /// right (`+x`) points the way it first flew. Within a run, the
    /// particles keep the pool's order, oldest first.
    pub fn pack(
        &self,
        clip: &ParticleClip,
        sort: SortMode,
        instances: &mut Vec<f32>,
        runs: &mut Vec<ParticleRun>,
    ) {
        let one_texture = clip.textures.len() == 1;
        for &texture in &clip.textures {
            let start = instances.len() / SPRITE_INSTANCE_FLOATS;
            for index in 0..self.ages.len() {
                let frame = clip.frame_at(self.ages[index]);
                if !one_texture && frame.texture != texture {
                    continue;
                }
                let position = self.positions[index];
                let size = frame.size * self.scales[index];
                let color = self.colors[index];
                instances.extend_from_slice(&[
                    position.x,
                    position.y,
                    size.x,
                    size.y,
                    frame.pivot.x,
                    frame.pivot.y,
                    frame.uv.min.x,
                    frame.uv.min.y,
                    frame.uv.max.x,
                    frame.uv.max.y,
                    color.r,
                    color.g,
                    color.b,
                    color.a,
                    self.rotations[index],
                ]);
            }
            let count = instances.len() / SPRITE_INSTANCE_FLOATS - start;
            if count > 0 {
                runs.push(ParticleRun {
                    texture,
                    layer: self.layer,
                    sort,
                    y: self.anchor,
                    blend: self.blend,
                    start: u32::try_from(start).unwrap_or(u32::MAX),
                    count: u32::try_from(count).unwrap_or(u32::MAX),
                });
            }
        }
    }
}

/// The particles of a frame, as [`RenderFrame::particles`](crate::RenderFrame::particles)
/// holds them: the pools' particles packed as sprite instances, and their
/// runs, each drawn at its sort key among the frame's sprites, texts and
/// tile layers. Keep it in a frame and clear it each frame, so that a
/// frame that packs as many particles as the last allocates nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleList {
    instances: Vec<f32>,
    runs: Vec<ParticleRun>,
}

impl ParticleList {
    /// An empty list.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the particles of `pool`, each showing the frame of `clip` for
    /// its age, at the depth `sort` of the pool's layer:
    /// [`ParticlePool::pack`] into the list.
    pub fn push(&mut self, pool: &ParticlePool, clip: &ParticleClip, sort: SortMode) {
        pool.pack(clip, sort, &mut self.instances, &mut self.runs);
    }

    /// The particles' instances, in the order they were added:
    /// [`SPRITE_INSTANCE_FLOATS`] floats each.
    pub fn instances(&self) -> &[f32] {
        &self.instances
    }

    /// The runs, in the order they were added. Each run's `start` counts
    /// instances from the start of [`ParticleList::instances`].
    pub fn runs(&self) -> &[ParticleRun] {
        &self.runs
    }

    /// How many particles there are.
    pub fn len(&self) -> usize {
        self.instances.len() / SPRITE_INSTANCE_FLOATS
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    /// Empties the list, keeping its capacity.
    pub fn clear(&mut self) {
        self.instances.clear();
        self.runs.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;
    use std::num::NonZeroU32;

    use nadir_codec::Limits;
    use nadir_codec::json::{self, Value};
    use nadir_core::GenIndex;

    use super::*;

    /// An emitter of `members` over these: a capacity of 20,000, lives of
    /// 100 s, still particles, a scale of 1, white, in layer 3.
    fn def(members: &[(&str, &str)]) -> EmitterDef {
        let base = r##"{ "capacity": 20000, "lifetime": [100, 100], "speed": [0, 0],
            "scale": [[0, 1]], "color": [[0, "#ffffff"]], "clip": "c", "layer": 3 }"##;
        let Ok(Value::Object(mut fields)) = json::parse(base, Limits::default()) else {
            panic!("an object");
        };
        for &(name, member) in members {
            fields.retain(|(key, _)| key != name);
            let member = json::parse(member, Limits::default()).expect("the test's JSON");
            fields.push((name.to_string(), member));
        }
        nadir_codec::emitter::read(&Value::Object(fields)).expect("an emitter")
    }

    fn pool_of(members: &[(&str, &str)]) -> ParticlePool {
        ParticlePool::new(&def(members), Pcg32::new(7, 1))
    }

    fn at(x: f32, y: f32) -> Option<EmitterPlace> {
        Some(EmitterPlace {
            position: Vec2::new(x, y),
            direction: 0.0,
        })
    }

    fn texture(index: u32) -> Handle<Texture> {
        Handle::new(GenIndex::new(index, NonZeroU32::MIN))
    }

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn an_emitter_makes_exactly_its_rate_at_a_fixed_step() {
        // (rate, as p / q, the step in nanoseconds, steps): after `i`
        // steps, `floor(i × step × p / (q × 10⁹))` particles, computed
        // exactly. A 60 Hz step of 16,666,667 ns is a little over 1/60 s,
        // and a 144 Hz one of 6,944,444 ns a little under 1/144 s, so the
        // second makes its 144th particle a step after 1 s.
        let cases: [(&str, u64, u64, u64, u64); 5] = [
            ("30", 30, 1, 16_666_667, 600),
            ("7.5", 15, 2, 20_000_000, 500),
            ("0.7", 7, 10, 1_000_000, 20_000),
            ("1000", 1000, 1, 16_666_667, 120),
            ("144", 144, 1, 6_944_444, 288),
        ];
        for (rate, p, q, step, steps) in cases {
            let mut pool = pool_of(&[("rate", rate)]);
            for i in 1..=steps {
                pool.update(Duration::from_nanos(step), at(0.0, 0.0));
                let due = u128::from(i * step * p) / u128::from(q * 1_000_000_000);
                assert_eq!(pool.len() as u128, due, "rate {rate}, step {i}");
            }
            assert_eq!(pool.refused(), 0);
        }
    }

    #[test]
    fn the_count_holds_however_updates_divide_the_time() {
        // Steps of 1, 33 and 7 ms, over and over: 41 ms each round.
        let mut pool = pool_of(&[("rate", "30")]);
        let mut elapsed = 0;
        for round in 0..300 {
            for step in [1, 33, 7] {
                pool.update(ms(step), at(0.0, 0.0));
                elapsed += step;
                assert_eq!(pool.len() as u64, elapsed * 30 / 1000, "round {round}");
            }
        }
    }

    #[test]
    fn a_stopped_emitter_takes_up_where_it_stopped() {
        let mut pool = pool_of(&[("rate", "10")]);
        pool.update(ms(250), at(0.0, 0.0));
        assert_eq!(pool.len(), 2);
        // Ten seconds stopped make nothing, and owe nothing.
        for _ in 0..40 {
            pool.update(ms(250), None);
        }
        assert_eq!(pool.len(), 2);
        pool.update(ms(250), at(0.0, 0.0));
        assert_eq!(pool.len(), 5, "floor(10 × 0.5 s of emitting)");
    }

    #[test]
    fn bursts_fire_once_as_their_time_comes() {
        let mut pool = pool_of(&[(
            "bursts",
            r#"[{ "at": 0, "count": 3 }, { "at": 0.5, "count": 2 }]"#,
        )]);
        // The first at the start, even of an update of no time.
        pool.update(Duration::ZERO, at(0.0, 0.0));
        assert_eq!(pool.len(), 3);
        let step = Duration::from_nanos(16_666_667);
        for i in 1..=29 {
            pool.update(step, at(0.0, 0.0));
            assert_eq!(pool.len(), 3, "step {i}: {} ms", i * 16_666_667 / 1_000_000);
        }
        // The 30th step ends at 500,000,010 ns, past 0.5 s.
        pool.update(step, at(0.0, 0.0));
        assert_eq!(pool.len(), 5);
        for _ in 0..600 {
            pool.update(step, at(0.0, 0.0));
        }
        assert_eq!(pool.len(), 5, "each burst once");
        // A burst's particles are as old as the time since it.
        let mut pool = pool_of_one_burst_at("0.25");
        pool.update(ms(1000), at(0.0, 0.0));
        assert_eq!(pool.ages, [0.75]);
    }

    fn pool_of_one_burst_at(seconds: &str) -> ParticlePool {
        pool_of(&[("bursts", &format!(r#"[{{ "at": {seconds}, "count": 1 }}]"#))])
    }

    #[test]
    fn a_full_pool_refuses_new_particles_and_counts_them() {
        let mut pool = pool_of(&[
            ("capacity", "4"),
            (
                "bursts",
                r#"[{ "at": 0, "count": 3 }, { "at": 0, "count": 3 }]"#,
            ),
        ]);
        pool.update(ms(10), at(0.0, 0.0));
        assert_eq!((pool.len(), pool.capacity(), pool.refused()), (4, 4, 2));

        let mut pool = pool_of(&[("capacity", "10"), ("rate", "100")]);
        for _ in 0..100 {
            pool.update(ms(10), at(0.0, 0.0));
        }
        assert_eq!((pool.len(), pool.refused()), (10, 90));

        // With too little room in one update, the newest are kept: the
        // 8th, 9th and 10th of a second's ten.
        let mut pool = pool_of(&[("capacity", "3"), ("rate", "10")]);
        pool.update(ms(1000), at(0.0, 0.0));
        assert_eq!(
            (pool.ages.as_slice(), pool.refused()),
            ([0.2, 0.1, 0.0].as_slice(), 7)
        );
    }

    #[test]
    fn particles_die_at_the_end_of_their_lives() {
        let mut pool = pool_of(&[
            ("lifetime", "[0.5, 0.5]"),
            ("bursts", r#"[{ "at": 0, "count": 5 }]"#),
        ]);
        for _ in 0..3 {
            pool.update(ms(125), at(0.0, 0.0));
        }
        assert_eq!((pool.len(), pool.ages[0]), (5, 0.375));
        pool.update(ms(125), at(0.0, 0.0));
        assert!(pool.is_empty(), "gone at 0.5 s");
        // A burst whose particles' lives are over by the end of the update
        // it fires in leaves none, and refuses none.
        for length in [500, 600] {
            let mut pool = pool_of(&[
                ("lifetime", "[0.5, 0.5]"),
                ("bursts", r#"[{ "at": 0, "count": 5 }]"#),
            ]);
            pool.update(ms(length), at(0.0, 0.0));
            assert_eq!((pool.len(), pool.refused()), (0, 0), "{length} ms");
        }
        // A rate's particles live their lives too: at 10 a second for 0.5
        // s each, five at most.
        let mut pool = pool_of(&[("lifetime", "[0.5, 0.5]"), ("rate", "10")]);
        for _ in 0..100 {
            pool.update(ms(100), at(0.0, 0.0));
            assert!(pool.len() <= 5, "{}", pool.len());
        }
        assert_eq!((pool.len(), pool.refused()), (5, 0));
        // An update longer than a life makes only those alive at its end,
        // and refuses none.
        let mut pool = pool_of(&[
            ("capacity", "5"),
            ("lifetime", "[0.5, 0.5]"),
            ("rate", "10"),
        ]);
        pool.update(ms(100_000), at(0.0, 0.0));
        assert_eq!((pool.len(), pool.refused()), (5, 0));
        assert!(pool.ages.iter().all(|&age| age < 0.5), "{:?}", pool.ages);
    }

    #[test]
    fn particles_fly_and_turn_as_their_emitter_says() {
        let mut pool = pool_of(&[
            ("speed", "[10, 10]"),
            ("acceleration", "[0, 8]"),
            ("bursts", r#"[{ "at": 0, "count": 1 }]"#),
        ]);
        // Born at the start of a quarter second, it has flown for it.
        pool.update(ms(250), at(100.0, 50.0));
        assert_eq!(pool.velocities, [Vec2::new(10.0, 2.0)]);
        assert_eq!(pool.positions, [Vec2::new(102.5, 50.5)]);
        pool.update(ms(250), None);
        assert_eq!(pool.velocities, [Vec2::new(10.0, 4.0)]);
        assert_eq!(pool.positions, [Vec2::new(105.0, 51.5)]);
        assert_eq!(pool.rotations, [0.0]);

        // Pointing down, π/2 clockwise from `+x`, it flies down and is
        // turned that way.
        let mut pool = pool_of(&[
            ("speed", "[10, 10]"),
            ("bursts", r#"[{ "at": 0, "count": 1 }]"#),
        ]);
        let down = EmitterPlace {
            position: Vec2::ZERO,
            direction: FRAC_PI_2,
        };
        pool.update(ms(1000), Some(down));
        let velocity = pool.velocities[0];
        assert!(
            velocity.x.abs() < 1e-5 && velocity.y == 10.0,
            "{velocity:?}"
        );
        assert_eq!(pool.rotations, [FRAC_PI_2]);

        // Drag of ln 2 halves a speed each second.
        let mut pool = pool_of(&[
            ("speed", "[16, 16]"),
            ("drag", "0.6931472"),
            ("bursts", r#"[{ "at": 0, "count": 1 }]"#),
        ]);
        pool.update(Duration::ZERO, at(0.0, 0.0));
        for _ in 0..60 {
            pool.update(Duration::from_nanos(16_666_667), None);
        }
        let speed = pool.velocities[0].x;
        assert!((speed - 8.0).abs() < 1e-3, "{speed}");
    }

    #[test]
    fn the_spread_lifetime_and_speed_are_drawn_from_their_ranges() {
        let mut pool = pool_of(&[
            ("lifetime", "[1, 2]"),
            ("speed", "[10, 20]"),
            ("spread", "[-0.5, 0.25]"),
            ("bursts", r#"[{ "at": 0, "count": 2000 }]"#),
        ]);
        pool.update(Duration::ZERO, at(0.0, 0.0));
        assert_eq!(pool.len(), 2000);
        for index in 0..pool.len() {
            let (lifetime, angle) = (pool.lifetimes[index], pool.rotations[index]);
            let speed = pool.velocities[index].length();
            assert!((1.0..2.0).contains(&lifetime), "{lifetime}");
            assert!((-0.5..0.25).contains(&angle), "{angle}");
            assert!((10.0 - 1e-3..20.0 + 1e-3).contains(&speed), "{speed}");
        }
        // Spread over the ranges, not stuck at one end.
        let spread = |values: &[f32], low: f32, high: f32| {
            values.iter().any(|&value| value < low) && values.iter().any(|&value| value > high)
        };
        assert!(spread(&pool.lifetimes, 1.1, 1.9));
        assert!(spread(&pool.rotations, -0.4, 0.15));
    }

    #[test]
    fn a_moving_emitter_leaves_an_even_trail() {
        let mut pool = pool_of(&[("rate", "4")]);
        pool.update(Duration::ZERO, at(0.0, 0.0));
        pool.update(ms(1000), at(40.0, 0.0));
        let xs: Vec<f32> = pool.positions.iter().map(|position| position.x).collect();
        assert_eq!(xs, [10.0, 20.0, 30.0, 40.0]);
        assert_eq!(pool.ages, [0.75, 0.5, 0.25, 0.0]);
        // Stopped, it starts again where it is, not along a line from where
        // it stopped.
        pool.update(ms(1000), None);
        pool.update(ms(500), at(100.0, 0.0));
        let xs: Vec<f32> = pool.positions[4..]
            .iter()
            .map(|position| position.x)
            .collect();
        assert_eq!(xs, [100.0, 100.0]);
    }

    #[test]
    fn curves_evaluate_exactly_at_their_keys() {
        let curves = def(&[
            ("rate", "1"),
            ("scale", "[[0.2, 1], [0.25, 3.7], [0.8, 0.1]]"),
            (
                "color",
                r##"[[0, "#ffd040"], [0.5, "#ff8020c0"], [1, "#ff400000"]]"##,
            ),
        ]);
        let curve = Curve::new(&curves.scale, |value| value, 1.0);
        for key in &curves.scale {
            assert_eq!(curve.at(key.time), key.value, "{}", key.time);
        }
        assert_eq!([0.2, 0.25, 0.8].map(|time| curve.at(time)), [1.0, 3.7, 0.1]);
        // Level before the first key and after the last.
        assert_eq!((curve.at(0.0), curve.at(1.0)), (1.0, 0.1));
        // Straight between them.
        let halfway = curve.at(0.525);
        assert!((halfway - 1.9).abs() < 1e-5, "{halfway}");

        let curve = Curve::new(&curves.color, Color::to_linear, LinearColor::WHITE);
        for key in &curves.color {
            assert_eq!(curve.at(key.time), key.value.to_linear(), "{}", key.time);
        }
        assert_eq!(
            curve.at(0.5),
            Color::rgba(0xff, 0x80, 0x20, 0xc0).to_linear()
        );

        // Through a pool: a particle a quarter through its life.
        let mut pool = pool_of(&[
            ("lifetime", "[1, 1]"),
            ("scale", "[[0, 1], [0.25, 3.7], [1, 0]]"),
            (
                "color",
                r##"[[0, "#000000"], [0.25, "#ff802080"], [1, "#ffffff"]]"##,
            ),
            ("bursts", r#"[{ "at": 0, "count": 1 }]"#),
        ]);
        pool.update(Duration::ZERO, at(0.0, 0.0));
        assert_eq!(pool.scales, [1.0]);
        assert_eq!(pool.colors, [Color::BLACK.to_linear()]);
        pool.update(ms(250), None);
        assert_eq!(pool.scales, [3.7]);
        assert_eq!(pool.colors, [Color::rgba(255, 128, 32, 128).to_linear()]);

        // By the time of life, not the age: a quarter through a life of
        // 2 s is at 0.5 s, whether it was made then or has aged to it.
        let quarter = [
            ("lifetime", "[2, 2]"),
            ("scale", "[[0, 1], [0.25, 3.7], [1, 0]]"),
            (
                "color",
                r##"[[0, "#000000"], [0.25, "#ff802080"], [1, "#ffffff"]]"##,
            ),
            ("bursts", r#"[{ "at": 0, "count": 1 }]"#),
        ];
        let mut made = pool_of(&quarter);
        made.update(ms(500), at(0.0, 0.0));
        let mut aged = pool_of(&quarter);
        aged.update(Duration::ZERO, at(0.0, 0.0));
        aged.update(ms(500), None);
        for pool in [made, aged] {
            assert_eq!(pool.ages, [0.5]);
            assert_eq!(pool.scales, [3.7]);
            assert_eq!(pool.colors, [Color::rgba(255, 128, 32, 128).to_linear()]);
        }
    }

    #[test]
    fn a_pool_packs_its_particles_as_sprite_instances() {
        let mut pool = pool_of(&[
            ("speed", "[0, 0]"),
            ("scale", "[[0, 2]]"),
            ("color", r##"[[0, "#ff000080"]]"##),
            ("blend", "\"additive\""),
            ("bursts", r#"[{ "at": 0, "count": 1 }]"#),
        ]);
        pool.update(Duration::ZERO, at(30.0, 40.0));
        let uv = Rect::new(Vec2::new(0.25, 0.5), Vec2::new(0.5, 0.75));
        let clip = ParticleClip::still(texture(4), uv, Vec2::new(8.0, 4.0), Vec2::new(0.5, 0.25));
        // After what is there already.
        let mut instances = vec![0.0; SPRITE_INSTANCE_FLOATS];
        let mut runs = Vec::new();
        pool.pack(&clip, SortMode::Fixed(9), &mut instances, &mut runs);
        let red = Color::rgba(255, 0, 0, 128).to_linear();
        assert_eq!(
            instances[SPRITE_INSTANCE_FLOATS..],
            [
                30.0, 40.0, 16.0, 8.0, 0.5, 0.25, 0.25, 0.5, 0.5, 0.75, red.r, red.g, red.b, red.a,
                0.0
            ]
        );
        assert_eq!(
            runs,
            [ParticleRun {
                texture: texture(4),
                layer: 3,
                sort: SortMode::Fixed(9),
                y: 40.0,
                blend: SpriteBlend::Additive,
                start: 1,
                count: 1,
            }]
        );
        assert_eq!((pool.layer(), pool.blend()), (3, SpriteBlend::Additive));
        // Turned the way it flew off: down, π/2 clockwise from `+x`.
        let mut down = pool_of(&[("bursts", r#"[{ "at": 0, "count": 1 }]"#)]);
        let place = EmitterPlace {
            position: Vec2::ZERO,
            direction: FRAC_PI_2,
        };
        down.update(Duration::ZERO, Some(place));
        let (mut instances, mut runs) = (Vec::new(), Vec::new());
        down.pack(&clip, SortMode::YSort, &mut instances, &mut runs);
        assert_eq!(instances[SPRITE_INSTANCE_FLOATS - 1], FRAC_PI_2);
        // An empty pool packs nothing, and adds no run.
        let empty = pool_of(&[("rate", "1")]);
        let (mut instances, mut runs) = (Vec::new(), Vec::new());
        empty.pack(&clip, SortMode::YSort, &mut instances, &mut runs);
        assert!(instances.is_empty() && runs.is_empty());
    }

    #[test]
    fn a_run_is_ordered_by_where_its_emitter_last_emitted() {
        let mut pool = pool_of(&[("rate", "100")]);
        let clip = ParticleClip::still(texture(1), Rect::default(), Vec2::ONE, Vec2::ZERO);
        let ys = |pool: &ParticlePool| {
            let (mut instances, mut runs) = (Vec::new(), Vec::new());
            pool.pack(&clip, SortMode::YSort, &mut instances, &mut runs);
            runs.iter().map(|run| run.y).collect::<Vec<f32>>()
        };
        pool.update(ms(100), at(5.0, -20.0));
        assert_eq!(ys(&pool), [-20.0]);
        pool.update(ms(100), at(5.0, 64.0));
        assert_eq!(ys(&pool), [64.0]);
        // Stopped, it stays where it last emitted.
        pool.update(ms(100), None);
        assert_eq!(ys(&pool), [64.0]);
    }

    #[test]
    fn a_pool_s_bounds_hold_every_quad_however_it_is_turned() {
        // Still particles at half their frame's size, at (10, 20), then at
        // (40, 25): a frame 6 × 8 with its pivot in its middle, whose
        // corners are 5 from it, so 2.5 at half the size.
        let mut pool = pool_of(&[
            (
                "bursts",
                r#"[{ "at": 0, "count": 1 }, { "at": 0.1, "count": 1 }]"#,
            ),
            ("scale", "[[0, 0.5]]"),
        ]);
        let clip = ParticleClip::still(
            texture(1),
            Rect::default(),
            Vec2::new(6.0, 8.0),
            Vec2::splat(0.5),
        );
        assert_eq!(pool.bounds(&clip), None, "no particle yet");
        pool.update(Duration::ZERO, at(10.0, 20.0));
        assert_eq!(
            pool.bounds(&clip),
            Some(Rect::new(Vec2::new(7.5, 17.5), Vec2::new(12.5, 22.5)))
        );
        pool.update(ms(100), at(40.0, 25.0));
        assert_eq!(
            pool.bounds(&clip),
            Some(Rect::new(Vec2::new(7.5, 17.5), Vec2::new(42.5, 27.5)))
        );
        // Every frame of a clip counts: a frame 12 × 16 reaches 10 from its
        // middle, so 5 at half the size.
        let frame = |size| ParticleFrame {
            texture: texture(1),
            uv: Rect::default(),
            size,
            pivot: Vec2::splat(0.5),
            duration: ms(10),
        };
        let two = ParticleClip::new(
            vec![frame(Vec2::splat(2.0)), frame(Vec2::new(12.0, 16.0))],
            false,
        )
        .expect("frames");
        assert_eq!(
            pool.bounds(&two),
            Some(Rect::new(Vec2::new(5.0, 15.0), Vec2::new(45.0, 30.0)))
        );
        // A pivot at the bottom edge's middle: the top corners are farther,
        // √(3² + 8²) from it at full size.
        let feet = ParticleClip::still(
            texture(1),
            Rect::default(),
            Vec2::new(6.0, 8.0),
            Vec2::new(0.5, 1.0),
        );
        let reach = 0.5 * 73.0_f32.sqrt();
        let bounds = pool.bounds(&feet).expect("particles");
        assert_eq!(bounds.min, Vec2::new(10.0, 20.0) - Vec2::splat(reach));
        assert_eq!(bounds.max, Vec2::new(40.0, 25.0) + Vec2::splat(reach));
    }

    #[test]
    fn a_restarted_pool_plays_its_effect_again_without_allocating() {
        let mut pool = pool_of(&[
            ("capacity", "8"),
            ("lifetime", "[0.05, 0.05]"),
            (
                "bursts",
                r#"[{ "at": 0, "count": 3 }, { "at": 0.2, "count": 2 }]"#,
            ),
        ]);
        let arrays = |pool: &ParticlePool| (pool.ages.as_ptr(), pool.ages.capacity());
        let made = arrays(&pool);
        pool.update(ms(10), at(0.0, 0.0));
        assert_eq!(pool.len(), 3);
        pool.update(ms(300), at(9.0, 9.0));
        assert_eq!(pool.len(), 0, "the second burst, 0.1 s old, has died");
        pool.update(ms(10), at(0.0, 0.0));
        assert_eq!(pool.len(), 0, "every burst has fired");
        pool.restart();
        pool.update(ms(10), at(50.0, 60.0));
        assert_eq!(pool.len(), 3, "the first burst again");
        assert_eq!(pool.positions, [Vec2::new(50.0, 60.0); 3], "no trail");
        assert_eq!(arrays(&pool), made);
        // Particles alive stay through a restart.
        pool.restart();
        assert_eq!(pool.len(), 3);
    }

    #[test]
    fn a_particle_list_holds_the_pools_runs_and_reuses_its_buffers() {
        let mut first = pool_of(&[("bursts", r#"[{ "at": 0, "count": 2 }]"#)]);
        let mut second = pool_of(&[("bursts", r#"[{ "at": 0, "count": 1 }]"#)]);
        first.update(Duration::ZERO, at(1.0, 2.0));
        second.update(Duration::ZERO, at(3.0, 4.0));
        let clip = ParticleClip::still(texture(6), Rect::default(), Vec2::ONE, Vec2::ZERO);
        let mut list = ParticleList::new();
        assert!(list.is_empty());
        let fill = |list: &mut ParticleList| {
            list.push(&first, &clip, SortMode::YSort);
            list.push(&second, &clip, SortMode::Fixed(3));
        };
        fill(&mut list);
        assert_eq!(list.len(), 3);
        assert_eq!(list.instances().len(), 3 * SPRITE_INSTANCE_FLOATS);
        let runs: Vec<(SortMode, f32, u32, u32)> = list
            .runs()
            .iter()
            .map(|run| (run.sort, run.y, run.start, run.count))
            .collect();
        assert_eq!(
            runs,
            [
                (SortMode::YSort, 2.0, 0, 2),
                (SortMode::Fixed(3), 4.0, 2, 1)
            ]
        );
        let buffers = (list.instances.as_ptr(), list.runs.as_ptr());
        list.clear();
        assert!(list.is_empty() && list.runs().is_empty());
        fill(&mut list);
        assert_eq!((list.instances.as_ptr(), list.runs.as_ptr()), buffers);
    }

    /// Two frames of 100 ms, `a` on texture 1 and `b` on texture 2.
    fn two_frames(looping: bool) -> ParticleClip {
        let frame = |texture_index, x| ParticleFrame {
            texture: texture(texture_index),
            uv: Rect::new(Vec2::new(x, 0.0), Vec2::new(x + 0.5, 1.0)),
            size: Vec2::splat(4.0),
            pivot: Vec2::splat(0.5),
            duration: ms(100),
        };
        ParticleClip::new(vec![frame(1, 0.0), frame(2, 0.5)], looping).expect("frames")
    }

    #[test]
    fn a_clip_plays_from_each_particle_s_birth() {
        let once = two_frames(false);
        let looping = two_frames(true);
        let u = |clip: &ParticleClip, age| clip.frame_at(age).uv.min.x;
        assert_eq!(
            [0.0, 0.05, 0.1, 0.15, 0.25, 9.0].map(|age| u(&once, age)),
            [0.0, 0.0, 0.5, 0.5, 0.5, 0.5]
        );
        assert_eq!(
            [0.0, 0.15, 0.25, 0.35].map(|age| u(&looping, age)),
            [0.0, 0.5, 0.0, 0.5]
        );
        assert!(looping.is_looping() && !once.is_looping());
        assert_eq!(once.frames().len(), 2);
        assert_eq!(ParticleClip::new(Vec::new(), true), None);

        // Particles 50, 150 and 250 ms old, of a clip on two textures: a
        // run for each, in the clip's order, each keeping the pool's.
        let mut pool = pool_of(&[(
            "bursts",
            r#"[{ "at": 0, "count": 1 }, { "at": 0.1, "count": 1 }, { "at": 0.2, "count": 1 }]"#,
        )]);
        pool.update(ms(250), at(0.0, 0.0));
        assert_eq!(pool.ages, [0.25, 0.15, 0.05]);
        let (mut instances, mut runs) = (Vec::new(), Vec::new());
        pool.pack(&looping, SortMode::YSort, &mut instances, &mut runs);
        let starts: Vec<(u32, u32, u32)> = runs
            .iter()
            .map(|run| (run.texture.id().index(), run.start, run.count))
            .collect();
        assert_eq!(starts, [(1, 0, 2), (2, 2, 1)]);
        let us: Vec<f32> = instances
            .chunks(SPRITE_INSTANCE_FLOATS)
            .map(|instance| instance[6])
            .collect();
        assert_eq!(us, [0.0, 0.0, 0.5], "ages 0.25 and 0.05, then 0.15");
    }

    #[test]
    fn a_pool_allocates_nothing_after_warm_up() {
        let mut pool = pool_of(&[
            ("capacity", "500"),
            ("rate", "3000"),
            ("lifetime", "[0.2, 0.4]"),
            ("speed", "[10, 40]"),
            ("spread", "[-3, 3]"),
            ("bursts", r#"[{ "at": 0.5, "count": 200 }]"#),
            ("scale", "[[0, 1], [0.5, 2], [1, 0]]"),
            ("color", r##"[[0, "#ffffff"], [1, "#ff000000"]]"##),
        ]);
        let clip = two_frames(true);
        let (mut instances, mut runs) = (Vec::new(), Vec::new());
        let mut frame = |pool: &mut ParticlePool, index: u32| {
            let place = EmitterPlace {
                position: Vec2::new(index as f32, 0.0),
                direction: index as f32 * 0.01,
            };
            pool.update(Duration::from_nanos(16_666_667), Some(place));
            instances.clear();
            runs.clear();
            pool.pack(&clip, SortMode::YSort, &mut instances, &mut runs);
            (
                instances.as_ptr(),
                instances.capacity(),
                runs.as_ptr(),
                runs.capacity(),
            )
        };
        let arrays = |pool: &ParticlePool| {
            [
                (pool.positions.as_ptr() as usize, pool.positions.capacity()),
                (
                    pool.velocities.as_ptr() as usize,
                    pool.velocities.capacity(),
                ),
                (pool.ages.as_ptr() as usize, pool.ages.capacity()),
                (pool.lifetimes.as_ptr() as usize, pool.lifetimes.capacity()),
                (pool.rotations.as_ptr() as usize, pool.rotations.capacity()),
                (pool.scales.as_ptr() as usize, pool.scales.capacity()),
                (pool.colors.as_ptr() as usize, pool.colors.capacity()),
            ]
        };
        let made = arrays(&pool);
        assert!(
            made.iter().all(|&(_, capacity)| capacity == 500),
            "{made:?}"
        );
        let mut warm = None;
        for index in 0..60 {
            warm = Some(frame(&mut pool, index));
        }
        assert_eq!(pool.len(), 500, "full: 3,000 a second for 0.3 s is 900");
        for index in 60..1060 {
            assert_eq!(Some(frame(&mut pool, index)), warm, "frame {index}");
            assert_eq!(pool.len(), 500, "frame {index}");
        }
        assert_eq!(arrays(&pool), made, "the arrays it was made with");
        assert!(pool.refused() > 0);
    }

    #[test]
    fn the_same_seed_makes_the_same_particles() {
        let members = [
            ("rate", "200"),
            ("lifetime", "[0.5, 1]"),
            ("speed", "[5, 50]"),
            ("spread", "[-1, 1]"),
        ];
        let run = |seed| {
            let mut pool = ParticlePool::new(&def(&members), Pcg32::new(seed, 9));
            let clip = ParticleClip::still(
                texture(1),
                Rect::new(Vec2::ZERO, Vec2::ONE),
                Vec2::ONE,
                Vec2::ZERO,
            );
            let (mut instances, mut runs) = (Vec::new(), Vec::new());
            for _ in 0..90 {
                pool.update(Duration::from_nanos(16_666_667), at(5.0, 5.0));
            }
            pool.pack(&clip, SortMode::YSort, &mut instances, &mut runs);
            instances
        };
        assert_eq!(run(1), run(1));
        assert_ne!(run(1), run(2));
    }
}
