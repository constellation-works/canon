//! Inbox record shapes.
//!
//! Pure values with validating constructors (STD-02 R14): once a [`Text`],
//! [`Line`], [`RuleRef`] or [`Draft`] exists it is known to be valid, so no
//! caller re-checks it. The record's quote/source pair and draft presence
//! are validated on reads. Legal transitions and kind-dependent filing
//! rules belong to the inbox app in `canon-core`.
//!
//! Persisted rows are mapped per row in `repository/inbox.rs`, which
//! validates every field through these constructors rather than letting one
//! bad row abort a read.

use serde::{Serialize, Serializer};
use std::fmt;
use std::str::FromStr;
use time::OffsetDateTime;

/// Why a value was rejected as an inbox field.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InboxError {
    /// The id was neither a positive integer up to [`ItemId::MAX`] nor a
    /// backend's token.
    #[error(
        "invalid item id {0:?}: expected a positive integer such as 1, or a backend's id of 1 to 64 letters, digits, '.', '_', ':' and '-', not starting with '-'"
    )]
    InvalidId(String),
    /// A text field was empty or only whitespace.
    #[error("{0} is blank")]
    Blank(&'static str),
    /// A field was longer than its limit, in characters.
    #[error("{field} is {chars} characters; the limit is {max}")]
    TooLong {
        /// The field.
        field: &'static str,
        /// Its length.
        chars: usize,
        /// The limit.
        max: usize,
    },
    /// A one-line field held a control character, tab or line break.
    #[error("{0} contains a control character or line break; it is one line of plain text")]
    NotSingleLine(&'static str),
    /// The kind was not one of gap, miss, correction.
    #[error("invalid kind {0:?}: expected one of gap, miss, correction")]
    InvalidKind(String),
    /// The state was not one of open, drafted, applied, rejected, covered.
    #[error("invalid state {0:?}: expected one of open, drafted, applied, rejected, covered")]
    InvalidState(String),
    /// A rule reference did not parse.
    #[error("invalid rule {0:?}: expected STD-nn@version §Rn, STD-nn@version new, or new")]
    InvalidRule(String),
    /// A pinned standard did not parse.
    #[error("invalid standard {0:?}: expected STD-nn@version, such as STD-02@11")]
    InvalidPin(String),
    /// A rule citation did not parse.
    #[error("invalid rule {0:?}: expected STD-nn §Rn, such as STD-02 §R32")]
    InvalidCite(String),
    /// A drafted change was not a JSON object.
    #[error("the drafted change is not a JSON object")]
    InvalidDraft,
    /// A time was not RFC 3339.
    #[error("{field} {value:?} is not an RFC 3339 time")]
    InvalidTime {
        /// The field.
        field: &'static str,
        /// What it held.
        value: String,
    },
    /// A correction's quote came without its source, or a source without
    /// its quote.
    #[error("a quote and its source come together")]
    QuoteUnpaired,
    /// A drafted or applied item came without its drafted change.
    #[error("a {0} item holds its draft")]
    DraftMissing(StateName),
    /// A state's outcome was missing, or present on a state that has none.
    #[error("state {state} {}", if *present { "takes no outcome" } else { "needs an outcome" })]
    Outcome {
        /// The state.
        state: StateName,
        /// Whether an outcome was present.
        present: bool,
    },
}

/// An item's identifier. The built-in store assigns a positive integer up
/// to [`ItemId::MAX`] when the item is filed and never reuses it; a command
/// backend names its items its own way, with a token of 1 to 64 letters,
/// digits, `.`, `_`, `:` and `-` that does not start with `-`, so a command
/// line never reads an id as an option. Digits alone are a number when they are
/// one in its single spelling (no leading zero, 1 to [`ItemId::MAX`]), so a
/// number never has two spellings; other digits (`007`, `0`, past the
/// maximum) are a backend's token.
///
/// It is serialized as a string either way, so the output shape does not
/// depend on the backend.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemId {
    /// An id the built-in store assigned, or a backend's numeric one.
    Number(u64),
    /// A backend's id that is not a number.
    Token(Box<str>),
}

impl ItemId {
    /// The lowest id, given to the first item in a store.
    pub const FIRST: Self = Self::Number(1);

    /// The highest numeric id: SQLite's largest `INTEGER`.
    pub const MAX: Self = Self::Number(i64::MAX.unsigned_abs());

    /// The longest token, in characters.
    pub const TOKEN_MAX: usize = 64;

    /// The id as a number, when it is one: the built-in store's ids are.
    #[must_use]
    pub fn number(&self) -> Option<u64> {
        match self {
            Self::Number(number) => Some(*number),
            Self::Token(_) => None,
        }
    }
}

impl TryFrom<u64> for ItemId {
    type Error = InboxError;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        if value == 0 || Some(value) > Self::MAX.number() {
            return Err(InboxError::InvalidId(value.to_string()));
        }
        Ok(Self::Number(value))
    }
}

impl FromStr for ItemId {
    type Err = InboxError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || InboxError::InvalidId(s.to_owned());
        if s.is_empty() || s.len() > Self::TOKEN_MAX || s.starts_with('-') {
            return Err(invalid());
        }
        let number = s
            .parse::<u64>()
            .ok()
            .filter(|_| !s.starts_with(['0', '+']))
            .and_then(|value| Self::try_from(value).ok());
        if let Some(number) = number {
            return Ok(number);
        }
        let token = s
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b':' | b'-'));
        if !token {
            return Err(invalid());
        }
        Ok(Self::Token(s.into()))
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(number) => write!(f, "{number}"),
            Self::Token(token) => f.write_str(token),
        }
    }
}

impl Serialize for ItemId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// Free text, possibly several lines, never blank: an item's text or a
/// correction's quote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Text(String);

impl Text {
    /// The longest text accepted, in characters.
    pub const MAX_CHARS: usize = 8000;

    /// Validate `value` as the field `field`.
    ///
    /// # Errors
    ///
    /// [`InboxError::Blank`] or [`InboxError::TooLong`].
    pub fn new(field: &'static str, value: String) -> Result<Self, InboxError> {
        if value.trim().is_empty() {
            return Err(InboxError::Blank(field));
        }
        let chars = value.chars().count();
        if chars > Self::MAX_CHARS {
            return Err(InboxError::TooLong {
                field,
                chars,
                max: Self::MAX_CHARS,
            });
        }
        Ok(Self(value))
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One line of plain text, trimmed and never blank: a canon's name, a
/// repository, where an item surfaced, a correction's source.
///
/// Single-line without control characters is load-bearing: the piped output
/// is one tab-separated line per item (STD-01 R9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Line(String);

impl Line {
    /// The longest line accepted, in characters.
    pub const MAX_CHARS: usize = 500;

    /// Validate `value` as the field `field`.
    ///
    /// # Errors
    ///
    /// [`InboxError::Blank`], [`InboxError::NotSingleLine`] or
    /// [`InboxError::TooLong`].
    pub fn new(field: &'static str, value: &str) -> Result<Self, InboxError> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(InboxError::Blank(field));
        }
        if trimmed.chars().any(char::is_control) {
            return Err(InboxError::NotSingleLine(field));
        }
        let chars = trimmed.chars().count();
        if chars > Self::MAX_CHARS {
            return Err(InboxError::TooLong {
                field,
                chars,
                max: Self::MAX_CHARS,
            });
        }
        Ok(Self(trimmed.to_owned()))
    }

    /// The line.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What an item records. Serialized as its lowercase name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// No rule covers a case, or a rule proved wrong, ambiguous or
    /// impractical in a real change.
    Gap,
    /// A rule was violated and the change had not been pointed at it.
    Miss,
    /// The owner said something that amounts to a rule or a change to one.
    Correction,
}

impl Kind {
    /// The lowercase token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gap => "gap",
            Self::Miss => "miss",
            Self::Correction => "correction",
        }
    }
}

impl FromStr for Kind {
    type Err = InboxError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "gap" => Ok(Self::Gap),
            "miss" => Ok(Self::Miss),
            "correction" => Ok(Self::Correction),
            other => Err(InboxError::InvalidKind(other.to_owned())),
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A standard's id, `STD-` and two or more digits.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StdId(String);

impl StdId {
    fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix("STD-")?;
        (digits.len() >= 2 && digits.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| Self(text.to_owned()))
    }

    /// The id, such as `STD-02`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StdId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A standard at a version, `STD-nn@v`: what an applied item landed as.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Pin {
    /// The standard.
    pub id: StdId,
    /// Its version, positive.
    pub version: u32,
}

impl FromStr for Pin {
    type Err = InboxError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_pin(s).ok_or_else(|| InboxError::InvalidPin(s.to_owned()))
    }
}

impl fmt::Display for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.id, self.version)
    }
}

/// A rule of a standard, `STD-nn §Rn`: the rule a covered item names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Cite {
    /// The standard.
    pub id: StdId,
    /// The rule's number.
    pub rule: u32,
}

impl FromStr for Cite {
    type Err = InboxError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || InboxError::InvalidCite(s.to_owned());
        let (id, rule) = s.trim().split_once(' ').ok_or_else(invalid)?;
        Ok(Self {
            id: StdId::parse(id).ok_or_else(invalid)?,
            rule: parse_rule_no(rule).ok_or_else(invalid)?,
        })
    }
}

impl fmt::Display for Cite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} §R{}", self.id, self.rule)
    }
}

/// The rule an item is about.
///
/// Written `STD-nn@v §Rn` (a rule; `Rn` without the `§` also parses),
/// `STD-nn@v new` (a rule the standard lacks) or `new` (no standard fits).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RuleRef {
    /// A rule of a standard at a version.
    Rule {
        /// The standard and its version.
        pin: Pin,
        /// The rule's number.
        rule: u32,
    },
    /// A rule the standard lacks.
    NewIn(Pin),
    /// No standard fits.
    New,
}

impl FromStr for RuleRef {
    type Err = InboxError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || InboxError::InvalidRule(s.to_owned());
        let text = s.trim();
        if text == "new" {
            return Ok(Self::New);
        }
        let (pin, rule) = text.split_once(' ').ok_or_else(invalid)?;
        let pin = parse_pin(pin).ok_or_else(invalid)?;
        if rule == "new" {
            return Ok(Self::NewIn(pin));
        }
        let rule = parse_rule_no(rule).ok_or_else(invalid)?;
        Ok(Self::Rule { pin, rule })
    }
}

impl fmt::Display for RuleRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rule { pin, rule } => write!(f, "{pin} §R{rule}"),
            Self::NewIn(pin) => write!(f, "{pin} new"),
            Self::New => f.write_str("new"),
        }
    }
}

impl Serialize for RuleRef {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// A drafted change: an `amend` input, held as a JSON object. The store
/// checks only that it is an object; the amend app validates the change
/// when it is drafted and again when it is written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Draft(serde_json::Map<String, serde_json::Value>);

impl Draft {
    /// The change as a JSON object.
    #[must_use]
    pub fn as_map(&self) -> &serde_json::Map<String, serde_json::Value> {
        &self.0
    }
}

impl TryFrom<serde_json::Value> for Draft {
    type Error = InboxError;

    fn try_from(value: serde_json::Value) -> Result<Self, Self::Error> {
        match value {
            serde_json::Value::Object(map) => Ok(Self(map)),
            serde_json::Value::Null
            | serde_json::Value::Bool(_)
            | serde_json::Value::Number(_)
            | serde_json::Value::String(_)
            | serde_json::Value::Array(_) => Err(InboxError::InvalidDraft),
        }
    }
}

/// A state's name, without its outcome. Serialized as its lowercase name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StateName {
    /// Filed.
    Open,
    /// A change is attached.
    Drafted,
    /// The change landed.
    Applied,
    /// Decided against.
    Rejected,
    /// A rule already says it.
    Covered,
}

impl StateName {
    /// The lowercase token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Drafted => "drafted",
            Self::Applied => "applied",
            Self::Rejected => "rejected",
            Self::Covered => "covered",
        }
    }
}

impl FromStr for StateName {
    type Err = InboxError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "open" => Ok(Self::Open),
            "drafted" => Ok(Self::Drafted),
            "applied" => Ok(Self::Applied),
            "rejected" => Ok(Self::Rejected),
            "covered" => Ok(Self::Covered),
            other => Err(InboxError::InvalidState(other.to_owned())),
        }
    }
}

impl fmt::Display for StateName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where an item is in its life, with the outcome an end state records.
///
/// ```text
/// open ─► drafted ─► applied (STD-nn@version)
///    └──────────────► rejected (reason) | covered (STD-nn §Rn)
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Filed.
    Open,
    /// A change is attached.
    Drafted,
    /// The change landed as this version.
    Applied(Pin),
    /// Decided against, for this reason.
    Rejected(Text),
    /// This rule already says it.
    Covered(Cite),
}

impl State {
    /// The state named `name` with the stored `outcome`.
    ///
    /// # Errors
    ///
    /// [`InboxError::Outcome`] when an outcome is missing or extra, or the
    /// outcome's own parse error.
    pub fn from_parts(name: StateName, outcome: Option<String>) -> Result<Self, InboxError> {
        let missing = || InboxError::Outcome {
            state: name,
            present: false,
        };
        match (name, outcome) {
            (StateName::Open, None) => Ok(Self::Open),
            (StateName::Drafted, None) => Ok(Self::Drafted),
            (StateName::Open | StateName::Drafted, Some(_)) => Err(InboxError::Outcome {
                state: name,
                present: true,
            }),
            (StateName::Applied, Some(text)) => Ok(Self::Applied(text.parse()?)),
            (StateName::Rejected, Some(text)) => Ok(Self::Rejected(Text::new("reason", text)?)),
            (StateName::Covered, Some(text)) => Ok(Self::Covered(text.parse()?)),
            (StateName::Applied | StateName::Rejected | StateName::Covered, None) => Err(missing()),
        }
    }

    /// Drafted and applied records must carry the drafted change.
    pub(crate) fn validate_draft(&self, draft: Option<&Draft>) -> Result<(), InboxError> {
        if draft.is_none() && matches!(self, Self::Drafted | Self::Applied(_)) {
            return Err(InboxError::DraftMissing(self.name()));
        }
        Ok(())
    }

    /// The state's name.
    #[must_use]
    pub fn name(&self) -> StateName {
        match self {
            Self::Open => StateName::Open,
            Self::Drafted => StateName::Drafted,
            Self::Applied(_) => StateName::Applied,
            Self::Rejected(_) => StateName::Rejected,
            Self::Covered(_) => StateName::Covered,
        }
    }

    /// The outcome an end state records, as text; `None` before one.
    #[must_use]
    pub fn outcome(&self) -> Option<String> {
        match self {
            Self::Open | Self::Drafted => None,
            Self::Applied(pin) => Some(pin.to_string()),
            Self::Rejected(reason) => Some(reason.as_str().to_owned()),
            Self::Covered(cite) => Some(cite.to_string()),
        }
    }

    /// Whether this is an end state: applied, rejected or covered.
    #[must_use]
    pub fn is_end(&self) -> bool {
        match self {
            Self::Open | Self::Drafted => false,
            Self::Applied(_) | Self::Rejected(_) | Self::Covered(_) => true,
        }
    }
}

/// What a correction carries beyond a gap: the owner's words and where they
/// were said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    /// The owner's words.
    pub quote: Text,
    /// Where they were said.
    pub source: Line,
}

impl Said {
    /// Read a quote and its source, which must both be present or both absent.
    pub(crate) fn from_parts(
        quote: Option<String>,
        source: Option<String>,
    ) -> Result<Option<Self>, InboxError> {
        match (quote, source) {
            (Some(quote), Some(source)) => Ok(Some(Self {
                quote: Text::new("quote", quote)?,
                source: Line::new("source", &source)?,
            })),
            (None, None) => Ok(None),
            (Some(_), None) | (None, Some(_)) => Err(InboxError::QuoteUnpaired),
        }
    }
}

/// A stored inbox item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Assigned when the item is filed; never reused.
    pub id: ItemId,
    /// The canon the item is for, by its `[canon] name`.
    pub canon: Line,
    /// What it records.
    pub kind: Kind,
    /// The rule it is about.
    pub rule: RuleRef,
    /// The repository it surfaced in.
    pub repo: Option<Line>,
    /// Where in it: a task, a PR or `file:line`.
    pub at: Option<Line>,
    /// What happened.
    pub text: Text,
    /// For a correction, the owner's words and where they were said.
    pub said: Option<Said>,
    /// The change drafted for it.
    pub draft: Option<Draft>,
    /// Where it is in its life.
    pub state: State,
    /// When it was filed.
    pub filed: OffsetDateTime,
    /// When it last changed.
    pub updated: OffsetDateTime,
}

fn parse_pin(text: &str) -> Option<Pin> {
    let (id, version) = text.trim().split_once('@')?;
    let id = StdId::parse(id)?;
    let positive = !version.is_empty()
        && !version.starts_with('0')
        && version.bytes().all(|byte| byte.is_ascii_digit());
    let version: u32 = version.parse().ok().filter(|_| positive)?;
    Some(Pin { id, version })
}

fn parse_rule_no(text: &str) -> Option<u32> {
    let text = text.strip_prefix('§').unwrap_or(text);
    let digits = text.strip_prefix('R')?;
    let positive = !digits.is_empty()
        && !digits.starts_with('0')
        && digits.bytes().all(|byte| byte.is_ascii_digit());
    digits.parse().ok().filter(|_| positive)
}
