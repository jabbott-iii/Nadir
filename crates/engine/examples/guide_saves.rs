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

//! Saves: the game saved into a slot at one key, loaded back at another,
//! and the player told how each went.
//!
//! An example of the instructions page, `site/pages/instructions.html`,
//! which `cargo xtask site` copies into the page without these comments.

use nadir::log::{info, warn};
use nadir::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Save,
    Load,
}

impl ActionSet for Act {
    const ALL: &'static [Self] = &[Act::Save, Act::Load];

    fn index(self) -> usize {
        self as usize
    }

    fn name(self) -> &'static str {
        match self {
            Act::Save => "save",
            Act::Load => "load",
        }
    }

    fn kind(self) -> ActionKind {
        ActionKind::Button
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut map = ActionMap::<Act>::new()?;
    map.bind(Act::Save, 0, Binding::Key(Key::F8))?;
    map.bind(Act::Load, 0, Binding::Key(Key::F9))?;
    let mut app = App::new(Config::default())
        .add_actions(map)
        .add_fixed_system(FixedStage::Gameplay, "save_or_load", save_or_load)
        .add_frame_system(FrameStage::Ui, "tell_the_player", tell_the_player);
    app.load_level("field")?;
    // The level's entities have the save ids the cook gave them. The player,
    // spawned here, takes the next free one, so that saves keep it too.
    let world = app.world_mut();
    let id = world.resource_mut::<SaveIds>().assign();
    world
        .spawn()
        .with(Transform::at(Vec2::new(64.0, 48.0)))
        .with(Player)
        .with(id);
    app.run()?;
    Ok(())
}

/// F8 saves into the slot `slot1`, and F9 loads it, after this tick.
fn save_or_load(world: &World, _tick: &Tick) {
    let actions = world.resource::<ActionState<Act>>();
    let mut saves = world.resource_mut::<Saves>();
    if actions.just_pressed(Act::Save) {
        saves.save("slot1");
    } else if actions.just_pressed(Act::Load) && saves.exists("slot1") {
        saves.load("slot1");
    }
}

/// How each save and load went. A save's event comes once its file is
/// written, while the game goes on.
fn tell_the_player(world: &World, _frame: &Frame) {
    for event in world.resource::<Events<SaveEvent>>().frame_events() {
        match event {
            SaveEvent::Saved { slot } => info!("saved into {slot}"),
            SaveEvent::Loaded {
                slot,
                from_backup: Some(why),
            } => warn!("{slot}'s last save was damaged ({why}); the one before it loaded"),
            SaveEvent::Loaded { slot, .. } => info!("loaded {slot}"),
            SaveEvent::SaveFailed { slot, reason } => warn!("{slot} was not saved: {reason}"),
            SaveEvent::LoadFailed { slot, reason, .. } => {
                warn!("{slot} was not loaded: {reason}");
            }
            // The engine may add outcomes in a later version.
            _ => {}
        }
    }
}
