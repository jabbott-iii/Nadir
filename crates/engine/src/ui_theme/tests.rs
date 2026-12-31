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

//! The UI styles read from data: what a file sets and what it leaves out,
//! the frames, the menu kit's style, what is refused, what is found again
//! once files change, steady calls that allocate nothing, and hot reload
//! under `dev`.

use std::sync::PoisonError;

use nadir_codec::{Limits, json, kbj};
use nadir_core::{Color, Vec2};
use nadir_render::UiScale;
use nadir_ui::UiColors;

use super::*;
use crate::App;
use crate::menu::MenuStyle;
use crate::particles::tests::{Files, app};

const STYLE: &str = "data/ui/menu.kbj";
const FONT: &str = "atlas/fonts/tiny.font.kbj";
const ATLAS: &str = "atlas/fonts.kbj";

/// A style file of `members`, and of the font, the atlas and the white
/// sprite here.
fn style_file(members: &str) -> String {
    format!(r#"{{ "font": "{FONT}", "atlas": "{ATLAS}", "white": "fonts/white"{members} }}"#)
}

/// A font of one glyph, a frame of the sprite `fonts/tiny` of [`ATLAS`].
const FONT_FILE: &str = r#"{ "version": 1, "face": "Tiny", "size": -6, "line_height": 6, "base": 5,
    "atlas": "atlas/fonts.kbj", "sprite": "fonts/tiny",
    "glyphs": [ { "id": 65, "frame": 0, "x": 0, "y": 1, "advance": 4 } ],
    "kerning": [], "fallback": { "frame": 0, "x": 0, "y": 0, "advance": 4 } }"#;

/// The page of the atlas, as first written.
const PAGE: &str = "atlas/fonts_0.qoi";

/// An atlas of a 64 × 32 page `page`: the font's glyph; the sprite `white`,
/// 4 × 4 at (`x`, 0); `ui/button`, 8 × 6; `ui/clear`, with no pixels;
/// `ui/panel`, 16 × 12; and `ui/trimmed`, cut from 8 × 8 to 6 × 8.
fn atlas_file(page: &str, white: &str, x: u32) -> String {
    let sprite = |name: &str, [x, y, w, h]: [u32; 4], [ox, sw, sh]: [u32; 3]| {
        format!(
            r#"{{ "name": "{name}", "pivot": [0.0, 0.0], "frames": [ {{ "page": 0,
                "x": {x}, "y": {y}, "w": {w}, "h": {h}, "ox": {ox}, "oy": 0,
                "sw": {sw}, "sh": {sh} }} ] }}"#
        )
    };
    let mut sprites = [
        sprite("fonts/tiny", [0, 0, 3, 5], [0, 3, 5]),
        sprite(white, [x, 0, 4, 4], [0, 4, 4]),
        sprite("ui/button", [16, 0, 8, 6], [0, 8, 6]),
        sprite("ui/clear", [0, 0, 0, 0], [0, 4, 4]),
        sprite("ui/panel", [32, 16, 16, 12], [0, 16, 12]),
        sprite("ui/trimmed", [48, 0, 6, 8], [1, 8, 8]),
    ];
    // In byte order of their names, which each starts with.
    sprites.sort();
    let sprites = sprites.join(", ");
    format!(
        r#"{{ "version": 3, "pages": [ {{ "path": "{page}", "w": 64, "h": 32 }} ],
            "sprites": [ {sprites} ] }}"#
    )
}

/// Writes `text`, JSON, as the file `path` of `files`, as the cook writes
/// it: KBJ.
fn write(files: &Files, path: &str, text: &str) {
    let value = json::parse(text, Limits::default()).expect("the test's JSON");
    let bytes = kbj::encode(&value, Limits::default()).expect("encodable");
    let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
    files.insert(path.to_string(), bytes);
}

/// An app whose files are the font, the atlas and a style of `members`,
/// none of them loaded.
fn app_of(members: &str) -> (App, Files) {
    let (app, _, files) = app(&[]);
    write(&files, FONT, FONT_FILE);
    write(&files, ATLAS, &atlas_file(PAGE, "fonts/white", 8));
    write(&files, STYLE, &style_file(members));
    (app, files)
}

/// Loads the style of `app`, with its font and atlas.
fn load(app: &App) -> Result<Handle<UiTheme>, AssetError> {
    let mut server = app.world().resource_mut::<AssetServer>();
    UiTheme::load_now_in(&mut server, STYLE, Scope::Global, &mut FinalizeCtx::new())
}

/// The style of `theme`, as [`UiTheme::style`] gives it now.
fn style(app: &App, theme: Handle<UiTheme>) -> Option<UiStyle> {
    let server = app.world().resource::<AssetServer>();
    server.get(theme).expect("loaded").style(&server)
}

/// The handle of the asset at `path`, which was asked for.
fn handle<T: Asset>(app: &App, path: &str) -> Handle<T> {
    let server = app.world().resource::<AssetServer>();
    let handle = server.assets::<T>().and_then(|assets| assets.handle(path));
    handle.unwrap_or_else(|| panic!("`{path}` was not loaded"))
}

/// The style of [`UiStyle::new`] with the font, the page and the white
/// sprite of [`app_of`].
fn plain(app: &App) -> UiStyle {
    // The middle half of the white sprite: (9, 1) to (11, 3) of 64 × 32.
    let uv = Rect::new(
        Vec2::new(9.0 / 64.0, 1.0 / 32.0),
        Vec2::new(11.0 / 64.0, 3.0 / 32.0),
    );
    UiStyle::new(handle(app, FONT), handle(app, PAGE), uv)
}

#[test]
fn a_style_of_a_font_an_atlas_and_a_white_sprite_is_the_default_look() {
    let (app, _) = app_of("");
    let theme = load(&app).expect("the style");
    let style = style(&app, theme).expect("its font and atlas are loaded");
    assert_eq!(style, plain(&app));
    // And the menu kit's is its own default.
    assert_eq!(
        MenuStyle::of(&style),
        MenuStyle::new(style.font, style.white, style.white_uv)
    );
    let server = app.world().resource::<AssetServer>();
    let def = server.get(theme).expect("loaded").def();
    assert_eq!((def.font.as_str(), def.atlas.as_str()), (FONT, ATLAS));
}

#[test]
fn every_member_of_a_file_sets_its_field() {
    let (app, _) = app_of(
        r##", "padding": 1, "gap": 2.5, "row": 3, "slider": 4, "track": 5, "scroll_bar": 6,
        "wheel": 7,
        "panel": { "sprite": "ui/panel", "border": [1, 2, 3, 4] },
        "button": { "sprite": "ui/button", "border": [4, 3, 4, 3] },
        "colors": { "panel": "#010000", "widget": "#020000", "focus": "#030000",
          "pressed": "#040000", "selected": "#050000", "accent": "#060000", "text": "#070000",
          "title": "#080000", "dim": "#090000", "track": "#0a0000", "shade": "#0b000080",
          "accepts": "#0c0000", "refuses": "#0d0000" }"##,
    );
    let theme = load(&app).expect("the style");
    let style = style(&app, theme).expect("its font and atlas are loaded");
    let texture = handle(&app, PAGE);
    let mut expected = plain(&app);
    expected.padding = 1.0;
    expected.gap = 2.5;
    expected.row = 3.0;
    expected.slider = 4.0;
    expected.track = 5.0;
    expected.scroll_bar = 6.0;
    expected.wheel = 7.0;
    expected.panel = Some(NineSlice {
        texture,
        uv: Rect::new(Vec2::new(0.5, 0.5), Vec2::new(0.75, 0.875)),
        size: Vec2::new(16.0, 12.0),
        border: Insets {
            left: 1.0,
            top: 2.0,
            right: 3.0,
            bottom: 4.0,
        },
    });
    // Its corners meet: a border as wide as the sprite is allowed.
    expected.button = Some(NineSlice {
        texture,
        uv: Rect::new(Vec2::new(0.25, 0.0), Vec2::new(0.375, 0.1875)),
        size: Vec2::new(8.0, 6.0),
        border: Insets {
            left: 4.0,
            top: 3.0,
            right: 4.0,
            bottom: 3.0,
        },
    });
    let red = |red| Color::rgb(red, 0, 0);
    let colors = &mut expected.colors;
    colors.panel = red(1);
    colors.widget = red(2);
    colors.focus = red(3);
    colors.pressed = red(4);
    colors.selected = red(5);
    colors.accent = red(6);
    colors.text = red(7);
    colors.title = red(8);
    colors.dim = red(9);
    colors.track = red(10);
    colors.shade = Color::rgba(11, 0, 0, 128);
    colors.accepts = red(12);
    colors.refuses = red(13);
    assert_eq!(style, expected);
}

#[test]
fn the_menu_kits_style_takes_the_font_scale_sizes_and_colors_of_a_style() {
    let (app, _) = app_of(
        r##", "padding": 1, "gap": 2.5, "row": 3, "slider": 4,
        "colors": { "panel": "#010000", "widget": "#020000", "focus": "#030000",
          "accent": "#060000", "text": "#070000", "title": "#080000", "dim": "#090000",
          "track": "#0a0000", "shade": "#0b000080" }"##,
    );
    let theme = load(&app).expect("the style");
    let mut style = style(&app, theme).expect("its font and atlas are loaded");
    style.scale = UiScale::Pixel(2);
    let mut expected = MenuStyle::new(style.font, style.white, style.white_uv);
    expected.scale = UiScale::Pixel(2);
    expected.gap = 2.5;
    expected.row = 3.0;
    let red = |red| Color::rgb(red, 0, 0);
    let colors = &mut expected.colors;
    colors.panel = red(1);
    colors.row = red(2);
    colors.focus = red(3);
    colors.accent = red(6);
    colors.text = red(7);
    colors.title = red(8);
    colors.dim = red(9);
    colors.track = red(10);
    colors.backdrop = Color::rgba(11, 0, 0, 128);
    // The column's place and width, and its padding, stay the menu kit's.
    assert_eq!(MenuStyle::of(&style), expected);
}

#[test]
fn a_style_that_leaves_a_color_out_keeps_the_default_one() {
    let (app, _) = app_of(r##", "colors": { "accent": "#ff0080" }"##);
    let theme = load(&app).expect("the style");
    let mut colors = UiColors::default();
    colors.accent = Color::rgb(255, 0, 128);
    assert_eq!(style(&app, theme).expect("loaded").colors, colors);
}

/// Why loading a style of `members` fails, its files changed by `change`.
fn refusal(members: &str, change: impl FnOnce(&Files)) -> String {
    let (app, files) = app_of(members);
    change(&files);
    load(&app).expect_err("refused").to_string()
}

#[test]
fn a_style_whose_sprites_do_not_fit_is_refused_and_says_why() {
    let frame = |sprite: &str, border: &str| {
        format!(r#", "panel": {{ "sprite": "{sprite}", "border": [{border}] }}"#)
    };
    for (members, reason) in [
        (
            frame("ui/none", "1, 1, 1, 1"),
            "its atlas `atlas/fonts.kbj` has no sprite `ui/none`",
        ),
        (
            frame("ui/clear", "0, 0, 0, 0"),
            "its sprite `ui/clear` has no pixels",
        ),
        (
            frame("ui/trimmed", "1, 1, 1, 1"),
            "its frame's sprite `ui/trimmed` has clear edges, which the cook trimmed: crop the \
             image, or give it a sidecar with `\"trim\": false`",
        ),
        (
            frame("ui/panel", "8, 0, 8.5, 0"),
            "its frame's border is wider than its sprite `ui/panel`",
        ),
        (
            frame("ui/panel", "0, 6, 0, 6.5"),
            "its frame's border is wider than its sprite `ui/panel`",
        ),
    ] {
        assert_eq!(refusal(&members, |_| ()), reason, "{members}");
        // A button's frame is checked as a panel's is.
        let button = members.replace("panel\": {", "button\": {");
        assert_eq!(refusal(&button, |_| ()), reason, "{button}");
    }
    let no_white = |files: &Files| write(files, ATLAS, &atlas_file(PAGE, "ui/white", 8));
    assert_eq!(
        refusal("", no_white),
        "its atlas `atlas/fonts.kbj` has no sprite `fonts/white`"
    );
}

#[test]
fn a_style_whose_file_font_or_atlas_does_not_load_is_refused() {
    let without = |path: &'static str| {
        move |files: &Files| {
            let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
            files.remove(path).expect("a file");
        }
    };
    for path in [STYLE, FONT, ATLAS] {
        assert_eq!(refusal("", without(path)), "no such file", "{path}");
    }
    assert_eq!(
        refusal(r#", "row": 0"#, |_| ()),
        "UI style error at `row`: expected a number above 0, up to 4,096"
    );
}

#[test]
fn a_style_is_none_until_its_font_and_atlas_are_loaded() {
    let (app, _) = app_of("");
    let mut ctx = FinalizeCtx::new();
    let theme = {
        let mut server = app.world().resource_mut::<AssetServer>();
        server
            .load_now::<UiTheme>(STYLE, &mut ctx)
            .expect("the file alone")
    };
    assert_eq!(style(&app, theme), None, "neither");
    {
        let mut server = app.world().resource_mut::<AssetServer>();
        server.load_now::<Font>(FONT, &mut ctx).expect("the font");
    }
    assert_eq!(style(&app, theme), None, "no atlas");
    let atlas = {
        let mut server = app.world().resource_mut::<AssetServer>();
        server.load_now::<Atlas>(ATLAS, &mut ctx).expect("an atlas")
    };
    assert_eq!(style(&app, theme), None, "no page");
    {
        let mut server = app.world().resource_mut::<AssetServer>();
        let atlas = server.get(atlas).cloned().expect("made");
        atlas.load_pages(&mut server, Scope::Global);
    }
    assert_eq!(style(&app, theme), Some(plain(&app)));
}

#[test]
fn a_style_is_none_while_its_font_is_still_loading() {
    let (app, _) = app_of("");
    let mut ctx = FinalizeCtx::new();
    let mut server = app.world().resource_mut::<AssetServer>();
    let theme = server.load_now::<UiTheme>(STYLE, &mut ctx).expect("alone");
    let atlas = server.load_now::<Atlas>(ATLAS, &mut ctx).expect("an atlas");
    let atlas = server.get(atlas).cloned().expect("made");
    atlas.load_pages(&mut server, Scope::Global);
    server.load::<Font>(FONT);
    drop(server);
    assert_eq!(style(&app, theme), None);
    let mut server = app.world().resource_mut::<AssetServer>();
    server.finish_all_loads(&mut ctx);
    drop(server);
    assert_eq!(style(&app, theme), Some(plain(&app)));
}

#[test]
fn a_style_s_sprites_may_be_in_another_atlas_than_its_font() {
    let (app, files) = app_of("");
    write(&files, "ui.kbj", &atlas_file("ui_0.qoi", "ui/white", 8));
    let file = style_file("")
        .replace(ATLAS, "ui.kbj")
        .replace("fonts/white", "ui/white");
    write(&files, STYLE, &file);
    let theme = load(&app).expect("the style");
    let mut expected = plain(&app);
    expected.white = handle(&app, "ui_0.qoi");
    assert_ne!(expected.white, handle(&app, PAGE));
    assert_eq!(style(&app, theme), Some(expected));
}

/// The counter is `dev`'s.
#[cfg(feature = "dev")]
#[test]
fn a_style_asked_for_again_allocates_nothing() {
    let (app, _) = app_of(
        r#", "panel": { "sprite": "ui/panel", "border": [1, 2, 3, 4] },
        "button": { "sprite": "ui/button", "border": [1, 1, 1, 1] }"#,
    );
    let theme = load(&app).expect("the style");
    let server = app.world().resource::<AssetServer>();
    let first = server.get(theme).and_then(|theme| theme.style(&server));
    assert!(first.is_some());
    let start = nadir_platform::thread_alloc_counts();
    for _ in 0..10 {
        let again = server.get(theme).and_then(|theme| theme.style(&server));
        assert!(again == first);
        assert!(again.is_some_and(|style| MenuStyle::of(&style).row == 14.0));
    }
    let allocated = nadir_platform::thread_alloc_counts().since(start);
    assert_eq!(allocated, nadir_platform::AllocCounts::default());
}

/// Hot reload, under `dev` (M5.17).
#[cfg(feature = "dev")]
mod reloaded {
    use std::path::Path;

    use super::*;
    use crate::hot_reload::{HotReload, Reloads};

    /// Writes `text` as the file `path` of `files`, and reads it again.
    fn rewrite(app: &App, files: &Files, path: &str, text: &str) {
        write(files, path, text);
        let mut server = app.world().resource_mut::<AssetServer>();
        assert_eq!(server.reload(path), 1, "{path} is loaded once");
        finish(&mut server);
    }

    /// Makes what was read, but for the pages, whose files the tests have
    /// not.
    fn finish(server: &mut AssetServer) {
        server.finish_all_loads(&mut FinalizeCtx::new());
    }

    /// The styles reloaded, and those refused.
    fn reloads(app: &App) -> (u32, u32) {
        let reloads = app.world().resource::<Reloads>();
        (reloads.themes, reloads.themes_refused)
    }

    #[test]
    fn a_style_file_that_changes_changes_the_style() {
        let (mut app, files) = app_of("");
        let theme = load(&app).expect("the style");
        finish(&mut app.world().resource_mut::<AssetServer>());
        let mut hot = HotReload::start(app.world(), Path::new(""));
        let before = style(&app, theme).expect("loaded");

        let changed = style_file(r##", "row": 20, "colors": { "focus": "#ff0000" }"##);
        rewrite(&app, &files, STYLE, &changed);
        hot.assets(app.world_mut());
        assert_eq!(reloads(&app), (1, 0));
        let mut expected = before;
        expected.row = 20.0;
        expected.colors.focus = Color::rgb(255, 0, 0);
        assert_eq!(style(&app, theme), Some(expected));

        // It is handled once.
        hot.assets(app.world_mut());
        assert_eq!(reloads(&app), (1, 0));
    }

    #[test]
    fn a_malformed_file_leaves_the_style_as_it_was() {
        let (mut app, files) = app_of(r#", "row": 20"#);
        let theme = load(&app).expect("the style");
        finish(&mut app.world().resource_mut::<AssetServer>());
        let mut hot = HotReload::start(app.world(), Path::new(""));
        let before = style(&app, theme).expect("loaded");
        rewrite(&app, &files, STYLE, &style_file(r#", "row": -1"#));
        hot.assets(app.world_mut());
        assert_eq!(reloads(&app), (0, 0));
        assert_eq!(style(&app, theme), Some(before));
    }

    #[test]
    fn a_style_that_names_another_font_loads_it_once_nothing_is_pending() {
        const BIG: &str = "atlas/fonts/big.font.kbj";
        let (mut app, files) = app_of("");
        let theme = load(&app).expect("the style");
        finish(&mut app.world().resource_mut::<AssetServer>());
        let mut hot = HotReload::start(app.world(), Path::new(""));
        write(&files, BIG, FONT_FILE);
        rewrite(&app, &files, STYLE, &style_file("").replace(FONT, BIG));
        // Another file of the same cook is still being read: the style
        // waits for it, and has no font meanwhile.
        app.world().resource_mut::<AssetServer>().reload(ATLAS);
        assert!(hot.assets(app.world_mut()), "the atlas is pending");
        assert_eq!(reloads(&app), (0, 0));
        assert_eq!(style(&app, theme), None);

        finish(&mut app.world().resource_mut::<AssetServer>());
        hot.assets(app.world_mut());
        assert_eq!(reloads(&app), (1, 0));
        let mut expected = plain(&app);
        expected.font = handle(&app, BIG);
        assert_ne!(expected.font, handle(&app, FONT));
        assert_eq!(style(&app, theme), Some(expected));
        // The font outlives the level that was played then.
        let mut server = app.world().resource_mut::<AssetServer>();
        server.unload_scope(Scope::Level);
        drop(server);
        assert_eq!(style(&app, theme), Some(expected));
    }

    #[test]
    fn a_style_file_that_changes_twice_before_it_is_handled_is_handled_once() {
        let (mut app, files) = app_of("");
        let theme = load(&app).expect("the style");
        finish(&mut app.world().resource_mut::<AssetServer>());
        let mut hot = HotReload::start(app.world(), Path::new(""));
        for row in [20, 30] {
            rewrite(
                &app,
                &files,
                STYLE,
                &style_file(&format!(", \"row\": {row}")),
            );
            app.world().resource_mut::<AssetServer>().reload(ATLAS);
            assert!(hot.assets(app.world_mut()), "the atlas is pending");
        }
        finish(&mut app.world().resource_mut::<AssetServer>());
        hot.assets(app.world_mut());
        assert_eq!(reloads(&app), (1, 0));
        assert_eq!(style(&app, theme).expect("loaded").row, 30.0);
    }

    #[test]
    fn a_style_that_names_a_sprite_the_atlas_lacks_is_counted_and_gives_none() {
        let (mut app, files) = app_of("");
        let theme = load(&app).expect("the style");
        finish(&mut app.world().resource_mut::<AssetServer>());
        let mut hot = HotReload::start(app.world(), Path::new(""));
        let changed = style_file("").replace("fonts/white", "ui/white");
        rewrite(&app, &files, STYLE, &changed);
        hot.assets(app.world_mut());
        assert_eq!(reloads(&app), (0, 1));
        assert_eq!(style(&app, theme), None);

        // Its atlas gets the sprite: the style is there again.
        let atlas = atlas_file(PAGE, "ui/white", 8);
        rewrite(&app, &files, ATLAS, &atlas);
        hot.assets(app.world_mut());
        assert_eq!(style(&app, theme), Some(plain(&app)));
    }

    #[test]
    fn an_atlas_packed_anew_moves_the_white_region_and_its_page() {
        let (mut app, files) = app_of("");
        let theme = load(&app).expect("the style");
        finish(&mut app.world().resource_mut::<AssetServer>());
        let mut hot = HotReload::start(app.world(), Path::new(""));
        rewrite(
            &app,
            &files,
            ATLAS,
            &atlas_file("atlas/fonts_1.qoi", "fonts/white", 40),
        );
        hot.assets(app.world_mut());
        let style = style(&app, theme).expect("the page was asked for");
        assert_eq!(style.white, handle(&app, "atlas/fonts_1.qoi"));
        assert_ne!(style.white, handle(&app, PAGE));
        assert_eq!(style.white_uv.min, Vec2::new(41.0 / 64.0, 1.0 / 32.0));
        assert_eq!(style.white_uv.max, Vec2::new(43.0 / 64.0, 3.0 / 32.0));
    }
}
