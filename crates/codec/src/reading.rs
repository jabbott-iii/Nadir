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

//! What the readers of levels, atlases, LDtk projects, Aseprite exports and
//! saves share, so that a hostile file cannot make them reserve or quote
//! more than they check (M11.10): how much room a list of a file's items
//! reserves before they are checked, and how much of a name an error
//! quotes.

use std::borrow::Cow;

/// The most items of a list that a reader of a file reserves room for
/// before it checks them; the list grows as they pass. The values a list
/// is read from are decoded already, up to `max_entries` of them, and what
/// a reader makes of each may be larger than its value, so reserving the
/// whole list at once could take `max_entries` times that before the first
/// item is checked. KBJ's decoder bounds its own lists the same way.
pub(crate) const MOST_RESERVED: usize = 1024;

/// An empty list for what a reader makes of the `len` items of a list in a
/// file, with room for at most [`MOST_RESERVED`] of them.
pub(crate) fn list_for<T>(len: usize) -> Vec<T> {
    let list = Vec::with_capacity(len.min(MOST_RESERVED));
    #[cfg(test)]
    reservations::note(len, list.capacity());
    list
}

/// The most characters of a name or string from a file that an error
/// quotes.
pub(crate) const MOST_QUOTED: usize = 64;

/// A name or string from a file as an error quotes it: whole if it has at
/// most [`MOST_QUOTED`] characters, otherwise its first [`MOST_QUOTED`]
/// and `…`. A string in a file may be up to `max_string_bytes` long (1 MiB
/// by default), and an error's text goes to the log. It counts characters,
/// not bytes, so that it never splits one.
pub(crate) fn quoted(text: &str) -> Cow<'_, str> {
    if text.chars().nth(MOST_QUOTED).is_none() {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.chars().take(MOST_QUOTED).chain(['…']).collect())
}

/// What [`list_for`] reserved on this thread, for the readers' tests.
#[cfg(test)]
pub(crate) mod reservations {
    use std::cell::Cell;

    use crate::json::Value;

    thread_local! {
        /// The longest list asked for, and the items it had room for.
        static LONGEST: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    }

    pub(super) fn note(len: usize, capacity: usize) {
        LONGEST.with(|longest| {
            if len > longest.get().0 {
                longest.set((len, capacity));
            }
        });
    }

    /// The longest list asked for on this thread since it last called
    /// this, and the items it had room for, then forgets them.
    pub(crate) fn take_longest() -> (usize, usize) {
        LONGEST.with(|longest| longest.replace((0, 0)))
    }

    /// How many items [`lengthen`] puts before a list's own.
    pub(crate) const ADDED: usize = 4 * super::MOST_RESERVED;

    /// The value at `path` in `value`: member names, and list indexes as
    /// numbers, between dots.
    pub(crate) fn at_path<'v>(value: &'v mut Value, path: &str) -> &'v mut Value {
        path.split('.').fold(value, |value, step| match value {
            Value::Object(members) => {
                &mut members
                    .iter_mut()
                    .find(|(name, _)| name == step)
                    .unwrap_or_else(|| panic!("no member {step}"))
                    .1
            }
            Value::Array(items) => &mut items[step.parse::<usize>().expect("an index")],
            other => panic!("{step} of {other:?}"),
        })
    }

    /// Puts [`ADDED`] items before those of the list at `path` in `value`
    /// ([`at_path`]): `true`, which no reader's list takes as its first
    /// item, then `null`s. Returns the list's new length.
    pub(crate) fn lengthen(value: &mut Value, path: &str) -> usize {
        let Value::Array(items) = at_path(value, path) else {
            panic!("{path} is not a list");
        };
        let added =
            std::iter::once(Value::Bool(true)).chain(std::iter::repeat_n(Value::Null, ADDED - 1));
        items.splice(0..0, added);
        items.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_text_is_quoted_whole_and_a_long_one_cut_after_64_characters() {
        assert!(matches!(quoted(""), Cow::Borrowed("")));
        let short = "a".repeat(MOST_QUOTED);
        assert!(matches!(quoted(&short), Cow::Borrowed(text) if text == short));
        assert_eq!(quoted(&"a".repeat(MOST_QUOTED + 1)), format!("{short}…"));
        // Characters, not bytes: of two, three and four bytes, never split.
        for wide in ['é', '日', '𝄞'] {
            let text: String = std::iter::repeat_n(wide, 100_000).collect();
            let expected: String = std::iter::repeat_n(wide, MOST_QUOTED)
                .chain(['…'])
                .collect();
            assert_eq!(quoted(&text), expected);
        }
        let mixed = format!("{}{}", "a".repeat(MOST_QUOTED - 1), "é".repeat(2));
        assert_eq!(quoted(&mixed), format!("{}é…", "a".repeat(MOST_QUOTED - 1)));
    }
}
