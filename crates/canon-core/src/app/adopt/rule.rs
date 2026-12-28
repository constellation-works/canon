//! Which standards a canon offers: the ones it has and has not retired.

use std::collections::BTreeSet;

use super::Offered;
use crate::format::config::Canon;
use crate::format::vendor::{Refusal, directories, select};
use crate::format::{Tree, frontmatter};

/// Refuse the first of `ids` that `canon` retired or that `tree`, its files,
/// does not have.
pub(super) fn offers(canon: &Canon, tree: &Tree, ids: &[String]) -> Result<(), Refusal> {
    if let Some(id) = ids.iter().find(|id| canon.is_retired(id)) {
        return Err(Refusal::Retired {
            id: id.clone(),
            into: successor(canon, id),
        });
    }
    select(tree, ids).map(|_| ())
}

/// Each standard `canon` offers in `tree`, in id order, marked when
/// `declared` lists it.
pub(super) fn offered(canon: &Canon, tree: &Tree, declared: &[String]) -> Vec<Offered> {
    let mut found = Vec::new();
    for ((_, id), names) in directories(tree) {
        if canon.is_retired(&id) {
            continue;
        }
        for directory in names {
            let main = tree
                .text(&format!("{directory}/{id}.md"))
                .unwrap_or_default();
            let fields = frontmatter::fields(&main);
            let field = |key: &str| fields.get(key).filter(|value| !value.is_empty()).cloned();
            found.push(Offered {
                id: id.clone(),
                version: frontmatter::version(&fields),
                title: field("title"),
                status: field("status"),
                declared: declared.contains(&id),
            });
        }
    }
    found
}

/// Where the rules of the retired `id` went: the standard its entry names,
/// or the standards and principles a format 2 entry's rules moved to.
fn successor(canon: &Canon, id: &str) -> Option<String> {
    let entry = canon.retired_for(id, None)?;
    if entry.into.is_some() {
        return entry.into.clone();
    }
    let holders: BTreeSet<&str> = entry
        .rules
        .iter()
        .flat_map(|rules| rules.values().flatten())
        .map(|rule| rule.split_once(" §").map_or(rule.as_str(), |(id, _)| id))
        .collect();
    (!holders.is_empty()).then(|| holders.into_iter().collect::<Vec<_>>().join(", "))
}
