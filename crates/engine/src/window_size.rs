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

//! [`WindowSize`] and [`VirtualResolution`]: the size the frame is drawn
//! at, and the size of the image the world is drawn into, which map the
//! pointer to a UI's units; and [`ScaleFactor`], the window's density.

use nadir_core::UVec2;

/// The size of the inside of the window, in physical pixels: what the
/// frame is drawn into, and what the UI's views
/// ([`RenderFrame::ui`](nadir_render::RenderFrame::ui)) cover. A resource
/// of every build (development builds alone had it before roadmap M9.2,
/// ADR-0076).
///
/// [`App::run`](crate::App::run) sets it before each frame, and
/// [`Offscreen::frame`](crate::Offscreen::frame) to the size of its frames.
/// [`App::update`](crate::App::update) alone leaves it as it was: zero,
/// until a test sets it. With [`nadir_input::Input::pointer`] and the
/// [`VirtualResolution`], it maps the pointer to a UI's units
/// ([`nadir_render::UiSpace::new`]), as the menus do
/// ([`MenuInput::read`](crate::menu::MenuInput::read)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowSize(pub UVec2);

/// The size of the image the world is drawn into, in pixels:
/// [`Config::virtual_resolution`](crate::Config::virtual_resolution), as
/// [`App::new`](crate::App::new) was given it. A resource, so that a system
/// can place pixel UI ([`nadir_render::UiScale::Pixel`]) and map the pointer
/// with [`WindowSize`]. The renderer keeps the size it was made with: a
/// game that inserts another changes only what systems read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VirtualResolution(pub UVec2);

/// How many physical pixels one logical pixel covers, as the window last
/// said: 1.0 on a standard display, 2.0 on one of twice the density. A
/// resource of every build.
///
/// [`App::run`](crate::App::run) sets it from the window as it opens, and
/// [`App::update`](crate::App::update) from each
/// [`Event::ScaleFactorChanged`](nadir_platform::Event::ScaleFactorChanged)
/// after: each only to a finite factor above 0. It is 1.0 until then, as in
/// [`App::offscreen`](crate::App::offscreen), which has no window. With [`WindowSize`], a tool sizes its UI by it, or keeps the
/// window's size in logical pixels, which
/// [`Config::window_size`](crate::Config::window_size) takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScaleFactor(pub f32);

impl Default for ScaleFactor {
    fn default() -> Self {
        Self(1.0)
    }
}
