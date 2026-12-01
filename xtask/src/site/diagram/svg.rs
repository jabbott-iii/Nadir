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

//! The SVG the three kinds of diagram share: the root element with its
//! title and description, the arrowheads, lines of text, and the curved
//! paths of edges.
//!
//! The diagrams are themed by class names that `site/diagrams.css` styles,
//! so the SVG holds no colors of its own, except where a flowchart's
//! `classDef` gives a node its colors. Sizes are attributes, since the
//! layout measured the text at them.

use std::fmt::Write as _;

use super::layout::{Direction, Point};
use super::text::{escape, num};

/// The font every diagram is set in: monospace, so that text can be
/// measured by counting characters.
const FONT: &str = "'JetBrains Mono', ui-monospace, SFMono-Regular, Menlo, Consolas, monospace";

/// The finished `<svg>`: its kind's class, its size, its title and its
/// description for screen readers and search engines, then `defs` and
/// `body`, which hold the drawing.
pub(super) fn root(
    kind: &str,
    id: &str,
    title: &str,
    desc: &str,
    size: (f64, f64),
    defs: &str,
    body: &str,
) -> String {
    let (width, height) = (num(size.0.ceil()), num(size.1.ceil()));
    let id = escape(id);
    let mut svg = format!(
        "<svg class=\"dg dg--{kind}\" xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} \
         {height}\" width=\"{width}\" height=\"{height}\" role=\"img\" aria-labelledby=\"{id}-title \
         {id}-desc\" font-family=\"{FONT}\">\n<title id=\"{id}-title\">{}</title>\n<desc \
         id=\"{id}-desc\">{}</desc>\n",
        escape(title),
        escape(desc),
    );
    if !defs.is_empty() {
        let _ = write!(svg, "<defs>\n{defs}</defs>\n");
    }
    svg.push_str(body);
    svg.push_str("</svg>");
    svg
}

/// The shape an arrowhead or other end marker takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Marker {
    /// A filled triangle: a call, or a flowchart's arrow.
    Arrow,
    /// Two strokes: an open arrowhead.
    Open,
    /// A hollow triangle: a trait implemented or required.
    Triangle,
    /// A filled diamond: ownership.
    Diamond,
    /// A hollow diamond: a shared hold.
    HollowDiamond,
}

impl Marker {
    /// The marker's name, which its id and class end with.
    pub(super) fn name(self) -> &'static str {
        match self {
            Marker::Arrow => "arrow",
            Marker::Open => "open",
            Marker::Triangle => "triangle",
            Marker::Diamond => "diamond",
            Marker::HollowDiamond => "hollow-diamond",
        }
    }
}

/// The `<marker>` element of `marker`, for the diagram `id`, with `variant`
/// added to its id and class when the edges it ends need another color,
/// such as `planned`. It points along its path at an end and away from it
/// at a start, with its tip on the path's end point.
pub(super) fn marker(id: &str, marker: Marker, variant: &str) -> String {
    let name = marker.name();
    let suffix = if variant.is_empty() {
        String::new()
    } else {
        format!("-{variant}")
    };
    let class = if variant.is_empty() {
        format!("dg-marker dg-marker--{name}")
    } else {
        format!("dg-marker dg-marker--{name} dg-marker--{variant}")
    };
    let (view, size, shape) = match marker {
        Marker::Arrow => ("0 0 10 10", "8", "<path d=\"M0 0L10 5L0 10z\"/>"),
        Marker::Open => (
            "0 0 10 10",
            "9",
            "<path class=\"dg-marker__stroke\" d=\"M1 1L9 5L1 9\"/>",
        ),
        Marker::Triangle => (
            "0 0 12 12",
            "12",
            "<path class=\"dg-marker__hollow\" d=\"M1 1L11 6L1 11z\"/>",
        ),
        Marker::Diamond => ("0 0 16 10", "16", "<path d=\"M1 5L8 1L15 5L8 9z\"/>"),
        Marker::HollowDiamond => (
            "0 0 16 10",
            "16",
            "<path class=\"dg-marker__hollow\" d=\"M1 5L8 1L15 5L8 9z\"/>",
        ),
    };
    let (ref_x, ref_y) = match marker {
        Marker::Arrow | Marker::Open => ("9.5", "5"),
        Marker::Triangle => ("11", "6"),
        Marker::Diamond | Marker::HollowDiamond => ("15", "5"),
    };
    format!(
        "<marker id=\"{}-{name}{suffix}\" class=\"{class}\" viewBox=\"{view}\" refX=\"{ref_x}\" \
         refY=\"{ref_y}\" markerWidth=\"{size}\" markerHeight=\"{size}\" \
         markerUnits=\"userSpaceOnUse\" orient=\"auto-start-reverse\">{shape}</marker>\n",
        escape(id),
    )
}

/// A reference to the marker `marker` of the diagram `id`, for a
/// `marker-start` or `marker-end` attribute.
pub(super) fn marker_url(id: &str, marker: Marker, variant: &str) -> String {
    if variant.is_empty() {
        format!("url(#{}-{})", escape(id), marker.name())
    } else {
        format!("url(#{}-{}-{variant})", escape(id), marker.name())
    }
}

/// The `d` of a path through `points`, each step a curve that leaves and
/// enters along the layout's direction, so an edge flows from rank to rank
/// and meets each box square on.
pub(super) fn curve(points: &[Point], direction: Direction) -> String {
    let mut d = String::new();
    let Some(first) = points.first() else {
        return d;
    };
    let _ = write!(d, "M{} {}", num(first.x), num(first.y));
    for pair in points.windows(2) {
        let (p, q) = (pair[0], pair[1]);
        let straight = match direction {
            Direction::Down => (p.x - q.x).abs() < 0.05,
            Direction::Right => (p.y - q.y).abs() < 0.05,
        };
        if straight {
            let _ = write!(d, "L{} {}", num(q.x), num(q.y));
            continue;
        }
        let (c1, c2) = match direction {
            Direction::Down => {
                let mid = (p.y + q.y) / 2.0;
                (Point { x: p.x, y: mid }, Point { x: q.x, y: mid })
            }
            Direction::Right => {
                let mid = (p.x + q.x) / 2.0;
                (Point { x: mid, y: p.y }, Point { x: mid, y: q.y })
            }
        };
        let _ = write!(
            d,
            "C{} {} {} {} {} {}",
            num(c1.x),
            num(c1.y),
            num(c2.x),
            num(c2.y),
            num(q.x),
            num(q.y)
        );
    }
    d
}

/// The `d` of a polyline through `points`, straight from one to the next.
pub(super) fn polyline(points: &[Point]) -> String {
    let mut d = String::new();
    for (at, point) in points.iter().enumerate() {
        let _ = write!(
            d,
            "{}{} {}",
            if at == 0 { "M" } else { "L" },
            num(point.x),
            num(point.y)
        );
    }
    d
}

/// How a block of text lines up on its `x`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Anchor {
    Start,
    Middle,
    End,
}

/// One line of a [`text`] block: its words, its class (empty for none) and
/// the height it takes.
pub(super) struct Line<'a> {
    pub(super) text: &'a str,
    pub(super) class: &'a str,
    pub(super) height: f64,
}

/// A `<text>` of `lines`, the first one's top at `top`, each line's
/// baseline three quarters of the way down its height. `attributes` are
/// added to the element as they are, such as a `fill`.
pub(super) fn text(
    class: &str,
    x: f64,
    top: f64,
    anchor: Anchor,
    lines: &[Line],
    attributes: &str,
) -> String {
    let mut out = format!("<text class=\"{class}\"");
    match anchor {
        Anchor::Start => {}
        Anchor::Middle => out.push_str(" text-anchor=\"middle\""),
        Anchor::End => out.push_str(" text-anchor=\"end\""),
    }
    out.push_str(attributes);
    out.push('>');
    let mut y = top;
    for line in lines {
        let baseline = y + line.height * 0.74;
        let _ = write!(out, "<tspan x=\"{}\" y=\"{}\"", num(x), num(baseline));
        if !line.class.is_empty() {
            let _ = write!(out, " class=\"{}\"", line.class);
        }
        let _ = write!(out, ">{}</tspan>", escape(line.text));
        y += line.height;
    }
    out.push_str("</text>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_root_carries_its_title_description_and_size() {
        let svg = root("class", "d1", "A & B", "<desc>", (10.2, 20.0), "", "<g/>\n");
        assert_eq!(
            svg,
            "<svg class=\"dg dg--class\" xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 11 \
             20\" width=\"11\" height=\"20\" role=\"img\" aria-labelledby=\"d1-title d1-desc\" \
             font-family=\"'JetBrains Mono', ui-monospace, SFMono-Regular, Menlo, Consolas, \
             monospace\">\n<title id=\"d1-title\">A &amp; B</title>\n<desc \
             id=\"d1-desc\">&lt;desc&gt;</desc>\n<g/>\n</svg>"
        );
    }

    #[test]
    fn markers_are_named_by_the_diagram_and_variant() {
        let marker = marker("d", Marker::Arrow, "planned");
        assert!(marker.starts_with(
            "<marker id=\"d-arrow-planned\" class=\"dg-marker dg-marker--arrow \
             dg-marker--planned\""
        ));
        assert_eq!(marker_url("d", Marker::Diamond, ""), "url(#d-diamond)");
        assert_eq!(marker_url("d", Marker::Open, "x"), "url(#d-open-x)");
    }

    #[test]
    fn curves_bend_along_the_direction_and_run_straight_when_aligned() {
        let points = [
            Point { x: 0.0, y: 0.0 },
            Point { x: 10.0, y: 20.0 },
            Point { x: 10.0, y: 40.0 },
        ];
        assert_eq!(
            curve(&points, Direction::Down),
            "M0 0C0 10 10 10 10 20L10 40"
        );
        assert_eq!(
            curve(&points, Direction::Right),
            "M0 0C5 0 5 20 10 20C10 20 10 40 10 40"
        );
        assert_eq!(polyline(&points), "M0 0L10 20L10 40");
    }

    #[test]
    fn text_lines_stack_from_the_top() {
        let lines = [
            Line {
                text: "a<b",
                class: "t",
                height: 20.0,
            },
            Line {
                text: "c",
                class: "",
                height: 10.0,
            },
        ];
        assert_eq!(
            text("x", 5.0, 100.0, Anchor::Middle, &lines, " fill=\"#fff\""),
            "<text class=\"x\" text-anchor=\"middle\" fill=\"#fff\"><tspan x=\"5\" y=\"114.8\" \
             class=\"t\">a&lt;b</tspan><tspan x=\"5\" y=\"127.4\">c</tspan></text>\n"
        );
    }
}
