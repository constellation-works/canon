//! `create`: a new standard from the canon's `_template/` at version 1,
//! under the next free id (never a retired one), written whole or not at
//! all.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use super::canon::{self, Canon};
use super::change::{Change, NewRule, Op, canonical_id};
use super::edit::budget;
use super::text::template::{self, Draft, Rule};
use super::text::{self, check, standard};
use super::{Amended, Error};
use crate::composition::Ctx;
use crate::format::index::{self, Dated, Entry, Index, Stamp, State};
use crate::format::lint::{self, Problem, Severity};
use crate::format::{FileKind, Tree};
use crate::worktree::{Error as WorktreeError, FILE_CAP, Mode, TREE_CAP};

/// The template's directory beneath the standards directory.
const TEMPLATE: &str = "_template";

/// Create the standard `change` describes in the canon in `dir`.
pub(super) fn create(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    change: &Change,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let canon = canon::open_for(ctx, dir.clone(), expected)?;
    canon.format_one("create")?;
    let today = ctx.now().date().to_string();
    let id = free_id(&canon, change.standard.as_deref())?;
    let slug = change.slug.as_deref().unwrap_or_default();
    slug_free(&canon, slug)?;
    let name = format!("{id}-{slug}");
    let templates = templates(&canon)?;
    let numbered = group(change.rules.as_deref().unwrap_or_default());
    let draft = Draft {
        id: &id,
        name: &name,
        title: change.title.as_deref().unwrap_or_default(),
        summary: change.summary.as_deref().unwrap_or_default(),
        intro: change.intro.as_deref(),
        applies_to: change.applies_to.as_deref().unwrap_or_default(),
        tags: change.tags.as_deref().unwrap_or_default(),
        related: change.related.as_deref().unwrap_or_default(),
        binds: change
            .binds
            .as_ref()
            .map(|binds| (binds.tags.as_slice(), binds.globs.as_slice())),
        rules: numbered
            .iter()
            .map(|(number, rule)| Rule {
                number: *number,
                cluster: rule.cluster.as_deref(),
                text: &rule.text,
                why: text::cite(
                    rule.why.as_deref().unwrap_or_default(),
                    rule.refs.as_deref().unwrap_or_default(),
                ),
                topic: rule.topic.as_deref(),
                gate: check::cell(rule.check.as_deref().unwrap_or_default()),
                exemplar: rule.exemplar.as_deref(),
            })
            .collect(),
        changelog: change.changelog_text(&[]),
        today: &today,
    };
    let mut files = template::render(&templates, &draft).map_err(|reason| Error::Refused {
        code: "canon_invalid",
        message: format!("{TEMPLATE}: {reason}"),
    })?;
    let index: Index = numbered
        .iter()
        .map(|(number, rule)| (*number, entry(rule, &today)))
        .collect();
    let order: Vec<u32> = numbered.iter().map(|(number, _)| *number).collect();
    files.insert(index::FILE.to_owned(), index::render(&index, &order));
    let verbatim: Vec<&str> = numbered
        .iter()
        .map(|(_, rule)| rule.text.as_str())
        .collect();
    let files = staged(&files);
    let live = check_lint(&canon, &id, &name, &files, &verbatim)?;
    write(&canon, &name, &files)?;
    let mut amended = created(&canon, dir, &id, &name, &order, &files, live);
    amended.follow_up.push(format!(
        "Adopters that want {id} add it to their declaration and pick it up with canon sync once the commit is on the canon's branch."
    ));
    Ok(amended)
}

/// The successful result of a new standard at version 1, written as `files`
/// with `live` rules live: its rules in `order`, the warnings its budget line
/// gives and the first follow-up line. The caller appends its own second line.
pub(super) fn created(
    canon: &Canon,
    dir: PathBuf,
    id: &str,
    name: &str,
    order: &[u32],
    files: &Tree,
    live: usize,
) -> Amended {
    let directory = canon.at(name);
    Amended {
        dir,
        standard: id.to_owned(),
        op: Op::Create,
        rules: order.iter().map(|number| format!("R{number}")).collect(),
        directory: directory.clone(),
        from_version: 0,
        to_version: 1,
        pending: false,
        files: files
            .files
            .keys()
            .map(|file| format!("{directory}/{file}"))
            .collect(),
        warnings: budget(canon, id, live),
        follow_up: vec![format!(
            "Show the diff of {directory}/ to the owner, then commit it as {id} v1; amend commits nothing."
        )],
        others: Vec::new(),
    }
}

/// The id the new standard takes: the one asked for, unless retired or
/// taken, else one above every id used or retired. When the highest id is
/// used or retired, no automatic id remains (`standard_ids_exhausted`);
/// an unused lower id can still be asked for.
pub(super) fn free_id(canon: &Canon, wanted: Option<&str>) -> Result<String, Error> {
    let (tree_dirs, head_dirs) = canon.directories();
    let used: BTreeSet<u32> = tree_dirs
        .keys()
        .chain(head_dirs.keys())
        .filter_map(|id| canonical_number(id))
        .collect();
    let retired: BTreeSet<u32> = canon
        .declaration
        .retired
        .iter()
        .filter_map(|retired| canonical_number(&retired.id))
        .collect();
    let next = used
        .union(&retired)
        .max()
        .copied()
        .unwrap_or(0)
        .checked_add(1)
        .map(|number| format!("STD-{number:02}"));
    let Some(wanted) = wanted else {
        return next.ok_or_else(exhausted);
    };
    let hint = next.as_deref().map_or_else(
        || "no id above the highest is left to take".to_owned(),
        |next| format!("next free: {next}"),
    );
    let number = canonical_id(wanted).unwrap_or_default();
    if retired.contains(&number) || canon.retired(wanted) {
        return Err(Error::Refused {
            code: "standard_retired",
            message: format!("{wanted} is a retired standard id; an id is never reused ({hint})"),
        });
    }
    if used.contains(&number) {
        return Err(Error::Refused {
            code: "standard_exists",
            message: format!(
                "{wanted} already exists; omit standard to take the next free id ({hint})"
            ),
        });
    }
    Ok(wanted.to_owned())
}

/// The refusal when the largest id is used or retired, leaving no id to take
/// automatically.
fn exhausted() -> Error {
    Error::Refused {
        code: "standard_ids_exhausted",
        message: format!(
            "no automatic standard id is left: STD-{} is used or retired; name an unused lower id in standard",
            u32::MAX
        ),
    }
}

/// Refuse `slug` when a standard in the working tree or at `HEAD` has it.
pub(super) fn slug_free(canon: &Canon, slug: &str) -> Result<(), Error> {
    let (tree_dirs, head_dirs) = canon.directories();
    if let Some(taken) = tree_dirs
        .values()
        .chain(head_dirs.values())
        .find(|directory| {
            directory
                .split_once('-')
                .and_then(|(_, rest)| rest.split_once('-'))
                .is_some_and(|(_, existing)| existing == slug)
        })
    {
        return Err(Error::Refused {
            code: "slug_exists",
            message: format!("slug {slug:?} already exists on {taken}"),
        });
    }
    Ok(())
}

/// The number of an id `STD-nn`, however many digits it has.
fn canonical_number(id: &str) -> Option<u32> {
    id.strip_prefix("STD-")?.parse().ok()
}

/// The template's five files, refusing a template that lacks one or holds
/// another.
fn templates(canon: &Canon) -> Result<BTreeMap<String, String>, Error> {
    let prefix = format!("{TEMPLATE}/");
    let present: Vec<&str> = canon
        .tree
        .files
        .keys()
        .filter_map(|path| path.strip_prefix(&prefix))
        .collect();
    let extra: Vec<&str> = present
        .iter()
        .copied()
        .filter(|file| !template::FILES.contains(file))
        .collect();
    if !extra.is_empty() {
        return Err(Error::Refused {
            code: "canon_invalid",
            message: format!("{TEMPLATE} holds unexpected file(s): {}", extra.join(", ")),
        });
    }
    let mut found = BTreeMap::new();
    for file in template::FILES {
        let text = canon
            .tree
            .text(&format!("{prefix}{file}"))
            .ok_or_else(|| Error::Refused {
                code: "canon_invalid",
                message: format!(
                    "{}/{TEMPLATE}/{file} is missing or not a regular file; create starts from the template",
                    canon.path
                ),
            })?;
        found.insert(file.to_owned(), text);
    }
    Ok(found)
}

/// The rules numbered in file order: grouped by cluster in the order each
/// cluster first appears, or as given when none has a cluster.
fn group(rules: &[NewRule]) -> Vec<(u32, &NewRule)> {
    let mut clusters: Vec<Option<&str>> = Vec::new();
    for rule in rules {
        if !clusters.contains(&rule.cluster.as_deref()) {
            clusters.push(rule.cluster.as_deref());
        }
    }
    clusters
        .into_iter()
        .flat_map(|cluster| {
            rules
                .iter()
                .filter(move |rule| rule.cluster.as_deref() == cluster)
        })
        .zip(1..)
        .map(|(rule, number)| (number, rule))
        .collect()
}

/// A new rule's `rules.toml` entry.
fn entry(rule: &NewRule, today: &str) -> Entry {
    Entry {
        state: State::Live,
        cluster: rule.cluster.clone(),
        added: Stamp::Known(Dated {
            version: 1,
            date: today.to_owned(),
        }),
        changed: None,
        retired: None,
        merged_into: None,
        origin: rule
            .origin
            .unwrap_or(crate::format::index::Origin::Unrecorded),
        refs: rule.refs.clone().unwrap_or_default(),
        check: rule.kind.unwrap_or(crate::format::index::Check::Review),
        partial: rule.partial.unwrap_or(false),
        script: rule.script.clone(),
        kept: None,
    }
}

/// The text files of a new standard as the files to write, each a plain
/// regular file.
pub(super) fn staged(files: &BTreeMap<String, String>) -> Tree {
    files.iter().fold(Tree::default(), |tree, (file, content)| {
        tree.with(file, content.as_bytes())
    })
}

/// Lint the canon with the new standard and refuse when it fails or a
/// rule's words did not land verbatim. Returns its live rules.
pub(super) fn check_lint(
    canon: &Canon,
    id: &str,
    name: &str,
    files: &Tree,
    verbatim: &[&str],
) -> Result<usize, Error> {
    let mut tree: Tree = canon.tree.clone();
    for (file, content) in &files.files {
        tree.files.insert(format!("{name}/{file}"), content.clone());
    }
    within_read_caps(canon, name, files, &tree)?;
    let report = lint::canon(&canon.config, &tree);
    let mut problems: Vec<Problem> = report
        .problems
        .into_iter()
        .filter(|problem| problem.standard == id && problem.severity == Severity::Error)
        .collect();
    problems.extend(canon.broken_answers(&tree, &canon.declaration, id));
    let main = files.text(&format!("{id}.md")).unwrap_or_default();
    if verbatim.iter().any(|text| !main.contains(text)) {
        problems.push(Problem {
            standard: id.to_owned(),
            code: "text_not_verbatim",
            severity: Severity::Error,
            message: format!("{id}: a rule's text did not land verbatim"),
        });
    }
    if let Some(first) = problems.first() {
        return Err(Error::Unclean {
            standard: id.to_owned(),
            first: first.message.clone(),
            problems,
        });
    }
    Ok(standard::rules(&text::lines(&main)).len())
}

/// Refuse generated files the next ordinary read would refuse: one past
/// [`FILE_CAP`], or the standards directory (with them) past [`TREE_CAP`].
/// Seeding wraps scripts after the source's own size checks, so a source
/// within the caps can still produce a copy beyond them.
fn within_read_caps(canon: &Canon, name: &str, files: &Tree, tree: &Tree) -> Result<(), Error> {
    let size = |file: &crate::format::File| u64::try_from(file.bytes.len()).unwrap_or(u64::MAX);
    if let Some(file) = files
        .files
        .iter()
        .find(|(_, file)| size(file) > FILE_CAP)
        .map(|(file, _)| file)
    {
        return Err(WorktreeError::TooLarge {
            path: canon.at(&format!("{name}/{file}")),
        }
        .into());
    }
    let total = tree
        .files
        .values()
        .fold(0_u64, |total, file| total.saturating_add(size(file)));
    if total > TREE_CAP {
        return Err(Error::Refused {
            code: "file_too_large",
            message: format!(
                "{}: aggregate size exceeds the {TREE_CAP}-byte read cap",
                canon.path
            ),
        });
    }
    Ok(())
}

/// Write the new directory beside the others under a temporary name, then
/// rename it into place, so it appears whole or not at all. Each file is
/// written as its bytes, an executable one with the executable bit. The
/// staging directory is created new: a directory already at its name is
/// refused and left as it is, and rollback removes only what this call
/// created.
pub(super) fn write(canon: &Canon, name: &str, files: &Tree) -> Result<(), Error> {
    let target = canon.at(name);
    if canon.worktree.exists(&target)? {
        return Err(canon::concurrent(&format!(
            "{target} appeared while the standard was prepared; nothing was written, retry"
        )));
    }
    let staging = canon.at(&format!(".{name}.amend"));
    canon.worktree.create_new_dir(&staging)?;
    let staged = files.files.iter().try_for_each(|(file, content)| {
        if let Some((parent, _)) = file.rsplit_once('/') {
            canon.worktree.create_dir(&format!("{staging}/{parent}"))?;
        }
        let mode = if content.kind == FileKind::Executable {
            Mode::Executable
        } else {
            Mode::Plain
        };
        canon
            .worktree
            .create(&format!("{staging}/{file}"), &content.bytes, mode)
    });
    let renamed = staged.and_then(|()| canon.worktree.rename_dir(&staging, &target));
    let Err(write) = renamed else {
        return Ok(());
    };
    // With the staging directory gone, the rename landed before the
    // failure: the new standard is in place and comes out again.
    let landed = !matches!(write, WorktreeError::Exists { .. })
        && matches!(canon.worktree.exists(&staging), Ok(false));
    let leftover = if landed { target } else { staging };
    match canon.worktree.remove_dir(&leftover) {
        Ok(()) => Err(write.into()),
        Err(cleanup) => Err(Error::Rollback {
            write,
            cleanup: vec![cleanup],
            remaining: vec![leftover],
        }),
    }
}
