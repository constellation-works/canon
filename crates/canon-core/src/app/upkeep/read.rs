//! `upkeep`: read the canon at one commit from git objects, as `status`
//! does, so the pass and the count since the last one describe one commit;
//! read each adopter's clone at its ref and the canon's inbox items for
//! signals, then select each candidate kind whose sources are all present.
//! A kind with a source absent at run time, the adopters' clones, is not
//! computed, never reported empty. Nothing is written and nothing is run.

use super::rule::{self, Filed, Held, Item, Ruled, Signal, Via, Worded};
use super::{Candidate, CandidateKind, Error, Pass, RuleRef, Selection, Source, Unread};
use crate::app::inbox::{self, Filter};
use crate::app::status::read::{Located, declaration, lint_at, locate, upkeep};
use crate::composition::Ctx;
use crate::format::Tree;
use crate::format::cite;
use crate::format::config::{self, Adopt};
use crate::format::index::{self, State};
use crate::format::rule::bullets;
use crate::format::standard_id;
use crate::git::{Error as GitError, Repository};
use canon_store::contract::{
    Item as Stored, Kind as StoredKind, RuleRef as StoredRule, State as StoredState,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The code of an adopter whose `[adopt] path` is no plain path beneath
/// its root, so its vendored copy cannot be told apart.
const ADOPT_PATH_INVALID: &str = "adopt_path_invalid";

/// The adopter's declaration file, whose history dates a deviation.
const CONFIG: &str = "canon.toml";

/// One live rule of the canon, with its index facts.
struct Live {
    /// The rule as the kinds read it.
    ruled: Ruled,
    /// Its bullet's text.
    text: String,
}

/// What the adopters' clones give a pass.
#[derive(Default)]
struct Evidence {
    /// Every signal.
    signals: Vec<Signal>,
    /// The rules each commit message cites, one entry per message.
    messages: Vec<Vec<(String, u32)>>,
    /// Each rule's deviating adopters.
    deviations: BTreeMap<(String, u32), BTreeSet<String>>,
    /// Each adopter not read, and why.
    unread: Vec<(String, Unread)>,
}

/// The pass over the canon at `rev` (default `HEAD`) in the repository at
/// `dir`, with the adopters' clones in `clones`.
pub(super) fn pass(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    rev: Option<&str>,
    clones: Option<&Path>,
) -> Result<Pass, Error> {
    let search_path = ctx.state().search_path().cloned();
    let repository = Repository::new(dir.clone(), search_path.clone());
    let commit = repository.commit(rev.unwrap_or("HEAD"))?;
    let Some((text, canon)) = declaration(&repository, &commit)? else {
        return Err(Error::NoCanon { dir, commit });
    };
    let report = lint_at(&repository, &commit, &text, &canon.path)?;
    let count = upkeep(&repository, &commit, &canon, &report)?;
    let since = match &count.since {
        Some(pass) => Some(repository.commit_time(pass)?),
        None => None,
    };
    let tree = match repository.tree(&commit, &canon.path) {
        Ok(tree) => tree,
        Err(GitError::NotFound { .. } | GitError::NotDirectory { .. }) => Tree::default(),
        Err(other) => return Err(other.into()),
    };
    let live = live(&tree);
    let evidence = match clones {
        Some(clones) => adopters(&canon.adopter, clones, &search_path),
        None => Evidence::default(),
    };
    let filter = Filter {
        canon: Some(canon.name.clone()),
        dir: dir.clone(),
        kind: None,
        state: None,
        all: true,
    };
    let listed = inbox::list(ctx, &filter)?;
    let items: Vec<Item> = listed.items.iter().filter_map(item).collect();
    let absent: &[Source] = if clones.is_none() {
        &[Source::Adopters]
    } else {
        &[]
    };
    let kinds = CandidateKind::ALL
        .into_iter()
        .map(|kind| select(kind, &live, &evidence, &items, since, absent))
        .collect();
    Ok(Pass {
        dir,
        commit,
        since: count.since,
        changes: count.changes,
        unread: evidence.unread,
        inbox_bad: listed.bad.len(),
        kinds,
    })
}

/// The sources `kind` reads (design §8.2).
fn sources(kind: CandidateKind) -> &'static [Source] {
    match kind {
        CandidateKind::Unused | CandidateKind::Unproven | CandidateKind::Contested => {
            &[Source::Inbox, Source::Adopters]
        }
        CandidateKind::Missed => &[Source::Inbox],
        CandidateKind::Overlapping => &[],
    }
}

/// The candidates of `kind` among `live`, from the adopters' `evidence`
/// and the inbox's `items`, signals counted since the last pass at
/// `since`, with the sources in `absent` missing. A kind that needs an
/// absent source is not computed. Overlapping reads the canon alone for
/// wording, and the adopters' messages for co-citation, which an absent
/// adopters source leaves out.
fn select(
    kind: CandidateKind,
    live: &[Live],
    evidence: &Evidence,
    items: &[Item],
    since: Option<i64>,
    absent: &[Source],
) -> Selection {
    let missing: Vec<Source> = sources(kind)
        .iter()
        .copied()
        .filter(|source| absent.contains(source))
        .collect();
    if !missing.is_empty() {
        return Selection {
            kind,
            computed: false,
            missing,
            candidates: Vec::new(),
        };
    }
    let ruled: Vec<Ruled> = live.iter().map(|rule| rule.ruled.clone()).collect();
    let mut signals = evidence.signals.clone();
    signals.extend(items.iter().map(|item| Signal {
        rule: item.rule.clone(),
        via: Via::Inbox,
        time: Some(item.time),
    }));
    let single = |found: Vec<RuleRef>| found.into_iter().map(Candidate::Rule).collect();
    let candidates = match kind {
        CandidateKind::Unused => single(rule::unused(&ruled, &signals, since)),
        CandidateKind::Unproven => single(rule::unproven(&ruled, &signals)),
        CandidateKind::Contested => single(rule::contested(
            &ruled,
            &evidence.deviations,
            items,
            &signals,
        )),
        CandidateKind::Missed => single(rule::missed(&ruled, items, &signals, since)),
        CandidateKind::Overlapping => {
            return overlapping(live, evidence, &signals, absent.contains(&Source::Adopters));
        }
    };
    Selection {
        kind,
        computed: true,
        missing: Vec::new(),
        candidates,
    }
}

/// The overlapping pairs: by wording, and by co-citation unless the
/// adopters are absent; a pair naming a skipped rule is left out.
fn overlapping(live: &[Live], evidence: &Evidence, signals: &[Signal], without: bool) -> Selection {
    let find = |key: &(String, u32)| {
        live.iter()
            .find(|rule| rule.ruled.key() == *key)
            .filter(|rule| !rule.ruled.skipped(signals))
            .map(|rule| rule.ruled.reference.clone())
    };
    let worded: Vec<Worded> = live
        .iter()
        .map(|rule| Worded {
            standard: rule.ruled.reference.standard.clone(),
            number: rule.ruled.reference.number,
            text: rule.text.clone(),
        })
        .collect();
    let mut candidates: Vec<Candidate> = rule::overlapping(&worded)
        .into_iter()
        .filter_map(|pair| {
            Some(Candidate::Pair {
                first: find(&pair.first)?,
                second: find(&pair.second)?,
                by: super::By::Wording,
                shared: pair.shared,
                union: pair.union,
            })
        })
        .collect();
    if !without {
        for pair in rule::co_cited(&evidence.messages) {
            let (Some(first), Some(second)) = (find(&pair.first), find(&pair.second)) else {
                continue;
            };
            // A pair the wording already found is listed once.
            let listed = candidates.iter().any(|candidate| {
                matches!(candidate, Candidate::Pair { first: one, second: two, .. }
                    if (one, two) == (&first, &second) || (one, two) == (&second, &first))
            });
            if listed {
                continue;
            }
            candidates.push(Candidate::Pair {
                first,
                second,
                by: super::By::Citation,
                shared: pair.shared,
                union: pair.union,
            });
        }
    }
    Selection {
        kind: CandidateKind::Overlapping,
        computed: true,
        missing: if without {
            vec![Source::Adopters]
        } else {
            Vec::new()
        },
        candidates,
    }
}

/// The signals, co-cited messages and deviations of every declared
/// adopter with a clone in `clones`, and each one not read.
fn adopters(
    declared: &[config::Adopter],
    clones: &Path,
    search_path: &Option<OsString>,
) -> Evidence {
    let mut evidence = Evidence::default();
    for adopter in declared {
        let Located { commit, found, .. } = locate(Some(clones), search_path.clone(), adopter);
        let read = match (found, commit) {
            (Ok((_, adopt)), Some(_))
                if !config::beneath(&adopt.path) || adopt.path.contains('\\') =>
            {
                Err(Unread::Unreadable {
                    code: ADOPT_PATH_INVALID,
                })
            }
            (Ok((repository, adopt)), Some(commit)) => {
                read_adopter(&repository, &commit, &adopt, &adopter.name, &mut evidence)
                    .map_err(|err| Unread::Unreadable { code: err.code() })
            }
            (Ok(_), None) => Err(Unread::RefUnavailable),
            (Err(why), _) => Err(why),
        };
        if let Err(why) = read {
            evidence.unread.push((adopter.name.clone(), why));
        }
    }
    evidence
}

/// Add one adopter's signals to `evidence`: each citation in its tree
/// outside the vendored copy, dated by its file's last change; each in its
/// commit messages, dated by the commit; each deviation, dated by the first
/// commit whose `canon.toml` holds it.
fn read_adopter(
    repository: &Repository,
    commit: &str,
    adopt: &Adopt,
    name: &str,
    evidence: &mut Evidence,
) -> Result<(), GitError> {
    let vendored = format!("{}/", adopt.path);
    let mut changed: BTreeMap<String, Option<i64>> = BTreeMap::new();
    for cited in repository.cited_lines(commit)? {
        // The declaration's deviations come in below, dated by when each
        // was added; a citation there is no use of the rule.
        if cited.path.starts_with(&vendored) || cited.path == CONFIG {
            continue;
        }
        let rules = rules(&cited.line);
        if rules.is_empty() {
            continue;
        }
        let time = match changed.get(&cited.path) {
            Some(time) => *time,
            None => {
                // A path git refuses to name is undated, so old; the
                // adopter's other signals still count. Any other failure
                // leaves the adopter unread.
                let time = match repository.changed_at(commit, &cited.path) {
                    Ok(time) => time,
                    Err(GitError::OutsideRoot { .. }) => None,
                    Err(other) => return Err(other),
                };
                changed.insert(cited.path.clone(), time);
                time
            }
        };
        evidence
            .signals
            .extend(rules.into_iter().map(|rule| Signal {
                rule,
                via: Via::Tree,
                time,
            }));
    }
    for message in repository.cited_messages(commit)? {
        let rules = rules(&message.text);
        evidence.signals.extend(rules.iter().map(|rule| Signal {
            rule: rule.clone(),
            via: Via::Message,
            time: Some(message.time),
        }));
        evidence.messages.push(rules);
    }
    for deviation in &adopt.deviation {
        let time = repository.added_at(commit, CONFIG, &unversioned(&deviation.rule))?;
        for rule in rules(&deviation.rule) {
            evidence
                .deviations
                .entry(rule.clone())
                .or_default()
                .insert(name.to_owned());
            evidence.signals.push(Signal {
                rule,
                via: Via::Deviation,
                time,
            });
        }
    }
    Ok(())
}

/// An extended pattern matching `text` with any version or none in place
/// of each `@v`, and no digit after it, so a deviation re-pinned to a new
/// version keeps the date it was first declared, and one of `§R30` is not
/// one of `§R3`.
pub(super) fn unversioned(text: &str) -> String {
    let mut pattern = String::new();
    let mut chars = text.chars().peekable();
    while let Some(next) = chars.next() {
        if next == '@' && chars.peek().is_some_and(char::is_ascii_digit) {
            while chars.next_if(char::is_ascii_digit).is_some() {}
            pattern.push_str("(@[0-9]+)?");
        } else if "\\.[](){}*+?|^$".contains(next) {
            pattern.push('\\');
            pattern.push(next);
        } else {
            pattern.push(next);
        }
    }
    // `§R3` is not the start of `§R30`.
    pattern.push_str("([^0-9]|$)");
    pattern
}

/// An inbox item as the kinds read it; `None` for one that names no rule
/// of a standard.
pub(super) fn item(stored: &Stored) -> Option<Item> {
    let StoredRule::Rule { pin, rule } = &stored.rule else {
        return None;
    };
    Some(Item {
        rule: (cite::standard_id(pin.id.as_str())?, *rule),
        kind: match stored.kind {
            StoredKind::Gap => Filed::Gap,
            StoredKind::Miss => Filed::Miss,
            StoredKind::Correction => Filed::Correction,
        },
        held: match stored.state {
            StoredState::Open | StoredState::Drafted => Held::Open,
            StoredState::Applied(_) | StoredState::Covered(_) => Held::Closed,
            StoredState::Rejected(_) => Held::Rejected,
        },
        time: stored.filed.unix_timestamp(),
    })
}

/// The rules `text` cites, `(STD-nn, n)`; a number too large for a rule is
/// left out.
fn rules(text: &str) -> Vec<(String, u32)> {
    cite::citations(text)
        .into_iter()
        .filter_map(|(id, digits)| Some((id, digits.parse().ok()?)))
        .collect()
}

/// Every live rule in `tree`, the standards directory, in id then bullet
/// order: a bullet not retired, with a `live` entry in its standard's
/// `rules.toml`. A rule without an entry, or in a file that does not
/// parse, is left out, as `lint` reports it.
fn live(tree: &Tree) -> Vec<Live> {
    let mut directories: BTreeMap<String, String> = BTreeMap::new();
    for path in tree.files.keys() {
        if let Some((directory, _)) = path.split_once('/')
            && let Some(id) = standard_id(directory)
        {
            directories
                .entry(id)
                .or_insert_with(|| directory.to_owned());
        }
    }
    let mut found = Vec::new();
    for (id, directory) in directories {
        let text = tree
            .text(&format!("{directory}/{id}.md"))
            .unwrap_or_default();
        let facts = tree
            .text(&format!("{directory}/rules.toml"))
            .and_then(|text| index::parse(&text).ok())
            .unwrap_or_default();
        for bullet in bullets(&text) {
            let Some(entry) = facts.get(&bullet.number) else {
                continue;
            };
            if bullet.retired || entry.state != State::Live {
                continue;
            }
            found.push(Live {
                ruled: Ruled {
                    reference: RuleRef {
                        standard: id.clone(),
                        number: bullet.number,
                        check: entry.check,
                        origin: entry.origin,
                    },
                    kept: entry.kept.as_ref().map(|kept| kept.date.clone()),
                },
                text: bullet.text,
            });
        }
    }
    found
}
