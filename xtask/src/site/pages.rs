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

//! The site's pages (ADR-0088): where each one goes, what its head says to
//! search engines and link previews, its structured data, the navigation
//! between them, and the sitemap that lists them. Each page is its body,
//! from `site/pages/`, inside `site/layout.html`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use nadir_codec::json::{self, Value};

use super::page::{self, SITE_URL, Site, escape, media};

/// jabbott.dev's own nodes in the structured data, which this site's refer
/// to, as Doctrina's do.
const PARENT_SITE_ID: &str = "https://jabbott.dev/#website";
const PERSON_ID: &str = "https://jabbott.dev/#person";

/// What the engine is, in the structured data.
const ENGINE: &str = "A 2D top-down game engine for Windows, macOS, and Linux, written in Rust \
                      from the ground up: its own OS bindings, OpenGL renderer, entity \
                      component system (ECS), collision, audio mixer, codecs, and tools, with \
                      no third-party crates.";

/// A page of the site.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Spec {
    /// What names it in code, the stylesheet (`page--<key>`), and the
    /// navigation.
    pub(crate) key: &'static str,
    /// Its folder below the site's root, with a `/` at the end, or empty
    /// for the home page.
    pub(crate) path: &'static str,
    /// Its name in the navigation and the breadcrumbs.
    pub(crate) name: &'static str,
    /// Its `<title>`: about 60 characters at most, so search results show
    /// it whole.
    pub(crate) title: &'static str,
    /// What it is, for search results and link previews: 160 characters at
    /// most.
    pub(crate) description: &'static str,
    /// Its body's template, relative to the workspace.
    pub(crate) body: &'static str,
    /// The diagram file it shows, if it is an Architecture page.
    pub(crate) diagrams: Option<&'static str>,
    /// The page above it in the breadcrumbs, besides the home page.
    pub(crate) parent: Option<&'static str>,
    /// Whether the navigation and the footer list it.
    pub(crate) in_nav: bool,
}

/// The site's pages, in the order of its navigation and sitemap.
pub(crate) const PAGES: &[Spec] = &[
    Spec {
        key: "home",
        path: "",
        name: "Home",
        title: "Nadir: A 2D Game Engine in Rust with No Third-Party Crates",
        description: "Nadir is a 2D top-down game engine for desktop, written in Rust from the \
                      ground up with no third-party crates. See its features, demos, guide, and \
                      architecture.",
        body: "site/pages/home.html",
        diagrams: None,
        parent: None,
        in_nav: true,
    },
    Spec {
        key: "features",
        path: "features/",
        name: "Features",
        title: "Features of Nadir, a 2D Game Engine in Rust",
        description: "Every feature of Nadir, a 2D Rust game engine: rendering, ECS, collision, \
                      audio, the asset cook, and debug tools, each marked shipped, in progress, \
                      or planned.",
        body: "site/pages/features.html",
        diagrams: None,
        parent: None,
        in_nav: true,
    },
    Spec {
        key: "demos-and-plans",
        path: "demos-and-plans/",
        name: "Demos and Plans",
        title: "Nadir Demos and Roadmap: Recorded Builds and Plans",
        description: "Watch Nadir, a 2D game engine in Rust, draw 10,000 sprites and 5,000 \
                      colliding entities, recorded by CI from the latest build, and read its \
                      full roadmap.",
        body: "site/pages/demos-and-plans.html",
        diagrams: None,
        parent: None,
        in_nav: true,
    },
    Spec {
        key: "instructions",
        path: "instructions/",
        name: "Instructions",
        title: "Make a 2D Game in Rust with Nadir: Developer Guide",
        description: "How to build a 2D top-down game in Rust with Nadir, step by step: the game \
                      loop, ECS, input, assets, sprites, levels, collision, sound, menus, and \
                      saves.",
        body: "site/pages/instructions.html",
        diagrams: None,
        parent: None,
        in_nav: true,
    },
    Spec {
        key: "architecture",
        path: "architecture/",
        name: "Architecture",
        title: "Nadir Architecture: C4 Diagrams of a Rust Game Engine",
        description: "C4 diagrams of Nadir, a 2D game engine in Rust: the system and its \
                      surroundings, its programs and files, and its crates by layer, with their \
                      dependencies.",
        body: "site/pages/architecture.html",
        diagrams: Some("diagrams/c4-architecture.md"),
        parent: None,
        in_nav: true,
    },
    Spec {
        key: "game-loop",
        path: "architecture/game-loop/",
        name: "The game loop",
        title: "Nadir's Game Loop: Sequence Diagrams of a Rust Engine",
        description: "Sequence diagrams of the game loop of Nadir, a 2D Rust engine: setup, the \
                      window, 60 Hz ticks, frame stages, drawing, asset workers, hot reload, and \
                      sound.",
        body: "site/pages/architecture.html",
        diagrams: Some("diagrams/game-loop-sequence.md"),
        parent: Some("architecture"),
        in_nav: false,
    },
    Spec {
        key: "types",
        path: "architecture/types/",
        name: "The main types",
        title: "Nadir's Types: Class Diagrams of a Rust Game Engine",
        description: "Class diagrams of the main types of Nadir, a 2D Rust game engine: handles, \
                      the ECS world, assets, scenes, the renderer, collision, audio, and the \
                      App.",
        body: "site/pages/architecture.html",
        diagrams: Some("diagrams/class-diagram.md"),
        parent: Some("architecture"),
        in_nav: false,
    },
];

/// The page `key`.
fn spec(key: &str) -> Option<&'static Spec> {
    PAGES.iter().find(|spec| spec.key == key)
}

/// The full address of the page `key`, or the site's if there is none.
pub(crate) fn url_of(key: &str) -> String {
    format!("{SITE_URL}{}", spec(key).map_or("", |spec| spec.path))
}

/// The way from `spec`'s folder to the site's root: `./`, or a `../` for
/// each folder down.
fn root(spec: &Spec) -> String {
    match spec.path.matches('/').count() {
        0 => "./".to_string(),
        depth => "../".repeat(depth),
    }
}

/// The icon of each page in the navigation: a 24-unit path, stroked.
fn icon(key: &str) -> &'static str {
    match key {
        "home" => "M3 11.5 12 4l9 7.5M5.5 9.5V20h13V9.5M10 20v-5.5h4V20",
        "features" => "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
        "demos-and-plans" => "M3 5h18v14H3zM10 9l5 3-5 3z",
        "instructions" => {
            "M4 5.5h6a2 2 0 0 1 2 2V20a2 2 0 0 0-2-2H4zM20 5.5h-6a2 2 0 0 0-2 2V20a2 2 0 0 1 \
             2-2h6z"
        }
        _ => "M12 3 3 7.5l9 4.5 9-4.5zM3 12l9 4.5 9-4.5M3 16.5 12 21l9-4.5",
    }
}

/// The page the navigation marks as current for `spec`: itself, or the
/// page above it.
fn section_of(spec: &Spec) -> &'static str {
    spec.parent.unwrap_or(spec.key)
}

/// The navigation's tiles, the current one marked.
fn nav(spec: &Spec) -> String {
    let root = root(spec);
    let current = section_of(spec);
    let mut html = String::new();
    for page in PAGES.iter().filter(|page| page.in_nav) {
        let is_current = page.key == current;
        let modifier = if page.key == "home" {
            "nav-tile--neutral".to_string()
        } else {
            format!("nav-tile--{}", page.key)
        };
        let _ = writeln!(
            html,
            "      <a class=\"nav-tile {modifier}{current_class}\"{aria} href=\"{root}{path}\">\n\
             \x20       <span class=\"nav-tile__fx\"></span>\n\
             \x20       <span class=\"nav-tile__icon\"><svg class=\"icon\" viewBox=\"0 0 24 24\" \
             width=\"18\" height=\"18\" aria-hidden=\"true\" focusable=\"false\" fill=\"none\" \
             stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"square\"><path \
             d=\"{icon}\"/></svg></span>\n\
             \x20       <span>{name}</span>\n\
             \x20     </a>",
            current_class = if is_current { " is-current" } else { "" },
            aria = if page.key == spec.key {
                " aria-current=\"page\""
            } else {
                ""
            },
            path = page.path,
            icon = icon(page.key),
            name = page.name,
        );
    }
    html.trim_end().to_string()
}

/// The footer's links to the pages in the navigation.
fn footer_links(spec: &Spec) -> String {
    let root = root(spec);
    PAGES
        .iter()
        .filter(|page| page.in_nav)
        .map(|page| {
            format!(
                "          <li><a href=\"{root}{}\">{}</a></li>",
                page.path, page.name
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The pages from the home page down to `spec`, each with its address.
fn trail(spec: &Spec) -> Vec<(&'static str, String)> {
    let mut trail = vec![("Nadir", SITE_URL.to_string())];
    if let Some(parent) = spec.parent.and_then(self::spec) {
        trail.push((parent.name, url_of(parent.key)));
    }
    if spec.key != "home" {
        trail.push((spec.name, url_of(spec.key)));
    }
    trail
}

/// The breadcrumbs above a page's heading: the trail, the last one the
/// page itself.
fn breadcrumbs(spec: &Spec) -> String {
    let trail = trail(spec);
    let root = root(spec);
    let mut items = String::new();
    for (index, (name, url)) in trail.iter().enumerate() {
        if index + 1 == trail.len() {
            let _ = write!(items, "<li aria-current=\"page\">{}</li>", escape(name));
        } else {
            let path = url.strip_prefix(SITE_URL).unwrap_or(url);
            let _ = write!(
                items,
                "<li><a href=\"{root}{path}\">{}</a></li>",
                escape(name)
            );
        }
    }
    format!("  <nav class=\"breadcrumbs\" aria-label=\"Breadcrumb\"><ol>{items}</ol></nav>")
}

/// The page `spec` of `site`: its body's `template`, without the comments
/// it starts with, filled with `values` and its own, in `layout`.
/// `extra` holds the values only one page needs, such as the guide's
/// examples.
///
/// # Errors
///
/// A placeholder of the layout or the body with no value, or a page that
/// names a diagram file `site` lacks.
pub(crate) fn render(
    layout: &str,
    template: &str,
    spec: &Spec,
    site: &Site,
    values: &BTreeMap<&'static str, String>,
    extra: &BTreeMap<&'static str, String>,
) -> Result<String, String> {
    let mut values = values.clone();
    values.extend(extra.iter().map(|(name, value)| (*name, value.clone())));
    values.insert("breadcrumbs", breadcrumbs(spec));
    if spec.diagrams.is_some() {
        architecture_values(spec, site, &mut values)?;
    }
    let content = page::fill(page::without_leading_comments(template), &values)?;
    let build = site.build;
    let version = build.short();
    let (image, image_width, image_height) = match site.first() {
        Some(recording) => (
            format!("{SITE_URL}{}", media(recording.scene, "png", version)),
            (recording.capture.width * 2).to_string(),
            (recording.capture.height * 2).to_string(),
        ),
        None => (String::new(), String::new(), String::new()),
    };
    let video_meta = match (spec.key, site.first()) {
        ("home" | "demos-and-plans", Some(recording)) => format!(
            "<meta property=\"og:video\" content=\"{SITE_URL}{}\">\n\
             <meta property=\"og:video:type\" content=\"video/webm\">\n\
             <meta property=\"og:video:width\" content=\"{image_width}\">\n\
             <meta property=\"og:video:height\" content=\"{image_height}\">\n",
            escape(&media(recording.scene, "webm", version))
        ),
        _ => String::new(),
    };
    let root = root(spec);
    let extra_head = if spec.diagrams.is_some() {
        format!("<link rel=\"stylesheet\" href=\"{root}diagrams.css?v={version}\">\n")
    } else {
        String::new()
    };
    let social_title = spec
        .title
        .split_once(": ")
        .filter(|_| spec.key != "home")
        .map_or(spec.title, |(_, rest)| rest);
    let mut head = BTreeMap::new();
    head.insert("content", content);
    head.insert("title", escape(spec.title));
    head.insert("social_title", escape(social_title));
    head.insert("description", escape(spec.description));
    head.insert("url", escape(&url_of(spec.key)));
    head.insert(
        "og_type",
        if spec.key == "home" {
            "website"
        } else {
            "article"
        }
        .to_string(),
    );
    head.insert("image", escape(&image));
    head.insert("image_width", image_width);
    head.insert("image_height", image_height);
    head.insert(
        "image_alt",
        "A frame of the Nadir sandbox, drawn by the engine".to_string(),
    );
    head.insert("video_meta", video_meta);
    head.insert("structured_data", structured_data(spec, site));
    head.insert("extra_head", extra_head);
    head.insert("root", root);
    head.insert("page", spec.key.to_string());
    head.insert("nav", nav(spec));
    head.insert("footer_links", footer_links(spec));
    for name in [
        "commit_short",
        "commit_url",
        "repository_url",
        "year",
        "engine_version",
    ] {
        if let Some(value) = values.get(name) {
            head.insert(name, value.clone());
        }
    }
    page::fill(layout, &head)
}

/// The placeholders of an Architecture page: its diagram file's title,
/// lede, contents, and sections, and the tabs between the three pages.
fn architecture_values(
    spec: &Spec,
    site: &Site,
    values: &mut BTreeMap<&'static str, String>,
) -> Result<(), String> {
    let diagrams = site
        .diagrams_of(spec.key)
        .ok_or_else(|| format!("no diagram file for the page `{}`", spec.key))?;
    let document = &diagrams.document;
    let root = root(spec);
    let mut tabs = String::new();
    for page in PAGES.iter().filter(|page| page.diagrams.is_some()) {
        let current = page.key == spec.key;
        let _ = writeln!(
            tabs,
            "      <li><a class=\"chip{}\" href=\"{root}{}\"{}>{}</a></li>",
            if current { " is-active" } else { "" },
            page.path,
            if current {
                " aria-current=\"page\""
            } else {
                ""
            },
            match page.key {
                "architecture" => "C4 views and crates",
                _ => page.name,
            },
        );
    }
    let mut toc = String::new();
    let mut body = String::new();
    for section in &document.sections {
        let _ = writeln!(
            toc,
            "        <li><a href=\"#{}\">{}</a></li>",
            section.id, section.heading_html
        );
        let _ = write!(
            body,
            "      <section class=\"nadir-arch__section\" aria-labelledby=\"{id}\">\n\
             <h2 id=\"{id}\">{heading}</h2>\n{content}      </section>\n",
            id = section.id,
            heading = section.heading_html,
            content = section.body,
        );
    }
    let build = site.build;
    values.insert("arch_heading", escape(&document.title));
    values.insert("arch_lede", document.lede.trim_end().to_string());
    values.insert("arch_tabs", tabs.trim_end().to_string());
    values.insert("arch_toc", toc.trim_end().to_string());
    values.insert("arch_body", body.trim_end().to_string());
    values.insert("arch_count", page::plural(document.diagrams, "diagram"));
    values.insert("arch_source", escape(diagrams.file));
    values.insert(
        "arch_source_url",
        escape(&format!(
            "{}/blob/{}/{}",
            build.repository, build.commit, diagrams.file
        )),
    );
    Ok(())
}

/// A JSON string.
fn text(text: &str) -> Value {
    Value::String(text.to_string())
}

/// A JSON object of `members`, in their order.
fn object(members: Vec<(&str, Value)>) -> Value {
    Value::Object(
        members
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

/// A reference to the node `id`.
fn reference(id: &str) -> Value {
    object(vec![("@id", text(id))])
}

/// A list of `items`, in their order.
fn item_list(items: Vec<Value>) -> Value {
    let count = i64::try_from(items.len()).unwrap_or(i64::MAX);
    object(vec![
        ("@type", text("ItemList")),
        ("numberOfItems", Value::Int(count)),
        (
            "itemListElement",
            Value::Array(
                items
                    .into_iter()
                    .zip(1_i64..)
                    .map(|(item, position)| {
                        object(vec![
                            ("@type", text("ListItem")),
                            ("position", Value::Int(position)),
                            ("item", item),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// The page's structured data: one JSON-LD graph of the site, its author,
/// the engine, and the page, with what the page holds (its sections, its
/// features, its videos and download, or its article). The site is part
/// of jabbott.dev's, whose author is the same person, by their `@id`.
fn structured_data(spec: &Spec, site: &Site) -> String {
    let build = site.build;
    let version = build.short();
    let url = url_of(spec.key);
    let page_id = format!("{url}#webpage");
    let engine_id = format!("{SITE_URL}#engine");
    let person = || reference(PERSON_ID);
    let poster = site
        .first()
        .map(|recording| format!("{SITE_URL}{}", media(recording.scene, "png", version)));
    let crumbs: Vec<Value> = trail(spec)
        .into_iter()
        .zip(1_i64..)
        .map(|((name, item), position)| {
            object(vec![
                ("@type", text("ListItem")),
                ("position", Value::Int(position)),
                ("name", text(name)),
                ("item", text(&item)),
            ])
        })
        .collect();
    let kind = match spec.key {
        "home" | "features" => "CollectionPage",
        "instructions" | "architecture" | "game-loop" | "types" => "TechArticle",
        _ => "WebPage",
    };
    let mut page_node = vec![
        ("@type", text(kind)),
        ("@id", text(&page_id)),
        ("url", text(&url)),
        ("name", text(spec.title)),
        ("description", text(spec.description)),
        ("inLanguage", text("en-US")),
        ("isPartOf", reference(&format!("{SITE_URL}#website"))),
        ("about", reference(&engine_id)),
        ("author", person()),
        ("publisher", person()),
        ("dateModified", text(&build.time)),
        (
            "breadcrumb",
            object(vec![
                ("@type", text("BreadcrumbList")),
                ("itemListElement", Value::Array(crumbs)),
            ]),
        ),
    ];
    if let Some(poster) = &poster {
        page_node.push(("primaryImageOfPage", text(poster)));
    }
    if kind == "TechArticle" {
        page_node.push(("headline", text(spec.title)));
        page_node.push(("proficiencyLevel", text("Beginner")));
        if let Some(poster) = &poster {
            page_node.push(("image", text(poster)));
        }
    }
    let mut extra = Vec::new();
    match spec.key {
        "home" => {
            page_node.push(("mainEntity", reference(&engine_id)));
            let sections = PAGES
                .iter()
                .filter(|page| page.in_nav && page.key != "home")
                .map(|page| {
                    object(vec![
                        ("@type", text("WebPage")),
                        ("@id", text(&format!("{}#webpage", url_of(page.key)))),
                        ("url", text(&url_of(page.key))),
                        ("name", text(page.name)),
                        ("description", text(page.description)),
                    ])
                })
                .collect();
            page_node.push(("hasPart", item_list(sections)));
        }
        "features" => {
            let features = site
                .features
                .iter()
                .map(|(feature, status)| {
                    object(vec![
                        ("@type", text("Thing")),
                        ("name", text(&feature.name)),
                        (
                            "description",
                            text(&format!("{} ({})", feature.summary, status.name())),
                        ),
                        (
                            "url",
                            text(&format!("{url}#{}", super::markdown::slug(&feature.name))),
                        ),
                    ])
                })
                .collect();
            page_node.push(("mainEntity", item_list(features)));
        }
        "demos-and-plans" => {
            let videos = videos(site);
            page_node.push((
                "video",
                Value::Array(
                    videos
                        .iter()
                        .filter_map(|video| video.get("@id").cloned())
                        .map(|id| Value::Object(vec![("@id".to_string(), id)]))
                        .collect(),
                ),
            ));
            extra.extend(videos);
            extra.push(sandbox(site, poster.as_deref()));
        }
        _ => {
            if let Some(diagrams) = spec.diagrams.and(site.diagrams_of(spec.key)) {
                page_node.push((
                    "articleSection",
                    Value::Array(
                        diagrams
                            .document
                            .sections
                            .iter()
                            .map(|section| text(&section.heading))
                            .collect(),
                    ),
                ));
            }
        }
    }
    let mut engine = vec![
        ("@type", text("SoftwareSourceCode")),
        ("@id", text(&engine_id)),
        ("name", text("Nadir")),
        ("alternateName", text("nadir_engine")),
        ("description", text(ENGINE)),
        ("url", text(SITE_URL)),
        ("codeRepository", text(&build.repository)),
        ("programmingLanguage", text("Rust")),
        ("runtimePlatform", text("Windows, macOS, Linux")),
        ("version", text(&build.version)),
        // As the workspace's `Cargo.toml` says.
        (
            "license",
            text("https://www.apache.org/licenses/LICENSE-2.0"),
        ),
        ("creativeWorkStatus", text("In development")),
        ("dateModified", text(&build.time)),
        (
            "keywords",
            Value::Array(
                [
                    "game engine",
                    "2D game engine",
                    "top-down",
                    "Rust",
                    "entity component system",
                    "ECS",
                    "OpenGL",
                    "tilemaps",
                    "pixel art",
                    "no dependencies",
                ]
                .map(text)
                .to_vec(),
            ),
        ),
        ("author", person()),
    ];
    if spec.key == "features" {
        engine.push((
            "featureList",
            Value::Array(
                site.features
                    .iter()
                    .map(|(feature, _)| text(&feature.name))
                    .collect(),
            ),
        ));
    }
    let mut graph = vec![
        object(vec![
            ("@type", text("WebSite")),
            ("@id", text(&format!("{SITE_URL}#website"))),
            ("url", text(SITE_URL)),
            ("name", text("Nadir")),
            ("description", text(ENGINE)),
            ("inLanguage", text("en-US")),
            ("isPartOf", reference(PARENT_SITE_ID)),
            ("author", person()),
            ("publisher", person()),
        ]),
        object(vec![
            ("@type", text("Person")),
            ("@id", text(PERSON_ID)),
            ("name", text("Joseph Abbott III")),
            ("url", text("https://jabbott.dev/")),
            (
                "sameAs",
                Value::Array(
                    [
                        "https://github.com/jabbott-iii",
                        "https://www.linkedin.com/in/josephabbottiii/",
                        "https://x.com/jabbottiii",
                    ]
                    .map(text)
                    .to_vec(),
                ),
            ),
        ]),
        object(engine),
        object(page_node),
    ];
    graph.extend(extra);
    let data = object(vec![
        ("@context", text("https://schema.org")),
        ("@graph", Value::Array(graph)),
    ]);
    script_safe(&json::to_string_pretty(&data))
}

/// Each scene's video, as structured data.
fn videos(site: &Site) -> Vec<Value> {
    let build = site.build;
    let version = build.short();
    let page = url_of("demos-and-plans");
    site.recordings
        .iter()
        .map(|recording| {
            let (scene, capture) = (recording.scene, &recording.capture);
            let seconds = f64::from(capture.frames) / f64::from(capture.fps.max(1));
            object(vec![
                ("@type", text("VideoObject")),
                ("@id", text(&format!("{page}#scene-{}", scene.name))),
                ("name", text(&format!("Nadir: {}", scene.title))),
                ("description", text(scene.caption)),
                (
                    "thumbnailUrl",
                    text(&format!("{SITE_URL}{}", media(scene, "png", version))),
                ),
                (
                    "contentUrl",
                    text(&format!("{SITE_URL}{}", media(scene, "webm", version))),
                ),
                ("encodingFormat", text("video/webm")),
                ("uploadDate", text(&build.time)),
                (
                    "duration",
                    text(&format!("PT{}S", page::one_place(seconds))),
                ),
                ("width", Value::Int(i64::from(capture.width) * 2)),
                ("height", Value::Int(i64::from(capture.height) * 2)),
                ("author", reference(PERSON_ID)),
            ])
        })
        .collect()
}

/// The sandbox's download, as structured data.
fn sandbox(site: &Site, poster: Option<&str>) -> Value {
    let build = site.build;
    let version = build.short();
    let download = site.download;
    let mut sandbox = vec![
        ("@type", text("SoftwareApplication")),
        ("@id", text(&format!("{SITE_URL}#sandbox"))),
        ("name", text("Nadir sandbox")),
        (
            "description",
            text(&format!(
                "The game that drives the Nadir engine's requirements, as commit {version} \
                 draws it."
            )),
        ),
        ("applicationCategory", text("GameApplication")),
        ("operatingSystem", text("Linux")),
        ("processorRequirements", text("x86_64")),
        ("softwareRequirements", text(&page::requirements(download))),
        ("softwareVersion", text(version)),
        (
            "downloadUrl",
            text(&format!(
                "{SITE_URL}{}",
                page::download_path(download, version)
            )),
        ),
        ("fileSize", text(&page::megabytes(download.bytes))),
        ("isAccessibleForFree", Value::Bool(true)),
        (
            "offers",
            object(vec![
                ("@type", text("Offer")),
                ("price", Value::Int(0)),
                ("priceCurrency", text("USD")),
            ]),
        ),
        ("author", reference(PERSON_ID)),
    ];
    if let Some(poster) = poster {
        sandbox.push(("screenshot", text(poster)));
    }
    object(sandbox)
}

/// `json` as it may stand in a `<script>`: `<`, `>` and `&`, which can
/// stand only in its strings, written as escapes, so that no `</script>`
/// or `<!--` ends or changes the element early.
fn script_safe(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if matches!(c, '<' | '>' | '&') {
            let _ = write!(out, "\\u{:04x}", u32::from(c));
        } else {
            out.push(c);
        }
    }
    out
}

/// `sitemap.xml`: every page, each changed when the commit was.
pub(crate) fn sitemap(site: &Site) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for spec in PAGES {
        let _ = writeln!(
            xml,
            "  <url><loc>{}</loc><lastmod>{}</lastmod></url>",
            escape(&url_of(spec.key)),
            escape(&site.build.time)
        );
    }
    xml.push_str("</urlset>\n");
    xml
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::site::page::tests::with_site;

    const LAYOUT: &str = include_str!("../../../site/layout.html");
    /// Nadir's logo, whose first path is the track of the mark.
    const LOGO: &str = include_str!("../../../docs/images/logo-on-dark.svg");

    /// The examples' placeholders, each filled with the same code.
    fn examples() -> BTreeMap<&'static str, String> {
        let source = "// Copyright\n//\n//! An example.\n\nuse nadir::prelude::*;\n\n\
                      // Within: kept.\nfn main() { 1 < 2 }\n";
        let sources: Vec<(&'static str, String)> = crate::site::GUIDE_EXAMPLES
            .iter()
            .map(|(name, _)| (*name, source.to_string()))
            .collect();
        page::example_values(&sources)
    }

    /// Each page of the repository's templates, filled from `site`.
    fn pages(site: &Site) -> Vec<(&'static str, String)> {
        let values = page::values(site);
        let extra = examples();
        PAGES
            .iter()
            .map(|spec| {
                let template = match spec.body {
                    "site/pages/home.html" => include_str!("../../../site/pages/home.html"),
                    "site/pages/features.html" => {
                        include_str!("../../../site/pages/features.html")
                    }
                    "site/pages/demos-and-plans.html" => {
                        include_str!("../../../site/pages/demos-and-plans.html")
                    }
                    "site/pages/instructions.html" => {
                        include_str!("../../../site/pages/instructions.html")
                    }
                    "site/pages/architecture.html" => {
                        include_str!("../../../site/pages/architecture.html")
                    }
                    other => panic!("no template {other}"),
                };
                let html = render(LAYOUT, template, spec, site, &values, &extra)
                    .unwrap_or_else(|error| panic!("{}: {error}", spec.key));
                (spec.key, html)
            })
            .collect()
    }

    /// A site whose only diagram file is shown on every Architecture page.
    fn with_full_site(check: impl FnOnce(&Site)) {
        with_site(|site| {
            let diagrams: Vec<_> = ["architecture", "game-loop", "types"]
                .into_iter()
                .map(|key| page::Diagrams {
                    page: key,
                    ..site.diagrams[0].clone()
                })
                .collect();
            check(&Site {
                diagrams: &diagrams,
                ..*site
            });
        });
    }

    #[test]
    fn every_title_and_description_fits_search_results() {
        for spec in PAGES {
            assert!(
                spec.title.chars().count() <= 60,
                "{}: {}",
                spec.key,
                spec.title
            );
            assert!(
                (70..=160).contains(&spec.description.chars().count()),
                "{}: {} characters",
                spec.key,
                spec.description.chars().count()
            );
            assert!(spec.description.contains("Nadir"), "{}", spec.key);
        }
        let mut titles: Vec<_> = PAGES.iter().map(|spec| spec.title).collect();
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(titles.len(), PAGES.len(), "two pages share a title");
    }

    #[test]
    fn every_page_fills_with_its_own_head_and_no_placeholder_left() {
        let (track, _) = LOGO
            .split_once("<path ")
            .and_then(|(_, path)| path.split_once(" d=\""))
            .and_then(|(_, data)| data.split_once('"'))
            .expect("the logo's first path");
        with_full_site(|site| {
            for (key, html) in pages(site) {
                let spec = spec(key).expect("a page");
                assert!(!html.contains("{{"), "{key}: a placeholder is left");
                // The layout's license, but not the body's.
                assert_eq!(
                    html.matches("Licensed under the Apache License").count(),
                    1,
                    "{key}"
                );
                for expected in [
                    format!("<title>{}</title>", escape(spec.title)),
                    format!("<link rel=\"canonical\" href=\"{}\">", url_of(key)),
                    format!("<meta property=\"og:url\" content=\"{}\">", url_of(key)),
                    format!("<body class=\"page--{key}\">"),
                    "<meta property=\"og:image\" content=\"https://jabbott.dev/Nadir/media/field.\
                     png?v=0123456\">"
                        .to_string(),
                    "<meta property=\"og:image:width\" content=\"960\">".to_string(),
                    "<span>&copy; 2026 Joseph Abbott III · Apache-2.0</span>".to_string(),
                    "<a class=\"nadir-mono\" href=\"https://github.com/jabbott-iii/Nadir/commit/\
                     0123456789abcdef\">0123456</a>"
                        .to_string(),
                    // jabbott.dev's backdrop: circuits on the left, nerve
                    // cells on the right.
                    "<svg class=\"space__art space__art--circuits\"".to_string(),
                    "<svg class=\"space__art space__art--synapses\"".to_string(),
                    // jabbott.dev's theme button, the head's script that
                    // applies a saved light theme before the first paint,
                    // and the mark, the logo's N, whose track follows the
                    // theme.
                    "<button class=\"theme-toggle\" type=\"button\" aria-pressed=\"false\" \
                     data-theme-toggle>"
                        .to_string(),
                    "if (localStorage.getItem('jabbott:theme') === 'light') \
                     root.dataset.theme = 'light';"
                        .to_string(),
                    format!(
                        "<path d=\"{track}\" fill=\"currentColor\"/>\
                         <circle cx=\"65\" cy=\"65\" r=\"10\" fill=\"#f2c200\"/></svg>"
                    ),
                ] {
                    assert!(html.contains(&expected), "{key}: missing {expected:?}");
                }
                // One `<h1>` a page.
                assert_eq!(html.matches("<h1").count(), 1, "{key}");
            }
        });
    }

    #[test]
    fn the_navigation_marks_the_current_section_and_links_relative_to_the_page() {
        with_full_site(|site| {
            let pages = pages(site);
            let html = |key: &str| {
                pages
                    .iter()
                    .find(|(other, _)| *other == key)
                    .map(|(_, html)| html.as_str())
                    .unwrap_or_default()
            };
            assert!(html("home").contains("<a class=\"brand\" href=\"./\">"));
            assert!(
                html("home")
                    .contains("<a class=\"nav-tile nav-tile--features\" href=\"./features/\">")
            );
            assert!(html("features").contains(
                "<a class=\"nav-tile nav-tile--features is-current\" aria-current=\"page\" \
                 href=\"../features/\">"
            ));
            // A page below Architecture marks Architecture, not as itself.
            assert!(html("types").contains(
                "<a class=\"nav-tile nav-tile--architecture is-current\" \
                 href=\"../../architecture/\">"
            ));
            assert!(html("types").contains(
                "<nav class=\"breadcrumbs\" aria-label=\"Breadcrumb\"><ol><li><a \
                 href=\"../../\">Nadir</a></li><li><a href=\"../../architecture/\">Architecture\
                 </a></li><li aria-current=\"page\">The main types</li></ol></nav>"
            ));
            assert!(
                html("types")
                    .contains("<link rel=\"stylesheet\" href=\"../../diagrams.css?v=0123456\">")
            );
            assert!(!html("features").contains("diagrams.css"));
            assert!(html("types").contains(
                "<li><a class=\"chip is-active\" href=\"../../architecture/types/\" \
                 aria-current=\"page\">The main types</a></li>"
            ));
            // Only the pages with videos name one for link previews.
            assert!(html("demos-and-plans").contains("<meta property=\"og:video\""));
            assert!(!html("instructions").contains("<meta property=\"og:video\""));
            let guide = html("instructions");
            for expected in [
                // Each example without the comments it starts with, escaped.
                "<pre><code class=\"language-rust\">use nadir::prelude::*;\n\n// Within: \
                 kept.\nfn main() { 1 &lt; 2 }</code></pre>",
                "nadir_engine = \"0.4\"",
                "<dd>nadir_engine 0.4.0</dd>",
                "<time datetime=\"2026-10-31\">2026-10-31</time>",
                "/tree/0123456789abcdef/crates/engine/examples",
                "<dd>3 of 5 tasks</dd>",
                "<a href=\"#saves\">Saves</a>",
            ] {
                assert!(guide.contains(expected), "missing {expected:?}");
            }
            assert!(!guide.contains("An example."));
        });
    }

    #[test]
    fn every_guide_example_has_its_place_in_the_guide() {
        let template = include_str!("../../../site/pages/instructions.html");
        for (name, path) in crate::site::GUIDE_EXAMPLES {
            assert_eq!(
                template.matches(&format!("{{{{{name}}}}}")).count(),
                1,
                "{name}"
            );
            assert!(path.starts_with("crates/engine/examples/guide_"), "{path}");
        }
    }

    #[test]
    fn the_home_page_has_a_tile_for_each_section() {
        with_full_site(|site| {
            let pages = pages(site);
            let home = &pages[0].1;
            for expected in [
                "<h2 class=\"portal__title\"><a href=\"features/\">Features</a></h2>",
                "<h2 class=\"portal__title\"><a href=\"demos-and-plans/\">Demos and Plans</a></h2>",
                "<h2 class=\"portal__title\"><a href=\"instructions/\">Instructions</a></h2>",
                "<h2 class=\"portal__title\"><a href=\"architecture/\">Architecture</a></h2>",
                "<span>3 features · 1 shipped</span>",
                "<span>1 scene · 3/5 tasks</span>",
                "<span>17 sections · 8 examples</span>",
                "<span>6 diagrams · 3 pages</span>",
            ] {
                assert!(home.contains(expected), "missing {expected:?}");
            }
        });
    }

    #[test]
    fn an_architecture_page_draws_its_diagram_file() {
        with_full_site(|site| {
            let pages = pages(site);
            let (_, html) = pages
                .iter()
                .find(|(key, _)| *key == "architecture")
                .expect("the page");
            for expected in [
                "<h1 class=\"section-title section-title--xl\">C4 views</h1>",
                "<div class=\"page-head__lede nadir-arch__lede\"><p>The engine.</p></div>",
                "<li><a href=\"#1-system-context\">1. System context</a></li>",
                "<h2 id=\"2-containers\">2. Containers</h2>",
                "<svg class=\"dg\" width=\"10\" id=\"dg-1-system-context\"></svg>",
                "2 diagrams, drawn by the site's build",
                "href=\"https://github.com/jabbott-iii/Nadir/blob/0123456789abcdef/diagrams/\
                 c4-architecture.md\"><code>diagrams/c4-architecture.md</code>",
            ] {
                assert!(html.contains(expected), "missing {expected:?}");
            }
        });
    }

    /// The structured data of `html`, parsed.
    fn data(html: &str) -> Value {
        let (_, rest) = html
            .split_once("<script type=\"application/ld+json\">")
            .expect("the structured data");
        let (data, _) = rest.split_once("</script>").expect("its end");
        assert!(!data.contains('<'), "{data}");
        json::parse(data, nadir_codec::Limits::default()).expect("JSON")
    }

    /// The node of type `kind` in `data`'s graph.
    fn node<'a>(data: &'a Value, kind: &str) -> &'a Value {
        data.get("@graph")
            .and_then(Value::as_array)
            .and_then(|graph| {
                graph
                    .iter()
                    .find(|node| node.get("@type").and_then(Value::as_str) == Some(kind))
            })
            .unwrap_or_else(|| panic!("no {kind} node"))
    }

    /// The string `key` of the object `value`.
    fn string<'a>(value: &'a Value, key: &str) -> &'a str {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("no string `{key}`"))
    }

    #[test]
    fn each_page_s_structured_data_describes_it() {
        with_full_site(|site| {
            let pages = pages(site);
            let data_of = |key: &str| {
                data(
                    &pages
                        .iter()
                        .find(|(other, _)| *other == key)
                        .expect("a page")
                        .1,
                )
            };
            let home = data_of("home");
            assert_eq!(string(&home, "@context"), "https://schema.org");
            let website = node(&home, "WebSite");
            assert_eq!(string(website, "url"), "https://jabbott.dev/Nadir/");
            assert_eq!(
                website.get("isPartOf").map(|part| string(part, "@id")),
                Some("https://jabbott.dev/#website")
            );
            let collection = node(&home, "CollectionPage");
            let sections = collection
                .get("hasPart")
                .and_then(|list| list.get("itemListElement"))
                .and_then(Value::as_array)
                .expect("the sections");
            let names: Vec<&str> = sections
                .iter()
                .map(|entry| string(entry.get("item").expect("an item"), "name"))
                .collect();
            assert_eq!(
                names,
                [
                    "Features",
                    "Demos and Plans",
                    "Instructions",
                    "Architecture"
                ]
            );
            let engine = node(&home, "SoftwareSourceCode");
            assert_eq!(
                string(engine, "codeRepository"),
                "https://github.com/jabbott-iii/Nadir"
            );
            assert_eq!(string(engine, "version"), "0.4.0");

            let features = data_of("features");
            let list = node(&features, "CollectionPage")
                .get("mainEntity")
                .and_then(|list| list.get("itemListElement"))
                .and_then(Value::as_array)
                .expect("the features");
            assert_eq!(list.len(), 3);
            assert_eq!(
                string(list[0].get("item").expect("an item"), "url"),
                "https://jabbott.dev/Nadir/features/#tilemaps"
            );
            // The `<` of a caption is read back as it was, though the page
            // holds none in its script.
            let demos = data_of("demos-and-plans");
            let video = node(&demos, "VideoObject");
            assert_eq!(
                string(video, "@id"),
                "https://jabbott.dev/Nadir/demos-and-plans/#scene-field"
            );
            assert_eq!(string(video, "description"), "A person <walks>.");
            assert_eq!(string(video, "duration"), "PT10S");
            let sandbox = node(&demos, "SoftwareApplication");
            assert_eq!(
                string(sandbox, "downloadUrl"),
                "https://jabbott.dev/Nadir/downloads/nadir-sandbox-linux-x86_64.tar.gz?v=0123456"
            );
            assert_eq!(
                string(sandbox, "softwareRequirements"),
                "X11 with OpenGL 3.3 and glibc 2.34 or newer"
            );

            let types = data_of("types");
            let article = node(&types, "TechArticle");
            assert_eq!(
                string(article, "url"),
                "https://jabbott.dev/Nadir/architecture/types/"
            );
            let crumbs: Vec<&str> = article
                .get("breadcrumb")
                .and_then(|list| list.get("itemListElement"))
                .and_then(Value::as_array)
                .expect("the breadcrumbs")
                .iter()
                .map(|crumb| string(crumb, "name"))
                .collect();
            assert_eq!(crumbs, ["Nadir", "Architecture", "The main types"]);
            assert_eq!(
                article
                    .get("articleSection")
                    .and_then(Value::as_array)
                    .map(<[Value]>::len),
                Some(2)
            );
        });
    }

    #[test]
    fn text_in_a_script_cannot_end_it() {
        let text = "</script><!-- & -->";
        let json = json::to_string_compact(&Value::String(text.to_string()));
        let safe = script_safe(&json);
        assert!(!safe.contains(['<', '>', '&']), "{safe}");
        assert_eq!(
            json::parse(&safe, nadir_codec::Limits::default()),
            Ok(Value::String(text.to_string()))
        );
    }

    #[test]
    fn the_sitemap_lists_every_page() {
        with_site(|site| {
            let xml = sitemap(site);
            assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset"));
            assert_eq!(xml.matches("<url>").count(), PAGES.len());
            assert!(xml.contains(
                "  <url><loc>https://jabbott.dev/Nadir/architecture/game-loop/</loc>\
                 <lastmod>2026-10-31T21:28:48-07:00</lastmod></url>\n"
            ));
            assert!(xml.ends_with("</urlset>\n"));
        });
    }
}
