//! `STD-nn.md` and a subgroup's `rules.md`: the rule bullets under
//! `## Rules`, the principle bullets under `## Principles`, the fields of
//! the frontmatter, and its `binds`.

use super::{Clusters, block_end, continued, section, splice, trim_back};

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
    marked(lines, "Rules", 'R')
}

/// The principles of the `## Principles` section, in file order, each as
/// a [`Rule`] whose number is the `n` of `Pn`.
pub(in crate::app::amend) fn principles(lines: &[String]) -> Vec<Rule> {
    marked(lines, "Principles", 'P')
}

/// The bullets of the `## title` section whose lead is `letter` and a
/// number, in file order.
fn marked(lines: &[String], title: &str, letter: char) -> Vec<Rule> {
    let Some((start, end)) = section(lines, title) else {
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
        if let Some((lead, number)) = lead_of(line, letter) {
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
    paste(lines, rules, bullet(number, text), cluster)
}

/// Put the bullet `new`, its lines as written, at the end of `cluster`, as
/// [`add`] places a new rule.
pub(in crate::app::amend) fn paste(
    lines: &mut Vec<String>,
    rules: &[Rule],
    new: Vec<String>,
    cluster: Option<&str>,
) -> Result<(), String> {
    let (start, end) = section(lines, "Rules").ok_or("the standard has no ## Rules section")?;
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

/// Take `rule`'s lines out of the file and return them as written; a blank
/// line the removal doubles is dropped.
pub(in crate::app::amend) fn cut(lines: &mut Vec<String>, rule: &Rule) -> Vec<String> {
    let end = rule.end.min(lines.len());
    let taken: Vec<String> = lines.drain(rule.start.min(end)..end).collect();
    let blank = |at: usize| lines.get(at).is_some_and(|line| line.trim().is_empty());
    if rule.start > 0 && blank(rule.start - 1) && blank(rule.start) {
        lines.remove(rule.start);
    }
    taken
}

/// The words of a bullet whose lines are `block`: its text after the lead,
/// each later line as written less the indent a continuation takes.
pub(in crate::app::amend) fn words(block: &[String], letter: char) -> String {
    let mut out = Vec::with_capacity(block.len());
    for (at, line) in block.iter().enumerate() {
        if at == 0 {
            let lead = lead_of(line, letter).map_or(0, |(end, _)| end);
            out.push(line.get(lead..).unwrap_or_default().trim().to_owned());
        } else {
            out.push(line.strip_prefix("  ").unwrap_or(line).to_owned());
        }
    }
    out.join("\n")
}

/// Add the heading `### name` at the end of `## Rules` when the section
/// lacks it.
pub(in crate::app::amend) fn ensure_cluster(lines: &mut Vec<String>, name: &str) {
    let Some((_, end)) = section(lines, "Rules") else {
        return;
    };
    if headings(lines).is_some_and(|found| found.iter().any(|heading| heading == name)) {
        return;
    }
    let at = trim_back(lines, end);
    splice(lines, at..at, vec![String::new(), format!("### {name}")]);
    if at + 2 >= lines.len() {
        lines.push(String::new());
    }
}

/// Remove each `###` heading of `## Rules` that is left with nothing under
/// it but blank lines.
pub(in crate::app::amend) fn drop_empty_clusters(lines: &mut Vec<String>) {
    let Some((start, end)) = section(lines, "Rules") else {
        return;
    };
    let headings: Vec<usize> = (start..end.min(lines.len()))
        .filter(|at| lines.get(*at).is_some_and(|line| line.starts_with("### ")))
        .collect();
    for heading in headings.into_iter().rev() {
        let mut next = heading + 1;
        while lines.get(next).is_some_and(|line| line.trim().is_empty()) {
            next += 1;
        }
        let empty = lines
            .get(next)
            .is_none_or(|line| line.starts_with("## ") || line.starts_with("### "));
        if empty {
            lines.drain(heading..next.min(lines.len()));
        }
    }
}

/// Add principle `number` with `text` at the end of `## Principles`,
/// opening the section above `## Rules` when the file has none.
pub(in crate::app::amend) fn add_principle(
    lines: &mut Vec<String>,
    number: u32,
    text: &str,
) -> Result<(), String> {
    let mut new = continued(text);
    if let Some(first) = new.first_mut() {
        *first = format!("- **P{number}.** {first}");
    }
    if let Some((start, end)) = section(lines, "Principles") {
        let found = principles(lines);
        let at = found
            .iter()
            .map(|principle| principle.end)
            .max()
            .unwrap_or_else(|| trim_back(lines, end).max(start));
        if found.is_empty() {
            new.insert(0, String::new());
        }
        splice(lines, at..at, new);
        return Ok(());
    }
    let rules = lines
        .iter()
        .position(|line| line.trim_end() == "## Rules")
        .ok_or("the standard has no ## Rules section")?;
    let mut opened = vec!["## Principles".to_owned(), String::new()];
    opened.extend(new);
    opened.push(String::new());
    splice(lines, rules..rules, opened);
    Ok(())
}

/// Give `rule` the text `body`, keeping its lead as written.
pub(in crate::app::amend) fn replace(lines: &mut Vec<String>, rule: &Rule, body: &str) {
    let first = lines.get(rule.start).map_or("", String::as_str);
    let lead_end = lead_of(first, 'R')
        .or_else(|| lead_of(first, 'P'))
        .map_or(0, |(end, _)| end);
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

/// Set the frontmatter field `key` to `value`, written as given: in place
/// when the frontmatter has it, else on a new line after the field `after`
/// (the last line when that is absent too).
pub(in crate::app::amend) fn set_field(
    lines: &mut Vec<String>,
    key: &str,
    value: &str,
    after: &str,
) -> Result<(), String> {
    let close = frontmatter_close(lines)?;
    let named = |wanted: &str| {
        (1..close).find(|at| {
            lines.get(*at).is_some_and(|line| {
                !line.starts_with(char::is_whitespace)
                    && line
                        .split_once(':')
                        .is_some_and(|(found, _)| found == wanted)
            })
        })
    };
    let new = format!("{key}: {value}");
    if let Some(at) = named(key) {
        let mut stop = at + 1;
        while stop < close
            && lines.get(stop).is_some_and(|line| {
                line.starts_with(char::is_whitespace) && !line.trim().is_empty()
            })
        {
            stop += 1;
        }
        splice(lines, at..stop, vec![new]);
        return Ok(());
    }
    let at = named(after).map_or(close, |found| {
        let mut stop = found + 1;
        while stop < close
            && lines.get(stop).is_some_and(|line| {
                line.starts_with(char::is_whitespace) && !line.trim().is_empty()
            })
        {
            stop += 1;
        }
        stop
    });
    splice(lines, at..at, vec![new]);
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

/// The byte length of a bullet's lead (`- **R12.**`, `**R3 (topic).**`) and
/// its number, for a line that starts a bullet whose marker opens with
/// `letter`: `R` for a rule, `P` for a principle.
pub(in crate::app::amend) fn lead_of(line: &str, letter: char) -> Option<(usize, u32)> {
    let rest = line
        .strip_prefix(['-', '*'])
        .filter(|after| after.starts_with(char::is_whitespace))
        .map_or(line, str::trim_start);
    let offset = line.len() - rest.len();
    let after_r = rest.strip_prefix("**")?.strip_prefix(letter)?;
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
