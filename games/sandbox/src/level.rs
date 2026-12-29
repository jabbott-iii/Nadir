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

//! The field as a level to finish (roadmap M9.7, ADR-0078): gems to find,
//! a gate they open, save points, and the enemies' catches.
//!
//! - Eight gems ([`Gem`]) lie about the field. One the person walks over
//!   is found: it goes, with a chime. Finding the last opens the gate
//!   ([`Gate`]) in the south wall: its bars rise, it stops being a wall,
//!   and stepping into its gateway wins. The game goes to its main menu,
//!   which shows the win page (`menus.rs`).
//! - Two save points ([`SavePoint`]) save the game into the slot [`SLOT`]
//!   as the person steps onto one, with the engine's saves (ADR-0078): the
//!   person, where they stand and the way they face, and which of the
//!   level's entities are left, so the gems found stay found. The game goes
//!   on while the file is written; then the engine's [`SaveEvent`] says how
//!   it went, in whichever state the game is by then, and the line at the
//!   bottom of the screen tells the player.
//! - A guard or one of the pack that comes within [`CATCH`] of the person
//!   catches them: they stand still for [`CAUGHT_TICKS`], then the game
//!   loads the slot, if this play saved into it or loaded it, or else
//!   starts the field afresh. The enemies are not saved, so they start
//!   afresh either way, in their rounds and their den.
//!
//! The gems, the gate and the save points are the level's entities, which
//! the LDtk level places, of the prefabs `gem`, `gate` and `save_point`:
//! a save keeps them by the ids the cook gives them. The person is made of
//! the prefab `person`, with a save id of the world's ([`SaveIds`]), so a
//! save keeps them too, and a load makes them again of their prefab. The
//! gate is open whenever no gem is left, so a save need not keep it.
//!
//! In the game, the top-left corner counts the gems left, and a line at
//! the bottom says what just happened, for three seconds ([`draw_hud`]).

use std::error::Error;
use std::fmt;
use std::mem;

use nadir::VirtualResolution;
use nadir::assets::Scope;
use nadir::collision::{ColliderKind, LayerMask};
use nadir::log::error;
use nadir::prelude::*;
use nadir::render::{TextDraw, UiList, UiScale, UiView};
use nadir::scene::{PrefabLibrary, TypeRegistry};

use crate::enemies::{Guard, PackMember};
use crate::menus::Menus;
use crate::{FIELD_LEVEL, PLAYER_START, load_sound, map};

/// The field's save slot: `field.ksav` in the game's saves folder (on
/// Linux `~/.local/share/Sandbox/saves`).
pub(crate) const SLOT: &str = "field";

/// How near a guard or one of the pack comes to the person to catch them,
/// in pixels, center to center: a little further than where it stops
/// beside them ([`crate::enemies::REACH`]), so that one that stops there
/// has caught them.
pub(crate) const CATCH: f32 = crate::enemies::REACH + 2.0;

/// How long the person stands caught before the game takes them back: a
/// second.
pub(crate) const CAUGHT_TICKS: u64 = 60;

/// How long the line at the bottom shows a message: 3 seconds.
const MESSAGE_TICKS: u32 = 180;

/// The person's prefab, `assets/data/prefabs/person.jsonc`.
const PERSON: &str = "person";

/// The cooked sounds of the level, made by `make_sounds.py`.
const GEM_SOUND: &str = "audio/sfx/gem.kpcm";
const SAVED_SOUND: &str = "audio/sfx/saved.kpcm";
const GATE_SOUND: &str = "audio/sfx/gate.kpcm";
const CAUGHT_SOUND: &str = "audio/sfx/caught.kpcm";
const WIN_SOUND: &str = "audio/sfx/win.kpcm";

/// The gate's clips: its bars rising, once, and the gate open, which a
/// load that finds no gem left shows at once.
const OPENING: &str = "sprites/gate/opening";
const OPEN: &str = "sprites/gate/open";

/// Where the count of the gems left is drawn, in UI pixels from the
/// top-left corner, and how far from the bottom the message line is.
const COUNT_AT: Vec2 = Vec2::new(6.0, 4.0);
const MESSAGE_MARGIN: f32 = 8.0;

/// The shadow under the HUD's text, a pixel down and right, so that it
/// reads on the grass and the paths alike.
const SHADOW: Color = Color::rgba(0, 0, 0, 200);

/// The messages of the line at the bottom.
const START: &str = "Find every gem to open the gate in the south";
const FOUND_ALL: &str = "Every gem found: the gate in the south is open";
const SAVED: &str = "Saved";
const NOT_SAVED: &str = "Not saved: the save could not be written";
const CAUGHT: &str = "Caught!";
const BACK_TO_SAVE: &str = "Caught: back to the last save point";
const BACK_TO_START: &str = "Caught: back to the start";
const FROM_BACKUP: &str = "The last save was damaged: the one before it loaded";
const NOT_LOADED: &str = "The save could not be loaded: back to the start";

nadir::scene::reflect_struct! {
    /// A gem to find: the level's prefab `gem` gives it, with a trigger
    /// that detects the people.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct Gem;
}

impl Component for Gem {}

nadir::scene::reflect_struct! {
    /// The gate in the south wall, which the last gem found opens: the
    /// level's prefab `gate` gives it, with a collider on the world's
    /// layer, a wall until it opens.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct Gate;
}

impl Component for Gate {}

nadir::scene::reflect_struct! {
    /// A save point: the level's prefab `save_point` gives it, with a
    /// trigger that detects the people.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct SavePoint;
}

impl Component for SavePoint {}

/// The level's sounds, each unless it did not load.
struct Sounds {
    gem: Option<Handle<Sound>>,
    saved: Option<Handle<Sound>>,
    gate: Option<Handle<Sound>>,
    caught: Option<Handle<Sound>>,
    win: Option<Handle<Sound>>,
}

/// Whether the person is free, or caught.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Catch {
    /// Free to walk.
    Free,
    /// Caught in the tick `at`, standing still.
    Caught { at: u64 },
    /// Taken back: the load of the slot, or the field's new start, is
    /// under way.
    Returning,
}

/// How the play of the field is going: a resource.
pub(crate) struct Play {
    sounds: Sounds,
    /// The gate's clips.
    opening: Handle<Clip>,
    open: Handle<Clip>,
    /// Whether the slot's file holds this play's save: one it saved, or the
    /// one it loaded. A catch loads the slot only then, or while `saving`, so
    /// that a new game is not taken back to an old game's save.
    pub(crate) saved: bool,
    /// Whether a save is being written, of this play or of one before it. Until
    /// the game hears how that went, a load of the slot gives that save.
    writing: bool,
    /// Whether the save that is being written is this play's: one it saved, or
    /// the one it loaded.
    saving: bool,
    pub(crate) catch: Catch,
    /// What the line at the bottom says, and for how many more ticks.
    pub(crate) message: &'static str,
    pub(crate) message_ticks: u32,
}

impl Play {
    /// Whether the person is caught, or being taken back, and so may not
    /// walk.
    pub(crate) fn is_caught(&self) -> bool {
        self.catch != Catch::Free
    }

    /// Shows `message` on the line at the bottom for [`MESSAGE_TICKS`].
    fn say(&mut self, message: &'static str) {
        self.message = message;
        self.message_ticks = MESSAGE_TICKS;
    }
}

/// Adds the level's play to the field: its components, the person's
/// prefab and the gate's clips, its sounds, which may fail with a warning,
/// and its systems. Call it after the atlas's clips are added
/// (`Sprites::load`).
///
/// # Errors
///
/// If the person's prefab cannot be loaded, or the atlas has not the
/// gate's clips: it says to cook the assets.
pub(crate) fn add(app: App) -> Result<App, Box<dyn Error>> {
    let app = app
        .register_component::<Gem>()
        .register_component::<Gate>()
        .register_component::<SavePoint>();
    let cook = "run `cargo xtask cook` to cook `assets/` into `target/cooked`";
    {
        let world = app.world();
        let mut server = world.resource_mut::<AssetServer>();
        let registry = world.resource::<TypeRegistry>();
        world
            .resource_mut::<PrefabLibrary>()
            .load(&mut server, &registry, PERSON, Scope::Global)
            .map_err(|error| format!("the person's prefab cannot be loaded: {error}; {cook}"))?;
    }
    let clip = |name: &str| {
        app.world()
            .resource::<Clips>()
            .find(name)
            .ok_or_else(|| format!("the atlas has no clip `{name}`; {cook}"))
    };
    let (opening, open) = (clip(OPENING)?, clip(OPEN)?);
    let sounds = Sounds {
        gem: load_sound(&app, GEM_SOUND, "a gem is found in silence"),
        saved: load_sound(&app, SAVED_SOUND, "a save is silent"),
        gate: load_sound(&app, GATE_SOUND, "the gate opens in silence"),
        caught: load_sound(&app, CAUGHT_SOUND, "a catch is silent"),
        win: load_sound(&app, WIN_SOUND, "the win is silent"),
    };
    Ok(app
        .insert_resource(Play {
            sounds,
            opening,
            open,
            saved: false,
            writing: false,
            saving: false,
            catch: Catch::Free,
            message: "",
            message_ticks: 0,
        })
        .on_enter(StateKind::InGame, "start_play", start_play)
        .add_fixed_system_with(
            FixedStage::PostMovement,
            "heed_saves",
            heed_saves,
            Access::new()
                .reads_events::<SaveEvent>()
                .reads_resource::<AssetServer>()
                .writes_resource::<Play>()
                .writes_resource::<Audio>(),
        )
        .add_fixed_system_in_with(
            StateKind::InGame,
            FixedStage::PostMovement,
            "play_field",
            play_field,
            Access::new()
                .reads_events::<SaveEvent>()
                .reads_events::<TriggerEnter>()
                .reads_resource::<AssetServer>()
                .reads::<Player>()
                .reads::<Transform>()
                .reads::<Gem>()
                .reads::<SavePoint>()
                .reads::<Gate>()
                .reads::<Guard>()
                .reads::<PackMember>()
                .writes_resource::<Play>()
                .writes_resource::<Saves>()
                .writes_resource::<Menus>()
                .writes_resource::<StateMachine>()
                .writes_resource::<Audio>()
                .writes::<Collider>()
                .writes::<Animator>(),
        )
        .add_frame_system_in_with(
            StateKind::InGame,
            FrameStage::Ui,
            "draw_hud",
            draw_hud,
            Access::new()
                .reads_resource::<Play>()
                .reads_resource::<Menus>()
                .reads_resource::<VirtualResolution>()
                .reads::<Gem>()
                .writes_resource::<RenderFrame>(),
        ))
}

/// Spawns the person of their prefab at [`PLAYER_START`], with a save id
/// the world gives out, through `commands`: `None`, logged, if the prefab
/// does not make them, which its check at setup ([`add`]) leaves for a
/// value that does not fit its type.
pub(crate) fn spawn_person(world: &World, commands: &mut Commands<'_>) -> Option<Entity> {
    let library = world.resource::<PrefabLibrary>();
    let registry = world.resource::<TypeRegistry>();
    let source = PrefabLibrary::path(PERSON);
    let spawned = nadir::loading_context(world, &source, Scope::Global, |mut cx| {
        library.spawn(PERSON, &[], &registry, commands, &mut cx)
    });
    match spawned {
        Ok(person) => {
            let id = world.resource_mut::<SaveIds>().assign();
            commands.insert(person, Transform::at(PLAYER_START));
            commands.insert(person, id);
            Some(person)
        }
        Err(error) => {
            error!("the person cannot be spawned of their prefab: {error}");
            None
        }
    }
}

/// As the game enters from a loading: the person is free, the slot is
/// this play's if a load of it waits, and the line at the bottom says
/// what to do, or, after a catch, where they were taken back to. Back
/// from the pause, it changes nothing.
fn start_play(world: &World, transition: &Transition) {
    if !matches!(transition.from, Some(GameState::Loading(_))) {
        return;
    }
    let loading = world.resource::<Saves>().loading().is_some();
    let mut play = world.resource_mut::<Play>();
    if play.catch != Catch::Returning {
        if loading {
            play.message_ticks = 0;
        } else {
            play.say(START);
        }
    }
    // A load gives the save that is being written, if one is. The slot's file
    // holds what it did until the game hears how that went.
    play.saving = loading && play.writing;
    if !play.saving {
        play.saved = loading;
    }
    play.catch = Catch::Free;
}

/// Hears how the saves went, in every state: a save's write can end once the
/// game is paused, in its main menu, or in another play. Says so, and keeps
/// whether the slot holds this play's save.
fn heed_saves(world: &World, _tick: &Tick) {
    let mut play = world.resource_mut::<Play>();
    for event in world.resource::<Events<SaveEvent>>().tick_events() {
        match event {
            SaveEvent::Saved { .. } => {
                play.writing = false;
                // One of a play before this one is not this play's.
                if mem::take(&mut play.saving) {
                    play.saved = true;
                    sound(world, play.sounds.saved);
                    play.say(SAVED);
                }
            }
            // The slot's file holds what it did.
            SaveEvent::SaveFailed { .. } => {
                play.writing = false;
                play.saving = false;
                play.say(NOT_SAVED);
            }
            _ => {}
        }
    }
}

/// The level's tick, in `PostMovement`, after the engine's triggers: hears
/// how the loads went, finds the gems the person walked onto, saves at a
/// save point, opens the gate once no gem is left, wins in its gateway,
/// and catches the person or takes them back.
pub(crate) fn play_field(world: &World, tick: &Tick) {
    let mut play = world.resource_mut::<Play>();
    let play = &mut *play;
    play.message_ticks = play.message_ticks.saturating_sub(1);
    let loaded_now = heed_loads(world, play);
    let Some(person) = world.read::<Player>().entities().first().copied() else {
        return;
    };
    let mut found = 0;
    let mut save = false;
    let mut won = false;
    let left = {
        let gems = world.read::<Gem>();
        let points = world.read::<SavePoint>();
        let gates = world.read::<Gate>();
        let mut commands = world.commands();
        for enter in world.resource::<Events<TriggerEnter>>().tick_events() {
            // The enemies are on the people's layer too.
            if enter.other != person {
                continue;
            }
            if gems.contains(enter.trigger) {
                commands.despawn(enter.trigger);
                found += 1;
            } else if points.contains(enter.trigger) {
                // Restored onto the save point it saved at, the person
                // enters it again: that is no new save.
                save = !loaded_now && play.catch == Catch::Free;
            } else if gates.contains(enter.trigger) {
                won = true;
            }
        }
        gems.len().saturating_sub(found)
    };
    if found > 0 {
        sound(world, play.sounds.gem);
    }
    if left == 0 && open_gates(world, play, found > 0) && found > 0 {
        sound(world, play.sounds.gate);
        play.say(FOUND_ALL);
    }
    if save {
        world.resource_mut::<Saves>().save(SLOT);
        play.writing = true;
        play.saving = true;
    }
    if won {
        sound(world, play.sounds.win);
        world.resource_mut::<Menus>().won = true;
        world
            .resource_mut::<StateMachine>()
            .set(GameState::MainMenu);
        return;
    }
    catch(world, play, person, tick);
}

/// Hears the loads' outcomes of this tick, and says how each went. After one
/// that failed, the slot is not this play's, nor is a save that is still being
/// written. If it failed before its level loaded, the game is where it was: one
/// that a catch asked for starts the field afresh instead. Returns whether a
/// load was restored in this tick.
fn heed_loads(world: &World, play: &mut Play) -> bool {
    let mut loaded = false;
    for event in world.resource::<Events<SaveEvent>>().tick_events() {
        match event {
            SaveEvent::Loaded { from_backup, .. } => {
                loaded = true;
                if from_backup.is_some() {
                    play.say(FROM_BACKUP);
                }
            }
            SaveEvent::LoadFailed { .. } => {
                play.saved = false;
                play.saving = false;
                play.say(NOT_LOADED);
                if play.catch == Catch::Returning {
                    world
                        .resource_mut::<StateMachine>()
                        .set(GameState::Loading(LevelId::new(FIELD_LEVEL)));
                }
            }
            // The saves' are `heed_saves`'s, and the engine may add outcomes
            // in a later version.
            _ => {}
        }
    }
    loaded
}

/// Opens each gate still closed: its bars rise, or, when the gems were
/// not `just_found` (a load with none left), it shows open at once; and
/// it stops being a wall, a trigger that detects the people, whose
/// gateway wins. Returns whether one opened.
fn open_gates(world: &World, play: &Play, just_found: bool) -> bool {
    let gates = world.read::<Gate>();
    let mut colliders = world.write::<Collider>();
    let mut animators = world.write::<Animator>();
    let mut opened = false;
    for (gate, _) in gates.iter() {
        let Some(collider) = colliders.get_mut(gate) else {
            continue;
        };
        if collider.0.kind == ColliderKind::Trigger {
            continue;
        }
        collider.0.kind = ColliderKind::Trigger;
        collider.0.layer = LayerMask::NONE;
        collider.0.mask = map::PEOPLE;
        if let Some(animator) = animators.get_mut(gate) {
            animator.play(if just_found { play.opening } else { play.open });
        }
        opened = true;
    }
    opened
}

/// Catches the person when a guard or one of the pack is within
/// [`CATCH`] of them, and takes them back [`CAUGHT_TICKS`] later: to the
/// slot, if it is this play's, or else to the field's start.
fn catch(world: &World, play: &mut Play, person: Entity, tick: &Tick) {
    match play.catch {
        Catch::Free => {
            let transforms = world.read::<Transform>();
            let Some(at) = transforms.get(person).map(|it| center(it.position)) else {
                return;
            };
            let guards = world.read::<Guard>();
            let pack = world.read::<PackMember>();
            let caught = guards
                .entities()
                .iter()
                .chain(pack.entities())
                .filter_map(|&enemy| transforms.get(enemy))
                .any(|enemy| center(enemy.position).distance(at) <= CATCH);
            if caught {
                play.catch = Catch::Caught { at: tick.index };
                sound(world, play.sounds.caught);
                play.say(CAUGHT);
            }
        }
        Catch::Caught { at } if tick.index.saturating_sub(at) >= CAUGHT_TICKS => {
            play.catch = Catch::Returning;
            if play.saved || play.saving {
                world.resource_mut::<Saves>().load(SLOT);
                play.say(BACK_TO_SAVE);
            } else {
                world
                    .resource_mut::<StateMachine>()
                    .set(GameState::Loading(LevelId::new(FIELD_LEVEL)));
                play.say(BACK_TO_START);
            }
        }
        Catch::Caught { .. } | Catch::Returning => {}
    }
}

/// The middle of a person's collider, guard's or pack's: their feet, up
/// half its height ([`crate::enemies`]' half box, 5 × 3).
fn center(feet: Vec2) -> Vec2 {
    feet - Vec2::new(0.0, 3.0)
}

/// Plays `sound`, if it loaded, wherever the listener is.
fn sound(world: &World, sound: Option<Handle<Sound>>) {
    if let Some(sound) = sound {
        let assets = world.resource::<AssetServer>();
        let params = PlayParams {
            volume: 0.8,
            ..PlayParams::default()
        };
        world.resource::<Audio>().play(&assets, sound, params);
    }
}

/// The HUD, in the game: the gems left at the top-left, or that the gate
/// is open, and the message line at the bottom while it shows, in the
/// menus' font, each over its shadow.
pub(crate) fn draw_hud(world: &World, _frame: &Frame) {
    let play = world.resource::<Play>();
    let left = world.read::<Gem>().len();
    let font = world.resource::<Menus>().font();
    let size = world.resource::<VirtualResolution>().0.as_vec2();
    let mut out = world.resource_mut::<RenderFrame>();
    out.ui.set_view(UiView::new(UiScale::Pixel(1)));
    let count = TextDraw::new(font, COUNT_AT);
    if left == 0 {
        shadowed(&mut out.ui, count, format_args!("The gate is open"));
    } else {
        shadowed(&mut out.ui, count, format_args!("Gems left: {left}"));
    }
    if play.message_ticks > 0 {
        let mut line = TextDraw::new(font, Vec2::new(size.x * 0.5, size.y - MESSAGE_MARGIN));
        line.pivot = Vec2::new(0.5, 1.0);
        shadowed(&mut out.ui, line, format_args!("{}", play.message));
    }
}

/// Writes `args` with `draw`, over its shadow.
fn shadowed(ui: &mut UiList, draw: TextDraw, args: fmt::Arguments<'_>) {
    let mut shadow = draw;
    shadow.position += Vec2::ONE;
    shadow.color = SHADOW;
    ui.write(shadow, args);
    ui.write(draw, args);
}

#[cfg(test)]
pub(crate) mod tests;
