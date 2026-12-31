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

//! Prefabs: named sets of component values, which may extend another
//! prefab, and the [`PrefabLibrary`] that loads them and spawns entities of
//! them (`docs/subsystems/scene.md`, "Prefabs"; ADR-0038).
//!
//! A prefab is a cooked file, `data/prefabs/<name>.kbj`, which
//! [`nadir_codec::prefab`] reads: its name, the prefab it extends, and its
//! components' values by type name. Spawning one applies, for each
//! component, its base's value, then its own, then the overrides given,
//! onto one value, which [`Registration::insert_layers`] inserts. Every
//! component is made before the entity is spawned, so a spawn that fails
//! leaves no entity.
//!
//! A prefab's values are made again for each entity of it, so one spawn,
//! level or save may make at most [`PrefabLibrary::work_budget`] bytes of
//! values through prefabs, [`DEFAULT_WORK_BUDGET`] unless set: each
//! entity's prefabs' components, and its own overrides (ADR-0102).

use std::any::Any;
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

use nadir_assets::{Asset, AssetError, AssetServer, DecodeCtx, FinalizeCtx, Scope};
use nadir_codec::json::Value;
use nadir_codec::ksav::SaveData;
use nadir_codec::level::LevelFile;
pub use nadir_codec::prefab::PrefabFile;
use nadir_core::IVec2;
use nadir_ecs::{Commands, Entity};

use crate::reflect::quote;
use crate::{Layer, ReflectContext, ReflectError, Registration, SpawnedFrom, TypeRegistry};

/// The most prefabs one may extend, through one another: a chain of 16
/// `extends` at most, so that a cycle or a runaway chain is an error, not a
/// hang.
pub const MAX_EXTENDS: usize = 16;

/// The bytes of values one spawn, level or save may make through prefabs
/// unless [`PrefabLibrary::set_work_budget`] changes it: 64 MiB, counted
/// as [`Prefab::work`] says (ADR-0102). A prefab of 1.4 KB, as large as
/// the sandbox's, fits about 48,000 times.
pub const DEFAULT_WORK_BUDGET: usize = 64 * 1024 * 1024;

/// A prefab's cooked file, as an asset: `data/prefabs/<name>.kbj`, read
/// with [`nadir_codec::prefab::parse`]. [`PrefabLibrary::load`] loads it.
#[derive(Clone, Debug, PartialEq)]
pub struct PrefabAsset {
    file: PrefabFile,
}

impl PrefabAsset {
    /// The prefab file.
    pub fn file(&self) -> &PrefabFile {
        &self.file
    }
}

impl Asset for PrefabAsset {
    type Decoded = PrefabFile;
    const EXTENSIONS: &'static [&'static str] = &["kbj"];

    fn decode(bytes: &[u8], ctx: &DecodeCtx<'_>) -> Result<PrefabFile, AssetError> {
        nadir_codec::prefab::parse(bytes, ctx.limits()).map_err(AssetError::Decode)
    }

    fn finalize(file: PrefabFile, _ctx: &mut FinalizeCtx<'_>) -> Result<Self, AssetError> {
        Ok(Self { file })
    }
}

/// A prefab of a [`PrefabLibrary`]: its file, where it came from, and the
/// bytes of its values.
#[derive(Clone, Debug, PartialEq)]
pub struct Prefab {
    source: String,
    file: PrefabFile,
    /// [`Prefab::work`], counted once, when it was added.
    work: usize,
}

impl Prefab {
    /// Its name.
    pub fn name(&self) -> &str {
        &self.file.name
    }

    /// Where it came from, for messages: `data/prefabs/slime.kbj`.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The prefab it extends, if any.
    pub fn extends(&self) -> Option<&str> {
        self.file.extends.as_deref()
    }

    /// Its own components' values, by type name, in its file's order.
    pub fn components(&self) -> &[(String, Value)] {
        &self.file.components
    }

    /// The bytes of its own components' values, as a tree of
    /// [`Value`]s takes them, which each entity of it, or of a prefab
    /// that extends it, counts against [`PrefabLibrary::work_budget`]:
    /// 56 bytes for each component and each member of an object, 32 for
    /// each item of an array, and the bytes of each string and each name,
    /// as nadir-codec counts a tree against
    /// [`Limits::max_decoded_bytes`](nadir_codec::Limits::max_decoded_bytes)
    /// (ADR-0100). It is counted once, when the prefab is added. The
    /// component `{"Health": {"max": 12}}` takes 56 + 6 for `Health`, and
    /// 56 + 3 for `max`: 121 bytes.
    pub fn work(&self) -> usize {
        self.work
    }
}

/// The bytes of `members`' values, as [`Prefab::work`] counts them: each
/// member, its name's bytes, and its value's tree. It follows the tree
/// with a list of its own, not by recursion, so that no depth can
/// overflow the stack.
fn work_of(members: &[(String, Value)]) -> usize {
    /// A member of an object, its name's bytes aside.
    const MEMBER: usize = size_of::<(String, Value)>();
    /// An item of an array.
    const ITEM: usize = size_of::<Value>();
    let mut work = 0_usize;
    let mut left: Vec<&Value> = Vec::new();
    for (name, value) in members {
        work = work.saturating_add(MEMBER).saturating_add(name.len());
        left.push(value);
        while let Some(value) = left.pop() {
            match value {
                Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => {}
                Value::String(text) => work = work.saturating_add(text.len()),
                Value::Array(items) => {
                    work = work.saturating_add(items.len().saturating_mul(ITEM));
                    left.extend(items);
                }
                Value::Object(members) => {
                    for (name, value) in members {
                        work = work.saturating_add(MEMBER).saturating_add(name.len());
                        left.push(value);
                    }
                }
            }
        }
    }
    work
}

/// What one spawn, level or save has made of
/// [`PrefabLibrary::work_budget`] so far.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Work {
    used: usize,
    budget: usize,
}

impl Work {
    /// Counts `bytes` more, or returns `false` and counts nothing if they
    /// would take the total past the budget.
    fn take(&mut self, bytes: usize) -> bool {
        match self.used.checked_add(bytes) {
            Some(used) if used <= self.budget => {
                self.used = used;
                true
            }
            _ => false,
        }
    }
}

/// The prefabs a game has loaded, by name, in order of their names
/// (ADR-0025), and the most their entities may make at once
/// ([`PrefabLibrary::work_budget`]): a world resource, which the facade
/// adds.
#[derive(Clone, Debug, PartialEq)]
pub struct PrefabLibrary {
    prefabs: BTreeMap<String, Prefab>,
    work_budget: usize,
}

impl Default for PrefabLibrary {
    /// No prefabs, and a work budget of [`DEFAULT_WORK_BUDGET`].
    fn default() -> Self {
        Self {
            prefabs: BTreeMap::new(),
            work_budget: DEFAULT_WORK_BUDGET,
        }
    }
}

/// One component a prefab spawns with, and the type that makes it.
pub(crate) type Made<'r> = (&'r Registration, Box<dyn Any>);

impl PrefabLibrary {
    /// No prefabs.
    pub fn new() -> Self {
        Self::default()
    }

    /// The cooked file of the prefab `name`: `data/prefabs/<name>.kbj`.
    pub fn path(name: &str) -> String {
        format!("data/prefabs/{name}.kbj")
    }

    /// The prefab `name`, if it is loaded.
    pub fn get(&self, name: &str) -> Option<&Prefab> {
        self.prefabs.get(name)
    }

    /// Every prefab loaded, in order of their names.
    pub fn iter(&self) -> impl Iterator<Item = &Prefab> {
        self.prefabs.values()
    }

    /// Adds `file`, read from `source`, as its prefab, replacing one of its
    /// name: for prefabs that do not come from the asset server, such as a
    /// test's or a tool's. Its [`Prefab::work`] is counted now.
    pub fn insert(&mut self, source: impl Into<String>, file: PrefabFile) {
        let source = source.into();
        let work = work_of(&file.components);
        self.prefabs
            .insert(file.name.clone(), Prefab { source, file, work });
    }

    /// The most bytes of values one [`PrefabLibrary::spawn`],
    /// [`PrefabLibrary::spawn_level`] or [`restore`](crate::restore) may
    /// make through prefabs: for each entity, the [`Prefab::work`] of its
    /// prefab and of each prefab it extends, and its own overrides' (a
    /// save's entity's components), counted the same way.
    /// [`DEFAULT_WORK_BUDGET`] unless set.
    pub fn work_budget(&self) -> usize {
        self.work_budget
    }

    /// Sets [`PrefabLibrary::work_budget`], in bytes of values: for a game
    /// or a tool whose levels make more through prefabs than
    /// [`DEFAULT_WORK_BUDGET`] (ADR-0102).
    pub fn set_work_budget(&mut self, bytes: usize) {
        self.work_budget = bytes;
    }

    /// None of [`PrefabLibrary::work_budget`] made yet: for one spawn,
    /// level or save.
    pub(crate) fn work(&self) -> Work {
        Work {
            used: 0,
            budget: self.work_budget,
        }
    }

    /// Removes the prefab `name`, and returns it, if it is loaded, so that
    /// the next [`PrefabLibrary::load`] of it reads its file again: as the
    /// facade does under `dev`, for a prefab whose file was unloaded, and
    /// so is no longer watched for hot reload (roadmap M5.17). A prefab that
    /// extends it keeps its own file, and its chain gives
    /// [`PrefabError::MissingBase`] until this one is loaded again.
    pub fn remove(&mut self, name: &str) -> Option<Prefab> {
        self.prefabs.remove(name)
    }

    /// Loads the prefab `name`, and each prefab it extends, from
    /// [`PrefabLibrary::path`], in `scope`, unless they are loaded; each is
    /// read before this returns ([`AssetServer::load_now_in`]). Then checks
    /// the chain's components against `registry`, as
    /// [`PrefabLibrary::check`] does (ADR-0038).
    ///
    /// # Errors
    ///
    /// [`PrefabError::Load`] if a file cannot be loaded, a base's among
    /// them; [`PrefabError::NameMismatch`] if a file's prefab is not named
    /// after it; [`PrefabError::Cycle`] if the chain of bases comes back to
    /// a prefab in it; [`PrefabError::TooLong`] if it is longer than
    /// [`MAX_EXTENDS`]; and [`PrefabError::UnknownComponent`] if a prefab
    /// of the chain has a component `registry` has not got. The prefabs
    /// read before the error stay loaded.
    pub fn load(
        &mut self,
        server: &mut AssetServer,
        registry: &TypeRegistry,
        name: &str,
        scope: Scope,
    ) -> Result<(), PrefabError> {
        let mut chain: Vec<String> = Vec::new();
        let mut current = name.to_string();
        loop {
            check_chain(chain.iter().map(String::as_str), &current)?;
            if !self.prefabs.contains_key(&current) {
                let path = Self::path(&current);
                let loaded = server
                    .load_now_in::<PrefabAsset>(&path, scope, &mut FinalizeCtx::new())
                    .map_err(|error| PrefabError::Load {
                        path: path.clone(),
                        error,
                    })?;
                let file = server
                    .get(loaded)
                    .map(|asset| asset.file.clone())
                    .ok_or_else(|| PrefabError::Load {
                        path: path.clone(),
                        error: AssetError::NotFound,
                    })?;
                if file.name != current {
                    return Err(PrefabError::NameMismatch {
                        path,
                        name: file.name,
                    });
                }
                self.insert(path, file);
            }
            let base = self.prefabs[&current].file.extends.clone();
            chain.push(current);
            match base {
                Some(base) => current = base,
                None => return self.check(name, registry),
            }
        }
    }

    /// Loads, as [`PrefabLibrary::load`] does, every prefab the entities of
    /// `level` spawn.
    ///
    /// # Errors
    ///
    /// As [`PrefabLibrary::load`], for the first prefab that fails.
    pub fn load_level(
        &mut self,
        server: &mut AssetServer,
        registry: &TypeRegistry,
        level: &LevelFile,
        scope: Scope,
    ) -> Result<(), PrefabError> {
        for entity in &level.entities {
            self.load(server, registry, &entity.prefab, scope)?;
        }
        Ok(())
    }

    /// Loads, as [`PrefabLibrary::load`] does, every prefab the entities of
    /// the save `data` were spawned of, for [`restore`](crate::restore).
    ///
    /// # Errors
    ///
    /// As [`PrefabLibrary::load`], for the first prefab that fails.
    pub fn load_save(
        &mut self,
        server: &mut AssetServer,
        registry: &TypeRegistry,
        data: &SaveData,
        scope: Scope,
    ) -> Result<(), PrefabError> {
        for prefab in data
            .entities
            .iter()
            .filter_map(|entity| entity.prefab.as_ref())
        {
            self.load(server, registry, prefab, scope)?;
        }
        Ok(())
    }

    /// The prefab `name` and the prefabs it extends, the furthest base
    /// first and `name` last: the order their values apply in.
    ///
    /// # Errors
    ///
    /// [`PrefabError::NotLoaded`] if `name` is not loaded,
    /// [`PrefabError::MissingBase`] if a base is not,
    /// [`PrefabError::Cycle`] and [`PrefabError::TooLong`] as
    /// [`PrefabLibrary::load`] gives them.
    pub fn chain(&self, name: &str) -> Result<Vec<&Prefab>, PrefabError> {
        // Each prefab is stored under its own name, so the names of the
        // chain so far are its prefabs'. They are compared where they are,
        // and copied only into an error.
        let mut chain: Vec<&Prefab> = Vec::new();
        let mut current = name;
        loop {
            check_chain(chain.iter().copied().map(Prefab::name), current)?;
            let Some(prefab) = self.prefabs.get(current) else {
                return Err(match chain.last() {
                    Some(derived) => PrefabError::MissingBase {
                        prefab: derived.name().to_string(),
                        base: current.to_string(),
                    },
                    None => PrefabError::NotLoaded {
                        name: current.to_string(),
                    },
                });
            };
            chain.push(prefab);
            match prefab.extends() {
                Some(base) => current = base,
                None => break,
            }
        }
        chain.reverse();
        Ok(chain)
    }

    /// Checks that every component of the prefab `name`, and of its bases,
    /// is a type of `registry`.
    ///
    /// # Errors
    ///
    /// As [`PrefabLibrary::chain`], and [`PrefabError::UnknownComponent`]
    /// for the first component `registry` has not got.
    pub fn check(&self, name: &str, registry: &TypeRegistry) -> Result<(), PrefabError> {
        for prefab in self.chain(name)? {
            for (component, _) in prefab.components() {
                if registry.get(component).is_none() {
                    return Err(PrefabError::UnknownComponent {
                        source: prefab.source.clone(),
                        prefab: prefab.name().to_string(),
                        component: component.clone(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Spawns an entity of the prefab `name` through `commands`, with
    /// `overrides` applied over its values, and returns it.
    ///
    /// Each component's value is the furthest base's, with each derived
    /// prefab's applied onto it, then the override's: a field none of them
    /// names keeps the type's default, and a component only one of them has
    /// is made from that one alone. The overrides are read under `cx`'s
    /// source, a level's file say, and `cx` gives what the values need: the
    /// asset server and the scope to load handles in, and the facade's
    /// resources ([`ReflectContext::loading`],
    /// [`ReflectContext::with_resource`]). The entity is alive at once, and
    /// its components are added when the commands are applied, with a
    /// [`SpawnedFrom`] naming the prefab, which saves write (M9.4).
    ///
    /// # Errors
    ///
    /// As [`PrefabLibrary::chain`]; [`PrefabError::UnknownComponent`] for
    /// a component `registry` has not got, naming the file that gave it and
    /// its prefab; and [`PrefabError::Reflect`] for a value that does not
    /// fit its type: a prefab's at `components.<Type>.<field>` of its file,
    /// an override's at `overrides.<Type>.<field>`, under `cx`'s source and
    /// path; and [`PrefabError::OverBudget`] if its prefabs' values and its
    /// overrides take more than [`PrefabLibrary::work_budget`], before any
    /// value is made. No entity is spawned then.
    pub fn spawn(
        &self,
        name: &str,
        overrides: &[(String, Value)],
        registry: &TypeRegistry,
        commands: &mut Commands<'_>,
        cx: &mut ReflectContext<'_>,
    ) -> Result<Entity, PrefabError> {
        let mut work = self.work();
        let made = self.make(name, overrides, "overrides", registry, &mut work, cx)?;
        Ok(insert(name, made, commands))
    }

    /// Spawns, as [`PrefabLibrary::spawn`] does, each entity of `level`,
    /// with its overrides, and returns each with its position in the level
    /// in pixels, for its transform. Every entity is made before any is
    /// spawned, so a level that fails spawns none.
    ///
    /// Load the level's prefabs first ([`PrefabLibrary::load_level`]), and
    /// give `cx` the level's file as its source and [`Scope::Level`] to load
    /// its handles in.
    ///
    /// # Errors
    ///
    /// As [`PrefabLibrary::spawn`], for the first entity that fails, whose
    /// overrides' errors are at `entities[<index>].overrides.<Type>` of the
    /// level's file. The level's entities share one
    /// [`PrefabLibrary::work_budget`]: [`PrefabError::OverBudget`] names
    /// the first entity that would take them past it, at
    /// `entities[<index>]`, which is not made.
    pub fn spawn_level(
        &self,
        level: &LevelFile,
        registry: &TypeRegistry,
        commands: &mut Commands<'_>,
        cx: &mut ReflectContext<'_>,
    ) -> Result<Vec<(Entity, IVec2)>, PrefabError> {
        let mut made = Vec::with_capacity(level.entities.len());
        let mut work = self.work();
        cx.field("entities", |cx| {
            for (index, entity) in level.entities.iter().enumerate() {
                let components = cx.index(index, |cx| {
                    let overrides = &entity.overrides;
                    self.make(
                        &entity.prefab,
                        overrides,
                        "overrides",
                        registry,
                        &mut work,
                        cx,
                    )
                })?;
                let [x, y] = entity.position;
                made.push((&entity.prefab, components, IVec2::new(x, y)));
            }
            Ok::<(), PrefabError>(())
        })?;
        Ok(made
            .into_iter()
            .map(|(prefab, components, position)| (insert(prefab, components, commands), position))
            .collect())
    }

    /// The components of an entity of the prefab `name` with `overrides`,
    /// made, as [`PrefabLibrary::spawn`] says; the overrides' places named
    /// as members `member` of `cx`'s path: `overrides` of a level's entity,
    /// `components` of a save's. Its prefabs' and its overrides' bytes of
    /// values are counted in `work` first, and none is made if they would
    /// take it past its budget.
    pub(crate) fn make<'r>(
        &self,
        name: &str,
        overrides: &[(String, Value)],
        member: &str,
        registry: &'r TypeRegistry,
        work: &mut Work,
        cx: &mut ReflectContext<'_>,
    ) -> Result<Vec<Made<'r>>, PrefabError> {
        let chain = self.chain(name)?;
        let needed = chain.iter().fold(work_of(overrides), |sum, prefab| {
            sum.saturating_add(prefab.work)
        });
        if !work.take(needed) {
            return Err(PrefabError::OverBudget {
                source: cx.source().to_string(),
                at: cx.at(),
                prefab: name.to_string(),
                budget: work.budget,
            });
        }
        let override_source = cx.source().to_string();
        let outer = cx.at();
        // Each component, in the order the chain first names it, then the
        // overrides, with its type and its layers in the order they apply.
        // Each name is looked up as it comes, so the list holds registered
        // types only.
        let mut components: Components<'_, 'r> = Vec::new();
        for prefab in &chain {
            for (component, value) in prefab.components() {
                let Some(registration) = registry.get(component) else {
                    return Err(PrefabError::UnknownComponent {
                        source: prefab.source.clone(),
                        prefab: prefab.name().to_string(),
                        component: component.clone(),
                    });
                };
                let layer = Layer {
                    source: prefab.source(),
                    at: format!("components.{component}"),
                    value,
                };
                add_layer(&mut components, registration, layer);
            }
        }
        for (component, value) in overrides {
            let Some(registration) = registry.get(component) else {
                return Err(PrefabError::UnknownComponent {
                    source: override_source.clone(),
                    prefab: name.to_string(),
                    component: component.clone(),
                });
            };
            let at = if outer.is_empty() {
                format!("{member}.{component}")
            } else {
                format!("{outer}.{member}.{component}")
            };
            let source = override_source.as_str();
            add_layer(&mut components, registration, Layer { source, at, value });
        }
        let mut made = Vec::with_capacity(components.len());
        for (registration, layers) in &components {
            made.push((*registration, registration.make_layers(layers, cx)?));
        }
        Ok(made)
    }
}

/// A spawn's components: each type, with its layers.
type Components<'v, 'r> = Vec<(&'r Registration, Vec<Layer<'v>>)>;

/// Adds `layer` to the layers of `registration`'s type in `components`, or
/// the type, with it, after the others.
fn add_layer<'v, 'r>(
    components: &mut Components<'v, 'r>,
    registration: &'r Registration,
    layer: Layer<'v>,
) {
    let known = components
        .iter_mut()
        .find(|(known, _)| std::ptr::eq(*known, registration));
    match known {
        Some((_, layers)) => layers.push(layer),
        None => components.push((registration, vec![layer])),
    }
}

/// Spawns an entity of the prefab `prefab` with the components `made`,
/// and its [`SpawnedFrom`], through `commands`.
fn insert(prefab: &str, made: Vec<Made<'_>>, commands: &mut Commands<'_>) -> Entity {
    let entity = commands.spawn().id();
    for (registration, value) in made {
        registration.insert_made(commands, entity, value);
    }
    commands.insert(entity, SpawnedFrom(prefab.to_string()));
    entity
}

/// Fails if `next`, after the prefabs named `chain`, from the first, would
/// make a cycle, or a chain of more than [`MAX_EXTENDS`] bases. It copies
/// the names only into the error: `make` follows a chain for each entity
/// it spawns.
fn check_chain<'n>(
    chain: impl ExactSizeIterator<Item = &'n str> + Clone,
    next: &str,
) -> Result<(), PrefabError> {
    let names = || {
        let mut names: Vec<String> = chain.clone().map(str::to_string).collect();
        names.push(next.to_string());
        names
    };
    if chain.clone().any(|known| known == next) {
        return Err(PrefabError::Cycle { chain: names() });
    }
    if chain.len() > MAX_EXTENDS {
        return Err(PrefabError::TooLong { chain: names() });
    }
    Ok(())
}

/// Why a prefab could not be loaded or spawned.
///
/// Its message quotes at most 64 characters of each name, and each path
/// made of one, that a file or a level gave, then `…`. Its fields keep the
/// whole text.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PrefabError {
    /// A prefab's file could not be loaded.
    Load {
        /// The file: `data/prefabs/slime.kbj`.
        path: String,
        /// Why.
        error: AssetError,
    },
    /// A prefab's file names it otherwise than its file is named.
    NameMismatch {
        /// The file.
        path: String,
        /// The name it gives.
        name: String,
    },
    /// The prefab is not loaded.
    NotLoaded {
        /// The prefab.
        name: String,
    },
    /// A prefab extends one that is not loaded.
    MissingBase {
        /// The prefab.
        prefab: String,
        /// The prefab it extends.
        base: String,
    },
    /// A prefab's chain of bases comes back to a prefab in it.
    Cycle {
        /// The chain, from the prefab asked for, ending in the one it came
        /// back to.
        chain: Vec<String>,
    },
    /// A prefab's chain of bases is longer than [`MAX_EXTENDS`].
    TooLong {
        /// The chain, from the prefab asked for, as far as it was followed.
        chain: Vec<String>,
    },
    /// A prefab, or a level's override, names a component the registry has
    /// not got: it is not reflected, or not registered.
    UnknownComponent {
        /// The file that names it.
        source: String,
        /// The prefab.
        prefab: String,
        /// The component's name.
        component: String,
    },
    /// A value does not fit its component's type.
    Reflect(ReflectError),
    /// An entity would take the values one spawn, level or save makes
    /// through prefabs past [`PrefabLibrary::work_budget`]: its prefabs'
    /// [`Prefab::work`] and its overrides', added to those of the entities
    /// before it. It is not made, and none is spawned.
    OverBudget {
        /// The file the entities are read under: the level's, or the
        /// save's.
        source: String,
        /// Where the entity is in it: `entities[3]`, or empty for one
        /// [`PrefabLibrary::spawn`].
        at: String,
        /// The entity's prefab.
        prefab: String,
        /// The budget, in bytes of values.
        budget: usize,
    },
}

impl fmt::Display for PrefabError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load { path, error } => write!(f, "{}: {error}", quote(path)),
            Self::NameMismatch { path, name } => write!(
                f,
                "{}: the prefab is named `{}`, not as its file is",
                quote(path),
                quote(name)
            ),
            Self::NotLoaded { name } => write!(f, "the prefab `{}` is not loaded", quote(name)),
            Self::MissingBase { prefab, base } => write!(
                f,
                "the prefab `{}` extends `{}`, which is not loaded",
                quote(prefab),
                quote(base)
            ),
            Self::Cycle { chain } => write!(
                f,
                "{}: a prefab cannot extend itself, through others or not",
                quoted_chain(chain)
            ),
            Self::TooLong { chain } => write!(
                f,
                "{}: a prefab extends at most {MAX_EXTENDS} others, one through another",
                quoted_chain(chain)
            ),
            Self::UnknownComponent {
                source,
                prefab,
                component,
            } => write!(
                f,
                "{source}: the prefab `{}` has the component `{}`, which is not a reflected type the game registered",
                quote(prefab),
                quote(component)
            ),
            Self::Reflect(error) => write!(f, "{error}"),
            Self::OverBudget {
                source,
                at,
                prefab,
                budget,
            } => {
                write!(f, "{source}: ")?;
                if !at.is_empty() {
                    write!(f, "at `{at}`: ")?;
                }
                write!(
                    f,
                    "an entity of the prefab `{}` takes the values made through prefabs past the budget of {budget} bytes",
                    quote(prefab)
                )
            }
        }
    }
}

/// The names of a chain of prefabs, each quoted, from the first: `a -> b`.
fn quoted_chain(chain: &[String]) -> String {
    let names: Vec<_> = chain.iter().map(|name| quote(name)).collect();
    names.join(" -> ")
}

impl Error for PrefabError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Load { error, .. } => Some(error),
            Self::Reflect(error) => Some(error),
            _ => None,
        }
    }
}

impl From<ReflectError> for PrefabError {
    fn from(error: ReflectError) -> Self {
        Self::Reflect(error)
    }
}
