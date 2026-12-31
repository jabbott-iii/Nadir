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

//! Nadir Studio: a desktop tool for making a game with the Nadir engine. A
//! window of Cargobay's look (ADR-0097), drawn with nadir-debug's
//! immediate-mode UI, which the studio drives itself, in every build
//! (ADR-0108).
//!
//! This crate is the `nadir-studio` program and the library it runs. Its
//! design is in `docs/subsystems/studio.md`; its tasks are roadmap M12.
//!
//! # The parts
//!
//! - [`Options`]: what the program was started with, from its command
//!   line.
//! - [`run`]: opens the studio's window and runs it until it closes.
//! - [`StudioError`]: what can stop it.
//!
//! The studio has its shell (roadmap M12.1): a title strip, an activity
//! bar of its pages, a side panel and a bottom panel beside splitters, a
//! status bar, and a command palette. It keeps the window's size, the
//! panels shown and the last project across runs, in `studio.json` in its
//! settings folder. It opens a project through a folder browser of its
//! own, runs the project's cook as a process of its own and reads its
//! report, lists the project's assets by kind, imports files into them,
//! and lists broken references (M12.3). It previews the asset clicked in
//! the list (M12.4): an image, its clips playing; a font's glyphs; a
//! sound or music, played through the mixer; a prefab's fields through
//! reflection; a data file's values; an LDtk project's levels. It reads
//! the project's cooked files through an asset server of its own
//! (ADR-0110). It edits an LDtk project's levels on its Levels page
//! (M12.6; ADR-0111): tiles, IntGrid cells, entities and their fields, and
//! a level's size, with undo and redo, saved through nadir-codec's LDtk
//! writer. Its Demo page (M12.9; ADR-0114) builds the project's demo, the
//! package its manifest marks, with Cargo, runs it on the project's cooked
//! files, and reads its log, findings and metrics live: the Log tab
//! filters them, the page graphs the metrics and sends the demo settings,
//! and each run is saved as a session that reopens. The Tickets page
//! comes from M12.11.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::{env, fmt, fs, io};

use nadir::assets::{AssetError, OnFailure, PackSource, Scope};
use nadir::cli::Args;
use nadir::log::{info, warn};
use nadir::prelude::*;
use nadir::render::Font;
use nadir::user_dirs;
use nadir_core::CoreError;
use nadir_debug::{DebugUi, FontMetrics};

use crate::demo::Launcher;
use crate::files::{CookedFolder, StudioFiles};
use crate::saved::Saved;
use crate::shell::Studio;

mod browser;
mod catalog;
mod cook;
mod demo;
mod files;
#[cfg(test)]
mod golden;
mod import;
mod inbox;
mod levels;
mod preview;
mod project;
mod references;
mod report;
mod saved;
mod shell;
mod theme;

/// The names of the studio's folders for settings, data and logs: Nadir's,
/// "Nadir Studio".
const STUDIO: &str = "Nadir";
const NAME: &str = "Nadir Studio";

/// What the studio was started with.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// The project to open, a folder: `--project PATH`. Without it, the
    /// studio opens the project it had open last, if that folder is still
    /// there.
    pub project: Option<PathBuf>,
}

impl Options {
    /// Reads the options from `args`, the command line without the
    /// program's name.
    ///
    /// # Errors
    ///
    /// [`StudioError::Arguments`] if `--project` has no value or an option
    /// is not the studio's, and [`StudioError::UnexpectedArgument`] for an
    /// argument that is not an option.
    pub fn parse(mut args: Args) -> Result<Self, StudioError> {
        let project = args
            .value("--project")
            .map_err(StudioError::Arguments)?
            .map(PathBuf::from);
        if let Some(extra) = args.finish().map_err(StudioError::Arguments)?.first() {
            return Err(StudioError::UnexpectedArgument(extra.clone()));
        }
        Ok(Self { project })
    }
}

/// What can stop the studio.
#[non_exhaustive]
#[derive(Debug)]
pub enum StudioError {
    /// The command line's options are wrong.
    Arguments(CoreError),
    /// The command line has an argument the studio does not take.
    UnexpectedArgument(String),
    /// The project's folder cannot be read.
    Project {
        /// The folder.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The project given is not a folder.
    NotAFolder(PathBuf),
    /// One of the studio's fonts, or their atlas, cannot be loaded.
    Asset {
        /// The asset.
        path: &'static str,
        /// Why.
        source: AssetError,
    },
    /// The fonts' atlas has no white image to draw the UI's boxes with.
    NoWhite,
    /// The engine stopped with an error: the window or the renderer could
    /// not start, or a frame could not be drawn.
    Engine(nadir::Error),
}

impl fmt::Display for StudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const COOK: &str = "cook the studio's assets with `cargo xtask cook`";
        match self {
            Self::Arguments(error) => write!(f, "{error}"),
            Self::UnexpectedArgument(argument) => write!(
                f,
                "unexpected argument `{argument}`: the studio takes only `--project PATH`"
            ),
            Self::Project { path, source } => {
                write!(
                    f,
                    "the project `{}` cannot be read: {source}",
                    path.display()
                )
            }
            Self::NotAFolder(path) => {
                write!(f, "the project `{}` is not a folder", path.display())
            }
            Self::Asset { path, source } => {
                write!(
                    f,
                    "the studio's `{path}` cannot be loaded: {source}; {COOK}"
                )
            }
            Self::NoWhite => write!(
                f,
                "the studio's `{}` has no `{}`; {COOK}",
                theme::ATLAS,
                theme::WHITE
            ),
            Self::Engine(error) => write!(f, "{error}"),
        }
    }
}

impl Error for StudioError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Arguments(error) => Some(error),
            Self::Project { source, .. } => Some(source),
            Self::Asset { source, .. } => Some(source),
            Self::Engine(error) => Some(error),
            Self::UnexpectedArgument(_) | Self::NotAFolder(_) | Self::NoWhite => None,
        }
    }
}

/// Opens the studio's window, as `studio.json` left it, on the project of
/// `options`, and runs it until it closes.
///
/// # Errors
///
/// [`StudioError::Project`] or [`StudioError::NotAFolder`] if the project
/// given is not a folder that can be read; [`StudioError::Asset`] or
/// [`StudioError::NoWhite`] if the studio's fonts cannot be loaded; and
/// [`StudioError::Engine`] if the window or the renderer cannot start, or a
/// frame cannot be drawn.
pub fn run(options: Options) -> Result<(), StudioError> {
    let project = options.project.as_deref().map(project_folder).transpose()?;
    let file = match user_dirs(STUDIO, NAME) {
        Ok(dirs) => Some(dirs.config.join(saved::FILE)),
        Err(error) => {
            warn!("the studio has no settings folder, so it keeps nothing across runs: {error}");
            None
        }
    };
    let (held, writable) = file
        .as_deref()
        .map_or((Saved::default(), false), saved::read);
    let project = project.or_else(|| {
        let last = held.project.clone()?;
        if last.is_dir() {
            Some(last)
        } else {
            warn!(
                "the last project, `{}`, is not a folder now",
                last.display()
            );
            None
        }
    });
    match &project {
        Some(path) => info!("studio: the project `{}`", path.display()),
        None => info!("studio: no project"),
    }
    let app = App::new(config(&held));
    let app = studio(
        app,
        held,
        project,
        file.filter(|_| writable),
        Some(cook::program()),
        Launcher::Find,
    )?;
    app.run().map_err(StudioError::Engine)
}

/// The app's settings: the window as `held` left it.
fn config(held: &Saved) -> Config {
    Config {
        title: NAME.into(),
        studio: STUDIO.into(),
        game: NAME.into(),
        window_size: held.window,
        min_window_size: saved::MIN_WINDOW,
        assets: assets(),
        ..Config::default()
    }
}

/// The studio's cooked assets: `assets` beside the program, as a release
/// will lay them out, or else the workspace's `target/cooked-studio`.
fn assets() -> PathBuf {
    let beside = env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("assets")));
    match beside {
        Some(dir) if dir.is_dir() => dir,
        _ => COOKED.into(),
    }
}

/// The workspace's cooked studio assets, which `cargo xtask cook` makes.
const COOKED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/cooked-studio");

/// `path`, made absolute, if it is a folder.
fn project_folder(path: &Path) -> Result<PathBuf, StudioError> {
    let error = |source| StudioError::Project {
        path: path.to_path_buf(),
        source,
    };
    let path = std::path::absolute(path).map_err(error)?;
    match fs::metadata(&path) {
        Ok(metadata) if metadata.is_dir() => Ok(path),
        Ok(_) => Err(StudioError::NotAFolder(path)),
        Err(source) => Err(StudioError::Project { path, source }),
    }
}

/// `app` with the studio: its fonts and theme, and the shell drawn each
/// frame, as `held` left it, on `project`, which the program `cook` cooks,
/// unless that is `None`, and whose demo `launcher` finds. It writes what
/// it keeps to `file`, unless that is `None`.
///
/// The app's asset server is replaced by one that reads the studio's
/// files, and the open project's cooked files below `.project/`, for the
/// previews (ADR-0110). An asset not there loads as nothing, not as the
/// placeholder: a preview says it is missing.
fn studio(
    app: App,
    held: Saved,
    project: Option<PathBuf>,
    file: Option<PathBuf>,
    cook: Option<PathBuf>,
    launcher: Launcher,
) -> Result<App, StudioError> {
    let folder = CookedFolder::default();
    let files =
        StudioFiles::open(&assets(), folder.clone()).map_err(|source| StudioError::Asset {
            path: PackSource::FILE_NAME,
            source,
        })?;
    let app = app.insert_resource(AssetServer::with_source(files, OnFailure::Nothing));
    let mut studio = Studio::new(ui(&app)?, held, file, cook, launcher, folder);
    studio.saved.project = project;
    Ok(app
        .insert_resource(studio)
        .add_frame_system(FrameStage::Ui, "studio", shell::draw))
}

/// The UI in the studio's theme, with its fonts and its white image, loaded
/// now.
fn ui(app: &App) -> Result<DebugUi, StudioError> {
    let mut server = app.world().resource_mut::<AssetServer>();
    let mut ctx = FinalizeCtx::new();
    let mut fonts = Vec::with_capacity(theme::FONTS.len());
    for (style, path) in theme::FONTS {
        let asset = |source| StudioError::Asset { path, source };
        let handle =
            Font::load_now_in(&mut server, path, Scope::Global, &mut ctx).map_err(asset)?;
        let font = server
            .get(handle)
            .cloned()
            .expect("a font `load_now_in` made is in the server");
        fonts.push((style, handle, FontMetrics::new(font)));
    }
    let atlas = theme::ATLAS;
    let asset = |source| StudioError::Asset {
        path: atlas,
        source,
    };
    let handle = server.load_now::<Atlas>(atlas, &mut ctx).map_err(asset)?;
    let atlas = server
        .get(handle)
        .cloned()
        .expect("an atlas `load_now` made is in the server");
    let pages = atlas.load_pages(&mut server, Scope::Global);
    let white = atlas
        .sprite(theme::WHITE)
        .and_then(|sprite| sprite.frame(0))
        .ok_or(StudioError::NoWhite)?;
    let texture = *pages.get(white.page()).ok_or(StudioError::NoWhite)?;
    // The middle of the white texels, off their edges.
    let uv = Rect::from_center_size(white.uv().center(), white.uv().size() * 0.5);
    let mut fonts = fonts.into_iter();
    let (_, body, metrics) = fonts
        .next()
        .expect("the body's font is the first of `FONTS`");
    let mut ui = DebugUi::new(body, metrics, texture);
    ui.set_white(texture, uv);
    for (style, font, metrics) in fonts {
        ui.set_text_font(style, font, metrics);
    }
    *ui.style_mut() = theme::style(1.0);
    Ok(ui)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, StudioError> {
        Options::parse(Args::new(args.iter().copied()))
    }

    #[test]
    fn the_command_line_takes_a_project_and_nothing_else() {
        assert_eq!(parse(&[]).expect("no options"), Options::default());
        for args in [
            &["--project", "games/field"][..],
            &["--project=games/field"],
        ] {
            assert_eq!(
                parse(args).expect("a project").project,
                Some(PathBuf::from("games/field"))
            );
        }
        assert!(matches!(
            parse(&["--project"]),
            Err(StudioError::Arguments(CoreError::MissingOptionValue { .. }))
        ));
        assert!(matches!(
            parse(&["--fps", "60"]),
            Err(StudioError::Arguments(CoreError::UnexpectedArgument { .. }))
        ));
        match parse(&["games/field"]) {
            Err(error @ StudioError::UnexpectedArgument(_)) => assert_eq!(
                error.to_string(),
                "unexpected argument `games/field`: the studio takes only `--project PATH`"
            ),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_project_is_a_folder_made_absolute() {
        let folder = env::temp_dir().join(format!("nadir-studio-project-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("a folder");
        assert_eq!(project_folder(&folder).expect("a folder"), folder);
        let file = folder.join("game.txt");
        fs::write(&file, "").expect("a file");
        assert!(
            matches!(project_folder(&file), Err(StudioError::NotAFolder(path)) if path == file)
        );
        let gone = folder.join("gone");
        match project_folder(&gone) {
            Err(StudioError::Project { path, source }) => {
                assert_eq!(path, gone);
                assert_eq!(source.kind(), io::ErrorKind::NotFound);
            }
            other => panic!("{other:?}"),
        }
        // A relative path is made absolute from the current folder.
        let relative = project_folder(Path::new(".")).expect("the current folder");
        assert!(relative.is_absolute());
        fs::remove_dir_all(&folder).expect("removed");
    }

    #[test]
    fn the_window_opens_as_the_file_left_it() {
        let held = Saved {
            window: UVec2::new(1000, 700),
            ..Saved::default()
        };
        let config = config(&held);
        assert_eq!(config.window_size, UVec2::new(1000, 700));
        assert_eq!(config.min_window_size, saved::MIN_WINDOW);
        assert_eq!(config.title, "Nadir Studio");
    }
}
