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

//! The command palette: a search field over the screen that finds a
//! command by the letters of its name, in order, and runs it.

use nadir_core::{Key, Rect, Vec2};

use crate::id::Id;
use crate::ui::{Frame, Layer, Overlay};
use crate::{TextStyle, Ui};

/// The palette's identity, apart from any window's or area's.
const PALETTE: u64 = 0x7061_6c65_7474_6500;

/// How wide the palette is, at most, in UI units.
const WIDTH: f32 = 480.0;
/// How far it is from the screen's top, and at least from its sides.
const MARGIN: f32 = 12.0;
/// How far its content is in from its edges, and the rows below the field.
const INSET: f32 = 10.0;
/// The most items it shows.
pub(crate) const ROWS: usize = 10;

/// Bonuses of a match: a letter at a word's start, and one right after the
/// letter before it.
const WORD_START: i32 = 8;
const RUN: i32 = 4;

/// A command palette's state, which its owner keeps from frame to frame:
/// whether it is open, the query typed, and the item picked.
/// [`Frame::palette`] draws it while it is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Palette {
    open: bool,
    /// Opened since it was last drawn: its field takes the keyboard.
    opening: bool,
    query: String,
    /// The row picked, among those shown.
    selected: usize,
}

impl Palette {
    /// A palette, closed.
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens it, its query empty and its first item picked; its field
    /// takes the keyboard when it is next drawn.
    pub fn open(&mut self) {
        self.open = true;
        self.opening = true;
        self.query.clear();
        self.selected = 0;
    }

    /// Closes it.
    pub fn close(&mut self) {
        self.open = false;
        self.opening = false;
    }

    /// Whether it is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The query typed.
    pub fn query(&self) -> &str {
        &self.query
    }
}

impl Frame<'_> {
    /// The command palette, while `palette` is open: a search field at the
    /// top of the screen, over a shade that covers the rest, and under it
    /// the `items` that match what was typed, at most ten, the best first.
    /// Returns the index in `items` of the one run, which closes it.
    ///
    /// - An item matches when the query's letters are in it in order, case
    ///   aside, each matched to the first letter that fits; it ranks higher
    ///   for each letter at a word's start, and for each right after the
    ///   letter before. With no query, every item shows, in order. The
    ///   letters matched are drawn in `text_hot`.
    /// - Up and Down pick an item, Enter runs the one picked, a click runs
    ///   the one clicked; Escape, or a press outside the palette, closes
    ///   it. Its field has the keyboard while it is open.
    /// - It is drawn over every window and area, in the style's `popup`,
    ///   with a `line` border and bracket corners; while it shows, the
    ///   areas and windows under it take no press.
    pub fn palette(&mut self, palette: &mut Palette, items: &[&str]) -> Option<usize> {
        if !palette.open {
            return None;
        }
        let core = &mut *self.ui;
        let screen = core.space.size;
        if !(screen.x > 0.0 && screen.y > 0.0) {
            return None;
        }
        let id = Id::ROOT.with(PALETTE);
        let layer = Layer::Overlay(id);
        let whole = Rect::new(Vec2::ZERO, screen);

        // Its place, from the rows the query matches.
        rank_all(&mut core.ranked, &palette.query, items);
        let rect = place(screen, core.row_height(), core.ranked.len().min(ROWS));
        let drawn_before = core
            .overlay
            .is_some_and(|overlay| overlay.id == id && overlay.drawn);
        if drawn_before && core.press.is_some_and(|at| !rect.contains(at)) {
            palette.close();
            return None;
        }
        core.overlay = Some(Overlay {
            id,
            hit: whole,
            drawn: drawn_before,
            shown: true,
        });
        let style = core.style;
        core.rect(layer, whole, whole, style.shade);
        core.rect(layer, whole, rect, style.popup);
        core.outline(layer, whole, rect, style.line);
        core.brackets(layer, whole, rect, style.bracket, style.accent);

        let inner = Rect::new(rect.min + Vec2::splat(INSET), rect.max - Vec2::splat(INSET));
        let (field, escape, up, down) = {
            let mut ui = Ui::new(
                core,
                layer,
                id,
                rect,
                inner.min.x,
                inner.width(),
                inner.min.y,
            );
            if palette.opening {
                palette.opening = false;
                ui.focus_next();
            }
            let escape = ui.key_pressed(Key::Escape);
            let up = ui.key_pressed(Key::Up);
            let down = ui.key_pressed(Key::Down);
            let (field, _) = ui.text_line("##query", &mut palette.query);
            (field, escape, up, down)
        };
        if escape {
            palette.close();
            return None;
        }
        // A press on a row takes the keyboard from the field: it gets it
        // back in the next frame.
        if field.lost_focus {
            palette.opening = true;
        }
        if field.changed {
            palette.selected = 0;
            rank_all(&mut core.ranked, &palette.query, items);
        }
        let shown = core.ranked.len().min(ROWS);
        if shown > 0 {
            if down {
                palette.selected = (palette.selected + 1) % shown;
            }
            if up {
                palette.selected = (palette.selected + shown - 1) % shown;
            }
        }
        palette.selected = palette.selected.min(shown.saturating_sub(1));

        let row = core.row_height();
        let list_top = inner.min.y + row + INSET;
        if shown == 0 {
            let at = Vec2::new(inner.min.x + style.padding, list_top + style.padding);
            let text = core.format("No commands match.");
            core.text_at(layer, rect, at, text, style.text_secondary);
        }
        let mut run = if field.submitted {
            core.ranked.get(palette.selected).map(|&(_, index)| index)
        } else {
            None
        };
        for place in 0..shown {
            let (_, index) = core.ranked[place];
            let Some(item) = items.get(index) else {
                continue;
            };
            let at = Rect::from_min_size(
                Vec2::new(inner.min.x, list_top + row * place as f32),
                Vec2::new(inner.width(), row),
            );
            let picked = core.interact(layer, rect, id.with(index), at);
            if picked.pressed {
                palette.selected = place;
            }
            if place == palette.selected {
                core.rect(layer, rect, at, style.row_selected);
            } else if picked.hovered {
                core.rect(layer, rect, at, style.row_hover);
            }
            draw_matched(core, layer, at, item, &palette.query);
            if picked.clicked {
                run = Some(index);
            }
        }
        if run.is_some() {
            palette.close();
        }
        run
    }
}

/// Where the palette is on a screen of `screen`, with rows `row` high and
/// `shown` items: at least a row, for the line that says none match.
fn place(screen: Vec2, row: f32, shown: usize) -> Rect {
    let width = WIDTH.min(screen.x - 2.0 * MARGIN).max(0.0);
    let rows = shown.max(1) as f32;
    let height = 2.0 * INSET + row + INSET + rows * row;
    Rect::from_min_size(
        Vec2::new(((screen.x - width) * 0.5).floor(), MARGIN),
        Vec2::new(width, height),
    )
}

/// Ranks `items` by `query` into `ranked`, the best first, each its score
/// and index: every item, in order, for an empty query.
fn rank_all(ranked: &mut Vec<(i32, usize)>, query: &str, items: &[&str]) {
    ranked.clear();
    for (index, item) in items.iter().enumerate() {
        if let Some(score) = rank(query, item) {
            ranked.push((score, index));
        }
    }
    // The best first; among equals, in their order.
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
}

/// How well `item` matches `query`, or `None` if the query's letters are
/// not all in it in order, case aside: one for each letter, more for a
/// letter at a word's start and for one right after the letter before. An
/// empty query matches everything, at 0.
pub(crate) fn rank(query: &str, item: &str) -> Option<i32> {
    let mut score = 0;
    let mut count = 0;
    // The byte right after the letter matched last.
    let mut next = None;
    for (byte, at_word) in matches(query, item) {
        score += 1;
        if at_word {
            score += WORD_START;
        }
        if next == Some(byte) {
            score += RUN;
        }
        next = Some(byte + item[byte..].chars().next().map_or(1, char::len_utf8));
        count += 1;
    }
    (count == query.chars().count()).then_some(score)
}

/// The letters of `item` the query's letters match, in order, the first
/// that fits each: each its byte and whether it starts a word (the item's
/// first letter, one after a letter that is not a letter or a digit, or a
/// capital after a small letter). It stops at the first query letter it
/// cannot match.
fn matches<'a>(query: &'a str, item: &'a str) -> impl Iterator<Item = (usize, bool)> + 'a {
    let mut letters = item.char_indices();
    let mut previous: Option<char> = None;
    query.chars().map_while(move |wanted| {
        for (byte, letter) in letters.by_ref() {
            let at_word = previous.is_none_or(|before| !before.is_alphanumeric())
                || (letter.is_uppercase() && previous.is_some_and(char::is_lowercase));
            previous = Some(letter);
            if same_letter(letter, wanted) {
                return Some((byte, at_word));
            }
        }
        None
    })
}

/// Whether two letters are the same, case aside.
fn same_letter(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// Draws `item` in the row `at`, cut to it, the letters `query` matches in
/// `text_hot` and the rest in `text`, a run of each at a time.
fn draw_matched(core: &mut crate::DebugUi, layer: Layer, at: Rect, item: &str, query: &str) {
    let style = core.style;
    let origin = at.min + Vec2::splat(style.padding);
    let mut hot = matches(query, item).map(|(byte, _)| byte).peekable();
    let mut from = 0;
    let mut run_hot = None;
    for (byte, _) in item.char_indices() {
        let is_hot = hot.next_if_eq(&byte).is_some();
        match run_hot {
            Some(was) if was != is_hot => {
                draw_run(core, layer, at, origin, item, (from, byte), was);
                from = byte;
                run_hot = Some(is_hot);
            }
            Some(_) => {}
            None => run_hot = Some(is_hot),
        }
    }
    if let Some(was) = run_hot {
        draw_run(core, layer, at, origin, item, (from, item.len()), was);
    }
}

/// Draws the bytes `from` to `to` of `item`, where the body's font puts
/// them in the item drawn from `origin`.
fn draw_run(
    core: &mut crate::DebugUi,
    layer: Layer,
    clip: Rect,
    origin: Vec2,
    item: &str,
    (from, to): (usize, usize),
    hot: bool,
) {
    let x = origin.x + core.metrics_of(TextStyle::Body).caret_x(item, from);
    let range = core.format(&item[from..to]);
    let color = if hot {
        core.style.text_hot
    } else {
        core.style.text
    };
    core.text_at(layer, clip, Vec2::new(x, origin.y), range, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_in_order_match_case_aside_and_others_do_not() {
        assert_eq!(rank("", "Show assets"), Some(0));
        assert!(rank("sa", "Show assets").is_some());
        assert!(rank("SA", "show assets").is_some());
        assert_eq!(rank("as", "Show"), None);
        assert_eq!(rank("x", "Show assets"), None);
        // Each letter once: two `s` need two.
        assert!(rank("ss", "Show assets").is_some());
        assert_eq!(rank("sss", "Show as"), None);
    }

    #[test]
    fn word_starts_and_runs_rank_higher() {
        // `s` and `a` at word starts: 2 letters, 2 starts.
        assert_eq!(rank("sa", "Show assets"), Some(2 + 2 * WORD_START));
        // `as` in a run at a word's start.
        assert_eq!(rank("as", "Show assets"), Some(2 + WORD_START + RUN));
        // In the middle of a word, apart.
        assert_eq!(rank("hw", "Show"), Some(2));
        // A capital after a small letter starts a word.
        assert_eq!(rank("b", "toggleBottom"), Some(1 + WORD_START));
        // The first letter that fits each, so `Tab bar`'s `b` is the one in
        // `Tab`; `Quit` has no `t` and `b`.
        let mut ranked = Vec::new();
        rank_all(
            &mut ranked,
            "tb",
            &["Tab bar", "Toggle bottom panel", "Quit", "Stub"],
        );
        assert_eq!(
            ranked,
            [(2 + 2 * WORD_START, 1), (2 + WORD_START, 0), (2, 3)]
        );
    }

    #[test]
    fn with_no_query_every_item_ranks_in_order() {
        let mut ranked = Vec::new();
        rank_all(&mut ranked, "", &["b", "a", "c"]);
        assert_eq!(ranked, [(0, 0), (0, 1), (0, 2)]);
    }

    #[test]
    fn a_letter_beyond_ascii_matches_its_other_case() {
        assert!(rank("é", "Éditer").is_some());
        assert_eq!(rank("é", "Edit"), None);
    }
}
