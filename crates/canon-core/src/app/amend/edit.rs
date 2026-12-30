//! `add`, `change`, `retire` and `editorial`: one change to one standard,
//! written across its prose and its `rules.toml`, linted before a byte is
//! written.
//!
//! Versioning (docs/design/0-canon/2_design.md §3.6): the committed version is
//! the one at `HEAD` (`0` for a standard not committed yet). A normative op
//! bumps it by one; while the working tree already holds that bump
//! uncommitted, a further normative op joins the pending version and its
//! changelog entry. `editorial` never bumps.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::canon::{self, Canon};
use super::change::{Change, Op};
use super::text::{self, Clusters, changelog, check, exemplar, standard, why};
use super::{Amended, Error, Warning};
use crate::composition::Ctx;
use crate::format::index::{self, Check, Dated, Entry, Facts, Index, Stamp, State};
use crate::format::lint::{self, Problem, Severity};
use crate::format::part::{self, SUBGROUP_FILES, SUBGROUP_RULES};
use crate::format::{Tree, config, frontmatter, listing, principle, rule};

/// A standard's files, by name, as lines.
type Files = BTreeMap<String, Vec<String>>;

/// The standard a change names, as read.
struct Standard {
    /// `STD-nn`.
    id: String,
    /// `STD-nn-<slug>`.
    directory: String,
    /// `STD-nn.md`.
    main: String,
    /// Its files in the working tree, as text.
    before: BTreeMap<String, String>,
    /// Its rules at `HEAD`, none when it is not committed.
    committed: Vec<standard::Rule>,
    /// Its version at `HEAD`.
    head_version: u32,
    /// Whether the canon is format 2: the standard has parts, the keys
    /// format 2 adds to `rules.toml`, and a generated `INDEX.md`.
    parts: bool,
    /// The files of the part the change edits.
    part: PartFiles,
}

/// The files of one part of a standard, by name beneath its directory.
struct PartFiles {
    /// The subgroup's key; `None` for the common part.
    key: Option<String>,
    /// The rules file: `STD-nn.md` or `<key>/rules.md`.
    rules: String,
    /// The reasons.
    why: String,
    /// The gates.
    checks: String,
    /// The examples.
    exemplars: String,
}

impl PartFiles {
    /// The files of the part `key` of a standard whose rules file is `main`.
    fn of(key: Option<&str>, main: &str) -> Self {
        let named = |file: &str| key.map_or_else(|| file.to_owned(), |key| format!("{key}/{file}"));
        Self {
            key: key.map(str::to_owned),
            rules: key.map_or_else(|| main.to_owned(), |key| format!("{key}/{SUBGROUP_RULES}")),
            why: named("why.md"),
            checks: named("checks.md"),
            exemplars: named("exemplars.md"),
        }
    }
}

/// What a rule op writes, beside the change itself.
struct RuleEdit<'edit> {
    op: Op,
    number: u32,
    cluster: Option<&'edit str>,
    clusters: &'edit Clusters,
    to_version: u32,
    cites: &'edit [String],
    /// The refs the rule's index entry already records, before this change.
    kept: &'edit [String],
}

/// Write `change`, an `op` other than `create`, into the canon in `dir`.
pub(super) fn edit(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    op: Op,
    change: &Change,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let canon = canon::open_for(ctx, dir.clone(), expected)?;
    let today = ctx.now().date().to_string();
    let mut read = standard(&canon, change.standard.as_deref().unwrap_or_default())?;
    if !read.parts
        && (change.subgroup.is_some() || change.realizes.is_some() || change.to.is_some())
    {
        return Err(refused(
            "format_unsupported",
            "subgroup, realizes and to need a format 2 canon and canon.toml says format 1; \
             docs/format.md §9 gives the move to format 2"
                .to_owned(),
        ));
    }
    expect_head(
        &read.id,
        read.head_version,
        change.expect_version.or(Some(0)),
    )?;
    let main_before = read.before.get(&read.main).map_or("", String::as_str);
    let pending = pending_version(&read.id, read.head_version, main_before)?;
    let bumped = op.normative() || pending;
    let to_version = if bumped {
        next_version(&read.id, read.head_version)?
    } else {
        read.head_version
    };
    let mut files: Files = read
        .before
        .iter()
        .map(|(name, content)| (name.clone(), text::lines(content)))
        .collect();
    let everywhere = all_rules(&read, &files);
    let absorbed = if op == Op::Merge {
        merged(change, &read.id, &everywhere)?
    } else {
        Vec::new()
    };
    let held = read.before.get(index::FILE).map_or("", String::as_str);
    let early_facts = if op == Op::Add {
        Some(parse_facts(&read.id, held, read.parts)?)
    } else {
        None
    };
    let indexed_highest = early_facts
        .as_ref()
        .and_then(|facts| facts.rules.keys().next_back().copied())
        .unwrap_or(0);
    let number = match &change.rule {
        Some(_) => Some(target(
            change,
            op,
            &everywhere,
            &read.committed,
            indexed_highest,
        )?),
        None if op == Op::Add => Some(target(
            change,
            op,
            &everywhere,
            &read.committed,
            indexed_highest,
        )?),
        None => None,
    };
    read.part = part_of(&read, &files, op, change, number, &absorbed)?;
    let main_lines = files.get(&read.part.rules).cloned().unwrap_or_default();
    let rules = standard::rules(&main_lines);
    let mut facts = if let Some(facts) = early_facts {
        facts
    } else {
        parse_facts(&read.id, held, read.parts)?
    };
    let original = facts.clone();
    let gives_way = gives_way(&canon, op, change)?;
    let index = &mut facts.rules;
    let cites = change.refs();
    if let Some(number) = number {
        let mut clusters = standard::clusters(&rules);
        let cluster = if op == Op::Add {
            let cluster = add_cluster(change, &main_lines, read.part.key.is_some())?;
            if let (Some(name), true) = (&cluster, read.part.key.is_some()) {
                standard::ensure_cluster(files.entry(read.part.rules.clone()).or_default(), name);
            }
            clusters.entry(cluster.clone()).or_default().insert(number);
            cluster
        } else {
            rules
                .iter()
                .find(|rule| rule.number == number)
                .and_then(|rule| rule.cluster.clone())
        };
        let kept = index
            .get(&number)
            .map(|entry| entry.refs.clone())
            .unwrap_or_default();
        write_rule(
            &mut files,
            &read,
            &rules,
            &RuleEdit {
                op,
                number,
                cluster: cluster.as_deref(),
                clusters: &clusters,
                to_version,
                cites: &cites,
                kept: &kept,
            },
            change,
        )?;
        record(index, op, number, cluster, to_version, &today, change)
            .map_err(|reason| invalid(&read.id, &reason))?;
        for absorbed in &absorbed {
            absorb(
                &mut files,
                index,
                &read,
                &rules,
                &clusters,
                (*absorbed, number),
                &Dated {
                    version: to_version,
                    date: today.clone(),
                },
            )
            .map_err(|reason| invalid(&read.id, &reason))?;
        }
        if op == Op::Retire {
            clear_retired_provenance(&mut facts, number);
        }
        for retired in &absorbed {
            clear_retired_provenance(&mut facts, *retired);
        }
        if read.parts && op == Op::Add {
            let reach = facts.reach.entry(number).or_default();
            reach.subgroup.clone_from(&read.part.key);
            reach.realizes = change.realizes.clone().unwrap_or_default();
        }
        if let Some(principle) = &gives_way {
            facts.reach.entry(number).or_default().moved_to = vec![principle.clone()];
        }
    }
    if let Some(binds) = &change.binds {
        let lines = files.entry(read.main.clone()).or_default();
        standard::set_binds(lines, &binds.tags, &binds.globs)
            .map_err(|reason| invalid(&read.id, &reason))?;
    }
    let entry = match (op.normative(), pending) {
        (true, true) => changelog::Entry::Pending(to_version),
        (true, false) => changelog::Entry::Version(to_version),
        (false, _) => changelog::Entry::Editorial,
    };
    changelog::write(
        files.entry("CHANGELOG.md".to_owned()).or_default(),
        entry,
        &change.changelog_text(&cites),
        &today,
    );
    if bumped {
        let lines = files.entry(read.main.clone()).or_default();
        standard::stamp(lines, to_version, &today).map_err(|reason| invalid(&read.id, &reason))?;
    }
    let mut after: BTreeMap<String, String> = files
        .iter()
        .map(|(name, lines)| (name.clone(), text::join(lines)))
        .collect();
    let order: Vec<u32> = part_names(&read)
        .iter()
        .filter_map(|part| after.get(&part.rules))
        .flat_map(|content| standard::rules(&text::lines(content)))
        .map(|rule| rule.number)
        .collect();
    if facts != original {
        after.insert(index::FILE.to_owned(), index::render_facts(&facts, &order));
    }
    if read.parts {
        let mut tree = canon.tree.clone();
        for (name, content) in &after {
            tree = tree.with(&format!("{}/{name}", read.directory), content.as_bytes());
        }
        let parts = part::parts(&tree, &read.directory, &read.main);
        after.insert(
            listing::FILE.to_owned(),
            listing::render(&read.id, &parts, &facts),
        );
    }
    let verbatim = change.text.as_deref().filter(|_| op != Op::Editorial);
    let live = check_lint(&canon, &read, &after, verbatim)?;
    let changed: Vec<canon::Write> = after
        .iter()
        .filter(|(name, content)| read.before.get(*name) != Some(*content))
        .map(|(name, content)| {
            (
                format!("{}/{name}", read.directory),
                read.before.get(name).map(|text| text.clone().into_bytes()),
                content.clone().into_bytes(),
            )
        })
        .collect();
    canon.write(&changed)?;
    let directory = canon.at(&read.directory);
    let mut follow_up = Vec::new();
    if bumped {
        follow_up.push(format!(
            "Show the diff of {directory}/ to the owner, then commit it as {} v{to_version} with any other changes agreed for that version; amend commits nothing.",
            read.id
        ));
        follow_up.push(format!(
            "Adopters pick up {} v{to_version} with canon sync once the commit is on the canon's branch.",
            read.id
        ));
    } else {
        follow_up.push(format!(
            "Commit the editorial change to {directory}/; amend commits nothing."
        ));
    }
    Ok(Amended {
        dir,
        standard: read.id.clone(),
        op,
        rules: number
            .into_iter()
            .chain(absorbed)
            .map(|number| format!("R{number}"))
            .collect(),
        directory,
        from_version: read.head_version,
        to_version,
        pending,
        files: changed.iter().map(|(file, _, _)| canon.at(file)).collect(),
        warnings: budget(&canon, &read.id, live),
        follow_up,
        others: Vec::new(),
    })
}

/// The parts of the standard as read: the common part, then each subgroup
/// directory of the working tree.
fn part_names(read: &Standard) -> Vec<PartFiles> {
    let mut keys: Vec<&str> = read
        .before
        .keys()
        .filter_map(|name| name.strip_suffix(&format!("/{SUBGROUP_RULES}")))
        .collect();
    keys.sort_unstable();
    std::iter::once(PartFiles::of(None, &read.main))
        .chain(
            keys.into_iter()
                .map(|key| PartFiles::of(Some(key), &read.main)),
        )
        .collect()
}

/// Every rule of the standard, across its parts; only a rule's number and
/// whether it is retired mean anything outside its own file.
fn all_rules(read: &Standard, files: &Files) -> Vec<standard::Rule> {
    part_names(read)
        .iter()
        .filter_map(|part| files.get(&part.rules))
        .flat_map(|lines| standard::rules(lines))
        .collect()
}

/// Parse the standard's rule index in the version its format uses.
fn parse_facts(id: &str, held: &str, parts: bool) -> Result<Facts, Error> {
    let facts = if parts {
        index::parse_facts(held)
    } else {
        index::parse(held).map(|rules| Facts {
            rules,
            ..Facts::default()
        })
    };
    facts.map_err(|reason| invalid(id, &format!("rules.toml: {reason}")))
}

/// The part a change edits: for `add` the subgroup it names, or the common
/// part; otherwise the part that holds the rule. A merge stays within one
/// part.
fn part_of(
    read: &Standard,
    files: &Files,
    op: Op,
    change: &Change,
    number: Option<u32>,
    absorbed: &[u32],
) -> Result<PartFiles, Error> {
    let parts = part_names(read);
    let holds = |part: &PartFiles, number: u32| {
        files.get(&part.rules).is_some_and(|lines| {
            standard::rules(lines)
                .iter()
                .any(|rule| rule.number == number)
        })
    };
    if op == Op::Add {
        let wanted = change.subgroup.as_deref();
        return parts
            .into_iter()
            .find(|part| part.key.as_deref() == wanted)
            .ok_or_else(|| {
                refused(
                    "unknown_subgroup",
                    format!(
                        "{} has no subgroup {}; op subgroup creates one",
                        read.id,
                        wanted.unwrap_or_default()
                    ),
                )
            });
    }
    let Some(number) = number else {
        return Ok(PartFiles::of(None, &read.main));
    };
    let Some(found) = parts.into_iter().find(|part| holds(part, number)) else {
        return Ok(PartFiles::of(None, &read.main));
    };
    if let Some(elsewhere) = absorbed.iter().find(|absorbed| !holds(&found, **absorbed)) {
        return Err(merge_invalid(format!(
            "{}: R{elsewhere} is in another part than R{number}; a merge stays within one part (op place moves a rule first)",
            read.id
        )));
    }
    Ok(found)
}

/// The canon principle a `retire` gives way to, when it names one: it must
/// be live.
fn gives_way(canon: &Canon, op: Op, change: &Change) -> Result<Option<String>, Error> {
    let Some(to) = change.to.as_deref().filter(|_| op == Op::Retire) else {
        return Ok(None);
    };
    let (principles, _) = principle::parse(&canon.tree.text(principle::FILE).unwrap_or_default());
    let live = principle::parse_id(to).is_some_and(|number| principles.is_live(number));
    if !live {
        return Err(refused(
            "unknown_principle",
            format!("{to} is not a live canon principle in {}", principle::FILE),
        ));
    }
    Ok(Some(to.to_owned()))
}

/// The standard `id` names, read from the working tree and `HEAD`.
fn standard(canon: &Canon, id: &str) -> Result<Standard, Error> {
    if canon.retired(id) {
        return Err(refused(
            "standard_retired",
            format!("{id} is a retired standard id; a retired id is never reused"),
        ));
    }
    let (tree_dirs, head_dirs) = canon.directories();
    let (directory, in_head) = match (head_dirs.get(id), tree_dirs.get(id)) {
        (Some(directory), _) => (directory.clone(), true),
        (None, Some(directory)) => (directory.clone(), false),
        (None, None) => {
            let mut known: Vec<&String> = tree_dirs.keys().chain(head_dirs.keys()).collect();
            known.sort_unstable();
            known.dedup();
            let known: Vec<&str> = known.into_iter().map(String::as_str).collect();
            let known = if known.is_empty() {
                "none".to_owned()
            } else {
                known.join(", ")
            };
            return Err(Error::Refused {
                code: "unknown_standard",
                message: format!(
                    "{id} is not a standard under {} (available: {known}); use op create to start one from _template",
                    canon.path
                ),
            });
        }
    };
    let main = format!("{id}.md");
    let mut before = BTreeMap::new();
    for name in std::iter::once(main.as_str())
        .chain(lint::PROSE_FILES)
        .chain(std::iter::once(index::FILE))
    {
        let content = canon
            .tree
            .text(&format!("{directory}/{name}"))
            .ok_or_else(|| {
                invalid(
                    id,
                    &format!(
                        "{}/{directory}/{name} is missing or not a regular file in the working tree",
                        canon.path
                    ),
                )
            })?;
        before.insert(name.to_owned(), content);
    }
    let parts = canon.declaration.format >= config::LATEST;
    if parts {
        let mut extra = vec![listing::FILE.to_owned()];
        for key in part::subgroups(&canon.tree, &directory) {
            extra.extend(SUBGROUP_FILES.iter().map(|file| format!("{key}/{file}")));
        }
        for name in extra {
            if let Some(content) = canon.tree.text(&format!("{directory}/{name}")) {
                before.insert(name, content);
            }
        }
    }
    let (committed, head_version) = if in_head {
        let text = canon
            .head
            .text(&format!("{directory}/{main}"))
            .unwrap_or_default();
        let found = version(&text)
            .ok_or_else(|| invalid(id, &format!("{main} at HEAD has no valid version")))?;
        let mut rules = standard::rules(&text::lines(&text));
        if parts {
            for key in part::subgroups(&canon.head, &directory) {
                let text = canon
                    .head
                    .text(&format!("{directory}/{key}/{SUBGROUP_RULES}"))
                    .unwrap_or_default();
                rules.extend(standard::rules(&text::lines(&text)));
            }
        }
        (rules, found)
    } else {
        (Vec::new(), 0)
    };
    let part = PartFiles::of(None, &main);
    Ok(Standard {
        id: id.to_owned(),
        directory,
        main,
        before,
        committed,
        head_version,
        parts,
        part,
    })
}

/// The frontmatter version of `STD-nn.md`, when it is a positive integer.
pub(super) fn version(text: &str) -> Option<u32> {
    frontmatter::version(&frontmatter::fields(text))
}

/// Refuse when `expect` is `Some` and differs from `head_version`.
pub(super) fn expect_head(id: &str, head_version: u32, expect: Option<u32>) -> Result<(), Error> {
    if let Some(expect) = expect.filter(|expect| *expect != head_version) {
        return Err(refused(
            "version_conflict",
            format!(
                "{id} is at version {head_version} at HEAD, not {expect}; re-read the standard and retry with expect_version {head_version}"
            ),
        ));
    }
    Ok(())
}

/// The next standard version, or a refusal when the version space is exhausted.
pub(super) fn next_version(id: &str, head_version: u32) -> Result<u32, Error> {
    head_version.checked_add(1).ok_or_else(|| {
        refused(
            "version_exhausted",
            format!("{id} is at the maximum version {head_version}; it cannot be bumped"),
        )
    })
}

/// Whether `main_text` holds an uncommitted bump over `head_version`,
/// refusing any other working-tree version.
pub(super) fn pending_version(id: &str, head_version: u32, main_text: &str) -> Result<bool, Error> {
    let tree_version = version(main_text);
    if tree_version == Some(head_version) {
        Ok(false)
    } else if tree_version.is_some() && tree_version == head_version.checked_add(1) {
        Ok(true)
    } else {
        Err(refused(
            "pending_version_invalid",
            format!(
                "{id}'s working tree is at version {} over {head_version} at HEAD; a working tree holds the committed version or one uncommitted bump",
                tree_version.map_or_else(|| "none".to_owned(), |found| found.to_string()),
            ),
        ))
    }
}

/// The number a new rule of `id` takes after `highest`, or a refusal when
/// no rule number is left.
pub(super) fn next_rule_number(id: &str, highest: u32) -> Result<u32, Error> {
    highest.checked_add(1).ok_or_else(|| {
        refused(
            "rule_number_exhausted",
            format!("{id} has no rule number left: R{highest} is used or retired"),
        )
    })
}

/// The rule a change targets: for `add`, the number to take (the next free
/// one when none is given); otherwise a live rule of the standard.
fn target(
    change: &Change,
    op: Op,
    rules: &[standard::Rule],
    committed: &[standard::Rule],
    indexed_highest: u32,
) -> Result<u32, Error> {
    let all = rules.iter().chain(committed);
    let highest = all
        .clone()
        .map(|rule| rule.number)
        .max()
        .unwrap_or(0)
        .max(indexed_highest);
    let retired = |number: u32| {
        all.clone()
            .any(|rule| rule.number == number && rule.retired)
    };
    let wanted = change.rule.as_deref().and_then(rule::parse_rule_number);
    if op == Op::Add {
        let Some(number) = wanted else {
            return next_rule_number(change.standard.as_deref().unwrap_or_default(), highest);
        };
        // At the limit there is no next free number to name.
        let next = highest.checked_add(1);
        let next_free = next.map_or_else(String::new, |next| format!(" (next free: R{next})"));
        if retired(number) {
            return Err(refused(
                "rule_retired",
                format!("R{number} is a retired rule number; a number is never reused{next_free}"),
            ));
        }
        if all.clone().any(|rule| rule.number == number) {
            let omit = next.map_or_else(String::new, |next| {
                format!(", or omit rule to take the next free number (R{next})")
            });
            return Err(refused(
                "rule_exists",
                format!("R{number} already exists; use op change{omit}"),
            ));
        }
        if number <= highest {
            return Err(refused(
                "rule_number_used",
                format!(
                    "R{number} is at or below R{highest}, the highest number this standard has used; a number is never reused{next_free}"
                ),
            ));
        }
        return Ok(number);
    }
    let number = wanted.unwrap_or_default();
    if !rules.iter().any(|rule| rule.number == number) {
        return Err(Error::Refused {
            code: "unknown_rule",
            message: format!("R{number} is not defined in this standard's ## Rules section"),
        });
    }
    if retired(number) {
        return Err(refused(
            "rule_retired",
            format!(
                "R{number} is retired; a retired rule keeps its number and is not changed again"
            ),
        ));
    }
    Ok(number)
}

/// The cluster an added rule goes under: one of the `###` headings of its
/// part, or none when the part has no clusters. A subgroup's part, which
/// the tool creates empty, takes a cluster it does not have yet.
fn add_cluster(change: &Change, lines: &[String], subgroup: bool) -> Result<Option<String>, Error> {
    let headings = standard::headings(lines).ok_or_else(|| {
        refused(
            "canon_invalid",
            "the standard has no ## Rules section".to_owned(),
        )
    })?;
    let listed = headings.join("; ");
    match (&change.cluster, headings.is_empty()) {
        (None, true) => Ok(None),
        (Some(wanted), _) if subgroup => Ok(Some(wanted.clone())),
        (Some(_), true) => Err(Error::Refused {
            code: "unknown_cluster",
            message: "this standard's rules have no ### clusters; omit cluster".to_owned(),
        }),
        (None, false) => Err(refused(
            "cluster_required",
            format!("add needs cluster, one of the ### headings under ## Rules: {listed}"),
        )),
        (Some(wanted), false) if headings.contains(wanted) => Ok(Some(wanted.clone())),
        (Some(wanted), false) => Err(Error::Refused {
            code: "unknown_cluster",
            message: format!(
                "no ### {wanted} under ## Rules; one of: {listed} (a new cluster is an editorial edit by hand)"
            ),
        }),
    }
}

/// Write the rule, its reason, its gate and its example.
fn write_rule(
    files: &mut Files,
    read: &Standard,
    rules: &[standard::Rule],
    edit: &RuleEdit<'_>,
    change: &Change,
) -> Result<(), Error> {
    let main = files.entry(read.part.rules.clone()).or_default();
    let gave_way = change
        .to
        .as_deref()
        .filter(|_| edit.op == Op::Retire)
        .map(|principle| format!("Gave way to {principle}."));
    let words = change.text.as_deref().or(gave_way.as_deref());
    match (edit.op, words) {
        (Op::Add, Some(words)) => standard::add(main, rules, edit.number, words, edit.cluster)
            .map_err(|reason| invalid(&read.id, &reason))?,
        (Op::Retire, Some(words)) => {
            if let Some(rule) = rules.iter().find(|rule| rule.number == edit.number) {
                let body = format!("*Retired in v{}.* {words}", edit.to_version);
                standard::replace(main, rule, &body);
            }
        }
        (_, Some(words)) => {
            if let Some(rule) = rules.iter().find(|rule| rule.number == edit.number) {
                standard::replace(main, rule, words);
            }
        }
        (_, None) => {}
    }
    if let Some(reason) = &change.why {
        let kind = match edit.op {
            Op::Add => why::Edit::Add,
            Op::Editorial => why::Edit::Reword,
            Op::Change
            | Op::Merge
            | Op::Retire
            | Op::Create
            | Op::Convert
            | Op::Place
            | Op::Transfer
            | Op::Split
            | Op::Subgroup
            | Op::Status
            | Op::Principle
            | Op::Renumber
            | Op::RetireStandard => why::Edit::Append,
        };
        // A rewording replaces the rule's whole reason, so the reason also
        // cites the refs the rule keeps: the lint reads them from it.
        let kept: &[String] = if kind == why::Edit::Reword {
            edit.kept
        } else {
            &[]
        };
        why::write(
            files.entry(read.part.why.clone()).or_default(),
            kind,
            edit.number,
            &text::cite(reason, &reason_refs(kept, edit.cites)),
            edit.cluster,
            edit.clusters,
        );
    }
    // The lint reads a rule's refs from its why.md lead, so refs a change
    // records without a reason are cited in the entry already there.
    if edit.op != Op::Add && !edit.cites.is_empty() {
        why::cite_refs(
            files.entry(read.part.why.clone()).or_default(),
            edit.number,
            edit.cites,
        );
    }
    let gate = match (&change.check, edit.op, &change.to) {
        (Some(gate), _, _) => Some(check::cell(gate)),
        (None, Op::Retire, Some(principle)) => {
            Some(format!("gave way to {principle} in v{}", edit.to_version))
        }
        (None, Op::Retire, None) => Some(format!("retired in v{}", edit.to_version)),
        (None, _, _) => None,
    };
    if let Some(gate) = gate {
        check::write(
            files.entry(read.part.checks.clone()).or_default(),
            edit.op == Op::Add,
            edit.number,
            &gate,
            edit.cluster,
            edit.clusters,
        )
        .map_err(|reason| invalid(&read.id, &reason))?;
    }
    if let Some(pointer) = &change.exemplar {
        exemplar::write(
            files.entry(read.part.exemplars.clone()).or_default(),
            edit.number,
            pointer,
        );
    }
    Ok(())
}

/// The refs a reason cites: `kept` in order, then each of `new` it does not
/// already name.
fn reason_refs(kept: &[String], new: &[String]) -> Vec<String> {
    let mut refs = kept.to_vec();
    refs.extend(new.iter().filter(|id| !kept.contains(id)).cloned());
    refs
}

/// The rules a `merge` retires into its surviving `rule`, in the order
/// given. Every problem with the survivor or an absorbed rule is
/// `merge_invalid`: a merge names live rules of one standard, each once.
fn merged(change: &Change, id: &str, rules: &[standard::Rule]) -> Result<Vec<u32>, Error> {
    let live = |number: u32| {
        rules
            .iter()
            .any(|rule| rule.number == number && !rule.retired)
    };
    let known = |number: u32| rules.iter().any(|rule| rule.number == number);
    let survivor_name = change.rule.as_deref().unwrap_or_default();
    let survivor = rule::parse_rule_number(survivor_name).unwrap_or_default();
    if !live(survivor) {
        let state = if known(survivor) {
            "retired"
        } else {
            "not a rule of"
        };
        return Err(merge_invalid(format!(
            "{survivor_name} is {state} {id}; a merge keeps a live rule"
        )));
    }
    let named = change.absorbs.as_deref().unwrap_or_default();
    if named.is_empty() {
        return Err(merge_invalid(
            "absorbs names no rule; a merge retires at least one rule into another".to_owned(),
        ));
    }
    let mut absorbed = Vec::new();
    for name in named {
        let Some(number) = rule::parse_rule_number(name) else {
            return Err(merge_invalid(format!(
                "absorbs entry {name:?} is not a rule of {id} such as R12; a merge stays within one standard"
            )));
        };
        let problem = if number == survivor {
            Some("is the surviving rule")
        } else if absorbed.contains(&number) {
            Some("is named twice")
        } else if !known(number) {
            Some("is not a rule of this standard")
        } else if !live(number) {
            Some("is already retired")
        } else {
            None
        };
        if let Some(problem) = problem {
            return Err(merge_invalid(format!("{id}: absorbed {name} {problem}")));
        }
        absorbed.push(number);
    }
    Ok(absorbed)
}

/// Retire rule `absorbed` into `survivor` (the pair), in version `retired`:
/// its bullet, its `checks.md` row and its `rules.toml` entry. Its `why.md`
/// entry is kept.
fn absorb(
    files: &mut Files,
    index: &mut Index,
    read: &Standard,
    rules: &[standard::Rule],
    clusters: &Clusters,
    (absorbed, survivor): (u32, u32),
    retired: &Dated,
) -> Result<(), String> {
    let version = retired.version;
    // Positions are read again from the file as it stands: an earlier
    // replacement may have changed how many lines a bullet above spans.
    let main = files.entry(read.part.rules.clone()).or_default();
    let current = standard::rules(main);
    if let Some(rule) = current.iter().find(|rule| rule.number == absorbed) {
        let body = format!("*Retired in v{version}.* Merged into R{survivor}.");
        standard::replace(main, rule, &body);
    }
    let cluster = rules
        .iter()
        .find(|rule| rule.number == absorbed)
        .and_then(|rule| rule.cluster.as_deref());
    check::write(
        files.entry(read.part.checks.clone()).or_default(),
        false,
        absorbed,
        &format!("merged into R{survivor} in v{version}"),
        cluster,
        clusters,
    )?;
    let entry = index
        .get_mut(&absorbed)
        .ok_or_else(|| format!("rules.toml has no [R{absorbed}] to retire"))?;
    entry.state = State::Retired;
    entry.retired = Some(retired.clone());
    entry.merged_into = Some(format!("R{survivor}"));
    Ok(())
}

/// Remove live-only provenance when a rule leaves the live set.
pub(super) fn clear_retired_provenance(facts: &mut Facts, number: u32) {
    let retired = format!("R{number}");
    for (rule, reach) in &mut facts.reach {
        if *rule == number {
            reach.split_from.clear();
            reach.moved_from.clear();
        } else {
            reach.split_from.retain(|source| source != &retired);
        }
    }
}

/// The `merge_invalid` refusal.
fn merge_invalid(message: String) -> Error {
    refused("merge_invalid", message)
}

/// Record a change unless the entry was added in the same version.
pub(super) fn stamp_changed(added: &Stamp, changed: &mut Option<Dated>, stamp: Dated) {
    if added.version() != Some(stamp.version) {
        *changed = Some(stamp);
    }
}

/// Record the change in rule `number`'s `rules.toml` entry.
fn record(
    index: &mut Index,
    op: Op,
    number: u32,
    cluster: Option<String>,
    to_version: u32,
    today: &str,
    change: &Change,
) -> Result<(), String> {
    let stamp = Dated {
        version: to_version,
        date: today.to_owned(),
    };
    if op == Op::Add {
        index.insert(
            number,
            Entry {
                state: State::Live,
                cluster,
                added: Stamp::Known(stamp),
                changed: None,
                retired: None,
                merged_into: None,
                origin: change.origin.ok_or("add needs origin")?,
                refs: change.refs(),
                check: change.kind.ok_or("add needs kind")?,
                partial: change.partial.unwrap_or(false),
                script: change.script.clone(),
                kept: None,
            },
        );
        return Ok(());
    }
    let entry = index
        .get_mut(&number)
        .ok_or_else(|| format!("rules.toml has no [R{number}] to record the change in"))?;
    match op {
        Op::Change | Op::Merge => stamp_changed(&entry.added, &mut entry.changed, stamp),
        Op::Retire => {
            entry.state = State::Retired;
            entry.retired = Some(stamp);
        }
        Op::Add
        | Op::Editorial
        | Op::Create
        | Op::Convert
        | Op::Place
        | Op::Transfer
        | Op::Split
        | Op::Subgroup
        | Op::Status
        | Op::Principle
        | Op::Renumber
        | Op::RetireStandard => {}
    }
    if let Some(origin) = change.origin {
        entry.origin = origin;
    }
    for reference in change.refs() {
        if !entry.refs.contains(&reference) {
            entry.refs.push(reference);
        }
    }
    if let Some(kind) = change.kind {
        entry.check = kind;
        if kind != Check::Portable {
            entry.script = None;
        }
        if kind != Check::Local {
            entry.partial = false;
        }
    }
    if let Some(script) = &change.script {
        entry.script = Some(script.clone());
    }
    if let Some(partial) = change.partial {
        entry.partial = partial;
    }
    Ok(())
}

/// Lint the canon as the change leaves it and refuse when the standard
/// fails, or a rule at `HEAD` is gone or unretired, or the rule's words did
/// not land verbatim. Returns the standard's live rules.
fn check_lint(
    canon: &Canon,
    read: &Standard,
    after: &BTreeMap<String, String>,
    verbatim: Option<&str>,
) -> Result<usize, Error> {
    let mut tree: Tree = canon.tree.clone();
    for (name, content) in after {
        tree = tree.with(&format!("{}/{name}", read.directory), content.as_bytes());
    }
    let report = lint::canon(&canon.config, &tree);
    // In format 2 a change can break what another standard or the canon
    // itself says of this one, so an error the canon did not have counts.
    let held = if read.parts {
        lint::canon(&canon.config, &canon.tree).problems
    } else {
        Vec::new()
    };
    let mut problems: Vec<Problem> = report
        .problems
        .into_iter()
        .filter(|problem| problem.severity == Severity::Error)
        .filter(|problem| problem.standard == read.id || (read.parts && !held.contains(problem)))
        .collect();
    let main = after.get(&read.part.rules).map_or("", String::as_str);
    let defined: Vec<standard::Rule> = part_names(read)
        .iter()
        .filter_map(|part| after.get(&part.rules))
        .flat_map(|content| standard::rules(&text::lines(content)))
        .collect();
    let mut flag = |code: &'static str, message: String| {
        problems.push(Problem::new(
            read.id.clone(),
            code,
            Severity::Error,
            message,
        ));
    };
    for rule in &read.committed {
        match defined.iter().find(|now| now.number == rule.number) {
            None => flag(
                "rule_removed",
                format!(
                    "{}: R{} is defined at HEAD and missing from the result; a number is retired in place",
                    read.id, rule.number
                ),
            ),
            Some(now) if rule.retired && !now.retired => flag(
                "rule_unretired",
                format!(
                    "{}: R{} is retired at HEAD; a retired number is never reused",
                    read.id, rule.number
                ),
            ),
            Some(_) => {}
        }
    }
    if let Some(words) = verbatim
        && !main.contains(words.split('\n').next().unwrap_or_default())
    {
        flag(
            "text_not_verbatim",
            format!("{}: the rule text did not land verbatim", read.id),
        );
    }
    if let Some(first) = problems.first() {
        return Err(Error::Unclean {
            standard: read.id.clone(),
            first: first.message.clone(),
            problems,
        });
    }
    Ok(defined.iter().filter(|rule| !rule.retired).count())
}

/// The warning for a standard past its budget line.
pub(super) fn budget(canon: &Canon, id: &str, live: usize) -> Vec<Warning> {
    canon
        .declaration
        .budget
        .get(id)
        .filter(|line| live > usize::try_from(line.rules).unwrap_or(usize::MAX))
        .map(|line| Warning::OverBudget {
            live,
            line: line.rules,
        })
        .into_iter()
        .collect()
}

/// A refusal with `code`.
pub(super) fn refused(code: &'static str, message: String) -> Error {
    Error::Refused { code, message }
}

/// The `canon_invalid` refusal of a standard that cannot be read as the
/// format says.
pub(super) fn invalid(id: &str, reason: &str) -> Error {
    Error::Refused {
        code: "canon_invalid",
        message: format!("{id}: {reason}"),
    }
}
