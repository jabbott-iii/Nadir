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

//! A game's project: the folder the studio opens. Its sources are in
//! `assets/`, which the cook cooks into `target/cooked/`, where it packs
//! them into the package, `game.kpak`. This is the layout `cargo xtask
//! cook` gives the workspace, whose root is the sandbox's project. The
//! sessions of its demo's runs are saved in `target/sessions/`.

use std::path::{Path, PathBuf};

/// The folder of a project's sources, below its root.
pub(crate) const ASSETS: &str = "assets";
/// The folder the cook writes, below a project's root.
const COOKED: [&str; 2] = ["target", "cooked"];
/// The package, in the cooked folder: `nadir_cook::PACK`.
pub(crate) const PACKAGE: &str = "game.kpak";
/// The folder of the demo's sessions, in `target/`.
const SESSIONS: &str = "sessions";

/// The folders of the project at `root`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Project {
    root: PathBuf,
}

impl Project {
    /// The project whose root is `root`.
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    /// Its root.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Its sources: `assets/`.
    pub(crate) fn assets(&self) -> PathBuf {
        self.root.join(ASSETS)
    }

    /// Its cooked output: `target/cooked/`.
    pub(crate) fn cooked(&self) -> PathBuf {
        let [target, cooked] = COOKED;
        self.root.join(target).join(cooked)
    }

    /// Its package: `target/cooked/game.kpak`.
    pub(crate) fn package(&self) -> PathBuf {
        self.cooked().join(PACKAGE)
    }

    /// The sessions of its demo's runs: `target/sessions/` (ADR-0114).
    pub(crate) fn sessions(&self) -> PathBuf {
        self.root.join(COOKED[0]).join(SESSIONS)
    }
}

/// Whether `folder` is a project's root: whether it has an `assets`
/// folder, as a link to one or as one.
pub(crate) fn has_assets(folder: &Path) -> bool {
    folder.join(ASSETS).is_dir()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_project_cooks_its_assets_into_target_cooked() {
        let project = Project::new(Path::new("games/field"));
        assert_eq!(project.root(), Path::new("games/field"));
        assert_eq!(project.assets(), Path::new("games/field/assets"));
        assert_eq!(project.cooked(), Path::new("games/field/target/cooked"));
        assert_eq!(
            project.package(),
            Path::new("games/field/target/cooked/game.kpak")
        );
        assert_eq!(project.sessions(), Path::new("games/field/target/sessions"));
    }

    #[test]
    fn a_folder_is_a_project_when_it_has_an_assets_folder() {
        let folder =
            std::env::temp_dir().join(format!("nadir-studio-has-assets-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("a folder");
        assert!(!has_assets(&folder));
        // A file named `assets` is not the folder.
        fs::write(folder.join(ASSETS), "").expect("a file");
        assert!(!has_assets(&folder));
        fs::remove_file(folder.join(ASSETS)).expect("removed");
        fs::create_dir(folder.join(ASSETS)).expect("the assets folder");
        assert!(has_assets(&folder));
        fs::remove_dir_all(&folder).expect("removed");
    }
}
