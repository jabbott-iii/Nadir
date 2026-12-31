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
//! M13 to M15, M17 to M19, M21 and M22, ADR-0104). Its name is a working
//! title (ADR-0120).
//!
//! The player flies a ship by hand among the stars: W or the up arrow
//! thrusts ahead, S or the down arrow astern, at half the thrust, and A
//! and D, or the left and right arrows, turn it to port and to starboard;
//! a gamepad's left stick does both. The ship turns at its turn rate, goes
//! no faster than its top speed, and drifts to a stop by its damping
//! (`flight.rs`). Its two turrets turn with it, and within it toward the
//! nearest raider in their reach; Space, the pad's `A` or the left mouse
//! button fires them, each as often as its cooldown lets it. Each shot
//! glows, and meets a shield's arc or a hull's outline, the convex parts
//! that its sprite gives, not a circle round it (`weapons.rs`). Shift, the
//! right mouse button or the pad's `B` fires the ship's beam from its nose,
//! for up to a second, and then it cools for three (`beam.rs`).
//!
//! Every ship has a shield, an arc round its nose that stops what comes in
//! through it, flashes when it is hit, and drops when its points run out,
//! until it comes back full a few seconds after the last hit
//! (`shields.rs`). The player's covers the front half of the ship; a
//! raider's is weaker and narrower, so that its sides are open.
//!
//! Raiders come in waves: three at first, one more each wave, up to six
//! (`battle.rs`). A wave flies in a V behind its leader toward the player's
//! ship, and breaks off near it, or once one of them is hit; then each
//! raider circles the ship, and fires with it in its turret's sights. The
//! engine's steering keeps them clear of each other and of the ship
//! (`raiders.rs`). Each ship's engine leaves a trail. A ship whose
//! integrity runs out breaks up in an explosion of particles; the player's
//! comes back in the middle of the arena. The cooldowns, the shields'
//! recharge, the waves and the player's return run on the engine's saved
//! timers. A bar over each ship that has been hit shows what is left of it,
//! and a map in the corner where the raiders are (`hud.rs`).
//!
//! Tab, or the pad's `Back`, holds the battle still and opens the refit
//! screen (`refit.rs`): the ship's three slots, a gun on each wing and a
//! beam in its nose, beside its hold, with a few spare weapons and some
//! goods (`loadout.rs`), and the ship's stats. The player drags an item
//! from one place to another with the mouse, or carries it with the arrows
//! and Enter, or a pad's stick or D-pad and `A`; an item under the pointer
//! or the focus says what it does, and a stat where its number comes from:
//! the ship's own, the weapons, some of which make it turn slower or its
//! shield weaker, and the pilot's three skills. Back in the battle, the
//! ship fights with what it now carries. The screen's look is a UI style
//! the game cooks (`look.rs`).
//!
//! The ships, the guns, the beams, the items and what they change, the
//! skills, and what the ship starts with are rows of the tables in
//! `games/fleet/assets/data/`, which the cook checks (`tables.rs`,
//! ADR-0138): a ship's outline, and where its weapons sit, come with its
//! sprite.
//!
//! - `--fps N`: at most `N` frames a second; 0 for no limit (default 60)
//! - `--no-vsync`: do not wait for the display's refresh
//! - `--schedule serial|parallel`: runs the systems one after another (the
//!   default), or at the same time where they use different data, on a
//!   worker thread for each core but one (ADR-0128). The battle goes the
//!   same either way, so a replay recorded under one plays under the other
//! - `--record FILE`: records the input, tick after tick, into a replay,
//!   hashing the world each frame, which slows the frames (`replay.rs`)
//! - `--replay FILE`: plays a replay in place of the keys, then lets them
//!   take over
//! - `--headless`, with `--replay`: plays it with no window and no sound,
//!   as fast as it runs, then quits
//!
//! The sprites and the sounds, which `make_sprites.py` and
//! `make_sounds.py`, beside `src/`, made, and the tables are cooked from
//! `games/fleet/assets/` by `cargo xtask cook` into `target/cooked-fleet`
//! (ADR-0120). They are read from `assets` beside the executable, or else
//! from there: without `dev`, from the cook's pack, `game.kpak`; with it,
//! from the loose files.
//!
//! With `dev` (`cargo run -p fleet --features dev`), F1 shows the engine's
//! stats, among them how many sprites the view culled, and F4's window
//! has the overlay `headings`: where each ship faces, where a raider
//! wishes it went, and its course (`flight.rs`); and the engine's overlay
//! `Steering`: each raider's desired and chosen velocities.

mod art;
mod battle;
mod beam;
mod flight;
mod hud;
mod loadout;
mod look;
mod raiders;
mod refit;
mod replay;
mod shields;
mod tables;
mod weapons;

use std::env;
use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

use nadir::cli::Args;
use nadir::log::info;
use nadir::prelude::*;
use nadir::stats::StatDefs;
use nadir::{PlayerCommands, VirtualResolution, WindowSize};

use crate::art::{Art, Sheet};
use crate::battle::{Battle, Next, Opening};
use crate::beam::{Beam, Cooled};
use crate::flight::{Helm, Triggers};
use crate::hud::Hud;
use crate::loadout::Loadout;
use crate::look::Look;
use crate::raiders::Raider;
use crate::refit::{Mount, Order, Refit};
use crate::shields::{Recharge, Shield};
use crate::tables::Tables;
use crate::weapons::{Flame, Hit, Integrity, LAYERS, Reload, ShieldHit, Shot, Turret};

fn main() -> Result<(), Box<dyn Error>> {
    let options = Options::parse(Args::from_env())?;
    let config = config(&options);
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

/// The engine's configuration for `options`: the parallel schedule comes
/// with a worker for each core but one, and the serial one with none.
fn config(options: &Options) -> Config {
    Config {
        title: "Fleet".into(),
        game: "Fleet".into(),
        frame_rate_limit: Some(options.fps.unwrap_or(60)),
        vsync: options.vsync,
        assets: assets(),
        threads: match options.schedule {
            ScheduleMode::Serial => Workers::default(),
            ScheduleMode::Parallel => Workers::Auto,
        },
        schedule: options.schedule,
        ..Config::default()
    }
}

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
struct Options {
    fps: Option<u32>,
    vsync: bool,
    schedule: ScheduleMode,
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
        let schedule = match args.value("--schedule")?.as_deref() {
            None | Some("serial") => ScheduleMode::Serial,
            Some("parallel") => ScheduleMode::Parallel,
            Some(name) => {
                return Err(
                    format!("there is no schedule `{name}`: try `serial` or `parallel`").into(),
                );
            }
        };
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
            schedule,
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
    /// Fire the beam: the left Shift, the pad's `B` (the right face
    /// button), or the right mouse button.
    Beam,
    /// Open the refit screen, or close it: Tab, or the pad's `Back` (the
    /// left one of the two small buttons in its middle).
    Refit,
    /// On the refit screen, move the focus: the arrows, W, A, S and D, the
    /// D-pad, or the left stick.
    Up,
    Down,
    Left,
    Right,
    /// Take the item in the focus, or put down the one carried: Enter,
    /// Space, or the pad's `A`.
    Confirm,
    /// Put back what is carried, or else go back to the battle: Escape,
    /// Backspace, or the pad's `B`.
    Back,
    /// Take and drop with the pointer: the left mouse button.
    Click,
}

impl ActionSet for Act {
    const ALL: &'static [Self] = &[
        Act::Ahead,
        Act::Astern,
        Act::Port,
        Act::Starboard,
        Act::Fire,
        Act::Beam,
        Act::Refit,
        Act::Up,
        Act::Down,
        Act::Left,
        Act::Right,
        Act::Confirm,
        Act::Back,
        Act::Click,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn name(self) -> &'static str {
        [
            "ahead",
            "astern",
            "port",
            "starboard",
            "fire",
            "beam",
            "refit",
            "up",
            "down",
            "left",
            "right",
            "confirm",
            "back",
            "click",
        ][self as usize]
    }

    fn kind(self) -> ActionKind {
        match self {
            Act::Ahead | Act::Astern | Act::Port | Act::Starboard => ActionKind::Axis1,
            Act::Fire
            | Act::Beam
            | Act::Refit
            | Act::Up
            | Act::Down
            | Act::Left
            | Act::Right
            | Act::Confirm
            | Act::Back
            | Act::Click => ActionKind::Button,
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
    // Each way flies the ship in the battle, and moves the focus on the
    // refit screen, which the D-pad does too.
    let (x, y) = (GamepadAxis::LeftX, GamepadAxis::LeftY);
    let ways = [
        (Act::Ahead, Act::Up, Key::W, Key::Up, y, negative),
        (Act::Astern, Act::Down, Key::S, Key::Down, y, positive),
        (Act::Port, Act::Left, Key::A, Key::Left, x, negative),
        (Act::Starboard, Act::Right, Key::D, Key::Right, x, positive),
    ];
    for (helm, focus, letter, arrow, axis, sign) in ways {
        for action in [helm, focus] {
            map.bind(action, 0, Binding::Key(letter))?;
            map.bind(action, 1, Binding::Key(arrow))?;
            map.bind(action, 2, Binding::PadAxis { axis, sign })?;
        }
    }
    map.bind(Act::Up, 3, Binding::PadButton(GamepadButton::DPadUp))?;
    map.bind(Act::Down, 3, Binding::PadButton(GamepadButton::DPadDown))?;
    map.bind(Act::Left, 3, Binding::PadButton(GamepadButton::DPadLeft))?;
    map.bind(Act::Right, 3, Binding::PadButton(GamepadButton::DPadRight))?;
    map.bind(Act::Fire, 0, Binding::Key(Key::Space))?;
    map.bind(Act::Fire, 1, Binding::PadButton(GamepadButton::A))?;
    map.bind(Act::Fire, 2, Binding::MouseButton(MouseButton::Left))?;
    map.bind(Act::Beam, 0, Binding::Key(Key::LeftShift))?;
    map.bind(Act::Beam, 1, Binding::PadButton(GamepadButton::B))?;
    map.bind(Act::Beam, 2, Binding::MouseButton(MouseButton::Right))?;
    map.bind(Act::Refit, 0, Binding::Key(Key::Tab))?;
    map.bind(Act::Refit, 1, Binding::PadButton(GamepadButton::Back))?;
    map.bind(Act::Confirm, 0, Binding::Key(Key::Enter))?;
    map.bind(Act::Confirm, 1, Binding::Key(Key::Space))?;
    map.bind(Act::Confirm, 2, Binding::PadButton(GamepadButton::A))?;
    map.bind(Act::Back, 0, Binding::Key(Key::Escape))?;
    map.bind(Act::Back, 1, Binding::Key(Key::Backspace))?;
    map.bind(Act::Back, 2, Binding::PadButton(GamepadButton::B))?;
    map.bind(Act::Click, 0, Binding::MouseButton(MouseButton::Left))?;
    Ok(map)
}

/// Sets the game up in `app`: its collision layers, its components, its
/// timers' keys, its art, its tables, with the stats they name, and its
/// look, its actions and orders, and its systems, in the game from the first
/// frame, which opens the battle as `opening` says.
///
/// A tick first hears the timers that fired, after the engine's
/// `nadir::timers`: the turrets and the beam that may fire again, and the
/// shields that are full again; and dims the shields' flashes. It flies
/// the player's ship and gives each raider its wish (`Gameplay`); the
/// engine's steering turns the raiders round each other, and its movement
/// moves every ship. Then, after the children's offsets (`PostMovement`),
/// it flies the shots and fires the beam against the shields and hulls
/// where the tick left them, takes the hits, breaks the formations hit,
/// and aims and fires the turrets; last (`Cleanup`), it runs the waves.
///
/// All of that is the battle's, which runs while the game is `InGame`. A
/// tick with the refit screen open, when the game is `Paused`, runs the
/// screen (`Gameplay`), then does what it was asked (`PostMovement`).
///
/// A frame draws the map, the bars and the screen, then the shields and the
/// beams; the engine draws the trails and the particles.
///
/// # Errors
///
/// If the cooked assets cannot be loaded ([`Sheet::load`], [`Art::load`],
/// [`Tables::load`], [`Look::load`]), or the action map cannot be made.
fn game(app: App, opening: Opening) -> Result<App, Box<dyn Error>> {
    let app = app
        .collision_layers(&LAYERS)
        .register_component::<Helm>()
        .register_component::<Integrity>()
        .register_component::<Raider>()
        .register_component::<Turret>()
        .register_component::<Shot>()
        .register_component::<Flame>()
        .register_component::<Shield>()
        .register_component::<Beam>()
        .register_component::<Mount>()
        .add_timers::<Reload>()
        .add_timers::<Recharge>()
        .add_timers::<Cooled>()
        .add_timers::<Next>();
    let sheet = Sheet::load(&mut app.world().resource_mut())?;
    let art = Art::load(&app, &sheet)?;
    let (tables, stats) = Tables::load(&mut app.world().resource_mut(), &sheet)?;
    let look = Look::load(&app)?;
    let app = app
        .add_stats(stats)
        .add_actions(actions()?)
        .add_player_commands::<Order>()
        .insert_resource(art)
        .insert_resource(look)
        .insert_resource(Battle::new(opening))
        .insert_resource::<Loadout>(tables.starting)
        .insert_resource(Triggers::default())
        .insert_resource(Refit::new(&tables))
        .insert_resource(tables)
        .insert_resource(Hud::new())
        .insert_resource(StateMachine::new(GameState::InGame))
        .add_event::<Hit>()
        .add_event::<ShieldHit>()
        .on_enter(StateKind::InGame, "open_battle", battle::open_battle)
        .on_enter(StateKind::InGame, "refit_closed", refit::closed)
        .on_enter(StateKind::Paused, "refit_opened", refit::opened);
    #[cfg(feature = "dev")]
    let app = app.insert_resource(sheet).add_frame_system_with(
        FrameStage::Ui,
        "follow_tables",
        tables::follow_tables,
        Access::new()
            .reads_resource::<Arc<StatDefs>>()
            .writes_resource::<AssetServer>()
            .writes_resource::<Sheet>()
            .writes_resource::<Tables>()
            .writes_resource::<Refit>(),
    );
    let app = battle_systems(app)
        .add_fixed_system_in_with(
            StateKind::Paused,
            FixedStage::Gameplay,
            "refit_screen",
            refit::run_screen,
            Access::new()
                .reads_resource::<ActionState<Act>>()
                .reads_resource::<Input>()
                .reads_resource::<WindowSize>()
                .reads_resource::<VirtualResolution>()
                .reads_resource::<Tables>()
                .reads_resource::<Arc<StatDefs>>()
                .reads_resource::<Loadout>()
                .reads::<Player>()
                .reads::<Stats>()
                .writes_resource::<Look>()
                .writes_resource::<Refit>()
                .writes_resource::<PlayerCommands<Order>>(),
        )
        .add_fixed_system_in_with(
            StateKind::Paused,
            FixedStage::PostMovement,
            "take_orders",
            refit::take_orders,
            Access::new()
                .reads_resource::<PlayerCommands<Order>>()
                .reads_resource::<Art>()
                .reads_resource::<Tables>()
                .reads::<Player>()
                .reads::<Transform>()
                .reads::<Mount>()
                .writes_resource::<Loadout>()
                .writes_resource::<StateMachine>()
                .writes_resource::<Timers>()
                .writes::<Stats>()
                .writes::<Integrity>()
                .writes::<Shield>()
                .spawns(),
        )
        .add_frame_system_with(
            FrameStage::Camera,
            "follow_camera",
            battle::follow_camera,
            Access::new()
                .reads::<Player>()
                .reads::<Transform>()
                .reads::<PrevTransform>()
                .writes_resource::<RenderFrame>(),
        )
        .add_frame_system_with(
            FrameStage::Camera,
            "map_battle",
            hud::map_battle,
            Access::new()
                .reads_resource::<Art>()
                .reads::<Raider>()
                .reads::<Player>()
                .reads::<Transform>()
                .reads::<PrevTransform>()
                .writes_resource::<RenderFrame>(),
        )
        .add_frame_system_with(
            FrameStage::Ui,
            "follow_look",
            look::follow_look,
            Access::new()
                .reads_resource::<AssetServer>()
                .writes_resource::<Look>(),
        )
        .add_frame_system_with(
            FrameStage::Ui,
            "draw_hud",
            hud::draw_hud,
            Access::new()
                .reads_resource::<Art>()
                .reads_resource::<Input>()
                .reads_resource::<WindowSize>()
                .reads_resource::<VirtualResolution>()
                .reads_resource::<Tables>()
                .reads::<Integrity>()
                .reads::<Stats>()
                .reads::<Transform>()
                .reads::<PrevTransform>()
                .writes_resource::<Look>()
                .writes_resource::<Hud>()
                .writes_resource::<RenderFrame>(),
        )
        .add_frame_system_in_with(
            StateKind::Paused,
            FrameStage::Ui,
            "draw_refit_screen",
            refit::draw_screen,
            Access::new()
                .reads_resource::<Refit>()
                .writes_resource::<RenderFrame>(),
        )
        .add_frame_system_with(
            FrameStage::Extract,
            "draw_shields",
            shields::draw_shields,
            Access::new()
                .reads_resource::<Art>()
                .reads_resource::<Tables>()
                .reads::<Shield>()
                .reads::<Stats>()
                .reads::<Player>()
                .reads::<Transform>()
                .reads::<PrevTransform>()
                .writes_resource::<RenderFrame>(),
        )
        .add_frame_system_with(
            FrameStage::Extract,
            "draw_beams",
            beam::draw_beams,
            Access::new()
                .reads_resource::<Art>()
                .reads::<Beam>()
                .reads::<Transform>()
                .reads::<PrevTransform>()
                .writes_resource::<RenderFrame>(),
        );
    #[cfg(feature = "dev")]
    let app = app
        .add_debug_overlay(flight::HEADINGS)
        .add_fixed_system_with(
            FixedStage::PostMovement,
            "draw_headings",
            flight::draw_headings,
            Access::new()
                .reads::<Transform>()
                .reads::<Velocity>()
                .reads::<Helm>()
                .writes_resource::<nadir::DebugDraw>(),
        );
    Ok(app)
}

/// A system that runs in the ticks.
type TickSystem = fn(&World, &Tick);

/// Adds the systems of the battle's ticks to `app`, in the order they run,
/// each with the types it reads and writes, so that the parallel schedule
/// runs those that share none at the same time. They run while the game is
/// `InGame` alone, so that the battle holds still behind the refit screen.
fn battle_systems(app: App) -> App {
    let systems: [(FixedStage, &'static str, TickSystem, Access); 15] = [
        (
            FixedStage::Gameplay,
            "open_refit",
            refit::open,
            Access::new()
                .reads_resource::<ActionState<Act>>()
                .writes_resource::<StateMachine>(),
        ),
        (
            FixedStage::Gameplay,
            "reload",
            weapons::reload,
            Access::new()
                .reads_events::<TimerFired<Reload>>()
                .writes::<Turret>(),
        ),
        (
            FixedStage::Gameplay,
            "recharge",
            shields::recharge,
            Access::new()
                .reads_events::<TimerFired<Recharge>>()
                .reads_resource::<Tables>()
                .reads::<Stats>()
                .writes::<Shield>(),
        ),
        (
            FixedStage::Gameplay,
            "cool_beams",
            beam::cool_beams,
            Access::new()
                .reads_events::<TimerFired<Cooled>>()
                .writes::<Beam>(),
        ),
        (
            FixedStage::Gameplay,
            "fade_flashes",
            shields::fade_flashes,
            Access::new().writes::<Shield>(),
        ),
        (
            FixedStage::Gameplay,
            "steer_player",
            flight::steer_player,
            Access::new()
                .reads_resource::<ActionState<Act>>()
                .reads::<Player>()
                .writes_resource::<Triggers>()
                .writes::<Helm>(),
        ),
        (
            FixedStage::Gameplay,
            "pilot_raiders",
            raiders::pilot_raiders,
            Access::new()
                .reads_resource::<Tables>()
                .reads::<Player>()
                .reads::<Stats>()
                .reads::<Velocity>()
                .writes::<Raider>()
                .writes::<Transform>()
                .writes::<Steering>()
                .writes::<Helm>(),
        ),
        (
            FixedStage::Gameplay,
            "fly",
            flight::fly,
            Access::new()
                .reads_resource::<Tables>()
                .reads::<Helm>()
                .reads::<Stats>()
                .reads::<Steering>()
                .writes::<Transform>()
                .writes::<Velocity>(),
        ),
        (
            FixedStage::Gameplay,
            "burn_flames",
            weapons::burn_flames,
            Access::new()
                .reads::<Flame>()
                .reads::<Parent>()
                .reads::<Helm>()
                .writes::<Sprite>()
                .writes::<Trail>(),
        ),
        (
            FixedStage::PostMovement,
            "fly_shots",
            weapons::fly_shots,
            Access::new()
                .reads_resource::<Collisions>()
                .reads::<Player>()
                .reads::<Raider>()
                .reads::<Shield>()
                .writes::<Shot>()
                .writes::<Transform>()
                .sends_events::<Hit>()
                .sends_events::<ShieldHit>(),
        ),
        (
            FixedStage::PostMovement,
            "fire_beam",
            beam::fire_beam,
            Access::new()
                .reads_resource::<Collisions>()
                .reads::<Player>()
                .reads::<Raider>()
                .reads::<Shield>()
                .reads::<Helm>()
                .reads::<Transform>()
                .writes_resource::<Timers>()
                .writes::<Beam>()
                .sends_events::<Hit>()
                .sends_events::<ShieldHit>(),
        ),
        (
            FixedStage::PostMovement,
            "take_hits",
            weapons::take_hits,
            Access::new()
                .reads_events::<Hit>()
                .reads_events::<ShieldHit>()
                .reads_resource::<Art>()
                .reads_resource::<AssetServer>()
                .reads::<Transform>()
                .reads::<Parent>()
                .writes_resource::<Timers>()
                .writes_resource::<Particles>()
                .writes_resource::<Audio>()
                .writes::<Shield>()
                .writes::<Integrity>(),
        ),
        (
            FixedStage::PostMovement,
            "break_formation",
            raiders::break_formation,
            Access::new()
                .reads_events::<Hit>()
                .reads_events::<ShieldHit>()
                .writes::<Raider>(),
        ),
        (
            FixedStage::PostMovement,
            "aim_and_fire",
            weapons::aim_and_fire,
            Access::new()
                .reads_resource::<Art>()
                .reads_resource::<AssetServer>()
                .reads::<Player>()
                .reads::<Raider>()
                .reads::<Transform>()
                .reads::<Helm>()
                .reads::<Velocity>()
                .writes_resource::<Timers>()
                .writes_resource::<Audio>()
                .writes::<Turret>()
                .writes::<Parent>()
                .spawns(),
        ),
        (
            FixedStage::Cleanup,
            "run_battle",
            battle::run_battle,
            Access::new()
                .reads_events::<TimerFired<Next>>()
                .reads_resource::<Art>()
                .reads_resource::<Tables>()
                .reads_resource::<Arc<StatDefs>>()
                .reads_resource::<Loadout>()
                .reads::<Raider>()
                .reads::<Player>()
                .reads::<Transform>()
                .writes_resource::<Battle>()
                .writes_resource::<Timers>()
                .spawns(),
        ),
    ];
    systems
        .into_iter()
        .fold(app, |app, (stage, name, system, access)| {
            app.add_fixed_system_in_with(StateKind::InGame, stage, name, system, access)
        })
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;
    use std::path::Path;
    use std::time::Duration;

    use nadir::collision::Shape;
    use nadir::render::{SPRITE_INSTANCE_FLOATS, StripDraw, StripFill, StripVertex};

    use super::*;
    use crate::battle::{
        Kind, RESPAWN, STARS, WAVE_PAUSE, WAVE_RADIUS, spawn_ship, wave_bearing, wave_size,
    };
    use crate::flight::{heading, wrap};
    use crate::loadout::Item;
    use crate::raiders::{CLEARANCE, ENGAGE, FIRING_RANGE, RING, Way, v_slot};
    use crate::replay::TICK;
    use crate::shields::FLASH_TICKS;
    use crate::weapons::{
        FLAME_LAYER, HULL_LAYER, SHIELD_LAYER, SHOT_LAYER, SPARK_LAYER, Side, Weapon,
    };

    /// Both schedules, for the tests of what must be the same under each.
    pub(crate) const SCHEDULES: [ScheduleMode; 2] = [ScheduleMode::Serial, ScheduleMode::Parallel];

    /// The game, set up as `main` sets it, without a window, from the
    /// workspace's cooked assets, after its first frame, with no tick,
    /// which opens the battle.
    pub(crate) fn battle(opening: Opening) -> App {
        battle_under(opening, ScheduleMode::Serial)
    }

    /// [`battle`], under `schedule`: the parallel one with four workers,
    /// however many cores there are.
    pub(crate) fn battle_under(opening: Opening, schedule: ScheduleMode) -> App {
        battle_of(COOKED.as_ref(), opening, schedule)
    }

    /// [`battle`], from the cooked files in `assets`.
    #[cfg(feature = "dev")]
    pub(crate) fn battle_from(assets: &Path, opening: Opening) -> App {
        battle_of(assets, opening, ScheduleMode::Serial)
    }

    fn battle_of(assets: &Path, opening: Opening, schedule: ScheduleMode) -> App {
        let mut app = game(
            App::new(Config {
                assets: assets.into(),
                threads: match schedule {
                    ScheduleMode::Serial => Workers::Count(0),
                    ScheduleMode::Parallel => Workers::Count(4),
                },
                schedule,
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
    pub(crate) fn player(app: &App) -> Entity {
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

    /// The item whose id is `id`.
    pub(crate) fn item(app: &App, id: &str) -> Item {
        let item = app.world().resource::<Tables>().find(id);
        item.unwrap_or_else(|| panic!("no item `{id}`"))
    }

    /// The children of `ship` with a `T`.
    pub(crate) fn children<T: Component>(app: &App, ship: Entity) -> Vec<Entity> {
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
    pub(crate) fn run(app: &mut App, ticks: usize, events: &[nadir::Event]) {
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
                schedule: ScheduleMode::Serial,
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
    fn a_schedule_is_chosen_by_name_and_the_parallel_one_comes_with_workers() {
        for (args, schedule, threads) in [
            (&[][..], ScheduleMode::Serial, Workers::Count(0)),
            (
                &["--schedule", "serial"],
                ScheduleMode::Serial,
                Workers::Count(0),
            ),
            (
                &["--schedule", "parallel"],
                ScheduleMode::Parallel,
                Workers::Auto,
            ),
        ] {
            let options = options(args).expect("a schedule");
            assert_eq!(options.schedule, schedule, "{args:?}");
            let config = config(&options);
            assert_eq!((config.schedule, config.threads), (schedule, threads));
        }
        assert_eq!(
            options(&["--schedule", "both"]).expect_err("refused"),
            "there is no schedule `both`: try `serial` or `parallel`"
        );
        assert_eq!(
            options(&["--schedule"]).expect_err("refused"),
            "option `--schedule` needs a value"
        );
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
    fn only_the_timers_declare_no_access() {
        let app = battle(Opening::Quiet);
        let alone: Vec<_> = app
            .schedule()
            .describe()
            .filter(|system| system.access.is_none())
            .map(|system| system.name)
            .collect();
        assert_eq!(alone, ["nadir::timers"]);
    }

    #[test]
    fn the_battle_opens_with_the_ship_the_first_wave_in_a_v_and_the_stars() {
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
        // The wave holds formation in a V: its leader a wave's radius out,
        // the way of the first wave's bearing, and the others in their
        // slots behind it. Each faces the way the leader faces the ship,
        // and will circle the way of its place in the V.
        let raiders = world.read::<Raider>();
        let leader = raiders.entities()[0];
        let facing = wrap(wave_bearing(1) + PI);
        let lead = heading(wave_bearing(1)) * WAVE_RADIUS;
        for (k, (raider, &mind)) in (0..).zip(raiders.iter()) {
            let way = if k % 2 == 0 {
                Way::Clockwise
            } else {
                Way::Counterclockwise
            };
            let slot = v_slot(k);
            let wanted = Raider {
                way,
                leader: (k > 0).then_some(leader),
                slot,
                formed: true,
            };
            assert_eq!(mind, wanted);
            let at = transform(&app, raider);
            assert!(close(at.position, lead + slot.rotate(facing)), "{at:?}");
            assert_eq!(at.rotation, facing);
        }
        // Each ship has its shield, from its row and its stats; the
        // player's ship has its beam; each raider steers; and each flame
        // leaves a trail.
        let shields = world.read::<Shield>();
        let strong = Shield {
            points: 40.0,
            arc: PI,
            radius: 22.0,
            recharge: 240,
            flash: 0,
        };
        assert_eq!((shields.len(), shields.get(ship)), (4, Some(&strong)));
        let weak = Shield {
            points: 12.0,
            arc: 2.0944,
            radius: 20.0,
            recharge: 300,
            flash: 0,
        };
        for &raider in raiders.entities() {
            assert_eq!(shields.get(raider), Some(&weak));
        }
        let beams = world.read::<Beam>();
        let beam = Beam {
            from: Vec2::new(15.0, 0.0),
            reach: 240.0,
            damage: 0.75,
            most: 60,
            cooldown: 180,
            fired: 0,
            cooling: false,
            length: 0.0,
        };
        assert_eq!(
            (beams.entities(), beams.get(ship)),
            (&[ship][..], Some(&beam))
        );
        let steering = world.read::<Steering>();
        assert_eq!(steering.entities(), raiders.entities());
        assert!(steering.iter().all(|(_, it)| it.radius == CLEARANCE));
        assert_eq!(
            world.read::<Trail>().entities(),
            world.read::<Flame>().entities()
        );
        // The raiders' turrets wait out their grace; the player's are
        // ready.
        for (_, turret) in world.read::<Turret>().iter() {
            assert_eq!(turret.cooling, turret.side == Side::Raiders, "{turret:?}");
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

    /// The strips of this frame's `RenderFrame` on `layer`.
    pub(crate) fn strips(app: &App, layer: u8) -> Vec<(StripDraw, Vec<StripVertex>)> {
        let out = app.world().resource::<RenderFrame>();
        out.strips
            .iter()
            .filter(|(draw, _)| draw.layer == layer)
            .map(|(draw, vertices)| (*draw, vertices.to_vec()))
            .collect()
    }

    #[test]
    fn a_ships_flame_leaves_a_trail_as_bright_as_its_thrust() {
        let mut app = battle(Opening::Quiet);
        let ship = player(&app);
        let flame = children::<Flame>(&app, ship)[0];
        let trail = |app: &App| {
            let trails = app.world().read::<Trail>();
            trails.get(flame).cloned().expect("a trail")
        };
        run(&mut app, 59, &[key(Key::W, true)]);
        let before = transform(&app, flame).position;
        run(&mut app, 1, &[]);
        // Its 30 ticks and one more, the newest where the flame was as the
        // last tick started, each further back along the ship's way.
        let flying = trail(&app);
        let places: Vec<Vec2> = flying.places().collect();
        assert_eq!((flying.ticks(), places.len()), (30, 31));
        assert!(close(places[0], before), "{places:?}");
        assert!(places.windows(2).all(|it| it[1].x < it[0].x), "{places:?}");
        // As bright as the thrust, and drawn added under the hulls: the
        // ship's alone in a quiet battle.
        assert_eq!(flying.color, Color::rgb(110, 200, 255));
        let drawn = strips(&app, FLAME_LAYER);
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].0.blend, SpriteBlend::Additive);
        run(&mut app, 1, &[key(Key::W, false)]);
        assert_eq!(trail(&app).color.a, 60, "dim at rest");
    }

    #[test]
    fn each_kind_of_ship_has_a_flame_and_a_trail_of_its_own_under_its_hull() {
        let mut app = battle(Opening::Quiet);
        let raider = raider_at(&mut app, Vec2::new(300.0, 0.0), 0.0);
        let world = app.world();
        let (sprites, trails) = (world.read::<Sprite>(), world.read::<Trail>());
        for (ship, color, ticks, width) in [
            (player(&app), Color::rgb(110, 200, 255), 30, 5.0),
            (raider, Color::rgb(255, 120, 60), 20, 4.0),
        ] {
            assert_eq!(sprites.get(ship).expect("a sprite").layer, HULL_LAYER);
            let flames = children::<Flame>(&app, ship);
            assert_eq!(flames.len(), 1);
            let flame = sprites.get(flames[0]).expect("a sprite");
            assert_eq!((flame.layer, flame.color), (FLAME_LAYER, color));
            let trail = trails.get(flames[0]).expect("a trail");
            assert_eq!(
                (trail.color, trail.ticks(), trail.width),
                (color, ticks, width)
            );
        }
    }

    /// A quiet battle with the player's ship gone, with its turrets and
    /// its flame, so that a raider sits still: its pilot, with no ship to
    /// chase, asks nothing of it. The ship comes back after [`RESPAWN`]
    /// ticks, past the end of each test that uses it but the one of that.
    fn empty_sky() -> App {
        let mut app = battle(Opening::Quiet);
        wreck(&mut app);
        app
    }

    /// Takes the player's ship out of `app`, with its turrets and flame.
    pub(crate) fn wreck(app: &mut App) {
        let ship = player(app);
        let mut gone = children::<Turret>(app, ship);
        gone.extend(children::<Flame>(app, ship));
        gone.push(ship);
        let world = app.world_mut();
        for entity in gone {
            world.despawn(entity);
        }
    }

    /// Spawns a raider at `at`, turned by `rotation`, into `app`.
    pub(crate) fn raider_at(app: &mut App, at: Vec2, rotation: f32) -> Entity {
        let world = app.world();
        let raider = spawn_ship(world, &mut world.commands(), Kind::Raider, at, rotation);
        app.world_mut().apply_commands();
        raider
    }

    /// `ship`'s shield.
    fn shield(app: &App, ship: Entity) -> Shield {
        *app.world().read::<Shield>().get(ship).expect("a shield")
    }

    /// Takes down `ship`'s shield, which then lets everything through
    /// until a hit on it puts its recharge back: none can.
    fn drop_shield(app: &mut App, ship: Entity) {
        let mut shields = app.world_mut().write::<Shield>();
        shields.get_mut(ship).expect("a shield").points = 0.0;
    }

    /// Fires a player's shot from `from` with `velocity` into `app`, turned
    /// by `rotation`, the way it flies, as a turret's is: given, not worked
    /// out with the platform's `atan2`, which rounds `atan2(0, -600)` below
    /// π on macOS.
    fn fire(app: &mut App, from: Vec2, velocity: Vec2, rotation: f32) {
        let shot = Shot {
            side: Side::Player,
            velocity,
            ticks: 50,
            damage: 4.0,
        };
        let world = app.world_mut();
        world
            .spawn()
            .with(Transform {
                position: from,
                rotation,
            })
            .with(shot);
    }

    /// The tick's hits on hulls and on shields.
    fn hits(app: &App) -> (Vec<Hit>, Vec<ShieldHit>) {
        let world = app.world();
        let hulls = world.resource::<Events<Hit>>().tick_events().to_vec();
        let shields = world.resource::<Events<ShieldHit>>().tick_events().to_vec();
        (hulls, shields)
    }

    /// Flies a shot at the raider at `at`, turned by `rotation`, with its
    /// shield down, from `start` in the raider's own pixels with `velocity`
    /// in them, turned by `turn` in them the way it flies, until it meets
    /// the raider or 20 ticks pass. Returns the hits on its hull.
    fn shoot_at(
        at: Vec2,
        rotation: f32,
        start: Vec2,
        velocity: Vec2,
        turn: f32,
    ) -> (Vec<Hit>, Entity) {
        let mut app = empty_sky();
        let raider = raider_at(&mut app, at, rotation);
        drop_shield(&mut app, raider);
        fire(
            &mut app,
            at + start.rotate(rotation),
            velocity.rotate(rotation),
            rotation + turn,
        );
        for _ in 0..20 {
            app.update(TICK, &[]);
            let (hits, _) = hits(&app);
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
        let (hits, raider) = shoot_at(
            at,
            rotation,
            Vec2::new(60.0, -4.5),
            Vec2::new(-600.0, 0.0),
            PI,
        );
        assert_eq!(hits.len(), 1, "{hits:?}");
        let hit = hits[0];
        assert_eq!((hit.ship, hit.part, hit.damage), (raider, 1, 4.0));
        assert!(close(hit.local, Vec2::new(2.8, -4.5)), "{:?}", hit.local);
        assert!(close(hit.point, at + hit.local.rotate(rotation)));
        // The upper wing's tip, from ahead: its edge from (14, -9) to
        // (10, -12).
        let (hits, _) = shoot_at(
            at,
            rotation,
            Vec2::new(60.0, -11.0),
            Vec2::new(-600.0, 0.0),
            PI,
        );
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].part, 2);
        let tip = Vec2::new(14.0 - 4.0 * 2.0 / 3.0, -11.0);
        assert!(close(hits[0].local, tip), "{:?}", hits[0].local);
        // From above, past the body's nose: the upper wing, its edge from
        // (14, -9) to (10, -12), and not the lower one behind it.
        let (hits, _) = shoot_at(
            at,
            rotation,
            Vec2::new(12.0, -40.0),
            Vec2::new(0.0, 600.0),
            PI / 2.0,
        );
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
        let (hits, _) = shoot_at(at, -2.0, Vec2::new(60.0, 13.0), Vec2::new(-600.0, 0.0), PI);
        assert_eq!(hits, []);

        let mut app = empty_sky();
        let raider = raider_at(&mut app, at, 0.0);
        drop_shield(&mut app, raider);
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
                PI,
            );
        }
        run(&mut app, 12, &[]);
        assert_eq!(integrity(&app).points, 24.0 - 5.0 * 4.0);
        assert_eq!(app.world().read::<Shot>().len(), 0, "each shot went");
        // Their sparks live 0.3 s at most: 18 ticks.
        run(&mut app, 18, &[]);
        assert_eq!(app.world().resource::<Particles>().alive(), 0);
        // The sixth breaks it up, with its turret and its flame, in its
        // spark and an explosion of fire and embers: 10, 40 and 12.
        fire(
            &mut app,
            at + Vec2::new(40.0, 0.0),
            Vec2::new(-600.0, 0.0),
            PI,
        );
        let mut broke = None;
        for tick in 1..=6 {
            app.update(TICK, &[]);
            if !app.world().is_alive(raider) {
                broke = Some(tick);
                break;
            }
        }
        assert_eq!(broke, Some(3), "40 pixels at 10 a tick, less its nose's 10");
        let world = app.world();
        assert_eq!(world.read::<Turret>().len(), 0);
        assert_eq!(world.read::<Flame>().len(), 0);
        assert_eq!(world.resource::<Particles>().alive(), 10 + 40 + 12);
    }

    #[test]
    fn a_shot_that_meets_nothing_fades_after_its_ticks() {
        let mut app = empty_sky();
        fire(&mut app, Vec2::ZERO, Vec2::new(60.0, 0.0), 0.0);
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
    fn a_hit_sparks_where_it_lands_back_the_way_the_shot_came() {
        let mut app = empty_sky();
        let at = Vec2::new(100.0, 0.0);
        let raider = raider_at(&mut app, at, 0.0);
        drop_shield(&mut app, raider);
        fire(
            &mut app,
            at + Vec2::new(40.0, 0.0),
            Vec2::new(-600.0, 0.0),
            PI,
        );
        let mut hit = None;
        for _ in 0..10 {
            app.update(TICK, &[]);
            hit = hits(&app).0.first().copied();
            if hit.is_some() {
                break;
            }
        }
        let hit = hit.expect("a hit");
        assert_eq!((hit.heading, hit.weapon), (PI, Weapon::Shot));
        // Its sparks, drawn added over the shields, near where it met the
        // hull: each flies at most 180 pixels a second, so 3 in the frame
        // that started them.
        let sparks = |app: &App| {
            let out = app.world().resource::<RenderFrame>();
            let runs = out.particles.runs().to_vec();
            let instances = out.particles.instances().to_vec();
            let at: Vec<Vec2> = instances
                .chunks(SPRITE_INSTANCE_FLOATS)
                .map(|it| Vec2::new(it[0], it[1]))
                .collect();
            (runs, at)
        };
        let (runs, at) = sparks(&app);
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!(
            (runs[0].layer, runs[0].blend, runs[0].count),
            (SPARK_LAYER, SpriteBlend::Additive, 10)
        );
        assert!(at.iter().all(|it| it.distance(hit.point) <= 3.01), "{at:?}");
        // Back the way the shot came, within 0.9 radians of +X: each
        // farther out after a few ticks; and all gone after 0.3 s, the
        // longest a spark lives.
        run(&mut app, 5, &[]);
        let (_, at) = sparks(&app);
        assert_eq!(at.len(), 10);
        assert!(at.iter().all(|it| it.x > hit.point.x), "{at:?}");
        run(&mut app, 13, &[]);
        assert_eq!(app.world().resource::<Particles>().alive(), 0);
    }

    #[test]
    fn a_shot_from_ahead_stops_on_a_shield_and_one_from_the_side_reaches_the_hull() {
        let mut app = empty_sky();
        let at = Vec2::new(100.0, 0.0);
        let raider = raider_at(&mut app, at, 0.0);
        // From ahead, 10 pixels a tick: into the shield's circle of 20 at
        // the end of the fourth tick's flight, where its arc covers it.
        fire(
            &mut app,
            at + Vec2::new(60.0, 0.0),
            Vec2::new(-600.0, 0.0),
            PI,
        );
        run(&mut app, 3, &[]);
        assert_eq!(hits(&app), (vec![], vec![]));
        run(&mut app, 1, &[]);
        let blocked = ShieldHit {
            ship: raider,
            point: at + Vec2::new(20.0, 0.0),
            damage: 4.0,
            heading: PI,
            weapon: Weapon::Shot,
        };
        assert_eq!(hits(&app), (vec![], vec![blocked]));
        let integrity = |app: &App| {
            app.world()
                .read::<Integrity>()
                .get(raider)
                .map(|it| it.points)
        };
        assert_eq!(integrity(&app), Some(24.0));
        assert_eq!(
            (shield(&app, raider).points, shield(&app, raider).flash),
            (8.0, FLASH_TICKS)
        );
        // Its burst, blue, flies back out of the shield.
        let out = app.world().resource::<RenderFrame>();
        assert_eq!(out.particles.runs().len(), 1);
        drop(out);
        // From the side, 90° off its nose, outside its arc of 120°: on to
        // the hull, and the shield keeps what it had.
        fire(
            &mut app,
            at + Vec2::new(0.0, 60.0),
            Vec2::new(0.0, -600.0),
            -PI / 2.0,
        );
        let mut reached = Vec::new();
        for _ in 0..8 {
            app.update(TICK, &[]);
            let (hulls, shields) = hits(&app);
            assert_eq!(shields, []);
            reached.extend(hulls);
        }
        assert_eq!(reached.len(), 1, "{reached:?}");
        assert_eq!(integrity(&app), Some(20.0));
        assert_eq!(shield(&app, raider).points, 8.0);
    }

    #[test]
    fn a_shield_flashes_when_hit_and_is_drawn_as_bright_as_its_points() {
        let mut app = empty_sky();
        let at = Vec2::new(100.0, 0.0);
        let raider = raider_at(&mut app, at, 0.0);
        run(&mut app, 1, &[]);
        let arcs = |app: &App| {
            let drawn = strips(app, SHIELD_LAYER);
            let colors: Vec<Color> = drawn
                .iter()
                .map(|(_, vertices)| vertices[0].color)
                .collect();
            (
                drawn.iter().map(|(draw, _)| draw.blend).collect::<Vec<_>>(),
                colors,
            )
        };
        // Full: the raiders' color at 200 of 255.
        let full = Color::rgba(255, 90, 140, 200);
        assert_eq!(arcs(&app), (vec![SpriteBlend::Additive], vec![full]));
        // A shot from ahead meets the shield on its second tick.
        fire(
            &mut app,
            at + Vec2::new(40.0, 0.0),
            Vec2::new(-600.0, 0.0),
            PI,
        );
        run(&mut app, 2, &[]);
        assert_eq!(shield(&app, raider).flash, FLASH_TICKS);
        let white = Color::rgb(235, 248, 255);
        assert_eq!(arcs(&app).1, [white]);
        // White for its flash's ticks, that one among them; then two
        // thirds full: 70 + 130 × 2/3.
        run(&mut app, FLASH_TICKS as usize - 1, &[]);
        assert_eq!(arcs(&app).1, [white]);
        run(&mut app, 1, &[]);
        assert_eq!(arcs(&app).1, [Color::rgba(255, 90, 140, 157)]);
    }

    #[test]
    fn a_shield_with_no_points_lets_shots_through_until_it_recharges() {
        let mut app = empty_sky();
        let at = Vec2::new(100.0, 0.0);
        let raider = raider_at(&mut app, at, 0.0);
        // Three shots from ahead take its 12 points; it drops on the third
        // tick, which puts its recharge 300 ticks on.
        for k in 0..3 {
            fire(
                &mut app,
                at + Vec2::new(30.0 + 10.0 * k as f32, 0.0),
                Vec2::new(-600.0, 0.0),
                PI,
            );
        }
        let mut last = 0;
        for tick in 1..=3 {
            app.update(TICK, &[]);
            if !hits(&app).1.is_empty() {
                last = tick;
            }
        }
        assert_eq!((last, shield(&app, raider).points), (3, 0.0));
        run(&mut app, 1, &[]);
        assert_eq!(
            strips(&app, SHIELD_LAYER).len(),
            0,
            "a shield that is down is not drawn"
        );
        // The fourth flies on to the hull.
        fire(
            &mut app,
            at + Vec2::new(40.0, 0.0),
            Vec2::new(-600.0, 0.0),
            PI,
        );
        run(&mut app, 3, &[]);
        let integrity = app
            .world()
            .read::<Integrity>()
            .get(raider)
            .map(|it| it.points);
        assert_eq!(integrity, Some(20.0));
        // Full again on tick 303, 300 ticks after the hit that dropped it,
        // and not before: this is tick 7.
        run(&mut app, 302 - 7, &[]);
        assert_eq!(shield(&app, raider).points, 0.0);
        run(&mut app, 1, &[]);
        assert_eq!(shield(&app, raider).points, 12.0);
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
        turrets.get_mut(turret).expect("a turret").cooling = false;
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

    /// The player's ship's beam.
    fn beam(app: &App) -> Beam {
        let ship = player(app);
        *app.world().read::<Beam>().get(ship).expect("a beam")
    }

    /// A raider at `at`, turned by `rotation`, that stays there: its
    /// stats let it go and turn at no speed.
    fn moored_raider(app: &mut App, at: Vec2, rotation: f32) -> Entity {
        let raider = raider_at(app, at, rotation);
        let ids = app.world().resource::<Tables>().ids;
        let mut stats = app.world_mut().write::<Stats>();
        let stats = stats.get_mut(raider).expect("stats");
        for still in [ids.top_speed, ids.turn_rate] {
            stats.0.set_base(still, 0.0);
        }
        raider
    }

    #[test]
    fn the_beam_stops_at_the_first_shield_or_hull_it_meets_and_hurts_it_each_tick() {
        let mut app = battle(Opening::Quiet);
        // Facing the player's ship, 120 pixels ahead of it: its shield's
        // arc 100 pixels out, its nose 110.
        let at = Vec2::new(120.0, 0.0);
        let raider = moored_raider(&mut app, at, PI);
        let (mut lengths, mut alive) = (Vec::new(), Vec::new());
        let (mut shielded, mut hulled) = (Vec::new(), Vec::new());
        let mut broke = None;
        for tick in 1..=60 {
            let events = if tick == 1 {
                vec![key(Key::LeftShift, true)]
            } else {
                Vec::new()
            };
            app.update(TICK, &events);
            lengths.push(beam(&app).length);
            if tick <= 4 {
                alive.push(app.world().resource::<Particles>().alive());
            }
            let (hulls, shields) = hits(&app);
            shielded.extend(shields.into_iter().map(|hit| (tick, hit)));
            hulled.extend(hulls.into_iter().map(|hit| (tick, hit)));
            if broke.is_none() && !app.world().is_alive(raider) {
                broke = Some(tick);
            }
        }
        // Its shield takes 0.75 a tick for 16 ticks, its 12 points, each
        // where the beam meets its arc.
        assert_eq!(shielded.len(), 16);
        for (k, &(tick, hit)) in (1..).zip(&shielded) {
            assert_eq!(tick, k);
            assert!(close(hit.point, Vec2::new(100.0, 0.0)), "{hit:?}");
            assert_eq!(
                (hit.ship, hit.damage, hit.heading, hit.weapon),
                (raider, 0.75, 0.0, Weapon::Beam)
            );
        }
        // It bursts into the shield's 12 particles each fourth tick of
        // the timers' clock, which counts from 1 with the first tick.
        assert_eq!(alive, [0, 0, 0, 12]);
        assert!(
            lengths[..16].iter().all(|&it| (it - 85.0).abs() < 1e-3),
            "{lengths:?}"
        );
        // Then its hull, at its nose, for the 32 ticks its 24 points last.
        assert_eq!(hulled.len(), 32);
        assert!(hulled.iter().zip(17..).all(|(&(tick, hit), k)| tick == k
            && hit.ship == raider
            && hit.weapon == Weapon::Beam));
        assert!(
            lengths[16..48].iter().all(|&it| (it - 95.0).abs() < 1e-3),
            "{lengths:?}"
        );
        // It broke up, and the beam reaches as far as it can.
        assert_eq!(broke, Some(48));
        assert!(lengths[48..].iter().all(|&it| it == 240.0), "{lengths:?}");
    }

    #[test]
    fn the_beam_is_drawn_from_the_nose_to_what_it_met() {
        let mut app = battle(Opening::Quiet);
        moored_raider(&mut app, Vec2::new(120.0, 0.0), PI);
        run(&mut app, 1, &[key(Key::LeftShift, true)]);
        let drawn = strips(&app, SHOT_LAYER);
        assert_eq!(drawn.len(), 1);
        let (draw, vertices) = &drawn[0];
        assert_eq!(
            (draw.fill, draw.blend),
            (StripFill::Repeat, SpriteBlend::Additive)
        );
        let xs = vertices.iter().map(|it| it.position.x);
        let (near, far) = xs.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
        assert!(
            (near - 15.0).abs() < 1e-3 && (far - 100.0).abs() < 1e-3,
            "{vertices:?}"
        );
        // Its texture repeats each 16 pixels along it.
        let us = vertices.iter().map(|it| it.u);
        let (low, high) = us.fold((f32::MAX, f32::MIN), |(a, b), u| (a.min(u), b.max(u)));
        assert!((high - low - 85.0 / 16.0).abs() < 1e-4, "{vertices:?}");
        // Let go, it is not drawn.
        run(&mut app, 1, &[key(Key::LeftShift, false)]);
        assert_eq!(strips(&app, SHOT_LAYER).len(), 0);
    }

    /// The ticks, from 1 to `ticks`, in which the player's ship's beam
    /// fired, with Shift pressed and released as `script` says, each at the
    /// start of its tick.
    fn beam_ticks(ticks: u32, script: &[(u32, bool)]) -> Vec<u32> {
        let mut app = battle(Opening::Quiet);
        let mut fired = Vec::new();
        for tick in 1..=ticks {
            let events: Vec<_> = script
                .iter()
                .filter(|&&(at, _)| at == tick)
                .map(|&(_, pressed)| key(Key::LeftShift, pressed))
                .collect();
            app.update(TICK, &events);
            if beam(&app).length > 0.0 {
                fired.push(tick);
            }
        }
        fired
    }

    #[test]
    fn the_beam_fires_for_a_second_at_most_then_cools_for_three() {
        let fired = beam_ticks(300, &[(1, true)]);
        let wanted: Vec<u32> = (1..=60).chain(241..=300).collect();
        assert_eq!(fired, wanted);
    }

    #[test]
    fn a_beam_let_go_cools_from_the_tick_it_is_let_go() {
        let fired = beam_ticks(200, &[(1, true), (11, false), (100, true)]);
        let wanted: Vec<u32> = (1..=10).chain(191..=200).collect();
        assert_eq!(fired, wanted);
    }

    /// The raiders of `app`, the wave's leader first.
    fn wave(app: &App) -> Vec<Entity> {
        app.world().read::<Raider>().entities().to_vec()
    }

    /// Whether each of `raiders` holds formation.
    fn formed(app: &App, raiders: &[Entity]) -> Vec<bool> {
        let minds = app.world().read::<Raider>();
        raiders
            .iter()
            .map(|&raider| minds.get(raider).is_some_and(|it| it.formed))
            .collect()
    }

    /// Makes the player's ship last: it sits still at the middle.
    fn lasting(app: &mut App) -> Entity {
        let ship = player(app);
        let mut integrity = app.world_mut().write::<Integrity>();
        integrity.get_mut(ship).expect("an integrity").points = 1e6;
        ship
    }

    #[test]
    fn a_hit_on_one_raider_breaks_its_waves_formation() {
        let mut app = battle(Opening::Battle);
        run(&mut app, 1, &[]);
        let raiders = wave(&app);
        // A shot at the last of the V, from its side.
        let side = transform(&app, raiders[2]);
        let across = heading(side.rotation + PI / 2.0);
        fire(
            &mut app,
            side.position + across * 40.0,
            across * -600.0,
            side.rotation - PI / 2.0,
        );
        let mut hit = None;
        for tick in 1..=10 {
            assert_eq!(formed(&app, &raiders), [true; 3], "before tick {tick}");
            app.update(TICK, &[]);
            let (hulls, shields) = hits(&app);
            if !(hulls.is_empty() && shields.is_empty()) {
                hit = Some(tick);
                break;
            }
        }
        assert!(hit.is_some(), "the shot met it");
        assert_eq!(formed(&app, &raiders), [false; 3]);
    }

    #[test]
    fn a_wave_whose_leader_is_gone_breaks_off() {
        let mut app = battle(Opening::Battle);
        run(&mut app, 1, &[]);
        let raiders = wave(&app);
        app.world_mut().despawn(raiders[0]);
        run(&mut app, 1, &[]);
        assert_eq!(formed(&app, &raiders[1..]), [false; 2]);
    }

    /// The outlines of `ship`'s hull's parts, in world pixels, where the
    /// last tick left it.
    fn outlines(app: &App, ship: Entity) -> Vec<Vec<Vec2>> {
        let at = transform(app, ship);
        let hulls = app.world().read::<Hull>();
        let parts = hulls.get(ship).expect("a hull").parts();
        let outline = |&Collider(part): &Collider| match part.shape {
            Shape::Polygon(polygon) => {
                let points = polygon.points().iter();
                let placed =
                    points.map(|&point| at.position + (part.offset + point).rotate(at.rotation));
                Some(placed.collect())
            }
            Shape::Aabb { .. } | Shape::Circle { .. } => None,
        };
        parts.iter().filter_map(outline).collect()
    }

    /// Whether two convex outlines overlap or touch: whether no edge of
    /// either separates them.
    fn overlap(a: &[Vec2], b: &[Vec2]) -> bool {
        let span = |outline: &[Vec2], axis: Vec2| {
            let dots = outline.iter().map(|point| point.dot(axis));
            dots.fold((f32::MAX, f32::MIN), |(low, high), it| {
                (low.min(it), high.max(it))
            })
        };
        let separates = |outline: &[Vec2]| {
            (0..outline.len()).any(|k| {
                let edge = outline[(k + 1) % outline.len()] - outline[k];
                let axis = Vec2::new(edge.y, -edge.x);
                let ((a_low, a_high), (b_low, b_high)) = (span(a, axis), span(b, axis));
                a_high < b_low || b_high < a_low
            })
        };
        !(separates(a) || separates(b))
    }

    /// Whether any part of `one`'s hull overlaps or touches any of
    /// `other`'s.
    fn hulls_meet(app: &App, one: Entity, other: Entity) -> bool {
        let (ours, theirs) = (outlines(app, one), outlines(app, other));
        ours.iter().any(|a| theirs.iter().any(|b| overlap(a, b)))
    }

    #[test]
    fn hulls_that_touch_meet_and_hulls_a_pixel_apart_do_not() {
        let mut app = empty_sky();
        let one = raider_at(&mut app, Vec2::new(0.0, 0.0), 0.0);
        // Nose to nose: both noses, 10 out, at (10, 0).
        let nose = raider_at(&mut app, Vec2::new(20.0, 0.0), PI);
        assert!(hulls_meet(&app, one, nose));
        // Nose to tail: the first's tail is at (-10, 0); this one's nose
        // a pixel short of it, and its prongs' tips at (-7, ±9), past the
        // first's at (-6, ±7) and (-8, ±5).
        let behind = raider_at(&mut app, Vec2::new(-21.0, 0.0), 0.0);
        assert!(!hulls_meet(&app, one, behind));
        // Half a pixel into the tail.
        let into = raider_at(&mut app, Vec2::new(-19.5, 60.0), 0.0);
        let tail = raider_at(&mut app, Vec2::new(0.0, 60.0), 0.0);
        assert!(hulls_meet(&app, tail, into));
    }

    #[test]
    fn a_wave_flies_its_v_breaks_off_near_the_ship_and_circles_it_firing_and_keeping_clear() {
        let mut app = battle(Opening::Battle);
        let ship = lasting(&mut app);
        let raiders = wave(&app);
        let (mut fired, mut hit, mut broke) = (0, 0, None);
        let mut ring = (f32::MAX, 0.0f32);
        for tick in 1..=900 {
            app.update(TICK, &[]);
            let at = |entity| transform(&app, entity).position;
            let center = at(ship);
            let lead = transform(&app, raiders[0]);
            match formed(&app, &raiders)[..] {
                [true, true, true] => {
                    // Each in its slot, within 2 pixels, the leader not
                    // yet near.
                    let minds = app.world().read::<Raider>();
                    for &raider in &raiders[1..] {
                        let slot = minds.get(raider).expect("a raider").slot;
                        let wanted = lead.position + slot.rotate(lead.rotation);
                        assert!(at(raider).distance(wanted) < 2.0, "tick {tick}");
                    }
                    assert!(lead.position.distance(center) > ENGAGE - 2.0, "tick {tick}");
                }
                [false, false, false] => {
                    let near = lead.position.distance(center);
                    let first = *broke.get_or_insert((tick, near));
                    assert!(first.1 < ENGAGE && first.1 > ENGAGE - 4.0, "{first:?}");
                }
                ref split => panic!("the wave split on tick {tick}: {split:?}"),
            }
            // No hull meets another's, the ship's among them.
            for (k, &raider) in raiders.iter().enumerate() {
                assert!(!hulls_meet(&app, raider, ship), "tick {tick}");
                for &other in &raiders[k + 1..] {
                    assert!(!hulls_meet(&app, raider, other), "tick {tick}");
                }
                if tick > 600 {
                    let distance = at(raider).distance(center);
                    ring = (ring.0.min(distance), ring.1.max(distance));
                }
            }
            // Each fires only within its firing range: its shot leaves its
            // turret's barrel, at most 25 pixels from where it was when
            // it chose to.
            let world = app.world();
            let shots = world.read::<Shot>();
            for (shot, flying) in shots.iter() {
                if flying.side == Side::Raiders && flying.ticks == 50 {
                    fired += 1;
                    let from = at(shot).distance(center);
                    assert!(from < FIRING_RANGE + 25.0, "tick {tick}: {from}");
                }
            }
            let (hulls, shields) = hits(&app);
            hit += hulls.iter().filter(|it| it.ship == ship).count();
            hit += shields.iter().filter(|it| it.ship == ship).count();
        }
        assert!(broke.is_some_and(|(tick, _)| tick > 120), "{broke:?}");
        // They circle in range for the last five seconds.
        assert!(ring.0 > RING - 10.0 && ring.1 < FIRING_RANGE, "{ring:?}");
        // Most of their shots reach the ship's shield or its hull.
        assert!(fired >= 12 && hit * 2 > fired, "{hit} of {fired} hit");
    }

    #[test]
    fn a_raider_with_no_ship_to_chase_slows_to_a_stop_and_holds_its_fire() {
        let mut app = empty_sky();
        let raider = raider_at(&mut app, Vec2::new(100.0, 0.0), 0.0);
        app.world_mut()
            .write::<Velocity>()
            .get_mut(raider)
            .expect("a velocity")
            .0 = Vec2::new(130.0, 0.0);
        // Slower each tick by its thrust's 200 a second, the way it goes.
        run(&mut app, 30, &[]);
        let world = app.world();
        let velocity = world.read::<Velocity>().get(raider).map(|it| it.0);
        let slower = Vec2::new(130.0 - 30.0 * 200.0 / 60.0, 0.0);
        assert!(
            velocity.is_some_and(|it| it.approx_eq(slower, 1e-3)),
            "{velocity:?}"
        );
        let helm = *world.read::<Helm>().get(raider).expect("a helm");
        assert!((helm.thrust - 30.0 / 130.0).abs() < 1e-5, "{helm:?}");
        assert_eq!(
            (helm.fire, helm.beam, helm.wish),
            (false, false, Vec2::ZERO)
        );
        run(&mut app, 10, &[]);
        let velocity = app.world().read::<Velocity>().get(raider).map(|it| it.0);
        assert_eq!(velocity, Some(Vec2::ZERO));
    }

    #[test]
    fn the_next_wave_comes_on_its_timer_once_the_raiders_are_gone() {
        let mut app = battle(Opening::Battle);
        let raiders: Vec<Entity> = app.world().read::<Raider>().entities().to_vec();
        for raider in raiders {
            app.world_mut().despawn(raider);
        }
        // The tick that finds them gone sets the timer, which fires the
        // pause's ticks on.
        run(&mut app, WAVE_PAUSE as usize, &[]);
        assert_eq!(app.world().read::<Raider>().len(), 0);
        run(&mut app, 1, &[]);
        assert_eq!(app.world().read::<Raider>().len(), 4);
        assert_eq!(app.world().resource::<Battle>().wave, 2);
        // One wave for one wait: no other timer was set.
        run(&mut app, WAVE_PAUSE as usize + 10, &[]);
        assert_eq!(app.world().read::<Raider>().len(), 4);
        assert_eq!(app.world().resource::<Battle>().wave, 2);
    }

    #[test]
    fn the_players_ship_comes_back_on_its_timer_after_it_breaks_up() {
        let mut app = empty_sky();
        run(&mut app, RESPAWN as usize, &[]);
        assert_eq!(app.world().read::<Player>().len(), 0);
        run(&mut app, 1, &[]);
        let ship = player(&app);
        assert_eq!(transform(&app, ship).position, Vec2::ZERO);
        assert_eq!(children::<Turret>(&app, ship).len(), 2);
        run(&mut app, RESPAWN as usize + 10, &[]);
        assert_eq!(app.world().read::<Player>().len(), 1, "one ship");
    }

    #[test]
    fn a_frame_draws_a_ship_between_its_last_two_ticks_turned_the_shorter_way() {
        let mut app = battle(Opening::Quiet);
        let ship = player(&app);
        let world = app.world_mut();
        // From just short of half a turn clockwise to just past it: across
        // ±π, a turn of 0.28, not 6.
        let from = Transform {
            position: Vec2::new(10.0, 20.0),
            rotation: 3.0,
        };
        let to = Transform {
            position: Vec2::new(30.0, -20.0),
            rotation: -3.0,
        };
        world
            .write::<PrevTransform>()
            .insert(ship, PrevTransform(from));
        world.write::<Transform>().insert(ship, to);
        let halfway = crate::battle::drawn(app.world(), ship, 0.5).expect("drawn");
        assert!(close(halfway.position, Vec2::new(20.0, 0.0)), "{halfway:?}");
        let turned = 3.0 + (2.0 * PI - 6.0) * 0.5;
        assert!((halfway.rotation - turned).abs() < 1e-5, "{halfway:?}");
        // At the start of the frame's span, and at its end.
        assert_eq!(crate::battle::drawn(app.world(), ship, 0.0), Some(from));
        let end = crate::battle::drawn(app.world(), ship, 1.0).expect("drawn");
        assert!(close(end.position, to.position) && wrap(end.rotation - to.rotation).abs() < 1e-5);
        // With no last tick, where it is.
        app.world_mut().write::<PrevTransform>().remove(ship);
        assert_eq!(crate::battle::drawn(app.world(), ship, 0.5), Some(to));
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

    #[cfg(feature = "dev")]
    #[test]
    fn the_headings_overlay_draws_each_ships_headings_while_f4_shows_it() {
        let mut app = battle(Opening::Quiet);
        raider_at(&mut app, Vec2::new(100.0, 40.0), 1.0);
        // The engine draws the overlays' lines as strips in the frame's UI,
        // a pixel of the window wide (M14.5): count the strips of a color.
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
