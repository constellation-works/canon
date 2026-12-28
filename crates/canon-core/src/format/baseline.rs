//! An adopter's `canon.baseline` (docs/format.md §7.1): the findings it
//! tolerates, as one `STD-nn §Rn`, count and path per line, tab-separated.
//! [`parse`] reads the text and names each malformed line and each repeated
//! key; the generated `check.sh` makes the same comparison in `sh` and `awk`.

use std::collections::BTreeMap;

use super::adopt;

/// The file beside `canon.toml` that holds the baseline.
pub const FILE: &str = "canon.baseline";

/// One line that held a count: the rule it is for, how many findings of
/// that rule the path may keep, and the path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The 1-based line of the file.
    pub line: usize,
    /// The rule, `STD-nn §Rn`.
    pub rule: String,
    /// The tolerated findings, at least 1.
    pub count: String,
    /// The path the findings are in, relative to the repository root.
    pub path: String,
}

/// What is wrong with one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The line is not `STD-nn §Rn`, a tab, a positive count, a tab and a
    /// path; `why` says which part.
    Malformed {
        /// The 1-based line.
        line: usize,
        /// What is wrong with it.
        why: &'static str,
    },
    /// The line repeats the rule and path of an earlier line.
    Duplicate {
        /// The 1-based line.
        line: usize,
        /// The line of the first entry for the key.
        first: usize,
        /// The repeated rule.
        rule: String,
        /// The repeated path.
        path: String,
    },
}

/// The findings a baseline tolerates for one rule, over every path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Total {
    /// The rule, `STD-nn §Rn`.
    pub rule: String,
    /// The tolerated findings, summed over the paths.
    pub count: u64,
}

/// The entries of `text` and every fault in it. A faulty line gives no
/// entry; a repeated key keeps its first entry. Only a line feed ends a line:
/// a carriage return before it stays in the line and makes it malformed, as
/// the generated `check.sh` reads it.
#[must_use]
pub fn parse(text: &str) -> (Vec<Entry>, Vec<Fault>) {
    let mut entries: Vec<Entry> = Vec::new();
    let mut faults = Vec::new();
    let mut seen: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (index, raw) in text.split_inclusive('\n').enumerate() {
        let number = index + 1;
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        match entry(number, line) {
            Err(why) => faults.push(Fault::Malformed { line: number, why }),
            Ok(found) => {
                let key = (found.rule.clone(), found.path.clone());
                if let Some(first) = seen.get(&key) {
                    faults.push(Fault::Duplicate {
                        line: number,
                        first: *first,
                        rule: found.rule,
                        path: found.path,
                    });
                } else {
                    seen.insert(key, number);
                    entries.push(found);
                }
            }
        }
    }
    (entries, faults)
}

/// The total of each rule `entries` holds, in the order the file sorts them.
#[must_use]
pub fn totals(entries: &[Entry]) -> Vec<Total> {
    let mut sums: BTreeMap<(usize, &str, u32), (&str, u64)> = BTreeMap::new();
    for entry in entries {
        let (length, standard, number, _) = key(&entry.rule, "");
        let count = entry.count.parse::<u64>().unwrap_or(u64::MAX);
        let sum = sums
            .entry((length, standard, number))
            .or_insert((&entry.rule, 0));
        sum.1 = sum.1.saturating_add(count);
    }
    sums.into_values()
        .map(|(rule, count)| Total {
            rule: rule.to_owned(),
            count,
        })
        .collect()
}

/// The text of a baseline holding `entries`: one line each, in [`key`]
/// order, each ended by a line feed; empty for none. Each entry's `line` is
/// ignored.
#[must_use]
pub fn render(entries: &[Entry]) -> String {
    let mut sorted: Vec<&Entry> = entries.iter().collect();
    sorted.sort_by(|left, right| key(&left.rule, &left.path).cmp(&key(&right.rule, &right.path)));
    sorted
        .into_iter()
        .map(|entry| format!("{}\t{}\t{}\n", entry.rule, entry.count, entry.path))
        .collect()
}

/// Where the entry for `rule` and `path` sorts in the file: by standard
/// (`STD-9` before `STD-10`), by the rule's number, then by path, byte by
/// byte.
#[must_use]
pub fn key<'entry>(
    rule: &'entry str,
    path: &'entry str,
) -> (usize, &'entry str, u32, &'entry [u8]) {
    let (standard, number) = rule
        .split_once(" §R")
        .map_or((rule, 0), |(standard, number)| {
            (standard, number.parse().unwrap_or(u32::MAX))
        });
    (standard.len(), standard, number, path.as_bytes())
}

/// One line as an entry, or what is wrong with it.
fn entry(line: usize, text: &str) -> Result<Entry, &'static str> {
    let mut fields = text.split('\t');
    let (Some(rule), Some(count), Some(path), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return Err("it is not three tab-separated fields: rule, count, path");
    };
    if adopt::parse_citation(rule).is_none_or(|cited| cited.version.is_some()) {
        return Err("the rule is not `STD-nn §Rn`");
    }
    if count.is_empty()
        || count.starts_with('0')
        || !count.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err("the count is not a positive integer");
    }
    if path.is_empty() || path.contains('\r') {
        return Err("the path is empty or holds a carriage return");
    }
    Ok(Entry {
        line,
        rule: rule.to_owned(),
        count: count.to_owned(),
        path: path.to_owned(),
    })
}
