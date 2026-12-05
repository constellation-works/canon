//! `checks.md`: the `| Rule | Gate |` table, two columns or more, one row
//! per rule or per span of rules.

use super::{Clusters, insertion_point, numbers};
use std::collections::BTreeSet;

/// `gate` as one table cell: each unescaped `|` escaped.
pub(in crate::app::amend) fn cell(gate: &str) -> String {
    let mut out = String::with_capacity(gate.len());
    let mut escaped = false;
    for character in gate.chars() {
        if character == '|' && !escaped {
            out.push('\\');
        }
        escaped = character == '\\';
        out.push(character);
    }
    out
}

/// Set rule `number`'s gate cell to `gate`: its own row's second cell when
/// it has one and the rule is not new, else a new row placed after the rows
/// that name it, or among its cluster's rows, or in rule order.
///
/// # Errors
///
/// A reason when the file has no table whose first column is `Rule`.
pub(in crate::app::amend) fn write(
    lines: &mut Vec<String>,
    new_rule: bool,
    number: u32,
    gate: &str,
    cluster: Option<&str>,
    clusters: &Clusters,
) -> Result<(), String> {
    let (header, end) = table(lines).ok_or("checks.md has no | Rule | Gate | table")?;
    let width = lines.get(header).map_or(0, |line| cells(line).len());
    let rows: Vec<(usize, BTreeSet<u32>)> = (header + 2..end)
        .filter_map(|at| {
            let row = cells(lines.get(at)?);
            let first = row.first()?;
            Some((at, numbers(first)))
        })
        .collect();
    let own_name = format!("R{number}");
    let own = rows.iter().map(|(at, _)| *at).rfind(|at| {
        lines
            .get(*at)
            .and_then(|line| cells(line).first().cloned())
            .is_some_and(|first| first == own_name)
    });
    if let Some(at) = own.filter(|_| !new_rule) {
        if let Some(line) = lines.get_mut(at) {
            let mut parts = split(line);
            if let Some(slot) = parts.get_mut(2) {
                *slot = format!(" {gate} ");
            }
            *line = parts.join("|");
        }
        return Ok(());
    }
    let padding = " — |".repeat(width.saturating_sub(2));
    let row = format!("| R{number} | {gate} |{padding}");
    let covering = rows
        .iter()
        .rfind(|(_, names)| names.contains(&number))
        .map(|(at, _)| at + 1);
    let at = covering.unwrap_or_else(|| {
        let mut peers = clusters
            .get(&cluster.map(str::to_owned))
            .cloned()
            .unwrap_or_default();
        peers.remove(&number);
        let items: Vec<(BTreeSet<u32>, usize)> = rows
            .iter()
            .map(|(at, names)| (names.clone(), at + 1))
            .collect();
        insertion_point(&items, number, &peers, header + 2)
    });
    lines.insert(at.min(lines.len()), row);
    Ok(())
}

/// The header line and the end of the first table whose first column is
/// `Rule`.
fn table(lines: &[String]) -> Option<(usize, usize)> {
    let header = lines.iter().position(|line| {
        line.starts_with('|') && cells(line).first().is_some_and(|first| first == "Rule")
    })?;
    let mut end = header + 2;
    while lines.get(end).is_some_and(|line| line.starts_with('|')) {
        end += 1;
    }
    Some((header, end.min(lines.len()).max(header + 1)))
}

/// A row's cells, trimmed, between its outer pipes.
fn cells(line: &str) -> Vec<String> {
    let parts = split(line);
    if parts.len() < 2 {
        return Vec::new();
    }
    parts
        .get(1..parts.len() - 1)
        .unwrap_or_default()
        .iter()
        .map(|part| part.trim().to_owned())
        .collect()
}

/// A row split at each unescaped `|`.
fn split(line: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut previous = None;
    for character in line.chars() {
        if character == '|' && previous != Some('\\') {
            parts.push(String::new());
        } else if let Some(last) = parts.last_mut() {
            last.push(character);
        }
        previous = Some(character);
    }
    parts
}
