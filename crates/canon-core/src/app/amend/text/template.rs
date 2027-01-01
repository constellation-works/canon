//! A new standard rendered from the canon's `_template/`: its five prose
//! files at version 1, with the template's comments and placeholders
//! replaced.

use std::collections::BTreeMap;

use super::standard::{bullet, quoted, set_binds};
use super::{join, lines, section};

/// The template's files, each also a file of every standard.
pub(in crate::app::amend) const FILES: [&str; 5] = [
    "STD-nn.md",
    "why.md",
    "checks.md",
    "exemplars.md",
    "CHANGELOG.md",
];

/// The `Applies to` tags the format names.
const APPLIES: [&str; 6] = ["universal", "rust", "cli", "service", "stateful", "ui"];

/// The first characters that make a YAML scalar something other than plain.
const INDICATORS: &str = "-?:,[]{}#&*!|>'\"%@`";

/// What a new standard says, ready to render.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app::amend) struct Draft<'draft> {
    /// `STD-nn`.
    pub(in crate::app::amend) id: &'draft str,
    /// `STD-nn-<slug>`, the directory and the frontmatter `id`.
    pub(in crate::app::amend) name: &'draft str,
    /// The frontmatter title; the heading is the part before ` — `.
    pub(in crate::app::amend) title: &'draft str,
    /// The frontmatter summary.
    pub(in crate::app::amend) summary: &'draft str,
    /// A paragraph before the template's opening one.
    pub(in crate::app::amend) intro: Option<&'draft str>,
    /// The `Applies to` items.
    pub(in crate::app::amend) applies_to: &'draft [String],
    /// Frontmatter tags after `standard`.
    pub(in crate::app::amend) tags: &'draft [String],
    /// Frontmatter `related`.
    pub(in crate::app::amend) related: &'draft [String],
    /// `binds` tags and globs, when given.
    pub(in crate::app::amend) binds: Option<(&'draft [String], &'draft [String])>,
    /// The rules, numbered and in file order.
    pub(in crate::app::amend) rules: Vec<Rule<'draft>>,
    /// The `v1` changelog text.
    pub(in crate::app::amend) changelog: String,
    /// `YYYY-MM-DD`.
    pub(in crate::app::amend) today: &'draft str,
}

/// One rule of a [`Draft`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app::amend) struct Rule<'draft> {
    /// Its number.
    pub(in crate::app::amend) number: u32,
    /// Its `###` cluster.
    pub(in crate::app::amend) cluster: Option<&'draft str>,
    /// Its text.
    pub(in crate::app::amend) text: &'draft str,
    /// Its `why.md` reason, with its citations.
    pub(in crate::app::amend) why: String,
    /// A topic for the `why.md` lead.
    pub(in crate::app::amend) topic: Option<&'draft str>,
    /// Its `checks.md` gate cell, escaped.
    pub(in crate::app::amend) gate: String,
    /// Its `exemplars.md` pointer.
    pub(in crate::app::amend) exemplar: Option<&'draft str>,
}

/// The new standard's files by name, `STD-nn.md` under its id's name, from
/// `templates` (each of [`FILES`]).
///
/// # Errors
///
/// A reason when the template's `STD-nn.md` lacks its frontmatter, its
/// `## Rules` or its `## Applies to`.
pub(in crate::app::amend) fn render(
    templates: &BTreeMap<String, String>,
    draft: &Draft<'_>,
) -> Result<BTreeMap<String, String>, String> {
    let template = |file: &str| templates.get(file).map_or("", String::as_str);
    let short = draft
        .title
        .split_once(" — ")
        .map_or(draft.title, |(head, _)| head)
        .trim();
    let mut main = lines(&strip_comments(template("STD-nn.md")));
    frontmatter(&mut main, draft)?;
    if let Some((tags, globs)) = draft.binds {
        set_binds(&mut main, tags, globs)?;
    }
    if let Some(heading) = main.iter_mut().find(|line| *line == "# <title>") {
        *heading = format!("# {short}");
    }
    if let Some(intro) = draft.intro
        && let Some(at) = main
            .iter()
            .position(|line| line.starts_with("This standard is a directory."))
    {
        main.splice(at..at, [intro.to_owned(), String::new()]);
    }
    let (start, end) =
        section(&main, "Rules").ok_or("_template/STD-nn.md has no ## Rules section")?;
    main.splice(start..end, rules_section(&draft.rules));
    let (start, end) =
        section(&main, "Applies to").ok_or("_template/STD-nn.md has no ## Applies to section")?;
    main.splice(start..end, applies_section(draft.applies_to));

    let why: Vec<String> = draft
        .rules
        .iter()
        .map(|rule| match rule.topic {
            Some(topic) => format!("- **R{} ({topic}).** {}", rule.number, rule.why),
            None => format!("- **R{}.** {}", rule.number, rule.why),
        })
        .collect();
    let checks: Vec<String> = draft
        .rules
        .iter()
        .map(|rule| format!("| R{} | {} |", rule.number, rule.gate))
        .collect();
    let mut exemplars: Vec<String> = draft
        .rules
        .iter()
        .filter_map(|rule| Some(format!("- R{} — {}", rule.number, rule.exemplar?)))
        .collect();
    if exemplars.is_empty() {
        exemplars.push("None yet.".to_owned());
    }
    let changelog = vec![format!("- **v1 ({}):** {}", draft.today, draft.changelog)];
    let body = |text: &str, placeholder: &str, rows: Vec<String>| {
        replace_body(text, draft.id, short, placeholder, rows)
    };
    let mut files = BTreeMap::new();
    files.insert(
        format!("{}.md", draft.id),
        format!("{}\n", join(&main).trim_end_matches('\n')),
    );
    files.insert(
        "why.md".to_owned(),
        body(
            &strip_comments(template("why.md")),
            "- **R1 (<topic>).** <why>",
            why,
        ),
    );
    files.insert(
        "checks.md".to_owned(),
        body(
            template("checks.md"),
            "| R1 | <gate, or review-only> |",
            checks,
        ),
    );
    files.insert(
        "exemplars.md".to_owned(),
        body(
            &strip_comments(template("exemplars.md")),
            "- R1 — `<path>#<anchor>`",
            exemplars,
        ),
    );
    files.insert(
        "CHANGELOG.md".to_owned(),
        body(
            template("CHANGELOG.md"),
            "- **v1 (YYYY-MM-DD):** initial publication, R1–Rn.",
            changelog,
        ),
    );
    Ok(files)
}

/// Set the new standard's frontmatter fields where the template has them.
fn frontmatter(lines: &mut [String], draft: &Draft<'_>) -> Result<(), String> {
    if lines.first().map(|line| line.trim_end_matches('\r')) != Some("---") {
        return Err("_template/STD-nn.md has no frontmatter".to_owned());
    }
    let mut tags = vec!["standard".to_owned()];
    tags.extend(draft.tags.iter().filter(|tag| *tag != "standard").cloned());
    let tags: Vec<String> = tags.iter().map(|tag| list_scalar(tag)).collect();
    let related: Vec<String> = draft.related.iter().map(|item| list_scalar(item)).collect();
    let fields: BTreeMap<&str, String> = BTreeMap::from([
        ("id", draft.name.to_owned()),
        ("title", scalar(draft.title)),
        ("summary", scalar(draft.summary)),
        ("tags", format!("[{}]", tags.join(", "))),
        ("version", "1".to_owned()),
        ("created_date", draft.today.to_owned()),
        ("updated_date", draft.today.to_owned()),
        ("last_validated", draft.today.to_owned()),
        ("related", format!("[{}]", related.join(", "))),
    ]);
    set_fields(lines, &fields);
    Ok(())
}

/// Set each frontmatter field of `fields` the frontmatter already has, its
/// value written as given.
pub(in crate::app::amend) fn set_fields(lines: &mut [String], fields: &BTreeMap<&str, String>) {
    for line in lines.iter_mut().skip(1) {
        if line == "---" {
            break;
        }
        if let Some((key, _)) = line.split_once(':')
            && let Some(value) = fields.get(key)
        {
            *line = format!("{key}: {value}");
        }
    }
}

/// A frontmatter value: plain when YAML reads it back as the same string,
/// else double-quoted.
pub(in crate::app::amend) fn scalar(value: &str) -> String {
    render_scalar(value, false)
}

/// A flow-list item must also quote collection delimiters.
pub(super) fn list_scalar(value: &str) -> String {
    render_scalar(value, true)
}

/// Render a scalar in its top-level or flow-list context.
fn render_scalar(value: &str, in_flow: bool) -> String {
    let plain = value
        .chars()
        .next()
        .is_some_and(|first| !INDICATORS.contains(first))
        && value == value.trim()
        && !value.contains(['\n', '\r'])
        && (!in_flow || !value.contains([',', '[', ']', '{', '}']))
        && !value.contains(" #")
        && !value.contains("\t#")
        && !value.contains(": ")
        && !value.contains(":\t")
        && !value.ends_with(':');
    if plain {
        value.to_owned()
    } else if !in_flow && value.contains(['\\', '"', '\t', '\r', '\n']) {
        format!("!!str {}", quoted(value))
    } else {
        quoted(value)
    }
}

/// The body of `## Rules`: each cluster's heading, then its bullets.
fn rules_section(rules: &[Rule<'_>]) -> Vec<String> {
    let mut body = vec![String::new()];
    let mut current: Option<Option<&str>> = None;
    for rule in rules {
        if let Some(cluster) = rule.cluster
            && current != Some(Some(cluster))
        {
            if current.is_some() {
                body.push(String::new());
            }
            body.push(format!("### {cluster}"));
            body.push(String::new());
        }
        current = Some(rule.cluster);
        body.extend(bullet(rule.number, rule.text));
    }
    body.push(String::new());
    body
}

/// The body of `## Applies to`: one bullet per item, a format tag in code.
fn applies_section(items: &[String]) -> Vec<String> {
    let universal = ["universal".to_owned()];
    let items = if items.is_empty() {
        &universal[..]
    } else {
        items
    };
    let mut body = vec![String::new()];
    for item in items {
        let tagged = APPLIES.iter().find_map(|tag| {
            item.strip_prefix(tag)
                .and_then(|rest| rest.strip_prefix(':'))
                .map(|rest| (*tag, rest))
        });
        body.push(if APPLIES.contains(&item.as_str()) {
            format!("- `{item}`")
        } else if let Some((tag, rest)) = tagged {
            format!("- `{tag}`:{rest}")
        } else if item.starts_with("- ") {
            item.clone()
        } else {
            format!("- {item}")
        });
    }
    body.push(String::new());
    body
}

/// A template file with its id and short title filled in and its
/// `placeholder` line replaced by `rows` (appended when it is absent),
/// ending in one newline.
fn replace_body(text: &str, id: &str, short: &str, placeholder: &str, rows: Vec<String>) -> String {
    let rendered = text
        .replace("STD-nn <short title>", &format!("{id} {short}"))
        .replace("STD-nn", id);
    let mut out = Vec::new();
    let mut rows = Some(rows);
    for line in rendered.split('\n') {
        match rows.take_if(|_| line == placeholder) {
            Some(replacement) => out.extend(replacement),
            None => out.push(line.to_owned()),
        }
    }
    if let Some(rest) = rows {
        out.extend(rest);
    }
    format!("{}\n", out.join("\n").trim_end_matches('\n'))
}

/// `text` without its HTML comments, a comment and the line breaks around it
/// becoming one line break, and no more than one blank line in a row.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("<!--") {
        let Some(close) = rest.get(open..).and_then(|tail| tail.find("-->")) else {
            break;
        };
        let before = rest.get(..open).unwrap_or_default();
        out.push_str(before.strip_suffix('\n').unwrap_or(before));
        out.push('\n');
        let after = rest.get(open + close + 3..).unwrap_or_default();
        rest = after.strip_prefix('\n').unwrap_or(after);
    }
    out.push_str(rest);
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    out
}
