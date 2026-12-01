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

//! Mermaid sequence diagrams, which draw the game loop: participants in
//! columns, grouped into threads by `box`, their messages down the page,
//! notes, and the `alt`, `opt`, `loop`, `par`, and `break` fragments
//! around them.
//!
//! The columns are spaced so that every message's label fits between the
//! two lifelines it joins, and every step takes the height of its text.

use std::fmt::Write as _;

use super::svg::{self, Anchor, Line, Marker};
use super::text::{breaks, escape, generics, identifier, num, unknown, widest, width, wrap};

/// The size of a participant's name.
const NAME_SIZE: f64 = 13.0;
/// The size of messages, notes and fragments' conditions.
const TEXT_SIZE: f64 = 12.0;
/// The height of a line of that text.
const LINE: f64 = 15.0;
/// How many characters a message's line holds before it wraps.
const MESSAGE_WRAP: usize = 48;
/// How many characters a note's line holds before it wraps.
const NOTE_WRAP: usize = 40;
/// The height of a participant's box.
const BOX_HEIGHT: f64 = 34.0;
/// The space around the drawing.
const MARGIN: f64 = 14.0;
/// The space a group's band leaves around its participants' boxes.
const GROUP_PAD: f64 = 12.0;
/// The height of a group's title above its participants.
const GROUP_TITLE: f64 = 26.0;
/// The size of a group's title.
const GROUP_TITLE_SIZE: f64 = 12.0;
/// How far a group's title sits in from its band's left side, and keeps
/// from its right.
const GROUP_TITLE_INSET: f64 = 10.0;
/// How far a message to oneself loops out to the right.
const LOOP_WIDTH: f64 = 26.0;
/// The space a fragment leaves around what it holds, before nesting.
const FRAGMENT_PAD: f64 = 12.0;
/// The height of a fragment's header, and of an `else` or `and` divider.
const FRAGMENT_HEADER: f64 = 24.0;

/// A participant: a column of the diagram.
#[derive(Clone, Debug, PartialEq)]
struct Participant {
    id: String,
    label: String,
    group: Option<usize>,
}

/// How a message is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Send {
    /// `->>`: a call, a solid line with a filled head.
    Call,
    /// `-->>`: an answer, dashed with a filled head.
    Reply,
    /// `-)`: sent on a channel without waiting, solid with an open head.
    Async,
}

/// A fragment's keyword.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fragment {
    Alt,
    Opt,
    Loop,
    Par,
    Break,
}

impl Fragment {
    fn name(self) -> &'static str {
        match self {
            Fragment::Alt => "alt",
            Fragment::Opt => "opt",
            Fragment::Loop => "loop",
            Fragment::Par => "par",
            Fragment::Break => "break",
        }
    }

    /// The keyword that splits it into parts: `else` for `alt`, `and` for
    /// `par`.
    fn divider(self) -> Option<&'static str> {
        match self {
            Fragment::Alt => Some("else"),
            Fragment::Par => Some("and"),
            Fragment::Opt | Fragment::Loop | Fragment::Break => None,
        }
    }
}

/// A step of the diagram, from top to bottom.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Message {
        from: usize,
        to: usize,
        text: String,
        send: Send,
    },
    /// A note over the columns `from` to `to`.
    Note {
        from: usize,
        to: usize,
        text: String,
    },
    Open {
        fragment: Fragment,
        text: String,
    },
    Divider {
        text: String,
    },
    Close,
}

/// A parsed sequence diagram.
#[derive(Clone, Debug, PartialEq)]
struct Sequence {
    participants: Vec<Participant>,
    groups: Vec<String>,
    steps: Vec<Step>,
}

/// What an `end` closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Block {
    Group,
    Fragment(Fragment),
}

/// Draws the sequence diagram whose lines after the first are `body`.
pub(super) fn render(body: &[(usize, &str)], id: &str, title: &str) -> Result<String, String> {
    let sequence = parse(body)?;
    Ok(draw(&sequence, id, title))
}

/// Reads the diagram's lines.
fn parse(body: &[(usize, &str)]) -> Result<Sequence, String> {
    let mut sequence = Sequence {
        participants: Vec::new(),
        groups: Vec::new(),
        steps: Vec::new(),
    };
    let mut open: Vec<Block> = Vec::new();
    for &(line, text) in body {
        let word = text.split_whitespace().next().unwrap_or("");
        let rest = text[word.len()..].trim();
        match word {
            "box" => {
                if !open.is_empty() {
                    return Err(format!("line {line}: a box must stand alone: `{text}`"));
                }
                sequence.groups.push(rest.to_string());
                open.push(Block::Group);
            }
            "participant" => {
                if open.iter().any(|block| matches!(block, Block::Fragment(_))) {
                    return Err(unknown(line, text));
                }
                let (id, label) = match rest.split_once(" as ") {
                    Some((id, label)) => (id.trim(), label.trim()),
                    None => (rest, rest),
                };
                if identifier(id).is_none_or(|(_, tail)| !tail.is_empty()) {
                    return Err(unknown(line, text));
                }
                if sequence.participants.iter().any(|p| p.id == id) {
                    return Err(format!("line {line}: `{id}` takes part twice: `{text}`"));
                }
                let group = (open.last() == Some(&Block::Group)).then(|| sequence.groups.len() - 1);
                sequence.participants.push(Participant {
                    id: id.to_string(),
                    label: label.to_string(),
                    group,
                });
            }
            "Note" => {
                let (over, note) = rest
                    .strip_prefix("over ")
                    .and_then(|r| r.split_once(':'))
                    .ok_or_else(|| unknown(line, text))?;
                let mut ends = Vec::new();
                for name in over.split(',') {
                    let name = name.trim();
                    if identifier(name).is_none_or(|(_, tail)| !tail.is_empty()) {
                        return Err(unknown(line, text));
                    }
                    ends.push(participant(&mut sequence, name));
                }
                let (from, to) = match ends.as_slice() {
                    [one] => (*one, *one),
                    [a, b] => ((*a).min(*b), (*a).max(*b)),
                    _ => return Err(unknown(line, text)),
                };
                sequence.steps.push(Step::Note {
                    from,
                    to,
                    text: note.trim().to_string(),
                });
            }
            "alt" | "opt" | "loop" | "par" | "break" => {
                let fragment = match word {
                    "alt" => Fragment::Alt,
                    "opt" => Fragment::Opt,
                    "loop" => Fragment::Loop,
                    "par" => Fragment::Par,
                    _ => Fragment::Break,
                };
                if open.contains(&Block::Group) {
                    return Err(unknown(line, text));
                }
                open.push(Block::Fragment(fragment));
                sequence.steps.push(Step::Open {
                    fragment,
                    text: rest.to_string(),
                });
            }
            "else" | "and" => match open.last() {
                Some(Block::Fragment(fragment)) if fragment.divider() == Some(word) => {
                    sequence.steps.push(Step::Divider {
                        text: rest.to_string(),
                    });
                }
                _ => {
                    return Err(format!(
                        "line {line}: `{word}` outside its fragment: `{text}`"
                    ));
                }
            },
            "end" if rest.is_empty() => match open.pop() {
                Some(Block::Fragment(_)) => sequence.steps.push(Step::Close),
                Some(Block::Group) => {}
                None => return Err(format!("line {line}: `end` closes nothing")),
            },
            _ => {
                let step = parse_message(&mut sequence, text).ok_or_else(|| unknown(line, text))?;
                if open.contains(&Block::Group) {
                    return Err(unknown(line, text));
                }
                sequence.steps.push(step);
            }
        }
    }
    if !open.is_empty() {
        return Err("a box or fragment is not closed with `end`".to_string());
    }
    Ok(sequence)
}

/// The participant named `id`, adding one when there is none, as Mermaid
/// does.
fn participant(sequence: &mut Sequence, id: &str) -> usize {
    match sequence.participants.iter().position(|p| p.id == id) {
        Some(index) => index,
        None => {
            sequence.participants.push(Participant {
                id: id.to_string(),
                label: id.to_string(),
                group: None,
            });
            sequence.participants.len() - 1
        }
    }
}

/// A message's line: `A->>B: text`, `A-->>B: text` or `A-)B: text`.
fn parse_message(sequence: &mut Sequence, text: &str) -> Option<Step> {
    let (from, rest) = identifier(text)?;
    let (send, rest) = if let Some(rest) = rest.strip_prefix("-->>") {
        (Send::Reply, rest)
    } else if let Some(rest) = rest.strip_prefix("->>") {
        (Send::Call, rest)
    } else {
        (Send::Async, rest.strip_prefix("-)")?)
    };
    let (to, rest) = identifier(rest)?;
    let message = rest.strip_prefix(':')?.trim();
    let from = participant(sequence, from);
    let to = participant(sequence, to);
    Some(Step::Message {
        from,
        to,
        text: message.to_string(),
        send,
    })
}

/// `text` as its lines: Mermaid's breaks, then wrapped at `max`.
fn text_lines(text: &str, max: usize) -> Vec<String> {
    breaks(&generics(text))
        .iter()
        .flat_map(|piece| wrap(piece, max))
        .collect()
}

/// The width of a participant's box.
fn box_width(participant: &Participant) -> f64 {
    (width(&participant.label, NAME_SIZE) + 24.0).max(72.0)
}

/// Each fragment's first and last step, nesting depth below it, and the
/// columns its steps touch.
#[derive(Clone, Debug, PartialEq)]
struct Span {
    open: usize,
    close: usize,
    /// How many fragments nest inside it, at most.
    inner: usize,
    columns: Option<(usize, usize)>,
}

/// Every fragment's span, in the order the fragments open.
fn spans(sequence: &Sequence) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for (at, step) in sequence.steps.iter().enumerate() {
        match step {
            Step::Open { .. } => {
                stack.push(spans.len());
                spans.push(Span {
                    open: at,
                    close: at,
                    inner: 0,
                    columns: None,
                });
            }
            Step::Close => {
                if let Some(index) = stack.pop() {
                    spans[index].close = at;
                    if let Some(&parent) = stack.last() {
                        let inner = spans[index].inner + 1;
                        spans[parent].inner = spans[parent].inner.max(inner);
                        let columns = spans[index].columns;
                        merge(&mut spans[parent].columns, columns);
                    }
                }
            }
            Step::Message { from, to, .. } | Step::Note { from, to, .. } => {
                for &index in &stack {
                    merge(
                        &mut spans[index].columns,
                        Some(((*from).min(*to), (*from).max(*to))),
                    );
                }
            }
            Step::Divider { .. } => {}
        }
    }
    spans
}

/// `into` widened to cover `range`.
fn merge(into: &mut Option<(usize, usize)>, range: Option<(usize, usize)>) {
    if let Some((a, b)) = range {
        *into = Some(match *into {
            Some((c, d)) => (c.min(a), d.max(b)),
            None => (a, b),
        });
    }
}

/// The text a fragment's header shows after its keyword: its condition in
/// brackets, or nothing.
fn condition(text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        format!("[{}]", generics(text))
    }
}

/// The center of each participant's column.
fn columns(sequence: &Sequence, spans: &[Span]) -> Vec<f64> {
    let count = sequence.participants.len();
    if count == 0 {
        return Vec::new();
    }
    let widths: Vec<f64> = sequence.participants.iter().map(box_width).collect();
    // The least space between each column and the next.
    let mut gaps: Vec<f64> = (0..count.saturating_sub(1))
        .map(|i| {
            let mut gap = widths[i] / 2.0 + widths[i + 1] / 2.0 + 24.0;
            let (a, b) = (
                sequence.participants[i].group,
                sequence.participants[i + 1].group,
            );
            if a != b {
                gap += 2.0 * GROUP_PAD + 10.0;
            }
            gap
        })
        .collect();
    // What must fit between two columns: (first, last, space).
    let mut needs: Vec<(usize, usize, f64)> = Vec::new();
    for step in &sequence.steps {
        match step {
            Step::Message { from, to, text, .. } if from != to => {
                let lines = text_lines(text, MESSAGE_WRAP);
                needs.push((
                    (*from).min(*to),
                    (*from).max(*to),
                    widest(&lines, TEXT_SIZE) + 24.0,
                ));
            }
            Step::Message { from, text, .. } => {
                let lines = text_lines(text, MESSAGE_WRAP);
                if *from + 1 < count {
                    needs.push((
                        *from,
                        *from + 1,
                        LOOP_WIDTH + 10.0 + widest(&lines, TEXT_SIZE) + 16.0,
                    ));
                }
            }
            Step::Note { from, to, text } if from != to => {
                let lines = text_lines(text, NOTE_WRAP);
                needs.push((*from, *to, widest(&lines, TEXT_SIZE) + 20.0 - 2.0 * 16.0));
            }
            _ => {}
        }
    }
    for span in spans {
        if let (Some((a, b)), Step::Open { fragment, text }) =
            (span.columns, &sequence.steps[span.open])
            && b > a
        {
            let header = header_width(*fragment, text);
            let pad = fragment_pad(span);
            needs.push((a, b, header + 8.0 - 2.0 * pad));
        }
    }
    // A group's band is at least as wide as its title: a group of one
    // widens the gaps beside it, and a larger one the gaps within it.
    let mut lead = 0.0;
    for (group, title) in sequence.groups.iter().enumerate() {
        let Some((a, b)) = group_columns(sequence, group) else {
            continue;
        };
        if a == b {
            let extra = group_extra(sequence, group);
            if a == 0 {
                lead += extra;
            } else {
                gaps[a - 1] += extra;
            }
            if a + 1 < count {
                gaps[a] += extra;
            }
        } else {
            let need = width(title, GROUP_TITLE_SIZE) + 2.0 * GROUP_TITLE_INSET
                - widths[a] / 2.0
                - widths[b] / 2.0
                - 2.0 * GROUP_PAD;
            needs.push((a, b, need));
        }
    }
    needs.sort_by(|x, y| (x.1 - x.0).cmp(&(y.1 - y.0)).then(x.0.cmp(&y.0)));
    for (a, b, space) in needs {
        let have: f64 = gaps[a..b].iter().sum();
        if have < space {
            let share = (space - have) / (b - a) as f64;
            for gap in &mut gaps[a..b] {
                *gap += share;
            }
        }
    }
    let first_group = sequence.participants[0].group.is_some();
    let mut x = MARGIN + lead + widths[0] / 2.0 + if first_group { GROUP_PAD } else { 0.0 };
    let mut centers = vec![x];
    for gap in gaps {
        x += gap;
        centers.push(x);
    }
    centers
}

/// The first and last columns of the group `group`, or `None` when it has
/// no participants.
fn group_columns(sequence: &Sequence, group: usize) -> Option<(usize, usize)> {
    let mut members =
        (0..sequence.participants.len()).filter(|&p| sequence.participants[p].group == Some(group));
    let first = members.next()?;
    Some((first, members.next_back().unwrap_or(first)))
}

/// How much further a group of one participant reaches on each side than
/// its participant's box and padding, to hold its title.
fn group_extra(sequence: &Sequence, group: usize) -> f64 {
    match group_columns(sequence, group) {
        Some((a, b)) if a == b => {
            let title = sequence.groups.get(group).map_or("", String::as_str);
            let band = box_width(&sequence.participants[a]) + 2.0 * GROUP_PAD;
            ((width(title, GROUP_TITLE_SIZE) + 2.0 * GROUP_TITLE_INSET - band) / 2.0).max(0.0)
        }
        _ => 0.0,
    }
}

/// The width of a fragment's header: its keyword's tab and its condition.
fn header_width(fragment: Fragment, text: &str) -> f64 {
    tab_width(fragment) + 8.0 + width(&condition(text), TEXT_SIZE)
}

/// The width of the tab that holds a fragment's keyword.
fn tab_width(fragment: Fragment) -> f64 {
    width(fragment.name(), TEXT_SIZE) + 16.0
}

/// How far a fragment reaches past the lifelines it covers: further for
/// each fragment nested inside it.
fn fragment_pad(span: &Span) -> f64 {
    FRAGMENT_PAD + 8.0 * span.inner as f64
}

/// The SVG of the diagram.
fn draw(sequence: &Sequence, id: &str, title: &str) -> String {
    let spans = spans(sequence);
    let x = columns(sequence, &spans);
    let widths: Vec<f64> = sequence.participants.iter().map(box_width).collect();
    let top = MARGIN
        + if sequence.groups.is_empty() {
            0.0
        } else {
            GROUP_TITLE
        };
    let lifeline_top = top + BOX_HEIGHT;
    let mut right = x
        .iter()
        .zip(&widths)
        .map(|(c, w)| c + w / 2.0)
        .fold(0.0, f64::max);

    let mut messages = String::new();
    let mut notes = String::new();
    let mut fragment_rows: Vec<(f64, Vec<f64>, f64)> = vec![(0.0, Vec::new(), 0.0); spans.len()];
    let mut stack: Vec<usize> = Vec::new();
    let mut next_span = 0;
    let mut y = lifeline_top + 18.0;
    // Each fragment's widest reach to the right, from self-messages and
    // notes inside it.
    let mut reach: Vec<f64> = vec![0.0; spans.len()];
    for step in &sequence.steps {
        match step {
            Step::Message {
                from,
                to,
                text,
                send,
            } => {
                let lines = text_lines(text, MESSAGE_WRAP);
                let rows: Vec<Line> = lines
                    .iter()
                    .map(|l| Line {
                        text: l,
                        class: "",
                        height: LINE,
                    })
                    .collect();
                let (class, marker) = match send {
                    Send::Call => ("dg-message", Marker::Arrow),
                    Send::Reply => ("dg-message dg-message--reply", Marker::Arrow),
                    Send::Async => ("dg-message dg-message--async", Marker::Open),
                };
                let text_height = lines.len() as f64 * LINE;
                if from == to {
                    let xa = x[*from];
                    let text_x = xa + LOOP_WIDTH + 8.0;
                    let label = svg::text("dg-message__text", text_x, y, Anchor::Start, &rows, "");
                    let y1 = y + 4.0;
                    let y2 = y1 + text_height.max(16.0) + 2.0;
                    let _ = write!(
                        messages,
                        "<path class=\"{class}\" d=\"M{} {}H{}V{}H{}\" marker-end=\"{}\"/>\n{label}",
                        num(xa),
                        num(y1),
                        num(xa + LOOP_WIDTH),
                        num(y2),
                        num(xa + 1.0),
                        svg::marker_url(id, marker, ""),
                    );
                    let end = text_x + widest(&lines, TEXT_SIZE);
                    right = right.max(end);
                    for &s in &stack {
                        reach[s] = reach[s].max(end);
                    }
                    y = y2 + 14.0;
                } else {
                    let (xa, xb) = (x[*from], x[*to]);
                    let label = svg::text(
                        "dg-message__text",
                        (xa + xb) / 2.0,
                        y,
                        Anchor::Middle,
                        &rows,
                        "",
                    );
                    let arrow_y = y + text_height + 5.0;
                    let _ = write!(
                        messages,
                        "<path class=\"{class}\" d=\"M{} {}H{}\" marker-end=\"{}\"/>\n{label}",
                        num(xa),
                        num(arrow_y),
                        num(xb),
                        svg::marker_url(id, marker, ""),
                    );
                    y = arrow_y + 14.0;
                }
            }
            Step::Note { from, to, text } => {
                let lines = text_lines(text, NOTE_WRAP);
                let rows: Vec<Line> = lines
                    .iter()
                    .map(|l| Line {
                        text: l,
                        class: "",
                        height: LINE,
                    })
                    .collect();
                let text_w = widest(&lines, TEXT_SIZE) + 20.0;
                let (left, w) = if from == to {
                    (x[*from] - text_w / 2.0, text_w)
                } else {
                    let span_w = x[*to] - x[*from] + 32.0;
                    let w = span_w.max(text_w);
                    ((x[*from] + x[*to]) / 2.0 - w / 2.0, w)
                };
                let h = lines.len() as f64 * LINE + 10.0;
                let _ = writeln!(
                    notes,
                    "<g class=\"dg-note\"><rect class=\"dg-note__box\" x=\"{}\" y=\"{}\" width=\"{}\" \
                     height=\"{}\" rx=\"2\"/>{}</g>",
                    num(left),
                    num(y),
                    num(w),
                    num(h),
                    svg::text(
                        "dg-note__text",
                        left + w / 2.0,
                        y + 5.0,
                        Anchor::Middle,
                        &rows,
                        "",
                    )
                    .trim_end(),
                );
                right = right.max(left + w);
                for &s in &stack {
                    reach[s] = reach[s].max(left + w);
                }
                y += h + 12.0;
            }
            Step::Open { .. } => {
                stack.push(next_span);
                fragment_rows[next_span].0 = y;
                next_span += 1;
                y += FRAGMENT_HEADER + 8.0;
            }
            Step::Divider { .. } => {
                if let Some(&s) = stack.last() {
                    fragment_rows[s].1.push(y);
                }
                y += FRAGMENT_HEADER + 6.0;
            }
            Step::Close => {
                if let Some(s) = stack.pop() {
                    fragment_rows[s].2 = y;
                    let inner = reach[s];
                    if let Some(&parent) = stack.last() {
                        reach[parent] = reach[parent].max(inner);
                    }
                }
                y += 12.0;
            }
        }
    }
    let bottom = y + 4.0;

    // Fragments: their frames, headers and dividers.
    let mut fragments = String::new();
    let mut dividers = sequence.steps.iter().filter_map(|step| match step {
        Step::Divider { text } => Some(text),
        _ => None,
    });
    // Dividers come in step order; collect each fragment's texts in order.
    let mut divider_texts: Vec<Vec<&String>> = vec![Vec::new(); spans.len()];
    {
        let mut stack: Vec<usize> = Vec::new();
        let mut next = 0;
        for step in &sequence.steps {
            match step {
                Step::Open { .. } => {
                    stack.push(next);
                    next += 1;
                }
                Step::Divider { .. } => {
                    if let (Some(&s), Some(text)) = (stack.last(), dividers.next()) {
                        divider_texts[s].push(text);
                    }
                }
                Step::Close => {
                    stack.pop();
                }
                Step::Message { .. } | Step::Note { .. } => {}
            }
        }
    }
    for (index, span) in spans.iter().enumerate() {
        let Step::Open { fragment, text } = &sequence.steps[span.open] else {
            continue;
        };
        let pad = fragment_pad(span);
        let (a, b) = span.columns.unwrap_or((0, 0));
        let left = x.get(a).copied().unwrap_or(MARGIN) - pad;
        let mut right_edge = x.get(b).copied().unwrap_or(MARGIN) + pad;
        right_edge = right_edge
            .max(left + header_width(*fragment, text) + 8.0)
            .max(reach[index] + 8.0);
        for text in &divider_texts[index] {
            right_edge = right_edge.max(left + 16.0 + width(&condition(text), TEXT_SIZE));
        }
        right = right.max(right_edge);
        let (top_y, divs, bottom_y) = &fragment_rows[index];
        let tab = tab_width(*fragment);
        let _ = write!(
            fragments,
            "<g class=\"dg-fragment dg-fragment--{name}\"><rect class=\"dg-fragment__box\" x=\"{}\" \
             y=\"{}\" width=\"{}\" height=\"{}\"/><path class=\"dg-fragment__tab\" \
             d=\"M{} {}H{}V{}L{} {}H{}Z\"/><text class=\"dg-fragment__keyword\" x=\"{}\" y=\"{}\" \
             font-weight=\"600\">{name}</text>",
            num(left),
            num(*top_y),
            num(right_edge - left),
            num(bottom_y - top_y),
            num(left),
            num(*top_y),
            num(left + tab),
            num(top_y + 13.0),
            num(left + tab - 6.0),
            num(top_y + 19.0),
            num(left),
            num(left + 8.0),
            num(top_y + 14.0),
            name = fragment.name(),
        );
        let cond = condition(text);
        if !cond.is_empty() {
            let _ = write!(
                fragments,
                "<text class=\"dg-fragment__text\" x=\"{}\" y=\"{}\">{}</text>",
                num(left + tab + 8.0),
                num(top_y + 14.0),
                escape(&cond),
            );
        }
        for (div_y, text) in divs.iter().zip(&divider_texts[index]) {
            let _ = write!(
                fragments,
                "<path class=\"dg-fragment__divider\" d=\"M{} {}H{}\"/>",
                num(left),
                num(*div_y),
                num(right_edge),
            );
            let cond = condition(text);
            if !cond.is_empty() {
                let _ = write!(
                    fragments,
                    "<text class=\"dg-fragment__text\" x=\"{}\" y=\"{}\">{}</text>",
                    num(left + 8.0),
                    num(div_y + 16.0),
                    escape(&cond),
                );
            }
        }
        fragments.push_str("</g>\n");
    }

    // Groups: a band behind each group's columns.
    let mut groups = String::new();
    for (index, name) in sequence.groups.iter().enumerate() {
        let Some((first, last)) = group_columns(sequence, index) else {
            continue;
        };
        let extra = group_extra(sequence, index);
        let left = x[first] - widths[first] / 2.0 - GROUP_PAD - extra;
        let band_right = x[last] + widths[last] / 2.0 + GROUP_PAD + extra;
        right = right.max(band_right);
        let _ = writeln!(
            groups,
            "<g class=\"dg-group\"><rect class=\"dg-group__band\" x=\"{}\" y=\"{}\" width=\"{}\" \
             height=\"{}\" rx=\"6\"/><text class=\"dg-group__title\" x=\"{}\" y=\"{}\" \
             font-size=\"{GROUP_TITLE_SIZE}\" font-weight=\"600\">{}</text></g>",
            num(left),
            num(MARGIN),
            num(band_right - left),
            num(bottom - MARGIN),
            num(left + GROUP_TITLE_INSET),
            num(MARGIN + 17.0),
            escape(name),
        );
    }

    let mut lifelines = String::new();
    let mut boxes = String::new();
    for (index, p) in sequence.participants.iter().enumerate() {
        let _ = writeln!(
            lifelines,
            "<path class=\"dg-lifeline\" d=\"M{} {}V{}\"/>",
            num(x[index]),
            num(lifeline_top),
            num(bottom),
        );
        let w = widths[index];
        let label = generics(&p.label);
        let _ = writeln!(
            boxes,
            "<g class=\"dg-participant\"><rect class=\"dg-participant__box\" x=\"{}\" y=\"{}\" \
             width=\"{}\" height=\"{}\" rx=\"4\"/><text class=\"dg-participant__name\" x=\"{}\" \
             y=\"{}\" text-anchor=\"middle\" font-size=\"{NAME_SIZE}\" \
             font-weight=\"600\">{}</text></g>",
            num(x[index] - w / 2.0),
            num(top),
            num(w),
            num(BOX_HEIGHT),
            num(x[index]),
            num(top + BOX_HEIGHT / 2.0 + 4.5),
            escape(&label),
        );
    }

    let mut defs = String::new();
    defs.push_str(&svg::marker(id, Marker::Arrow, ""));
    if sequence.steps.iter().any(|step| {
        matches!(
            step,
            Step::Message {
                send: Send::Async,
                ..
            }
        )
    }) {
        defs.push_str(&svg::marker(id, Marker::Open, ""));
    }
    let body = format!(
        "<g class=\"dg-groups\">\n{groups}</g>\n<g class=\"dg-lifelines\">\n{lifelines}</g>\n<g \
         class=\"dg-fragments\" font-size=\"{TEXT_SIZE}\">\n{fragments}</g>\n<g class=\"dg-notes\" \
         font-size=\"{TEXT_SIZE}\">\n{notes}</g>\n<g class=\"dg-messages\" \
         font-size=\"{TEXT_SIZE}\">\n{messages}</g>\n<g class=\"dg-participants\">\n{boxes}</g>\n"
    );
    svg::root(
        "sequence",
        id,
        title,
        &describe(sequence),
        (right + MARGIN, bottom + MARGIN),
        &defs,
        &body,
    )
}

/// What the diagram shows, in words.
fn describe(sequence: &Sequence) -> String {
    let name = |index: usize| generics(&sequence.participants[index].label);
    let mut text = String::from("A sequence diagram. Participants: ");
    let mut parts: Vec<String> = Vec::new();
    for (index, group) in sequence.groups.iter().enumerate() {
        let members: Vec<String> = (0..sequence.participants.len())
            .filter(|&p| sequence.participants[p].group == Some(index))
            .map(name)
            .collect();
        parts.push(format!("{group}: {}", members.join(", ")));
    }
    let loose: Vec<String> = (0..sequence.participants.len())
        .filter(|&p| sequence.participants[p].group.is_none())
        .map(name)
        .collect();
    if !loose.is_empty() {
        parts.push(loose.join(", "));
    }
    text.push_str(&parts.join("; "));
    text.push_str(". Steps: ");
    let mut steps: Vec<String> = Vec::new();
    let mut open: Vec<Fragment> = Vec::new();
    for step in &sequence.steps {
        steps.push(match step {
            Step::Message {
                from,
                to,
                text,
                send,
            } => {
                let verb = match send {
                    Send::Call => "calls",
                    Send::Reply => "answers",
                    Send::Async => "sends to",
                };
                let target = if from == to {
                    "itself".to_string()
                } else {
                    name(*to)
                };
                format!(
                    "{} {verb} {target}: {}",
                    name(*from),
                    breaks(&generics(text)).join(" ")
                )
            }
            Step::Note { from, to, text } => {
                let over = if from == to {
                    name(*from)
                } else {
                    format!("{} to {}", name(*from), name(*to))
                };
                format!("note over {over}: {}", breaks(&generics(text)).join(" "))
            }
            Step::Open { fragment, text } => {
                open.push(*fragment);
                format!("{} {}", fragment.name(), generics(text))
                    .trim()
                    .to_string()
            }
            Step::Divider { text } => {
                let word = open.last().and_then(|f| f.divider()).unwrap_or("else");
                format!("{word} {}", generics(text)).trim().to_string()
            }
            Step::Close => format!("end {}", open.pop().map_or("", Fragment::name)),
        });
    }
    text.push_str(&steps.join("; "));
    text.push('.');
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
    fn participants_join_their_boxes() {
        let sequence = parse(&lines(
            "box Main thread\nparticipant A as App::run\nparticipant B\nend\nparticipant W as nadir-assets-N",
        ))
        .unwrap();
        assert_eq!(sequence.groups, ["Main thread"]);
        let got: Vec<(&str, &str, Option<usize>)> = sequence
            .participants
            .iter()
            .map(|p| (p.id.as_str(), p.label.as_str(), p.group))
            .collect();
        assert_eq!(
            got,
            [
                ("A", "App::run", Some(0)),
                ("B", "B", Some(0)),
                ("W", "nadir-assets-N", None)
            ]
        );
    }

    #[test]
    fn messages_notes_and_fragments_keep_their_order() {
        let sequence = parse(&lines(
            "participant A\nparticipant B\nA->>B: call(x)\nB-->>A: answer\nA-)B: job\nA->>A: self\n\
             Note over A,B: both\nNote over B: one\nalt first\nA->>B: x\nelse second\nB->>A: y\nend\n\
             par p1\nloop l\nopt o\nbreak b\nA->>B: z\nend\nend\nend\nand p2\nA->>B: w\nend",
        ))
        .unwrap();
        let message = |from, to, text: &str, send| Step::Message {
            from,
            to,
            text: text.to_string(),
            send,
        };
        let open = |fragment, text: &str| Step::Open {
            fragment,
            text: text.to_string(),
        };
        let divider = |text: &str| Step::Divider {
            text: text.to_string(),
        };
        assert_eq!(
            sequence.steps,
            [
                message(0, 1, "call(x)", Send::Call),
                message(1, 0, "answer", Send::Reply),
                message(0, 1, "job", Send::Async),
                message(0, 0, "self", Send::Call),
                Step::Note {
                    from: 0,
                    to: 1,
                    text: "both".to_string()
                },
                Step::Note {
                    from: 1,
                    to: 1,
                    text: "one".to_string()
                },
                open(Fragment::Alt, "first"),
                message(0, 1, "x", Send::Call),
                divider("second"),
                message(1, 0, "y", Send::Call),
                Step::Close,
                open(Fragment::Par, "p1"),
                open(Fragment::Loop, "l"),
                open(Fragment::Opt, "o"),
                open(Fragment::Break, "b"),
                message(0, 1, "z", Send::Call),
                Step::Close,
                Step::Close,
                Step::Close,
                divider("p2"),
                message(0, 1, "w", Send::Call),
                Step::Close,
            ]
        );
        let spans = spans(&sequence);
        assert_eq!(spans.len(), 5);
        assert_eq!(spans[1].inner, 3);
        assert_eq!(spans[4].inner, 0);
        assert_eq!(spans[0].columns, Some((0, 1)));
    }

    #[test]
    fn misplaced_and_unknown_lines_fail_with_their_numbers() {
        let fail = |text: &str| parse(&lines(text)).unwrap_err();
        assert_eq!(fail("A->B: x"), "line 2: cannot read `A->B: x`");
        assert_eq!(fail("autonumber"), "line 2: cannot read `autonumber`");
        assert_eq!(fail("end"), "line 2: `end` closes nothing");
        assert_eq!(
            fail("opt x\nelse y\nend"),
            "line 3: `else` outside its fragment: `else y`"
        );
        assert_eq!(
            fail("alt x\nand y\nend"),
            "line 3: `and` outside its fragment: `and y`"
        );
        assert_eq!(
            fail("Note left of A: x"),
            "line 2: cannot read `Note left of A: x`"
        );
        assert_eq!(fail("loop x"), "a box or fragment is not closed with `end`");
        assert_eq!(
            fail("participant A\nparticipant A"),
            "line 3: `A` takes part twice: `participant A`"
        );
        assert_eq!(
            fail("box G\nbox H"),
            "line 3: a box must stand alone: `box H`"
        );
    }

    #[test]
    fn columns_widen_to_fit_each_label() {
        let short = parse(&lines("participant A\nparticipant B\nA->>B: x")).unwrap();
        let long = parse(&lines(
            "participant A\nparticipant B\nA->>B: a label long enough to push the columns apart",
        ))
        .unwrap();
        let narrow = columns(&short, &spans(&short));
        let wide = columns(&long, &spans(&long));
        assert_eq!(narrow[1] - narrow[0], 96.0);
        let label = width("a label long enough to push the columns apart", TEXT_SIZE);
        assert_eq!(wide[1] - wide[0], label + 24.0);
    }

    /// The widths of the group bands in `svg`, in order.
    fn band_widths(svg: &str) -> Vec<f64> {
        svg.split("class=\"dg-group__band\"")
            .skip(1)
            .map(|rest| {
                let at = rest.find("width=\"").unwrap() + 7;
                let end = rest[at..].find('"').unwrap() + at;
                rest[at..end].parse().unwrap()
            })
            .collect()
    }

    #[test]
    fn a_group_band_is_as_wide_as_its_title() {
        let title = "Asset worker threads, all four of them";
        let need = width(title, GROUP_TITLE_SIZE) + 2.0 * GROUP_TITLE_INSET;
        let one = parse(&lines(&format!(
            "participant A\nbox {title}\nparticipant W\nend\nA->>W: job"
        )))
        .unwrap();
        let two = parse(&lines(&format!(
            "box {title}\nparticipant W\nparticipant V\nend\nW->>V: job"
        )))
        .unwrap();
        for sequence in [one, two] {
            let svg = draw(&sequence, "s", "T");
            let widths = band_widths(&svg);
            assert_eq!(widths.len(), 1);
            assert!(widths[0] >= need - 0.1, "{} < {need}", widths[0]);
        }
    }

    #[test]
    fn the_drawing_escapes_text_and_marks_each_kind_of_message() {
        let sequence = parse(&lines(
            "participant A as a<b\nparticipant B\nA->>B: x & y\nB-->>A: \"ok\"\nA-)B: job",
        ))
        .unwrap();
        let svg = draw(&sequence, "s", "T");
        assert!(svg.contains(">a&lt;b</text>"), "{svg}");
        assert!(svg.contains(">x &amp; y</tspan>"), "{svg}");
        assert!(svg.contains(">&quot;ok&quot;</tspan>"), "{svg}");
        assert!(svg.contains("class=\"dg-message dg-message--reply\""));
        assert!(svg.contains("class=\"dg-message dg-message--async\""));
        assert!(svg.contains("marker-end=\"url(#s-open)\""));
        assert!(svg.contains("<marker id=\"s-open\""));
    }
}
