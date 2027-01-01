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

//! Saves in the game (roadmap M9.7, ADR-0078): the [`Saves`] resource,
//! whose slots are save files in the game's data folder, taken from the
//! world and put back into it between ticks, written and read with
//! nadir-scene's [`write_file`] and [`read_file`]; the files' writes, which
//! a thread makes while the game goes on (ADR-0141, `disk.rs`); a load that
//! loads its level first, then restores the save over it; and the
//! [`SaveEvent`]s that say how each went.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use nadir_assets::{AssetPath, AssetServer, Scope};
use nadir_codec::Limits;
use nadir_codec::json::Value;
use nadir_core::log::{info, warn};
use nadir_core::time::Tick;
use nadir_ecs::{Entity, Events, World};
use nadir_scene::{
    GameState, LevelId, PrefabLibrary, ReflectContext, SaveData, SaveError, SaveId, StateKind,
    StateMachine, Transition, TypeRegistry, backup_path, capture, check_restore, read_file,
    restore, write_file,
};

use crate::disk::{Disk, Outcome, Write};
use crate::level::level_path;
use crate::modes::GameModes;
use crate::quote::quoted_value;
use crate::{CurrentLevel, Parent, loading_context, reflect_context};

/// The longest name a save slot may have, in bytes.
const MAX_SLOT_NAME: usize = 64;

/// The most slots whose saves may wait for the disk at a time: each keeps
/// what it saves in memory until its file is written.
const MOST_UNWRITTEN: usize = 16;

/// The game's save slots: a resource of every [`App`](crate::App).
///
/// A slot is a save file, `<slot>.ksav`, in the folder [`Saves::folder`]
/// gives: [`App::run`](crate::App::run) makes it `saves` in the game's
/// data folder (on Linux `~/.local/share/<game>/saves`), unless the game
/// gave one before. A slot's name is 1 to 64 lowercase ASCII letters,
/// digits, `_` and `-`, such as `slot1` or `autosave`, but not a name that
/// Windows keeps for a device (`con`, `prn`, `aux`, `nul`, `com1` to
/// `com9`, `lpt1` to `lpt9`), whose file it would open as the device.
///
/// A system asks for a save or a load, and the engine makes it between
/// ticks, as it makes the game's state transitions
/// ([`StateMachine`]), so that a tick runs to its end on the world it
/// started with:
///
/// - [`Saves::save`] takes the world, as nadir-scene's [`capture`] does, at
///   the end of the tick that asked, or of the frame stages, before the
///   transition they queued: so a system that saves and goes to the main
///   menu in one tick saves the world it played in. Each entity with a
///   [`SaveId`] is saved, with its components of the types registered as
///   saved ([`App::register_saved_component`](crate::App::register_saved_component)),
///   and so is each resource registered as saved, and the name of the level
///   the world holds ([`CurrentLevel`]).
/// - [`Saves::load`] reads the slot there, and goes to
///   [`GameState::Loading`] of the save's level. The level loads as any
///   does, then the game enters [`GameState::InGame`], and its enter
///   systems run, spawning what a new game spawns. Then the save is
///   restored over the world, as nadir-scene's [`restore`] does: every
///   entity with a [`SaveId`] is despawned, and the save's entities spawn
///   anew. A level's entity has the id the cook gave it, so a level's
///   entity that the save lacks, one killed before the save, stays gone;
///   one that it has is made of its prefab, then the level's overrides of
///   it, then its saved components. A save of no level is restored at once,
///   between ticks.
///
/// One that the enter or exit systems of a state or a mode ask for is made
/// once the game is in the new one, before the next tick. So an autosave that
/// the enter system of a battle asks for has the ships that the system spawned,
/// and none of the battle's ticks. But a save that is asked for as the game
/// leaves for a level fails, as the level is loading by then: to save the level
/// that the game leaves, ask in the tick that asks for the next one.
///
/// The outcome of each comes as a [`SaveEvent`].
///
/// A save keeps the mode that the game is in, if it has modes of its own
/// ([`App::add_mode`](crate::App::add_mode)), and the change of mode queued.
/// One asked for in the same tick as a level is of the level that the game
/// leaves, so the mode asked for with that level is not in it.
///
/// A load ends the play that it replaces, with the exit systems of its mode:
/// as the game leaves for the save's level, or, for a save of no level, once
/// the save is sure to fit. Once it is restored, the enter systems of the
/// saved mode run, told that the world is the save's
/// ([`ModeChange::restored`](nadir_scene::ModeChange::restored)), and then
/// the change that was queued is made.
///
/// A load gives the saved entities new [`Entity`]s: a game that holds an
/// entity across one holds its [`SaveId`] instead, or finds it again by a
/// component. [`Saves::loading`] tells the enter systems of
/// [`GameState::InGame`] that a load will replace what they spawn.
///
/// The writes go through a temporary file and keep the save before as a
/// backup, and a damaged file is read from its backup, with
/// [`SaveEvent::Loaded`]'s `from_backup` saying why ([`write_file`],
/// [`read_file`]). A load reads its file on the main thread, in the frame
/// that asks.
///
/// # While a save is written
///
/// A write waits for the disk: usually milliseconds, but seconds while other
/// programs keep the disk busy. So while [`App::run`](crate::App::run) runs,
/// a thread writes the files, and the game goes on:
///
/// - [`SaveEvent::Saved`] comes once the file is on the disk, where a power
///   cut can't undo it. On Windows, one can for a few moments more.
/// - The slot has its new save at once: [`Saves::exists`] says so, and
///   [`Saves::load`] restores it from memory until the file is written.
/// - A save of a slot takes the place of one that the game has not heard of
///   yet, and one event comes for both, the later one's. A save that the
///   engine refuses at once, such as one asked for while a level loads, takes
///   no place, and both are heard of.
/// - The time in a save's header is when its file was written.
/// - When the game ends, the window closes, and `run` returns once each save
///   is written, however long that takes. A game that wants to tell the
///   player of a save that fails as they quit waits for its event before it
///   asks to quit ([`Quit`](crate::Quit)).
/// - If the player starts the game again meanwhile, that run finds the save
///   before until the new one is written, and its own saves are written
///   after it. The two take turns by the lock of `saves.lock`, an empty file
///   in the game's data folder.
/// - A game that ends without returning from `run`, killed or by
///   [`std::process::exit`], loses the saves that are not written, and each
///   of those slots keeps the save it had.
///
/// Without `run`, as in a test ([`App::update`](crate::App::update)) or a
/// recording ([`App::offscreen`](crate::App::offscreen)), a save is written
/// before the frame that asked ends, and its event comes in the next tick, so
/// that every run goes the same.
#[derive(Debug)]
pub struct Saves {
    folder: Option<PathBuf>,
    game_version: String,
    request: Option<Request>,
    waiting: Option<Waiting>,
    outbox: Vec<SaveEvent>,
    disk: Disk,
    /// The saves handed to the disk that the game has not heard of yet, in
    /// the order they were asked for, each of another file.
    unwritten: Vec<Unwritten>,
}

/// A save or load asked for, to be made between ticks.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Request {
    Save(String),
    Load(String),
}

/// A load read, waiting for its level to load.
#[derive(Debug)]
struct Waiting {
    slot: String,
    path: PathBuf,
    level: String,
    save: Found,
}

/// The save a load found in its slot.
#[derive(Debug)]
struct Found {
    data: SaveData,
    /// Why it is the backup's, if it is.
    from_backup: Option<String>,
}

/// A save that the disk was given.
#[derive(Debug)]
struct Unwritten {
    slot: String,
    path: PathBuf,
    /// What it saves, for a load of the slot meanwhile. The write owns it, so
    /// that its memory is freed as soon as the file is written, and not only
    /// once the game hears of it.
    data: Weak<SaveData>,
    write: Write,
}

/// How a save or a load went: an event of every [`App`](crate::App)
/// ([`Events`]), sent at the start of a tick, so that both the tick's
/// readers and the frame's see it.
///
/// A load's comes in the tick after it was restored or failed. A save's
/// comes in the first tick after its file is on the disk, or could not be
/// written: often the next one, but seconds later while other programs keep
/// the disk busy ([`Saves`]). By then the game may be paused, in its main
/// menu, or in another play. So:
///
/// - A system that hears of saves runs in every state, not only in
///   [`GameState::InGame`], and before the one that asks for them. Else it
///   could take the event of an earlier save for that of the save asked for
///   in the same tick.
/// - Which tick it comes in differs from one run to the next. Tell the
///   player, but let nothing that a replay must repeat depend on it.
///
/// A slot's events come in the order in which its saves and loads ended.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SaveEvent {
    /// The slot was written, and its file is on the disk.
    Saved {
        /// The slot.
        slot: String,
    },
    /// The slot was read, its level loaded, and the save restored.
    Loaded {
        /// The slot.
        slot: String,
        /// Why the slot's file could not be read, when its backup was read
        /// instead: tell the player that their last save was lost, and the
        /// one before it loaded.
        from_backup: Option<String>,
    },
    /// The save was not written: the slot keeps the last one that was, if any.
    /// That can be one that this save took the place of, of which no event
    /// comes ([`Saves`]).
    SaveFailed {
        /// The slot.
        slot: String,
        /// Why.
        reason: String,
    },
    /// The slot was not loaded. If its level had loaded, the world is that
    /// level as a new game has it.
    LoadFailed {
        /// The slot.
        slot: String,
        /// Why.
        reason: String,
        /// Whether the slot has no save: neither a file nor a backup. A
        /// "Continue" with nothing to continue, say.
        missing: bool,
    },
}

nadir_scene::reflect_newtype! {
    /// The name of the level the world held when it was saved, empty if
    /// none: a resource of every [`App`](crate::App), registered as saved,
    /// which [`Saves::save`] sets before it saves, so that a load knows
    /// which level to load first.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct SavedLevel(pub String);
}

impl Saves {
    /// Slots in no folder yet, saved as the game's version `game_version`,
    /// which each save file's header keeps.
    pub(crate) fn new(game_version: &str) -> Self {
        Self {
            folder: None,
            game_version: game_version.to_string(),
            request: None,
            waiting: None,
            outbox: Vec::new(),
            disk: Disk::default(),
            unwritten: Vec::new(),
        }
    }

    /// Has the saves written by the thread of `disk`, while the game goes on:
    /// [`App::run`](crate::App::run)'s.
    pub(crate) fn write_on(&mut self, disk: Disk) {
        self.disk = disk;
    }

    /// The folder of the slots: none until [`App::run`](crate::App::run) or
    /// the game sets one, and saves and loads fail until then.
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// Keeps the slots in `folder`, which is made when a save first needs
    /// it: before [`App::run`](crate::App::run), so that it does not set
    /// its own, or in a test or a headless run, which `run` does not reach.
    pub fn set_folder(&mut self, folder: impl Into<PathBuf>) {
        self.folder = Some(folder.into());
    }

    /// Keeps the slots in `folder` unless the game gave a folder already:
    /// [`App::run`](crate::App::run)'s.
    pub(crate) fn default_folder(&mut self, folder: PathBuf) {
        if self.folder.is_none() {
            self.folder = Some(folder);
        }
    }

    /// The file of the slot `slot`: `<folder>/<slot>.ksav`. `None` if there
    /// is no folder or `slot` is not a slot's name. While a save of the slot
    /// is written, the file is still the one before it, if any: a game that
    /// copies or removes the file itself waits for the save's event first.
    pub fn path(&self, slot: &str) -> Option<PathBuf> {
        slot_path(self.folder.as_deref(), slot).ok()
    }

    /// Whether the slot `slot` has a save to load: one that is being
    /// written, its file or its backup. A load of it may still fail, if
    /// neither file reads.
    pub fn exists(&self, slot: &str) -> bool {
        self.path(slot).is_some_and(|path| {
            self.unwritten(&path).is_some() || path.is_file() || backup_path(&path).is_file()
        })
    }

    /// Asks for the world to be saved in the slot `slot` at the end of this
    /// tick, or of the frame stages, or, from an enter or exit system, once
    /// the change that it runs in is made. It takes the place of any save or
    /// load asked for before it there. A [`SaveEvent`] says how it went, once
    /// the file is written.
    ///
    /// It fails while the saves of 16 other slots wait for the disk, as each
    /// is kept in memory until then.
    pub fn save(&mut self, slot: &str) {
        self.request = Some(Request::Save(slot.to_string()));
    }

    /// Asks for the slot `slot` to be loaded at the end of this tick, or of
    /// the frame stages, or, from an enter or exit system, once the change that
    /// it runs in is made. It takes the place of any save or load asked for
    /// before it there. The save's level loads, then the save is restored over
    /// it ([`Saves`]). A [`SaveEvent`] says how it went.
    pub fn load(&mut self, slot: &str) {
        self.request = Some(Request::Load(slot.to_string()));
    }

    /// The slot whose load waits for its level, from the transition to the
    /// level's [`GameState::Loading`] until the save is restored: the enter
    /// systems of [`GameState::InGame`] see it, and may leave out what the
    /// save brings back.
    pub fn loading(&self) -> Option<&str> {
        self.waiting.as_ref().map(|waiting| waiting.slot.as_str())
    }

    /// Whether `state` is the loading of the level that a load waits for.
    pub(crate) fn waits_for(&self, state: &GameState) -> bool {
        let waiting = self.waiting.as_ref();
        waiting.is_some_and(|waiting| is_loading_of(state, &waiting.level))
    }

    /// The save of the file `path` that is still to be written, if any.
    fn unwritten(&self, path: &Path) -> Option<Arc<SaveData>> {
        let save = self.unwritten.iter().find(|save| save.path == path)?;
        save.data.upgrade()
    }

    /// Puts the outcomes of the saves that the disk has made in the outbox.
    fn collect_written(&mut self) {
        let Self {
            outbox, unwritten, ..
        } = self;
        unwritten.retain(|save| {
            let Some(outcome) = save.write.outcome() else {
                return true;
            };
            outbox.push(SaveEvent::written(save.slot.clone(), outcome));
            false
        });
    }

    /// Has the game hear of `event`, after the saves that were written before
    /// it.
    fn tell(&mut self, event: SaveEvent) {
        self.collect_written();
        self.outbox.push(event);
    }

    /// Fails if the saves of as many other files as may wait for the disk do.
    /// One of the file `path` takes no room: the next takes its place.
    fn check_room(&self, path: &Path) -> Result<(), String> {
        let waiting = self
            .unwritten
            .iter()
            .filter(|save| save.path != path && save.write.outcome().is_none())
            .count();
        if waiting >= MOST_UNWRITTEN {
            return Err(format!("the saves of {waiting} slots wait for the disk"));
        }
        Ok(())
    }

    /// Hands the disk the save `data` of the slot `slot`, for the file `path`,
    /// in place of one of that file that is still to be written. Returns the
    /// outcome, or `None` while a thread writes it.
    fn write(&mut self, slot: String, path: PathBuf, data: SaveData) -> Option<SaveEvent> {
        let data = Arc::new(data);
        let kept = Arc::downgrade(&data);
        let write = {
            let (slot, file) = (slot.clone(), path.clone());
            let version = self.game_version.clone();
            self.disk
                .write(&path, move || write_slot(&slot, &file, &data, &version))
        };
        self.unwritten.retain(|save| save.path != path);
        if let Some(outcome) = write.outcome() {
            return Some(SaveEvent::written(slot, outcome));
        }
        self.unwritten.push(Unwritten {
            slot,
            path,
            data: kept,
            write,
        });
        None
    }
}

impl SaveEvent {
    /// What the game hears of a save of the slot `slot` whose write went as
    /// `outcome` says.
    fn written(slot: String, outcome: &Outcome) -> Self {
        match outcome {
            Ok(()) => Self::Saved { slot },
            Err(reason) => Self::SaveFailed {
                slot,
                reason: reason.clone(),
            },
        }
    }
}

/// Writes `data`, the save of the slot `slot`, to the file `path`, whose
/// folder it makes, as the game's version `version`.
fn write_slot(slot: &str, path: &Path, data: &SaveData, version: &str) -> Outcome {
    let folder = path.parent().map_or(Ok(()), |folder| {
        fs::create_dir_all(folder)
            .map_err(|error| format!("{} cannot be made: {error}", folder.display()))
    });
    let outcome =
        folder.and_then(|()| write_file(path, data, version).map_err(|error| error.to_string()));
    match &outcome {
        Ok(()) => {
            flush_folder(path);
            info!("saved the slot `{slot}` in {}", path.display());
        }
        Err(reason) => warn!("the slot `{slot}` was not saved: {reason}"),
    }
    outcome
}

/// Flushes the folder of the save file `path` to the disk. [`write_file`]
/// ends by renaming the new file into place, and a power cut soon after can
/// undo a rename that is not flushed, which brings the save before back.
///
/// On Windows, [`File::open`] opens no folder, so nothing is flushed: the
/// rename reaches the disk when the system writes it, moments later.
fn flush_folder(path: &Path) {
    let Some(Ok(folder)) = path.parent().map(File::open) else {
        return;
    };
    if let Err(error) = folder.sync_all() {
        warn!(
            "a power cut could still undo the save {}: its folder cannot be flushed: {error}",
            path.display()
        );
    }
}

/// Whether `name` is a slot's: 1 to [`MAX_SLOT_NAME`] lowercase ASCII
/// letters, digits, `_` and `-`, so that it is a file's name on every
/// system, the same whatever case the file system ignores; and not a name
/// that Windows keeps for a device, such as `con` or `com1`, whose file,
/// `con.ksav`, Windows would open as the device.
fn is_slot_name(name: &str) -> bool {
    (1..=MAX_SLOT_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        // An asset path refuses a file named for a device, as Windows names
        // them, whatever its extension.
        && AssetPath::new(&format!("{name}.ksav")).is_ok()
}

/// The file of the slot `slot` in `folder`, or why there is none.
fn slot_path(folder: Option<&Path>, slot: &str) -> Result<PathBuf, String> {
    if !is_slot_name(slot) {
        return Err(format!(
            "{slot:?} is not a slot's name: 1 to {MAX_SLOT_NAME} lowercase letters, digits, `_` \
             and `-`, and not a name Windows keeps for a device, such as `con` or `com1`"
        ));
    }
    let folder = folder.ok_or_else(|| {
        "the saves have no folder: `App::run` gives them one, or `Saves::set_folder`".to_string()
    })?;
    Ok(folder.join(format!("{slot}.ksav")))
}

/// The engine's system `nadir::saves`, first in each tick: sends the
/// outcomes of the saves and loads made since the last tick, and of the
/// saves whose files were written since, as [`SaveEvent`]s.
pub(crate) fn send_events(world: &World, _tick: &Tick) {
    let mut saves = world.resource_mut::<Saves>();
    saves.collect_written();
    if saves.outbox.is_empty() {
        return;
    }
    let mut events = world.resource_mut::<Events<SaveEvent>>();
    for event in saves.outbox.drain(..) {
        events.send(event);
    }
}

/// Runs `changes`, those made before a frame's ticks, with the save or load
/// that was asked for since the last frame's stages set aside: that one waits
/// for the first tick, or else for the stages, and only one that the systems
/// of `changes` ask for is made among them. If one of theirs waits in the end,
/// as at the limit of changes, it takes the place of the one set aside.
pub(crate) fn with_request_held(world: &mut World, changes: impl FnOnce(&mut World)) {
    let held = world.resource_mut::<Saves>().request.take();
    changes(world);
    let mut saves = world.resource_mut::<Saves>();
    saves.request = saves.request.take().or(held);
}

/// Makes the save or load asked for, if any, and returns whether there was
/// one: between ticks, before the transition that is queued. `modes` are the
/// game's.
pub(crate) fn make_requested(world: &mut World, modes: &GameModes) -> bool {
    let Some(request) = world.resource_mut::<Saves>().request.take() else {
        return false;
    };
    let outcome = match request {
        Request::Save(slot) => match modes.saving(world, |world| take(world, &slot)) {
            Ok((path, data)) => world.resource_mut::<Saves>().write(slot, path, data),
            Err(reason) => {
                warn!("the slot `{slot}` was not saved: {reason}");
                Some(SaveEvent::SaveFailed { slot, reason })
            }
        },
        Request::Load(slot) => load(world, modes, slot),
    };
    if let Some(outcome) = outcome {
        world.resource_mut::<Saves>().tell(outcome);
    }
    true
}

/// Takes what a save of the slot `slot` keeps of `world`, and returns it
/// with the slot's file.
fn take(world: &World, slot: &str) -> Result<(PathBuf, SaveData), String> {
    if world.resource::<StateMachine>().is(StateKind::Loading) {
        return Err("the game is loading a level".to_string());
    }
    let path = slot_path(world.resource::<Saves>().folder(), slot)?;
    world.resource::<Saves>().check_room(&path)?;
    check_parents(world)?;
    let level = world
        .resource::<CurrentLevel>()
        .name()
        .unwrap_or_default()
        .to_string();
    world.resource_mut::<SavedLevel>().0 = level;
    let source = path.display().to_string();
    let data = {
        let registry = world.resource::<TypeRegistry>();
        reflect_context(world, &source, |mut cx| capture(world, &registry, &mut cx))
            .map_err(|error| error.to_string())?
    };
    Ok((path, data))
}

/// Fails if a saved entity's [`Parent`] is an entity without a
/// [`SaveId`], or one despawned: the save would write it as `null`, and
/// could not be loaded.
fn check_parents(world: &World) -> Result<(), String> {
    let ids = world.read::<SaveId>();
    let parents = world.read::<Parent>();
    for (child, parent) in parents.iter() {
        if let Some(id) = ids.get(child)
            && !ids.contains(parent.entity)
        {
            return Err(format!(
                "the entity of save id {}, which is saved, has a `Parent` whose entity has no \
                 `SaveId`, or is despawned: give the parent one, or the child none",
                id.0
            ));
        }
    }
    Ok(())
}

/// Reads the slot `slot`, then goes to the loading of its level, or, for a
/// save of no level, restores it at once: the outcome then, or `None` if
/// the load waits for its level.
fn load(world: &mut World, modes: &GameModes, slot: String) -> Option<SaveEvent> {
    let failed = |slot: String, reason: String, missing: bool| {
        warn!("the slot `{slot}` was not loaded: {reason}");
        Some(SaveEvent::LoadFailed {
            slot,
            reason,
            missing,
        })
    };
    if world.resource::<StateMachine>().is(StateKind::Loading) {
        return failed(slot, "the game is loading a level".to_string(), false);
    }
    let path = match slot_path(world.resource::<Saves>().folder(), &slot) {
        Ok(path) => path,
        Err(reason) => return failed(slot, reason, false),
    };
    let unwritten = world.resource::<Saves>().unwritten(&path);
    let save = match unwritten {
        Some(data) => {
            info!("the slot `{slot}` is loaded from memory: its file is still being written");
            Found {
                data: SaveData::clone(&data),
                from_backup: None,
            }
        }
        None => match read_file(&path, Limits::default()) {
            Ok(save) => Found {
                data: save.data,
                from_backup: save.from_backup.map(|error| error.to_string()),
            },
            Err(error) => return failed(slot, error.to_string(), error.is_missing()),
        },
    };
    let level = match saved_level(&save.data) {
        Ok(level) => level,
        Err(reason) => return failed(slot, reason, false),
    };
    match level {
        Some(level) => {
            info!("loading the slot `{slot}`: its level `{level}` first");
            world
                .resource_mut::<StateMachine>()
                .set(GameState::Loading(LevelId::new(level.clone())));
            world.resource_mut::<Saves>().waiting = Some(Waiting {
                slot,
                path,
                level,
                save,
            });
            None
        }
        None => Some(restored(world, modes, slot, &path, save)),
    }
}

/// The level the save `data` names ([`SavedLevel`]): `None` for a save of
/// no level, or one written without it.
///
/// A level's name whose file's path is too long to be an asset path names
/// no level, and is refused here, before the loading and its log records
/// quote it. What is not a level's name is quoted short ([`quoted_value`]):
/// a save's value can be hundreds of MiB.
fn saved_level(data: &SaveData) -> Result<Option<String>, String> {
    let name = <SavedLevel as nadir_scene::FromValue>::TYPE_NAME;
    let is_level =
        |level: &str| level_path(level).is_some_and(|path| AssetPath::new(&path).is_ok());
    match data.globals.iter().find(|(global, _)| global == name) {
        None => Ok(None),
        Some((_, Value::String(level))) if level.is_empty() => Ok(None),
        Some((_, Value::String(level))) if is_level(level) => Ok(Some(level.clone())),
        Some((_, value)) => Err(format!(
            "its level, `globals.{name}`, is not a level's name: {}",
            quoted_value(value)
        )),
    }
}

/// Whether `state` is the loading of the level `level`.
fn is_loading_of(state: &GameState, level: &str) -> bool {
    matches!(state, GameState::Loading(id) if id.as_str() == level)
}

/// After a transition: restores the load that waits for its level, if the
/// game entered [`GameState::InGame`] from that level's loading, after its
/// enter systems; or lets go of it, as failed, if the game went elsewhere.
pub(crate) fn transitioned(world: &mut World, transition: &Transition, modes: &GameModes) {
    let Some(level) = world
        .resource::<Saves>()
        .waiting
        .as_ref()
        .map(|waiting| waiting.level.clone())
    else {
        return;
    };
    if is_loading_of(&transition.to, &level) {
        return;
    }
    let Some(waiting) = world.resource_mut::<Saves>().waiting.take() else {
        return;
    };
    let outcome = match (&transition.from, &transition.to) {
        (Some(from), GameState::InGame) if is_loading_of(from, &level) => {
            restored(world, modes, waiting.slot, &waiting.path, waiting.save)
        }
        _ => {
            let reason = format!(
                "the game went to {} before the level `{level}` loaded",
                transition.to
            );
            warn!("the slot `{}` was not loaded: {reason}", waiting.slot);
            SaveEvent::LoadFailed {
                slot: waiting.slot,
                reason,
                missing: false,
            }
        }
    };
    world.resource_mut::<Saves>().tell(outcome);
}

/// Restores `save`, of the slot `slot` whose file is `path`: the outcome.
fn restored(
    world: &mut World,
    modes: &GameModes,
    slot: String,
    path: &Path,
    save: Found,
) -> SaveEvent {
    let Found { data, from_backup } = save;
    match restore_now(world, modes, path, data) {
        Ok(count) => {
            // What was on its way in the game it replaces is over.
            crate::held_sound::end_held(world);
            world.resource_mut::<crate::FastForward>().stop();
            info!("loaded the slot `{slot}`: {count} entities");
            SaveEvent::Loaded { slot, from_backup }
        }
        Err(reason) => {
            warn!("the slot `{slot}` was not loaded: {reason}");
            SaveEvent::LoadFailed {
                slot,
                reason,
                missing: false,
            }
        }
    }
}

/// Puts the save `data`, of the file `path`, into `world`, with the
/// level's overrides of its entities under their saved values; returns how
/// many entities it spawned. If a play of `modes` is on, it ends first, once
/// the save is sure to fit: one that does not changes nothing.
fn restore_now(
    world: &mut World,
    modes: &GameModes,
    path: &Path,
    mut data: SaveData,
) -> Result<usize, String> {
    let source = path.display().to_string();
    let scope = {
        let current = world.resource::<CurrentLevel>();
        for entity in &mut data.entities {
            if let Some(overrides) = current.overrides_of(entity.id) {
                let saved = std::mem::take(&mut entity.components);
                entity.components = overrides.to_vec();
                entity.components.extend(saved);
            }
        }
        // A save's assets go with its level, or stay, with none.
        if current.name().is_some() {
            Scope::Level
        } else {
            Scope::Global
        }
    };
    {
        let mut server = world.resource_mut::<AssetServer>();
        let registry = world.resource::<TypeRegistry>();
        world
            .resource_mut::<PrefabLibrary>()
            .load_save(&mut server, &registry, &data, scope)
            .map_err(|error| error.to_string())?;
    }
    if modes.in_play(world) {
        // In its own world, with nothing of the save in it yet: the exit
        // systems may despawn whatever they find.
        with_library(check_restore, &data, world, &source, scope)?;
        modes.end(world);
    }
    let spawned = with_library(restore, &data, world, &source, scope)?;
    world.apply_commands();
    modes.mark_restored(world, &data);
    let restored: Vec<(u64, Entity)> = data
        .entities
        .iter()
        .map(|entity| entity.id)
        .zip(spawned.iter().copied())
        .collect();
    crate::level::adopt_restored(world, &restored);
    Ok(spawned.len())
}

/// [`restore`], or [`check_restore`].
type Restore<T> = fn(
    &SaveData,
    &World,
    &TypeRegistry,
    &PrefabLibrary,
    &mut ReflectContext<'_>,
) -> Result<T, SaveError>;

/// Calls `restore` for the save `data`, of the file `source`, with the types
/// and the prefabs of `world`, loading the save's assets in `scope`.
fn with_library<T>(
    restore: Restore<T>,
    data: &SaveData,
    world: &World,
    source: &str,
    scope: Scope,
) -> Result<T, String> {
    let library = world.resource::<PrefabLibrary>();
    let registry = world.resource::<TypeRegistry>();
    loading_context(world, source, scope, |mut cx| {
        restore(data, world, &registry, &library, &mut cx)
    })
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests;
