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

//! What is drawn over the battle, in the widgets of the game UI toolkit
//! (roadmap M16.6): a bar over each ship that has been hit, anchored to
//! where the ship is on the screen, and the map of the battle in a corner.
//!
//! None of it is used, only seen, so its pass takes no input, and runs in
//! each frame, not each tick: the bars go with the ships as smoothly as the
//! camera does.
//!
//! The map is a view of the world of its own (ADR-0132), of a place far
//! from the battle where nothing else is: `map_battle` puts a mark there
//! for each ship, [`MAP_SCALE`] of the arena's size, and points the view at
//! it. The marks have a layer of their own, which is all the view draws.

use nadir::input::Device;
use nadir::prelude::*;
use nadir::render::{UiSpace, ViewLayers, ViewSlot, WorldToScreen, WorldView};
use nadir::ui::{Anchor, Container, Edge, Insets, Length, Ui, UiInput, UiPass};
use nadir::{VirtualResolution, WindowSize};

use crate::art::Art;
use crate::battle::drawn;
use crate::flight::ARENA;
use crate::look::Look;
use crate::raiders::Raider;
use crate::tables::Tables;
use crate::weapons::{Integrity, MAP_LAYER};

/// The map's size, in its view's pixels, one a unit of the UI: the arena's,
/// a twenty-fifth as large.
pub(crate) const MAP: UVec2 = UVec2::new(96, 64);
pub(crate) const MAP_SCALE: f32 = 1.0 / 25.0;

/// Where the map's middle is, in the world: past what the camera shows from
/// anywhere in the arena.
pub(crate) const MAP_AT: Vec2 = Vec2::new(0.0, 4000.0);

/// The map's ground, and its marks: the player's ship's, 3 pixels wide, and
/// a raider's, 2.
const GROUND: Color = Color::rgb(6, 10, 22);
pub(crate) const PLAYER_MARK: (f32, Color) = (3.0, Color::rgb(120, 230, 255));
pub(crate) const RAIDER_MARK: (f32, Color) = (2.0, Color::rgb(255, 104, 84));

/// How far the map's panel is from the corner, and its frame's width.
const MAP_MARGIN: f32 = 4.0;
const MAP_FRAME: f32 = 3.0;

/// How large a ship's bar is, and how far its middle is above the ship's,
/// in pixels.
pub(crate) const BAR: Vec2 = Vec2::new(20.0, 2.0);
pub(crate) const BAR_ABOVE: f32 = 18.0;

/// A bar's colors: what is gone, what is left, and that below a third.
const GONE: Color = Color::rgba(30, 30, 40, 200);
const LEFT: Color = Color::rgb(90, 230, 110);
const LOW: Color = Color::rgb(240, 70, 60);

/// The widgets over the battle: a resource.
pub(crate) struct Hud {
    pub(crate) ui: Ui,
}

impl Hud {
    pub(crate) fn new() -> Self {
        Self { ui: Ui::new() }
    }
}

/// `keys`, or `pad` once a gamepad is the device last used: what a line of
/// help says. A replay does not hold the device, so it is only for show.
pub(crate) fn hint(world: &World, keys: &'static str, pad: &'static str) -> &'static str {
    match world.resource::<Input>().active_device() {
        Device::Gamepad(_) => pad,
        _ => keys,
    }
}

/// Marks each ship on the map, where this frame draws it, the player's over
/// the raiders', a ship past the arena's edge at the map's; and points the
/// map's view at them. It runs before the sprites are drawn, which are left
/// out where no view sees them.
pub(crate) fn map_battle(world: &World, frame: &Frame) {
    let art = world.resource::<Art>();
    let mut out = world.resource_mut::<RenderFrame>();
    let camera = Camera2D {
        position: MAP_AT,
        ..Camera2D::default()
    };
    let mut view = WorldView::new(camera, MAP);
    view.layers = ViewLayers::only(MAP_LAYER);
    view.clear = GROUND;
    out.views.set(ViewSlot::A, view);

    let raiders = world.read::<Raider>();
    let players = world.read::<Player>();
    let marked = raiders.entities().iter().map(|&ship| (ship, RAIDER_MARK));
    let player = players.entities().iter().map(|&ship| (ship, PLAYER_MARK));
    for (order, (ship, (width, color))) in (0..).zip(marked.chain(player)) {
        let Some(placed) = drawn(world, ship, frame.alpha) else {
            continue;
        };
        let at = placed.position.clamp(ARENA.min, ARENA.max) - ARENA.center();
        let mut mark = art.white;
        mark.size = Vec2::splat(width);
        mark.pivot = Vec2::splat(0.5);
        mark.color = color;
        mark.layer = MAP_LAYER;
        mark.sort = SortMode::Fixed(order);
        out.sprites.push(mark.draw(MAP_AT + at * MAP_SCALE));
    }
}

/// Lays out and draws the bars, then the map, over the world this frame's
/// camera shows.
pub(crate) fn draw_hud(world: &World, frame: &Frame) {
    let mut look = world.resource_mut::<Look>();
    let Look { style, measure, .. } = &mut *look;
    let mut hud = world.resource_mut::<Hud>();
    let mut out = world.resource_mut::<RenderFrame>();
    let resolution = world.resource::<VirtualResolution>().0;
    let window = world.resource::<WindowSize>().0;
    let space = UiSpace::new(style.scale, resolution, window);
    let to_screen = WorldToScreen::new(&out.camera, resolution, window);
    let input = UiInput {
        size: space.size,
        ..UiInput::NONE
    };
    let mut pass = hud.ui.begin(&input, style, measure);
    let white = world.resource::<Art>().white;
    let whole = world.resource::<Tables>().ids.integrity;
    let stats = world.read::<Stats>();
    for (ship, integrity) in world.read::<Integrity>().iter() {
        // More than 0, as the table of stats must say.
        let Some(whole) = stats.get(ship).map(|stats| stats.value(whole)) else {
            continue;
        };
        if integrity.points >= whole {
            continue;
        }
        let Some(placed) = drawn(world, ship, frame.alpha) else {
            continue;
        };
        let over = placed.position - Vec2::new(0.0, BAR_ABOVE);
        let anchor = Anchor::world(over, &to_screen, &space, Vec2::splat(0.5));
        let share = (integrity.points / whole).clamp(0.0, 1.0);
        bar(&mut pass, ship, anchor, share, white);
    }
    pass.panel(
        pass.id("map"),
        Container::column()
            .anchored(Anchor::edge(Edge::BottomRight, Vec2::splat(-MAP_MARGIN)))
            .width(Length::Fixed(MAP.x as f32 + 2.0 * MAP_FRAME))
            .padding(Insets::all(MAP_FRAME)),
    );
    pass.world_view(ViewSlot::A, MAP.as_vec2());
    pass.label(hint(world, "Tab: refit", "View: refit"));
    pass.close();
    drop(pass);
    hud.ui.draw(&mut out.ui);
}

/// A ship's bar at `anchor`: `share` of it, from its left, is what is left
/// of the ship, over what is gone. Green, or red below a third.
fn bar(pass: &mut UiPass<'_>, ship: Entity, anchor: Anchor, share: f32, white: Sprite) {
    let id = pass.id(ship);
    pass.open(
        id,
        Container::overlay()
            .anchored(anchor)
            .width(Length::Fixed(BAR.x))
            .height(Length::Fixed(BAR.y)),
    );
    let mut part = white;
    part.size = BAR;
    part.color = GONE;
    pass.image(part.draw(Vec2::ZERO));
    part.size.x = BAR.x * share;
    part.color = if share < 1.0 / 3.0 { LOW } else { LEFT };
    pass.image(part.draw(Vec2::ZERO));
    pass.close();
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use nadir::render::UiDraw;
    use nadir::{Event, GamepadId};

    use super::*;
    use crate::battle::Opening;
    use crate::tests::{battle, key, player, raider_at, run};

    /// The quiet battle in a window of `size` pixels, after a frame of it.
    fn window(size: UVec2) -> App {
        let mut app = battle(Opening::Quiet);
        *app.world_mut().resource_mut::<WindowSize>() = WindowSize(size);
        still(&mut app);
        app
    }

    /// A frame that runs no tick.
    fn still(app: &mut App) {
        app.update(Duration::ZERO, &[]);
    }

    fn harm(app: &mut App, ship: Entity, points: f32) {
        let mut integrities = app.world_mut().write::<Integrity>();
        integrities.get_mut(ship).expect("an integrity").points = points;
    }

    /// The bars drawn over the ships: the rect and color of each part.
    fn bars(app: &App) -> Vec<(Rect, Color)> {
        let out = app.world().resource::<RenderFrame>();
        let drawn = out.ui.iter().filter_map(|(draw, _)| match draw {
            UiDraw::Sprite(sprite) if sprite.size.y == BAR.y => {
                let rect = Rect::from_min_size(sprite.position, sprite.size);
                Some((rect, sprite.color))
            }
            _ => None,
        });
        drawn.collect()
    }

    /// The bar of 20 by 2 whose left end's top is at (`x`, `y`), `left`
    /// units of it left, in `color`.
    fn bar_at(x: f32, y: f32, left: f32, color: Color) -> Vec<(Rect, Color)> {
        let at = Vec2::new(x, y);
        vec![
            (Rect::from_min_size(at, Vec2::new(20.0, 2.0)), GONE),
            (Rect::from_min_size(at, Vec2::new(left, 2.0)), color),
        ]
    }

    #[test]
    fn a_ship_that_was_hit_shows_a_bar_of_what_is_left_over_where_it_is_drawn() {
        let mut app = window(UVec2::new(960, 540));
        // The camera is on the ship, at the origin, the middle of the UI's
        // 480 by 270: (240, 135).
        let raider = raider_at(&mut app, Vec2::new(40.0, -30.0), 0.0);
        still(&mut app);
        assert_eq!(bars(&app), [], "a whole ship has none");
        // A quarter of its 24, in red: 40 right and 30 up, less 18 above it.
        harm(&mut app, raider, 6.0);
        still(&mut app);
        assert_eq!(bars(&app), bar_at(270.0, 86.0, 5.0, LOW));
        // A third, no longer below one, in green.
        harm(&mut app, raider, 8.0);
        still(&mut app);
        let third = bars(&app);
        assert_eq!(third.len(), 2);
        assert!((third[1].0.width() - 20.0 / 3.0).abs() < 1e-4, "{third:?}");
        assert_eq!(third[1].1, LEFT);
        // The player's ship, half gone, has its own; both ships' show.
        let ship = player(&app);
        harm(&mut app, ship, 50.0);
        harm(&mut app, raider, 12.0);
        still(&mut app);
        let mut both = bar_at(230.0, 116.0, 10.0, LEFT);
        both.extend(bar_at(270.0, 86.0, 10.0, LEFT));
        assert_eq!(bars(&app), both);
    }

    #[test]
    fn a_bar_follows_its_ship_as_the_camera_moves_whatever_the_window() {
        // A window with bars round its image, which is drawn twice as large.
        let mut app = window(UVec2::new(1100, 700));
        let raider = raider_at(&mut app, Vec2::new(100.0, 40.0), 0.0);
        harm(&mut app, raider, 12.0);
        run(&mut app, 30, &[key(Key::W, true)]);
        let world = app.world();
        let camera = world.resource::<RenderFrame>().camera.position;
        assert!(camera.x > 5.0, "the ship flew: {camera:?}");
        let at = drawn(world, raider, 0.0).expect("drawn").position;
        let middle = Vec2::new(240.0, 135.0) + at - camera - Vec2::new(0.0, BAR_ABOVE);
        let found = bars(&app)[0].0.center();
        // The camera's image starts on a whole pixel.
        assert!((found - middle).length() <= 0.75, "{found:?}, {middle:?}");
    }

    /// The marks of the map, by their place on it from its middle.
    fn marks(app: &App) -> Vec<(Vec2, Vec2, Color)> {
        let out = app.world().resource::<RenderFrame>();
        let mut marks: Vec<_> = out
            .sprites
            .iter()
            .filter(|sprite| sprite.layer == MAP_LAYER)
            .collect();
        marks.sort_by_key(|mark| match mark.sort {
            SortMode::Fixed(order) => order,
            SortMode::YSort => panic!("a mark sorted by its place"),
        });
        let mark = marks.iter().map(|mark| {
            assert_eq!(mark.pivot, Vec2::splat(0.5));
            (mark.position - MAP_AT, mark.size, mark.color)
        });
        mark.collect()
    }

    #[test]
    fn the_map_marks_each_ship_where_it_is_in_the_arena() {
        let mut app = window(UVec2::new(960, 540));
        raider_at(&mut app, Vec2::new(500.0, -250.0), 0.0);
        // Past the arena's edge: held at the map's.
        raider_at(&mut app, Vec2::new(-1300.0, 900.0), 0.0);
        still(&mut app);
        let raider = (Vec2::splat(2.0), RAIDER_MARK.1);
        assert_eq!(
            marks(&app),
            [
                (Vec2::new(20.0, -10.0), raider.0, raider.1),
                (Vec2::new(-48.0, 32.0), raider.0, raider.1),
                (Vec2::ZERO, Vec2::splat(3.0), PLAYER_MARK.1),
            ],
            "the player's last, over the others"
        );
    }

    #[test]
    fn the_map_is_a_view_of_its_marks_alone_in_the_corner_of_the_screen() {
        let mut app = window(UVec2::new(960, 540));
        still(&mut app);
        let out = app.world().resource::<RenderFrame>();
        let view = out.views.get(ViewSlot::A).expect("the map's view");
        assert_eq!(view.camera.position, MAP_AT);
        assert_eq!((view.size, view.camera.zoom), (MAP, 1.0));
        assert_eq!(view.layers, ViewLayers::only(MAP_LAYER));
        let shown: Vec<Rect> = out
            .ui
            .iter()
            .filter_map(|(draw, _)| match draw {
                UiDraw::ViewImage(image) => {
                    assert_eq!(image.view, ViewSlot::A);
                    Some(image.rect)
                }
                _ => None,
            })
            .collect();
        // 4 from the corner, in a frame of 3, over a line of text 10 high.
        let corner = Vec2::new(480.0 - 4.0 - 3.0, 270.0 - 4.0 - 3.0 - 10.0);
        assert_eq!(shown, [Rect::new(corner - MAP.as_vec2(), corner)]);
        // The arena fits it, and the camera, at the arena's edge, shows
        // nothing of where the marks are.
        assert_eq!((ARENA.max - ARENA.min) * MAP_SCALE, MAP.as_vec2());
        let seen = ARENA.max.y + 135.0;
        assert!(MAP_AT.y - MAP.y as f32 / 2.0 > seen + 10.0);
    }

    #[test]
    fn a_line_of_help_names_the_keys_or_the_buttons_of_the_device_last_used() {
        let mut app = window(UVec2::new(960, 540));
        let says = |app: &App, text: &str| {
            let out = app.world().resource::<RenderFrame>();
            let mut drawn = out.ui.iter();
            drawn.any(|(draw, _)| matches!(draw, UiDraw::Text(_, it) if it == text))
        };
        assert!(says(&app, "Tab: refit") && !says(&app, "View: refit"));
        let press = Event::GamepadButton {
            id: GamepadId::from_raw(1),
            button: GamepadButton::X,
            pressed: true,
        };
        run(&mut app, 1, &[press]);
        assert!(!says(&app, "Tab: refit") && says(&app, "View: refit"));
    }
}
