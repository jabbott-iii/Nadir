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

//! The golden scenes of the sandbox's menus (M15.1): the main menu and the
//! Display, Audio and Controls pages, each with its first item focused,
//! drawn offscreen at 480 × 270, one pixel a UI unit, in the cooked menu
//! font. `cargo xtask golden` compares them with
//! `tests/golden/menu_<page>.qoi`, so that a change to the menu kit's
//! layout shows on screen. They need `cargo xtask cook` first, as the
//! sandbox's other tests do.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use nadir::prelude::*;
use nadir::render::RenderError;
use nadir::{Error, GfxError, Offscreen, PlatformError};

use crate::menus::{Menus, Page};
use crate::tests::TICK;
use crate::{COOKED, Scene, Start, game};

const DIR_VAR: &str = "NADIR_GOLDEN_DIR";
const EXPECT_RENDERER: &str = "NADIR_EXPECT_GL_RENDERER";

/// The sandbox's virtual resolution, so that a UI unit is one pixel.
const SIZE: UVec2 = UVec2::new(480, 270);

/// The main menu's backdrop, and a focused row's box (the menu kit's
/// default focus color), as the menus draw them.
const BACKDROP: [u8; 4] = [12, 16, 26, 255];
const FOCUS: [u8; 4] = [64, 88, 148, 255];

/// The sandbox at its main menu, drawn offscreen, or `None` where there is
/// no offscreen OpenGL context and no renderer is asked for.
fn offscreen() -> Option<Offscreen> {
    let config = Config {
        assets: COOKED.into(),
        virtual_resolution: SIZE,
        ..Config::default()
    };
    let app = game(App::new(config), Scene::Field, Start::Menu)
        .unwrap_or_else(|error| panic!("the sandbox does not set up: {error}"));
    let expected = env::var(EXPECT_RENDERER).unwrap_or_default();
    match app.offscreen(SIZE) {
        Ok(offscreen) => Some(offscreen),
        Err(Error::Render(RenderError::Gfx(
            GfxError::NoOffscreenContext
            | GfxError::OffscreenContext(PlatformError::GlTooOld { .. }),
        ))) if expected.is_empty() => None,
        Err(error) => panic!("no offscreen OpenGL context: {error}"),
    }
}

/// One frame of one tick, with no input: its pixels.
fn frame(offscreen: &mut Offscreen) -> Vec<[u8; 4]> {
    let bytes = offscreen.frame(TICK, &[]).expect("a frame");
    bytes.as_chunks::<4>().0.to_vec()
}

/// Draws `page` of the main menu, saves it as `name`, and checks two of
/// its pixels: the backdrop in a corner, and the focused row at `focused`.
fn scene(name: &str, page: Page, focused: (u32, u32)) {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    // The font's pages are made after the first frame, and `Boot` goes on
    // to the main menu as that frame starts.
    for _ in 0..10 {
        if offscreen
            .app()
            .world()
            .resource::<StateMachine>()
            .is(StateKind::MainMenu)
        {
            break;
        }
        frame(&mut offscreen);
    }
    {
        let world = offscreen.app().world();
        assert!(
            world.resource::<StateMachine>().is(StateKind::MainMenu),
            "the main menu opens"
        );
        let mut menus = world.resource_mut::<Menus>();
        menus.page = page;
        menus.pages[page as usize].reset();
    }
    // A tick lists the page's items, and the frames after draw them.
    frame(&mut offscreen);
    frame(&mut offscreen);
    let pixels = frame(&mut offscreen);
    save(name, offscreen.renderer(), &pixels);

    let mut failed = Vec::new();
    let mut check = |(x, y): (u32, u32), expected: [u8; 4], what: &str| {
        let found = pixels[(y * SIZE.x + x) as usize];
        if !found.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 2) {
            failed.push(format!(
                "{what} at ({x}, {y}) is {found:?}, not {expected:?}"
            ));
        }
    };
    check((2, 2), BACKDROP, "the backdrop");
    check(focused, FOCUS, "the focused row");
    let renderer = offscreen.renderer();
    let expected = env::var(EXPECT_RENDERER).unwrap_or_default();
    if !renderer.contains(&expected) {
        failed.push(format!(
            "the renderer is `{renderer}`, and {EXPECT_RENDERER} asks for `{expected}`"
        ));
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

// The rows are 200 wide in the middle, from x 140 to 340, and 14 high, 2
// apart, from y 48 (12 on the controls page). The first focusable row is
// at y 96 on the main page (after a title, a line of text and a row of
// space), at y 80 on Display and Audio (after a title and a row of space),
// and at y 28 on Controls (after its title alone). Each check looks at its
// top line, x 250, above the text in it.

#[test]
fn menu_main() {
    scene("menu_main", Page::Main, (250, 97));
}

#[test]
fn menu_display() {
    scene("menu_display", Page::Display, (250, 81));
}

#[test]
fn menu_audio() {
    scene("menu_audio", Page::Audio, (250, 81));
}

#[test]
fn menu_controls() {
    scene("menu_controls", Page::Controls, (250, 29));
}

/// Writes `pixels` as `<name>.pam` into the directory that `cargo xtask
/// golden` names, if it names one.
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
