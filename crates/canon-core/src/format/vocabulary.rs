//! `vocabulary.toml` (docs/format.md §9.2): the profile keys that
//! name subgroups and fill a repository's profile, and the topic keys that
//! only help find standards.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// The file at the canon root, and in an adopter's vendored copy.
pub const FILE: &str = "vocabulary.toml";

/// The kinds a profile key may be.
const KINDS: [&str; 3] = ["language", "surface", "property"];

/// The vocabulary as read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vocabulary {
    /// Each `[profile.<key>]`.
    pub profile: BTreeMap<String, Profile>,
    /// Each `[topic.<key>]`.
    pub topic: BTreeMap<String, Topic>,
}

impl Vocabulary {
    /// The profile key `key` names: itself, or the key it is an alias of.
    #[must_use]
    pub fn profile_key(&self, key: &str) -> Option<&str> {
        if let Some((found, _)) = self.profile.get_key_value(key) {
            return Some(found);
        }
        self.profile
            .iter()
            .find(|(_, profile)| profile.aliases.iter().any(|alias| alias == key))
            .map(|(found, _)| found.as_str())
    }

    /// Whether `key` is a key of either table, or an alias of a profile key.
    #[must_use]
    pub fn knows(&self, key: &str) -> bool {
        self.topic.contains_key(key) || self.profile_key(key).is_some()
    }
}

/// One `[profile.<key>]`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Its name.
    pub title: String,
    /// `language`, `surface` or `property`.
    pub kind: Option<String>,
    /// Globs that give a repository the key, declared or not.
    #[serde(default)]
    pub detect: Vec<String>,
    /// The key's one definition.
    pub means: Option<String>,
    /// Earlier spellings, still read in a profile.
    #[serde(default)]
    pub aliases: Vec<String>,
}

/// One `[topic.<key>]`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Topic {
    /// Its name.
    pub title: String,
}

/// The file's two tables, as TOML holds them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    /// `[profile.*]`.
    #[serde(default)]
    profile: BTreeMap<String, Profile>,
    /// `[topic.*]`.
    #[serde(default)]
    topic: BTreeMap<String, Topic>,
}

/// Whether `key` is a vocabulary key: lowercase letters, digits and
/// hyphens, starting with a letter or digit.
#[must_use]
pub fn is_key(key: &str) -> bool {
    !key.is_empty()
        && !key.starts_with('-')
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Parse `vocabulary.toml`: the vocabulary, and every problem in it as one
/// line (`vocabulary_invalid`). A file that is not TOML or breaks the shape
/// gives an empty vocabulary and its one problem.
#[must_use]
pub fn parse(text: &str) -> (Vocabulary, Vec<String>) {
    let raw: Raw = match toml::from_str(text) {
        Ok(raw) => raw,
        Err(err) => {
            let reason = err
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            return (Vocabulary::default(), vec![format!("{FILE}: {reason}")]);
        }
    };
    let mut problems = Vec::new();
    let mut spelled: BTreeSet<&str> = BTreeSet::new();
    for key in raw.profile.keys().chain(raw.topic.keys()) {
        if !is_key(key) {
            problems.push(format!(
                "{FILE}: key {key:?} is not lowercase letters, digits and hyphens"
            ));
        }
        if !spelled.insert(key) {
            problems.push(format!("{FILE}: {key} is in both [profile] and [topic]"));
        }
    }
    for (key, profile) in &raw.profile {
        if profile.title.trim().is_empty() {
            problems.push(format!("{FILE}: [profile.{key}] has no title"));
        }
        if let Some(kind) = profile
            .kind
            .as_ref()
            .filter(|kind| !KINDS.contains(&kind.as_str()))
        {
            problems.push(format!(
                "{FILE}: [profile.{key}] kind {kind:?} is not language, surface or property"
            ));
        }
        if profile.detect.iter().any(|glob| glob.trim().is_empty()) {
            problems.push(format!(
                "{FILE}: [profile.{key}] detect holds an empty glob"
            ));
        }
        for alias in &profile.aliases {
            if !is_key(alias) || !spelled.insert(alias) {
                problems.push(format!(
                    "{FILE}: [profile.{key}] alias {alias:?} is not a key of its own spelling"
                ));
            }
        }
    }
    for (key, topic) in &raw.topic {
        if topic.title.trim().is_empty() {
            problems.push(format!("{FILE}: [topic.{key}] has no title"));
        }
    }
    let vocabulary = Vocabulary {
        profile: raw.profile,
        topic: raw.topic,
    };
    (vocabulary, problems)
}
