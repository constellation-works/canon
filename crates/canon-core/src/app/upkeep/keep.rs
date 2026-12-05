//! `upkeep keep`: write `kept = { date, reason }` on one live rule in the
//! working tree's `rules.toml`, under amend's lock and through its guarded
//! write, so a keep and an amend of one canon never interleave. It changes
//! no version: `kept` is a fact of the index, not of the rule's text.

use super::{Error, Kept, refused, rule};
use crate::app::amend::canon;
use crate::composition::Ctx;
use crate::format::index::{self, Kept as Fact, State};
use crate::format::rule::bullets;
use std::path::PathBuf;

/// The index file of a standard's directory.
const INDEX: &str = "rules.toml";

/// Keep the rule `text` names in the canon in `dir`, for `reason`.
pub(super) fn keep(ctx: &Ctx<'_>, dir: PathBuf, text: &str, reason: &str) -> Result<Kept, Error> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(refused(
            "invalid_input",
            "--reason is empty; say why the rule is kept".to_owned(),
        ));
    }
    if reason.contains('\n') || reason.contains('\r') {
        return Err(refused(
            "invalid_input",
            "--reason holds a line break; give one line".to_owned(),
        ));
    }
    let Some((id, number)) = rule::rule_id(text) else {
        return Err(refused(
            "invalid_input",
            format!("{text:?} names no rule; give it as STD-nn §Rn, such as STD-07 §R4"),
        ));
    };
    let canon = canon::open(ctx, dir.clone())?;
    let (directories, _) = canon.directories();
    let Some(directory) = directories.get(&id) else {
        return Err(refused(
            "unknown_standard",
            format!("{id}: the canon's working tree has no such standard"),
        ));
    };
    let file = format!("{directory}/{INDEX}");
    let before = canon.tree.text(&file).unwrap_or_default();
    let mut facts = index::parse(&before)
        .map_err(|reason| refused("rules_invalid", format!("{}: {reason}", canon.at(&file))))?;
    let Some(entry) = facts.get_mut(&number) else {
        return Err(refused(
            "unknown_rule",
            format!("{id} §R{number}: {} has no such rule", canon.at(&file)),
        ));
    };
    if entry.state == State::Retired {
        return Err(refused(
            "rule_retired",
            format!("{id} §R{number} is retired; only a live rule is kept"),
        ));
    }
    let date = ctx.now().date().to_string();
    let replaced = entry.kept.is_some();
    entry.kept = Some(Fact {
        date: date.clone(),
        reason: reason.to_owned(),
    });
    let main = canon
        .tree
        .text(&format!("{directory}/{id}.md"))
        .unwrap_or_default();
    let order: Vec<u32> = bullets(&main).iter().map(|bullet| bullet.number).collect();
    let after = index::render(&facts, &order);
    canon.write(&[(file.clone(), Some(before.into_bytes()), after.into_bytes())])?;
    Ok(Kept {
        dir,
        standard: id,
        number,
        date,
        reason: reason.to_owned(),
        replaced,
        file: canon.at(&file),
    })
}
