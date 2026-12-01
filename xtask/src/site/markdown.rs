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

//! The Markdown the site shows, as HTML: the files in `diagrams/`, whose
//! prose goes on the Architecture pages around their diagrams, and the
//! roadmap's titles and backlog, inline.
//!
//! It reads the Markdown those files use, and no more: a `#` title, `##`
//! and `###` headings, paragraphs, lists (`-` or `1.`, an item running on
//! over the lines below it), tables, fenced code, and inline code, bold,
//! and links. A fence tagged `mermaid` is a diagram, which the caller
//! draws.

use std::fmt::Write as _;

use super::page::escape;

/// A diagram file as a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Document {
    /// The `#` title, as plain text.
    pub(crate) title: String,
    /// What comes before the first `##` heading, as HTML.
    pub(crate) lede: String,
    /// Each `##` heading and what follows it.
    pub(crate) sections: Vec<Section>,
    /// How many diagrams it draws.
    pub(crate) diagrams: usize,
}

/// A `##` section of a [`Document`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Section {
    /// Its anchor, made from its heading.
    pub(crate) id: String,
    /// Its heading, as plain text.
    pub(crate) heading: String,
    /// Its heading, as HTML.
    pub(crate) heading_html: String,
    /// What follows the heading, as HTML.
    pub(crate) body: String,
}

/// `markdown` as a [`Document`]. Each diagram is drawn by
/// `draw(source, id, title)`, where `source` is the fence's text, `id` is
/// unique on the page, and `title` is its section's heading; what it
/// returns, an `<svg>`, goes in a figure that scrolls sideways when it is
/// wider than the page.
///
/// # Errors
///
/// No `#` title on the first line, a fence or table left open, or what
/// `draw` returns, with the line of the fence.
pub(crate) fn document(
    markdown: &str,
    mut draw: impl FnMut(&str, &str, &str) -> Result<String, String>,
) -> Result<Document, String> {
    let lines: Vec<&str> = markdown.lines().collect();
    let title = lines
        .first()
        .and_then(|line| line.strip_prefix("# "))
        .ok_or_else(|| "line 1: a document starts with its `# ` title".to_string())?
        .trim()
        .to_string();
    let mut document = Document {
        title,
        lede: String::new(),
        sections: Vec::new(),
        diagrams: 0,
    };
    let mut ids = Ids::default();
    let mut at = 1;
    let mut body = String::new();
    let mut heading: Option<(String, String)> = None;
    let mut finish = |heading: Option<(String, String)>, body: &mut String| {
        let html = std::mem::take(body);
        match heading {
            None => document.lede = html,
            Some((id, text)) => document.sections.push(Section {
                id,
                heading_html: inline(&text),
                heading: plain(&text),
                body: html,
            }),
        }
    };
    let mut drawn = 0;
    while at < lines.len() {
        let line = lines[at];
        if let Some(text) = line.strip_prefix("## ") {
            finish(heading.take(), &mut body);
            heading = Some((ids.take(&slug(text)), text.trim().to_string()));
            at += 1;
            continue;
        }
        if let Some(text) = line.strip_prefix("### ") {
            let id = ids.take(&slug(text));
            let _ = writeln!(body, "<h3 id=\"{id}\">{}</h3>", inline(text.trim()));
            at += 1;
            continue;
        }
        if let Some(tag) = line.strip_prefix("```") {
            let start = at;
            let end = lines[at + 1..]
                .iter()
                .position(|line| line.starts_with("```"))
                .map(|offset| at + 1 + offset)
                .ok_or_else(|| format!("line {}: the fence is never closed", start + 1))?;
            let source = lines[at + 1..end].join("\n");
            if tag.trim() == "mermaid" {
                drawn += 1;
                let section = heading.as_ref().map_or("diagram", |(id, _)| id.as_str());
                let id = ids.take(&format!("dg-{section}"));
                let title = heading
                    .as_ref()
                    .map_or_else(|| document_title(&lines), |(_, text)| plain(text));
                let svg = draw(&source, &id, &title)
                    .map_err(|error| format!("line {}: {error}", start + 1))?;
                let _ = writeln!(body, "{}", figure(&id, &title, &svg));
            } else {
                let class = match tag.trim() {
                    "" => String::new(),
                    language => format!(" class=\"language-{}\"", escape(language)),
                };
                let _ = writeln!(body, "<pre><code{class}>{}</code></pre>", escape(&source));
            }
            at = end + 1;
            continue;
        }
        if line.starts_with('|') {
            let end = lines[at..]
                .iter()
                .position(|line| !line.starts_with('|'))
                .map_or(lines.len(), |offset| at + offset);
            body.push_str(
                &table(&lines[at..end]).map_err(|error| format!("line {}: {error}", at + 1))?,
            );
            at = end;
            continue;
        }
        if let Some(kind) = list_kind(line) {
            let end = lines[at..]
                .iter()
                .position(|line| line.trim().is_empty())
                .map_or(lines.len(), |offset| at + offset);
            body.push_str(&list(kind, &lines[at..end]));
            at = end;
            continue;
        }
        if line.trim().is_empty() {
            at += 1;
            continue;
        }
        let end = lines[at..]
            .iter()
            .position(|line| {
                line.trim().is_empty()
                    || line.starts_with('#')
                    || line.starts_with("```")
                    || line.starts_with('|')
                    || list_kind(line).is_some()
            })
            .map_or(lines.len(), |offset| at + offset);
        let _ = writeln!(body, "<p>{}</p>", inline(&lines[at..end].join(" ")));
        at = end;
    }
    finish(heading.take(), &mut body);
    document.diagrams = drawn;
    Ok(document)
}

/// The title on a document's first line, for a diagram before any section.
fn document_title(lines: &[&str]) -> String {
    lines
        .first()
        .and_then(|line| line.strip_prefix("# "))
        .map_or_else(String::new, plain)
}

/// A diagram's figure: its SVG in a frame that scrolls sideways, sized by
/// the SVG's own width, which the stylesheet lets it shrink to nine tenths
/// of before it scrolls.
fn figure(id: &str, title: &str, svg: &str) -> String {
    let width = svg_width(svg).unwrap_or(800.0);
    format!(
        "<figure class=\"dg-figure panel\" id=\"fig-{id}\">\n<div class=\"dg-scroll\" \
         tabindex=\"0\" role=\"region\" aria-label=\"{} (scrolls sideways)\" \
         style=\"--dg-w: {width}px\">\n{svg}\n</div>\n</figure>",
        escape(title)
    )
}

/// The `width` of the `<svg>` that `svg` starts with, if it gives one.
fn svg_width(svg: &str) -> Option<f64> {
    let tag = &svg[..svg.find('>')?];
    let rest = &tag[tag.find(" width=\"")? + 8..];
    rest[..rest.find('"')?].parse().ok()
}

/// The anchors of a page, each given once: a second `slug` gets `-2`.
#[derive(Default)]
struct Ids {
    taken: Vec<String>,
}

impl Ids {
    fn take(&mut self, wanted: &str) -> String {
        let mut id = wanted.to_string();
        let mut n = 1;
        while self.taken.contains(&id) {
            n += 1;
            id = format!("{wanted}-{n}");
        }
        self.taken.push(id.clone());
        id
    }
}

/// An anchor for `heading`: its letters and digits, lowercase, with one
/// `-` for each run of anything else, and none at either end.
pub(crate) fn slug(heading: &str) -> String {
    let mut slug = String::new();
    let mut gap = false;
    for c in plain(heading).chars() {
        if c.is_alphanumeric() {
            if gap && !slug.is_empty() {
                slug.push('-');
            }
            gap = false;
            slug.extend(c.to_lowercase());
        } else {
            gap = true;
        }
    }
    if slug.is_empty() {
        "section".to_string()
    } else {
        slug
    }
}

/// Which list a line starts, if any: `-` for a bulleted one, `1` for a
/// numbered one.
fn list_kind(line: &str) -> Option<char> {
    if line.starts_with("- ") {
        return Some('-');
    }
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    (digits > 0 && line[digits..].starts_with(". ")).then_some('1')
}

/// A list of `lines`, each item running on over the lines below it that
/// start no item.
fn list(kind: char, lines: &[&str]) -> String {
    let mut items: Vec<String> = Vec::new();
    for line in lines {
        let start = if kind == '-' {
            line.strip_prefix("- ")
        } else {
            list_kind(line)
                .filter(|&other| other == '1')
                .and_then(|_| line.split_once(". ").map(|(_, rest)| rest))
        };
        match (start, items.last_mut()) {
            (Some(text), _) => items.push(text.trim().to_string()),
            (None, Some(item)) => {
                item.push(' ');
                item.push_str(line.trim());
            }
            (None, None) => items.push(line.trim().to_string()),
        }
    }
    let tag = if kind == '-' { "ul" } else { "ol" };
    let mut html = format!("<{tag}>\n");
    for item in items {
        let _ = writeln!(html, "<li>{}</li>", inline(&item));
    }
    let _ = writeln!(html, "</{tag}>");
    html
}

/// A table of `lines`: a header row, the row of `:-` that ends it, then
/// the body's rows.
fn table(lines: &[&str]) -> Result<String, String> {
    let (header, rest) = lines
        .split_first()
        .ok_or_else(|| "a table with no rows".to_string())?;
    let (rule, rows) = rest
        .split_first()
        .ok_or_else(|| "a table with no `| :- |` row under its header".to_string())?;
    if !cells(rule)
        .iter()
        .all(|cell| !cell.is_empty() && cell.chars().all(|c| matches!(c, '-' | ':' | ' ')))
    {
        return Err(format!("`{rule}` is not a table's `| :- |` row"));
    }
    let mut html = String::from("<div class=\"nadir-table\"><table>\n<thead><tr>");
    for cell in cells(header) {
        let _ = write!(html, "<th>{}</th>", inline(&cell));
    }
    html.push_str("</tr></thead>\n<tbody>\n");
    for row in rows {
        html.push_str("<tr>");
        for cell in cells(row) {
            let _ = write!(html, "<td>{}</td>", inline(&cell));
        }
        html.push_str("</tr>\n");
    }
    html.push_str("</tbody>\n</table></div>\n");
    Ok(html)
}

/// The cells of a table's `row`, split at each `|` outside inline code,
/// with `\|` a `|` of the text.
pub(crate) fn cells(row: &str) -> Vec<String> {
    let inner = row.trim();
    let inner = inner.strip_prefix('|').unwrap_or(inner);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let mut cells = vec![String::new()];
    let mut code = false;
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        let cell = cells.last_mut().expect("there is always a cell");
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cell.push('|');
                chars.next();
            }
            '`' => {
                code = !code;
                cell.push(c);
            }
            '|' if !code => cells.push(String::new()),
            _ => cell.push(c),
        }
    }
    cells
        .into_iter()
        .map(|cell| cell.trim().to_string())
        .collect()
}

/// `text`'s inline Markdown as HTML: `code`, **bold**, and [links](url),
/// with everything else escaped. Bold may hold code, so each code span
/// stands as [`CODE`] while the rest is read, and is put back after.
pub(crate) fn inline(text: &str) -> String {
    let mut masked = String::with_capacity(text.len());
    let mut spans = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        let Some(length) = rest[start + 1..].find('`') else {
            break;
        };
        masked.push_str(&rest[..start].replace(CODE, ""));
        masked.push(CODE);
        spans.push(format!(
            "<code>{}</code>",
            escape(&rest[start + 1..start + 1 + length])
        ));
        rest = &rest[start + 2 + length..];
    }
    masked.push_str(&rest.replace(CODE, ""));
    let html = emphasis(&masked);
    let mut out = String::with_capacity(html.len() + 16);
    let mut spans = spans.into_iter();
    for c in html.chars() {
        if c == CODE {
            out.push_str(&spans.next().unwrap_or_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// What stands for a code span in [`inline`]: a character of Unicode's
/// private use area, which the text's own copies of are dropped.
const CODE: char = '\u{E000}';

/// `text`, which holds no inline code, with its bold and links as HTML.
fn emphasis(text: &str) -> String {
    let mut html = String::new();
    let mut rest = text;
    loop {
        let bold = rest.find("**");
        let link = rest.find('[');
        match (bold, link) {
            (Some(at), link) if link.is_none_or(|link| at < link) => {
                let Some(length) = rest[at + 2..].find("**") else {
                    html.push_str(&escape(rest));
                    return html;
                };
                html.push_str(&escape(&rest[..at]));
                let _ = write!(
                    html,
                    "<strong>{}</strong>",
                    emphasis(&rest[at + 2..at + 2 + length])
                );
                rest = &rest[at + 4 + length..];
            }
            (_, Some(at)) => {
                let parsed = rest[at + 1..].find("](").and_then(|close| {
                    let label = &rest[at + 1..at + 1 + close];
                    let after = &rest[at + 3 + close..];
                    after
                        .find(')')
                        .map(|end| (label, &after[..end], &after[end + 1..]))
                });
                match parsed {
                    Some((label, url, after)) if !url.contains(char::is_whitespace) => {
                        html.push_str(&escape(&rest[..at]));
                        let _ = write!(html, "<a href=\"{}\">{}</a>", escape(url), emphasis(label));
                        rest = after;
                    }
                    _ => {
                        html.push_str(&escape(&rest[..=at]));
                        rest = &rest[at + 1..];
                    }
                }
            }
            _ => {
                html.push_str(&escape(rest));
                return html;
            }
        }
    }
}

/// `text` without its inline Markdown: what a reader sees of it.
pub(crate) fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.trim();
    while let Some(at) = rest.find(['`', '*', '[', ']']) {
        out.push_str(&rest[..at]);
        let c = &rest[at..=at];
        rest = &rest[at + 1..];
        if c == "]"
            && let Some(after) = rest.strip_prefix('(')
        {
            rest = after.find(')').map_or(after, |end| &after[end + 1..]);
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_diagrams(_: &str, _: &str, _: &str) -> Result<String, String> {
        Err("no diagram expected".to_string())
    }

    #[test]
    fn inline_markdown_becomes_escaped_html() {
        assert_eq!(
            inline("A `Vec<T>` & **bold `x`** [the docs](https://x.y/a?b=1&c=2)."),
            "A <code>Vec&lt;T&gt;</code> &amp; <strong>bold <code>x</code></strong> \
             <a href=\"https://x.y/a?b=1&amp;c=2\">the docs</a>."
        );
        assert_eq!(inline("an `open code span"), "an `open code span");
        assert_eq!(inline("**open bold"), "**open bold");
        assert_eq!(inline("a [bracket] alone"), "a [bracket] alone");
        assert_eq!(inline("<script>"), "&lt;script&gt;");
    }

    #[test]
    fn plain_text_drops_the_markup() {
        assert_eq!(
            plain("The `App` and **its** [world](x.md)"),
            "The App and its world"
        );
        assert_eq!(plain("  1. System context "), "1. System context");
    }

    #[test]
    fn slugs_keep_letters_and_digits() {
        assert_eq!(slug("1. System context"), "1-system-context");
        assert_eq!(
            slug("core: generational handles"),
            "core-generational-handles"
        );
        assert_eq!(
            slug("The ticks of a frame: App::update"),
            "the-ticks-of-a-frame-app-update"
        );
        assert_eq!(slug("`nadir-core`"), "nadir-core");
        assert_eq!(slug("!!!"), "section");
    }

    #[test]
    fn table_cells_split_outside_code() {
        assert_eq!(
            cells("| `a | b` | c \\| d | **e** |"),
            ["`a | b`", "c | d", "**e**"]
        );
    }

    #[test]
    fn a_document_becomes_a_title_a_lede_and_sections() {
        let markdown = "# Diagrams\n\nWhat they show,\nin two lines.\n\n## 1. The `App`\n\n\
                        - one\n  running on\n- two\n\n1. first\n2. second\n\n### Below\n\n\
                        | A | B |\n| :- | :- |\n| `x` | y |\n\n```rust\nlet a = 1 < 2;\n```\n\n\
                        ## 1. The App\n\nAgain.\n";
        let document = document(markdown, no_diagrams).expect("a document");
        assert_eq!(document.title, "Diagrams");
        assert_eq!(document.lede, "<p>What they show, in two lines.</p>\n");
        assert_eq!(document.diagrams, 0);
        assert_eq!(document.sections.len(), 2);
        let first = &document.sections[0];
        assert_eq!(first.id, "1-the-app");
        assert_eq!(first.heading, "1. The App");
        assert_eq!(first.heading_html, "1. The <code>App</code>");
        assert_eq!(
            first.body,
            "<ul>\n<li>one running on</li>\n<li>two</li>\n</ul>\n\
             <ol>\n<li>first</li>\n<li>second</li>\n</ol>\n\
             <h3 id=\"below\">Below</h3>\n\
             <div class=\"nadir-table\"><table>\n<thead><tr><th>A</th><th>B</th></tr></thead>\n\
             <tbody>\n<tr><td><code>x</code></td><td>y</td></tr>\n</tbody>\n</table></div>\n\
             <pre><code class=\"language-rust\">let a = 1 &lt; 2;</code></pre>\n"
        );
        // A second heading of the same words gets an anchor of its own.
        assert_eq!(document.sections[1].id, "1-the-app-2");
        assert_eq!(document.sections[1].body, "<p>Again.</p>\n");
    }

    #[test]
    fn each_diagram_is_drawn_into_a_figure_with_its_section_title() {
        let markdown = "# T\n\n## 2. Containers\n\n```mermaid\nflowchart LR\n  a --> b\n```\n\n\
                        ```mermaid\nflowchart TB\n```\n";
        let mut calls = Vec::new();
        let document = document(markdown, |source, id, title| {
            calls.push((source.to_string(), id.to_string(), title.to_string()));
            Ok("<svg class=\"dg\" width=\"640\" height=\"80\"></svg>".to_string())
        })
        .expect("a document");
        assert_eq!(document.diagrams, 2);
        assert_eq!(
            calls,
            [
                (
                    "flowchart LR\n  a --> b".to_string(),
                    "dg-2-containers".to_string(),
                    "2. Containers".to_string()
                ),
                (
                    "flowchart TB".to_string(),
                    "dg-2-containers-2".to_string(),
                    "2. Containers".to_string()
                ),
            ]
        );
        assert!(document.sections[0].body.starts_with(
            "<figure class=\"dg-figure panel\" id=\"fig-dg-2-containers\">\n<div \
             class=\"dg-scroll\" tabindex=\"0\" role=\"region\" aria-label=\"2. Containers \
             (scrolls sideways)\" style=\"--dg-w: 640px\">\n<svg"
        ));
    }

    #[test]
    fn errors_name_their_line() {
        assert_eq!(
            document("no title", no_diagrams),
            Err("line 1: a document starts with its `# ` title".to_string())
        );
        assert_eq!(
            document("# T\n\n```mermaid\nflowchart LR\n", no_diagrams),
            Err("line 3: the fence is never closed".to_string())
        );
        assert_eq!(
            document("# T\n\n```mermaid\nx\n```\n", no_diagrams),
            Err("line 3: no diagram expected".to_string())
        );
        assert_eq!(
            document("# T\n\n| A |\n| no |\n", no_diagrams),
            Err("line 3: `| no |` is not a table's `| :- |` row".to_string())
        );
    }

    #[test]
    fn the_repository_s_diagram_files_read_as_documents() {
        for (name, markdown) in [
            ("c4", include_str!("../../../diagrams/c4-architecture.md")),
            (
                "loop",
                include_str!("../../../diagrams/game-loop-sequence.md"),
            ),
            ("types", include_str!("../../../diagrams/class-diagram.md")),
        ] {
            let mut count = 0;
            let document = document(markdown, |_, _, _| {
                count += 1;
                Ok("<svg width=\"1\"></svg>".to_string())
            })
            .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(document.diagrams, count, "{name}");
            assert!(count > 0, "{name}");
            assert!(!document.lede.is_empty(), "{name}");
        }
    }
}
