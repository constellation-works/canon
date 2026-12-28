//! A format 2 standard read into its parts (docs/format.md §9.3): the common
//! part in `STD-nn.md` and one subgroup per `<key>/` directory, each with
//! its status, its rule and principle bullets, and the numbers its `why.md`
//! and `checks.md` name.

use std::collections::{BTreeMap, BTreeSet};

use super::rule::{self, Bullet};
use super::{Tree, frontmatter};

/// The files a subgroup directory holds, exactly.
pub const SUBGROUP_FILES: [&str; 4] = ["rules.md", "why.md", "checks.md", "exemplars.md"];

/// A subgroup's rules file, beneath its directory.
pub const SUBGROUP_RULES: &str = "rules.md";

/// The statuses a standard takes.
pub const STANDARD_STATUSES: [&str; 3] = ["draft", "active", "deprecated"];

/// The statuses a subgroup takes.
pub const SUBGROUP_STATUSES: [&str; 4] = ["draft", "active", "deprecated", "retired"];

/// The directory of a standard that holds its check scripts, never a
/// subgroup.
const CHECKS: &str = "checks";

/// One part of a standard: its common part or one subgroup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The subgroup's profile key; `None` for the common part.
    pub key: Option<String>,
    /// The rules file, relative to the standard's directory: `STD-nn.md` or
    /// `<key>/rules.md`.
    pub file: String,
    /// The rules file's text; empty when it is missing.
    pub text: String,
    /// The frontmatter `status`, when given.
    pub status: Option<String>,
    /// The rule bullets, in order.
    pub rules: Vec<Bullet>,
    /// The principle bullets, in order.
    pub principles: Vec<Bullet>,
    /// Each rule number the part's `why.md` names, with its entries.
    pub why: BTreeMap<u32, String>,
    /// Each rule number the part's `checks.md` has a row for.
    pub checks: BTreeSet<u32>,
}

impl Part {
    /// `common`, or the subgroup's key.
    #[must_use]
    pub fn name(&self) -> &str {
        self.key.as_deref().unwrap_or("common")
    }

    /// Whether the part is a draft, which every reader skips.
    #[must_use]
    pub fn is_draft(&self) -> bool {
        self.status.as_deref() == Some("draft")
    }

    /// Whether the part is retired, which the charter minimums skip.
    #[must_use]
    pub fn is_retired(&self) -> bool {
        self.status.as_deref() == Some("retired")
    }
}

/// Whether this part can bind in a repository with this effective profile.
#[must_use]
pub fn applies(
    part: &Part,
    id: &str,
    adopt: &super::config::Adopt,
    keys: &BTreeSet<String>,
) -> bool {
    matches!(part.status.as_deref(), Some("active" | "deprecated"))
        && frontmatter::items(&part.text, "applies")
            .is_none_or(|applies| applies.iter().any(|key| keys.contains(key)))
        && part.key.as_ref().is_none_or(|key| keys.contains(key))
        && !adopt.declined.iter().any(|decline| {
            decline.standard == id && (decline.subgroup.is_none() || decline.subgroup == part.key)
        })
}

/// The subgroup directories of the standard in `directory`: every directory
/// beneath it but `checks/`, by name.
#[must_use]
pub fn subgroups(tree: &Tree, directory: &str) -> BTreeSet<String> {
    let prefix = format!("{directory}/");
    tree.files
        .keys()
        .filter_map(|path| path.strip_prefix(&prefix))
        .filter_map(|rel| rel.split_once('/').map(|(first, _)| first))
        .filter(|first| *first != CHECKS)
        .map(str::to_owned)
        .collect()
}

/// The parts of the standard in `directory`: the common part read from
/// `rules_file`, then each subgroup by key. A subgroup without its rules
/// file is a part with no text, so its layout problem is the only one.
#[must_use]
pub fn parts(tree: &Tree, directory: &str, rules_file: &str) -> Vec<Part> {
    let text = |rel: &str| tree.text(&format!("{directory}/{rel}")).unwrap_or_default();
    let mut found = vec![read(
        None,
        rules_file.to_owned(),
        &text(rules_file),
        &text("why.md"),
        &text("checks.md"),
    )];
    for key in subgroups(tree, directory) {
        let file = format!("{key}/{SUBGROUP_RULES}");
        let main = text(&file);
        let why = text(&format!("{key}/why.md"));
        let checks = text(&format!("{key}/checks.md"));
        found.push(read(Some(key), file, &main, &why, &checks));
    }
    found
}

/// One part from its rules file, `why.md` and `checks.md`.
fn read(key: Option<String>, file: String, main: &str, why: &str, checks: &str) -> Part {
    let status = frontmatter::fields(main)
        .get("status")
        .filter(|status| !status.is_empty())
        .cloned();
    Part {
        key,
        file,
        text: main.to_owned(),
        status,
        rules: rule::bullets(main),
        principles: rule::principle_bullets(main),
        why: rule::why_entries(why),
        checks: rule::in_checks(checks),
    }
}
