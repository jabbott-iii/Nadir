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
//! waves, each a raider larger than the last, up to six, flying in a V
//! (`raiders.rs`). A wave comes two seconds after the last raider of the
//! one before breaks up; the player's ship comes back at the middle of the
//! arena two and a half seconds after it breaks up. Both waits are timers
//! of the engine's ([`Next`]; `Timers`, ADR-0121). The camera follows the
//! player's ship, and a bar over each ship that has been hit shows what is
//! left of it.
//!
//! Each ship is its prefab, `data/prefabs/ship.jsonc` or `raider.jsonc`,
//! with its turrets and its engine's flame spawned as its children
//! (`Parent`), placed in its own frame, so that they go and turn with it.
//! Its flame leaves its trail (`Trail`, ADR-0125), and a raider steers
//! (`Steering`, ADR-0126).

use std::f32::consts::PI;

use nadir::assets::Scope;
use nadir::log::{error, info};
use nadir::prelude::*;
use nadir::render::StripDraw;
use nadir::scene::{PrefabLibrary, Transition, TypeRegistry};

use crate::art::{Art, RAIDER, SHIP};
use crate::flight::{ARENA, heading, wrap};
use crate::raiders::{CLEARANCE, Raider, Way, v_slot};
use crate::weapons::{
    BAR_LAYER, FLAME_LAYER, Flame, Integrity, Reload, STAR_LAYER, Side, TURRET_LAYER, Turret,
};

/// How many stars the sky has, over the arena and a margin round it.
pub(crate) const STARS: usize = 900;

/// How far past the arena's edge the stars go, in pixels: as far as the
/// view reaches past it with the camera on a ship at the edge.
const SKY_MARGIN: f32 = 300.0;

/// How far from the player's ship a wave's leader comes in, in pixels.
pub(crate) const WAVE_RADIUS: f32 = 520.0;

/// The most raiders a wave has.
pub(crate) const MOST_RAIDERS: u32 = 6;

/// The ticks from the last raider of a wave breaking up to the next wave.
pub(crate) const WAVE_PAUSE: u64 = 120;

/// The ticks from the player's ship breaking up to its coming back.
pub(crate) const RESPAWN: u64 = 150;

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
    /// Whether the next wave's timer waits, once the raiders are gone.
    wave_due: bool,
    /// Whether the player's ship's timer waits, once it is gone.
    return_due: bool,
}

impl Battle {
    /// A battle that opens as `opening` says.
    pub(crate) fn new(opening: Opening) -> Self {
        Self {
            opening,
            wave: 0,
            wave_due: false,
            return_due: false,
        }
    }
}

nadir::scene::reflect_enum! {
    /// What the battle waits for: a timer's key (`Timers`, ADR-0121).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) enum Next {
        /// The next wave, once the raiders are gone.
        #[default]
        Wave,
        /// The player's ship's return, once it is gone.
        Return,
    }
}

impl TimerKey for Next {}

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

    /// Its turrets, each as it is spawned, before its [`Kind::grace`]. A
    /// raider's fires a slower shot than the player's, and less often.
    pub(crate) fn turret(self) -> Turret {
        match self {
            Kind::Ship => Turret {
                side: Side::Player,
                reach: 280.0,
                turn_rate: 6.0,
                cooldown: 10,
                cooling: false,
                shot_speed: 520.0,
                damage: 4.0,
                sighted_only: false,
            },
            Kind::Raider => Turret {
                side: Side::Raiders,
                reach: 240.0,
                turn_rate: 3.0,
                cooldown: 90,
                cooling: false,
                shot_speed: 300.0,
                damage: 4.0,
                sighted_only: true,
            },
        }
    }

    /// The ticks after it comes before its turrets may first fire: none for
    /// the player's, and a second and a half for a raider's, so that the
    /// player has time to fly out of its way.
    pub(crate) fn grace(self) -> u64 {
        match self {
            Kind::Ship => 0,
            Kind::Raider => 90,
        }
    }

    /// Its trail: how many ticks long, and how wide at its flame, in
    /// pixels.
    fn trail(self) -> (u32, f32) {
        match self {
            Kind::Ship => (30, 5.0),
            Kind::Raider => (20, 4.0),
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
///
/// Its turrets cool for its [`Kind::grace`] first, on their [`Reload`]
/// timers. Its flame leaves a trail: a strip of the glow's right half,
/// brightest at the flame, drawn added under the hulls, in the flame's
/// color, which `burn_flames` dims with the thrust. A raider steers, round
/// the other hulls ([`CLEARANCE`]).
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
    if kind == Kind::Raider {
        commands.insert(ship, Steering::new(CLEARANCE));
    }
    let mut turret = art.turret;
    turret.layer = TURRET_LAYER;
    let grace = kind.grace();
    let mut timers = world.resource_mut::<Timers>();
    for &mount in kind.mounts() {
        let mounted = commands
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
            .with(Turret {
                cooling: grace > 0,
                ..kind.turret()
            });
        if grace > 0 {
            let turret = Some(mounted.id());
            timers.schedule_in(grace, Reload { turret });
        }
    }
    let (tail, color) = kind.flame();
    let mut flame = art.glow;
    flame.layer = FLAME_LAYER;
    flame.blend = SpriteBlend::Additive;
    flame.color = color;
    let mut draw = StripDraw::new(art.glow.texture);
    let middle = (art.glow.uv.min.x + art.glow.uv.max.x) * 0.5;
    draw.uv = Rect::new(Vec2::new(middle, art.glow.uv.min.y), art.glow.uv.max);
    draw.layer = FLAME_LAYER;
    draw.blend = SpriteBlend::Additive;
    let (ticks, width) = kind.trail();
    commands
        .spawn()
        .with(Transform::at(position + tail.rotate(rotation)))
        .with(flame)
        .with(Parent {
            entity: ship,
            offset: tail,
            rotation: 0.0,
        })
        .with(Flame)
        .with(Trail::new(draw, ticks, width, color));
    Some(ship)
}

/// The raiders of wave `wave`: one more than the wave's number, and at
/// least three, up to [`MOST_RAIDERS`].
pub(crate) fn wave_size(wave: u32) -> u32 {
    (wave + 2).min(MOST_RAIDERS)
}

/// Where wave `wave` comes from: the way from the player's ship to its
/// leader, in radians, each wave turned a little from the last.
pub(crate) fn wave_bearing(wave: u32) -> f32 {
    wrap(wave as f32 * 0.9 - PI)
}

/// Spawns wave `wave`'s raiders in a V, holding formation: its leader
/// [`WAVE_RADIUS`] from `center` toward [`wave_bearing`], facing `center`,
/// and the others in their slots behind it ([`v_slot`]), each held inside
/// the arena; every other one circles the other way once the wave breaks
/// off. One the arena's edge moved faces where `center` would be from its
/// place in the V.
fn spawn_wave(world: &World, commands: &mut Commands<'_>, wave: u32, center: Vec2) {
    let count = wave_size(wave);
    let inside = Rect::new(ARENA.min + Vec2::splat(40.0), ARENA.max - Vec2::splat(40.0));
    let bearing = wave_bearing(wave);
    let lead = center + heading(bearing) * WAVE_RADIUS;
    let facing = wrap(bearing + PI);
    let mut leader = None;
    for k in 0..count {
        let slot = v_slot(k);
        let at = (lead + slot.rotate(facing)).clamp(inside.min, inside.max);
        let Some(raider) = spawn_ship(world, commands, Kind::Raider, at, facing) else {
            continue;
        };
        let way = if k % 2 == 0 {
            Way::Clockwise
        } else {
            Way::Counterclockwise
        };
        let mind = Raider {
            way,
            leader,
            slot,
            formed: true,
        };
        commands.insert(raider, mind);
        leader = leader.or(Some(raider));
    }
    info!("wave {wave}: {count} raiders");
}

/// The battle's tick, last: once the raiders are all gone, sets the next
/// wave's timer, [`WAVE_PAUSE`] ticks on; once the player's ship is gone,
/// sets its return's, [`RESPAWN`] ticks on ([`Next`]). As each fires, it
/// sends the wave, round the player's ship or the middle, or brings the
/// ship back to the middle. A ship broken up this tick is gone by this
/// stage, so its wait starts the tick it breaks up.
pub(crate) fn run_battle(world: &World, _tick: &Tick) {
    let mut battle = world.resource_mut::<Battle>();
    let mut timers = world.resource_mut::<Timers>();
    let fired = world.resource::<Events<TimerFired<Next>>>();
    let raiders = world.read::<Raider>().len();
    let player = world.read::<Player>().entities().first().copied();
    let mut commands = world.commands();
    // The timers first, so that the tick a wave or the ship comes, which
    // the world does not hold until the commands are applied, sets none.
    if battle.opening == Opening::Battle && raiders == 0 && !battle.wave_due {
        battle.wave_due = true;
        timers.schedule_in(WAVE_PAUSE, Next::Wave);
    }
    if player.is_none() && !battle.return_due {
        battle.return_due = true;
        timers.schedule_in(RESPAWN, Next::Return);
    }
    drop(timers);
    for fired in fired.tick_events() {
        match fired.key {
            Next::Wave => {
                battle.wave_due = false;
                battle.wave += 1;
                let center = player
                    .and_then(|ship| world.read::<Transform>().get(ship).map(|at| at.position))
                    .unwrap_or(Vec2::ZERO);
                spawn_wave(world, &mut commands, battle.wave, center);
            }
            Next::Return => {
                battle.return_due = false;
                spawn_ship(world, &mut commands, Kind::Ship, Vec2::ZERO, 0.0);
            }
        }
    }
}

/// The space round the battle, the clear color.
const SPACE: Color = Color::rgb(6, 8, 18);

/// Where this frame draws `entity`, and how it is turned: `alpha` of the
/// way from where it was at the start of the last tick to where that tick
/// left it, turned the shorter way between.
pub(crate) fn drawn(world: &World, entity: Entity, alpha: f32) -> Option<Transform> {
    let current = *world.read::<Transform>().get(entity)?;
    let Some(previous) = world.read::<PrevTransform>().get(entity).map(|it| it.0) else {
        return Some(current);
    };
    Some(Transform {
        position: previous.position.lerp(current.position, alpha),
        rotation: previous.rotation + wrap(current.rotation - previous.rotation) * alpha,
    })
}

/// Where this frame draws `entity` ([`drawn`]).
fn drawn_position(world: &World, entity: Entity, alpha: f32) -> Option<Vec2> {
    drawn(world, entity, alpha).map(|placed| placed.position)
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
