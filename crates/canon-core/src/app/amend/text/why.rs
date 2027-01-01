//! `why.md`: one reason entry per rule, as bullets (`- **Rn.** …`) or as
//! paragraphs (`**Rn.** …`), maybe grouped under `##` cluster sections, and
//! maybe followed by unindented addenda (such as `Changed in vN:`).

use std::collections::BTreeSet;

use super::{
    Clusters, block_end, cite, continued, insertion_point, numbers, section, splice, trim_back,
};

/// What the reason is written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app::amend) enum Edit {
    /// A new rule: a new entry.
    Add,
    /// A normative change: the reason is added under the rule's entry.
    Append,
    /// Wording: the rule's entry is replaced.
    Reword,
}

/// One entry: the rules its lead names, its lines and its form.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    numbers: BTreeSet<u32>,
    start: usize,
    end: usize,
    bullet: bool,
}

/// Write `why` for rule `number` of `cluster`.
pub(in crate::app::amend) fn write(
    lines: &mut Vec<String>,
    edit: Edit,
    number: u32,
    why: &str,
    cluster: Option<&str>,
    clusters: &Clusters,
) {
    let entries = entries(lines);
    let bullet = entries.is_empty() || entries.iter().any(|entry| entry.bullet);
    let own = entries
        .iter()
        .rfind(|entry| entry.numbers.len() == 1 && entry.numbers.contains(&number));
    if let Some(own) = own.filter(|_| edit != Edit::Add) {
        let mut new = body(why, own.bullet);
        if edit == Edit::Reword {
            let first = lines.get(own.start).map_or("", String::as_str);
            let lead = why_lead(first).map_or("", |(lead, _)| lead).to_owned();
            if let Some(head) = new.first_mut() {
                *head = format!("{lead} {head}");
            }
            // A paragraph entry spans its reason and its blank-separated
            // addenda; a rewording replaces only the first block so a
            // change-recorded addendum (such as `#123 …`) stays with the rule.
            // A bullet entry already ends at its first block.
            let mut end = own.end;
            if !own.bullet {
                end = own.start + 1;
                while end < own.end && lines.get(end).is_some_and(|line| !line.trim().is_empty()) {
                    end += 1;
                }
            }
            splice(lines, own.start..end, new);
            return;
        }
        let end = addenda_end(lines, own);
        if end > 0
            && lines
                .get(end - 1)
                .is_some_and(|line| !line.trim().is_empty())
        {
            new.insert(0, String::new());
        }
        if lines.get(end).is_some_and(|line| {
            !line.trim().is_empty() && !is_heading(line) && !line.starts_with("- ")
        }) {
            new.push(String::new());
        }
        splice(lines, end..end, new);
        return;
    }
    let mut entry = body(why, bullet);
    if let Some(head) = entry.first_mut() {
        *head = if bullet {
            format!("- **R{number}.** {head}")
        } else {
            format!("**R{number}.** {head}")
        };
    }
    let covering = entries
        .iter()
        .rfind(|entry| entry.numbers.contains(&number));
    let cluster_section = cluster.and_then(|name| section(lines, name));
    let at = if let Some(covering) = covering {
        addenda_end(lines, covering)
    } else if let Some((start, end)) = cluster_section {
        entries
            .iter()
            .rfind(|entry| start <= entry.start && entry.start < end)
            .map_or_else(
                || trim_back(lines, end),
                |inside| addenda_end(lines, inside),
            )
    } else {
        let first = entries
            .first()
            .map_or_else(|| trim_back(lines, lines.len()), |entry| entry.start);
        let placed: Vec<(BTreeSet<u32>, usize)> = entries
            .iter()
            .map(|entry| (entry.numbers.clone(), addenda_end(lines, entry)))
            .collect();
        let mut peers = clusters
            .get(&cluster.map(str::to_owned))
            .cloned()
            .unwrap_or_default();
        peers.remove(&number);
        let at = insertion_point(&placed, number, &peers, first);
        if !entries.is_empty() && at == first && !bullet {
            entry.push(String::new());
            splice(lines, at..at, entry);
            return;
        }
        at
    };
    if !bullet {
        entry.insert(0, String::new());
    }
    splice(lines, at..at, entry);
}

/// Take out every entry that names rules of `numbers` only, each with its
/// addenda, and return them in file order, as written.
///
/// # Errors
///
/// A reason when an entry names a rule of `numbers` beside one that stays.
pub(in crate::app::amend) fn take(
    lines: &mut Vec<String>,
    numbers: &BTreeSet<u32>,
) -> Result<Vec<Vec<String>>, String> {
    let mut taken = Vec::new();
    for entry in entries(lines).iter().rev() {
        if entry.numbers.is_disjoint(numbers) {
            continue;
        }
        if !entry.numbers.is_subset(numbers) {
            let lead = lines.get(entry.start).map_or("", String::as_str);
            let lead = why_lead(lead).map_or("", |(_, span)| span);
            return Err(format!(
                "why.md's entry {lead} gives one reason for rules that would be in two places; give each rule its own entry first (op editorial)"
            ));
        }
        let end = addenda_end(lines, entry).min(lines.len());
        let block: Vec<String> = lines.drain(entry.start..end).collect();
        let blank = |at: usize| lines.get(at).is_some_and(|line| line.trim().is_empty());
        if entry.start > 0 && blank(entry.start - 1) && blank(entry.start) {
            lines.remove(entry.start);
        }
        taken.push(block);
    }
    taken.reverse();
    Ok(taken)
}

/// Put `entries`, each as written, at the end of the file.
pub(in crate::app::amend) fn paste(lines: &mut Vec<String>, entries: &[Vec<String>]) {
    for entry in entries {
        let at = trim_back(lines, lines.len());
        let bullet = entry.first().is_some_and(|line| line.starts_with("- "));
        let follows_bullet = at > 0
            && lines
                .get(at - 1)
                .is_some_and(|line| line.starts_with("- ") || line.starts_with(' '));
        let mut new = Vec::with_capacity(entry.len() + 1);
        if at > 0 && !(bullet && follows_bullet) {
            new.push(String::new());
        }
        new.extend(entry.iter().cloned());
        splice(lines, at..at, new);
    }
    if lines.last().is_some_and(|line| !line.is_empty()) {
        lines.push(String::new());
    }
}

/// The reason of rule `number`'s own entry, without its lead or addenda.
pub(in crate::app::amend) fn reason(lines: &[String], number: u32) -> Option<String> {
    let entries = entries(lines);
    let own = entries
        .iter()
        .rfind(|entry| entry.numbers.len() == 1 && entry.numbers.contains(&number))?;
    let mut out = Vec::new();
    for (at, line) in lines.get(own.start..own.end)?.iter().enumerate() {
        if at == 0 {
            let lead = why_lead(line).map_or(0, |(lead, _)| lead.len());
            out.push(line.get(lead..).unwrap_or_default().trim().to_owned());
        } else if own.bullet {
            out.push(line.strip_prefix("  ").unwrap_or(line).to_owned());
        } else {
            out.push(line.clone());
        }
    }
    Some(out.join("\n"))
}

/// Cite `refs` in rule `number`'s entry: each one its lead line, the line
/// the lint reads, does not name yet is added to it. An entry of its own is
/// preferred; with none, the last entry naming the rule. Nothing changes
/// when no entry names it.
pub(in crate::app::amend) fn cite_refs(lines: &mut [String], number: u32, refs: &[String]) {
    let entries = entries(lines);
    let own = entries
        .iter()
        .rfind(|entry| entry.numbers.len() == 1 && entry.numbers.contains(&number))
        .or_else(|| {
            entries
                .iter()
                .rfind(|entry| entry.numbers.contains(&number))
        });
    if let Some(lead) = own.and_then(|entry| lines.get_mut(entry.start)) {
        let crlf = lead.ends_with('\r');
        let stem = lead
            .as_str()
            .strip_suffix('\r')
            .unwrap_or(lead.as_str())
            .to_owned();
        let cited = cite(&stem, refs);
        *lead = if crlf && !cited.ends_with('\r') {
            format!("{cited}\r")
        } else {
            cited
        };
    }
}

/// The lines of a reason: a bullet's later lines are indented.
fn body(why: &str, bullet: bool) -> Vec<String> {
    if bullet {
        continued(why)
    } else {
        why.split('\n').map(str::to_owned).collect()
    }
}

/// Each entry, in file order.
fn entries(lines: &[String]) -> Vec<Entry> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(line) = lines.get(at) {
        if let Some((_, span)) = rule_lead(line) {
            let bullet = line.starts_with("- ");
            let end = if bullet {
                block_end(lines, at)
            } else {
                paragraph_end(lines, at)
            };
            found.push(Entry {
                numbers: numbers(span),
                start: at,
                end,
                bullet,
            });
            at = end;
            continue;
        }
        at += 1;
    }
    found
}

/// The lead `(prefix, bold)` of a line opening a rule entry (`- **Rn…**`
/// or `**Rn…**`).
fn rule_lead(line: &str) -> Option<(&str, &str)> {
    why_lead(line).filter(|(_, span)| starts_with_rule(span))
}

/// The lead of an entry line, `**…**` after an optional `- `, and the text
/// inside its bold.
fn why_lead(line: &str) -> Option<(&str, &str)> {
    let offset = if line.starts_with("- ") { 2 } else { 0 };
    let inner = line.get(offset..)?.strip_prefix("**")?;
    let close = inner.find('*')?;
    if !inner.get(close..)?.starts_with("**") {
        return None;
    }
    let span = inner.get(..close)?;
    span.starts_with('R')
        .then(|| line.get(..offset + 2 + close + 2))
        .flatten()
        .map(|lead| (lead, span))
}

/// Whether a lead's text starts with a rule number, `R` and a digit.
fn starts_with_rule(span: &str) -> bool {
    span.strip_prefix('R')
        .is_some_and(|rest| rest.starts_with(|character: char| character.is_ascii_digit()))
}

/// Whether `line` opens a Markdown ATX heading: one to six `#` followed by
/// a space, a tab or the end of the line. A hash immediately followed by
/// digits (such as `#123`) is an issue reference, not a heading.
fn is_heading(line: &str) -> bool {
    let hashes = line.bytes().take_while(|byte| *byte == b'#').count();
    if hashes == 0 || hashes > 6 {
        return false;
    }
    match line.as_bytes().get(hashes) {
        None | Some(b' ' | b'\t' | b'\r') => true,
        Some(_) => false,
    }
}

/// The end of a paragraph entry: the next entry lead or heading, less the
/// blank lines before it. It may hold several paragraphs and lists.
fn paragraph_end(lines: &[String], start: usize) -> usize {
    let mut at = start + 1;
    while let Some(line) = lines.get(at) {
        if is_heading(line) || rule_lead(line).is_some() {
            break;
        }
        at += 1;
    }
    trim_back(lines, at)
}

/// Where another entry goes after `entry`: past any unindented addenda
/// (such as `Changed in vN:` or paragraphs appended by `amend change`)
/// before the next rule entry or heading.
fn addenda_end(lines: &[String], entry: &Entry) -> usize {
    if !entry.bullet {
        return entry.end;
    }
    let mut end = entry.end;
    while end < lines.len() {
        let mut marker = end;
        while lines.get(marker).is_some_and(|line| line.trim().is_empty()) {
            marker += 1;
        }
        let Some(line) = lines.get(marker) else {
            break;
        };
        if is_heading(line) || rule_lead(line).is_some() {
            break;
        }
        end = block_end(lines, marker);
    }
    end
}
