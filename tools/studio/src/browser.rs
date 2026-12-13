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

//! The studio's own browser of folders, which opens a project or picks a
//! file to import: Linux has no file dialog of its own, only those of
//! toolkits that would be third-party libraries, so the studio draws one
//! in its UI on every system.
//!
//! It lists a folder's folders, and for a file its files too, by name,
//! folders first, leaving out names that start with `.`; a folder with an
//! `assets` folder is marked as a project. A click goes into a folder, or
//! picks a file; **Up** goes to the folder above; a path typed in the
//! field and Enter goes there, from the folder shown if it is not
//! absolute; **Open this folder** opens a project.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use nadir::prelude::*;
use nadir_debug::{Style, TextStyle, Ui};

use crate::project;
use crate::shell::centered;

/// The most entries of a folder the browser reads, and the most it shows,
/// in order; the rest are counted.
const MAX_READ: usize = 100_000;
const MAX_SHOWN: usize = 2_000;

/// What the browser is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Opening a project: it lists folders.
    Project,
    /// Picking a file to import: it lists folders and files.
    File,
}

/// What the user chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// The project at this folder.
    Project(PathBuf),
    /// This file.
    File(PathBuf),
    /// Nothing: the browser closes.
    Cancel,
}

/// A folder or a file the browser lists.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    name: OsString,
    folder: bool,
    /// A folder with an `assets` folder.
    project: bool,
}

/// The browser: the folder it shows, and what is in it.
pub(crate) struct Browser {
    purpose: Purpose,
    folder: PathBuf,
    /// Whether the folder is a project's root.
    project: bool,
    entries: Vec<Entry>,
    /// How many entries of the folder are not shown.
    left_out: usize,
    /// Why the last folder asked for cannot be shown.
    error: Option<String>,
    /// The field of a path to go to.
    typed: String,
}

impl Browser {
    /// A browser for `purpose`, in `folder`.
    pub(crate) fn new(purpose: Purpose, folder: &Path) -> Self {
        let mut browser = Self {
            purpose,
            folder: tidy(folder),
            project: false,
            entries: Vec::new(),
            left_out: 0,
            error: None,
            typed: String::new(),
        };
        browser.go(folder);
        browser
    }

    /// Shows `folder`, made absolute without `.` and `..`, if it can be
    /// read; else keeps the folder shown, and says why.
    pub(crate) fn go(&mut self, folder: &Path) {
        let folder = tidy(folder);
        match list(&folder, self.purpose) {
            Ok((entries, left_out)) => {
                self.project = project::has_assets(&folder);
                self.typed = folder.display().to_string();
                self.folder = folder;
                self.entries = entries;
                self.left_out = left_out;
                self.error = None;
            }
            Err(error) => {
                self.error = Some(format!("`{}` cannot be read: {error}", folder.display()));
            }
        }
    }

    /// The folder typed in the field: one that is not absolute is taken
    /// from the folder shown.
    fn typed_folder(&self) -> PathBuf {
        self.folder.join(&self.typed)
    }

    /// Draws the browser, and gives what the user chose, if they did.
    pub(crate) fn show(&mut self, ui: &mut Ui<'_>, style: &Style) -> Option<Choice> {
        let mut choice = None;
        let mut go = None;
        ui.heading(match self.purpose {
            Purpose::Project => "Open a project",
            Purpose::File => "Import a file",
        });
        if ui.text_input("Folder", &mut self.typed).submitted {
            go = Some(self.typed_folder());
        }
        ui.horizontal(|ui| {
            if ui.button("Up").clicked
                && let Some(parent) = self.folder.parent()
            {
                go = Some(parent.to_path_buf());
            }
            if self.purpose == Purpose::Project
                && self.project
                && ui.button("Open this folder").clicked
            {
                choice = Some(Choice::Project(self.folder.clone()));
            }
            if ui.button("Cancel").clicked {
                choice = Some(Choice::Cancel);
            }
        });
        match &self.error {
            Some(error) => ui.label_colored(style.error, error),
            None if self.purpose == Purpose::Project && !self.project => ui.label_colored(
                style.text_muted,
                "No `assets` folder here: a project is a folder that has one.",
            ),
            None => {}
        }
        let line = ui.line_height(TextStyle::Mono);
        for (index, entry) in self.entries.iter().enumerate() {
            let row = ui.space(None, ui.row_height());
            if !row.intersects(ui.bounds()) {
                continue;
            }
            let response = ui.hit(format_args!("##entry {index}"), row);
            if response.hovered || response.active {
                ui.paint_rect(row, style.row_hover);
            }
            let at = Vec2::new(row.min.x + 4.0, centered(row, line));
            let name = Path::new(&entry.name).display();
            if entry.folder {
                let width = ui.paint_text(at, TextStyle::Mono, style.text, format_args!("{name}/"));
                if entry.project {
                    let y = centered(row, ui.line_height(TextStyle::Eyebrow));
                    ui.paint_text(
                        Vec2::new(at.x + width + 12.0, y),
                        TextStyle::Eyebrow,
                        style.accent,
                        "project",
                    );
                }
            } else {
                ui.paint_text(at, TextStyle::Mono, style.text_secondary, name);
            }
            if response.clicked {
                let path = self.folder.join(&entry.name);
                if entry.folder {
                    go = Some(path);
                } else {
                    choice = Some(Choice::File(path));
                }
            }
        }
        if self.left_out > 0 {
            ui.label_colored(
                style.text_muted,
                format_args!("{} more, not shown", self.left_out),
            );
        }
        if let Some(folder) = go {
            self.go(&folder);
        }
        choice
    }
}

/// `path` made absolute, without its `.` and `..`: a `..` takes off the
/// part before it, as far as the root.
fn tidy(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut tidy = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                tidy.pop();
            }
            other => tidy.push(other.as_os_str()),
        }
    }
    tidy
}

/// The folders of `folder`, and for a file its files too, but those whose
/// names start with `.`: folders first, then by name with case folded, the
/// first [`MAX_SHOWN`] of the first [`MAX_READ`] read; and how many are
/// left out. An entry that cannot be read is left out too.
fn list(folder: &Path, purpose: Purpose) -> io::Result<(Vec<Entry>, usize)> {
    let mut entries = Vec::new();
    let mut left_out = 0;
    for entry in fs::read_dir(folder)? {
        let Ok(entry) = entry else {
            left_out += 1;
            continue;
        };
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            continue;
        }
        if entries.len() == MAX_READ {
            left_out += 1;
            continue;
        }
        // Links are followed: a link to a folder is one to go into.
        let path = entry.path();
        let is_folder = path.is_dir();
        if is_folder || (purpose == Purpose::File && path.is_file()) {
            entries.push(Entry {
                name,
                folder: is_folder,
                project: false,
            });
        }
    }
    entries.sort_by_cached_key(|entry| {
        let name = entry.name.to_string_lossy();
        (!entry.folder, name.to_lowercase(), entry.name.clone())
    });
    if entries.len() > MAX_SHOWN {
        left_out += entries.len() - MAX_SHOWN;
        entries.truncate(MAX_SHOWN);
    }
    for entry in &mut entries {
        entry.project = entry.folder && project::has_assets(&folder.join(&entry.name));
    }
    Ok((entries, left_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("nadir-studio-browse-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("a folder");
        folder
    }

    fn names(browser: &Browser) -> Vec<(String, bool, bool)> {
        browser
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.name.to_string_lossy().into_owned(),
                    entry.folder,
                    entry.project,
                )
            })
            .collect()
    }

    #[test]
    fn a_folder_lists_its_folders_first_then_its_files_by_name() {
        let root = folder("list");
        for each in ["Zebra", "apple", "game/assets", ".git"] {
            fs::create_dir_all(root.join(each)).expect("a folder");
        }
        for each in ["b.png", "A.wav", ".hidden"] {
            fs::write(root.join(each), "").expect("a file");
        }
        let files = Browser::new(Purpose::File, &root);
        assert_eq!(
            names(&files),
            [
                ("apple".to_string(), true, false),
                ("game".to_string(), true, true),
                ("Zebra".to_string(), true, false),
                ("A.wav".to_string(), false, false),
                ("b.png".to_string(), false, false),
            ]
        );
        assert_eq!(files.left_out, 0);
        // A project's browser lists folders alone.
        let projects = Browser::new(Purpose::Project, &root);
        assert_eq!(
            names(&projects),
            [
                ("apple".to_string(), true, false),
                ("game".to_string(), true, true),
                ("Zebra".to_string(), true, false),
            ]
        );
        assert!(!projects.project);
        fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn going_into_a_folder_and_up_and_to_a_typed_path() {
        let root = folder("go");
        fs::create_dir_all(root.join("game/assets")).expect("a project");
        let mut browser = Browser::new(Purpose::Project, &root);
        assert_eq!(browser.folder, root);
        browser.go(&root.join("game"));
        assert_eq!(browser.folder, root.join("game"));
        assert!(browser.project);
        assert_eq!(browser.typed, root.join("game").display().to_string());
        // `..` and `.` are taken out.
        browser.go(&root.join("game/./assets/../.."));
        assert_eq!(browser.folder, root);
        assert!(!browser.project);
        // A folder that cannot be read keeps the one shown, and says why.
        browser.go(&root.join("gone"));
        assert_eq!(browser.folder, root);
        let error = browser.error.clone().expect("an error");
        assert!(
            error.starts_with(&format!(
                "`{}` cannot be read: ",
                root.join("gone").display()
            )),
            "{error}"
        );
        browser.go(&root);
        assert_eq!(browser.error, None);
        fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn a_typed_folder_is_taken_from_the_folder_shown() {
        let root = folder("typed");
        let mut browser = Browser::new(Purpose::Project, &root);
        browser.typed = "game".to_string();
        assert_eq!(browser.typed_folder(), root.join("game"));
        browser.typed = "../game".to_string();
        assert_eq!(browser.typed_folder(), root.join("../game"));
        let elsewhere = std::env::temp_dir().join("elsewhere");
        browser.typed = elsewhere.display().to_string();
        assert_eq!(browser.typed_folder(), elsewhere);
        fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn a_relative_path_is_made_absolute_and_the_root_has_no_parent() {
        let tidy_here = tidy(Path::new("."));
        assert!(tidy_here.is_absolute());
        assert_eq!(tidy_here, tidy(&std::env::current_dir().expect("a folder")));
        // `..` stops at the root.
        let root: PathBuf = tidy_here.ancestors().last().expect("a root").to_path_buf();
        assert_eq!(tidy(&root.join("..").join("..")), root);
    }

    #[test]
    fn a_folder_with_more_than_it_shows_counts_the_rest() {
        let root = folder("many");
        for index in 0..MAX_SHOWN + 3 {
            fs::create_dir(root.join(format!("f{index:05}"))).expect("a folder");
        }
        let browser = Browser::new(Purpose::Project, &root);
        assert_eq!(browser.entries.len(), MAX_SHOWN);
        assert_eq!(browser.left_out, 3);
        // The first by name are the ones shown.
        assert_eq!(names(&browser)[0].0, "f00000");
        assert_eq!(
            names(&browser)[MAX_SHOWN - 1].0,
            format!("f{:05}", MAX_SHOWN - 1)
        );
        fs::remove_dir_all(&root).expect("removed");
    }
}
