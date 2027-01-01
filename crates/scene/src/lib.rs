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

//! Reflection for the Nadir engine: walking a value's fields by name, and
//! turning it into a [`Value`] and back.
//!
//! This is the scene layer of Nadir, and its own replacement for serde and
//! runtime reflection (ADR-0007): declarative macros define a type and its
//! impls together, with no procedural macros. So far it has reflection
//! (roadmap M4.2), the world hash (M4.7), and asset handles in data,
//! prefabs with `extends` and a level's entities (M5.8, ADR-0038), game
//! states (M9.1, ADR-0067), a game's own modes inside them (M18.3,
//! ADR-0143), saves, with entity references (M9.4, ADR-0068), and a game's
//! own data files (M17.6, ADR-0138).
//! `docs/subsystems/scene.md` has the design.
//!
//! The facade crate, `nadir_engine`, re-exports this crate as
//! `nadir::scene`. Every `App` keeps a [`TypeRegistry`] as a world
//! resource, with the engine's reflected components in it (`Transform`,
//! `Velocity`, `Player`, `SaveId`, `Facing`, `Sprite`, `Collider`, `Hull`,
//! `Animator`, `Parent` and `TimeScale`), and a [`PrefabLibrary`];
//! `App::register_component` adds a
//! game's, and `App::world_hash` is [`TypeRegistry::hash_world`] of that
//! registry, with a context for a hash. This crate depends on `nadir-core`,
//! `nadir-codec`, `nadir-ecs` and `nadir-assets`.
//!
//! # The parts
//!
//! - **The traits.** [`Reflect`] walks a value: its
//!   [`type_name`](Reflect::type_name), [`kind`](Reflect::kind)
//!   ([`ReflectKind`]), [`fields`](Reflect::fields) ([`FieldInfo`]: name,
//!   type and doc comment), an enum's [`variants`](Reflect::variants)
//!   (M7.10), [`field`](Reflect::field) and
//!   [`field_mut`](Reflect::field_mut), and turns it into a [`Value`]
//!   ([`Reflect::to_value`]) and back ([`Reflect::apply_value`]).
//!   [`FromValue`] makes a new value from data, and [`ReflectEnum`] has every
//!   variant of an enum.
//! - **The macros.** [`reflect_struct!`] defines a struct with named fields,
//!   or a unit struct; [`reflect_enum!`] an enum of unit variants;
//!   [`reflect_newtype!`] a struct that wraps one value. Each writes the
//!   type and the impls of [`Reflect`] and [`FromValue`], and
//!   [`reflect_enum!`] that of [`ReflectEnum`].
//! - **The built-in impls:** `bool`, `i8` to `i64`, `isize`, `u8` to `u64`,
//!   `usize`, `f32`, `f64`, `String`, `Option<T>`, `Vec<T>`,
//!   `nadir-core`'s `Vec2`, `IVec2`, `Color` and `Rect`, and an asset's
//!   `Handle<T>`, written as its asset's path.
//! - **The context.** [`ReflectContext`] goes with every read and write:
//!   it names the source, keeps the path to the field at hand, and
//!   collects the [`ReflectWarning`]s ([`ReflectContext::warnings`]). It
//!   may hold the asset server, to write handles
//!   ([`ReflectContext::with_assets`]) or to read them, loading each in a
//!   scope ([`ReflectContext::loading`]); resources a type needs, such as
//!   the facade's clips ([`ReflectContext::with_resource`]); and whether
//!   the values are for a hash ([`ReflectContext::hashing`]).
//!   [`ReflectContext::field`], [`ReflectContext::key`],
//!   [`ReflectContext::index`], [`ReflectContext::with_source`],
//!   [`ReflectContext::expected`], [`ReflectContext::unknown_field`] and
//!   [`ReflectContext::warn`] are for impls written by hand. For saves, it
//!   holds which entity has which save id ([`ReflectContext::with_save_ids`],
//!   [`SaveIdMap`]), so that an [`Entity`](nadir_ecs::Entity) is written as
//!   its entity's [`SaveId`].
//! - **Errors.** [`ReflectError`], with a [`ReflectErrorKind`].
//! - **The registry.** [`TypeRegistry`] holds component types by name:
//!   [`TypeRegistry::register_component`], [`TypeRegistry::get`],
//!   [`TypeRegistry::iter`], [`TypeRegistry::register_components`] (with a
//!   world) and [`TypeRegistry::hash_world`]. Each type's
//!   [`Registration`] makes it from data ([`Registration::from_value`]),
//!   gives it to an entity through commands ([`Registration::insert`]),
//!   takes it away ([`Registration::remove`], M7.10), reads or changes an
//!   entity's ([`Registration::inspect`],
//!   [`Registration::inspect_mut`]), and walks every one in a world
//!   ([`Registration::each`]). [`Registration::insert_layers`] makes one
//!   value of several [`Layer`]s, a prefab's base's, its own and an
//!   override, applied in order. Saves keep the components of the types
//!   registered with [`TypeRegistry::register_saved_component`]
//!   ([`Registration::is_saved`]), and the resources registered with
//!   [`TypeRegistry::register_saved_resource`] ([`ResourceRegistration`]).
//! - **Prefabs.** [`PrefabLibrary`] loads prefabs, cooked to
//!   `data/prefabs/<name>.kbj`, with the prefabs they extend
//!   ([`PrefabLibrary::load`], at most [`MAX_EXTENDS`] of them, with no
//!   cycle, each component a type of the registry), and spawns entities of
//!   them through commands
//!   ([`PrefabLibrary::spawn`]): each component's value is its base's,
//!   then its own, then the override's. A spawn that fails leaves no
//!   entity; [`PrefabError`] says why, naming the file. It keeps each
//!   prefab it read, which later loads use; [`PrefabLibrary::remove`] takes
//!   one out, so that the next load reads its file again. One spawn, level
//!   or save makes at most [`PrefabLibrary::work_budget`] bytes of values
//!   through prefabs, [`DEFAULT_WORK_BUDGET`] (64 MiB) unless set: a
//!   prefab's values are made again for each entity of it (ADR-0102).
//! - **Levels.** [`Level`] is the cooked level file as an asset
//!   ([`level`] re-exports its types), and
//!   [`PrefabLibrary::spawn_level`] spawns its entities, each with its
//!   position, after [`PrefabLibrary::load_level`] loads their prefabs.
//!   Its tile layers and grid are the facade's, whose `load_level` loads a
//!   whole level (M5.10).
//! - **Data files.** [`DataFile`] is any other file cooked from a game's
//!   `data/`, such as a table that its schema checked, as an asset;
//!   [`DataFile::read`] makes the game's own reflected structs of it, and
//!   an error names the file, the row and the field (ADR-0138).
//! - **Game states.** [`GameState`] is where the game is: booting,
//!   loading a level ([`LevelId`]), in the main menu, playing or paused.
//!   The [`StateMachine`] resource holds it and the transition queued
//!   ([`StateMachine::set`]); [`StateKind::condition`] is a run condition
//!   for the systems of one kind of state; [`StateSystems`] holds the
//!   systems that run on entering and leaving a kind of state, given the
//!   [`Transition`], and makes the queued transition between ticks
//!   ([`StateSystems::apply`]). The facade calls it after each tick and
//!   after the frame stages, and loads the level of
//!   [`GameState::Loading`] itself.
//! - **Modes.** [`Mode`] is a game's own enum of the ways it plays, such as
//!   a campaign map and a battle: a second state machine, inside
//!   [`GameState::InGame`]. The [`Modes`] resource holds the mode and the
//!   change queued ([`Modes::set`]), and saves keep both;
//!   [`Modes::tick_condition`] and [`Modes::frame_condition`] are run
//!   conditions for the systems of one mode; [`ModeSystems`] holds the systems
//!   that run on entering and leaving a mode, given the [`ModeChange`],
//!   makes the change between ticks ([`ModeSystems::apply`]), and ends the
//!   play that the modes live in ([`ModeSystems::end`]). [`StateKind::in_play`]
//!   says which states have a play.
//! - **Saves.** [`capture`] turns the entities that have a [`SaveId`], with
//!   their saved components and the prefab each was spawned of
//!   ([`SpawnedFrom`], which spawns give), and the saved resources, into a
//!   [`SaveData`]; [`write_file`] writes it atomically, the save before
//!   kept as its backup ([`backup_path`]); [`read_file`] reads it back,
//!   from the backup when the file is damaged ([`LoadedSave`]), migrated
//!   from older versions ([`migrate`], [`MIGRATIONS`]); [`restore`] puts it
//!   into a world, every value made before anything changes, and
//!   [`check_restore`] says beforehand whether it fits. [`SaveIds`]
//!   gives out new ids; [`SaveError`] says why a save failed. The file's
//!   bytes are `nadir-codec`'s `ksav`.
//! - **[`Value`]** is `nadir-codec`'s JSON tree, re-exported. `nadir-codec`
//!   reads JSONC text and KBJ into one.
//!
//! # Example
//!
//! A component, an enum field and a list, read from data, inserted by
//! name, and walked by field:
//!
//! ```
//! use nadir_core::Vec2;
//! use nadir_ecs::{Component, World};
//! use nadir_scene::{Reflect, ReflectContext, ReflectKind, TypeRegistry, Value};
//!
//! nadir_scene::reflect_enum! {
//!     #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
//!     pub enum Mood { #[default] Calm, Angry }
//! }
//!
//! nadir_scene::reflect_struct! {
//!     /// A creature that wanders between points.
//!     #[derive(Clone, Debug, Default, PartialEq)]
//!     pub struct Wanderer {
//!         /// How it feels now.
//!         pub mood: Mood,
//!         /// Where it goes, in order.
//!         pub path: Vec<Vec2>,
//!         pub speed: f32,
//!     }
//! }
//! impl Component for Wanderer {}
//!
//! let mut registry = TypeRegistry::new();
//! registry.register_component::<Wanderer>();
//! let mut world = World::new();
//! registry.register_components(&mut world);
//!
//! let point = |x, y| Value::Array(vec![Value::Int(x), Value::Int(y)]);
//! let data = Value::Object(vec![
//!     ("mood".to_string(), Value::String("Angry".to_string())),
//!     ("path".to_string(), Value::Array(vec![point(0, 0), point(16, 8)])),
//! ]);
//! let mut cx = ReflectContext::new("example");
//! let goblin = world.spawn().id();
//! let registration = registry.get("Wanderer").expect("registered");
//! registration.insert(&mut world.commands(), goblin, &data, &mut cx)?;
//! world.apply_commands();
//!
//! let wanderers = world.read::<Wanderer>();
//! let wanderer = wanderers.get(goblin).expect("inserted");
//! assert_eq!(wanderer.mood, Mood::Angry);
//! assert_eq!(wanderer.path, [Vec2::new(0.0, 0.0), Vec2::new(16.0, 8.0)]);
//! assert_eq!(wanderer.speed, 0.0, "a field the data leaves out keeps its default");
//!
//! // What an inspector sees.
//! let names: Vec<_> = wanderer.fields().iter().map(|field| field.name).collect();
//! assert_eq!(names, ["mood", "path", "speed"]);
//! assert_eq!(wanderer.fields()[0].doc, " How it feels now.\n");
//! assert_eq!(wanderer.field(1).map(|path| path.kind()), Some(ReflectKind::List));
//! # Ok::<(), nadir_scene::ReflectError>(())
//! ```
//!
//! # Encodings
//!
//! How the built-in types are written (ADR-0020):
//!
//! - integers are JSON integers; a `u64` or `usize` too large for an `i64`
//!   is a string of its digits;
//! - floats are numbers, and integers are read as floats too. A
//!   non-finite float is written as `null` in JSON text, so it does not
//!   survive text; KBJ keeps it;
//! - `Vec2` and `IVec2` are `[x, y]`;
//! - `Color` is `"#rrggbb"`, or `"#rrggbbaa"` when it is not opaque;
//! - `Rect` is `{"min": [x, y], "max": [x, y]}`;
//! - `Option<T>` is `null` or the value, so `Some(None)` reads back as
//!   `None`;
//! - `Vec<T>` is an array, which replaces the whole list;
//! - a struct is an object of its fields, and a unit struct is `{}`;
//! - an enum is its variant's name, and a newtype is the value it wraps.
//!
//! # Using it well
//!
//! - **Errors** name the source given to [`ReflectContext::new`], the path
//!   to the field, and what is wrong, as in
//!   ``slime.jsonc: at `max`: expected an integer, found a string``. When
//!   [`Reflect::apply_value`] fails, what it applied before the error stays
//!   applied; [`Registration::insert`] queues nothing.
//! - **Unknown fields** are warnings, never ignored in silence: the first
//!   [`MAX_WARNINGS`] are logged with `nadir_core::log::warn!` and kept in
//!   the context, and the rest are counted
//!   ([`ReflectContext::warnings_left_out`]), so that a file cannot fill
//!   the log.
//! - **Messages** quote at most 64 characters of a text the data gave, such
//!   as a name, then `…`: a name in a file can be a mebibyte long.
//! - **Missing fields** keep their value. [`FromValue`] for a struct starts
//!   from its `Default`, so the macros' structs need one. `Color` has none,
//!   so a struct with a `Color` field needs a `Default` written by hand.
//! - **The macros do not cover** generics, enums whose variants carry data,
//!   or raw identifiers (`r#type`) as field names. Write the impls by hand
//!   for those.
//! - **Names.** Data names a component by its type's name as written, its
//!   [`FromValue::TYPE_NAME`]. Registering two types with one name panics.
//! - **Borrows.** [`Registration::inspect`], [`Registration::inspect_mut`]
//!   and [`Registration::each`] hold the type's components borrowed while
//!   their callback runs, as [`World::read`](nadir_ecs::World::read) and
//!   [`World::write`](nadir_ecs::World::write) do: do not borrow that type
//!   again inside it.
//! - **Determinism.** [`TypeRegistry::hash_world`] is a 64-bit FNV-1a of
//!   every registered type's components, by entity, in storage order. Zeros
//!   of either sign hash as one, and so do all NaNs, whose bits can differ
//!   from one processor to another. Components of types not in the
//!   registry, and resources, are not in it. Its documentation gives the
//!   bytes it hashes.
//! - **Allocation.** [`Reflect::to_value`] builds a [`Value`], which
//!   allocates, and reading one can too. Reflection is for loading,
//!   saving, tools and tests, not for every frame.

mod builtin;
mod data_file;
pub mod level;
mod macros;
mod mode;
pub mod prefab;
mod reflect;
mod registry;
mod save;
mod state;
#[cfg(test)]
mod tests;

// The README's examples are compiled as doc tests too.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

pub use data_file::DataFile;
pub use level::Level;
pub use mode::{MAX_MODES, Mode, ModeChange, ModeSystem, ModeSystemInfo, ModeSystems, Modes};
pub use nadir_codec::json::Value;
pub use nadir_codec::ksav::{SaveData, SavedEntity};
pub use prefab::{
    DEFAULT_WORK_BUDGET, MAX_EXTENDS, Prefab, PrefabAsset, PrefabError, PrefabLibrary,
};
pub use reflect::{
    FieldInfo, FromValue, MAX_WARNINGS, Reflect, ReflectContext, ReflectEnum, ReflectError,
    ReflectErrorKind, ReflectKind, ReflectWarning,
};
pub use registry::{Layer, Registration, ResourceRegistration, TypeRegistry};
pub use save::{
    LoadedSave, MIGRATIONS, Migration, SaveError, SaveId, SaveIdMap, SaveIds, SpawnedFrom,
    backup_path, capture, check_restore, migrate, read_file, restore, temp_path, write_file,
};
pub use state::{
    GameState, LevelId, StateKind, StateMachine, StateSystemInfo, StateSystems, Transition,
    TransitionSystem,
};
