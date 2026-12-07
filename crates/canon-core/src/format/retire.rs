//! The edits `amend` makes to a format 2 `[canon]` table (docs/format.md
//! §9.6): the `retired` list a retirement adds to, and the one renumbering
//! with the budget lines it renames. Pure: each takes the text of
//! `canon.toml` and gives the text to write, or the reason it cannot.

use super::config::{self, Canon, Renumbering, Retired};
use super::rule;
use serde::Deserialize;
use std::collections::BTreeMap;

/// The spans the edit of `retired` needs; every other key is ignored.
#[derive(Deserialize)]
struct Spanned {
    /// `[canon]`.
    canon: SpannedCanon,
}

/// The one key of `[canon]` whose span is wanted.
#[derive(Deserialize)]
struct SpannedCanon {
    /// `retired`, when the table has it.
    retired: Option<toml::Spanned<toml::Value>>,
}

/// `text` (the whole of `canon.toml`) with `[canon] retired` holding
/// `entries`, one inline table each. Only the list's bytes change, or one
/// line is added to `[canon]` when it has no list.
///
/// # Errors
///
/// A one-line reason when the file does not read, or the edit does not
/// read back as `entries`.
pub fn set_retired(text: &str, entries: &[Retired]) -> Result<String, String> {
    let before = declared(text)?;
    let spanned: Spanned = toml::from_str(text).map_err(|err| one_line(&err.to_string()))?;
    let list = list(entries);
    let edited = match spanned.canon.retired {
        Some(retired) => {
            let span = retired.span();
            format!("{}{list}{}", &text[..span.start], &text[span.end..])
        }
        None => {
            let lines: Vec<&str> = text.split_inclusive('\n').collect();
            let header = lines
                .iter()
                .position(|line| line.trim() == "[canon]")
                .ok_or("canon.toml has no [canon] header line to add retired under")?;
            let next = lines[header + 1..]
                .iter()
                .position(|line| line.trim_start().starts_with('['))
                .map_or(lines.len(), |offset| header + 1 + offset);
            let last = (header..next)
                .rev()
                .find(|&index| !lines[index].trim().is_empty())
                .unwrap_or(header);
            let mut out: String = lines[..=last].concat();
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("retired = {list}\n"));
            out.push_str(&lines[last + 1..].concat());
            out
        }
    };
    let expected = Canon {
        retired: entries.to_vec(),
        ..before
    };
    reread(&edited, &expected, "[canon] retired")
}

/// `text` with `[canon.renumbering]` added, dated `date` and holding `map`
/// (each old id with its new one), and each `[canon.budget]` line of a
/// moved id renamed; the line of a number given out again goes.
///
/// # Errors
///
/// A one-line reason when the file does not read, already holds the table,
/// or the edit does not read back as intended.
pub fn renumber(text: &str, date: &str, map: &BTreeMap<String, String>) -> Result<String, String> {
    let before = declared(text)?;
    if before.renumbering.is_some() {
        return Err("canon.toml already holds [canon.renumbering]".to_owned());
    }
    let mut out = String::with_capacity(text.len() + 96);
    let mut in_budget = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_budget = trimmed == "[canon.budget]";
        }
        let key = in_budget
            .then(|| line.split_once('='))
            .flatten()
            .map(|(key, value)| (key.trim().trim_matches('"').to_owned(), value));
        match key {
            Some((id, value)) if map.contains_key(&id) => {
                out.push_str(&format!("\"{}\" ={value}", map[&id]));
            }
            Some((id, _)) if map.values().any(|target| *target == id) => {}
            Some(_) | None => out.push_str(line),
        }
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    let pairs: Vec<String> = map
        .iter()
        .map(|(old, new)| format!("{} = {}", quoted(old), quoted(new)))
        .collect();
    out.push_str(&format!(
        "\n[canon.renumbering]\ndate = {}\nmap = {{ {} }}\n",
        quoted(date),
        pairs.join(", ")
    ));
    let mut budget = BTreeMap::new();
    for (id, line) in &before.budget {
        if let Some(target) = map.get(id) {
            budget.insert(target.clone(), *line);
        } else if !map.values().any(|target| target == id) {
            budget.insert(id.clone(), *line);
        }
    }
    let expected = Canon {
        budget,
        renumbering: Some(Renumbering {
            date: date.to_owned(),
            map: map.clone(),
        }),
        ..before
    };
    reread(&out, &expected, "[canon.renumbering]")
}

/// The `[canon]` table `text` declares.
fn declared(text: &str) -> Result<Canon, String> {
    config::read(text)
        .map_err(|refusal| refusal.message_for(config::LATEST))?
        .canon
        .ok_or_else(|| "canon.toml has no [canon]".to_owned())
}

/// `edited` when it reads back as `expected`.
fn reread(edited: &str, expected: &Canon, what: &str) -> Result<String, String> {
    match declared(edited) {
        Ok(found) if found == *expected => Ok(edited.to_owned()),
        Ok(_) | Err(_) => Err(format!(
            "canon.toml: {what} could not be changed in place; edit it by hand"
        )),
    }
}

/// The value of `retired`: one entry on the line, or one per line.
fn list(entries: &[Retired]) -> String {
    match entries {
        [] => "[]".to_owned(),
        [only] => format!("[{}]", entry(only)),
        several => {
            let lines: Vec<String> = several
                .iter()
                .map(|retired| format!("  {},\n", entry(retired)))
                .collect();
            format!("[\n{}]", lines.concat())
        }
    }
}

/// One retired entry as an inline table, its keys in the order of
/// docs/format.md §9.6.
fn entry(retired: &Retired) -> String {
    let mut keys = vec![format!("id = {}", quoted(&retired.id))];
    if let Some(into) = &retired.into {
        keys.push(format!("into = {}", quoted(into)));
    }
    if let Some(rules) = &retired.rules {
        let pairs: Vec<String> = numbered(rules.keys())
            .into_iter()
            .map(|key| {
                let targets: Vec<String> = rules[key].iter().map(|target| quoted(target)).collect();
                format!("{key} = [{}]", targets.join(", "))
            })
            .collect();
        keys.push(format!("rules = {}", inline(&pairs)));
    }
    if !retired.relocated.is_empty() {
        let pairs: Vec<String> = numbered(retired.relocated.keys())
            .into_iter()
            .map(|key| format!("{key} = {}", quoted(&retired.relocated[key])))
            .collect();
        keys.push(format!("relocated = {}", inline(&pairs)));
    }
    if let Some(until) = retired.until {
        keys.push(format!("until = {until}"));
    }
    inline(&keys)
}

/// `pairs` as an inline table.
fn inline(pairs: &[String]) -> String {
    if pairs.is_empty() {
        "{}".to_owned()
    } else {
        format!("{{ {} }}", pairs.join(", "))
    }
}

/// `keys` (`Rn` and `Pn`) by number, the rules first; a key that is
/// neither sorts last, as written.
fn numbered<'keys>(keys: impl Iterator<Item = &'keys String>) -> Vec<&'keys String> {
    let mut sorted: Vec<&String> = keys.collect();
    sorted.sort_by_key(|key| {
        let rule_number = rule::parse_rule_number(key).map(|number| (0, number));
        let principle = rule::parse_principle_number(key).map(|number| (1, number));
        rule_number.or(principle).unwrap_or((2, 0))
    });
    sorted
}

/// `text` as a TOML basic string.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            control if control.is_control() => {
                out.push_str(&format!("\\u{:04X}", u32::from(control)));
            }
            plain => out.push(plain),
        }
    }
    out.push('"');
    out
}

/// A multi-line parser message as one line.
fn one_line(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}
