//! `add`, `change`, `retire` and `editorial`: one change to one standard,
//! written across its prose and its `rules.toml`, linted before a byte is
//! written.
//!
//! Versioning (docs/design/canon/2_design.md §3.6): the committed version is
//! the one at `HEAD` (`0` for a standard not committed yet). A normative op
//! bumps it by one; while the working tree already holds that bump
//! uncommitted, a further normative op joins the pending version and its
//! changelog entry. `editorial` never bumps.

use super::canon::{self, Canon};
use super::change::{Change, Op};
use super::text::{self, Clusters, changelog, check, exemplar, standard, why};
use super::{Amended, Error, Warning};
use crate::composition::Ctx;
use crate::format::index::{self, Check, Dated, Entry, Index, Stamp, State};
use crate::format::lint::{self, Problem, Severity};
use crate::format::{Tree, frontmatter, rule};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The prose files of a standard, beside `STD-nn.md`.
const PROSE: [&str; 4] = ["why.md", "checks.md", "exemplars.md", "CHANGELOG.md"];

/// The facts index of a standard.
const INDEX: &str = "rules.toml";

/// A standard's files, by name, as lines.
type Files = BTreeMap<String, Vec<String>>;

#[cfg(test)]
type WriteProbe = std::cell::Cell<Option<Box<dyn FnOnce()>>>;

#[cfg(test)]
thread_local! {
    pub(super) static BEFORE_WRITE: WriteProbe = const { std::cell::Cell::new(None) };
}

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
    let read = standard(&canon, change.standard.as_deref().unwrap_or_default())?;
    let expect = change.expect_version.unwrap_or_default();
    if expect != read.head_version {
        return Err(refused(
            "version_conflict",
            format!(
                "{} is at version {} at HEAD, not {expect}; re-read the standard and retry with expect_version {}",
                read.id, read.head_version, read.head_version
            ),
        ));
    }
    let main_before = read.before.get(&read.main).map_or("", String::as_str);
    let tree_version = version(main_before);
    let pending = if tree_version == Some(read.head_version) {
        false
    } else if tree_version == Some(read.head_version + 1) {
        true
    } else {
        return Err(refused(
            "pending_version_invalid",
            format!(
                "{}'s working tree is at version {} over {} at HEAD; a working tree holds the committed version or one uncommitted bump",
                read.id,
                tree_version.map_or_else(|| "none".to_owned(), |found| found.to_string()),
                read.head_version
            ),
        ));
    };
    let bumped = op.normative() || pending;
    let to_version = if bumped {
        read.head_version + 1
    } else {
        read.head_version
    };
    let mut files: Files = read
        .before
        .iter()
        .map(|(name, content)| (name.clone(), text::lines(content)))
        .collect();
    let main_lines = files.get(&read.main).cloned().unwrap_or_default();
    let rules = standard::rules(&main_lines);
    let absorbed = if op == Op::Merge {
        merged(change, &read.id, &rules)?
    } else {
        Vec::new()
    };
    let number = match &change.rule {
        Some(_) => Some(target(change, op, &rules, &read.committed)?),
        None if op == Op::Add => Some(target(change, op, &rules, &read.committed)?),
        None => None,
    };
    let mut index = index::parse(read.before.get(INDEX).map_or("", String::as_str))
        .map_err(|reason| invalid(&read.id, &format!("rules.toml: {reason}")))?;
    let original = index.clone();
    let cites = change.refs();
    if let Some(number) = number {
        let mut clusters = standard::clusters(&rules);
        let cluster = if op == Op::Add {
            let cluster = add_cluster(change, &main_lines)?;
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
        facts(&mut index, op, number, cluster, to_version, &today, change)
            .map_err(|reason| invalid(&read.id, &reason))?;
        for absorbed in &absorbed {
            absorb(
                &mut files,
                &mut index,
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
    let main_after = after.get(&read.main).cloned().unwrap_or_default();
    let order: Vec<u32> = standard::rules(&text::lines(&main_after))
        .iter()
        .map(|rule| rule.number)
        .collect();
    if index != original {
        after.insert(INDEX.to_owned(), index::render(&index, &order));
    }
    let verbatim = change.text.as_deref().filter(|_| op != Op::Editorial);
    let live = check_lint(&canon, &read, &after, verbatim)?;
    #[cfg(test)]
    BEFORE_WRITE.with(|slot| {
        if let Some(probe) = slot.take() {
            probe();
        }
    });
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
    canon.check_answers()?;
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
    })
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
        .chain(PROSE)
        .chain(std::iter::once(INDEX))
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
    let (committed, head_version) = if in_head {
        let text = canon
            .head
            .text(&format!("{directory}/{main}"))
            .unwrap_or_default();
        let found = version(&text)
            .ok_or_else(|| invalid(id, &format!("{main} at HEAD has no valid version")))?;
        (standard::rules(&text::lines(&text)), found)
    } else {
        (Vec::new(), 0)
    };
    Ok(Standard {
        id: id.to_owned(),
        directory,
        main,
        before,
        committed,
        head_version,
    })
}

/// The frontmatter version of `STD-nn.md`, when it is a positive integer.
fn version(text: &str) -> Option<u32> {
    let raw = frontmatter::fields(text).get("version")?.clone();
    let valid =
        !raw.starts_with('0') && !raw.is_empty() && raw.bytes().all(|byte| byte.is_ascii_digit());
    valid.then(|| raw.parse().ok()).flatten()
}

/// The rule a change targets: for `add`, the number to take (the next free
/// one when none is given); otherwise a live rule of the standard.
fn target(
    change: &Change,
    op: Op,
    rules: &[standard::Rule],
    committed: &[standard::Rule],
) -> Result<u32, Error> {
    let all = rules.iter().chain(committed);
    let highest = all.clone().map(|rule| rule.number).max().unwrap_or(0);
    let retired = |number: u32| {
        all.clone()
            .any(|rule| rule.number == number && rule.retired)
    };
    let wanted = change.rule.as_deref().and_then(rule::parse_rule_number);
    if op == Op::Add {
        let Some(number) = wanted else {
            return Ok(highest + 1);
        };
        if retired(number) {
            return Err(refused(
                "rule_retired",
                format!(
                    "R{number} is a retired rule number; a number is never reused (next free: R{})",
                    highest + 1
                ),
            ));
        }
        if all.clone().any(|rule| rule.number == number) {
            return Err(refused(
                "rule_exists",
                format!(
                    "R{number} already exists; use op change, or omit rule to take the next free number (R{})",
                    highest + 1
                ),
            ));
        }
        if number <= highest {
            return Err(refused(
                "rule_number_used",
                format!(
                    "R{number} is at or below R{highest}, the highest number this standard has used; a number is never reused (next free: R{})",
                    highest + 1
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

/// The cluster an added rule goes under: one of the `###` headings, or
/// none when the standard has no clusters.
fn add_cluster(change: &Change, lines: &[String]) -> Result<Option<String>, Error> {
    let headings = standard::headings(lines).ok_or_else(|| {
        refused(
            "canon_invalid",
            "the standard has no ## Rules section".to_owned(),
        )
    })?;
    let listed = headings.join("; ");
    match (&change.cluster, headings.is_empty()) {
        (None, true) => Ok(None),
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
    let main = files.entry(read.main.clone()).or_default();
    match (edit.op, change.text.as_deref()) {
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
            Op::Change | Op::Merge | Op::Retire | Op::Create => why::Edit::Append,
        };
        // A rewording replaces the rule's whole reason, so the reason also
        // cites the refs the rule keeps: the lint reads them from it.
        let kept: &[String] = if kind == why::Edit::Reword {
            edit.kept
        } else {
            &[]
        };
        why::write(
            files.entry("why.md".to_owned()).or_default(),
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
            files.entry("why.md".to_owned()).or_default(),
            edit.number,
            edit.cites,
        );
    }
    let gate = match (&change.check, edit.op) {
        (Some(gate), _) => Some(check::cell(gate)),
        (None, Op::Retire) => Some(format!("retired in v{}", edit.to_version)),
        (None, Op::Add | Op::Change | Op::Merge | Op::Editorial | Op::Create) => None,
    };
    if let Some(gate) = gate {
        check::write(
            files.entry("checks.md".to_owned()).or_default(),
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
            files.entry("exemplars.md".to_owned()).or_default(),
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
    let main = files.entry(read.main.clone()).or_default();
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
        files.entry("checks.md".to_owned()).or_default(),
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

/// The `merge_invalid` refusal.
fn merge_invalid(message: String) -> Error {
    refused("merge_invalid", message)
}

/// Record the change in rule `number`'s `rules.toml` entry.
fn facts(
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
        Op::Change | Op::Merge => {
            let added_now =
                matches!(&entry.added, Stamp::Known(added) if added.version == to_version);
            if !added_now {
                entry.changed = Some(stamp);
            }
        }
        Op::Retire => {
            entry.state = State::Retired;
            entry.retired = Some(stamp);
        }
        Op::Add | Op::Editorial | Op::Create => {}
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
    let mut problems: Vec<Problem> = report
        .problems
        .into_iter()
        .filter(|problem| problem.standard == read.id && problem.severity == Severity::Error)
        .collect();
    // A live foresight answer that cites a rule this change retires or
    // merges away would leave the canon unlintable.
    problems.extend(canon.broken_answers(&tree, &read.id));
    let main = after.get(&read.main).map_or("", String::as_str);
    let defined = standard::rules(&text::lines(main));
    let mut flag = |code: &'static str, message: String| {
        problems.push(Problem {
            standard: read.id.clone(),
            code,
            severity: Severity::Error,
            message,
        });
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
fn refused(code: &'static str, message: String) -> Error {
    Error::Refused { code, message }
}

/// The `canon_invalid` refusal of a standard that cannot be read as the
/// format says.
fn invalid(id: &str, reason: &str) -> Error {
    Error::Refused {
        code: "canon_invalid",
        message: format!("{id}: {reason}"),
    }
}
