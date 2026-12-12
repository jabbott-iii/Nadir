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

//! What the studio keeps across runs, in `studio.json` in its settings
//! folder: the window's size, the panels shown and the last project.
//!
//! The file is JSON (read with nadir-codec's parser, which takes JSONC
//! too), written whole through a temporary file renamed over it:
//!
//! ```json
//! {
//!   "version": 1,
//!   "window": [1280, 800],
//!   "side_panel": true,
//!   "bottom_panel": true,
//!   "project": "/home/me/games/field"
//! }
//! ```
//!
//! A value of the wrong type or out of its range keeps its default, with a
//! warning; a file of a newer version is read as defaults and never
//! written over.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use nadir::log::warn;
use nadir_codec::Limits;
use nadir_codec::json::{self, Value};
use nadir_core::UVec2;

/// The file's name, in the studio's settings folder.
pub(crate) const FILE: &str = "studio.json";
/// The version this studio writes, and the newest it reads.
const VERSION: i64 = 1;
/// The window's size, in logical pixels, unless the file gives one.
pub(crate) const WINDOW: UVec2 = UVec2::new(1280, 800);
/// The smallest window the studio opens, and lets the user make.
pub(crate) const MIN_WINDOW: UVec2 = UVec2::new(640, 400);
/// The largest side the file may give the window.
const MAX_SIDE: u32 = 16_384;

/// What the studio keeps across runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Saved {
    /// The inside of the window, in logical pixels.
    pub(crate) window: UVec2,
    /// Whether the side panel shows.
    pub(crate) side_panel: bool,
    /// Whether the bottom panel shows.
    pub(crate) bottom_panel: bool,
    /// The project open last, if one was.
    pub(crate) project: Option<PathBuf>,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            window: WINDOW,
            side_panel: true,
            bottom_panel: true,
            project: None,
        }
    }
}

/// What a file held.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Decoded {
    pub(crate) saved: Saved,
    /// It is of a newer version: its values are not read, and it is not to
    /// be written over.
    pub(crate) newer: bool,
    /// Each value that kept its default, and why.
    pub(crate) warnings: Vec<String>,
}

/// Reads the file's text.
///
/// # Errors
///
/// A message if it is not JSON, not an object, or has no version.
pub(crate) fn decode(text: &str) -> Result<Decoded, String> {
    let value = json::parse(text, Limits::default()).map_err(|error| error.to_string())?;
    if value.as_object().is_none() {
        return Err("it is not a JSON object".to_string());
    }
    let version = value
        .get("version")
        .and_then(Value::as_i64)
        .filter(|&version| version >= 1)
        .ok_or("it has no version, a whole number from 1")?;
    let mut decoded = Decoded {
        saved: Saved::default(),
        newer: version > VERSION,
        warnings: Vec::new(),
    };
    if decoded.newer {
        return Ok(decoded);
    }
    let saved = &mut decoded.saved;
    let warnings = &mut decoded.warnings;
    match value.get("window").map(window) {
        None => {}
        Some(Some(size)) => saved.window = size,
        Some(None) => warnings.push(format!(
            "`window` is not two whole numbers from {} by {} to {MAX_SIDE}",
            MIN_WINDOW.x, MIN_WINDOW.y
        )),
    }
    for (key, shown) in [
        ("side_panel", &mut saved.side_panel),
        ("bottom_panel", &mut saved.bottom_panel),
    ] {
        match value.get(key).map(Value::as_bool) {
            None => {}
            Some(Some(value)) => *shown = value,
            Some(None) => warnings.push(format!("`{key}` is not true or false")),
        }
    }
    match value.get("project") {
        None | Some(Value::Null) => {}
        Some(Value::String(path)) if !path.is_empty() => saved.project = Some(path.into()),
        Some(_) => warnings.push("`project` is not a path or null".to_string()),
    }
    Ok(decoded)
}

/// The window's size in `value`, if it is two whole numbers in range.
fn window(value: &Value) -> Option<UVec2> {
    let [x, y] = value.as_array()? else {
        return None;
    };
    let side = |value: &Value, min: u32| {
        let side = u32::try_from(value.as_i64()?).ok()?;
        (min..=MAX_SIDE).contains(&side).then_some(side)
    };
    Some(UVec2::new(side(x, MIN_WINDOW.x)?, side(y, MIN_WINDOW.y)?))
}

/// The file's text for `saved`. A project whose path is not Unicode is
/// left out, as JSON holds only Unicode.
pub(crate) fn encode(saved: &Saved) -> String {
    let project = saved
        .project
        .as_deref()
        .and_then(Path::to_str)
        .map_or(Value::Null, |path| Value::String(path.to_string()));
    let value = Value::Object(vec![
        ("version".to_string(), Value::Int(VERSION)),
        (
            "window".to_string(),
            Value::Array(vec![
                Value::Int(i64::from(saved.window.x)),
                Value::Int(i64::from(saved.window.y)),
            ]),
        ),
        ("side_panel".to_string(), Value::Bool(saved.side_panel)),
        ("bottom_panel".to_string(), Value::Bool(saved.bottom_panel)),
        ("project".to_string(), project),
    ]);
    let mut text = json::to_string_pretty(&value);
    text.push('\n');
    text
}

/// Reads the file at `path`: what it holds, and whether it may be written
/// over. A file that is not there is the defaults, quietly; one that
/// cannot be read or is not the studio's is the defaults, with a warning.
pub(crate) fn read(path: &Path) -> (Saved, bool) {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return (Saved::default(), true),
        Err(error) => {
            warn!(
                "the studio's file `{}` cannot be read: {error}",
                path.display()
            );
            return (Saved::default(), true);
        }
    };
    match decode(&text) {
        Ok(decoded) => {
            for warning in &decoded.warnings {
                warn!(
                    "in the studio's file `{}`, {warning}: it keeps its default",
                    path.display()
                );
            }
            if decoded.newer {
                warn!(
                    "the studio's file `{}` is of a newer version: the studio keeps its defaults \
                     and will not write over it",
                    path.display()
                );
            }
            (decoded.saved, !decoded.newer)
        }
        Err(error) => {
            warn!(
                "the studio's file `{}` is not one: {error}; the studio keeps its defaults",
                path.display()
            );
            (Saved::default(), true)
        }
    }
}

/// Writes `saved` to `path`, through a temporary file beside it renamed
/// over it, so that a crash leaves the old file or the new one, whole.
///
/// # Errors
///
/// Any error of making the folder, writing the file or renaming it.
pub(crate) fn write(path: &Path, saved: &Saved) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    fs::write(&temporary, encode(saved))?;
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_written_reads_back_the_same() {
        let saved = Saved {
            window: UVec2::new(1000, 700),
            side_panel: false,
            bottom_panel: true,
            project: Some("/games/field".into()),
        };
        let decoded = decode(&encode(&saved)).expect("the studio's file");
        assert_eq!(
            decoded,
            Decoded {
                saved,
                newer: false,
                warnings: Vec::new()
            }
        );
        assert_eq!(
            encode(&Saved::default()),
            "{\n  \"version\": 1,\n  \"window\": [\n    1280,\n    800\n  ],\n  \
             \"side_panel\": true,\n  \"bottom_panel\": true,\n  \"project\": null\n}\n"
        );
    }

    #[test]
    fn what_is_missing_keeps_its_default_quietly() {
        let decoded = decode("{\"version\": 1}").expect("the studio's file");
        assert_eq!(decoded.saved, Saved::default());
        assert!(decoded.warnings.is_empty());
        // JSONC, as a person may edit it.
        let decoded =
            decode("// mine\n{\"version\": 1, \"side_panel\": false,}").expect("the studio's file");
        assert!(!decoded.saved.side_panel);
    }

    #[test]
    fn a_wrong_value_keeps_its_default_with_a_warning() {
        let decoded = decode(
            r#"{"version": 1, "window": [639, 800], "side_panel": "no",
                "bottom_panel": false, "project": 3}"#,
        )
        .expect("the studio's file");
        assert_eq!(
            decoded.saved,
            Saved {
                bottom_panel: false,
                ..Saved::default()
            }
        );
        assert_eq!(
            decoded.warnings,
            [
                "`window` is not two whole numbers from 640 by 400 to 16384",
                "`side_panel` is not true or false",
                "`project` is not a path or null",
            ]
        );
        // Each side's limits, and one past them.
        for (window, expected) in [
            ("[640, 400]", Some(UVec2::new(640, 400))),
            ("[16384, 16384]", Some(UVec2::new(16_384, 16_384))),
            ("[640, 399]", None),
            ("[16385, 800]", None),
            ("[-1, 800]", None),
            ("[1280.5, 800]", None),
            ("[1280]", None),
            ("[1280, 800, 1]", None),
            ("\"1280x800\"", None),
        ] {
            let text = format!("{{\"version\": 1, \"window\": {window}}}");
            let decoded = decode(&text).expect("the studio's file");
            assert_eq!(decoded.saved.window, expected.unwrap_or(WINDOW), "{window}");
            assert_eq!(
                decoded.warnings.len(),
                usize::from(expected.is_none()),
                "{window}"
            );
        }
    }

    #[test]
    fn a_newer_file_is_read_as_the_defaults_and_kept() {
        let decoded = decode(r#"{"version": 2, "side_panel": false}"#).expect("a newer file");
        assert_eq!(decoded.saved, Saved::default());
        assert!(decoded.newer);
    }

    #[test]
    fn a_file_that_is_not_the_studio_s_is_refused() {
        assert_eq!(decode("[1, 2]"), Err("it is not a JSON object".to_string()));
        for text in ["{}", r#"{"version": 0}"#, r#"{"version": "1"}"#] {
            assert_eq!(
                decode(text),
                Err("it has no version, a whole number from 1".to_string()),
                "{text}"
            );
        }
        assert!(decode("{").is_err());
    }

    #[test]
    fn a_file_is_written_whole_and_read_back() {
        let folder =
            std::env::temp_dir().join(format!("nadir-studio-saved-{}", std::process::id()));
        let path = folder.join("nested").join(FILE);
        let _ = fs::remove_dir_all(&folder);
        // Not there: the defaults, and it may be written.
        assert_eq!(read(&path), (Saved::default(), true));
        let saved = Saved {
            project: Some("/games/field".into()),
            ..Saved::default()
        };
        write(&path, &saved).expect("written");
        assert_eq!(read(&path), (saved.clone(), true));
        // No temporary file is left beside it.
        let names: Vec<_> = fs::read_dir(path.parent().expect("a folder"))
            .expect("the folder")
            .map(|entry| entry.expect("an entry").file_name())
            .collect();
        assert_eq!(names, [std::ffi::OsString::from(FILE)]);
        // Not the studio's: the defaults.
        fs::write(&path, "not json").expect("written");
        assert_eq!(read(&path), (Saved::default(), true));
        // Newer: the defaults, and kept.
        fs::write(&path, r#"{"version": 9}"#).expect("written");
        assert_eq!(read(&path), (Saved::default(), false));
        fs::remove_dir_all(&folder).expect("removed");
    }
}
