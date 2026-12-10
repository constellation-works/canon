//! The `status` payload and its human view: one row per adopter and pin,
//! the table the kit's sink renders in table mode and as tab-separated
//! lines otherwise.

use cw_cli::{Cell, Column, Role, Table};
use serde::Serialize;

/// The most failing paths an adopter's integrity lists; the rest are
/// counted (STD-08: bounded output).
pub(crate) const PATHS_SHOWN: usize = 20;

/// A status reading as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatusPayload {
    /// The canon repository's root, as given.
    pub(crate) dir: String,
    /// The full commit id the canon was read at.
    pub(crate) commit: String,
    /// The canon's lint at the commit.
    pub(crate) lint: StatusLint,
    /// Each standard at the commit.
    pub(crate) standards: Vec<StatusStandard>,
    /// Each declared adopter, in declaration order.
    pub(crate) adopters: Vec<StatusAdopter>,
    /// Whether an upkeep pass is due.
    pub(crate) upkeep: StatusUpkeep,
    /// The canon's unresolved inbox items.
    pub(crate) inbox: StatusInbox,
}

/// The canon's lint, counted; `canon lint --rev` lists the problems.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatusLint {
    /// Whether the canon has no error.
    pub(crate) ok: bool,
    /// How many problems are errors.
    pub(crate) error_count: usize,
    /// How many problems are warnings.
    pub(crate) warning_count: usize,
}

/// One standard of the canon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatusStandard {
    /// `STD-nn`.
    pub(crate) id: String,
    /// Its version; `null` when its frontmatter has none the format reads.
    pub(crate) version: Option<u32>,
    /// The git tree id of its directory.
    pub(crate) tree: String,
}

/// One adopter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatusAdopter {
    /// Decisions that need review, including their stable codes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) findings: Vec<super::lint::ProblemPayload>,
    /// Distance of the active canon principles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) principles_distance: Option<&'static str>,
    /// Its name, as declared.
    pub(crate) name: String,
    /// Its clone, `<clones>/<name>`; `null` without `--clones`.
    pub(crate) clone: Option<String>,
    /// The ref read in the clone.
    #[serde(rename = "ref")]
    pub(crate) reference: String,
    /// The commit at the ref; `null` when there is none.
    pub(crate) commit: Option<String>,
    /// When the clone last fetched `ref`, RFC 3339 UTC: the ref's newest
    /// reflog entry, so a fetch that found nothing new leaves no mark and
    /// the time may be older than the last fetch. `status` fetches
    /// nothing, so every reading of the clone is as of this time; `null`
    /// when it is unknown (a clone never fetched since it was made, or no
    /// ref).
    pub(crate) fetched: Option<String>,
    /// `read` or `unread`.
    pub(crate) state: &'static str,
    /// Why it is unread: `no_clones`, `not_cloned`, `ref_unavailable`,
    /// `not_adopting` or `unreadable`; `null` when read.
    pub(crate) reason: Option<&'static str>,
    /// The error code of an `unreadable` adopter; `null` otherwise.
    pub(crate) error: Option<&'static str>,
    /// For an adopter of a format this tool does not read, the sentence
    /// naming the file, the format found and the format read; `null`
    /// otherwise.
    pub(crate) detail: Option<String>,
    /// Whether the copy has a `canon.lock`; `null` when unread.
    pub(crate) lock: Option<bool>,
    /// The canon commit `canon.lock` pins; `null` when unread or without a
    /// lock.
    pub(crate) locked_commit: Option<String>,
    /// Whether that commit is on the canon's origin, as of the canon
    /// repository's last fetch: `false` for a pin no published canon has;
    /// `null` when unread, without a lock, when the canon repository has no
    /// `origin` ref to read, or when it is a shallow clone whose history
    /// cannot show a ref reaching the commit.
    pub(crate) published: Option<bool>,
    /// Each pin, in id order; empty when unread.
    pub(crate) pins: Vec<StatusPin>,
    /// Whether the copy is intact; `null` when unread.
    pub(crate) integrity: Option<StatusIntegrity>,
    /// Whether the instruction file holds the managed block; `null` when
    /// unread.
    pub(crate) block: Option<bool>,
    /// The check scripts of its pinned standards that differ between its
    /// pin and the canon; empty when none does, or when unread.
    pub(crate) scripts: Vec<StatusScript>,
    /// The total its `canon.baseline` records for each rule, read from git
    /// objects; empty without a baseline, or when unread.
    pub(crate) baseline: Vec<StatusBaseline>,
    /// The error code when its `canon.baseline` could not be read; absent
    /// otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) baseline_error: Option<&'static str>,
}

/// One check script that differs between an adopter's pin and the canon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatusScript {
    /// Its path under the adopter's vendored directory.
    pub(crate) path: String,
    /// `added` (the canon has it, the pin does not), `changed` or `removed`
    /// (the pin has it, the canon does not).
    pub(crate) change: &'static str,
}

/// The findings an adopter's baseline tolerates for one rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatusBaseline {
    /// `STD-nn §Rn`.
    pub(crate) rule: String,
    /// The count, summed over its paths.
    pub(crate) count: u64,
}

/// One pin against the canon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatusPin {
    /// `STD-nn`.
    pub(crate) id: String,
    /// The version pinned.
    pub(crate) pinned: u32,
    /// The canon's version, as `check` names it; `null` when the canon
    /// lacks the standard or its version cannot be read.
    pub(crate) current: Option<u32>,
    /// The canon's version less the pinned one, negative when ahead;
    /// `null` when the canon lacks it.
    pub(crate) behind: Option<i64>,
    /// `current`, `behind`, `editorial`, `ahead`, `missing` or
    /// `unreadable`.
    pub(crate) distance: &'static str,
}

/// Whether a copy is intact, as its `check.sh` judges it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatusIntegrity {
    /// `ok`, `tampered`, `not_checked` or `legacy_layout`.
    pub(crate) state: &'static str,
    /// The first failing paths, relative to the adopter's root.
    pub(crate) paths: Vec<String>,
    /// How many more paths fail than are listed.
    pub(crate) paths_omitted: usize,
}

/// Whether an upkeep pass is due.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatusUpkeep {
    /// The normative changes between passes; `null` when not configured.
    pub(crate) every: Option<u32>,
    /// The normative changes since the last pass; `null` when they cannot
    /// be counted.
    pub(crate) changes: Option<u32>,
    /// Whether a pass is due; `null` when not configured or not counted.
    pub(crate) due: Option<bool>,
    /// The commit of the last pass; `null` when there was none.
    pub(crate) since: Option<String>,
    /// Why the changes cannot be counted: `shallow_clone`; `null` when
    /// they are.
    pub(crate) unknown: Option<&'static str>,
}

/// The canon's unresolved inbox items (open and drafted), by kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatusInbox {
    /// Unresolved gaps; `null` when the inbox could not be read.
    pub(crate) gap: Option<usize>,
    /// Unresolved misses; `null` when the inbox could not be read.
    pub(crate) miss: Option<usize>,
    /// Unresolved corrections; `null` when the inbox could not be read.
    pub(crate) correction: Option<usize>,
    /// The unresolved item filed first; `null` when there is none.
    pub(crate) oldest: Option<StatusOldest>,
    /// Stored rows isolated as bad, of any canon; `null` when the inbox
    /// could not be read.
    pub(crate) bad: Option<usize>,
    /// The store's error code when the inbox could not be read; else
    /// `null`.
    pub(crate) error: Option<&'static str>,
}

/// The unresolved item filed first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct StatusOldest {
    /// Its id.
    pub(crate) id: String,
    /// Its kind.
    pub(crate) kind: &'static str,
    /// When it was filed, RFC 3339 UTC.
    pub(crate) filed: String,
}

/// One row per adopter and pin, `ADOPTER  STANDARD  PINNED  CANON
/// DISTANCE  INTEGRITY  BLOCK  PUBLISHED`. An unread adopter, or one with
/// no pin, is one row, with the reason in `DISTANCE` when unread.
pub(super) fn to_table(status: &StatusPayload) -> Table {
    let mut table = Table::new([
        Column::new("ADOPTER"),
        Column::new("STANDARD"),
        Column::new("PINNED"),
        Column::new("CANON"),
        Column::new("DISTANCE"),
        Column::new("INTEGRITY"),
        Column::new("BLOCK"),
        Column::new("PUBLISHED"),
    ]);
    let dash = || Cell::new("-");
    for adopter in &status.adopters {
        let integrity = adopter.integrity.as_ref().map_or_else(dash, |integrity| {
            let role = if integrity.state == "tampered" {
                Role::Error
            } else {
                Role::Neutral
            };
            Cell::new(integrity.state).role(role)
        });
        let block = adopter.block.map_or_else(dash, |block| {
            if block {
                Cell::new("yes")
            } else {
                Cell::new("no").role(Role::Error)
            }
        });
        let published = adopter.published.map_or_else(dash, |published| {
            if published {
                Cell::new("yes")
            } else {
                Cell::new("no").role(Role::Error)
            }
        });
        if adopter.pins.is_empty() {
            table.push([
                Cell::new(adopter.name.clone()),
                dash(),
                dash(),
                dash(),
                adopter
                    .reason
                    .map_or_else(dash, |reason| Cell::new(reason).role(Role::Warn)),
                integrity,
                block,
                published,
            ]);
            continue;
        }
        for pin in &adopter.pins {
            let role = if pin.distance == "current" {
                Role::Neutral
            } else {
                Role::Warn
            };
            table.push([
                Cell::new(adopter.name.clone()),
                Cell::new(pin.id.clone()),
                Cell::new(pin.pinned.to_string()),
                pin.current
                    .map_or_else(dash, |canon| Cell::new(canon.to_string())),
                Cell::new(pin.distance).role(role),
                integrity.clone(),
                block.clone(),
                published.clone(),
            ]);
        }
    }
    table
}
