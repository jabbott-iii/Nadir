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

//! Inline icons in rich text. An icon tag, `{i:N}`, becomes a run of
//! no-break spaces as wide as the icon, so that the font lays the text out
//! with room for it, wraps round it as round a word, and keeps the color
//! markup's runs; the icon is then drawn where its run's first space went.

/// The no-break space that holds an icon's room.
const NO_BREAK: char = '\u{a0}';

/// Where an icon's room starts in the rewritten text, and which icon it
/// holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IconAt {
    /// The byte of the run's first no-break space.
    pub(crate) byte: usize,
    /// The icon's index.
    pub(crate) icon: usize,
}

/// Writes `text` into `out` with each icon tag `{i:N}` whose `N` is below
/// `icons` replaced by `spaces(N)` no-break spaces (at least one), noting
/// each in `at`. A tag of an icon it lacks is dropped; `{{`, which the
/// color markup reads as a `{`, is kept as it is, so `{{i:0}` is text. Both
/// lists are cleared first.
pub(crate) fn expand(
    text: &str,
    icons: usize,
    mut spaces: impl FnMut(usize) -> usize,
    out: &mut String,
    at: &mut Vec<IconAt>,
) {
    out.clear();
    at.clear();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        if let Some(after) = tail.strip_prefix("{{") {
            out.push_str("{{");
            rest = after;
            continue;
        }
        match tag(tail) {
            Some((icon, length)) => {
                if icon < icons {
                    at.push(IconAt {
                        byte: out.len(),
                        icon,
                    });
                    for _ in 0..spaces(icon).max(1) {
                        out.push(NO_BREAK);
                    }
                }
                rest = &tail[length..];
            }
            None => {
                out.push('{');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
}

/// The icon a tag at the start of `text` names, and the tag's length in
/// bytes: `{i:` then one to nine digits then `}`.
fn tag(text: &str) -> Option<(usize, usize)> {
    let digits = text.strip_prefix("{i:")?;
    let count = digits.bytes().take_while(u8::is_ascii_digit).count();
    if count == 0 || count > 9 || digits.as_bytes().get(count) != Some(&b'}') {
        return None;
    }
    let icon = digits[..count].parse().ok()?;
    Some((icon, 3 + count + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expanded(text: &str, icons: usize) -> (String, Vec<IconAt>) {
        let (mut out, mut at) = (String::new(), Vec::new());
        // Icon N takes N + 1 spaces.
        expand(text, icons, |icon| icon + 1, &mut out, &mut at);
        (out, at)
    }

    #[test]
    fn each_tag_becomes_its_icon_s_no_break_spaces() {
        let (out, at) = expanded("a {i:0} b{i:1}", 2);
        assert_eq!(out, "a \u{a0} b\u{a0}\u{a0}");
        assert_eq!(
            at,
            [IconAt { byte: 2, icon: 0 }, IconAt { byte: 6, icon: 1 }]
        );
    }

    #[test]
    fn color_markup_and_escapes_are_kept() {
        let (out, at) = expanded("{c:#f00}red{/c} {{i:0} {i:0}", 1);
        assert_eq!(out, "{c:#f00}red{/c} {{i:0} \u{a0}");
        assert_eq!(at, [IconAt { byte: 23, icon: 0 }]);
    }

    #[test]
    fn a_tag_of_an_icon_it_lacks_is_dropped_and_a_malformed_one_is_text() {
        let (out, at) = expanded("x{i:3}y {i:} {i:a} {i:1234567890} {i:0", 1);
        assert_eq!(out, "xy {i:} {i:a} {i:1234567890} {i:0");
        assert!(at.is_empty());
    }

    #[test]
    fn an_icon_takes_one_space_at_least() {
        let (mut out, mut at) = (String::new(), Vec::new());
        expand("{i:0}", 1, |_| 0, &mut out, &mut at);
        assert_eq!(out, "\u{a0}");
        assert_eq!(at, [IconAt { byte: 0, icon: 0 }]);
    }

    #[test]
    fn it_clears_what_it_writes_to() {
        let (mut out, mut at) = (String::from("old"), vec![IconAt { byte: 9, icon: 9 }]);
        expand("new", 0, |_| 1, &mut out, &mut at);
        assert_eq!((out.as_str(), at.len()), ("new", 0));
    }
}
