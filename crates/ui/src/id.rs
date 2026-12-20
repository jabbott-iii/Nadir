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

//! Identity: a container's or a widget's id, the hash of its parent's id
//! and a key of its own, so that the same path of labels names the same
//! widget in every pass.

use core::fmt;
use std::hash::{Hash, Hasher};

use nadir_core::hash::FxLikeHasher;

/// A container's or a widget's identity: a 64-bit hash of its parent's id
/// and a key, such as its label.
///
/// The key is what keeps a widget the same widget from one pass to the
/// next, so a [`Layout`](crate::Layout) can give it back the size it had.
/// A label serves while it does not change. A row of a list, or a widget
/// whose text changes, such as a count, takes an explicit key that does
/// not: its index, or its item's own id.
///
/// The hash is nadir-core's [`FxLikeHasher`], which has no random seed, so
/// an id is the same in every run of a build and on every 64-bit target.
/// It may change with the engine's version, so keep ids out of saves and
/// other files. Two different paths may hash alike, as any 64-bit hash
/// may, but rarely.
///
/// ```
/// use nadir_ui::UiId;
///
/// let settings = UiId::ROOT.with("Settings");
/// let volume = settings.with("Volume");
/// assert_eq!(volume, UiId::ROOT.with("Settings").with("Volume"));
/// assert_ne!(volume, UiId::ROOT.with("Volume"), "another parent");
/// // A list's rows, by index: the third row of the cargo list.
/// let row = UiId::ROOT.with("Cargo").with(2_usize);
/// assert_ne!(row, UiId::ROOT.with("Cargo").with(3_usize));
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UiId(u64);

impl UiId {
    /// The parent of every container and widget opened with nothing open
    /// around it, and the root's focus scope.
    pub const ROOT: Self = Self(0x6e61_6469_725f_7569);

    /// The id of `key` under this one: a label, an index, or any other key
    /// that [`Hash`] hashes. A `&str` and a `String` of the same text hash
    /// alike; an integer does not hash as its text.
    #[must_use]
    pub fn with(self, key: impl Hash) -> Self {
        let mut hasher = FxLikeHasher::default();
        self.0.hash(&mut hasher);
        key.hash(&mut hasher);
        Self(hasher.finish())
    }
}

impl fmt::Debug for UiId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "UiId({:#018x})", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_its_path_of_keys() {
        let path = UiId::ROOT.with("Settings").with("Volume");
        assert_eq!(path, UiId::ROOT.with("Settings").with("Volume"));
        assert_eq!(
            UiId::ROOT.with("Volume"),
            UiId::ROOT.with(String::from("Volume")),
            "a str and a String of one text"
        );
        assert_ne!(path, UiId::ROOT.with("Volume"), "another parent");
        assert_ne!(
            path,
            UiId::ROOT.with("Settings").with("Music"),
            "another key"
        );
        assert_ne!(
            UiId::ROOT.with("a").with("b"),
            UiId::ROOT.with("b").with("a")
        );
    }

    #[test]
    fn explicit_keys_tell_rows_apart() {
        let list = UiId::ROOT.with("Cargo");
        let rows: Vec<UiId> = (0_usize..100).map(|index| list.with(index)).collect();
        for (index, row) in rows.iter().enumerate() {
            assert!(
                !rows[index + 1..].contains(row),
                "row {index} is like a later one"
            );
        }
        assert_ne!(
            list.with(1_usize),
            list.with("1"),
            "an index is not its text"
        );
    }

    #[test]
    fn ids_are_the_same_in_every_run() {
        // FxLikeHasher has no seed. These are its bits, worked out apart
        // from this crate: the root's word, then "Play" padded to a word
        // and the 0xff a str ends with; or the index 2 as a word.
        assert_eq!(UiId::ROOT.with("Play"), UiId(0x9c6d_8e9c_5ed7_1ec5));
        assert_eq!(UiId::ROOT.with(2_usize), UiId(0x510d_0317_c96e_56c3));
    }

    #[test]
    fn debug_shows_the_bits_in_hex() {
        assert_eq!(format!("{:?}", UiId(0xabc)), "UiId(0x0000000000000abc)");
    }
}
