//! An inbox item as JSON: the shape `canon inbox show --json` prints and
//! an inbox backend speaks (design §7). Every field is plain text here;
//! [`WireItem::into_item`] checks each through its contract type, as the
//! store checks a row.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::inbox::{Draft, InboxError, Item, ItemId, Kind, Line, Said, State, StateName, Text};

/// An inbox item as JSON. Absent fields are `null`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireItem {
    /// The id, as a string.
    pub id: String,
    /// The canon it is for.
    pub canon: String,
    /// `gap`, `miss` or `correction`.
    pub kind: String,
    /// `STD-nn@v §Rn`, `STD-nn@v new` or `new`.
    pub rule: String,
    /// The repository it surfaced in.
    #[serde(default)]
    pub repo: Option<String>,
    /// Where in it.
    #[serde(default)]
    pub at: Option<String>,
    /// What happened.
    pub text: String,
    /// A correction's quote.
    #[serde(default)]
    pub quote: Option<String>,
    /// Where a correction's quote was said.
    #[serde(default)]
    pub source: Option<String>,
    /// `open`, `drafted`, `applied`, `rejected` or `covered`.
    pub state: String,
    /// An end state's outcome.
    #[serde(default)]
    pub outcome: Option<String>,
    /// The drafted change, an amend input.
    #[serde(default)]
    pub draft: Option<serde_json::Value>,
    /// When it was filed, RFC 3339.
    pub filed: String,
    /// When it last changed, RFC 3339.
    pub updated: String,
}

impl WireItem {
    /// The item, each field checked through its contract type.
    ///
    /// # Errors
    ///
    /// The first field's [`InboxError`].
    pub fn into_item(self) -> Result<Item, InboxError> {
        let line =
            |field, value: Option<String>| value.map(|value| Line::new(field, &value)).transpose();
        let said = match (self.quote, self.source) {
            (Some(quote), Some(source)) => Some(Said {
                quote: Text::new("quote", quote)?,
                source: Line::new("source", &source)?,
            }),
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => return Err(InboxError::QuoteUnpaired),
        };
        let state: StateName = self.state.parse()?;
        let item = Item {
            id: self.id.parse::<ItemId>()?,
            canon: Line::new("canon", &self.canon)?,
            kind: self.kind.parse::<Kind>()?,
            rule: self.rule.parse()?,
            repo: line("repo", self.repo)?,
            at: line("at", self.at)?,
            text: Text::new("text", self.text)?,
            said,
            draft: self.draft.map(Draft::try_from).transpose()?,
            state: State::from_parts(state, self.outcome)?,
            filed: time("filed", &self.filed)?,
            updated: time("updated", &self.updated)?,
        };
        // Applied needs a drafted change, so both states hold the draft they
        // name: an item without one is isolated, never read as a valid item.
        if item.draft.is_none() && matches!(item.state, State::Drafted | State::Applied(_)) {
            return Err(InboxError::DraftMissing(item.state.name()));
        }
        Ok(item)
    }
}

impl From<&Item> for WireItem {
    fn from(item: &Item) -> Self {
        Self {
            id: item.id.to_string(),
            canon: item.canon.to_string(),
            kind: item.kind.as_str().to_owned(),
            rule: item.rule.to_string(),
            repo: item.repo.as_ref().map(ToString::to_string),
            at: item.at.as_ref().map(ToString::to_string),
            text: item.text.as_str().to_owned(),
            quote: item
                .said
                .as_ref()
                .map(|said| said.quote.as_str().to_owned()),
            source: item.said.as_ref().map(|said| said.source.to_string()),
            state: item.state.name().as_str().to_owned(),
            outcome: item.state.outcome(),
            draft: item
                .draft
                .as_ref()
                .map(|draft| serde_json::Value::Object(draft.as_map().clone())),
            filed: item_time(item.filed),
            updated: item_time(item.updated),
        }
    }
}

/// An item's time as RFC 3339 in UTC, the text every surface shows. `at` must
/// be an item's time or the clock's: [`parse_item_time`] refuses a time whose
/// UTC year is outside 0 to 9999 before an item holds it, so the UTC
/// conversion here cannot panic for either.
#[must_use]
pub fn item_time(at: OffsetDateTime) -> String {
    at.to_offset(time::UtcOffset::UTC)
        .format(&Rfc3339)
        .unwrap_or_else(|_| at.unix_timestamp().to_string())
}

/// An item's time read from RFC 3339 text and converted to UTC once. The
/// UTC year must be 0 to 9999, the years RFC 3339 carries as written, so a
/// time outside them (such as `9999-12-31T23:59:59-01:00`, whose UTC year
/// is 10000) is refused as `None`, as text that is not RFC 3339 is.
#[must_use]
pub(crate) fn parse_item_time(text: &str) -> Option<OffsetDateTime> {
    let at = OffsetDateTime::parse(text, &Rfc3339)
        .ok()?
        .checked_to_offset(time::UtcOffset::UTC)?;
    (0..=9999).contains(&at.year()).then_some(at)
}

fn time(field: &'static str, text: &str) -> Result<OffsetDateTime, InboxError> {
    parse_item_time(text).ok_or_else(|| InboxError::InvalidTime {
        field,
        value: text.to_owned(),
    })
}
