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

//! The studio's golden scenes, which `cargo xtask golden` compares with
//! `tests/golden/<scene>.qoi` (`docs/04-quality.md`, ADR-0017): its shell,
//! and its shell with the command palette open, drawn offscreen in its
//! theme and fonts, as the facade's scene is drawn.
//!
//! When `NADIR_GOLDEN_DIR` names a directory, each scene writes its pixels
//! there as `<scene>.pam`; without it, it still draws and checks them.
//! The fonts are cooked: run `cargo xtask cook` first, as `cargo xtask ci`
//! does.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nadir::render::RenderError;
use nadir::{App, Error, Event, GfxError, Offscreen, PlatformError};
use nadir_core::{Key, UVec2, Vec2};

use crate::demo::Launcher;
use crate::saved::Saved;
use crate::theme;

/// Names the directory the scenes write their pixels to.
const DIR_VAR: &str = "NADIR_GOLDEN_DIR";
/// Names a part of the renderer that the context must have.
const EXPECT_RENDERER: &str = "NADIR_EXPECT_GL_RENDERER";

const SIZE: UVec2 = UVec2::new(800, 480);
/// The project the scenes show, the same path on every OS.
const PROJECT: &str = "/home/maker/games/field";

/// The theme's opaque colors.
const BG: [u8; 4] = rgba(theme::BG);
const RAISED: [u8; 4] = rgba(theme::RAISED);
const PANEL: [u8; 4] = rgba(theme::PANEL);
const BAR: [u8; 4] = rgba(theme::BAR);
const ACCENT: [u8; 4] = [0x5c, 0xcb, 0xcb, 255];
const POPUP: [u8; 4] = [0x14, 0x18, 0x1a, 255];
const ACTIVE: [u8; 4] = [0x1b, 0x32, 0x33, 255];

const fn rgba(color: nadir_core::Color) -> [u8; 4] {
    [color.r, color.g, color.b, color.a]
}

/// The studio drawn offscreen at 1 output pixel a unit, on [`PROJECT`],
/// keeping nothing; or `None` where this system has no offscreen context
/// yet and no renderer is asked for.
fn offscreen() -> Option<Offscreen> {
    let held = Saved::default();
    let app = crate::studio(
        App::new(crate::config(&held)),
        held,
        Some(PathBuf::from(PROJECT)),
        None,
        None,
        Launcher::None,
    )
    .unwrap_or_else(|error| panic!("{error}"));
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

fn key(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        pressed,
        repeat: false,
    }
}

/// Draws a frame after `events`, its pixels.
fn frame(offscreen: &mut Offscreen, events: &[Event]) -> Vec<[u8; 4]> {
    let bytes = offscreen
        .frame(Duration::from_millis(16), events)
        .expect("a frame");
    bytes.as_chunks::<4>().0.to_vec()
}

/// The pixels' mismatches with what each place should be.
struct Checks<'a> {
    pixels: &'a [[u8; 4]],
    failed: Vec<String>,
}

impl Checks<'_> {
    fn at(&self, (x, y): (u32, u32)) -> [u8; 4] {
        self.pixels[(y * SIZE.x + x) as usize]
    }

    fn is(&mut self, place: (u32, u32), expected: [u8; 4], what: &str) {
        let found = self.at(place);
        if !found.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 2) {
            self.failed.push(format!(
                "{what} at {place:?} is {found:?}, not {expected:?}"
            ));
        }
    }

    fn finish(mut self, offscreen: &Offscreen) {
        let renderer = offscreen.renderer();
        let expected = env::var(EXPECT_RENDERER).unwrap_or_default();
        if !renderer.contains(&expected) {
            self.failed.push(format!(
                "the renderer is `{renderer}`, and {EXPECT_RENDERER} asks for `{expected}`"
            ));
        }
        assert!(self.failed.is_empty(), "{}", self.failed.join("\n"));
    }
}

/// The shell at rest on a project: the Assets page in the side panel, the
/// Log tab in the bottom panel, and the main area focused.
#[test]
fn studio_shell() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    // The fonts' pages are made after the first frame is drawn.
    frame(&mut offscreen, &[]);
    frame(
        &mut offscreen,
        &[Event::MouseMoved(Vec2::new(700.0, 100.0))],
    );
    let pixels = frame(&mut offscreen, &[]);
    save("studio_shell", offscreen.renderer(), &pixels);

    let mut checks = Checks {
        pixels: &pixels,
        failed: Vec::new(),
    };
    // On 800 by 480: the title strip to y 40, the activity bar to x 48,
    // the side panel to x 224 and its splitter to 232, the main area to
    // y 324, the bottom splitter to 332, the bottom panel to the status
    // bar at y 456.
    checks.is((400, 20), RAISED, "the title strip");
    checks.is((400, 39), ACCENT, "the title strip's rule");
    checks.is((1, 64), ACCENT, "the bar beside the page shown");
    checks.is((24, 300), RAISED, "the activity bar");
    checks.is((150, 300), PANEL, "the side panel");
    checks.is((700, 100), BG, "the main area");
    checks.is((238, 40), ACCENT, "the main area's bracket corner");
    checks.is((600, 420), PANEL, "the bottom panel");
    checks.is((500, 470), BAR, "the status bar");
    checks.finish(&offscreen);
}

/// The shell with the command palette open, by Ctrl+Shift+P, on the query
/// `tog`, which the two toggles match: the first picked, the matched
/// letters lit.
#[test]
fn studio_palette() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    frame(&mut offscreen, &[]);
    frame(
        &mut offscreen,
        &[
            key(Key::LeftControl, true),
            key(Key::LeftShift, true),
            key(Key::P, true),
            key(Key::P, false),
            key(Key::LeftShift, false),
            key(Key::LeftControl, false),
        ],
    );
    frame(
        &mut offscreen,
        &[Event::Text('t'), Event::Text('o'), Event::Text('g')],
    );
    let pixels = frame(&mut offscreen, &[]);
    save("studio_palette", offscreen.renderer(), &pixels);

    let mut checks = Checks {
        pixels: &pixels,
        failed: Vec::new(),
    };
    // The palette 480 wide in the middle, from y 12: its field from
    // (170, 22) and two rows under it.
    checks.is((165, 40), POPUP, "the palette");
    checks.is((166, 12), ACCENT, "the palette's bracket corner");
    checks.is((171, 34), ACCENT, "the field's focus ring");
    checks.is((600, 34), ACTIVE, "the field, focused");
    // The shade darkens all the rest.
    let shaded = checks.at((500, 470));
    if !shaded.iter().zip(BAR).take(3).all(|(&a, b)| a + 2 < b) {
        checks
            .failed
            .push(format!("the status bar under the shade is {shaded:?}"));
    }
    checks.finish(&offscreen);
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
