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

//! The look of the game's screens, from its UI style, cooked from
//! `games/fleet/assets/data/ui/fleet.jsonc` (ADR-0131): the font, the
//! frames, the sizes and the colors that the refit screen (`refit.rs`) and
//! what is drawn over the battle (`hud.rs`) share. Under `dev`, it follows
//! an edit of the file while the game runs.

use std::error::Error;

use nadir::UiTheme;
use nadir::assets::Scope;
use nadir::prelude::*;
use nadir::ui::{FontMeasure, UiStyle};

use crate::art::COOK;

/// The cooked style.
const THEME: &str = "data/ui/fleet.kbj";

/// The screens' look: a resource.
pub(crate) struct Look {
    theme: Handle<UiTheme>,
    /// The style as the file has it now.
    pub(crate) style: UiStyle,
    /// The measures of its font.
    pub(crate) measure: FontMeasure,
}

impl Look {
    /// Loads the style, with its font and its atlas.
    ///
    /// # Errors
    ///
    /// If one of them is not there, or they do not go together: the error
    /// says to cook the assets.
    pub(crate) fn load(app: &App) -> Result<Self, Box<dyn Error>> {
        let mut server = app.world().resource_mut::<AssetServer>();
        let mut ctx = FinalizeCtx::new();
        let theme =
            UiTheme::load_now_in(&mut server, THEME, Scope::Global, &mut ctx).map_err(|error| {
                format!("the screens' look, `{THEME}`, cannot be loaded: {error}; {COOK}")
            })?;
        let style = server
            .get(theme)
            .and_then(|theme| theme.style(&server))
            .ok_or("the screens' look did not load")?;
        let font = server
            .get(style.font)
            .cloned()
            .ok_or("the screens' font did not load")?;
        Ok(Self {
            theme,
            style,
            measure: FontMeasure::new(font),
        })
    }
}

/// The look, as its file and its font are now: under `dev` they may have
/// changed, and while the style cannot be drawn, the last one stays.
pub(crate) fn follow_look(world: &World, _frame: &Frame) {
    let mut look = world.resource_mut::<Look>();
    let server = world.resource::<AssetServer>();
    let theme = server.get(look.theme);
    if let Some(style) = theme.and_then(|theme| theme.style(&server)) {
        look.style = style;
    }
    if let Some(font) = server.get(look.style.font)
        && font != look.measure.font()
    {
        look.measure = FontMeasure::new(font.clone());
    }
}
