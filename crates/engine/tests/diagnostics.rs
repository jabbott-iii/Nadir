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

//! A demo build's steady frames, with every check of the `diagnostics`
//! feature at work and finding nothing, allocate nothing (M12.4, ADR-0113).
//!
//! One test, alone in its process: the log is the process's, and the
//! records of a test running beside it would be sent, and allocate, in this
//! one's frames.
#![cfg(feature = "diagnostics")]

use std::collections::HashMap;
use std::time::Duration;

use std::sync::mpsc::{Receiver, SyncSender};

use nadir::diagnostics::{Control, Faults, Finding, Record, Severity};
use nadir::prelude::*;
use nadir::{
    Animator, App, Clip, ClipFrame, Clips, Collisions, Config, Navigation, Parent, Playback,
    SaveId, Sprite, Transform, Velocity,
};
use nadir_assets::{AssetError, AssetPath, OnFailure, Source};
use nadir_codec::{Limits, json, kbj};
use nadir_platform::{AllocCounts, thread_alloc_counts};
use nadir_render::Texture;

/// A frame one tick long.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// The level `pond`: 16 × 16 pixels, and nothing in it.
const POND: &str = r#"{ "version": 2, "size": [16, 16], "background": [1, 2, 3], "assets": [],
    "tilesets": [], "layers": [], "tall": [], "entities": [] }"#;

/// Files in memory, by path.
struct Memory(HashMap<String, Vec<u8>>);

impl Source for Memory {
    fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError> {
        self.0
            .get(path.as_str())
            .cloned()
            .ok_or(AssetError::NotFound)
    }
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

/// The one check that reads the clock, whose findings depend on how busy
/// the machine is.
const CLOCK_CHECK: &str = "tick_over_budget";

/// An app with the level `pond` loaded and a world that every check reads
/// and finds nothing wrong in, connected to a channel.
fn demo() -> (App, SyncSender<Control>, Receiver<Record>) {
    let value = json::parse(POND, Limits::default()).expect("the test's JSON");
    let level = kbj::encode(&value, Limits::default()).expect("KBJ");
    let files = HashMap::from([("levels/pond.klvl".to_string(), level)]);
    let mut app = App::new(Config::default())
        .insert_resource(AssetServer::with_source(
            Memory(files),
            OnFailure::Placeholder,
        ))
        .add_diagnostic("ammo_not_negative", Severity::Error, ammo_not_negative);
    let (controls, records) = app.connect_diagnostics(1_024);
    app.load_level("pond").expect("the pond");
    let world = app.world_mut();
    world.register::<Ammo>();
    // Still loading, as no frame of a headless app finishes a texture.
    let texture = world
        .resource_mut::<AssetServer>()
        .load::<Texture>("sprites/slow.qoi");
    let frame = ClipFrame::new(
        texture,
        Rect::new(Vec2::ZERO, Vec2::ONE),
        Duration::from_millis(100),
    );
    let clip = world
        .resource_mut::<Clips>()
        .add(Clip::new(vec![frame, frame], Playback::Loop));
    let ship = world
        .spawn()
        .with(Transform::at(Vec2::new(8.0, 8.0)))
        .with(Velocity(Vec2::ZERO))
        .with(Sprite::new(texture, Vec2::ONE))
        .with(Animator::new(clip))
        .with(Ammo(3))
        .with(SaveId(1))
        .id();
    world
        .spawn()
        .with(Transform::default())
        .with(Sprite::new(texture, Vec2::ONE))
        .with(Parent {
            entity: ship,
            offset: Vec2::new(2.0, 0.0),
            rotation: 0.0,
        });
    world
        .resource_mut::<Collisions>()
        .set_grid(TileGrid::new(4, 4, 4.0, Vec2::ZERO));
    let request = PathRequest::new(Vec2::new(2.0, 2.0), Vec2::new(14.0, 14.0));
    world.resource_mut::<Navigation>().request(ship, request);
    (app, controls, records)
}

/// The findings among `records`, but those of the check that reads the
/// clock.
fn findings(records: &[Record]) -> Vec<&Finding> {
    records
        .iter()
        .filter_map(|record| match record {
            Record::Finding(finding) if finding.check != CLOCK_CHECK => Some(finding),
            _ => None,
        })
        .collect()
}

#[test]
fn steady_frames_with_every_check_at_work_allocate_nothing() {
    let (mut app, controls, records) = demo();
    // Two seconds to settle: the first frames log, and the path is found.
    for _ in 0..120 {
        app.update(TICK, &[]);
    }
    let settled: Vec<Record> = records.try_iter().collect();
    assert_eq!(findings(&settled), Vec::<&Finding>::new());
    assert!(
        !settled
            .iter()
            .any(|record| matches!(record, Record::Dropped { .. })),
        "{settled:?}"
    );
    drop(settled);

    // Every check at work: the frames of a second, before its end, which
    // sends what it found.
    let start = thread_alloc_counts();
    for _ in 0..59 {
        app.update(TICK, &[]);
    }
    let allocated = thread_alloc_counts().since(start);
    assert_eq!(allocated, AllocCounts::default());
    app.update(TICK, &[]);

    // Without the check that reads the clock, so that nothing is found
    // however busy the machine is, a whole second, its end and its metrics
    // included, after one to settle.
    controls
        .send(Control::Check {
            name: CLOCK_CHECK.to_string(),
            on: false,
        })
        .expect("the app holds the channel");
    for _ in 0..60 {
        app.update(TICK, &[]);
    }
    let start = thread_alloc_counts();
    for _ in 0..60 {
        app.update(TICK, &[]);
    }
    let allocated = thread_alloc_counts().since(start);
    assert_eq!(allocated, AllocCounts::default());

    // A hitch's frame of 15 ticks, which ends a second, allocates only the
    // name and the message of the finding it sends.
    let start = thread_alloc_counts();
    app.update(Duration::from_secs(1), &[]);
    let allocated = thread_alloc_counts().since(start);

    let sent: Vec<Record> = records.try_iter().collect();
    let metrics: Vec<_> = sent
        .iter()
        .filter_map(|record| match record {
            Record::Metrics(metrics) => Some(metrics),
            _ => None,
        })
        .collect();
    assert_eq!(metrics.len(), 4, "{sent:?}");
    // The second measured whole: its frames counted no allocation either.
    let measured = metrics[2];
    assert_eq!(
        (measured.tick, measured.frames, measured.ticks),
        (300, 60, 60)
    );
    assert_eq!((measured.allocations, measured.allocations_max), (0, 0));
    assert_eq!(measured.entities, 2);
    assert_eq!(metrics[3].tick, 315);
    let &[hitch] = findings(&sent).as_slice() else {
        panic!("the hitch's finding alone: {sent:?}");
    };
    assert_eq!(
        (hitch.tick, hitch.check.as_str(), hitch.count.get()),
        (315, "frame_hitch", 1)
    );
    let bytes = hitch.check.len() + hitch.message.len();
    assert_eq!(
        allocated,
        AllocCounts {
            allocations: 2,
            deallocations: 0,
            bytes: u64::try_from(bytes).expect("a short message"),
        }
    );
}
