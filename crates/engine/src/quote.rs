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

//! Short quotes of what a file or a save holds, for errors and log
//! records: a string from a file can be 1 MiB, and a value of a save's
//! hundreds of MiB, which a whole quote would copy into one log record and
//! into every crash report that holds it.

use std::fmt;

use nadir_codec::json::{self, Value};

/// The most characters (Unicode scalar values, not bytes) a quote holds,
/// before the `…` that says it was cut.
pub(crate) const MOST_QUOTED: usize = 64;

/// `text` as an error or a log record quotes it: whole if it has at most
/// [`MOST_QUOTED`] characters, otherwise its first [`MOST_QUOTED`] then
/// `…`. It copies nothing until it is written.
pub(crate) fn quoted(text: &str) -> Quoted<'_> {
    Quoted(text)
}

/// A string, written as [`quoted`] says.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Quoted<'a>(&'a str);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.char_indices().nth(MOST_QUOTED) {
            Some((cut, _)) => {
                f.write_str(&self.0[..cut])?;
                f.write_str("…")
            }
            None => f.write_str(self.0),
        }
    }
}

/// `value` as compact JSON, quoted as [`quoted`] says: its first
/// [`MOST_QUOTED`] characters, then `…` if it has more. It writes only
/// those, whatever the value's size, so that a list of millions of items
/// costs no more than a short one.
pub(crate) fn quoted_value(value: &Value) -> String {
    let mut out = String::new();
    write_value(&mut out, value);
    quoted(&out).to_string()
}

/// Whether `out` holds more than a quote shows, so that writing can stop.
fn full(out: &str) -> bool {
    out.chars().nth(MOST_QUOTED).is_some()
}

/// Writes `value` into `out` as [`json::to_string_compact`] would, until
/// `out` holds more than a quote shows. Each string is written from its
/// first [`MOST_QUOTED`] + 1 characters alone, which is enough to fill a
/// quote, and each nesting adds a character, so the depth it reaches is
/// bounded too.
fn write_value(out: &mut String, value: &Value) {
    match value {
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if full(out) {
                    return;
                }
                if index > 0 {
                    out.push(',');
                }
                write_value(out, item);
            }
            out.push(']');
        }
        Value::Object(members) => {
            out.push('{');
            for (index, (key, item)) in members.iter().enumerate() {
                if full(out) {
                    return;
                }
                if index > 0 {
                    out.push(',');
                }
                write_string(out, key);
                out.push(':');
                write_value(out, item);
            }
            out.push('}');
        }
        Value::String(text) => write_string(out, text),
        // A number, `true`, `false` or `null`: a few characters.
        scalar => out.push_str(&json::to_string_compact(scalar)),
    }
}

/// Writes the string `text` into `out` as JSON, from no more of its
/// characters than a quote can show, and one to say there are more.
fn write_string(out: &mut String, text: &str) {
    let start = match text.char_indices().nth(MOST_QUOTED + 1) {
        Some((cut, _)) => &text[..cut],
        None => text,
    };
    out.push_str(&json::to_string_compact(&Value::String(start.to_string())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_is_whole_up_to_64_characters_then_cut_with_an_ellipsis() {
        assert_eq!(MOST_QUOTED, 64);
        assert_eq!(quoted("").to_string(), "");
        assert_eq!(quoted("meadow").to_string(), "meadow");
        let most = "a".repeat(64);
        assert_eq!(quoted(&most).to_string(), most);
        assert_eq!(quoted(&"a".repeat(65)).to_string(), format!("{most}…"));
        assert_eq!(
            quoted(&"b".repeat(1024 * 1024)).to_string(),
            format!("{}…", "b".repeat(64))
        );
    }

    #[test]
    fn a_quote_counts_characters_not_bytes() {
        // 64 characters of 2, 3 and 4 bytes each are whole.
        for character in ['é', '漢', '🦀'] {
            let most: String = std::iter::repeat_n(character, 64).collect();
            assert_eq!(quoted(&most).to_string(), most);
            let more: String = std::iter::repeat_n(character, 65).collect();
            assert_eq!(quoted(&more).to_string(), format!("{most}…"));
        }
    }

    #[test]
    fn a_value_short_enough_is_quoted_as_compact_json() {
        let value = json::parse(
            r#"{"name": "a \"b\"\n", "list": [1, 2.5, true, null, {}], "x": []}"#,
            nadir_codec::Limits::default(),
        )
        .expect("JSON");
        let compact = json::to_string_compact(&value);
        assert!(compact.chars().count() <= MOST_QUOTED, "{compact}");
        assert_eq!(quoted_value(&value), compact);
        for scalar in [
            Value::Null,
            Value::Bool(false),
            Value::Int(-3),
            Value::Float(0.5),
            Value::String("../meadow".to_string()),
        ] {
            assert_eq!(quoted_value(&scalar), json::to_string_compact(&scalar));
        }
    }

    #[test]
    fn a_value_too_long_is_its_compact_json_cut_at_64_characters() {
        let long_string = Value::String("x".repeat(100));
        let list = Value::Array((0..1000).map(Value::Int).collect());
        let object = Value::Object(
            (0..1000)
                .map(|n| (format!("key{n}"), Value::String("v".repeat(n))))
                .collect(),
        );
        let mut nested = Value::Null;
        for _ in 0..64 {
            nested = Value::Array(vec![nested]);
        }
        for value in [long_string, list, object, nested] {
            let compact = json::to_string_compact(&value);
            let start: String = compact.chars().take(MOST_QUOTED).collect();
            assert_eq!(quoted_value(&value), format!("{start}…"));
        }
    }

    #[test]
    fn a_value_of_millions_of_items_is_quoted_from_its_first_ones() {
        // 32 MB of values, whose JSON would be 2 MB.
        let huge = Value::Array(vec![Value::Int(7); 1_000_000]);
        let start: String = format!("[{}", "7,".repeat(40))
            .chars()
            .take(MOST_QUOTED)
            .collect();
        assert_eq!(quoted_value(&huge), format!("{start}…"));
        // Its strings are read no further than a quote shows.
        let long = Value::Object(vec![("k".repeat(1000), Value::String("v".repeat(1000)))]);
        assert_eq!(
            quoted_value(&long),
            format!("{{\"{}…", "k".repeat(MOST_QUOTED - 2))
        );
    }
}
