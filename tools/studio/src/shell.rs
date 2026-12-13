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
//! folder browser that opens a project or picks a file to import, and the
//! form that imports it.

use std::env;
use std::fmt::Display;
use std::path::{Path, PathBuf};

use nadir::input::{UiEvent, UiEvents};
use nadir::log::{info, warn};
use nadir::prelude::*;
use nadir::render::{UiList, UiScale};
use nadir::{Quit, ScaleFactor, UiSettings, WindowSize};
use nadir_codec::cook_report::{Run, State};
use nadir_debug::{Axis, Chord, DebugInput, DebugUi, Palette, Style, TextStyle, Ui};

use crate::browser::{Browser, Choice, Purpose};
use crate::catalog::AssetKind;
use crate::cook::{Cook, Light, Status};
use crate::import;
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
const COMMANDS: [Entry; 11] = [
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

/// What the user did in the main area's view.
enum Pick {
    Browser(Choice),
    /// A file was imported, at this asset path.
    Imported(String),
    /// Back from the import form to the browser.
    ChooseAnother,
    /// The view closes.
    Close,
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
    /// What the main area shows.
    pub(crate) view: View,
    /// What the user did in it this frame.
    picked: Option<Pick>,
    /// The folder the last file imported came from, and the folder below
    /// the assets it went to, in this run.
    import_from: Option<PathBuf>,
    import_to: Option<String>,
}

impl Studio {
    /// The studio drawn by `ui`, as `saved` left it, which it writes to
    /// `file` when it changes, cooking its projects with the program
    /// `cook`, if it is given.
    pub(crate) fn new(
        ui: DebugUi,
        saved: Saved,
        file: Option<PathBuf>,
        cook: Option<PathBuf>,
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
            view: View::Nothing,
            picked: None,
            import_from: None,
            import_to: None,
        }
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
    fn show(&mut self, size: UVec2, out: &mut UiList) {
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
            view,
            picked,
            ..
        } = self;
        let style = *ui.style();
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
                if frame.chord(entry.chord) {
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
            frame.area("Side", rect, PANEL_PADDING, |ui| {
                side_panel(ui, &style, *page, project, cook);
                focus(ui, &style, Pane::Side, focused);
            });
        }
        let inset = match view {
            View::Nothing => 0.0,
            _ => PANEL_PADDING,
        };
        frame.area("Main", layout.main, inset, |ui| {
            *picked = match view {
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
            };
            focus(ui, &style, Pane::Main, focused);
        });
        if let Some(rect) = layout.bottom {
            frame.area("Bottom", rect, 0.0, |ui| {
                bottom_panel(ui, &style, tab, cook);
                focus(ui, &style, Pane::Bottom, focused);
            });
        }
        frame.area("Status", layout.status, 0.0, |ui| {
            status_bar(ui, &style, project, cook.light());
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
    /// main area; whether one was to quit.
    fn apply(&mut self) -> bool {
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
                    self.view = View::Browse(Browser::new(Purpose::Project, &start));
                }
                Command::ImportFile => self.browse_files(),
                Command::RestartCook => self.cook.restart(),
                Command::ToggleSidePanel => self.saved.side_panel = !self.saved.side_panel,
                Command::ToggleBottomPanel => {
                    self.saved.bottom_panel = !self.saved.bottom_panel;
                }
                Command::Quit => quit = true,
            }
        }
        // The buffer is kept, so that a frame allocates none.
        self.pending = commands;
        self.pending.clear();
        match self.picked.take() {
            None => {}
            Some(Pick::Browser(Choice::Project(root))) => {
                self.saved.project = Some(root);
                self.page = Page::Assets;
                self.view = View::Nothing;
            }
            Some(Pick::Browser(Choice::File(source))) => {
                self.import_from = source.parent().map(Path::to_path_buf);
                self.view = View::Import(ImportForm::new(source, self.import_to.as_deref()));
            }
            Some(Pick::ChooseAnother) => self.browse_files(),
            Some(Pick::Imported(path)) => {
                info!("studio: imported `{path}` into the project's assets");
                self.import_to = path.rsplit_once('/').map(|(folder, _)| folder.to_string());
                self.view = View::Nothing;
            }
            Some(Pick::Browser(Choice::Cancel) | Pick::Close) => self.view = View::Nothing,
        }
        quit
    }

    /// Opens the folder browser to pick a file to import: where the last
    /// came from, or the project's root; or, with no project to import
    /// into, says so.
    fn browse_files(&mut self) {
        self.view = match self.cook.project() {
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
/// changed. On a quit, it stops the cook.
pub(crate) fn draw(world: &World, time: &Frame) {
    let mut studio = world.resource_mut::<Studio>();
    let studio = &mut *studio;
    studio.cook.follow(studio.saved.project.as_deref());
    studio.cook.poll();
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
        studio.show(size, &mut out.ui);
    }
    if studio.apply() {
        studio.cook.stop();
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

/// The side panel: the page's title, the project, and what the page lists:
/// on the Assets page, the project's assets by kind.
fn side_panel(ui: &mut Ui<'_>, style: &Style, page: Page, project: Option<&Path>, cook: &Cook) {
    ui.paint_rect(ui.bounds(), theme::PANEL);
    ui.heading(page.name());
    ui.eyebrow("Project");
    match project {
        Some(path) => mono_line(ui, style.text_secondary, path.display()),
        None => mono_line(ui, style.text_muted, "none"),
    }
    ui.space(None, 0.0);
    if page != Page::Assets {
        ui.label_colored(style.text_muted, page.empty());
        return;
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
        return;
    }
    for (kind, assets) in cook.catalog.groups() {
        ui.eyebrow(format_args!("{} ({})", kind.name(), assets.len()));
        ui.with_id(kind.name(), |ui| {
            for (index, asset) in assets.iter().enumerate() {
                let row = ui.space(None, ui.row_height());
                if !row.intersects(ui.bounds()) {
                    continue;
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
                    ui.hit(format_args!("##asset {index}"), row);
                    ui.tooltip(reason);
                }
            }
        });
    }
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

/// The bottom panel: its tabs, and what the tab shown holds: nothing yet in
/// the Log, the cook's jobs in Cook, and the broken references in
/// Problems.
fn bottom_panel(ui: &mut Ui<'_>, style: &Style, tab: &mut usize, cook: &Cook) {
    ui.paint_rect(ui.bounds(), theme::PANEL);
    ui.tabs(tab, &TABS);
    match *tab {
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
fn status_bar(ui: &mut Ui<'_>, style: &Style, project: Option<&Path>, cook: (Light, &'static str)) {
    let rect = ui.bounds();
    ui.paint_rect(rect, theme::BAR);
    ui.paint_rect(
        Rect::new(rect.min, Vec2::new(rect.max.x, rect.min.y + 1.0)),
        style.line,
    );
    let y = centered(rect, ui.line_height(TextStyle::Mono));
    let mut x = rect.min.x + PANEL_PADDING;
    let cook_color = match cook.0 {
        Light::Idle => style.text_muted,
        Light::Busy => style.busy,
        Light::Ok => style.ok,
        Light::Error => style.error,
    };
    for (color, state) in [(cook_color, cook.1), (style.text_muted, "demo stopped")] {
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
fn mono_line(ui: &mut Ui<'_>, color: Color, text: impl Display) {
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
    use std::num::NonZeroU32;

    use nadir::render::UiDraw;
    use nadir_core::GenIndex;
    use nadir_debug::TextMetrics;

    use super::*;
    use crate::catalog::Catalog;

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

    fn studio(file: Option<PathBuf>) -> Studio {
        let mut ui = DebugUi::new(handle(0), Fixed, handle(1));
        *ui.style_mut() = theme::style(1.0);
        Studio::new(ui, Saved::default(), file, None)
    }

    /// A frame of the studio, after `events`; then what it was asked.
    fn frame(studio: &mut Studio, events: &[UiEvent]) -> bool {
        for &event in events {
            feed(&mut studio.input, event);
        }
        studio.show(SCREEN, &mut UiList::new());
        studio.apply()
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
        studio.show(SCREEN, &mut list);
        assert!(!studio.apply());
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
        assert!(!studio.apply());
        assert_eq!(studio.saved.project.as_deref(), Some(root.as_path()));
        assert_eq!(studio.page, Page::Assets);
        assert!(matches!(studio.view, View::Nothing));
        // `draw` has the cook follow the project; a test's runs no cook.
        studio.cook.follow(studio.saved.project.as_deref());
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
        studio.apply();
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
        studio.apply();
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
}
