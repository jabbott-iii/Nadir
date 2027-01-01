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

//! The particles of an app: emitter files as assets, emitters that follow
//! their entities, bursts, the cap and the pools kept for reuse, waiting
//! emitters, refusals, culling, groups, missing clips, steady frames that
//! allocate nothing, and hot reload under `dev`.

use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex, PoisonError};

use nadir_assets::{AssetPath, OnFailure, Source};
use nadir_codec::{Limits, json, kbj};
use nadir_core::time::Tick;
use nadir_core::{GenIndex, Rect, UVec2};
use nadir_ecs::FixedStage;
use nadir_render::{Camera2D, Texture, ViewLayers, ViewSlot, WorldView};

use super::*;
use crate::{App, ClipFrame, Config, Placement};

/// A test's files, by path, which it may change.
pub(crate) type Files = Arc<Mutex<HashMap<String, Vec<u8>>>>;

/// The files of [`Files`], as the app's assets, and under `dev` the
/// engine's own, for the debug UI's font.
struct Memory(Files);

impl Source for Memory {
    fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError> {
        let file = {
            let files = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            files.get(path.as_str()).cloned()
        };
        #[cfg(feature = "dev")]
        if file.is_none() {
            let nowhere = std::env::temp_dir().join("nadir-engine-no-assets");
            return crate::debug_ui::EngineFiles::new(nowhere).read(path);
        }
        file.ok_or(AssetError::NotFound)
    }
}

/// `text`, JSON, as the cook writes it: KBJ.
fn kbj_of(text: &str) -> Vec<u8> {
    let value = json::parse(text, Limits::default()).expect("the test's JSON");
    kbj::encode(&value, Limits::default()).expect("encodable")
}

/// An emitter file of `members`, and of particles that stand still for
/// 10 s and show the clip `sparks` unless `members` says otherwise.
fn file(members: &str) -> String {
    let mut text = String::from("{ ");
    for (name, value) in [
        ("lifetime", "[10, 10]"),
        ("speed", "[0, 0]"),
        ("scale", "[[0, 1]]"),
        ("color", r##"[[0, "#ffffff"]]"##),
        ("clip", r#""sparks""#),
    ] {
        if !members.contains(&format!("\"{name}\"")) {
            text.push_str(&format!("\"{name}\": {value}, "));
        }
    }
    text.push_str(members);
    text.push_str(" }");
    text
}

/// The texture of the clip `sparks`, which no frame here draws.
fn sparks_texture() -> Handle<Texture> {
    Handle::new(GenIndex::new(1, NonZeroU32::MIN))
}

/// The clip `sparks`: one frame of 6 × 8, its pivot in the middle, so that
/// each corner is 5 from it.
fn sparks() -> Clip {
    let mut frame = ClipFrame::new(sparks_texture(), Rect::new(Vec2::ZERO, Vec2::ONE), 100 * MS);
    frame.placement = Some(Placement {
        size: Vec2::new(6.0, 8.0),
        pivot: Vec2::splat(0.5),
    });
    Clip::new(vec![frame], Playback::Loop)
}

const MS: Duration = Duration::from_millis(1);

/// An app whose assets are `emitters`, each `(name, members)` as a file
/// `data/particles/<name>.kbj` of [`file`], loaded, with the clip
/// `sparks`; their handles, in order; and its files.
pub(crate) fn app(emitters: &[(&str, &str)]) -> (App, Vec<Handle<Emitter>>, Files) {
    let files: Files = Arc::default();
    {
        let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
        for (name, members) in emitters {
            files.insert(format!("data/particles/{name}.kbj"), kbj_of(&file(members)));
        }
    }
    let source = Memory(Arc::clone(&files));
    let mut app = App::new(Config::default())
        .insert_resource(AssetServer::with_source(source, OnFailure::Nothing));
    let handles = {
        let world = app.world_mut();
        world
            .resource_mut::<Clips>()
            .add_named("sparks", sparks())
            .expect("a free name");
        let mut server = world.resource_mut::<AssetServer>();
        emitters
            .iter()
            .map(|(name, _)| {
                server
                    .load_now::<Emitter>(
                        &format!("data/particles/{name}.kbj"),
                        &mut FinalizeCtx::new(),
                    )
                    .expect("the emitter")
            })
            .collect()
    };
    (app, handles, files)
}

/// The particles the last frame drew: each instance's position and
/// rotation.
fn drawn(app: &App) -> Vec<(Vec2, f32)> {
    let frame = app.world().resource::<RenderFrame>();
    frame
        .particles
        .instances()
        .chunks(15)
        .map(|it| (Vec2::new(it[0], it[1]), it[14]))
        .collect()
}

/// The emitter that [`pop`] bursts.
struct Pop(Handle<Emitter>);

/// Bursts [`Pop`]'s emitter each tick, along a line of 50 places.
fn pop(world: &World, tick: &Tick) {
    let emitter = world.resource::<Pop>().0;
    let x = (tick.index % 50) as f32;
    world
        .resource_mut::<Particles>()
        .burst(emitter, Vec2::new(x, 4.0), 0.0);
}

/// The app's particles.
fn particles(app: &App) -> nadir_ecs::Res<'_, Particles> {
    app.world().resource::<Particles>()
}

#[test]
fn an_emitter_file_is_an_asset_of_what_it_says() {
    let text = file(r#""capacity": 40, "rate": 12, "blend": "additive", "layer": 3"#);
    let decoded = Emitter::decode(
        &kbj_of(&text),
        &DecodeCtx::new("data/particles/smoke.kbj", Limits::default()),
    )
    .expect("an emitter");
    let value = json::parse(&text, Limits::default()).expect("the JSON");
    let expected = emitter::read(&value).expect("an emitter");
    let made = Emitter::finalize(decoded, &mut FinalizeCtx::new()).expect("made");
    assert_eq!(made.def(), &expected);
    assert_eq!((made.def().capacity, made.def().layer), (40, 3));

    // An emitter of no rate and no burst is refused, as its reader
    // refuses it.
    let bytes = kbj_of(&file(r#""capacity": 40"#));
    let Err(AssetError::Decode(error)) = Emitter::decode(
        &bytes,
        &DecodeCtx::new("data/particles/none.kbj", Limits::default()),
    ) else {
        panic!("not refused");
    };
    assert_eq!(Some(error), emitter::parse(&bytes, Limits::default()).err());
}

#[test]
fn an_entity_s_emitter_emits_from_its_offset_turned_with_it() {
    let (mut app, emitters, _) = app(&[(
        "spark",
        r#""capacity": 4, "bursts": [{ "at": 0, "count": 1 }]"#,
    )]);
    let mut emitter = ParticleEmitter::new(emitters[0]);
    emitter.offset = Vec2::new(4.0, 0.0);
    emitter.angle = 0.5;
    emitter.sort = SortMode::Fixed(7);
    let at = Vec2::new(40.0, 30.0);
    app.world_mut()
        .spawn()
        .with(Transform {
            position: at,
            rotation: FRAC_PI_2,
        })
        .with(emitter);
    app.update(TICK, &[]);
    // A quarter turn clockwise takes the offset from +x to +y.
    let offset = Vec2::new(4.0, 0.0).rotate(FRAC_PI_2);
    assert!((offset - Vec2::new(0.0, 4.0)).length() < 1e-6, "{offset:?}");
    assert_eq!(drawn(&app), [(at + offset, FRAC_PI_2 + 0.5)]);
    let frame = app.world().resource::<RenderFrame>();
    let runs = frame.particles.runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(
        (runs[0].texture, runs[0].sort, runs[0].count),
        (sparks_texture(), SortMode::Fixed(7), 1)
    );
    drop(frame);
    assert_eq!(
        (particles(&app).alive(), particles(&app).reserved()),
        (1, 4)
    );
}

#[test]
fn an_emitter_emits_where_its_entity_is_drawn_until_it_stops() {
    // Born 83.3 and 166.7 ms in, at 12 a second: one in each frame of
    // 100 ms, well inside it.
    let (mut app, emitters, _) = app(&[("trail", r#""capacity": 8, "rate": 12"#)]);
    let mut emitter = ParticleEmitter::new(emitters[0]);
    emitter.emitting = false;
    let ship = app
        .world_mut()
        .spawn()
        .with(Transform::at(Vec2::new(10.0, 10.0)))
        .with(emitter)
        .id();
    // Stopped, it makes nothing, and its emitting time stands still.
    app.update(100 * MS, &[]);
    assert_eq!(particles(&app).alive(), 0);

    // Moved and turned, then started: its particle is born where it is.
    let to = Transform {
        position: Vec2::new(50.0, 20.0),
        rotation: 1.0,
    };
    *app.world()
        .write::<Transform>()
        .get_mut(ship)
        .expect("placed") = to;
    app.world()
        .write::<ParticleEmitter>()
        .get_mut(ship)
        .expect("its emitter")
        .emitting = true;
    app.update(100 * MS, &[]);
    assert_eq!(drawn(&app), [(to.position, 1.0)]);
    app.update(100 * MS, &[]);
    assert_eq!(drawn(&app), [(to.position, 1.0), (to.position, 1.0)]);

    // Stopped again, its particles live on.
    app.world()
        .write::<ParticleEmitter>()
        .get_mut(ship)
        .expect("its emitter")
        .emitting = false;
    app.update(500 * MS, &[]);
    assert_eq!(particles(&app).alive(), 2);
}

#[test]
fn an_emitter_that_goes_leaves_its_particles_and_its_pool_for_the_next() {
    let (mut app, emitters, _) = app(&[(
        "puff",
        r#""capacity": 5, "lifetime": [0.25, 0.25], "bursts": [{ "at": 0, "count": 3 }]"#,
    )]);
    let world = app.world_mut();
    let first = world
        .spawn()
        .with(Transform::default())
        .with(ParticleEmitter::new(emitters[0]))
        .id();
    app.update(TICK, &[]);
    assert_eq!(particles(&app).alive(), 3);
    assert!(app.world_mut().despawn(first));
    app.update(TICK, &[]);
    assert_eq!(particles(&app).alive(), 3, "they live out their lives");
    app.update(300 * MS, &[]);
    assert_eq!(
        (particles(&app).alive(), particles(&app).reserved()),
        (0, 5)
    );

    // The next emitter of it takes the empty pool, and plays its burst
    // again.
    app.world_mut()
        .spawn()
        .with(Transform::default())
        .with(ParticleEmitter::new(emitters[0]));
    app.update(TICK, &[]);
    assert_eq!(
        (
            particles(&app).alive(),
            particles(&app).reserved(),
            particles(&app).pools.len()
        ),
        (3, 5, 1)
    );
}

#[test]
fn a_burst_plays_its_bursts_once_then_its_pool_waits_for_the_next() {
    // Bursts at 0 and 100 ms of particles that live 250 ms, in frames of
    // 60 ms.
    let (mut app, emitters, _) = app(&[(
        "pop",
        r#""capacity": 6, "lifetime": [0.25, 0.25],
            "bursts": [{ "at": 0, "count": 2 }, { "at": 0.1, "count": 3 }]"#,
    )]);
    let at = Vec2::new(10.0, 20.0);
    app.world()
        .resource_mut::<Particles>()
        .burst(emitters[0], at, 0.25);
    let mut alive = Vec::new();
    for _ in 0..6 {
        app.update(60 * MS, &[]);
        alive.push(particles(&app).alive());
    }
    // Born at 0 and at 100 ms; gone at 250 and at 350.
    assert_eq!(alive, [2, 5, 5, 5, 3, 0]);
    assert_eq!(particles(&app).reserved(), 6);

    // Again: the same pool, its bursts from the start.
    app.world()
        .resource_mut::<Particles>()
        .burst(emitters[0], at, 0.25);
    app.update(60 * MS, &[]);
    assert_eq!(drawn(&app), [(at, 0.25), (at, 0.25)]);
    assert_eq!(
        (particles(&app).reserved(), particles(&app).pools.len()),
        (6, 1)
    );
    assert_eq!(particles(&app).refused(), 0);
}

#[test]
fn a_burst_asked_for_in_a_tick_shows_in_that_frame() {
    let (app, emitters, _) = app(&[(
        "pop",
        r#""capacity": 2, "bursts": [{ "at": 0, "count": 2 }]"#,
    )]);
    let mut app =
        app.insert_resource(Pop(emitters[0]))
            .add_fixed_system(FixedStage::Gameplay, "pop", pop);
    app.update(TICK, &[]);
    let at = Vec2::new(0.0, 4.0);
    assert_eq!(drawn(&app), [(at, 0.0), (at, 0.0)]);
}

#[test]
fn a_burst_that_does_not_fit_under_the_cap_is_dropped_and_its_particles_refused() {
    let (mut app, emitters, _) = app(&[
        (
            "big",
            r#""capacity": 12000, "lifetime": [0.1, 0.1],
                "bursts": [{ "at": 0, "count": 5 }, { "at": 0.2, "count": 7 }]"#,
        ),
        (
            "wide",
            r#""capacity": 9000, "bursts": [{ "at": 0, "count": 4 }]"#,
        ),
    ]);
    let (big, wide) = (emitters[0], emitters[1]);
    {
        let mut particles = app.world().resource_mut::<Particles>();
        particles.burst(big, Vec2::ZERO, 0.0);
        particles.burst(big, Vec2::ZERO, 0.0);
        particles.burst(wide, Vec2::ZERO, 0.0);
    }
    app.update(TICK, &[]);
    // The first fits; the second and the wide one do not, and their
    // bursts' particles are refused.
    assert_eq!(
        (
            particles(&app).alive(),
            particles(&app).reserved(),
            particles(&app).refused()
        ),
        (5, 12000, 12 + 4)
    );

    // Once the big one's pool is empty, it makes room for the wide one.
    // (A frame is at most 250 ms.)
    app.update(200 * MS, &[]);
    app.update(200 * MS, &[]);
    assert_eq!(particles(&app).alive(), 0);
    assert_eq!(particles(&app).reserved(), 12000, "kept, empty");
    app.world()
        .resource_mut::<Particles>()
        .burst(wide, Vec2::ZERO, 0.0);
    app.update(TICK, &[]);
    assert_eq!(
        (
            particles(&app).alive(),
            particles(&app).reserved(),
            particles(&app).refused()
        ),
        (4, 9000, 16)
    );
}

#[test]
fn an_emitter_that_does_not_fit_waits_until_there_is_room() {
    let (mut app, emitters, _) = app(&[
        (
            "big",
            r#""capacity": 12000, "lifetime": [0.1, 0.1], "bursts": [{ "at": 0, "count": 3 }]"#,
        ),
        (
            "other",
            r#""capacity": 12000, "bursts": [{ "at": 0, "count": 2 }]"#,
        ),
    ]);
    let world = app.world_mut();
    let first = world
        .spawn()
        .with(Transform::default())
        .with(ParticleEmitter::new(emitters[0]))
        .id();
    world
        .spawn()
        .with(Transform::default())
        .with(ParticleEmitter::new(emitters[1]));
    app.update(TICK, &[]);
    assert_eq!((particles(&app).alive(), particles(&app).waiting()), (3, 1));
    // The first goes; its particles fade, and its pool is kept, then
    // dropped for the waiting one.
    app.world_mut().despawn(first);
    app.update(TICK, &[]);
    assert_eq!(particles(&app).waiting(), 1);
    app.update(200 * MS, &[]);
    assert_eq!((particles(&app).alive(), particles(&app).waiting()), (0, 1));
    app.update(TICK, &[]);
    assert_eq!(
        (
            particles(&app).alive(),
            particles(&app).waiting(),
            particles(&app).reserved()
        ),
        (2, 0, 12000)
    );
    assert_eq!(particles(&app).refused(), 0);
}

#[test]
fn a_full_pool_s_refusals_are_counted() {
    // 100 a second into a pool of 3: in 95 ms, 9 are due, the newest 3
    // kept; by 195 ms, 10 more, none kept. No birth is at a frame's end.
    let (mut app, emitters, _) = app(&[("hose", r#""capacity": 3, "rate": 100"#)]);
    app.world_mut()
        .spawn()
        .with(Transform::default())
        .with(ParticleEmitter::new(emitters[0]));
    app.update(95 * MS, &[]);
    assert_eq!((particles(&app).alive(), particles(&app).refused()), (3, 6));
    app.update(100 * MS, &[]);
    assert_eq!(
        (particles(&app).alive(), particles(&app).refused()),
        (3, 16)
    );
}

#[test]
fn a_pool_whose_box_misses_the_view_is_culled_and_counted() {
    let (mut app, emitters, _) = app(&[(
        "one",
        r#""capacity": 2, "bursts": [{ "at": 0, "count": 2 }]"#,
    )]);
    // The default camera's view, grown by half a pixel.
    let view = Camera2D::default().cull_rect(Config::default().virtual_resolution);
    assert_eq!(view.max.x, 240.5);
    // A frame's corners are 5 from its pivot: the first box only touches
    // the view, and the second overlaps it.
    let touching = Vec2::new(view.max.x + 5.0, 0.0);
    let inside = Vec2::new(view.max.x + 4.5, 0.0);
    {
        let mut particles = app.world().resource_mut::<Particles>();
        particles.burst(emitters[0], touching, 0.0);
        particles.burst(emitters[0], inside, 0.0);
    }
    app.update(TICK, &[]);
    assert_eq!(drawn(&app), [(inside, 0.0), (inside, 0.0)]);
    assert_eq!((particles(&app).alive(), particles(&app).culled()), (4, 2));
}

#[test]
fn a_pool_out_of_the_camera_s_view_is_drawn_for_a_view_of_its_layer() {
    let burst = r#""capacity": 1, "bursts": [{ "at": 0, "count": 1 }]"#;
    let (mut app, emitters, _) = app(&[
        ("low", &format!("{burst}, \"layer\": 1")),
        ("high", &format!("{burst}, \"layer\": 2")),
    ]);
    app = app.add_frame_system(nadir_ecs::FrameStage::Camera, "views", |world, _| {
        let camera = Camera2D {
            position: Vec2::new(1000.0, 0.0),
            ..Camera2D::default()
        };
        let mut view = WorldView::new(camera, UVec2::new(64, 64));
        view.layers = ViewLayers::only(2);
        let mut frame = world.resource_mut::<RenderFrame>();
        frame.views.set(ViewSlot::C, view);
    });
    {
        let mut particles = app.world().resource_mut::<Particles>();
        particles.burst(emitters[0], Vec2::new(1000.0, 0.0), 0.0);
        particles.burst(emitters[1], Vec2::new(1008.0, 0.0), 0.0);
    }
    app.update(TICK, &[]);
    assert_eq!(drawn(&app), [(Vec2::new(1008.0, 0.0), 0.0)]);
    assert_eq!((particles(&app).alive(), particles(&app).culled()), (2, 1));
}

/// The group of a battle's particles.
const BATTLE: Group = Group(1);

fn groups(app: &App) -> nadir_ecs::ResMut<'_, Groups> {
    app.world().resource_mut::<Groups>()
}

/// A game with an emitter and a burst in [`BATTLE`], in the rows 10 and 20,
/// and one of each out of it, in the rows 30 and 40: each of one particle
/// that flies right at 100 pixels a second. With the battle's entity.
fn battle_and_map() -> (App, Entity, Handle<Emitter>) {
    let (mut app, emitters, _) = app(&[(
        "spark",
        r#""capacity": 1, "speed": [100, 100], "bursts": [{ "at": 0, "count": 1 }]"#,
    )]);
    let spark = emitters[0];
    let world = app.world_mut();
    let mut spawn = |y: f32, group: Group| {
        world
            .spawn()
            .with(Transform::at(Vec2::new(0.0, y)))
            .with(ParticleEmitter::new(spark))
            .with(group)
            .id()
    };
    let ship = spawn(10.0, BATTLE);
    spawn(30.0, Group::MAIN);
    let mut particles = world.resource_mut::<Particles>();
    particles.burst_in(BATTLE, spark, Vec2::new(0.0, 20.0), 0.0);
    particles.burst(spark, Vec2::new(0.0, 40.0), 0.0);
    drop(particles);
    (app, ship, spark)
}

/// How far the particle drawn in each of `rows` has flown, if one is.
fn flown<const N: usize>(app: &App, rows: [u32; N]) -> [Option<f32>; N] {
    let drawn = drawn(app);
    rows.map(|row| {
        let mut in_row = drawn.iter().filter(|(at, _)| at.y == row as f32);
        let found = in_row.next().map(|(at, _)| at.x);
        assert_eq!(in_row.next(), None, "one in a row");
        found
    })
}

#[track_caller]
fn assert_flown(from: Option<f32>, to: Option<f32>, pixels: f32) {
    let went = to.expect("drawn") - from.expect("drawn");
    assert!((went - pixels).abs() < 1e-2, "{went}, not {pixels}");
}

#[test]
fn a_stopped_group_s_particles_stand_still_and_go_on() {
    let (mut app, ship, spark) = battle_and_map();
    app.update(100 * MS, &[]);
    let [emitted, burst, others @ ..] = flown(&app, [10, 20, 30, 40]);
    groups(&app).stop(BATTLE);
    app.update(200 * MS, &[]);
    assert_eq!(flown(&app, [10, 20]), [emitted, burst]);
    for (from, to) in others.into_iter().zip(flown(&app, [30, 40])) {
        assert_flown(from, to, 20.0);
    }
    // Its emitter gone, its particles are the group's still. What comes
    // meanwhile waits: a burst, and an emitter, which reserves no pool.
    app.world_mut().despawn(ship);
    app.world()
        .resource_mut::<Particles>()
        .burst_in(BATTLE, spark, Vec2::new(0.0, 50.0), 0.0);
    app.world_mut()
        .spawn()
        .with(Transform::at(Vec2::new(0.0, 60.0)))
        .with(ParticleEmitter::new(spark))
        .with(BATTLE);
    app.update(100 * MS, &[]);
    assert_eq!(flown(&app, [10, 20, 50, 60]), [emitted, burst, None, None]);
    assert_eq!(
        (particles(&app).alive(), particles(&app).reserved()),
        (4, 5)
    );
    groups(&app).start(BATTLE);
    app.update(100 * MS, &[]);
    let [first, second, third, fourth] = flown(&app, [10, 20, 50, 60]);
    assert_flown(emitted, first, 10.0);
    assert_flown(burst, second, 10.0);
    assert_eq!((third, fourth), (burst, emitted), "as the first two began");
}

#[test]
fn an_entity_that_changes_its_group_takes_its_particles_along() {
    let (mut app, ship, _) = battle_and_map();
    app.update(100 * MS, &[]);
    let [emitted] = flown(&app, [10]);
    let join = |app: &App, group| {
        *app.world()
            .write::<Group>()
            .get_mut(ship)
            .expect("it has one") = group;
    };
    // Out of the battle, they fly on while it sleeps.
    join(&app, Group::MAIN);
    groups(&app).sleep(BATTLE);
    app.update(200 * MS, &[]);
    let [flying] = flown(&app, [10]);
    assert_flown(emitted, flying, 20.0);
    // Back in it, they sleep with it.
    join(&app, BATTLE);
    app.update(100 * MS, &[]);
    assert_eq!(flown(&app, [10]), [None]);
    groups(&app).show(BATTLE);
    app.update(100 * MS, &[]);
    assert_eq!(flown(&app, [10]), [flying]);
}

#[test]
fn a_hidden_group_s_particles_are_neither_drawn_nor_counted_as_culled() {
    let (mut app, ..) = battle_and_map();
    app.update(100 * MS, &[]);
    let before = flown(&app, [10, 20]);
    groups(&app).hide(BATTLE);
    app.update(100 * MS, &[]);
    assert_eq!(flown(&app, [10, 20]), [None, None]);
    assert_eq!(drawn(&app).len(), 2);
    assert_eq!((particles(&app).alive(), particles(&app).culled()), (4, 0));
    // They flew on, unseen.
    groups(&app).show(BATTLE);
    app.update(100 * MS, &[]);
    for (from, to) in before.into_iter().zip(flown(&app, [10, 20])) {
        assert_flown(from, to, 20.0);
    }
}

#[test]
fn an_unloaded_group_s_particles_go_and_no_others() {
    let (mut app, ship, spark) = battle_and_map();
    app.update(100 * MS, &[]);
    let [_, _, emitted, burst] = flown(&app, [10, 20, 30, 40]);
    assert_eq!(
        (particles(&app).alive(), particles(&app).reserved()),
        (4, 4)
    );
    // A burst that no frame has made yet goes too.
    app.world()
        .resource_mut::<Particles>()
        .burst_in(BATTLE, spark, Vec2::new(0.0, 50.0), 0.0);
    app.unload_group(BATTLE);
    assert!(!app.world().is_alive(ship));
    assert_eq!(
        (particles(&app).alive(), particles(&app).reserved()),
        (2, 2)
    );
    app.update(100 * MS, &[]);
    assert_eq!(flown(&app, [10, 20, 50]), [None; 3]);
    for (from, to) in [emitted, burst].into_iter().zip(flown(&app, [30, 40])) {
        assert_flown(from, to, 10.0);
    }
}

#[test]
fn an_unloaded_group_s_particles_are_those_of_the_emitters_in_it_by_then() {
    let (mut app, ship, spark) = battle_and_map();
    let mut spawn = |y: f32, group| {
        let at = Transform::at(Vec2::new(0.0, y));
        let emitter = ParticleEmitter::new(spark);
        let world = app.world_mut();
        world.spawn().with(at).with(emitter).with(group).id()
    };
    let scout = spawn(50.0, Group::MAIN);
    let (sunk, lost) = (spawn(60.0, BATTLE), spawn(70.0, Group::MAIN));
    app.update(100 * MS, &[]);
    let [flying, _, lost_from] = flown(&app, [10, 50, 70]);
    // No frame has drawn these since: the ship leaves the battle as it is
    // won, the scout has joined it, and two emitters are gone, one of each
    // group.
    {
        let mut groups = app.world().write::<Group>();
        groups.insert(ship, Group::MAIN);
        groups.insert(scout, BATTLE);
    }
    app.world_mut().despawn(sunk);
    app.world_mut().despawn(lost);
    app.unload_group(BATTLE);
    assert!(app.world().is_alive(ship));
    assert!(!app.world().is_alive(scout));
    app.update(100 * MS, &[]);
    let [ships, scouts, sunks, losts] = flown(&app, [10, 50, 60, 70]);
    assert_flown(flying, ships, 10.0);
    assert_eq!((scouts, sunks), (None, None));
    assert_flown(lost_from, losts, 10.0);
}

#[test]
fn a_clip_not_in_clips_or_unplaced_draws_nothing_until_it_is_there() {
    let (mut app, emitters, _) = app(&[
        (
            "lost",
            r#""capacity": 1, "bursts": [{ "at": 0, "count": 1 }], "clip": "fx/lost""#,
        ),
        (
            "bare",
            r#""capacity": 1, "bursts": [{ "at": 0, "count": 1 }], "clip": "fx/bare""#,
        ),
    ]);
    // A clip whose frame has no placement: its quad's size is unknown.
    let bare = ClipFrame::new(sparks_texture(), Rect::new(Vec2::ZERO, Vec2::ONE), MS);
    app.world()
        .resource_mut::<Clips>()
        .add_named("fx/bare", Clip::new(vec![bare], Playback::Once))
        .expect("a free name");
    {
        let mut particles = app.world().resource_mut::<Particles>();
        particles.burst(emitters[0], Vec2::ZERO, 0.0);
        particles.burst(emitters[1], Vec2::new(1.0, 0.0), 0.0);
    }
    app.update(TICK, &[]);
    assert_eq!(drawn(&app), []);
    assert_eq!((particles(&app).alive(), particles(&app).culled()), (2, 0));

    // Once there, it is drawn.
    app.world()
        .resource_mut::<Clips>()
        .add_named("fx/lost", sparks())
        .expect("a free name");
    app.update(TICK, &[]);
    assert_eq!(drawn(&app), [(Vec2::ZERO, 0.0)]);
}

/// Under `dev`, which counts allocations.
#[cfg(feature = "dev")]
#[test]
fn a_frame_with_no_new_pool_allocates_nothing() {
    // An emitter on an entity, 36 of whose particles live at once, and a
    // burst a tick whose particles live 100 ms: once as many pools as a
    // burst's life spans are kept, each burst takes one that went empty.
    let (app, emitters, _) = app(&[
        (
            "trail",
            r#""capacity": 50, "rate": 120, "lifetime": [0.3, 0.3]"#,
        ),
        (
            "pop",
            r#""capacity": 8, "lifetime": [0.1, 0.1], "bursts": [{ "at": 0, "count": 8 }]"#,
        ),
    ]);
    let mut app =
        app.insert_resource(Pop(emitters[1]))
            .add_fixed_system(FixedStage::Gameplay, "pop", pop);
    app.world_mut()
        .spawn()
        .with(Transform::default())
        .with(crate::Velocity(Vec2::new(30.0, 0.0)))
        .with(ParticleEmitter::new(emitters[0]));
    for _ in 0..60 {
        app.update(TICK, &[]);
    }
    let pools = particles(&app).pools.len();
    let start = nadir_platform::thread_alloc_counts();
    for _ in 0..10 {
        app.update(TICK, &[]);
    }
    let allocated = nadir_platform::thread_alloc_counts().since(start);
    assert_eq!(allocated, nadir_platform::AllocCounts::default());
    assert_eq!(particles(&app).pools.len(), pools);
    assert!(drawn(&app).len() > 50, "{}", drawn(&app).len());
    assert_eq!(particles(&app).refused(), 0);
}

/// Hot reload, under `dev` (M5.17).
#[cfg(feature = "dev")]
mod reloaded {
    use std::path::Path;

    use nadir_assets::Scope;
    use nadir_render::Atlas;

    use super::*;
    use crate::hot_reload::{HotReload, Reloads};

    /// `text` written as the file `path` of `files`, and read again.
    fn rewrite(app: &App, files: &Files, path: &str, text: &str) {
        files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_string(), kbj_of(text));
        let mut server = app.world().resource_mut::<AssetServer>();
        assert_eq!(server.reload(path), 1, "{path} is loaded once");
        server.finish_all_loads(&mut FinalizeCtx::new());
    }

    #[test]
    fn an_emitter_file_that_changes_starts_its_pools_anew_from_it() {
        let members = r#""capacity": 4, "bursts": [{ "at": 0, "count": 2 }]"#;
        let (mut app, emitters, files) = app(&[("spark", members)]);
        let mut hot = HotReload::start(app.world(), Path::new(""));
        app.world_mut()
            .spawn()
            .with(Transform::default())
            .with(ParticleEmitter::new(emitters[0]));
        app.world()
            .resource_mut::<Particles>()
            .burst(emitters[0], Vec2::ZERO, 0.0);
        app.update(TICK, &[]);
        assert_eq!(
            (particles(&app).alive(), particles(&app).reserved()),
            (4, 8)
        );

        rewrite(
            &app,
            &files,
            "data/particles/spark.kbj",
            &file(r#""capacity": 6, "bursts": [{ "at": 0, "count": 5 }]"#),
        );
        hot.assets(app.world_mut());
        assert_eq!(app.world().resource::<Reloads>().emitters, 1);
        assert_eq!(
            (particles(&app).alive(), particles(&app).reserved()),
            (0, 0)
        );
        // The entity's emitter plays the new file; the burst is gone.
        app.update(TICK, &[]);
        assert_eq!(
            (particles(&app).alive(), particles(&app).reserved()),
            (5, 6)
        );
    }

    /// An atlas of one sprite with no clips, 4 × 4 or as `size` says.
    fn atlas(size: u32) -> String {
        format!(
            r#"{{ "version": 3,
            "pages": [ {{ "path": "atlas/fx_0.qoi", "w": 16, "h": 16 }} ],
            "sprites": [
              {{ "name": "fx/glow",
                "frames": [ {{ "page": 0, "x": 0, "y": 0, "w": {size}, "h": {size},
                               "ox": 0, "oy": 0, "sw": {size}, "sh": {size} }} ],
                "pivot": [0.0, 0.0] }} ] }}"#
        )
    }

    #[test]
    fn an_atlas_that_changes_changes_the_particles_clips() {
        let members = r#""capacity": 1, "bursts": [{ "at": 0, "count": 1 }], "clip": "fx/glow""#;
        let (mut app, emitters, files) = app(&[("glow", members)]);
        files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert("atlas/fx.kbj".to_string(), kbj_of(&atlas(4)));
        {
            let world = app.world();
            let mut server = world.resource_mut::<AssetServer>();
            let handle = server
                .load_now::<Atlas>("atlas/fx.kbj", &mut FinalizeCtx::new())
                .expect("the atlas");
            let atlas = server.get(handle).cloned().expect("made");
            let pages = atlas.load_pages(&mut server, Scope::Global);
            world
                .resource_mut::<Clips>()
                .add_atlas(&atlas, &pages)
                .expect("the clips");
        }
        let mut hot = HotReload::start(app.world(), Path::new(""));
        app.world()
            .resource_mut::<Particles>()
            .burst(emitters[0], Vec2::ZERO, 0.0);
        let size = |app: &App| {
            let frame = app.world().resource::<RenderFrame>();
            let instance = &frame.particles.instances()[..15];
            Vec2::new(instance[2], instance[3])
        };
        app.update(TICK, &[]);
        assert_eq!(size(&app), Vec2::splat(4.0));

        rewrite(&app, &files, "atlas/fx.kbj", &atlas(6));
        hot.assets(app.world_mut());
        assert_eq!(app.world().resource::<Reloads>().atlases, 1);
        app.update(TICK, &[]);
        assert_eq!(size(&app), Vec2::splat(6.0));
    }
}

/// A frame of one tick.
const TICK: Duration = Duration::from_nanos(16_666_667);
