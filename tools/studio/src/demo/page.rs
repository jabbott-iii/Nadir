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

//! What the Demo page draws (roadmap M12.5). Its side panel lists the
//! sessions: the live one and the project's saved ones. The main area says
//! where the demo is, with the buttons that launch and stop it, and holds
//! its settings, the graphs of its last two minutes, its crash report, and
//! the last lines of its standard error. The bottom panel's Log tab shows
//! the session's log records and findings through its filters, the newest
//! first, drawing only the rows in view.

use std::fmt::{self, Display, Write as _};

use nadir::log::Level;
use nadir_codec::diagnostics::{Category, Control, Metrics};
use nadir_core::{Color, Rect, Vec2};
use nadir_debug::{Plot, Style, TextStyle, Ui};

use super::session::{Entry, Kind, LEVEL_NAMES, LEVELS, Session};
use super::{Demo, Stage};
use crate::levels::inspector::wrapped;
use crate::shell::{PANEL_PADDING, centered, mono_line};

/// The seconds of metrics the graphs show, the last ones.
pub(crate) const GRAPH_SECONDS: usize = 120;
/// The graphs' height, in UI units.
const GRAPH_HEIGHT: f32 = 36.0;
/// The severities' names, as the settings list them.
const SEVERITY_NAMES: [&str; 3] = ["error", "warn", "info"];
/// The log levels the settings offer: the game's own, then each level.
const LOG_LEVELS: [&str; 6] = ["the game's", "error", "warn", "info", "debug", "trace"];

/// What the user asked on the Demo page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    /// Launch the demo, stopping the one that runs.
    Launch,
    Stop,
    /// Show the saved session of this file's name, or, with `None`, the
    /// live one.
    Open(Option<String>),
}

/// The side panel's list of sessions: the live one, then the saved ones,
/// newest first, the one shown marked; the one clicked.
pub(crate) fn sessions(ui: &mut Ui<'_>, style: &Style, demo: &Demo) -> Option<Act> {
    let mut act = None;
    ui.eyebrow("Sessions");
    let live = match &demo.live_name {
        Some(name) => format!("This run, {name}"),
        None => "This run".to_string(),
    };
    if session_row(ui, style, "##live", &live, demo.opened.is_none()) {
        act = Some(Act::Open(None));
    }
    if demo.sessions.is_empty() {
        ui.label_colored(style.text_muted, "No saved sessions yet.");
    }
    ui.with_id("saved", |ui| {
        for (index, name) in demo.sessions.iter().enumerate() {
            let open = demo
                .opened
                .as_ref()
                .is_some_and(|opened| &opened.name == name);
            if session_row(ui, style, format_args!("##{index}"), name, open) {
                act = Some(Act::Open(Some(name.clone())));
            }
        }
    });
    act
}

/// A row of the list of sessions, marked if `open`; whether it was
/// clicked.
fn session_row(ui: &mut Ui<'_>, style: &Style, key: impl Display, text: &str, open: bool) -> bool {
    let row = ui.space(None, ui.row_height());
    if !row.intersects(ui.bounds()) {
        return false;
    }
    let hit = ui.hit(key, row);
    if open {
        ui.paint_rect(row, style.row_selected);
    } else if hit.hovered {
        ui.paint_rect(row, style.row_hover);
    }
    let y = centered(row, ui.line_height(TextStyle::Mono));
    ui.paint_text(
        Vec2::new(row.min.x, y),
        TextStyle::Mono,
        style.text_secondary,
        text,
    );
    hit.clicked
}

/// The main area of the Demo page; what the user asked of it.
pub(crate) fn main(ui: &mut Ui<'_>, style: &Style, demo: &mut Demo) -> Option<Act> {
    let mut act = None;
    ui.heading("Demo");
    ui.horizontal(|ui| {
        let launch = if demo.is_running() {
            "Restart"
        } else {
            "Launch"
        };
        if ui.button(launch).clicked {
            act = Some(Act::Launch);
        }
        ui.tooltip("F5");
        if demo.is_running() {
            if ui.button("Stop").clicked {
                act = Some(Act::Stop);
            }
            ui.tooltip("Ctrl+F5");
        }
    });
    stage(ui, style, demo);
    if let Some(crash) = &demo.crash {
        ui.eyebrow("Crash report");
        mono_line(ui, style.text_secondary, crash.path.display());
        match &crash.text {
            Ok(text) => {
                for line in text.lines() {
                    mono_line(ui, style.text, OneLine(line));
                }
            }
            Err(why) => wrapped(ui, style.error, &format!("It cannot be read: {why}.")),
        }
    }
    settings(ui, style, demo);
    if let Some(opened) = &demo.opened {
        ui.eyebrow("Saved session");
        mono_line(ui, style.text_secondary, &opened.name);
        session(ui, style, &opened.session);
    } else {
        ui.eyebrow("This run");
        session(ui, style, &demo.live);
    }
    if !demo.errors.is_empty() {
        ui.eyebrow("Standard error, the last lines");
        for line in &demo.errors {
            mono_line(ui, style.text_secondary, OneLine(line));
        }
    }
    act
}

/// Where the demo is, in a line or two.
fn stage(ui: &mut Ui<'_>, style: &Style, demo: &Demo) {
    match &demo.stage {
        Stage::Idle => ui.label_colored(
            style.text_muted,
            "Not launched yet. Launch builds the project's demo and runs it.",
        ),
        Stage::Finding { .. } => ui.label_colored(
            style.busy,
            "Cargo lists the project's packages, to find the demo.",
        ),
        Stage::Building { package, .. } => ui.label_colored(
            style.busy,
            format_args!("Cargo builds the demo, `{}`.", package.name),
        ),
        Stage::Running { .. } => {
            ui.label_colored(style.ok, "The demo runs.");
            if let Some(program) = &demo.program {
                mono_line(ui, style.text_secondary, program.display());
            }
        }
        Stage::Failed(why) => wrapped(ui, style.error, why),
        Stage::Stopped => ui.label_colored(style.text_muted, "The studio stopped the demo."),
        Stage::Ended(ending) => {
            let (color, text) = match ending.code {
                _ if demo.crash.is_some() => (style.error, "The demo crashed"),
                Some(0) => (style.text_secondary, "The demo ended"),
                Some(_) => (style.error, "The demo failed"),
                None => (style.error, "The demo was ended from outside"),
            };
            ui.label_colored(color, format_args!("{text}: {}.", ending.status));
        }
    }
    if demo.unsent > 0 {
        wrapped(
            ui,
            style.busy,
            &format!(
                "{} settings were not sent, as the demo did not take the ones before in time: \
                 it may not run as they show.",
                demo.unsent
            ),
        );
    }
}

/// The settings the studio sends the demo, each sent as it changes.
fn settings(ui: &mut Ui<'_>, style: &Style, demo: &mut Demo) {
    ui.eyebrow("Checks");
    ui.label_colored(
        style.text_muted,
        "Each category's checks, and the least severe finding sent.",
    );
    let mut changed = Vec::new();
    for (index, category) in Category::ALL.iter().enumerate() {
        let Some((on, level)) = demo.settings.categories.get_mut(index) else {
            continue;
        };
        let mut edited = false;
        ui.with_id(index, |ui| {
            ui.horizontal(|ui| {
                let switched = ui.checkbox(format_args!("{}##on", category.name()), on);
                let leveled = ui.combo("##level", level, &SEVERITY_NAMES);
                edited = switched.changed || leveled.changed;
            });
        });
        if edited {
            changed.extend(demo.settings.category(index));
        }
    }
    let mut log = demo.settings.log.map_or(0, |level| level + 1);
    if ui.combo("Log level", &mut log, &LOG_LEVELS).changed {
        demo.settings.log = log.checked_sub(1);
        changed.extend(demo.settings.log_level());
    }
    ui.eyebrow("Checks seen");
    if demo.settings.checks.is_empty() {
        ui.label_colored(style.text_muted, "No finding has named a check yet.");
    }
    ui.with_id("checks", |ui| {
        for (index, (name, on)) in demo.settings.checks.iter_mut().enumerate() {
            ui.with_id(index, |ui| {
                ui.horizontal(|ui| {
                    if ui.checkbox("##on", on).changed {
                        changed.push(Control::Check {
                            name: name.clone(),
                            on: *on,
                        });
                    }
                    ui.label_colored(style.text_secondary, OneLine(name));
                });
            });
        }
    });
    for control in changed {
        demo.send(control);
    }
}

/// What a session holds: its game, its entries, and the lines passed over;
/// and the graphs of its last metrics.
fn session(ui: &mut Ui<'_>, style: &Style, session: &Session) {
    match &session.game {
        Some((game, engine)) => {
            mono_line(
                ui,
                style.text_secondary,
                format_args!("{game}, on {engine}"),
            );
        }
        None => ui.label_colored(style.text_muted, "No records yet."),
    }
    let kept = session.entries().len();
    let forgotten = session.forgotten();
    if kept > 0 || forgotten > 0 {
        ui.label_colored(
            style.text_secondary,
            format_args!(
                "{kept} log records and findings kept, {forgotten} older ones forgotten: the Log \
                 tab shows them."
            ),
        );
    }
    if let Some(total) = session.dropped {
        ui.label_colored(
            style.busy,
            format_args!("The demo dropped {total} records, all told, writing too fast."),
        );
    }
    for problem in [&session.broken, &session.unsaved].into_iter().flatten() {
        wrapped(ui, style.error, problem);
    }
    if let Some(Some(why)) = &session.ended {
        wrapped(ui, style.error, &format!("Its records ended: {why}."));
    }
    if session.passed_over > 0 {
        ui.label_colored(
            style.busy,
            format_args!("{} lines passed over:", session.passed_over),
        );
        for note in &session.notes {
            mono_line(ui, style.text_secondary, OneLine(note));
        }
    }
    graphs(ui, style, session);
}

/// A graph of the metrics: its name, its value of a second, and the last
/// second's, as text.
type Graph = (&'static str, fn(&Metrics) -> f32, String);

/// `us` microseconds in milliseconds.
fn millis(us: u64) -> f32 {
    us as f32 / 1000.0
}

/// The graphs of the session's last [`GRAPH_SECONDS`] seconds of metrics,
/// each with its last value.
fn graphs(ui: &mut Ui<'_>, style: &Style, session: &Session) {
    ui.eyebrow("The last two minutes");
    let Some(last) = session.metrics.back() else {
        ui.label_colored(
            style.text_muted,
            "No metrics yet: the demo sends them once a second.",
        );
        return;
    };
    let skip = session.metrics.len().saturating_sub(GRAPH_SECONDS);
    let graphs: [Graph; 9] = [
        (
            "frame, mean",
            |m| millis(m.frame_us_mean),
            format!("{:.2} ms", millis(last.frame_us_mean)),
        ),
        (
            "frame, most",
            |m| millis(m.frame_us_max),
            format!("{:.2} ms", millis(last.frame_us_max)),
        ),
        (
            "tick, mean",
            |m| millis(m.tick_us_mean),
            format!("{:.2} ms", millis(last.tick_us_mean)),
        ),
        (
            "tick, most",
            |m| millis(m.tick_us_max),
            format!("{:.2} ms", millis(last.tick_us_max)),
        ),
        ("entities", |m| m.entities as f32, last.entities.to_string()),
        (
            "draw calls",
            |m| m.draw_calls as f32,
            last.draw_calls.to_string(),
        ),
        ("sprites", |m| m.sprites as f32, last.sprites.to_string()),
        ("voices", |m| m.voices as f32, last.voices.to_string()),
        (
            "allocations",
            |m| m.allocations as f32,
            last.allocations.to_string(),
        ),
    ];
    for (name, value, text) in graphs {
        let values = session.metrics.iter().skip(skip).map(value);
        let top = values.clone().fold(0.0_f32, f32::max).max(1.0);
        let mut plot = Plot::new(0.0..=top);
        plot.height = GRAPH_HEIGHT;
        ui.plot(format_args!("{name}: {text}##{name}"), values, plot);
    }
}

/// The Log tab: the filters, then the entries they show, the newest
/// first.
pub(crate) fn log_tab(ui: &mut Ui<'_>, style: &Style, demo: &mut Demo) {
    let session = demo.shown();
    if session.entries().len() == 0 && session.forgotten() == 0 {
        row_line(ui, style.text_muted, "Nothing logged yet.");
        return;
    }
    let filter = &mut demo.filter;
    ui.horizontal(|ui| {
        // The panel's padding, as the other tabs' lines have.
        ui.space(Some(PANEL_PADDING - style.spacing), 0.0);
        // Each name before its control, as a control's own label after it
        // would sit beside the next control.
        ui.label("Level");
        ui.combo("##level", &mut filter.level, &LEVEL_NAMES);
        ui.label("Kind");
        ui.combo("##kind", &mut filter.kind, &Kind::NAMES);
        ui.label("Entity");
        ui.text_input("##entity", &mut filter.entity);
        ui.tooltip("12, 12v3 or #7: an index, an index and generation, or a save id");
        ui.label("Text");
        ui.text_input("##text", &mut filter.text);
    });
    let showing_saved = demo.opened.as_ref().map(|opened| opened.name.clone());
    let session = demo.shown();
    let count = session.shown_len();
    let kept = session.entries().len();
    let mut line = String::new();
    let _ = write!(line, "{count} of {kept} entries");
    if session.forgotten() > 0 {
        let _ = write!(line, ", {} older ones forgotten", session.forgotten());
    }
    if let Some(name) = showing_saved {
        let _ = write!(line, ", of the saved session {name}");
    }
    row_line(ui, style.text_muted, &line);
    let height = ui.row_height();
    let block = ui.space(None, height * count as f32);
    let view = ui.bounds();
    if !block.intersects(view) || count == 0 {
        return;
    }
    // Only the rows in view: a session holds up to 100,000.
    let first = ((view.min.y - block.min.y) / height).floor().max(0.0) as usize;
    let last = (((view.max.y - block.min.y) / height).ceil().max(0.0) as usize).min(count);
    for row in first..last {
        let Some(entry) = session.shown_at(count - 1 - row) else {
            continue;
        };
        let rect = Rect::from_min_size(
            Vec2::new(block.min.x, block.min.y + row as f32 * height),
            Vec2::new(block.width(), height),
        );
        let y = centered(rect, ui.line_height(TextStyle::Mono));
        ui.paint_text(
            Vec2::new(rect.min.x + PANEL_PADDING, y),
            TextStyle::Mono,
            level_color(style, entry.level()),
            EntryLine(entry),
        );
    }
}

/// A line of the Log tab's in the mono font, in from the panel's edge.
fn row_line(ui: &mut Ui<'_>, color: Color, text: &str) {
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

/// The color of an entry of `level`.
fn level_color(style: &Style, level: Level) -> Color {
    match level {
        Level::Error => style.error,
        Level::Warn => style.busy,
        Level::Info => style.text,
        Level::Debug | Level::Trace => style.text_secondary,
    }
}

/// The name of `level`, as the filter lists it.
fn level_name(level: Level) -> &'static str {
    LEVELS
        .iter()
        .position(|&each| each == level)
        .and_then(|index| LEVEL_NAMES.get(index))
        .copied()
        .unwrap_or("trace")
}

/// An entry as the Log tab's row shows it, on one line: the tick, the
/// level, the log's target or the finding's category and check, its
/// entity and count, and the message.
struct EntryLine<'a>(&'a Entry);

impl Display for EntryLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entry = self.0;
        write!(f, "{:>8} {:<5} ", entry.tick(), level_name(entry.level()))?;
        match entry {
            Entry::Log(log) => write!(f, "{}: {}", OneLine(&log.target), OneLine(&log.message)),
            Entry::Finding(finding) => {
                write!(f, "{}/{}", finding.category.name(), OneLine(&finding.check))?;
                if let Some(entity) = &finding.entity {
                    write!(f, " {}v{}", entity.index, entity.generation)?;
                    if let Some(save) = entity.save_id {
                        write!(f, " #{save}")?;
                    }
                }
                write!(f, ": {}", OneLine(&finding.message))?;
                if finding.count.get() > 1 {
                    write!(f, " (x{})", finding.count)?;
                }
                Ok(())
            }
        }
    }
}

/// Text on one line: each control character, a line break or a tab, a
/// space.
struct OneLine<'a>(&'a str);

impl Display for OneLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = self.0.split(char::is_control);
        if let Some(first) = parts.next() {
            f.write_str(first)?;
        }
        for part in parts {
            f.write_char(' ')?;
            f.write_str(part)?;
        }
        Ok(())
    }
}
