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

//! The diagnostics' tests: each check, the studio's settings, the log's
//! records, the metrics, the drops, and the channel's threads' work.
//!
//! The log is the process's, and the tests beside these log too, so a test
//! of the log's records looks for its own among them.

use std::collections::HashMap;
use std::env;
use std::io::{self, Cursor, Write};
use std::num::NonZeroU32;
use std::process::{self, Command};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::Duration;

use nadir_assets::{AssetServer, FinalizeCtx, Handle, OnFailure};
use nadir_audio::{PlayParams, Sound, SoundData};
use nadir_codec::Limits;
use nadir_collision::{PathRequest, TileGrid};
use nadir_core::log::{self, Level};
use nadir_core::time::Tick;
use nadir_core::{GenIndex, IVec2, Vec2};
use nadir_ecs::{Component, FixedStage, World};
use nadir_render::Texture;

use super::channel::{self, Line};
use super::checks::{ENGINE_CHECKS, EngineCheck};
use super::*;
use crate::level::tests::Memory;
use crate::{
    Animator, App, Clip, Collisions, Config, Group, Navigation, Parent, SaveId, Sprite, Transform,
    Velocity,
};

/// A frame one tick long: it runs one tick.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// Room in the channel for every record a test makes, and for the log's
/// records of the tests running beside it.
const ROOM: usize = 8_192;

/// The game's session of the codec's test vectors, each line as its writer
/// writes it.
const SESSION: &str = include_str!("../../../codec/tests/diagnostics/session.jsonl");

/// The studio's settings of the codec's test vectors, its `studio` line
/// first.
const CONTROL: &str = include_str!("../../../codec/tests/diagnostics/control.jsonl");

/// An app connected to a channel, as a studio would see it.
struct Demo {
    app: App,
    controls: SyncSender<Control>,
    records: Receiver<Record>,
}

impl Demo {
    /// `app`, connected, its channel's first line taken, with every check
    /// on but `tick_over_budget`, which times the ticks: a busy machine can
    /// make any tick of a test slow.
    fn of(app: App) -> Self {
        let demo = Self::timed(app);
        demo.control(Control::Check {
            name: "tick_over_budget".to_string(),
            on: false,
        });
        demo
    }

    /// `app`, connected, its channel's first line taken, with every check
    /// on.
    fn timed(mut app: App) -> Self {
        let (controls, records) = app.connect_diagnostics(ROOM);
        let first = records.try_recv().expect("the first line");
        assert!(matches!(first, Record::Diagnostics { .. }), "{first:?}");
        Self {
            app,
            controls,
            records,
        }
    }

    fn new() -> Self {
        Self::of(App::new(Config::default()))
    }

    fn world(&mut self) -> &mut World {
        self.app.world_mut()
    }

    /// Runs `frames` frames of a tick.
    fn frames(&mut self, frames: usize) {
        for _ in 0..frames {
            self.app.update(TICK, &[]);
        }
    }

    /// Runs a second of frames of a tick: 60, which end it.
    fn second(&mut self) {
        self.frames(60);
    }

    /// Sends a setting, as the studio does.
    fn control(&self, control: Control) {
        self.controls
            .send(control)
            .expect("the app holds the channel");
    }

    /// Every record sent so far, and not taken.
    fn records(&self) -> Vec<Record> {
        self.records.try_iter().collect()
    }

    /// The findings sent so far, and not taken.
    fn findings(&self) -> Vec<Finding> {
        self.records()
            .into_iter()
            .filter_map(|record| match record {
                Record::Finding(finding) => Some(finding),
                _ => None,
            })
            .collect()
    }
}

/// An entity's id, as a finding names it.
fn id(entity: Entity, save_id: Option<u64>) -> Option<EntityId> {
    Some(EntityId {
        index: entity.index(),
        generation: entity.generation(),
        save_id,
    })
}

/// The finding of the engine's check `check`, of `count` faults, the first
/// at `tick`, of `entity`, saying `message`.
fn finding(
    check: EngineCheck,
    tick: u64,
    entity: Option<EntityId>,
    count: u32,
    message: &str,
) -> Finding {
    let (_, name, category, level) = ENGINE_CHECKS[check as usize];
    Finding {
        tick,
        category,
        check: name.to_string(),
        level,
        entity,
        count: NonZeroU32::new(count).expect("a count from 1"),
        message: message.to_string(),
    }
}

/// A handle that names no asset.
fn nothing<T>() -> Handle<T> {
    Handle::new(GenIndex::new(9, NonZeroU32::MIN))
}

#[test]
fn a_demo_build_reads_the_assets_the_variable_names_when_it_is_set() {
    let configured = || PathBuf::from("assets");
    assert_eq!(assets_folder(configured(), None), configured());
    assert_eq!(
        assets_folder(configured(), Some(OsString::new())),
        configured()
    );
    assert_eq!(
        assets_folder(
            configured(),
            Some(OsString::from("/games/field/target/cooked"))
        ),
        PathBuf::from("/games/field/target/cooked")
    );
    assert_eq!(
        assets_folder(configured(), Some(OsString::from("cooked"))),
        PathBuf::from("cooked")
    );
    assert_eq!(ASSETS_VARIABLE, "NADIR_ASSETS");
}

#[test]
fn the_engine_s_checks_are_in_the_order_of_their_enum_with_names_the_format_takes() {
    for (index, &(check, name, _, _)) in ENGINE_CHECKS.iter().enumerate() {
        assert_eq!(check as usize, index, "{name}");
        assert!(format::is_name(name), "{name}");
        assert!(
            ENGINE_CHECKS[..index].iter().all(|known| known.1 != name),
            "{name} is listed twice"
        );
    }
}

#[test]
fn the_first_line_names_the_format_s_version_the_game_and_the_engine() {
    let mut app = App::new(Config {
        title: format!("Ödland {}", "é".repeat(200)),
        ..Config::default()
    });
    let (_, records) = app.connect_diagnostics(ROOM);
    // The title is cut to 256 bytes, at a character's boundary: "Ödland "
    // is 8 bytes, and 124 of the é's 2 each fit after it.
    let game = format!("Ödland {}", "é".repeat(124));
    assert_eq!(game.len(), 256);
    assert_eq!(
        records.try_recv(),
        Ok(Record::Diagnostics {
            version: 1,
            game,
            engine: concat!("nadir ", env!("CARGO_PKG_VERSION")).to_string(),
        })
    );
}

#[test]
fn without_a_channel_the_checks_do_not_run_and_nothing_is_counted() {
    let mut app = App::new(Config::default());
    app.world_mut()
        .spawn()
        .with(Transform::at(Vec2::new(f32::NAN, 0.0)));
    for _ in 0..30 {
        app.update(TICK, &[]);
    }
    assert!(app.diagnostics.checks.iter().all(|check| check.count == 0));
    assert_eq!(
        app.diagnostics.ticks, 30,
        "the ticks are counted, for the log"
    );
}

#[test]
fn a_transform_that_is_not_finite_is_sent_once_a_second_with_its_count() {
    let mut demo = Demo::new();
    let fine = demo.world().spawn().with(Transform::at(Vec2::ONE)).id();
    let bad = demo
        .world()
        .spawn()
        .with(Transform {
            position: Vec2::new(f32::NAN, 2.0),
            rotation: 0.0,
        })
        .with(SaveId(7))
        .id();
    let spun = demo
        .world()
        .spawn()
        .with(Transform {
            position: Vec2::ZERO,
            rotation: f32::INFINITY,
        })
        .id();
    demo.frames(59);
    assert_eq!(demo.findings(), [], "nothing before the second ends");
    demo.frames(1);
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::TransformNotFinite,
            1,
            id(bad, Some(7)),
            120,
            "its `Transform` is not finite: position (NaN, 2), rotation 0",
        )]
    );
    // The next second starts afresh, its first fault the same.
    demo.second();
    let next = demo.findings();
    assert_eq!(next.len(), 1, "{next:?}");
    assert_eq!((next[0].tick, next[0].count.get()), (61, 120));
    let _ = (fine, spun);
}

#[test]
fn a_velocity_that_is_not_finite_is_found() {
    let mut demo = Demo::new();
    // No `Transform`: it does not move, so only its velocity is wrong.
    let bad = demo
        .world()
        .spawn()
        .with(Velocity(Vec2::new(f32::INFINITY, 0.0)))
        .id();
    demo.world().spawn().with(Velocity(Vec2::new(3.0, -4.0)));
    demo.second();
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::VelocityNotFinite,
            1,
            id(bad, None),
            60,
            "its `Velocity` is not finite: (inf, 0)",
        )]
    );
}

#[test]
fn an_entity_outside_the_level_is_found_and_one_on_its_edge_is_not() {
    let mut demo = Demo::of(crate::level::tests::app(true));
    demo.app.load_level("pond").expect("the pond, 16 × 16");
    let world = demo.world();
    world.spawn().with(Transform::at(Vec2::new(16.0, 16.0)));
    world.spawn().with(Transform::at(Vec2::ZERO));
    let east = world.spawn().with(Transform::at(Vec2::new(16.5, 4.0))).id();
    world.spawn().with(Transform::at(Vec2::new(-0.5, 4.0)));
    world.spawn().with(Transform::at(Vec2::new(4.0, 17.0)));
    demo.second();
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::OutsideLevel,
            1,
            id(east, None),
            180,
            "it is at (16.5, 4), outside the level `pond`, which spans (0, 0) to (16, 16)",
        )]
    );
}

#[test]
fn an_entity_is_held_against_the_level_of_its_own_group() {
    const BATTLE: Group = Group(1);
    let mut demo = Demo::of(crate::level::tests::app(true));
    demo.app
        .load_level_into("arena", BATTLE)
        .expect("the arena, 32 × 32");
    let world = demo.world();
    let far = Transform::at(Vec2::new(900.0, 4.0));
    // The main group has no level yet, and the group 2 never has one.
    let fleet = world.spawn().with(far).id();
    world.spawn().with(far).with(Group(2));
    // Inside the arena, though outside the pond that comes.
    world
        .spawn()
        .with(Transform::at(Vec2::new(20.0, 20.0)))
        .with(BATTLE);
    demo.second();
    assert_eq!(demo.findings(), []);

    demo.app.load_level("pond").expect("the pond, 16 × 16");
    demo.second();
    let outside = |entity, text| finding(EngineCheck::OutsideLevel, 61, id(entity, None), 60, text);
    assert_eq!(
        demo.findings(),
        [outside(
            fleet,
            "it is at (900, 4), outside the level `pond`, which spans (0, 0) to (16, 16)",
        )]
    );
    // The fleet joins the battle.
    demo.world().write::<Group>().insert(fleet, BATTLE);
    demo.second();
    let findings = demo.findings();
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(
        findings[0].message,
        "it is at (900, 4), outside the level `arena`, which spans (0, 0) to (32, 32)"
    );
}

#[test]
fn with_no_level_loaded_nothing_is_outside_it() {
    let mut demo = Demo::new();
    demo.world()
        .spawn()
        .with(Transform::at(Vec2::new(-1.0e6, 1.0e6)));
    demo.second();
    assert_eq!(demo.findings(), []);
}

/// Gives `child` a parent, `parent`, with no offset.
fn adopt(world: &World, child: Entity, parent: Entity) {
    world.write::<Parent>().insert(
        child,
        Parent {
            entity: parent,
            offset: Vec2::ZERO,
            rotation: 0.0,
        },
    );
}

#[test]
fn a_parent_that_is_not_alive_is_found() {
    let mut demo = Demo::new();
    let world = demo.world();
    let parent = world.spawn().with(Transform::default()).id();
    let child = world.spawn().with(Transform::default()).id();
    let grandchild = world.spawn().with(Transform::default()).id();
    adopt(world, child, parent);
    adopt(world, grandchild, child);
    world.despawn(parent);
    demo.second();
    // Only the child's own parent is dead; the grandchild's is alive.
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::ParentDead,
            1,
            id(child, None),
            60,
            &format!("its parent, {parent:?}, is not alive"),
        )]
    );
}

#[test]
fn a_planted_loop_of_parents_is_found_for_each_entity_whose_chain_loops() {
    let mut demo = Demo::new();
    let world = demo.world();
    let root = world.spawn().with(Transform::default()).id();
    let a = world.spawn().with(Transform::default()).id();
    let b = world.spawn().with(Transform::default()).id();
    let c = world.spawn().with(Transform::default()).id();
    let fine = world.spawn().with(Transform::default()).id();
    // `a` and `b` are each other's parents; `c` hangs from `a`; `fine`
    // from the root.
    adopt(world, a, b);
    adopt(world, b, a);
    adopt(world, c, a);
    adopt(world, fine, root);
    demo.second();
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::ParentLoop,
            1,
            id(a, None),
            180,
            "its parents loop: it is left where it is, and so is each entity in the loop",
        )]
    );
}

#[test]
fn an_entity_that_is_its_own_parent_loops() {
    let mut demo = Demo::new();
    let world = demo.world();
    let alone = world.spawn().with(Transform::default()).id();
    adopt(world, alone, alone);
    demo.frames(60);
    let findings = demo.findings();
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].check, "parent_loop");
    assert_eq!(findings[0].entity, id(alone, None));
}

#[test]
fn a_chain_of_more_than_eight_parents_is_found_and_one_of_eight_is_not() {
    let mut demo = Demo::new();
    let world = demo.world();
    let chain: Vec<Entity> = (0..11)
        .map(|_| world.spawn().with(Transform::default()).id())
        .collect();
    for pair in chain.windows(2) {
        adopt(world, pair[1], pair[0]);
    }
    demo.second();
    // The 10th and 11th have 9 and 10 parents above them; the 9th, 8.
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::ParentChainTooLong,
            1,
            id(chain[9], None),
            120,
            "it has more than 8 parents above it: it is left where it is",
        )]
    );
}

#[test]
fn a_texture_that_failed_shows_its_placeholder_and_is_found() {
    let mut demo = Demo::new();
    let texture = {
        let mut server = AssetServer::with_source(Memory(HashMap::new()), OnFailure::Placeholder);
        let texture = server.load::<Texture>("sprites/gone.qoi");
        server.finish_all_loads(&mut FinalizeCtx::new());
        demo.world().insert_resource(server);
        texture
    };
    assert_eq!(
        demo.world().resource::<AssetServer>().state(texture),
        Some(nadir_assets::LoadState::Failed)
    );
    let sprite = demo
        .world()
        .spawn()
        .with(Transform::default())
        .with(Sprite::new(texture, Vec2::ONE))
        .id();
    demo.second();
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::PlaceholderShown,
            1,
            id(sprite, None),
            60,
            "its texture `sprites/gone.qoi` failed to load: its placeholder shows",
        )]
    );
}

#[test]
fn a_sprite_whose_texture_is_neither_loaded_nor_loading_is_found() {
    let mut demo = Demo::new();
    let loading = demo
        .world()
        .resource_mut::<AssetServer>()
        .load::<Texture>("sprites/slow.qoi");
    demo.world()
        .spawn()
        .with(Transform::default())
        .with(Sprite::new(loading, Vec2::ONE));
    let gone = nothing::<Texture>();
    let sprite = demo
        .world()
        .spawn()
        .with(Transform::default())
        .with(Sprite::new(gone, Vec2::ONE))
        .id();
    demo.second();
    // A headless run makes no load: the first stays loading.
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::SpriteWithoutTexture,
            1,
            id(sprite, None),
            60,
            &format!(
                "its sprite's texture, {gone:?}, is neither loaded nor loading: it is not drawn"
            ),
        )]
    );
}

#[test]
fn an_animator_whose_clip_is_not_in_clips_is_found() {
    let mut demo = Demo::new();
    let clip = nothing::<Clip>();
    let walker = demo.world().spawn().with(Animator::new(clip)).id();
    demo.second();
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::ClipMissing,
            1,
            id(walker, None),
            60,
            &format!(
                "its `Animator` plays {clip:?}, which is not in `Clips`: it stays where it is"
            ),
        )]
    );
}

#[test]
fn a_tick_longer_than_4_ms_is_over_its_budget() {
    // The checks of a `Diagnostics` of its own, over an app's world, so
    // that the test says how long each tick took.
    let app = App::new(Config::default());
    let mut diagnostics = Diagnostics::new("Budget", Some(60));
    let (_controls, records) = diagnostics.connect(ROOM);
    for micros in [4_000, 4_010, 3_000, 9_250] {
        diagnostics.after_tick(app.world(), Duration::from_micros(micros));
    }
    diagnostics.end_second(app.world());
    let findings: Vec<Finding> = records
        .try_iter()
        .filter_map(|record| match record {
            Record::Finding(finding) => Some(finding),
            _ => None,
        })
        .collect();
    assert_eq!(
        findings,
        [finding(
            EngineCheck::TickOverBudget,
            2,
            None,
            2,
            "the tick took 4.01 ms, over its budget of 4 ms",
        )]
    );
}

/// Sleeps through the fourth tick, longer than a tick's budget.
fn slow_fourth(_: &World, tick: &Tick) {
    if tick.index == 3 {
        thread::sleep(Duration::from_millis(6));
    }
}

#[test]
fn the_app_times_each_tick_for_its_budget() {
    let mut demo = Demo::timed(App::new(Config::default()).add_fixed_system(
        FixedStage::Gameplay,
        "slow",
        slow_fourth,
    ));
    demo.second();
    let findings = demo.findings();
    assert_eq!(findings.len(), 1, "{findings:?}");
    let found = &findings[0];
    assert_eq!(found.check, "tick_over_budget");
    assert_eq!(
        (found.category, found.level),
        (Category::Timing, Severity::Warn)
    );
    assert_eq!(found.entity, None);
    // The fourth tick is over its budget; a busy machine can make others
    // slow too, so it is the last that can be first, and one of those
    // counted.
    assert!(
        (1..=4).contains(&found.tick) && (1..=60).contains(&found.count.get()),
        "{found:?}"
    );
    assert!(
        found.message.starts_with("the tick took ")
            && found.message.ends_with(" ms, over its budget of 4 ms"),
        "{}",
        found.message
    );
}

#[test]
fn a_frame_longer_than_the_hitch_is_found_and_one_as_long_is_not() {
    let mut demo = Demo::new();
    // `Config::default()` limits the rate to 60: a hitch is over 25 ms.
    demo.app.update(Duration::from_millis(25), &[]);
    demo.app.update(Duration::from_micros(25_100), &[]);
    demo.app.update(Duration::from_millis(40), &[]);
    demo.frames(55);
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::FrameHitch,
            3,
            None,
            2,
            "the frame took 25.1 ms, longer than 25.0 ms",
        )]
    );
}

#[test]
fn the_hitch_is_20_ms_or_one_and_a_half_frames_of_the_limit() {
    let ms = Duration::from_millis;
    assert_eq!(hitch(None), ms(20));
    assert_eq!(hitch(Some(0)), ms(20));
    assert_eq!(hitch(Some(1_000)), ms(20));
    assert_eq!(hitch(Some(75)), ms(20));
    assert_eq!(hitch(Some(60)), ms(25));
    assert_eq!(hitch(Some(30)), ms(50));
    assert_eq!(hitch(Some(1)), ms(1_500));
}

#[test]
fn the_audio_output_s_underruns_are_found_with_how_many() {
    let mut app = App::new(Config::default());
    let mixer = app.take_mixer().expect("no frame ran");
    let mut demo = Demo::of(app);
    // The first frame notes the counters as they are.
    mixer.count_underrun();
    demo.frames(1);
    for _ in 0..3 {
        mixer.count_underrun();
    }
    demo.frames(1);
    mixer.count_underrun();
    demo.frames(58);
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::AudioUnderrun,
            2,
            None,
            4,
            "the audio device ran out of sound to play",
        )]
    );
}

#[test]
fn a_voice_stolen_for_a_new_sound_is_found() {
    let mut app = App::new(Config::default());
    let mut mixer = app.take_mixer().expect("no frame ran");
    let mut demo = Demo::of(app);
    demo.frames(1);
    let sound = Sound::new(SoundData::new(1, 48_000, vec![0.25; 48_000]).expect("a second"));
    let params = PlayParams {
        max_instances: 1,
        ..PlayParams::default()
    };
    let mut out = vec![0.0; 1_600];
    for _ in 0..2 {
        demo.world()
            .resource::<nadir_audio::Audio>()
            .play_sound(&sound, params);
        mixer.render(&mut out, 2, 48_000);
    }
    demo.frames(59);
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::VoiceStolen,
            2,
            None,
            1,
            "a sounding voice stopped for a new sound: more sounds played at once than the mixer \
             has voices for, or than a sound's `max_instances`",
        )]
    );
}

#[test]
fn a_path_not_found_is_found_each_tick_while_it_is_the_last() {
    let mut demo = Demo::new();
    // A wall down the middle, from top to bottom.
    let mut grid = TileGrid::new(9, 3, 16.0, Vec2::ZERO);
    for y in 0..3 {
        grid.set_solid(IVec2::new(4, y), true);
    }
    demo.world().resource_mut::<Collisions>().set_grid(grid);
    let walker = demo.world().spawn().id();
    let request = PathRequest::new(Vec2::new(8.0, 24.0), Vec2::new(136.0, 24.0));
    demo.world()
        .resource_mut::<Navigation>()
        .request(walker, request);
    demo.second();
    assert_eq!(
        demo.findings(),
        [finding(
            EngineCheck::PathNotFound,
            1,
            id(walker, None),
            60,
            "no path was found for its last request",
        )]
    );
}

/// A component of the game's own: how much ammunition is left.
#[derive(Clone, Copy)]
struct Ammo(i32);

impl Component for Ammo {}

/// The game's check: no entity has negative ammunition.
fn ammo_not_negative(world: &World, faults: &mut Faults<'_>) {
    for (entity, ammo) in world.read::<Ammo>().iter() {
        if ammo.0 < 0 {
            faults.found(Some(entity), format_args!("its ammo is {}", ammo.0));
        }
    }
}

/// An app with the game's check `ammo_not_negative`, of `level`.
fn armed(level: Severity) -> Demo {
    let mut app =
        App::new(Config::default()).add_diagnostic("ammo_not_negative", level, ammo_not_negative);
    app.world_mut().register::<Ammo>();
    Demo::of(app)
}

#[test]
fn a_check_of_the_game_s_runs_after_each_tick_in_the_category_game() {
    let mut demo = armed(Severity::Error);
    demo.world().spawn().with(Ammo(3));
    let empty = demo.world().spawn().with(Ammo(-2)).with(SaveId(41)).id();
    demo.world().spawn().with(Ammo(-1));
    demo.second();
    assert_eq!(
        demo.findings(),
        [Finding {
            tick: 1,
            category: Category::Game,
            check: "ammo_not_negative".to_string(),
            level: Severity::Error,
            entity: id(empty, Some(41)),
            count: NonZeroU32::new(120).expect("120"),
            message: "its ammo is -2".to_string(),
        }]
    );
}

#[test]
fn a_check_of_a_name_the_format_refuses_or_one_already_there_is_not_added() {
    let app = App::new(Config::default())
        .add_diagnostic("Ammo", Severity::Error, ammo_not_negative)
        .add_diagnostic("parent_loop", Severity::Error, ammo_not_negative)
        .add_diagnostic("ammo", Severity::Warn, ammo_not_negative)
        .add_diagnostic("ammo", Severity::Error, ammo_not_negative);
    let names: Vec<&str> = app
        .diagnostics
        .checks
        .iter()
        .map(|check| check.name)
        .collect();
    assert_eq!(names.len(), ENGINE_CHECKS.len() + 1);
    assert_eq!(names.last(), Some(&"ammo"));
    assert_eq!(
        app.diagnostics.checks[ENGINE_CHECKS.len()].level,
        Severity::Warn
    );
    let tail = log::tail(log::RING_CAPACITY);
    for refused in [
        "the diagnostic `Ammo` is not added: a check's name is 1 to 64 ASCII lowercase letters, \
         digits and `_`, the first a letter",
        "the diagnostic `parent_loop` is not added: a check of that name is there already",
        "the diagnostic `ammo` is not added: a check of that name is there already",
    ] {
        assert!(
            tail.iter().any(|record| record.ends_with(refused)),
            "{refused}"
        );
    }
}

#[test]
fn a_message_is_cut_to_8_kib_at_a_character_s_boundary() {
    fn long(world: &World, faults: &mut Faults<'_>) {
        if faults.count() == 0 && world.entity_count() > 0 {
            // 1 + 2 × 5,000 bytes: the 8,192nd byte is inside an é.
            faults.found(None, format_args!("x{}", "é".repeat(5_000)));
        }
    }
    let mut demo =
        Demo::of(App::new(Config::default()).add_diagnostic("long", Severity::Info, long));
    demo.world().spawn();
    demo.second();
    let findings = demo.findings();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].message, format!("x{}", "é".repeat(4_095)));
    assert_eq!(findings[0].message.len(), 8_191);
    assert_eq!(
        findings[0].count.get(),
        1,
        "`count` lets a check stop early"
    );
}

#[test]
fn a_category_turned_off_stops_its_findings_and_drops_those_of_the_second() {
    let mut demo = Demo::new();
    demo.world()
        .spawn()
        .with(Transform::at(Vec2::new(f32::NAN, 0.0)))
        .with(Velocity(Vec2::new(f32::NAN, 0.0)));
    demo.world().spawn().with(Animator::new(nothing()));
    demo.frames(30);
    demo.control(Control::Category {
        category: Category::Runtime,
        on: false,
        level: Severity::Info,
    });
    demo.frames(30);
    let checks: Vec<String> = demo
        .findings()
        .into_iter()
        .map(|found| found.check)
        .collect();
    assert_eq!(checks, ["clip_missing"]);
    // On again, it finds them again.
    demo.control(Control::Category {
        category: Category::Runtime,
        on: true,
        level: Severity::Info,
    });
    demo.second();
    let checks: Vec<String> = demo
        .findings()
        .into_iter()
        .map(|found| found.check)
        .collect();
    assert_eq!(
        checks,
        [
            "transform_not_finite",
            "velocity_not_finite",
            "clip_missing"
        ]
    );
}

#[test]
fn a_category_sends_only_findings_as_severe_as_its_level() {
    let mut demo = armed(Severity::Warn);
    demo.world().spawn().with(Ammo(-1));
    for (level, sent) in [
        (Severity::Error, false),
        (Severity::Warn, true),
        (Severity::Info, true),
    ] {
        demo.control(Control::Category {
            category: Category::Game,
            on: true,
            level,
        });
        demo.second();
        assert_eq!(demo.findings().len(), usize::from(sent), "{level:?}");
    }
}

#[test]
fn a_check_turned_off_by_name_stops_and_the_others_of_its_category_go_on() {
    let mut demo = Demo::new();
    demo.world()
        .spawn()
        .with(Transform::at(Vec2::new(f32::NAN, 0.0)))
        .with(Velocity(Vec2::new(f32::NAN, 0.0)));
    demo.control(Control::Check {
        name: "transform_not_finite".to_string(),
        on: false,
    });
    demo.second();
    let checks: Vec<String> = demo
        .findings()
        .into_iter()
        .map(|found| found.check)
        .collect();
    assert_eq!(checks, ["velocity_not_finite"]);
}

#[test]
fn a_check_the_game_does_not_have_is_logged() {
    let mut demo = Demo::new();
    demo.control(Control::Check {
        name: "no_such_check".to_string(),
        on: false,
    });
    demo.frames(1);
    let said = "the studio turns off the check `no_such_check`, which the game does not have";
    assert!(
        log::tail(log::RING_CAPACITY)
            .iter()
            .any(|record| record.ends_with(said))
    );
}

#[test]
fn the_studio_sets_a_target_s_log_level_and_drops_it() {
    // A target of this test's alone: the log is the process's.
    const TARGET: &str = "nadir_diagnostics_probe::levels";
    let mut demo = Demo::new();
    assert!(!log::enabled(Level::Trace, TARGET));
    demo.control(Control::TargetLevel {
        target: TARGET.to_string(),
        level: Some(Level::Trace),
    });
    demo.frames(1);
    assert!(log::enabled(Level::Trace, TARGET));
    demo.control(Control::TargetLevel {
        target: TARGET.to_string(),
        level: None,
    });
    demo.frames(1);
    assert!(!log::enabled(Level::Trace, TARGET));
}

/// Logs a warning in the third tick, when two ticks have run.
fn warn_in_third(_: &World, tick: &Tick) {
    if tick.index == 2 {
        log::warn!("the tick probe, in a tick");
    }
}

/// The log's records sent so far whose message starts with `marker`.
fn logged(demo: &Demo, marker: &str) -> Vec<Log> {
    demo.records()
        .into_iter()
        .filter_map(|record| match record {
            Record::Log(log) if log.message.starts_with(marker) => Some(log),
            _ => None,
        })
        .collect()
}

#[test]
fn the_log_s_records_are_sent_with_the_ticks_run_when_they_were_written() {
    log::warn!("the tick probe, before the channel");
    let mut demo = Demo::of(App::new(Config::default()).add_fixed_system(
        FixedStage::Gameplay,
        "warn",
        warn_in_third,
    ));
    demo.frames(4);
    log::__log(
        Level::Error,
        "not a module path",
        format_args!("the tick probe, of an odd target"),
    );
    demo.frames(1);
    let target = "nadir::diagnostics::tests";
    let log = |tick, level, target: &str, message: &str| Log {
        tick,
        level,
        target: target.to_string(),
        message: message.to_string(),
    };
    assert_eq!(
        logged(&demo, "the tick probe"),
        [
            // The ring's records from before the channel opened.
            log(0, Level::Warn, target, "the tick probe, before the channel"),
            log(2, Level::Warn, target, "the tick probe, in a tick"),
            log(
                4,
                Level::Error,
                "unknown",
                "the tick probe, of an odd target"
            ),
        ]
    );
}

#[test]
fn a_log_record_longer_than_8_kib_is_cut_at_a_character_s_boundary() {
    let mut demo = Demo::new();
    // 15 + 2 × 5,000 bytes: the 8,192nd byte is the first of an é.
    log::info!("the long probe {}", "é".repeat(5_000));
    demo.frames(1);
    let logged = logged(&demo, "the long probe");
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0].message.len(), 8_191);
    assert_eq!(
        logged[0].message,
        format!("the long probe {}", "é".repeat(4_088))
    );
}

#[test]
fn a_log_line_reads_as_its_level_target_and_message() {
    let parse = channel::parse_log_line;
    assert_eq!(
        parse("2026-12-14T10:00:00.000Z INFO  nadir::app: the window is open"),
        Some((Level::Info, "nadir::app", "the window is open"))
    );
    assert_eq!(
        parse("2026-12-14T10:00:00.000Z ERROR nadir_audio: a: b: c"),
        Some((Level::Error, "nadir_audio", "a: b: c"))
    );
    assert_eq!(
        parse("2026-12-14T10:00:00.000Z TRACE x: \nline two"),
        Some((Level::Trace, "x", "\nline two"))
    );
    for line in [
        "",
        "2026-12-14T10:00:00.000Z",
        "2026-12-14T10:00:00.000Z LOUD  nadir: hi",
        "2026-12-14T10:00:00.000Z WARN  nadir has no colon",
    ] {
        assert_eq!(parse(line), None, "{line:?}");
    }
}

#[test]
fn the_metrics_of_a_second_are_sent_after_its_findings() {
    let mut demo = Demo::new();
    let world = demo.world();
    world.spawn().with(Transform::at(Vec2::new(f32::NAN, 0.0)));
    world.spawn();
    world.spawn();
    *world.resource_mut::<FrameStats>() = FrameStats {
        sprites: 40,
        batches: 3,
        chunks: 2,
        ui_batches: 1,
        view_draws: 4,
        ..FrameStats::default()
    };
    demo.second();
    let records: Vec<Record> = demo
        .records()
        .into_iter()
        .filter(|record| !matches!(record, Record::Log(_)))
        .collect();
    assert_eq!(records.len(), 2, "{records:?}");
    assert!(matches!(&records[0], Record::Finding(found) if found.count.get() == 60));
    let Record::Metrics(metrics) = records[1] else {
        panic!("the metrics last: {records:?}");
    };
    let mut expected = Metrics::default();
    expected.tick = 60;
    expected.frames = 60;
    expected.ticks = 60;
    expected.frame_us_mean = 16_666;
    expected.frame_us_max = 16_666;
    expected.entities = 3;
    expected.draw_calls = 3 + 2 + 1 + 4;
    expected.sprites = 40;
    // The times of the ticks and the allocations vary from run to run.
    expected.tick_us_mean = metrics.tick_us_mean;
    expected.tick_us_max = metrics.tick_us_max;
    expected.allocations = metrics.allocations;
    expected.allocations_max = metrics.allocations_max;
    assert_eq!(metrics, expected);
    assert!(metrics.tick_us_mean <= metrics.tick_us_max);
    assert!(metrics.allocations_max <= metrics.allocations);
    // The next second's tick is where it ends.
    demo.second();
    let next = demo.records().into_iter().find_map(|record| match record {
        Record::Metrics(metrics) => Some(metrics.tick),
        _ => None,
    });
    assert_eq!(next, Some(120));
}

#[test]
fn a_long_frame_ends_its_second_and_carries_at_most_half_a_second() {
    let mut demo = Demo::new();
    demo.app.update(Duration::from_millis(250), &[]);
    demo.app.update(Duration::from_millis(900), &[]);
    let seconds = |demo: &Demo| {
        demo.records()
            .into_iter()
            .filter(|record| matches!(record, Record::Metrics(_)))
            .count()
    };
    assert_eq!(seconds(&demo), 1);
    assert_eq!(
        demo.app.diagnostics.second.elapsed,
        Duration::from_millis(150)
    );
    // A frame past the clamp carries half a second.
    demo.app.update(Duration::from_secs(5), &[]);
    assert_eq!(seconds(&demo), 1);
    assert_eq!(demo.app.diagnostics.second.elapsed, SECOND / 2);
}

#[test]
fn records_the_channel_has_no_room_for_are_dropped_counted_and_told_once_there_is() {
    let (records_in, records) = sync_channel(2);
    let (_controls_in, controls) = sync_channel(1);
    let mut out = Out {
        link: Some(Link {
            records: records_in,
            controls,
        }),
        ..Out::default()
    };
    let metrics = |tick| {
        let mut metrics = Metrics::default();
        metrics.tick = tick;
        Record::Metrics(metrics)
    };
    for tick in 0..5 {
        out.send(metrics(tick));
    }
    assert_eq!((out.dropped, out.dropped_sent), (3, 0));
    // No room for the count either: it is dropped, and counted too.
    out.send_dropped();
    assert_eq!((out.dropped, out.dropped_sent), (4, 3));
    assert_eq!(
        records.try_iter().collect::<Vec<_>>(),
        [metrics(0), metrics(1)]
    );
    out.send_dropped();
    out.send_dropped();
    out.send(metrics(5));
    let total = NonZeroU64::new(4).expect("4");
    assert_eq!(
        records.try_iter().collect::<Vec<_>>(),
        [Record::Dropped { total }, metrics(5)]
    );
    assert_eq!((out.dropped, out.dropped_sent), (4, 4));
    assert!(out.link.is_some() && !out.lost);
}

#[test]
fn a_second_s_end_sends_its_findings_then_the_drops_then_its_metrics() {
    let mut demo = Demo::new();
    demo.world()
        .spawn()
        .with(Transform::at(Vec2::new(f32::NAN, 0.0)));
    demo.app.diagnostics.out.dropped = 7;
    demo.second();
    let kinds: Vec<&str> = demo
        .records()
        .iter()
        .filter_map(|record| match record {
            Record::Finding(_) => Some("finding"),
            Record::Dropped { total } if total.get() == 7 => Some("dropped"),
            Record::Metrics(_) => Some("metrics"),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, ["finding", "dropped", "metrics"]);
    // Told once.
    demo.second();
    assert!(
        !demo
            .records()
            .iter()
            .any(|record| matches!(record, Record::Dropped { .. }))
    );
}

#[test]
fn once_the_studio_s_end_is_gone_the_channel_closes_and_the_checks_stop() {
    let mut app = App::new(Config::default());
    let (_controls, records) = app.connect_diagnostics(ROOM);
    app.world_mut()
        .spawn()
        .with(Transform::at(Vec2::new(f32::NAN, 0.0)));
    drop(records);
    for _ in 0..60 {
        app.update(TICK, &[]);
    }
    assert!(app.diagnostics.out.link.is_none());
    assert!(
        log::tail(log::RING_CAPACITY)
            .iter()
            .any(|record| record.ends_with("the diagnostics channel closed: the checks stop"))
    );
    let counts = |app: &App| -> Vec<u32> {
        app.diagnostics
            .checks
            .iter()
            .map(|check| check.count)
            .collect()
    };
    let before = counts(&app);
    for _ in 0..10 {
        app.update(TICK, &[]);
    }
    assert_eq!(counts(&app), before, "no check runs");
}

#[test]
fn letting_go_of_the_channel_sends_the_second_s_findings_first() {
    let mut demo = Demo::new();
    let bad = demo
        .world()
        .spawn()
        .with(Transform::at(Vec2::new(f32::NAN, 0.0)))
        .id();
    demo.frames(30);
    demo.app.diagnostics.disconnect();
    // The channel closed: the records' iterator ends.
    let findings: Vec<Finding> = demo
        .records
        .iter()
        .filter_map(|record| match record {
            Record::Finding(finding) => Some(finding),
            _ => None,
        })
        .collect();
    assert_eq!(
        findings,
        [finding(
            EngineCheck::TransformNotFinite,
            1,
            id(bad, None),
            30,
            "its `Transform` is not finite: position (NaN, 0), rotation 0",
        )]
    );
}

#[test]
fn an_app_dropped_sends_the_second_s_findings() {
    let mut demo = Demo::new();
    demo.world()
        .spawn()
        .with(Transform::at(Vec2::new(f32::NAN, 0.0)));
    demo.frames(10);
    let Demo { app, records, .. } = demo;
    drop(app);
    let counts: Vec<u32> = records
        .iter()
        .filter_map(|record| match record {
            Record::Finding(finding) => Some(finding.count.get()),
            _ => None,
        })
        .collect();
    assert_eq!(counts, [10]);
}

#[test]
fn the_writer_writes_each_record_as_its_line_of_the_format() {
    let (send, records) = sync_channel(64);
    for line in SESSION.lines() {
        let record = format::read(line, Limits::default()).expect("a vector's line");
        send.send(record).expect("room");
    }
    drop(send);
    let written = channel::write_records(&records, Vec::new());
    assert_eq!(String::from_utf8(written).expect("UTF-8"), SESSION);
}

#[test]
fn the_writer_leaves_out_a_record_the_format_refuses() {
    let (send, records) = sync_channel(8);
    let log = |target: &str| {
        Record::Log(Log {
            tick: 1,
            level: Level::Info,
            target: target.to_string(),
            message: "hi".to_string(),
        })
    };
    for target in ["a", "not a path", "b"] {
        send.send(log(target)).expect("room");
    }
    drop(send);
    let written = channel::write_records(&records, Vec::new());
    assert_eq!(
        String::from_utf8(written).expect("UTF-8"),
        "{\"type\":\"log\",\"tick\":1,\"level\":\"info\",\"target\":\"a\",\"message\":\"hi\"}\n\
         {\"type\":\"log\",\"tick\":1,\"level\":\"info\",\"target\":\"b\",\"message\":\"hi\"}\n"
    );
}

/// An output that fails every write, and counts them.
#[derive(Default)]
struct Broken(usize);

impl Write for Broken {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        self.0 += 1;
        Err(io::Error::from(io::ErrorKind::BrokenPipe))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_writer_stops_at_the_first_write_that_fails() {
    let (send, records) = sync_channel(8);
    for _ in 0..3 {
        send.send(Record::Dropped {
            total: NonZeroU64::MIN,
        })
        .expect("room");
    }
    // The game still holds its end: the writer returns all the same.
    let broken = channel::write_records(&records, Broken::default());
    assert_eq!(broken.0, 1);
    assert_eq!(records.try_iter().count(), 2, "the rest left unread");
    drop(send);
}

/// An output that keeps apart what each write gave it.
#[derive(Default)]
struct Pieces(Vec<Vec<u8>>);

impl Write for Pieces {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.push(bytes.to_vec());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_writer_writes_each_line_in_one_piece() {
    // The standard output is locked for one write at a time: a line written
    // in two would let what the game prints into its middle.
    let (send, records) = sync_channel(64);
    for line in SESSION.lines() {
        let record = format::read(line, Limits::default()).expect("a vector's line");
        send.send(record).expect("room");
    }
    drop(send);
    let written = channel::write_records(&records, Pieces::default());
    let lines: Vec<&[u8]> = SESSION
        .as_bytes()
        .split_inclusive(|&b| b == b'\n')
        .collect();
    assert_eq!(written.0, lines);
}

/// Set in the child process of
/// [`what_the_game_prints_goes_out_whole_between_the_channel_s_lines`].
const PRINTS_CHILD: &str = "NADIR_DIAGNOSTICS_PRINTS_TEST";

/// That test, as the test binary names it.
const PRINTS_CHILD_TEST: &str =
    "diagnostics::tests::what_the_game_prints_goes_out_whole_between_the_channel_s_lines";

/// How many records the child sends, printing a line after each.
const PRINTS: u64 = 64;

/// The longest the child runs: it takes a moment, unless a print never
/// returns.
const PATIENCE: Duration = Duration::from_secs(30);

/// A record the child sends.
fn sent(number: u64) -> Record {
    Record::Log(Log {
        tick: number,
        level: Level::Info,
        target: "game".to_string(),
        message: format!("record {number}"),
    })
}

/// What the child prints after the record of that number: over 128 KiB,
/// which is more than a pipe holds (64 KiB on Linux). So each print waits
/// for the parent in the middle of its line, where a writer that did not
/// take the lock would write the record.
fn printed(number: u64) -> String {
    format!(
        "the game's line {number}: {}",
        "printed ".repeat(16 * 1_024)
    )
}

/// The standard output is the whole process's, so the channel gets a child
/// process's, which runs this test alone with [`PRINTS_CHILD`] set
/// ([`print_in_child`]).
#[test]
fn what_the_game_prints_goes_out_whole_between_the_channel_s_lines() {
    if env::var_os(PRINTS_CHILD).is_some() {
        print_in_child();
        return;
    }
    let output = Command::new(env::current_exe().expect("the test binary"))
        .args([
            PRINTS_CHILD_TEST,
            "--exact",
            "--nocapture",
            "--test-threads",
            "1",
        ])
        .env(PRINTS_CHILD, "1")
        .output()
        .expect("run the child");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");

    // The game's lines and the channel's, each in their own order: which of
    // the two threads writes first is up to the system.
    let stdout = String::from_utf8(output.stdout).expect("UTF-8");
    let mut prints = stdout
        .lines()
        .filter(|line| line.starts_with("the game's line "));
    let mut records = stdout.lines().filter(|line| line.starts_with('{'));
    for number in 0..PRINTS {
        // Too long a line to show in the message.
        assert!(
            prints.next() == Some(printed(number).as_str()),
            "the game's line {number} did not go out whole"
        );
        let record = format::write(&sent(number)).expect("a record's line");
        assert_eq!(records.next(), Some(record.trim_end()));
    }
}

/// The game of [`what_the_game_prints_goes_out_whole_between_the_channel_s_lines`]:
/// it prints a line as soon as the channel's writer has taken each record.
#[expect(
    clippy::print_stdout,
    reason = "what a game's own `println!` does is what the test is about"
)]
fn print_in_child() {
    // A print that never returns fails the test, and does not hang it.
    thread::spawn(|| {
        thread::sleep(PATIENCE);
        let _ = writeln!(io::stderr(), "a print had not returned in {PATIENCE:?}");
        process::exit(1);
    });
    // The harness has written the test's name, and no line break after it.
    println!();
    // A channel with no room: `send` returns once the writer has the record.
    let (records, out) = sync_channel(0);
    let (controls, _settings) = sync_channel(1);
    let stdio = channel::start(controls, out).expect("the channel's threads");
    for number in 0..PRINTS {
        records.send(sent(number)).expect("the writer takes it");
        println!("{}", printed(number));
    }
    // The writer takes one more, which the parent leaves out, only once it
    // has written the others. `finish` alone waits a second at most, and a
    // busy machine can take longer.
    records.send(sent(PRINTS)).expect("the writer takes it");
    drop(records);
    stdio.finish();
}

/// The settings `read_controls` sends from `input`.
fn controls_of(input: &[u8]) -> Vec<Control> {
    let (send, controls) = sync_channel(64);
    channel::read_controls(Cursor::new(input), &send);
    drop(send);
    controls.iter().collect()
}

#[test]
fn the_reader_sends_each_setting_after_the_studio_line() {
    let expected: Vec<Control> = CONTROL
        .lines()
        .skip(1)
        .map(|line| format::read_control(line, Limits::default()).expect("a vector's line"))
        .collect();
    assert_eq!(expected.len(), 14);
    assert_eq!(controls_of(CONTROL.as_bytes()), expected);
    // `\r\n` line breaks, and a last line with none, read the same.
    let crlf = CONTROL.replace('\n', "\r\n");
    assert_eq!(
        controls_of(crlf.trim_end_matches("\r\n").as_bytes()),
        expected
    );
}

#[test]
fn the_reader_leaves_out_the_lines_it_refuses_and_reads_on() {
    let check = r#"{"type":"check","name":"frame_hitch","on":false}"#;
    let mut input = Vec::new();
    for line in [
        check.as_bytes(),
        br#"{"type":"studio","version":1,"studio":"nadir-studio 0.5.0"}"#,
        br#"{"type":"studio","version":1,"studio":"again"}"#,
        b"not json",
        b"{\"type\":\"check\",\"name\":\"\xff\",\"on\":true}",
        format!(
            r#"{{"type":"check","name":"{}","on":true}}"#,
            "a".repeat(70_000)
        )
        .as_bytes(),
        b"",
        check.as_bytes(),
    ] {
        input.extend_from_slice(line);
        input.push(b'\n');
    }
    assert_eq!(
        controls_of(&input),
        [Control::Check {
            name: "frame_hitch".to_string(),
            on: false,
        }]
    );
    let tail = log::tail(log::RING_CAPACITY);
    for said in [
        "the studio's line 1 is refused: the first line must be its `studio` line",
        "the studio's line 3 is refused: a second `studio` line",
        "the studio's line 5 is refused: it is not UTF-8",
        "the studio's line 6 is refused: it is longer than 65536 bytes",
    ] {
        assert!(tail.iter().any(|record| record.ends_with(said)), "{said}");
    }
}

#[test]
fn the_reader_stops_at_a_newer_version() {
    let newer = r#"{"type":"studio","version":2,"studio":"nadir-studio 9.0.0"}"#;
    let check = r#"{"type":"check","name":"frame_hitch","on":false}"#;
    let studio = CONTROL.lines().next().expect("the studio line");
    // A newer `studio` line first, or after the studio's own: nothing
    // after it is read.
    assert_eq!(controls_of(format!("{newer}\n{check}\n").as_bytes()), []);
    assert_eq!(
        controls_of(format!("{studio}\n{newer}\n{check}\n").as_bytes()),
        []
    );
    let said = "the studio's settings are not read: its line 2: diagnostics error at `version`: \
                version 2 is newer than 1, the newest this reader takes";
    assert!(
        log::tail(log::RING_CAPACITY)
            .iter()
            .any(|record| record.ends_with(said))
    );
}

#[test]
fn the_reader_ends_once_the_game_lets_go_of_the_settings() {
    let (send, controls) = sync_channel(1);
    drop(controls);
    // It would block for ever on the second setting if it did not end.
    channel::read_controls(Cursor::new(CONTROL.as_bytes()), &send);
}

#[test]
fn a_line_is_read_up_to_its_limit_and_a_longer_one_dropped_whole() {
    let read = |input: &[u8], max: usize| {
        let mut input = io::BufReader::with_capacity(4, input);
        let mut line = Vec::new();
        let mut lines = Vec::new();
        loop {
            match channel::read_line(&mut input, &mut line, max).expect("in memory") {
                Line::End => return lines,
                Line::Read => lines.push(String::from_utf8_lossy(&line).into_owned()),
                Line::TooLong => lines.push("<too long>".to_string()),
            }
        }
    };
    assert_eq!(read(b"", 8), Vec::<String>::new());
    assert_eq!(read(b"abc", 8), ["abc"]);
    assert_eq!(read(b"abc\n\ndef\n", 8), ["abc\n", "\n", "def\n"]);
    // The limit, with `\r\n` after it, and one byte more.
    assert_eq!(read(b"12345678\r\n", 8), ["12345678\r\n"]);
    assert_eq!(read(b"123456789\r\nok\n", 8), ["<too long>", "ok\n"]);
    assert_eq!(read(b"1234567890123456789", 8), ["<too long>"]);
}

/// A tick with every check at work, and none finding a fault, allocates
/// nothing; `crates/engine/tests/diagnostics.rs` checks whole frames, alone
/// in its process.
#[test]
fn the_checks_run_over_a_world_without_faults_and_find_nothing() {
    let mut demo = armed(Severity::Info);
    let world = demo.world();
    let loading = world
        .resource_mut::<AssetServer>()
        .load::<Texture>("slow.qoi");
    let root = world
        .spawn()
        .with(Transform::at(Vec2::ONE))
        .with(Velocity(Vec2::ONE))
        .with(Sprite::new(loading, Vec2::ONE))
        .with(Ammo(1))
        .id();
    let child = world.spawn().with(Transform::default()).id();
    adopt(world, child, root);
    demo.second();
    assert_eq!(demo.findings(), []);
}
