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

//! UI styles read from data (roadmap M16.4, ADR-0131): the [`UiTheme`]
//! asset, a UI style file the cook checked, which gives the game UI
//! toolkit's [`UiStyle`], and through
//! [`MenuStyle::of`](crate::menu::MenuStyle::of) the menu kit's.

use std::fmt;

use nadir_assets::{Asset, AssetError, AssetServer, DecodeCtx, FinalizeCtx, Handle, Scope};
use nadir_codec::ui_style::{self, FrameDef, UiStyleDef};
use nadir_core::Rect;
use nadir_render::{Atlas, AtlasFrame, Font, Texture};
use nadir_ui::{Insets, NineSlice, UiStyle};

/// A UI style file the cook checked and wrote as `data/ui/<name>.kbj`
/// (`assets-and-codecs.md`, "UI styles"): the font, frames, sizes and
/// colors of a game's UI, loaded with the [`AssetServer`] as any asset.
///
/// [`UiTheme::load_now_in`] loads it with the font and the atlas it names,
/// and [`UiTheme::style`] gives the [`UiStyle`] of the game UI toolkit
/// (`nadir::ui`) that it describes. [`MenuStyle::of`] makes the menu kit's
/// style of that, so one file gives both their look. What the file leaves
/// out is as [`UiStyle::new`] has it.
///
/// `style` finds the font and the sprites as they are loaded now, and
/// allocates nothing, so a game can ask for it each frame or tick. Under
/// `dev`, it then follows an edit of the file, or of the font or the
/// atlas, while the game runs. While the style cannot be made, as when a
/// file it names now is missing, it gives `None`: keep the last one.
///
/// ```no_run
/// use nadir::prelude::*;
/// use nadir::assets::{AssetError, Scope};
/// use nadir::menu::MenuStyle;
/// use nadir::UiTheme;
///
/// /// The menus' look, a resource of the game's.
/// struct Look {
///     theme: Handle<UiTheme>,
///     menus: MenuStyle,
/// }
///
/// fn load(app: &App) -> Result<Look, AssetError> {
///     let mut server = app.world().resource_mut::<AssetServer>();
///     let mut ctx = FinalizeCtx::new();
///     let path = "data/ui/menu.kbj";
///     let theme = UiTheme::load_now_in(&mut server, path, Scope::Global, &mut ctx)?;
///     let style = server
///         .get(theme)
///         .and_then(|theme| theme.style(&server))
///         .expect("the theme, its font and its atlas are loaded");
///     Ok(Look { theme, menus: MenuStyle::of(&style) })
/// }
///
/// /// A frame system: the look as the file has it now.
/// fn follow(world: &World, _: &Frame) {
///     let mut look = world.resource_mut::<Look>();
///     let server = world.resource::<AssetServer>();
///     if let Some(style) = server.get(look.theme).and_then(|theme| theme.style(&server)) {
///         look.menus = MenuStyle::of(&style);
///     }
/// }
/// ```
///
/// A [`FontMeasure`](nadir_ui::FontMeasure) holds a copy of the font: when
/// [`UiStyle::font`] changes, or its file does, make it again.
///
/// [`MenuStyle::of`]: crate::menu::MenuStyle::of
#[derive(Clone, Debug, PartialEq)]
pub struct UiTheme {
    def: UiStyleDef,
}

impl UiTheme {
    /// Loads the style file at `path`, then the font and the atlas it
    /// names, at once, and starts loading their pages, all in `scope`: what
    /// the style needs to be drawn. It blocks until the files are read, as
    /// [`AssetServer::load_now_in`] does; the pages, textures, are made on
    /// the GPU by a later finish.
    ///
    /// # Errors
    ///
    /// Any [`AssetError`] of the style's file, the font's or the atlas's,
    /// and [`AssetError::Invalid`] when the atlas has no sprite of a name
    /// the style gives, a frame's sprite was trimmed, or its border is wider
    /// than it is.
    pub fn load_now_in(
        server: &mut AssetServer,
        path: &str,
        scope: Scope,
        ctx: &mut FinalizeCtx<'_>,
    ) -> Result<Handle<Self>, AssetError> {
        let handle = server.load_now_in::<Self>(path, scope, ctx)?;
        let theme = server.get(handle).cloned().ok_or_else(|| {
            AssetError::Invalid(format!("the UI style `{path}` is not in the asset server"))
        })?;
        theme.load_parts(server, scope, ctx)?;
        Ok(handle)
    }

    /// What the file says: the paths, frames, sizes and colors it gives,
    /// with `None` for what it leaves out.
    pub fn def(&self) -> &UiStyleDef {
        &self.def
    }

    /// The style, drawn with the font and the atlas in `server`: `None`
    /// while one of them, or a page of the atlas, is not loaded there, or
    /// while the atlas does not have the sprites the file names. A page's
    /// texture may still be loading: what is drawn of it shows once it is
    /// made. Its scale is [`UiStyle::new`]'s, for the game to set.
    pub fn style(&self, server: &AssetServer) -> Option<UiStyle> {
        self.resolve(server).ok()
    }

    /// Loads the font and the atlas in `scope`, and starts loading their
    /// pages; then checks that the style can be drawn with them.
    pub(crate) fn load_parts(
        &self,
        server: &mut AssetServer,
        scope: Scope,
        ctx: &mut FinalizeCtx<'_>,
    ) -> Result<(), AssetError> {
        Font::load_now_in(server, &self.def.font, scope, ctx)?;
        let atlas = server.load_now_in::<Atlas>(&self.def.atlas, scope, ctx)?;
        if let Some(atlas) = server.get(atlas).cloned() {
            atlas.load_pages(server, scope);
        }
        self.resolve(server)
            .map(|_| ())
            .map_err(|misfit| AssetError::Invalid(misfit.to_string()))
    }

    /// The style, or why it cannot be drawn with what `server` has.
    fn resolve<'a>(&'a self, server: &'a AssetServer) -> Result<UiStyle, Misfit<'a>> {
        let def = &self.def;
        let font = server
            .assets::<Font>()
            .and_then(|fonts| fonts.handle(&def.font))
            .filter(|&font| server.get(font).is_some())
            .ok_or(Misfit::NotLoaded(&def.font))?;
        let atlas = server
            .assets::<Atlas>()
            .and_then(|atlases| atlases.get(atlases.handle(&def.atlas)?))
            .ok_or(Misfit::NotLoaded(&def.atlas))?;
        let sprite = |name| self.sprite(server, atlas, name);
        let (white, white_frame) = sprite(&def.white)?;
        // The middle of the white texels, off their edges.
        let uv = white_frame.uv();
        let white_uv = Rect::from_center_size(uv.center(), uv.size() * 0.5);

        let mut style = UiStyle::new(font, white, white_uv);
        for (to, from) in [
            (&mut style.panel, &def.panel),
            (&mut style.button, &def.button),
        ] {
            if let Some(from) = from {
                let (texture, frame) = sprite(&from.sprite)?;
                *to = Some(nine_slice(from, texture, frame)?);
            }
        }
        let sizes = &def.sizes;
        for (to, from) in [
            (&mut style.padding, sizes.padding),
            (&mut style.gap, sizes.gap),
            (&mut style.row, sizes.row),
            (&mut style.slider, sizes.slider),
            (&mut style.track, sizes.track),
            (&mut style.scroll_bar, sizes.scroll_bar),
            (&mut style.wheel, sizes.wheel),
        ] {
            if let Some(from) = from {
                *to = from;
            }
        }
        let (to, from) = (&mut style.colors, &def.colors);
        for (to, from) in [
            (&mut to.panel, from.panel),
            (&mut to.widget, from.widget),
            (&mut to.focus, from.focus),
            (&mut to.pressed, from.pressed),
            (&mut to.selected, from.selected),
            (&mut to.accent, from.accent),
            (&mut to.text, from.text),
            (&mut to.title, from.title),
            (&mut to.dim, from.dim),
            (&mut to.track, from.track),
            (&mut to.shade, from.shade),
            (&mut to.accepts, from.accepts),
            (&mut to.refuses, from.refuses),
        ] {
            if let Some(from) = from {
                *to = from;
            }
        }
        Ok(style)
    }

    /// The first frame of the sprite `name` of `atlas`, and its page.
    fn sprite<'a>(
        &'a self,
        server: &AssetServer,
        atlas: &'a Atlas,
        name: &'a str,
    ) -> Result<(Handle<Texture>, &'a AtlasFrame), Misfit<'a>> {
        let frame = atlas
            .sprite(name)
            .and_then(|sprite| sprite.frame(0))
            .ok_or(Misfit::NoSprite {
                atlas: &self.def.atlas,
                name,
            })?;
        if frame.is_empty() {
            return Err(Misfit::Clear(name));
        }
        let page = atlas.page(frame).map_or("", |page| page.path());
        let texture = server
            .assets::<Texture>()
            .and_then(|textures| textures.handle(page))
            .ok_or(Misfit::NotLoaded(page))?;
        Ok((texture, frame))
    }
}

/// The frame `def` cut from `frame` of `texture`.
fn nine_slice<'a>(
    def: &'a FrameDef,
    texture: Handle<Texture>,
    frame: &AtlasFrame,
) -> Result<NineSlice, Misfit<'a>> {
    if frame.size() != frame.source_size() {
        return Err(Misfit::Trimmed(&def.sprite));
    }
    let size = frame.size().as_vec2();
    let [left, top, right, bottom] = def.border;
    if left + right > size.x || top + bottom > size.y {
        return Err(Misfit::WideBorder(&def.sprite));
    }
    Ok(NineSlice {
        texture,
        uv: frame.uv(),
        size,
        border: Insets {
            left,
            top,
            right,
            bottom,
        },
    })
}

impl Asset for UiTheme {
    type Decoded = UiStyleDef;
    const EXTENSIONS: &'static [&'static str] = &["kbj"];

    fn decode(bytes: &[u8], ctx: &DecodeCtx<'_>) -> Result<UiStyleDef, AssetError> {
        ui_style::parse(bytes, ctx.limits()).map_err(AssetError::Decode)
    }

    fn finalize(def: UiStyleDef, _ctx: &mut FinalizeCtx<'_>) -> Result<Self, AssetError> {
        Ok(Self { def })
    }
}

/// Why a style cannot be drawn with what is loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Misfit<'a> {
    /// The file of this path is not loaded.
    NotLoaded(&'a str),
    /// The atlas has no sprite of this name.
    NoSprite { atlas: &'a str, name: &'a str },
    /// The sprite of this name has no pixels.
    Clear(&'a str),
    /// The sprite of a frame has clear edges, which the cook cut off: the
    /// border would count from the wrong texels.
    Trimmed(&'a str),
    /// A frame's border keeps more texels than its sprite has.
    WideBorder(&'a str),
}

impl fmt::Display for Misfit<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotLoaded(path) => write!(f, "its `{path}` is not loaded"),
            Self::NoSprite { atlas, name } => {
                write!(f, "its atlas `{atlas}` has no sprite `{name}`")
            }
            Self::Clear(name) => write!(f, "its sprite `{name}` has no pixels"),
            Self::Trimmed(name) => write!(
                f,
                "its frame's sprite `{name}` has clear edges, which the cook trimmed: crop the \
                 image, or give it a sidecar with `\"trim\": false`"
            ),
            Self::WideBorder(name) => {
                write!(f, "its frame's border is wider than its sprite `{name}`")
            }
        }
    }
}

#[cfg(test)]
mod tests;
