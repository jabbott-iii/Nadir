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

//! Tables: a list of records in CSV, or in JSONC, checked against the
//! schema beside it, `<table>.schema.jsonc`, before it is written as KBJ.
//!
//! ```jsonc
//! // data/weapons.schema.jsonc, beside data/weapons.csv
//! {
//!   "id": "id",   // the field whose values name the rows
//!   "fields": {
//!     "id": { "type": "string" },
//!     "damage": { "type": "integer", "min": 0 },
//!     "range": { "type": "number", "default": 300 },
//!     "kind": { "type": "enum", "values": ["energy", "kinetic"] },
//!     "tags": { "type": "list", "of": { "type": "string" }, "default": [] },
//!     "projectile": { "type": "reference", "table": "projectiles", "required": false }
//!   }
//! }
//! ```
//!
//! [`schema`] reads a schema, and [`Table::read`] a table by it: each
//! value's type and range, and that no two rows have one id. A reference,
//! the id of a row of another table, waits for that table to be read:
//! [`Table::check_references`]. So two tables may refer to each other, and
//! a table to itself.
//!
//! Every error is a [`CookError`] that names the file, and in it the line
//! and the column of a CSV table, or the row and the field of a JSONC one,
//! whose values the JSON reader keeps no lines of.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use nadir_assets::AssetPath;
use nadir_codec::cook_report::Role;
use nadir_codec::json::{self, Value};
use nadir_codec::{Limits, csv};

use crate::scan::{self, Plan, Source};
use crate::{
    CookError, Inputs, PARTICLES, PREFABS, Read, UI_STYLES, config, folder, stem, take, utf8,
};

/// The most characters of a value or a name an error quotes, before `…`.
const MOST_QUOTED: usize = 64;

/// The most of an enum's values an error lists.
const MOST_LISTED: usize = 8;

/// The names of the types, as a schema's error lists them.
const TYPES: &str = "`number`, `integer`, `boolean`, `string`, `enum`, `list` or `reference`";

/// What a table's fields are, from its schema.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Schema {
    /// The field whose values name the rows, by its place in `fields`: a
    /// string that every row has. Nothing may refer to a table with none.
    id: Option<usize>,
    /// In the schema's order, which is the order of a record's members.
    fields: Vec<Field>,
}

/// A field: its name, the values it takes, and what a row without one has.
#[derive(Clone, Debug, PartialEq)]
struct Field {
    name: String,
    kind: Kind,
    missing: Missing,
}

/// The values a field takes.
#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// A number, within the range given, its ends included.
    Number { min: Option<f64>, max: Option<f64> },
    /// A whole number, within the range given, its ends included.
    Integer { min: Option<i64>, max: Option<i64> },
    /// `true` or `false`.
    Boolean,
    /// Any text.
    String,
    /// One of these.
    Enum(Vec<String>),
    /// Any number of values of one kind, which is not a list.
    List(Box<Kind>),
    /// The id of a row of the table whose job this is, `data/<path>`.
    Reference(String),
}

/// What becomes of a row that has no value for a field: an empty cell, or
/// no member.
#[derive(Clone, Debug, PartialEq)]
enum Missing {
    /// It is an error: the field is required.
    Refused,
    /// The record has no such member.
    LeftOut,
    /// It has this value.
    Default(Value),
}

/// `text` as an error quotes it: its first [`MOST_QUOTED`] characters, with
/// each control character, such as a cell's line break, as an escape.
pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::new();
    for (index, c) in text.chars().enumerate() {
        if index == MOST_QUOTED {
            out.push('…');
            break;
        }
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// A JSON value as an error quotes it, a string in its quotes.
fn shown(value: &Value) -> String {
    quoted(&json::to_string_compact(value))
}

/// An enum's values, as an error lists them.
fn listed(values: &[String]) -> String {
    let mut names: Vec<String> = values
        .iter()
        .take(MOST_LISTED)
        .map(|value| format!("`{}`", quoted(value)))
        .collect();
    if values.len() > MOST_LISTED {
        names.push(format!("{} more", values.len() - MOST_LISTED));
    }
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

/// Reads a schema: see the module's example.
///
/// # Errors
///
/// What is wrong with it, for [`CookError::Config`].
pub(crate) fn schema(bytes: &[u8]) -> Result<Schema, String> {
    let mut id = None;
    let mut members = Vec::new();
    for (key, value) in config::object(bytes)? {
        match (key.as_str(), value) {
            ("id", Value::String(name)) => id = Some(name),
            ("id", _) => return Err("`id` must be a string, the name of a field".to_string()),
            ("fields", Value::Object(fields)) => members = fields,
            ("fields", _) => return Err("`fields` must be an object".to_string()),
            (other, _) => {
                return Err(format!(
                    "`{}` is not a key of a schema: `id` or `fields`",
                    quoted(other)
                ));
            }
        }
    }
    if members.is_empty() {
        return Err("`fields` must name the table's fields, at least one".to_string());
    }
    let mut fields = Vec::with_capacity(members.len());
    for (name, value) in members {
        if name.is_empty() {
            return Err("a field's name is empty".to_string());
        }
        let (kind, missing) =
            field(value).map_err(|reason| format!("the field `{}`: {reason}", quoted(&name)))?;
        fields.push(Field {
            name,
            kind,
            missing,
        });
    }
    let id = match id {
        Some(id) => {
            let at = fields
                .iter()
                .position(|field| field.name == id)
                .ok_or_else(|| {
                    format!("`id` is `{}`, which `fields` does not name", quoted(&id))
                })?;
            if fields[at].kind != Kind::String || fields[at].missing != Missing::Refused {
                return Err(format!(
                    "the field `{}`: it is the table's `id`, so it must be a `string`, and required",
                    quoted(&id)
                ));
            }
            Some(at)
        }
        None => None,
    };
    Ok(Schema { id, fields })
}

/// Reads what a schema says of a field.
fn field(value: Value) -> Result<(Kind, Missing), String> {
    let Value::Object(members) = value else {
        return Err("it must be an object with a `type`".to_string());
    };
    let mut required = None;
    let mut default = None;
    let mut rest = Vec::with_capacity(members.len());
    for (key, value) in members {
        match key.as_str() {
            "required" => {
                required = Some(value.as_bool().ok_or("`required` must be true or false")?);
            }
            "default" => default = Some(value),
            _ => rest.push((key, value)),
        }
    }
    let kind = kind(rest, false)?;
    let missing = match (required, default) {
        (Some(true), Some(_)) => {
            return Err(
                "it has a `default`, which a row without it takes, so `required` cannot be true"
                    .to_string(),
            );
        }
        (_, Some(value)) => Missing::Default(
            kind.check(value, None)
                .map_err(|reason| format!("its `default`: {reason}"))?,
        ),
        (Some(false), None) => Missing::LeftOut,
        (Some(true) | None, None) => Missing::Refused,
    };
    Ok((kind, missing))
}

/// Reads a type and its keys, of a field, or of a list's items if `item`.
fn kind(members: Vec<(String, Value)>, item: bool) -> Result<Kind, String> {
    let name = members
        .iter()
        .find(|(key, _)| key == "type")
        .and_then(|(_, value)| value.as_str())
        .ok_or_else(|| format!("it must have a `type`: {TYPES}"))?
        .to_string();
    let keys: &[&str] = match name.as_str() {
        "number" | "integer" => &["min", "max"],
        "boolean" | "string" => &[],
        "enum" => &["values"],
        "list" if item => return Err("a list's items cannot be lists".to_string()),
        "list" => &["of"],
        "reference" => &["table"],
        other => return Err(format!("`{}` is not a type: {TYPES}", quoted(other))),
    };
    let mut given = BTreeMap::new();
    for (key, value) in members {
        if key == "type" {
            continue;
        }
        if !keys.contains(&key.as_str()) {
            return Err(format!("`{}` is not a key of a `{name}`", quoted(&key)));
        }
        given.insert(key, value);
    }
    match name.as_str() {
        "number" => {
            let end = |key: &str| match given.get(key) {
                Some(value) => match value.as_f64() {
                    Some(end) => Ok(Some(end)),
                    None => Err(format!("`{key}` must be a number")),
                },
                None => Ok(None),
            };
            let (min, max) = (end("min")?, end("max")?);
            in_order(min, max)?;
            Ok(Kind::Number { min, max })
        }
        "integer" => {
            let end = |key: &str| match given.get(key) {
                Some(value) => match value.as_i64() {
                    Some(end) => Ok(Some(end)),
                    None => Err(format!("`{key}` must be a whole number")),
                },
                None => Ok(None),
            };
            let (min, max) = (end("min")?, end("max")?);
            in_order(min, max)?;
            Ok(Kind::Integer { min, max })
        }
        "boolean" => Ok(Kind::Boolean),
        "string" => Ok(Kind::String),
        "enum" => values(given.remove("values")).map(Kind::Enum),
        "list" => match given.remove("of") {
            Some(Value::Object(members)) => kind(members, true)
                .map(|of| Kind::List(Box::new(of)))
                .map_err(|reason| format!("`of`: {reason}")),
            _ => Err("a `list` must have `of`, an object with its items' `type`".to_string()),
        },
        // The names above let nothing else through.
        _ => reference(given.get("table")).map(Kind::Reference),
    }
}

/// Checks that a range's ends are in order.
fn in_order<T: PartialOrd>(min: Option<T>, max: Option<T>) -> Result<(), String> {
    match (min, max) {
        (Some(min), Some(max)) if min > max => Err("`min` is more than `max`".to_string()),
        _ => Ok(()),
    }
}

/// An enum's values: strings, each there once.
fn values(value: Option<Value>) -> Result<Vec<String>, String> {
    let wrong = || "an `enum` must have `values`, a list of one or more strings".to_string();
    let Some(Value::Array(items)) = value else {
        return Err(wrong());
    };
    let mut seen = BTreeSet::new();
    let mut values = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::String(text) if text.is_empty() => {
                return Err("`values` holds an empty string, which an empty cell is".to_string());
            }
            Value::String(text) => {
                if !seen.insert(text.clone()) {
                    return Err(format!("`values` holds `{}` twice", quoted(&text)));
                }
                values.push(text);
            }
            _ => return Err(wrong()),
        }
    }
    if values.is_empty() {
        return Err(wrong());
    }
    Ok(values)
}

/// The job of the table a reference names, `data/<path>`.
fn reference(table: Option<&Value>) -> Result<String, String> {
    let table = table.and_then(Value::as_str).ok_or(
        "a `reference` must have a `table`, a table's path below `data/` without its extension",
    )?;
    let job = format!("{}{table}", scan::DATA_FOLDER);
    if AssetPath::new(&job).is_ok_and(|path| path.as_str() == job) {
        Ok(job)
    } else {
        Err(format!(
            "its table `{}` must be a path below `data/`, in lowercase",
            quoted(table)
        ))
    }
}

/// Checks that `number`, which an error quotes as `quote` gives it, is
/// within a range.
fn in_range<T: PartialOrd + std::fmt::Display>(
    number: T,
    quote: impl Fn() -> String,
    min: Option<T>,
    max: Option<T>,
) -> Result<(), String> {
    match (min, max) {
        (Some(min), _) if number < min => {
            Err(format!("`{}` is less than the `min`, {min}", quote()))
        }
        (_, Some(max)) if number > max => {
            Err(format!("`{}` is more than the `max`, {max}", quote()))
        }
        _ => Ok(()),
    }
}

impl Kind {
    /// The value of a cell's `text`, which is not empty, if it is of this
    /// kind.
    fn cell(&self, text: &str) -> Result<Value, String> {
        let value = match self {
            // JSON's numbers, by the JSON reader, whose comments and spaces
            // a cell cannot have.
            Kind::Number { .. } | Kind::Integer { .. } => text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || b"+-.eE".contains(&byte))
                .then(|| json::parse(text, Limits::default()).ok())
                .flatten()
                .ok_or_else(|| self.refusal(&quoted(text)))?,
            // Spreadsheets write them in capitals.
            Kind::Boolean => match text {
                "true" | "TRUE" => Value::Bool(true),
                "false" | "FALSE" => Value::Bool(false),
                _ => return Err(self.refusal(&quoted(text))),
            },
            Kind::String | Kind::Enum(_) | Kind::Reference(_) => Value::String(text.to_string()),
            Kind::List(of) => {
                let items = text.split(',').enumerate().map(|(index, item)| {
                    let item = item.trim_matches(' ');
                    if item.is_empty() {
                        return Err(format!("item {} of the list is empty", index + 1));
                    }
                    of.cell(item)
                        .map_err(|reason| format!("item {}: {reason}", index + 1))
                });
                return Ok(Value::Array(items.collect::<Result<_, _>>()?));
            }
        };
        self.check(value, Some(text))
    }

    /// `value`, if it is of this kind. An error quotes it as `written`, a
    /// cell's text, or else as JSON. That a reference is an id of its table
    /// is [`Table::check_references`]'s to check.
    fn check(&self, value: Value, written: Option<&str>) -> Result<Value, String> {
        let quote = || written.map_or_else(|| shown(&value), quoted);
        match self {
            Kind::Number { min, max } => match value.as_f64() {
                Some(number) => in_range(number, quote, *min, *max)?,
                None => return Err(self.refusal(&quote())),
            },
            Kind::Integer { min, max } => match value.as_i64() {
                Some(number) => in_range(number, quote, *min, *max)?,
                None => return Err(self.refusal(&quote())),
            },
            Kind::Boolean => {
                if value.as_bool().is_none() {
                    return Err(self.refusal(&quote()));
                }
            }
            Kind::String | Kind::Reference(_) => {
                if value.as_str().is_none() {
                    return Err(self.refusal(&quote()));
                }
            }
            Kind::Enum(values) => {
                if !values.iter().any(|one| value.as_str() == Some(one)) {
                    return Err(self.refusal(&quote()));
                }
            }
            Kind::List(of) => {
                let Value::Array(items) = value else {
                    return Err(self.refusal(&quote()));
                };
                let items = items.into_iter().enumerate().map(|(index, item)| {
                    of.check(item, None)
                        .map_err(|reason| format!("item {}: {reason}", index + 1))
                });
                return Ok(Value::Array(items.collect::<Result<_, _>>()?));
            }
        }
        Ok(value)
    }

    /// Why a value, quoted as `text`, is not of this kind.
    fn refusal(&self, text: &str) -> String {
        match self {
            Kind::Number { .. } => format!("`{text}` is not a number"),
            Kind::Integer { .. } => {
                format!("`{text}` is not a whole number that fits in 64 bits")
            }
            Kind::Boolean => format!("`{text}` is not `true` or `false`"),
            Kind::String => format!("`{text}` is not a string"),
            Kind::Enum(values) => format!("`{text}` is not {}", listed(values)),
            Kind::List(_) => format!("`{text}` is not a list"),
            Kind::Reference(_) => format!("`{text}` is not an id, which is a string"),
        }
    }

    /// The job of the table that this refers to, itself or by its items.
    fn table(&self) -> Option<&str> {
        match self {
            Kind::Reference(table) => Some(table),
            Kind::List(of) => of.table(),
            _ => None,
        }
    }
}

/// The ids that `value`, of a kind that refers to a table, holds.
fn ids_of(value: &Value) -> impl Iterator<Item = &str> {
    std::slice::from_ref(value)
        .iter()
        .chain(value.as_array().unwrap_or_default())
        .filter_map(Value::as_str)
}

/// The bytes that `value` takes in memory beyond a `Value`'s own size, as
/// the KBJ reader counts them against its limit.
fn held(value: &Value) -> usize {
    match value {
        Value::String(text) => text.len(),
        Value::Array(items) => items
            .iter()
            .map(|item| size_of::<Value>().saturating_add(held(item)))
            .fold(0, usize::saturating_add),
        _ => 0,
    }
}

impl Schema {
    /// The jobs of the tables its fields refer to, each with a field that
    /// does.
    pub(crate) fn references(&self) -> impl Iterator<Item = (&str, &str)> {
        self.fields
            .iter()
            .filter_map(|field| Some((field.name.as_str(), field.kind.table()?)))
    }

    /// Whether its table's rows have ids, which other tables may refer to.
    pub(crate) fn has_id(&self) -> bool {
        self.id.is_some()
    }

    /// Checks that `rows` records of this schema fit in the memory the game
    /// may take for one file, each with every field, before any is made: a
    /// long default would take its length again for each row.
    fn fits(&self, rows: usize, limits: Limits) -> Result<(), String> {
        let record = self
            .fields
            .iter()
            .map(|field| {
                let default = match &field.missing {
                    Missing::Default(value) => held(value),
                    Missing::Refused | Missing::LeftOut => 0,
                };
                size_of::<(String, Value)>()
                    .saturating_add(field.name.len())
                    .saturating_add(default)
            })
            .fold(size_of::<Value>(), usize::saturating_add);
        if rows.saturating_mul(record) > limits.max_decoded_bytes {
            return Err(format!(
                "its {rows} rows of {} fields would take more than the {} MiB a game reads of a file",
                self.fields.len(),
                limits.max_decoded_bytes >> 20
            ));
        }
        Ok(())
    }
}

/// How a table is written, and so how an error names a place in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Csv,
    Jsonc,
}

impl Format {
    /// The place of the row at `at`.
    fn row(self, at: u32) -> String {
        match self {
            Self::Csv => format!("line {at}"),
            Self::Jsonc => format!("row {at}"),
        }
    }

    /// The place of the value of `field` in the row at `at`.
    fn value(self, at: u32, field: &str) -> String {
        let what = match self {
            Self::Csv => "column",
            Self::Jsonc => "field",
        };
        format!("{}, {what} `{}`", self.row(at), quoted(field))
    }
}

/// A row, checked.
#[derive(Clone, Debug, PartialEq)]
struct Record {
    /// The line it starts on in a CSV file, or its place in a JSONC list,
    /// each from 1.
    at: u32,
    /// Its value for each field of the schema.
    values: Vec<Option<Value>>,
}

/// A table read by its schema, and checked but for its references.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Table {
    format: Format,
    records: Vec<Record>,
    /// Each row's id, with where it is, if the schema has one.
    ids: BTreeMap<String, u32>,
}

/// An error in `file`.
fn wrong(file: &Source, reason: String) -> CookError {
    CookError::Config {
        path: file.found.clone(),
        reason,
    }
}

impl Table {
    /// Reads the table `file`, whose `bytes` are CSV if its name says so,
    /// and otherwise JSONC, by `schema`.
    ///
    /// # Errors
    ///
    /// [`CookError::Decode`] for a file that is not CSV or JSONC;
    /// [`CookError::Config`] for one that is not UTF-8, for a table that is
    /// not as its schema says, or too large, and for two rows of one id.
    pub(crate) fn read(file: &Source, bytes: &[u8], schema: &Schema) -> Result<Self, CookError> {
        let text = utf8(bytes, file)?;
        let decode = |error| CookError::Decode {
            path: file.path.clone(),
            error,
        };
        let limits = Limits::default();
        let (format, records) = if file.path.ends_with(scan::TABLE) {
            let table = csv::parse(text, limits).map_err(decode)?;
            (Format::Csv, from_csv(table, schema, limits))
        } else {
            let value = json::parse(text, limits).map_err(decode)?;
            (Format::Jsonc, from_json(value, schema, limits))
        };
        let records = records.map_err(|reason| wrong(file, reason))?;
        let mut ids = BTreeMap::new();
        if let Some(at) = schema.id {
            let name = &schema.fields[at].name;
            for record in &records {
                // Every row has one: the schema requires it.
                let id = record.values[at].as_ref().and_then(Value::as_str);
                let id = id.unwrap_or_default();
                let place = format.value(record.at, name);
                if id.is_empty() {
                    return Err(wrong(file, format!("{place}: the id is empty")));
                }
                if let Some(first) = ids.insert(id.to_string(), record.at) {
                    return Err(wrong(
                        file,
                        format!(
                            "{place}: the id `{}` is the one of {} too",
                            quoted(id),
                            format.row(first)
                        ),
                    ));
                }
            }
        }
        Ok(Self {
            format,
            records,
            ids,
        })
    }

    /// Checks that every reference of this table, `file`, read by `schema`,
    /// of `schema_file`, is an id of the table it refers to. `tables` gives
    /// each of those, by its job, with its file.
    ///
    /// # Errors
    ///
    /// [`CookError::Config`] for the first that is not: a default, in
    /// `schema_file`, or then a row's, in `file`.
    pub(crate) fn check_references<'t>(
        &self,
        file: &Source,
        (schema_file, schema): (&Source, &Schema),
        tables: impl Fn(&str) -> (&'t Source, &'t Table),
    ) -> Result<(), CookError> {
        let mut fields = Vec::new();
        for (at, field) in schema.fields.iter().enumerate() {
            if let Some((other, table)) = field.kind.table().map(&tables) {
                fields.push((at, field, other, table));
            }
        }
        let unknown = |value: &Value, other: &Source, table: &Table| {
            ids_of(value)
                .find(|id| !table.ids.contains_key(*id))
                .map(|id| format!("`{}` is not an id of `{}`", quoted(id), other.found))
        };
        for &(_, field, other, table) in &fields {
            if let Missing::Default(value) = &field.missing
                && let Some(reason) = unknown(value, other, table)
            {
                let name = quoted(&field.name);
                return Err(wrong(
                    schema_file,
                    format!("the field `{name}`: its `default`: {reason}"),
                ));
            }
        }
        for record in &self.records {
            for &(at, field, other, table) in &fields {
                if let Some(value) = &record.values[at]
                    && let Some(reason) = unknown(value, other, table)
                {
                    let place = self.format.value(record.at, &field.name);
                    return Err(wrong(file, format!("{place}: {reason}")));
                }
            }
        }
        Ok(())
    }

    /// The table as the game reads it: a list of its records, each an
    /// object of the fields it has, in the order of `schema`. It takes the
    /// records out; the ids stay, for the tables that refer to this one.
    pub(crate) fn take_records(&mut self, schema: &Schema) -> Value {
        let records = std::mem::take(&mut self.records).into_iter();
        Value::Array(
            records
                .map(|record| {
                    let members = schema.fields.iter().zip(record.values);
                    Value::Object(
                        members
                            .filter_map(|(field, value)| Some((field.name.clone(), value?)))
                            .collect(),
                    )
                })
                .collect(),
        )
    }
}

/// The record at `at` of `values`, with what `schema` gives a row for each
/// one it has not. An error is at `place`.
fn record(
    at: u32,
    mut values: Vec<Option<Value>>,
    schema: &Schema,
    format: Format,
) -> Result<Record, String> {
    for (field, value) in schema.fields.iter().zip(&mut values) {
        if value.is_none() {
            match &field.missing {
                Missing::Refused => {
                    return Err(format!(
                        "{}: it has no value, which the schema requires",
                        format.value(at, &field.name)
                    ));
                }
                Missing::LeftOut => {}
                Missing::Default(default) => *value = Some(default.clone()),
            }
        }
    }
    Ok(Record { at, values })
}

/// The records of a CSV table, or why it is not as `schema` says.
fn from_csv(table: csv::Table, schema: &Schema, limits: Limits) -> Result<Vec<Record>, String> {
    let known: BTreeMap<&str, usize> = schema
        .fields
        .iter()
        .enumerate()
        .map(|(at, field)| (field.name.as_str(), at))
        .collect();
    // The field of each column.
    let mut columns = Vec::with_capacity(table.columns.len());
    let mut seen = BTreeSet::new();
    for (index, name) in table.columns.iter().enumerate() {
        if name.is_empty() {
            return Err(format!("line 1: column {} has no name", index + 1));
        }
        let Some(&at) = known.get(name.as_str()) else {
            return Err(format!(
                "line 1: the column `{}` is not a field of its schema",
                quoted(name)
            ));
        };
        if !seen.insert(at) {
            return Err(format!(
                "line 1: the column `{}` is there twice",
                quoted(name)
            ));
        }
        columns.push(at);
    }
    for (at, field) in schema.fields.iter().enumerate() {
        if field.missing == Missing::Refused && !seen.contains(&at) {
            return Err(format!(
                "line 1: there is no column `{}`, which the schema requires",
                quoted(&field.name)
            ));
        }
    }
    schema.fits(table.rows.len(), limits)?;
    let mut records = Vec::with_capacity(table.rows.len());
    for row in table.rows {
        let mut values = vec![None; schema.fields.len()];
        // A row has a cell for each column: the reader checked.
        for (&at, cell) in columns.iter().zip(&row.cells) {
            if !cell.is_empty() {
                let field = &schema.fields[at];
                let value = field.kind.cell(cell).map_err(|reason| {
                    format!("{}: {reason}", Format::Csv.value(row.line, &field.name))
                })?;
                values[at] = Some(value);
            }
        }
        records.push(record(row.line, values, schema, Format::Csv)?);
    }
    Ok(records)
}

/// The records of a JSONC table, or why it is not as `schema` says.
fn from_json(value: Value, schema: &Schema, limits: Limits) -> Result<Vec<Record>, String> {
    let Value::Array(rows) = value else {
        return Err("it has a schema, so it must be a list of records".to_string());
    };
    let known: BTreeMap<&str, usize> = schema
        .fields
        .iter()
        .enumerate()
        .map(|(at, field)| (field.name.as_str(), at))
        .collect();
    schema.fits(rows.len(), limits)?;
    let mut records = Vec::with_capacity(rows.len());
    for (index, row) in rows.into_iter().enumerate() {
        // The reader's limit on a list's items is far below a `u32`'s.
        let at = u32::try_from(index + 1).unwrap_or(u32::MAX);
        let Value::Object(members) = row else {
            return Err(format!("{}: it is not an object", Format::Jsonc.row(at)));
        };
        let mut values = vec![None; schema.fields.len()];
        // No name is there twice: the reader refuses that.
        for (name, value) in members {
            let Some(&field) = known.get(name.as_str()) else {
                return Err(format!(
                    "{}: `{}` is not a field of its schema",
                    Format::Jsonc.row(at),
                    quoted(&name)
                ));
            };
            let value = schema.fields[field]
                .kind
                .check(value, None)
                .map_err(|reason| format!("{}: {reason}", Format::Jsonc.value(at, &name)))?;
            values[field] = Some(value);
        }
        records.push(record(at, values, schema, Format::Jsonc)?);
    }
    Ok(records)
}

/// A table's job: its file, and what its schema says.
struct TableJob<'p> {
    file: &'p Source,
    schema_file: &'p Source,
    schema: Schema,
}

/// The tables of a source folder, by their jobs' names, `data/<path>`, and
/// what the jobs cooked so far read of them.
pub(crate) struct Tables<'p> {
    jobs: BTreeMap<String, TableJob<'p>>,
    /// Each table once a job needed it, its own or one that refers to it.
    read: BTreeMap<String, Table>,
}

impl<'p> Tables<'p> {
    /// Reads the tables of `plan`, below `source`, and their schemas into
    /// `reads`, and checks what the schemas say: a job's own cooking checks
    /// the tables themselves.
    ///
    /// # Errors
    ///
    /// [`CookError::Io`] for a file that cannot be read;
    /// [`CookError::Config`] for a table in a folder whose files are not
    /// tables, for a schema that is not one, and for a reference to a table
    /// that is not there, or whose rows have no id.
    pub(crate) fn of(
        plan: &'p Plan,
        source: &Path,
        reads: &mut BTreeMap<String, Read>,
    ) -> Result<Self, CookError> {
        let mut jobs = BTreeMap::new();
        for (file, schema_file) in &plan.tables {
            let others = [
                (
                    PREFABS,
                    "prefabs",
                    folder(&file.path) == PREFABS.trim_end_matches('/'),
                ),
                (
                    PARTICLES,
                    "particle emitters",
                    file.path.starts_with(PARTICLES),
                ),
                (UI_STYLES, "UI styles", file.path.starts_with(UI_STYLES)),
            ];
            if let Some((folder, files, _)) = others.iter().find(|(.., here)| *here) {
                return Err(wrong(
                    file,
                    format!("a table cannot be in `{folder}`, whose files are {files}"),
                ));
            }
            take(source, reads, file)?;
            let bytes = &take(source, reads, schema_file)?.bytes;
            let schema = schema(bytes).map_err(|reason| wrong(schema_file, reason))?;
            jobs.insert(
                stem(&file.path).to_string(),
                TableJob {
                    file,
                    schema_file,
                    schema,
                },
            );
        }
        for table in jobs.values() {
            for (field, other) in table.schema.references() {
                let name = other.strip_prefix(scan::DATA_FOLDER).unwrap_or(other);
                let reason = match jobs.get(other) {
                    Some(other) if other.schema.has_id() => continue,
                    Some(_) => "has no `id` in its schema, so nothing can refer to its rows",
                    None => "is not there, or has no schema",
                };
                return Err(wrong(
                    table.schema_file,
                    format!(
                        "the field `{}`: its table `{}` {reason}",
                        quoted(field),
                        quoted(name)
                    ),
                ));
            }
        }
        Ok(Self {
            jobs,
            read: BTreeMap::new(),
        })
    }

    /// Whether the data file whose job is `job` is a table.
    pub(crate) fn has(&self, job: &str) -> bool {
        self.jobs.contains_key(job)
    }

    /// Each table's job, with its file, in the jobs' order.
    pub(crate) fn files(&self) -> impl Iterator<Item = (&str, &'p Source)> {
        self.jobs
            .iter()
            .map(|(job, table)| (job.as_str(), table.file))
    }

    /// What the job of the table `job` reads: the table and its schema, and
    /// those of each table it refers to, so that the cache has a table
    /// checked again when one it refers to changes. Only the table itself
    /// is the job's data: each of the others is settings to it.
    pub(crate) fn inputs(&self, job: &str, reads: &BTreeMap<String, Read>) -> Inputs {
        let mut inputs = Inputs::default();
        let mut add = |file: &Source, role| inputs.add(file, reads[&file.path].hash, role);
        let table = &self.jobs[job];
        for (_, other) in table.schema.references() {
            let other = &self.jobs[other];
            add(other.file, Role::Sidecar);
            add(other.schema_file, Role::Sidecar);
        }
        // Last, as a table may refer to itself.
        add(table.schema_file, Role::Sidecar);
        add(table.file, Role::Data);
        inputs
    }

    /// The records of the table `job`, checked with its references, as the
    /// game reads them. It gives each table's records once.
    ///
    /// # Errors
    ///
    /// Those of [`Table::read`], for it or a table it refers to, and of
    /// [`Table::check_references`].
    pub(crate) fn cook(
        &mut self,
        job: &str,
        reads: &BTreeMap<String, Read>,
    ) -> Result<Value, CookError> {
        let table = &self.jobs[job];
        let others = table.schema.references().map(|(_, other)| other);
        for name in std::iter::once(job).chain(others) {
            if !self.read.contains_key(name) {
                let other = &self.jobs[name];
                let read = Table::read(other.file, &reads[&other.file.path].bytes, &other.schema)?;
                self.read.insert(name.to_string(), read);
            }
        }
        self.read[job].check_references(
            table.file,
            (table.schema_file, &table.schema),
            |other| (self.jobs[other].file, &self.read[other]),
        )?;
        let read = self.read.get_mut(job).expect("it was read above");
        Ok(read.take_records(&table.schema))
    }
}

#[cfg(test)]
mod tests {
    use nadir_core::rng::Pcg32;

    use super::*;

    /// The module's example.
    const WEAPONS: &str = r#"{
  "id": "id",   // the field whose values name the rows
  "fields": {
    "id": { "type": "string" },
    "damage": { "type": "integer", "min": 0 },
    "range": { "type": "number", "default": 300 },
    "kind": { "type": "enum", "values": ["energy", "kinetic"] },
    "tags": { "type": "list", "of": { "type": "string" }, "default": [] },
    "projectile": { "type": "reference", "table": "projectiles", "required": false }
  }
}"#;

    fn source(found: &str) -> Source {
        Source {
            found: found.to_string(),
            path: found.to_ascii_lowercase(),
        }
    }

    fn json(text: &str) -> Value {
        json::parse(text, Limits::default()).expect("JSON")
    }

    fn read_schema(text: &str) -> Schema {
        schema(text.as_bytes()).expect("a schema")
    }

    /// A schema of the one field `x`, which `text` describes.
    fn one(text: &str) -> String {
        format!(r#"{{ "fields": {{ "x": {text} }} }}"#)
    }

    /// The records of the table `text`, in the file `name`.
    fn records(name: &str, text: &str, schema: &str) -> Result<Value, CookError> {
        let schema = read_schema(schema);
        Table::read(&source(name), text.as_bytes(), &schema)
            .map(|mut table| table.take_records(&schema))
    }

    /// Why the table `text`, in the file `name`, is refused.
    fn refused(name: &str, text: &str, schema: &str) -> String {
        match records(name, text, schema) {
            Err(CookError::Config { path, reason }) => {
                assert_eq!(path, name, "the file the error names");
                reason
            }
            other => panic!("{text:?} gave {other:?}"),
        }
    }

    #[test]
    fn a_schema_gives_its_fields_in_order_with_their_types() {
        let field = |name: &str, kind, missing| Field {
            name: name.to_string(),
            kind,
            missing,
        };
        assert_eq!(
            read_schema(WEAPONS),
            Schema {
                id: Some(0),
                fields: vec![
                    field("id", Kind::String, Missing::Refused),
                    field(
                        "damage",
                        Kind::Integer {
                            min: Some(0),
                            max: None
                        },
                        Missing::Refused
                    ),
                    field(
                        "range",
                        Kind::Number {
                            min: None,
                            max: None
                        },
                        Missing::Default(Value::Int(300))
                    ),
                    field(
                        "kind",
                        Kind::Enum(vec!["energy".to_string(), "kinetic".to_string()]),
                        Missing::Refused
                    ),
                    field(
                        "tags",
                        Kind::List(Box::new(Kind::String)),
                        Missing::Default(Value::Array(Vec::new()))
                    ),
                    field(
                        "projectile",
                        Kind::Reference("data/projectiles".to_string()),
                        Missing::LeftOut
                    ),
                ],
            }
        );
        // `required` may say what is so without it.
        assert_eq!(
            read_schema(&one(r#"{ "type": "boolean", "required": true }"#)).fields[0].missing,
            Missing::Refused
        );
        assert_eq!(
            read_schema(&one(
                r#"{ "type": "boolean", "required": false, "default": true }"#
            ))
            .fields[0]
                .missing,
            Missing::Default(Value::Bool(true))
        );
        // A range of one number.
        for (kind, one_number) in [
            (
                "integer",
                Kind::Integer {
                    min: Some(2),
                    max: Some(2),
                },
            ),
            (
                "number",
                Kind::Number {
                    min: Some(2.0),
                    max: Some(2.0),
                },
            ),
        ] {
            let text = one(&format!(r#"{{ "type": "{kind}", "min": 2, "max": 2 }}"#));
            assert_eq!(read_schema(&text).fields[0].kind, one_number);
        }
    }

    #[test]
    fn a_schema_that_is_not_one_says_why() {
        const TYPE_LIST: &str =
            "`number`, `integer`, `boolean`, `string`, `enum`, `list` or `reference`";
        for (text, reason) in [
            ("[]", "it is not an object"),
            (
                r#"{ "id": 1, "fields": { "x": { "type": "string" } } }"#,
                "`id` must be a string, the name of a field",
            ),
            (r#"{ "fields": ["x"] }"#, "`fields` must be an object"),
            (
                r#"{ "columns": {} }"#,
                "`columns` is not a key of a schema: `id` or `fields`",
            ),
            ("{}", "`fields` must name the table's fields, at least one"),
            (
                r#"{ "fields": {} }"#,
                "`fields` must name the table's fields, at least one",
            ),
            (
                r#"{ "fields": { "": { "type": "string" } } }"#,
                "a field's name is empty",
            ),
            (
                r#"{ "id": "name", "fields": { "x": { "type": "string" } } }"#,
                "`id` is `name`, which `fields` does not name",
            ),
            (
                r#"{ "id": "x", "fields": { "x": { "type": "integer" } } }"#,
                "the field `x`: it is the table's `id`, so it must be a `string`, and required",
            ),
            (
                r#"{ "id": "x", "fields": { "x": { "type": "string", "required": false } } }"#,
                "the field `x`: it is the table's `id`, so it must be a `string`, and required",
            ),
            (
                r#"{ "id": "x", "fields": { "x": { "type": "string", "default": "a" } } }"#,
                "the field `x`: it is the table's `id`, so it must be a `string`, and required",
            ),
        ] {
            assert_eq!(schema(text.as_bytes()), Err(reason.to_string()), "{text}");
        }
        for (field, reason) in [
            (r#""string""#, "it must be an object with a `type`".to_string()),
            ("{}", format!("it must have a `type`: {TYPE_LIST}")),
            (r#"{ "type": 1 }"#, format!("it must have a `type`: {TYPE_LIST}")),
            (
                r#"{ "type": "float" }"#,
                format!("`float` is not a type: {TYPE_LIST}"),
            ),
            (
                r#"{ "type": "string", "required": "no" }"#,
                "`required` must be true or false".to_string(),
            ),
            (
                r#"{ "type": "string", "required": true, "default": "a" }"#,
                "it has a `default`, which a row without it takes, so `required` cannot be true"
                    .to_string(),
            ),
            (
                r#"{ "type": "string", "min": 1 }"#,
                "`min` is not a key of a `string`".to_string(),
            ),
            (
                r#"{ "type": "boolean", "values": [] }"#,
                "`values` is not a key of a `boolean`".to_string(),
            ),
            (
                r#"{ "type": "number", "of": {} }"#,
                "`of` is not a key of a `number`".to_string(),
            ),
            (
                r#"{ "type": "number", "min": "0" }"#,
                "`min` must be a number".to_string(),
            ),
            (
                r#"{ "type": "number", "max": null }"#,
                "`max` must be a number".to_string(),
            ),
            (
                r#"{ "type": "number", "min": 1.5, "max": 1 }"#,
                "`min` is more than `max`".to_string(),
            ),
            (
                r#"{ "type": "integer", "min": 0.5 }"#,
                "`min` must be a whole number".to_string(),
            ),
            (
                r#"{ "type": "integer", "max": 1.0 }"#,
                "`max` must be a whole number".to_string(),
            ),
            (
                r#"{ "type": "integer", "min": 2, "max": 1 }"#,
                "`min` is more than `max`".to_string(),
            ),
            (
                r#"{ "type": "enum" }"#,
                "an `enum` must have `values`, a list of one or more strings".to_string(),
            ),
            (
                r#"{ "type": "enum", "values": [] }"#,
                "an `enum` must have `values`, a list of one or more strings".to_string(),
            ),
            (
                r#"{ "type": "enum", "values": ["a", 1] }"#,
                "an `enum` must have `values`, a list of one or more strings".to_string(),
            ),
            (
                r#"{ "type": "enum", "values": ["a", ""] }"#,
                "`values` holds an empty string, which an empty cell is".to_string(),
            ),
            (
                r#"{ "type": "enum", "values": ["a", "b", "a"] }"#,
                "`values` holds `a` twice".to_string(),
            ),
            (
                r#"{ "type": "list" }"#,
                "a `list` must have `of`, an object with its items' `type`".to_string(),
            ),
            (
                r#"{ "type": "list", "of": "string" }"#,
                "a `list` must have `of`, an object with its items' `type`".to_string(),
            ),
            (
                r#"{ "type": "list", "of": { "type": "list", "of": { "type": "string" } } }"#,
                "`of`: a list's items cannot be lists".to_string(),
            ),
            (
                r#"{ "type": "list", "of": { "type": "string", "default": "a" } }"#,
                "`of`: `default` is not a key of a `string`".to_string(),
            ),
            (
                r#"{ "type": "reference" }"#,
                "a `reference` must have a `table`, a table's path below `data/` without its extension"
                    .to_string(),
            ),
            (
                r#"{ "type": "reference", "table": ["a"] }"#,
                "a `reference` must have a `table`, a table's path below `data/` without its extension"
                    .to_string(),
            ),
            (
                r#"{ "type": "reference", "table": "../secret" }"#,
                "its table `../secret` must be a path below `data/`, in lowercase".to_string(),
            ),
            (
                r#"{ "type": "reference", "table": "Hulls" }"#,
                "its table `Hulls` must be a path below `data/`, in lowercase".to_string(),
            ),
            (
                r#"{ "type": "integer", "min": 5, "default": 4 }"#,
                "its `default`: `4` is less than the `min`, 5".to_string(),
            ),
            (
                r#"{ "type": "list", "of": { "type": "boolean" }, "default": [true, 1] }"#,
                "its `default`: item 2: `1` is not `true` or `false`".to_string(),
            ),
        ] {
            assert_eq!(
                schema(one(field).as_bytes()),
                Err(format!("the field `x`: {reason}")),
                "{field}"
            );
        }
        assert_eq!(schema(b"\xff{}"), Err("it is not UTF-8".to_string()));
        assert!(
            schema(b"{ \"id\" 1 }").is_err_and(|reason| reason.starts_with("JSON error at line 1"))
        );
    }

    #[test]
    fn a_csv_table_makes_a_record_of_each_row_by_its_schema() {
        // Columns in any order, one that is not required left out, a cell
        // left empty, and lists with spaces after their commas.
        let table = "damage,id,kind,projectile,tags\r\n\
                     12,laser,energy,,\r\n\
                     3,\"gun, twin\",kinetic,slug,\"fast, light\"\r\n";
        assert_eq!(
            records("data/weapons.csv", table, WEAPONS),
            Ok(json(
                r#"[
  { "id": "laser", "damage": 12, "range": 300, "kind": "energy", "tags": [] },
  { "id": "gun, twin", "damage": 3, "range": 300, "kind": "kinetic",
    "tags": ["fast", "light"], "projectile": "slug" }
]"#
            ))
        );
        // The members are in the schema's order, whatever the columns' is.
        let Ok(Value::Array(rows)) = records("data/weapons.csv", table, WEAPONS) else {
            panic!("a table");
        };
        let names: Vec<&str> = rows[1]
            .as_object()
            .expect("an object")
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(
            names,
            ["id", "damage", "range", "kind", "tags", "projectile"]
        );
        // A table of no rows is a list of none.
        assert_eq!(
            records("data/weapons.csv", "id,damage,kind\n", WEAPONS),
            Ok(Value::Array(Vec::new()))
        );
    }

    #[test]
    fn a_jsonc_table_makes_the_records_a_csv_one_of_the_same_rows_does() {
        let rows = r#"// The weapons.
[
  { "kind": "energy", "id": "laser", "damage": 12 },
  { "id": "gun, twin", "damage": 3, "kind": "kinetic",
    "tags": ["fast", "light"], "projectile": "slug" },
]"#;
        let table = "id,damage,kind,projectile,tags\n\
                     laser,12,energy,,\n\
                     \"gun, twin\",3,kinetic,slug,\"fast,light\"\n";
        let cooked = records("data/weapons.jsonc", rows, WEAPONS).expect("a table");
        assert_eq!(cooked.as_array().map(<[Value]>::len), Some(2));
        assert_eq!(records("data/weapons.csv", table, WEAPONS), Ok(cooked));
    }

    #[test]
    fn cells_of_each_type_are_read_and_others_refused() {
        let schema = one(r#"{ "type": "number", "min": -1.5, "max": 1000 }"#);
        for (cell, value) in [
            ("0", Value::Int(0)),
            ("-1.5", Value::Float(-1.5)),
            ("2.50", Value::Float(2.5)),
            ("1e3", Value::Float(1000.0)),
        ] {
            assert_eq!(
                records("data/t.csv", &format!("x\n{cell}\n"), &schema),
                Ok(Value::Array(vec![Value::Object(vec![(
                    "x".to_string(),
                    value
                )])])),
                "{cell}"
            );
        }
        let schema = one(r#"{ "type": "boolean" }"#);
        for (cell, value) in [
            ("true", true),
            ("TRUE", true),
            ("false", false),
            ("FALSE", false),
        ] {
            assert_eq!(
                records("data/t.csv", &format!("x\n{cell}\n"), &schema),
                Ok(json(&format!(r#"[{{ "x": {value} }}]"#))),
                "{cell}"
            );
        }
        // Text is kept as it is, spaces and numbers too.
        assert_eq!(
            records("data/t.csv", "x\n 007 \n", &one(r#"{ "type": "string" }"#)),
            Ok(json(r#"[{ "x": " 007 " }]"#))
        );
        assert_eq!(
            records(
                "data/t.csv",
                "x\n\"1, -2\"\n",
                &one(r#"{ "type": "list", "of": { "type": "integer" } }"#)
            ),
            Ok(json(r#"[{ "x": [1, -2] }]"#))
        );

        let many: Vec<String> = (1..=10).map(|n| format!("\"v{n}\"")).collect();
        let many = format!(r#"{{ "type": "enum", "values": [{}] }}"#, many.join(","));
        let long = format!("{}…", "9".repeat(64));
        for (field, cell, reason) in [
            (r#"{ "type": "number" }"#, "fast", "`fast` is not a number"),
            (r#"{ "type": "number" }"#, "+5", "`+5` is not a number"),
            (r#"{ "type": "number" }"#, " 5", "` 5` is not a number"),
            (
                r#"{ "type": "number" }"#,
                "5 //x",
                "`5 //x` is not a number",
            ),
            (
                r#"{ "type": "number" }"#,
                "1e999",
                "`1e999` is not a number",
            ),
            (
                r#"{ "type": "number" }"#,
                "\"5\n\"",
                "`5\\n` is not a number",
            ),
            (
                r#"{ "type": "number", "min": 0.5 }"#,
                "0.250",
                "`0.250` is less than the `min`, 0.5",
            ),
            (
                r#"{ "type": "number", "max": 2 }"#,
                "2.5",
                "`2.5` is more than the `max`, 2",
            ),
            (
                r#"{ "type": "integer" }"#,
                "1.0",
                "`1.0` is not a whole number that fits in 64 bits",
            ),
            (
                r#"{ "type": "integer" }"#,
                "9223372036854775808",
                "`9223372036854775808` is not a whole number that fits in 64 bits",
            ),
            (
                r#"{ "type": "integer", "min": 1 }"#,
                "0",
                "`0` is less than the `min`, 1",
            ),
            (
                r#"{ "type": "integer", "max": 9 }"#,
                "10",
                "`10` is more than the `max`, 9",
            ),
            (
                r#"{ "type": "boolean" }"#,
                "yes",
                "`yes` is not `true` or `false`",
            ),
            (
                r#"{ "type": "enum", "values": ["a"] }"#,
                "A",
                "`A` is not `a`",
            ),
            (
                r#"{ "type": "enum", "values": ["a", "b", "c"] }"#,
                "d",
                "`d` is not `a`, `b` or `c`",
            ),
            (
                &many,
                "v11",
                "`v11` is not `v1`, `v2`, `v3`, `v4`, `v5`, `v6`, `v7`, `v8` or 2 more",
            ),
            (
                r#"{ "type": "list", "of": { "type": "integer" } }"#,
                "\"1,two\"",
                "item 2: `two` is not a whole number that fits in 64 bits",
            ),
            (
                r#"{ "type": "list", "of": { "type": "string" } }"#,
                "\"a,,b\"",
                "item 2 of the list is empty",
            ),
            (
                r#"{ "type": "list", "of": { "type": "string" } }"#,
                "\"a, \"",
                "item 2 of the list is empty",
            ),
            (
                r#"{ "type": "integer" }"#,
                &format!("{}x", "9".repeat(100)),
                &format!("`{long}` is not a whole number that fits in 64 bits"),
            ),
        ] {
            assert_eq!(
                refused("data/t.csv", &format!("x\n{cell}\n"), &one(field)),
                format!("line 2, column `x`: {reason}"),
                "{field} {cell:?}"
            );
        }
    }

    #[test]
    fn json_values_of_the_wrong_type_are_refused_by_row_and_field() {
        for (field, value, reason) in [
            (
                r#"{ "type": "number" }"#,
                r#""5""#,
                r#"`"5"` is not a number"#,
            ),
            (r#"{ "type": "number" }"#, "null", "`null` is not a number"),
            (
                r#"{ "type": "integer" }"#,
                "1.5",
                "`1.5` is not a whole number that fits in 64 bits",
            ),
            (
                r#"{ "type": "boolean" }"#,
                r#""true""#,
                r#"`"true"` is not `true` or `false`"#,
            ),
            (r#"{ "type": "string" }"#, "5", "`5` is not a string"),
            (
                r#"{ "type": "enum", "values": ["a", "b"] }"#,
                "1",
                "`1` is not `a` or `b`",
            ),
            (
                r#"{ "type": "enum", "values": ["a", "b"] }"#,
                r#""c""#,
                r#"`"c"` is not `a` or `b`"#,
            ),
            (
                r#"{ "type": "list", "of": { "type": "string" } }"#,
                r#""a,b""#,
                r#"`"a,b"` is not a list"#,
            ),
            (
                r#"{ "type": "list", "of": { "type": "number", "max": 1 } }"#,
                "[0, 2]",
                "item 2: `2` is more than the `max`, 1",
            ),
            (
                r#"{ "type": "reference", "table": "t" }"#,
                "3",
                "`3` is not an id, which is a string",
            ),
        ] {
            assert_eq!(
                refused(
                    "data/t.jsonc",
                    &format!(r#"[{{ "x": {value} }}]"#),
                    &one(field)
                ),
                format!("row 1, field `x`: {reason}"),
                "{field} {value}"
            );
        }
    }

    #[test]
    fn a_table_that_is_not_as_its_schema_says_says_where() {
        const TWO: &str = r#"{ "id": "id", "fields": {
            "id": { "type": "string" }, "n": { "type": "integer" } } }"#;
        for (text, reason) in [
            ("id,,n\n", "line 1: column 2 has no name"),
            (
                "id,n,speed\n",
                "line 1: the column `speed` is not a field of its schema",
            ),
            ("id,n,id\n", "line 1: the column `id` is there twice"),
            (
                "id\na\n",
                "line 1: there is no column `n`, which the schema requires",
            ),
            (
                "id,n\na,1\nb,\n",
                "line 3, column `n`: it has no value, which the schema requires",
            ),
            (
                "id,n\n,1\n",
                "line 2, column `id`: it has no value, which the schema requires",
            ),
            (
                "id,n\na,1\nb,2\na,3\n",
                "line 4, column `id`: the id `a` is the one of line 2 too",
            ),
            // The line a row starts on, with a line break in a cell above.
            (
                "id,n\n\"a\nb\",1\nc,x\n",
                "line 4, column `n`: `x` is not a whole number that fits in 64 bits",
            ),
        ] {
            assert_eq!(refused("data/T.csv", text, TWO), reason, "{text:?}");
        }
        for (text, reason) in [
            (
                r#"{ "a": 1 }"#,
                "it has a schema, so it must be a list of records",
            ),
            (
                r#"[{ "id": "a", "n": 1 }, 2]"#,
                "row 2: it is not an object",
            ),
            (
                r#"[{ "id": "a", "speed": 1 }]"#,
                "row 1: `speed` is not a field of its schema",
            ),
            (
                r#"[{ "id": "a" }]"#,
                "row 1, field `n`: it has no value, which the schema requires",
            ),
            (
                r#"[{ "id": "", "n": 1 }]"#,
                "row 1, field `id`: the id is empty",
            ),
            (
                r#"[{ "id": "a", "n": 1 }, { "id": "b", "n": 1 }, { "id": "b", "n": 1 }]"#,
                "row 3, field `id`: the id `b` is the one of row 2 too",
            ),
        ] {
            assert_eq!(refused("data/T.jsonc", text, TWO), reason, "{text:?}");
        }
        // Without an `id`, rows may be the same.
        assert_eq!(
            records("data/t.csv", "x\na\na\n", &one(r#"{ "type": "string" }"#)),
            Ok(json(r#"[{ "x": "a" }, { "x": "a" }]"#))
        );
        // A file the readers refuse is theirs to report.
        assert!(matches!(
            records("data/T.csv", "id,n\na\n", TWO),
            Err(CookError::Decode { path, error: nadir_codec::CodecError::Csv { line: 2, .. } })
                if path == "data/t.csv"
        ));
        assert!(matches!(
            records("data/T.jsonc", "[1 2]", TWO),
            Err(CookError::Decode { path, error: nadir_codec::CodecError::Json { line: 1, .. } })
                if path == "data/t.jsonc"
        ));
        assert_eq!(
            Table::read(&source("data/T.csv"), b"id,n\n\xff,1\n", &read_schema(TWO)),
            Err(CookError::Config {
                path: "data/T.csv".to_string(),
                reason: "it is not UTF-8".to_string()
            })
        );
    }

    #[test]
    fn a_table_too_large_for_a_game_to_read_is_refused_before_it_is_made() {
        // A default of a megabyte, which each row would take again.
        let schema = format!(
            r#"{{ "fields": {{ "x": {{ "type": "string", "default": "{}" }},
                "n": {{ "type": "integer" }} }} }}"#,
            "a".repeat(1 << 20)
        );
        let rows = |count: usize| format!("n\n{}", "1\n".repeat(count));
        let reason =
            "its 256 rows of 2 fields would take more than the 256 MiB a game reads of a file";
        assert_eq!(refused("data/t.csv", &rows(256), &schema), reason);
        let list = vec![r#"{ "n": 1 }"#; 256].join(",");
        assert_eq!(
            refused("data/t.jsonc", &format!("[{list}]"), &schema),
            reason
        );
        // To the byte, with limits of a test's own: a record is its own
        // value, and each field's name, value and default.
        let schema = read_schema(
            r#"{ "fields": { "ab": { "type": "string", "default": "xyz" },
                "c": { "type": "list", "of": { "type": "string" }, "default": ["d", "ef"] } } }"#,
        );
        let value = size_of::<Value>();
        let member = size_of::<(String, Value)>();
        let record = value + (member + 2 + 3) + (member + 1 + (value + 1) + (value + 2));
        let limits = |max_decoded_bytes| Limits {
            max_decoded_bytes,
            ..Limits::default()
        };
        assert_eq!(schema.fits(3, limits(3 * record)), Ok(()));
        assert!(schema.fits(3, limits(3 * record - 1)).is_err());
        assert!(schema.fits(usize::MAX, limits(usize::MAX - 1)).is_err());
    }

    #[test]
    fn references_are_checked_against_the_ids_of_their_tables() {
        let ships = read_schema(
            r#"{ "id": "id", "fields": {
                "id": { "type": "string" },
                "gun": { "type": "reference", "table": "guns", "required": false },
                "escorts": { "type": "list", "of": { "type": "reference", "table": "ships" },
                    "default": [] } } }"#,
        );
        assert_eq!(
            ships.references().collect::<Vec<_>>(),
            [("gun", "data/guns"), ("escorts", "data/ships")]
        );
        let guns_schema =
            read_schema(r#"{ "id": "name", "fields": { "name": { "type": "string" } } }"#);
        let (ships_file, schema_file, guns_file) = (
            source("data/Ships.csv"),
            source("data/Ships.schema.jsonc"),
            source("data/Guns.csv"),
        );
        let mut guns =
            Table::read(&guns_file, b"name\nlaser\nflak\n", &guns_schema).expect("a table");
        // Its ids stay once its own job has taken its records.
        assert_eq!(
            guns.take_records(&guns_schema),
            json(r#"[{ "name": "laser" }, { "name": "flak" }]"#)
        );
        let check = |text: &str, schema: &Schema| {
            let table = Table::read(&ships_file, text.as_bytes(), schema).expect("a table");
            table.check_references(&ships_file, (&schema_file, schema), |job| match job {
                "data/guns" => (&guns_file, &guns),
                "data/ships" => (&ships_file, &table),
                other => panic!("no field refers to {other}"),
            })
        };
        let wrong = |file: &str, reason: &str| {
            Err(CookError::Config {
                path: file.to_string(),
                reason: reason.to_string(),
            })
        };
        // To itself, and to a row further down.
        assert_eq!(
            check("id,gun,escorts\na,laser,\"b,a\"\nb,,\n", &ships),
            Ok(())
        );
        assert_eq!(
            check("id,gun,escorts\na,laser,\nb,cannon,\n", &ships),
            wrong(
                "data/Ships.csv",
                "line 3, column `gun`: `cannon` is not an id of `data/Guns.csv`"
            )
        );
        assert_eq!(
            check("id,gun,escorts\na,,\"a,c\"\n", &ships),
            wrong(
                "data/Ships.csv",
                "line 2, column `escorts`: `c` is not an id of `data/Ships.csv`"
            )
        );
        // An id is matched to the letter.
        assert!(check("id,gun,escorts\na,Laser,\n", &ships).is_err());
        // A default is checked even if no row takes it.
        let armed = read_schema(
            r#"{ "id": "id", "fields": { "id": { "type": "string" },
                "gun": { "type": "reference", "table": "guns", "default": "rail" } } }"#,
        );
        assert_eq!(
            check("id\n", &armed),
            wrong(
                "data/Ships.schema.jsonc",
                "the field `gun`: its `default`: `rail` is not an id of `data/Guns.csv`"
            )
        );
        // In JSONC, by row.
        let file = source("data/ships.jsonc");
        let table =
            Table::read(&file, br#"[{ "id": "a", "gun": "rail" }]"#, &ships).expect("a table");
        assert_eq!(
            table.check_references(&file, (&schema_file, &ships), |job| match job {
                "data/guns" => (&guns_file, &guns),
                _ => (&file, &table),
            }),
            wrong(
                "data/ships.jsonc",
                "row 1, field `gun`: `rail` is not an id of `data/Guns.csv`"
            )
        );
    }

    #[test]
    fn damaged_schemas_and_tables_are_read_or_refused_and_never_panic() {
        let csv = "id,damage,range,kind,projectile,tags\n\
                   laser,12,300,energy,,\"a, b\"\n\"g\"\"un\",0,1.5e2,kinetic,slug,\n";
        let jsonc = r#"[{ "id": "laser", "damage": 12, "kind": "energy", "tags": ["a"] }]"#;
        let pieces: [&[u8]; 14] = [
            b"\"",
            b",",
            b"\n",
            b"{",
            b"}",
            b"[",
            b"]",
            b":",
            b"-",
            b"9",
            b"\xff",
            b"null",
            b"\"list\"",
            b"1e400",
        ];
        let mut rng = Pcg32::new(0x7ab1e, 1);
        let damage = |rng: &mut Pcg32, text: &str| {
            let mut bytes = text.as_bytes().to_vec();
            for _ in 0..rng.range(1..4_u32) {
                let at = rng.range(0..bytes.len() as u32) as usize;
                let end = (at + rng.range(0..4_u32) as usize).min(bytes.len());
                let piece = rng.choose(&pieces).expect("a piece").to_vec();
                bytes.splice(at..end, piece);
            }
            bytes
        };
        let whole = read_schema(WEAPONS);
        // How many schemas, and tables, were read, and how many refused.
        let mut counts = [[0; 2]; 2];
        for _ in 0..4000 {
            let schema = schema(&damage(&mut rng, WEAPONS));
            counts[0][usize::from(schema.is_err())] += 1;
            let schema = schema.unwrap_or_else(|_| whole.clone());
            for (name, text) in [("data/t.csv", csv), ("data/t.jsonc", jsonc)] {
                let table = Table::read(&source(name), &damage(&mut rng, text), &schema);
                counts[1][usize::from(table.is_err())] += 1;
                if let Ok(mut table) = table {
                    let Value::Array(rows) = table.take_records(&schema) else {
                        panic!("a table is a list");
                    };
                    // What is read is read again as it is.
                    let again = from_json(Value::Array(rows.clone()), &schema, Limits::default())
                        .expect("the records are as the schema says");
                    assert_eq!(again.len(), rows.len());
                }
            }
        }
        for [read, refused] in counts {
            assert!(read > 50 && refused > 50, "{counts:?}");
        }
    }
}
