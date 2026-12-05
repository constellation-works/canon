//! What `canon inbox import --from scribe` reads of scribe and how an entry
//! becomes an item, pure (design §12.2). The calls themselves are the
//! import flow's.

use super::rule::NewItem;
use canon_store::contract::Kind;
use serde::Deserialize;
use std::path::Path;

/// The tag of the entries imported.
pub(super) const TAG: &str = "standard";

/// The author canon records its pickups under.
pub(super) const AUTHOR: &str = "canon";

/// The prefix of an imported item's source: `scribe:<entry id>`.
pub(super) const SOURCE: &str = "scribe:";

/// `scribe entry list --json`, as far as the import reads it.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(super) struct Listing {
    /// The entries, oldest first.
    pub(super) entries: Vec<Entry>,
    /// The list was cut short.
    #[serde(default)]
    pub(super) truncated: bool,
}

/// One scribe entry, as far as the import reads it.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(super) struct Entry {
    /// Its id.
    pub(super) id: String,
    /// What it records, in scribe's words.
    #[serde(default)]
    pub(super) content: String,
    /// The owner's own words, for an entry the owner wrote.
    #[serde(default)]
    pub(super) said: Option<String>,
    /// The quote scribe checked against the transcript, for an agent's
    /// entry.
    #[serde(default)]
    pub(super) quote: Option<String>,
    /// The project it was recorded in, or `global`.
    #[serde(default)]
    pub(super) project: Option<String>,
    /// Where it was said.
    #[serde(default)]
    pub(super) cite: Option<Cite>,
    /// Who wrote it.
    pub(super) author: Author,
    /// Its pickups.
    #[serde(default)]
    pub(super) action: Option<Action>,
}

impl Entry {
    /// Whether a consumer has picked it up already.
    pub(super) fn picked_up(&self) -> bool {
        self.action.as_ref().is_some_and(|action| action.picked_up)
    }

    /// The source an item filed from it carries.
    pub(super) fn source(&self) -> String {
        format!("{SOURCE}{}", self.id)
    }
}

/// Where an entry was said.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub(super) struct Cite {
    /// The session.
    #[serde(default)]
    pub(super) session: Option<String>,
}

/// Who wrote an entry.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(super) struct Author {
    /// `user`, `agent` or `scribe`.
    pub(super) kind: String,
}

/// An entry's pickup state.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub(super) struct Action {
    /// A consumer has picked it up.
    #[serde(default)]
    pub(super) picked_up: bool,
}

/// The correction `entry` files for `canon`, or why it files none. The
/// quote is the owner's own words for an entry the owner wrote, else the
/// quote scribe checked; an entry with neither files nothing, as a
/// correction carries the owner's words.
pub(super) fn correction(entry: &Entry, canon: &str, dir: &Path) -> Result<NewItem, String> {
    let words = |text: &Option<String>| {
        text.as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let quote = if entry.author.kind == "user" {
        words(&entry.said)
    } else {
        words(&entry.quote)
    };
    let Some(quote) = quote else {
        return Err(format!(
            "a {} entry with no quote of the owner's words: a correction carries them",
            entry.author.kind
        ));
    };
    let project = words(&entry.project).filter(|project| project != "global");
    let session = entry.cite.as_ref().and_then(|cite| words(&cite.session));
    Ok(NewItem {
        canon: Some(canon.to_owned()),
        dir: dir.to_path_buf(),
        kind: Kind::Correction,
        rule: String::from("new"),
        repo: project,
        at: session.map(|session| format!("session:{session}")),
        text: entry.content.trim().to_owned(),
        quote: Some(quote),
        source: Some(entry.source()),
    })
}
