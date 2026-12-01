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

//! Mermaid flowcharts, which draw the C4 views: boxes, files and people,
//! subgraphs framed around their members, arrows with labels, and the
//! colors a `classDef` gives a box.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::layout::{self, Direction, End, Point, Rect};
use super::svg::{self, Anchor, Line, Marker};
use super::text::{breaks, escape, generics, identifier, num, quoted, unknown, widest, wrap};

/// The size of a box's title, its first line.
const TITLE_SIZE: f64 = 13.0;
/// The height of a line of a title.
const TITLE_LINE: f64 = 17.0;
/// The size of a box's other lines.
const BODY_SIZE: f64 = 12.0;
/// The height of a line of them.
const BODY_LINE: f64 = 15.5;
/// How many characters a line of a box holds before it wraps.
const BOX_WRAP: usize = 32;
/// The space between a box's text and its sides.
const PAD_X: f64 = 14.0;
/// The space between a box's text and its top and bottom.
const PAD_Y: f64 = 10.0;
/// The narrowest a box is drawn.
const MIN_WIDTH: f64 = 100.0;
/// The height of the ellipse that caps a cylinder of files.
const CAP: f64 = 7.0;
/// The size of an edge's label.
const LABEL_SIZE: f64 = 11.0;
/// The height of a line of a label.
const LABEL_LINE: f64 = 14.0;
/// How many characters a line of a label holds before it wraps.
const LABEL_WRAP: usize = 28;
/// The size of a subgraph's title.
const FRAME_TITLE_SIZE: f64 = 13.0;
/// The space between a collapsed subgraph's frame and its layout.
const COLLAPSED_PAD: f64 = 14.0;

/// A box's shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// `id["label"]`: a box.
    Box,
    /// `id[("label")]`: a cylinder, files on disk.
    Files,
    /// `id(["label"])`: a stadium, rounded at both ends: a person.
    Person,
}

/// A box of the flowchart.
#[derive(Clone, Debug, PartialEq)]
struct Node {
    id: String,
    label: String,
    shape: Shape,
    subgraph: Option<usize>,
    /// The `classDef` it is drawn with, and the line that gave it.
    style: Option<(String, usize)>,
}

/// A subgraph: a titled frame around its members.
#[derive(Clone, Debug, PartialEq)]
struct Subgraph {
    id: String,
    title: String,
    direction: Option<Direction>,
}

/// An end of an arrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Node(usize),
    Subgraph(usize),
}

/// An arrow.
#[derive(Clone, Debug, PartialEq)]
struct Arrow {
    from: Target,
    to: Target,
    label: Option<String>,
    /// `-.->`: planned, drawn dotted.
    dotted: bool,
}

/// The colors a `classDef` gives a box, as SVG attributes.
#[derive(Clone, Debug, Default, PartialEq)]
struct Style {
    fill: Option<String>,
    stroke: Option<String>,
    color: Option<String>,
    dash: Option<String>,
}

/// A parsed flowchart.
#[derive(Clone, Debug, PartialEq)]
struct Flowchart {
    direction: Direction,
    nodes: Vec<Node>,
    subgraphs: Vec<Subgraph>,
    arrows: Vec<Arrow>,
    styles: BTreeMap<String, Style>,
}

/// Draws the flowchart whose first line, `header` (`flowchart TB` or
/// `flowchart LR`), is line `header_line`, and whose other lines are `body`.
pub(super) fn render(
    header: (usize, &str),
    body: &[(usize, &str)],
    id: &str,
    title: &str,
) -> Result<String, String> {
    let direction = match header.1.split_whitespace().nth(1) {
        Some("TB" | "TD") => Direction::Down,
        Some("LR") => Direction::Right,
        _ => return Err(unknown(header.0, header.1)),
    };
    if header.1.split_whitespace().count() != 2 {
        return Err(unknown(header.0, header.1));
    }
    let chart = parse(direction, body)?;
    Ok(draw(&chart, id, title))
}

/// Reads the flowchart's lines.
fn parse(direction: Direction, body: &[(usize, &str)]) -> Result<Flowchart, String> {
    let mut chart = Flowchart {
        direction,
        nodes: Vec::new(),
        subgraphs: Vec::new(),
        arrows: Vec::new(),
        styles: BTreeMap::new(),
    };
    let mut open: Option<usize> = None;
    for &(line, text) in body {
        if let Some(rest) = text.strip_prefix("subgraph ") {
            if open.is_some() {
                return Err(format!(
                    "line {line}: a subgraph inside a subgraph is not supported: `{text}`"
                ));
            }
            let (name, after) = identifier(rest.trim()).ok_or_else(|| unknown(line, text))?;
            let title = match after.trim() {
                "" => name.to_string(),
                bracketed => bracketed
                    .strip_prefix('[')
                    .and_then(|inner| inner.strip_suffix(']'))
                    .and_then(quoted)
                    .filter(|(_, tail)| tail.is_empty())
                    .map(|(title, _)| title.to_string())
                    .ok_or_else(|| unknown(line, text))?,
            };
            if find_node(&chart, name).is_some() || find_subgraph(&chart, name).is_some() {
                return Err(format!("line {line}: `{name}` is named twice: `{text}`"));
            }
            chart.subgraphs.push(Subgraph {
                id: name.to_string(),
                title,
                direction: None,
            });
            open = Some(chart.subgraphs.len() - 1);
        } else if text == "end" {
            if open.take().is_none() {
                return Err(format!("line {line}: `end` closes no subgraph"));
            }
        } else if let Some(rest) = text.strip_prefix("direction ") {
            let (Some(sub), Some(dir)) = (open, parse_direction(rest.trim())) else {
                return Err(unknown(line, text));
            };
            chart.subgraphs[sub].direction = Some(dir);
        } else if let Some(rest) = text.strip_prefix("classDef ") {
            let (name, props) = rest
                .trim()
                .split_once(' ')
                .ok_or_else(|| unknown(line, text))?;
            let style = parse_style(props).ok_or_else(|| unknown(line, text))?;
            chart.styles.insert(name.to_string(), style);
        } else if let Some(rest) = text.strip_prefix("class ") {
            let (ids, name) = rest
                .trim()
                .split_once(' ')
                .ok_or_else(|| unknown(line, text))?;
            if name.trim().contains(' ') {
                return Err(unknown(line, text));
            }
            for node_id in ids.split(',') {
                let index = find_node(&chart, node_id.trim()).ok_or_else(|| {
                    format!("line {line}: `{}` is not a box: `{text}`", node_id.trim())
                })?;
                chart.nodes[index].style = Some((name.trim().to_string(), line));
            }
        } else if let Some((from, rest)) = identifier(text)
            && (rest.trim_start().starts_with("-->") || rest.trim_start().starts_with("-.->"))
        {
            if open.is_some() {
                return Err(format!(
                    "line {line}: an arrow inside a subgraph is not supported: `{text}`"
                ));
            }
            parse_arrow(&mut chart, from, rest.trim_start())
                .ok_or_else(|| unknown(line, text))??;
        } else {
            parse_node(&mut chart, text, open).ok_or_else(|| unknown(line, text))?;
        }
    }
    if open.is_some() {
        return Err("a subgraph is not closed with `end`".to_string());
    }
    for node in &chart.nodes {
        if let Some((name, line)) = &node.style
            && !chart.styles.contains_key(name)
        {
            return Err(format!(
                "line {line}: no `classDef {name}` for `{}`",
                node.id
            ));
        }
    }
    Ok(chart)
}

/// `TB` or `LR` as a direction.
fn parse_direction(text: &str) -> Option<Direction> {
    match text {
        "TB" | "TD" => Some(Direction::Down),
        "LR" => Some(Direction::Right),
        _ => None,
    }
}

/// A `classDef`'s properties, such as `fill:#438dd5,stroke:#2e6295`.
fn parse_style(props: &str) -> Option<Style> {
    let mut style = Style::default();
    for prop in props.split(',') {
        let (key, value) = prop.split_once(':')?;
        let value = Some(value.trim().to_string());
        match key.trim() {
            "fill" => style.fill = value,
            "stroke" => style.stroke = value,
            "color" => style.color = value,
            "stroke-dasharray" => style.dash = value,
            _ => return None,
        }
    }
    Some(style)
}

/// The box named `id`.
fn find_node(chart: &Flowchart, id: &str) -> Option<usize> {
    chart.nodes.iter().position(|node| node.id == id)
}

/// The subgraph named `id`.
fn find_subgraph(chart: &Flowchart, id: &str) -> Option<usize> {
    chart.subgraphs.iter().position(|sub| sub.id == id)
}

/// The box or subgraph named `id`, adding a box of that name when there is
/// neither.
fn target(chart: &mut Flowchart, id: &str) -> Target {
    if let Some(sub) = find_subgraph(chart, id) {
        return Target::Subgraph(sub);
    }
    match find_node(chart, id) {
        Some(index) => Target::Node(index),
        None => {
            chart.nodes.push(Node {
                id: id.to_string(),
                label: id.to_string(),
                shape: Shape::Box,
                subgraph: None,
                style: None,
            });
            Target::Node(chart.nodes.len() - 1)
        }
    }
}

/// An arrow from `from`, whose `rest` starts at its arrow: `--> b`,
/// `-->|"label"| b`, `-.-> b`. `None` when it is not one.
fn parse_arrow(chart: &mut Flowchart, from: &str, rest: &str) -> Option<Result<(), String>> {
    let (dotted, rest) = match rest.strip_prefix("-->") {
        Some(rest) => (false, rest),
        None => (true, rest.strip_prefix("-.->")?),
    };
    let (label, rest) = match rest.strip_prefix('|') {
        Some(inner) => {
            let end = inner.find('|')?;
            let raw = inner[..end].trim();
            let label = match quoted(raw) {
                Some((text, "")) => text,
                Some(_) => return None,
                None => raw,
            };
            (Some(label.to_string()), &inner[end + 1..])
        }
        None => (None, rest),
    };
    let (to, tail) = identifier(rest.trim())?;
    if !tail.trim().is_empty() {
        return None;
    }
    let from = target(chart, from);
    let to = target(chart, to);
    chart.arrows.push(Arrow {
        from,
        to,
        label,
        dotted,
    });
    Some(Ok(()))
}

/// A box's line: `id`, `id["label"]`, `id[("label")]` or `id(["label"])`.
fn parse_node(chart: &mut Flowchart, text: &str, open: Option<usize>) -> Option<()> {
    let (id, rest) = identifier(text)?;
    let (shape, label) = if rest.is_empty() {
        (Shape::Box, None)
    } else {
        let (shape, inner) = if let Some(inner) = rest.strip_prefix("[(") {
            (Shape::Files, inner.strip_suffix(")]")?)
        } else if let Some(inner) = rest.strip_prefix("([") {
            (Shape::Person, inner.strip_suffix("])")?)
        } else {
            (Shape::Box, rest.strip_prefix('[')?.strip_suffix(']')?)
        };
        let (label, tail) = quoted(inner)?;
        if !tail.is_empty() {
            return None;
        }
        (shape, Some(label.to_string()))
    };
    if find_subgraph(chart, id).is_some() {
        return None;
    }
    let index = match find_node(chart, id) {
        Some(index) => index,
        None => {
            chart.nodes.push(Node {
                id: id.to_string(),
                label: id.to_string(),
                shape: Shape::Box,
                subgraph: None,
                style: None,
            });
            chart.nodes.len() - 1
        }
    };
    let node = &mut chart.nodes[index];
    if let Some(label) = label {
        node.label = label;
        node.shape = shape;
    }
    if open.is_some() {
        node.subgraph = open;
    }
    Some(())
}

/// A box's lines: its title, then the rest, each wrapped.
fn node_lines(label: &str) -> (Vec<String>, Vec<String>) {
    let pieces = breaks(&generics(label));
    let mut title = Vec::new();
    let mut body = Vec::new();
    for (at, piece) in pieces.iter().enumerate() {
        let lines = wrap(piece, BOX_WRAP);
        if at == 0 {
            title = lines;
        } else {
            body.extend(lines);
        }
    }
    (title, body)
}

/// The size of a box: its text and its shape.
fn node_size(node: &Node) -> (f64, f64) {
    let (title, body) = node_lines(&node.label);
    let text_height = text_height(&title, &body);
    let mut width = widest(&title, TITLE_SIZE).max(widest(&body, BODY_SIZE)) + 2.0 * PAD_X;
    let mut height = text_height + 2.0 * PAD_Y;
    match node.shape {
        Shape::Box => {}
        Shape::Files => height += 2.0 * CAP,
        Shape::Person => width += height * 0.5,
    }
    (width.max(MIN_WIDTH), height)
}

/// The height the lines of a box take.
fn text_height(title: &[String], body: &[String]) -> f64 {
    let gap = if body.is_empty() { 0.0 } else { 4.0 };
    title.len() as f64 * TITLE_LINE + body.len() as f64 * BODY_LINE + gap
}

/// An arrow's label, wrapped, and the size of the box behind it.
fn label_lines(label: &str) -> (Vec<String>, (f64, f64)) {
    let lines: Vec<String> = breaks(label)
        .iter()
        .flat_map(|piece| wrap(piece, LABEL_WRAP))
        .collect();
    let size = (
        widest(&lines, LABEL_SIZE) + 10.0,
        lines.len() as f64 * LABEL_LINE + 6.0,
    );
    (lines, size)
}

/// A collapsed subgraph laid out alone: its members' rectangles and its
/// arrows' paths and labels, each by its index in the chart, and its size.
#[derive(Clone, Debug, PartialEq)]
struct Inside {
    members: Vec<(usize, Rect)>,
    routes: Vec<(usize, Vec<Point>, Option<Point>)>,
    width: f64,
    height: f64,
}

/// Where everything goes: each box's rectangle, each subgraph's frame, and
/// each arrow's path and label.
struct Placed {
    nodes: Vec<Rect>,
    frames: Vec<Rect>,
    routes: Vec<(Vec<Point>, Option<Point>)>,
    width: f64,
    height: f64,
}

/// Lays out the flowchart. A subgraph whose own direction differs from the
/// chart's is laid out alone first, then placed as one box; the others are
/// clusters of the chart's layout.
fn place(chart: &Flowchart) -> Placed {
    let collapsed: Vec<bool> = chart
        .subgraphs
        .iter()
        .map(|sub| sub.direction.is_some_and(|dir| dir != chart.direction))
        .collect();
    let mut inner: Vec<Option<Inside>> = vec![None; chart.subgraphs.len()];
    for (sub, &is_collapsed) in collapsed.iter().enumerate() {
        if !is_collapsed {
            continue;
        }
        let members: Vec<usize> = (0..chart.nodes.len())
            .filter(|&i| chart.nodes[i].subgraph == Some(sub))
            .collect();
        let local = |i: usize| members.iter().position(|&m| m == i);
        let arrows: Vec<usize> = (0..chart.arrows.len())
            .filter(|&a| match (chart.arrows[a].from, chart.arrows[a].to) {
                (Target::Node(x), Target::Node(y)) => local(x).is_some() && local(y).is_some(),
                _ => false,
            })
            .collect();
        let graph = layout::Graph {
            direction: chart.subgraphs[sub].direction.unwrap_or(chart.direction),
            nodes: members
                .iter()
                .map(|&i| {
                    let (width, height) = node_size(&chart.nodes[i]);
                    layout::Node {
                        width,
                        height,
                        cluster: None,
                    }
                })
                .collect(),
            edges: arrows
                .iter()
                .map(|&a| {
                    let arrow = &chart.arrows[a];
                    let index = |t: Target| match t {
                        Target::Node(i) => local(i).unwrap_or(0),
                        Target::Subgraph(_) => 0,
                    };
                    layout::Edge {
                        from: End::Node(index(arrow.from)),
                        to: End::Node(index(arrow.to)),
                        label: arrow.label.as_deref().map(|l| label_lines(l).1),
                    }
                })
                .collect(),
            clusters: Vec::new(),
        };
        let done = layout::layout(&graph);
        let title_height = frame_title_height();
        let rects = members
            .iter()
            .zip(&done.nodes)
            .map(|(&i, r)| {
                (
                    i,
                    Rect {
                        y: r.y + title_height,
                        ..*r
                    },
                )
            })
            .collect();
        let routes = arrows
            .iter()
            .zip(&done.edges)
            .map(|(&a, route)| {
                let shift = |p: Point| Point {
                    x: p.x,
                    y: p.y + title_height,
                };
                (
                    a,
                    route.points.iter().map(|&p| shift(p)).collect(),
                    route.label.map(shift),
                )
            })
            .collect();
        inner[sub] = Some(Inside {
            members: rects,
            routes,
            width: done.width,
            height: done.height + title_height,
        });
    }

    // The chart's own layout: every box not in a collapsed subgraph, and one
    // box for each collapsed subgraph.
    let mut slot_of_node = vec![usize::MAX; chart.nodes.len()];
    let mut slot_of_sub = vec![usize::MAX; chart.subgraphs.len()];
    let mut nodes = Vec::new();
    for (i, node) in chart.nodes.iter().enumerate() {
        if node.subgraph.is_some_and(|s| collapsed[s]) {
            continue;
        }
        let (width, height) = node_size(node);
        slot_of_node[i] = nodes.len();
        nodes.push(layout::Node {
            width,
            height,
            cluster: node.subgraph,
        });
    }
    for (sub, entry) in inner.iter().enumerate() {
        if let Some(inside) = entry {
            slot_of_sub[sub] = nodes.len();
            nodes.push(layout::Node {
                width: inside.width + 2.0 * COLLAPSED_PAD,
                height: inside.height + 2.0 * COLLAPSED_PAD,
                cluster: None,
            });
        }
    }
    let end_of = |t: Target| -> End {
        match t {
            Target::Node(i) => match chart.nodes[i].subgraph {
                Some(s) if collapsed[s] => End::Node(slot_of_sub[s]),
                _ => End::Node(slot_of_node[i]),
            },
            Target::Subgraph(s) if collapsed[s] => End::Node(slot_of_sub[s]),
            Target::Subgraph(s) => End::Cluster(s),
        }
    };
    let outer: Vec<usize> = (0..chart.arrows.len())
        .filter(|&a| {
            !inner
                .iter()
                .flatten()
                .any(|inside| inside.routes.iter().any(|(b, _, _)| *b == a))
        })
        .collect();
    let graph = layout::Graph {
        direction: chart.direction,
        nodes,
        edges: outer
            .iter()
            .map(|&a| {
                let arrow = &chart.arrows[a];
                layout::Edge {
                    from: end_of(arrow.from),
                    to: end_of(arrow.to),
                    label: arrow.label.as_deref().map(|l| label_lines(l).1),
                }
            })
            .collect(),
        clusters: chart
            .subgraphs
            .iter()
            .map(|sub| layout::Cluster {
                title: (
                    widest(std::slice::from_ref(&sub.title), FRAME_TITLE_SIZE),
                    frame_title_height(),
                ),
            })
            .collect(),
    };
    let done = layout::layout(&graph);

    let mut rects = vec![
        Rect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0
        };
        chart.nodes.len()
    ];
    let mut frames = done.clusters.clone();
    let mut routes: Vec<(Vec<Point>, Option<Point>)> = vec![(Vec::new(), None); chart.arrows.len()];
    for (i, &slot) in slot_of_node.iter().enumerate() {
        if slot != usize::MAX {
            rects[i] = done.nodes[slot];
        }
    }
    for (sub, entry) in inner.iter().enumerate() {
        if let Some(Inside {
            members,
            routes: inside,
            ..
        }) = entry
        {
            let frame = done.nodes[slot_of_sub[sub]];
            frames[sub] = frame;
            let (dx, dy) = (frame.x + COLLAPSED_PAD, frame.y + COLLAPSED_PAD);
            for &(i, r) in members {
                rects[i] = Rect {
                    x: r.x + dx,
                    y: r.y + dy,
                    ..r
                };
            }
            for (a, points, label) in inside {
                let shift = |p: &Point| Point {
                    x: p.x + dx,
                    y: p.y + dy,
                };
                routes[*a] = (
                    points.iter().map(shift).collect(),
                    label.as_ref().map(shift),
                );
            }
        }
    }
    for (&a, route) in outer.iter().zip(&done.edges) {
        let mut points = route.points.clone();
        // An arrow to a box inside a collapsed subgraph runs on to the box.
        let arrow = &chart.arrows[a];
        if let Target::Node(i) = arrow.to
            && chart.nodes[i].subgraph.is_some_and(|s| collapsed[s])
            && let Some(&last) = points.last()
        {
            points.push(nearest_side(rects[i], last));
        }
        if let Target::Node(i) = arrow.from
            && chart.nodes[i].subgraph.is_some_and(|s| collapsed[s])
            && let Some(&first) = points.first()
        {
            points.insert(0, nearest_side(rects[i], first));
        }
        routes[a] = (points, route.label);
    }
    Placed {
        nodes: rects,
        frames,
        routes,
        width: done.width,
        height: done.height,
    }
}

/// The height of a subgraph's title band.
fn frame_title_height() -> f64 {
    22.0
}

/// The middle of the side of `rect` that faces `point`.
fn nearest_side(rect: Rect, point: Point) -> Point {
    let center = rect.center();
    let dx = point.x - center.x;
    let dy = point.y - center.y;
    if dx.abs() * rect.h > dy.abs() * rect.w {
        Point {
            x: if dx > 0.0 { rect.right() } else { rect.x },
            y: center.y,
        }
    } else {
        Point {
            x: center.x,
            y: if dy > 0.0 { rect.bottom() } else { rect.y },
        }
    }
}

/// The presentation attributes of a `classDef` for a box's shape, and for
/// its text.
fn style_attributes(style: Option<&Style>) -> (String, String) {
    let Some(style) = style else {
        return (String::new(), String::new());
    };
    let mut shape = String::new();
    if let Some(fill) = &style.fill {
        let _ = write!(shape, " fill=\"{}\"", escape(fill));
    }
    if let Some(stroke) = &style.stroke {
        let _ = write!(shape, " stroke=\"{}\"", escape(stroke));
    }
    if let Some(dash) = &style.dash {
        let _ = write!(shape, " stroke-dasharray=\"{}\"", escape(dash));
    }
    let text = style.color.as_ref().map_or(String::new(), |color| {
        format!(" fill=\"{}\"", escape(color))
    });
    (shape, text)
}

/// The SVG of the flowchart.
fn draw(chart: &Flowchart, id: &str, title: &str) -> String {
    let placed = place(chart);
    let mut defs = String::new();
    defs.push_str(&svg::marker(id, Marker::Arrow, ""));
    if chart.arrows.iter().any(|arrow| arrow.dotted) {
        defs.push_str(&svg::marker(id, Marker::Arrow, "planned"));
    }
    let mut body = String::new();

    body.push_str("<g class=\"dg-frames\">\n");
    for (sub, frame) in chart.subgraphs.iter().zip(&placed.frames) {
        let _ = writeln!(
            body,
            "<g class=\"dg-frame\"><rect class=\"dg-frame__box\" x=\"{}\" y=\"{}\" width=\"{}\" \
             height=\"{}\" rx=\"6\"/><text class=\"dg-frame__title\" x=\"{}\" y=\"{}\" \
             font-size=\"{FRAME_TITLE_SIZE}\" font-weight=\"600\">{}</text></g>",
            num(frame.x),
            num(frame.y),
            num(frame.w),
            num(frame.h),
            num(frame.x + 12.0),
            num(frame.y + 19.0),
            escape(&sub.title),
        );
    }
    body.push_str("</g>\n<g class=\"dg-edges\">\n");
    for (arrow, (points, _)) in chart.arrows.iter().zip(&placed.routes) {
        let variant = if arrow.dotted { "planned" } else { "" };
        let class = if arrow.dotted {
            "dg-edge dg-edge--dotted"
        } else {
            "dg-edge"
        };
        let _ = writeln!(
            body,
            "<path class=\"{class}\" d=\"{}\" marker-end=\"{}\"/>",
            svg::curve(points, chart.direction),
            svg::marker_url(id, Marker::Arrow, variant),
        );
    }
    body.push_str("</g>\n<g class=\"dg-nodes\" font-size=\"12\">\n");
    for (node, rect) in chart.nodes.iter().zip(&placed.nodes) {
        body.push_str(&draw_node(chart, node, *rect));
    }
    body.push_str("</g>\n<g class=\"dg-labels\">\n");
    for (arrow, (_, label)) in chart.arrows.iter().zip(&placed.routes) {
        if let (Some(text), Some(at)) = (&arrow.label, label) {
            let (lines, (w, h)) = label_lines(text);
            let class = if arrow.dotted {
                "dg-label dg-label--dotted"
            } else {
                "dg-label"
            };
            let rows: Vec<Line> = lines
                .iter()
                .map(|line| Line {
                    text: line,
                    class: "",
                    height: LABEL_LINE,
                })
                .collect();
            let _ = writeln!(
                body,
                "<g class=\"{class}\"><rect class=\"dg-label__bg\" x=\"{}\" y=\"{}\" width=\"{}\" \
                 height=\"{}\" rx=\"3\"/>{}</g>",
                num(at.x - w / 2.0),
                num(at.y - h / 2.0),
                num(w),
                num(h),
                svg::text(
                    "dg-label__text",
                    at.x,
                    at.y - h / 2.0 + 3.0,
                    Anchor::Middle,
                    &rows,
                    &format!(" font-size=\"{LABEL_SIZE}\""),
                )
                .trim_end(),
            );
        }
    }
    body.push_str("</g>\n");
    svg::root(
        "flowchart",
        id,
        title,
        &describe(chart),
        (placed.width, placed.height),
        &defs,
        &body,
    )
}

/// One box's SVG.
fn draw_node(chart: &Flowchart, node: &Node, rect: Rect) -> String {
    let style = node
        .style
        .as_ref()
        .and_then(|(name, _)| chart.styles.get(name));
    let (shape_attrs, text_attrs) = style_attributes(style);
    let shape_name = match node.shape {
        Shape::Box => "box",
        Shape::Files => "files",
        Shape::Person => "person",
    };
    let styled = if style.is_some() {
        " dg-node--styled"
    } else {
        ""
    };
    let mut out = format!("<g class=\"dg-node dg-node--{shape_name}{styled}\">");
    let (x, y, w, h) = (rect.x, rect.y, rect.w, rect.h);
    match node.shape {
        Shape::Box | Shape::Person => {
            let rx = if node.shape == Shape::Person {
                h / 2.0
            } else {
                4.0
            };
            let _ = write!(
                out,
                "<rect class=\"dg-node__shape\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" \
                 rx=\"{}\"{shape_attrs}/>",
                num(x),
                num(y),
                num(w),
                num(h),
                num(rx),
            );
        }
        Shape::Files => {
            let rx = w / 2.0;
            let _ = write!(
                out,
                "<path class=\"dg-node__shape\" d=\"M{x0} {top}A{rx} {CAP} 0 0 1 {x1} {top}V{bot}A{rx} \
                 {CAP} 0 0 1 {x0} {bot}Z\"{shape_attrs}/><path class=\"dg-node__rim\" \
                 d=\"M{x0} {top}A{rx} {CAP} 0 0 0 {x1} {top}\" fill=\"none\"{rim}/>",
                x0 = num(x),
                x1 = num(x + w),
                top = num(y + CAP),
                bot = num(y + h - CAP),
                rx = num(rx),
                rim =
                    style
                        .and_then(|s| s.stroke.as_ref())
                        .map_or(String::new(), |stroke| format!(
                            " stroke=\"{}\"",
                            escape(stroke)
                        )),
            );
        }
    }
    let (title, body) = node_lines(&node.label);
    let height = text_height(&title, &body);
    let top = match node.shape {
        Shape::Files => y + PAD_Y + 1.5 * CAP,
        Shape::Box | Shape::Person => y + (h - height) / 2.0,
    };
    let mut lines: Vec<Line> = title
        .iter()
        .map(|text| Line {
            text,
            class: "dg-node__title",
            height: TITLE_LINE,
        })
        .collect();
    for (at, text) in body.iter().enumerate() {
        lines.push(Line {
            text,
            class: "dg-node__body",
            height: BODY_LINE + if at == 0 { 4.0 } else { 0.0 },
        });
    }
    // The gap after the title goes above the first body line's text.
    let text = svg::text(
        "dg-node__text",
        x + w / 2.0,
        top,
        Anchor::Middle,
        &lines,
        &text_attrs,
    );
    out.push_str(text.trim_end());
    out.push_str("</g>\n");
    out
}

/// What the flowchart shows, in words.
fn describe(chart: &Flowchart) -> String {
    let name = |node: &Node| {
        breaks(&generics(&node.label))
            .first()
            .cloned()
            .unwrap_or_default()
    };
    let mut text = format!(
        "A flowchart, {}. Boxes: ",
        match chart.direction {
            Direction::Down => "top to bottom",
            Direction::Right => "left to right",
        }
    );
    let boxes: Vec<String> = chart
        .nodes
        .iter()
        .map(|node| {
            let pieces = breaks(&generics(&node.label));
            let kind = match node.shape {
                Shape::Box => "",
                Shape::Files => " (files)",
                Shape::Person => " (a person)",
            };
            let style = node
                .style
                .as_ref()
                .map_or(String::new(), |(style, _)| format!(" [{style}]"));
            let rest = pieces[1..].join("; ");
            if rest.is_empty() {
                format!("{}{kind}{style}", pieces[0])
            } else {
                format!("{}{kind}{style}: {rest}", pieces[0])
            }
        })
        .collect();
    text.push_str(&boxes.join(". "));
    text.push('.');
    for (sub_index, sub) in chart.subgraphs.iter().enumerate() {
        let members: Vec<String> = chart
            .nodes
            .iter()
            .filter(|node| node.subgraph == Some(sub_index))
            .map(name)
            .collect();
        let _ = write!(
            text,
            " The frame {} holds {}.",
            sub.title,
            members.join(", ")
        );
    }
    let label_of = |t: Target| match t {
        Target::Node(i) => name(&chart.nodes[i]),
        Target::Subgraph(s) => chart.subgraphs[s].title.clone(),
    };
    let arrows: Vec<String> = chart
        .arrows
        .iter()
        .map(|arrow| {
            let mut words = format!("{} to {}", label_of(arrow.from), label_of(arrow.to));
            if arrow.dotted {
                words.push_str(" (dotted)");
            }
            if let Some(label) = &arrow.label {
                let _ = write!(words, ": {}", breaks(label).join(" "));
            }
            words
        })
        .collect();
    if !arrows.is_empty() {
        let _ = write!(text, " Arrows: {}.", arrows.join("; "));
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
    fn nodes_take_their_shapes_and_labels() {
        let chart = parse(
            Direction::Down,
            &lines(
                "a[\"Box<br/>more\"]\nb[(\"Files\")]\nc([\"Person\"])\nd\nsubgraph s[\"Frame\"]\ne[\"In\"]\nend",
            ),
        )
        .unwrap();
        let shapes: Vec<(&str, &str, Shape, Option<usize>)> = chart
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), n.label.as_str(), n.shape, n.subgraph))
            .collect();
        assert_eq!(
            shapes,
            [
                ("a", "Box<br/>more", Shape::Box, None),
                ("b", "Files", Shape::Files, None),
                ("c", "Person", Shape::Person, None),
                ("d", "d", Shape::Box, None),
                ("e", "In", Shape::Box, Some(0)),
            ]
        );
        assert_eq!(
            chart.subgraphs,
            [Subgraph {
                id: "s".to_string(),
                title: "Frame".to_string(),
                direction: None
            }]
        );
    }

    #[test]
    fn arrows_carry_labels_dots_and_subgraph_ends() {
        let chart = parse(
            Direction::Down,
            &lines(
                "subgraph s[\"S\"]\nx\nend\na --> b\na -->|\"one\"| s\ns -.-> b\nb -.->|\"planned\"| a",
            ),
        )
        .unwrap();
        let ids = |t: Target| match t {
            Target::Node(i) => chart.nodes[i].id.clone(),
            Target::Subgraph(s) => format!("[{}]", chart.subgraphs[s].id),
        };
        let arrows: Vec<(String, String, Option<&str>, bool)> = chart
            .arrows
            .iter()
            .map(|a| (ids(a.from), ids(a.to), a.label.as_deref(), a.dotted))
            .collect();
        assert_eq!(
            arrows,
            [
                ("a".to_string(), "b".to_string(), None, false),
                ("a".to_string(), "[s]".to_string(), Some("one"), false),
                ("[s]".to_string(), "b".to_string(), None, true),
                ("b".to_string(), "a".to_string(), Some("planned"), true),
            ]
        );
    }

    #[test]
    fn class_defs_color_their_boxes() {
        let chart = parse(
            Direction::Down,
            &lines(
                "a[\"A\"]\nb[\"B\"]\nclassDef planned fill:#ffffff,stroke:#888888,stroke-dasharray: 5 5,color:#555555\nclass a,b planned",
            ),
        )
        .unwrap();
        assert_eq!(
            chart.styles["planned"],
            Style {
                fill: Some("#ffffff".to_string()),
                stroke: Some("#888888".to_string()),
                color: Some("#555555".to_string()),
                dash: Some("5 5".to_string()),
            }
        );
        let svg = draw(&chart, "f", "T");
        assert!(svg.contains(
            "<g class=\"dg-node dg-node--box dg-node--styled\"><rect class=\"dg-node__shape\""
        ));
        assert!(svg.contains("fill=\"#ffffff\" stroke=\"#888888\" stroke-dasharray=\"5 5\"/>"));
        assert!(
            svg.contains("<text class=\"dg-node__text\" text-anchor=\"middle\" fill=\"#555555\">")
        );
    }

    #[test]
    fn unknown_and_misplaced_lines_fail_with_their_numbers() {
        let fail = |text: &str| parse(Direction::Down, &lines(text)).unwrap_err();
        assert_eq!(fail("a ==> b"), "line 2: cannot read `a ==> b`");
        assert_eq!(fail("a[\"A\"]\nend"), "line 3: `end` closes no subgraph");
        assert_eq!(
            fail("subgraph a\nsubgraph b"),
            "line 3: a subgraph inside a subgraph is not supported: `subgraph b`"
        );
        assert_eq!(
            fail("class z red"),
            "line 2: `z` is not a box: `class z red`"
        );
        assert_eq!(fail("a\nclass a red"), "line 3: no `classDef red` for `a`");
        assert_eq!(
            fail("classDef x glow:#fff"),
            "line 2: cannot read `classDef x glow:#fff`"
        );
        assert_eq!(fail("direction LR"), "line 2: cannot read `direction LR`");
        assert_eq!(
            fail("subgraph s\na --> b\nend"),
            "line 3: an arrow inside a subgraph is not supported: `a --> b`"
        );
        assert_eq!(fail("subgraph s"), "a subgraph is not closed with `end`");
        assert_eq!(
            render((1, "flowchart BT"), &[], "x", "t").unwrap_err(),
            "line 1: cannot read `flowchart BT`"
        );
    }

    #[test]
    fn labels_are_escaped_and_breaks_become_lines() {
        let chart = parse(
            Direction::Down,
            &lines("a[\"A & B<br/>x < y > z\"]\na -->|\"it's \\\"so\\\"\"| b"),
        );
        // A quote inside a quoted label ends it early: Mermaid has no escape.
        assert!(chart.is_err());
        let chart = parse(
            Direction::Down,
            &lines("a[\"A & B<br/>x < y > z\"]\na -->|it's| b"),
        )
        .unwrap();
        let svg = draw(&chart, "f", "T");
        assert!(svg.contains(">A &amp; B</tspan>"), "{svg}");
        assert!(svg.contains(">x &lt; y &gt; z</tspan>"), "{svg}");
        assert!(svg.contains(">it&#39;s</tspan>"), "{svg}");
        assert!(!svg.contains("br/"), "{svg}");
    }

    #[test]
    fn a_subgraph_with_its_own_direction_is_laid_out_alone() {
        let chart = parse(
            Direction::Down,
            &lines("subgraph s[\"S\"]\ndirection LR\na[\"A\"]\nb[\"B\"]\nend\nc --> a\nc --> s"),
        )
        .unwrap();
        let placed = place(&chart);
        let frame = placed.frames[0];
        for &r in &placed.nodes[..2] {
            assert!(
                r.x >= frame.x && r.right() <= frame.right(),
                "{r:?} {frame:?}"
            );
            assert!(
                r.y >= frame.y && r.bottom() <= frame.bottom(),
                "{r:?} {frame:?}"
            );
        }
        // With no arrow between them, left to right puts both in one rank:
        // one above the other.
        assert!((placed.nodes[0].x - placed.nodes[1].x).abs() < 0.01);
        // The arrow to `a` runs on into it.
        let last = *placed.routes[0].0.last().unwrap();
        assert!((last.y - placed.nodes[0].y).abs() < 0.01, "{last:?}");
    }
}
