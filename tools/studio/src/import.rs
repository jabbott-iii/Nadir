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

//! Importing a file into a project's `assets` folder, under the cook's
//! rules for paths: an asset path (lowercase ASCII letters, `/` between
//! its parts, no `..`, no part empty or ending in a dot or a space, no
//! character Windows refuses), with no name that the cook would leave out
//! (one starting with `.`), and none that equals another's in its folder
//! once case is folded, as the cook folds it.
//!
//! The file is copied beside where it goes under a name starting with `.`,
//! which the cook and its watch leave out, then renamed into place, so
//! the watch never cooks it half written.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use nadir::assets::AssetPath;

/// The most bytes a file imported may have: 512 MiB, the most the cook
/// reads of a file.
pub(crate) const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// Why a file cannot be imported where it was asked to go.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ImportError {
    /// The project has no `assets` folder.
    NoAssets,
    /// The place asked for is not an asset path, and why.
    NotAPath(String),
    /// A part of it starts with `.`, which the cook leaves out.
    Hidden(String),
    /// A part of it equals another name in its folder once case is folded:
    /// that name.
    Collides(String),
    /// Something is there already.
    Exists,
    /// A part that must be a folder is something else: that part.
    NotAFolder(String),
    /// The file to import is not a file.
    NotAFile,
    /// The file to import is longer than [`MAX_BYTES`]: its length.
    TooLong(u64),
    /// Reading or writing failed.
    Io(String),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAssets => f.write_str("the project has no `assets` folder"),
            Self::NotAPath(why) => write!(f, "not a path the cook takes: {why}"),
            Self::Hidden(part) => write!(f, "the cook leaves out `{part}`, as it starts with `.`"),
            Self::Collides(name) => write!(
                f,
                "`{name}` is there already, the same name but for case, which the cook refuses"
            ),
            Self::Exists => f.write_str("a file is there already"),
            Self::NotAFolder(part) => write!(f, "`{part}` is there already, and is not a folder"),
            Self::NotAFile => f.write_str("it is not a file"),
            Self::TooLong(length) => write!(
                f,
                "it is {length} bytes long, and the cook reads at most {MAX_BYTES}"
            ),
            Self::Io(error) => f.write_str(error),
        }
    }
}

impl From<io::Error> for ImportError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// A name as a system that ignores case sees it, as the cook folds it:
/// each character uppercased, then lowercased.
fn fold(name: &str) -> String {
    name.chars()
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .collect()
}

/// Where `to`, a path below the `assets` folder, puts a file: the asset
/// path, lowercased, if nothing in `assets` stops it.
///
/// # Errors
///
/// [`ImportError::NoAssets`] if `assets` is not a folder;
/// [`ImportError::NotAPath`] or [`ImportError::Hidden`] if `to` is not a
/// path the cook takes; and [`ImportError::Collides`],
/// [`ImportError::Exists`] or [`ImportError::NotAFolder`] if something in
/// the folder is in its way.
pub(crate) fn destination(assets: &Path, to: &str) -> Result<AssetPath, ImportError> {
    if !assets.is_dir() {
        return Err(ImportError::NoAssets);
    }
    let path = AssetPath::new(to).map_err(|error| ImportError::NotAPath(error.to_string()))?;
    let parts: Vec<&str> = path.as_str().split('/').collect();
    if let Some(part) = parts.iter().find(|part| part.starts_with('.')) {
        return Err(ImportError::Hidden((*part).to_string()));
    }
    let mut folder = assets.to_path_buf();
    for (index, &part) in parts.iter().enumerate() {
        let last = index + 1 == parts.len();
        let wanted = fold(part);
        let mut found = None;
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == part {
                found = Some(entry.file_type()?);
            } else if fold(&name) == wanted {
                return Err(ImportError::Collides(name.into_owned()));
            }
        }
        match found {
            // Nothing below it is there either.
            None => break,
            Some(_) if last => return Err(ImportError::Exists),
            // A link is not followed by the cook.
            Some(kind) if !kind.is_dir() => return Err(ImportError::NotAFolder(part.to_string())),
            Some(_) => folder.push(part),
        }
    }
    Ok(path)
}

/// Copies the file `source` into `assets` at `to`, which [`destination`]
/// checks, and gives the asset path it went to.
///
/// # Errors
///
/// [`ImportError::NotAFile`] or [`ImportError::TooLong`] if `source` is not
/// a file the cook would read; what [`destination`] says of `to`; and
/// [`ImportError::Io`] if the copy fails, when nothing is left of it.
pub(crate) fn import(source: &Path, assets: &Path, to: &str) -> Result<AssetPath, ImportError> {
    import_within(source, assets, to, MAX_BYTES)
}

/// [`import`], of a file of at most `most` bytes.
fn import_within(
    source: &Path,
    assets: &Path,
    to: &str,
    most: u64,
) -> Result<AssetPath, ImportError> {
    let metadata = fs::metadata(source)?;
    if !metadata.is_file() {
        return Err(ImportError::NotAFile);
    }
    if metadata.len() > most {
        return Err(ImportError::TooLong(metadata.len()));
    }
    let path = destination(assets, to)?;
    let target = assets.join(path.as_str());
    let (Some(folder), Some(name)) = (target.parent(), path.as_str().rsplit('/').next()) else {
        return Err(ImportError::NotAPath(to.to_string()));
    };
    fs::create_dir_all(folder)?;
    let temporary: PathBuf = folder.join(format!(".{name}.import"));
    let copied = fs::copy(source, &temporary).and_then(|_| {
        // Checked again, just before: `rename` would replace it.
        if fs::symlink_metadata(&target).is_ok() {
            Err(io::Error::from(io::ErrorKind::AlreadyExists))
        } else {
            fs::rename(&temporary, &target)
        }
    });
    if let Err(error) = copied {
        // Best effort: a copy left half made is a hidden file, which the
        // cook leaves out.
        let _ = fs::remove_file(&temporary);
        return Err(if error.kind() == io::ErrorKind::AlreadyExists {
            ImportError::Exists
        } else {
            error.into()
        });
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder of `name` with an `assets` folder in it.
    fn project(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("nadir-studio-import-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("assets")).expect("a project");
        folder
    }

    #[test]
    fn a_place_is_an_asset_path_lowercased() {
        let root = project("path");
        let assets = root.join("assets");
        assert_eq!(
            destination(&assets, "Sprites/Flower.PNG").map(|path| path.as_str().to_string()),
            Ok("sprites/flower.png".to_string())
        );
        for bad in [
            "",
            "/sprites/a.png",
            "sprites//a.png",
            "../a.png",
            "sprites/../../a.png",
            "sprites\\a.png",
            "c:a.png",
            "sprites/a.png.",
            "sprites/a.png ",
        ] {
            assert!(
                matches!(destination(&assets, bad), Err(ImportError::NotAPath(_))),
                "{bad:?}"
            );
        }
        assert_eq!(
            destination(&assets, "sprites/.flower.png").map(|path| path.as_str().to_string()),
            Err(ImportError::Hidden(".flower.png".to_string()))
        );
        assert_eq!(
            destination(&assets, ".git/a.png").map(|path| path.as_str().to_string()),
            Err(ImportError::Hidden(".git".to_string()))
        );
        fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn a_name_that_collides_by_case_is_refused_in_every_folder() {
        let root = project("collide");
        let assets = root.join("assets");
        fs::create_dir_all(assets.join("Sprites")).expect("a folder");
        fs::create_dir_all(assets.join("audio/SFX")).expect("a folder");
        fs::write(assets.join("audio/Gem.wav"), "").expect("a file");
        let check = |to: &str| destination(&assets, to).map(|path| path.as_str().to_string());
        assert_eq!(
            check("sprites/flower.png"),
            Err(ImportError::Collides("Sprites".to_string()))
        );
        assert_eq!(
            check("audio/sfx/a.wav"),
            Err(ImportError::Collides("SFX".to_string()))
        );
        assert_eq!(
            check("audio/gem.wav"),
            Err(ImportError::Collides("Gem.wav".to_string()))
        );
        // Folded as the cook folds: the final sigma is a sigma.
        fs::write(assets.join("audio/ΣΑΣ.wav"), "").expect("a file");
        assert_eq!(
            check("audio/σας.wav"),
            Err(ImportError::Collides("ΣΑΣ.wav".to_string()))
        );
        // A name the same but for case below a folder not there yet is not
        // looked for.
        assert_eq!(check("music/gem.wav"), Ok("music/gem.wav".to_string()));
        fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn a_place_that_is_taken_is_refused() {
        let root = project("taken");
        let assets = root.join("assets");
        fs::create_dir_all(assets.join("sprites")).expect("a folder");
        fs::write(assets.join("sprites/rock.png"), "").expect("a file");
        fs::write(assets.join("notes"), "").expect("a file");
        let check = |to: &str| destination(&assets, to).map(|path| path.as_str().to_string());
        assert_eq!(check("sprites/rock.png"), Err(ImportError::Exists));
        assert_eq!(check("sprites"), Err(ImportError::Exists));
        assert_eq!(
            check("notes/a.png"),
            Err(ImportError::NotAFolder("notes".to_string()))
        );
        assert_eq!(
            check("sprites/tree.png"),
            Ok("sprites/tree.png".to_string())
        );
        // No assets folder: nothing goes in.
        assert_eq!(
            destination(&root.join("gone"), "a.png").map(|path| path.as_str().to_string()),
            Err(ImportError::NoAssets)
        );
        fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn a_file_is_copied_into_place_leaving_nothing_else() {
        let root = project("copy");
        let assets = root.join("assets");
        let source = root.join("Flower.png");
        fs::write(&source, b"not a real png").expect("a file");
        let path = import(&source, &assets, "Sprites/New/Flower.png").expect("imported");
        assert_eq!(path.as_str(), "sprites/new/flower.png");
        assert_eq!(
            fs::read(assets.join("sprites/new/flower.png")).expect("copied"),
            b"not a real png"
        );
        let left: Vec<_> = fs::read_dir(assets.join("sprites/new"))
            .expect("the folder")
            .map(|entry| entry.expect("an entry").file_name())
            .collect();
        assert_eq!(left, ["flower.png"]);
        // Again: it is there now.
        assert_eq!(
            import(&source, &assets, "sprites/new/flower.png").map(|_| ()),
            Err(ImportError::Exists)
        );
        // The source is checked before the place.
        assert_eq!(
            import(&root, &assets, "sprites/x.png").map(|_| ()),
            Err(ImportError::NotAFile)
        );
        assert!(matches!(
            import(&root.join("gone.png"), &assets, "sprites/x.png"),
            Err(ImportError::Io(_))
        ));
        fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn a_file_longer_than_the_cook_reads_is_refused() {
        // 512 MiB, the cook's bound on a file it reads.
        assert_eq!(MAX_BYTES, 536_870_912);
        let root = project("long");
        let assets = root.join("assets");
        let source = root.join("big.wav");
        fs::write(&source, [0; 9]).expect("a file");
        assert_eq!(
            import_within(&source, &assets, "audio/big.wav", 8).map(|_| ()),
            Err(ImportError::TooLong(9))
        );
        assert_eq!(
            import_within(&source, &assets, "audio/big.wav", 9)
                .map(|path| path.as_str().to_string()),
            Ok("audio/big.wav".to_string())
        );
        fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn errors_say_what_is_wrong() {
        assert_eq!(
            ImportError::Collides("Sprites".to_string()).to_string(),
            "`Sprites` is there already, the same name but for case, which the cook refuses"
        );
        assert_eq!(
            ImportError::TooLong(1).to_string(),
            "it is 1 bytes long, and the cook reads at most 536870912"
        );
        assert_eq!(
            ImportError::Hidden(".git".to_string()).to_string(),
            "the cook leaves out `.git`, as it starts with `.`"
        );
    }
}
