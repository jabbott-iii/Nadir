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

//! The studio's shell, in Cargobay's layout (ADR-0097): a title strip, an
//! activity bar of the pages down the left, a side panel and a bottom
//! panel of tabs beside splitters, the main area, a status bar, and the
//! command palette over them. Later tasks fill each page.
//!
//! It is one frame system, [`draw`], which drives nadir-debug's UI with the
//! frame's window events ([`UiEvents`]) and draws it into the frame's UI
//! list, in every build (ADR-0108).
//!
//! The project open is cooked by the cook as a process of its own
//! ([`Cook`]): the Assets page lists its assets by kind, the bottom
//! panel's Cook tab shows its jobs and the Problems tab the broken
//! references, and the status bar its state. The main area shows the
//! folder browser that opens a project or picks a file to import, the
//! form that imports it, and the preview of the asset picked in the list
//! ([`Preview`]), which reloads when a run of the cook ends. The Levels
//! page lists the levels of the project's LDtk projects; the one picked
//! opens in the main area in the level editor ([`Editor`]), its canvas
//! beside its inspector, which asks before its edits not saved are lost.
//! The Demo page launches the project's demo ([`Demo`]): its main area
//! says where the demo is and holds its settings and graphs, its side
//! panel lists the sessions, and the Log tab shows the session's records.

use std::env;
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nadir::assets::Scope;
use nadir::input::{UiEvent, UiEvents};
use nadir::log::{info, warn};
use nadir::prelude::*;
use nadir::render::{UiList, UiScale};
use nadir::scene::TypeRegistry;
use nadir::{Quit, ScaleFactor, UiSettings, WindowSize};
use nadir_codec::cook_report::{Run, State};
use nadir_debug::{Axis, Chord, DebugInput, DebugUi, Palette, Style, TextStyle, Ui};

use crate::browser::{Browser, Choice, Purpose};
use crate::catalog::AssetKind;
use crate::cook::{Cook, Light, Status};
use crate::demo::page::Act;
use crate::demo::{self, Demo, Launcher};
use crate::files::CookedFolder;
use crate::import;
use crate::levels::{self, Action, Editor, Loading, ProjectLevels};
use crate::preview::{Opening, Preview};
use crate::project::{self, Project};
use crate::report::Phase;
use crate::saved::{self, Saved};
use crate::theme;

/// The title strip's height, the activity bar's width and the status bar's
/// height, in UI units: Cargobay's.
pub(crate) const TITLE_HEIGHT: f32 = 40.0;
pub(crate) const ACTIVITY_WIDTH: f32 = 48.0;
pub(crate) const STATUS_HEIGHT: f32 = 24.0;
/// The side panel's share of the window's width, and its least width.
const SIDE_RATIO: f32 = 0.22;
const SIDE_MIN_WIDTH: f32 = 160.0;
/// The least width the main area keeps beside the side panel.
const MAIN_MIN_WIDTH: f32 = 240.0;
/// The main area's share of the height under the title, and its least
/// height; the bottom panel's least height.
const EDITOR_RATIO: f32 = 0.7;
const EDITOR_MIN_HEIGHT: f32 = 120.0;
const BOTTOM_MIN_HEIGHT: f32 = 80.0;
/// How far a panel's content is in from its edges.
pub(crate) const PANEL_PADDING: f32 = 12.0;
/// How wide a splitter is.
pub(crate) const SPLITTER: f32 = 8.0;
/// How large an activity bar's icon is, and a status dot.
const ICON: f32 = 20.0;
const DOT: f32 = 6.0;
/// How long, in seconds, the window keeps a size before the file is
/// written with it: a resize writes once, after it ends.
const SETTLE: f32 = 0.5;
/// The level editor's inspector's width, which fits the five tools of a
/// tile layer in a row, and the least width its canvas keeps beside it.
const INSPECTOR_WIDTH: f32 = 330.0;
const CANVAS_MIN_WIDTH: f32 = 120.0;

/// The studio's pages, each an icon of the activity bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Assets,
    Levels,
    Demo,
    Tickets,
    Settings,
}

impl Page {
    pub(crate) const ALL: [Self; 5] = [
        Self::Assets,
        Self::Levels,
        Self::Demo,
        Self::Tickets,
        Self::Settings,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Assets => "Assets",
            Self::Levels => "Levels",
            Self::Demo => "Demo",
            Self::Tickets => "Tickets",
            Self::Settings => "Settings",
        }
    }

    /// What its side panel says while it has nothing to list.
    fn empty(self) -> &'static str {
        match self {
            Self::Assets => "No assets to show yet.",
            Self::Levels => "No levels to show yet.",
            Self::Demo => "The demo is not running.",
            Self::Tickets => "No tickets yet.",
            Self::Settings => "No settings to show yet.",
        }
    }
}

/// What the user can ask of the shell: by the command palette, by a
/// shortcut, or by the activity bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// Shows a page, and the side panel if it is hidden.
    Show(Page),
    /// Opens the folder browser, to open a project.
    OpenProject,
    /// Opens the folder browser, to pick a file to import into the
    /// project's assets.
    ImportFile,
    /// Stops the cook and starts it again.
    RestartCook,
    /// Launches the project's demo, stopping the one that runs.
    LaunchDemo,
    StopDemo,
    /// Saves the level open in the level editor.
    SaveLevel,
    /// Takes the level editor's last edit back, or makes it again.
    Undo,
    Redo,
    /// Deletes the entity picked in the level editor.
    DeleteEntity,
    ToggleSidePanel,
    ToggleBottomPanel,
    Quit,
}

/// A command of the palette: its name, and its shortcut.
struct Entry {
    name: &'static str,
    command: Command,
    chord: Chord,
}

/// The palette's commands, in the order it lists them with no query.
/// Control or Super with each key; on macOS, Command is Super.
const COMMANDS: [Entry; 17] = [
    Entry {
        name: "Show Assets",
        command: Command::Show(Page::Assets),
        chord: Chord::command(Key::Digit1),
    },
    Entry {
        name: "Show Levels",
        command: Command::Show(Page::Levels),
        chord: Chord::command(Key::Digit2),
    },
    Entry {
        name: "Show Demo",
        command: Command::Show(Page::Demo),
        chord: Chord::command(Key::Digit3),
    },
    Entry {
        name: "Show Tickets",
        command: Command::Show(Page::Tickets),
        chord: Chord::command(Key::Digit4),
    },
    Entry {
        name: "Show Settings",
        command: Command::Show(Page::Settings),
        chord: Chord::command(Key::Digit5),
    },
    Entry {
        name: "Open project",
        command: Command::OpenProject,
        chord: Chord::command(Key::O),
    },
    Entry {
        name: "Import a file",
        command: Command::ImportFile,
        chord: Chord::command(Key::I),
    },
    Entry {
        name: "Restart the cook",
        command: Command::RestartCook,
        chord: Chord::command(Key::R),
    },
    Entry {
        name: "Launch the demo",
        command: Command::LaunchDemo,
        chord: Chord::key(Key::F5),
    },
    Entry {
        name: "Stop the demo",
        command: Command::StopDemo,
        chord: Chord::command(Key::F5),
    },
    Entry {
        name: "Save the level",
        command: Command::SaveLevel,
        chord: Chord::command(Key::S),
    },
    Entry {
        name: "Undo the edit",
        command: Command::Undo,
        chord: Chord::command(Key::Z),
    },
    Entry {
        name: "Redo the edit",
        command: Command::Redo,
        chord: Chord::command_shift(Key::Z),
    },
    Entry {
        name: "Delete the entity",
        command: Command::DeleteEntity,
        chord: Chord::key(Key::Delete),
    },
    Entry {
        name: "Toggle side panel",
        command: Command::ToggleSidePanel,
        chord: Chord::command(Key::B),
    },
    Entry {
        name: "Toggle bottom panel",
        command: Command::ToggleBottomPanel,
        chord: Chord::command(Key::J),
    },
    Entry {
        name: "Quit",
        command: Command::Quit,
        chord: Chord::command(Key::Q),
    },
];

/// The shortcuts that open the command palette, and close it.
const PALETTE: [Chord; 2] = [Chord::command_shift(Key::P), Chord::key(Key::F1)];

/// The bottom panel's tabs, and what each says while it is empty.
const TABS: [&str; 3] = ["Log", "Cook", "Problems"];
const EMPTY_TABS: [&str; 3] = [
    "Nothing logged yet.",
    "The cook has not run.",
    "No problems to show.",
];

/// The user's sizes of the panels, which a splitter sets: `None` for the
/// default share.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Sizes {
    pub(crate) side_width: Option<f32>,
    pub(crate) bottom_height: Option<f32>,
}

/// Where each part of the shell is, in UI units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Layout {
    pub(crate) title: Rect,
    pub(crate) activity: Rect,
    pub(crate) side: Option<Rect>,
    pub(crate) side_splitter: Option<Rect>,
    pub(crate) main: Rect,
    pub(crate) bottom_splitter: Option<Rect>,
    pub(crate) bottom: Option<Rect>,
    pub(crate) status: Rect,
}

/// Lays the shell out on a screen `screen` units large, its panels shown
/// as `saved` says, at the user's `sizes` held within each pane's least
/// size: the side panel within its least width and the main area's, the
/// bottom panel within its least height and the main area's. On a screen
/// too small for both, the side panel and the bottom panel keep theirs,
/// as far as the screen goes. Every edge is on a whole unit.
pub(crate) fn layout(screen: Vec2, saved: &Saved, sizes: Sizes) -> Layout {
    let whole = |value: f32| {
        if value.is_finite() {
            value.max(0.0).floor()
        } else {
            0.0
        }
    };
    let (width, height) = (whole(screen.x), whole(screen.y));
    let top = TITLE_HEIGHT.min(height);
    let bottom_edge = (height - STATUS_HEIGHT).max(top);
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::new(Vec2::new(x0, y0), Vec2::new(x1, y1));
    let mut left = ACTIVITY_WIDTH.min(width);
    let mut layout = Layout {
        title: rect(0.0, 0.0, width, top),
        activity: rect(0.0, top, left, bottom_edge),
        side: None,
        side_splitter: None,
        main: Rect::default(),
        bottom_splitter: None,
        bottom: None,
        status: rect(0.0, bottom_edge, width, height),
    };
    if saved.side_panel {
        let room = (width - left - SPLITTER).max(0.0);
        let wanted = sizes
            .side_width
            .filter(|width| width.is_finite())
            .unwrap_or(width * SIDE_RATIO);
        let most = (room - MAIN_MIN_WIDTH).max(SIDE_MIN_WIDTH).min(room);
        let side = wanted.floor().clamp(SIDE_MIN_WIDTH.min(room), most);
        layout.side = Some(rect(left, top, left + side, bottom_edge));
        let splitter_right = (left + side + SPLITTER).min(width);
        layout.side_splitter = Some(rect(left + side, top, splitter_right, bottom_edge));
        left = splitter_right;
    }
    let mut main_bottom = bottom_edge;
    if saved.bottom_panel {
        let column = bottom_edge - top;
        let room = (column - SPLITTER).max(0.0);
        let wanted = sizes
            .bottom_height
            .filter(|height| height.is_finite())
            .unwrap_or(column * (1.0 - EDITOR_RATIO));
        let most = (room - EDITOR_MIN_HEIGHT).max(BOTTOM_MIN_HEIGHT).min(room);
        let bottom = wanted.floor().clamp(BOTTOM_MIN_HEIGHT.min(room), most);
        let bottom_top = bottom_edge - bottom;
        layout.bottom = Some(rect(left, bottom_top, width, bottom_edge));
        main_bottom = (bottom_top - SPLITTER).max(top);
        layout.bottom_splitter = Some(rect(left, main_bottom, width, bottom_top));
    }
    layout.main = rect(left, top, width, main_bottom);
    layout
}

/// The panes a press can focus, whose bracket corners show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    Side,
    Main,
    Bottom,
}

/// What the main area shows.
pub(crate) enum View {
    /// Nothing open: a hint of what opens the palette.
    Nothing,
    /// The folder browser.
    Browse(Browser),
    /// The form that imports a file.
    Import(ImportForm),
    /// A message, until it is closed.
    Notice(&'static str),
    /// The preview of an asset of the list.
    Preview(Box<Preview>),
}

/// A file picked to import, and where in the project's assets it goes.
pub(crate) struct ImportForm {
    source: PathBuf,
    /// The place, below the `assets` folder, as typed.
    pub(crate) to: String,
    /// `to` as it was last checked, and the asset path it gives or why it
    /// cannot be imported there.
    checked: Option<(String, Result<String, String>)>,
    /// Why the last import failed.
    error: Option<String>,
}

impl ImportForm {
    /// A form for `source`, into `folder` below the assets, if one is given.
    fn new(source: PathBuf, folder: Option<&str>) -> Self {
        let name = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let to = match folder {
            Some(folder) => format!("{folder}/{name}"),
            None => name,
        };
        Self {
            source,
            to,
            checked: None,
            error: None,
        }
    }
}

/// What loses the level editor's edits not saved, which it asks about
/// first.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Leaving {
    /// Opening another level: its LDtk project's file, and its iid.
    Level(String, String),
    /// Opening another project, at its root.
    Project(PathBuf),
    /// Closing the level.
    Close,
    Quit,
}

impl Leaving {
    /// What the editor asks.
    fn question(&self) -> &'static str {
        match self {
            Self::Level(..) => "The level has edits not saved. Save them before opening the other?",
            Self::Project(_) => {
                "The level has edits not saved. Save them before opening the other project?"
            }
            Self::Close => "The level has edits not saved. Save them before closing it?",
            Self::Quit => "The level has edits not saved. Save them before quitting?",
        }
    }
}

/// What the user did in the main area's view, or in the asset list.
enum Pick {
    /// An asset of the list, of its kind, at its path, to preview.
    Asset(AssetKind, String),
    /// A level of the list: its LDtk project's file, and its iid.
    Level(String, String),
    /// What the level editor's inspector asked.
    Editor(Action),
    Browser(Choice),
    /// A file was imported, at this asset path.
    Imported(String),
    /// What the Demo page asked.
    Demo(Act),
    /// Back from the import form to the browser.
    ChooseAnother,
    /// The view closes.
    Close,
}

/// What the studio uses of the engine each frame: the asset server, which
/// reads the project's cooked files below `.project/` (ADR-0110), the
/// mixer, and the registry of the engine's components.
pub(crate) struct Engine<'a> {
    pub(crate) server: &'a mut AssetServer,
    pub(crate) audio: &'a Audio,
    pub(crate) registry: Option<&'a TypeRegistry>,
    /// The time since the last frame.
    pub(crate) dt: Duration,
}

/// The studio's state: a resource, which [`draw`] runs each frame.
pub(crate) struct Studio {
    ui: DebugUi,
    input: DebugInput,
    pub(crate) page: Page,
    /// The bottom panel's tab shown.
    pub(crate) tab: usize,
    pub(crate) sizes: Sizes,
    focused: Pane,
    pub(crate) palette: Palette,
    /// What the studio keeps across runs as it is now, and as the file
    /// last held it.
    pub(crate) saved: Saved,
    written: Saved,
    /// The file, unless the studio does not write it: in a test, or once
    /// writing it failed.
    file: Option<PathBuf>,
    /// How long the window has kept its size, in seconds.
    steady: f32,
    /// The commands asked for this frame.
    pending: Vec<Command>,
    /// The cook of the project open.
    pub(crate) cook: Cook,
    /// The demo of the project open, and its sessions.
    pub(crate) demo: Demo,
    /// What the main area shows.
    pub(crate) view: View,
    /// What the user did in it this frame.
    picked: Option<Pick>,
    /// The folder the last file imported came from, and the folder below
    /// the assets it went to, in this run.
    import_from: Option<PathBuf>,
    import_to: Option<String>,
    /// The folder the asset server reads the project's cooked files from.
    files: CookedFolder,
    /// The main area's view changed: the next frame shows it from its top.
    top: bool,
    /// The level open in the level editor, which the Levels page shows in
    /// the main area while it has no other view open.
    pub(crate) editor: Option<Box<Editor>>,
    /// The cook's run the editor's images and prefabs were loaded after.
    editor_run: u64,
    /// Why the level picked last did not open.
    level_error: Option<String>,
    /// What the user asked that loses the editor's edits, while the editor
    /// asks about them.
    leaving: Option<Leaving>,
    /// The levels of the project's LDtk projects, which the Levels page
    /// lists, and the cook's run they were read after.
    pub(crate) levels: Vec<ProjectLevels>,
    levels_run: Option<u64>,
}

impl Studio {
    /// The studio drawn by `ui`, as `saved` left it, which it writes to
    /// `file` when it changes, cooking its projects with the program
    /// `cook`, if it is given, finding their demos as `launcher` says, and
    /// reading their cooked files from the folder that `files` names.
    pub(crate) fn new(
        ui: DebugUi,
        saved: Saved,
        file: Option<PathBuf>,
        cook: Option<PathBuf>,
        launcher: Launcher,
        files: CookedFolder,
    ) -> Self {
        Self {
            ui,
            input: DebugInput::new(),
            page: Page::Assets,
            tab: 0,
            sizes: Sizes::default(),
            focused: Pane::Main,
            palette: Palette::new(),
            written: saved.clone(),
            saved,
            file,
            steady: 0.0,
            pending: Vec::with_capacity(4),
            cook: Cook::new(cook),
            demo: Demo::new(launcher),
            view: View::Nothing,
            picked: None,
            import_from: None,
            import_to: None,
            files,
            top: false,
            editor: None,
            editor_run: 0,
            level_error: None,
            leaving: None,
            levels: Vec::new(),
            levels_run: None,
        }
    }

    /// Cooks the project open, taking in what the cook reported, and what
    /// its demo sent: when another project opens, the asset server reads
    /// its cooked files, the preview closes, and the demo stops; when a run
    /// of the cook ends, the preview opens again on its output.
    fn follow_project(&mut self, engine: &mut Engine<'_>) {
        if self.cook.follow(self.saved.project.as_deref()) {
            self.files.set(self.cook.project().map(Project::cooked));
            self.replace_view(View::Nothing, engine);
            self.close_level(engine);
            self.levels.clear();
            self.levels_run = None;
            self.level_error = None;
        }
        self.cook.poll();
        self.demo.follow(self.cook.project().map(Project::root));
        self.demo.poll();
        self.follow_levels(engine);
        if let View::Preview(preview) = &self.view
            && preview.run != self.cook.runs
        {
            let (kind, path) = (preview.kind, preview.path.clone());
            // The same asset, from the new run's files, stays where it was
            // scrolled to.
            let top = self.top;
            self.open_preview(kind, &path, engine);
            self.top = top;
        }
    }

    /// Takes in a run of the cook that ended for the Levels page: lists
    /// the levels again, while the page is shown, and loads the editor's
    /// images and prefabs from the run's files. A level whose files
    /// changed on disk is read again, or, with edits not saved, the editor
    /// offers to.
    fn follow_levels(&mut self, engine: &mut Engine<'_>) {
        let Some(project) = self.cook.project() else {
            return;
        };
        if self.page == Page::Levels && self.levels_run != Some(self.cook.runs) {
            self.levels = levels::list(&project.assets(), &self.cook.catalog);
            self.levels_run = Some(self.cook.runs);
        }
        let Some(editor) = &mut self.editor else {
            return;
        };
        if self.editor_run == self.cook.runs {
            return;
        }
        self.editor_run = self.cook.runs;
        if editor.changed_on_disk() {
            if editor.is_dirty() {
                editor.stale = true;
                editor.message = Some(levels::Message {
                    text: "Its file changed on disk: save is refused until it is reloaded, which \
                           loses the edits."
                        .to_string(),
                    error: true,
                });
            } else {
                // The editor says why, if it cannot be.
                let _ = editor.reload();
            }
        }
        let cooked = project.cooked();
        editor.load(&mut Loading {
            catalog: &self.cook.catalog,
            server: engine.server,
            cooked: &cooked,
        });
    }

    /// Opens the level `iid` of the LDtk project `path` in the level
    /// editor, closing the one open; or says why it cannot be.
    fn open_level(&mut self, path: &str, iid: &str, engine: &mut Engine<'_>) {
        self.close_level(engine);
        let Some(project) = self.cook.project() else {
            return;
        };
        match Editor::open(&project.assets(), path, iid) {
            Ok(mut editor) => {
                let cooked = project.cooked();
                editor.load(&mut Loading {
                    catalog: &self.cook.catalog,
                    server: engine.server,
                    cooked: &cooked,
                });
                self.editor = Some(Box::new(editor));
                self.editor_run = self.cook.runs;
                self.level_error = None;
                info!("studio: opened the level `{iid}` of `{path}`");
            }
            Err(why) => self.level_error = Some(format!("The level cannot be opened: {why}")),
        }
        self.replace_view(View::Nothing, engine);
    }

    /// Closes the level editor, losing its edits not saved, and lets go of
    /// what it loaded.
    fn close_level(&mut self, engine: &mut Engine<'_>) {
        self.leaving = None;
        if self.editor.take().is_some() {
            engine.server.unload_scope(Scope::Level);
        }
    }

    /// Does what the user asked that loses the editor's edits; whether it
    /// was to quit.
    fn leave(&mut self, leaving: Leaving, engine: &mut Engine<'_>) -> bool {
        self.leaving = None;
        match leaving {
            Leaving::Level(path, iid) => self.open_level(&path, &iid, engine),
            Leaving::Project(root) => {
                self.close_level(engine);
                self.saved.project = Some(root);
                self.page = Page::Assets;
                self.replace_view(View::Nothing, engine);
            }
            Leaving::Close => self.close_level(engine),
            Leaving::Quit => return true,
        }
        false
    }

    /// Does what the user asked that loses the editor's edits, or, if it
    /// has edits not saved, asks about them first on the Levels page;
    /// whether it was to quit.
    fn leave_or_ask(&mut self, leaving: Leaving, engine: &mut Engine<'_>) -> bool {
        if self.editor.as_ref().is_some_and(|editor| editor.is_dirty()) {
            self.leaving = Some(leaving);
            self.page = Page::Levels;
            self.saved.side_panel = true;
            if !matches!(self.view, View::Nothing | View::Preview(_)) {
                self.replace_view(View::Nothing, engine);
            }
            false
        } else {
            self.leave(leaving, engine)
        }
    }

    /// Shows `view` in the main area, from its top. A preview shown before
    /// stops what it plays, and lets go of what it loaded.
    fn replace_view(&mut self, view: View, engine: &mut Engine<'_>) {
        self.top = true;
        let before = std::mem::replace(&mut self.view, view);
        if let View::Preview(mut preview) = before {
            preview.stop(engine.audio);
            engine.server.unload_scope(Scope::Transient);
        }
    }

    /// Shows the preview of the asset of `kind` at `path`, if the list
    /// has it, from the last run's output; or else nothing.
    fn open_preview(&mut self, kind: AssetKind, path: &str, engine: &mut Engine<'_>) {
        self.replace_view(View::Nothing, engine);
        let (Some(project), Some(asset)) =
            (self.cook.project(), self.cook.catalog.find(kind, path))
        else {
            return;
        };
        let mut opening = Opening {
            project,
            server: engine.server,
            registry: engine.registry,
        };
        let preview = Preview::open(kind, asset, self.cook.runs, &mut opening);
        self.view = View::Preview(Box::new(preview));
    }

    /// Notes the window's size, `size` physical pixels at `factor` of them
    /// a logical one, `dt` seconds after the last frame.
    fn follow_window(&mut self, size: UVec2, factor: f32, dt: f32) {
        if size.x == 0 || size.y == 0 || !(factor.is_finite() && factor > 0.0) {
            return;
        }
        let logical = |side: u32| (side as f32 / factor).round() as u32;
        let window = UVec2::new(logical(size.x), logical(size.y));
        if window == self.saved.window {
            self.steady += dt.max(0.0);
        } else {
            self.saved.window = window;
            self.steady = 0.0;
        }
    }

    /// Draws the shell on an output of `size` pixels into `out`, and notes
    /// the commands asked for.
    fn show(&mut self, size: UVec2, out: &mut UiList, engine: &Engine<'_>) {
        let Self {
            ui,
            input,
            page,
            tab,
            sizes,
            focused,
            palette,
            saved,
            pending,
            cook,
            demo,
            view,
            picked,
            top,
            editor,
            leaving,
            levels,
            level_error,
            ..
        } = self;
        let style = *ui.style();
        // A text field with the keyboard takes Delete, and the edits'
        // shortcuts are not its.
        let typing = ui.wants_keyboard();
        let mut frame = ui.frame(input, size, size);
        let layout = layout(frame.screen(), saved, *sizes);
        if PALETTE.iter().any(|&chord| frame.chord(chord)) {
            if palette.is_open() {
                palette.close();
            } else {
                palette.open();
            }
        } else if !palette.is_open() {
            for entry in &COMMANDS {
                let editing = matches!(
                    entry.command,
                    Command::Undo | Command::Redo | Command::DeleteEntity
                );
                if frame.chord(entry.chord) && !(editing && typing) {
                    pending.push(entry.command);
                }
            }
        }
        let project = saved.project.as_deref();
        frame.area("Title", layout.title, 0.0, |ui| {
            title_strip(ui, &style, project);
        });
        frame.area("Activity", layout.activity, 0.0, |ui| {
            activity_bar(ui, &style, *page, saved.side_panel, pending);
        });
        if let Some(rect) = layout.side {
            let shown = match view {
                View::Preview(preview) => Some((preview.kind, preview.path.as_str())),
                _ => None,
            };
            let open = editor
                .as_deref()
                .map(|editor| (editor.path.as_str(), editor.iid.as_str()));
            let list = LevelList {
                levels,
                open,
                error: level_error.as_deref(),
            };
            let side = Side {
                page: *page,
                project,
                cook,
                demo,
            };
            frame.area("Side", rect, PANEL_PADDING, |ui| {
                if let Some(asset) = side_panel(ui, &style, &side, shown, &list) {
                    *picked = Some(asset);
                }
                focus(ui, &style, Pane::Side, focused);
            });
        }
        let inset = match view {
            View::Nothing if *page != Page::Demo => 0.0,
            _ => PANEL_PADDING,
        };
        if std::mem::take(top) {
            frame.scroll_area_to_top("Main");
        }
        let editing = match editor {
            Some(editor)
                if *page == Page::Levels && matches!(view, View::Nothing | View::Preview(_)) =>
            {
                Some(editor)
            }
            _ => None,
        };
        if let Some(editor) = editing {
            let main = layout.main;
            let width = INSPECTOR_WIDTH.min((main.width() - CANVAS_MIN_WIDTH).max(0.0));
            let split = (main.max.x - width).floor();
            let canvas = Rect::new(main.min, Vec2::new(split, main.max.y));
            let inspector = Rect::new(Vec2::new(split, main.min.y), main.max);
            frame.area("Canvas", canvas, 0.0, |ui| {
                if levels::canvas::show(editor, ui, &style) {
                    *focused = Pane::Main;
                }
            });
            let question = leaving.as_ref().map(Leaving::question);
            frame.area("Inspector", inspector, PANEL_PADDING, |ui| {
                if let Some(action) = levels::inspector::show(editor, ui, &style, question) {
                    *picked = Some(Pick::Editor(action));
                }
                let left = ui.bounds().min.x - PANEL_PADDING;
                let (top, bottom) = (inspector.min.y, inspector.max.y - 1.0);
                ui.paint_line(Vec2::new(left, top), Vec2::new(left, bottom), style.line);
                focus(ui, &style, Pane::Main, focused);
            });
        } else {
            frame.area("Main", layout.main, inset, |ui| {
                let main = match view {
                    View::Nothing if *page == Page::Demo => {
                        demo::page::main(ui, &style, demo).map(Pick::Demo)
                    }
                    View::Nothing => {
                        main_area(ui, &style);
                        None
                    }
                    View::Browse(browser) => browser.show(ui, &style).map(Pick::Browser),
                    View::Import(form) => {
                        let assets = cook.project().map(Project::assets);
                        import_form(ui, &style, form, assets.as_deref())
                    }
                    View::Notice(text) => notice(ui, &style, text),
                    View::Preview(preview) => {
                        preview.show(ui, &style, engine.server, engine.audio, engine.dt);
                        None
                    }
                };
                // A pick in the list keeps its place over the main area's.
                if picked.is_none() {
                    *picked = main;
                }
                focus(ui, &style, Pane::Main, focused);
            });
        }
        if let Some(rect) = layout.bottom {
            frame.area("Bottom", rect, 0.0, |ui| {
                bottom_panel(ui, &style, tab, cook, demo);
                focus(ui, &style, Pane::Bottom, focused);
            });
        }
        frame.area("Status", layout.status, 0.0, |ui| {
            status_bar(ui, &style, project, cook.light(), demo.light());
        });
        // After the panes they divide, so that they take the presses over
        // them.
        if let (Some(rect), Some(side)) = (layout.side_splitter, layout.side) {
            let moved = frame.splitter("Side splitter", rect, Axis::X).moved;
            if moved != 0.0 {
                sizes.side_width = Some(side.width() + moved);
            }
        }
        if let (Some(rect), Some(bottom)) = (layout.bottom_splitter, layout.bottom) {
            let moved = frame.splitter("Bottom splitter", rect, Axis::Y).moved;
            if moved != 0.0 {
                sizes.bottom_height = Some(bottom.height() - moved);
            }
        }
        let names = COMMANDS.map(|entry| entry.name);
        if let Some(entry) = frame
            .palette(palette, &names)
            .and_then(|index| COMMANDS.get(index))
        {
            pending.push(entry.command);
        }
        frame.finish(out);
    }

    /// Carries out the commands asked for, and what the user did in the
    /// main area and the asset list; whether one was to quit.
    fn apply(&mut self, engine: &mut Engine<'_>) -> bool {
        let mut quit = false;
        let commands = std::mem::take(&mut self.pending);
        for &command in &commands {
            match command {
                Command::Show(page) => {
                    self.page = page;
                    self.saved.side_panel = true;
                }
                Command::OpenProject => {
                    let start = self
                        .saved
                        .project
                        .as_deref()
                        .and_then(Path::parent)
                        .map_or_else(here, Path::to_path_buf);
                    let browser = Browser::new(Purpose::Project, &start);
                    self.replace_view(View::Browse(browser), engine);
                }
                Command::ImportFile => self.browse_files(engine),
                Command::RestartCook => self.cook.restart(),
                Command::LaunchDemo => self.demo.launch(),
                Command::StopDemo => self.demo.stop(),
                Command::SaveLevel | Command::Undo | Command::Redo | Command::DeleteEntity => {
                    self.edit_level(command);
                }
                Command::ToggleSidePanel => self.saved.side_panel = !self.saved.side_panel,
                Command::ToggleBottomPanel => {
                    self.saved.bottom_panel = !self.saved.bottom_panel;
                }
                Command::Quit => quit |= self.leave_or_ask(Leaving::Quit, engine),
            }
        }
        // The buffer is kept, so that a frame allocates none.
        self.pending = commands;
        self.pending.clear();
        match self.picked.take() {
            None => {}
            Some(Pick::Asset(kind, path)) => self.open_preview(kind, &path, engine),
            Some(Pick::Level(path, iid)) => {
                let open = self
                    .editor
                    .as_ref()
                    .is_some_and(|editor| editor.path == path && editor.iid == iid);
                if !open {
                    quit |= self.leave_or_ask(Leaving::Level(path, iid), engine);
                }
            }
            Some(Pick::Editor(action)) => quit |= self.answer(action, engine),
            Some(Pick::Browser(Choice::Project(root))) => {
                self.replace_view(View::Nothing, engine);
                quit |= self.leave_or_ask(Leaving::Project(root), engine);
            }
            Some(Pick::Browser(Choice::File(source))) => {
                self.import_from = source.parent().map(Path::to_path_buf);
                let form = ImportForm::new(source, self.import_to.as_deref());
                self.replace_view(View::Import(form), engine);
            }
            Some(Pick::ChooseAnother) => self.browse_files(engine),
            Some(Pick::Imported(path)) => {
                info!("studio: imported `{path}` into the project's assets");
                self.import_to = path.rsplit_once('/').map(|(folder, _)| folder.to_string());
                self.replace_view(View::Nothing, engine);
            }
            Some(Pick::Demo(Act::Launch)) => self.demo.launch(),
            Some(Pick::Demo(Act::Stop)) => self.demo.stop(),
            Some(Pick::Demo(Act::Open(name))) => self.demo.open(name.as_deref()),
            Some(Pick::Browser(Choice::Cancel) | Pick::Close) => {
                self.replace_view(View::Nothing, engine);
            }
        }
        quit
    }

    /// Carries out a command of the level editor's, on the Levels page
    /// while it shows the editor.
    fn edit_level(&mut self, command: Command) {
        let shown = matches!(self.view, View::Nothing | View::Preview(_));
        let Some(editor) = self
            .editor
            .as_mut()
            .filter(|_| self.page == Page::Levels && shown)
        else {
            return;
        };
        match command {
            Command::SaveLevel => {
                // The editor says why, if it was not saved.
                let _ = editor.save();
            }
            Command::Undo => editor.undo(),
            Command::Redo => editor.redo(),
            Command::DeleteEntity => editor.delete_selected(),
            _ => {}
        }
    }

    /// Carries out what the inspector asked; whether it was to quit.
    fn answer(&mut self, action: Action, engine: &mut Engine<'_>) -> bool {
        match action {
            Action::Close => self.leave_or_ask(Leaving::Close, engine),
            Action::Stay => {
                self.leaving = None;
                false
            }
            Action::Discard => match self.leaving.take() {
                Some(leaving) => self.leave(leaving, engine),
                None => false,
            },
            Action::SaveAndGo => {
                let saved = self
                    .editor
                    .as_mut()
                    .is_some_and(|editor| editor.save().is_ok());
                match self.leaving.take() {
                    Some(leaving) if saved => self.leave(leaving, engine),
                    // Not saved: the editor says why, and asks again.
                    leaving => {
                        self.leaving = leaving;
                        false
                    }
                }
            }
        }
    }

    /// Opens the folder browser to pick a file to import: where the last
    /// came from, or the project's root; or, with no project to import
    /// into, says so.
    fn browse_files(&mut self, engine: &mut Engine<'_>) {
        let view = match self.cook.project() {
            Some(project) if project::has_assets(project.root()) => {
                let start = self
                    .import_from
                    .clone()
                    .unwrap_or_else(|| project.root().to_path_buf());
                View::Browse(Browser::new(Purpose::File, &start))
            }
            _ => View::Notice(
                "Open a project with an `assets` folder first, to import a file into it.",
            ),
        };
        self.replace_view(view, engine);
    }

    /// Writes the file if what it keeps changed: at once for the panels and
    /// the project, and for the window's size once it has settled.
    fn persist(&mut self) {
        let Some(file) = &self.file else {
            return;
        };
        if self.saved == self.written {
            return;
        }
        let only_the_window = Saved {
            window: self.written.window,
            ..self.saved.clone()
        } == self.written;
        if only_the_window && self.steady < SETTLE {
            return;
        }
        match saved::write(file, &self.saved) {
            Ok(()) => self.written = self.saved.clone(),
            Err(error) => {
                warn!(
                    "the studio's file `{}` cannot be written: {error}; the studio will not try again \
                     in this run",
                    file.display()
                );
                self.file = None;
            }
        }
    }
}

/// The current folder, or `.` if it cannot be learned.
fn here() -> PathBuf {
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// The studio's frame system: runs the cook on the project open and takes
/// in its report, feeds the frame's window events to the UI, draws the
/// shell into the frame's UI list over the theme's background, carries out
/// the commands asked for, and writes the studio's file when what it keeps
/// changed. On a quit, it stops the cook, the demo and the preview's
/// sound.
pub(crate) fn draw(world: &World, time: &Frame) {
    let mut studio = world.resource_mut::<Studio>();
    let studio = &mut *studio;
    let mut server = world.resource_mut::<AssetServer>();
    let audio = world.resource::<Audio>();
    let registry = world
        .contains_resource::<TypeRegistry>()
        .then(|| world.resource::<TypeRegistry>());
    let mut engine = Engine {
        server: &mut server,
        audio: &audio,
        registry: registry.as_deref(),
        dt: Duration::try_from_secs_f32(time.dt).unwrap_or_default(),
    };
    studio.follow_project(&mut engine);
    for &event in world.resource::<UiEvents>().events() {
        feed(&mut studio.input, event);
    }
    let size = world.resource::<WindowSize>().0;
    let factor = world.resource::<ScaleFactor>().0;
    let scale = world.resource::<UiSettings>().scale.unwrap_or(factor);
    studio.ui.style_mut().scale = UiScale::Free(scale);
    studio.follow_window(size, factor, time.dt);
    {
        let mut out = world.resource_mut::<RenderFrame>();
        out.clear = theme::BG;
        studio.show(size, &mut out.ui, &engine);
    }
    if studio.apply(&mut engine) {
        studio.cook.stop();
        studio.demo.stop();
        studio.replace_view(View::Nothing, &mut engine);
        studio.close_level(&mut engine);
        world.resource_mut::<Quit>().request();
    }
    studio.persist();
}

/// Gives the UI a window event.
fn feed(input: &mut DebugInput, event: UiEvent) {
    match event {
        UiEvent::PointerMoved(at) => input.pointer_moved(at),
        UiEvent::Button { button, pressed } => input.button(button, pressed),
        UiEvent::Wheel(lines) => input.wheel(lines),
        UiEvent::Key {
            key,
            pressed,
            repeat,
        } => input.key(key, pressed, repeat),
        UiEvent::Text(character) => input.text(character.encode_utf8(&mut [0; 4])),
        UiEvent::FocusLost => input.focus_lost(),
    }
}

/// The top of a line `line` high centered in `rect`, on a whole unit.
pub(crate) fn centered(rect: Rect, line: f32) -> f32 {
    (rect.min.y + (rect.height() - line) * 0.5).floor()
}

/// The title strip: the studio's name, the project's, and a rule in the
/// accent along its bottom, over its wash.
fn title_strip(ui: &mut Ui<'_>, style: &Style, project: Option<&Path>) {
    let rect = ui.bounds();
    ui.paint_rect(rect, theme::RAISED);
    let (left, right, bottom) = (rect.min.x, rect.max.x, rect.max.y);
    ui.paint_rect(
        Rect::new(
            Vec2::new(left, bottom - 3.0),
            Vec2::new(right, bottom - 1.0),
        ),
        theme::TEAL_WASH,
    );
    ui.paint_rect(
        Rect::new(Vec2::new(left, bottom - 1.0), rect.max),
        style.accent,
    );
    let mut x = left + 16.0;
    let y = centered(rect, ui.line_height(TextStyle::Label));
    x += ui.paint_text(
        Vec2::new(x, y),
        TextStyle::Label,
        style.text,
        "Nadir Studio",
    ) + 16.0;
    ui.paint_rect(
        Rect::new(
            Vec2::new(x, rect.min.y + 12.0),
            Vec2::new(x + 1.0, bottom - 12.0),
        ),
        style.line_strong,
    );
    x += 16.0;
    let y = centered(rect, ui.line_height(TextStyle::Body));
    match project.and_then(Path::file_name) {
        Some(name) => ui.paint_text(
            Vec2::new(x, y),
            TextStyle::Body,
            style.text_secondary,
            name.display(),
        ),
        None => ui.paint_text(
            Vec2::new(x, y),
            TextStyle::Body,
            style.text_muted,
            "No project open",
        ),
    };
}

/// The activity bar: an icon for each page, with its name as a tooltip. A
/// click shows its page, or, on the page shown, toggles the side panel.
fn activity_bar(
    ui: &mut Ui<'_>,
    style: &Style,
    page: Page,
    side_panel: bool,
    pending: &mut Vec<Command>,
) {
    let rect = ui.bounds();
    ui.paint_rect(rect, theme::RAISED);
    ui.paint_rect(
        Rect::new(Vec2::new(rect.max.x - 1.0, rect.min.y), rect.max),
        style.line,
    );
    for (index, each) in Page::ALL.into_iter().enumerate() {
        let cell = Rect::from_min_size(
            Vec2::new(rect.min.x, rect.min.y + index as f32 * ACTIVITY_WIDTH),
            Vec2::splat(ACTIVITY_WIDTH),
        );
        let response = ui.hit(each.name(), cell);
        ui.tooltip(each.name());
        let shown = each == page;
        if response.hovered {
            ui.paint_rect(cell, style.row_hover);
        }
        if shown {
            ui.paint_rect(
                Rect::from_min_size(cell.min, Vec2::new(2.0, cell.height())),
                style.accent,
            );
        }
        let color = if shown {
            style.accent
        } else if response.hovered {
            style.text_hot
        } else {
            style.text_secondary
        };
        icon(
            ui,
            each,
            (cell.center() - Vec2::splat(ICON * 0.5)).floor(),
            color,
        );
        if response.clicked {
            pending.push(if shown && side_panel {
                Command::ToggleSidePanel
            } else {
                Command::Show(each)
            });
        }
    }
}

/// A page's icon, outlined in a box `ICON` square from `at`.
fn icon(ui: &mut Ui<'_>, page: Page, at: Vec2, color: Color) {
    let rect = |x: f32, y: f32, width: f32, height: f32| {
        Rect::from_min_size(at + Vec2::new(x, y), Vec2::new(width, height))
    };
    match page {
        // Four tiles.
        Page::Assets => {
            for (x, y) in [(1.0, 1.0), (11.0, 1.0), (1.0, 11.0), (11.0, 11.0)] {
                ui.paint_outline(rect(x, y, 8.0, 8.0), color);
            }
        }
        // Three layers of a map.
        Page::Levels => {
            for y in [2.0, 8.0, 14.0] {
                ui.paint_outline(rect(1.0, y, 18.0, 5.0), color);
            }
        }
        // Play.
        Page::Demo => {
            let (top, bottom, tip) = (
                at + Vec2::new(5.0, 2.0),
                at + Vec2::new(5.0, 18.0),
                at + Vec2::new(17.0, 10.0),
            );
            ui.paint_line(top, bottom, color);
            ui.paint_line(top, tip, color);
            ui.paint_line(bottom, tip, color);
        }
        // A ticket, its stub torn along a dashed line.
        Page::Tickets => {
            ui.paint_outline(rect(1.0, 4.0, 18.0, 12.0), color);
            for y in [6.0, 9.0, 12.0] {
                ui.paint_rect(rect(13.0, y, 1.0, 2.0), color);
            }
        }
        // Three sliders.
        Page::Settings => {
            for (y, knob) in [(4.0, 5.0), (10.0, 13.0), (16.0, 8.0)] {
                ui.paint_rect(rect(1.0, y, 18.0, 1.0), color);
                ui.paint_rect(rect(knob - 2.0, y - 2.0, 4.0, 5.0), color);
            }
        }
    }
}

/// What the Levels page lists: the levels, the one open in the editor, by
/// its project's file and its iid, and why the last picked did not open.
struct LevelList<'a> {
    levels: &'a [ProjectLevels],
    open: Option<(&'a str, &'a str)>,
    error: Option<&'a str>,
}

/// What the side panel shows of: the page, the project, its cook and its
/// demo.
struct Side<'a> {
    page: Page,
    project: Option<&'a Path>,
    cook: &'a Cook,
    demo: &'a Demo,
}

/// The side panel: the page's title, the project, and what the page lists:
/// on the Assets page, the project's assets by kind, `shown`'s row marked;
/// on the Levels page, `list`'s levels; on the Demo page, the sessions. The
/// asset clicked, to preview, the level, to edit, or the session, to show.
fn side_panel(
    ui: &mut Ui<'_>,
    style: &Style,
    side: &Side<'_>,
    shown: Option<(AssetKind, &str)>,
    list: &LevelList<'_>,
) -> Option<Pick> {
    let Side {
        page,
        project,
        cook,
        demo,
    } = *side;
    ui.paint_rect(ui.bounds(), theme::PANEL);
    ui.heading(page.name());
    ui.eyebrow("Project");
    match project {
        Some(path) => mono_line(ui, style.text_secondary, path.display()),
        None => mono_line(ui, style.text_muted, "none"),
    }
    ui.space(None, 0.0);
    if page == Page::Demo {
        return demo::page::sessions(ui, style, demo).map(Pick::Demo);
    }
    if !matches!(page, Page::Assets | Page::Levels) {
        ui.label_colored(style.text_muted, page.empty());
        return None;
    }
    if cook.catalog.is_empty() {
        let empty = match cook.status {
            // Short enough for the panel at its least width: the Cook tab
            // says more.
            Status::NoAssets => "No assets folder here.",
            Status::NotStarted(_) => "The cook has not run.",
            Status::Started if cook.report.last.is_none() => "Listing the assets.",
            Status::NoProject | Status::Started => page.empty(),
        };
        ui.label_colored(style.text_muted, empty);
        return None;
    }
    if page == Page::Levels {
        return level_list(ui, style, list);
    }
    let mut picked = None;
    for (kind, assets) in cook.catalog.groups() {
        ui.eyebrow(format_args!("{} ({})", kind.name(), assets.len()));
        ui.with_id(kind.name(), |ui| {
            for (index, asset) in assets.iter().enumerate() {
                let row = ui.space(None, ui.row_height());
                if !row.intersects(ui.bounds()) {
                    continue;
                }
                let hit = ui.hit(format_args!("##asset {index}"), row);
                if hit.clicked {
                    picked = Some(Pick::Asset(*kind, asset.path.clone()));
                }
                if shown == Some((*kind, asset.path.as_str())) {
                    ui.paint_rect(row, style.row_selected);
                } else if hit.hovered {
                    ui.paint_rect(row, style.row_hover);
                }
                let color = match asset.state {
                    Some(State::Failed) => style.error,
                    Some(State::Stale) => style.busy,
                    _ if *kind == AssetKind::NotCooked => style.text_muted,
                    _ => style.text_secondary,
                };
                let y = centered(row, ui.line_height(TextStyle::Mono));
                ui.paint_text(Vec2::new(row.min.x, y), TextStyle::Mono, color, &asset.path);
                if let Some(reason) = &asset.reason {
                    ui.tooltip(reason);
                }
            }
        });
    }
    picked
}

/// The Levels page's list: each LDtk project's levels, the one open
/// marked; the level clicked.
fn level_list(ui: &mut Ui<'_>, style: &Style, list: &LevelList<'_>) -> Option<Pick> {
    if let Some(error) = list.error {
        levels::inspector::wrapped(ui, style.error, error);
    }
    if list.levels.is_empty() {
        ui.label_colored(style.text_muted, "No LDtk projects in the assets.");
        return None;
    }
    let mut picked = None;
    for (project, each) in list.levels.iter().enumerate() {
        ui.eyebrow(format_args!("Project {}", project + 1));
        mono_line(ui, style.text_secondary, &each.path);
        let entries = match &each.levels {
            Ok(entries) => entries,
            Err(why) => {
                levels::inspector::wrapped(ui, style.error, why);
                continue;
            }
        };
        ui.with_id(project, |ui| {
            for (index, level) in entries.iter().enumerate() {
                let row = ui.space(None, ui.row_height());
                if !row.intersects(ui.bounds()) {
                    continue;
                }
                let hit = ui.hit(format_args!("##level {index}"), row);
                if hit.clicked {
                    picked = Some(Pick::Level(each.path.clone(), level.iid.clone()));
                }
                if list.open == Some((each.path.as_str(), level.iid.as_str())) {
                    ui.paint_rect(row, style.row_selected);
                } else if hit.hovered {
                    ui.paint_rect(row, style.row_hover);
                }
                let y = centered(row, ui.line_height(TextStyle::Body));
                ui.paint_text(
                    Vec2::new(row.min.x + style.indent, y),
                    TextStyle::Body,
                    style.text,
                    &level.name,
                );
            }
        });
    }
    picked
}

/// The main area, with nothing open: what opens the command palette, in
/// its middle.
fn main_area(ui: &mut Ui<'_>, style: &Style) {
    const EYEBROW: &str = "Nothing open";
    const HINT: &str = "Ctrl+Shift+P or F1 opens the command palette";
    let rect = ui.bounds();
    let eyebrow = ui.line_height(TextStyle::Eyebrow);
    let body = ui.line_height(TextStyle::Body);
    let top = (rect.center().y - (eyebrow + 4.0 + body) * 0.5).floor();
    let width = ui.text_width(TextStyle::Eyebrow, EYEBROW);
    let x = (rect.center().x - width * 0.5).floor();
    ui.paint_text(
        Vec2::new(x, top),
        TextStyle::Eyebrow,
        style.text_muted,
        EYEBROW,
    );
    let width = ui.text_width(TextStyle::Body, HINT);
    let x = (rect.center().x - width * 0.5).floor();
    ui.paint_text(
        Vec2::new(x, top + eyebrow + 4.0),
        TextStyle::Body,
        style.text_secondary,
        HINT,
    );
}

/// The form that imports a file: the file, where in the project's assets
/// it goes, checked as it is typed, and the buttons that import it, choose
/// another, or close the form. `assets` is the project's `assets` folder.
fn import_form(
    ui: &mut Ui<'_>,
    style: &Style,
    form: &mut ImportForm,
    assets: Option<&Path>,
) -> Option<Pick> {
    let mut pick = None;
    ui.heading("Import a file");
    ui.eyebrow("File");
    mono_line(ui, style.text_secondary, form.source.display());
    ui.eyebrow("Into the project's assets folder, at");
    ui.text_input("##to", &mut form.to);
    let checked = match assets {
        None => Err(import::ImportError::NoAssets.to_string()),
        Some(assets) => {
            // Checked again only when it changes: it reads the folders.
            if form.checked.as_ref().is_none_or(|(to, _)| *to != form.to) {
                let result = import::destination(assets, &form.to)
                    .map(|path| path.as_str().to_string())
                    .map_err(|error| error.to_string());
                form.checked = Some((form.to.clone(), result));
            }
            form.checked
                .as_ref()
                .map_or_else(|| Err(String::new()), |(_, result)| result.clone())
        }
    };
    match &checked {
        Ok(path) => mono_line(ui, style.text_muted, format_args!("assets/{path}")),
        Err(why) => ui.label_colored(style.error, why),
    }
    if let Some(error) = &form.error {
        ui.label_colored(style.error, format_args!("The import failed: {error}"));
    }
    ui.horizontal(|ui| {
        if let (Ok(_), Some(assets)) = (&checked, assets)
            && ui.button("Import").clicked
        {
            match import::import(&form.source, assets, &form.to) {
                Ok(path) => pick = Some(Pick::Imported(path.as_str().to_string())),
                Err(error) => {
                    form.error = Some(error.to_string());
                    form.checked = None;
                }
            }
        }
        if ui.button("Choose another").clicked {
            pick = Some(Pick::ChooseAnother);
        }
        if ui.button("Cancel").clicked {
            pick = Some(Pick::Close);
        }
    });
    pick
}

/// A message, and the button that closes it.
fn notice(ui: &mut Ui<'_>, style: &Style, text: &str) -> Option<Pick> {
    ui.label_colored(style.text_secondary, text);
    ui.button("Close").clicked.then_some(Pick::Close)
}

/// The bottom panel: its tabs, and what the tab shown holds: the demo's
/// session in the Log, the cook's jobs in Cook, and the broken references
/// in Problems.
fn bottom_panel(ui: &mut Ui<'_>, style: &Style, tab: &mut usize, cook: &Cook, demo: &mut Demo) {
    ui.paint_rect(ui.bounds(), theme::PANEL);
    ui.tabs(tab, &TABS);
    match *tab {
        0 => demo::page::log_tab(ui, style, demo),
        1 if cook.status != Status::NoProject => cook_tab(ui, style, cook),
        2 if !cook.problems.is_empty() => {
            for problem in &cook.problems {
                tab_line(ui, style.error, problem);
            }
        }
        _ => {
            let empty = EMPTY_TABS.get(*tab).copied().unwrap_or_default();
            tab_line(ui, style.text_muted, empty);
        }
    }
}

/// The Cook tab, on a project: where the cook is, then the last run's
/// failure, jobs, warnings, and the lines of the report passed over.
fn cook_tab(ui: &mut Ui<'_>, style: &Style, cook: &Cook) {
    if cook.project().is_some() {
        let package = match cook.package {
            Some(bytes) => format!("{bytes} bytes"),
            None => "not made yet".to_string(),
        };
        tab_line(
            ui,
            style.text_muted,
            format_args!("The package, target/cooked/{}: {package}", project::PACKAGE),
        );
    }
    match &cook.status {
        Status::NoProject => {}
        Status::NoAssets => tab_line(
            ui,
            style.text_muted,
            "The project has no assets folder to cook.",
        ),
        Status::NotStarted(why) => tab_line(ui, style.error, why),
        Status::Started => match &cook.report.phase {
            Phase::Waiting | Phase::Running => tab_line(ui, style.busy, "Cooking."),
            Phase::Watching => {}
            Phase::Broken(why) => tab_line(ui, style.error, why),
            Phase::Ended(why) => tab_line(
                ui,
                style.error,
                format_args!(
                    "The cook stopped{}. Restart it with Ctrl+R.",
                    why.as_deref()
                        .map(|why| format!(": {why}"))
                        .unwrap_or_default()
                ),
            ),
        },
    }
    if let Some(run) = &cook.report.last {
        let [fresh, cooked, stale, failed] = run.counts();
        let kind = match run.run {
            Run::Cook => "cook",
            Run::Check => "check",
            // A run of a later report, which this studio does not know.
            _ => "run",
        };
        tab_line(
            ui,
            style.text_secondary,
            format_args!(
                "{}: the last {kind}, of {} jobs: {cooked} cooked, {fresh} up to date, {stale} \
                 stale, {failed} failed",
                cook.report.cook.as_deref().unwrap_or("the cook"),
                run.jobs.len()
            ),
        );
        // The message on a line of its own, which leaves it the most room.
        if let Some(failure) = &run.failure {
            match &failure.path {
                Some(path) => tab_line(ui, style.error, format_args!("Failed on {path}:")),
                None => tab_line(ui, style.error, "Failed:"),
            }
            tab_line(ui, style.error, &failure.message);
        }
        for job in &run.jobs {
            let color = match job.state {
                State::Failed => style.error,
                State::Stale => style.busy,
                State::Cooked => style.ok,
                _ => style.text_secondary,
            };
            tab_line(
                ui,
                color,
                format_args!(
                    "{}  {}, {}",
                    job.name,
                    job.kind.name(),
                    state_name(job.state)
                ),
            );
        }
        for warning in &run.warnings {
            tab_line(ui, style.busy, format_args!("Warning: {warning}"));
        }
        if run.left_out > 0 {
            tab_line(
                ui,
                style.text_muted,
                format_args!(
                    "{} more jobs, files not cooked and warnings, not kept",
                    run.left_out
                ),
            );
        }
    }
    for note in &cook.report.notes {
        tab_line(
            ui,
            style.error,
            format_args!("The report's {note}, passed over"),
        );
    }
    let kept = cook.report.notes.len() as u64;
    if cook.report.passed_over > kept {
        tab_line(
            ui,
            style.error,
            format_args!(
                "{} more lines of the report passed over",
                cook.report.passed_over - kept
            ),
        );
    }
}

/// What the studio calls a job's state.
fn state_name(state: State) -> &'static str {
    match state {
        State::Fresh => "up to date",
        State::Cooked => "cooked",
        State::Stale => "stale",
        State::Failed => "failed",
        // A state of a later report, which this studio does not know.
        state => state.name(),
    }
}

/// A line of `text` in the mono font in a tab, in from the panel's edge.
/// A line out of the panel's view is not drawn.
fn tab_line(ui: &mut Ui<'_>, color: Color, text: impl Display) {
    let row = ui.space(None, ui.row_height());
    if !row.intersects(ui.bounds()) {
        return;
    }
    let y = centered(row, ui.line_height(TextStyle::Mono));
    ui.paint_text(
        Vec2::new(row.min.x + PANEL_PADDING, y),
        TextStyle::Mono,
        color,
        text,
    );
}

/// The status bar: the cook's and the demo's state, each by a status dot,
/// and the project's path at its right.
fn status_bar(
    ui: &mut Ui<'_>,
    style: &Style,
    project: Option<&Path>,
    cook: (Light, &'static str),
    demo: (Light, &'static str),
) {
    let rect = ui.bounds();
    ui.paint_rect(rect, theme::BAR);
    ui.paint_rect(
        Rect::new(rect.min, Vec2::new(rect.max.x, rect.min.y + 1.0)),
        style.line,
    );
    let y = centered(rect, ui.line_height(TextStyle::Mono));
    let mut x = rect.min.x + PANEL_PADDING;
    let color = |light| match light {
        Light::Idle => style.text_muted,
        Light::Busy => style.busy,
        Light::Ok => style.ok,
        Light::Error => style.error,
    };
    for (color, state) in [(color(cook.0), cook.1), (color(demo.0), demo.1)] {
        let dot = Rect::from_min_size(
            Vec2::new(x, (rect.center().y - DOT * 0.5).floor()),
            Vec2::splat(DOT),
        );
        ui.paint_rect(dot, color);
        x += DOT + 6.0;
        x += ui.paint_text(
            Vec2::new(x, y),
            TextStyle::Mono,
            style.text_secondary,
            state,
        ) + 16.0;
    }
    let (color, path): (Color, &dyn Display) = match project {
        Some(path) => (style.text_secondary, &path.display()),
        None => (style.text_muted, &"no project"),
    };
    let width = ui.text_width(TextStyle::Mono, path);
    let at = (rect.max.x - PANEL_PADDING - width).max(x);
    ui.paint_text(Vec2::new(at, y), TextStyle::Mono, color, path);
}

/// A line of `text` in the mono font. A line out of the view is not
/// drawn.
pub(crate) fn mono_line(ui: &mut Ui<'_>, color: Color, text: impl Display) {
    let row = ui.space(None, ui.row_height());
    if !row.intersects(ui.bounds()) {
        return;
    }
    let y = centered(row, ui.line_height(TextStyle::Mono));
    ui.paint_text(Vec2::new(row.min.x, y), TextStyle::Mono, color, text);
}

/// Focuses `pane` on a press in it that no widget took, and draws bracket
/// corners on it while it has the focus.
fn focus(ui: &mut Ui<'_>, style: &Style, pane: Pane, focused: &mut Pane) {
    let rect = ui.bounds();
    if ui.hit("##focus", rect).active {
        *focused = pane;
    }
    if *focused == pane {
        ui.paint_brackets(rect, style.bracket);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::num::NonZeroU32;

    use nadir::assets::OnFailure;
    use nadir::render::UiDraw;
    use nadir_codec::Limits;
    use nadir_core::GenIndex;
    use nadir_debug::TextMetrics;

    use super::*;
    use crate::catalog::Catalog;
    use crate::files::StudioFiles;
    use crate::preview::Content;
    use crate::project::Project;

    /// A font for tests 12 high, its characters 6 wide.
    struct Fixed;

    impl TextMetrics for Fixed {
        fn line_height(&self) -> f32 {
            12.0
        }

        fn caret_x(&self, text: &str, byte: usize) -> f32 {
            6.0 * text[..byte].chars().count() as f32
        }
    }

    fn handle<T>(index: u32) -> Handle<T> {
        Handle::new(GenIndex::new(index, NonZeroU32::MIN))
    }

    const SCREEN: UVec2 = UVec2::new(800, 480);

    thread_local! {
        /// The app whose engine the studio a test made last, on this
        /// thread, uses: its asset server reads the studio's files, and
        /// the project's cooked files below `.project/`, as the studio's
        /// own does.
        static ENGINE: RefCell<Option<App>> = const { RefCell::new(None) };
    }

    fn studio(file: Option<PathBuf>) -> Studio {
        let mut ui = DebugUi::new(handle(0), Fixed, handle(1));
        *ui.style_mut() = theme::style(1.0);
        let folder = CookedFolder::default();
        let files = StudioFiles::open(&crate::assets(), folder.clone())
            .unwrap_or_else(|error| panic!("the studio's files: {error}"));
        let app = App::new(crate::config(&Saved::default()))
            .insert_resource(AssetServer::with_source(files, OnFailure::Nothing));
        ENGINE.set(Some(app));
        Studio::new(ui, Saved::default(), file, None, Launcher::None, folder)
    }

    /// Runs `f` with the engine of the studio the test made, its loads
    /// finished first, one frame of 16 ms after the last.
    fn engine<R>(f: impl FnOnce(&mut Engine<'_>) -> R) -> R {
        ENGINE.with_borrow(|app| {
            let world = app.as_ref().expect("the test made a studio").world();
            let mut server = world.resource_mut::<AssetServer>();
            server.finish_all_loads(&mut FinalizeCtx::new());
            let audio = world.resource::<Audio>();
            let registry = world.resource::<TypeRegistry>();
            f(&mut Engine {
                server: &mut server,
                audio: &audio,
                registry: Some(&registry),
                dt: Duration::from_millis(16),
            })
        })
    }

    /// What the studio does at the start of a frame: follows the project,
    /// and takes in what its cook reported.
    fn follow(studio: &mut Studio) {
        engine(|engine| studio.follow_project(engine));
    }

    /// The studio's frame into `list`; then whether it was asked to quit.
    fn frame_into(studio: &mut Studio, list: &mut UiList) -> bool {
        engine(|engine| {
            studio.show(SCREEN, list, engine);
            studio.apply(engine)
        })
    }

    /// A frame of the studio, after `events`; then what it was asked.
    fn frame(studio: &mut Studio, events: &[UiEvent]) -> bool {
        for &event in events {
            feed(&mut studio.input, event);
        }
        frame_into(studio, &mut UiList::new())
    }

    fn key(key: Key, pressed: bool) -> UiEvent {
        UiEvent::Key {
            key,
            pressed,
            repeat: false,
        }
    }

    /// The events of `keys` pressed in order, then let go in reverse.
    fn chord(keys: &[Key]) -> Vec<UiEvent> {
        let mut events: Vec<UiEvent> = keys.iter().map(|&each| key(each, true)).collect();
        events.extend(keys.iter().rev().map(|&each| key(each, false)));
        events
    }

    fn click(at: Vec2) -> [UiEvent; 3] {
        [
            UiEvent::PointerMoved(at),
            UiEvent::Button {
                button: MouseButton::Left,
                pressed: true,
            },
            UiEvent::Button {
                button: MouseButton::Left,
                pressed: false,
            },
        ]
    }

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::new(Vec2::new(x0, y0), Vec2::new(x1, y1))
    }

    /// The texts a frame of the studio draws, each with where; the frame
    /// asks for no quit.
    fn texts(studio: &mut Studio) -> Vec<(String, Vec2)> {
        let mut list = UiList::new();
        assert!(!frame_into(studio, &mut list));
        list.iter()
            .filter_map(|(draw, _)| match draw {
                UiDraw::Text(draw, text) => Some((text.to_string(), draw.position)),
                _ => None,
            })
            .collect()
    }

    /// Whether a frame of the studio draws `text`.
    fn shows(studio: &mut Studio, text: &str) -> bool {
        texts(studio).iter().any(|(shown, _)| shown == text)
    }

    /// Clicks the button whose text is `text`, which the theme draws in
    /// capitals.
    fn press(studio: &mut Studio, text: &str) {
        let texts = texts(studio);
        let (_, at) = texts
            .iter()
            .find(|(shown, _)| shown.eq_ignore_ascii_case(text))
            .unwrap_or_else(|| panic!("no `{text}` is shown, but {texts:?}"));
        assert!(!frame(studio, &click(*at + Vec2::new(2.0, 6.0))));
    }

    /// A fresh project folder for the test `name`, with an `assets` folder
    /// of a `sprites` folder.
    fn project(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "nadir-studio-project-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("assets/sprites")).expect("a project");
        root
    }

    #[test]
    fn the_studio_can_be_shared_between_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<Studio>();
    }

    #[test]
    fn the_shell_is_laid_out_as_cargobay_s() {
        let layout = layout(Vec2::new(800.0, 480.0), &Saved::default(), Sizes::default());
        assert_eq!(
            layout,
            Layout {
                title: rect(0.0, 0.0, 800.0, 40.0),
                activity: rect(0.0, 40.0, 48.0, 456.0),
                // 22% of 800, 176, from the activity bar.
                side: Some(rect(48.0, 40.0, 224.0, 456.0)),
                side_splitter: Some(rect(224.0, 40.0, 232.0, 456.0)),
                main: rect(232.0, 40.0, 800.0, 324.0),
                bottom_splitter: Some(rect(232.0, 324.0, 800.0, 332.0)),
                // 30% of the 416 under the title strip, 124.
                bottom: Some(rect(232.0, 332.0, 800.0, 456.0)),
                status: rect(0.0, 456.0, 800.0, 480.0),
            }
        );
    }

    #[test]
    fn a_hidden_panel_gives_the_main_area_its_room() {
        let saved = Saved {
            side_panel: false,
            bottom_panel: false,
            ..Saved::default()
        };
        let layout = layout(Vec2::new(800.0, 480.0), &saved, Sizes::default());
        assert_eq!(layout.main, rect(48.0, 40.0, 800.0, 456.0));
        assert_eq!(
            (
                layout.side,
                layout.side_splitter,
                layout.bottom,
                layout.bottom_splitter
            ),
            (None, None, None, None)
        );
    }

    #[test]
    fn a_panel_s_size_is_held_within_its_limits_and_the_main_area_s() {
        let screen = Vec2::new(800.0, 480.0);
        let saved = Saved::default();
        let width = |side_width| {
            let sizes = Sizes {
                side_width: Some(side_width),
                bottom_height: None,
            };
            layout(screen, &saved, sizes).side.map(|side| side.width())
        };
        let height = |bottom_height| {
            let sizes = Sizes {
                side_width: None,
                bottom_height: Some(bottom_height),
            };
            layout(screen, &saved, sizes)
                .bottom
                .map(|bottom| bottom.height())
        };
        // The side panel: 160 at least; at most what leaves the main area
        // 240 of the 744 beside the activity bar and the splitter.
        assert_eq!(width(300.5), Some(300.0));
        assert_eq!(width(159.0), Some(160.0));
        assert_eq!(width(160.0), Some(160.0));
        assert_eq!(width(504.0), Some(504.0));
        assert_eq!(width(505.0), Some(504.0));
        assert_eq!(width(f32::NAN), Some(176.0));
        // The bottom panel: 80 at least; at most what leaves the main area
        // 120 of the 408 under the title strip and the splitter.
        assert_eq!(height(79.0), Some(80.0));
        assert_eq!(height(288.0), Some(288.0));
        assert_eq!(height(289.0), Some(288.0));
        assert_eq!(height(f32::INFINITY), Some(124.0));
    }

    #[test]
    fn no_window_size_makes_panes_overlap_or_leave_the_screen() {
        let mut sizes = vec![0.0, 1.0, 30.0, 47.5, 100.0, 216.0, 455.0, 1000.0, 4096.0];
        sizes.extend([-5.0, f32::NAN, f32::INFINITY]);
        for &width in &sizes {
            for &height in &sizes {
                for (side_panel, bottom_panel) in
                    [(true, true), (true, false), (false, true), (false, false)]
                {
                    let saved = Saved {
                        side_panel,
                        bottom_panel,
                        ..Saved::default()
                    };
                    let screen = Vec2::new(width, height);
                    let layout = layout(screen, &saved, Sizes::default());
                    let panes: Vec<Rect> = [
                        Some(layout.title),
                        Some(layout.activity),
                        layout.side,
                        layout.side_splitter,
                        Some(layout.main),
                        layout.bottom_splitter,
                        layout.bottom,
                        Some(layout.status),
                    ]
                    .into_iter()
                    .flatten()
                    .collect();
                    let bounds = |value: f32| {
                        if value.is_finite() {
                            value.max(0.0)
                        } else {
                            0.0
                        }
                    };
                    let whole = rect(0.0, 0.0, bounds(width), bounds(height));
                    for (index, pane) in panes.iter().enumerate() {
                        let what = format!("{screen:?} {saved:?}: {pane:?}");
                        assert!(
                            pane.min.x <= pane.max.x && pane.min.y <= pane.max.y,
                            "{what}"
                        );
                        assert!(
                            whole.min.x <= pane.min.x
                                && whole.min.y <= pane.min.y
                                && pane.max.x <= whole.max.x
                                && pane.max.y <= whole.max.y,
                            "{what}"
                        );
                        assert_eq!(pane.min, pane.min.floor(), "{what}");
                        assert_eq!(pane.max, pane.max.floor(), "{what}");
                        for other in &panes[index + 1..] {
                            let overlap = pane.intersection(*other);
                            assert!(
                                overlap.is_none_or(|overlap| {
                                    overlap.width() <= 0.0 || overlap.height() <= 0.0
                                }),
                                "{what} and {other:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_shortcuts_ask_for_their_commands() {
        let mut studio = studio(None);
        frame(&mut studio, &[]);
        assert!(!frame(&mut studio, &chord(&[Key::LeftControl, Key::B])));
        assert!(!studio.saved.side_panel);
        assert!(!frame(&mut studio, &chord(&[Key::LeftSuper, Key::J])));
        assert!(!studio.saved.bottom_panel);
        // Showing a page shows the side panel.
        assert!(!frame(
            &mut studio,
            &chord(&[Key::LeftControl, Key::Digit4])
        ));
        assert_eq!(studio.page, Page::Tickets);
        assert!(studio.saved.side_panel);
        // Shift with them is another chord.
        assert!(!frame(
            &mut studio,
            &chord(&[Key::LeftControl, Key::LeftShift, Key::B])
        ));
        assert!(studio.saved.side_panel);
        assert!(frame(&mut studio, &chord(&[Key::RightControl, Key::Q])));
    }

    #[test]
    fn the_palette_opens_on_its_shortcuts_and_runs_what_is_picked() {
        let mut studio = studio(None);
        frame(&mut studio, &[]);
        frame(&mut studio, &chord(&[Key::F1]));
        assert!(studio.palette.is_open());
        // While it is open, the other shortcuts do nothing.
        frame(&mut studio, &chord(&[Key::LeftControl, Key::B]));
        assert!(studio.saved.side_panel);
        frame(
            &mut studio,
            &[UiEvent::Text('b'), UiEvent::Text('o'), UiEvent::Text('t')],
        );
        assert_eq!(studio.palette.query(), "bot");
        frame(&mut studio, &chord(&[Key::Enter]));
        assert!(!studio.palette.is_open());
        assert!(!studio.saved.bottom_panel);
        // Its shortcut closes it again.
        frame(
            &mut studio,
            &chord(&[Key::LeftControl, Key::LeftShift, Key::P]),
        );
        assert!(studio.palette.is_open());
        frame(
            &mut studio,
            &chord(&[Key::LeftControl, Key::LeftShift, Key::P]),
        );
        assert!(!studio.palette.is_open());
    }

    #[test]
    fn a_page_s_icon_shows_it_or_toggles_the_side_panel() {
        let mut studio = studio(None);
        frame(&mut studio, &[]);
        // The third icon, Demo, from y 40 + 2 × 48.
        let demo = Vec2::new(24.0, 160.0);
        frame(&mut studio, &click(demo));
        assert_eq!(studio.page, Page::Demo);
        assert!(studio.saved.side_panel);
        frame(&mut studio, &click(demo));
        assert!(!studio.saved.side_panel);
        frame(&mut studio, &click(demo));
        assert!(studio.saved.side_panel);
        assert_eq!(studio.page, Page::Demo);
    }

    #[test]
    fn a_splitter_dragged_resizes_its_panel() {
        let mut studio = studio(None);
        frame(&mut studio, &[]);
        let grip = Vec2::new(228.0, 200.0);
        frame(
            &mut studio,
            &[
                UiEvent::PointerMoved(grip),
                UiEvent::Button {
                    button: MouseButton::Left,
                    pressed: true,
                },
            ],
        );
        frame(
            &mut studio,
            &[UiEvent::PointerMoved(grip + Vec2::new(40.0, 0.0))],
        );
        assert_eq!(studio.sizes.side_width, Some(216.0));
    }

    #[test]
    fn the_window_s_size_is_kept_in_logical_pixels_once_it_holds() {
        let mut studio = studio(None);
        studio.follow_window(UVec2::new(2000, 1200), 2.0, 0.016);
        assert_eq!(studio.saved.window, UVec2::new(1000, 600));
        assert_eq!(studio.steady, 0.0);
        studio.follow_window(UVec2::new(2000, 1200), 2.0, 0.25);
        // 999.5 by 599.5, rounded: the same size.
        studio.follow_window(UVec2::new(1999, 1199), 2.0, 0.25);
        assert_eq!(studio.steady, 0.5);
        // No size, or no scale, says nothing.
        for (size, factor) in [
            (UVec2::new(0, 600), 1.0),
            (UVec2::new(800, 0), 1.0),
            (UVec2::new(800, 600), 0.0),
            (UVec2::new(800, 600), -1.0),
            (UVec2::new(800, 600), f32::NAN),
        ] {
            studio.follow_window(size, factor, 1.0);
            assert_eq!(studio.saved.window, UVec2::new(1000, 600));
        }
    }

    #[test]
    fn the_file_is_written_at_once_for_a_panel_and_after_a_resize_settles() {
        let folder =
            std::env::temp_dir().join(format!("nadir-studio-shell-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let path = folder.join(saved::FILE);
        let mut studio = studio(Some(path.clone()));
        // Nothing changed: nothing written.
        studio.persist();
        assert!(!path.exists());
        studio.saved.side_panel = false;
        studio.persist();
        assert!(!saved::read(&path).0.side_panel);
        // A new size waits until it has held for half a second.
        studio.follow_window(UVec2::new(900, 700), 1.0, 0.016);
        studio.persist();
        assert_eq!(saved::read(&path).0.window, saved::WINDOW);
        studio.follow_window(UVec2::new(900, 700), 1.0, 0.25);
        studio.persist();
        assert_eq!(saved::read(&path).0.window, saved::WINDOW);
        studio.follow_window(UVec2::new(900, 700), 1.0, 0.25);
        studio.persist();
        assert_eq!(saved::read(&path).0.window, UVec2::new(900, 700));
        // A panel and a size together: at once.
        studio.follow_window(UVec2::new(1000, 700), 1.0, 0.016);
        studio.saved.bottom_panel = false;
        studio.persist();
        let (read, _) = saved::read(&path);
        assert_eq!(
            (read.window, read.bottom_panel),
            (UVec2::new(1000, 700), false)
        );
        std::fs::remove_dir_all(&folder).expect("removed");
    }

    #[test]
    fn a_file_that_cannot_be_written_is_not_tried_again() {
        let folder =
            std::env::temp_dir().join(format!("nadir-studio-unwritable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("a folder");
        // Its folder is a file.
        let blocker = folder.join("blocker");
        std::fs::write(&blocker, "").expect("a file");
        let mut studio = studio(Some(blocker.join(saved::FILE)));
        studio.saved.side_panel = false;
        studio.persist();
        assert_eq!(studio.file, None);
        std::fs::remove_dir_all(&folder).expect("removed");
    }

    #[test]
    fn a_project_picked_in_the_browser_is_opened_on_its_assets() {
        let root = project("open");
        let mut studio = studio(None);
        frame(&mut studio, &[]);
        assert!(!frame(&mut studio, &chord(&[Key::LeftControl, Key::O])));
        assert!(matches!(studio.view, View::Browse(_)));
        assert!(shows(&mut studio, "OPEN A PROJECT"));
        studio.page = Page::Levels;
        // The browser's choice is taken in after the frame that made it.
        studio.picked = Some(Pick::Browser(Choice::Project(root.clone())));
        assert!(!engine(|engine| studio.apply(engine)));
        assert_eq!(studio.saved.project.as_deref(), Some(root.as_path()));
        assert_eq!(studio.page, Page::Assets);
        assert!(matches!(studio.view, View::Nothing));
        // `draw` has the cook follow the project; a test's runs no cook.
        follow(&mut studio);
        let texts = texts(&mut studio);
        let shown = |text: &str| texts.iter().any(|(shown, _)| shown == text);
        assert!(shown("The cook has not run."));
        assert!(shown("cook not started"));
        // Opening another starts from the folder that holds this one.
        frame(&mut studio, &chord(&[Key::LeftControl, Key::O]));
        let parent = root.parent().expect("a parent").display().to_string();
        assert!(shows(&mut studio, &parent));
        press(&mut studio, "Cancel");
        assert!(matches!(studio.view, View::Nothing));
        std::fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn a_file_is_imported_into_the_project_s_assets() {
        let root = project("import");
        let sources = root.join("elsewhere");
        std::fs::create_dir_all(&sources).expect("a folder");
        let source = sources.join("Flower.png");
        std::fs::write(&source, b"not checked here").expect("a file");
        let mut studio = studio(None);
        studio.saved.project = Some(root.clone());
        studio.cook.follow(Some(&root));
        frame(&mut studio, &[]);

        // The first browses from the project's root.
        frame(&mut studio, &chord(&[Key::LeftControl, Key::I]));
        assert!(matches!(studio.view, View::Browse(_)));
        assert!(shows(&mut studio, "IMPORT A FILE"));
        assert!(shows(&mut studio, &root.display().to_string()));
        studio.picked = Some(Pick::Browser(Choice::File(source.clone())));
        engine(|engine| studio.apply(engine));
        let View::Import(form) = &mut studio.view else {
            panic!("no import form");
        };
        assert_eq!(form.to, "Flower.png");
        form.to = "Sprites/Flower.png".to_string();
        assert!(shows(&mut studio, "assets/sprites/flower.png"));
        press(&mut studio, "Import");
        assert!(matches!(studio.view, View::Nothing));
        let imported = root.join("assets/sprites/flower.png");
        assert_eq!(
            std::fs::read(&imported).expect("imported"),
            b"not checked here"
        );

        // The next browses from where the last came from, and puts it in
        // the last one's folder, where the same name is taken.
        frame(&mut studio, &chord(&[Key::LeftControl, Key::I]));
        assert!(shows(&mut studio, &sources.display().to_string()));
        studio.picked = Some(Pick::Browser(Choice::File(source.clone())));
        engine(|engine| studio.apply(engine));
        let View::Import(form) = &studio.view else {
            panic!("no import form");
        };
        assert_eq!(form.to, "sprites/Flower.png");
        let texts = texts(&mut studio);
        let exists = import::ImportError::Exists.to_string();
        assert!(texts.iter().any(|(shown, _)| *shown == exists));
        assert!(
            !texts
                .iter()
                .any(|(shown, _)| shown.eq_ignore_ascii_case("Import"))
        );
        press(&mut studio, "Choose another");
        assert!(matches!(studio.view, View::Browse(_)));
        press(&mut studio, "Cancel");
        assert!(matches!(studio.view, View::Nothing));
        std::fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn importing_with_no_project_says_to_open_one() {
        let mut studio = studio(None);
        frame(&mut studio, &[]);
        frame(&mut studio, &chord(&[Key::LeftControl, Key::I]));
        assert!(matches!(studio.view, View::Notice(_)));
        assert!(shows(
            &mut studio,
            "Open a project with an `assets` folder first, to import a file into it."
        ));
        press(&mut studio, "Close");
        assert!(matches!(studio.view, View::Nothing));
        // Nor with a project of no assets folder.
        let root = project("bare");
        std::fs::remove_dir_all(root.join("assets")).expect("removed");
        studio.cook.follow(Some(&root));
        frame(&mut studio, &chord(&[Key::LeftControl, Key::I]));
        assert!(matches!(studio.view, View::Notice(_)));
        std::fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn restarting_the_cook_starts_it_again() {
        let root = project("restart");
        let mut studio = studio(None);
        studio.cook.follow(Some(&root));
        std::fs::remove_dir_all(root.join("assets")).expect("removed");
        frame(&mut studio, &[]);
        assert!(matches!(studio.cook.status, Status::NotStarted(_)));
        frame(&mut studio, &chord(&[Key::LeftControl, Key::R]));
        assert_eq!(studio.cook.status, Status::NoAssets);
        assert!(shows(&mut studio, "cook idle: no assets folder"));
        std::fs::remove_dir_all(&root).expect("removed");
    }

    /// The report of a cook run that failed, as the cook writes it.
    const FAILED_RUN: &str = concat!(
        r#"{"type":"report","version":1,"cook":"nadir-cook 0.5.0"}"#,
        "\n",
        r#"{"type":"start","run":"cook"}"#,
        "\n",
        r#"{"type":"failed","path":"data/bad.jsonc","message":"JSON error at line 1, column 2: the text ends inside an object"}"#,
        "\n",
        r#"{"type":"job","name":"atlas/sprites","kind":"atlas","state":"fresh","inputs":[{"path":"sprites/rock.png","role":"image"}]}"#,
        "\n",
        r#"{"type":"job","name":"data/bad","kind":"data","state":"failed","inputs":[{"path":"data/bad.jsonc","role":"data"}]}"#,
        "\n",
        r#"{"type":"skipped","path":"notes.txt","reason":"no pipeline cooks it"}"#,
        "\n",
        r#"{"type":"warning","message":"a warning"}"#,
        "\n",
        r#"{"type":"end","ok":false}"#,
        "\n",
    );

    #[test]
    fn the_panels_show_the_cook_s_report_and_problems() {
        let root = project("report");
        let mut studio = studio(None);
        studio.saved.project = Some(root.clone());
        studio.page = Page::Assets;
        studio.cook.follow(Some(&root));
        let (sender, receiver) = std::sync::mpsc::sync_channel(64);
        crate::cook::read_report(std::io::Cursor::new(FAILED_RUN), &sender);
        drop(sender);
        // All but the end of the output: the cook still runs.
        for event in receiver {
            if !matches!(event, crate::report::Event::Ended(_)) {
                studio.cook.report.take(event);
            }
        }
        studio.cook.status = Status::Started;
        let run = studio.cook.report.last.as_ref().expect("a run");
        studio.cook.catalog = Catalog::of(run);
        studio.cook.problems = vec![crate::references::Problem {
            file: "data/prefabs/gem.kbj".to_string(),
            message: "its Sprite's atlas `atlas/gems.kbj` is not cooked".to_string(),
        }];
        studio.cook.package = Some(1234);

        let texts = texts(&mut studio);
        let shown = |text: &str| texts.iter().any(|(shown, _)| shown == text);
        // The side panel: the assets by kind, then those not cooked.
        for path in ["sprites/rock.png", "data/bad.jsonc", "notes.txt"] {
            assert!(shown(path), "{path} is not listed");
        }
        assert!(shown("cook failed"));
        // The Cook tab, in a bottom panel tall enough for its lines.
        studio.tab = 1;
        studio.sizes.bottom_height = Some(288.0);
        let texts = self::texts(&mut studio);
        let shown = |text: &str| texts.iter().any(|(shown, _)| shown == text);
        for line in [
            "The package, target/cooked/game.kpak: 1234 bytes",
            "nadir-cook 0.5.0: the last cook, of 2 jobs: 0 cooked, 1 up to date, 0 stale, 1 failed",
            "Failed on data/bad.jsonc:",
            "JSON error at line 1, column 2: the text ends inside an object",
            "atlas/sprites  atlas, up to date",
            "data/bad  data, failed",
            "Warning: a warning",
        ] {
            assert!(shown(line), "the Cook tab has no `{line}`");
        }
        // The Problems tab.
        studio.tab = 2;
        assert!(shows(
            &mut studio,
            "data/prefabs/gem.kbj: its Sprite's atlas `atlas/gems.kbj` is not cooked"
        ));
        // A cook that stopped says so, and how to start it again.
        studio.tab = 1;
        studio
            .cook
            .report
            .ended("it ended with exit status: 1".to_string());
        assert!(shows(
            &mut studio,
            "The cook stopped: it ended with exit status: 1. Restart it with Ctrl+R."
        ));
        assert!(shows(&mut studio, "cook stopped"));
        std::fs::remove_dir_all(&root).expect("removed");
    }

    /// The studio on the project at `root`, whose cook's last run is
    /// [`FAILED_RUN`], as its report says while the cook still runs.
    fn after_failed_run(root: &Path) -> Studio {
        after_run(root, FAILED_RUN)
    }

    /// A studio on the project at `root`, after a run of its cook that
    /// reported `report`.
    fn after_run(root: &Path, report: &str) -> Studio {
        let mut studio = studio(None);
        studio.saved.project = Some(root.to_path_buf());
        follow(&mut studio);
        let (sender, receiver) = std::sync::mpsc::sync_channel(64);
        crate::cook::read_report(std::io::Cursor::new(report), &sender);
        drop(sender);
        for event in receiver {
            if !matches!(event, crate::report::Event::Ended(_)) {
                studio.cook.report.take(event);
            }
        }
        studio.cook.status = Status::Started;
        let run = studio.cook.report.last.as_ref().expect("a run");
        studio.cook.catalog = Catalog::of(run);
        studio
    }

    /// The preview the main area shows, if any.
    fn preview(studio: &Studio) -> Option<&Preview> {
        match &studio.view {
            View::Preview(preview) => Some(preview),
            _ => None,
        }
    }

    /// The rectangles a frame of the studio paints in the style's
    /// `row_selected`.
    fn selected_rows(studio: &mut Studio) -> Vec<Rect> {
        let color = studio.ui.style().row_selected;
        let mut list = UiList::new();
        assert!(!frame_into(studio, &mut list));
        list.iter()
            .filter_map(|(draw, _)| match draw {
                UiDraw::Sprite(sprite) if sprite.color == color => {
                    Some(Rect::from_min_size(sprite.position, sprite.size))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_asset_clicked_in_the_list_is_previewed_and_its_row_marked() {
        let root = project("preview");
        let mut studio = after_failed_run(&root);
        assert_eq!(selected_rows(&mut studio), []);
        press(&mut studio, "sprites/rock.png");
        let shown = preview(&studio).expect("a preview");
        assert_eq!(
            (shown.kind, shown.path.as_str(), shown.run),
            (AssetKind::Sprite, "sprites/rock.png", 0)
        );
        let texts = texts(&mut studio);
        let (_, at) = texts
            .iter()
            .find(|(text, _)| text == "sprites/rock.png")
            .expect("listed");
        let [row] = selected_rows(&mut studio)[..] else {
            panic!("not one row marked");
        };
        assert!(row.contains(*at + Vec2::new(1.0, 1.0)), "{row:?} {at:?}");
        assert_eq!(row.min.x, 48.0 + PANEL_PADDING);
        // The project has no cooked files yet: the preview says so.
        assert!(
            texts.iter().any(|(text, _)| text.starts_with(
                "It cannot be previewed: the atlas `atlas/sprites.kbj` cannot be loaded: "
            )),
            "{texts:?}"
        );

        press(&mut studio, "notes.txt");
        let shown = preview(&studio).expect("a preview");
        assert_eq!(
            (shown.kind, shown.path.as_str()),
            (AssetKind::NotCooked, "notes.txt")
        );
        assert!(shows(
            &mut studio,
            "The cook leaves it out: no pipeline cooks it."
        ));
        assert_eq!(selected_rows(&mut studio).len(), 1);
        // Another view takes its place.
        frame(&mut studio, &chord(&[Key::LeftControl, Key::O]));
        assert!(matches!(studio.view, View::Browse(_)));
        assert_eq!(selected_rows(&mut studio), []);
        std::fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn a_preview_opens_again_when_a_run_ends_and_closes_with_its_project() {
        let root = project("rerun");
        let other = project("rerun-other");
        let mut studio = after_failed_run(&root);
        assert_eq!(studio.files.get(), Some(Project::new(&root).cooked()));
        studio.picked = Some(Pick::Asset(AssetKind::Data, "data/bad.jsonc".to_string()));
        engine(|engine| studio.apply(engine));
        assert_eq!(preview(&studio).map(|shown| shown.run), Some(0));
        // A frame with no run ended keeps it.
        follow(&mut studio);
        assert_eq!(preview(&studio).map(|shown| shown.run), Some(0));
        // The cook's run counted as `poll` counts it.
        studio.cook.runs += 1;
        follow(&mut studio);
        let shown = preview(&studio).expect("a preview");
        assert_eq!(
            (shown.kind, shown.path.as_str(), shown.run),
            (AssetKind::Data, "data/bad.jsonc", 1)
        );
        // An asset the new run's list lacks is not shown.
        studio.cook.catalog = Catalog::default();
        studio.cook.runs += 1;
        follow(&mut studio);
        assert!(matches!(studio.view, View::Nothing));

        studio.picked = Some(Pick::Asset(
            AssetKind::Sprite,
            "sprites/rock.png".to_string(),
        ));
        engine(|engine| studio.apply(engine));
        assert!(matches!(studio.view, View::Nothing), "not listed");
        studio.cook.catalog = Catalog::of(studio.cook.report.last.as_ref().expect("a run"));
        studio.picked = Some(Pick::Asset(
            AssetKind::Sprite,
            "sprites/rock.png".to_string(),
        ));
        engine(|engine| studio.apply(engine));
        assert!(preview(&studio).is_some());
        // Another project.
        studio.saved.project = Some(other.clone());
        follow(&mut studio);
        assert!(matches!(studio.view, View::Nothing));
        assert_eq!(studio.files.get(), Some(Project::new(&other).cooked()));
        studio.saved.project = None;
        follow(&mut studio);
        assert_eq!(studio.files.get(), None);
        for folder in [root, other] {
            std::fs::remove_dir_all(&folder).expect("removed");
        }
    }

    /// Copies the folder `from`, and all it holds, to `to`.
    fn copy_folder(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).expect("a folder");
        for entry in std::fs::read_dir(from).expect("a folder") {
            let entry = entry.expect("an entry");
            let target = to.join(entry.file_name());
            if entry.file_type().expect("its type").is_dir() {
                copy_folder(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), &target).expect("copied");
            }
        }
    }

    /// Roadmap M12.2's acceptance: every asset of the sandbox's project, a
    /// copy of the workspace's `assets` cooked by the real cook as
    /// `cargo xtask cook` builds it, is previewed.
    #[test]
    fn every_asset_of_the_sandbox_s_project_is_previewed() {
        let program = crate::cook::program();
        assert!(
            program.is_file(),
            "`{}` is not built: run `cargo xtask cook`",
            program.display()
        );
        let root = project("sandbox");
        std::fs::remove_dir_all(root.join("assets")).expect("removed");
        copy_folder(
            Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets")),
            &root.join("assets"),
        );
        let mut studio = studio(None);
        studio.cook = Cook::new(Some(program));
        studio.saved.project = Some(root.clone());
        follow(&mut studio);
        let deadline = std::time::Instant::now() + Duration::from_secs(120);
        while studio.cook.report.last.is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "waited two minutes for the cook: {:?}",
                studio.cook.report.phase
            );
            std::thread::sleep(Duration::from_millis(20));
            follow(&mut studio);
        }
        let run = studio.cook.report.last.as_ref().expect("a run");
        assert!(run.ok, "the cook failed: {run:?}");
        assert_eq!(studio.cook.runs, 1);
        assert_eq!(studio.files.get(), Some(Project::new(&root).cooked()));

        let listed: Vec<(AssetKind, Vec<String>)> = studio
            .cook
            .catalog
            .groups()
            .iter()
            .map(|(kind, assets)| {
                (
                    *kind,
                    assets.iter().map(|asset| asset.path.clone()).collect(),
                )
            })
            .collect();
        let expected: Vec<(AssetKind, Vec<String>)> = [
            (
                AssetKind::Sprite,
                &[
                    "fonts/white.png",
                    "sprites/gate.json",
                    "sprites/gem.json",
                    "sprites/grass.png",
                    "sprites/person.json",
                    "sprites/rock.png",
                    "sprites/save_point.json",
                    "sprites/tree.png",
                ][..],
            ),
            (AssetKind::TileSet, &["sprites/tiles.png"][..]),
            (
                AssetKind::Sound,
                &[
                    "audio/ambience/pond.wav",
                    "audio/sfx/caught.wav",
                    "audio/sfx/gate.wav",
                    "audio/sfx/gem.wav",
                    "audio/sfx/saved.wav",
                    "audio/sfx/step.wav",
                    "audio/sfx/win.wav",
                ][..],
            ),
            (
                AssetKind::Music,
                &["audio/music/north.wav", "audio/music/south.wav"][..],
            ),
            (AssetKind::Font, &["fonts/menu.fnt"][..]),
            (
                AssetKind::Prefab,
                &[
                    "data/prefabs/gate.jsonc",
                    "data/prefabs/gem.jsonc",
                    "data/prefabs/person.jsonc",
                    "data/prefabs/rock.jsonc",
                    "data/prefabs/save_point.jsonc",
                    "data/prefabs/tree.jsonc",
                ][..],
            ),
            (
                AssetKind::Data,
                &["data/input/prompts.jsonc", "data/ui/menu.jsonc"][..],
            ),
            (AssetKind::Project, &["levels/field.ldtk"][..]),
        ]
        .map(|(kind, paths)| (kind, paths.iter().map(|path| path.to_string()).collect()))
        .to_vec();
        assert_eq!(listed, expected);

        let mut last_page = None;
        for (kind, paths) in expected {
            for path in paths {
                studio.picked = Some(Pick::Asset(kind, path.clone()));
                engine(|engine| studio.apply(engine));
                // The page the preview before loaded is let go.
                if let Some(page) = last_page.take() {
                    engine(|engine| assert_eq!(engine.server.state::<Texture>(page), None));
                }
                let shown = preview(&studio).expect("a preview");
                assert_eq!(
                    (shown.kind, shown.path.as_str(), shown.run),
                    (kind, path.as_str(), 1)
                );
                let fits = match &shown.content {
                    Content::Image(image) => {
                        last_page = image.pages.iter().flatten().map(|(page, _)| *page).next();
                        matches!(kind, AssetKind::Sprite | AssetKind::TileSet)
                    }
                    Content::Font(_) => kind == AssetKind::Font,
                    Content::Sound(_) => kind == AssetKind::Sound,
                    Content::Music(_) => kind == AssetKind::Music,
                    Content::Prefab(_) => kind == AssetKind::Prefab,
                    Content::Data(_) => kind == AssetKind::Data,
                    Content::Levels(levels) => kind == AssetKind::Project && levels.len() == 1,
                    Content::NotCooked(_) | Content::Failed(_) => false,
                };
                assert!(fits, "`{path}` is not previewed as one of {}", kind.name());
                // A frame of it, once its loads are done, shows no error;
                // its textures fail only for want of a GPU.
                let texts = texts(&mut studio);
                for (text, _) in &texts {
                    assert!(
                        !text.contains("cannot")
                            || text.ends_with("which the context does not hold"),
                        "`{path}`: {text}"
                    );
                }
            }
        }

        // A long preview scrolled down, then another: it shows from its
        // top, its asset's path under its eyebrow; the same one opened again
        // by a run stays where it was.
        let top_of = |studio: &mut Studio, path: &str| {
            texts(studio)
                .into_iter()
                .find(|(text, _)| text == path)
                .map(|(_, at)| at.y)
        };
        let pick = |studio: &mut Studio, kind: AssetKind, path: &str| {
            studio.picked = Some(Pick::Asset(kind, path.to_string()));
            engine(|engine| studio.apply(engine));
        };
        let scroll_down = |studio: &mut Studio| {
            let main = layout(SCREEN.as_vec2(), &studio.saved, studio.sizes).main;
            frame(
                studio,
                &[
                    UiEvent::PointerMoved(main.center()),
                    UiEvent::Wheel(Vec2::new(0.0, -2.0)),
                ],
            );
        };
        pick(&mut studio, AssetKind::Data, "data/input/prompts.jsonc");
        let first = top_of(&mut studio, "data/input/prompts.jsonc").expect("its path at its top");
        scroll_down(&mut studio);
        assert_eq!(top_of(&mut studio, "data/input/prompts.jsonc"), None);
        pick(&mut studio, AssetKind::Prefab, "data/prefabs/person.jsonc");
        assert_eq!(
            top_of(&mut studio, "data/prefabs/person.jsonc"),
            Some(first)
        );
        scroll_down(&mut studio);
        assert_eq!(top_of(&mut studio, "data/prefabs/person.jsonc"), None);
        studio.cook.runs += 1;
        follow(&mut studio);
        assert_eq!(preview(&studio).map(|shown| shown.run), Some(2));
        assert_eq!(top_of(&mut studio, "data/prefabs/person.jsonc"), None);

        // A sound played stops when another preview takes its place: the
        // mixer, rendered here, holds no voice once the stop's fade is
        // over, long before the sound's 0.7 s end.
        let mut mixer = ENGINE
            .with_borrow_mut(|app| app.as_mut().and_then(App::take_mixer))
            .expect("the test app's mixer");
        let voices = |mixer: &mut nadir::audio::Mixer, millis: usize| {
            let mut out = vec![0.0; 48 * millis * 2];
            mixer.render(&mut out, 2, 48_000);
            engine(|engine| engine.audio.stats().active_voices)
        };
        pick(&mut studio, AssetKind::Sound, "audio/sfx/gem.wav");
        press(&mut studio, "Play");
        assert_eq!(voices(&mut mixer, 10), 1);
        pick(&mut studio, AssetKind::Sound, "audio/sfx/step.wav");
        assert_eq!(voices(&mut mixer, 100), 0);
        studio.cook.stop();
        std::fs::remove_dir_all(&root).expect("removed");
    }

    /// nadir-codec's fixture of the LDtk writer: the level Cave, 64 × 48,
    /// of the layers Entities, Walls (an IntGrid of 4 × 3), Ground and
    /// Decor.
    const CAVE_FILE: &str = include_str!("../../../crates/codec/tests/ldtk/writer.ldtk");
    const CAVE: &str = "8e1b2c30-0190-11ef-0af0-000000064af0";
    const HERO: &str = "8e1b2c30-0191-11ef-0af7-000000064ef7";

    /// A run of the cook that cooked the LDtk project `levels/cave.ldtk`.
    const LEVELS_RUN: &str = concat!(
        r#"{"type":"report","version":1,"cook":"nadir-cook 0.5.0"}"#,
        "\n",
        r#"{"type":"start","run":"cook"}"#,
        "\n",
        r#"{"type":"job","name":"ldtk/levels/cave","kind":"levels","state":"fresh","inputs":[{"path":"levels/cave.ldtk","role":"project"}]}"#,
        "\n",
        r#"{"type":"end","ok":true}"#,
        "\n",
    );

    /// A project of the writer's fixture at `levels/cave.ldtk`, after a run
    /// of its cook, on the Levels page.
    fn cave_project(name: &str) -> (PathBuf, Studio) {
        let root = project(name);
        std::fs::create_dir_all(root.join("assets/levels")).expect("a folder");
        std::fs::write(root.join("assets/levels/cave.ldtk"), CAVE_FILE).expect("the file");
        let mut studio = after_run(&root, LEVELS_RUN);
        studio.page = Page::Levels;
        follow(&mut studio);
        (root, studio)
    }

    /// Where the level editor's canvas is.
    fn canvas_rect(studio: &Studio) -> Rect {
        let main = layout(SCREEN.as_vec2(), &studio.saved, studio.sizes).main;
        let width = INSPECTOR_WIDTH.min((main.width() - CANVAS_MIN_WIDTH).max(0.0));
        Rect::new(
            main.min,
            Vec2::new((main.max.x - width).floor(), main.max.y),
        )
    }

    fn editor(studio: &Studio) -> &Editor {
        studio.editor.as_deref().expect("a level open")
    }

    fn editor_mut(studio: &mut Studio) -> &mut Editor {
        studio.editor.as_deref_mut().expect("a level open")
    }

    /// Clicks the text `text`'s place, offset by `by`; then whether the
    /// frame asked to quit.
    fn click_text(studio: &mut Studio, text: &str, by: Vec2) -> bool {
        let texts = texts(studio);
        let (_, at) = texts
            .iter()
            .find(|(shown, _)| shown.eq_ignore_ascii_case(text))
            .unwrap_or_else(|| panic!("no `{text}` is shown, but {texts:?}"));
        frame(studio, &click(*at + by))
    }

    #[test]
    fn a_level_picked_on_the_levels_page_is_edited_and_saved() {
        let (root, mut studio) = cave_project("levels-page");
        assert_eq!(
            studio.levels,
            [ProjectLevels {
                path: "levels/cave.ldtk".to_string(),
                levels: Ok(vec![levels::LevelEntry {
                    name: "Cave".to_string(),
                    iid: CAVE.to_string(),
                }]),
            }]
        );
        assert!(shows(&mut studio, "levels/cave.ldtk"));
        press(&mut studio, "Cave");
        assert_eq!(editor(&studio).iid, CAVE);
        assert_eq!(
            selected_rows(&mut studio).len(),
            3,
            "its row, its top layer's, and the entity to place"
        );
        // The canvas takes the pointer from the frame after its first.
        frame(&mut studio, &[]);
        press(&mut studio, "Walls");
        assert_eq!(
            (editor(&studio).layer, editor(&studio).tool),
            (1, levels::Tool::Paint)
        );
        let canvas = canvas_rect(&studio);
        let at = editor(&studio)
            .camera
            .to_screen(canvas, Vec2::new(24.0, 24.0));
        frame(&mut studio, &click(at));
        // The release ends the stroke a frame later.
        assert_eq!(editor(&studio).history(), (0, 0));
        frame(&mut studio, &[]);
        assert_eq!(editor(&studio).history(), (1, 0));
        assert_eq!(
            editor(&studio).layers()[1].int_grid,
            [1, 1, 1, 1, 1, 1, 2, 1, 1, 0, 0, 1]
        );
        assert!(shows(&mut studio, "Edits not saved · 1 to undo, 0 to redo"));
        frame(&mut studio, &chord(&[Key::LeftControl, Key::S]));
        assert!(shows(&mut studio, "Saved: the cook cooks the level again."));
        assert!(shows(&mut studio, "Saved · 1 to undo, 0 to redo"));
        let file = std::fs::read_to_string(root.join("assets/levels/cave.ldtk")).expect("saved");
        assert!(file.contains("\"intGridCsv\": [1,1,1,1,1,1,2,1,1,0,0,1]"));
        frame(&mut studio, &chord(&[Key::LeftControl, Key::Z]));
        assert_eq!(editor(&studio).history(), (0, 1));
        frame(
            &mut studio,
            &chord(&[Key::LeftControl, Key::LeftShift, Key::Z]),
        );
        assert_eq!(editor(&studio).history(), (1, 0));
        // On another page, the shortcuts leave the level alone.
        studio.page = Page::Assets;
        frame(&mut studio, &chord(&[Key::LeftControl, Key::Z]));
        assert_eq!(editor(&studio).history(), (1, 0));
        studio.page = Page::Levels;

        // Closing with edits not saved asks first.
        frame(&mut studio, &chord(&[Key::LeftControl, Key::Z]));
        press(&mut studio, "Close");
        assert_eq!(studio.leaving, Some(Leaving::Close));
        // Its question, in as many lines as the inspector's width takes,
        // each inside its padding, in the tests' font of characters 6 wide.
        let asked: Vec<(String, Vec2)> = texts(&mut studio)
            .into_iter()
            .skip_while(|(text, _)| !text.starts_with("The level has edits not saved."))
            .take_while(|(text, _)| text != "SAVE AND GO ON")
            .collect();
        let right = layout(SCREEN.as_vec2(), &studio.saved, studio.sizes)
            .main
            .max
            .x;
        for (text, at) in &asked {
            let end = at.x + 6.0 * text.chars().count() as f32;
            assert!(end <= right - PANEL_PADDING, "`{text}` ends at {end}");
        }
        let asked: Vec<String> = asked.into_iter().map(|(text, _)| text).collect();
        assert_eq!(
            asked.join(" "),
            "The level has edits not saved. Save them before closing it?"
        );
        press(&mut studio, "Stay");
        assert_eq!(studio.leaving, None);
        assert!(studio.editor.is_some());
        press(&mut studio, "Close");
        press(&mut studio, "Discard edits");
        assert!(studio.editor.is_none());
        assert_eq!(
            std::fs::read_to_string(root.join("assets/levels/cave.ldtk")).expect("kept"),
            file
        );

        // Quitting with edits not saved asks too; saving, it quits.
        press(&mut studio, "Cave");
        frame(&mut studio, &[]);
        press(&mut studio, "Walls");
        let below = editor(&studio)
            .camera
            .to_screen(canvas, Vec2::new(24.0, 40.0));
        frame(&mut studio, &click(below));
        frame(&mut studio, &[]);
        assert!(!frame(&mut studio, &chord(&[Key::LeftControl, Key::Q])));
        assert_eq!(studio.leaving, Some(Leaving::Quit));
        assert!(click_text(
            &mut studio,
            "Save and go on",
            Vec2::new(2.0, 6.0)
        ));
        let file = std::fs::read_to_string(root.join("assets/levels/cave.ldtk")).expect("saved");
        assert!(file.contains("\"intGridCsv\": [1,1,1,1,1,1,2,1,1,1,0,1]"));
        std::fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn delete_deletes_the_entity_picked_unless_a_field_has_the_keyboard() {
        let (root, mut studio) = cave_project("levels-delete");
        studio.picked = Some(Pick::Level(
            "levels/cave.ldtk".to_string(),
            CAVE.to_string(),
        ));
        frame(&mut studio, &[]);
        editor_mut(&mut studio).select(Some(HERO.to_string()));
        // The inspector scrolled to its end, once it was drawn and
        // measured: the level's size.
        frame(&mut studio, &[]);
        let main = layout(SCREEN.as_vec2(), &studio.saved, studio.sizes).main;
        frame(
            &mut studio,
            &[
                UiEvent::PointerMoved(Vec2::new(main.max.x - 20.0, main.center().y)),
                UiEvent::Wheel(Vec2::new(0.0, -100.0)),
            ],
        );
        assert_eq!(editor(&studio).selected.as_deref(), Some(HERO));
        // The level's width field: its control left of its label.
        click_text(&mut studio, "Width", Vec2::new(-10.0, 6.0));
        frame(&mut studio, &[UiEvent::Text('9')]);
        assert_eq!(editor(&studio).size[0], "649");
        frame(&mut studio, &chord(&[Key::Delete]));
        assert!(editor(&studio).selected_entity().is_some());
        frame(&mut studio, &chord(&[Key::Escape]));
        frame(&mut studio, &chord(&[Key::Delete]));
        assert_eq!(editor(&studio).selected_entity(), None);
        assert!(
            editor(&studio).layers()[0]
                .entities
                .iter()
                .all(|entity| entity.iid != HERO)
        );
        std::fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn another_level_or_project_asks_before_edits_are_lost() {
        let (root, mut studio) = cave_project("levels-leave");
        let other = project("levels-leave-other");
        studio.picked = Some(Pick::Level(
            "levels/cave.ldtk".to_string(),
            CAVE.to_string(),
        ));
        frame(&mut studio, &[]);
        editor_mut(&mut studio).pick_layer(1);
        editor_mut(&mut studio).follow_pointer(true, Vec2::new(24.0, 24.0), Vec2::ZERO);
        editor_mut(&mut studio).follow_pointer(false, Vec2::new(24.0, 24.0), Vec2::ZERO);
        // The same level again is no change.
        studio.picked = Some(Pick::Level(
            "levels/cave.ldtk".to_string(),
            CAVE.to_string(),
        ));
        frame(&mut studio, &[]);
        assert_eq!(studio.leaving, None);
        // A level that cannot be opened, once asked about, says why.
        studio.picked = Some(Pick::Level(
            "levels/cave.ldtk".to_string(),
            "gone".to_string(),
        ));
        frame(&mut studio, &[]);
        assert_eq!(
            studio.leaving,
            Some(Leaving::Level(
                "levels/cave.ldtk".to_string(),
                "gone".to_string()
            ))
        );
        studio.picked = Some(Pick::Editor(Action::Discard));
        frame(&mut studio, &[]);
        assert!(studio.editor.is_none());
        assert_eq!(
            studio.level_error.as_deref(),
            Some("The level cannot be opened: `levels/cave.ldtk` has no level `gone` now")
        );
        // Another project.
        studio.picked = Some(Pick::Level(
            "levels/cave.ldtk".to_string(),
            CAVE.to_string(),
        ));
        frame(&mut studio, &[]);
        editor_mut(&mut studio).pick_layer(1);
        editor_mut(&mut studio).follow_pointer(true, Vec2::new(24.0, 24.0), Vec2::ZERO);
        editor_mut(&mut studio).follow_pointer(false, Vec2::new(24.0, 24.0), Vec2::ZERO);
        studio.page = Page::Assets;
        studio.picked = Some(Pick::Browser(Choice::Project(other.clone())));
        frame(&mut studio, &[]);
        assert_eq!(studio.leaving, Some(Leaving::Project(other.clone())));
        assert_eq!(studio.page, Page::Levels);
        assert_eq!(studio.saved.project.as_deref(), Some(root.as_path()));
        // Not saved: the file changed on disk. It asks still.
        std::fs::write(
            root.join("assets/levels/cave.ldtk"),
            format!("{CAVE_FILE}\n"),
        )
        .expect("changed");
        studio.picked = Some(Pick::Editor(Action::SaveAndGo));
        frame(&mut studio, &[]);
        assert_eq!(studio.leaving, Some(Leaving::Project(other.clone())));
        assert!(editor(&studio).stale);
        assert!(shows(&mut studio, "RELOAD"));
        studio.picked = Some(Pick::Editor(Action::Discard));
        frame(&mut studio, &[]);
        assert!(studio.editor.is_none());
        assert_eq!(studio.saved.project.as_deref(), Some(other.as_path()));
        assert_eq!(studio.page, Page::Assets);
        for folder in [root, other] {
            std::fs::remove_dir_all(&folder).expect("removed");
        }
    }

    #[test]
    fn the_sandbox_s_field_is_edited_saved_and_cooked_again() {
        let program = crate::cook::program();
        assert!(
            program.is_file(),
            "`{}` is not built: run `cargo xtask cook`",
            program.display()
        );
        let root = project("sandbox-field");
        std::fs::remove_dir_all(root.join("assets")).expect("removed");
        copy_folder(
            Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets")),
            &root.join("assets"),
        );
        let mut studio = studio(None);
        studio.cook = Cook::new(Some(program));
        studio.saved.project = Some(root.clone());
        studio.page = Page::Levels;
        let wait_for = |studio: &mut Studio, what: &str, done: &dyn Fn(&Studio) -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(120);
            follow(studio);
            while !done(studio) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "waited two minutes for {what}: {:?}",
                    studio.cook.report.phase
                );
                std::thread::sleep(Duration::from_millis(20));
                follow(studio);
            }
        };
        wait_for(&mut studio, "the cook", &|studio| studio.cook.runs >= 1);
        let [field] = &studio.levels[..] else {
            panic!("not one LDtk project: {:?}", studio.levels);
        };
        assert_eq!(field.path, "levels/field.ldtk");
        let entries = field.levels.as_ref().expect("its levels");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Field");
        press(&mut studio, "Field");
        for (text, _) in &texts(&mut studio) {
            assert!(!text.contains("cannot"), "{text}");
        }
        let opened = editor(&studio);
        let names: Vec<&str> = opened
            .layers()
            .iter()
            .map(|layer| layer.identifier.as_str())
            .collect();
        assert_eq!(names, ["Entities", "Walls", "Collision", "Ground"]);
        assert!(
            matches!(opened.images.get(&1), Some(Ok(_))),
            "{:?}",
            opened.images.get(&1).map(|image| image.as_ref().err())
        );
        assert_eq!(opened.prefab_errors, BTreeMap::new());
        for prefab in ["tree", "rock", "gem", "gate", "save_point"] {
            assert!(
                opened.prefabs.get(prefab).is_some(),
                "`{prefab}` is not loaded"
            );
        }
        // A tree picked: its prefab, and no fields, at the inspector's end.
        let tree = opened.layers()[0]
            .entities
            .iter()
            .find(|entity| entity.identifier == "Tree")
            .map(|entity| entity.iid.clone())
            .expect("a tree");
        editor_mut(&mut studio).select(Some(tree.clone()));
        frame(&mut studio, &[]);
        let main = layout(SCREEN.as_vec2(), &studio.saved, studio.sizes).main;
        frame(
            &mut studio,
            &[
                UiEvent::PointerMoved(Vec2::new(main.max.x - 20.0, main.center().y)),
                UiEvent::Wheel(Vec2::new(0.0, -100.0)),
            ],
        );
        let lines: Vec<(String, Vec2)> = texts(&mut studio)
            .into_iter()
            .skip_while(|(text, _)| *text != tree)
            .skip(1)
            .take_while(|(text, _)| text != "DELETE THE ENTITY")
            .collect();
        // Each line inside the inspector's padding, in the tests' font of
        // characters 6 wide.
        for (text, at) in &lines {
            let end = at.x + 6.0 * text.chars().count() as f32;
            assert!(end <= main.max.x - PANEL_PADDING, "`{text}` ends at {end}");
        }
        let shown: Vec<String> = lines.into_iter().map(|(text, _)| text).collect();
        // The note in as many lines as the inspector's width takes.
        assert_eq!(
            [&shown[..2], &[shown[2..].join(" ")]].concat(),
            [
                "px 392, 112 · cell 24, 6",
                "prefab tree",
                "Its definition declares no fields: it spawns as its prefab is."
            ]
        );
        editor_mut(&mut studio).select(None);
        let opened = editor(&studio);

        // A free cell of the collision grid made solid, and saved.
        let collision = &opened.layers()[2];
        let free = collision
            .int_grid
            .iter()
            .position(|&value| value == 0)
            .expect("a free cell");
        let columns = collision.columns as usize;
        let cell = Vec2::new((free % columns) as f32, (free / columns) as f32);
        let at = cell * collision.grid_size as f32 + Vec2::splat(1.0);
        let open = editor_mut(&mut studio);
        open.pick_layer(2);
        open.follow_pointer(true, at, Vec2::ZERO);
        open.follow_pointer(false, at, Vec2::ZERO);
        assert_eq!(open.history(), (1, 0));
        let cooked = Project::new(&root).cooked().join("levels/field.klvl");
        let cell_of = |cooked: &Path| {
            crate::references::read_bounded(cooked, Limits::default().max_decoded_bytes)
                .ok()
                .and_then(|bytes| nadir_codec::level::parse(&bytes, Limits::default()).ok())
                .and_then(|level| level.grid)
                .and_then(|grid| grid.solid.get(free).copied())
        };
        assert_eq!(cell_of(&cooked), Some(false));
        let runs = studio.cook.runs;
        frame(&mut studio, &chord(&[Key::LeftControl, Key::S]));
        assert!(!editor(&studio).is_dirty());
        let solid = |studio: &Studio| studio.cook.runs > runs && cell_of(&cooked) == Some(true);
        wait_for(&mut studio, "the level cooked again", &solid);
        let run = studio.cook.report.last.as_ref().expect("a run");
        assert!(run.ok, "the cook failed: {run:?}");
        // The run read the file the editor wrote: the editor is as saved,
        // its images and prefabs from the new run.
        let opened = editor(&studio);
        assert!(!opened.is_dirty() && !opened.stale);
        assert_eq!(opened.history(), (1, 0));
        assert!(matches!(opened.images.get(&1), Some(Ok(_))));
        assert_eq!(studio.editor_run, studio.cook.runs);
        let names: Vec<String> = std::fs::read_dir(root.join("assets/levels"))
            .expect("the folder")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, ["field.ldtk"]);
        studio.cook.stop();
        std::fs::remove_dir_all(&root).expect("removed");
    }

    /// Follows the project, polling the demo, until `done` holds, for at
    /// most a minute.
    fn follow_until(studio: &mut Studio, what: &str, mut done: impl FnMut(&Studio) -> bool) {
        let start = std::time::Instant::now();
        while !done(studio) {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "no {what}: the demo is at {}",
                studio.demo.light().1
            );
            std::thread::sleep(Duration::from_millis(5));
            follow(studio);
        }
    }

    #[test]
    fn f5_launches_the_demo_and_its_records_show_in_the_log_tab() {
        let root = project("demo");
        let mut studio = studio(None);
        studio.demo = Demo::new(Launcher::Program(
            crate::demo::tests::stand_in(),
            vec!["run".into()],
        ));
        studio.saved.project = Some(root.clone());
        follow(&mut studio);
        assert!(shows(&mut studio, "demo stopped"));
        assert!(shows(&mut studio, "Nothing logged yet."));

        frame(&mut studio, &chord(&[Key::F5]));
        assert!(studio.demo.is_running());
        assert!(shows(&mut studio, "demo running"));
        follow_until(&mut studio, "records", |studio| {
            studio.demo.live.entries().len() > 20
        });
        // The Log tab, the newest first: a log record and a finding.
        let shown = texts(&mut studio);
        let rows: Vec<&str> = shown
            .iter()
            .map(|(text, _)| text.as_str())
            .filter(|text| text.contains("stand_in"))
            .collect();
        assert!(
            rows.iter()
                .any(|row| row.contains(" info  stand_in: tick ")),
            "{rows:?}"
        );
        assert!(
            rows.iter()
                .any(|row| row.contains(" warn  runtime/stand_in_check 3v1: a finding at tick ")),
            "{rows:?}"
        );
        // The filters, each named before its control.
        for name in ["Level", "Kind", "Entity", "Text"] {
            assert!(shows(&mut studio, name), "{name}");
        }
        // The kind filter at the log alone.
        studio.demo.filter.kind = 1;
        let shown = texts(&mut studio);
        assert!(!shown.iter().any(|(text, _)| text.contains("runtime/")));
        assert!(
            shown
                .iter()
                .any(|(text, _)| text.contains("stand_in: tick"))
        );

        // The Demo page: where the demo is, and its session.
        frame(&mut studio, &chord(&[Key::LeftControl, Key::Digit3]));
        assert_eq!(studio.page, Page::Demo);
        assert!(shows(&mut studio, "The demo runs."));
        let name = studio.demo.live_name.clone().expect("a session's file");
        assert!(shows(&mut studio, &format!("This run, {name}")));

        // Control with F5 stops it.
        frame(&mut studio, &chord(&[Key::LeftControl, Key::F5]));
        assert!(!studio.demo.is_running());
        assert!(shows(&mut studio, "demo stopped"));
        assert!(shows(&mut studio, "The studio stopped the demo."));
        // Its file is listed once, as this run.
        assert!(!shows(&mut studio, &name));

        // Launched again, the first run is a saved session, which,
        // clicked in the list, shows in the Log tab.
        frame(&mut studio, &chord(&[Key::F5]));
        assert!(studio.demo.is_running());
        let second = studio.demo.live_name.clone().expect("a session's file");
        assert_ne!(second, name);
        assert!(shows(&mut studio, &format!("This run, {second}")));
        assert!(!shows(&mut studio, &second));
        frame(&mut studio, &chord(&[Key::LeftControl, Key::F5]));
        assert!(!click_text(&mut studio, &name, Vec2::new(2.0, 6.0)));
        assert_eq!(
            studio
                .demo
                .opened
                .as_ref()
                .map(|opened| opened.name.as_str()),
            Some(name.as_str())
        );
        follow_until(&mut studio, "saved session", |studio| {
            studio
                .demo
                .opened
                .as_ref()
                .is_some_and(|opened| opened.session.ended.is_some())
        });
        let shown = texts(&mut studio);
        assert!(
            shown
                .iter()
                .any(|(text, _)| text.ends_with(&format!(", of the saved session {name}"))),
            "{shown:?}"
        );
        std::fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn the_demo_page_s_launch_with_no_demo_says_why() {
        let mut studio = studio(None);
        frame(&mut studio, &chord(&[Key::LeftControl, Key::Digit3]));
        assert!(shows(
            &mut studio,
            "Not launched yet. Launch builds the project's demo and runs it."
        ));
        press(&mut studio, "Launch");
        assert!(shows(&mut studio, "demo failed"));
        assert!(shows(
            &mut studio,
            "open a project first, to launch its demo"
        ));
    }
}
