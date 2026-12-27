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

//! CSV tests against the vectors in `tests/csv/`, the examples of RFC 4180
//! among them, and property tests over tables written in every way the
//! format allows, and damaged ones. The error cases, one by one, are beside
//! the parser, in `src/csv.rs`.

use nadir_codec::csv::{self, Table};
use nadir_codec::{CodecError, Limits};
use nadir_core::Pcg32;
use nadir_core::testing::{check, check_sized};

const VECTORS: [&str; 9] = [
    "rfc4180_1",
    "rfc4180_2",
    "rfc4180_3",
    "rfc4180_4",
    "rfc4180_5",
    "rfc4180_6",
    "rfc4180_7",
    "weapons",
    "spreadsheet",
];

fn vector(name: &str) -> String {
    let path = format!("{}/tests/csv/{name}.csv", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn parse(text: &str) -> Result<Table, CodecError> {
    csv::parse(text, Limits::default())
}

fn texts(cells: &[String]) -> Vec<&str> {
    cells.iter().map(String::as_str).collect()
}

/// The names of the columns, and each row's line and cells.
fn parts(table: &Table) -> (Vec<&str>, Vec<(u32, Vec<&str>)>) {
    let rows = table.rows.iter();
    (
        texts(&table.columns),
        rows.map(|row| (row.line, texts(&row.cells))).collect(),
    )
}

// ------------------------------------------------------------ RFC 4180

// csv/rfc4180_1.csv to csv/rfc4180_7.csv, and their copies in
// fuzz/corpus/csv, are the examples of RFC 4180, section 2, each under the
// number of the rule it is given for. The RFC writes a line's ending as the
// word CRLF after a space; the files hold the two characters alone, as
// verified erratum 5714 has it.
//
// They are not the project's. The RFC is of October 2005, before the IETF
// Trust put code from RFCs under the Revised BSD License, as RFC 8259's
// examples are (json.rs). It is subject to BCP 78 as it was then, RFC 3978,
// whose section 5.6 gives the notice for a part taken out of an RFC:
//
// Copyright (C) The Internet Society (2005). This version of these CSV
// examples is part of RFC 4180; see the RFC itself for full legal notices.
//
// https://www.rfc-editor.org/rfc/rfc4180

#[test]
fn rfc_4180_rule_1_lines_end_with_crlf() {
    let text = vector("rfc4180_1");
    // Byte for byte, so that a tool that changes line endings is caught.
    assert_eq!(text, "aaa,bbb,ccc\r\nzzz,yyy,xxx\r\n");
    assert_eq!(
        parts(&parse(&text).unwrap()),
        (
            vec!["aaa", "bbb", "ccc"],
            vec![(2, vec!["zzz", "yyy", "xxx"])]
        )
    );
}

#[test]
fn rfc_4180_rule_2_the_last_line_may_have_no_ending() {
    let text = vector("rfc4180_2");
    assert_eq!(text, "aaa,bbb,ccc\r\nzzz,yyy,xxx");
    assert_eq!(parse(&text), parse(&vector("rfc4180_1")));
}

#[test]
fn rfc_4180_rule_3_a_header_names_the_columns() {
    let text = vector("rfc4180_3");
    assert_eq!(
        text,
        "field_name,field_name,field_name\r\naaa,bbb,ccc\r\nzzz,yyy,xxx\r\n"
    );
    assert_eq!(
        parts(&parse(&text).unwrap()),
        (
            vec!["field_name", "field_name", "field_name"],
            vec![
                (2, vec!["aaa", "bbb", "ccc"]),
                (3, vec!["zzz", "yyy", "xxx"])
            ]
        )
    );
}

#[test]
fn rfc_4180_rule_4_commas_separate_the_cells() {
    let text = vector("rfc4180_4");
    assert_eq!(text, "aaa,bbb,ccc");
    assert_eq!(
        parts(&parse(&text).unwrap()),
        (vec!["aaa", "bbb", "ccc"], vec![])
    );
}

#[test]
fn rfc_4180_rule_5_a_cell_may_be_in_quotes() {
    let text = vector("rfc4180_5");
    assert_eq!(text, "\"aaa\",\"bbb\",\"ccc\"\r\nzzz,yyy,xxx");
    assert_eq!(parse(&text), parse(&vector("rfc4180_1")));
}

#[test]
fn rfc_4180_rule_6_a_quoted_cell_may_have_a_line_break() {
    let text = vector("rfc4180_6");
    assert_eq!(text, "\"aaa\",\"b\r\nbb\",\"ccc\"\r\nzzz,yyy,xxx");
    assert_eq!(
        parts(&parse(&text).unwrap()),
        (
            vec!["aaa", "b\r\nbb", "ccc"],
            vec![(3, vec!["zzz", "yyy", "xxx"])]
        )
    );
}

#[test]
fn rfc_4180_rule_7_a_quote_in_a_quoted_cell_is_doubled() {
    let text = vector("rfc4180_7");
    assert_eq!(text, "\"aaa\",\"b\"\"bb\",\"ccc\"");
    assert_eq!(
        parts(&parse(&text).unwrap()),
        (vec!["aaa", "b\"bb", "ccc"], vec![])
    );
}

// ------------------------------------------------------- our own vectors

#[test]
fn a_games_table() {
    let table = parse(&vector("weapons")).unwrap();
    assert_eq!(
        parts(&table),
        (
            vec!["id", "name", "damage", "range", "tags", "notes"],
            vec![
                (2, vec!["laser", "Laser", "12", "320.5", "energy,beam", ""]),
                (
                    3,
                    vec![
                        "cannon",
                        "Cannon, heavy",
                        "40",
                        "280",
                        "kinetic",
                        "The \"big one\".\nSlow to turn."
                    ]
                ),
                (
                    5,
                    vec![
                        "missile",
                        "Missile „Möwe“",
                        "25",
                        "900",
                        "kinetic,homing",
                        "Runs out of fuel at 900 px"
                    ]
                ),
            ]
        )
    );
}

#[test]
fn a_file_as_a_spreadsheet_writes_it() {
    // As Excel's "CSV UTF-8" does: a byte-order mark, CRLF after each line
    // but LF inside a cell, and commas alone for an empty row and column.
    let text = vector("spreadsheet");
    assert!(text.starts_with('\u{feff}') && text.contains("two\nlines"));
    assert_eq!(
        parts(&parse(&text).unwrap()),
        (
            vec!["id", "note", ""],
            vec![
                (2, vec!["1", "two\nlines", ""]),
                (4, vec!["2", "", ""]),
                (5, vec!["", "", ""]),
            ]
        )
    );
}

// ------------------------------------------------------------ properties

/// A table, the text it was written as, and the line each row starts on.
#[derive(Debug)]
struct Written {
    table: Vec<Vec<String>>,
    text: String,
    lines: Vec<u32>,
}

/// A cell of up to `size` characters: mostly those that CSV gives a
/// meaning, and characters of one to four bytes.
fn cell(rng: &mut Pcg32, size: u32) -> String {
    const PIECES: [&str; 14] = [
        "\"", "\"\"", ",", "\n", "\r\n", "\r", " ", "a", "7", "-0.5", "é", "日", "𝄞", "\u{feff}",
    ];
    let len = rng.range(0..size.min(8) + 1);
    (0..len)
        .map(|_| *rng.choose(&PIECES).expect("not empty"))
        .collect()
}

/// A table of up to `size` rows, each line, cell and ending written in any
/// of the ways that give it.
fn written(rng: &mut Pcg32, size: u32) -> Written {
    let columns = rng.range(1..7_u32);
    let rows = rng.range(1..size.min(12) + 2);
    let table: Vec<Vec<String>> = (0..rows)
        .map(|_| (0..columns).map(|_| cell(rng, size)).collect())
        .collect();
    let mut text = String::new();
    let mut lines = Vec::new();
    if rng.range(0..4_u32) == 0 {
        text.push('\u{feff}');
    }
    for (index, cells) in table.iter().enumerate() {
        let breaks = text.matches('\n').count();
        lines.push(u32::try_from(breaks).expect("a short text") + 1);
        let start = text.len();
        for (column, cell) in cells.iter().enumerate() {
            if column > 0 {
                text.push(',');
            }
            // What a file or a cell starts with may need quotes too.
            let needs_quotes = cell.contains(['"', ',', '\n', '\r'])
                || (index == 0 && column == 0 && cell.starts_with('\u{feff}'));
            if needs_quotes || rng.range(0..3_u32) == 0 {
                text.push('"');
                text.push_str(&cell.replace('"', "\"\""));
                text.push('"');
            } else {
                text.push_str(cell);
            }
        }
        // The last line may have no ending, if it is not blank.
        let last = index + 1 == table.len();
        if !(last && text.len() > start && rng.range(0..2_u32) == 0) {
            text.push_str(if rng.range(0..2_u32) == 0 {
                "\n"
            } else {
                "\r\n"
            });
        }
    }
    Written { table, text, lines }
}

#[test]
fn a_table_reads_back_however_it_was_written() {
    check_sized("csv round trip", 2_000, written, |written| {
        let table = parse(&written.text).map_err(|error| error.to_string())?;
        let rows = table.rows.iter();
        let cells: Vec<&Vec<String>> = std::iter::once(&table.columns)
            .chain(rows.clone().map(|row| &row.cells))
            .collect();
        if cells != written.table.iter().collect::<Vec<_>>() {
            return Err(format!("read as {table:?}"));
        }
        let lines: Vec<u32> = std::iter::once(1).chain(rows.map(|row| row.line)).collect();
        if lines != written.lines {
            return Err(format!("rows on lines {lines:?}"));
        }
        Ok(())
    });
}

#[test]
fn a_damaged_file_is_an_error_at_a_place_in_it_or_a_whole_table() {
    check(
        "damaged csv",
        4_000,
        |rng| {
            let mut text: Vec<char> = vector(rng.choose(&VECTORS).expect("not empty"))
                .chars()
                .collect();
            for _ in 0..rng.range(1..5_u32) {
                let at = rng.range(0..text.len() as u32 + 1) as usize;
                let new = *rng
                    .choose(&['"', ',', '\n', '\r', '\t', 'é', '\0'])
                    .expect("not empty");
                match rng.range(0..3_u32) {
                    0 => text.insert(at, new),
                    1 if at < text.len() => text[at] = new,
                    _ => text.truncate(at),
                }
            }
            text.into_iter().collect::<String>()
        },
        |text| match parse(text) {
            Ok(table) => {
                let whole = |row: &csv::Row| row.cells.len() == table.columns.len();
                match table.rows.iter().all(whole) {
                    true => Ok(()),
                    false => Err("a row of other cells than the header".to_string()),
                }
            }
            Err(CodecError::Csv { line, column, .. }) => {
                // One place past a line's last character is its end.
                let text = text.strip_prefix('\u{feff}').unwrap_or(text);
                let there = text.split('\n').nth(line as usize - 1);
                match there.is_some_and(|line| column as usize <= line.chars().count() + 1) {
                    true => Ok(()),
                    false => Err(format!("an error at line {line}, column {column}")),
                }
            }
            Err(other) => Err(format!("not a CSV error: {other:?}")),
        },
    );
}

#[test]
fn a_wide_line_many_rows_and_a_cell_of_many_quotes_are_read_whole() {
    const MANY: usize = 200_000;
    let wide = "é,".repeat(MANY - 1);
    assert_eq!(parse(&wide).unwrap().columns.len(), MANY);
    let long = "é\n".repeat(MANY + 1);
    let table = parse(&long).unwrap();
    assert_eq!(table.rows.len(), MANY);
    assert_eq!(table.rows.last().map(|row| row.line), Some(200_001));
    let quotes = format!("\"{}\"", "\"\"".repeat(MANY));
    assert_eq!(parse(&quotes).unwrap().columns, ["\"".repeat(MANY)]);
}
