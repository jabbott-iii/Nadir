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

//! Fleet, the second game: a game of ships in space, which pulls in what
//! the engine needs for such games (`docs/space-fleet-games.md`, roadmap
//! M14 to M21, ADR-0104). Its name is a working title (ADR-0120).
//!
//! The player flies a ship by hand among the stars: W or the up arrow
//! thrusts ahead, S or the down arrow astern, at half the thrust, and A
//! and D, or the left and right arrows, turn it to port and to starboard;
//! a gamepad's left stick does both. The ship turns at its turn rate, goes
//! no faster than its top speed, and drifts to a stop by its damping
//! (`flight.rs`). Its two turrets turn with it, and within it toward the
//! nearest raider in their reach; Space, the pad's `A` or the left mouse
//! button fires them. Each shot glows, and meets a hull's outline, the
//! convex parts of its prefab's hull, not a circle round it (`weapons.rs`).
//!
//! Raiders come in waves: three at first, one more each wave, up to six
//! (`battle.rs`). Each closes in on the player's ship, circles it, keeps
//! clear of the others, and fires with the ship in its turret's sights
//! (`raiders.rs`). A ship whose integrity runs out breaks up in a burst of
//! light; the player's comes back in the middle of the arena. A bar over
//! each ship that has been hit shows what is left of it.
//!
//! - `--fps N`: at most `N` frames a second; 0 for no limit (default 60)
//! - `--no-vsync`: do not wait for the display's refresh
//! - `--record FILE`: records the input, tick after tick, into a replay,
//!   hashing the world each frame, which slows the frames (`replay.rs`)
//! - `--replay FILE`: plays a replay in place of the keys, then lets them
//!   take over
//! - `--headless`, with `--replay`: plays it with no window and no sound,
//!   as fast as it runs, then quits
//!
//! The sprites, the hulls' prefabs and the sounds are cooked from
//! `games/fleet/assets/`, which `make_sprites.py` and `make_sounds.py`,
//! beside `src/`, made, by `cargo xtask cook` into `target/cooked-fleet`
//! (ADR-0120). They are read from `assets` beside the executable, or else
//! from there: without `dev`, from the cook's pack, `game.kpak`; with it,
//! from the loose files.
//!
//! With `dev` (`cargo run -p fleet --features dev`), F1 shows the engine's
//! stats, among them how many sprites the view culled, and F4's window
//! has the overlay `headings`: where each ship faces, where a raider
//! wishes it faced, and its course (`flight.rs`).

mod art;
mod battle;
mod flight;
mod raiders;
mod replay;
mod weapons;

use std::env;
use std::error::Error;
use std::path::PathBuf;

use nadir::cli::Args;
use nadir::log::info;
use nadir::prelude::*;

use crate::art::Art;
use crate::battle::{Battle, Opening};
use crate::flight::{Flight, Helm};
use crate::raiders::Raider;
use crate::weapons::{Fade, Flame, Hit, Integrity, LAYERS, Shot, Turret};

fn main() -> Result<(), Box<dyn Error>> {
    let options = Options::parse(Args::from_env())?;
    let config = Config {
        title: "Fleet".into(),
        game: "Fleet".into(),
        frame_rate_limit: Some(options.fps.unwrap_or(60)),
        vsync: options.vsync,
        assets: assets(),
        ..Config::default()
    };
    if options.headless {
        info!("fleet: a replay with no window");
    } else {
        info!(
            "fleet: at most {} frames a second, vsync {}",
            config
                .frame_rate_limit
                .filter(|&fps| fps > 0)
                .map_or("unlimited".to_string(), |fps| fps.to_string()),
            if options.vsync { "on" } else { "off" }
        );
    }
    let mut app = game(App::new(config), Opening::Battle)?;
    let mut recording = None;
    if let Some(path) = &options.record {
        let (recorded, session) = replay::record(app, path)?;
        app = recorded;
        recording = Some(session);
    }
    if let Some(path) = &options.replay {
        app = replay::play(app, path)?;
    }
    let result = if options.headless {
        replay::headless(app).map(|_| ())
    } else {
        app.run().map_err(Into::into)
    };
    if let Some(recording) = recording {
        recording.report();
    }
    result
}

/// The cooked assets: `assets` beside the executable, or else the
/// workspace's `target/cooked-fleet`, where `cargo xtask cook` puts them
/// (ADR-0120).
fn assets() -> PathBuf {
    let beside = env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("assets")));
    match beside {
        Some(dir) if dir.is_dir() => dir,
        _ => COOKED.into(),
    }
}

/// The workspace's cooked assets of the game.
const COOKED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/cooked-fleet");

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
struct Options {
    fps: Option<u32>,
    vsync: bool,
    record: Option<PathBuf>,
    replay: Option<PathBuf>,
    headless: bool,
}

impl Options {
    /// Reads the options from `args`.
    ///
    /// # Errors
    ///
    /// If an option's value is missing or wrong, an argument is left over,
    /// or two options do not go together.
    fn parse(mut args: Args) -> Result<Self, Box<dyn Error>> {
        let fps: Option<u32> = args.parsed("--fps")?;
        let vsync = !args.flag("--no-vsync");
        let record = args.value("--record")?.map(PathBuf::from);
        let replay = args.value("--replay")?.map(PathBuf::from);
        let headless = args.flag("--headless");
        if let Some(extra) = args.finish()?.first() {
            return Err(format!("unexpected argument `{extra}`").into());
        }
        if record.is_some() && replay.is_some() {
            return Err("`--record` and `--replay` do not go together".into());
        }
        if headless && replay.is_none() {
            return Err("`--headless` plays a replay: give one with `--replay FILE`".into());
        }
        if headless && (fps.is_some() || !vsync) {
            return Err("`--headless` draws no frames: leave out `--fps` and `--no-vsync`".into());
        }
        Ok(Self {
            fps,
            vsync,
            record,
            replay,
            headless,
        })
    }
}

/// What the player does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// Thrust ahead: W, the up arrow, or a gamepad's left stick up.
    Ahead,
    /// Thrust astern: S, the down arrow, or the left stick down.
    Astern,
    /// Turn to port, counterclockwise: A, the left arrow, or the left
    /// stick left.
    Port,
    /// Turn to starboard, clockwise: D, the right arrow, or the left stick
    /// right.
    Starboard,
    /// Fire the turrets: Space, the pad's `A` (the bottom face button), or
    /// the left mouse button.
    Fire,
}

impl ActionSet for Act {
    const ALL: &'static [Self] = &[
        Act::Ahead,
        Act::Astern,
        Act::Port,
        Act::Starboard,
        Act::Fire,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn name(self) -> &'static str {
        ["ahead", "astern", "port", "starboard", "fire"][self as usize]
    }

    fn kind(self) -> ActionKind {
        match self {
            Act::Ahead | Act::Astern | Act::Port | Act::Starboard => ActionKind::Axis1,
            Act::Fire => ActionKind::Button,
        }
    }
}

/// The game's bindings.
///
/// # Errors
///
/// None: every binding fits its action. It returns the error a binding
/// that did not fit would give.
fn actions() -> Result<ActionMap<Act>, nadir::input::InputError> {
    let mut map = ActionMap::<Act>::new()?;
    let (negative, positive) = (AxisSign::Negative, AxisSign::Positive);
    let helm = [
        (Act::Ahead, Key::W, Key::Up, GamepadAxis::LeftY, negative),
        (Act::Astern, Key::S, Key::Down, GamepadAxis::LeftY, positive),
        (Act::Port, Key::A, Key::Left, GamepadAxis::LeftX, negative),
        (
            Act::Starboard,
            Key::D,
            Key::Right,
            GamepadAxis::LeftX,
            positive,
        ),
    ];
    for (action, letter, arrow, axis, sign) in helm {
        map.bind(action, 0, Binding::Key(letter))?;
        map.bind(action, 1, Binding::Key(arrow))?;
        map.bind(action, 2, Binding::PadAxis { axis, sign })?;
    }
    map.bind(Act::Fire, 0, Binding::Key(Key::Space))?;
    map.bind(Act::Fire, 1, Binding::PadButton(GamepadButton::A))?;
    map.bind(Act::Fire, 2, Binding::MouseButton(MouseButton::Left))?;
    Ok(map)
}

/// Sets the game up in `app`: its collision layers, its components, its
/// art and prefabs, its actions, and its systems, in the game from the
/// first frame, which opens the battle as `opening` says.
///
/// A tick steers the ships (`Gameplay`), then, after the engine's movement
/// and its children's offsets (`PostMovement`), flies the shots against
/// the hulls where the tick left them, takes the hits, and aims and fires
/// the turrets; last (`Cleanup`), it fades the glows and runs the waves.
///
/// # Errors
///
/// If the cooked assets cannot be loaded ([`Art::load`]), or the action
/// map cannot be made.
fn game(app: App, opening: Opening) -> Result<App, Box<dyn Error>> {
    // The prefabs' components must be known before the prefabs load.
    let app = app
        .collision_layers(&LAYERS)
        .register_component::<Flight>()
        .register_component::<Helm>()
        .register_component::<Integrity>()
        .register_component::<Raider>()
        .register_component::<Turret>()
        .register_component::<Shot>()
        .register_component::<Fade>()
        .register_component::<Flame>();
    let art = Art::load(&app)?;
    let app = app
        .add_actions(actions()?)
        .insert_resource(art)
        .insert_resource(Battle::new(opening))
        .insert_resource(StateMachine::new(GameState::InGame))
        .add_event::<Hit>()
        .on_enter(StateKind::InGame, "open_battle", battle::open_battle)
        .add_fixed_system(FixedStage::Gameplay, "steer_player", flight::steer_player)
        .add_fixed_system(
            FixedStage::Gameplay,
            "pilot_raiders",
            raiders::pilot_raiders,
        )
        .add_fixed_system(FixedStage::Gameplay, "fly", flight::fly)
        .add_fixed_system(FixedStage::Gameplay, "burn_flames", weapons::burn_flames)
        .add_fixed_system(FixedStage::PostMovement, "fly_shots", weapons::fly_shots)
        .add_fixed_system(FixedStage::PostMovement, "take_hits", weapons::take_hits)
        .add_fixed_system(
            FixedStage::PostMovement,
            "aim_and_fire",
            weapons::aim_and_fire,
        )
        .add_fixed_system(FixedStage::Cleanup, "fade", weapons::fade)
        .add_fixed_system(FixedStage::Cleanup, "run_battle", battle::run_battle)
        .add_frame_system(FrameStage::Camera, "follow_camera", battle::follow_camera)
        .add_frame_system(FrameStage::Extract, "draw_bars", battle::draw_bars);
    #[cfg(feature = "dev")]
    let app = app.add_debug_overlay(flight::HEADINGS).add_fixed_system(
        FixedStage::PostMovement,
        "draw_headings",
        flight::draw_headings,
    );
    Ok(app)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::battle::{Kind, RESPAWN, STARS, WAVE_PAUSE, spawn_ship, wave_size};
    use crate::flight::heading;
    use crate::raiders::{FIRING_RANGE, STANDOFF};
    use crate::replay::TICK;
    use crate::weapons::Side;

    /// The game, set up as `main` sets it, without a window, from the
    /// workspace's cooked assets, after its first frame, with no tick,
    /// which opens the battle.
    pub(crate) fn battle(opening: Opening) -> App {
        let mut app = game(
            App::new(Config {
                assets: COOKED.into(),
                ..Config::default()
            }),
            opening,
        )
        .unwrap_or_else(|error| panic!("the fleet does not set up: {error}"));
        app.update(Duration::ZERO, &[]);
        assert_eq!(app.world().read::<Player>().len(), 1, "the player's ship");
        app
    }

    /// A key's press or release.
    pub(crate) fn key(key: Key, pressed: bool) -> nadir::Event {
        nadir::Event::Key {
            key,
            pressed,
            repeat: false,
        }
    }

    fn options(args: &[&str]) -> Result<Options, String> {
        Options::parse(Args::new(args.iter().copied())).map_err(|error| error.to_string())
    }

    /// The player's ship.
    fn player(app: &App) -> Entity {
        let players = app.world().read::<Player>();
        assert_eq!(players.len(), 1, "one player's ship");
        players.entities()[0]
    }

    fn transform(app: &App, entity: Entity) -> Transform {
        *app.world()
            .read::<Transform>()
            .get(entity)
            .expect("a transform")
    }

    /// The children of `ship` with a `T`.
    fn children<T: Component>(app: &App, ship: Entity) -> Vec<Entity> {
        let world = app.world();
        let parents = world.read::<Parent>();
        let marked = world.read::<T>();
        marked
            .entities()
            .iter()
            .copied()
            .filter(|&child| parents.get(child).is_some_and(|it| it.entity == ship))
            .collect()
    }

    /// Runs `ticks` ticks, a frame each, with `events` in the first.
    fn run(app: &mut App, ticks: usize, events: &[nadir::Event]) {
        app.update(TICK, events);
        for _ in 1..ticks {
            app.update(TICK, &[]);
        }
    }

    fn close(a: Vec2, b: Vec2) -> bool {
        a.approx_eq(b, 1e-3)
    }

    #[test]
    fn options_default_to_a_window_at_60_frames_with_vsync() {
        let parsed = options(&[]).expect("no options");
        assert_eq!(
            parsed,
            Options {
                fps: None,
                vsync: true,
                record: None,
                replay: None,
                headless: false,
            }
        );
        let parsed = options(&["--fps", "144", "--no-vsync", "--record", "fight.nrpl"])
            .expect("a recording");
        assert_eq!(parsed.fps, Some(144));
        assert!(!parsed.vsync);
        assert_eq!(parsed.record, Some(PathBuf::from("fight.nrpl")));
        let parsed = options(&["--replay", "fight.nrpl", "--headless"]).expect("headless");
        assert_eq!(parsed.replay, Some(PathBuf::from("fight.nrpl")));
        assert!(parsed.headless);
    }

    #[test]
    fn options_that_do_not_go_together_are_refused() {
        let refused = |args: &[&str]| options(args).expect_err("refused");
        assert_eq!(
            refused(&["--record", "a", "--replay", "b"]),
            "`--record` and `--replay` do not go together"
        );
        assert_eq!(
            refused(&["--headless"]),
            "`--headless` plays a replay: give one with `--replay FILE`"
        );
        assert_eq!(
            refused(&["--replay", "a", "--headless", "--fps", "30"]),
            "`--headless` draws no frames: leave out `--fps` and `--no-vsync`"
        );
        assert_eq!(
            refused(&["--replay", "a", "--headless", "--no-vsync"]),
            "`--headless` draws no frames: leave out `--fps` and `--no-vsync`"
        );
        assert_eq!(refused(&["fast"]), "unexpected argument `fast`");
        assert_eq!(refused(&["--fps"]), "option `--fps` needs a value");
    }

    #[test]
    fn the_battle_opens_with_the_ship_the_first_wave_and_the_stars() {
        let app = battle(Opening::Battle);
        let world = app.world();
        let ship = player(&app);
        assert_eq!(transform(&app, ship), Transform::at(Vec2::ZERO));
        assert_eq!(world.read::<Raider>().len(), 3);
        assert_eq!(wave_size(1), 3);
        assert_eq!(wave_size(4), 6);
        assert_eq!(wave_size(9), 6);
        assert_eq!(world.read::<Turret>().len(), 2 + 3);
        assert_eq!(world.read::<Flame>().len(), 4);
        assert_eq!(children::<Turret>(&app, ship).len(), 2);
        // Every raider is a wave's radius from the ship, facing it, and
        // circles the way of its place in the ring.
        let raiders = world.read::<Raider>();
        let orbits: Vec<f32> = raiders.iter().map(|(_, raider)| raider.orbit).collect();
        assert_eq!(orbits, [1.0, -1.0, 1.0]);
        for &raider in raiders.entities() {
            let at = transform(&app, raider);
            assert!((at.position.length() - 320.0).abs() < 1e-3, "{at:?}");
            let toward = (Vec2::ZERO - at.position).normalize_or_zero();
            assert!(heading(at.rotation).dot(toward) > 0.9999, "{at:?}");
        }
        // The stars, and every ship's and its children's sprites.
        let sprites = world.read::<Sprite>().len();
        assert_eq!(sprites, STARS + 4 + 5 + 4);
        let quiet = battle(Opening::Quiet);
        assert_eq!(quiet.world().read::<Raider>().len(), 0);
    }

    #[test]
    fn turrets_and_the_flame_go_and_turn_with_their_ship() {
        let mut app = battle(Opening::Quiet);
        let ship = player(&app);
        // Ahead and to starboard, a second and a half.
        run(&mut app, 90, &[key(Key::W, true), key(Key::D, true)]);
        let flown = transform(&app, ship);
        assert!(flown.position.length() > 30.0, "{flown:?}");
        // 90 ticks at 3.2 radians a second: 4.8, past half a turn, so
        // wrapped to the other side.
        let turned = 90.0 * 3.2 / 60.0 - std::f32::consts::TAU;
        assert!((flown.rotation - turned).abs() < 1e-3, "{flown:?}");
        let parents = app.world().read::<Parent>();
        let mut mounts: Vec<Vec2> = children::<Turret>(&app, ship)
            .iter()
            .map(|&turret| parents.get(turret).expect("a parent").offset)
            .collect();
        mounts.sort_by(|a, b| a.y.total_cmp(&b.y));
        assert_eq!(mounts, [Vec2::new(-3.0, -7.0), Vec2::new(-3.0, 7.0)]);
        for turret in children::<Turret>(&app, ship) {
            let parent = parents.get(turret).expect("a parent");
            // With no raider in reach, it points the way its ship does.
            assert_eq!(parent.rotation, 0.0);
            let at = transform(&app, turret);
            let mount = flown.position + parent.offset.rotate(flown.rotation);
            assert!(close(at.position, mount), "{at:?} at {mount:?}");
            assert_eq!(at.rotation, flown.rotation);
        }
        let flame = children::<Flame>(&app, ship);
        assert_eq!(flame.len(), 1);
        let tail = flown.position + Vec2::new(-14.0, 0.0).rotate(flown.rotation);
        assert!(close(transform(&app, flame[0]).position, tail));
        // At full thrust, the flame is full and bright.
        let sprite = *app
            .world()
            .read::<Sprite>()
            .get(flame[0])
            .expect("a sprite");
        assert_eq!((sprite.color.a, sprite.size), (255, Vec2::splat(12.0)));
    }

    /// A quiet battle with the player's ship gone, with its turrets and
    /// its flame, so that a raider sits still: its pilot, with no ship to
    /// chase, asks nothing of it. The ship comes back after [`RESPAWN`]
    /// ticks, past the end of each test that uses it but the one of that.
    fn empty_sky() -> App {
        let mut app = battle(Opening::Quiet);
        let ship = player(&app);
        let mut gone = children::<Turret>(&app, ship);
        gone.extend(children::<Flame>(&app, ship));
        gone.push(ship);
        let world = app.world_mut();
        for entity in gone {
            world.despawn(entity);
        }
        app
    }

    /// Spawns a raider at `at`, turned by `rotation`, into `app`.
    fn raider_at(app: &mut App, at: Vec2, rotation: f32) -> Entity {
        let world = app.world();
        let raider = spawn_ship(world, &mut world.commands(), Kind::Raider, at, rotation);
        app.world_mut().apply_commands();
        raider.expect("a raider")
    }

    /// Fires a player's shot from `from` with `velocity` into `app`.
    fn fire(app: &mut App, from: Vec2, velocity: Vec2) {
        let shot = Shot {
            side: Side::Player,
            velocity,
            ticks: 50,
            damage: 4.0,
        };
        let world = app.world_mut();
        world.spawn().with(Transform::at(from)).with(shot);
    }

    /// Flies a shot at the raider at `at`, turned by `rotation`, from
    /// `start` in the raider's own pixels with `velocity` in them, until it
    /// meets the raider or 20 ticks pass. Returns the hits.
    fn shoot_at(at: Vec2, rotation: f32, start: Vec2, velocity: Vec2) -> (Vec<Hit>, Entity) {
        let mut app = empty_sky();
        let raider = raider_at(&mut app, at, rotation);
        fire(
            &mut app,
            at + start.rotate(rotation),
            velocity.rotate(rotation),
        );
        for _ in 0..20 {
            app.update(TICK, &[]);
            let hits = app.world().resource::<Events<Hit>>().tick_events().to_vec();
            if !hits.is_empty() {
                return (hits, raider);
            }
        }
        (Vec::new(), raider)
    }

    #[test]
    fn a_shot_meets_the_hull_part_it_flies_into_on_its_outline() {
        let at = Vec2::new(500.0, -200.0);
        let rotation = 0.6;
        // Into the notch between the body and the upper wing, from ahead:
        // past where one convex hull round the whole raider would stop it,
        // x = 14, to the body's edge from (10, 0) to (2, -5).
        let (hits, raider) = shoot_at(at, rotation, Vec2::new(60.0, -4.5), Vec2::new(-600.0, 0.0));
        assert_eq!(hits.len(), 1, "{hits:?}");
        let hit = hits[0];
        assert_eq!((hit.ship, hit.part, hit.damage), (raider, 1, 4.0));
        assert!(close(hit.local, Vec2::new(2.8, -4.5)), "{:?}", hit.local);
        assert!(close(hit.point, at + hit.local.rotate(rotation)));
        // The upper wing's tip, from ahead: its edge from (14, -9) to
        // (10, -12).
        let (hits, _) = shoot_at(at, rotation, Vec2::new(60.0, -11.0), Vec2::new(-600.0, 0.0));
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].part, 2);
        let tip = Vec2::new(14.0 - 4.0 * 2.0 / 3.0, -11.0);
        assert!(close(hits[0].local, tip), "{:?}", hits[0].local);
        // From above, past the body's nose: the upper wing, its edge from
        // (14, -9) to (10, -12), and not the lower one behind it.
        let (hits, _) = shoot_at(at, rotation, Vec2::new(12.0, -40.0), Vec2::new(0.0, 600.0));
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].part, 2);
        assert!(
            close(hits[0].local, Vec2::new(12.0, -10.5)),
            "{:?}",
            hits[0].local
        );
    }

    #[test]
    fn a_shot_past_the_outline_flies_on_and_one_that_hits_takes_its_damage() {
        // A row below the lower wing's tip at y = 12, inside a circle of
        // 16.7 round the raider's middle, which would have met it.
        let at = Vec2::new(-300.0, 100.0);
        let (hits, _) = shoot_at(at, -2.0, Vec2::new(60.0, 13.0), Vec2::new(-600.0, 0.0));
        assert_eq!(hits, []);

        let mut app = empty_sky();
        let raider = raider_at(&mut app, at, 0.0);
        let integrity = |app: &App| {
            *app.world()
                .read::<Integrity>()
                .get(raider)
                .expect("an integrity")
        };
        assert_eq!(integrity(&app).points, 24.0);
        for k in 0..5 {
            fire(
                &mut app,
                at + Vec2::new(40.0 + 10.0 * k as f32, 0.0),
                Vec2::new(-600.0, 0.0),
            );
        }
        run(&mut app, 12, &[]);
        assert_eq!(integrity(&app).points, 24.0 - 5.0 * 4.0);
        assert_eq!(app.world().read::<Shot>().len(), 0, "each shot went");
        // The sixth breaks it up, with its turret and its flame.
        fire(&mut app, at + Vec2::new(40.0, 0.0), Vec2::new(-600.0, 0.0));
        run(&mut app, 6, &[]);
        let world = app.world();
        assert!(!world.is_alive(raider));
        assert_eq!(world.read::<Turret>().len(), 0);
        assert_eq!(world.read::<Flame>().len(), 0);
        assert!(world.read::<Fade>().len() >= 7, "a burst of glows");
    }

    #[test]
    fn a_shot_that_meets_nothing_fades_after_its_ticks() {
        let mut app = empty_sky();
        fire(&mut app, Vec2::ZERO, Vec2::new(60.0, 0.0));
        run(&mut app, 49, &[]);
        let shots = app.world().read::<Shot>();
        assert_eq!(shots.len(), 1);
        let (shot, flying) = shots.iter().next().expect("a shot");
        assert_eq!(flying.ticks, 1);
        let at = app
            .world()
            .read::<Transform>()
            .get(shot)
            .map(|it| it.position);
        assert!(
            at.is_some_and(|at| close(at, Vec2::new(49.0, 0.0))),
            "{at:?}"
        );
        drop(shots);
        run(&mut app, 1, &[]);
        assert_eq!(app.world().read::<Shot>().len(), 0);
    }

    #[test]
    fn a_hit_sparks_where_it_lands_and_the_spark_fades_out() {
        let mut app = empty_sky();
        let at = Vec2::new(300.0, 0.0);
        raider_at(&mut app, at, 0.0);
        fire(&mut app, at + Vec2::new(40.0, 0.0), Vec2::new(-600.0, 0.0));
        let mut hit = None;
        for _ in 0..10 {
            app.update(TICK, &[]);
            hit = app
                .world()
                .resource::<Events<Hit>>()
                .tick_events()
                .first()
                .copied();
            if hit.is_some() {
                break;
            }
        }
        let hit = hit.expect("a hit");
        let fades = |app: &App| {
            let world = app.world();
            let fades = world.read::<Fade>();
            let sprites = world.read::<Sprite>();
            fades
                .iter()
                .map(|(glow, fade)| {
                    let sprite = sprites.get(glow).expect("a sprite");
                    (glow, *fade, sprite.color.a)
                })
                .collect::<Vec<_>>()
        };
        // One spark, where the shot met the hull, which fades from the
        // next tick.
        let sparks = fades(&app);
        assert_eq!(sparks.len(), 1, "{sparks:?}");
        let (spark, fade, _) = sparks[0];
        assert_eq!(fade.ticks, 12);
        assert!(close(transform(&app, spark).position, hit.point));
        run(&mut app, 11, &[]);
        let sparks = fades(&app);
        assert_eq!(sparks.len(), 1, "{sparks:?}");
        assert_eq!((sparks[0].1.ticks, sparks[0].2), (1, 21));
        // Its last tick, and it goes.
        run(&mut app, 1, &[]);
        assert_eq!(fades(&app), []);
    }

    #[test]
    fn a_turret_fires_once_each_cooldown_while_its_fire_is_held() {
        let mut app = battle(Opening::Quiet);
        let mut fired = Vec::new();
        for tick in 1..=25 {
            let events = if tick == 1 {
                vec![key(Key::Space, true)]
            } else {
                Vec::new()
            };
            app.update(TICK, &events);
            let new = app
                .world()
                .read::<Shot>()
                .iter()
                .filter(|(_, shot)| shot.side == Side::Player && shot.ticks == 50)
                .count();
            if new > 0 {
                fired.push((tick, new));
            }
        }
        // Both of the ship's turrets at once, then every 10 ticks, its
        // cooldown.
        assert_eq!(fired, [(1, 2), (11, 2), (21, 2)]);
    }

    #[test]
    fn a_raiders_turret_holds_its_fire_until_its_foe_is_in_its_sights() {
        let mut app = battle(Opening::Quiet);
        // In range, ready to fire, and facing away from the player's ship
        // at the middle, so that it must turn half a turn first.
        let raider = raider_at(&mut app, Vec2::new(150.0, 0.0), 0.0);
        let turret = children::<Turret>(&app, raider)[0];
        let mut turrets = app.world_mut().write::<Turret>();
        turrets.get_mut(turret).expect("a turret").wait = 0;
        drop(turrets);
        for tick in 1..=120 {
            app.update(TICK, &[]);
            let world = app.world();
            let shots = world.read::<Shot>();
            let Some((shot, flying)) = shots.iter().find(|(_, it)| it.side == Side::Raiders) else {
                continue;
            };
            // A half turn takes it about 35 ticks, its ship and its turret
            // turning together.
            assert!(tick > 20, "it fired on tick {tick}, before it turned");
            let toward = (Vec2::ZERO - transform(&app, shot).position).normalize_or_zero();
            let along = toward.dot(flying.velocity.normalize_or_zero());
            assert!(along > 0.99, "its shot flies off by {along}");
            return;
        }
        panic!("it never fired");
    }

    /// The helm of a raider at (200, 0), turned by `rotation`, after one
    /// tick, with the player's ship still at the middle and raiders at
    /// `others`.
    fn raider_helm(rotation: f32, others: &[Vec2]) -> Helm {
        let mut app = battle(Opening::Quiet);
        let raider = raider_at(&mut app, Vec2::new(200.0, 0.0), rotation);
        for &at in others {
            raider_at(&mut app, at, 0.0);
        }
        app.update(TICK, &[]);
        *app.world().read::<Helm>().get(raider).expect("a helm")
    }

    #[test]
    fn a_raider_thrusts_in_full_facing_its_wish_a_little_across_it_and_not_away() {
        use std::f32::consts::PI;
        // Its wish is straight in, toward the middle, at an angle of PI;
        // and it is within the firing range.
        let ahead = raider_helm(PI, &[]);
        assert!(close(ahead.wish, Vec2::new(-1.0, 0.0)), "{ahead:?}");
        assert_eq!((ahead.thrust, ahead.fire), (1.0, true));
        assert!(ahead.turn.abs() < 1e-3, "{ahead:?}");
        // 30° off: still in full, and it turns to starboard, by as much
        // of a tick's turn as closes the angle: all of it.
        let near = raider_helm(PI - 0.5, &[]);
        assert_eq!((near.thrust, near.turn), (1.0, 1.0));
        // 60° off, past about 37°: a little.
        let across = raider_helm(PI - PI / 3.0, &[]);
        assert_eq!((across.thrust, across.turn), (0.3, 1.0));
        // 100° off, and away: none, turning to port the other way round.
        assert_eq!(raider_helm(PI - 1.75, &[]).thrust, 0.0);
        let away = raider_helm(PI + 1.75, &[]);
        assert_eq!((away.thrust, away.turn), (0.0, -1.0));
    }

    #[test]
    fn raiders_within_clearance_of_each_other_steer_apart() {
        let wish = |others: &[Vec2]| raider_helm(0.0, others).wish;
        // With no orbit, straight in.
        let alone = wish(&[]);
        assert!(close(alone, Vec2::new(-1.0, 0.0)), "{alone:?}");
        // One 10 px below pushes it up, away, by (48 - 10) / 48, as much
        // as it is within the clearance; in, it wants (200 - 110) / 110.
        let beside = wish(&[Vec2::new(200.0, 10.0)]);
        let away = Vec2::new(-90.0 / 110.0, -38.0 / 48.0).normalize_or_zero();
        assert!(close(beside, away), "{beside:?}");
        // One 60 px below, past the clearance, changes nothing.
        assert_eq!(wish(&[Vec2::new(200.0, 60.0)]), alone);
    }

    #[test]
    fn raiders_close_in_on_the_player_circle_it_and_fire() {
        let mut app = battle(Opening::Battle);
        let ship = player(&app);
        // A ship that sits still, and lasts.
        let mut integrity = app.world_mut().write::<Integrity>();
        integrity.get_mut(ship).expect("an integrity").points = 1e6;
        drop(integrity);
        let distances = |app: &App| {
            let at = transform(app, ship).position;
            let world = app.world();
            let raiders = world.read::<Raider>();
            raiders
                .entities()
                .iter()
                .map(|&raider| transform(app, raider).position.distance(at))
                .collect::<Vec<_>>()
        };
        let (mut fired, mut hits, mut first) = (0, 0, None);
        let (mut nearest, mut ring) = (f32::MAX, (f32::MAX, 0.0f32));
        for tick in 1..=600 {
            app.update(TICK, &[]);
            for distance in distances(&app) {
                nearest = nearest.min(distance);
                if tick > 300 {
                    ring = (ring.0.min(distance), ring.1.max(distance));
                }
            }
            let world = app.world();
            fired += world
                .read::<Shot>()
                .iter()
                .filter(|(_, shot)| shot.side == Side::Raiders && shot.ticks == 50)
                .count();
            let events = world.resource::<Events<Hit>>();
            let hit = events
                .tick_events()
                .iter()
                .filter(|it| it.ship == ship)
                .count();
            hits += hit;
            if hit > 0 && first.is_none() {
                first = Some(tick);
            }
        }
        assert_eq!(app.world().read::<Raider>().len(), 3);
        // They spiral in from 320, never within the standoff, and circle in
        // range for the last five seconds.
        assert!(nearest > STANDOFF, "{nearest}");
        assert!(ring.0 > STANDOFF && ring.1 < FIRING_RANGE, "{ring:?}");
        // None fires for its first 90 ticks; then their shots take about
        // half a second to reach the ship, and most of them hit it.
        assert!(
            first.is_some_and(|tick| tick > 90 && tick <= 150),
            "{first:?}"
        );
        assert!(fired >= 12 && hits * 2 > fired, "{hits} of {fired} hit");
    }

    #[test]
    fn the_next_wave_comes_once_the_raiders_are_gone() {
        let mut app = battle(Opening::Battle);
        let raiders: Vec<Entity> = app.world().read::<Raider>().entities().to_vec();
        for raider in raiders {
            app.world_mut().despawn(raider);
        }
        // The tick that finds them gone, then the pause, then the wave.
        run(&mut app, 1 + WAVE_PAUSE as usize, &[]);
        assert_eq!(app.world().read::<Raider>().len(), 0);
        run(&mut app, 2, &[]);
        assert_eq!(app.world().read::<Raider>().len(), 4);
        assert_eq!(app.world().resource::<Battle>().wave, 2);
    }

    #[test]
    fn the_players_ship_comes_back_after_it_breaks_up() {
        let mut app = empty_sky();
        run(&mut app, 1 + RESPAWN as usize, &[]);
        assert_eq!(app.world().read::<Player>().len(), 0);
        run(&mut app, 2, &[]);
        let ship = player(&app);
        assert_eq!(transform(&app, ship).position, Vec2::ZERO);
        assert_eq!(children::<Turret>(&app, ship).len(), 2);
    }

    #[test]
    fn the_view_follows_the_ship_and_draws_only_the_stars_it_sees() {
        let mut app = battle(Opening::Quiet);
        run(&mut app, 60, &[key(Key::W, true)]);
        let ship = player(&app);
        let at = transform(&app, ship).position;
        assert!(at.length() > 50.0, "{at:?}");
        // A frame of one tick draws the ship where it started the tick.
        let drawn = app
            .world()
            .read::<PrevTransform>()
            .get(ship)
            .map(|it| it.0.position);
        let out = app.world().resource::<RenderFrame>();
        let camera = out.camera.position;
        assert!(
            drawn.is_some_and(|drawn| close(camera, drawn)),
            "{camera:?}"
        );
        // The view is 480 × 270 of the sky's 3,000 × 2,200: the stars it
        // misses are culled, and only the few in it drawn.
        let stars = out
            .sprites
            .iter()
            .filter(|sprite| sprite.layer == crate::weapons::STAR_LAYER)
            .count();
        assert!(stars > 0 && stars < STARS / 10, "{stars} stars drawn");
        assert_eq!(out.clear, Color::rgb(6, 8, 18));
    }

    #[test]
    fn a_ship_that_was_hit_shows_a_bar_of_what_is_left() {
        let mut app = empty_sky();
        let at = Vec2::new(0.0, 0.0);
        let raider = raider_at(&mut app, at, 0.0);
        run(&mut app, 1, &[]);
        let bars = |app: &App| {
            let out = app.world().resource::<RenderFrame>();
            out.sprites
                .iter()
                .filter(|sprite| sprite.layer == crate::weapons::BAR_LAYER)
                .map(|sprite| sprite.size)
                .collect::<Vec<_>>()
        };
        assert_eq!(bars(&app), [], "a whole ship has none");
        app.world_mut()
            .write::<Integrity>()
            .get_mut(raider)
            .expect("an integrity")
            .points = 6.0;
        run(&mut app, 1, &[]);
        assert_eq!(bars(&app), [Vec2::new(20.0, 2.0), Vec2::new(5.0, 2.0)]);
    }

    #[cfg(feature = "dev")]
    #[test]
    fn the_headings_overlay_draws_each_ships_headings_while_f4_shows_it() {
        let mut app = battle(Opening::Quiet);
        raider_at(&mut app, Vec2::new(100.0, 40.0), 1.0);
        // The engine draws the overlays' lines as strips in the frame's UI,
        // a pixel of the window wide (M15.5): count the strips of a color.
        let colored = |app: &App, color: Color| {
            let out = app.world().resource::<RenderFrame>();
            let drawn = out.ui.iter().filter(|(draw, _)| {
                matches!(draw, nadir::render::UiDraw::Strip(_, vertices)
                    if vertices.first().is_some_and(|it| it.color == color))
            });
            drawn.count()
        };
        let facing = Color::rgb(240, 240, 240);
        let wish = Color::rgb(120, 255, 120);
        let course = Color::rgb(255, 220, 80);
        run(&mut app, 2, &[key(Key::W, true)]);
        assert_eq!(colored(&app, facing), 0, "F4's window is closed");
        app.update(TICK, &[key(Key::F4, true), key(Key::F4, false)]);
        run(&mut app, 2, &[]);
        // An arrow is drawn as two strips, its shaft and its head, and a
        // line as one. Both ships face, only the raider wishes, and both
        // move.
        assert_eq!(colored(&app, facing), 2 * 2);
        assert_eq!(colored(&app, wish), 2);
        assert_eq!(colored(&app, course), 2);
        app.update(TICK, &[key(Key::F4, true), key(Key::F4, false)]);
        run(&mut app, 2, &[]);
        assert_eq!(colored(&app, facing), 0, "closed again");
    }
}
