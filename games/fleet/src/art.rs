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
//! draws itself, the particle emitters of its hits and explosions, and the
//! prefabs of its two ships, whose own sprites and hulls `make_sprites.py`
//! wrote.

use std::error::Error;

use nadir::assets::{Asset, Scope};
use nadir::log::warn;
use nadir::prelude::*;
use nadir::scene::{PrefabLibrary, TypeRegistry};

use crate::loadout::Item;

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

/// The prefabs of the ships: the player's and a raider's.
pub(crate) const SHIP: &str = "ship";
pub(crate) const RAIDER: &str = "raider";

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
    /// The icon of each item the ship carries, 16 × 16, in the order of
    /// [`Item::ALL`].
    pub(crate) items: [Sprite; Item::ALL.len()],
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
    /// Loads the atlas from the cooked assets, now, its pages in the
    /// background, with its sprites' clips, which the particles show
    /// ([`Clips::add_atlas`]); the particle emitters; the sounds; and the
    /// ships' prefabs.
    ///
    /// # Errors
    ///
    /// If the atlas, an emitter or a prefab is not there, or the atlas is
    /// not `games/fleet/assets/` as it is now cooked: the error says to cook
    /// the assets. A sound that does not load is logged, and the game goes
    /// on without it.
    pub(crate) fn load(app: &App) -> Result<Self, Box<dyn Error>> {
        let world = app.world();
        let mut server = world.resource_mut::<AssetServer>();
        let atlas = server
            .load_now::<Atlas>(ATLAS, &mut FinalizeCtx::new())
            .map_err(|error| {
                format!("the sprites, `{ATLAS}`, cannot be loaded: {error}; {COOK}")
            })?;
        let atlas = server.get(atlas).cloned().ok_or("the atlas did not load")?;
        let pages = atlas.load_pages(&mut server, Scope::Global);
        world
            .resource_mut::<Clips>()
            .add_atlas(&atlas, &pages)
            .map_err(|error| format!("the clips of `{ATLAS}` cannot be made: {error}; {COOK}"))?;
        let mut emitter = |path: &str| -> Result<Handle<Emitter>, String> {
            server
                .load_now::<Emitter>(path, &mut FinalizeCtx::new())
                .map_err(|error| format!("the emitter `{path}` cannot be loaded: {error}; {COOK}"))
        };
        let (spark, shield_hit) = (emitter(SPARK)?, emitter(SHIELD_HIT)?);
        let (explosion, debris) = (emitter(EXPLOSION)?, emitter(DEBRIS)?);
        let sprite = |name: &str| -> Result<Sprite, String> {
            let stale = || format!("`{ATLAS}` has no sprite `{name}`; {COOK}");
            let sprite = atlas.sprite(name).ok_or_else(stale)?;
            let frame = sprite.frame(0).ok_or_else(stale)?;
            let texture = *pages.get(frame.page()).ok_or_else(stale)?;
            Sprite::from_atlas(texture, sprite, 0).ok_or_else(stale)
        };
        let white = sprite("sprites/white")?;
        let mut items = [white; Item::ALL.len()];
        for (icon, item) in items.iter_mut().zip(Item::ALL) {
            *icon = sprite(item.sprite())?;
        }
        let art = Self {
            turret: sprite("sprites/turret")?,
            shot: sprite("sprites/shot")?,
            glow: sprite("sprites/glow")?,
            beam: sprite("sprites/beam")?,
            star: sprite("sprites/star")?,
            white,
            items,
            spark,
            shield_hit,
            explosion,
            debris,
            shot_sound: sound(&mut server, SHOT, "the turrets fire in silence"),
            hit_sound: sound(&mut server, HIT, "hits are silent"),
            boom_sound: sound(&mut server, BOOM, "ships break up in silence"),
        };
        let registry = world.resource::<TypeRegistry>();
        let mut prefabs = world.resource_mut::<PrefabLibrary>();
        for name in [SHIP, RAIDER] {
            prefabs
                .load(&mut server, &registry, name, Scope::Global)
                .map_err(|error| {
                    format!("the prefab `{name}` cannot be loaded: {error}; {COOK}")
                })?;
        }
        Ok(art)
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
