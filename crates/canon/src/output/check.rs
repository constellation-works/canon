//! The `check` payload and its human view: what the script printed, then
//! each pin's distance from the canon.

use serde::Serialize;
use std::fmt::Write as _;

/// A check as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckPayload {
    /// The root checked, as given.
    pub(crate) root: String,
    /// The vendored directory.
    pub(crate) path: String,
    /// The script's exit code; `null` when it did not exit on its own.
    pub(crate) exit: Option<i32>,
    /// What it printed, stdout and stderr merged, one entry per line.
    pub(crate) lines: Vec<String>,
    /// The canon commit the pins were measured against; `null` when no
    /// canon is reachable.
    pub(crate) canon: Option<CheckCanon>,
    /// Each pin, measured; empty without a canon.
    pub(crate) standards: Vec<CheckStandard>,
    /// The baseline compared with the base commit's; `null` without
    /// `--base`.
    pub(crate) base: Option<CheckBase>,
}

/// The baseline compared with the base commit's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckBase {
    /// The base, as given.
    pub(crate) rev: String,
    /// The full commit id it names.
    pub(crate) commit: String,
    /// Each entry new or higher than at the base that a moved pin admits.
    pub(crate) admitted: Vec<CheckRaised>,
}

/// A baseline entry new or higher than at the base commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckRaised {
    /// `STD-nn §Rn`.
    pub(crate) rule: String,
    /// The path, relative to the root.
    pub(crate) path: String,
    /// Its count in the working tree.
    pub(crate) count: u64,
    /// Its count at the base; `null` when it had no entry.
    pub(crate) was: Option<u64>,
}

/// The canon commit measured against.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckCanon {
    /// The canon's URL.
    pub(crate) url: String,
    /// The full commit id.
    pub(crate) commit: String,
}

/// One pin, measured.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CheckStandard {
    /// `STD-nn`.
    pub(crate) id: String,
    /// The pinned version.
    pub(crate) pinned: u32,
    /// The version at the canon commit; `null` when it has none.
    pub(crate) current: Option<u32>,
    /// `current`, `behind`, `editorial`, `ahead` or `missing`.
    pub(crate) distance: String,
}

/// The script's lines, then, with a canon, one line per pin:
/// `STD-nn  v<pinned>  v<current>  <distance>`, then, with a base, one line
/// for the comparison and one per entry a moved pin admitted.
pub(super) fn to_text(check: &CheckPayload) -> String {
    let mut text = check.lines.join("\n");
    if let Some(canon) = &check.canon {
        let _ = write!(text, "\n\nagainst {} at {}:", canon.url, canon.commit);
        for standard in &check.standards {
            let current = standard
                .current
                .map_or_else(|| "-".to_owned(), |version| format!("v{version}"));
            let _ = write!(
                text,
                "\n  {}  v{}  {current}  {}",
                standard.id, standard.pinned, standard.distance
            );
        }
    }
    if let Some(base) = &check.base {
        let _ = write!(
            text,
            "\n\ncanon.baseline against {} at {}: not raised",
            base.rev, base.commit
        );
        for entry in &base.admitted {
            let was = entry
                .was
                .map_or_else(|| "new".to_owned(), |was| format!("was {was}"));
            let _ = write!(
                text,
                "\n  admitted  {}  {}  {} ({was})",
                entry.rule, entry.path, entry.count
            );
        }
    }
    text
}
