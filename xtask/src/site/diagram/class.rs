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

//! Mermaid class diagrams, which draw the engine's main types: classes in
//! three compartments (the name with its annotation, the fields, the
//! methods), the relations between them with UML's ends, and notes.

use std::fmt::Write as _;

use super::layout::{self, Direction, End, Point, Rect};
use super::svg::{self, Anchor, Line, Marker};
use super::text::{escape, generics, identifier, num, quoted, unknown, widest, wrap};

/// The size of a class's name.
const NAME_SIZE: f64 = 13.0;
/// The size of its annotation, such as «trait».
const ANNOTATION_SIZE: f64 = 11.0;
/// The size of its members.
const MEMBER_SIZE: f64 = 12.0;
/// The height of a line of a member.
const MEMBER_LINE: f64 = 15.0;
/// The space between a class's text and its sides.
const PAD_X: f64 = 12.0;
/// The space above and below each compartment's text.
const PAD_Y: f64 = 5.0;
/// The narrowest a class is drawn.
const MIN_WIDTH: f64 = 90.0;
/// The size of a relation's label and of its ends' counts.
const LABEL_SIZE: f64 = 11.0;
/// The height of a line of a label.
const LABEL_LINE: f64 = 14.0;
/// How many characters a line of a label holds before it wraps.
const LABEL_WRAP: usize = 26;
/// How many characters a line of a note holds before it wraps.
const NOTE_WRAP: usize = 36;

/// A member of a class: a field or a method, as written, with its generics
/// shown in angle brackets.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Member {
    text: String,
    /// `$`: static, drawn underlined.
    is_static: bool,
}

/// A class.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Class {
    id: String,
    /// The name it is drawn with.
    label: String,
    /// What `<<...>>` says it is, such as `trait`.
    annotation: Option<String>,
    fields: Vec<Member>,
    methods: Vec<Member>,
}

/// The kind of a relation, by its syntax.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// `A *-- B`: A owns B. A filled diamond at A.
    Composition,
    /// `A o-- B`: A holds B. A hollow diamond at A.
    Aggregation,
    /// `A --> B`: A refers to B. An arrow at B.
    Association,
    /// `A ..> B`: A uses B. A dashed line, an open arrow at B.
    Dependency,
    /// `A <|.. B`: B implements A. A dashed line, a hollow triangle at A.
    Realization,
    /// `A <|-- B`: B requires A. A hollow triangle at A.
    Inheritance,
    /// `A ..|> B`: A implements B. A dashed line, a hollow triangle at B.
    Implements,
}

impl Kind {
    /// The syntax of each kind, longest first, so none is read as part of
    /// another.
    const ALL: [(&'static str, Kind); 7] = [
        ("<|--", Kind::Inheritance),
        ("<|..", Kind::Realization),
        ("..|>", Kind::Implements),
        ("*--", Kind::Composition),
        ("o--", Kind::Aggregation),
        ("-->", Kind::Association),
        ("..>", Kind::Dependency),
    ];

    /// Whether its line is dashed.
    fn dashed(self) -> bool {
        matches!(
            self,
            Kind::Dependency | Kind::Realization | Kind::Implements
        )
    }

    /// The marker at its first class and at its second.
    fn markers(self) -> (Option<Marker>, Option<Marker>) {
        match self {
            Kind::Composition => (Some(Marker::Diamond), None),
            Kind::Aggregation => (Some(Marker::HollowDiamond), None),
            Kind::Association => (None, Some(Marker::Arrow)),
            Kind::Dependency => (None, Some(Marker::Open)),
            Kind::Realization | Kind::Inheritance => (Some(Marker::Triangle), None),
            Kind::Implements => (None, Some(Marker::Triangle)),
        }
    }

    /// The relation in words, between the names of its two classes.
    fn words(self, a: &str, b: &str) -> String {
        match self {
            Kind::Composition => format!("{a} owns {b}"),
            Kind::Aggregation => format!("{a} holds {b}"),
            Kind::Association => format!("{a} refers to {b}"),
            Kind::Dependency => format!("{a} uses {b}"),
            Kind::Realization => format!("{b} implements {a}"),
            Kind::Inheritance => format!("{b} requires {a}"),
            Kind::Implements => format!("{a} implements {b}"),
        }
    }
}

/// A relation between two classes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Relation {
    from: usize,
    to: usize,
    kind: Kind,
    /// The counts at each end, such as `1` and `0..*`.
    counts: (Option<String>, Option<String>),
    label: Option<String>,
}

/// A note tied to a class.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Note {
    class: usize,
    text: String,
}

/// A parsed class diagram.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Diagram {
    direction: Direction,
    classes: Vec<Class>,
    relations: Vec<Relation>,
    notes: Vec<Note>,
}

/// Draws the class diagram whose lines after the first are `body`.
pub(super) fn render(body: &[(usize, &str)], id: &str, title: &str) -> Result<String, String> {
    let diagram = parse(body)?;
    Ok(draw(&diagram, id, title))
}

/// Reads the diagram's lines.
fn parse(body: &[(usize, &str)]) -> Result<Diagram, String> {
    let mut diagram = Diagram {
        direction: Direction::Down,
        classes: Vec::new(),
        relations: Vec::new(),
        notes: Vec::new(),
    };
    let mut open: Option<usize> = None;
    for &(line, text) in body {
        if let Some(class) = open {
            if text == "}" {
                open = None;
            } else if let Some(inner) = text.strip_prefix("<<").and_then(|t| t.strip_suffix(">>")) {
                diagram.classes[class].annotation = Some(inner.trim().to_string());
            } else {
                let member = parse_member(text);
                if text.contains('(') {
                    diagram.classes[class].methods.push(member);
                } else {
                    diagram.classes[class].fields.push(member);
                }
            }
            continue;
        }
        if let Some(rest) = text.strip_prefix("direction ") {
            diagram.direction = match rest.trim() {
                "TB" | "TD" => Direction::Down,
                "LR" => Direction::Right,
                _ => return Err(unknown(line, text)),
            };
        } else if let Some(rest) = text.strip_prefix("class ") {
            let (class, opens) =
                parse_class(&mut diagram, rest.trim()).ok_or_else(|| unknown(line, text))?;
            if opens {
                open = Some(class);
            }
        } else if let Some(rest) = text.strip_prefix("note for ") {
            let (name, after) = identifier(rest.trim()).ok_or_else(|| unknown(line, text))?;
            let (note, tail) = quoted(after.trim()).ok_or_else(|| unknown(line, text))?;
            if !tail.trim().is_empty() {
                return Err(unknown(line, text));
            }
            let class = class_index(&mut diagram, name, None);
            diagram.notes.push(Note {
                class,
                text: note.to_string(),
            });
        } else {
            parse_relation(&mut diagram, text).ok_or_else(|| unknown(line, text))?;
        }
    }
    if open.is_some() {
        return Err("a class's `{` is not closed with `}`".to_string());
    }
    Ok(diagram)
}

/// A `class` line after the word: `Name`, `Name~T~`, `Name["label"]`, each
/// perhaps followed by `{`. Gives the class and whether a body opens.
fn parse_class(diagram: &mut Diagram, rest: &str) -> Option<(usize, bool)> {
    let (rest, opens) = match rest.strip_suffix('{') {
        Some(head) => (head.trim_end(), true),
        None => (rest, false),
    };
    let (name, mut after) = identifier(rest)?;
    let mut label = name.to_string();
    if let Some(generic) = after.strip_prefix('~') {
        let end = generic.find('~')?;
        label = format!("{name}<{}>", &generic[..end]);
        after = &generic[end + 1..];
    }
    if let Some(bracketed) = after.strip_prefix('[') {
        let (text, tail) = quoted(bracketed)?;
        if tail != "]" {
            return None;
        }
        label = generics(text);
        after = "";
    }
    if !after.trim().is_empty() {
        return None;
    }
    let index = class_index(diagram, name, Some(label));
    Some((index, opens))
}

/// The class named `id`, adding one when there is none. `label`, when
/// given, is the name it is drawn with.
fn class_index(diagram: &mut Diagram, id: &str, label: Option<String>) -> usize {
    let index = match diagram.classes.iter().position(|class| class.id == id) {
        Some(index) => index,
        None => {
            diagram.classes.push(Class {
                id: id.to_string(),
                label: id.to_string(),
                annotation: None,
                fields: Vec::new(),
                methods: Vec::new(),
            });
            diagram.classes.len() - 1
        }
    };
    if let Some(label) = label {
        diagram.classes[index].label = label;
    }
    index
}

/// A member's line, with `$` read as static.
fn parse_member(text: &str) -> Member {
    let (text, is_static) = if let Some(at) = text.find(")$") {
        (format!("{}{}", &text[..=at], &text[at + 2..]), true)
    } else if let Some(stripped) = text.strip_suffix('$') {
        (stripped.to_string(), true)
    } else {
        (text.to_string(), false)
    };
    Member {
        text: generics(&text),
        is_static,
    }
}

/// A relation's line: `A ["n"] REL ["m"] B [: label]`.
fn parse_relation(diagram: &mut Diagram, text: &str) -> Option<()> {
    let (from, rest) = identifier(text)?;
    let mut rest = rest.trim_start();
    let mut first_count = None;
    if let Some((count, after)) = quoted(rest) {
        first_count = Some(count.to_string());
        rest = after.trim_start();
    }
    let (syntax, kind) = Kind::ALL
        .iter()
        .find(|(syntax, _)| rest.starts_with(syntax))
        .copied()?;
    rest = rest[syntax.len()..].trim_start();
    let mut second_count = None;
    if let Some((count, after)) = quoted(rest) {
        second_count = Some(count.to_string());
        rest = after.trim_start();
    }
    let (to, rest) = identifier(rest)?;
    let label = match rest.trim() {
        "" => None,
        tail => Some(tail.strip_prefix(':')?.trim().to_string()),
    };
    let from = class_index(diagram, from, None);
    let to = class_index(diagram, to, None);
    diagram.relations.push(Relation {
        from,
        to,
        kind,
        counts: (first_count, second_count),
        label,
    });
    Some(())
}

/// A class's annotation as drawn: `«trait»`.
fn annotation(class: &Class) -> Option<String> {
    class.annotation.as_ref().map(|a| format!("«{a}»"))
}

/// A class's member text as drawn.
fn member_lines(members: &[Member]) -> Vec<String> {
    members.iter().map(|m| m.text.clone()).collect()
}

/// The heights of a class's three compartments.
fn compartments(class: &Class) -> (f64, f64, f64) {
    let header = 2.0 * PAD_Y
        + 17.0
        + if class.annotation.is_some() {
            14.0
        } else {
            0.0
        };
    let part = |members: &[Member]| {
        if members.is_empty() {
            0.0
        } else {
            members.len() as f64 * MEMBER_LINE + 2.0 * PAD_Y
        }
    };
    (header, part(&class.fields), part(&class.methods))
}

/// A class's size.
fn class_size(class: &Class) -> (f64, f64) {
    let mut widths = vec![widest(std::slice::from_ref(&class.label), NAME_SIZE)];
    if let Some(annotation) = annotation(class) {
        widths.push(widest(&[annotation], ANNOTATION_SIZE));
    }
    widths.push(widest(&member_lines(&class.fields), MEMBER_SIZE));
    widths.push(widest(&member_lines(&class.methods), MEMBER_SIZE));
    let width = widths.into_iter().fold(0.0, f64::max) + 2.0 * PAD_X;
    let (header, fields, methods) = compartments(class);
    (width.max(MIN_WIDTH), header + fields + methods)
}

/// A note's lines and size.
fn note_lines(note: &Note) -> (Vec<String>, (f64, f64)) {
    let lines = wrap(&generics(&note.text), NOTE_WRAP);
    let size = (
        widest(&lines, MEMBER_SIZE) + 20.0,
        lines.len() as f64 * MEMBER_LINE + 12.0,
    );
    (lines, size)
}

/// A relation's label lines and the size of the box behind them.
fn label_lines(label: &str) -> (Vec<String>, (f64, f64)) {
    let lines = wrap(&generics(label), LABEL_WRAP);
    let size = (
        widest(&lines, LABEL_SIZE) + 10.0,
        lines.len() as f64 * LABEL_LINE + 4.0,
    );
    (lines, size)
}

/// The SVG of the diagram.
fn draw(diagram: &Diagram, id: &str, title: &str) -> String {
    let classes = diagram.classes.len();
    let mut nodes: Vec<layout::Node> = diagram
        .classes
        .iter()
        .map(|class| {
            let (width, height) = class_size(class);
            layout::Node {
                width,
                height,
                cluster: None,
            }
        })
        .collect();
    let mut edges: Vec<layout::Edge> = diagram
        .relations
        .iter()
        .map(|relation| layout::Edge {
            from: End::Node(relation.from),
            to: End::Node(relation.to),
            label: relation.label.as_deref().map(|l| label_lines(l).1),
        })
        .collect();
    for (index, note) in diagram.notes.iter().enumerate() {
        let (_, (width, height)) = note_lines(note);
        nodes.push(layout::Node {
            width,
            height,
            cluster: None,
        });
        edges.push(layout::Edge {
            from: End::Node(note.class),
            to: End::Node(classes + index),
            label: None,
        });
    }
    let graph = layout::Graph {
        direction: diagram.direction,
        nodes,
        edges,
        clusters: Vec::new(),
    };
    let placed = layout::layout(&graph);

    let mut defs = String::new();
    let mut used: Vec<Marker> = Vec::new();
    for relation in &diagram.relations {
        let (a, b) = relation.kind.markers();
        for marker in [a, b].into_iter().flatten() {
            if !used.contains(&marker) {
                used.push(marker);
                defs.push_str(&svg::marker(id, marker, ""));
            }
        }
    }

    let mut lines_out = String::new();
    let mut labels = String::new();
    for (relation, route) in diagram.relations.iter().zip(&placed.edges) {
        let class = if relation.kind.dashed() {
            "dg-relation dg-relation--dashed"
        } else {
            "dg-relation"
        };
        let (start, end) = relation.kind.markers();
        let mut attributes = String::new();
        if let Some(marker) = start {
            let _ = write!(
                attributes,
                " marker-start=\"{}\"",
                svg::marker_url(id, marker, "")
            );
        }
        if let Some(marker) = end {
            let _ = write!(
                attributes,
                " marker-end=\"{}\"",
                svg::marker_url(id, marker, "")
            );
        }
        let _ = writeln!(
            lines_out,
            "<path class=\"{class}\" d=\"{}\"{attributes}/>",
            svg::curve(&route.points, diagram.direction),
        );
        if let (Some(text), Some(at)) = (&relation.label, route.label) {
            let (lines, (w, h)) = label_lines(text);
            let rows: Vec<Line> = lines
                .iter()
                .map(|l| Line {
                    text: l,
                    class: "",
                    height: LABEL_LINE,
                })
                .collect();
            let _ = writeln!(
                labels,
                "<g class=\"dg-label\"><rect class=\"dg-label__bg\" x=\"{}\" y=\"{}\" width=\"{}\" \
                 height=\"{}\" rx=\"3\"/>{}</g>",
                num(at.x - w / 2.0),
                num(at.y - h / 2.0),
                num(w),
                num(h),
                svg::text(
                    "dg-label__text",
                    at.x,
                    at.y - h / 2.0 + 2.0,
                    Anchor::Middle,
                    &rows,
                    ""
                )
                .trim_end(),
            );
        }
        let ends = [
            (
                &relation.counts.0,
                route.points.first(),
                route.points.get(1),
            ),
            (
                &relation.counts.1,
                route.points.last(),
                route
                    .points
                    .len()
                    .checked_sub(2)
                    .and_then(|at| route.points.get(at)),
            ),
        ];
        for (count, end, next) in ends {
            if let (Some(count), Some(&end), Some(&next)) = (count, end, next) {
                let (at, anchor) = count_position(end, next, diagram.direction);
                let _ = writeln!(
                    labels,
                    "<text class=\"dg-count\" x=\"{}\" y=\"{}\"{}>{}</text>",
                    num(at.x),
                    num(at.y),
                    if anchor == Anchor::End {
                        " text-anchor=\"end\""
                    } else {
                        ""
                    },
                    escape(count),
                );
            }
        }
    }
    for (index, _) in diagram.notes.iter().enumerate() {
        let route = &placed.edges[diagram.relations.len() + index];
        let _ = writeln!(
            lines_out,
            "<path class=\"dg-note-link\" d=\"{}\"/>",
            svg::polyline(&route.points),
        );
    }

    let mut boxes = String::new();
    for (class, rect) in diagram.classes.iter().zip(&placed.nodes) {
        boxes.push_str(&draw_class(class, *rect));
    }
    for (index, note) in diagram.notes.iter().enumerate() {
        let rect = placed.nodes[classes + index];
        let (lines, _) = note_lines(note);
        let rows: Vec<Line> = lines
            .iter()
            .map(|l| Line {
                text: l,
                class: "",
                height: MEMBER_LINE,
            })
            .collect();
        let fold = 9.0;
        let _ = writeln!(
            boxes,
            "<g class=\"dg-note\"><path class=\"dg-note__box\" d=\"M{x} {y}H{xf}L{xr} {yf}V{yb}H{x}Z\"/>{}</g>",
            svg::text(
                "dg-note__text",
                rect.x + 10.0,
                rect.y + 6.0,
                Anchor::Start,
                &rows,
                ""
            )
            .trim_end(),
            x = num(rect.x),
            y = num(rect.y),
            xf = num(rect.right() - fold),
            xr = num(rect.right()),
            yf = num(rect.y + fold),
            yb = num(rect.bottom()),
        );
    }

    let body = format!(
        "<g class=\"dg-relations\">\n{lines_out}</g>\n<g class=\"dg-classes\" \
         font-size=\"{MEMBER_SIZE}\">\n{boxes}</g>\n<g class=\"dg-labels\" \
         font-size=\"{LABEL_SIZE}\">\n{labels}</g>\n"
    );
    svg::root(
        "class",
        id,
        title,
        &describe(diagram),
        (placed.width, placed.height),
        &defs,
        &body,
    )
}

/// Where an end's count goes, and how it lines up there: a little way
/// along the edge from `end` toward `next`, on the side the edge does not
/// bend toward, so the line does not cross it.
fn count_position(end: Point, next: Point, direction: Direction) -> (Point, Anchor) {
    match direction {
        Direction::Down => {
            let along = if next.y >= end.y { 1.0 } else { -1.0 };
            let (dx, anchor) = if next.x > end.x + 1.0 {
                (-7.0, Anchor::End)
            } else {
                (7.0, Anchor::Start)
            };
            let point = Point {
                x: end.x + dx,
                y: end.y + along * 14.0 + 4.0,
            };
            (point, anchor)
        }
        Direction::Right => {
            let along = if next.x >= end.x { 1.0 } else { -1.0 };
            let anchor = if along > 0.0 {
                Anchor::Start
            } else {
                Anchor::End
            };
            let dy = if next.y < end.y - 1.0 { 14.0 } else { -6.0 };
            let point = Point {
                x: end.x + along * 10.0,
                y: end.y + dy,
            };
            (point, anchor)
        }
    }
}

/// One class's SVG.
fn draw_class(class: &Class, rect: Rect) -> String {
    let kind = class.annotation.as_deref().map_or(String::new(), |a| {
        format!(" dg-class--{}", a.replace(' ', "-"))
    });
    let (header, fields, _) = compartments(class);
    let mut out = format!(
        "<g class=\"dg-class{kind}\"><rect class=\"dg-class__box\" x=\"{}\" y=\"{}\" width=\"{}\" \
         height=\"{}\" rx=\"3\"/>",
        num(rect.x),
        num(rect.y),
        num(rect.w),
        num(rect.h),
    );
    let center = rect.x + rect.w / 2.0;
    let mut heading: Vec<(String, &str, f64)> = Vec::new();
    if let Some(annotation) = annotation(class) {
        heading.push((annotation, "dg-class__annotation", 14.0));
    }
    heading.push((class.label.clone(), "dg-class__name", 17.0));
    let rows: Vec<Line> = heading
        .iter()
        .map(|(text, class, height)| Line {
            text,
            class,
            height: *height,
        })
        .collect();
    out.push_str(
        svg::text(
            "dg-class__heading",
            center,
            rect.y + PAD_Y,
            Anchor::Middle,
            &rows,
            "",
        )
        .trim_end(),
    );
    let mut y = rect.y + header;
    for (members, part) in [(&class.fields, "fields"), (&class.methods, "methods")] {
        if members.is_empty() {
            continue;
        }
        let _ = write!(
            out,
            "<path class=\"dg-class__rule\" d=\"M{} {}H{}\"/>",
            num(rect.x),
            num(y),
            num(rect.right()),
        );
        let rows: Vec<Line> = members
            .iter()
            .map(|m| Line {
                text: &m.text,
                class: if m.is_static { "dg-class__static" } else { "" },
                height: MEMBER_LINE,
            })
            .collect();
        out.push_str(
            svg::text(
                &format!("dg-class__members dg-class__{part}"),
                rect.x + PAD_X,
                y + PAD_Y,
                Anchor::Start,
                &rows,
                "",
            )
            .trim_end(),
        );
        y += if part == "fields" { fields } else { 0.0 };
    }
    out.push_str("</g>\n");
    out
}

/// What the diagram shows, in words.
fn describe(diagram: &Diagram) -> String {
    let mut text = String::from("A class diagram. Classes: ");
    let classes: Vec<String> = diagram
        .classes
        .iter()
        .map(|class| {
            let mut words = class.label.clone();
            if let Some(annotation) = &class.annotation {
                let _ = write!(words, " ({annotation})");
            }
            let list = |members: &[Member]| {
                members
                    .iter()
                    .map(|m| m.text.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            if !class.fields.is_empty() {
                let _ = write!(words, "; fields {}", list(&class.fields));
            }
            if !class.methods.is_empty() {
                let _ = write!(words, "; methods {}", list(&class.methods));
            }
            words
        })
        .collect();
    text.push_str(&classes.join(". "));
    text.push('.');
    let name = |index: usize, count: &Option<String>| {
        let label = diagram.classes[index].label.clone();
        match count {
            Some(count) => format!("{label} ({count})"),
            None => label,
        }
    };
    let relations: Vec<String> = diagram
        .relations
        .iter()
        .map(|relation| {
            let mut words = relation.kind.words(
                &name(relation.from, &relation.counts.0),
                &name(relation.to, &relation.counts.1),
            );
            if let Some(label) = &relation.label {
                let _ = write!(words, ": {}", generics(label));
            }
            words
        })
        .collect();
    if !relations.is_empty() {
        let _ = write!(text, " Relations: {}.", relations.join("; "));
    }
    for note in &diagram.notes {
        let _ = write!(
            text,
            " A note on {}: {}",
            diagram.classes[note.class].label,
            generics(&note.text)
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<(usize, &str)> {
        text.lines()
            .enumerate()
            .map(|(at, line)| (at + 2, line.trim()))
            .filter(|(_, line)| !line.is_empty())
            .collect()
    }

    #[test]
    fn classes_take_their_labels_annotations_and_members() {
        let diagram = parse(&lines(
            "direction LR\nclass GenArena~T~ {\n-slots Vec~Slot~T~~\n+new(scale)$ UiView\n+ALL [StateKind; 5]\n\
             Loading(LevelId)\nBoot\n}\nclass Component[\"ecs::Component\"] {\n<<unsafe trait>>\n}\n\
             class Bare\nclass Labeled[\"a~b~\"]",
        ))
        .unwrap();
        assert_eq!(diagram.direction, Direction::Right);
        let member = |text: &str, is_static| Member {
            text: text.to_string(),
            is_static,
        };
        assert_eq!(
            diagram.classes,
            [
                Class {
                    id: "GenArena".to_string(),
                    label: "GenArena<T>".to_string(),
                    annotation: None,
                    fields: vec![
                        member("-slots Vec<Slot<T>>", false),
                        member("+ALL [StateKind; 5]", false),
                        member("Boot", false),
                    ],
                    methods: vec![
                        member("+new(scale) UiView", true),
                        member("Loading(LevelId)", false)
                    ],
                },
                Class {
                    id: "Component".to_string(),
                    label: "ecs::Component".to_string(),
                    annotation: Some("unsafe trait".to_string()),
                    fields: Vec::new(),
                    methods: Vec::new(),
                },
                Class {
                    id: "Bare".to_string(),
                    label: "Bare".to_string(),
                    annotation: None,
                    fields: Vec::new(),
                    methods: Vec::new(),
                },
                Class {
                    id: "Labeled".to_string(),
                    label: "a<b>".to_string(),
                    annotation: None,
                    fields: Vec::new(),
                    methods: Vec::new(),
                },
            ]
        );
    }

    #[test]
    fn every_kind_of_relation_reads_with_its_counts_and_label() {
        let diagram = parse(&lines(
            "A *-- B\nA o-- B : held\nA --> B\nA ..> B : uses, twice\nA <|.. B\nA <|-- B\nA ..|> B\n\
             World \"1\" *-- \"0..*\" Storage : one per type\nnote for A \"A note.\"",
        ))
        .unwrap();
        let relation = |kind, counts: (Option<&str>, Option<&str>), label: Option<&str>| Relation {
            from: 0,
            to: 1,
            kind,
            counts: (counts.0.map(String::from), counts.1.map(String::from)),
            label: label.map(String::from),
        };
        assert_eq!(
            diagram.relations,
            [
                relation(Kind::Composition, (None, None), None),
                relation(Kind::Aggregation, (None, None), Some("held")),
                relation(Kind::Association, (None, None), None),
                relation(Kind::Dependency, (None, None), Some("uses, twice")),
                relation(Kind::Realization, (None, None), None),
                relation(Kind::Inheritance, (None, None), None),
                relation(Kind::Implements, (None, None), None),
                Relation {
                    from: 2,
                    to: 3,
                    ..relation(
                        Kind::Composition,
                        (Some("1"), Some("0..*")),
                        Some("one per type")
                    )
                },
            ]
        );
        assert_eq!(
            diagram.notes,
            [Note {
                class: 0,
                text: "A note.".to_string()
            }]
        );
    }

    #[test]
    fn each_kind_puts_its_markers_at_the_right_end() {
        assert_eq!(Kind::Composition.markers(), (Some(Marker::Diamond), None));
        assert_eq!(
            Kind::Aggregation.markers(),
            (Some(Marker::HollowDiamond), None)
        );
        assert_eq!(Kind::Association.markers(), (None, Some(Marker::Arrow)));
        assert_eq!(Kind::Dependency.markers(), (None, Some(Marker::Open)));
        assert_eq!(Kind::Realization.markers(), (Some(Marker::Triangle), None));
        assert_eq!(Kind::Inheritance.markers(), (Some(Marker::Triangle), None));
        assert_eq!(Kind::Implements.markers(), (None, Some(Marker::Triangle)));
        let dashed: Vec<bool> = Kind::ALL.iter().map(|(_, k)| k.dashed()).collect();
        assert_eq!(dashed, [false, true, true, false, false, false, true]);
        let svg = draw(
            &parse(&lines("A *-- B\nC <|.. D\nE ..> F")).unwrap(),
            "c",
            "T",
        );
        assert!(svg.contains("marker-start=\"url(#c-diamond)\""), "{svg}");
        assert!(
            svg.contains("class=\"dg-relation dg-relation--dashed\""),
            "{svg}"
        );
        assert!(svg.contains("marker-end=\"url(#c-open)\""), "{svg}");
        assert!(svg.contains("<marker id=\"c-triangle\""), "{svg}");
    }

    #[test]
    fn counts_sit_beside_their_ends_away_from_the_bend() {
        let at = |x, y| Point { x, y };
        assert_eq!(
            count_position(at(100.0, 100.0), at(150.0, 50.0), Direction::Down),
            (at(93.0, 90.0), Anchor::End)
        );
        assert_eq!(
            count_position(at(100.0, 100.0), at(100.0, 150.0), Direction::Down),
            (at(107.0, 118.0), Anchor::Start)
        );
        assert_eq!(
            count_position(at(100.0, 100.0), at(150.0, 80.0), Direction::Right),
            (at(110.0, 114.0), Anchor::Start)
        );
        assert_eq!(
            count_position(at(100.0, 100.0), at(50.0, 100.0), Direction::Right),
            (at(90.0, 94.0), Anchor::End)
        );
        let svg = draw(&parse(&lines("A \"1\" *-- \"0..*\" B")).unwrap(), "c", "T");
        assert!(svg.contains(">1</text>"), "{svg}");
        assert!(svg.contains(">0..*</text>"), "{svg}");
    }

    #[test]
    fn unknown_lines_fail_with_their_numbers() {
        let fail = |text: &str| parse(&lines(text)).unwrap_err();
        assert_eq!(fail("A --|> B"), "line 2: cannot read `A --|> B`");
        assert_eq!(fail("direction BT"), "line 2: cannot read `direction BT`");
        assert_eq!(fail("class A {"), "a class's `{` is not closed with `}`");
        assert_eq!(
            fail("class A[\"x\" {"),
            "line 2: cannot read `class A[\"x\" {`"
        );
        assert_eq!(
            fail("note for A text"),
            "line 2: cannot read `note for A text`"
        );
        assert_eq!(fail("A *-- B extra"), "line 2: cannot read `A *-- B extra`");
    }

    #[test]
    fn statics_are_underlined_and_text_is_escaped() {
        let diagram = parse(&lines("class A {\n+new()$ A\n+x Option~T~ & more<\n}")).unwrap();
        let svg = draw(&diagram, "c", "T");
        assert!(
            svg.contains("class=\"dg-class__static\">+new() A</tspan>"),
            "{svg}"
        );
        assert!(
            svg.contains(">+x Option&lt;T&gt; &amp; more&lt;</tspan>"),
            "{svg}"
        );
    }
}
