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

//! The engine's components: where entities are, how they move, what they
//! look like, what they collide with, and what they sound like (ADR-0014,
//! ADR-0022).

use nadir_assets::Handle;
use nadir_audio::{Bus, Music, PlayParams, Sound};
use nadir_collision::{ConvexPolygon, Shape};
use nadir_core::{Color, Rect, Vec2};
use nadir_ecs::{Component, Entity, SparseSet};
use nadir_render::{AtlasShapePart, AtlasSprite, Flip, SortMode, SpriteBlend, SpriteDraw, Texture};

nadir_scene::reflect_struct! {
    /// Where an entity is, in world pixels (+Y down), and how far it is
    /// turned, as the last tick left it. For a sprite, the position is
    /// where its pivot is, its feet, and it is drawn turned about it.
    ///
    /// It is reflected and saved as `{"position": [x, y], "rotation": r}`.
    /// A value without a `rotation`, such as a save written before there
    /// was one, gives 0 (ADR-0106).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Transform {
        /// The entity's position.
        pub position: Vec2,
        /// How far the entity is turned, in radians, clockwise on screen
        /// from +X. Its [`Sprite`] is drawn turned by it, and a [`Parent`]'s
        /// children turn with it. Any value works: frames turn the short
        /// way between ticks, across ±π too. A polygon in its [`Collider`]
        /// or [`Hull`] turns with it, about the collider's center; a box
        /// stays aligned with the axes, and a collider's offset is not
        /// turned (ADR-0106, ADR-0117).
        pub rotation: f32,
    }
}

impl Transform {
    /// An entity at `position`, not turned.
    pub const fn at(position: Vec2) -> Self {
        Self {
            position,
            rotation: 0.0,
        }
    }
}

/// Where an entity was, and how far it was turned, at the start of the last
/// tick: a frame between two ticks draws it part of the way from there to
/// its [`Transform`], by the frame's `alpha`. Its angle goes the short way
/// round, `prev + angle_delta(prev, current) × alpha`, so a turn across ±π
/// does not spin the long way.
///
/// The engine keeps it. The system `nadir::snapshot` copies each
/// `Transform` into it at the start of every tick. It also gives one to
/// every entity with a [`Sprite`] that has none, and to the entity each
/// drawn [`Parent`] chain ends at, so a game does not add it. To move an
/// entity at once, with nothing drawn on the way (a teleport), write both
/// its `Transform` and this, in a fixed system: a drawn entity has one
/// from the start of its first tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrevTransform(pub Transform);

nadir_scene::reflect_newtype! {
    /// How fast an entity moves, in pixels a second. The system
    /// `nadir::movement` moves it by `velocity × dt` each tick, times its
    /// [`TimeScale`] if it has one: with a [`Collider`], it slides along
    /// what it meets.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Velocity(pub Vec2);
}

nadir_scene::reflect_newtype! {
    /// How fast an entity's own time runs, as a factor of the game's: 0.5 for
    /// a ship that an effect slows by half, 2 for one it speeds up, and 0 for
    /// one it holds still. An entity without one, or with the default, runs
    /// at 1.
    ///
    /// The engine applies it in two places. `nadir::movement` moves the entity
    /// that much further or less far each tick, and leaves its [`Velocity`] as
    /// it is. `nadir::animate` plays its [`Animator`](crate::Animator) that
    /// much faster or slower. Everything else of the engine's leaves it out:
    /// its [`Timers`](crate::Timers), the modifiers of its
    /// [`Stats`](crate::Stats) that expire, its particles and its trail keep
    /// to the game's time, and its sounds to real time. Its
    /// [`Steering`](crate::Steering), and that of its neighbors, expects it to
    /// move at its whole velocity.
    ///
    /// A child ([`Parent`]) goes where its parent goes, but does not take its
    /// parent's scale: give one to a child whose animation should slow too. A
    /// scale below 0, or one that is not finite, counts as 0.
    ///
    /// It is reflected as a number, so a prefab can give it (`"TimeScale":
    /// 0.5`), and saved, so an effect that a timer ends goes on after a load
    /// (ADR-0139). A load gives back a component that the entity's prefab
    /// gives, though it was removed before the save, so where one does, end
    /// an effect by setting this to 1. How fast the whole game runs is
    /// [`SimSpeed`](crate::SimSpeed).
    ///
    /// A game's own systems apply it to what they time by the tick:
    ///
    /// ```
    /// use nadir::prelude::*;
    ///
    /// /// A gun that fires again once `wait` seconds have passed.
    /// struct Gun {
    ///     wait: f32,
    /// }
    ///
    /// impl Component for Gun {}
    ///
    /// /// The gun of a slowed ship loads more slowly too.
    /// fn load_guns(world: &World, tick: &Tick) {
    ///     let scales = world.read::<TimeScale>();
    ///     for (entity, gun) in world.write::<Gun>().iter_mut() {
    ///         let scale = scales.get(entity).map_or(1.0, |scale| scale.0);
    ///         gun.wait = (gun.wait - tick.dt * scale).max(0.0);
    ///     }
    /// }
    ///
    /// let mut app = App::new(Config::default())
    ///     .add_fixed_system(FixedStage::Gameplay, "load_guns", load_guns);
    /// app.world_mut().register::<Gun>();
    /// let slowed = app.world_mut().spawn().with(Gun { wait: 1.0 }).with(TimeScale(0.5)).id();
    /// // Half a second: 30 ticks, of which the gun's time holds half.
    /// for _ in 0..5 {
    ///     app.update(std::time::Duration::from_millis(100), &[]);
    /// }
    /// let wait = app.world().read::<Gun>().get(slowed).map(|gun| gun.wait);
    /// assert!((wait.expect("it has a gun") - 0.75).abs() < 1e-4);
    /// ```
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct TimeScale(pub f32);
}

/// The game's own time.
impl Default for TimeScale {
    fn default() -> Self {
        Self(1.0)
    }
}

impl TimeScale {
    /// How fast `entity`'s time runs by its scale in `scales`, a finite number
    /// from 0 up, or 1 if it has none.
    pub(crate) fn of(scales: &SparseSet<Self>, entity: Entity) -> f32 {
        match scales.get(entity) {
            None => 1.0,
            Some(&Self(scale)) if scale.is_finite() => scale.max(0.0),
            Some(_) => 0.0,
        }
    }
}

/// What an entity looks like: a sprite drawn at its [`Transform`], and
/// turned by it, between ticks part of the way from its [`PrevTransform`].
///
/// It holds what [`SpriteDraw`] holds but the position. It is reflected by
/// hand, its texture as its page's path, and prefabs may name a frame of a
/// cooked atlas instead (`crate::reflected`, ADR-0038); a hash leaves out
/// what `nadir::animate` writes, below.
///
/// On an entity with an [`Animator`](crate::Animator), the system
/// `nadir::animate` writes its `texture` and `uv` each frame, and its `size`
/// and `pivot` when the frame shown has a [`Placement`](crate::Placement), as
/// a cooked atlas's clips' frames do; on one with a [`Facing`], its
/// `flip.x`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    /// The texture, usually an atlas page.
    pub texture: Handle<Texture>,
    /// The region of the texture, normalized: (0, 0) to (1, 1) is all of
    /// it.
    pub uv: Rect,
    /// The size in world units.
    pub size: Vec2,
    /// The point of the sprite at the entity's position, normalized:
    /// (0.5, 1) is the middle of its bottom edge, its feet.
    pub pivot: Vec2,
    /// How far it is turned from its entity, in radians, clockwise on
    /// screen, about the pivot: it is drawn turned by its entity's
    /// rotation plus this (ADR-0106). Set it for art drawn facing another
    /// way than +X: `FRAC_PI_2` for art that faces up the screen.
    pub rotation: f32,
    /// A tint, sRGB, multiplied with the texture in linear light.
    pub color: Color,
    /// Higher layers are drawn in front of lower ones.
    pub layer: u8,
    /// How it is ordered within its layer.
    pub sort: SortMode,
    /// Which way it is mirrored, about its pivot (render's
    /// [`SpriteDraw::flip`]).
    pub flip: Flip,
    /// How its color meets what is drawn under it: painted over, light
    /// added for glows, or darkening for shadows ([`SpriteBlend`]). A
    /// batch of sprites breaks where the mode changes, so give effects a
    /// layer of their own.
    pub blend: SpriteBlend,
}

impl Sprite {
    /// A sprite of all of `texture`, `size` large, with its feet at the
    /// entity's position: untinted, unrotated, y-sorted in layer 0, painted
    /// over with [`SpriteBlend::Alpha`], as [`SpriteDraw::new`] makes one.
    pub fn new(texture: Handle<Texture>, size: Vec2) -> Self {
        let draw = SpriteDraw::new(texture, Vec2::ZERO, size);
        Self {
            texture: draw.texture,
            uv: draw.uv,
            size: draw.size,
            pivot: draw.pivot,
            rotation: draw.rotation,
            color: draw.color,
            layer: draw.layer,
            sort: draw.sort,
            flip: draw.flip,
            blend: draw.blend,
        }
    }

    /// A sprite of frame `frame` of `sprite`, from a cooked
    /// [`Atlas`](nadir_render::Atlas), in `texture`, which must be the
    /// frame's page, with the sprite's pivot at the entity's position: the
    /// frame's trimmed size, one world unit a pixel, placed so that its
    /// pixels are where the untrimmed cell would have them, up to the
    /// rounding of its normalized pivot; otherwise as [`Sprite::new`] makes
    /// one. `None` if `sprite` has no such frame, or is a tile set.
    ///
    /// Flipped, it mirrors about its pivot, so the trimmed quad lands where
    /// the mirrored cell's pixels would. Animated, by a clip of
    /// [`Clips::add_atlas`](crate::Clips::add_atlas), each frame is placed
    /// by its own trimmed size and pivot ([`ClipFrame::from_atlas`](crate::ClipFrame::from_atlas)).
    pub fn from_atlas(
        texture: Handle<Texture>,
        sprite: &AtlasSprite,
        frame: usize,
    ) -> Option<Self> {
        let pivot = sprite.pivot()?;
        let frame = sprite.frame(frame)?;
        let mut drawn = Self::new(texture, frame.size().as_vec2());
        drawn.uv = frame.uv();
        drawn.pivot = frame.pivot_in(pivot);
        Some(drawn)
    }

    /// The sprite to draw with its pivot at `position`, turned by its own
    /// rotation alone: `nadir::extract_sprites` adds its entity's to the
    /// draw's `rotation`.
    pub fn draw(&self, position: Vec2) -> SpriteDraw {
        SpriteDraw {
            texture: self.texture,
            uv: self.uv,
            position,
            size: self.size,
            pivot: self.pivot,
            rotation: self.rotation,
            color: self.color,
            layer: self.layer,
            sort: self.sort,
            flip: self.flip,
            blend: self.blend,
        }
    }
}

/// What an entity collides with: a [`nadir_collision::Collider`], offset
/// from its [`Transform`]. The engine builds the
/// [`Collisions`](crate::Collisions) world from these each tick, and from
/// the parts of each [`Hull`]. It is the collider that moves its entity:
/// an entity with a [`Velocity`] slides along what it meets.
///
/// A polygon turns with its entity's [`Transform::rotation`], about the
/// collider's center, its entity's position plus its offset; the offset
/// does not turn, and a box stays aligned with the axes (ADR-0106,
/// ADR-0115).
///
/// A child's solid collider ([`Parent`]) is in its own parent's way when
/// the child's layer is in the parent's mask, as `Collider::solid` makes
/// it: the parent moves while the child is still where the last tick left
/// it, so a move toward the child stops at it, as at a wall. Give the child
/// a layer outside its parent's mask, or make it a trigger, which stops
/// nothing.
///
/// It is reflected by hand, its layers by the names
/// [`App::collision_layers`](crate::App::collision_layers) gives them
/// (`crate::reflected`, ADR-0038).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Collider(pub nadir_collision::Collider);

impl Collider {
    /// A solid `shape`, on every layer, colliding with every layer.
    pub fn solid(shape: Shape) -> Self {
        Self(nadir_collision::Collider::solid(shape))
    }

    /// A trigger `shape`, on every layer, detecting every layer.
    pub fn trigger(shape: Shape) -> Self {
        Self(nadir_collision::Collider::trigger(shape))
    }

    /// The shape named `shape` that `sprite`, of a cooked
    /// [`Atlas`](nadir_render::Atlas), has on frame `frame`: solid, on every
    /// layer, colliding with every layer, where the sprite's art has it when
    /// its pivot is at the entity's position. `None` if the sprite has no
    /// such shape on that frame, or it has several parts: make a [`Hull`] of
    /// it.
    ///
    /// A polygon turns with its entity about the pivot, as the art does. A
    /// box or a circle has its center as its offset, which does not turn:
    /// for one that is off the pivot to turn with its entity, give the
    /// sprite a polygon.
    ///
    /// It is the shape of that frame alone: nothing changes it as the
    /// entity's [`Animator`](crate::Animator) shows other frames, or mirrors
    /// it with the [`Sprite`]'s `flip`.
    ///
    /// # Examples
    ///
    /// ```
    /// use nadir::prelude::*;
    ///
    /// /// A pickup of the sprite's first frame, on layer 2.
    /// fn pickup(sprite: &AtlasSprite) -> Option<Collider> {
    ///     let mut collider = Collider::from_atlas(sprite, "body", 0)?;
    ///     collider.0.layer = LayerMask::bit(2);
    ///     Some(collider)
    /// }
    /// ```
    pub fn from_atlas(sprite: &AtlasSprite, shape: &str, frame: usize) -> Option<Self> {
        match sprite.shape(shape, frame)?.parts() {
            [part] => Some(Self::from_part(part)),
            _ => None,
        }
    }

    /// A part of an atlas's shape, solid, about the sprite's pivot.
    fn from_part(part: &AtlasShapePart) -> Self {
        let (shape, offset) = match part {
            AtlasShapePart::Box { center, half } => (Shape::Aabb { half: *half }, *center),
            AtlasShapePart::Circle { center, radius } => {
                (Shape::Circle { radius: *radius }, *center)
            }
            // About the pivot, so that it turns with the art (ADR-0117).
            AtlasShapePart::Polygon(points) => {
                let polygon = ConvexPolygon::new(points)
                    .expect("the atlas file's reader refuses a polygon that is not convex");
                (Shape::Polygon(polygon), Vec2::ZERO)
            }
        };
        let mut collider = Self::solid(shape);
        collider.0.offset = offset;
        collider
    }
}

// What an atlas file may hold fits what an entity may: `from_part` and
// `Hull::from_atlas` rely on it.
const _: () = assert!(
    nadir_codec::atlas::MAX_POLYGON_POINTS == ConvexPolygon::MAX_POINTS
        && nadir_codec::atlas::MAX_SHAPE_PARTS == Hull::MAX_PARTS
);

impl From<nadir_collision::Collider> for Collider {
    fn from(collider: nadir_collision::Collider) -> Self {
        Self(collider)
    }
}

/// More colliders on an entity: the parts of an outline that no one
/// convex polygon fits, such as a ship's hull, each a [`Collider`] of its
/// own (ADR-0117). The engine puts them in the
/// [`Collisions`](crate::Collisions) world each tick, after the entity's
/// own `Collider`, all with the entity's id.
///
/// - The parts are numbered from 1, in order: a hit on one names its
///   entity, [`Collisions::entity`](crate::Collisions::entity), and its
///   part, [`Collisions::part`](crate::Collisions::part), which is
///   `parts()[part - 1]`. Part 0 is the entity's `Collider`.
/// - They follow their entity and never move it: its `Collider` moves it,
///   or it moves freely without one. They never stop its moves, never set
///   off its own triggers, and a cast or a search that ignores the entity
///   ignores them all.
/// - Each turns with its entity's [`Transform::rotation`] about its own
///   center, the entity's position plus its offset, and the offset does
///   not turn. Give the parts of one outline their points from the
///   entity's position, with no offset, so that they turn together.
///
/// It is reflected by hand, as `{"parts": [<collider>, ...]}` with each
/// part as a `Collider` is written (`crate::reflected`), and not saved,
/// as a `Collider` is not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hull {
    parts: Vec<Collider>,
}

impl Hull {
    /// The most parts a hull holds.
    pub const MAX_PARTS: usize = 32;

    /// A hull of `parts`, in order: the first is part 1.
    ///
    /// # Panics
    ///
    /// If there are more than [`Hull::MAX_PARTS`] parts.
    pub fn new(parts: impl IntoIterator<Item = Collider>) -> Self {
        let parts: Vec<Collider> = parts.into_iter().collect();
        assert!(
            parts.len() <= Self::MAX_PARTS,
            "a hull holds at most {} parts, not {}",
            Self::MAX_PARTS,
            parts.len()
        );
        Self { parts }
    }

    /// The shape named `shape` that `sprite`, of a cooked
    /// [`Atlas`](nadir_render::Atlas), has on frame `frame`: each of its
    /// parts as [`Collider::from_atlas`] makes one, in order. `None` if the
    /// sprite has no such shape on that frame.
    pub fn from_atlas(sprite: &AtlasSprite, shape: &str, frame: usize) -> Option<Self> {
        let shape = sprite.shape(shape, frame)?;
        Some(Self::new(shape.parts().iter().map(Collider::from_part)))
    }

    /// The parts, in order: part `n` is `parts()[n - 1]`.
    pub fn parts(&self) -> &[Collider] {
        &self.parts
    }
}

nadir_scene::reflect_struct! {
    /// The entity the player controls: a tag.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Player;
}

nadir_scene::reflect_enum! {
    /// Which way an entity faces. Art is drawn facing right: the system
    /// `nadir::animate` mirrors the [`Sprite`] of an entity that faces left
    /// (`flip.x`), and unmirrors it whichever other way it faces. Only the
    /// entity's own Sprite: a [`Parent`]'s children need their own.
    ///
    /// It is simulation state, reflected: set it in fixed systems. Set in a
    /// frame system, it mirrors the Sprite from the next frame.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Facing {
        /// Toward +Y, down the screen.
        #[default]
        Down,
        /// Toward −Y, up the screen.
        Up,
        /// Toward −X: the Sprite is mirrored.
        Left,
        /// Toward +X, as the art is drawn.
        Right,
    }
}

/// Puts an entity at another's position plus `offset`, turned with it:
/// the system `nadir::parent_offsets` writes its [`Transform`] after each
/// tick's movement, and frames draw it where its parent is drawn, by the
/// same rule.
///
/// The offset is in the parent's frame: it turns by the parent's rotation,
/// so a child at offset (10, 0) of a parent turned by π/2 is at (0, 10)
/// from it, as +Y is down. The child's rotation is its parent's plus
/// `rotation` (ADR-0106).
///
/// A parent may have a parent of its own: a child goes with the first
/// entity up the chain that has none, its root, by the offsets and
/// rotations along the way, up to 8 steps. Entities on the way need no
/// `Transform`. A child whose chain is longer, or loops, or ends at an
/// entity without a `Transform` (one that was despawned, say) is left
/// where it is.
///
/// It is reflected, and saved, as `{"entity": 12, "offset": [0, -8],
/// "rotation": 0.0}`: its entity as that entity's
/// [`SaveId`](crate::SaveId), which only a save knows (ADR-0078). So a
/// prefab or a level cannot give one, and a save of a child whose parent
/// has no `SaveId` fails ([`Saves`](crate::Saves)). An offset or a
/// rotation left out is none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parent {
    /// The entity it goes with.
    pub entity: Entity,
    /// Where it is from that entity, in pixels, in that entity's frame:
    /// turned by its rotation.
    pub offset: Vec2,
    /// How far it is turned from that entity, in radians, clockwise on
    /// screen.
    pub rotation: f32,
}

/// Where the game hears from: the first entity with one and a
/// [`Transform`], where it is drawn, between ticks part of the way from its
/// [`PrevTransform`]. With none, the camera's position
/// ([`RenderFrame::camera`](nadir_render::RenderFrame::camera)) is. One of a
/// hidden group ([`Groups`](crate::Groups)) does not count.
///
/// It is not reflected: a game gives it in code, not in prefabs or levels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioListener;

/// A sound that plays at its entity, and follows it as it moves: the system
/// `nadir::sound` starts it once its sound has loaded, while the entity has
/// a [`Transform`] and is within
/// [`AudioConfig::max_dist`](nadir_audio::AudioConfig::max_dist) of the
/// listener ([`AudioListener`]), 800 pixels, where it can be heard. It
/// stops, fading out over 100 ms, when the entity is despawned or loses
/// the emitter or its `Transform`, or is more than 64 pixels past that
/// distance; back within it, it starts again. A sound that does not loop
/// plays once each time it starts.
///
/// Changed, it follows: a new `sound`, `bus`, `looped`, `priority` or
/// `max_instances` stops the voice and starts the new one, and a new
/// `volume` or `pitch` reaches the voice as it plays. Its `pan` is not
/// used: where it is pans it.
///
/// While its bus is held ([`PausedBuses`](crate::PausedBuses)), as in a
/// pause, its sound keeps its place. One that starts meanwhile waits for the
/// bus if it loops, and is left out, as if it had played, if it does not.
///
/// While its entity's group is stopped or hidden
/// ([`Groups`](crate::Groups)), it is not heard: its sound fades out over
/// 100 ms. Once the group runs and is drawn, a sound that loops starts again,
/// and one that does not starts only if it had not yet.
///
/// A voice taken for another when the voices run short stays silent until
/// the emitter starts again. [`PlayParams::priority`] protects it only
/// from plays of a lower priority: [`AudioEmitter::looped`]'s 192 from
/// sounds played with the default, 128. A sound that failed to load, or
/// that the asset server does not hold, is warned of once, with the entity
/// and its path, and not tried again until the emitter changes.
///
/// It is not reflected: a game gives it in code, not in prefabs or levels.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct AudioEmitter {
    /// The sound it plays.
    pub sound: Handle<Sound>,
    /// How it plays it.
    pub params: PlayParams,
}

impl AudioEmitter {
    /// An emitter of `sound`, played as `params` say.
    pub const fn new(sound: Handle<Sound>, params: PlayParams) -> Self {
        Self { sound, params }
    }

    /// An emitter of `sound` looped on [`Bus::Ambience`], for a sound of
    /// the place, such as water or a fire: at priority 192, and with no
    /// limit to the voices of the sound, so that the sound's limit does not
    /// make its emitters take one another's voices; when all the mixer's
    /// voices play, a play of the same priority or higher still takes the
    /// oldest of them ([`Audio::play_sound`](nadir_audio::Audio::play_sound)).
    /// Otherwise as [`PlayParams::default`] plays.
    pub fn looped(sound: Handle<Sound>) -> Self {
        Self::new(
            sound,
            PlayParams {
                bus: Bus::Ambience,
                looped: true,
                priority: 192,
                max_instances: u8::MAX,
                ..PlayParams::default()
            },
        )
    }
}

/// A box, its entity's position ± `half` in pixels, whose music plays
/// while the listener ([`AudioListener`]) is in it: the system
/// `nadir::sound` crossfades to `music` over `crossfade_ms` when the
/// listener comes into it. Where areas overlap, the one playing stays
/// while the listener is in it, and otherwise the first of them that holds
/// it plays. Outside every area, the music plays on; coming back into the
/// area of the track that plays, it goes on as it is (ADR-0046). The areas of
/// a hidden group ([`Groups`](crate::Groups)) do not count.
///
/// A track still loading plays once it has loaded. One that failed to
/// load, or that the asset server does not hold, is warned of once, with
/// the entity and its path, and not tried again until the area changes:
/// the music plays on as it is.
///
/// It is not reflected: a game gives it in code, not in prefabs or levels.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct MusicArea {
    /// The track it plays, looped, on [`Bus::Music`].
    pub music: Handle<Music>,
    /// Half its size, from its entity's position.
    pub half: Vec2,
    /// How long the crossfade to its track takes, in milliseconds.
    pub crossfade_ms: u32,
}

impl MusicArea {
    /// An area of `music`, its entity's position ± `half`, that crossfades
    /// to it over 1,500 ms.
    pub const fn new(music: Handle<Music>, half: Vec2) -> Self {
        Self {
            music,
            half,
            crossfade_ms: 1_500,
        }
    }
}

impl Component for Transform {}
impl Component for PrevTransform {}
impl Component for Velocity {}
impl Component for Sprite {}
impl Component for Collider {}
impl Component for Hull {}
impl Component for Player {}
impl Component for Facing {}
impl Component for TimeScale {}
impl Component for Parent {}
impl Component for AudioListener {}
impl Component for AudioEmitter {}
impl Component for MusicArea {}

#[cfg(test)]
mod tests {
    use nadir_assets::{Asset, DecodeCtx};
    use nadir_codec::{Limits, json, kbj};
    use nadir_render::Atlas;

    use super::*;

    #[test]
    fn a_sprite_of_a_trimmed_frame_covers_the_pixels_of_its_cell() {
        let text = r#"{ "version": 3,
            "pages": [ { "path": "atlas/props_0.qoi", "w": 64, "h": 64 } ],
            "sprites": [ { "name": "props/rock",
              "frames": [ { "page": 0, "x": 3, "y": 5, "w": 14, "h": 10, "ox": 1, "oy": 2, "sw": 16, "sh": 12 } ],
              "pivot": [8.0, 12.0] } ] }"#;
        let value = json::parse(text, Limits::default()).expect("the test's JSON");
        let bytes = kbj::encode(&value, Limits::default()).expect("encodable");
        let atlas = Atlas::decode(
            &bytes,
            &DecodeCtx::new("atlas/props.kbj", Limits::default()),
        )
        .expect("an atlas");
        let rock = atlas.sprite("props/rock").expect("the rock");
        let texture = Handle::new(nadir_core::GenIndex::new(0, std::num::NonZeroU32::MIN));
        assert!(Sprite::from_atlas(texture, rock, 1).is_none());
        let sprite = Sprite::from_atlas(texture, rock, 0).expect("a frame");
        assert_eq!(sprite.size, Vec2::new(14.0, 10.0));
        assert_eq!(sprite.uv, rock.frames()[0].uv());
        // At the rock's feet, the quad's corner is the cell's, moved by the
        // trim.
        let feet = Vec2::new(40.0, 30.0);
        let draw = sprite.draw(feet);
        let corner = draw.position - draw.pivot * draw.size;
        assert_eq!(corner, feet - Vec2::new(8.0, 12.0) + Vec2::new(1.0, 2.0));
        assert_eq!((sprite.layer, sprite.color), (0, Color::WHITE));
    }

    /// The rock of an atlas of version 3, of two frames, with `shapes`.
    fn rock_with(shapes: &str) -> Atlas {
        let text = format!(
            r#"{{ "version": 3,
            "pages": [ {{ "path": "atlas/props_0.qoi", "w": 64, "h": 64 }} ],
            "sprites": [ {{ "name": "props/rock",
              "frames": [ {{ "page": 0, "x": 3, "y": 5, "w": 16, "h": 12, "ox": 0, "oy": 0, "sw": 16, "sh": 12 }},
                          {{ "page": 0, "x": 23, "y": 5, "w": 16, "h": 12, "ox": 0, "oy": 0, "sw": 16, "sh": 12 }} ],
              "pivot": [8.0, 12.0], "shapes": {shapes} }} ] }}"#
        );
        let value = json::parse(&text, Limits::default()).expect("the test's JSON");
        let bytes = kbj::encode(&value, Limits::default()).expect("encodable");
        Atlas::decode(
            &bytes,
            &DecodeCtx::new("atlas/props.kbj", Limits::default()),
        )
        .expect("an atlas")
    }

    const ROCK_SHAPES: &str = r#"[
        { "name": "box", "from": 0, "to": 1, "parts": [ { "box": { "at": [1.0, -5.0], "half": [7.0, 4.0] } } ] },
        { "name": "edge", "from": 0, "to": 1, "parts": [ { "polygon": [[2.0, -8.0], [6.0, 0.0], [2.0, 0.0]] } ] },
        { "name": "moss", "from": 1, "to": 1, "parts": [ { "circle": { "at": [-3.0, -2.0], "radius": 2.5 } } ] },
        { "name": "whole", "from": 0, "to": 0, "parts": [
            { "box": { "at": [1.0, -5.0], "half": [7.0, 4.0] } },
            { "circle": { "at": [-3.0, -2.0], "radius": 2.5 } },
            { "polygon": [[2.0, -8.0], [6.0, 0.0], [2.0, 0.0]] } ] } ]"#;

    #[test]
    fn a_collider_is_made_of_a_named_shape_of_one_part() {
        let atlas = rock_with(ROCK_SHAPES);
        let rock = atlas.sprite("props/rock").expect("the rock");
        let solid = |shape: Shape, offset: Vec2| {
            let mut collider = nadir_collision::Collider::solid(shape);
            collider.offset = offset;
            Some(Collider(collider))
        };
        let half = Vec2::new(7.0, 4.0);
        assert_eq!(
            Collider::from_atlas(rock, "box", 0),
            solid(Shape::Aabb { half }, Vec2::new(1.0, -5.0))
        );
        assert_eq!(
            Collider::from_atlas(rock, "moss", 1),
            solid(Shape::Circle { radius: 2.5 }, Vec2::new(-3.0, -2.0))
        );
        // A polygon is about the pivot, with no offset, so that it turns as
        // the art does.
        let edge = [
            Vec2::new(2.0, -8.0),
            Vec2::new(6.0, 0.0),
            Vec2::new(2.0, 0.0),
        ];
        let polygon = ConvexPolygon::new(&edge).expect("convex");
        assert_eq!(
            Collider::from_atlas(rock, "edge", 1),
            solid(Shape::Polygon(polygon), Vec2::ZERO)
        );
        // On another frame, of another name, or of several parts: none.
        assert_eq!(Collider::from_atlas(rock, "moss", 0), None);
        assert_eq!(Collider::from_atlas(rock, "box", 2), None);
        assert_eq!(Collider::from_atlas(rock, "rock", 0), None);
        assert_eq!(Collider::from_atlas(rock, "whole", 0), None);
    }

    #[test]
    fn a_hull_is_made_of_every_part_of_a_named_shape() {
        let atlas = rock_with(ROCK_SHAPES);
        let rock = atlas.sprite("props/rock").expect("the rock");
        let hull = Hull::from_atlas(rock, "whole", 0).expect("the shape");
        let parts = [("box", 0), ("moss", 1), ("edge", 0)]
            .map(|(name, frame)| Collider::from_atlas(rock, name, frame).expect("the part"));
        assert_eq!(hull.parts(), parts);
        // One part makes a hull too.
        let moss = Hull::from_atlas(rock, "moss", 1).expect("the shape");
        assert_eq!(moss.parts(), [parts[1]]);
        assert_eq!(Hull::from_atlas(rock, "moss", 0), None);
        assert_eq!(Hull::from_atlas(rock, "rock", 0), None);
    }

    #[test]
    fn the_largest_shape_an_atlas_holds_makes_a_hull() {
        // 32 parts of 16 corners each, on a parabola: convex.
        let corners: Vec<String> = (0..16).map(|x| format!("[{x}.0, {}.0]", x * x)).collect();
        let part = format!(r#"{{ "polygon": [{}] }}"#, corners.join(", "));
        let shapes = format!(
            r#"[ {{ "name": "all", "from": 0, "to": 0, "parts": [{}] }} ]"#,
            vec![part; Hull::MAX_PARTS].join(", ")
        );
        let atlas = rock_with(&shapes);
        let rock = atlas.sprite("props/rock").expect("the rock");
        let hull = Hull::from_atlas(rock, "all", 0).expect("the shape");
        assert_eq!(hull.parts().len(), Hull::MAX_PARTS);
        for part in hull.parts() {
            assert!(
                matches!(part.0.shape, Shape::Polygon(polygon) if polygon.points().len() == ConvexPolygon::MAX_POINTS)
            );
        }
    }

    #[test]
    fn a_looped_emitter_loops_on_the_ambience_bus_at_192_with_no_limit() {
        let sound = Handle::new(nadir_core::GenIndex::new(0, std::num::NonZeroU32::MIN));
        let params = PlayParams {
            bus: Bus::Ambience,
            looped: true,
            priority: 192,
            max_instances: u8::MAX,
            ..PlayParams::default()
        };
        assert_eq!(
            AudioEmitter::looped(sound),
            AudioEmitter::new(sound, params)
        );
    }
}
