//! A new subgroup's four files (docs/format.md §9.3): `rules.md` with its
//! frontmatter, and `why.md`, `checks.md` and `exemplars.md`, each opened
//! with its heading and nothing else.

use super::standard::binds;
use super::template::{list_scalar, scalar};

/// What a new subgroup is written from.
pub(in crate::app::amend) struct Subgroup<'subgroup> {
    /// The subgroup's profile key, its directory.
    pub(in crate::app::amend) key: &'subgroup str,
    /// Its title.
    pub(in crate::app::amend) title: &'subgroup str,
    /// Its status.
    pub(in crate::app::amend) status: &'subgroup str,
    /// Its tags.
    pub(in crate::app::amend) tags: &'subgroup [String],
    /// The task tags it binds on.
    pub(in crate::app::amend) bind_tags: &'subgroup [String],
    /// The globs it binds on.
    pub(in crate::app::amend) globs: &'subgroup [String],
    /// The standard's short title, the `#` heading of `STD-nn.md`.
    pub(in crate::app::amend) standard: &'subgroup str,
    /// The header line of the checks table and the rule under it.
    pub(in crate::app::amend) table: &'subgroup [String],
}

/// The files of the subgroup, each its name beneath the standard's
/// directory with its text.
pub(in crate::app::amend) fn render(subgroup: &Subgroup<'_>) -> Vec<(String, String)> {
    let Subgroup {
        key,
        title,
        status,
        tags,
        bind_tags,
        globs,
        standard,
        table,
    } = subgroup;
    let mut rules = vec![
        "---".to_owned(),
        format!("subgroup: {key}"),
        format!("title: {}", scalar(title)),
        format!("status: {status}"),
    ];
    if !tags.is_empty() {
        let tags: Vec<String> = tags.iter().map(|tag| list_scalar(tag)).collect();
        rules.push(format!("tags: [{}]", tags.join(", ")));
    }
    rules.extend(binds(bind_tags, globs));
    rules.extend([
        "---".to_owned(),
        String::new(),
        format!("# {standard}: {title}"),
        String::new(),
        "## Rules".to_owned(),
        String::new(),
    ]);
    let header = if table.len() == 2 {
        table.to_vec()
    } else {
        vec!["| Rule | Gate |".to_owned(), "|---|---|".to_owned()]
    };
    vec![
        (format!("{key}/rules.md"), rules.join("\n")),
        (
            format!("{key}/why.md"),
            format!("# Why: {standard}, {title}\n"),
        ),
        (
            format!("{key}/checks.md"),
            format!("# Checks: {standard}, {title}\n\n{}\n", header.join("\n")),
        ),
        (
            format!("{key}/exemplars.md"),
            format!("# Exemplars: {standard}, {title}\n\nNone yet.\n"),
        ),
    ]
}
