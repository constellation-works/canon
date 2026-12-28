//! What `canon inbox import --from scribe` reads of scribe and how an entry
//! becomes an item, pure (design §12.2). The calls themselves are the
//! import flow's.

use canon_store::contract::Kind;
use serde::Deserialize;
use std::path::Path;

use super::rule::NewItem;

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
    /// Its status in an unfiltered relay list.
    #[serde(default)]
    pub(super) status: Option<String>,
    /// What it records, in scribe's words.
    #[serde(default)]
    pub(super) content: String,
    /// A quoted turn's verbatim words, when `content` states it: the
    /// owner's spoken instruction under an agent's statement, or the turn
    /// scribe checked.
    #[serde(default)]
    pub(super) quote: Option<String>,
    /// The project it was recorded in, or `global`.
    #[serde(default)]
    pub(super) project: Option<String>,
    /// Where it was said.
    #[serde(default)]
    pub(super) cite: Option<Cite>,
    /// Related source references.
    #[serde(default)]
    pub(super) related: Vec<String>,
    /// Who wrote it.
    pub(super) author: Author,
    /// Its pickups and cancel window.
    #[serde(default)]
    pub(super) action: Option<Action>,
}

impl Entry {
    /// Whether a consumer has picked it up already.
    pub(super) fn picked_up(&self) -> bool {
        self.action.as_ref().is_some_and(|action| action.picked_up)
    }

    /// When its cancel window ends, while the owner can still cancel it;
    /// `None` once it has passed. An entry that does not say is treated as
    /// open until the source confirms the window has passed.
    pub(super) fn cancellable(&self) -> Option<Option<String>> {
        match &self.action {
            Some(action) if action.past_cancel_window => None,
            Some(action) => Some(action.cancel_window_ends.clone()),
            None => Some(None),
        }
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
    /// Which one: `assistant` for an approved assistant claim.
    #[serde(default)]
    pub(super) name: String,
}

/// An entry's pickup state.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub(super) struct Action {
    /// A consumer has picked it up.
    #[serde(default)]
    pub(super) picked_up: bool,
    /// The owner can no longer cancel it.
    #[serde(default)]
    pub(super) past_cancel_window: bool,
    /// When the owner's cancel window ends.
    #[serde(default)]
    pub(super) cancel_window_ends: Option<String>,
}

/// The correction `entry` files for `canon`, or why it files none. The
/// quote is the verbatim words the entry holds: `quote` when scribe kept a
/// quoted turn apart from its statement, else, for an entry the owner
/// wrote, `content` itself. An owner's `said` is not read: it is the
/// `#scribe` line, or only `#scribe approve <id>` for an approved
/// candidate, not the rule's words. An agent's entry with no quote files
/// nothing, as a correction carries the owner's words; nor does an
/// approved assistant claim, whose quote is the assistant's own words.
pub(super) fn correction(entry: &Entry, canon: &str, dir: &Path) -> Result<NewItem, String> {
    let words = |text: &Option<String>| {
        text.as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    if entry.author.kind == "agent" && entry.author.name == "assistant" {
        return Err(String::from(
            "an approved assistant claim: its quote is the assistant's words, not the owner's",
        ));
    }
    let quote = words(&entry.quote).or_else(|| {
        (entry.author.kind == "user")
            .then(|| words(&Some(entry.content.clone())))
            .flatten()
    });
    let Some(quote) = quote else {
        return Err(format!(
            "a {} entry with no quote of the owner's words: a correction carries them",
            entry.author.kind
        ));
    };
    let project = words(&entry.project).filter(|project| project != "global");
    let session = entry
        .cite
        .as_ref()
        .and_then(|cite| words(&cite.session))
        .or_else(|| {
            // Scribe checks an explicit quote against its related session. Without
            // a quote, related references alone do not identify the source of words.
            words(&entry.quote)?;
            let mut sessions = entry.related.iter().filter_map(|reference| {
                reference
                    .strip_prefix("session:")
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
            });
            let session = sessions.next()?;
            sessions.next().is_none().then(|| session.to_owned())
        });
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
