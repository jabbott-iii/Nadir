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

//! The battle: the stars, the player's ship, and the raiders, who come in
//! waves, each a raider larger than the last, up to six. A wave comes two
//! seconds after the last raider of the one before breaks up; the player's
//! ship comes back at the middle of the arena two and a half seconds
//! after it breaks up. The camera follows the player's ship, and a bar
//! over each ship that has been hit shows what is left of it.
//!
//! Each ship is its prefab, `data/prefabs/ship.jsonc` or `raider.jsonc`,
//! with its turrets and its engine's flame spawned as its children
//! (`Parent`), placed in its own frame, so that they go and turn with it.

use std::f32::consts::{PI, TAU};

use nadir::assets::Scope;
use nadir::log::{error, info};
use nadir::prelude::*;
use nadir::scene::{PrefabLibrary, Transition, TypeRegistry};

use crate::art::{Art, RAIDER, SHIP};
use crate::flight::{ARENA, heading, wrap};
use crate::raiders::Raider;
use crate::weapons::{
    BAR_LAYER, FLAME_LAYER, Flame, Integrity, STAR_LAYER, Side, TURRET_LAYER, Turret,
};

/// How many stars the sky has, over the arena and a margin round it.
pub(crate) const STARS: usize = 900;

/// How far past the arena's edge the stars go, in pixels: as far as the
/// view reaches past it with the camera on a ship at the edge.
const SKY_MARGIN: f32 = 300.0;

/// How far from the player's ship a wave's raiders come in, in pixels.
pub(crate) const WAVE_RADIUS: f32 = 320.0;

/// The most raiders a wave has.
pub(crate) const MOST_RAIDERS: u32 = 6;

/// The ticks from the last raider of a wave breaking up to the next wave.
pub(crate) const WAVE_PAUSE: u32 = 120;

/// The ticks from the player's ship breaking up to its coming back.
pub(crate) const RESPAWN: u32 = 150;

/// How the battle opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opening {
    /// The stars, the player's ship in the middle, facing right, and the
    /// first wave of raiders round it, then a wave after each.
    Battle,
    /// The stars and the player's ship alone, with no waves: for tests
    /// that place the raiders themselves.
    #[cfg(test)]
    Quiet,
}

/// How the battle goes: a resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Battle {
    /// How it opened.
    opening: Opening,
    /// The wave the raiders are on: 0 before the first.
    pub(crate) wave: u32,
    /// The ticks until the next wave, once the raiders are gone.
    next_wave: Option<u32>,
    /// The ticks until the player's ship comes back, once it is gone.
    respawn: Option<u32>,
}

impl Battle {
    /// A battle that opens as `opening` says.
    pub(crate) fn new(opening: Opening) -> Self {
        Self {
            opening,
            wave: 0,
            next_wave: None,
            respawn: None,
        }
    }
}

/// Which ship to spawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The player's.
    Ship,
    /// A raider.
    Raider,
}

impl Kind {
    /// Its prefab.
    fn prefab(self) -> &'static str {
        match self {
            Kind::Ship => SHIP,
            Kind::Raider => RAIDER,
        }
    }

    /// Where its turrets' pivots are, in its own pixels: from its middle,
    /// its nose to +X, as its hull's parts give their points. The player's
    /// are on its wings, and a raider's on its back.
    pub(crate) fn mounts(self) -> &'static [Vec2] {
        const SHIP: [Vec2; 2] = [Vec2::new(-3.0, -7.0), Vec2::new(-3.0, 7.0)];
        const RAIDER: [Vec2; 1] = [Vec2::new(-3.0, 0.0)];
        match self {
            Kind::Ship => &SHIP,
            Kind::Raider => &RAIDER,
        }
    }

    /// Its turrets, each as it is spawned. A raider's fires a slower shot
    /// than the player's, less often, and first a second and a half after
    /// it comes, so that the player has time to fly out of its way.
    pub(crate) fn turret(self) -> Turret {
        match self {
            Kind::Ship => Turret {
                side: Side::Player,
                reach: 280.0,
                turn_rate: 6.0,
                cooldown: 10,
                wait: 0,
                shot_speed: 520.0,
                damage: 4.0,
                sighted_only: false,
            },
            Kind::Raider => Turret {
                side: Side::Raiders,
                reach: 240.0,
                turn_rate: 3.0,
                cooldown: 90,
                wait: 90,
                shot_speed: 300.0,
                damage: 4.0,
                sighted_only: true,
            },
        }
    }

    /// Where its engine's flame is, in its own pixels, and its color.
    fn flame(self) -> (Vec2, Color) {
        match self {
            Kind::Ship => (Vec2::new(-14.0, 0.0), Color::rgb(110, 200, 255)),
            Kind::Raider => (Vec2::new(-11.0, 0.0), Color::rgb(255, 120, 60)),
        }
    }
}

/// As the game enters its first state: spawns the stars and the player's
/// ship, and, in a battle, the first wave.
pub(crate) fn open_battle(world: &World, transition: &Transition) {
    if transition.from.is_some() {
        return;
    }
    let art = *world.resource::<Art>();
    let mut commands = world.commands();
    spawn_stars(&mut commands, &art);
    spawn_ship(world, &mut commands, Kind::Ship, Vec2::ZERO, 0.0);
    let mut battle = world.resource_mut::<Battle>();
    if battle.opening == Opening::Battle {
        battle.wave = 1;
        spawn_wave(world, &mut commands, 1, Vec2::ZERO);
    }
}

/// The stars' widths, in pixels, and how bright each is.
const STAR_SIZES: [(f32, u8); 3] = [(2.0, 150), (3.0, 190), (4.0, 230)];

/// Spawns [`STARS`] stars, from a seeded generator, so that every run has
/// the same sky: each a star sprite, 2 to 4 pixels wide, dimmer the
/// smaller, behind everything.
fn spawn_stars(commands: &mut Commands<'_>, art: &Art) {
    let mut random = Pcg32::new(0x5eed_f1ee7, 1);
    let min = ARENA.min - Vec2::splat(SKY_MARGIN);
    let size = ARENA.max - ARENA.min + Vec2::splat(2.0 * SKY_MARGIN);
    for _ in 0..STARS {
        let at = min + Vec2::new(random.next_f32() * size.x, random.next_f32() * size.y);
        let (width, light) = STAR_SIZES[random.range(0..3u32) as usize];
        let mut star = art.star;
        star.layer = STAR_LAYER;
        star.sort = SortMode::Fixed(0);
        star.size = Vec2::splat(width);
        star.color = Color::rgb(light, light, light.saturating_add(20));
        commands.spawn().with(Transform::at(at)).with(star);
    }
}

/// Spawns a ship of `kind`'s prefab at `position`, turned by `rotation`,
/// with its turrets and its flame as its children, through `commands`:
/// `None`, logged, if its prefab does not make it, which its load at setup
/// leaves for a value that does not fit its type.
pub(crate) fn spawn_ship(
    world: &World,
    commands: &mut Commands<'_>,
    kind: Kind,
    position: Vec2,
    rotation: f32,
) -> Option<Entity> {
    let art = *world.resource::<Art>();
    let library = world.resource::<PrefabLibrary>();
    let registry = world.resource::<TypeRegistry>();
    let source = PrefabLibrary::path(kind.prefab());
    let spawned = nadir::loading_context(world, &source, Scope::Global, |mut cx| {
        library.spawn(kind.prefab(), &[], &registry, commands, &mut cx)
    });
    let ship = match spawned {
        Ok(ship) => ship,
        Err(problem) => {
            error!("a ship cannot be spawned of `{}`: {problem}", kind.prefab());
            return None;
        }
    };
    commands.insert(ship, Transform { position, rotation });
    let mut turret = art.turret;
    turret.layer = TURRET_LAYER;
    for &mount in kind.mounts() {
        commands
            .spawn()
            .with(Transform {
                position: position + mount.rotate(rotation),
                rotation,
            })
            .with(turret)
            .with(Parent {
                entity: ship,
                offset: mount,
                rotation: 0.0,
            })
            .with(kind.turret());
    }
    let (tail, color) = kind.flame();
    let mut flame = art.glow;
    flame.layer = FLAME_LAYER;
    flame.blend = SpriteBlend::Additive;
    flame.color = color;
    commands
        .spawn()
        .with(Transform::at(position + tail.rotate(rotation)))
        .with(flame)
        .with(Parent {
            entity: ship,
            offset: tail,
            rotation: 0.0,
        })
        .with(Flame);
    Some(ship)
}

/// The raiders of wave `wave`: one more than the wave's number, and at
/// least three, up to [`MOST_RAIDERS`].
pub(crate) fn wave_size(wave: u32) -> u32 {
    (wave + 2).min(MOST_RAIDERS)
}

/// Spawns wave `wave`'s raiders, evenly round `center` at [`WAVE_RADIUS`],
/// each held inside the arena and facing `center`, every other one
/// circling the other way; each wave turned a little from the last.
fn spawn_wave(world: &World, commands: &mut Commands<'_>, wave: u32, center: Vec2) {
    let count = wave_size(wave);
    let inside = Rect::new(ARENA.min + Vec2::splat(40.0), ARENA.max - Vec2::splat(40.0));
    for k in 0..count {
        let angle = wrap(k as f32 * TAU / count as f32 + wave as f32 * 0.9 - PI);
        let at = (center + heading(angle) * WAVE_RADIUS).clamp(inside.min, inside.max);
        // Facing the ring's middle: half a turn from the way out. One the
        // arena's edge moved faces where the middle would be from its place
        // on the ring.
        let facing = wrap(angle + PI);
        if let Some(raider) = spawn_ship(world, commands, Kind::Raider, at, facing) {
            let orbit = if k % 2 == 0 { 1.0 } else { -1.0 };
            commands.insert(raider, Raider { orbit });
        }
    }
    info!("wave {wave}: {count} raiders");
}

/// The battle's tick, last: once the raiders are all gone, sends the next
/// wave after [`WAVE_PAUSE`] ticks, round the player's ship or the middle;
/// once the player's ship is gone, brings it back after [`RESPAWN`] ticks.
/// A ship broken up this tick is gone the next.
pub(crate) fn run_battle(world: &World, _tick: &Tick) {
    let mut battle = world.resource_mut::<Battle>();
    let raiders = world.read::<Raider>().len();
    let player = world.read::<Player>().entities().first().copied();
    let mut commands = world.commands();
    if battle.opening == Opening::Battle && raiders == 0 {
        match battle.next_wave {
            None => battle.next_wave = Some(WAVE_PAUSE),
            Some(0) => {
                battle.next_wave = None;
                battle.wave += 1;
                let center = player
                    .and_then(|ship| world.read::<Transform>().get(ship).map(|at| at.position))
                    .unwrap_or(Vec2::ZERO);
                spawn_wave(world, &mut commands, battle.wave, center);
            }
            Some(ticks) => battle.next_wave = Some(ticks - 1),
        }
    }
    if player.is_none() {
        match battle.respawn {
            None => battle.respawn = Some(RESPAWN),
            Some(0) => {
                battle.respawn = None;
                spawn_ship(world, &mut commands, Kind::Ship, Vec2::ZERO, 0.0);
            }
            Some(ticks) => battle.respawn = Some(ticks - 1),
        }
    }
}

/// The space round the battle, the clear color.
const SPACE: Color = Color::rgb(6, 8, 18);

/// Where this frame draws `entity`: `alpha` of the way from where it was
/// at the start of the last tick to where that tick left it.
fn drawn_position(world: &World, entity: Entity, alpha: f32) -> Option<Vec2> {
    let current = world.read::<Transform>().get(entity)?.position;
    let previous = world.read::<PrevTransform>().get(entity).copied();
    Some(previous.map_or(current, |previous| previous.0.position.lerp(current, alpha)))
}

/// Centers the view on the player's ship, where this frame draws it, and
/// clears to space. With the ship gone, the view stays where it was.
pub(crate) fn follow_camera(world: &World, frame: &Frame) {
    let player = world.read::<Player>().entities().first().copied();
    let mut out = world.resource_mut::<RenderFrame>();
    out.clear = SPACE;
    if let Some(position) = player.and_then(|player| drawn_position(world, player, frame.alpha)) {
        out.camera.position = position;
    }
}

/// How wide a ship's bar is, and how far above its middle, in pixels.
const BAR_WIDTH: f32 = 20.0;
const BAR_ABOVE: f32 = 18.0;

/// Draws a bar over each ship that has been hit, where this frame draws
/// it: what is left of its integrity, green over dark, red below a third.
pub(crate) fn draw_bars(world: &World, frame: &Frame) {
    let art = world.resource::<Art>();
    let integrities = world.read::<Integrity>();
    let mut out = world.resource_mut::<RenderFrame>();
    let mut bar = art.white;
    bar.layer = BAR_LAYER;
    bar.sort = SortMode::Fixed(0);
    bar.pivot = Vec2::new(0.0, 0.5);
    for (ship, integrity) in integrities.iter() {
        if integrity.points >= integrity.max || integrity.max <= 0.0 {
            continue;
        }
        let Some(at) = drawn_position(world, ship, frame.alpha) else {
            continue;
        };
        let left = at + Vec2::new(-BAR_WIDTH / 2.0, -BAR_ABOVE);
        let share = (integrity.points / integrity.max).clamp(0.0, 1.0);
        bar.size = Vec2::new(BAR_WIDTH, 2.0);
        bar.color = Color::rgba(30, 30, 40, 200);
        out.sprites.push(bar.draw(left));
        bar.size = Vec2::new(BAR_WIDTH * share, 2.0);
        bar.sort = SortMode::Fixed(1);
        bar.color = if share < 1.0 / 3.0 {
            Color::rgb(240, 70, 60)
        } else {
            Color::rgb(90, 230, 110)
        };
        out.sprites.push(bar.draw(left));
        bar.sort = SortMode::Fixed(0);
    }
}
