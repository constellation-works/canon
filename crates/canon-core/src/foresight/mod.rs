//! Holds the foresight questions the tool ships; imports no sibling modules.
//!
//! The questions are grouped by the eight topics of
//! docs/design/canon/2_design.md §9, each with a stable id `Q-<topic>-<n>`.
//! They live in `questions.toml`, compiled into the binary, so a release
//! that adds one shows it unanswered in every canon. A question asks what
//! the owner has decided; the tool offers no rule text. A question folded
//! into another keeps its id, never reused, and is no longer listed.

use serde::Deserialize;

/// The topics, in the order the questions are listed.
pub const TOPICS: [&str; 8] = [
    "secrets",
    "destructive",
    "durability",
    "publishing",
    "spending",
    "installing",
    "concurrency",
    "people",
];

/// The question lists, as shipped.
const QUESTIONS: &str = include_str!("questions.toml");

/// One shipped question.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Question {
    /// `Q-<topic>-<n>`.
    pub id: String,
    /// One of [`TOPICS`].
    pub topic: String,
    /// The question, one line ending in `?`.
    pub text: String,
    /// The question that now asks this one, when it was folded into it.
    #[serde(default)]
    pub merged_into: Option<String>,
}

/// The file's shape.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lists {
    /// Every question, in listed order.
    question: Vec<Question>,
}

/// Every question the tool asks, in listed order: by topic, then by
/// number. A question merged into another is left out.
#[must_use]
pub fn questions() -> Vec<Question> {
    every()
        .into_iter()
        .filter(|question| question.merged_into.is_none())
        .collect()
}

/// Every entry of the shipped lists, a merged question included, in listed
/// order.
///
/// # Panics
///
/// Never in a release: a test parses the shipped file and checks every
/// question.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "the file is compiled in and a test checks it parses"
)]
pub fn every() -> Vec<Question> {
    toml::from_str::<Lists>(QUESTIONS)
        .expect("the shipped questions.toml parses")
        .question
}

#[cfg(test)]
mod tests;
