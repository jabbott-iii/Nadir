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

//! JSON (RFC 8259) with the JSONC extensions: `//` and `/* */` comments,
//! and a trailing comma after the last element of an array or object.
//!
//! [`parse`] reads text into a [`Value`] tree; [`to_string_compact`] and
//! [`to_string_pretty`] write one back as strict JSON.
//!
//! ```
//! use nadir_codec::Limits;
//! use nadir_codec::json::{self, Value};
//!
//! let text = r#"{
//!     // Window settings.
//!     "title": "Sandbox",
//!     "size": [480, 270,],
//! }"#;
//! let value = json::parse(text, Limits::default())?;
//! assert_eq!(value.get("title").and_then(Value::as_str), Some("Sandbox"));
//! assert_eq!(json::to_string_compact(&value), r#"{"title":"Sandbox","size":[480,270]}"#);
//! # Ok::<(), nadir_codec::CodecError>(())
//! ```
//!
//! What the parser accepts, beyond the grammar:
//!
//! - Any value at the top level, not only arrays and objects.
//! - A leading byte-order mark, which is skipped.
//! - Numbers written without a fraction or exponent become [`Value::Int`]
//!   when they fit an `i64`. Every other number becomes [`Value::Float`],
//!   and one too large for an `f64` is an error.
//!
//! What it rejects, although some parsers are lenient about it:
//!
//! - An object with the same key twice.
//! - A `\u` escape that is half of a surrogate pair.
//! - Raw control characters in strings, including tabs and newlines.
//! - `NaN`, `Infinity`, single quotes, unquoted keys, hex numbers, a
//!   leading `+`.
//!
//! Comments are not part of the value tree, so they are lost when a
//! document is parsed and written back.

mod parse;
mod write;

use std::fmt;
use std::ops::Range;

use crate::reading::quoted;

pub use parse::parse;
pub(crate) use parse::parse_spans;
pub use write::{to_string_compact, to_string_pretty};

/// A JSON value.
///
/// Objects keep their members in document order, in a `Vec`, so that a file
/// that is read and written back keeps its layout and output is
/// deterministic.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number written as an integer that fits an `i64`.
    Int(i64),
    /// Any other number. The parser never produces NaN or an infinity.
    Float(f64),
    /// A string.
    String(String),
    /// An array.
    Array(Vec<Value>),
    /// An object: `(key, value)` members in document order. The parser
    /// never produces two members with the same key.
    Object(Vec<(String, Value)>),
}

impl Value {
    /// Returns `true` for [`Value::Null`].
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Returns the boolean, if this is a [`Value::Bool`].
    pub fn as_bool(&self) -> Option<bool> {
        match *self {
            Self::Bool(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the integer, if this is a [`Value::Int`]. A [`Value::Float`]
    /// is never converted, even when it is a whole number.
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Int(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the number as an `f64`, if this is a [`Value::Float`] or a
    /// [`Value::Int`]. Integers beyond ±2⁵³ lose precision.
    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Self::Float(value) => Some(value),
            Self::Int(value) => Some(value as f64),
            _ => None,
        }
    }

    /// Returns the string, if this is a [`Value::String`].
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the elements, if this is a [`Value::Array`].
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Returns the members in document order, if this is a
    /// [`Value::Object`].
    pub fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Self::Object(members) => Some(members),
            _ => None,
        }
    }

    /// Returns the member named `key`, if this is a [`Value::Object`] that
    /// has one. The search is linear.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_object()?
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }
}

/// What is wrong with a piece of JSON text. See [`CodecError::Json`].
///
/// [`CodecError::Json`]: crate::CodecError::Json
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The text ended too soon.
    UnexpectedEnd {
        /// What should have come next.
        expected: &'static str,
    },
    /// A character that cannot appear at this point.
    UnexpectedCharacter {
        /// The character.
        found: char,
        /// What should have been there instead.
        expected: &'static str,
    },
    /// A word that looks like `null`, `true` or `false` but is not one.
    InvalidLiteral,
    /// A backslash in a string followed by something that is not an escape.
    InvalidEscape,
    /// A `\u` escape that is half of a surrogate pair without its partner.
    LoneSurrogate,
    /// A raw control character inside a string, such as a line break.
    ControlCharacter,
    /// A number with leading zeros, such as `007`.
    LeadingZero,
    /// A number too large to represent.
    NumberOutOfRange,
    /// An object has the same key twice.
    DuplicateKey {
        /// The repeated key.
        key: String,
    },
    /// Arrays and objects nest deeper than [`Limits::max_depth`].
    ///
    /// [`Limits::max_depth`]: crate::Limits::max_depth
    TooDeep {
        /// The limit that was exceeded.
        limit: u32,
    },
    /// A string is longer than [`Limits::max_string_bytes`].
    ///
    /// [`Limits::max_string_bytes`]: crate::Limits::max_string_bytes
    StringTooLong {
        /// The limit that was exceeded.
        limit: usize,
    },
    /// An array or object has more than [`Limits::max_entries`] entries.
    ///
    /// [`Limits::max_entries`]: crate::Limits::max_entries
    TooManyEntries {
        /// The limit that was exceeded.
        limit: usize,
    },
    /// The values read so far take more than [`Limits::max_decoded_bytes`],
    /// counted as [`Limits::max_decoded_bytes`] describes.
    ///
    /// [`Limits::max_decoded_bytes`]: crate::Limits::max_decoded_bytes
    TooLarge {
        /// The limit that was exceeded.
        limit: usize,
    },
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEnd { expected } => {
                write!(f, "the text ends where {expected} was expected")
            }
            Self::UnexpectedCharacter { found, expected } => {
                write!(f, "found {found:?} where {expected} was expected")
            }
            Self::InvalidLiteral => {
                f.write_str("unknown word; the only bare words are `null`, `true` and `false`")
            }
            Self::InvalidEscape => f.write_str("invalid escape sequence in a string"),
            Self::LoneSurrogate => f.write_str("a `\\u` escape is half of a surrogate pair"),
            Self::ControlCharacter => {
                f.write_str("control character in a string; write it as an escape such as `\\n`")
            }
            Self::LeadingZero => f.write_str("numbers cannot have leading zeros"),
            Self::NumberOutOfRange => f.write_str("the number is too large"),
            Self::DuplicateKey { key } => {
                write!(f, "the key {:?} appears twice in one object", quoted(key))
            }
            Self::TooDeep { limit } => write!(
                f,
                "arrays and objects nest deeper than the limit of {limit}"
            ),
            Self::StringTooLong { limit } => {
                write!(f, "a string is longer than the limit of {limit} bytes")
            }
            Self::TooManyEntries { limit } => write!(
                f,
                "an array or object has more than the limit of {limit} entries"
            ),
            Self::TooLarge { limit } => {
                write!(f, "the values take more than the limit of {limit} bytes")
            }
        }
    }
}

/// What a value takes in a tree, counted against
/// [`Limits::max_decoded_bytes`](crate::Limits::max_decoded_bytes): the
/// top value and each item of an array (ADR-0100).
pub(crate) const VALUE_BYTES: usize = size_of::<Value>();

/// What a member of an object takes in a tree, its key's bytes aside.
pub(crate) const MEMBER_BYTES: usize = size_of::<(String, Value)>();

/// Where a value is in the text it was parsed from ([`parse_spans`]), for
/// the LDtk writer, which writes an edit into the text as read
/// (ADR-0111).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    /// The byte offsets of its first character and of the byte after its
    /// last. Both are character boundaries of the text.
    pub(crate) range: Range<usize>,
    /// The spans of an array's items, or of an object's members' values,
    /// in order; empty for any other value.
    pub(crate) items: Vec<Span>,
}

/// The bytes of a tree counted so far, against a limit: the JSON parser,
/// and the KBJ decoder and encoder, count [`VALUE_BYTES`] for the top
/// value and each item of an array, [`MEMBER_BYTES`] for each member of an
/// object, and the bytes of each string, keys included. That is the size
/// of the tree's buffers at their exact lengths.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Budget {
    used: usize,
    limit: usize,
}

impl Budget {
    /// A budget of `limit` bytes, none used.
    pub(crate) fn new(limit: usize) -> Self {
        Self { used: 0, limit }
    }

    /// Counts `count` things of `size` bytes each, or returns `false` and
    /// counts nothing if they would take the total past the limit.
    pub(crate) fn take(&mut self, count: usize, size: usize) -> bool {
        match count
            .checked_mul(size)
            .and_then(|bytes| self.used.checked_add(bytes))
        {
            Some(total) if total <= self.limit => {
                self.used = total;
                true
            }
            _ => false,
        }
    }

    /// The bytes counted so far.
    pub(crate) fn used(&self) -> usize {
        self.used
    }

    /// The most bytes the budget counts.
    pub(crate) fn limit(&self) -> usize {
        self.limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        Value::Object(vec![
            ("name".to_string(), Value::String("slime".to_string())),
            ("hp".to_string(), Value::Int(12)),
            ("speed".to_string(), Value::Float(1.5)),
            ("boss".to_string(), Value::Bool(false)),
            ("drop".to_string(), Value::Null),
            (
                "tags".to_string(),
                Value::Array(vec![Value::Int(1), Value::Int(2)]),
            ),
        ])
    }

    #[test]
    fn accessors_return_only_the_matching_kind() {
        let value = sample();
        assert_eq!(value.get("name").and_then(Value::as_str), Some("slime"));
        assert_eq!(value.get("hp").and_then(Value::as_i64), Some(12));
        assert_eq!(value.get("speed").and_then(Value::as_f64), Some(1.5));
        assert_eq!(value.get("boss").and_then(Value::as_bool), Some(false));
        assert!(value.get("drop").is_some_and(Value::is_null));
        assert_eq!(
            value.get("tags").and_then(Value::as_array),
            Some(&[Value::Int(1), Value::Int(2)][..])
        );
        assert_eq!(value.as_object().map(<[_]>::len), Some(6));

        let name = value.get("name").expect("has a name");
        assert_eq!(name.as_i64(), None);
        assert_eq!(name.as_f64(), None);
        assert_eq!(name.as_bool(), None);
        assert_eq!(name.as_array(), None);
        assert_eq!(name.as_object(), None);
        assert!(!name.is_null());
        assert_eq!(Value::Int(1).as_str(), None);
    }

    #[test]
    fn numbers_convert_one_way_only() {
        assert_eq!(Value::Int(3).as_f64(), Some(3.0));
        assert_eq!(Value::Float(3.0).as_i64(), None);
    }

    #[test]
    fn get_finds_members_of_objects_only() {
        let value = sample();
        assert_eq!(value.get("missing"), None);
        assert_eq!(value.get("tags").and_then(|tags| tags.get("0")), None);
        assert_eq!(Value::Null.get("name"), None);
    }

    #[test]
    fn error_kinds_explain_themselves() {
        let cases = [
            (
                ErrorKind::UnexpectedEnd {
                    expected: "a value",
                },
                "the text ends where a value was expected",
            ),
            (
                ErrorKind::UnexpectedCharacter {
                    found: '}',
                    expected: "a value",
                },
                "found '}' where a value was expected",
            ),
            (
                ErrorKind::UnexpectedCharacter {
                    found: '\n',
                    expected: "`,` or `]`",
                },
                "found '\\n' where `,` or `]` was expected",
            ),
            (
                ErrorKind::DuplicateKey {
                    key: "hp".to_string(),
                },
                "the key \"hp\" appears twice in one object",
            ),
            (
                ErrorKind::TooDeep { limit: 64 },
                "arrays and objects nest deeper than the limit of 64",
            ),
            (
                ErrorKind::StringTooLong { limit: 8 },
                "a string is longer than the limit of 8 bytes",
            ),
            (
                ErrorKind::TooManyEntries { limit: 2 },
                "an array or object has more than the limit of 2 entries",
            ),
        ];
        for (kind, expected) in cases {
            assert_eq!(kind.to_string(), expected);
        }
        // The rest have fixed messages; they must at least not be empty.
        for kind in [
            ErrorKind::InvalidLiteral,
            ErrorKind::InvalidEscape,
            ErrorKind::LoneSurrogate,
            ErrorKind::ControlCharacter,
            ErrorKind::LeadingZero,
            ErrorKind::NumberOutOfRange,
        ] {
            assert!(!kind.to_string().is_empty());
        }
    }

    #[test]
    fn a_repeated_key_is_quoted_cut_short() {
        let long = "x".repeat(100_000);
        let short = format!("{}…", "x".repeat(64));
        assert_eq!(
            ErrorKind::DuplicateKey { key: long }.to_string(),
            format!("the key {short:?} appears twice in one object")
        );
    }
}
