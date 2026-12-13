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

//! Broken references: the engine's own fields that name another cooked
//! asset, checked against a project's cooked files (ADR-0109).
//!
//! - A prefab's `Sprite`: its `atlas`, an atlas file that is cooked, and
//!   its `sprite`, a sprite of that atlas.
//! - A prefab's `Animator`: its `clip`, `<sprite>/<clip>` as the engine's
//!   `Clips` name it, a clip of a sprite of a cooked atlas.
//! - A level's entity: the prefab it names, `data/prefabs/<name>.kbj`.
//!
//! The prefabs are the files of `data/prefabs/`, the atlases those of
//! `atlas/` but fonts, and the levels those of `levels/`, each read as
//! the game reads it, within nadir-codec's default limits. A file that
//! cannot be read is a problem too. A field of the wrong type is not
//! checked here: the game's loading says what is wrong with it. A level's
//! overrides, and a game's own components, are not checked.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use nadir::assets::AssetPath;
use nadir_codec::atlas::{self, AtlasFile};
use nadir_codec::json::Value;
use nadir_codec::prefab::{self, PrefabFile};
use nadir_codec::{Limits, level};

/// The folder of the prefabs, the atlases and the levels, in the cooked
/// files, and their files' extensions.
const PREFABS: &str = "data/prefabs";
const PREFAB: &str = ".kbj";
const ATLASES: &str = "atlas";
const ATLAS: &str = ".kbj";
const FONT: &str = ".font.kbj";
const LEVELS: &str = "levels";
const LEVEL: &str = ".klvl";

/// A broken reference, or a cooked file that cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Problem {
    /// The cooked file it is in, below the cooked folder.
    pub(crate) file: String,
    /// What is wrong.
    pub(crate) message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.message)
    }
}

/// The broken references in the cooked files below `cooked`, prefabs
/// first, then levels, each in byte order of its file's name.
pub(crate) fn check(cooked: &Path) -> Vec<Problem> {
    let mut checks = Checks {
        cooked,
        limits: Limits::default(),
        atlases: BTreeMap::new(),
        problems: Vec::new(),
    };
    let prefabs = checks.read_all(PREFABS, PREFAB, None, prefab::parse);
    let atlases = checks.read_all(ATLASES, ATLAS, Some(FONT), atlas::parse);
    let clips: BTreeSet<String> = atlases
        .iter()
        .flat_map(|(_, atlas)| atlas.as_ref().ok().into_iter())
        .flat_map(|atlas| &atlas.sprites)
        .flat_map(|sprite| {
            sprite
                .clips
                .iter()
                .map(move |clip| format!("{}/{}", sprite.name, clip.name))
        })
        .collect();
    for (name, atlas) in atlases {
        checks
            .atlases
            .insert(format!("{ATLASES}/{name}"), Some(atlas));
    }
    let mut cooked_prefabs = BTreeSet::new();
    for (name, prefab) in &prefabs {
        if let Some(stem) = name.strip_suffix(PREFAB) {
            cooked_prefabs.insert(stem.to_string());
        }
        if let Ok(prefab) = prefab {
            checks.prefab(&format!("{PREFABS}/{name}"), prefab, &clips);
        }
    }
    let levels = checks.read_all(LEVELS, LEVEL, None, level::parse);
    for (name, level) in &levels {
        let Ok(level) = level else {
            continue;
        };
        for entity in &level.entities {
            if !cooked_prefabs.contains(&entity.prefab) {
                checks.problems.push(Problem {
                    file: format!("{LEVELS}/{name}"),
                    message: format!(
                        "the entity {} at ({}, {}) names the prefab `{}`, which is not cooked",
                        entity.id, entity.position[0], entity.position[1], entity.prefab
                    ),
                });
            }
        }
    }
    checks.problems
}

/// What a check has read, and found.
struct Checks<'a> {
    cooked: &'a Path,
    limits: Limits,
    /// The atlas files read, by their paths below the cooked folder: what
    /// the folder holds, and each other one a `Sprite` named, `None` for
    /// one that is not cooked.
    atlases: BTreeMap<String, Option<Result<AtlasFile, String>>>,
    problems: Vec<Problem>,
}

impl Checks<'_> {
    /// Each file of `folder` below the cooked folder whose name ends in
    /// `extension` but not in `but`, by name in byte order, read by
    /// `parse`. A file that cannot be read is a problem, and so is the
    /// folder, unless it is not there.
    fn read_all<T>(
        &mut self,
        folder: &str,
        extension: &str,
        but: Option<&str>,
        parse: impl Fn(&[u8], Limits) -> Result<T, nadir_codec::CodecError>,
    ) -> Vec<(String, Result<T, String>)> {
        let names = match names(&self.cooked.join(folder), extension, but) {
            Ok(names) => names,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => {
                self.problems.push(Problem {
                    file: folder.to_string(),
                    message: format!("the folder cannot be read: {error}"),
                });
                return Vec::new();
            }
        };
        let mut read = Vec::with_capacity(names.len());
        for name in names {
            let file = format!("{folder}/{name}");
            let result = self.read(&file, &parse);
            if let Err(why) = &result {
                self.problems.push(Problem {
                    file,
                    message: format!("it cannot be read: {why}"),
                });
            }
            read.push((name, result));
        }
        read
    }

    /// The file `file` below the cooked folder, read by `parse`; or why it
    /// cannot be.
    fn read<T>(
        &self,
        file: &str,
        parse: impl Fn(&[u8], Limits) -> Result<T, nadir_codec::CodecError>,
    ) -> Result<T, String> {
        let bytes = read_bounded(&self.cooked.join(file), self.limits.max_decoded_bytes)
            .map_err(|error| error.to_string())?;
        parse(&bytes, self.limits).map_err(|error| error.to_string())
    }

    /// Checks the `Sprite` and `Animator` of `prefab`, read from `file`.
    fn prefab(&mut self, file: &str, prefab: &PrefabFile, clips: &BTreeSet<String>) {
        for (component, value) in &prefab.components {
            match component.as_str() {
                "Sprite" => self.sprite(file, value),
                "Animator" => {
                    if let Some(clip) = value.get("clip").and_then(Value::as_str)
                        && !clips.contains(clip)
                    {
                        self.problems.push(Problem {
                            file: file.to_string(),
                            message: format!(
                                "its Animator's clip `{clip}` is a clip of no cooked atlas"
                            ),
                        });
                    }
                }
                _ => {}
            }
        }
    }

    /// Checks a prefab's `Sprite`, `value`, read from `file`: its atlas,
    /// and its sprite in it.
    fn sprite(&mut self, file: &str, value: &Value) {
        let Some(named) = value.get("atlas").and_then(Value::as_str) else {
            return;
        };
        let problem = |message: String| Problem {
            file: file.to_string(),
            message,
        };
        // The game loads it by its asset path, lowercased.
        let path = match AssetPath::new(named) {
            Ok(path) => path,
            Err(error) => {
                let message = format!("its Sprite's atlas `{named}` is not an asset path: {error}");
                self.problems.push(problem(message));
                return;
            }
        };
        let key = path.as_str().to_string();
        if !self.atlases.contains_key(&key) {
            let read = self
                .cooked
                .join(&key)
                .is_file()
                .then(|| self.read(&key, atlas::parse));
            self.atlases.insert(key.clone(), read);
        }
        let message = match self.atlases.get(&key).and_then(Option::as_ref) {
            Some(Ok(atlas)) => match value.get("sprite").and_then(Value::as_str) {
                Some(sprite) if !atlas.sprites.iter().any(|each| each.name == sprite) => {
                    format!("its Sprite's sprite `{sprite}` is not in `{key}`")
                }
                _ => return,
            },
            Some(Err(why)) => format!("its Sprite's atlas `{key}` cannot be read: {why}"),
            None => format!("its Sprite's atlas `{key}` is not cooked"),
        };
        self.problems.push(problem(message));
    }
}

/// The names of the files of `folder` that end in `extension` but not in
/// `but`, in byte order.
fn names(folder: &Path, extension: &str, but: Option<&str>) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        // The cook writes names of asset paths, which are UTF-8.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.ends_with(extension) && but.is_none_or(|but| !name.ends_with(but)) {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// The bytes of the file at `path`, if it has at most `most`.
pub(crate) fn read_bounded(path: &Path, most: usize) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let mut bytes = Vec::new();
    let most = u64::try_from(most).unwrap_or(u64::MAX);
    file.take(most.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(io::Error::other(format!("it is longer than {most} bytes")));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests;
