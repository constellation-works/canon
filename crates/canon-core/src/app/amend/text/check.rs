//! `checks.md`: the `| Rule | Gate |` table, two columns or more, one row
//! per rule or per span of rules.

use std::collections::BTreeSet;

use super::{Clusters, insertion_point, numbers, splice};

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
    splice(lines, at.min(lines.len())..at.min(lines.len()), vec![row]);
    Ok(())
}

/// Take out every row that names rules of `numbers` only and return each
/// row's cells, in file order.
///
/// # Errors
///
/// A reason when a row names a rule of `numbers` beside one that stays.
pub(in crate::app::amend) fn take(
    lines: &mut Vec<String>,
    numbers: &BTreeSet<u32>,
) -> Result<Vec<Vec<String>>, String> {
    let Some((header, end)) = table(lines) else {
        return Ok(Vec::new());
    };
    let mut taken = Vec::new();
    for at in (header + 2..end).rev() {
        let row = lines.get(at).map(|line| cells(line)).unwrap_or_default();
        let Some(first) = row.first() else {
            continue;
        };
        let names = super::numbers(first);
        if names.is_empty() || names.is_disjoint(numbers) {
            continue;
        }
        if !names.is_subset(numbers) {
            return Err(format!(
                "checks.md's row {first} gives one gate for rules that would be in two places; give each rule its own row first (op editorial)"
            ));
        }
        lines.remove(at);
        taken.push(row);
    }
    taken.reverse();
    Ok(taken)
}

/// Add `rows`, each its cells, at the end of the table, fitted to the
/// table's width.
///
/// # Errors
///
/// A reason when the file has no table whose first column is `Rule`.
pub(in crate::app::amend) fn paste(
    lines: &mut Vec<String>,
    rows: &[Vec<String>],
) -> Result<(), String> {
    let (header, end) = table(lines).ok_or("checks.md has no | Rule | Gate | table")?;
    let width = lines.get(header).map_or(2, |line| cells(line).len()).max(2);
    let at = end.min(lines.len());
    let fitted = rows.iter().map(|row| {
        let cells: Vec<&str> = (0..width)
            .map(|column| row.get(column).map_or("—", String::as_str))
            .collect();
        format!("| {} |", cells.join(" | "))
    });
    splice(lines, at..at, fitted.collect::<Vec<_>>());
    Ok(())
}

/// The table's header line and the rule under it, for a new part's table.
pub(in crate::app::amend) fn head(lines: &[String]) -> Option<Vec<String>> {
    let (header, _) = table(lines)?;
    Some(lines.get(header..header + 2)?.to_vec())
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
