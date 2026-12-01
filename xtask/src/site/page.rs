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

//! What the site shows, and the HTML of its parts: the build, the
//! recordings, the download, the features, the roadmap, and the diagram
//! files, filled into the placeholders of the pages' templates. Everything
//! taken from them is escaped here. Also `llms.txt`, from `site/llms.txt`:
//! the same, as plain text for language models. Which pages there are, and
//! their heads, are in [`super::pages`].

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::features::{Feature, Status};

use super::markdown::{self, Document};

/// The site's address, which its metadata gives every file it names under.
pub(crate) const SITE_URL: &str = "https://jabbott.dev/Nadir/";

/// The commit the site was built from, and the workspace at it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Build {
    /// The full commit ID.
    pub(crate) commit: String,
    /// The commit's date, `YYYY-MM-DD`.
    pub(crate) date: String,
    /// The commit's date and time, in ISO 8601 with its offset, such as
    /// `2026-10-31T21:28:48-07:00`.
    pub(crate) time: String,
    /// The first line of its message.
    pub(crate) subject: String,
    /// The pinned toolchain, such as `1.99.0`.
    pub(crate) toolchain: String,
    /// The workspace's packages.
    pub(crate) crates: usize,
    /// The packages from outside the workspace.
    pub(crate) third_party: usize,
    /// `nadir_engine`'s version, such as `0.4.0`, which every crate of the
    /// workspace that crates.io gets shares.
    pub(crate) version: String,
    /// The repository's web address, with no `/` at the end.
    pub(crate) repository: String,
}

impl Build {
    /// The commit's first 7 characters.
    pub(crate) fn short(&self) -> &str {
        self.commit.get(..7).unwrap_or(&self.commit)
    }

    /// The version as a game's `Cargo.toml` asks for it: its major and
    /// minor parts, such as `0.4`, which Cargo reads as "0.4.0 or any later
    /// 0.4 release".
    pub(crate) fn requirement(&self) -> &str {
        let mut dots = self.version.match_indices('.');
        match dots.nth(1) {
            Some((at, _)) => &self.version[..at],
            None => &self.version,
        }
    }
}

/// A scene of the sandbox the site shows.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Scene {
    /// Its `--scene` name, which names its files.
    pub(crate) name: &'static str,
    /// Its tab.
    pub(crate) title: &'static str,
    /// What it shows.
    pub(crate) caption: &'static str,
    /// The frame its poster image is.
    pub(crate) poster_frame: u32,
}

/// What a capture saw: the sandbox's `capture.json`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Capture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) fps: u32,
    pub(crate) frames: u32,
    pub(crate) ticks: u64,
    pub(crate) world_hash: String,
    pub(crate) mean_sprites: f64,
    pub(crate) mean_batches: f64,
    pub(crate) mean_tiles: f64,
    pub(crate) mean_tick_ms: f64,
    pub(crate) longest_tick_ms: f64,
    pub(crate) renderer: String,
}

/// A scene, and what its capture saw.
#[derive(Debug, PartialEq)]
pub(crate) struct Recording {
    pub(crate) scene: &'static Scene,
    pub(crate) capture: Capture,
}

/// The sandbox, packed for download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Download {
    /// The file's name, in `downloads/`.
    pub(crate) file: String,
    /// Its size.
    pub(crate) bytes: u64,
    /// Its SHA-256, in hex.
    pub(crate) sha256: String,
    /// The oldest glibc the sandbox runs on, such as `2.34`, if it names
    /// one.
    pub(crate) glibc: Option<String>,
}

/// A milestone of the roadmap, and its tasks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Milestone {
    /// Its ID, such as `M5`.
    pub(crate) id: String,
    /// Its title, such as `Content pipeline`, in Markdown.
    pub(crate) title: String,
    /// Its `**Goal:**` paragraph, in Markdown, or empty.
    pub(crate) goal: String,
    /// How many of its tasks are ticked.
    pub(crate) done: usize,
    /// How many tasks it has.
    pub(crate) total: usize,
    /// Its tasks, in the roadmap's order.
    pub(crate) tasks: Vec<RoadmapTask>,
}

impl Milestone {
    /// `done`, `active` (some tasks ticked), or `todo`: a milestone with no
    /// tasks counts as done.
    fn state(&self) -> &'static str {
        if self.done == self.total {
            "done"
        } else if self.done > 0 {
            "active"
        } else {
            "todo"
        }
    }
}

/// A task of the roadmap, as the site lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RoadmapTask {
    /// Its ID, such as `M3.4`.
    pub(crate) id: String,
    /// Its title, in Markdown.
    pub(crate) title: String,
    /// Whether its box is ticked.
    pub(crate) done: bool,
    /// What its `⏳ needs` lines wait for, such as `Windows`, each once: an
    /// open task whose code is written but must still be checked there.
    pub(crate) needs: Vec<String>,
}

/// An item of the roadmap's backlog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BacklogItem {
    /// What would be built, in Markdown.
    pub(crate) item: String,
    /// What would put it on the roadmap, in Markdown.
    pub(crate) trigger: String,
}

/// A file of `diagrams/`, as an Architecture page shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Diagrams {
    /// The page it is on, a key of [`super::pages::PAGES`].
    pub(crate) page: &'static str,
    /// Its path in the repository, such as `diagrams/c4-architecture.md`.
    pub(crate) file: &'static str,
    /// Its prose and its diagrams, drawn.
    pub(crate) document: Document,
}

/// The developer's guide, as the home page counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Guide {
    /// Its `<h2>` sections.
    pub(crate) sections: usize,
    /// Its programs, each one of the engine's examples.
    pub(crate) examples: usize,
}

/// Everything the site shows.
pub(crate) struct Site<'a> {
    pub(crate) build: &'a Build,
    pub(crate) recordings: &'a [Recording],
    pub(crate) download: &'a Download,
    pub(crate) milestones: &'a [Milestone],
    pub(crate) backlog: &'a [BacklogItem],
    /// The features, each with how far it has come, in the file's order.
    pub(crate) features: &'a [(Feature, Status)],
    /// The diagram files, one an Architecture page.
    pub(crate) diagrams: &'a [Diagrams],
    pub(crate) guide: Guide,
}

impl Site<'_> {
    /// The diagrams of the page `page`, if it shows a diagram file.
    pub(crate) fn diagrams_of(&self, page: &str) -> Option<&Diagrams> {
        self.diagrams.iter().find(|diagrams| diagrams.page == page)
    }

    /// How many diagrams the Architecture pages draw.
    pub(crate) fn diagram_count(&self) -> usize {
        self.diagrams
            .iter()
            .map(|diagrams| diagrams.document.diagrams)
            .sum()
    }

    /// The first recording, whose poster stands for the site where a
    /// picture is wanted.
    pub(crate) fn first(&self) -> Option<&Recording> {
        self.recordings.first()
    }
}

/// `template` with each `{{name}}` replaced by its value. A value is put in
/// as it is, and not searched for placeholders itself.
///
/// # Errors
///
/// Names a placeholder that has no value, or a `{{` left open.
pub(crate) fn fill(template: &str, values: &BTreeMap<&str, String>) -> Result<String, String> {
    let mut out = String::with_capacity(template.len() * 2);
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after
            .find("}}")
            .ok_or_else(|| "the template has a `{{` with no `}}`".to_string())?;
        let name = &after[..end];
        let value = values
            .get(name)
            .ok_or_else(|| format!("the template's `{{{{{name}}}}}` has no value"))?;
        out.push_str(value);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

/// A page body's template without the comments it starts with, its
/// license and what it is, which are for the repository's readers and
/// would otherwise land in the middle of the page.
pub(crate) fn without_leading_comments(template: &str) -> &str {
    let mut rest = template.trim_start();
    while let Some(after) = rest.strip_prefix("<!--") {
        match after.find("-->") {
            Some(end) => rest = after[end + 3..].trim_start(),
            None => return rest,
        }
    }
    rest
}

/// An example's code as the guide shows it: without the license header and
/// the doc comment it starts with, which are for the repository's readers,
/// and without the line break after its last line.
pub(crate) fn example_code(source: &str) -> &str {
    let mut rest = source;
    loop {
        let line_end = rest.find('\n').map_or(rest.len(), |at| at + 1);
        let line = rest[..line_end].trim();
        if line.starts_with("//") || line.is_empty() {
            if line_end == rest.len() {
                return "";
            }
            rest = &rest[line_end..];
        } else {
            return rest.trim_end();
        }
    }
}

/// The guide's `{{example_<name>}}` placeholders, each filled with its
/// example's `source` as [`example_code`] shows it, escaped.
pub(crate) fn example_values(sources: &[(&'static str, String)]) -> BTreeMap<&'static str, String> {
    sources
        .iter()
        .map(|(name, source)| (*name, escape(example_code(source))))
        .collect()
}

/// The features by status, and the roadmap's tasks.
pub(crate) struct Counts {
    pub(crate) shipped: usize,
    pub(crate) in_progress: usize,
    pub(crate) planned: usize,
    pub(crate) done: usize,
    pub(crate) total: usize,
}

impl Counts {
    pub(crate) fn of(site: &Site) -> Self {
        let count = |status| {
            site.features
                .iter()
                .filter(|(_, other)| *other == status)
                .count()
        };
        Self {
            shipped: count(Status::Shipped),
            in_progress: count(Status::InProgress),
            planned: count(Status::Planned),
            done: site.milestones.iter().map(|milestone| milestone.done).sum(),
            total: site
                .milestones
                .iter()
                .map(|milestone| milestone.total)
                .sum(),
        }
    }

    /// The sentences about the features' statuses.
    fn features_lede(&self, version: &str) -> String {
        format!(
            "{} shipped, {} in progress, and {} planned. Each feature's status comes from the \
             roadmap's ticked tasks at commit {version}, so the list changes as tasks are done.",
            self.shipped, self.in_progress, self.planned
        )
    }
}

/// The packages from outside the workspace, as the site says it.
fn third_party(build: &Build) -> String {
    match build.third_party {
        0 => "None".to_string(),
        n => n.to_string(),
    }
}

// Each build's media and download have the same names, so their addresses
// carry the commit, `version`, as the stylesheet's and script's do: a page
// and the files it names stay together through the caches.

/// A scene's file, `media/<scene>.<extension>`, relative to the site's
/// root.
pub(crate) fn media(scene: &Scene, extension: &str, version: &str) -> String {
    format!("media/{}.{extension}?v={version}", scene.name)
}

/// The download's file, relative to the site's root.
pub(crate) fn download_path(download: &Download, version: &str) -> String {
    format!("downloads/{}?v={version}", download.file)
}

/// What the download needs besides Linux on x86_64.
pub(crate) fn requirements(download: &Download) -> String {
    let glibc = download.glibc.as_ref().map_or(String::new(), |glibc| {
        format!(" and glibc {glibc} or newer")
    });
    format!("X11 with OpenGL 3.3{glibc}")
}

/// The value of every placeholder the pages' bodies share, as HTML. The
/// pages that show the scenes, the download, the features, and the
/// roadmap are one folder below the site's root, so the files and pages
/// those name start with `../`.
pub(crate) fn values(site: &Site) -> BTreeMap<&'static str, String> {
    let build = site.build;
    let counts = Counts::of(site);
    let version = build.short();
    let mut values = BTreeMap::new();
    let mut set = |name, value: String| {
        values.insert(name, value);
    };
    set(
        "year",
        escape(build.date.get(..4).unwrap_or(build.date.as_str())),
    );
    set("commit", escape(&build.commit));
    set("commit_short", escape(version));
    set(
        "commit_url",
        escape(&format!("{}/commit/{}", build.repository, build.commit)),
    );
    set("commit_date", escape(&build.date));
    set("commit_subject", escape(&build.subject));
    set("repository_url", escape(&build.repository));
    set("toolchain", escape(&build.toolchain));
    set("crates", build.crates.to_string());
    set("third_party", third_party(build));
    set("engine_version", escape(&build.version));
    set("engine_requirement", escape(build.requirement()));
    set("tasks_done", counts.done.to_string());
    set("tasks_total", counts.total.to_string());
    set("scene_label", plural(site.recordings.len(), "scene"));
    set("scene_tabs", scene_tabs(site.recordings));
    set("scenes", scenes(site.recordings, version));
    set(
        "download",
        download(site.download, version, &build.repository),
    );
    set("features_count", site.features.len().to_string());
    set("features_shipped", counts.shipped.to_string());
    set(
        "feature_filters",
        feature_filters(
            site.features.len(),
            counts.shipped,
            counts.in_progress,
            counts.planned,
        ),
    );
    set("features_lede", escape(&counts.features_lede(version)));
    set("feature_areas", feature_areas(site.features));
    set("feature_groups", feature_groups(site.features));
    set("roadmap", roadmap(site.milestones));
    set("backlog", backlog(site.backlog));
    set("guide_sections", site.guide.sections.to_string());
    set("guide_examples", site.guide.examples.to_string());
    set("diagram_count", site.diagram_count().to_string());
    values
}

/// The scenes' tabs.
fn scene_tabs(recordings: &[Recording]) -> String {
    let mut html = String::new();
    for (index, recording) in recordings.iter().enumerate() {
        let name = escape(recording.scene.name);
        let first = index == 0;
        let _ = writeln!(
            html,
            "            <button class=\"chip{}\" type=\"button\" role=\"tab\" id=\"tab-{name}\" \
             aria-controls=\"scene-{name}\" aria-selected=\"{first}\"{}>{}</button>",
            if first { " is-active" } else { "" },
            if first { "" } else { " tabindex=\"-1\"" },
            escape(recording.scene.title),
        );
    }
    trim_line_end(html)
}

/// Each scene: its video, what it shows, and what its capture saw. Each is
/// labeled by its title, and becomes a tab panel only when `nadir.js`
/// shows the tabs: without it, the scenes show one under the other.
/// `version` goes on the media's addresses.
fn scenes(recordings: &[Recording], version: &str) -> String {
    let mut html = String::new();
    for (index, recording) in recordings.iter().enumerate() {
        let scene = recording.scene;
        let capture = &recording.capture;
        let name = escape(scene.name);
        let seconds = f64::from(capture.frames) / f64::from(capture.fps.max(1));
        let _ = write!(
            html,
            "        <figure class=\"nadir-scene\" id=\"scene-{name}\" \
             aria-labelledby=\"title-{name}\" data-scene=\"{name}\">\n\
             \x20         <div class=\"nadir-screen\">\n\
             \x20           <video class=\"nadir-video\" width=\"{w}\" height=\"{h}\" \
             poster=\"../media/{name}.png?v={version}\" preload=\"{preload}\" muted loop \
             playsinline controls{autoplay}>\n\
             \x20             <source src=\"../media/{name}.webm?v={version}\" type=\"video/webm\">\n\
             \x20             <p>This browser cannot play WebM (VP9) video.</p>\n\
             \x20           </video>\n\
             \x20         </div>\n\
             \x20         <figcaption class=\"nadir-scene__caption\">\n\
             \x20           <h3 class=\"nadir-scene__title\" id=\"title-{name}\">{title}</h3>\n\
             \x20           <p class=\"nadir-scene__text\">{caption}</p>\n\
             \x20           <dl class=\"spec nadir-stats\">\n\
             \x20             <div><dt>Frames</dt><dd>{frames} in {seconds:.0} s, a tick each</dd></div>\n\
             \x20             <div><dt>Sprites a frame</dt><dd>{sprites}</dd></div>\n\
             \x20             <div><dt>Sprite batches</dt><dd>{batches}</dd></div>\n\
             \x20             <div><dt>Tiles a frame</dt><dd>{tiles}</dd></div>\n\
             \x20             <div><dt>Mean tick</dt><dd>{tick:.3} ms <small>longest {longest:.3}</small></dd></div>\n\
             \x20             <div><dt>World hash</dt><dd class=\"nadir-mono\">{hash}</dd></div>\n\
             \x20           </dl>\n\
             \x20           <p class=\"nadir-scene__note\">Drawn offscreen at {cw} × {ch} by \
             {renderer} on the CI runner, and encoded at twice the size.</p>\n\
             \x20         </figcaption>\n\
             \x20       </figure>\n",
            w = capture.width * 2,
            h = capture.height * 2,
            preload = if index == 0 { "auto" } else { "none" },
            autoplay = if index == 0 { " autoplay" } else { "" },
            title = escape(scene.title),
            caption = escape(scene.caption),
            frames = thousands(u64::from(capture.frames)),
            sprites = thousands(capture.mean_sprites.round() as u64),
            batches = one_place(capture.mean_batches),
            tiles = thousands(capture.mean_tiles.round() as u64),
            tick = capture.mean_tick_ms,
            longest = capture.longest_tick_ms,
            hash = escape(&capture.world_hash),
            cw = capture.width,
            ch = capture.height,
            renderer = escape(&capture.renderer),
            version = escape(version),
        );
    }
    trim_line_end(html)
}

/// The download button and what it gets. `version` goes on its address,
/// and `repository` names where the releases are.
fn download(download: &Download, version: &str, repository: &str) -> String {
    let file = escape(&download.file);
    format!(
        "        <div class=\"nadir-download\">\n\
         \x20         <a class=\"btn btn--amber btn--block\" href=\"../{path}\" \
         download=\"{file}\">\
         <svg class=\"icon\" viewBox=\"0 0 24 24\" width=\"18\" height=\"18\" aria-hidden=\"true\" \
         focusable=\"false\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" \
         stroke-linecap=\"square\"><path d=\"M12 4v11M7 10l5 5 5-5M5 20h14\"/></svg>\
         <span>Download for Linux</span></a>\n\
         \x20         <p class=\"nadir-download__meta\">The sandbox, as this build drew \
         it: x86_64, for {requirements} &middot; {size} &middot; <span \
         class=\"nadir-mono\">{file}</span></p>\n\
         \x20         <p class=\"nadir-download__meta\">SHA-256 <span class=\"nadir-mono \
         nadir-hash\">{sha}</span></p>\n\
         \x20         <p class=\"nadir-download__meta\">Unpack it and run \
         <code>./sandbox</code>; its README names the scenes and keys. The \
         <a href=\"{repository}/releases\">releases</a> carry the sandbox and the cook of \
         each tagged version for Windows, macOS, and Linux on x86_64 and aarch64. On \
         Windows and macOS, the sandbox's window stays empty until the engine can draw \
         there: its OpenGL contexts on those systems are roadmap tasks M2.6 and \
         M2.7.</p>\n\
         \x20       </div>",
        repository = escape(repository),
        path = escape(&download_path(download, version)),
        requirements = escape(&requirements(download)),
        size = escape(&megabytes(download.bytes)),
        sha = escape(&download.sha256),
    )
}

/// The status filters, with how many features each shows.
fn feature_filters(all: usize, shipped: usize, in_progress: usize, planned: usize) -> String {
    let filters = [
        ("all", "All", all),
        ("shipped", "Shipped", shipped),
        ("in-progress", "In progress", in_progress),
        ("planned", "Planned", planned),
    ];
    let mut html = String::new();
    for (key, label, count) in filters {
        let active = key == "all";
        let _ = writeln!(
            html,
            "          <button class=\"chip{}\" type=\"button\" data-status-filter=\"{key}\" \
             aria-pressed=\"{active}\">{label} <span class=\"chip__count\">{count}</span></button>",
            if active { " is-active" } else { "" },
        );
    }
    trim_line_end(html)
}

/// The areas of `docs/features.jsonc`, in the order the Features page
/// shows them, each with a sentence on what it covers. An area the file
/// names that this list lacks comes after these, with no sentence.
const AREAS: &[(&str, &str)] = &[
    (
        "Core",
        "The foundations the other crates stand on: math, color, and geometry; handles, \
         hashing, and random numbers; logging, time, and test tools.",
    ),
    (
        "Platform",
        "The engine's own bindings to each operating system: windows and their events, log \
         files and error dialogs, sound output, and gamepads.",
    ),
    (
        "Graphics",
        "Drawing through the engine's own small graphics interface: OpenGL 3.3 today, Metal \
         on macOS planned. Sprites, tilemaps, animation, and bitmap text.",
    ),
    (
        "Simulation",
        "The game's state and rules: the fixed-tick main loop, input actions, the entity \
         component system (ECS) and reflection, collision, pathfinding, game states and \
         menus, and scripting to come.",
    ),
    (
        "Audio",
        "The mixer that plays a game's sound: its voices, buses, positional sound, and \
         streamed music.",
    ),
    (
        "Content",
        "How art, sound, levels, and data reach the game: JSON, image, sound, and \
         compression formats, asset loading, levels and prefabs, pack files, and saves.",
    ),
    (
        "Tools",
        "What helps while a game is made: the asset cook, hot reload, and the developer \
         tools drawn over the game.",
    ),
    (
        "Quality",
        "How the engine stays correct and fast: no third-party crates, checks on every \
         push, fuzzing and benchmarks, golden-image tests, and deterministic replays.",
    ),
    (
        "Release",
        "Getting a game to its players: crash reports, a complete level, signed packages, \
         and release readiness.",
    ),
];

/// The areas the features belong to, in [`AREAS`]' order, then those it
/// lacks in the order the file first names them.
fn areas(features: &[(Feature, Status)]) -> Vec<&str> {
    let mut areas: Vec<&str> = AREAS
        .iter()
        .map(|(area, _)| *area)
        .filter(|area| features.iter().any(|(feature, _)| feature.area == *area))
        .collect();
    for (feature, _) in features {
        if !areas.contains(&feature.area.as_str()) {
            areas.push(&feature.area);
        }
    }
    areas
}

/// The anchor of an area's group on the Features page.
fn area_id(area: &str) -> String {
    format!("area-{}", markdown::slug(area))
}

/// The anchor of a roadmap task on the Demos and Plans page, such as
/// `task-m3-4` for `M3.4`.
pub(crate) fn task_anchor(id: &str) -> String {
    format!("task-{}", markdown::slug(id))
}

/// The list of areas beside the features, each a link to its group, with
/// how many features it has.
fn feature_areas(features: &[(Feature, Status)]) -> String {
    let mut html = String::new();
    for area in areas(features) {
        let count = features
            .iter()
            .filter(|(feature, _)| feature.area == area)
            .count();
        let _ = writeln!(
            html,
            "          <li><a href=\"#{}\">{}</a> <span class=\"nadir-count\">{count}</span></li>",
            area_id(area),
            escape(area),
        );
    }
    trim_line_end(html)
}

/// A group for each area, with a card for each of its features, which
/// links each of its tasks to the roadmap.
fn feature_groups(features: &[(Feature, Status)]) -> String {
    let mut html = String::new();
    let mut ids = Vec::new();
    for area in areas(features) {
        let intro = AREAS
            .iter()
            .find(|(other, _)| *other == area)
            .map_or(String::new(), |(_, intro)| {
                format!("\n        <p class=\"group__intro\">{}</p>", escape(intro))
            });
        let own: Vec<_> = features
            .iter()
            .filter(|(feature, _)| feature.area == area)
            .collect();
        let _ = write!(
            html,
            "      <section class=\"group\" id=\"{id}\" aria-labelledby=\"{id}-title\" \
             data-group>\n\
             \x20       <div class=\"section-head\">\n\
             \x20         <h2 class=\"section-title\" id=\"{id}-title\">{name}</h2>\n\
             \x20         <span class=\"section-head__count\">{count}</span>\n\
             \x20       </div>{intro}\n\
             \x20       <ul class=\"item-grid\">\n",
            id = area_id(area),
            name = escape(area),
            count = plural(own.len(), "feature"),
        );
        for (feature, status) in own {
            let mut id = markdown::slug(&feature.name);
            while ids.contains(&id) {
                id.push_str("-2");
            }
            ids.push(id.clone());
            let key = status_key(*status);
            let tasks: Vec<String> = feature
                .tasks
                .iter()
                .map(|task| {
                    format!(
                        "<li><a class=\"tag\" href=\"../demos-and-plans/#{}\">{}</a></li>",
                        task_anchor(task),
                        escape(task)
                    )
                })
                .collect();
            let _ = write!(
                html,
                "          <li class=\"item nadir-feature\" id=\"{id}\" data-status=\"{key}\" \
                 data-item>\n\
                 \x20           <p class=\"item__meta\"><span class=\"item__file\">{area}</span>\
                 <span class=\"nadir-status nadir-status--{key}\">{status}</span></p>\n\
                 \x20           <h3 class=\"item__name\"><a href=\"#{id}\">{name}</a></h3>\n\
                 \x20           <p class=\"item__summary\">{summary}</p>\n\
                 \x20           <ul class=\"tag-list nadir-feature__tasks\" aria-label=\"Roadmap \
                 tasks\">{tasks}</ul>\n\
                 \x20         </li>\n",
                area = escape(&feature.area),
                status = status.name(),
                name = escape(&feature.name),
                summary = markdown::inline(&feature.summary),
                tasks = tasks.join(""),
            );
        }
        html.push_str("        </ul>\n      </section>\n");
    }
    trim_line_end(html)
}

/// Each milestone, with a bar of its ticked tasks, its goal, and its
/// tasks. Those in progress are open; the others open when chosen, or
/// when a link names one of their tasks (`nadir.js`).
fn roadmap(milestones: &[Milestone]) -> String {
    let mut html = String::new();
    for milestone in milestones {
        let state = milestone.state();
        let percent = (milestone.done * 100)
            .checked_div(milestone.total)
            .unwrap_or(100);
        let id = markdown::slug(&milestone.id);
        let goal = if milestone.goal.is_empty() {
            String::new()
        } else {
            format!(
                "\n            <p class=\"nadir-stage__goal\"><strong>Goal:</strong> {}</p>",
                markdown::inline(&milestone.goal)
            )
        };
        let mut tasks = String::new();
        for task in &milestone.tasks {
            let (mark, label) = match (task.done, task.needs.is_empty()) {
                (true, _) => ("done", "Done".to_string()),
                (false, false) => (
                    "needs",
                    format!("Written; needs a check on {}", task.needs.join(", ")),
                ),
                (false, true) => ("todo", "To do".to_string()),
            };
            let needs = if task.done || task.needs.is_empty() {
                String::new()
            } else {
                format!(
                    " <span class=\"nadir-task__needs\">needs {}</span>",
                    escape(&task.needs.join(", "))
                )
            };
            let _ = writeln!(
                tasks,
                "              <li class=\"nadir-task\" id=\"{anchor}\" data-state=\"{mark}\">\
                 <span class=\"nadir-task__mark\" data-state=\"{mark}\" role=\"img\" \
                 aria-label=\"{label}\"></span><span class=\"nadir-task__id\">{id}</span> \
                 <span class=\"nadir-task__title\">{title}</span>{needs}</li>",
                anchor = task_anchor(&task.id),
                label = escape(&label),
                id = escape(&task.id),
                title = markdown::inline(&task.title),
            );
        }
        let _ = write!(
            html,
            "      <li class=\"nadir-stage\" id=\"{id}\" data-state=\"{state}\">\n\
             \x20       <details{open}>\n\
             \x20         <summary>\
             <span class=\"nadir-stage__id\">{milestone_id}</span>\
             <span class=\"nadir-stage__name\">{title}</span>\
             <span class=\"nadir-stage__count\">{done}/{total}</span>\
             <span class=\"nadir-stage__bar\" aria-hidden=\"true\"><span style=\"width: \
             {percent}%\"></span></span></summary>\n\
             \x20         <div class=\"nadir-stage__body\">{goal}\n\
             \x20           <ul class=\"nadir-tasks\">\n{tasks}\
             \x20           </ul>\n\
             \x20         </div>\n\
             \x20       </details>\n\
             \x20     </li>\n",
            open = if state == "active" { " open" } else { "" },
            milestone_id = escape(&milestone.id),
            title = markdown::inline(&milestone.title),
            done = milestone.done,
            total = milestone.total,
        );
    }
    trim_line_end(html)
}

/// The backlog's items, each with its trigger.
fn backlog(items: &[BacklogItem]) -> String {
    let mut html = String::new();
    for item in items {
        let _ = writeln!(
            html,
            "        <li class=\"nadir-backlog__item panel\"><p class=\"nadir-backlog__what\">\
             {}</p><p class=\"nadir-backlog__trigger\"><span class=\"nadir-backlog__label\">\
             Trigger</span> {}</p></li>",
            markdown::inline(&item.item),
            markdown::inline(&item.trigger),
        );
    }
    trim_line_end(html)
}

/// The value of every placeholder of `llms.txt`, as plain text.
fn text_values(site: &Site) -> BTreeMap<&'static str, String> {
    let build = site.build;
    let counts = Counts::of(site);
    let version = build.short();
    BTreeMap::from([
        ("commit", build.commit.clone()),
        ("commit_short", version.to_string()),
        ("commit_date", build.date.clone()),
        ("commit_subject", build.subject.clone()),
        ("repository_url", build.repository.clone()),
        ("toolchain", build.toolchain.clone()),
        ("crates", build.crates.to_string()),
        ("third_party", third_party(build)),
        ("engine_version", build.version.clone()),
        ("tasks_done", counts.done.to_string()),
        ("tasks_total", counts.total.to_string()),
        ("diagram_count", site.diagram_count().to_string()),
        ("scenes", scenes_text(site.recordings, version)),
        (
            "download",
            download_text(site.download, version, &build.repository),
        ),
        ("features_lede", counts.features_lede(version)),
        ("features", features_text(site.features)),
        ("milestones", milestones_text(site.milestones)),
        ("diagrams", diagrams_text(site.diagrams)),
    ])
}

/// The site as plain text, for language models: `template` with each
/// `{{name}}` replaced, unescaped.
///
/// # Errors
///
/// As [`fill`].
pub(crate) fn render_text(template: &str, site: &Site) -> Result<String, String> {
    fill(template, &text_values(site))
}

/// Each scene, as a line of `llms.txt`: its video, what it shows, and what
/// its capture saw.
fn scenes_text(recordings: &[Recording], version: &str) -> String {
    let mut text = String::new();
    for recording in recordings {
        let (scene, capture) = (recording.scene, &recording.capture);
        let seconds = f64::from(capture.frames) / f64::from(capture.fps.max(1));
        let _ = writeln!(
            text,
            "- [{title}]({SITE_URL}{video}): {caption} Frames: {frames} in {seconds} s, a \
             tick each. Sprites a frame: {sprites}. Sprite batches: {batches}. Tiles a \
             frame: {tiles}. Mean tick: {tick:.3} ms, the longest {longest:.3} ms. \
             World hash: {hash}. Drawn offscreen at {width} × {height} by {renderer}.",
            title = scene.title,
            video = media(scene, "webm", version),
            caption = scene.caption,
            frames = thousands(u64::from(capture.frames)),
            seconds = one_place(seconds),
            sprites = thousands(capture.mean_sprites.round() as u64),
            batches = one_place(capture.mean_batches),
            tiles = thousands(capture.mean_tiles.round() as u64),
            tick = capture.mean_tick_ms,
            longest = capture.longest_tick_ms,
            hash = capture.world_hash,
            width = capture.width,
            height = capture.height,
            renderer = capture.renderer,
        );
    }
    trim_line_end(text)
}

/// The download, as a line of `llms.txt`.
fn download_text(download: &Download, version: &str, repository: &str) -> String {
    format!(
        "- [{file}]({SITE_URL}{path}): the sandbox as this build drew it, for Linux on x86_64, \
         {requirements}; {size}; SHA-256 {sha}. Unpack it and run `./sandbox`; its README \
         names the scenes and keys. The releases ({repository}/releases) carry the sandbox \
         and the cook of each tagged version for Windows, macOS, and Linux on x86_64 and \
         aarch64. On Windows and macOS, the sandbox's window stays empty until the engine can \
         draw there: its OpenGL contexts on those systems are roadmap tasks M2.6 and M2.7.",
        file = download.file,
        path = download_path(download, version),
        requirements = requirements(download),
        size = megabytes(download.bytes),
        sha = download.sha256,
    )
}

/// The features, as `llms.txt` lists them: under a heading for each status
/// that has any, in the file's order, each with its address on the
/// Features page.
fn features_text(features: &[(Feature, Status)]) -> String {
    let mut text = String::new();
    for status in [Status::Shipped, Status::InProgress, Status::Planned] {
        let mut first = true;
        for (feature, _) in features.iter().filter(|(_, other)| *other == status) {
            if first {
                if !text.is_empty() {
                    text.push('\n');
                }
                let _ = writeln!(text, "### {}\n", status.name());
                first = false;
            }
            let _ = writeln!(
                text,
                "- [{}]({SITE_URL}features/#{}) ({}): {} Roadmap tasks: {}.",
                feature.name,
                markdown::slug(&feature.name),
                feature.area,
                feature
                    .summary
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                feature.tasks.join(", "),
            );
        }
    }
    trim_line_end(text)
}

/// The milestones, as `llms.txt` lists them, each with its goal and its
/// tasks still open.
fn milestones_text(milestones: &[Milestone]) -> String {
    let mut text = String::new();
    for milestone in milestones {
        let _ = write!(
            text,
            "- {}, {}: {} of {} tasks done",
            milestone.id,
            markdown::plain(&milestone.title),
            milestone.done,
            milestone.total
        );
        if !milestone.goal.is_empty() {
            let _ = write!(text, ". Goal: {}", markdown::plain(&milestone.goal));
        }
        let open: Vec<String> = milestone
            .tasks
            .iter()
            .filter(|task| !task.done)
            .map(|task| {
                let needs = if task.needs.is_empty() {
                    String::new()
                } else {
                    format!(" (written; needs {})", task.needs.join(", "))
                };
                format!("{} {}{needs}", task.id, markdown::plain(&task.title))
            })
            .collect();
        if !open.is_empty() {
            let _ = write!(text, ". Open: {}", open.join("; "));
        }
        text.push('\n');
    }
    trim_line_end(text)
}

/// The Architecture pages, as `llms.txt` lists them: each page, then each
/// of its sections.
fn diagrams_text(diagrams: &[Diagrams]) -> String {
    let mut text = String::new();
    for page in diagrams {
        let url = super::pages::url_of(page.page);
        let _ = writeln!(
            text,
            "- [{}]({url}): {} diagrams, from {}. Sections: {}.",
            page.document.title,
            page.document.diagrams,
            page.file,
            page.document
                .sections
                .iter()
                .map(|section| section.heading.as_str())
                .collect::<Vec<_>>()
                .join("; "),
        );
    }
    trim_line_end(text)
}

/// The status as the pages' filters and classes name it.
fn status_key(status: Status) -> &'static str {
    match status {
        Status::Shipped => "shipped",
        Status::InProgress => "in-progress",
        Status::Planned => "planned",
    }
}

/// `count` and `noun`, with an `s` unless `count` is 1.
pub(crate) fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// `text` with the characters HTML gives a meaning replaced.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// `n` with commas between its thousands.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `x` to one decimal place, or none when it is whole.
pub(crate) fn one_place(x: f64) -> String {
    let text = format!("{x:.1}");
    text.strip_suffix(".0").map_or(text.clone(), String::from)
}

/// A size in megabytes, to one decimal place.
pub(crate) fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// `html` without the line break after its last line.
fn trim_line_end(mut html: String) -> String {
    while html.ends_with('\n') {
        html.pop();
    }
    html
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const FIELD: Scene = Scene {
        name: "field",
        title: "The field",
        caption: "A person <walks>.",
        poster_frame: 1,
    };

    pub(crate) fn build() -> Build {
        Build {
            commit: "0123456789abcdef".to_string(),
            date: "2026-10-31".to_string(),
            time: "2026-10-31T21:28:48-07:00".to_string(),
            subject: "M5.2 codec: KLZ & KBJ".to_string(),
            toolchain: "1.99.0".to_string(),
            crates: 18,
            third_party: 0,
            version: "0.4.0".to_string(),
            repository: "https://github.com/jabbott-iii/Nadir".to_string(),
        }
    }

    pub(crate) fn capture() -> Capture {
        Capture {
            width: 480,
            height: 270,
            fps: 60,
            frames: 600,
            ticks: 600,
            world_hash: "cba9d2bc0882b423".to_string(),
            mean_sprites: 10_203.0,
            mean_batches: 2.0,
            mean_tiles: 2210.4,
            mean_tick_ms: 0.0041,
            longest_tick_ms: 0.045,
            renderer: "llvmpipe (LLVM 20.1.2, 256 bits)".to_string(),
        }
    }

    fn feature(name: &str, area: &str, tasks: &[&str]) -> Feature {
        Feature {
            name: name.to_string(),
            area: area.to_string(),
            summary: "Draws \"things\" with `code`.".to_string(),
            tasks: tasks.iter().map(|id| (*id).to_string()).collect(),
            ticked: Vec::new(),
        }
    }

    fn task(id: &str, title: &str, done: bool, needs: &[&str]) -> RoadmapTask {
        RoadmapTask {
            id: id.to_string(),
            title: title.to_string(),
            done,
            needs: needs.iter().map(|need| (*need).to_string()).collect(),
        }
    }

    /// Calls `check` with a site of one scene, the download, two
    /// milestones, a backlog item, three features (one shipped, one
    /// planned, and one of an area the list of areas lacks), and a diagram
    /// file of two diagrams.
    pub(crate) fn with_site(check: impl FnOnce(&Site)) {
        let build = build();
        let recordings = [Recording {
            scene: &FIELD,
            capture: capture(),
        }];
        let download = Download {
            file: "nadir-sandbox-linux-x86_64.tar.gz".to_string(),
            bytes: 1_260_000,
            sha256: "ab".repeat(32),
            glibc: Some("2.34".to_string()),
        };
        let milestones = [
            Milestone {
                id: "M4".to_string(),
                title: "Simulation".to_string(),
                goal: "the `World` & more".to_string(),
                done: 2,
                total: 2,
                tasks: vec![
                    task("M4.1", "ecs: the `World`", true, &[]),
                    task("M4.2", "scene: reflection", true, &[]),
                ],
            },
            Milestone {
                id: "M5".to_string(),
                title: "Content pipeline".to_string(),
                goal: String::new(),
                done: 1,
                total: 3,
                tasks: vec![
                    task("M5.1", "codec: QOI", true, &[]),
                    task("M5.2", "sys + platform (Windows)", false, &["Windows"]),
                    task("M5.3", "assets: packs", false, &[]),
                ],
            },
        ];
        let backlog = [BacklogItem {
            item: "Native `Wayland`".to_string(),
            trigger: "A distro <drops> XWayland".to_string(),
        }];
        let features = [
            (feature("Tilemaps", "Graphics", &["M4.5"]), Status::Shipped),
            (
                feature("Pack files", "Content", &["M5.7", "M5.8"]),
                Status::Planned,
            ),
            (feature("Studio", "Studio", &["M12.1"]), Status::Planned),
        ];
        let document = markdown::document(
            "# C4 views\n\nThe engine.\n\n## 1. System context\n\n```mermaid\nflowchart TB\n```\n\n\
             ## 2. Containers\n\n```mermaid\nflowchart LR\n```\n",
            |_, id, _| Ok(format!("<svg class=\"dg\" width=\"10\" id=\"{id}\"></svg>")),
        )
        .expect("a document");
        let diagrams = [Diagrams {
            page: "architecture",
            file: "diagrams/c4-architecture.md",
            document,
        }];
        check(&Site {
            build: &build,
            recordings: &recordings,
            download: &download,
            milestones: &milestones,
            backlog: &backlog,
            features: &features,
            diagrams: &diagrams,
            guide: Guide {
                sections: 17,
                examples: 8,
            },
        });
    }

    #[test]
    fn placeholders_are_filled_and_an_unknown_or_open_one_fails() {
        let values = BTreeMap::from([("a", "1".to_string()), ("b", "{{a}}".to_string())]);
        assert_eq!(
            fill("x{{a}}y{{b}}{{a}}", &values),
            Ok("x1y{{a}}1".to_string())
        );
        assert_eq!(
            fill("no placeholders", &values),
            Ok("no placeholders".to_string())
        );
        assert_eq!(
            fill("{{c}}", &values),
            Err("the template's `{{c}}` has no value".to_string())
        );
        assert_eq!(
            fill("{{a", &values),
            Err("the template has a `{{` with no `}}`".to_string())
        );
    }

    #[test]
    fn a_body_loses_only_the_comments_it_starts_with() {
        assert_eq!(
            without_leading_comments("<!-- a -->\n\n<!--\n b\n-->\n<div><!-- kept --></div>\n"),
            "<div><!-- kept --></div>\n"
        );
        assert_eq!(without_leading_comments("<p>x</p>"), "<p>x</p>");
        assert_eq!(without_leading_comments("<!-- open"), "<!-- open");
    }

    #[test]
    fn text_is_escaped_and_numbers_are_grouped() {
        assert_eq!(escape("a<b>&\"c'"), "a&lt;b&gt;&amp;&quot;c&#39;");
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1,000");
        assert_eq!(thousands(10_203), "10,203");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(one_place(17.66), "17.7");
        assert_eq!(one_place(2.0), "2");
        assert_eq!(megabytes(1_260_000), "1.3 MB");
        assert_eq!(plural(0, "feature"), "0 features");
        assert_eq!(plural(1, "feature"), "1 feature");
        assert_eq!(task_anchor("M10.12"), "task-m10-12");
    }

    #[test]
    fn the_shared_values_hold_the_build_the_scenes_and_the_download() {
        with_site(|site| {
            let values = values(site);
            let value = |name: &str| values.get(name).cloned().unwrap_or_default();
            assert_eq!(value("commit_subject"), "M5.2 codec: KLZ &amp; KBJ");
            assert_eq!(value("third_party"), "None");
            assert_eq!(value("tasks_done"), "3");
            assert_eq!(value("tasks_total"), "5");
            assert_eq!(value("features_count"), "3");
            assert_eq!(value("features_shipped"), "1");
            assert_eq!(value("diagram_count"), "2");
            assert_eq!(value("guide_sections"), "17");
            assert_eq!(value("scene_label"), "1 scene");
            assert_eq!(value("engine_requirement"), "0.4");
            let scenes = value("scenes");
            for expected in [
                "A person &lt;walks&gt;.",
                "<dd>10,203</dd>",
                "<dd>2,210</dd>",
                "<dd>0.004 ms <small>longest 0.045</small></dd>",
                "by llvmpipe (LLVM 20.1.2, 256 bits) on the CI runner, and encoded at twice the \
                 size",
                "src=\"../media/field.webm?v=0123456\" type=\"video/webm\"",
                "poster=\"../media/field.png?v=0123456\" preload=\"auto\" muted loop playsinline \
                 controls autoplay>",
                "<figure class=\"nadir-scene\" id=\"scene-field\" aria-labelledby=\"title-field\" \
                 data-scene=\"field\">",
                "<h3 class=\"nadir-scene__title\" id=\"title-field\">The field</h3>",
            ] {
                assert!(
                    scenes.contains(expected),
                    "missing {expected:?} in {scenes}"
                );
            }
            // The scenes become tab panels only when the script shows the tabs.
            assert!(!scenes.contains("tabpanel"));
            let download = value("download");
            for expected in [
                "for X11 with OpenGL 3.3 and glibc 2.34 or newer",
                "href=\"../downloads/nadir-sandbox-linux-x86_64.tar.gz?v=0123456\" \
                 download=\"nadir-sandbox-linux-x86_64.tar.gz\">",
                "1.3 MB",
                "<a href=\"https://github.com/jabbott-iii/Nadir/releases\">releases</a> carry the \
                 sandbox and the cook of each tagged version",
            ] {
                assert!(
                    download.contains(expected),
                    "missing {expected:?} in {download}"
                );
            }
        });
    }

    #[test]
    fn features_are_grouped_by_area_with_their_tasks_linked_to_the_roadmap() {
        with_site(|site| {
            let values = values(site);
            let groups = &values["feature_groups"];
            // Graphics comes before Content in the list of areas, and an
            // area the list lacks comes last, with no sentence.
            let at = |text: &str| groups.find(text).unwrap_or_else(|| panic!("{text}"));
            assert!(at("id=\"area-graphics\"") < at("id=\"area-content\""));
            assert!(at("id=\"area-content\"") < at("id=\"area-studio\""));
            for expected in [
                "<h2 class=\"section-title\" id=\"area-graphics-title\">Graphics</h2>",
                "<span class=\"section-head__count\">1 feature</span>",
                "<p class=\"group__intro\">Drawing through the engine&#39;s own small graphics \
                 interface",
                "<li class=\"item nadir-feature\" id=\"tilemaps\" data-status=\"shipped\" \
                 data-item>",
                "<span class=\"nadir-status nadir-status--planned\">Planned</span>",
                "<h3 class=\"item__name\"><a href=\"#pack-files\">Pack files</a></h3>",
                "<p class=\"item__summary\">Draws &quot;things&quot; with <code>code</code>.</p>",
                "<li><a class=\"tag\" href=\"../demos-and-plans/#task-m5-7\">M5.7</a></li>",
            ] {
                assert!(
                    groups.contains(expected),
                    "missing {expected:?} in {groups}"
                );
            }
            assert!(
                !groups[at("id=\"area-studio\"")..].contains("group__intro"),
                "{groups}"
            );
            assert_eq!(
                values["feature_areas"],
                "          <li><a href=\"#area-graphics\">Graphics</a> <span \
                 class=\"nadir-count\">1</span></li>\n\
                 \x20         <li><a href=\"#area-content\">Content</a> <span \
                 class=\"nadir-count\">1</span></li>\n\
                 \x20         <li><a href=\"#area-studio\">Studio</a> <span \
                 class=\"nadir-count\">1</span></li>"
            );
            assert!(
                values["feature_filters"].contains(
                    "data-status-filter=\"shipped\" aria-pressed=\"false\">Shipped <span \
                     class=\"chip__count\">1</span>"
                ),
                "{}",
                values["feature_filters"]
            );
            assert_eq!(
                values["features_lede"],
                "1 shipped, 0 in progress, and 2 planned. Each feature&#39;s status comes from \
                 the roadmap&#39;s ticked tasks at commit 0123456, so the list changes as tasks \
                 are done."
            );
        });
    }

    #[test]
    fn the_roadmap_lists_every_task_with_its_state() {
        with_site(|site| {
            let values = values(site);
            let roadmap = &values["roadmap"];
            for expected in [
                "<li class=\"nadir-stage\" id=\"m4\" data-state=\"done\">\n        <details>",
                "<li class=\"nadir-stage\" id=\"m5\" data-state=\"active\">\n        <details open>",
                "<span class=\"nadir-stage__count\">1/3</span>",
                "<span style=\"width: 33%\"></span>",
                "<p class=\"nadir-stage__goal\"><strong>Goal:</strong> the <code>World</code> \
                 &amp; more</p>",
                "<li class=\"nadir-task\" id=\"task-m4-1\" data-state=\"done\"><span \
                 class=\"nadir-task__mark\" data-state=\"done\" role=\"img\" \
                 aria-label=\"Done\"></span><span class=\"nadir-task__id\">M4.1</span> <span \
                 class=\"nadir-task__title\">ecs: the <code>World</code></span></li>",
                "<li class=\"nadir-task\" id=\"task-m5-2\" data-state=\"needs\"><span \
                 class=\"nadir-task__mark\" data-state=\"needs\" role=\"img\" aria-label=\"Written; \
                 needs a check on Windows\"></span><span class=\"nadir-task__id\">M5.2</span> \
                 <span class=\"nadir-task__title\">sys + platform (Windows)</span> <span \
                 class=\"nadir-task__needs\">needs Windows</span></li>",
                "aria-label=\"To do\"></span><span class=\"nadir-task__id\">M5.3</span>",
            ] {
                assert!(
                    roadmap.contains(expected),
                    "missing {expected:?} in {roadmap}"
                );
            }
            // A milestone with no goal says none.
            let m5 = &roadmap[roadmap.find("id=\"m5\"").expect("M5")..];
            assert!(!m5.contains("nadir-stage__goal"), "{m5}");
            assert_eq!(
                values["backlog"],
                "        <li class=\"nadir-backlog__item panel\"><p class=\"nadir-backlog__what\">\
                 Native <code>Wayland</code></p><p class=\"nadir-backlog__trigger\"><span \
                 class=\"nadir-backlog__label\">Trigger</span> A distro &lt;drops&gt; \
                 XWayland</p></li>"
            );
        });
    }

    #[test]
    fn a_milestone_with_no_tasks_counts_as_done() {
        let html = roadmap(&[Milestone {
            id: "M0".to_string(),
            title: "Empty".to_string(),
            goal: String::new(),
            done: 0,
            total: 0,
            tasks: Vec::new(),
        }]);
        assert!(html.contains("data-state=\"done\""), "{html}");
        assert!(html.contains("width: 100%"), "{html}");
    }

    #[test]
    fn the_text_template_in_the_repository_fills_without_escaping() {
        with_site(|site| {
            let text = render_text(include_str!("../../../site/llms.txt"), site)
                .expect("every placeholder has a value");
            assert!(!text.contains("{{"), "a placeholder is left");
            assert!(!text.contains("&amp;") && !text.contains("&lt;"), "{text}");
            for expected in [
                "# Nadir\n\n> Nadir is a 2D top-down game engine",
                "3 of 5 roadmap tasks done",
                "at commit 0123456 of 2026-10-31 (M5.2 codec: KLZ & KBJ)",
                "third-party crates: None",
                "- Version: nadir_engine 0.4.0",
                "- [Features](https://jabbott.dev/Nadir/features/):",
                "- [Demos and Plans](https://jabbott.dev/Nadir/demos-and-plans/):",
                "- [Instructions](https://jabbott.dev/Nadir/instructions/): a developer's guide",
                "- [Architecture](https://jabbott.dev/Nadir/architecture/):",
                "- [The field](https://jabbott.dev/Nadir/media/field.webm?v=0123456): A person \
                 <walks>. Frames: 600 in 10 s, a tick each. Sprites a frame: 10,203. Sprite \
                 batches: 2. Tiles a frame: 2,210. Mean tick: 0.004 ms, the \
                 longest 0.045 ms. World hash: cba9d2bc0882b423. Drawn offscreen at 480 × 270 \
                 by llvmpipe (LLVM 20.1.2, 256 bits).",
                "- [nadir-sandbox-linux-x86_64.tar.gz](https://jabbott.dev/Nadir/downloads/\
                 nadir-sandbox-linux-x86_64.tar.gz?v=0123456): the sandbox as this build drew it, \
                 for Linux on x86_64, X11 with OpenGL 3.3 and glibc 2.34 or newer; 1.3 MB; \
                 SHA-256 abab",
                "The releases (https://github.com/jabbott-iii/Nadir/releases) carry the sandbox \
                 and the cook of each tagged version for Windows, macOS, and Linux",
                "- [C4 views](https://jabbott.dev/Nadir/architecture/): 2 diagrams, from \
                 diagrams/c4-architecture.md. Sections: 1. System context; 2. Containers.",
                "1 shipped, 0 in progress, and 2 planned.",
                "### Shipped\n\n- [Tilemaps](https://jabbott.dev/Nadir/features/#tilemaps) \
                 (Graphics): Draws \"things\" with `code`. Roadmap tasks: M4.5.\n\n\
                 ### Planned\n\n- [Pack files](https://jabbott.dev/Nadir/features/#pack-files) \
                 (Content):",
                "- M4, Simulation: 2 of 2 tasks done. Goal: the World & more\n\
                 - M5, Content pipeline: 1 of 3 tasks done. Open: M5.2 sys + platform (Windows) \
                 (written; needs Windows); M5.3 assets: packs",
                "https://github.com/jabbott-iii/Nadir/blob/0123456789abcdef/docs/roadmap.md",
            ] {
                assert!(text.contains(expected), "missing {expected:?} in\n{text}");
            }
            assert!(!text.contains("### In progress"), "{text}");
        });
    }

    #[test]
    fn an_example_loses_only_the_comments_and_blank_lines_it_starts_with() {
        assert_eq!(
            example_code("// a\n//! b\n\nfn main() {}\n\n"),
            "fn main() {}"
        );
        assert_eq!(
            example_code("fn main() {\n    // kept\n}\n"),
            "fn main() {\n    // kept\n}"
        );
        assert_eq!(example_code("// only\n//! comments\n"), "");
        assert_eq!(example_code(""), "");
    }

    #[test]
    fn a_download_that_names_no_glibc_says_nothing_of_it() {
        let html = download(
            &Download {
                file: "a.tar.gz".to_string(),
                bytes: 1,
                sha256: "0".repeat(64),
                glibc: None,
            },
            "abc",
            "https://github.com/o/r",
        );
        assert!(html.contains("for X11 with OpenGL 3.3 &middot;"), "{html}");
        assert!(
            html.contains("href=\"../downloads/a.tar.gz?v=abc\""),
            "{html}"
        );
        assert!(
            html.contains("<a href=\"https://github.com/o/r/releases\">releases</a>"),
            "{html}"
        );
    }
}
