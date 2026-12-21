//! An adopter's certification ledger (docs/format.md §7.2): one file per
//! standard, `canon.certified/STD-nn.tsv`, whose first line names the format
//! and whose other lines are rows of six tab-separated fields. [`parse`] reads
//! the text and names each fault with its line; [`render`] writes it.

use std::collections::BTreeMap;

use super::{date, is_plain_segment};

/// The directory beside `canon.toml` that holds the ledger files.
pub const DIRECTORY: &str = "canon.certified";

/// The extension of a ledger file, after the standard's id.
pub const EXTENSION: &str = ".tsv";

/// The format number the first line carries.
pub const FORMAT: u32 = 1;

/// One row: what a reader found in one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The 1-based line of the file.
    pub line: usize,
    /// A tracked regular file, relative to the repository root.
    pub path: String,
    /// The git blob id of the file as it was read, in lowercase hex.
    pub blob: String,
    /// The standard's pinned version when it was read.
    pub version: String,
    /// The result: [`Outcome::Clean`] or the rules found broken and left.
    pub outcome: Outcome,
    /// The day of the read, `YYYY-MM-DD`.
    pub date: String,
    /// The label the caller gave: a model, a crew or a person.
    pub reader: String,
}

/// The result field of a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `clean`: no rule of the file's rule set was found broken.
    Clean,
    /// `open:` and the rules found broken and left, as `Rn`.
    Open(Vec<String>),
}

impl Outcome {
    /// The result field as a row spells it: `clean`, or `open:` and the
    /// rules, comma-separated.
    #[must_use]
    pub fn field(&self) -> String {
        match self {
            Self::Clean => "clean".to_owned(),
            Self::Open(rules) => format!("open:{}", rules.join(",")),
        }
    }
}

/// What is wrong with one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The first line is missing, is not the format line, or names another
    /// standard than the file; `why` says which.
    Header {
        /// What is wrong with it.
        why: String,
    },
    /// The line is not six well-formed fields; `why` says which part.
    Malformed {
        /// The 1-based line.
        line: usize,
        /// What is wrong with it.
        why: &'static str,
    },
    /// The row's path sorts before the path of the row above it.
    Unordered {
        /// The 1-based line.
        line: usize,
        /// The row's path.
        path: String,
        /// The path it sorts before.
        after: String,
    },
    /// The row repeats the path of an earlier row.
    Duplicate {
        /// The 1-based line.
        line: usize,
        /// The line of the first row for the path.
        first: usize,
        /// The repeated path.
        path: String,
    },
}

/// The standard a ledger file named `file` is for: `STD-nn` for `STD-nn.tsv`
/// with at least two digits, and `None` for any other name.
#[must_use]
pub fn standard_of(file: &str) -> Option<&str> {
    let id = file.strip_suffix(EXTENSION)?;
    let digits = id.strip_prefix("STD-")?;
    (digits.len() >= 2 && digits.bytes().all(|byte| byte.is_ascii_digit())).then_some(id)
}

/// The first line a ledger for `standard` holds, without its line feed.
#[must_use]
pub fn header(standard: &str) -> String {
    format!("# canon certified {FORMAT} {standard}")
}

/// The text of a ledger for `standard` (`STD-nn`) holding `rows`: the
/// format line, then one line per row in the order of its path's bytes,
/// each ended by a line feed. A row's `line` is not read. [`parse`] reads
/// the text back to the same rows, and a row it read renders to the bytes
/// it was read from.
#[must_use]
pub fn render(standard: &str, rows: &[Row]) -> String {
    let mut sorted: Vec<&Row> = rows.iter().collect();
    sorted.sort_by(|left, right| left.path.as_bytes().cmp(right.path.as_bytes()));
    let mut text = header(standard);
    text.push('\n');
    for row in sorted {
        let fields = [
            row.path.as_str(),
            row.blob.as_str(),
            row.version.as_str(),
            &row.outcome.field(),
            row.date.as_str(),
            row.reader.as_str(),
        ];
        text.push_str(&fields.join("\t"));
        text.push('\n');
    }
    text
}

/// The rows of `text`, a ledger for `standard` (`STD-nn`), and every fault
/// in it. A faulty line gives no row; a repeated path keeps its first row.
/// Only a line feed ends a line: a carriage return before it stays in the
/// line and makes it malformed.
#[must_use]
pub fn parse(standard: &str, text: &str) -> (Vec<Row>, Vec<Fault>) {
    let mut rows: Vec<Row> = Vec::new();
    let mut faults = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut last: Option<String> = None;
    let mut lines = text.split_inclusive('\n').enumerate();
    match lines.next() {
        None => faults.push(Fault::Header {
            why: format!(
                "the file is empty; its first line is {:?}",
                header(standard)
            ),
        }),
        Some((_, raw)) => {
            let first = raw.strip_suffix('\n').unwrap_or(raw);
            if let Some(why) = header_fault(standard, first) {
                faults.push(Fault::Header { why });
            }
        }
    }
    for (index, raw) in lines {
        let number = index + 1;
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        let found = match row(number, line) {
            Ok(found) => found,
            Err(why) => {
                faults.push(Fault::Malformed { line: number, why });
                continue;
            }
        };
        let duplicate = seen.get(&found.path).copied();
        if let Some(first) = duplicate {
            faults.push(Fault::Duplicate {
                line: number,
                first,
                path: found.path.clone(),
            });
        } else {
            seen.insert(found.path.clone(), number);
        }
        if duplicate.is_none() {
            match &last {
                Some(above) if found.path.as_bytes() < above.as_bytes() => {
                    faults.push(Fault::Unordered {
                        line: number,
                        path: found.path.clone(),
                        after: above.clone(),
                    });
                }
                _ => {}
            }
        }
        last = Some(found.path.clone());
        if duplicate.is_none() {
            rows.push(found);
        }
    }
    (rows, faults)
}

/// What is wrong with the first line, if anything.
fn header_fault(standard: &str, line: &str) -> Option<String> {
    let expected = header(standard);
    if line == expected {
        return None;
    }
    let prefix = format!("# canon certified {FORMAT} ");
    Some(match line.strip_prefix(&prefix) {
        Some(named) => {
            format!("the first line names {named:?}, not the file's standard {standard}")
        }
        None => format!("the first line is not {expected:?}"),
    })
}

/// One line as a row, or what is wrong with it.
fn row(line: usize, text: &str) -> Result<Row, &'static str> {
    let mut fields = text.split('\t');
    let (Some(path), Some(blob), Some(version), Some(result), Some(day), Some(reader), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return Err(
            "it is not six tab-separated fields: path, blob id, version, result, date, reader",
        );
    };
    if path.is_empty() || !path.split('/').all(is_plain_segment) || path.contains(['\r', '\\']) {
        return Err("the path is not a relative path of plain segments");
    }
    if !matches!(blob.len(), 40 | 64)
        || !blob
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err("the blob id is not 40 or 64 lowercase hex digits");
    }
    if !is_positive(version) {
        return Err("the version is not a positive integer");
    }
    let outcome = outcome(result)?;
    if !date::is_date(day) {
        return Err("the date is not YYYY-MM-DD");
    }
    if reader.is_empty() || reader.chars().any(char::is_control) {
        return Err("the reader is empty or holds a control character");
    }
    Ok(Row {
        line,
        path: path.to_owned(),
        blob: blob.to_owned(),
        version: version.to_owned(),
        outcome,
        date: day.to_owned(),
        reader: reader.to_owned(),
    })
}

/// The result field: `clean`, or `open:` and one or more `Rn`, comma-separated.
fn outcome(text: &str) -> Result<Outcome, &'static str> {
    if text == "clean" {
        return Ok(Outcome::Clean);
    }
    let Some(list) = text.strip_prefix("open:") else {
        return Err("the result is not `clean` or `open:` and rules");
    };
    let rules: Vec<&str> = list.split(',').collect();
    if rules
        .iter()
        .all(|rule| rule.strip_prefix('R').is_some_and(is_positive))
    {
        Ok(Outcome::Open(
            rules.into_iter().map(str::to_owned).collect(),
        ))
    } else {
        Err("the rules after `open:` are not `Rn`, comma-separated")
    }
}

/// Whether `text` is a positive integer with no leading zero.
fn is_positive(text: &str) -> bool {
    !text.is_empty() && !text.starts_with('0') && text.bytes().all(|byte| byte.is_ascii_digit())
}
