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

//! CSV, comma-separated values, by RFC 4180: what a spreadsheet exports, so
//! that designers can keep a game's balance numbers in one. It is for the
//! cook tool, which checks each table by a schema and writes it as KBJ; the
//! game does not read CSV.
//!
//! [`parse`] reads the text into a [`Table`]: the names of its columns, and
//! its rows, each with a cell for every column. Every cell is text. What a
//! cell means, a number or the id of another table's row, is for whoever
//! reads the table to say.
//!
//! ```text
//! id,name,damage,notes
//! laser,Laser,12,
//! cannon,"Cannon, heavy",40,"The ""big one"".
//! Slow to turn."
//! ```
//!
//! - **Lines** end with LF or CRLF, and the last one may have no ending. A
//!   leading byte-order mark, which Excel writes, is skipped. A carriage
//!   return with no line feed after it ends nothing, and is rejected
//!   outside quotes.
//! - **The header** is the first row, and names the columns. Its names are
//!   kept as written: an empty one, or one that is there twice, is not an
//!   error here, as the RFC allows both.
//! - **Rows** have as many cells as the header. A blank line is a row of
//!   one empty cell, as in the RFC's grammar, so it is an error in a table
//!   of two or more columns.
//! - **Cells** are separated by commas. Spaces are part of a cell, and a
//!   comma at the end of a line has an empty cell after it.
//! - **Quotes:** a cell that starts with `"` ends at the next `"` that is
//!   not doubled. Between them it may hold commas and line breaks, which
//!   are kept as written, CRLF or LF, and `""`, which is one `"`. A quote
//!   in a cell that does not start with one, or anything but a comma or
//!   the end of the line after a closing quote, is rejected. `""` and a
//!   cell of nothing are the same empty cell.
//! - **Characters:** any, but for the control characters U+0000 to U+001F
//!   and U+007F, which the RFC's grammar has no place for. A tab is one, so
//!   a file separated by tabs is rejected at its first tab. The RFC's
//!   grammar is of ASCII alone; the text here is UTF-8.

use std::fmt;

use crate::json::Budget;
use crate::{CodecError, Limits};

/// A table: the names of its columns, and its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Table {
    /// The cells of the header: at least one. A name may be empty, or there
    /// more than once.
    pub columns: Vec<String>,
    /// The rows after the header, in the order of the file.
    pub rows: Vec<Row>,
}

/// One row of a [`Table`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Row {
    /// The line of the file the row starts on, starting at 1, for an error
    /// about what the row holds. The row ends on a later one if a cell has
    /// line breaks.
    pub line: u32,
    /// The row's cells, one for each of [`Table::columns`].
    pub cells: Vec<String>,
}

/// What is wrong with a CSV file. See [`CodecError::Csv`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The file is empty, so it has no header.
    NoHeader,
    /// A quoted cell has no closing quote. The error is at its opening
    /// quote.
    UnterminatedQuote,
    /// A quote is in a cell that does not start with one.
    QuoteInCell,
    /// Something other than a comma or the end of the line follows a
    /// closing quote.
    AfterQuote {
        /// The character.
        found: char,
    },
    /// A cell has a control character other than a line break in quotes: a
    /// tab, for one.
    ControlCharacter {
        /// The character.
        found: char,
    },
    /// A carriage return outside quotes has no line feed after it.
    BareCarriageReturn,
    /// A row has fewer cells than the header. The error is at the row's
    /// first cell.
    TooFewCells {
        /// The header's cells.
        expected: usize,
        /// The row's cells.
        found: usize,
    },
    /// A row has more cells than the header. The error is at the first one
    /// too many.
    TooManyCells {
        /// The header's cells.
        expected: usize,
    },
    /// The header has more cells than [`Limits::max_entries`].
    TooManyColumns {
        /// The limit that was exceeded.
        limit: usize,
    },
    /// The file has more rows, the header aside, than
    /// [`Limits::max_entries`].
    TooManyRows {
        /// The limit that was exceeded.
        limit: usize,
    },
    /// A cell, or a column's name, is longer than
    /// [`Limits::max_string_bytes`].
    CellTooLong {
        /// The limit that was exceeded.
        limit: usize,
    },
    /// The table read so far takes more than [`Limits::max_decoded_bytes`],
    /// counted as [`Limits::max_decoded_bytes`] describes.
    TooLarge {
        /// The limit that was exceeded.
        limit: usize,
    },
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHeader => {
                f.write_str("the file is empty; its first line must name the table's columns")
            }
            Self::UnterminatedQuote => f.write_str("the cell has no closing `\"`"),
            Self::QuoteInCell => f.write_str(
                "a `\"` in a cell that does not start with one; put the cell in quotes, and \
                 double each quote inside it",
            ),
            Self::AfterQuote { found } => write!(
                f,
                "found {found:?} after a cell's closing `\"`, where a comma or the end of the \
                 line belongs; double a quote that is part of the cell"
            ),
            Self::ControlCharacter { found } => write!(
                f,
                "the cell has the control character {found:?}, which CSV does not allow"
            ),
            Self::BareCarriageReturn => f.write_str(
                "a carriage return with no line feed after it; end lines with LF or CRLF",
            ),
            Self::TooFewCells { expected, found } => write!(
                f,
                "too few cells in the row: {found}, where the header has {expected}"
            ),
            Self::TooManyCells { expected } => write!(
                f,
                "too many cells in the row: more than the {expected} the header has"
            ),
            Self::TooManyColumns { limit } => {
                write!(f, "more columns than the limit of {limit}")
            }
            Self::TooManyRows { limit } => write!(f, "more rows than the limit of {limit}"),
            Self::CellTooLong { limit } => {
                write!(f, "the cell is longer than the limit of {limit} bytes")
            }
            Self::TooLarge { limit } => {
                write!(
                    f,
                    "the table takes more memory than the limit of {limit} bytes"
                )
            }
        }
    }
}

const BYTE_ORDER_MARK: char = '\u{feff}';

/// Parses a CSV file.
///
/// # Errors
///
/// [`CodecError::Csv`], with the line and column of the problem, for a file
/// that is malformed, has no header or a row of other cells than the
/// header's, or exceeds one of `limits`: `max_entries` rows, the header
/// aside, and as many columns; `max_string_bytes` in a cell; and
/// `max_decoded_bytes` for the table.
pub fn parse(text: &str, limits: Limits) -> Result<Table, CodecError> {
    let mut reader = Reader {
        text: text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text),
        at: Place {
            offset: 0,
            line: 1,
            line_start: 0,
        },
        limits,
        budget: Budget::new(limits.max_decoded_bytes),
    };
    if reader.rest().is_empty() {
        return Err(reader.error(reader.at, ErrorKind::NoHeader));
    }
    let columns = reader.header()?;
    let mut rows = Vec::new();
    while !reader.rest().is_empty() {
        if rows.len() >= limits.max_entries {
            let limit = limits.max_entries;
            return Err(reader.error(reader.at, ErrorKind::TooManyRows { limit }));
        }
        rows.push(reader.row(columns.len())?);
    }
    Ok(Table { columns, rows })
}

/// A place in the text. It keeps where its line starts, and not its column,
/// which takes counting characters: only an error needs one.
#[derive(Clone, Copy)]
struct Place {
    /// The byte offset, always a character boundary.
    offset: usize,
    /// The line, starting at 1.
    line: u32,
    /// The byte offset of the line's first character.
    line_start: usize,
}

/// What ends a cell.
enum End {
    /// A comma: the row has another cell.
    Comma,
    /// The end of the line, or of the text.
    Row,
}

struct Reader<'a> {
    /// The text, without its byte-order mark.
    text: &'a str,
    /// The next unread character.
    at: Place,
    limits: Limits,
    /// The bytes of the table made so far.
    budget: Budget,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        self.text.get(self.at.offset..).unwrap_or_default()
    }

    fn error(&self, at: Place, kind: ErrorKind) -> CodecError {
        let before = self
            .text
            .get(at.line_start..at.offset)
            .unwrap_or_default()
            .chars()
            .count();
        CodecError::Csv {
            line: at.line,
            column: u32::try_from(before).unwrap_or(u32::MAX).saturating_add(1),
            kind,
        }
    }

    /// Counts `count` things of `size` bytes each, of what starts at `at`,
    /// against the budget, or fails if they would pass it.
    fn take(&mut self, at: Place, count: usize, size: usize) -> Result<(), CodecError> {
        if !self.budget.take(count, size) {
            let limit = self.budget.limit();
            return Err(self.error(at, ErrorKind::TooLarge { limit }));
        }
        Ok(())
    }

    /// Moves past a line's ending, of `len` bytes.
    fn end_line(&mut self, len: usize) {
        self.at.offset += len;
        self.at.line = self.at.line.saturating_add(1);
        self.at.line_start = self.at.offset;
    }

    /// Reads the header: its first cell, and each one that a comma says is
    /// there.
    fn header(&mut self) -> Result<Vec<String>, CodecError> {
        let mut columns = Vec::new();
        loop {
            if columns.len() >= self.limits.max_entries {
                let limit = self.limits.max_entries;
                return Err(self.error(self.at, ErrorKind::TooManyColumns { limit }));
            }
            self.take(self.at, 1, size_of::<String>())?;
            let (name, end) = self.cell()?;
            columns.push(name);
            if let End::Row = end {
                return Ok(columns);
            }
        }
    }

    /// Reads a row, of as many cells as there are `columns`.
    fn row(&mut self, columns: usize) -> Result<Row, CodecError> {
        let start = self.at;
        self.take(start, 1, size_of::<Row>())?;
        self.take(start, columns, size_of::<String>())?;
        let mut cells = Vec::with_capacity(columns);
        loop {
            if cells.len() >= columns {
                let expected = columns;
                return Err(self.error(self.at, ErrorKind::TooManyCells { expected }));
            }
            let (cell, end) = self.cell()?;
            cells.push(cell);
            if let End::Row = end {
                break;
            }
        }
        if cells.len() < columns {
            let kind = ErrorKind::TooFewCells {
                expected: columns,
                found: cells.len(),
            };
            return Err(self.error(start, kind));
        }
        Ok(Row {
            line: start.line,
            cells,
        })
    }

    /// Reads a cell, and the comma or line ending after it.
    fn cell(&mut self) -> Result<(String, End), CodecError> {
        let start = self.at;
        let quoted = self.rest().starts_with('"');
        let (raw, doubled) = if quoted {
            self.quoted()?
        } else {
            (self.plain(), 0)
        };
        // Each doubled quote of the text is one in the cell.
        let len = raw.len() - doubled;
        if len > self.limits.max_string_bytes {
            let limit = self.limits.max_string_bytes;
            return Err(self.error(start, ErrorKind::CellTooLong { limit }));
        }
        self.take(start, len, 1)?;
        let mut cell = String::with_capacity(len);
        for (index, part) in raw.split("\"\"").enumerate() {
            if index > 0 {
                cell.push('"');
            }
            cell.push_str(part);
        }
        Ok((cell, self.end(quoted)?))
    }

    /// Moves to the end of a cell with no quotes, and returns its text: all
    /// up to a comma, a quote or a control character, line breaks among
    /// them. [`Reader::end`] says whether that may end it.
    fn plain(&mut self) -> &'a str {
        let rest = self.rest();
        let len = rest
            .find(|c: char| c == ',' || c == '"' || c.is_ascii_control())
            .unwrap_or(rest.len());
        self.at.offset += len;
        rest.get(..len).unwrap_or_default()
    }

    /// Moves past a cell in quotes, and returns the text between them, its
    /// doubled quotes still doubled, and how many of those it has.
    fn quoted(&mut self) -> Result<(&'a str, usize), CodecError> {
        let open = self.at;
        self.at.offset += 1;
        let start = self.at.offset;
        let mut doubled = 0;
        loop {
            let mut chars = self.rest().char_indices();
            let Some((next, found)) = chars.find(|(_, c)| *c == '"' || c.is_ascii_control()) else {
                return Err(self.error(open, ErrorKind::UnterminatedQuote));
            };
            self.at.offset += next;
            match found {
                '"' if self.rest().starts_with("\"\"") => {
                    self.at.offset += 2;
                    doubled += 1;
                }
                '"' => {
                    let raw = self.text.get(start..self.at.offset).unwrap_or_default();
                    self.at.offset += 1;
                    return Ok((raw, doubled));
                }
                '\n' => self.end_line(1),
                '\r' => self.at.offset += 1,
                _ => return Err(self.error(self.at, ErrorKind::ControlCharacter { found })),
            }
        }
    }

    /// Moves past what ends a cell, which was in quotes or not.
    fn end(&mut self, quoted: bool) -> Result<End, CodecError> {
        let mut chars = self.rest().chars();
        let kind = match (chars.next(), chars.next()) {
            (None, _) => return Ok(End::Row),
            (Some(','), _) => {
                self.at.offset += 1;
                return Ok(End::Comma);
            }
            (Some('\n'), _) => {
                self.end_line(1);
                return Ok(End::Row);
            }
            (Some('\r'), Some('\n')) => {
                self.end_line(2);
                return Ok(End::Row);
            }
            (Some('\r'), _) => ErrorKind::BareCarriageReturn,
            (Some(found), _) if quoted => ErrorKind::AfterQuote { found },
            (Some('"'), _) => ErrorKind::QuoteInCell,
            (Some(found), _) => ErrorKind::ControlCharacter { found },
        };
        Err(self.error(self.at, kind))
    }
}

#[cfg(test)]
mod tests {
    use super::ErrorKind::*;
    use super::*;

    fn read(text: &str) -> Table {
        parse(text, Limits::default()).unwrap_or_else(|error| panic!("{error}\nin:\n{text}"))
    }

    /// The names of the columns, and each row's line and cells.
    fn parts(table: &Table) -> (Vec<&str>, Vec<(u32, Vec<&str>)>) {
        fn texts(cells: &[String]) -> Vec<&str> {
            cells.iter().map(String::as_str).collect()
        }
        let rows = table.rows.iter();
        (
            texts(&table.columns),
            rows.map(|row| (row.line, texts(&row.cells))).collect(),
        )
    }

    fn error_with(text: &str, limits: Limits) -> (u32, u32, ErrorKind) {
        match parse(text, limits) {
            Err(CodecError::Csv { line, column, kind }) => (line, column, kind),
            Err(other) => panic!("not a CSV error: {other}"),
            Ok(table) => panic!("should not parse, but gave {table:?}"),
        }
    }

    fn error(text: &str) -> (u32, u32, ErrorKind) {
        error_with(text, Limits::default())
    }

    // ---------------------------------------------------- lines and rows

    #[test]
    fn a_header_and_its_rows() {
        let table = read("id,hp\nslime,4\nbat,2\n");
        assert_eq!(
            parts(&table),
            (
                vec!["id", "hp"],
                vec![(2, vec!["slime", "4"]), (3, vec!["bat", "2"])]
            )
        );
    }

    #[test]
    fn lines_end_with_lf_or_crlf_and_the_last_with_either_or_nothing() {
        let expected = read("a,b\n1,2\n3,4\n");
        for text in [
            "a,b\r\n1,2\r\n3,4\r\n",
            "a,b\r\n1,2\n3,4\r\n",
            "a,b\n1,2\n3,4",
            "a,b\r\n1,2\r\n3,4",
        ] {
            assert_eq!(read(text), expected, "{text:?}");
        }
    }

    #[test]
    fn a_header_alone_is_a_table_of_no_rows() {
        for text in ["a,b", "a,b\n", "a,b\r\n"] {
            assert_eq!(parts(&read(text)), (vec!["a", "b"], vec![]), "{text:?}");
        }
    }

    #[test]
    fn a_leading_byte_order_mark_is_skipped_and_only_one() {
        assert_eq!(read("\u{feff}a\n1"), read("a\n1"));
        assert_eq!(read("\u{feff}\"a\"\n1"), read("a\n1"));
        let twice = read("\u{feff}\u{feff}a\n1");
        assert_eq!(parts(&twice).0, ["\u{feff}a"]);
        // Columns are counted without it.
        assert_eq!(error("\u{feff}ab\"\n"), (1, 3, QuoteInCell));
    }

    #[test]
    fn a_file_of_nothing_has_no_header() {
        assert_eq!(error(""), (1, 1, NoHeader));
        assert_eq!(error("\u{feff}"), (1, 1, NoHeader));
    }

    #[test]
    fn a_blank_line_is_a_row_of_one_empty_cell() {
        assert_eq!(
            parts(&read("a\n\n1\n\n")),
            (
                vec!["a"],
                vec![(2, vec![""]), (3, vec!["1"]), (4, vec![""])]
            )
        );
        assert_eq!(parts(&read("\n")), (vec![""], vec![]));
        let kind = TooFewCells {
            expected: 2,
            found: 1,
        };
        assert_eq!(error("a,b\n1,2\n\n"), (3, 1, kind));
    }

    #[test]
    fn the_names_of_the_header_are_kept_as_written() {
        let table = read("id,, hp ,id\n1,2,3,4");
        assert_eq!(table.columns, ["id", "", " hp ", "id"]);
    }

    #[test]
    fn a_row_of_other_cells_than_the_header_is_an_error() {
        let few = |found| TooFewCells { expected: 3, found };
        assert_eq!(error("a,b,c\n1,2,3\n1,2\n"), (3, 1, few(2)));
        assert_eq!(error("a,b,c\n1"), (2, 1, few(1)));
        // At the row's first cell, not where a line break left it.
        assert_eq!(error("a,b,c\n\"1\n1\",2\n1,2,3"), (2, 1, few(2)));
        let many = TooManyCells { expected: 2 };
        assert_eq!(error("a,b\n1,2,3\n"), (2, 5, many.clone()));
        assert_eq!(error("a,b\n1,2,"), (2, 5, many.clone()));
        assert_eq!(error("a,b\n\"1\n1\",2,3"), (3, 6, many));
    }

    // -------------------------------------------------------------- cells

    #[test]
    fn spaces_and_empty_cells_are_kept() {
        let table = read("a,b,c\n 1 ,,3 \n,,\n");
        assert_eq!(
            parts(&table).1,
            [(2, vec![" 1 ", "", "3 "]), (3, vec!["", "", ""])]
        );
    }

    #[test]
    fn a_quoted_cell_holds_commas_line_breaks_and_doubled_quotes() {
        let table = read("a,\"b,\"\"c\"\"\"\n\"1\n2\r\n3\r4\",\"\"\n\"\"\"\",\"\"\"\"\"\"\n");
        assert_eq!(
            parts(&table),
            (
                vec!["a", "b,\"c\""],
                vec![(2, vec!["1\n2\r\n3\r4", ""]), (5, vec!["\"", "\"\""])]
            )
        );
    }

    #[test]
    fn cells_are_of_any_language() {
        let table = read("Größe,\"名前\"\n𝄞,\"é\"\"é\"\n");
        assert_eq!(
            parts(&table),
            (vec!["Größe", "名前"], vec![(2, vec!["𝄞", "é\"é"])])
        );
    }

    #[test]
    fn a_quoted_cell_with_no_end_is_an_error_at_its_quote() {
        for text in ["a,\"b", "a,\"", "a,\"b\"\"", "a,\"b\nc\n"] {
            assert_eq!(error(text), (1, 3, UnterminatedQuote), "{text:?}");
        }
        assert_eq!(error("a\n\"1\n2"), (2, 1, UnterminatedQuote));
    }

    #[test]
    fn a_quote_in_a_cell_not_in_quotes_is_an_error_at_it() {
        assert_eq!(error("a,b\"c\"\n"), (1, 4, QuoteInCell));
        // A space before the quote is the start of the cell.
        assert_eq!(error("a, \"b\"\n"), (1, 4, QuoteInCell));
        // Columns count characters, not bytes.
        assert_eq!(error("a\n日本\"\n"), (2, 3, QuoteInCell));
    }

    #[test]
    fn only_a_comma_or_the_end_of_the_line_follows_a_closing_quote() {
        assert_eq!(error("\"a\"b\n"), (1, 4, AfterQuote { found: 'b' }));
        assert_eq!(error("\"a\" ,b\n"), (1, 4, AfterQuote { found: ' ' }));
        assert_eq!(error("\"a\"\t"), (1, 4, AfterQuote { found: '\t' }));
        // An odd quote ends the cell, and starts nothing.
        assert_eq!(error("\"a\"é\""), (1, 4, AfterQuote { found: 'é' }));
        // After a line break in the cell, columns count from it.
        assert_eq!(error("\"a\nbc\"d"), (2, 4, AfterQuote { found: 'd' }));
        assert_eq!(error("\"a\"\r"), (1, 4, BareCarriageReturn));
    }

    #[test]
    fn a_carriage_return_alone_ends_no_line() {
        assert_eq!(error("a,b\r1,2\r"), (1, 4, BareCarriageReturn));
        assert_eq!(error("a,b\r"), (1, 4, BareCarriageReturn));
        assert_eq!(error("a,b\r\r\n"), (1, 4, BareCarriageReturn));
        // In quotes it is part of the cell, and starts no line.
        let kind = AfterQuote { found: 'x' };
        assert_eq!(error("\"a\rb\"x"), (1, 6, kind));
    }

    #[test]
    fn a_control_character_is_an_error_in_quotes_or_not() {
        let controls = (0..0x20).chain([0x7f]).map(char::from);
        for found in controls.filter(|c| !matches!(c, '\n' | '\r')) {
            let kind = ControlCharacter { found };
            assert_eq!(error(&format!("a,b{found}c")), (1, 4, kind.clone()));
            assert_eq!(error(&format!("a,\"b{found}c\"")), (1, 5, kind));
        }
        // Past ASCII, and either side of the range, any character may be.
        for allowed in [' ', '~', '\u{80}', '\u{85}', '\u{2028}', '\u{fffd}'] {
            let text = format!("a{allowed},\"b{allowed}\"");
            assert_eq!(
                parts(&read(&text)).0,
                [format!("a{allowed}"), format!("b{allowed}")]
            );
        }
    }

    // ------------------------------------------------------------- limits

    #[test]
    fn rows_up_to_the_limit_and_not_one_more() {
        let limits = Limits {
            max_entries: 3,
            ..Limits::default()
        };
        // The header is not one of them.
        assert_eq!(parse("a\n1\n2\n3\n", limits).unwrap().rows.len(), 3);
        assert_eq!(
            error_with("a\n1\n\"2\n\"\n3\n4\n", limits),
            (6, 1, TooManyRows { limit: 3 })
        );
    }

    #[test]
    fn columns_up_to_the_limit_and_not_one_more() {
        let limits = Limits {
            max_entries: 3,
            ..Limits::default()
        };
        assert_eq!(parse("a,b,c\n1,2,3", limits).unwrap().columns.len(), 3);
        let kind = TooManyColumns { limit: 3 };
        assert_eq!(error_with("a,b,c,d\n", limits), (1, 7, kind.clone()));
        assert_eq!(error_with("a,b,c,", limits), (1, 7, kind));
        let none = Limits {
            max_entries: 0,
            ..Limits::default()
        };
        assert_eq!(error_with("a", none), (1, 1, TooManyColumns { limit: 0 }));
    }

    #[test]
    fn cells_up_to_the_limit_and_not_a_byte_more() {
        let limits = Limits {
            max_string_bytes: 4,
            ..Limits::default()
        };
        // Bytes of UTF-8, each doubled quote counted once, the quotes round
        // the cell not at all.
        for cell in [
            "abcd",
            "\"abcd\"",
            "éé",
            "\"a\"\"bc\"",
            "\"\"\"\"\"\"\"\"\"\"",
        ] {
            assert!(
                parse(&format!("{cell}\n{cell}\n"), limits).is_ok(),
                "{cell}"
            );
        }
        let kind = CellTooLong { limit: 4 };
        for cell in ["abcde", "\"abcde\"", "ééa", "\"a\"\"bcd\""] {
            let row = format!("a,b\n1,{cell}\n");
            assert_eq!(error_with(&row, limits), (2, 3, kind.clone()), "{cell}");
            let header = format!("a,{cell}\n");
            assert_eq!(error_with(&header, limits), (1, 3, kind.clone()), "{cell}");
        }
    }

    #[test]
    fn the_table_up_to_the_budget_and_not_a_byte_more() {
        let budget = |max_decoded_bytes| Limits {
            max_decoded_bytes,
            ..Limits::default()
        };
        let cell = size_of::<String>();
        let text = "ab,c\n1,\"\"\"23\"\n";
        let header = 2 * cell + 3;
        let whole = header + size_of::<Row>() + 2 * cell + 4;
        assert!(parse(text, budget(whole)).is_ok());
        for (limit, line, column) in [
            // The last cell's text, the first's, and the row's own size.
            (whole - 1, 2, 3),
            (whole - 4, 2, 1),
            (whole - 5, 2, 1),
            (header, 2, 1),
            // The header's second name, its size and then its text.
            (header - 1, 1, 4),
            (header - 2, 1, 4),
            (cell + 1, 1, 1),
            (cell - 1, 1, 1),
            (0, 1, 1),
        ] {
            assert_eq!(
                error_with(text, budget(limit)),
                (line, column, TooLarge { limit }),
                "a budget of {limit}"
            );
        }
    }

    // ------------------------------------------------------------- errors

    #[test]
    fn errors_say_where_and_what() {
        let shown = |text: &str| parse(text, Limits::default()).unwrap_err().to_string();
        assert_eq!(
            shown(""),
            "CSV error at line 1, column 1: the file is empty; its first line must name the \
             table's columns"
        );
        assert_eq!(
            shown("a\n\"b"),
            "CSV error at line 2, column 1: the cell has no closing `\"`"
        );
        assert_eq!(
            shown("6\" gun"),
            "CSV error at line 1, column 2: a `\"` in a cell that does not start with one; put \
             the cell in quotes, and double each quote inside it"
        );
        assert_eq!(
            shown("\"a\"b"),
            "CSV error at line 1, column 4: found 'b' after a cell's closing `\"`, where a comma \
             or the end of the line belongs; double a quote that is part of the cell"
        );
        assert_eq!(
            shown("id\thp"),
            "CSV error at line 1, column 3: the cell has the control character '\\t', which CSV \
             does not allow"
        );
        assert_eq!(
            shown("a\r1"),
            "CSV error at line 1, column 2: a carriage return with no line feed after it; end \
             lines with LF or CRLF"
        );
        assert_eq!(
            shown("a,b\n1"),
            "CSV error at line 2, column 1: too few cells in the row: 1, where the header has 2"
        );
        assert_eq!(
            shown("a\n1,2"),
            "CSV error at line 2, column 3: too many cells in the row: more than the 1 the \
             header has"
        );
        let past = |kind: ErrorKind| kind.to_string();
        assert_eq!(
            past(TooManyColumns { limit: 3 }),
            "more columns than the limit of 3"
        );
        assert_eq!(
            past(TooManyRows { limit: 3 }),
            "more rows than the limit of 3"
        );
        assert_eq!(
            past(CellTooLong { limit: 3 }),
            "the cell is longer than the limit of 3 bytes"
        );
        assert_eq!(
            past(TooLarge { limit: 3 }),
            "the table takes more memory than the limit of 3 bytes"
        );
    }
}
