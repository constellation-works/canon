//! `create` with `from`: a standard copied from another canon at a named
//! commit, read from git objects, under the next free id at version 1.
//! Every rule keeps its number, text and check, and becomes `seeded`, its
//! one ref naming the source canon and commit; a rule retired there stays
//! retired, stamped `Retired in v1` (docs/design/0-canon/2_design.md §4).

use super::canon;
use super::change::{Change, Seed};
use super::create::{check_lint, free_id, slug_free, staged, write};
use super::edit::budget;
use super::text::{self, template, why};
use super::{Amended, Error, Op};
use crate::composition::Ctx;
use crate::format::config;
use crate::format::index::{self, Check, Dated, Origin, Stamp, State};
use crate::format::{FileKind, Tree, standard_id};
use crate::git::{Error as GitError, Repository};
use crate::worktree::Worktree;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// How many characters of the source commit id a seeded rule's ref keeps.
const SHORT: usize = 12;

/// A standard of another canon, at a commit.
struct Source {
    /// The other canon's `[canon] name`.
    name: String,
    /// The full commit id.
    commit: String,
    /// `STD-nn` there.
    id: String,
    /// Its directory there, `STD-nn-<slug>`.
    directory: String,
    /// Its files, keyed relative to its directory.
    files: Tree,
}

/// Create the standard `change` copies from `from` in the canon in `dir`.
pub(super) fn seed(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    change: &Change,
    from: &Seed,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let canon = canon::open_for(ctx, dir.clone(), expected)?;
    canon.format_one("create")?;
    let today = ctx.now().date().to_string();
    let source = source(ctx, &dir, from)?;
    let id = free_id(&canon, change.standard.as_deref())?;
    let slug = match change.slug.as_deref() {
        Some(slug) => slug.to_owned(),
        None => source
            .directory
            .split_once('-')
            .and_then(|(_, rest)| rest.split_once('-'))
            .map(|(_, slug)| slug.to_owned())
            .unwrap_or_default(),
    };
    slug_free(&canon, &slug)?;
    let name = format!("{id}-{slug}");
    let short = source.commit.get(..SHORT).unwrap_or(&source.commit);
    let reference = format!("{}@{short}", source.name);
    let read = |file: &str| {
        source.files.text(file).ok_or_else(|| {
            not_found(format!(
                "{}/{file} is not at {short}; from names a format 1 standard, copied whole",
                source.directory
            ))
        })
    };
    let mut index = index::parse(&read(index::FILE)?).map_err(|reason| {
        not_found(format!(
            "{}/rules.toml at {short} is not a format 1 index: {reason}",
            source.directory
        ))
    })?;
    let retired: Vec<u32> = index
        .iter()
        .filter(|(_, entry)| entry.state == State::Retired)
        .map(|(number, _)| *number)
        .collect();
    let renamed = |text: &str| rename_heading(text, &source.id, &id);
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let mut main = text::lines(&renamed(&read(&format!("{}.md", source.id))?));
    let mut fields: BTreeMap<&str, String> = BTreeMap::from([
        ("id", name.clone()),
        ("version", "1".to_owned()),
        ("created_date", today.clone()),
        ("updated_date", today.clone()),
        ("last_validated", today.clone()),
    ]);
    if let Some(title) = &change.title {
        fields.insert("title", template::scalar(title));
    }
    if let Some(summary) = &change.summary {
        fields.insert("summary", template::scalar(summary));
    }
    template::set_fields(&mut main, &fields);
    for rule in text::standard::rules(&main)
        .iter()
        .filter(|rule| rule.retired)
    {
        if let Some(lead) = main.get_mut(rule.start) {
            *lead = at_version_one(lead, "*Retired in v");
        }
    }
    files.insert(format!("{id}.md"), text::join(&main));
    let cites = [reference.clone()];
    let mut reasons = text::lines(&renamed(&read("why.md")?));
    for number in index.keys() {
        why::cite_refs(&mut reasons, *number, &cites);
    }
    files.insert("why.md".to_owned(), text::join(&reasons));
    let mut gates = text::lines(&renamed(&read("checks.md")?));
    for row in &mut gates {
        let first = row.split('|').nth(1).unwrap_or_default().trim();
        if retired.iter().any(|number| first == format!("R{number}")) {
            *row = at_version_one(row, " in v");
        }
    }
    files.insert("checks.md".to_owned(), text::join(&gates));
    files.insert("exemplars.md".to_owned(), renamed(&read("exemplars.md")?));
    let log = text::lines(&renamed(&read("CHANGELOG.md")?));
    let preamble = log
        .iter()
        .position(|line| line.starts_with("- "))
        .unwrap_or(log.len());
    let mut seeded_log: Vec<String> = log.into_iter().take(preamble).collect();
    seeded_log.push(format!(
        "- **v1 ({today}):** {} Seeded from {reference}.",
        change.changelog_text(&[])
    ));
    files.insert("CHANGELOG.md".to_owned(), text::join(&seeded_log));
    let added = Dated {
        version: 1,
        date: today.clone(),
    };
    for entry in index.values_mut() {
        entry.origin = Origin::Seeded;
        entry.refs = vec![reference.clone()];
        entry.added = Stamp::Known(added.clone());
        entry.changed = None;
        entry.kept = None;
        if entry.state == State::Retired {
            entry.retired = Some(added.clone());
        }
    }
    let order: Vec<u32> = text::standard::rules(&main)
        .iter()
        .map(|rule| rule.number)
        .collect();
    files.insert(index::FILE.to_owned(), index::render(&index, &order));
    let mut files = staged(&files);
    // Keep the source program intact and translate its finding output at runtime.
    for script in index
        .values()
        .filter(|entry| entry.check == Check::Portable)
        .filter_map(|entry| entry.script.as_deref())
    {
        let copy = source
            .files
            .files
            .get(script)
            .filter(|file| file.kind != FileKind::Other)
            .ok_or_else(|| {
                not_found(format!(
                    "{}/{script} is not at {short}; from names a format 1 standard, copied whole",
                    source.directory
                ))
            })?;
        if script.ends_with(".py") {
            return Err(Error::Refused {
                code: "invalid_input",
                message: format!(
                    "{}/{script} is a Python script; create wraps POSIX sh scripts only, so a source with one cannot be seeded",
                    source.directory
                ),
            });
        }
        let mut copy = copy.clone();
        copy.bytes = rebind_findings(&copy.bytes, &source.id, &id);
        files.files.insert(script.to_owned(), copy);
    }
    let live = check_lint(&canon, &id, &name, &files, &[])?;
    write(&canon, &name, &files)?;
    let directory = canon.at(&name);
    Ok(Amended {
        dir,
        standard: id.clone(),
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
        warnings: budget(&canon, &id, live),
        follow_up: vec![
            format!(
                "Show the diff of {directory}/ to the owner, then commit it as {id} v1; amend commits nothing."
            ),
            format!(
                "Its rules are seeded from {reference}; an incident or a direction here replaces a rule's origin with amend."
            ),
        ],
        others: Vec::new(),
    })
}

/// Run the original script unchanged, translating only stdout finding prefixes.
fn rebind_findings(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    let mut delimiter = "CANON_SEEDED_SCRIPT".to_owned();
    while bytes
        .split(|byte| *byte == b'\n')
        .any(|line| line == delimiter.as_bytes())
    {
        delimiter.push('_');
    }
    // The non-newline sentinel keeps command substitution from stripping the
    // script's final newlines. The extra blank line terminates a continuation,
    // and the sentinel is a shell comment rather than part of the program.
    //
    // The here-document is never inside a command substitution: bash 3.2,
    // macOS's /bin/sh, parses a here-document's body inside `$( )` as code,
    // so a `case` pattern's `)` in the script closes the substitution. The
    // exit status reaches the last stage of the pipeline on fd 3 instead.
    let mut result = format!(
        "#!/bin/sh\nexec 4>&1\n{{ {{ sh -c 'eval \"$(cat <&5; printf \"\\n#\")\" 5<&-' \
         \"$0\" 3>&- 4>&- 5<<'{delimiter}'\n"
    )
    .into_bytes();
    result.extend_from_slice(bytes);
    if !bytes.ends_with(b"\n") {
        result.push(b'\n');
    }
    result.extend_from_slice(
        format!(
            "{delimiter}\nprintf '%s' \"$?\" >&3; }} | \
             sed 's/^{from} §R\\([0-9]\\)/{to} §R\\1/' >&4 || \
             printf 'x' >&3; }} 3>&1 | {{ read -r status || :; exit \"$status\"; }}\n"
        )
        .as_bytes(),
    );
    result
}

/// The standard `from` names, read from the other canon's git objects at
/// its revision: only its own directory is read, so the size caps apply to
/// that standard, not to the whole canon. A repository, revision or standard
/// that is not there is `source_not_found`; any other failure keeps its own
/// code.
fn source(ctx: &Ctx<'_>, dir: &Path, from: &Seed) -> Result<Source, Error> {
    let root = dir.join(&from.canon);
    if !Worktree::new(root.clone()).holds_git() {
        return Err(not_found(format!(
            "{}: is not a repository's root; from names a canon's root",
            from.canon
        )));
    }
    let repository = Repository::new(root, ctx.state().search_path().cloned());
    let missing = |err: GitError| {
        if absent(&err) {
            not_found(format!("{}: {err}", from.canon))
        } else {
            Error::Git(err)
        }
    };
    let commit = repository.commit(&from.rev).map_err(missing)?;
    let bytes = repository.read(&commit, config::FILE).map_err(missing)?;
    let declaration = String::from_utf8(bytes)
        .ok()
        .and_then(|text| config::parse(&text).ok())
        .and_then(|parsed| parsed.canon)
        .ok_or_else(|| {
            not_found(format!(
                "{}: {} at {} declares no [canon]; from names a canon's root",
                from.canon,
                config::FILE,
                from.rev
            ))
        })?;
    let directory = repository
        .paths(&commit, &declaration.path)
        .map_err(missing)?
        .into_iter()
        .find(|directory| standard_id(directory).as_deref() == Some(from.standard.as_str()))
        .ok_or_else(|| {
            not_found(format!(
                "{} is not a standard of {} at {}",
                from.standard, from.canon, from.rev
            ))
        })?;
    let files = repository
        .tree(&commit, &format!("{}/{directory}", declaration.path))
        .map_err(missing)?;
    Ok(Source {
        name: declaration.name,
        commit,
        id: from.standard.clone(),
        directory,
        files,
    })
}

/// Whether `err` says the source is not there: no repository, revision,
/// file or directory where `from` points. Anything else (a file past the
/// cap, a timeout, `git` failing) is not an absence and keeps its code.
fn absent(err: &GitError) -> bool {
    matches!(
        err,
        GitError::RevUnknown { .. }
            | GitError::NotFound { .. }
            | GitError::NotDirectory { .. }
            | GitError::NotRegular { .. }
    )
}

/// `line` with the version after the first `marker` (`… in v12`) made `1`: a
/// rule retired in the source is retired in the copy's first version.
fn at_version_one(line: &str, marker: &str) -> String {
    let Some((before, after)) = line.split_once(marker) else {
        return line.to_owned();
    };
    let digits = after.len()
        - after
            .trim_start_matches(|character: char| character.is_ascii_digit())
            .len();
    if digits == 0 {
        return line.to_owned();
    }
    format!(
        "{before}{marker}1{}",
        after.get(digits..).unwrap_or_default()
    )
}

/// Rename an identity in a document's top-level heading, leaving its prose
/// and citations untouched. Frontmatter identity is set separately.
fn rename_heading(text: &str, from: &str, to: &str) -> String {
    let mut seen_heading = false;
    text.split_inclusive('\n')
        .map(|line| {
            if !seen_heading && line.starts_with("# ") {
                seen_heading = true;
                for prefix in [
                    "# ",
                    "# Why: ",
                    "# Why — ",
                    "# Checks: ",
                    "# Checks — ",
                    "# Machine checks — ",
                    "# Exemplars: ",
                    "# Exemplars — ",
                    "# Changelog: ",
                    "# Changelog — ",
                ] {
                    if let Some(after) = line
                        .strip_prefix(prefix)
                        .and_then(|line| line.strip_prefix(from))
                        && !after.starts_with(|character: char| {
                            character.is_ascii_alphanumeric() || matches!(character, '_' | '@')
                        })
                    {
                        return format!("{prefix}{to}{after}");
                    }
                }
            }
            line.to_owned()
        })
        .collect()
}

/// The `source_not_found` refusal.
fn not_found(message: String) -> Error {
    Error::Refused {
        code: "source_not_found",
        message,
    }
}
