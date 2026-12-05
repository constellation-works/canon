//! `STD-nn.md`: its rule bullets under `## Rules`, the `version` and
//! `updated_date` of its frontmatter, and its `binds`.

use super::{Clusters, block_end, continued, section, splice};

/// One rule bullet of `## Rules`, with the lines its block spans.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app::amend) struct Rule {
    /// `n` of `Rn`.
    pub(in crate::app::amend) number: u32,
    /// The first line of the bullet.
    pub(in crate::app::amend) start: usize,
    /// The line after its block.
    pub(in crate::app::amend) end: usize,
    /// The `###` heading above it.
    pub(in crate::app::amend) cluster: Option<String>,
    /// Whether its text starts `*Retired`.
    pub(in crate::app::amend) retired: bool,
}

/// The rules of the `## Rules` section, in file order.
pub(in crate::app::amend) fn rules(lines: &[String]) -> Vec<Rule> {
    let Some((start, end)) = section(lines, "Rules") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut cluster = None;
    let mut at = start;
    while at < end {
        let line = lines.get(at).map_or("", String::as_str);
        if let Some(heading) = line.strip_prefix("### ") {
            cluster = Some(heading.trim().to_owned());
        }
        if let Some((lead, number)) = lead(line) {
            let body = line.get(lead..).unwrap_or_default();
            let body = body.strip_prefix(char::is_whitespace).unwrap_or(body);
            let block = block_end(lines, at);
            found.push(Rule {
                number,
                start: at,
                end: block,
                cluster: cluster.clone(),
                retired: retired(body),
            });
            at = block;
            continue;
        }
        at += 1;
    }
    found
}

/// The rule numbers of each cluster.
pub(in crate::app::amend) fn clusters(rules: &[Rule]) -> Clusters {
    let mut found = Clusters::new();
    for rule in rules {
        found
            .entry(rule.cluster.clone())
            .or_default()
            .insert(rule.number);
    }
    found
}

/// The `###` headings under `## Rules`, in file order; `None` when there
/// is no `## Rules` section.
pub(in crate::app::amend) fn headings(lines: &[String]) -> Option<Vec<String>> {
    let (start, end) = section(lines, "Rules")?;
    Some(
        lines
            .get(start..end)
            .unwrap_or_default()
            .iter()
            .filter_map(|line| line.strip_prefix("### "))
            .map(|heading| heading.trim().to_owned())
            .collect(),
    )
}

/// Add rule `number` with `text` at the end of `cluster`: after its last
/// rule, under its heading when it has none yet, or after the last rule
/// when the standard has no clusters.
pub(in crate::app::amend) fn add(
    lines: &mut Vec<String>,
    rules: &[Rule],
    number: u32,
    text: &str,
    cluster: Option<&str>,
) -> Result<(), String> {
    let (start, end) = section(lines, "Rules").ok_or("the standard has no ## Rules section")?;
    let new = bullet(number, text);
    let last_in_cluster = rules
        .iter()
        .filter(|rule| rule.cluster.as_deref() == cluster)
        .map(|rule| rule.end)
        .max();
    if let Some(at) = last_in_cluster {
        splice(lines, at..at, new);
        return Ok(());
    }
    if let Some(name) = cluster {
        let heading = (start..end)
            .find(|at| {
                lines
                    .get(*at)
                    .and_then(|line| line.strip_prefix("### "))
                    .is_some_and(|heading| heading.trim() == name)
            })
            .ok_or_else(|| format!("no ### {name} under ## Rules"))?;
        splice(lines, heading + 1..heading + 1, vec![String::new()]);
        let at = heading + 2;
        let mut new = new;
        if lines.get(at).is_some_and(|line| !line.trim().is_empty()) {
            new.push(String::new());
        }
        splice(lines, at..at, new);
        return Ok(());
    }
    let at = rules.iter().map(|rule| rule.end).max().unwrap_or(start);
    splice(lines, at..at, new);
    Ok(())
}

/// Give `rule` the text `body`, keeping its lead as written.
pub(in crate::app::amend) fn replace(lines: &mut Vec<String>, rule: &Rule, body: &str) {
    let first = lines.get(rule.start).map_or("", String::as_str);
    let lead_end = lead(first).map_or(0, |(end, _)| end);
    let lead_text = first.get(..lead_end).unwrap_or_default().to_owned();
    let mut new = continued(body);
    if let Some(head) = new.first_mut() {
        *head = format!("{lead_text} {head}");
    }
    splice(lines, rule.start..rule.end, new);
}

/// Set the frontmatter's `version` to `version` and its `updated_date` to
/// `today`, keeping the date's quoting.
pub(in crate::app::amend) fn stamp(
    lines: &mut [String],
    version: u32,
    today: &str,
) -> Result<(), String> {
    let close = frontmatter_close(lines)?;
    for line in lines.iter_mut().take(close).skip(1) {
        if line.starts_with("version:") {
            *line = keep_line_ending(format!("version: {version}"), line);
        } else if let Some(value) = line.strip_prefix("updated_date:") {
            let space = &value[..value.len() - value.trim_start().len()];
            let space = if space.is_empty() { " " } else { space };
            let trimmed = value.trim();
            let quote = ['"', '\'']
                .into_iter()
                .find(|quote| {
                    trimmed.len() >= 2 && trimmed.starts_with(*quote) && trimmed.ends_with(*quote)
                })
                .map_or(String::new(), String::from);
            *line = keep_line_ending(format!("updated_date:{space}{quote}{today}{quote}"), line);
        }
    }
    Ok(())
}

/// Replace the frontmatter's `binds` with `tags` and `globs`, removing it
/// when both are empty.
pub(in crate::app::amend) fn set_binds(
    lines: &mut Vec<String>,
    tags: &[String],
    globs: &[String],
) -> Result<(), String> {
    let close = frontmatter_close(lines)?;
    let rendered = binds(tags, globs);
    let start = (1..close).find(|at| {
        lines.get(*at).is_some_and(|line| {
            !line.starts_with(char::is_whitespace)
                && line.split_once(':').map_or(line.as_str(), |(key, _)| key) == "binds"
        })
    });
    match start {
        Some(start) => {
            let mut stop = start + 1;
            while stop < close
                && lines.get(stop).is_some_and(|line| {
                    line.trim().is_empty()
                        || line.starts_with(char::is_whitespace)
                        || line.trim_start().starts_with('#')
                })
            {
                stop += 1;
            }
            splice(lines, start..stop, rendered);
        }
        None => {
            splice(lines, close..close, rendered);
        }
    }
    Ok(())
}

/// The lines of a `binds` mapping, none when both lists are empty.
pub(in crate::app::amend) fn binds(tags: &[String], globs: &[String]) -> Vec<String> {
    if tags.is_empty() && globs.is_empty() {
        return Vec::new();
    }
    let mut out = vec!["binds:".to_owned()];
    if !tags.is_empty() {
        let tags: Vec<String> = tags.iter().map(|tag| tag_scalar(tag)).collect();
        out.push(format!("  tags: [{}]", tags.join(", ")));
    }
    if !globs.is_empty() {
        let globs: Vec<String> = globs.iter().map(|glob| quoted(glob)).collect();
        out.push(format!("  globs: [{}]", globs.join(", ")));
    }
    out
}

/// `text` as a double-quoted frontmatter scalar.
pub(in crate::app::amend) fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// The bullet lines of rule `number` with `text`.
pub(in crate::app::amend) fn bullet(number: u32, text: &str) -> Vec<String> {
    let mut lines = continued(text);
    if let Some(first) = lines.first_mut() {
        *first = format!("- **R{number}.** {first}");
    }
    lines
}

/// The line that closes the frontmatter.
fn frontmatter_close(lines: &[String]) -> Result<usize, String> {
    if lines
        .first()
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        != Some("---")
    {
        return Err("STD-nn.md has no frontmatter".to_owned());
    }
    (1..lines.len())
        .find(|at| {
            lines
                .get(*at)
                .is_some_and(|line| line.strip_suffix('\r').unwrap_or(line) == "---")
        })
        .ok_or_else(|| "STD-nn.md frontmatter is not closed".to_owned())
}

/// Render `line`, preserving the original line's CRLF marker.
fn keep_line_ending(mut line: String, original: &str) -> String {
    if original.ends_with('\r') {
        line.push('\r');
    }
    line
}

/// The byte length of a rule bullet's lead (`- **R12.**`, `**R3 (topic).**`)
/// and its number, for a line that starts a rule.
pub(in crate::app::amend) fn lead(line: &str) -> Option<(usize, u32)> {
    let rest = line
        .strip_prefix(['-', '*'])
        .filter(|after| after.starts_with(char::is_whitespace))
        .map_or(line, str::trim_start);
    let offset = line.len() - rest.len();
    let after_r = rest.strip_prefix("**R")?;
    let digits = after_r.len()
        - after_r
            .trim_start_matches(|character: char| character.is_ascii_digit())
            .len();
    let number: u32 = after_r.get(..digits)?.parse().ok()?;
    let tail = after_r.get(digits..)?;
    if tail.starts_with(|character: char| character.is_alphanumeric() || character == '_') {
        return None;
    }
    let star = tail.find('*')?;
    if !tail.get(star..)?.starts_with("**") {
        return None;
    }
    Some((offset + 3 + digits + star + 2, number))
}

/// Whether a rule's text says it is retired.
fn retired(body: &str) -> bool {
    body.strip_prefix("*Retired").is_some_and(|after| {
        !after.starts_with(|character: char| character.is_alphanumeric() || character == '_')
    })
}

/// A tag as a frontmatter scalar: plain when it reads back as the same
/// string, else quoted.
fn tag_scalar(tag: &str) -> String {
    let plain = tag
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && tag
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "_.:/-".contains(character))
        && !reads_as_non_string(tag);
    if plain { tag.to_owned() } else { quoted(tag) }
}

/// Whether YAML would read a plain scalar as a boolean, null or number.
fn reads_as_non_string(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "true" | "false" | "null"
    ) || token.parse::<f64>().is_ok()
}
