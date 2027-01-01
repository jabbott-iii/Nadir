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

//! Trails: the ring of places, the strip's taper, fade and end, and the
//! two systems in an app: recording each tick, drawing between ticks,
//! children, culling, pausing, groups, and steady frames that allocate
//! nothing.

use std::num::NonZeroU32;
use std::time::Duration;

use nadir_assets::Handle;
use nadir_core::{GenIndex, UVec2};
use nadir_ecs::Entity;
use nadir_render::{Camera2D, Texture, ViewLayers, ViewSlot, WorldView};
use nadir_scene::{GameState, StateMachine};

use super::*;
use crate::{App, Config, Group, Groups, Velocity};

/// A frame of three quarters of a tick: the frames' places between two
/// ticks go 0.75, 0.5, 0.25 and 0, exactly.
const FRAME: Duration = Duration::from_micros(12_500);

fn texture() -> Handle<Texture> {
    Handle::new(GenIndex::new(1, NonZeroU32::MIN))
}

const ORANGE: Color = Color::rgb(255, 160, 64);

/// A trail `ticks` long, 4 wide, orange.
fn trail(ticks: u32) -> Trail {
    Trail::new(StripDraw::new(texture()), ticks, 4.0, ORANGE)
}

/// A point of a strip of [`trail`]'s, `along` of the way to its end.
fn at(x: f32, y: f32, along: f32) -> StripPoint {
    let left = 1.0 - along;
    let color = Color {
        a: (255.0 * left).round() as u8,
        ..ORANGE
    };
    StripPoint::new(Vec2::new(x, y), 4.0 * left, color, along)
}

#[test]
fn a_trail_is_held_from_one_tick_to_the_most() {
    assert_eq!(trail(0).ticks(), 1);
    assert_eq!(trail(30).ticks(), 30);
    assert_eq!(trail(MAX_TRAIL_TICKS).ticks(), MAX_TRAIL_TICKS);
    assert_eq!(trail(u32::MAX).ticks(), MAX_TRAIL_TICKS);
}

#[test]
fn a_trail_keeps_its_ticks_and_one_more_places_newest_first() {
    let mut trail = trail(2);
    assert_eq!(trail.places().len(), 0);
    for x in 1..=5 {
        trail.record(Vec2::new(x as f32, 0.0));
    }
    let places: Vec<Vec2> = trail.places().collect();
    assert_eq!(
        places,
        [
            Vec2::new(5.0, 0.0),
            Vec2::new(4.0, 0.0),
            Vec2::new(3.0, 0.0)
        ]
    );
    // A place that is not finite is not kept.
    trail.record(Vec2::new(f32::NAN, 0.0));
    trail.record(Vec2::new(0.0, f32::INFINITY));
    assert_eq!(trail.places().next(), Some(Vec2::new(5.0, 0.0)));
    assert_eq!(trail.places().len(), 3);
    // Cleared, it starts again.
    trail.clear();
    assert_eq!(trail.places().len(), 0);
    trail.record(Vec2::new(9.0, 0.0));
    let places: Vec<Vec2> = trail.places().collect();
    assert_eq!(places, [Vec2::new(9.0, 0.0)]);
}

#[test]
fn its_strip_narrows_and_fades_with_each_place_s_age() {
    let mut trail = trail(4);
    let mut points = Vec::new();
    trail.points(Vec2::new(7.0, 1.0), 0.25, &mut points);
    assert_eq!(points, [at(7.0, 1.0, 0.0)], "no place yet: only its head");
    for x in [0.0, 2.0, 4.0] {
        trail.record(Vec2::new(x, 0.0));
    }
    // A quarter of a tick past the newest place: each place a quarter of
    // a tick older than its ticks, its width and alpha falling by its age
    // over 4 ticks.
    trail.points(Vec2::new(5.0, 0.0), 0.25, &mut points);
    assert_eq!(
        points,
        [
            at(5.0, 0.0, 0.0),
            at(4.0, 0.0, 0.0625),
            at(2.0, 0.0, 0.3125),
            at(0.0, 0.0, 0.5625),
        ]
    );
    assert_eq!(
        points.iter().map(|point| point.color.a).collect::<Vec<_>>(),
        [255, 239, 175, 112]
    );
}

#[test]
fn a_full_trail_ends_at_nothing_between_its_two_oldest_places() {
    let mut trail = trail(2);
    for x in [0.0, 2.0, 4.0] {
        trail.record(Vec2::new(x, 0.0));
    }
    let mut points = Vec::new();
    trail.points(Vec2::new(5.0, 0.0), 0.25, &mut points);
    assert_eq!(
        points,
        [
            at(5.0, 0.0, 0.0),
            at(4.0, 0.0, 0.125),
            at(2.0, 0.0, 0.625),
            // A quarter of the way from the oldest to the next, 2 ticks old.
            at(0.5, 0.0, 1.0),
        ]
    );
}

#[test]
fn the_strip_goes_on_smoothly_as_a_place_is_kept() {
    // A frame at the end of a tick, then the next tick's first: the tick
    // keeps where the entity is drawn, (6, 0), and its oldest place goes.
    let mut trail = trail(3);
    for x in [0.0, 1.0, 3.0, 4.0] {
        trail.record(Vec2::new(x, x * 0.5));
    }
    let head = Vec2::new(6.0, 3.0);
    let mut before = Vec::new();
    trail.points(head, 1.0, &mut before);
    trail.record(head);
    let mut after = Vec::new();
    trail.points(head, 0.0, &mut after);
    // The same strip, as it is drawn: each has a point on the one before
    // it, which the strip leaves out. Before, its end, at the end of the
    // tick, is on its oldest place but one; after, the new place is on its
    // head.
    let end = before.pop().expect("an end");
    assert_eq!(before.last(), Some(&end));
    assert_eq!(end, at(1.0, 0.5, 1.0));
    assert_eq!(after.remove(1), at(6.0, 3.0, 0.0));
    assert_eq!(before, after);
}

/// A game with one entity at (0, 0) whose trail is `ticks` long, moving
/// 2 pixels a tick to the right.
fn moving(ticks: u32) -> (App, Entity) {
    let mut app = App::new(Config::default());
    let entity = app
        .world_mut()
        .spawn()
        .with(Transform::at(Vec2::ZERO))
        .with(Velocity(Vec2::new(120.0, 0.0)))
        .with(trail(ticks))
        .id();
    (app, entity)
}

/// The points of the strip the last frame drew of the one trail drawn,
/// and how many strips it drew.
fn strip(app: &App) -> (Vec<StripPoint>, usize) {
    let points = app.world().resource::<TrailPoints>().0.clone();
    let strips = app.world().resource::<RenderFrame>().strips.len();
    (points, strips)
}

#[test]
fn a_trail_is_drawn_from_where_its_entity_is_drawn_back_through_its_ticks() {
    let (mut app, entity) = moving(4);
    // No tick yet, no place: nothing to draw.
    app.update(FRAME, &[]);
    assert_eq!(strip(&app), (vec![at(0.0, 0.0, 0.0)], 0));
    // The first tick keeps (0, 0) and moves it to (2, 0): drawn half way.
    app.update(FRAME, &[]);
    assert_eq!(
        strip(&app),
        (vec![at(1.0, 0.0, 0.0), at(0.0, 0.0, 0.125)], 1)
    );
    for _ in 0..5 {
        app.update(FRAME, &[]);
    }
    // Five ticks: its places, the newest first, and the entity at (10, 0),
    // a quarter of the way from (8, 0); its end a quarter of the way from
    // the oldest place to the next, 4 ticks old.
    let places: Vec<Vec2> = app
        .world()
        .read::<Trail>()
        .get(entity)
        .expect("a trail")
        .places()
        .collect();
    let xs: Vec<f32> = places.iter().map(|place| place.x).collect();
    assert_eq!(xs, [8.0, 6.0, 4.0, 2.0, 0.0]);
    assert_eq!(
        strip(&app),
        (
            vec![
                at(8.5, 0.0, 0.0),
                at(8.0, 0.0, 0.0625),
                at(6.0, 0.0, 0.3125),
                at(4.0, 0.0, 0.5625),
                at(2.0, 0.0, 0.8125),
                at(0.5, 0.0, 1.0),
            ],
            1
        )
    );
    let frame = app.world().resource::<RenderFrame>();
    let (draw, _) = frame.strips.iter().next().expect("the strip");
    assert_eq!(*draw, StripDraw::new(texture()));
}

#[test]
fn a_child_s_trail_follows_where_its_parent_puts_it() {
    let mut app = App::new(Config::default());
    let root = app
        .world_mut()
        .spawn()
        .with(Transform::at(Vec2::ZERO))
        .with(Velocity(Vec2::new(120.0, 0.0)))
        .id();
    let child = app
        .world_mut()
        .spawn()
        .with(Transform::at(Vec2::new(0.0, 10.0)))
        .with(Parent {
            entity: root,
            offset: Vec2::new(0.0, 10.0),
            rotation: 0.0,
        })
        .with(trail(8))
        .id();
    for _ in 0..5 {
        app.update(FRAME, &[]);
    }
    // Three ticks, each place where the last left the child, below its
    // root; drawn where its root is drawn, three quarters from (4, 0) to
    // (6, 0), and below it.
    let places: Vec<Vec2> = app
        .world()
        .read::<Trail>()
        .get(child)
        .expect("a trail")
        .places()
        .collect();
    assert_eq!(
        places,
        [
            Vec2::new(4.0, 10.0),
            Vec2::new(2.0, 10.0),
            Vec2::new(0.0, 10.0)
        ]
    );
    let (points, strips) = strip(&app);
    assert_eq!(strips, 1);
    assert_eq!(points[0].position, Vec2::new(5.5, 10.0));
}

#[test]
fn a_trail_whose_box_misses_the_view_is_not_drawn() {
    let view = Camera2D::default().cull_rect(Config::default().virtual_resolution);
    assert_eq!(view.max.x, 240.5);
    let mut app = App::new(Config::default());
    // Down the view's right, outside it: one 4 wide, whose box only
    // touches it, and one 5 wide, whose box overlaps it. One far away.
    let mut spawn = |x: f32, width: f32, color: Color| {
        let trail = Trail::new(StripDraw::new(texture()), 4, width, color);
        app.world_mut()
            .spawn()
            .with(Transform::at(Vec2::new(x, 0.0)))
            .with(Velocity(Vec2::new(0.0, 120.0)))
            .with(trail);
    };
    spawn(242.5, 4.0, Color::rgb(1, 0, 0));
    spawn(242.5, 5.0, Color::rgb(2, 0, 0));
    spawn(1000.0, 5.0, Color::rgb(3, 0, 0));
    for _ in 0..4 {
        app.update(FRAME, &[]);
    }
    let frame = app.world().resource::<RenderFrame>();
    let drawn: Vec<Color> = frame
        .strips
        .iter()
        .map(|(_, vertices)| vertices[0].color)
        .collect();
    assert_eq!(drawn, [Color::rgb(2, 0, 0)]);
}

#[test]
fn a_trail_out_of_the_camera_s_view_is_drawn_for_a_view_of_its_layer() {
    let mut app = App::new(Config::default()).add_frame_system(
        nadir_ecs::FrameStage::Camera,
        "views",
        |world, _| {
            let camera = Camera2D {
                position: Vec2::new(1000.0, 0.0),
                ..Camera2D::default()
            };
            let mut view = WorldView::new(camera, UVec2::new(64, 64));
            view.layers = ViewLayers::only(2);
            let mut frame = world.resource_mut::<RenderFrame>();
            frame.views.set(ViewSlot::B, view);
        },
    );
    let mut spawn = |layer: u8, color: Color| {
        let mut trail = Trail::new(StripDraw::new(texture()), 4, 5.0, color);
        trail.draw.layer = layer;
        app.world_mut()
            .spawn()
            .with(Transform::at(Vec2::new(1000.0, 0.0)))
            .with(Velocity(Vec2::new(0.0, 120.0)))
            .with(trail);
    };
    spawn(1, Color::rgb(1, 0, 0));
    spawn(2, Color::rgb(2, 0, 0));
    for _ in 0..4 {
        app.update(FRAME, &[]);
    }
    let frame = app.world().resource::<RenderFrame>();
    let drawn: Vec<Color> = frame
        .strips
        .iter()
        .map(|(_, vertices)| vertices[0].color)
        .collect();
    assert_eq!(drawn, [Color::rgb(2, 0, 0)]);
}

#[test]
fn paused_a_trail_keeps_no_place_and_is_drawn_as_at_its_tick_s_end() {
    let (mut app, entity) = moving(4);
    for _ in 0..7 {
        app.update(FRAME, &[]);
    }
    // Five ticks: the entity drawn a quarter from (8, 0) to (10, 0).
    assert_eq!(strip(&app).0[0].position, Vec2::new(8.5, 0.0));
    app.world()
        .resource_mut::<StateMachine>()
        .set(GameState::Paused);
    for _ in 0..6 {
        app.update(FRAME, &[]);
        // At (10, 0), where the ticks leave it, as at the end of a tick
        // whatever the frame's place between two: its places as they
        // were, each a tick older, its end on the next oldest.
        let (points, strips) = strip(&app);
        assert_eq!(strips, 1);
        assert_eq!(
            points,
            [
                at(10.0, 0.0, 0.0),
                at(8.0, 0.0, 0.25),
                at(6.0, 0.0, 0.5),
                at(4.0, 0.0, 0.75),
                at(2.0, 0.0, 1.0),
                at(2.0, 0.0, 1.0),
            ]
        );
    }
    let places: Vec<f32> = app
        .world()
        .read::<Trail>()
        .get(entity)
        .expect("a trail")
        .places()
        .map(|place| place.x)
        .collect();
    assert_eq!(places, [8.0, 6.0, 4.0, 2.0, 0.0], "no place kept");
}

#[test]
fn a_stopped_group_s_trail_keeps_no_place_and_a_hidden_one_s_is_not_drawn() {
    let (mut app, entity) = moving(4);
    app.world_mut().write::<Group>().insert(entity, Group(1));
    let groups = |app: &App, set: fn(&mut Groups, Group)| {
        set(&mut app.world().resource_mut::<Groups>(), Group(1));
    };
    for _ in 0..7 {
        app.update(FRAME, &[]);
    }
    groups(&app, Groups::stop);
    for _ in 0..6 {
        app.update(FRAME, &[]);
        // As while the game is paused: at (10, 0), where it stands.
        assert_eq!(
            strip(&app),
            (
                vec![
                    at(10.0, 0.0, 0.0),
                    at(8.0, 0.0, 0.25),
                    at(6.0, 0.0, 0.5),
                    at(4.0, 0.0, 0.75),
                    at(2.0, 0.0, 1.0),
                    at(2.0, 0.0, 1.0),
                ],
                1
            )
        );
    }
    groups(&app, Groups::hide);
    app.update(FRAME, &[]);
    assert_eq!(app.world().resource::<RenderFrame>().strips.len(), 0);
    // It goes on from there.
    groups(&app, Groups::wake);
    app.update(FRAME, &[]);
    let trails = app.world().read::<Trail>();
    let places = trails.get(entity).expect("a trail").places();
    let places: Vec<f32> = places.map(|place| place.x).collect();
    assert_eq!(places, [10.0, 8.0, 6.0, 4.0, 2.0]);
    assert_eq!(app.world().resource::<RenderFrame>().strips.len(), 1);
}

#[test]
fn a_trail_with_no_transform_is_neither_kept_nor_drawn() {
    let mut app = App::new(Config::default());
    let entity = app.world_mut().spawn().with(trail(4)).id();
    for _ in 0..4 {
        app.update(FRAME, &[]);
    }
    assert_eq!(
        app.world()
            .read::<Trail>()
            .get(entity)
            .expect("a trail")
            .places()
            .len(),
        0
    );
    assert_eq!(app.world().resource::<RenderFrame>().strips.len(), 0);
}

/// Under `dev`, which counts allocations.
#[cfg(feature = "dev")]
#[test]
fn a_steady_frame_of_trails_allocates_nothing() {
    let mut app = App::new(Config::default());
    for row in 0..20 {
        let y = row as f32 * 10.0 - 100.0;
        app.world_mut()
            .spawn()
            .with(Transform::at(Vec2::new(-200.0, y)))
            .with(Velocity(Vec2::new(30.0, 15.0)))
            .with(trail(30 + row));
    }
    for _ in 0..80 {
        app.update(FRAME, &[]);
    }
    let start = nadir_platform::thread_alloc_counts();
    for _ in 0..20 {
        app.update(FRAME, &[]);
    }
    let allocated = nadir_platform::thread_alloc_counts().since(start);
    assert_eq!(allocated, nadir_platform::AllocCounts::default());
    assert_eq!(app.world().resource::<RenderFrame>().strips.len(), 20);
}
