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

//! The files the studio's asset server reads: its own, and the open
//! project's cooked files below the hidden folder [`PROJECT`] (ADR-0110).
//!
//! The two sets share paths, as both have an `atlas/fonts.kbj`, so the
//! project's are read by a path that no cooked file can have: the cook
//! leaves out every name that starts with `.`. `.project/atlas/sprites.kbj`
//! is the project's `target/cooked/atlas/sprites.kbj`, and
//! `atlas/fonts.kbj` is the studio's own.
//!
//! The paths inside a project's files, such as an atlas's pages, do not
//! start with [`PROJECT`]: whoever follows them adds it ([`in_project`]).

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::SystemTime;

use nadir::assets::{AssetError, AssetPath, LooseSource, PackSource, Source};

/// The folder the project's cooked files are read below.
pub(crate) const PROJECT: &str = ".project/";

/// The path that reads the project's cooked file `path`.
pub(crate) fn in_project(path: &str) -> String {
    format!("{PROJECT}{path}")
}

/// The folder of the open project's cooked files, which the studio sets
/// and its source reads, from the asset server's workers.
#[derive(Clone, Debug, Default)]
pub(crate) struct CookedFolder(Arc<RwLock<Option<PathBuf>>>);

impl CookedFolder {
    /// Reads the project's files from `folder` from now on, or none.
    pub(crate) fn set(&self, folder: Option<PathBuf>) {
        // A writer that panicked left a whole value: the lock is only ever
        // held to replace or clone it.
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = folder;
    }

    /// The folder, if a project is open.
    pub(crate) fn get(&self) -> Option<PathBuf> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The source of the studio's asset server.
pub(crate) struct StudioFiles {
    own: Box<dyn Source>,
    project: CookedFolder,
}

impl StudioFiles {
    /// The studio's own files in `assets`, from its pack, `game.kpak`, when
    /// it has one, as the facade reads a game's files outside `dev`, or else
    /// loose; and the project's in the folder `project` names.
    ///
    /// # Errors
    ///
    /// What opening the pack gave, if it is there but does not open.
    pub(crate) fn open(assets: &Path, project: CookedFolder) -> Result<Self, AssetError> {
        let own: Box<dyn Source> = match PackSource::open(assets.join(PackSource::FILE_NAME)) {
            Ok(pack) => Box::new(pack),
            Err(AssetError::NotFound) => Box::new(LooseSource::new(assets)),
            Err(error) => return Err(error),
        };
        Ok(Self { own, project })
    }

    /// The source for `path`, and the path in it.
    fn route(&self, path: &AssetPath) -> Result<(Routed, AssetPath), AssetError> {
        match path.as_str().strip_prefix(PROJECT) {
            None => Ok((Routed::Own, path.clone())),
            Some(rest) => {
                let folder = self.project.get().ok_or(AssetError::NotFound)?;
                Ok((
                    Routed::Project(LooseSource::new(folder)),
                    AssetPath::new(rest)?,
                ))
            }
        }
    }
}

/// Where a path is read.
enum Routed {
    Own,
    Project(LooseSource),
}

impl Source for StudioFiles {
    fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError> {
        match self.route(path)? {
            (Routed::Own, path) => self.own.read(&path),
            (Routed::Project(source), path) => source.read(&path),
        }
    }

    fn modified(&self, path: &AssetPath) -> Option<SystemTime> {
        match self.route(path).ok()? {
            (Routed::Own, path) => self.own.modified(&path),
            (Routed::Project(source), path) => source.modified(&path),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("nadir-studio-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("a folder");
        folder
    }

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().expect("a parent")).expect("its folder");
        fs::write(path, bytes).expect("written");
    }

    fn path(text: &str) -> AssetPath {
        AssetPath::new(text).expect("an asset path")
    }

    #[test]
    fn the_project_s_files_are_below_the_hidden_folder_and_the_studio_s_elsewhere() {
        let root = folder("routes");
        let (own, cooked) = (root.join("own"), root.join("cooked"));
        write(&own.join("atlas/fonts.kbj"), b"the studio's");
        write(&cooked.join("atlas/fonts.kbj"), b"the project's");
        let project = CookedFolder::default();
        let files = StudioFiles::open(&own, project.clone()).expect("loose files");
        assert_eq!(
            files.read(&path("atlas/fonts.kbj")),
            Ok(b"the studio's".to_vec())
        );
        // With no project open, the hidden folder holds nothing.
        assert_eq!(
            files.read(&path(".project/atlas/fonts.kbj")),
            Err(AssetError::NotFound)
        );
        assert_eq!(files.modified(&path(".project/atlas/fonts.kbj")), None);
        project.set(Some(cooked.clone()));
        assert_eq!(
            files.read(&path(".project/atlas/fonts.kbj")),
            Ok(b"the project's".to_vec())
        );
        assert_eq!(
            files.modified(&path(".project/atlas/fonts.kbj")),
            fs::metadata(cooked.join("atlas/fonts.kbj"))
                .and_then(|metadata| metadata.modified())
                .ok()
        );
        assert!(files.modified(&path("atlas/fonts.kbj")).is_some());
        // A file the studio lacks is not looked for in the project, nor the
        // other way round.
        write(&cooked.join("atlas/sprites.kbj"), b"sprites");
        assert_eq!(
            files.read(&path("atlas/sprites.kbj")),
            Err(AssetError::NotFound)
        );
        assert_eq!(
            files.read(&path(".project/.project/atlas/sprites.kbj")),
            Err(AssetError::NotFound)
        );
        // `.project` alone is a file of the studio's, not the folder.
        assert_eq!(files.read(&path(".project")), Err(AssetError::NotFound));
        // Another project, from now on.
        let other = root.join("other");
        write(&other.join("atlas/fonts.kbj"), b"another project's");
        project.set(Some(other));
        assert_eq!(
            files.read(&path(".project/atlas/fonts.kbj")),
            Ok(b"another project's".to_vec())
        );
        project.set(None);
        assert_eq!(
            files.read(&path(".project/atlas/fonts.kbj")),
            Err(AssetError::NotFound)
        );
        assert_eq!(
            in_project("atlas/sprites_0.qoi"),
            ".project/atlas/sprites_0.qoi"
        );
        fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn the_studio_s_own_files_come_from_its_pack_when_it_has_one() {
        // The studio's pack, which `cargo xtask cook` makes, alone in a
        // folder: a file read there can only come from it.
        let cooked = Path::new(crate::COOKED);
        let root = folder("pack");
        fs::copy(
            cooked.join(PackSource::FILE_NAME),
            root.join(PackSource::FILE_NAME),
        )
        .expect("the studio's pack: run `cargo xtask cook`");
        let files = StudioFiles::open(&root, CookedFolder::default()).expect("the pack");
        let loose = fs::read(cooked.join(crate::theme::ATLAS)).expect("the loose atlas");
        assert_eq!(files.read(&path(crate::theme::ATLAS)), Ok(loose));
        // A pack that does not open stops the studio, rather than reading
        // loose files that may not be its cook's.
        write(&root.join(PackSource::FILE_NAME), b"not a pack");
        assert!(matches!(
            StudioFiles::open(&root, CookedFolder::default()),
            Err(AssetError::Decode(_))
        ));
        fs::remove_dir_all(&root).expect("removed");
    }
}
