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

//! Text as the diagrams handle it: measured, wrapped, escaped, and cut into
//! lines, plus the error every parser gives for a line it cannot read.
//!
//! Every diagram is set in a monospace font, JetBrains Mono, whose glyphs
//! are each 0.6 em wide, so a line's width is its length in characters
//! times 0.6 times the font size. That lets the layout size every box
//! exactly without reading font files.

/// The width of one character, as a fraction of the font size.
const ADVANCE: f64 = 0.6;

/// The width of `text` set at `size` pixels.
pub(super) fn width(text: &str, size: f64) -> f64 {
    chars(text) as f64 * ADVANCE * size
}

/// The width of the longest of `lines` set at `size` pixels.
pub(super) fn widest(lines: &[String], size: f64) -> f64 {
    lines
        .iter()
        .map(|line| width(line, size))
        .fold(0.0, f64::max)
}

/// The number of characters in `text`, each of which takes one advance.
fn chars(text: &str) -> usize {
    text.chars().count()
}

/// `text` with the characters XML gives a meaning replaced, for an
/// attribute or an element's text.
pub(super) fn escape(text: &str) -> String {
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

/// `label` cut at each Mermaid line break, `<br/>`, `<br />` or `<br>`,
/// with each piece trimmed.
pub(super) fn breaks(label: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut rest = label;
    loop {
        let found = ["<br/>", "<br />", "<br>"]
            .iter()
            .filter_map(|tag| rest.find(tag).map(|at| (at, tag.len())))
            .min();
        match found {
            Some((at, len)) => {
                pieces.push(rest[..at].trim().to_string());
                rest = &rest[at + len..];
            }
            None => {
                pieces.push(rest.trim().to_string());
                return pieces;
            }
        }
    }
}

/// `text` broken at spaces into lines of at most `max` characters. A word
/// longer than `max` gets a line of its own, whole.
pub(super) fn wrap(text: &str, max: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && chars(&line) + 1 + chars(word) > max {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// `text` with Mermaid's generic markers shown as angle brackets:
/// `Vec~Slot~T~~` reads `Vec<Slot<T>>`, and `read~T~()` reads `read<T>()`.
///
/// A `~` opens a parameter list when a name follows it, or a tuple's `(`
/// when no list is open; otherwise it closes the innermost open list. A
/// `~` that would close nothing stays as it is.
pub(super) fn generics(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    for (at, &c) in chars.iter().enumerate() {
        if c != '~' {
            out.push(c);
            continue;
        }
        let next = chars.get(at + 1).copied();
        let opens = match next {
            Some(n) if n.is_alphanumeric() || n == '_' => true,
            Some('(') => depth == 0,
            _ => false,
        };
        if opens {
            out.push('<');
            depth += 1;
        } else if depth > 0 {
            out.push('>');
            depth -= 1;
        } else {
            out.push('~');
        }
    }
    out
}

/// The error for a line no parser understands: its 1-based number and its
/// text.
pub(super) fn unknown(line: usize, text: &str) -> String {
    format!("line {line}: cannot read `{text}`")
}

/// `x` rounded to one decimal place, without a trailing `.0`, as the SVG's
/// coordinates are written.
pub(super) fn num(x: f64) -> String {
    let rounded = (x * 10.0).round() / 10.0;
    // `-0.0` would print as `-0`.
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    let text = format!("{rounded:.1}");
    match text.strip_suffix(".0") {
        Some(whole) => whole.to_string(),
        None => text,
    }
}

/// A quoted string at the start of `text`, `"like this"`, and what follows
/// it, or `None` when `text` does not start with a quote or the quote is
/// not closed.
pub(super) fn quoted(text: &str) -> Option<(&str, &str)> {
    let inner = text.strip_prefix('"')?;
    let end = inner.find('"')?;
    Some((&inner[..end], &inner[end + 1..]))
}

/// The identifier at the start of `text`, letters, digits and `_`, and what
/// follows it, or `None` when `text` does not start with one.
pub(super) fn identifier(text: &str) -> Option<(&str, &str)> {
    let end = text
        .char_indices()
        .find(|&(_, c)| !(c.is_ascii_alphanumeric() || c == '_'))
        .map_or(text.len(), |(at, _)| at);
    (end > 0).then(|| (&text[..end], &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_count_characters_at_six_tenths_of_the_size() {
        assert_eq!(width("abcde", 10.0), 30.0);
        assert_eq!(width("×→", 10.0), 12.0);
        assert_eq!(width("", 13.0), 0.0);
        assert_eq!(widest(&["ab".to_string(), "abcd".to_string()], 10.0), 24.0);
    }

    #[test]
    fn escaping_replaces_the_five_xml_characters() {
        assert_eq!(escape("a<b>&\"c'"), "a&lt;b&gt;&amp;&quot;c&#39;");
        assert_eq!(escape("plain"), "plain");
    }

    #[test]
    fn breaks_split_at_every_spelling_of_br() {
        assert_eq!(breaks("a<br/>b <br />c<br>d"), ["a", "b", "c", "d"]);
        assert_eq!(breaks("one line"), ["one line"]);
        assert_eq!(breaks(""), [""]);
    }

    #[test]
    fn wrapping_breaks_at_spaces_and_keeps_long_words_whole() {
        assert_eq!(
            wrap("the quick brown fox jumps", 10),
            ["the quick", "brown fox", "jumps"]
        );
        assert_eq!(wrap("abcdefghijkl xy", 5), ["abcdefghijkl", "xy"]);
        assert_eq!(wrap("", 5), [""]);
        assert_eq!(wrap("exactly10c", 10), ["exactly10c"]);
    }

    #[test]
    fn generics_become_angle_brackets_at_any_depth() {
        assert_eq!(generics("Vec~Slot~T~~"), "Vec<Slot<T>>");
        assert_eq!(generics("Option~Handle~T~~"), "Option<Handle<T>>");
        assert_eq!(
            generics("Vec~Vec~Handle~Texture~~~"),
            "Vec<Vec<Handle<Texture>>>"
        );
        assert_eq!(generics("+read~T~() Read~T~"), "+read<T>() Read<T>");
        assert_eq!(generics("Vec~(String, Value)~"), "Vec<(String, Value)>");
        assert_eq!(generics("Box~Slot[]~"), "Box<Slot[]>");
        assert_eq!(generics("Option~dyn Any~[4]"), "Option<dyn Any>[4]");
        assert_eq!(
            generics("-fixed Vec~Entry~ per FixedStage"),
            "-fixed Vec<Entry> per FixedStage"
        );
        assert_eq!(generics("a ~ b"), "a ~ b");
    }

    #[test]
    fn numbers_keep_one_decimal_place_at_most() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(1.25), "1.3");
        assert_eq!(num(-0.04), "0");
        assert_eq!(num(-2.5), "-2.5");
        assert_eq!(num(1234.56), "1234.6");
    }

    #[test]
    fn quotes_and_identifiers_split_off_the_front() {
        assert_eq!(quoted("\"a b\" rest"), Some(("a b", " rest")));
        assert_eq!(quoted("\"open"), None);
        assert_eq!(quoted("bare"), None);
        assert_eq!(identifier("n_core --> x"), Some(("n_core", " --> x")));
        assert_eq!(identifier("-->"), None);
        assert_eq!(unknown(3, "x y"), "line 3: cannot read `x y`");
    }
}
