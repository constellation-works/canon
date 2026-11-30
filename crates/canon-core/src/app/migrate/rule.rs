//! What `migrate` writes for each standard, as a pure function over the
//! standards' files (docs/design/canon/2_design.md §14 step 1): each rule's
//! state and cluster from its bullet, its check kind from its `checks.md`
//! row, its origin from its `why.md` entry, and when it was added and last
//! changed from the `CHANGELOG.md` entries that name it.

use super::Counts;
use crate::format::Tree;
use crate::format::frontmatter;
use crate::format::rule::{self, Bullet, Release};
use std::collections::BTreeSet;

/// The marker of a scribe `standard` entry in a reason, before its number.
const SCRIBE: &str = "scribe standard-";

/// Uppercase prefixes of a `PREFIX-<digits>` token that name a document or
/// an encoding rather than a record.
const NOT_RECORDS: [&str; 6] = ["STD", "RB", "SHA", "UTF", "ISO", "RFC"];

/// A standard's migrated facts: its index file and what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Migrated {
    /// `STD-nn`.
    pub(super) id: String,
    /// The directory, `STD-nn-<slug>`.
    pub(super) directory: String,
    /// The text of `rules.toml`.
    pub(super) index: String,
    /// The counts the index holds.
    pub(super) counts: Counts,
}

/// What enforces a rule, read from its `checks.md` cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Check {
    /// The cell is `review-only` or starts with it.
    Review,
    /// The cell names a gate.
    Local,
    /// The cell names a gate and also says review-only.
    Partial,
}

/// Why a rule exists, read from its `why.md` entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    /// The entry cites a scribe `standard` entry.
    Direction,
    /// The entry cites another record.
    Incident,
    /// The entry cites no record.
    Unrecorded,
}

/// A version and its date.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    /// The standard's version.
    version: u32,
    /// `YYYY-MM-DD`.
    date: String,
}

/// One rule's facts, ready to write.
struct Entry<'bullet> {
    /// Its bullet.
    bullet: &'bullet Bullet,
    /// What enforces it.
    check: Check,
    /// Why it exists.
    origin: Origin,
    /// The records its reason cites.
    refs: Vec<String>,
    /// When it was added and last changed.
    dates: Dates,
    /// When it was retired, for a retired bullet.
    retired: Option<Stamp>,
}

impl Entry<'_> {
    /// Add this rule to `counts`.
    fn count(&self, counts: &mut Counts) {
        counts.rules += 1;
        counts.retired += usize::from(self.bullet.retired);
        match self.check {
            Check::Review => counts.review += 1,
            Check::Local => counts.local += 1,
            Check::Partial => {
                counts.local += 1;
                counts.partial += 1;
            }
        }
        match self.origin {
            Origin::Direction => counts.direction += 1,
            Origin::Incident => counts.incident += 1,
            Origin::Unrecorded => counts.unrecorded += 1,
        }
        counts.undated += usize::from(self.dates.added.is_none());
    }

    /// Append this rule's table to `out`.
    fn write(&self, out: &mut String) {
        let bullet = self.bullet;
        out.push_str(&format!("[R{}]\n", bullet.number));
        let state = if bullet.retired { "retired" } else { "live" };
        out.push_str(&format!("state = \"{state}\"\n"));
        if let Some(cluster) = &bullet.cluster {
            out.push_str(&format!("cluster = {}\n", quoted(cluster)));
        }
        match &self.dates.added {
            Some(added) => out.push_str(&format!("added = {}\n", stamp(added))),
            None => out.push_str("added = \"unknown\"\n"),
        }
        if let Some(changed) = &self.dates.changed {
            out.push_str(&format!("changed = {}\n", stamp(changed)));
        }
        if let Some(retired) = &self.retired {
            out.push_str(&format!("retired = {}\n", stamp(retired)));
        }
        let origin = match self.origin {
            Origin::Direction => "direction",
            Origin::Incident => "incident",
            Origin::Unrecorded => "unrecorded",
        };
        out.push_str(&format!("origin = \"{origin}\"\n"));
        if !self.refs.is_empty() {
            let refs: Vec<String> = self.refs.iter().map(|value| quoted(value)).collect();
            out.push_str(&format!("refs = [{}]\n", refs.join(", ")));
        }
        let check = match self.check {
            Check::Review => "review",
            Check::Local | Check::Partial => "local",
        };
        out.push_str(&format!("check = \"{check}\"\n"));
        if self.check == Check::Partial {
            out.push_str("partial = true\n");
        }
    }
}

/// When a rule was added and last changed, from the changelog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Dates {
    /// The entry that added it; `None` when no entry says so.
    added: Option<Stamp>,
    /// The latest later entry that names it.
    changed: Option<Stamp>,
}

impl Dates {
    /// The dates of rule `number` of standard `id`. The earliest dated
    /// entry naming the rule added it when it is the changelog's first
    /// version or says it adds the rule; otherwise when it was added is
    /// unknown, and that entry is a change. The latest dated entry after the
    /// addition that names the rule is its last change.
    fn read(releases: &[Release], first_version: Option<u32>, id: &str, number: u32) -> Self {
        let mut naming: Vec<(&Release, bool)> = releases
            .iter()
            .filter(|release| release.date.is_some())
            .filter_map(|release| {
                let clauses = naming_clauses(&release.text, id, number);
                (!clauses.is_empty()).then(|| {
                    let adds = Some(release.version) == first_version
                        || clauses.iter().any(|clause| says_added(clause));
                    (release, adds)
                })
            })
            .collect();
        naming.sort_by_key(|(release, _)| release.version);
        let Some(&(earliest, adds)) = naming.first() else {
            return Self::default();
        };
        let added = adds.then(|| dated(earliest));
        let floor = added.as_ref().map_or(0, |stamp| stamp.version);
        let changed = naming
            .iter()
            .rev()
            .map(|(release, _)| *release)
            .find(|release| release.version > floor)
            .map(dated);
        Self { added, changed }
    }
}

/// Every standard under `tree` that has a rules file, in directory order,
/// with the `rules.toml` that records what its prose says.
pub(super) fn standards(tree: &Tree) -> Vec<Migrated> {
    let directories: BTreeSet<&str> = tree
        .files
        .keys()
        .filter_map(|path| path.split_once('/'))
        .filter(|(directory, file)| {
            standard_id(directory).is_some_and(|id| *file == format!("{id}.md"))
        })
        .map(|(directory, _)| directory)
        .collect();
    directories
        .into_iter()
        .filter_map(|directory| {
            let id = standard_id(directory)?;
            Some(standard(tree, directory, &id))
        })
        .collect()
}

/// The `rules.toml` of one standard.
fn standard(tree: &Tree, directory: &str, id: &str) -> Migrated {
    let read = |file: &str| {
        tree.text(&format!("{directory}/{file}"))
            .unwrap_or_default()
    };
    let rules_file = read(&format!("{id}.md"));
    let fields = frontmatter::fields(&rules_file);
    let updated = fields
        .get("updated_date")
        .filter(|date| crate::format::index::is_date(date))
        .cloned();
    let why = rule::why_entries(&read("why.md"));
    let checks = rule::checks_cells(&read("checks.md"));
    let releases = rule::releases(&read("CHANGELOG.md"));
    let first_version = releases.iter().map(|release| release.version).min();
    let mut counts = Counts::default();
    let mut index = String::new();
    let mut seen = BTreeSet::new();
    for bullet in rule::bullets(&rules_file) {
        if !seen.insert(bullet.number) {
            continue;
        }
        let reason = why.get(&bullet.number).map_or("", String::as_str);
        let cell = checks.get(&bullet.number).map_or("", String::as_str);
        let dates = Dates::read(&releases, first_version, id, bullet.number);
        let entry = Entry {
            bullet: &bullet,
            check: check(cell),
            origin: origin(reason),
            refs: records(reason),
            dates,
            retired: retired(&bullet, &releases, updated.as_deref()),
        };
        entry.count(&mut counts);
        if !index.is_empty() {
            index.push('\n');
        }
        entry.write(&mut index);
    }
    Migrated {
        id: id.to_owned(),
        directory: directory.to_owned(),
        index,
        counts,
    }
}

/// The stamp of a dated release.
fn dated(release: &Release) -> Stamp {
    Stamp {
        version: release.version,
        date: release.date.clone().unwrap_or_default(),
    }
}

/// The clauses of a changelog entry that name rule `number` of `id`. A
/// clause ends at `;`, `:`, `.`, `(` or `)`; inside one, the numbers after
/// another standard's id are that standard's and are not counted.
fn naming_clauses(text: &str, id: &str, number: u32) -> Vec<String> {
    text.split([';', ':', '.', '(', ')', '\n'])
        .filter(|clause| rule::numbers(own_part(clause, id)).contains(&number))
        .map(str::to_owned)
        .collect()
}

/// The part of `clause` before the first id of a standard other than `id`.
fn own_part<'clause>(clause: &'clause str, id: &str) -> &'clause str {
    let mut from = 0;
    while let Some(offset) = clause[from..].find("STD-") {
        let start = from + offset;
        let digits = clause[start + 4..]
            .find(|character: char| !character.is_ascii_digit())
            .map_or(clause.len(), |end| start + 4 + end);
        if digits > start + 4 && &clause[start..digits] != id {
            return &clause[..start];
        }
        from = start + 4;
    }
    clause
}

/// Whether a clause says it adds a rule, read word by word: "adds R3",
/// "Add R3", "R3 added", "New rule R3", "initial publication", but not
/// "R3 adds that" or a word that only contains "add", such as "padding".
fn says_added(clause: &str) -> bool {
    let lower = clause.to_lowercase();
    let words: Vec<&str> = lower
        .split(|character: char| !character.is_alphabetic())
        .filter(|word| !word.is_empty())
        .collect();
    words.iter().enumerate().any(|(at, word)| match *word {
        "add" | "added" | "adding" | "initial" | "publication" => true,
        "adds" => words.get(at + 1) != Some(&"that"),
        "new" => words.get(at + 1) == Some(&"rule"),
        _ => false,
    })
}

/// The check kind a `checks.md` row's cells give: `review-only` alone or
/// first is `review`; a gate that also says review-only is a partial
/// `local`; anything else is `local`. A rule with no row is `review`, and
/// the lint reports the missing row.
fn check(cell: &str) -> Check {
    let lower = cell.trim().to_lowercase();
    if lower.is_empty() || lower.starts_with("review-only") {
        Check::Review
    } else if lower.contains("review-only") {
        Check::Partial
    } else {
        Check::Local
    }
}

/// The origin a reason gives: a scribe `standard` entry is the owner's
/// direction, any other record an incident, none unrecorded.
fn origin(reason: &str) -> Origin {
    if reason.contains(SCRIBE) {
        Origin::Direction
    } else if records(reason).is_empty() {
        Origin::Unrecorded
    } else {
        Origin::Incident
    }
}

/// Every record a reason cites, in order of first appearance and once
/// each: scribe `standard-N` entries, `PREFIX-N` ids, `owner/repo#N` and
/// `#N` pull requests, and `commit <hex>` commits.
fn records(reason: &str) -> Vec<String> {
    let mut found: Vec<(usize, String)> = Vec::new();
    let bytes = reason.as_bytes();
    let boundary = |at: usize| {
        at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || matches!(bytes[at - 1], b'-' | b'_'))
    };
    for (start, _) in reason.match_indices(SCRIBE) {
        let after = start + SCRIBE.len();
        let end = digits_end(bytes, after);
        if end > after {
            found.push((start, reason[start + "scribe ".len()..end].to_owned()));
        }
    }
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at].is_ascii_uppercase() && boundary(at) {
            let word_end = (at..bytes.len())
                .find(|&next| !(bytes[next].is_ascii_uppercase() || bytes[next].is_ascii_digit()))
                .unwrap_or(bytes.len());
            if bytes.get(word_end) == Some(&b'-') {
                let mut end = digits_end(bytes, word_end + 1);
                // A record id may hold several groups, as `F2026-09-203`.
                while end > word_end + 1
                    && bytes.get(end) == Some(&b'-')
                    && bytes.get(end + 1).is_some_and(u8::is_ascii_digit)
                {
                    end = digits_end(bytes, end + 1);
                }
                let prefix = &reason[at..word_end];
                let bounded = bytes
                    .get(end)
                    .is_none_or(|next| !next.is_ascii_alphanumeric());
                if end > word_end + 1 && bounded && !NOT_RECORDS.contains(&prefix) {
                    found.push((at, reason[at..end].to_owned()));
                }
            }
            at = word_end.max(at + 1);
            continue;
        }
        if bytes[at] == b'#' {
            let end = digits_end(bytes, at + 1);
            if end > at + 1
                && bytes
                    .get(end)
                    .is_none_or(|next| !next.is_ascii_alphanumeric())
            {
                let start = repository_start(bytes, at);
                if start == at && !boundary(at) {
                    at = end;
                    continue;
                }
                found.push((start, reason[start..end].to_owned()));
            }
            at = end.max(at + 1);
            continue;
        }
        at += 1;
    }
    for (start, _) in reason.match_indices("commit ") {
        let after = start + "commit ".len();
        let end = (after..bytes.len())
            .find(|&next| !bytes[next].is_ascii_hexdigit() || bytes[next].is_ascii_uppercase())
            .unwrap_or(bytes.len());
        let bounded = bytes
            .get(end)
            .is_none_or(|next| !next.is_ascii_alphanumeric());
        if (7..=40).contains(&(end - after)) && bounded {
            found.push((after, reason[after..end].to_owned()));
        }
    }
    found.sort_by_key(|(start, _)| *start);
    let mut seen = BTreeSet::new();
    found
        .into_iter()
        .map(|(_, record)| record)
        .filter(|record| seen.insert(record.clone()))
        .collect()
}

/// Where an `owner/repo` or a `repo` before the `#` at `hash` starts, or
/// `hash` itself when there is none.
fn repository_start(bytes: &[u8], hash: usize) -> usize {
    let name = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.');
    let mut start = hash;
    let mut slashes = 0;
    while start > 0 && (name(bytes[start - 1]) || bytes[start - 1] == b'/') {
        if bytes[start - 1] == b'/' {
            slashes += 1;
        }
        start -= 1;
    }
    if slashes <= 1 && start < hash && bytes[start] != b'/' && bytes[hash - 1] != b'/' {
        start
    } else {
        hash
    }
}

/// The end of the run of ASCII digits starting at `from`.
fn digits_end(bytes: &[u8], from: usize) -> usize {
    (from..bytes.len())
        .find(|&next| !bytes[next].is_ascii_digit())
        .unwrap_or(bytes.len())
}

/// When a retired bullet was retired: the version its `*Retired in vN.*`
/// names, dated by that version's changelog entry, or by the standard's
/// `updated_date` when the entry has no date.
fn retired(bullet: &Bullet, releases: &[Release], updated: Option<&str>) -> Option<Stamp> {
    if !bullet.retired {
        return None;
    }
    let digits = bullet.text.strip_prefix("*Retired in v")?;
    let end = digits
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(digits.len());
    let version: u32 = digits[..end].parse().ok()?;
    let date = releases
        .iter()
        .find(|release| release.version == version)
        .and_then(|release| release.date.clone())
        .or_else(|| updated.map(str::to_owned))?;
    Some(Stamp { version, date })
}

/// The id `STD-nn` of a directory named `STD-nn-<slug>`.
fn standard_id(directory: &str) -> Option<String> {
    let rest = directory.strip_prefix("STD-")?;
    let (digits, slug) = rest.split_once('-')?;
    let valid = digits.len() >= 2
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && !slug.is_empty()
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    valid.then(|| format!("STD-{digits}"))
}

/// A stamp as an inline TOML table.
fn stamp(stamp: &Stamp) -> String {
    format!(
        "{{ version = {}, date = {} }}",
        stamp.version,
        quoted(&stamp.date)
    )
}

/// `text` as a TOML basic string.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            control if control.is_control() => {
                out.push_str(&format!("\\u{:04X}", u32::from(control)));
            }
            plain => out.push(plain),
        }
    }
    out.push('"');
    out
}
