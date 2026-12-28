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

//! The game's art and sounds, from its cooked assets: the sprites the game
//! draws itself, and the particle emitters of its hits and explosions. The
//! ships' own sprites, and the items' icons, are named by the game's tables
//! (`tables.rs`), which finds them on the same [`Sheet`].

use std::error::Error;

use nadir::assets::{Asset, Scope};
use nadir::log::warn;
use nadir::prelude::*;

/// What to do when the cooked assets are missing or stale.
pub(crate) const COOK: &str =
    "run `cargo xtask cook` to cook `games/fleet/assets/` into `target/cooked-fleet`";

/// The cooked atlas of `games/fleet/assets/sprites/`.
const ATLAS: &str = "atlas/sprites.kbj";

/// The cooked sounds of `games/fleet/assets/audio/sfx/`.
const SHOT: &str = "audio/sfx/shot.kpcm";
const HIT: &str = "audio/sfx/hit.kpcm";
const BOOM: &str = "audio/sfx/boom.kpcm";

/// The cooked particle emitters of `games/fleet/assets/data/particles/`.
const SPARK: &str = "data/particles/spark.kbj";
const SHIELD_HIT: &str = "data/particles/shield.kbj";
const EXPLOSION: &str = "data/particles/explosion.kbj";
const DEBRIS: &str = "data/particles/debris.kbj";

/// The atlas of the game's sprites, and the textures of its pages. Under
/// `dev`, a resource too: the atlas that the game's tables were last made
/// with (`follow_tables`).
pub(crate) struct Sheet {
    #[cfg(feature = "dev")]
    handle: Handle<Atlas>,
    atlas: Atlas,
    pages: Vec<Handle<Texture>>,
}

impl Sheet {
    /// Loads the atlas from the cooked assets, now, and its pages in the
    /// background.
    ///
    /// # Errors
    ///
    /// If the atlas is not there, or cannot be read: the error says to cook
    /// the assets.
    pub(crate) fn load(server: &mut AssetServer) -> Result<Self, String> {
        let handle = server
            .load_now::<Atlas>(ATLAS, &mut FinalizeCtx::new())
            .map_err(|error| {
                format!("the sprites, `{ATLAS}`, cannot be loaded: {error}; {COOK}")
            })?;
        let atlas = server.get(handle).cloned();
        let atlas = atlas.ok_or("the atlas did not load")?;
        let pages = atlas.load_pages(server, Scope::Global);
        Ok(Self {
            #[cfg(feature = "dev")]
            handle,
            atlas,
            pages,
        })
    }

    /// Whether the atlas was read again since, and is another one now.
    #[cfg(feature = "dev")]
    pub(crate) fn is_stale(&self, server: &AssetServer) -> bool {
        let atlas = server.get(self.handle);
        atlas.is_some_and(|atlas| *atlas != self.atlas)
    }

    /// The sprite `name`, with the points and the shapes of its sidecar.
    ///
    /// # Errors
    ///
    /// If the atlas has none of that name: the error says to cook the assets.
    pub(crate) fn find(&self, name: &str) -> Result<&AtlasSprite, String> {
        let sprite = self.atlas.sprite(name);
        sprite.ok_or_else(|| format!("`{ATLAS}` has no sprite `{name}`; {COOK}"))
    }

    /// The first frame of the sprite `name`, to draw, placed by its pivot.
    ///
    /// # Errors
    ///
    /// As [`Sheet::find`], or if it is a tile set, which has no frames.
    pub(crate) fn sprite(&self, name: &str) -> Result<Sprite, String> {
        let sprite = self.find(name)?;
        let frame = sprite.frame(0);
        let texture = frame.and_then(|frame| self.pages.get(frame.page()));
        texture
            .and_then(|&texture| Sprite::from_atlas(texture, sprite, 0))
            .ok_or_else(|| format!("`{name}`, in `{ATLAS}`, is not a sprite to draw; {COOK}"))
    }
}

/// The sprites the game draws of its own, each in its atlas page's texture
/// and placed by its pivot; the particle emitters it bursts; and its
/// sounds, each unless it did not load. A resource.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Art {
    /// A turret: a base round its pivot, and a barrel to +X.
    pub(crate) turret: Sprite,
    /// A bolt, 8 × 2, its pivot in its middle, to +X.
    pub(crate) shot: Sprite,
    /// A soft round glow, 16 × 16, round its middle: the flames, and the
    /// texture of the trails and the shields.
    pub(crate) glow: Sprite,
    /// A beam's texture, 16 × 6, which repeats along it.
    pub(crate) beam: Sprite,
    /// A star, 4 × 4.
    pub(crate) star: Sprite,
    /// A white pixel.
    pub(crate) white: Sprite,
    /// The sparks of a hit on a hull, back the way the hit came.
    pub(crate) spark: Handle<Emitter>,
    /// The splash of a hit on a shield, back the way the hit came.
    pub(crate) shield_hit: Handle<Emitter>,
    /// The fire of a ship breaking up, and its embers, all round it.
    pub(crate) explosion: Handle<Emitter>,
    pub(crate) debris: Handle<Emitter>,
    /// A turret's shot, a shot meeting a hull, and a ship breaking up.
    pub(crate) shot_sound: Option<Handle<Sound>>,
    pub(crate) hit_sound: Option<Handle<Sound>>,
    pub(crate) boom_sound: Option<Handle<Sound>>,
}

impl Art {
    /// Finds its sprites on `sheet`, and adds the sheet's clips to the
    /// app's, which the particles show ([`Clips::add_atlas`]); and loads the
    /// particle emitters and the sounds.
    ///
    /// # Errors
    ///
    /// If an emitter is not there, or the atlas is not
    /// `games/fleet/assets/` as it is now cooked: the error says to cook the
    /// assets. A sound that does not load is logged, and the game goes on
    /// without it.
    pub(crate) fn load(app: &App, sheet: &Sheet) -> Result<Self, Box<dyn Error>> {
        let world = app.world();
        world
            .resource_mut::<Clips>()
            .add_atlas(&sheet.atlas, &sheet.pages)
            .map_err(|error| format!("the clips of `{ATLAS}` cannot be made: {error}; {COOK}"))?;
        let mut server = world.resource_mut::<AssetServer>();
        let mut emitter = |path: &str| -> Result<Handle<Emitter>, String> {
            server
                .load_now::<Emitter>(path, &mut FinalizeCtx::new())
                .map_err(|error| format!("the emitter `{path}` cannot be loaded: {error}; {COOK}"))
        };
        let (spark, shield_hit) = (emitter(SPARK)?, emitter(SHIELD_HIT)?);
        let (explosion, debris) = (emitter(EXPLOSION)?, emitter(DEBRIS)?);
        Ok(Self {
            turret: sheet.sprite("sprites/turret")?,
            shot: sheet.sprite("sprites/shot")?,
            glow: sheet.sprite("sprites/glow")?,
            beam: sheet.sprite("sprites/beam")?,
            star: sheet.sprite("sprites/star")?,
            white: sheet.sprite("sprites/white")?,
            spark,
            shield_hit,
            explosion,
            debris,
            shot_sound: sound(&mut server, SHOT, "the turrets fire in silence"),
            hit_sound: sound(&mut server, HIT, "hits are silent"),
            boom_sound: sound(&mut server, BOOM, "ships break up in silence"),
        })
    }
}

/// Loads the cooked sound at `path` now, so that it can play from the first
/// tick. One that does not load is logged, with what is `without` it.
fn sound<T: Asset>(server: &mut AssetServer, path: &str, without: &str) -> Option<Handle<T>> {
    match server.load_now(path, &mut FinalizeCtx::new()) {
        Ok(sound) => Some(sound),
        Err(error) => {
            warn!("`{path}` cannot be loaded: {error}; {without}; {COOK}");
            None
        }
    }
}
