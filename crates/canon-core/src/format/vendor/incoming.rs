//! The rules a sync brings (design §5.2): each rule of a vendored standard
//! that is new, changed, newly binding, reworded or retired against the copy
//! the repository holds, and whether somebody has to decide about it.
//!
//! A rule's facts index says when its meaning last changed, so a rule whose
//! text differs while that version stands is an editorial change. Which
//! rules apply is `canon resolve`'s answer: the common part and the rule's
//! own part, for the profile in effect and the declined parts.

use std::collections::{BTreeMap, BTreeSet};

use super::lock::Lock;
use super::{LOCK, Standard, Structure, Vendored, holds_script};
use crate::format::config::Adopt;
use crate::format::index::{self, Check, Entry, State};
use crate::format::lint::adopter;
use crate::format::rule::{self, Bullet, Level};
use crate::format::{Tree, part, vocabulary};

/// How a rule differs between two copies of its standard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// In force now under a number the old copy had no live rule for.
    New,
    /// Its meaning changed.
    Changed,
    /// Its meaning stands, but the canon made its part apply here.
    NowApplies,
    /// Its text changed and its meaning did not.
    Editorial,
    /// In force before, and retired or absent now.
    Retired,
}

impl Change {
    /// Its stable name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Changed => "changed",
            Self::NowApplies => "now_applies",
            Self::Editorial => "editorial",
            Self::Retired => "retired",
        }
    }
}

/// Why a rule a sync brings does or does not need a decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// A reviewer checks it.
    Review,
    /// A gate this repository owns checks it.
    Local,
    /// A gate this repository owns checks part of it.
    PartialGate,
    /// Its facts name no check that can be relied on.
    Unknown,
    /// The canon's script at this path in the standard checks all of it.
    Script(String),
    /// Its part does not apply here.
    Inapplicable,
    /// Only its wording changed.
    Wording,
    /// It is no longer in force.
    Gone,
}

impl Reason {
    /// Whether somebody has to compare the repository with the rule.
    #[must_use]
    pub fn needs_decision(&self) -> bool {
        match self {
            Self::Review | Self::Local | Self::PartialGate | Self::Unknown => true,
            Self::Script(_) | Self::Inapplicable | Self::Wording | Self::Gone => false,
        }
    }

    /// One line for a reader.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Review => "no script checks it; compare the repository with the rule".to_owned(),
            Self::Local => {
                "only a gate this repository owns can check it; compare the repository and its \
                 gate with the rule"
                    .to_owned()
            }
            Self::PartialGate => {
                "a gate this repository owns can check only part of it; compare the repository \
                 with the rule"
                    .to_owned()
            }
            Self::Unknown => {
                "rules.toml names no script or gate for it; compare the repository with the rule"
                    .to_owned()
            }
            Self::Script(script) => format!("{script} checks it"),
            Self::Inapplicable => {
                "its part does not apply here: the profile, a decline or its status leaves it out"
                    .to_owned()
            }
            Self::Wording => "its wording changed and its meaning did not".to_owned(),
            Self::Gone => "it is no longer in force".to_owned(),
        }
    }
}

/// One rule a sync brings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incoming {
    /// `STD-nn`.
    pub standard: String,
    /// The rule number, `n` of `Rn`.
    pub number: u32,
    /// How it differs.
    pub change: Change,
    /// The strongest keyword of its text; a retired rule's is the one it had.
    pub level: Option<Level>,
    /// What enforces it, when its facts say.
    pub check: Option<Check>,
    /// Why it does or does not need a decision.
    pub reason: Reason,
}

/// One live rule of a standard's copy.
struct Rule {
    bullet: Bullet,
    entry: Option<Entry>,
    /// Whether it applies here; `None` when the copy cannot say.
    applies: Option<bool>,
}

impl Rule {
    /// The version its meaning last changed in, when its facts say.
    fn touched(&self) -> Option<u32> {
        let entry = self.entry.as_ref()?;
        entry
            .added
            .version()
            .max(entry.changed.as_ref().map(|dated| dated.version))
    }

    /// Why the rule, new or changed in meaning, does or does not need a
    /// decision.
    fn reason(&self) -> Reason {
        if self.applies == Some(false) {
            return Reason::Inapplicable;
        }
        let Some(entry) = &self.entry else {
            return Reason::Unknown;
        };
        match (entry.check, &entry.script) {
            (Check::Portable, Some(script)) if !entry.partial => Reason::Script(script.clone()),
            (Check::Portable, Some(_) | None) => Reason::Unknown,
            (Check::Local, _) if entry.partial => Reason::PartialGate,
            (Check::Local, _) => Reason::Local,
            (Check::Review, _) => Reason::Review,
        }
    }
}

/// What decides which parts apply in a format 2 copy.
struct Scope {
    binding: Adopt,
    profile: BTreeSet<String>,
}

/// How a copy says which of its rules apply.
enum Applying {
    /// Format 1: every rule does.
    Every,
    /// Format 2: those of the parts in scope.
    Parts(Box<Scope>),
    /// Format 2 without a vocabulary that reads.
    Unreadable,
}

/// The rules `vendored` brings against `old`, the vendored directory before,
/// whose pins are `before`: by standard, then by number, each once. `names`
/// are the repository's files, which a profile's `detect` globs read.
///
/// A rule retired in both copies, or added and retired between them, was
/// never in force here and is left out.
pub(crate) fn incoming(
    old: &Tree,
    before: &BTreeMap<String, u32>,
    vendored: &Vendored,
    adopt: &Adopt,
    structure: Option<&Structure<'_>>,
    names: &[String],
) -> Vec<Incoming> {
    let held = held(old, adopt, names);
    let now = structure.map_or(Applying::Every, |structure| {
        Applying::Parts(Box::new(Scope {
            binding: structure.binding.clone(),
            profile: structure.profile.clone(),
        }))
    });
    let mut found = Vec::new();
    for standard in &vendored.standards {
        let previous = directory(old, standard)
            .map(|directory| rules(old, &directory, &standard.id, &held))
            .unwrap_or_default();
        let current = rules(&vendored.files, &standard.directory, &standard.id, &now);
        let from = before.get(&standard.id).copied();
        let numbers: BTreeSet<u32> = previous.keys().chain(current.keys()).copied().collect();
        found.extend(numbers.into_iter().filter_map(|number| {
            let (was, is) = (previous.get(&number), current.get(&number));
            let change = change(was, is, from, standard.version)?;
            let shown = is.or(was)?;
            Some(Incoming {
                standard: standard.id.clone(),
                number,
                change,
                level: rule::level(&shown.bullet.text),
                check: shown.entry.as_ref().map(|entry| entry.check),
                reason: match change {
                    Change::New | Change::Changed | Change::NowApplies => shown.reason(),
                    Change::Editorial => Reason::Wording,
                    Change::Retired => Reason::Gone,
                },
            })
        }));
    }
    found
}

/// How a rule differs between the copy at `from`, `was`, and the one at
/// `version`, `is`; `None` when it does not, or is live in neither.
fn change(
    was: Option<&Rule>,
    is: Option<&Rule>,
    from: Option<u32>,
    version: u32,
) -> Option<Change> {
    let (was, is) = match (was, is) {
        (None, None) => return None,
        (None, Some(_)) => return Some(Change::New),
        (Some(_), None) => return Some(Change::Retired),
        (Some(was), Some(is)) => (was, is),
    };
    let reworded = was.bullet.text != is.bullet.text;
    let (old, new) = (was.touched(), is.touched());
    let meaning = match (from, &is.entry) {
        // The facts of the new copy date every change since the old pin. A
        // stamp that only became known is no change.
        (Some(from), Some(_)) if version >= from => {
            new > Some(from) || (old.is_some() && old != new)
        }
        // Without them, or on the way back to an earlier version, a text
        // that differs may differ in meaning.
        (Some(_) | None, Some(_) | None) => reworded || old != new,
    };
    if meaning {
        Some(Change::Changed)
    } else if was.applies == Some(false) && is.applies == Some(true) {
        Some(Change::NowApplies)
    } else {
        reworded.then_some(Change::Editorial)
    }
}

/// How the copy `old` says which of its rules apply to a repository that
/// declares `adopt` and holds the files `names`.
fn held(old: &Tree, adopt: &Adopt, names: &[String]) -> Applying {
    let second = old
        .text(LOCK)
        .and_then(|text| Lock::parse(&text).ok())
        .is_some_and(|lock| lock.format == 2);
    if !second {
        return Applying::Every;
    }
    let Some((vocabulary, problems)) = old
        .text(vocabulary::FILE)
        .map(|text| vocabulary::parse(&text))
    else {
        return Applying::Unreadable;
    };
    if !problems.is_empty() {
        return Applying::Unreadable;
    }
    let binding = adopt.canonical_parts(&vocabulary);
    let profile = adopter::profile_in_effect(&binding, &vocabulary, names);
    Applying::Parts(Box::new(Scope { binding, profile }))
}

/// The directory `old` holds `standard` in: the same one, or, after the
/// canon renamed it, the only one with its id that has its rules file.
fn directory(old: &Tree, standard: &Standard) -> Option<String> {
    let rules = |directory: &String| {
        old.files
            .contains_key(&format!("{directory}/{}.md", standard.id))
    };
    if rules(&standard.directory) {
        return Some(standard.directory.clone());
    }
    let mut held = super::directories(old)
        .into_iter()
        .filter(|((_, id), _)| *id == standard.id)
        .flat_map(|(_, directories)| directories)
        .filter(rules);
    let only = held.next()?;
    held.next().is_none().then_some(only)
}

/// The live rules of the standard `id` in `tree`'s `directory`, by number.
fn rules(tree: &Tree, directory: &str, id: &str, applying: &Applying) -> BTreeMap<u32, Rule> {
    let facts = tree
        .text(&format!("{directory}/{}", index::FILE))
        .and_then(|text| index::parse_facts(&text).ok())
        .map(|facts| facts.rules)
        .unwrap_or_default();
    let file = format!("{id}.md");
    let parts: Vec<(Option<bool>, Vec<Bullet>)> = match applying {
        Applying::Every => {
            let text = tree
                .text(&format!("{directory}/{file}"))
                .unwrap_or_default();
            vec![(Some(true), rule::bullets(&text))]
        }
        Applying::Parts(scope) => {
            let parts = part::parts(tree, directory, &file);
            let applies =
                |part: &part::Part| part::applies(part, id, &scope.binding, &scope.profile);
            let common = parts.first().is_some_and(applies);
            parts
                .into_iter()
                .map(|part| (Some(common && applies(&part)), part.rules))
                .collect()
        }
        Applying::Unreadable => part::parts(tree, directory, &file)
            .into_iter()
            .map(|part| (None, part.rules))
            .collect(),
    };
    parts
        .into_iter()
        .flat_map(|(applies, bullets)| bullets.into_iter().map(move |bullet| (applies, bullet)))
        .filter_map(|(applies, bullet)| {
            let entry = facts
                .get(&bullet.number)
                .cloned()
                .map(|entry| relied_on(entry, tree, directory, applying));
            let live = entry
                .as_ref()
                .map_or(!bullet.retired, |entry| entry.state == State::Live);
            live.then_some((
                bullet.number,
                Rule {
                    bullet,
                    entry,
                    applies,
                },
            ))
        })
        .collect()
}

/// The facts of a rule, with its portable script dropped when `tree` does not
/// hold that script beneath `directory`, or format 1's `check.sh` skips its
/// name: the rule then names no check that can be relied on, as a rule with no
/// script does.
fn relied_on(mut entry: Entry, tree: &Tree, directory: &str, applying: &Applying) -> Entry {
    let unheld = entry.check == Check::Portable
        && entry.script.as_deref().is_some_and(|script| {
            !holds_script(tree, directory, script)
                || (matches!(applying, Applying::Every) && index::is_hidden_script(script))
        });
    if unheld {
        entry.script = None;
    }
    entry
}
