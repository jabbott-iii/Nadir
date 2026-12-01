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

//! The engine's Mermaid diagrams, drawn as SVG when the site is built.
//!
//! `diagrams/*.md` holds the engine's diagrams as Mermaid, a text language
//! for diagrams that GitHub draws. Drawing them in the browser would need
//! Mermaid's script, a third-party dependency, so `cargo xtask site` draws
//! them here instead, into SVG that sits in the page's HTML: readable with
//! no script, and by search engines and screen readers through each
//! drawing's `<desc>`.
//!
//! Only the part of Mermaid those diagrams use is understood: flowcharts
//! (the C4 views), sequence diagrams (the game loop), and class diagrams
//! (the main types). Any other line is an error that names it, so a new
//! construct in a diagram fails the build instead of vanishing from the
//! page.

mod class;
mod flowchart;
mod layout;
mod sequence;
mod svg;
mod text;

/// Draws the Mermaid diagram `source` (the text inside a ```mermaid fence,
/// whose first line names its kind) as one `<svg>` element. `id` prefixes
/// every id inside it (markers, title, desc), since a page holds many;
/// `title` becomes its `<title>`.
///
/// # Errors
///
/// Names the 1-based line of `source`, and its text, that is not part of
/// the Mermaid this module reads, or a block left open.
pub(crate) fn render(source: &str, id: &str, title: &str) -> Result<String, String> {
    let mut lines: Vec<(usize, &str)> = source
        .lines()
        .enumerate()
        .map(|(at, line)| (at + 1, line.trim()))
        .filter(|(_, line)| !line.is_empty() && !line.starts_with("%%"))
        .collect();
    if lines.is_empty() {
        return Err("the diagram is empty".to_string());
    }
    let header = lines.remove(0);
    match header.1.split_whitespace().next() {
        Some("flowchart" | "graph") => flowchart::render(header, &lines, id, title),
        Some("sequenceDiagram") if header.1 == "sequenceDiagram" => {
            sequence::render(&lines, id, title)
        }
        Some("classDiagram") if header.1 == "classDiagram" => class::render(&lines, id, title),
        _ => Err(format!(
            "line {}: `{}` is not a kind of diagram this renderer draws",
            header.0, header.1
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ```mermaid blocks of `markdown`, each with the heading above it.
    fn blocks(markdown: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut heading = String::new();
        let mut inside: Option<String> = None;
        for line in markdown.lines() {
            if let Some(block) = &mut inside {
                if line.trim() == "```" {
                    out.push((heading.clone(), std::mem::take(block)));
                    inside = None;
                } else {
                    block.push_str(line);
                    block.push('\n');
                }
            } else if line.trim() == "```mermaid" {
                inside = Some(String::new());
            } else if let Some(title) = line.strip_prefix("## ") {
                heading = title.to_string();
            }
        }
        out
    }

    /// The names of the opening and closing tags of `svg`, checked to
    /// balance, and every `id` attribute.
    fn check_well_formed(svg: &str) -> Vec<String> {
        let mut stack: Vec<String> = Vec::new();
        let mut ids = Vec::new();
        let mut rest = svg;
        while let Some(start) = rest.find('<') {
            let after = &rest[start + 1..];
            let end = after.find('>').expect("a tag ends");
            let tag = &after[..end];
            rest = &after[end + 1..];
            assert!(!tag.contains('<'), "a tag holds `<`: {tag}");
            if let Some(name) = tag.strip_prefix('/') {
                let open = stack.pop().expect("a closing tag has an opening one");
                assert_eq!(open, name, "</{name}> closes <{open}>");
            } else {
                let name = tag
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_end_matches('/')
                    .to_string();
                if let Some(at) = tag.find(" id=\"") {
                    let value = &tag[at + 5..];
                    ids.push(value[..value.find('"').unwrap()].to_string());
                }
                if !tag.ends_with('/') {
                    stack.push(name);
                }
            }
        }
        assert!(stack.is_empty(), "left open: {stack:?}");
        // Text outside tags holds no raw `&` but entities.
        ids
    }

    /// The labels the desc must mention: each node's title, participant's
    /// name, or class's name in `source`.
    fn names(source: &str) -> Vec<String> {
        let kind = source.split_whitespace().next().unwrap_or("");
        let mut out = Vec::new();
        for line in source.lines().map(str::trim) {
            match kind {
                "sequenceDiagram" => {
                    if let Some(rest) = line.strip_prefix("participant ") {
                        let label = rest.split_once(" as ").map_or(rest, |(_, l)| l);
                        out.push(text::generics(label.trim()));
                    }
                }
                "classDiagram" => {
                    if let Some(rest) = line.strip_prefix("class ") {
                        let rest = rest.trim_end_matches('{').trim();
                        out.push(match rest.find("[\"") {
                            Some(at) => text::generics(&rest[at + 2..rest.len() - 2]),
                            None => text::generics(rest),
                        });
                    }
                }
                _ => {
                    let at = ["[(\"", "([\"", "[\""]
                        .iter()
                        .filter_map(|open| line.find(open).map(|at| at + open.len()))
                        .min();
                    if let Some(at) = at
                        && !line.starts_with("subgraph")
                    {
                        let close = line[at..].find('"').unwrap() + at;
                        out.push(text::breaks(&text::generics(&line[at..close]))[0].clone());
                    }
                }
            }
        }
        out
    }

    #[test]
    fn every_diagram_in_the_repository_draws_well_formed_and_described() {
        let files = [
            ("c4", include_str!("../../../diagrams/c4-architecture.md")),
            (
                "loop",
                include_str!("../../../diagrams/game-loop-sequence.md"),
            ),
            ("types", include_str!("../../../diagrams/class-diagram.md")),
        ];
        let mut count = 0;
        for (prefix, markdown) in files {
            for (index, (heading, source)) in blocks(markdown).into_iter().enumerate() {
                let id = format!("{prefix}-{index}");
                let svg = render(&source, &id, &heading)
                    .unwrap_or_else(|error| panic!("{prefix} `{heading}`: {error}"));
                let ids = check_well_formed(&svg);
                let mut unique = ids.clone();
                unique.sort();
                unique.dedup();
                assert_eq!(
                    unique.len(),
                    ids.len(),
                    "{prefix} `{heading}`: repeated ids"
                );
                for value in &ids {
                    assert!(
                        value.starts_with(&format!("{id}-")),
                        "{value} lacks the prefix {id}"
                    );
                }
                let desc_start = svg.find("<desc").unwrap();
                let desc_end = svg.find("</desc>").unwrap();
                let desc = &svg[desc_start..desc_end];
                for name in names(&source) {
                    assert!(
                        desc.contains(&text::escape(&name)),
                        "{prefix} `{heading}`: the desc misses {name:?}"
                    );
                }
                count += 1;
            }
        }
        assert_eq!(count, 54);
    }

    #[test]
    fn an_unknown_kind_or_an_empty_source_fails() {
        assert_eq!(
            render("pie\n\"a\": 1", "x", "t").unwrap_err(),
            "line 1: `pie` is not a kind of diagram this renderer draws"
        );
        assert_eq!(
            render("\n  \n", "x", "t").unwrap_err(),
            "the diagram is empty"
        );
        assert_eq!(
            render("%% a comment\nclassDiagram\nA *-- B\nA ?? B", "x", "t").unwrap_err(),
            "line 4: cannot read `A ?? B`"
        );
    }

    #[test]
    fn the_title_and_ids_carry_the_given_names() {
        let svg = render("flowchart LR\na --> b", "view-1", "A <b> & c").unwrap();
        assert!(svg.starts_with("<svg class=\"dg dg--flowchart\""), "{svg}");
        assert!(svg.contains("<title id=\"view-1-title\">A &lt;b&gt; &amp; c</title>"));
        assert!(svg.contains("aria-labelledby=\"view-1-title view-1-desc\""));
        assert!(svg.contains("<marker id=\"view-1-arrow\""));
        assert!(
            svg.contains("A flowchart, left to right. Boxes: a. b. Arrows: a to b."),
            "{svg}"
        );
    }
}
