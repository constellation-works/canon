//! Pure: adapts the crate's single redactor ([`crate::redact::Redactor`]) to
//! inbox items and drafts before persistence (STD-05 R13, R14).

use canon_store::contract::{Draft, InboxError, Item, Line, Said, State, Text};
use cw_app::Env;
use serde_json::Value;

use super::Error;
use crate::redact;

#[cfg(test)]
pub(super) use crate::redact::SECRET_VARS;

/// The inbox adapter over the shared redactor.
#[derive(Clone, Debug)]
pub(super) struct Redactor(crate::redact::Redactor);

impl Redactor {
    /// A redactor for the live values `env` holds under [`crate::redact::SECRET_VARS`].
    pub(super) fn from_env(env: &Env) -> Self {
        Self(redact::Redactor::from_env(env))
    }

    /// `text` with every live secret value, `Authorization` header
    /// credential, standalone bearer token and provider key masked.
    #[cfg(test)]
    pub(super) fn text(&self, text: &str) -> String {
        self.0.text(text)
    }

    /// `item` with every free-text field redacted: the item's text, its
    /// quote and source, its canon, repository and place, a rejection's
    /// reason and the strings of its draft.
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] when a redacted field no longer fits its type,
    /// which masking shortens and so cannot cause.
    pub(super) fn item(&self, mut item: Item) -> Result<Item, Error> {
        item.canon = self.line("canon", &item.canon)?;
        item.repo = item
            .repo
            .as_ref()
            .map(|repo| self.line("repo", repo))
            .transpose()?;
        item.at = item.at.as_ref().map(|at| self.line("at", at)).transpose()?;
        item.text = self.long("text", &item.text)?;
        if let Some(said) = &item.said {
            item.said = Some(Said {
                quote: self.long("quote", &said.quote)?,
                source: self.line("source", &said.source)?,
            });
        }
        if let State::Rejected(reason) = &item.state {
            item.state = State::Rejected(self.long("reason", reason)?);
        }
        if let Some(draft) = &item.draft {
            item.draft = Some(self.draft(draft)?);
        }
        Ok(item)
    }

    /// `draft` with every string value redacted before amend persists it.
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] if the value no longer has the draft's object shape.
    pub(super) fn draft(&self, draft: &Draft) -> Result<Draft, Error> {
        let object = self.json(Value::Object(draft.as_map().clone()));
        Draft::try_from(object).map_err(|err| invalid(&err))
    }

    fn line(&self, field: &'static str, value: &Line) -> Result<Line, Error> {
        Line::new(field, &self.0.text(value.as_str())).map_err(|err| invalid(&err))
    }

    fn long(&self, field: &'static str, value: &Text) -> Result<Text, Error> {
        Text::new(field, self.0.text(value.as_str())).map_err(|err| invalid(&err))
    }

    fn json(&self, value: Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.0.text(&text)),
            Value::Array(items) => {
                Value::Array(items.into_iter().map(|item| self.json(item)).collect())
            }
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .map(|(key, item)| (key, self.json(item)))
                    .collect(),
            ),
            Value::Null | Value::Bool(_) | Value::Number(_) => value,
        }
    }
}

/// A contract refusal of a redacted field, as the inbox reports it.
fn invalid(err: &InboxError) -> Error {
    Error::Invalid(err.to_string())
}
