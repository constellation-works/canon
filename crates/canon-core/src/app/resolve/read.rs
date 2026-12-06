//! `resolve`: read the declaration and each adopted standard's vendored
//! copy, then return the standards the change binds or the explicitly
//! selected standard, with each one's rule index.

use super::rule::{self, INDEX_RULE_LIMIT, Selector};
use super::{
    Bound, Citation, Cluster, Error, GlobSource, Heading, Index, Line, Outcome, Problem, Reason,
    Refusal, Resolved, Size,
};
use crate::app::fetch::declared;
use crate::format::Tree;
use crate::format::cite;
use crate::format::frontmatter::{self, Binds};
use crate::format::index::{self, Index as Facts, State};
use crate::format::rule::{Bullet, bullets, parse_rule_number};
use crate::format::vendor::{self, Refusal as VendorRefusal};
use crate::worktree::{Error as WorktreeError, Worktree};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// One adopted standard as vendored.
struct Vendored {
    /// The version its frontmatter gives.
    version: u32,
    /// Its rule bullets, retired ones included.
    bullets: Vec<Bullet>,
    /// Its `rules.toml`, when it has one that parses.
    facts: Option<Facts>,
    /// Its `binds`.
    binds: Binds,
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

/// Resolve the change against the adopter at `root`.
pub(super) fn resolve(
    root: &Path,
    paths: &[String],
    tags: &[String],
    text: &str,
    wanted: Option<&str>,
) -> Result<Outcome, Error> {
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
    let mut vendored: BTreeMap<String, Vendored> = BTreeMap::new();
    for id in &ids {
        match read(&tree, id) {
            Ok((standard, found)) => {
                vendored.insert(id.clone(), standard);
                problems.extend(found);
            }
            Err(problem) => problems.push(problem),
        }
    }
    let tags: BTreeMap<String, &String> =
        tags.iter().map(|tag| (tag.to_lowercase(), tag)).collect();
    let mut selectors: Vec<Selector> = Vec::with_capacity(paths.len());
    for path in paths {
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
    for (id, standard) in &vendored {
        let extra = adopt.binds.get(id).map_or(&[][..], Vec::as_slice);
        let found = bind_reasons(&standard.binds, extra, &tags, &selectors);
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
    let reading = cite::read(text);
    problems.extend(reading.malformed.iter().map(malformed_range));
    for (id, digits) in cite::rules(&reading) {
        match cite(&vendored, &ids, &id, &digits) {
            Ok(citation) => citations.push(citation),
            Err(Some(problem)) => problems.push(problem),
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
        problems.retain(|problem| {
            problem
                .standard
                .as_deref()
                .is_none_or(|standard| standard == wanted)
        });
    }
    let mut order: Vec<String> = reasons.keys().cloned().collect();
    order.sort_by_key(|id| number(id));
    let clusters: BTreeMap<&String, Vec<Cluster>> = order
        .iter()
        .filter_map(|id| Some((id, clusters(vendored.get(id)?))))
        .collect();
    let total = clusters
        .values()
        .flatten()
        .map(|cluster| cluster.rules.len())
        .sum();
    let reduced = wanted.is_none() && total > INDEX_RULE_LIMIT;
    let standards = order
        .iter()
        .filter_map(|id| {
            let standard = vendored.get(id)?;
            let found = clusters.get(id)?.clone();
            Some(Bound {
                id: id.clone(),
                version: standard.version,
                reasons: reasons.remove(id).unwrap_or_default(),
                index: if reduced {
                    Index::Headings(headings(&found))
                } else {
                    Index::Full(found)
                },
            })
        })
        .collect();
    Ok(Outcome::Resolved(Resolved {
        standards,
        citations,
        problems,
        size: Size {
            limit: INDEX_RULE_LIMIT,
            rules: total,
            reduced,
        },
    }))
}

/// The vendored copy of `id` in `tree`, with what is wrong with it but
/// still lets it answer (a `rules.toml` that does not parse), or the
/// problem that keeps it out.
fn read(tree: &Tree, id: &str) -> Result<(Vendored, Vec<Problem>), Problem> {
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
    let version = frontmatter::fields(&text)
        .get("version")
        .and_then(|version| frontmatter::positive(version))
        .ok_or_else(|| {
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
        Some(facts) => match index::parse(&facts) {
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
fn clusters(standard: &Vendored) -> Vec<Cluster> {
    let mut found: Vec<Cluster> = Vec::new();
    for bullet in standard
        .bullets
        .iter()
        .filter(|bullet| !standard.retired(bullet))
    {
        let name = bullet.cluster.as_deref().unwrap_or("Rules");
        let line = Line {
            number: bullet.number,
            summary: rule::summary(&bullet.text),
            check: standard
                .facts
                .as_ref()
                .and_then(|facts| facts.get(&bullet.number))
                .map(|entry| entry.check),
        };
        match found.last_mut() {
            Some(cluster) if cluster.name == name => cluster.rules.push(line),
            _ => found.push(Cluster {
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
