//! `principle` (docs/format.md §9.2): a canon principle added, reworded,
//! moved or retired in `principles/principles.md`. The tool assigns a new
//! principle its id, one past every id the principles ever held; every
//! change takes the principles' next version and its changelog entry.

use std::path::PathBuf;

use super::canon::Canon;
use super::change::{Change, Op};
use super::draft::Draft;
use super::edit::{next_version, refused, version};
use super::text::{self, changelog, standard};
use super::{Amended, Error};
use crate::composition::Ctx;
use crate::format::principle::{self, CHANGELOG, DIRECTORY, FILE};

/// The name the principles are reported under.
const NAME: &str = "principles";

/// The principles' reasons file.
const WHY: &str = "principles/why.md";

/// One principle bullet of `principles.md`.
struct Bullet {
    /// `n` of `CP-n`.
    number: u32,
    /// Whether it is under `## Principles`, not `## Retired`.
    live: bool,
    /// Its first line.
    start: usize,
    /// The line after its block.
    end: usize,
}

/// The principle bullets of `lines`, in file order.
fn bullets(lines: &[String]) -> Vec<Bullet> {
    let mut found = Vec::new();
    let mut live = None;
    for (at, line) in lines.iter().enumerate() {
        if let Some(heading) = line.strip_prefix("## ") {
            live = match heading.trim() {
                "Principles" => Some(true),
                "Retired" => Some(false),
                _ => None,
            };
        }
        let number = line
            .strip_prefix("- **CP-")
            .and_then(|rest| rest.split_once('.'))
            .and_then(|(digits, _)| digits.parse().ok());
        if let (Some(live), Some(number)) = (live, number) {
            found.push(Bullet {
                number,
                live,
                start: at,
                end: text::block_end(lines, at),
            });
        }
    }
    found
}

/// The title and the words of the bullet line `- **CP-n. <title>.** <words>`.
fn parts(line: &str) -> (String, String) {
    let rest = line.strip_prefix("- **").unwrap_or(line);
    let (lead, words) = rest.split_once("**").unwrap_or((rest, ""));
    let title = lead.split_once('.').map_or(lead, |(_, title)| title);
    (
        title.trim().trim_end_matches('.').to_owned(),
        words.trim().to_owned(),
    )
}

/// The `unknown_principle` refusal.
fn unknown(id: &str) -> Error {
    refused(
        "unknown_principle",
        format!("{id} is not a live canon principle in {FILE}"),
    )
}

/// Where a bullet goes among the live ones: before `before`, or after the
/// last, or under the heading when there is none.
fn slot(lines: &[String], before: Option<&str>) -> Result<usize, Error> {
    let found = bullets(lines);
    if let Some(id) = before {
        let number = principle::parse_id(id).unwrap_or_default();
        return found
            .iter()
            .find(|bullet| bullet.live && bullet.number == number)
            .map(|bullet| bullet.start)
            .ok_or_else(|| unknown(id));
    }
    if let Some(last) = found.iter().rfind(|bullet| bullet.live) {
        return Ok(last.end);
    }
    let (start, end) = text::section(lines, "Principles").ok_or_else(|| {
        refused(
            "canon_invalid",
            format!("{FILE}: has no ## Principles section"),
        )
    })?;
    Ok(text::trim_back(lines, end).max(start))
}

/// The principles' files of a canon that has none yet.
fn opened(draft: &mut Draft) {
    draft.put(
        FILE,
        "---\ntitle: Canon principles\nversion: 0\nstatus: active\n---\n\n# Canon principles\n\n## Principles\n",
    );
    draft.put(CHANGELOG, "# Changelog: canon principles\n");
}

/// The version of the principles in `canon` at `HEAD`; `0` with none.
fn head_version(canon: &Canon) -> u32 {
    canon
        .head
        .text(FILE)
        .and_then(|text| version(&text))
        .unwrap_or(0)
}

/// `principle`: write `change` into the canon in `dir`.
pub(super) fn amend(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    change: &Change,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let mut draft = Draft::open(ctx, dir, expected, Op::Principle)?;
    let action = change.action.as_deref().unwrap_or_default();
    let head = head_version(&draft.canon);
    let expect = change.expect_version.unwrap_or_default();
    if expect != head {
        return Err(refused(
            "version_conflict",
            format!(
                "the canon principles are at version {head} at HEAD, not {expect}; re-read {FILE} and retry with expect_version {head}"
            ),
        ));
    }
    let pending = match draft.text(FILE) {
        None => {
            if action != "add" {
                return Err(unknown(change.principle.as_deref().unwrap_or_default()));
            }
            if head != 0 {
                return Err(refused(
                    "pending_version_invalid",
                    format!(
                        "{FILE} is at version 0 in the working tree over {head} at HEAD; a working tree holds the committed version or one uncommitted bump"
                    ),
                ));
            }
            opened(&mut draft);
            false
        }
        Some(text) => {
            let held = version(&text);
            if held == Some(head) {
                false
            } else if held.is_some() && held == head.checked_add(1) {
                true
            } else {
                return Err(refused(
                    "pending_version_invalid",
                    format!(
                        "{FILE} is at version {} in the working tree over {head} at HEAD; a working tree holds the committed version or one uncommitted bump",
                        held.map_or_else(|| "none".to_owned(), |found| found.to_string())
                    ),
                ));
            }
        }
    };
    let mut lines = draft.lines(FILE);
    let to_version = next_version(NAME, head)?;
    let found = bullets(&lines);
    let named = change.principle.as_deref();
    let live = |id: &str| {
        let number = principle::parse_id(id).unwrap_or_default();
        match found.iter().find(|bullet| bullet.number == number) {
            Some(bullet) if bullet.live => Ok(bullet),
            Some(_) => Err(refused(
                "principle_retired",
                format!(
                    "{id} is retired; a retired principle keeps its id and is not changed again"
                ),
            )),
            None => Err(unknown(id)),
        }
    };
    let id = match action {
        "add" => {
            let committed = draft.canon.head.text(FILE).unwrap_or_default();
            let highest = found
                .iter()
                .map(|bullet| bullet.number)
                .chain(
                    bullets(&text::lines(&committed))
                        .iter()
                        .map(|bullet| bullet.number),
                )
                .max()
                .unwrap_or(0);
            let Some(next) = highest.checked_add(1) else {
                return Err(refused(
                    "principle_ids_exhausted",
                    format!(
                        "no principle id is left: CP-{highest} is used or retired; a new principle cannot be added"
                    ),
                ));
            };
            let id = format!("CP-{next}");
            if named.is_some_and(|given| given != id) {
                return Err(refused(
                    "principle_number_used",
                    format!(
                        "the tool assigns a new principle its id, and the next is {id}; an id is never reused"
                    ),
                ));
            }
            let at = slot(&lines, change.before.as_deref())?;
            let mut new = vec![format!(
                "- **{id}. {}.** {}",
                change.title.as_deref().unwrap_or_default(),
                change.text.as_deref().unwrap_or_default()
            )];
            if at > 0
                && lines
                    .get(at - 1)
                    .is_some_and(|line| line.starts_with("## "))
            {
                new.insert(0, String::new());
            }
            text::splice(&mut lines, at..at, new);
            id
        }
        "reword" => {
            let id = named.unwrap_or_default();
            let bullet = live(id)?;
            let line = lines.get(bullet.start).cloned().unwrap_or_default();
            let (title, words) = parts(&line);
            let new = format!(
                "- **{id}. {}.** {}",
                change.title.as_deref().unwrap_or(&title),
                change.text.as_deref().unwrap_or(&words)
            );
            text::splice(&mut lines, bullet.start..bullet.end, vec![new]);
            id.to_owned()
        }
        "move" => {
            let id = named.unwrap_or_default();
            let bullet = live(id)?;
            if change.before.as_deref() == Some(id) {
                return Err(refused(
                    "invalid_input",
                    format!("before names {id} itself"),
                ));
            }
            let block: Vec<String> = lines.drain(bullet.start..bullet.end).collect();
            let at = slot(&lines, change.before.as_deref())?;
            text::splice(&mut lines, at..at, block);
            id.to_owned()
        }
        _ => {
            let id = named.unwrap_or_default();
            let bullet = live(id)?;
            let successors = change.replaced_by.clone().unwrap_or_default();
            for successor in &successors {
                if successor == id {
                    return Err(refused(
                        "invalid_input",
                        format!("replaced_by names {id} itself"),
                    ));
                }
                live(successor)?;
            }
            let line = lines.get(bullet.start).cloned().unwrap_or_default();
            let (title, _) = parts(&line);
            let mut gone = format!("- **{id}. {title}.** *Retired in v{to_version}.*");
            if !successors.is_empty() {
                gone.push_str(&format!(" Replaced by {}.", successors.join(", ")));
            }
            lines.drain(bullet.start..bullet.end);
            match text::section(&lines, "Retired") {
                Some((_, end)) => {
                    let at = text::trim_back(&lines, end);
                    let mut new = vec![gone];
                    if at > 0
                        && lines
                            .get(at - 1)
                            .is_some_and(|line| line.starts_with("## "))
                    {
                        new.insert(0, String::new());
                    }
                    text::splice(&mut lines, at..at, new);
                }
                None => {
                    let at = text::trim_back(&lines, lines.len());
                    text::splice(
                        &mut lines,
                        at..at,
                        vec![String::new(), "## Retired".to_owned(), String::new(), gone],
                    );
                    if lines.last().is_some_and(|line| !line.is_empty()) {
                        lines.push(String::new());
                    }
                }
            }
            id.to_owned()
        }
    };
    standard::set_field(&mut lines, "version", &to_version.to_string(), "title").map_err(
        |reason| {
            refused(
                "canon_invalid",
                format!("{FILE}: {}", reason.replace("STD-nn.md", "the file")),
            )
        },
    )?;
    draft.put_lines(FILE, &lines);
    let mut log = draft.lines(CHANGELOG);
    if log.is_empty() {
        log = text::lines("# Changelog: canon principles\n");
    }
    let entry = if pending {
        changelog::Entry::Pending(to_version)
    } else {
        changelog::Entry::Version(to_version)
    };
    changelog::write(&mut log, entry, &change.changelog_text(&[]), &draft.today);
    draft.put_lines(CHANGELOG, &log);
    if let Some(reason) = &change.why {
        let mut reasons = draft.lines(WHY);
        if reasons.is_empty() {
            reasons = text::lines("# Why: canon principles\n");
        }
        let at = text::trim_back(&reasons, reasons.len());
        let mut new = vec![format!("- **{id}.** {reason}")];
        if at > 0
            && reasons
                .get(at - 1)
                .is_some_and(|line| !line.starts_with("- "))
        {
            new.insert(0, String::new());
        }
        text::splice(&mut reasons, at..at, new);
        if reasons.last().is_some_and(|line| !line.is_empty()) {
            reasons.push(String::new());
        }
        draft.put_lines(WHY, &reasons);
    }
    let files = draft.publish(&[], &[NAME])?;
    let directory = draft.canon.at(DIRECTORY);
    Ok(Amended {
        dir: draft.dir.clone(),
        standard: NAME.to_owned(),
        op: Op::Principle,
        rules: vec![id],
        directory: directory.clone(),
        from_version: head,
        to_version,
        pending,
        files,
        warnings: Vec::new(),
        follow_up: vec![
            format!(
                "Show the diff of {directory}/ to the owner, then commit it as the canon principles v{to_version}; amend commits nothing."
            ),
            "Adopters pick up the principles with canon sync once the commit is on the canon's \
             branch."
                .to_owned(),
        ],
        others: Vec::new(),
    })
}
