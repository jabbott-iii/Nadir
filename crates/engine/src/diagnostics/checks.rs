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

//! The engine's checks, which run over the whole world after each tick or
//! each frame. None allocates while it finds nothing.

use std::time::Duration;

use nadir_assets::{AssetServer, LoadState};
use nadir_collision::PathResult;
use nadir_core::{UVec2, Vec2};
use nadir_ecs::{Entity, SparseSet, World};
use nadir_render::Texture;

use super::{AudioSeen, Category, Diagnostics, Severity};
use crate::glue::MOST_PARENTS;
use crate::quote::quoted;
use crate::{
    Animator, Clips, CurrentLevel, EntityGroups, Navigation, Parent, Sprite, Transform, Velocity,
};

/// The longest a tick may take: 4 ms, the budget of a tick of 5,000
/// entities with collision (`docs/00-overview.md`).
pub(super) const TICK_BUDGET: Duration = Duration::from_millis(4);

/// The engine's checks, each the index of its [`Check`](super::Check).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EngineCheck {
    TransformNotFinite,
    VelocityNotFinite,
    OutsideLevel,
    ParentDead,
    ParentLoop,
    ParentChainTooLong,
    PlaceholderShown,
    SpriteWithoutTexture,
    ClipMissing,
    TickOverBudget,
    FrameHitch,
    AudioUnderrun,
    VoiceStolen,
    PathNotFound,
}

/// The engine's checks: each one's name, category and severity, in the
/// order of [`EngineCheck`].
pub(super) const ENGINE_CHECKS: [(EngineCheck, &str, Category, Severity); 14] = [
    (
        EngineCheck::TransformNotFinite,
        "transform_not_finite",
        Category::Runtime,
        Severity::Error,
    ),
    (
        EngineCheck::VelocityNotFinite,
        "velocity_not_finite",
        Category::Runtime,
        Severity::Error,
    ),
    (
        EngineCheck::OutsideLevel,
        "outside_level",
        Category::Runtime,
        Severity::Warn,
    ),
    (
        EngineCheck::ParentDead,
        "parent_dead",
        Category::Hierarchy,
        Severity::Error,
    ),
    (
        EngineCheck::ParentLoop,
        "parent_loop",
        Category::Hierarchy,
        Severity::Error,
    ),
    (
        EngineCheck::ParentChainTooLong,
        "parent_chain_too_long",
        Category::Hierarchy,
        Severity::Error,
    ),
    (
        EngineCheck::PlaceholderShown,
        "placeholder_shown",
        Category::Assets,
        Severity::Error,
    ),
    (
        EngineCheck::SpriteWithoutTexture,
        "sprite_without_texture",
        Category::Assets,
        Severity::Error,
    ),
    (
        EngineCheck::ClipMissing,
        "clip_missing",
        Category::Assets,
        Severity::Error,
    ),
    (
        EngineCheck::TickOverBudget,
        "tick_over_budget",
        Category::Timing,
        Severity::Warn,
    ),
    (
        EngineCheck::FrameHitch,
        "frame_hitch",
        Category::Timing,
        Severity::Warn,
    ),
    (
        EngineCheck::AudioUnderrun,
        "audio_underrun",
        Category::Audio,
        Severity::Warn,
    ),
    (
        EngineCheck::VoiceStolen,
        "voice_stolen",
        Category::Audio,
        Severity::Info,
    ),
    (
        EngineCheck::PathNotFound,
        "path_not_found",
        Category::Paths,
        Severity::Warn,
    ),
];

/// Where an entity's chain of parents goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chain {
    /// To an entity with no parent, within [`MOST_PARENTS`] steps.
    Ends,
    /// Back to an entity already in it.
    Loops,
    /// On past [`MOST_PARENTS`] steps, with no loop among them.
    TooLong,
}

/// Follows `child`'s chain of parents as `nadir::parent_offsets` does, up
/// to [`MOST_PARENTS`] steps, remembering each entity on the way.
fn chain(parents: &SparseSet<Parent>, child: Entity) -> Chain {
    let mut seen = [child; MOST_PARENTS + 2];
    let mut at = child;
    for step in 0..=MOST_PARENTS {
        let Some(parent) = parents.get(at) else {
            return Chain::Ends;
        };
        at = parent.entity;
        if seen[..=step].contains(&at) {
            return Chain::Loops;
        }
        seen[step + 1] = at;
    }
    Chain::TooLong
}

/// Whether every part of `point` is a finite number.
fn finite(point: Vec2) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

/// Whether `point`, finite, is outside a level of `size`, which spans from
/// (0, 0) to its size.
fn outside(point: Vec2, size: UVec2) -> bool {
    point.x < 0.0 || point.y < 0.0 || point.x > size.x as f32 || point.y > size.y as f32
}

/// `time` in milliseconds, for a message.
fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

impl Diagnostics {
    /// The checks that run after each tick, the `tick`-th, which took
    /// `took`.
    pub(super) fn tick_checks(&mut self, world: &World, tick: u64, took: Duration) {
        use EngineCheck::*;
        if self.engine_runs(TickOverBudget) && took > TICK_BUDGET {
            self.found(
                TickOverBudget,
                tick,
                None,
                1,
                format_args!(
                    "the tick took {:.2} ms, over its budget of {:.0} ms",
                    ms(took),
                    ms(TICK_BUDGET)
                ),
            );
        }
        self.transforms(world, tick);
        if self.engine_runs(VelocityNotFinite) {
            for (entity, velocity) in world.read::<Velocity>().iter() {
                if !finite(velocity.0) {
                    let Vec2 { x, y } = velocity.0;
                    self.found(
                        VelocityNotFinite,
                        tick,
                        Some(entity),
                        1,
                        format_args!("its `Velocity` is not finite: ({x}, {y})"),
                    );
                }
            }
        }
        self.hierarchy(world, tick);
        if self.engine_runs(PathNotFound) {
            let navigation = world.resource::<Navigation>();
            for (entity, path) in navigation.paths() {
                if matches!(path, PathResult::NotFound) {
                    self.found(
                        PathNotFound,
                        tick,
                        Some(entity),
                        1,
                        format_args!("no path was found for its last request"),
                    );
                }
            }
        }
    }

    /// `transform_not_finite` and `outside_level`, in one pass over the
    /// transforms.
    fn transforms(&mut self, world: &World, tick: u64) {
        use EngineCheck::*;
        let finite_on = self.engine_runs(TransformNotFinite);
        let current = world.resource::<CurrentLevel>();
        let levels_on = self.engine_runs(OutsideLevel) && !current.all().is_empty();
        if !finite_on && !levels_on {
            return;
        }
        // An entity is checked against the level of its own group.
        let groups = EntityGroups::new(world);
        for (entity, transform) in world.read::<Transform>().iter() {
            let Transform { position, rotation } = *transform;
            if !(finite(position) && rotation.is_finite()) {
                if finite_on {
                    self.found(
                        TransformNotFinite,
                        tick,
                        Some(entity),
                        1,
                        format_args!(
                            "its `Transform` is not finite: position ({}, {}), rotation {rotation}",
                            position.x, position.y
                        ),
                    );
                }
            } else if levels_on
                && let Some(level) = current.in_group(groups.group(entity))
                && let (size, name) = (level.size(), level.name())
                && outside(position, size)
            {
                self.found(
                    OutsideLevel,
                    tick,
                    Some(entity),
                    1,
                    format_args!(
                        "it is at ({}, {}), outside the level `{}`, which spans (0, 0) to ({}, {})",
                        position.x,
                        position.y,
                        quoted(name),
                        size.x,
                        size.y
                    ),
                );
            }
        }
    }

    /// `parent_dead`, `parent_loop` and `parent_chain_too_long`.
    fn hierarchy(&mut self, world: &World, tick: u64) {
        use EngineCheck::*;
        let dead_on = self.engine_runs(ParentDead);
        let chain_on = self.engine_runs(ParentLoop) || self.engine_runs(ParentChainTooLong);
        if !dead_on && !chain_on {
            return;
        }
        let parents = world.read::<Parent>();
        for (child, parent) in parents.iter() {
            if !world.is_alive(parent.entity) {
                if dead_on {
                    self.found(
                        ParentDead,
                        tick,
                        Some(child),
                        1,
                        format_args!("its parent, {:?}, is not alive", parent.entity),
                    );
                }
                continue;
            }
            if !chain_on {
                continue;
            }
            match chain(&parents, child) {
                Chain::Ends => {}
                Chain::Loops => {
                    if self.engine_runs(ParentLoop) {
                        self.found(
                            ParentLoop,
                            tick,
                            Some(child),
                            1,
                            format_args!(
                                "its parents loop: it is left where it is, and so is each \
                                 entity in the loop"
                            ),
                        );
                    }
                }
                Chain::TooLong => {
                    if self.engine_runs(ParentChainTooLong) {
                        self.found(
                            ParentChainTooLong,
                            tick,
                            Some(child),
                            1,
                            format_args!(
                                "it has more than {MOST_PARENTS} parents above it: it is left \
                                 where it is"
                            ),
                        );
                    }
                }
            }
        }
    }

    /// The checks that run after each frame's stages, of a frame `elapsed`
    /// after the last.
    pub(super) fn frame_checks(&mut self, world: &World, elapsed: Duration) {
        use EngineCheck::*;
        let tick = self.ticks;
        if self.engine_runs(FrameHitch) && elapsed > self.hitch {
            self.found(
                FrameHitch,
                tick,
                None,
                1,
                format_args!(
                    "the frame took {:.1} ms, longer than {:.1} ms",
                    ms(elapsed),
                    ms(self.hitch)
                ),
            );
        }
        self.textures(world, tick);
        if self.engine_runs(ClipMissing) {
            let clips = world.resource::<Clips>();
            for (entity, animator) in world.read::<Animator>().iter() {
                if clips.get(animator.clip()).is_none() {
                    self.found(
                        ClipMissing,
                        tick,
                        Some(entity),
                        1,
                        format_args!(
                            "its `Animator` plays {:?}, which is not in `Clips`: it stays where \
                             it is",
                            animator.clip()
                        ),
                    );
                }
            }
        }
        self.audio(world, tick);
    }

    /// `placeholder_shown` and `sprite_without_texture`, in one pass over
    /// the sprites.
    fn textures(&mut self, world: &World, tick: u64) {
        use EngineCheck::*;
        let placeholder_on = self.engine_runs(PlaceholderShown);
        let missing_on = self.engine_runs(SpriteWithoutTexture);
        if !placeholder_on && !missing_on {
            return;
        }
        let server = world.resource::<AssetServer>();
        let textures = server.assets::<Texture>();
        for (entity, sprite) in world.read::<Sprite>().iter() {
            match textures.and_then(|textures| textures.state(sprite.texture)) {
                Some(LoadState::Failed) if placeholder_on => {
                    let path = textures
                        .and_then(|textures| textures.path(sprite.texture))
                        .unwrap_or("");
                    self.found(
                        PlaceholderShown,
                        tick,
                        Some(entity),
                        1,
                        format_args!(
                            "its texture `{}` failed to load: its placeholder shows",
                            quoted(path)
                        ),
                    );
                }
                None if missing_on => {
                    self.found(
                        SpriteWithoutTexture,
                        tick,
                        Some(entity),
                        1,
                        format_args!(
                            "its sprite's texture, {:?}, is neither loaded nor loading: it is \
                             not drawn",
                            sprite.texture
                        ),
                    );
                }
                _ => {}
            }
        }
    }

    /// `audio_underrun` and `voice_stolen`, from the mixer's counters: what
    /// they gained since the last frame.
    fn audio(&mut self, world: &World, tick: u64) {
        use EngineCheck::*;
        let stats = world.resource::<nadir_audio::Audio>().stats();
        let now = AudioSeen {
            underruns: stats.underruns,
            stolen: stats.stolen,
        };
        let Some(seen) = self.audio.replace(now) else {
            return;
        };
        let count =
            |now: u64, seen: u64| u32::try_from(now.saturating_sub(seen)).unwrap_or(u32::MAX);
        let underruns = count(now.underruns, seen.underruns);
        if underruns > 0 && self.engine_runs(AudioUnderrun) {
            self.found(
                AudioUnderrun,
                tick,
                None,
                underruns,
                format_args!("the audio device ran out of sound to play"),
            );
        }
        let stolen = count(now.stolen, seen.stolen);
        if stolen > 0 && self.engine_runs(VoiceStolen) {
            self.found(
                VoiceStolen,
                tick,
                None,
                stolen,
                format_args!(
                    "a sounding voice stopped for a new sound: more sounds played at once than \
                     the mixer has voices for, or than a sound's `max_instances`"
                ),
            );
        }
    }
}
