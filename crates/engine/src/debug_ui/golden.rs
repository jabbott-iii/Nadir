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

//! The facade's golden scenes, which `cargo xtask golden` compares with
//! `tests/golden/<scene>.qoi` (`docs/04-quality.md`, ADR-0017), drawn
//! offscreen as render's scenes are drawn: a fixed layout of debug windows
//! over the game's UI, in the engine's font; a trail behind an entity
//! that turns a corner (roadmap M15.5); a reference screen of the game UI
//! toolkit's widgets, in the engine's font too (roadmap M16.2); and a panel
//! of two views of the world (roadmap M16.5).
//!
//! When `NADIR_GOLDEN_DIR` names a directory, each scene writes its pixels
//! there as `<scene>.pam`; without it, it still draws and checks them.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process;
use std::time::Duration;

use nadir_assets::{AssetServer, FinalizeCtx};
use nadir_codec::qoi::{self, Channels, ColorSpace, Header};
use nadir_core::time::{Frame, Tick};
use nadir_core::{Color, Handle, Key, MouseButton, Rect, UVec2, Vec2};
use nadir_debug::Ui;
use nadir_ecs::{FixedStage, FrameStage, World};
use nadir_gfx::GfxError;
use nadir_platform::Event;
use nadir_render::{
    Camera2D, Font, RenderError, RenderFrame, SpriteDraw, StripDraw, Texture, ViewLayers, ViewSlot,
    WorldView,
};
use nadir_ui::{
    Alignment, Anchor, Container, Edge, FontMeasure, Insets, NineSlice, Press, Scope, UiId,
    UiInput, UiStyle,
};

use super::font;
use crate::{App, Config, Error, Offscreen, Sprite, Trail, Transform};

/// Names the directory the scene writes its pixels to.
const DIR_VAR: &str = "NADIR_GOLDEN_DIR";
/// Names a part of the renderer that the context must have.
const EXPECT_RENDERER: &str = "NADIR_EXPECT_GL_RENDERER";

const SIZE: UVec2 = UVec2::new(320, 180);
/// The world, scaled up twice into the output.
const VIRTUAL: UVec2 = UVec2::new(160, 90);
const CLEAR: [u8; 4] = [16, 64, 48, 255];
const GOLD: [u8; 4] = [255, 255, 0, 255];
/// The debug UI's default colors where they are opaque.
const TITLE: [u8; 4] = [48, 48, 72, 255];
const TITLE_FRONT: [u8; 4] = [64, 72, 128, 255];
const TEXT: [u8; 4] = [230, 230, 230, 255];
const WIDGET: [u8; 4] = [56, 56, 72, 255];
const ACCENT: [u8; 4] = [160, 200, 255, 255];

const TOOLS: Rect = Rect::new(Vec2::new(8.0, 8.0), Vec2::new(168.0, 132.0));
const STATS: Rect = Rect::new(Vec2::new(184.0, 16.0), Vec2::new(304.0, 80.0));

/// The scene's game: its UI a gold box, which the window `Tools` covers in
/// part, and two debug windows, `Tools` on F8 and `Stats` on F9.
fn app() -> App {
    App::new(Config {
        virtual_resolution: VIRTUAL,
        ..Config::default()
    })
    .add_frame_system(FrameStage::Ui, "game_ui", |world, _| {
        let white = world
            .resource_mut::<nadir_assets::AssetServer>()
            .load::<Texture>(font::WHITE);
        let mut frame = world.resource_mut::<RenderFrame>();
        frame.clear = Color::rgb(CLEAR[0], CLEAR[1], CLEAR[2]);
        // Pixel UI: two output pixels a unit, from (120, 80) to (200, 140).
        let mut sprite = SpriteDraw::new(white, Vec2::new(60.0, 40.0), Vec2::new(40.0, 30.0));
        sprite.pivot = Vec2::ZERO;
        sprite.color = Color::rgb(GOLD[0], GOLD[1], GOLD[2]);
        frame.ui.sprite(sprite);
    })
    .add_debug_window(Key::F8, "Tools", TOOLS, tools)
    .add_debug_window(Key::F9, "Stats", STATS, |_, ui| ui.label("hidden"))
}

/// A row of most kinds of widget: not the plot, whose lines are rotated
/// sprites, nor the drag, the colored label or the color edit.
fn tools(_: &World, ui: &mut Ui<'_>) {
    let mut paused = true;
    let mut speed = 0.5;
    let mut lives = 3;
    let mut name = String::from("hero");
    let mut mode = 1;
    ui.label("Nadir 0.3: ~{}[]|_!?");
    ui.checkbox("Paused", &mut paused);
    ui.slider_f32("Speed", &mut speed, 0.0..=1.0);
    ui.slider_i32("Lives", &mut lives, 0..=9);
    ui.text_input("Name", &mut name);
    ui.horizontal(|ui| {
        ui.button("Reset");
        ui.button("Step");
    });
    ui.separator();
    ui.combo("Mode", &mut mode, &["Walk", "Run"]);
    ui.tree_node("More", |ui| ui.label("inside"));
}

fn key(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        pressed,
        repeat: false,
    }
}

/// `app` drawn offscreen, or `None` where this system has no offscreen
/// context yet and no renderer is asked for.
fn offscreen(app: App) -> Option<Offscreen> {
    let expected = env::var(EXPECT_RENDERER).unwrap_or_default();
    match app.offscreen(SIZE) {
        Ok(offscreen) => Some(offscreen),
        Err(Error::Render(RenderError::Gfx(
            GfxError::NoOffscreenContext
            | GfxError::OffscreenContext(nadir_platform::PlatformError::GlTooOld { .. }),
        ))) if expected.is_empty() => None,
        Err(error) => panic!("no offscreen OpenGL context: {error}"),
    }
}

/// The debug windows over the game's UI: `Tools`, every widget at rest,
/// behind and over a corner of the gold box; and `Stats`, collapsed and in
/// front.
#[test]
fn debug_window() {
    let Some(mut offscreen) = offscreen(app()) else {
        return;
    };
    let frame = |offscreen: &mut Offscreen, events: &[Event]| {
        offscreen.frame(Duration::ZERO, events).expect("a frame")
    };
    // Shown: the font's page and the white texel are made after this
    // frame is drawn.
    frame(
        &mut offscreen,
        &[
            key(Key::F8, true),
            key(Key::F8, false),
            key(Key::F9, true),
            key(Key::F9, false),
        ],
    );
    // Stats collapsed by its box, left on its title bar, which brings it to
    // the front; then the pointer away from every window.
    let collapse = Vec2::new(STATS.min.x + 5.0, STATS.min.y + 7.0);
    frame(
        &mut offscreen,
        &[
            Event::MouseMoved(collapse),
            Event::MouseButton {
                button: MouseButton::Left,
                pressed: true,
            },
            Event::MouseButton {
                button: MouseButton::Left,
                pressed: false,
            },
        ],
    );
    frame(
        &mut offscreen,
        &[Event::MouseMoved(Vec2::new(300.0, 170.0))],
    );
    let bytes = frame(&mut offscreen, &[]);
    let pixels: Vec<[u8; 4]> = bytes.as_chunks::<4>().0.to_vec();
    save("debug_window", offscreen.renderer(), &pixels);

    let mut failed = Vec::new();
    let mut check = |(x, y): (u32, u32), expected: [u8; 4], what: &str| {
        let found = pixels[(y * SIZE.x + x) as usize];
        if !found.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 2) {
            failed.push(format!(
                "{what} at ({x}, {y}) is {found:?}, not {expected:?}"
            ));
        }
    };
    check((2, 2), CLEAR, "the world");
    check((300, 170), CLEAR, "the world");
    check((195, 135), GOLD, "the game's box");
    check((100, 10), TITLE, "the title bar of Tools, behind");
    check(
        (250, 18),
        TITLE_FRONT,
        "the title bar of Stats, collapsed in front",
    );
    check((250, 40), CLEAR, "the world below Stats");
    // The label's N, from (10, 27): the row's top at 24, 2 of padding and
    // the glyph a row down.
    check((10, 27), TEXT, "the label's N");
    check((17, 46), ACCENT, "the checkbox's mark");
    check((90, 95), WIDGET, "the text field");
    // The panel is see-through: over the gold box, it darkens it.
    let under = pixels[(100 * SIZE.x + 150) as usize];
    if !(under[0] < 128 && under[2] < 64 && under[0] > 32) {
        failed.push(format!("the panel over the box at (150, 100) is {under:?}"));
    }
    let renderer = offscreen.renderer().to_string();
    let expected = env::var(EXPECT_RENDERER).unwrap_or_default();
    if !renderer.contains(&expected) {
        failed.push(format!(
            "the renderer is `{renderer}`, and {EXPECT_RENDERER} asks for `{expected}`"
        ));
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The trail's color.
const ORANGE: [u8; 4] = [255, 160, 64, 255];
/// How many ticks the trail reaches back.
const TRAIL_TICKS: u32 = 30;

/// Where the trail's entity is at the end of tick `index`, from the end of
/// the tick before the first: 3 pixels a tick right from (-50, -30), 25
/// ticks, then down.
fn corner_path(index: Option<u64>) -> Vec2 {
    let steps = index.map_or(0.0, |index| index as f32 + 1.0);
    if steps <= 25.0 {
        Vec2::new(-50.0 + 3.0 * steps, -30.0)
    } else {
        Vec2::new(25.0, -30.0 + 3.0 * (steps - 25.0))
    }
}

/// Moves the trail's entity along [`corner_path`].
fn steer(world: &World, tick: &Tick) {
    for (_, transform) in world.write::<Transform>().iter_mut() {
        transform.position = corner_path(Some(tick.index));
    }
}

/// A trail 30 ticks long and 8 pixels wide, behind an entity that turns a
/// corner, with a gold square drawn where the entity is drawn: it narrows
/// and fades to nothing, joined at the corner, from where the entity is
/// drawn half way between two ticks.
#[test]
fn trail() {
    let mut app = App::new(Config {
        virtual_resolution: VIRTUAL,
        ..Config::default()
    })
    .add_fixed_system(FixedStage::Gameplay, "steer", steer)
    .add_frame_system(FrameStage::Ui, "clear", |world, _| {
        world.resource_mut::<RenderFrame>().clear = Color::rgb(CLEAR[0], CLEAR[1], CLEAR[2]);
    });
    let white = app
        .world()
        .resource_mut::<nadir_assets::AssetServer>()
        .load::<Texture>(font::WHITE);
    let mut square = Sprite::new(white, Vec2::splat(4.0));
    square.pivot = Vec2::splat(0.5);
    // In front of the trail, which starts where it is.
    square.layer = 1;
    square.color = Color::rgb(GOLD[0], GOLD[1], GOLD[2]);
    let orange = Color::rgb(ORANGE[0], ORANGE[1], ORANGE[2]);
    let trail = Trail::new(StripDraw::new(white), TRAIL_TICKS, 8.0, orange);
    let entity = app
        .world_mut()
        .spawn()
        .with(Transform::at(corner_path(None)))
        .with(square)
        .with(trail)
        .id();
    let Some(mut offscreen) = offscreen(app) else {
        return;
    };
    // The white texel made, with no tick; then 54 frames of 12.5 ms, three
    // quarters of a tick each: 40 ticks and a half.
    offscreen.frame(Duration::ZERO, &[]).expect("a frame");
    let mut bytes = Vec::new();
    for _ in 0..54 {
        bytes = offscreen
            .frame(Duration::from_micros(12_500), &[])
            .expect("a frame");
    }
    let pixels: Vec<[u8; 4]> = bytes.as_chunks::<4>().0.to_vec();
    save("trail", offscreen.renderer(), &pixels);

    let world = offscreen.app().world();
    let places: Vec<Vec2> = world
        .read::<Trail>()
        .get(entity)
        .expect("the trail")
        .places()
        .collect();
    assert_eq!(places.len(), TRAIL_TICKS as usize + 1, "full");
    assert_eq!(places[0], corner_path(Some(38)));
    // A world point's pixel: the camera at (0, 0), two pixels a unit.
    let pixel = |at: Vec2| {
        let at = at * 2.0 + SIZE.as_vec2() * 0.5;
        (at.x as u32, at.y as u32)
    };
    let mut failed = Vec::new();
    let mut check = |at: Vec2, what: &str, ok: &dyn Fn([u8; 4]) -> bool| {
        let (x, y) = pixel(at);
        let found = pixels[(y * SIZE.x + x) as usize];
        if !ok(found) {
            failed.push(format!("{what} at ({x}, {y}) is {found:?}"));
        }
    };
    let near = |expected: [u8; 4]| {
        move |found: [u8; 4]| found.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 2)
    };
    // Drawn half way from the tick before the last to the last.
    let head = (corner_path(Some(38)) + corner_path(Some(39))) * 0.5;
    check(head, "the entity's square", &near(GOLD));
    // Two ticks and a half back, nearly opaque; at the corner, 14 ticks
    // and a half back, about half faded.
    check(places[2], "the trail near its head", &|found| {
        found[0] > 230 && found[1] > 130 && found[2] < 90
    });
    check(places[14], "the trail at the corner", &|found| {
        found[0] > CLEAR[0] + 60 && found[0] < 235 && found[2] < 90
    });
    // Past its end, between the places 29 and 30 ticks back, and off it.
    let past = places[30] - Vec2::new(10.0, 0.0);
    check(past, "the world past the trail's end", &near(CLEAR));
    check(Vec2::ZERO, "the world off the trail", &near(CLEAR));
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The panel's frame, 12 texels square: a light rim, gold corners, blue
/// edges and a dark middle, 4 texels in from each side.
const RIM: [u8; 4] = [180, 190, 220, 255];
const CORNER: [u8; 4] = [240, 200, 80, 255];
const EDGE: [u8; 4] = [60, 80, 130, 255];
const MIDDLE: [u8; 4] = [20, 24, 40, 255];
/// The button's frame, 12 texels square, tinted by the button's state: a
/// white rim, light gray in from it, and a lighter middle.
const BUTTON_RIM: [u8; 4] = [255, 255, 255, 255];
const BUTTON_BAND: [u8; 4] = [170, 170, 170, 255];
const BUTTON_MIDDLE: [u8; 4] = [210, 210, 210, 255];
const FRAME_TEXELS: u32 = 12;
const FRAME_BORDER: u32 = 4;

/// A frame's QOI file: a texel on the outer ring is `rim`, one in a corner
/// `corner`, one on an edge `edge`, and one in the middle `middle`.
fn frame_file(rim: [u8; 4], corner: [u8; 4], edge: [u8; 4], middle: [u8; 4]) -> Vec<u8> {
    let side = FRAME_TEXELS;
    let band = |at: u32| at < FRAME_BORDER || at >= side - FRAME_BORDER;
    let mut pixels = Vec::new();
    for y in 0..side {
        for x in 0..side {
            let texel = if x == 0 || y == 0 || x == side - 1 || y == side - 1 {
                rim
            } else {
                match (band(x), band(y)) {
                    (true, true) => corner,
                    (true, false) | (false, true) => edge,
                    (false, false) => middle,
                }
            };
            pixels.extend_from_slice(&texel);
        }
    }
    let header = Header {
        width: side,
        height: side,
        channels: Channels::Rgba,
        color_space: ColorSpace::Srgb,
    };
    qoi::encode(&header, &pixels).expect("a valid image")
}

/// What the reference screen's widgets show, and the UI that draws them.
struct Screen {
    ui: nadir_ui::Ui,
    style: UiStyle,
    /// The engine's font.
    measure: FontMeasure,
    /// The passes run.
    passes: u32,
    tab: usize,
    on: bool,
    volume: f32,
    selected: Option<usize>,
    name: String,
}

const PANEL: &str = "panel";
const RIGHT: &str = "right";
const LIST: &str = "cargo";
const FIELD: &str = "name";

/// The reference screen's pass, in each frame: a
/// framed panel of two columns, 16 units in and 12 down. On the left, tabs, colored text,
/// text that wraps, text with an icon, an image of the panel's frame,
/// progress bars and a row of buttons; on the right, a toggle, a slider, a
/// list of twelve rows scrolled down, and a text field being edited. The
/// second pass focuses the field and the third presses confirm on it.
fn screen_pass(world: &World, _: &Frame) {
    let mut screen = world.resource_mut::<Screen>();
    let screen = &mut *screen;
    let right = UiId::ROOT.with(PANEL).with(RIGHT);
    if screen.passes == 1 {
        screen.ui.set_scope(UiId::ROOT.with(PANEL));
        screen.ui.set_focus(Some(right.with(FIELD)));
        screen.ui.set_scroll_offset(right.with(LIST), 30.0);
    }
    let input = UiInput {
        confirm: if screen.passes == 2 {
            Press::PRESSED
        } else {
            Press::NONE
        },
        size: SIZE.as_vec2(),
        ..UiInput::NONE
    };
    let style = &screen.style;
    let frame_texture = style
        .panel
        .map(|slice| slice.texture)
        .expect("a panel frame");
    let icon = {
        let white = style.white;
        let mut icon = SpriteDraw::new(white, Vec2::ZERO, Vec2::new(8.0, 8.0));
        icon.uv = style.white_uv;
        icon.color = Color::rgb(96, 220, 120);
        icon
    };
    {
        let mut pass = screen.ui.begin(&input, style, &mut screen.measure);
        pass.panel(
            pass.id(PANEL),
            Container::row()
                .anchored(Anchor::edge(Edge::TopLeft, Vec2::new(16.0, 12.0)))
                .padding(Insets::all(6.0))
                .spacing(8.0)
                .scope(Scope::Own),
        );
        pass.open(pass.id("left"), Container::column().spacing(3.0));
        pass.tabs(pass.id("tabs"), ["Ship", "Crew", "Log"], &mut screen.tab);
        pass.label("{c:#f0c850}Hull{/c} 82%  Fuel 40%");
        pass.wrapped("Shields hold while the reactor runs hot.", 120.0);
        pass.rich("Ore {i:0} 12 and ice {i:0} 3", None, &[icon]);
        pass.open(pass.id("gauges"), Container::row().spacing(4.0));
        pass.image(SpriteDraw::new(
            frame_texture,
            Vec2::ZERO,
            Vec2::splat(24.0),
        ));
        pass.open(pass.id("bars"), Container::column().spacing(3.0));
        for fraction in [0.0, 0.5, 1.0] {
            pass.progress(fraction, Vec2::new(60.0, 5.0));
        }
        pass.close();
        pass.close();
        pass.open(pass.id("buttons"), Container::row().spacing(3.0));
        for label in ["Launch", "Dock", "Hail"] {
            pass.button(label);
        }
        pass.close();
        pass.close();
        pass.open(
            pass.id(RIGHT),
            Container::column().spacing(3.0).align(Alignment::Stretch),
        );
        pass.toggle("Autopilot", &mut screen.on);
        pass.slider("Volume", &mut screen.volume, 0.0, 1.0, 0.1);
        let rows = [
            "Ore",
            "Ice",
            "Alloys",
            "Fuel cells",
            "Seeds",
            "Water",
            "Medicine",
            "Parts",
            "Gold",
            "Salt",
            "Spice",
            "Glass",
        ];
        pass.list(
            pass.id(LIST),
            Vec2::new(100.0, 44.0),
            rows,
            &mut screen.selected,
        );
        pass.text_field(FIELD, &mut screen.name, 110.0, 16);
        pass.close();
        pass.close();
    }
    screen.passes += 1;
    let mut frame = world.resource_mut::<RenderFrame>();
    frame.clear = Color::rgb(CLEAR[0], CLEAR[1], CLEAR[2]);
    screen.ui.draw(&mut frame.ui);
}

/// The game UI toolkit's reference screen ([`screen_pass`]), one output
/// pixel a unit, its frames nine-sliced from textures of 12 texels.
#[test]
fn ui_widgets() {
    let assets = env::temp_dir().join(format!("nadir-engine-ui-golden-{}", process::id()));
    fs::create_dir_all(&assets).expect("the scene's assets folder");
    fs::write(
        assets.join("frame.qoi"),
        frame_file(RIM, CORNER, EDGE, MIDDLE),
    )
    .expect("the panel's frame written");
    fs::write(
        assets.join("button.qoi"),
        frame_file(BUTTON_RIM, BUTTON_BAND, BUTTON_BAND, BUTTON_MIDDLE),
    )
    .expect("the button's frame written");
    let app = App::new(Config {
        virtual_resolution: SIZE,
        assets: assets.clone(),
        ..Config::default()
    })
    .add_frame_system(FrameStage::Ui, "screen", screen_pass);
    let (font, measure, white, frame, button) = {
        let mut server = app.world().resource_mut::<AssetServer>();
        let font = Font::load_now_in(
            &mut server,
            font::FONT,
            nadir_assets::Scope::Global,
            &mut FinalizeCtx::new(),
        )
        .expect("the engine's font");
        let measure = FontMeasure::new(server.get(font).cloned().expect("the font loaded"));
        (
            font,
            measure,
            server.load::<Texture>(font::WHITE),
            server.load::<Texture>("frame.qoi"),
            server.load::<Texture>("button.qoi"),
        )
    };
    let slice = |texture: Handle<Texture>| NineSlice {
        texture,
        uv: Rect::new(Vec2::ZERO, Vec2::ONE),
        size: Vec2::splat(FRAME_TEXELS as f32),
        border: Insets::all(FRAME_BORDER as f32),
    };
    let mut style = UiStyle::new(font, white, Rect::new(Vec2::ZERO, Vec2::ONE));
    style.panel = Some(slice(frame));
    style.button = Some(slice(button));
    // The panel's frame shows as it is drawn.
    style.colors.panel = Color::WHITE;
    let app = app.insert_resource(Screen {
        ui: nadir_ui::Ui::new(),
        style,
        measure,
        passes: 0,
        tab: 1,
        on: true,
        volume: 0.7,
        selected: Some(4),
        name: String::from("Pathfinder"),
    });
    let Some(mut offscreen) = offscreen(app) else {
        let _ = fs::remove_dir_all(&assets);
        return;
    };
    let mut bytes = Vec::new();
    for _ in 0..8 {
        bytes = offscreen.frame(Duration::ZERO, &[]).expect("a frame");
    }
    // A scratch folder: what is left of it is no matter.
    let _ = fs::remove_dir_all(&assets);
    let pixels: Vec<[u8; 4]> = bytes.as_chunks::<4>().0.to_vec();
    save("ui_widgets", offscreen.renderer(), &pixels);

    let screen = offscreen.app().world().resource::<Screen>();
    let panel = UiId::ROOT.with(PANEL);
    let right = panel.with(RIGHT);
    assert!(screen.passes >= 4, "{} passes in the font", screen.passes);
    assert_eq!(screen.ui.editing(), Some(right.with(FIELD)));
    assert_eq!(screen.ui.scroll_offset(right.with(LIST)), Some(30.0));
    let layout = screen.ui.layout();
    let rect = |id: UiId| layout.rect(id).unwrap_or_else(|| panic!("{id:?} placed"));
    let outer = rect(panel);
    assert_eq!(outer.min, Vec2::new(16.0, 12.0));
    let list = rect(right.with(LIST));
    let mut failed = Vec::new();
    let mut check = |at: Vec2, expected: [u8; 4], what: &str| {
        let (x, y) = (at.x as u32, at.y as u32);
        let found = pixels[(y * SIZE.x + x) as usize];
        if !found.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 2) {
            failed.push(format!(
                "{what} at ({x}, {y}) is {found:?}, not {expected:?}"
            ));
        }
    };
    check(Vec2::new(2.0, 2.0), CLEAR, "the world");
    check(
        outer.min + Vec2::splat(2.5),
        CORNER,
        "the panel's top left corner",
    );
    check(
        outer.max - Vec2::splat(2.5),
        CORNER,
        "the panel's bottom right corner",
    );
    check(
        Vec2::new(outer.center().x, outer.min.y + 2.5),
        EDGE,
        "the panel's top edge, stretched",
    );
    check(outer.min + Vec2::splat(0.5), RIM, "the panel's rim");
    check(
        Vec2::new(outer.min.x + 5.5, outer.max.y - 6.5),
        MIDDLE,
        "the panel's middle, stretched",
    );
    check(
        list.min - Vec2::splat(1.5),
        MIDDLE,
        "the panel beside the list",
    );
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The toolkit's pass of the scene of world views, and the rects of its two
/// pictures.
struct Views {
    ui: nadir_ui::Ui,
    style: UiStyle,
    measure: FontMeasure,
    map: Rect,
    ship: Rect,
}

/// The layer of the map's icons, which stand on a stage of their own, far
/// from the game: the main camera never sees them.
const ICONS: u8 = 5;
const STAGE: Vec2 = Vec2::new(1000.0, 0.0);
const MAP_SIZE: UVec2 = UVec2::new(64, 48);
const SHIP_SIZE: UVec2 = UVec2::new(96, 96);
/// What the main camera looks at.
const LOOK: Vec2 = Vec2::new(-56.0, -32.0);
const SHIP: [u8; 4] = [90, 170, 250, 255];
const RAIDER: [u8; 4] = [230, 70, 60, 255];
const ROCK: [u8; 4] = [70, 74, 80, 255];
const SPACE: [u8; 4] = [10, 12, 30, 255];

const fn rgb([r, g, b, _]: [u8; 4]) -> Color {
    Color::rgb(r, g, b)
}

/// A panel with a map, which draws the icons' layer alone, twice as large,
/// over the panel's own ground, and the ship from close by, over a ground
/// of its own.
fn views_pass(world: &World, _: &Frame) {
    let mut views = world.resource_mut::<Views>();
    let views = &mut *views;
    let input = UiInput {
        size: SIZE.as_vec2(),
        ..UiInput::NONE
    };
    {
        let mut pass = views.ui.begin(&input, &views.style, &mut views.measure);
        pass.panel(
            pass.id(PANEL),
            Container::row()
                .anchored(Anchor::edge(Edge::TopLeft, Vec2::new(12.0, 8.0)))
                .padding(Insets::all(6.0))
                .spacing(6.0),
        );
        pass.open(pass.id("map"), Container::column().spacing(2.0));
        pass.label("Map");
        views.map = pass.world_view(ViewSlot::A, MAP_SIZE.as_vec2() * 2.0);
        pass.close();
        pass.open(pass.id("ship"), Container::column().spacing(2.0));
        pass.label("Ship");
        views.ship = pass.world_view(ViewSlot::B, SHIP_SIZE.as_vec2());
        pass.close();
        pass.close();
    }
    views.ui.draw(&mut world.resource_mut::<RenderFrame>().ui);
}

/// The frame's three cameras: the game's, up and left of the ship, so that
/// the panel does not cover it, and the views'.
fn views_cameras(world: &World, _: &Frame) {
    let camera = |position: Vec2, zoom: f32| Camera2D {
        position,
        zoom,
        ..Camera2D::default()
    };
    let mut frame = world.resource_mut::<RenderFrame>();
    frame.clear = rgb(CLEAR);
    frame.camera = camera(LOOK, 2.0);
    let mut map = WorldView::new(camera(STAGE, 1.0), MAP_SIZE);
    map.layers = ViewLayers::only(ICONS);
    let mut ship = WorldView::new(camera(Vec2::ZERO, 4.0), SHIP_SIZE);
    ship.clear = rgb(SPACE);
    frame.views.set(ViewSlot::A, map);
    frame.views.set(ViewSlot::B, ship);
}

/// Two views of the world in a panel of the toolkit's: a map masked to one
/// layer, and the ship enlarged.
#[test]
fn world_views() {
    let app = App::new(Config {
        virtual_resolution: SIZE,
        ..Config::default()
    })
    .add_frame_system(FrameStage::Camera, "cameras", views_cameras)
    .add_frame_system(FrameStage::Ui, "views", views_pass);
    let (font, measure, white) = {
        let mut server = app.world().resource_mut::<AssetServer>();
        let font = Font::load_now_in(
            &mut server,
            font::FONT,
            nadir_assets::Scope::Global,
            &mut FinalizeCtx::new(),
        )
        .expect("the engine's font");
        let measure = FontMeasure::new(server.get(font).cloned().expect("the font loaded"));
        (font, measure, server.load::<Texture>(font::WHITE))
    };
    let mut style = UiStyle::new(font, white, Rect::new(Vec2::ZERO, Vec2::ONE));
    // Opaque, so that nothing but the panel is behind the map.
    style.colors.panel = rgb(MIDDLE);
    let mut app = app.insert_resource(Views {
        ui: nadir_ui::Ui::new(),
        style,
        measure,
        map: Rect::new(Vec2::ZERO, Vec2::ZERO),
        ship: Rect::new(Vec2::ZERO, Vec2::ZERO),
    });
    // The ship among rocks, a raider beside it; then the map's icons, over
    // a slab of another layer, which the map leaves out.
    let mut place = |x: f32, y: f32, size: Vec2, layer: u8, color: [u8; 4]| {
        let mut sprite = Sprite::new(white, size);
        sprite.pivot = Vec2::splat(0.5);
        sprite.layer = layer;
        sprite.color = rgb(color);
        app.world_mut()
            .spawn()
            .with(Transform::at(Vec2::new(x, y)))
            .with(sprite);
    };
    place(-9.0, 6.0, Vec2::splat(6.0), 0, ROCK);
    place(8.0, -7.0, Vec2::splat(4.0), 0, ROCK);
    place(0.0, 0.0, Vec2::new(8.0, 4.0), 1, SHIP);
    place(3.0, 0.0, Vec2::new(2.0, 8.0), 1, SHIP);
    place(14.0, 4.0, Vec2::new(6.0, 4.0), 1, RAIDER);
    place(STAGE.x, STAGE.y, Vec2::splat(40.0), 0, GOLD);
    for (x, y, color) in [
        (0.0, 0.0, SHIP),
        (12.0, 4.0, RAIDER),
        (-20.0, -14.0, RAIDER),
        (24.0, 16.0, ROCK),
    ] {
        place(STAGE.x + x, STAGE.y + y, Vec2::splat(4.0), ICONS, color);
    }
    let Some(mut offscreen) = offscreen(app) else {
        return;
    };
    let mut bytes = Vec::new();
    for _ in 0..4 {
        bytes = offscreen.frame(Duration::ZERO, &[]).expect("a frame");
    }
    let pixels: Vec<[u8; 4]> = bytes.as_chunks::<4>().0.to_vec();
    save("world_views", offscreen.renderer(), &pixels);

    let views = offscreen.app().world().resource::<Views>();
    assert_eq!(views.map.size(), Vec2::new(128.0, 96.0));
    assert_eq!(views.ship.size(), Vec2::new(96.0, 96.0));
    // A point of each view's world, `x` and `y` from what its camera looks
    // at, on the output; and one of the main camera's.
    let map = |x: f32, y: f32| views.map.center() + Vec2::new(x, y) * 2.0;
    let ship = |x: f32, y: f32| views.ship.center() + Vec2::new(x, y) * 4.0;
    let world = |x: f32, y: f32| SIZE.as_vec2() * 0.5 + (Vec2::new(x, y) - LOOK) * 2.0;
    let mut failed = Vec::new();
    for (at, expected, what) in [
        (map(0.5, 0.5), SHIP, "the ship's icon"),
        (map(13.5, 5.5), RAIDER, "the raider's icon"),
        (map(-21.5, -15.5), RAIDER, "the other raider's, up and left"),
        (map(25.5, 17.5), ROCK, "the rock's icon, down and right"),
        (map(6.5, 0.5), MIDDLE, "the panel, not the slab, in the map"),
        (map(-31.5, 23.5), MIDDLE, "the map's bottom left corner"),
        (ship(-3.5, 0.5), SHIP, "the ship enlarged"),
        (ship(3.5, -3.5), SHIP, "its wing"),
        (ship(-9.5, 6.5), ROCK, "a rock enlarged"),
        (ship(11.75, 4.5), RAIDER, "the raider, at the view's edge"),
        (ship(-11.5, -11.5), SPACE, "the view's own ground"),
        (world(-3.5, 0.5), SHIP, "the ship in the world"),
        (world(14.5, 4.5), RAIDER, "the raider in the world"),
        (Vec2::new(300.0, 20.0), CLEAR, "the world beside the panel"),
    ] {
        let found = pixels[(at.y as u32 * SIZE.x + at.x as u32) as usize];
        if !found.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 2) {
            failed.push(format!("{what} at {at:?} is {found:?}, not {expected:?}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Writes the pixels as `<name>.pam` (Netpbm PAM, RGBA8, from the top row)
/// in the `NADIR_GOLDEN_DIR` directory, if it is set, as render's scenes
/// do. The header names the renderer in a `# renderer` comment.
fn save(name: &str, renderer: &str, pixels: &[[u8; 4]]) {
    assert_eq!(pixels.len(), (SIZE.x * SIZE.y) as usize);
    let Some(dir) = env::var_os(DIR_VAR).filter(|dir| !dir.is_empty()) else {
        return;
    };
    // The header is one line of text a field: keep the name to printable
    // ASCII.
    let renderer: String = renderer
        .chars()
        .map(|c| {
            if c == ' ' || c.is_ascii_graphic() {
                c
            } else {
                '?'
            }
        })
        .collect();
    let mut bytes = format!(
        "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\n\
         # renderer {renderer}\nENDHDR\n",
        SIZE.x, SIZE.y
    )
    .into_bytes();
    bytes.extend_from_slice(pixels.as_flattened());
    let dir = Path::new(&dir);
    fs::create_dir_all(dir).expect("the golden directory");
    let path = dir.join(format!("{name}.pam"));
    // A file that is there already is another scene's, or a stale one:
    // xtask empties the directory before each run.
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap_or_else(|error| panic!("cannot create `{}`: {error}", path.display()));
    file.write_all(&bytes).expect("the scene's pixels written");
}
