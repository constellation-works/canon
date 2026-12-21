//! `resolve`: read the declaration and each adopted standard's vendored
//! copy, then return the standards the change binds or the explicitly
//! selected standard, with each one's rule index.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use time::{Date, Month};

use super::rule::{self, INDEX_RULE_LIMIT, Selector};
use super::{
    Bound, Citation, Cluster, Error, GlobSource, Heading, Index, Line, Outcome, Problem, Reason,
    Refusal, Resolved, RuleSet, Size,
};
use crate::app::fetch::declared;
use crate::format::cite;
use crate::format::config::Adopt;
use crate::format::frontmatter::{self, Binds};
use crate::format::index::{self, Check, Index as Facts, State};
use crate::format::lint::adopter;
use crate::format::rule::{Bullet, bullets, parse_rule_number};
use crate::format::vendor::lock::{Lock, Unreadable};
use crate::format::vendor::{self, Refusal as VendorRefusal};
use crate::format::{Tree, part, vocabulary};
use crate::worktree::{Error as WorktreeError, Worktree};

/// One adopted standard as vendored.
#[derive(Clone)]
struct Vendored {
    /// The version its frontmatter gives.
    version: u32,
    /// Its rule bullets, retired ones included.
    bullets: Vec<Bullet>,
    /// Its `rules.toml`, when it has one that parses.
    facts: Option<Facts>,
    /// Its `binds`.
    binds: Binds,
    parts: Vec<part::Part>,
    bound_parts: Vec<String>,
    rule_parts: BTreeMap<u32, String>,
    topics: Vec<String>,
}

impl Vendored {
    /// Whether `bullet` is retired: as `rules.toml` says when it has the
    /// rule, else as the bullet reads.
    fn retired(&self, bullet: &Bullet) -> bool {
        self.facts
            .as_ref()
            .and_then(|facts| facts.get(&bullet.number))
            .map_or(bullet.retired, |entry| entry.state == State::Retired)
    }
}

/// The change's words and the date they are read at.
pub(super) struct Words<'words> {
    /// The words, read for citations.
    pub(super) text: &'words str,
    /// The date each citation is read as written on; `None` is today.
    pub(super) as_of: Option<&'words str>,
}

/// One question: the change's paths, tags and words, and what it narrows
/// the answer to.
pub(super) struct Ask<'ask> {
    /// The paths the change touches, as `--paths` gives them.
    pub(super) paths: &'ask [String],
    /// The change's tags.
    pub(super) tags: &'ask [String],
    /// The change's words and the date they are read at.
    pub(super) words: Words<'ask>,
    /// Only this standard, as given.
    pub(super) standard: Option<&'ask str>,
    /// Only parts tagged with this topic.
    pub(super) topic: Option<&'ask str>,
}

/// The declaration and the vendored copies, read once, so any number of
/// questions can be answered from one read.
pub(super) struct Loaded {
    /// The adopter's working tree.
    worktree: Worktree,
    /// Its `[adopt]`, with format 2's parts in canonical form.
    adopt: Adopt,
    /// The vendored directory.
    tree: Tree,
    /// The adopted ids, by number, once each.
    ids: Vec<String>,
    /// The vendored `canon.lock`, when it parses.
    lock: Option<Lock>,
    /// Whether the copy is format 2.
    second: bool,
    /// The profile keys in effect.
    profile: BTreeSet<String>,
    /// Each adopted standard the copy holds and the profile applies.
    vendored: BTreeMap<String, Vendored>,
    /// What the read met but could still answer past.
    problems: Vec<Problem>,
}

impl Loaded {
    /// The adopted ids, by number, once each.
    pub(super) fn ids(&self) -> &[String] {
        &self.ids
    }

    /// The declared vendored directory, relative to the root.
    pub(super) fn path(&self) -> &str {
        &self.adopt.path
    }

    /// The vendored version of the standard `id`, when it is read.
    pub(super) fn version(&self, id: &str) -> Option<u32> {
        self.vendored.get(id).map(|standard| standard.version)
    }

    /// The first problem the read met with the standard `id`, or, for a
    /// format 2 copy, the first applicable subgroup whose `binds` is
    /// malformed, as `canon resolve` reports it.
    pub(super) fn problem(&self, id: &str) -> Option<Problem> {
        if let Some(found) = self
            .problems
            .iter()
            .find(|problem| problem.standard.as_deref() == Some(id))
        {
            return Some(found.clone());
        }
        if !self.second {
            return None;
        }
        let standard = self.vendored.get(id)?;
        standard
            .parts
            .iter()
            .skip(1)
            .filter(|part| part::applies(part, id, &self.adopt, &self.profile))
            .find_map(|part| {
                frontmatter::binds(&part.text).err().map(|message| Problem {
                    code: "binds_invalid",
                    standard: Some(id.to_owned()),
                    rule: None,
                    pin: Some(standard.version),
                    message,
                })
            })
    }

    /// The live rules of the standard `id` that a portable script enforces
    /// here, by number: those `rules.toml` marks `check = "portable"` with a
    /// `script`, in the parts the profile in effect applies, as a sync
    /// selects the scripts `check.sh` runs.
    pub(super) fn scripted(&self, id: &str) -> Vec<u32> {
        let Some(standard) = self.vendored.get(id) else {
            return Vec::new();
        };
        let Some(facts) = &standard.facts else {
            return Vec::new();
        };
        let numbers: BTreeSet<u32> = if self.second {
            standard
                .parts
                .iter()
                .filter(|part| part::applies(part, id, &self.adopt, &self.profile))
                .flat_map(|part| part.rules.iter().map(|bullet| bullet.number))
                .collect()
        } else {
            facts.keys().copied().collect()
        };
        numbers
            .into_iter()
            .filter(|number| {
                facts.get(number).is_some_and(|entry| {
                    entry.state == State::Live
                        && entry.check == Check::Portable
                        && entry.script.is_some()
                })
            })
            .collect()
    }

    /// The live rules a reader checks in the file `path` for the standard
    /// `id`, with its vendored version: the rules marked `check = "review"`
    /// or `partial = true` in the index `canon resolve --paths <path>` gives
    /// it. `None` when that resolution does not bind `id`.
    pub(super) fn rule_set(&self, path: &str, id: &str) -> Option<RuleSet> {
        let vendored = self
            .vendored
            .get(id)
            .map(|standard| (id.to_owned(), standard.clone()))
            .into_iter()
            .collect();
        let paths = [format!("file:{path}")];
        let ask = Ask {
            paths: &paths,
            tags: &[],
            words: Words {
                text: "",
                as_of: None,
            },
            standard: None,
            topic: None,
        };
        let Outcome::Resolved(resolved) = answer(self, vendored, &ask, Reduce::Never);
        let bound = resolved
            .standards
            .into_iter()
            .find(|bound| bound.id == id)?;
        let lines: Vec<Line> = match bound.index {
            Index::Full(clusters) => clusters
                .into_iter()
                .flat_map(|cluster| cluster.rules)
                .filter(|line| line.check == Some(Check::Review) || line.partial)
                .collect(),
            // `Reduce::Never` lists every index whole.
            Index::Headings(_) => Vec::new(),
        };
        let facts = self
            .vendored
            .get(id)
            .and_then(|standard| standard.facts.as_ref());
        let touched = lines
            .iter()
            .map(|line| {
                let entry = facts.and_then(|facts| facts.get(&line.number));
                let added = entry.and_then(|entry| entry.added.version()).unwrap_or(0);
                let changed = entry
                    .and_then(|entry| entry.changed.as_ref())
                    .map_or(0, |dated| dated.version);
                (line.number, added.max(changed))
            })
            .collect();
        Some(RuleSet {
            version: bound.version,
            rules: lines.iter().map(|line| line.number).collect(),
            lines,
            touched,
        })
    }
}

/// Whether an index past the limit is reduced to its headings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reduce {
    /// Over [`INDEX_RULE_LIMIT`] rules, unless one standard is asked for.
    OverLimit,
    /// Never: every index whole.
    Never,
}

/// Resolve the change against the adopter at `root`.
pub(super) fn resolve(root: &Path, ask: &Ask<'_>) -> Result<Outcome, Error> {
    if let Some(given) = ask.words.as_of.filter(|given| !is_calendar_date(given)) {
        return Err(Error::Refused {
            root: root.to_path_buf(),
            refusal: Refusal::AsOf(given.to_owned()),
        });
    }
    let mut loaded = load(root)?;
    let vendored = std::mem::take(&mut loaded.vendored);
    Ok(answer(&loaded, vendored, ask, Reduce::OverLimit))
}

/// Whether `text` is a real calendar date in the format's `YYYY-MM-DD` form.
fn is_calendar_date(text: &str) -> bool {
    if !crate::format::date::is_date(text) {
        return false;
    }
    let (Some(year), Some(month), Some(day)) = (
        text.get(..4).and_then(|part| part.parse::<i32>().ok()),
        text.get(5..7)
            .and_then(|part| part.parse::<u8>().ok())
            .and_then(|month| Month::try_from(month).ok()),
        text.get(8..).and_then(|part| part.parse::<u8>().ok()),
    ) else {
        return false;
    };
    Date::from_calendar_date(year, month, day).is_ok()
}

/// Read the declaration at `root` and each adopted standard's vendored
/// copy, with the problems that leave the rest still answerable.
pub(super) fn load(root: &Path) -> Result<Loaded, Error> {
    let refused = |refusal| Error::Refused {
        root: root.to_path_buf(),
        refusal,
    };
    let worktree = Worktree::new(root.to_path_buf());
    let adopt = declared(&worktree)?
        .map_err(|refusal| refused(Refusal::Declaration(refusal)))?
        .adopt;
    let tree = match worktree.tree(&adopt.path) {
        Ok(tree) => tree,
        Err(WorktreeError::NotFound { .. } | WorktreeError::NotDirectory { .. }) => {
            return Err(refused(Refusal::NotSynced { path: adopt.path }));
        }
        Err(err) => return Err(err.into()),
    };
    let mut ids = adopt.standards.clone();
    ids.sort_by_key(|id| number(id));
    ids.dedup();
    let mut problems = Vec::new();
    let lock = match tree.text(vendor::LOCK).map(|text| Lock::parse(&text)) {
        Some(Ok(lock)) => Some(lock),
        Some(Err(Unreadable::FormatUnsupported(found))) => {
            return Err(refused(Refusal::LockFormat(found)));
        }
        Some(Err(Unreadable::Invalid(_))) | None => None,
    };
    let second = lock.as_ref().is_some_and(|lock| lock.format == 2);
    let vocabulary = tree
        .text(vocabulary::FILE)
        .map(|text| vocabulary::parse(&text).0)
        .unwrap_or_default();
    let adopt = if second {
        adopt.canonical_parts(&vocabulary)
    } else {
        adopt
    };
    let names = if second && adopt.profile.is_some() {
        worktree.file_names()?
    } else {
        Vec::new()
    };
    let profile = adopter::profile_in_effect(&adopt, &vocabulary, &names);
    problems.extend(
        adopter::undeclared(&adopt, &vocabulary, &names)
            .into_iter()
            .map(|finding| Problem {
                code: finding.code,
                standard: None,
                rule: None,
                pin: None,
                message: finding.message,
            }),
    );
    let mut vendored: BTreeMap<String, Vendored> = BTreeMap::new();
    for id in &ids {
        match read(&tree, id, second) {
            Ok((standard, found)) => {
                if !second
                    || standard
                        .parts
                        .first()
                        .is_some_and(|part| part::applies(part, id, &adopt, &profile))
                {
                    vendored.insert(id.clone(), standard);
                }
                problems.extend(found);
            }
            Err(problem) => problems.push(problem),
        }
    }
    Ok(Loaded {
        worktree,
        adopt,
        tree,
        ids,
        lock,
        second,
        profile,
        vendored,
        problems,
    })
}

/// Answer `ask` from what [`load`] read, with `vendored` the copies a
/// question may bind, which it changes as it binds their parts.
fn answer(
    loaded: &Loaded,
    mut vendored: BTreeMap<String, Vendored>,
    ask: &Ask<'_>,
    reduce: Reduce,
) -> Outcome {
    let Loaded {
        worktree,
        adopt,
        tree,
        ids,
        lock,
        second,
        profile,
        vendored: _,
        problems: loaded_problems,
    } = loaded;
    let second = *second;
    let Ask {
        paths,
        tags,
        words,
        standard: wanted,
        topic,
    } = ask;
    let (wanted, topic) = (*wanted, *topic);
    let mut problems = loaded_problems.clone();
    let tags: BTreeMap<String, &String> =
        tags.iter().map(|tag| (tag.to_lowercase(), tag)).collect();
    let mut selectors: Vec<Selector> = Vec::with_capacity(paths.len());
    for path in *paths {
        match rule::selector(path, |absolute| worktree.relative(Path::new(absolute))) {
            Ok(selector) => selectors.push(selector),
            Err(message) => problems.push(Problem {
                code: "path_invalid",
                standard: None,
                rule: None,
                pin: None,
                message,
            }),
        }
    }
    let wanted = match wanted {
        None => None,
        Some(given) => match cite::standard_id(given) {
            Some(id) if ids.contains(&id) => Some(id),
            Some(id) => {
                problems.push(Problem {
                    code: "standard_not_adopted",
                    standard: Some(id.clone()),
                    rule: None,
                    pin: None,
                    message: format!("--standard {id}: this repository does not adopt {id}"),
                });
                Some(id)
            }
            None => {
                problems.push(Problem {
                    code: "standard_id_invalid",
                    standard: None,
                    rule: None,
                    pin: None,
                    message: format!("--standard {given:?} is not a standard id STD-nn"),
                });
                Some(String::new())
            }
        },
    };
    let wanted = wanted.as_deref();
    let mut reasons: BTreeMap<String, Vec<Reason>> = BTreeMap::new();
    let mut reading = cite::read(words.text);
    if let Some(renumbering) = lock.as_ref().and_then(|lock| lock.renumbering.as_ref()) {
        problems.extend(rule::as_written(&mut reading, renumbering, words.as_of));
    }
    let principles = if second && !reading.principles.is_empty() {
        tree.text(crate::format::principle::FILE)
            .map(|text| crate::format::principle::parse(&text).0)
    } else {
        None
    };
    let mut cited_principles: Vec<crate::format::principle::Principle> = reading
        .principles
        .iter()
        .filter_map(|cited| {
            let resolved = principles
                .as_ref()?
                .resolve(&cited.number, cited.version.as_deref());
            if let crate::format::principle::Resolved::Live { number, title } = resolved {
                Some(crate::format::principle::Principle { number, title })
            } else {
                None
            }
        })
        .collect();
    let mut cited = cite::rules(&reading);
    let mut forwarded = forwarding(&reading, lock.as_ref(), &vendored, &mut cited);
    for (id, standard) in &mut vendored {
        let extra = adopt.binds.get(id).map_or(&[][..], Vec::as_slice);
        let mut found = bind_reasons(&standard.binds, extra, &tags, &selectors);
        if second {
            if topic.is_none_or(|key| standard.topics.iter().any(|tag| tag == key)) {
                standard.bound_parts.push("common".into());
            } else {
                standard.bullets.clear();
            }
            for part in standard
                .parts
                .iter()
                .skip(1)
                .filter(|part| part::applies(part, id, adopt, profile))
            {
                if topic.is_some_and(|key| {
                    !frontmatter::items(&part.text, "tags")
                        .unwrap_or_default()
                        .iter()
                        .any(|tag| tag == key)
                }) {
                    continue;
                }
                let binds = match frontmatter::binds(&part.text) {
                    Ok(binds) => binds,
                    Err(message) => {
                        problems.push(Problem {
                            code: "binds_invalid",
                            standard: Some(id.clone()),
                            rule: None,
                            pin: Some(standard.version),
                            message,
                        });
                        continue;
                    }
                };
                let extra = adopt
                    .binds
                    .get(&format!("{id}/{}", part.name()))
                    .map_or(&[][..], Vec::as_slice);
                let subgroup = bind_reasons(&binds, extra, &tags, &selectors);
                let explicitly_cited = part
                    .rules
                    .iter()
                    .any(|bullet| cited.contains(&(id.clone(), bullet.number.to_string())));
                if !subgroup.is_empty()
                    || explicitly_cited
                    || (binds.tags.is_empty() && binds.globs.is_empty() && extra.is_empty())
                    || wanted == Some(id)
                    || topic.is_some()
                {
                    standard.bound_parts.push(part.name().to_owned());
                    for bullet in &part.rules {
                        standard
                            .rule_parts
                            .insert(bullet.number, part.name().to_owned());
                        standard.bullets.push(bullet.clone());
                    }
                }
                found.extend(subgroup);
            }
        }
        if topic.is_some() && !standard.bound_parts.is_empty() {
            reasons.entry(id.clone()).or_default();
        }
        if !found.is_empty() {
            reasons.insert(id.clone(), found);
        }
    }
    if let Some(wanted) = wanted
        && vendored.contains_key(wanted)
    {
        reasons.entry(wanted.to_owned()).or_default();
    }
    let mut citations = Vec::new();
    problems.extend(reading.malformed.iter().map(malformed_range));
    for (id, digits) in cited {
        match cite(&vendored, ids, &id, &digits) {
            Ok(citation) => citations.push(citation),
            Err(Some(mut problem)) => {
                if second && problem.code == "standard_not_adopted" {
                    problem.message = format!(
                        "{id} §R{digits} is unknown at this pin; run canon sync for newer forwarding"
                    );
                }
                problems.push(problem);
            }
            Err(None) => {}
        }
    }
    for citation in &citations {
        let entry = reasons.entry(citation.standard.clone()).or_default();
        match entry.last_mut() {
            Some(Reason::Citation { rules }) => rules.push(citation.rule),
            _ => entry.push(Reason::Citation {
                rules: vec![citation.rule],
            }),
        }
    }
    if let Some(wanted) = wanted {
        reasons.retain(|id, _| id == wanted);
        citations.retain(|citation| citation.standard == wanted);
        cited_principles.clear();
        if vendored.contains_key(wanted) {
            forwarded.retain(|entry| forwarded_for(entry, wanted));
        } else {
            forwarded.clear();
        }
        problems.retain(|problem| {
            problem
                .standard
                .as_deref()
                .is_none_or(|standard| standard == wanted)
        });
    }
    if topic.is_some() {
        reasons.retain(|id, _| {
            vendored
                .get(id)
                .is_some_and(|entry| !entry.bound_parts.is_empty())
        });
    }
    let mut order: Vec<String> = reasons.keys().cloned().collect();
    order.sort_by_key(|id| number(id));
    let deviations = deviations(adopt, lock.as_ref());
    let clusters: BTreeMap<&String, Vec<Cluster>> = order
        .iter()
        .filter_map(|id| Some((id, clusters(id, vendored.get(id)?, &deviations))))
        .collect();
    let total = clusters
        .values()
        .flatten()
        .map(|cluster| cluster.rules.len())
        .sum();
    let reduced =
        matches!(reduce, Reduce::OverLimit) && wanted.is_none() && total > INDEX_RULE_LIMIT;
    let standards = order
        .iter()
        .filter_map(|id| {
            let standard = vendored.get(id)?;
            let found = clusters.get(id)?.clone();
            Some(Bound {
                id: id.clone(),
                version: standard.version,
                reasons: reasons.remove(id).unwrap_or_default(),
                parts: standard.bound_parts.clone(),
                index: if reduced {
                    Index::Headings(headings(&found))
                } else {
                    Index::Full(found)
                },
            })
        })
        .collect();
    Outcome::Resolved(Resolved {
        standards,
        citations,
        forwarded,
        principles: cited_principles,
        problems,
        size: Size {
            limit: INDEX_RULE_LIMIT,
            rules: total,
            reduced,
        },
    })
}

/// Index deviations by the live id they excuse at this pin.
fn deviations(
    adopt: &crate::format::config::Adopt,
    lock: Option<&Lock>,
) -> BTreeMap<String, super::Deviation> {
    let mut deviations = BTreeMap::new();
    if let Some(lock) = lock.filter(|lock| lock.format == 2) {
        for record in &adopt.deviation {
            if let Some(citation) = crate::format::adopt::parse_citation(&record.rule) {
                let id = format!("{} §R{}", citation.id, citation.rule);
                let target = match lock.forward.get(&id) {
                    None => id,
                    Some(forward) => {
                        let rules: Vec<_> = forward
                            .successors
                            .iter()
                            .filter(|target| !cite::citations(target).is_empty())
                            .collect();
                        let [rule] = rules.as_slice() else {
                            continue;
                        };
                        (*rule).clone()
                    }
                };
                deviations.insert(
                    target,
                    super::Deviation {
                        kind: record.kind.clone().unwrap_or_else(|| "waiver".into()),
                        scope: record.scope.clone(),
                        decision: record.decision.clone(),
                    },
                );
            }
        }
    }
    deviations
}

/// Resolve cited retired ids from the lock, binding any adopted successor rules.
fn forwarding(
    reading: &cite::Reading,
    lock: Option<&Lock>,
    vendored: &BTreeMap<String, Vendored>,
    cited: &mut Vec<(String, String)>,
) -> Vec<super::Forwarded> {
    let mut forwarded = Vec::new();
    if let Some(lock) = lock {
        let ids = reading
            .cited
            .iter()
            .map(|item| {
                let letter = match item.kind {
                    cite::Kind::Rule => 'R',
                    cite::Kind::Principle => 'P',
                };
                (
                    format!("{} §{letter}{}", item.standard, item.number),
                    &item.version,
                )
            })
            .chain(
                reading
                    .principles
                    .iter()
                    .map(|item| (format!("CP-{}", item.number), &item.version)),
            );
        for (id, version) in ids {
            if let Some(destination) = lock.forward.get(&id) {
                cited.retain(|(standard, digits)| format!("{standard} §R{digits}") != id);
                for target in &destination.successors {
                    for pair in cite::citations(target) {
                        if vendored.contains_key(&pair.0) && !cited.contains(&pair) {
                            cited.push(pair);
                        }
                    }
                }
                forwarded.push(super::Forwarded {
                    id,
                    version: version.clone(),
                    destination: destination.clone(),
                });
            }
        }
    }
    forwarded
}

/// Whether `entry` originates in `wanted` or forwards to one of its rules.
fn forwarded_for(entry: &super::Forwarded, wanted: &str) -> bool {
    cite::read(&entry.id)
        .cited
        .iter()
        .any(|cited| cited.standard == wanted && cited.version.is_none())
        || entry.destination.successors.iter().any(|target| {
            cite::citations(target)
                .iter()
                .any(|(standard, _)| standard == wanted)
        })
}

/// The vendored copy of `id` in `tree`, with what is wrong with it but
/// still lets it answer (a `rules.toml` that does not parse), or the
/// problem that keeps it out.
fn read(tree: &Tree, id: &str, second: bool) -> Result<(Vendored, Vec<Problem>), Problem> {
    let problem = |code, message| Problem {
        code,
        standard: Some(id.to_owned()),
        rule: None,
        pin: None,
        message,
    };
    let not_vendored = || {
        problem(
            "standard_not_vendored",
            format!("{id} is declared but not vendored; run canon sync"),
        )
    };
    let selected = vendor::select(tree, &[id.to_owned()]).map_err(|refusal| match refusal {
        VendorRefusal::Ambiguous { directories, .. } => problem(
            "standard_ambiguous",
            format!(
                "{id} names several vendored directories: {}; remove all but one, then run \
                 canon sync",
                directories.join(", ")
            ),
        ),
        VendorRefusal::Unknown { .. }
        | VendorRefusal::Retired { .. }
        | VendorRefusal::Invalid(_) => not_vendored(),
    })?;
    let directory = &selected.first().ok_or_else(not_vendored)?.directory;
    let text = tree
        .text(&format!("{directory}/{id}.md"))
        .ok_or_else(not_vendored)?;
    let version = frontmatter::version(&frontmatter::fields(&text)).ok_or_else(|| {
        problem(
            "standard_invalid",
            format!("the vendored {id}.md has no positive integer version"),
        )
    })?;
    let binds = frontmatter::binds(&text).map_err(|reason| Problem {
        pin: Some(version),
        ..problem("binds_invalid", format!("the vendored {id}.md: {reason}"))
    })?;
    let mut found = Vec::new();
    let facts = match tree.text(&format!("{directory}/rules.toml")) {
        None => None,
        Some(facts) => match if second {
            index::parse_facts(&facts).map(|all| all.rules)
        } else {
            index::parse(&facts)
        } {
            Ok(facts) => Some(facts),
            Err(reason) => {
                found.push(Problem {
                    pin: Some(version),
                    ..problem(
                        "rules_invalid",
                        format!(
                            "the vendored {id} rules.toml: {reason}; its rules have no check \
                             kind"
                        ),
                    )
                });
                None
            }
        },
    };
    let standard = Vendored {
        version,
        bullets: bullets(&text),
        facts,
        binds,
        parts: if second {
            part::parts(tree, directory, &format!("{id}.md"))
        } else {
            Vec::new()
        },
        bound_parts: Vec::new(),
        rule_parts: BTreeMap::new(),
        topics: frontmatter::items(&text, "tags").unwrap_or_default(),
    };
    Ok((standard, found))
}

/// Why a standard with `binds` and the adopter's `extra` globs binds the
/// change: one reason per tag the change has, matched ignoring case, and
/// per glob matching one of its paths, the first it matches.
fn bind_reasons(
    binds: &Binds,
    extra: &[String],
    tags: &BTreeMap<String, &String>,
    selectors: &[Selector],
) -> Vec<Reason> {
    let mut found = Vec::new();
    for tag in &binds.tags {
        if let Some(spelled) = tags.get(&tag.to_lowercase()) {
            found.push(Reason::Tag {
                tag: (*spelled).clone(),
            });
        }
    }
    let globs = binds
        .globs
        .iter()
        .map(|glob| (glob, GlobSource::Canon))
        .chain(extra.iter().map(|glob| (glob, GlobSource::Adopter)));
    for (glob, source) in globs {
        if let Some(selector) = selectors
            .iter()
            .find(|selector| rule::glob_matches(glob, selector))
        {
            found.push(Reason::Glob {
                glob: glob.clone(),
                path: selector.path.clone(),
                source,
            });
        }
    }
    found
}

/// The citation of `id` §R`digits`, or the problem it raises: `None` when
/// the standard is declared but not vendored, which is already reported.
fn cite(
    vendored: &BTreeMap<String, Vendored>,
    declared: &[String],
    id: &str,
    digits: &str,
) -> Result<Citation, Option<Problem>> {
    let Some(standard) = vendored.get(id) else {
        if declared.iter().any(|known| known == id) {
            return Err(None);
        }
        return Err(Some(Problem {
            code: "standard_not_adopted",
            standard: Some(id.to_owned()),
            rule: Some(digits.to_owned()),
            pin: None,
            message: format!("{id} §R{digits} is cited, but this repository does not adopt {id}"),
        }));
    };
    let found = digits.parse::<u32>().ok().and_then(|number| {
        standard
            .bullets
            .iter()
            .chain(
                standard
                    .parts
                    .iter()
                    .filter(|part| !part.is_draft())
                    .flat_map(|part| &part.rules),
            )
            .find(|bullet| bullet.number == number)
    });
    let Some(bullet) = found else {
        let version = standard.version;
        return Err(Some(Problem {
            code: "rule_not_defined",
            standard: Some(id.to_owned()),
            rule: Some(digits.to_owned()),
            pin: Some(version),
            message: format!(
                "{id} §R{digits} is cited, but the vendored {id}@{version} does not define it"
            ),
        }));
    };
    let number = bullet.number;
    let entry = standard.facts.as_ref().and_then(|facts| facts.get(&number));
    let retired = standard.retired(bullet);
    Ok(Citation {
        standard: id.to_owned(),
        rule: number,
        version: standard.version,
        retired,
        retired_in: entry
            .and_then(|entry| entry.retired.as_ref())
            .map(|dated| dated.version),
        merged_into: if retired {
            standard
                .facts
                .as_ref()
                .and_then(|facts| merged_into(facts, number))
        } else {
            None
        },
    })
}

/// The problem a malformed range raises: it names no rule, says why and
/// how to fix it.
fn malformed_range(malformed: &cite::Malformed) -> Problem {
    let version = malformed
        .version
        .as_ref()
        .map_or_else(String::new, |given| format!("@{given}"));
    Problem {
        code: "citation_range_invalid",
        standard: Some(malformed.standard.clone()),
        rule: None,
        pin: None,
        message: format!(
            "{standard}{version} {range} names no rule: its end is below its start, it spans \
             more than {max} rules, or a number is too large to count; fix the range or cite \
             each rule",
            standard = malformed.standard,
            range = malformed.text,
            max = cite::MAX_RANGE,
        ),
    }
}

/// The live rule a retired rule `number` ended in, following `merged_into`
/// through retired rules; `None` when it was not merged or the chain does
/// not end at a live rule.
fn merged_into(facts: &Facts, number: u32) -> Option<u32> {
    let mut seen = BTreeSet::from([number]);
    let mut current = number;
    loop {
        let entry = facts.get(&current)?;
        if entry.state == State::Live {
            return (current != number).then_some(current);
        }
        current = parse_rule_number(entry.merged_into.as_deref()?)?;
        if !seen.insert(current) {
            return None;
        }
    }
}

/// A standard's live rules by cluster, in file order; a rule under no
/// `###` heading sits in `Rules`.
fn clusters(
    id: &str,
    standard: &Vendored,
    deviations: &BTreeMap<String, super::Deviation>,
) -> Vec<Cluster> {
    let mut found: Vec<Cluster> = Vec::new();
    for bullet in standard
        .bullets
        .iter()
        .filter(|bullet| !standard.retired(bullet))
    {
        let name = bullet.cluster.as_deref().unwrap_or("Rules");
        let line = Line {
            deviation: deviations
                .get(&format!("{id} §R{}", bullet.number))
                .cloned(),
            number: bullet.number,
            summary: rule::summary(&bullet.text),
            check: standard
                .facts
                .as_ref()
                .and_then(|facts| facts.get(&bullet.number))
                .map(|entry| entry.check),
            partial: standard
                .facts
                .as_ref()
                .and_then(|facts| facts.get(&bullet.number))
                .is_some_and(|entry| entry.partial),
        };
        let subgroup = standard.rule_parts.get(&bullet.number).cloned();
        match found.last_mut() {
            Some(cluster) if cluster.name == name && cluster.subgroup == subgroup => {
                cluster.rules.push(line)
            }
            _ => found.push(Cluster {
                subgroup,
                name: name.to_owned(),
                rules: vec![line],
            }),
        }
    }
    found
}

/// Each cluster's count and ranges.
fn headings(clusters: &[Cluster]) -> Vec<Heading> {
    clusters
        .iter()
        .map(|cluster| {
            let numbers: Vec<u32> = cluster.rules.iter().map(|line| line.number).collect();
            Heading {
                subgroup: cluster.subgroup.clone(),
                name: cluster.name.clone(),
                count: numbers.len(),
                ranges: rule::ranges(&numbers),
            }
        })
        .collect()
}

/// The number of `STD-nn`, for ordering.
fn number(id: &str) -> u32 {
    id.strip_prefix("STD-")
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(u32::MAX)
}
