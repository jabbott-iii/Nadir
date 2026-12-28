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

//! Data files: a game's own data, cooked from its `assets/data/`, as an
//! asset (`docs/subsystems/scene.md`, "Data files"; ADR-0138).
//!
//! The cook writes each table and each plain JSONC file below `data/` as
//! the same value in KBJ (nadir-codec's binary JSON), at `data/<path>.kbj`,
//! and checks a table by its schema. [`DataFile`] is such a file, loaded,
//! and [`DataFile::read`] makes the game's own reflected structs of it.

use nadir_assets::{Asset, AssetError, DecodeCtx, FinalizeCtx};
use nadir_codec::json::Value;
use nadir_codec::kbj;

use crate::{FromValue, ReflectContext, ReflectError};

/// A cooked data file, `data/<path>.kbj`: a table, or any other JSONC file
/// that the cook wrote as it was, for a game to read into structs of its
/// own with [`DataFile::read`].
///
/// A table is a list of its rows, each an object with a member for each
/// field that the row has, so it reads as a `Vec` of a struct with the
/// table's fields. A row leaves out a field that has no value, whose schema
/// says `"required": false`: the struct then keeps its default there, so
/// make such a field an `Option`.
///
/// ```
/// use std::error::Error;
///
/// use nadir_assets::{AssetServer, FinalizeCtx};
/// use nadir_scene::DataFile;
///
/// nadir_scene::reflect_struct! {
///     /// A row of `assets/data/guns.csv`.
///     #[derive(Clone, Debug, Default, PartialEq)]
///     pub struct GunRow {
///         pub id: String,
///         pub damage: f32,
///         /// The sound it fires with, if it has one.
///         pub sound: Option<String>,
///     }
/// }
///
/// /// Loads the guns, which the cook wrote to `data/guns.kbj`.
/// fn guns(server: &mut AssetServer) -> Result<Vec<GunRow>, Box<dyn Error>> {
///     let guns = server.load_now::<DataFile>("data/guns.kbj", &mut FinalizeCtx::new())?;
///     let guns = server.get(guns).ok_or("the guns did not load")?;
///     Ok(guns.read()?)
/// }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct DataFile {
    path: String,
    value: Value,
}

impl DataFile {
    /// Its asset's path, which errors name: `data/guns.kbj`.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// What it holds.
    ///
    /// Give it to [`FromValue::from_value`] with a [`ReflectContext`] of
    /// your own, instead of calling [`DataFile::read`], to see the warnings,
    /// or to read what needs more of the context, such as asset handles.
    pub fn value(&self) -> &Value {
        &self.value
    }

    /// Makes a `T` of all that it holds, such as a `Vec` of a table's rows.
    /// A field that `T` has not got is left out, with a warning in the log.
    ///
    /// # Errors
    ///
    /// [`ReflectError`] if a value does not fit its field. It names the
    /// file, then the place in it, whose rows are counted from 0: the
    /// second row's damage is
    /// ``data/guns.kbj: at `[1].damage`: expected a number, found a string``.
    pub fn read<T: FromValue>(&self) -> Result<T, ReflectError> {
        T::from_value(&self.value, &mut ReflectContext::new(&self.path))
    }
}

impl Asset for DataFile {
    type Decoded = Self;
    const EXTENSIONS: &'static [&'static str] = &["kbj"];

    fn decode(bytes: &[u8], ctx: &DecodeCtx<'_>) -> Result<Self, AssetError> {
        let value = kbj::decode(bytes, ctx.limits()).map_err(AssetError::Decode)?;
        let path = ctx.path().to_string();
        Ok(Self { path, value })
    }

    fn finalize(file: Self, _ctx: &mut FinalizeCtx<'_>) -> Result<Self, AssetError> {
        Ok(file)
    }
}
