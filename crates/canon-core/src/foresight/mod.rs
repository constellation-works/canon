//! Holds the foresight questions the tool ships; imports no sibling modules.
//!
//! The questions are grouped by the eight topics of
//! docs/design/canon/2_design.md §9, each with a stable id `Q-<topic>-<n>`.
//! They live in `questions.toml`, compiled into the binary, so a release
//! that adds one shows it unanswered in every canon. A question asks what
//! the owner has decided; the tool offers no rule text.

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
}

/// The file's shape.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lists {
    /// Every question, in listed order.
    question: Vec<Question>,
}

/// Every shipped question, in listed order: by topic, then by number.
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
pub fn questions() -> Vec<Question> {
    toml::from_str::<Lists>(QUESTIONS)
        .expect("the shipped questions.toml parses")
        .question
}

#[cfg(test)]
mod tests;
