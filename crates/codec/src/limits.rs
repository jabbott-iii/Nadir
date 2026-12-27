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

//! Size limits that bound what a decoder will accept.

/// Upper bounds a decoder enforces on its input, so that a malformed or
/// hostile file cannot exhaust memory or the stack.
///
/// [`Limits::default`] gives the values the game uses at runtime. Tools may
/// raise them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// How deeply arrays and objects may nest in JSON and KBJ. A document
    /// that is only scalars has depth 0; `[[1]]` has depth 2.
    ///
    /// Parsing uses two stack frames per level, so keep this modest.
    pub max_depth: u32,
    /// The longest string, in bytes of UTF-8 after escapes are decoded.
    /// Applies to object keys as well, and to a CSV table's cells and the
    /// names of its columns, once their doubled quotes are single.
    pub max_string_bytes: usize,
    /// The most elements one array, or members one object, may have; the
    /// most pages, glyphs (its fallback glyph among them) or kerning pairs
    /// of a bitmap font, or `key=value` pairs on one of its lines; the most
    /// entries of a pack file; the most frames of all an Aseprite export's
    /// clips together; the most tiles of an LDtk tile set, or cells of an
    /// LDtk layer; and the most columns, or rows after the header, of a CSV
    /// table.
    pub max_entries: usize,
    /// The widest, or tallest, image a decoder accepts, in pixels.
    pub max_texture_dimension: u32,
    /// The most bytes a decoder may produce for one file. An image takes 4
    /// bytes a pixel, a WAV sound 4 bytes a sample (as `f32`), a QOA or KPCM
    /// sound 2 (as `i16`), and a zlib or DEFLATE stream and a KLZ stream the
    /// size they are decoded to; the resampler's output takes 4 bytes a
    /// sample.
    ///
    /// JSON and KBJ count the tree of values they build (ADR-0100): the
    /// size of a [`Value`](crate::json::Value), 32 bytes, for the top value
    /// and each item of an array; the size of a `(String, Value)`, 56
    /// bytes, for each member of an object; and the bytes of each string,
    /// keys included. A value takes 32 or more times the bytes it is read
    /// from in KBJ, so this is a tighter bound on a KBJ file than on its
    /// length.
    ///
    /// CSV counts the table it builds the same way: the size of a `String`,
    /// 24 bytes, for each cell and each column's name, the size of a
    /// [`Row`](crate::csv::Row), 32 bytes, for each row, and the bytes of
    /// each cell's and name's text.
    ///
    /// It bounds the output. A decoder may hold more while it works: the
    /// PNG decoder keeps the inflated image data beside the pixels, up to
    /// 2.25 times their size, and a copy of the compressed image data when
    /// it is split over several chunks; and JSON's, KBJ's and CSV's lists
    /// grow by doubling, so their buffers may hold as much again in spare
    /// room.
    ///
    /// It also bounds sizes that some readers are given: a pack file's table
    /// of contents and the stored size of each entry, and the payload of a
    /// save file.
    pub max_decoded_bytes: usize,
}

impl Default for Limits {
    /// Depth 64, strings of 1 MiB, 1,000,000 entries per array or object,
    /// images up to 8192 pixels wide and tall, and 256 MiB decoded from one
    /// file.
    fn default() -> Self {
        Self {
            max_depth: 64,
            max_string_bytes: 1024 * 1024,
            max_entries: 1_000_000,
            max_texture_dimension: 8192,
            max_decoded_bytes: 256 * 1024 * 1024,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_documented_runtime_limits() {
        let limits = Limits::default();
        assert_eq!(limits.max_depth, 64);
        assert_eq!(limits.max_string_bytes, 1_048_576);
        assert_eq!(limits.max_entries, 1_000_000);
        assert_eq!(limits.max_texture_dimension, 8192);
        assert_eq!(limits.max_decoded_bytes, 268_435_456);
        // The largest image fits exactly.
        assert_eq!(8192 * 8192 * 4, limits.max_decoded_bytes);
    }
}
