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

//! The fleet's replays, as the sandbox's (ADR-0025): `--record FILE`
//! writes the battle's input as it comes, `--replay FILE` plays one in
//! place of the keys, and `--headless` plays one with no window, as fast as
//! it runs. A recording holds the refit screen's orders beside each tick's
//! actions (ADR-0130), so that a weapon dragged by the mouse replays.
//!
//! Each logs how many ticks it recorded or played, and the world's hash
//! after them: a replay of a recording, on the same system, logs the same,
//! as every turn in the tick goes through nadir-core's own sine and cosine
//! (`flight.rs`). A recording logs when its window is closed; after a
//! failed write, it logs how many ticks reached its file.

use std::error::Error;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use nadir::input::{InputPlayer, InputRecorder};
use nadir::log::{error, info};
use nadir::prelude::*;
use nadir::{PlayerCommands, Replay, world_hash};

use crate::Act;
use crate::refit::Order;

/// One tick's length, as a frame: it runs one tick.
pub(crate) const TICK: Duration = Duration::from_nanos(16_666_667);

/// What `--record` shares between the game, which records each tick, and
/// `main`, which reports when the run is over. Behind a lock, not in a
/// `RefCell`, as the world's resources are `Send` and `Sync`.
#[derive(Clone)]
pub(crate) struct Recording(Arc<Mutex<Session>>);

/// A recording's state.
struct Session {
    recorder: InputRecorder<Act>,
    /// The tick's orders, as bytes: memory kept from tick to tick.
    orders: Vec<u8>,
    /// The file, until a write to it fails.
    file: Option<File>,
    path: PathBuf,
    /// The bytes of the recording written to the file so far.
    written: usize,
    /// The ticks recorded, and of those, the ticks written to the file.
    ticks: u64,
    ticks_written: u64,
    /// The world's hash after the last frame's ticks.
    hash: u64,
}

/// Records each of `app`'s ticks into a new file at `path`, written as the
/// ticks come, so that a crash keeps what came before it. It hashes the
/// world after each frame that runs a tick, which takes time and
/// allocates.
///
/// # Errors
///
/// If the file cannot be made or written.
pub(crate) fn record(app: App, path: &Path) -> Result<(App, Recording), Box<dyn Error>> {
    let cannot = |error| format!("cannot write the replay {}: {error}", path.display());
    let mut file = File::create(path).map_err(cannot)?;
    let recorder = InputRecorder::with_commands()?;
    file.write_all(recorder.bytes()).map_err(cannot)?;
    let recording = Recording(Arc::new(Mutex::new(Session {
        written: recorder.bytes().len(),
        recorder,
        orders: Vec::new(),
        file: Some(file),
        path: path.to_path_buf(),
        ticks: 0,
        ticks_written: 0,
        hash: world_hash(app.world()),
    })));
    let app = app
        .insert_resource(recording.clone())
        .add_fixed_system_with(
            FixedStage::Cleanup,
            "record_input",
            record_input,
            // The recording changes through a shared borrow, behind its lock.
            Access::new()
                .reads_resource::<ActionState<Act>>()
                .reads_resource::<PlayerCommands<Order>>()
                .writes_resource::<Recording>(),
        )
        // With no access, so it runs alone: it reads the whole world.
        .add_frame_system(FrameStage::Ui, "hash_recording", hash_recording);
    Ok((app, recording))
}

/// Adds this tick's actions and orders to the recording and its file, at
/// the end of the tick, once the refit screen has sent its orders.
fn record_input(world: &World, _tick: &Tick) {
    let state = world.resource::<ActionState<Act>>();
    let sent = world.resource::<PlayerCommands<Order>>();
    let recording = world.resource::<Recording>();
    let mut session = recording.session();
    let Session {
        recorder,
        orders,
        file,
        path,
        written,
        ticks,
        ticks_written,
        ..
    } = &mut *session;
    orders.clear();
    sent.encode(orders);
    recorder.record_with(&state, orders);
    *ticks += 1;
    if let Some(out) = file {
        match out.write_all(&recorder.bytes()[*written..]) {
            Ok(()) => *ticks_written += 1,
            Err(problem) => {
                error!(
                    "cannot write the replay {}: {problem}; it stops after {ticks_written} ticks",
                    path.display()
                );
                *file = None;
            }
        }
    }
    *written = recorder.bytes().len();
}

/// Notes the world's hash after the frame's ticks, if it had any: the
/// last is the one a replay of the recording should reach.
fn hash_recording(world: &World, _frame: &Frame) {
    if world.resource::<TickStats>().ticks == 0 {
        return;
    }
    let hash = world_hash(world);
    world.resource::<Recording>().session().hash = hash;
}

impl Recording {
    fn session(&self) -> MutexGuard<'_, Session> {
        // What was recorded before a panic is still the recording.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Logs the ticks recorded, and the world's hash after them; or, if
    /// the file was lost, how many ticks reached it.
    pub(crate) fn report(&self) {
        let session = self.session();
        if session.file.is_some() {
            info!(
                "recorded {} ticks into {}; world hash {:016x}",
                session.ticks,
                session.path.display(),
                session.hash
            );
        } else {
            error!(
                "recorded {} ticks, but only {} reached {}: a write failed",
                session.ticks,
                session.ticks_written,
                session.path.display()
            );
        }
    }

    /// The ticks recorded and written, and the world's hash after the last
    /// frame's ticks.
    #[cfg(test)]
    fn counts(&self) -> (u64, u64, u64) {
        let session = self.session();
        (session.ticks, session.ticks_written, session.hash)
    }
}

/// The ticks the replay played and the world's hash after them, once
/// logged at its end.
struct ReplayLogged(Option<(u64, u64)>);

/// Plays the replay in the file at `path` into `app`'s actions, from its
/// first tick ([`App::play_replay`]).
///
/// # Errors
///
/// If the file cannot be read, or is not a replay of the fleet's actions.
pub(crate) fn play(app: App, path: &Path) -> Result<App, Box<dyn Error>> {
    let bytes = fs::read(path)
        .map_err(|error| format!("cannot read the replay {}: {error}", path.display()))?;
    // The replay plays for the rest of the run, so its bytes live as long.
    let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    let player = InputPlayer::<Act>::new(bytes)
        .map_err(|error| format!("{} is not a replay of the fleet: {error}", path.display()))?;
    Ok(app
        .play_replay(player)
        .insert_resource(ReplayLogged(None))
        // With no access, so it runs alone: it reads the whole world.
        .add_fixed_system(FixedStage::Input, "log_replay_end", log_replay_end))
}

/// In the first tick after the replay, before the tick moves anything:
/// logs the ticks it played and the world's hash after them, once.
fn log_replay_end(world: &World, _tick: &Tick) {
    if world.resource::<ReplayLogged>().0.is_some() {
        return;
    }
    let replay = world.resource::<Replay>().clone();
    if let Some(logged) = log_end(&replay, world_hash(world)) {
        world.resource_mut::<ReplayLogged>().0 = Some(logged);
    }
}

/// Logs how the replay ended, if it has, and returns the ticks it played
/// and `hash`.
fn log_end(replay: &Replay, hash: u64) -> Option<(u64, u64)> {
    match *replay {
        Replay::Ended { ticks } => {
            info!("replayed {ticks} ticks; world hash {hash:016x}");
            Some((ticks, hash))
        }
        Replay::Failed { ticks, ref error } => {
            error!("the replay failed after {ticks} ticks: {error}; world hash {hash:016x}");
            Some((ticks, hash))
        }
        Replay::Playing { .. } => None,
    }
}

/// Runs `app`, which plays a replay, with no window: frames of one tick,
/// as fast as they run, until the replay ends. Then logs its ticks and the
/// world's hash after them, and returns both.
///
/// # Errors
///
/// If the replay has a damaged tick.
pub(crate) fn headless(mut app: App) -> Result<(u64, u64), Box<dyn Error>> {
    loop {
        let replay = app.world().resource::<Replay>().clone();
        match &replay {
            Replay::Playing { .. } => app.update(TICK, &[]),
            Replay::Ended { ticks } => {
                let hash = app.world_hash();
                log_end(&replay, hash);
                return Ok((*ticks, hash));
            }
            Replay::Failed { ticks, error } => {
                log_end(&replay, app.world_hash());
                return Err(format!("the replay failed after {ticks} ticks: {error}").into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process;

    use nadir::Event;

    use super::*;
    use crate::battle::Opening;
    use crate::loadout::{Loadout, Place, Slot};
    use crate::raiders::Raider;
    use crate::refit::tests::{dragging, pixel, windowed_under};
    use crate::tables::Tables;
    use crate::tests::{SCHEDULES, battle, battle_under, item, key, strips};
    use crate::weapons::{FLAME_LAYER, Integrity, SHIELD_LAYER, SHOT_LAYER};

    /// A file for a test's replay, which the test removes.
    fn replay_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("nadir-fleet-{name}-{}.nrpl", process::id()))
    }

    /// The ticks of the recorded fight.
    const FIGHT: usize = 600;

    /// Records ten seconds of a fight against the first wave: firing all
    /// along, ahead, then turning to port, then astern and to starboard,
    /// with the beam held for a while; under `schedule`.
    /// Returns the world's hash before the first tick and after each.
    fn record_a_fight(path: &Path, schedule: ScheduleMode) -> (Vec<u64>, Recording, App) {
        let battle = battle_under(Opening::Battle, schedule);
        let (mut app, recording) = record(battle, path).expect("a recording");
        let script = [
            (0, Key::Space, true),
            (0, Key::W, true),
            (90, Key::A, true),
            (200, Key::A, false),
            (260, Key::W, false),
            (260, Key::S, true),
            (300, Key::D, true),
            (330, Key::LeftShift, true),
            (400, Key::LeftShift, false),
            (420, Key::S, false),
            (480, Key::D, false),
        ];
        let mut hashes = vec![app.world_hash()];
        for frame in 0..FIGHT {
            let events: Vec<_> = script
                .iter()
                .filter(|&&(at, _, _)| at == frame)
                .map(|&(_, code, pressed)| key(code, pressed))
                .collect();
            app.update(TICK, &events);
            hashes.push(app.world_hash());
        }
        (hashes, recording, app)
    }

    /// Whether any raider was hit, or broken up, in `app`.
    fn raiders_were_hit(app: &App) -> bool {
        let world = app.world();
        let raiders = world.read::<Raider>();
        let integrity = world.read::<Integrity>();
        let stats = world.read::<Stats>();
        let whole = world.resource::<Tables>().ids.integrity;
        raiders.len() < 3
            || raiders.entities().iter().any(|&raider| {
                let left = integrity.get(raider).expect("an integrity").points;
                left < stats.get(raider).expect("stats").value(whole)
            })
    }

    #[test]
    fn a_recording_can_be_shared_between_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<Recording>();
    }

    #[test]
    fn a_recorded_fight_replays_to_the_same_world_whatever_the_frames_and_the_schedule() {
        let path = replay_file("fight");
        let (hashes, recording, live) = record_a_fight(&path, ScheduleMode::Serial);
        assert!(raiders_were_hit(&live), "the fight landed shots");
        assert_eq!(recording.counts(), (600, 600, hashes[FIGHT]));

        let pacing = [
            Duration::from_nanos(25_000_000),
            Duration::ZERO,
            Duration::from_nanos(4_166_667),
            Duration::from_nanos(66_666_667),
            Duration::from_nanos(8_333_333),
            TICK,
        ];
        for schedule in SCHEDULES {
            let mut app = play(battle_under(Opening::Battle, schedule), &path).expect("a replay");
            assert_eq!(app.world_hash(), hashes[0], "the same opening");
            let mut compared = 0;
            for frame in 0..5_000 {
                if !matches!(*app.world().resource::<Replay>(), Replay::Playing { .. }) {
                    break;
                }
                app.update(pacing[frame % pacing.len()], &[]);
                if let Replay::Playing { ticks } = *app.world().resource::<Replay>() {
                    let ticks = usize::try_from(ticks).expect("a few");
                    assert_eq!(
                        app.world_hash(),
                        hashes[ticks],
                        "after tick {ticks}, {schedule:?}"
                    );
                    compared += 1;
                }
            }
            assert_eq!(
                *app.world().resource::<Replay>(),
                Replay::Ended { ticks: 600 }
            );
            assert!(compared > 150, "{compared} frames compared");
            // The first live tick logs the replay's end, with the world as
            // its last tick left it.
            app.update(TICK, &[]);
            let logged = app.world().resource::<ReplayLogged>().0;
            assert_eq!(logged, Some((600, hashes[FIGHT])));
        }
        fs::remove_file(&path).expect("remove the replay's file");
    }

    #[test]
    fn a_fight_recorded_under_either_schedule_replays_headless_under_the_other() {
        let paths = ["headless-serial", "headless-parallel"].map(replay_file);
        let [serial, parallel] = [0, 1].map(|k| {
            let (hashes, recording, _) = record_a_fight(&paths[k], SCHEDULES[k]);
            assert_eq!(recording.counts(), (600, 600, hashes[FIGHT]));
            (hashes, fs::read(&paths[k]).expect("the replay's file"))
        });
        assert!(serial == parallel, "the same hashes and the same file");
        for (path, schedule) in paths.iter().zip([SCHEDULES[1], SCHEDULES[0]]) {
            let battle = battle_under(Opening::Battle, schedule);
            let played = headless(play(battle, path).expect("a replay"));
            fs::remove_file(path).expect("remove the replay's file");
            assert_eq!(played.expect("played"), (600, serial.0[FIGHT]));
        }
    }

    #[test]
    fn a_fight_draws_the_same_frames_under_both_schedules() {
        let path = replay_file("frames");
        record_a_fight(&path, ScheduleMode::Serial);
        let [mut serial, mut parallel] = SCHEDULES.map(|schedule| {
            play(battle_under(Opening::Battle, schedule), &path).expect("a replay")
        });
        fs::remove_file(&path).expect("remove the replay's file");
        // The frames halve the ticks, so that every other one draws the
        // ships between two.
        let layers = [FLAME_LAYER, SHOT_LAYER, SHIELD_LAYER];
        let mut seen = [false; 3];
        for frame in 0..2 * FIGHT {
            serial.update(TICK / 2, &[]);
            parallel.update(TICK / 2, &[]);
            let drawn = serial.world().resource::<RenderFrame>();
            let same = *drawn == *parallel.world().resource::<RenderFrame>();
            assert!(same, "frame {frame} differs");
            for (layer, seen) in layers.into_iter().zip(&mut seen) {
                *seen |= !strips(&serial, layer).is_empty();
            }
        }
        assert_eq!(seen, [true; 3], "the trails, the beam and the shields");
    }

    /// Records a fight with a refit in its middle: a second and a half of
    /// firing, then the screen, where the mouse drags the heavy cannon to
    /// the port wing, the keys carry the cutter to the nose, and `B` closes
    /// it with something carried by the mouse, which takes it twice; then
    /// four seconds more of the fight.
    /// Returns the world's hash and the loadout before the first tick and
    /// after each.
    fn record_a_refit(path: &Path) -> Vec<(u64, Loadout)> {
        let battle = windowed_under(Opening::Battle, ScheduleMode::Serial);
        let (mut app, _recording) = record(battle, path).expect("a recording");
        let now = |app: &App| (app.world_hash(), *app.world().resource::<Loadout>());
        let mut seen = vec![now(&app)];
        let mut frame = |app: &mut App, events: &[Event]| {
            app.update(TICK, events);
            seen.push(now(app));
        };
        let button = |button, pressed| Event::GamepadButton {
            id: nadir::GamepadId::from_raw(1),
            button,
            pressed,
        };
        frame(&mut app, &[key(Key::Space, true), key(Key::W, true)]);
        for _ in 0..90 {
            frame(&mut app, &[]);
        }
        frame(&mut app, &[key(Key::Space, false), key(Key::W, false)]);
        frame(&mut app, &[key(Key::Tab, true)]);
        frame(&mut app, &[key(Key::Tab, false)]);
        let (heavy, port) = (Place::Cell(0), Place::Slot(Slot::PortWing));
        for events in dragging(pixel(&app, heavy), pixel(&app, port)) {
            frame(&mut app, &events);
        }
        // The pointer leaves, so that it focuses nothing more; the focus is
        // on the port wing, where it dropped.
        frame(&mut app, &[Event::MouseMoved(Vec2::ZERO)]);
        for code in [
            Key::Right,
            Key::Right,
            Key::Right,
            Key::Enter,
            Key::Left,
            Key::Left,
            Key::Left,
            Key::Down,
            Key::Enter,
        ] {
            frame(&mut app, &[key(code, true)]);
            frame(&mut app, &[key(code, false)]);
        }
        // The mouse takes the ore, and `B` puts it back, then closes.
        let drag = dragging(pixel(&app, Place::Cell(5)), pixel(&app, Place::Cell(12)));
        for events in &drag[..4] {
            frame(&mut app, events);
        }
        for _ in 0..2 {
            assert!(app.world().resource::<StateMachine>().is(StateKind::Paused));
            frame(&mut app, &[button(GamepadButton::B, true)]);
            frame(&mut app, &[button(GamepadButton::B, false)]);
        }
        assert!(app.world().resource::<StateMachine>().is(StateKind::InGame));
        let fire = [key(Key::Space, true), key(Key::LeftShift, true)];
        frame(&mut app, &fire);
        for _ in 0..240 {
            frame(&mut app, &[]);
        }
        seen
    }

    #[test]
    fn a_refit_by_the_mouse_and_the_keys_replays_to_the_same_ship_and_world() {
        let path = replay_file("refit");
        let seen = record_a_refit(&path);
        let last = seen[seen.len() - 1].1;
        let app = battle(Opening::Quiet);
        let holds = |place, id| last.at(place) == Some(item(&app, id));
        assert!(holds(Place::Slot(Slot::PortWing), "heavy_cannon"));
        assert!(holds(Place::Slot(Slot::Nose), "cutter"));
        assert!(holds(Place::Cell(5), "ore"), "put back");

        for schedule in SCHEDULES {
            // Played in a window, over live input that drags other things:
            // the pointer over the hold, its button going down and up, and
            // keys.
            let mut app = play(windowed_under(Opening::Battle, schedule), &path).expect("a replay");
            assert_eq!(app.world_hash(), seen[0].0, "the same opening");
            for (tick, &(hash, loadout)) in seen.iter().enumerate().skip(1) {
                let at = Vec2::new(480.0 + (tick % 24) as f32 * 10.0, 200.0);
                let live = [
                    Event::MouseMoved(at),
                    Event::MouseButton {
                        button: MouseButton::Left,
                        pressed: tick % 8 < 4,
                    },
                    key(Key::Enter, tick % 6 < 3),
                    key(Key::Right, tick % 10 < 5),
                ];
                app.update(TICK, &live);
                let after = format!("after tick {tick}, {schedule:?}");
                assert_eq!(*app.world().resource::<Loadout>(), loadout, "{after}");
                assert_eq!(app.world_hash(), hash, "{after}");
            }
            // And with no window, as `--headless` plays it.
            let battle = battle_under(Opening::Battle, schedule);
            let played = headless(play(battle, &path).expect("a replay"));
            let ticks = seen.len() as u64 - 1;
            assert_eq!(played.expect("played"), (ticks, seen[seen.len() - 1].0));
        }
        fs::remove_file(&path).expect("remove the replay's file");
    }

    #[test]
    fn a_replay_that_is_not_one_of_the_fleet_is_refused() {
        let path = replay_file("not");
        fs::write(&path, b"NRPL").expect("write a cut replay");
        let refused = play(battle(Opening::Battle), &path);
        fs::remove_file(&path).expect("remove the file");
        let error = refused.err().expect("refused").to_string();
        assert!(error.contains("is not a replay of the fleet"), "{error}");
        let missing = play(battle(Opening::Battle), &replay_file("missing"));
        let error = missing.err().expect("refused").to_string();
        assert!(error.starts_with("cannot read the replay"), "{error}");
    }
}
