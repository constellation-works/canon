//! Deterministic Markdown reports from one status reading.

use super::{Adopter, Error, Reading, Standard};
use crate::format::adopt::parse_citation;
use crate::format::config::Canon;
use crate::format::{Tree, lint};
use crate::worktree::{Mode, Worktree};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn cell(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace(['\n', '\r'], " ")
}

pub(super) fn write(
    destination: &Path,
    root: &Path,
    canon: &Canon,
    snapshot: (&Tree, &lint::Report),
    standards: &[Standard],
    adopters: &[Adopter],
    commit: &str,
) -> Result<(), Error> {
    let (tree, linted) = snapshot;
    let repository = Worktree::new(root.to_path_buf());
    let physical_root = repository.resolved()?;
    let physical_destination = Worktree::resolve_destination(destination)?;
    for standard in &linted.standards {
        let standard_path = physical_root.join(&canon.path).join(&standard.directory);
        let physical_standard = Worktree::resolve_destination(&standard_path)?;
        if physical_destination.starts_with(physical_standard) {
            return Err(Error::ReportInsideStandard(destination.to_path_buf()));
        }
    }
    let view = lint::view(canon, tree);
    let output = Worktree::new(destination.to_path_buf());
    output.make_root()?;
    let mut matrix = format!(
        "# Adopter matrix\n\nCanon commit: `{commit}`\n\n| Adopter | Standard | Pin | Distance |\n|---|---|---|---|\n"
    );
    for standard in standards {
        let summary = view.standards.get(&standard.id);
        let lifecycle = summary
            .and_then(|item| item.status.as_deref())
            .unwrap_or("unknown");
        let mut page = format!(
            "# {}\n\nCanon commit: `{commit}`\n\nLifecycle: {}\n\n## Subgroups\n\n",
            standard.id,
            cell(lifecycle)
        );
        if let Some(summary) = summary {
            for part in &summary.parts {
                if let Some(key) = &part.key {
                    page.push_str(&format!(
                        "- {}: {}\n",
                        cell(key),
                        cell(part.status.as_deref().unwrap_or("unknown"))
                    ));
                }
            }
            if let Some(applies) = &summary.applies {
                page.push_str(&format!("\nApplies: {}\n", cell(&applies.join(", "))));
            }
        }
        page.push_str("\n## Adopters\n\n| Adopter | Pin | Distance |\n|---|---|---|\n");
        let mut deviations: BTreeMap<u32, Vec<(&str, &crate::format::config::Deviation)>> =
            BTreeMap::new();
        let mut declines = Vec::new();
        for adopter in adopters {
            let (pin, distance) = match &adopter.reading {
                Reading::Unread(why) => ("—".to_owned(), why.as_str().to_owned()),
                Reading::Read(vendored) => {
                    for decline in &vendored.adopt.declined {
                        if decline.standard == standard.id {
                            declines.push((&adopter.name, decline));
                        }
                    }
                    for deviation in &vendored.adopt.deviation {
                        if let Some(citation) = parse_citation(&deviation.rule)
                            && citation.id == standard.id
                        {
                            deviations
                                .entry(citation.rule)
                                .or_default()
                                .push((&adopter.name, deviation));
                        }
                    }
                    vendored
                        .pins
                        .iter()
                        .find(|pin| pin.id == standard.id)
                        .map_or(("—".to_owned(), "not pinned".to_owned()), |pin| {
                            (pin.pinned.to_string(), pin.distance.as_str().to_owned())
                        })
                }
            };
            let row = format!(
                "| {} | {} | {} |\n",
                cell(&adopter.name),
                pin,
                cell(&distance)
            );
            page.push_str(&row);
            matrix.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                cell(&adopter.name),
                standard.id,
                pin,
                cell(&distance)
            ));
        }
        page.push_str("\n## Declines\n\n");
        for (name, decline) in declines {
            page.push_str(&format!(
                "- {}: {} at v{}; reason: {}; decision: {}\n",
                cell(name),
                cell(decline.subgroup.as_deref().unwrap_or("whole standard")),
                decline
                    .version
                    .map_or_else(|| "unknown".to_owned(), |version| version.to_string()),
                cell(&decline.reason),
                cell(&decline.decision)
            ));
        }
        page.push_str("\n## Deviations and contested rules\n\n");
        for (rule, records) in deviations {
            // A copy counts with the decision it copies as one decision
            // (format 2 §8 and §9), so it is keyed by its `from`, else by
            // its own repository. A copy alone with no other decision is one.
            let decisions: BTreeSet<&str> = records
                .iter()
                .filter(|(_, item)| item.kind.as_deref().unwrap_or("waiver") == "waiver")
                .map(|(name, item)| item.from.as_deref().unwrap_or(*name))
                .collect();
            page.push_str(&format!(
                "### R{rule}{}\n\n",
                if decisions.len() >= 2 {
                    " — contested"
                } else {
                    ""
                }
            ));
            for (name, item) in records {
                page.push_str(&format!(
                    "- {}: {}; kind: {}; scope: {}; decision: {}; from: {}; until: {}\n",
                    cell(name),
                    cell(&item.rule),
                    cell(item.kind.as_deref().unwrap_or("waiver")),
                    cell(item.scope.as_deref().unwrap_or("—")),
                    cell(&item.decision),
                    cell(item.from.as_deref().unwrap_or("—")),
                    cell(item.until.as_deref().unwrap_or("—"))
                ));
            }
            page.push('\n');
        }
        output.write(&format!("{}.md", standard.id), page.as_bytes(), Mode::Plain)?;
    }
    output.write("matrix.md", matrix.as_bytes(), Mode::Plain)?;
    Ok(())
}
